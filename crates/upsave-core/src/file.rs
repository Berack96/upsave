//! Container files on disk: atomic writes, backups and recovery.

use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;

use crate::{Loaded, Meta, Result};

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
    let _ = (path, n);
    todo!()
}

/// Rotates up to `backups` backups of `path`, then writes `bytes` atomically.
pub fn write_with_backups(path: impl AsRef<Path>, bytes: &[u8], backups: u32) -> Result<()> {
    let _ = (path, bytes, backups);
    todo!()
}

/// Loads `path`, or the most recent of its `backups` backups that loads if `path` does not.
/// When none loads, returns the error of `path`.
pub fn load_or_recover<T: DeserializeOwned>(
    path: impl AsRef<Path>,
    backups: u32,
) -> Result<(Loaded<T>, Source)> {
    let _ = (path, backups);
    todo!()
}

/// Replaces the metadata of the file at `path`, leaving the payload bytes as they are.
pub fn save_meta(path: impl AsRef<Path>, meta: &Meta) -> Result<()> {
    let _ = (path, meta);
    todo!()
}

/// `write_atomic` with the content written by `write`, so tests can interrupt it.
fn write_atomic_with(path: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> Result<()> {
    let _ = (path, write);
    todo!()
}
