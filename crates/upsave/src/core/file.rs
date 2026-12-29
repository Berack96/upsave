//! Container files on disk: atomic writes, backups and recovery.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;

#[cfg(feature = "encrypt")]
use super::container::verify_encrypted;
use super::container::{is_encrypted, verify_with};
use crate::{Error, Limits, Loaded, Meta, Result, decode_with, replace_meta_with};

/// Which file `load_or_recover` loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Main,
    /// The n-th backup, 1 being the most recent.
    Backup(u32),
}

/// Writes `bytes` to `path` so that a crash leaves either the old file or the new one.
pub fn write_atomic(path: impl AsRef<Path>, bytes: &[u8]) -> Result<()> {
    write_atomic_with(path.as_ref(), |file| file.write_all(bytes))
}

/// Path of the n-th backup of `path`: `<name>.bak<n>`.
pub fn backup_path(path: impl AsRef<Path>, n: u32) -> PathBuf {
    let mut name = path.as_ref().as_os_str().to_owned();
    name.push(format!(".bak{n}"));
    PathBuf::from(name)
}

/// Rotates up to `backups` backups of `path`, then writes `bytes` atomically. Of an encrypted file
/// only the header is checked: `write_with_backups_encrypted` does not rotate a damaged one.
pub fn write_with_backups(path: impl AsRef<Path>, bytes: &[u8], backups: u32) -> Result<()> {
    write_with_backups_with(path, bytes, backups, &Limits::default())
}

/// `write_with_backups` with the limits the files are loaded with.
pub fn write_with_backups_with(
    path: impl AsRef<Path>,
    bytes: &[u8],
    backups: u32,
    limits: &Limits,
) -> Result<()> {
    rotate(path.as_ref(), bytes, backups, |current| {
        // A caller that writes encrypted files without their keys gets them rotated unchecked.
        Ok(verify_with(current, limits)? || is_encrypted(bytes))
    })
}

/// `write_with_backups` for the files encrypted with one of `keys`, whose content is checked too.
#[cfg(feature = "encrypt")]
pub fn write_with_backups_encrypted(
    path: impl AsRef<Path>,
    bytes: &[u8],
    backups: u32,
    keys: &crate::KeyRing,
    limits: &Limits,
) -> Result<()> {
    rotate(path.as_ref(), bytes, backups, |current| {
        verify_encrypted(current, keys, limits)
    })
}

/// Writes `bytes` to `path`, first rotating the backups if `check` says the current file is good.
/// A file it cannot decrypt (`false`) or over the limits may be good or damaged: it is kept apart,
/// so that neither it nor a good backup is lost.
fn rotate(
    path: &Path,
    bytes: &[u8],
    backups: u32,
    check: impl Fn(&[u8]) -> Result<bool>,
) -> Result<()> {
    let current = match fs::read(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        result => Some(result?),
    };
    if let Some(current) = current.filter(|_| backups > 0) {
        match check(&current) {
            Ok(true) => {
                for n in (1..backups).rev() {
                    match fs::rename(backup_path(path, n), backup_path(path, n + 1)) {
                        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                        result => result?,
                    }
                }
                write_atomic(backup_path(path, 1), &current)?;
            }
            Ok(false) => keep_apart(path, &format!("key{}", current[7]), &current)?,
            Err(Error::PayloadTooLarge { .. }) => keep_apart(path, "large", &current)?,
            // A corrupted file is not a backup: rotating it would push out the good ones.
            Err(_) => {}
        }
    }
    write_atomic(path, bytes)
}

/// Copies the file to `<name>.<why>.bak`, or to `<name>.<why>.bak2` if that one is taken: the first
/// copy stays, the second is always the latest.
fn keep_apart(path: &Path, why: &str, current: &[u8]) -> Result<()> {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{why}.bak"));
    if fs::exists(&name)? {
        if fs::read(&name)? == current {
            return Ok(());
        }
        name.push("2");
        if fs::exists(&name)? && fs::read(&name)? == current {
            return Ok(());
        }
    }
    write_atomic(PathBuf::from(name), current)
}

