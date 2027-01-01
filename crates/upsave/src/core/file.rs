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

/// Rotates up to `backups` backups of `path`, then writes `bytes` atomically. A damaged file does
/// not replace a good backup, unless it is encrypted: without its key only the header can be
/// checked. Use `write_with_backups_encrypted` for encrypted files.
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

/// Writes `bytes` to `path`, staging and syncing the new temporary file before rotating backups.
/// A file it cannot decrypt (`false`) or over the limits may be good or damaged: it is kept apart,
/// so that neither it nor a good backup is lost.
fn rotate(
    path: &Path,
    bytes: &[u8],
    backups: u32,
    check: impl Fn(&[u8]) -> Result<bool>,
) -> Result<()> {
    rotate_with(
        path,
        backups,
        check,
        |file| file.write_all(bytes),
        |from, to| fs::rename(from, to),
        sync_parent,
    )
}

/// `rotate` with injectable write, rename and sync steps so tests can interrupt each stage.
fn rotate_with(
    path: &Path,
    backups: u32,
    check: impl Fn(&[u8]) -> Result<bool>,
    write: impl FnOnce(&mut File) -> io::Result<()>,
    mut rename: impl FnMut(&Path, &Path) -> io::Result<()>,
    mut sync: impl FnMut(&Path) -> io::Result<()>,
) -> Result<()> {
    // Stage and sync both the new save and the backup copy before committing main.
    let tmp = stage_temp(path, write)?;
    let bak1 = backup_path(path, 1);
    let mut bak1_tmp = None;
    let mut resumed = Ok(());
    // Whether `bytes` are a good backup. Those that cannot be checked are kept apart.
    let keep = |bytes: &[u8]| -> Result<bool> {
        match check(bytes) {
            Ok(true) => return Ok(true),
            Ok(false) => keep_apart(path, &format!("key{}", bytes[7]), bytes)?,
            Err(Error::PayloadTooLarge { .. }) => keep_apart(path, "large", bytes)?,
            // A corrupted file is not a backup: rotating it would push out the good ones.
            Err(_) => {}
        }
        Ok(false)
    };
    let commit = (|| -> Result<()> {
        let current = match fs::read(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            result => Some(result?),
        };
        if backups > 0 {
            // An interrupted rotation leaves the previous save only in the temporary file. An error
            // here must not block the new save: it is returned after writing it.
            resumed = (|| {
                let leftover = match fs::read(temp_path(&bak1)) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
                    result => result?,
                };
                // Interrupted before replacing main: it is a copy of main, whole or half written.
                let copy = current.as_ref().is_some_and(|c| c.starts_with(&leftover));
                if !copy && keep(&leftover)? {
                    place_backup(path, backups, &mut rename, &mut sync)?;
                }
                Ok(())
            })();
            if let Some(current) = current
                && keep(&current)?
            {
                bak1_tmp = Some(stage_temp(&bak1, |file| file.write_all(&current))?);
            }
        }
        rename(&tmp, path)?;
        Ok(())
    })();
    if commit.is_err() {
        let _ = fs::remove_file(&tmp);
        if let Some(bak_tmp) = &bak1_tmp {
            let _ = fs::remove_file(bak_tmp);
        }
        return commit;
    }
    let commit_sync = sync(path);
    // Main is already replaced: always place the staged backup and never delete it unplaced.
    let rotated = resumed.and_then(|()| match bak1_tmp {
        Some(_) => Ok(place_backup(path, backups, &mut rename, &mut sync)?),
        None => Ok(()),
    });
    commit_sync?;
    if let Err(err) = rotated {
        let kind = match &err {
            Error::Io(err) => err.kind(),
            _ => io::ErrorKind::Other,
        };
        return Err(Error::Io(io::Error::new(
            kind,
            format!("save was written, but backups were not rotated: {err}"),
        )));
    }
    Ok(())
}

