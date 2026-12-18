//! Chain of migrations on dynamic values, applied on load.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use super::container::{decode_payload, encode_payload};
use crate::{
    Compression, Error, Format, Header, Limits, Loaded, MAGIC, Meta, Result, Schema, Value,
    decode_value_with, encode_value, write_atomic,
};

/// Converts the value of version `N - 1` into the value of version `N`.
/// Not `Send`: migrations written in a scripting language are bound to their thread.
pub type MigrateFn = Box<dyn Fn(Value) -> std::result::Result<Value, String>>;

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
    pub fn new(mut list: Vec<Migration>) -> Result<Migrations> {
        list.sort_by_key(|m| m.version);
        if let Some(pair) = list.windows(2).find(|p| p[0].version == p[1].version) {
            return Err(Error::DuplicateMigration {
                version: pair[0].version,
            });
        }
        for (i, migration) in list.iter().enumerate() {
            let version = i as u16 + 1;
            if migration.version != version || (version > 1 && migration.migrate.is_none()) {
                return Err(Error::MissingMigration { version });
            }
            migration.schema.validate()?;
        }
        if list.is_empty() {
            return Err(Error::MissingMigration { version: 1 });
        }
        Ok(Migrations { list })
    }

    /// The current version, the one new files are written with.
    pub fn latest(&self) -> u16 {
        self.list.len() as u16
    }

    /// The schema snapshot of `version`.
    pub fn schema(&self, version: u16) -> Option<&Schema> {
        let index = (version as usize).checked_sub(1)?;
        self.list.get(index).map(|m| &m.schema)
    }

    /// Brings `payload`, written with `header`, to the latest version.
    fn upgrade(&self, header: &Header, payload: &[u8], options: &LoadOptions) -> Result<Value> {
        let (version, latest) = (header.schema_version, self.latest());
        if version > latest {
            return Err(Error::FutureSchema { version, latest });
        }
        let Some(schema) = self.schema(version) else {
            return Err(Error::MissingMigration { version });
        };
        if header.schema_hash != schema.hash() {
            return Err(Error::SchemaMismatch);
        }
        let steps = &self.list[version as usize..];
        let blocked: Vec<_> = steps
            .iter()
            .filter(|m| m.destructive)
            .map(|m| (m.version, m.name.clone()))
            .collect();
        if !blocked.is_empty() && !options.allow_destructive {
            return Err(Error::DestructiveMigrationBlocked {
                migrations: blocked,
            });
        }

        let mut value = decode_value_with(schema, payload, &options.limits)?;
        for step in steps {
            let failed = |message: String| Error::MigrationFailed {
                version: step.version,
                message,
            };
            let migrate = step.migrate.as_ref().expect("checked by Migrations::new");
            value = migrate(value).map_err(failed)?;
            encode_value(&step.schema, &value).map_err(|e| failed(e.to_string()))?;
        }
        Ok(value)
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
    let latest = migrations.latest();
    let schema = migrations
        .schema(latest)
        .expect("a chain has its latest version");
    let header = Header {
        format: Format::Binary,
        compression,
        schema_version: latest,
        schema_hash: schema.hash(),
    };
    encode_payload(&encode_value(schema, value)?, meta, &header)
}

/// Decodes a file of any known version and brings its value to the latest one.
/// The header returned is the one of the file, with the version it was written with.
pub fn decode_dynamic(
    bytes: &[u8],
    migrations: &Migrations,
    options: &LoadOptions,
) -> Result<Loaded<Value>> {
    let (header, meta, payload) = decode_payload(bytes, &options.limits)?;
    if header.format != Format::Binary {
        return Err(Error::UnsupportedContainer);
    }
    let value = migrations.upgrade(&header, &payload, options)?;
    Ok(Loaded {
        header,
        meta,
        value,
    })
}

/// `decode_dynamic` on a file: before a migration the file is copied to `version_backup_path`.
pub fn load_dynamic(
    path: impl AsRef<Path>,
    migrations: &Migrations,
    options: &LoadOptions,
) -> Result<Loaded<Value>> {
    let path = path.as_ref();
    let bytes = fs::read(path)?;
    let loaded = decode_dynamic(&bytes, migrations, options)?;
    let version = loaded.header.schema_version;
    if version < migrations.latest() {
        write_atomic(version_backup_path(path, version), &bytes)?;
        if options.rewrite {
            let compression = loaded.header.compression;
            let bytes = encode_dynamic(&loaded.value, &loaded.meta, compression, migrations)?;
            write_atomic(path, &bytes)?;
        }
    }
    Ok(loaded)
}

/// Path of the copy of `path` made before migrating it from `version`: `<name>.v<version>.bak`.
pub fn version_backup_path(path: impl AsRef<Path>, version: u16) -> PathBuf {
    let mut name = path.as_ref().as_os_str().to_owned();
    name.push(format!(".v{version}.bak"));
    PathBuf::from(name)
}

/// What `migrate_folder` did, or would do in a dry run, with each file of the folder.
#[derive(Debug)]
pub struct FolderReport {
    pub latest: u16,
    /// Saves of an older version, with the version they had.
    pub migrated: Vec<(PathBuf, u16)>,
    pub up_to_date: Vec<PathBuf>,
    pub failed: Vec<(PathBuf, Error)>,
}

/// Brings every save in `dir` to the latest version with `load_dynamic`, rewriting it after the
/// backup of its version; backups (`.bak…`) and files that are not binary saves are skipped. A dry run only decodes and migrates in
/// memory.
pub fn migrate_folder(
    dir: impl AsRef<Path>,
    migrations: &Migrations,
    options: &LoadOptions,
    dry_run: bool,
) -> Result<FolderReport> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let backup = path
            .extension()
            .is_some_and(|e| e.to_string_lossy().starts_with("bak"));
        if path.is_file() && !backup {
            paths.push(path);
        }
    }
    paths.sort();
    let mut report = FolderReport {
        latest: migrations.latest(),
        migrated: Vec::new(),
        up_to_date: Vec::new(),
        failed: Vec::new(),
    };
    let rewrite = LoadOptions {
        rewrite: true,
        ..*options
    };
    for path in paths {
        let bytes = match fs::read(&path) {
            Ok(bytes) if !bytes.starts_with(&MAGIC) => continue,
            Ok(bytes) => bytes,
            Err(e) => {
                report.failed.push((path, e.into()));
                continue;
            }
        };
        let loaded = match dry_run {
            true => decode_dynamic(&bytes, migrations, options),
            false => load_dynamic(&path, migrations, &rewrite),
        };
        match loaded {
            Ok(l) if l.header.schema_version == report.latest => report.up_to_date.push(path),
            Ok(l) => report.migrated.push((path, l.header.schema_version)),
            Err(e) => report.failed.push((path, e)),
        }
    }
    Ok(report)
}

impl fmt::Display for FolderReport {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        for (path, version) in &self.migrated {
            writeln!(
                f,
                "{}: version {version} -> {}",
                path.display(),
                self.latest
            )?;
        }
        for path in &self.up_to_date {
            writeln!(f, "{}: up to date", path.display())?;
        }
        for (path, error) in &self.failed {
            writeln!(f, "{}: failed: {error}", path.display())?;
        }
        Ok(())
    }
}