/// Loads `path`, or the most recent of its `backups` backups that loads if `path` does not.
/// When none loads, returns the error of `path`.
pub fn load_or_recover<T: DeserializeOwned>(
    path: impl AsRef<Path>,
    backups: u32,
) -> Result<(Loaded<T>, Source)> {
    load_or_recover_with(path, backups, &Limits::default())
}

/// `load_or_recover` with the given limits instead of the default ones.
/// A file over the limits gives `PayloadTooLarge` without trying the backups.
pub fn load_or_recover_with<T: DeserializeOwned>(
    path: impl AsRef<Path>,
    backups: u32,
    limits: &Limits,
) -> Result<(Loaded<T>, Source)> {
    recover(path.as_ref(), backups, |bytes| decode_with(bytes, limits))
}

/// `load_or_recover_with` that also reads the files encrypted with one of `keys`.
#[cfg(feature = "encrypt")]
pub fn load_or_recover_encrypted<T: DeserializeOwned>(
    path: impl AsRef<Path>,
    backups: u32,
    keys: &crate::KeyRing,
    limits: &Limits,
) -> Result<(Loaded<T>, Source)> {
    recover(path.as_ref(), backups, |bytes| {
        crate::decode_encrypted(bytes, keys, limits)
    })
}

fn recover<T>(
    path: &Path,
    backups: u32,
    decode: impl Fn(&[u8]) -> Result<Loaded<T>>,
) -> Result<(Loaded<T>, Source)> {
    let load = |path: &Path| decode(&fs::read(path)?);
    let error = match load(path) {
        Ok(loaded) => return Ok((loaded, Source::Main)),
        // Not corruption: a backup would silently roll the player back.
        Err(error @ Error::PayloadTooLarge { .. }) => return Err(error),
        Err(error) => error,
    };
    for n in 1..=backups {
        if let Ok(loaded) = load(&backup_path(path, n)) {
            return Ok((loaded, Source::Backup(n)));
        }
    }
    Err(error)
}

/// Replaces the metadata of the file at `path`, leaving the payload bytes as they are.
pub fn save_meta(path: impl AsRef<Path>, meta: &Meta) -> Result<()> {
    save_meta_with(path, meta, &Limits::default())
}

/// `save_meta` with the given limits instead of the default ones.
pub fn save_meta_with(path: impl AsRef<Path>, meta: &Meta, limits: &Limits) -> Result<()> {
    let path = path.as_ref();
    let bytes = replace_meta_with(&fs::read(path)?, meta, limits)?;
    write_atomic(path, &bytes)
}

/// `save_meta` on a file encrypted with one of `keys`: the payload is encrypted again, by the
/// current key.
#[cfg(feature = "encrypt")]
pub fn save_meta_encrypted(
    path: impl AsRef<Path>,
    meta: &Meta,
    keys: &crate::KeyRing,
    limits: &Limits,
) -> Result<()> {
    let path = path.as_ref();
    let bytes = crate::replace_meta_encrypted(&fs::read(path)?, meta, keys, limits)?;
    write_atomic(path, &bytes)
}

/// `write_atomic` with the content written by `write`, so tests can interrupt it.
fn write_atomic_with(path: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let result = (|| {
        let mut file = File::create(&tmp)?;
        write(&mut file)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)?;
        sync_parent(path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    Ok(result?)
}

/// Makes the rename durable: on Unix it is recorded in the folder, which is synced too.
fn sync_parent(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
        File::open(parent.unwrap_or(Path::new(".")))?.sync_all()?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn interrupted(file: &mut File) -> io::Result<()> {
        file.write_all(b"half of the new")?;
        Err(io::Error::other("crash"))
    }

    #[test]
    fn interrupted_write_leaves_the_previous_file_intact() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("slot1.sav");
        std::fs::write(&path, b"previous save").unwrap();

        assert!(matches!(
            write_atomic_with(&path, interrupted),
            Err(crate::Error::Io(_))
        ));
        assert_eq!(std::fs::read(&path).unwrap(), b"previous save");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn interrupted_first_write_leaves_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("slot1.sav");
        assert!(write_atomic_with(&path, interrupted).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