/// Moves the staged backup to `.bak1`, shifting the older ones only up to the first free place: an
/// interrupted rotation leaves one, and shifting past it would drop a good backup.
fn place_backup(
    path: &Path,
    backups: u32,
    mut rename: impl FnMut(&Path, &Path) -> io::Result<()>,
    mut sync: impl FnMut(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let bak1 = backup_path(path, 1);
    let last = (1..backups)
        .find(|&n| matches!(fs::exists(backup_path(path, n)), Ok(false)))
        .unwrap_or(backups);
    for n in (1..last).rev() {
        rename(&backup_path(path, n), &backup_path(path, n + 1))?;
    }
    rename(&temp_path(&bak1), &bak1)?;
    sync(&bak1)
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

fn temp_path(path: &Path) -> PathBuf {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    PathBuf::from(tmp)
}

/// Writes and syncs `<path>.tmp`, removing it if creating, writing, or syncing fails.
fn stage_temp(path: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<PathBuf> {
    let tmp = temp_path(path);
    let result = (|| {
        let mut file = File::create(&tmp)?;
        write(&mut file)?;
        file.sync_all()
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result?;
    Ok(tmp)
}

/// `write_atomic` with the content written by `write`, so tests can interrupt it.
fn write_atomic_with(path: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> Result<()> {
    let tmp = stage_temp(path, write)?;
    let result = (|| {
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

    fn encoded_save(n: u32) -> Vec<u8> {
        crate::encode(&n, &Meta::default(), &crate::Header::default()).unwrap()
    }

    #[test]
    fn interrupted_new_save_write_leaves_main_and_backups_identical() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("slot1.sav");
        for n in 1..=4 {
            write_with_backups(&path, &encoded_save(n), 3).unwrap();
        }
        let before: Vec<_> = [
            path.clone(),
            backup_path(&path, 1),
            backup_path(&path, 2),
            backup_path(&path, 3),
        ]
        .into_iter()
        .map(|p| (p.clone(), fs::read(&p).unwrap()))
        .collect();

        for _ in 0..4 {
            let err = rotate_with(
                &path,
                3,
                |b| verify_with(b, &Limits::default()),
                interrupted,
                |from, to| fs::rename(from, to),
                sync_parent,
            );
            assert!(matches!(err, Err(Error::Io(_))));
        }

        for (p, bytes) in &before {
            assert_eq!(&fs::read(p).unwrap(), bytes, "changed {p:?}");
        }
        assert!(!temp_path(&path).exists());
    }

    #[test]
    fn interruption_at_each_rename_keeps_main_and_older_states_recoverable() {
        // Seed 4 saves with 3 backups: main=4, bak1=3, bak2=2, bak3=1.
        // Next save performs 4 renames: main.tmp->main, bak2->bak3, bak1->bak2, bak1.tmp->bak1.
        for fail_at in 0..4 {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("slot1.sav");
            for n in 1..=4 {
                write_with_backups(&path, &encoded_save(n), 3).unwrap();
            }
            let before: Vec<_> = [
                path.clone(),
                backup_path(&path, 1),
                backup_path(&path, 2),
                backup_path(&path, 3),
            ]
            .into_iter()
            .map(|p| (p.clone(), fs::read(&p).unwrap()))
            .collect();
            let next = encoded_save(5);
            let mut step = 0;
            let err = rotate_with(
                &path,
                3,
                |b| verify_with(b, &Limits::default()),
                |file| file.write_all(&next),
                |from, to| {
                    if step == fail_at {
                        return Err(io::Error::other("rename failed"));
                    }
                    step += 1;
                    fs::rename(from, to)
                },
                sync_parent,
            );
            let Err(Error::Io(io_err)) = err else {
                panic!("step {fail_at}: expected io error");
            };
            assert!(!temp_path(&path).exists());

            if fail_at == 0 {
                assert!(!temp_path(&backup_path(&path, 1)).exists());
                // Failed before commit: main and all backups are byte-identical (4 versions kept).
                for (p, bytes) in &before {
                    assert_eq!(&fs::read(p).unwrap(), bytes, "step 0 changed {p:?}");
                }
            } else {
                // Main was replaced: unplaced staged copy of previous main is never deleted.
                assert_eq!(
                    fs::read(temp_path(&backup_path(&path, 1))).unwrap(),
                    before[0].1
                );
                // Failed during post-commit rotation: error states save was written, main is new.
                assert!(
                    io_err.to_string().contains("save was written"),
                    "step {fail_at}: unexpected error {io_err}"
                );
                let (loaded, source) = load_or_recover::<u32>(&path, 3).unwrap();
                assert_eq!((loaded.value, source), (5, Source::Main), "step {fail_at}");
                fs::remove_file(&path).unwrap();
                let mut recovered = Vec::new();
                while let Ok((loaded, source)) = load_or_recover::<u32>(&path, 3) {
                    recovered.push(loaded.value);
                    let Source::Backup(n) = source else {
                        break;
                    };
                    fs::remove_file(backup_path(&path, n)).unwrap();
                }
                for state in [3u32, 2] {
                    assert!(
                        recovered.contains(&state),
                        "step {fail_at} lost older state {state}: recovered {recovered:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn sync_error_after_commit_still_rotates_previous_main_to_bak1() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("slot1.sav");
        for n in 1..=4 {
            write_with_backups(&path, &encoded_save(n), 3).unwrap();
        }
        let prev_main = fs::read(&path).unwrap();
        let next = encoded_save(5);
        let mut syncs = 0;
        let err = rotate_with(
            &path,
            3,
            |b| verify_with(b, &Limits::default()),
            |file| file.write_all(&next),
            |from, to| fs::rename(from, to),
            |p| {
                syncs += 1;
                if syncs == 1 {
                    return Err(io::Error::other("parent sync failed"));
                }
                sync_parent(p)
            },
        );
        assert!(matches!(err, Err(Error::Io(_))), "expected sync error");
        assert_eq!(fs::read(backup_path(&path, 1)).unwrap(), prev_main);
        assert!(!temp_path(&backup_path(&path, 1)).exists());
    }

    /// Saves 1 to 4 with 3 backups, then save 5 stopped at step `stop_at`: 0 to 3 are the renames, 4
    /// and 5 the syncs. A `crash` stops it like a killed process, without any cleanup.
    fn stopped_rotation(stop_at: usize, crash: bool) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("slot1.sav");
        for n in 1..=4 {
            write_with_backups(&path, &encoded_save(n), 3).unwrap();
        }
        stopped_save(&path, 5, stop_at, crash);
        (dir, path)
    }

    fn stopped_save(path: &Path, n: u32, stop_at: usize, crash: bool) {
        let stop = || {
            if crash {
                std::panic::resume_unwind(Box::new("killed"));
            }
            Err(io::Error::other("stopped"))
        };
        let (mut renames, mut syncs) = (0, 4);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            rotate_with(
                path,
                3,
                |b| verify_with(b, &Limits::default()),
                |file| file.write_all(&encoded_save(n)),
                |from, to| {
                    renames += 1;
                    if renames - 1 == stop_at {
                        return stop();
                    }
                    fs::rename(from, to)
                },
                |p| {
                    syncs += 1;
                    if syncs - 1 == stop_at {
                        return stop();
                    }
                    sync_parent(p)
                },
            )
        }));
        assert!(!matches!(result, Ok(Ok(()))), "step {stop_at} not reached");
    }

    /// The saves in main and in the 3 backups, 0 for a missing one.
    fn saves(path: &Path) -> [u32; 4] {
        [0, 1, 2, 3].map(|n| {
            let file = if n == 0 {
                path.to_owned()
            } else {
                backup_path(path, n)
            };
            fs::read(file).map_or(0, |b| crate::decode::<u32>(&b).unwrap().value)
        })
    }

    #[test]
    fn save_after_a_rotation_stopped_at_any_step_keeps_every_save() {
        for crash in [false, true] {
            for stop_at in 0..6 {
                let (_dir, path) = stopped_rotation(stop_at, crash);
                write_with_backups(&path, &encoded_save(6), 3).unwrap();
                // Stopped before replacing main, save 5 was never written.
                let expected = if stop_at == 0 {
                    [6, 4, 3, 2]
                } else {
                    [6, 5, 4, 3]
                };
                assert_eq!(saves(&path), expected, "step {stop_at}, crash {crash}");
                assert!(!temp_path(&backup_path(&path, 1)).exists());
            }
        }
    }

    #[test]
    fn save_killed_while_resuming_a_rotation_loses_no_save() {
        for first in 1..4 {
            // The renames that finish the first rotation, then the one of main.
            for second in 0..=4 - first {
                let (_dir, path) = stopped_rotation(first, true);
                stopped_save(&path, 6, second, true);
                write_with_backups(&path, &encoded_save(7), 3).unwrap();
                assert_eq!(saves(&path), [7, 5, 4, 3], "steps {first}, {second}");
            }
        }
    }

    #[test]
    fn damaged_leftover_pushes_out_no_backup() {
        let half = |n| encoded_save(n)[..20].to_vec();
        for stop_at in 1..4 {
            for leftover in [half(4), half(5), b"garbage".to_vec(), Vec::new()] {
                let (_dir, path) = stopped_rotation(stop_at, true);
                fs::write(temp_path(&backup_path(&path, 1)), leftover).unwrap();
                write_with_backups(&path, &encoded_save(6), 3).unwrap();
                // Save 4 was only in the leftover.
                assert_eq!(saves(&path), [6, 5, 3, 2], "step {stop_at}");
            }
        }
    }

    #[test]
    fn backups_that_cannot_be_moved_do_not_block_the_saves() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("slot1.sav");
        for n in 1..=2 {
            write_with_backups(&path, &encoded_save(n), 2).unwrap();
        }
        fs::create_dir(backup_path(&path, 2)).unwrap();
        for n in 3..=5 {
            let err = write_with_backups(&path, &encoded_save(n), 2).unwrap_err();
            assert!(err.to_string().contains("save was written"), "{err}");
            assert_eq!(
                crate::decode::<u32>(&fs::read(&path).unwrap())
                    .unwrap()
                    .value,
                n
            );
        }
        fs::remove_dir(backup_path(&path, 2)).unwrap();
        write_with_backups(&path, &encoded_save(6), 2).unwrap();
        assert_eq!(saves(&path), [6, 5, 4, 0]);
    }

    #[test]
    fn leftover_that_cannot_be_checked_is_kept_apart() {
        let (_dir, path) = stopped_rotation(1, true);
        let large = crate::encode(
            &vec![7u8; 5000],
            &Meta::default(),
            &crate::Header::default(),
        );
        let large = large.unwrap();
        fs::write(temp_path(&backup_path(&path, 1)), &large).unwrap();
        let limits = Limits { max_payload: 1000 };
        write_with_backups_with(&path, &encoded_save(6), 3, &limits).unwrap();
        assert_eq!(saves(&path), [6, 5, 3, 2]);
        let apart = path.with_file_name("slot1.sav.large.bak");
        assert_eq!(fs::read(apart).unwrap(), large);
    }
}
