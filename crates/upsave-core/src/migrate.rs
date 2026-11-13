//! Chain of migrations on dynamic values, applied on load.

use std::path::{Path, PathBuf};

use crate::{Compression, Limits, Loaded, Meta, Result, Schema, Value};

/// Converts the value of version `N - 1` into the value of version `N`.
pub type MigrateFn = Box<dyn Fn(Value) -> std::result::Result<Value, String> + Send + Sync>;

/// The step to a version: its schema snapshot and the conversion from the previous one.
pub struct Migration {
    pub version: u16,
    pub name: String,
    pub schema: Schema,
    /// Loses data: applied only with `LoadOptions::allow_destructive`.
    pub destructive: bool,
    /// `None` only for version 1, which creates the initial schema.
    pub migrate: Option<MigrateFn>,
}

/// A validated chain: versions `1..=latest`, each once, each after the first with its conversion.
pub struct Migrations {
    list: Vec<Migration>,
}

impl Migrations {
    pub fn new(list: Vec<Migration>) -> Result<Migrations> {
        let _ = list;
        todo!()
    }

    /// The current version, the one new files are written with.
    pub fn latest(&self) -> u16 {
        let _ = &self.list;
        todo!()
    }

    /// The schema snapshot of `version`.
    pub fn schema(&self, version: u16) -> Option<&Schema> {
        let _ = version;
        todo!()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LoadOptions {
    /// Apply the destructive migrations of the chain instead of failing.
    pub allow_destructive: bool,
    /// Write the file back at the latest version after migrating it (`load_dynamic` only).
    pub rewrite: bool,
    pub limits: Limits,
}

/// Encodes `value` with the schema of the latest version.
pub fn encode_dynamic(
    value: &Value,
    meta: &Meta,
    compression: Compression,
    migrations: &Migrations,
) -> Result<Vec<u8>> {
    let _ = (value, meta, compression, migrations);
    todo!()
}

/// Decodes a file of any known version and brings its value to the latest one.
/// The header returned is the one of the file, with the version it was written with.
pub fn decode_dynamic(
    bytes: &[u8],
    migrations: &Migrations,
    options: &LoadOptions,
) -> Result<Loaded<Value>> {
    let _ = (bytes, migrations, options);
    todo!()
}

/// `decode_dynamic` on a file: before a migration the file is copied to `version_backup_path`.
pub fn load_dynamic(
    path: impl AsRef<Path>,
    migrations: &Migrations,
    options: &LoadOptions,
) -> Result<Loaded<Value>> {
    let _ = (path, migrations, options);
    todo!()
}

/// Path of the copy of `path` made before migrating it from `version`: `<name>.v<version>.bak`.
pub fn version_backup_path(path: impl AsRef<Path>, version: u16) -> PathBuf {
    let _ = (path, version);
    todo!()
}
