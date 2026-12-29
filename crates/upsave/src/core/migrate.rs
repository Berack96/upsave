//! Chain of migrations on dynamic values, applied on load.

use std::cell::Cell;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use super::container::{decode_payload, encode_payload, encode_text, is_save};
#[cfg(feature = "encrypt")]
use super::container::{decode_payload_encrypted, encode_payload_encrypted, serialize};
use super::json::{Typed, decode_json};
use super::value::encode_value_checked;
#[cfg(feature = "encrypt")]
use crate::KeyRing;
use crate::{
    Compression, Error, Format, Header, Limits, Loaded, Meta, Result, Schema, Value,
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

        let mut value = match header.format {
            Format::Json => decode_json(schema, payload, &options.limits)?,
            _ => decode_value_with(schema, payload, &options.limits)?,
        };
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

/// Encodes `value` with the schema of the latest version. Data over the default limits gives
/// `PayloadTooLarge`: it would not load.
pub fn encode_dynamic(
    value: &Value,
    meta: &Meta,
    compression: Compression,
    migrations: &Migrations,
) -> Result<Vec<u8>> {
    let limits = Limits::default();
    encode_dynamic_with(
        value,
        meta,
        Format::Binary,
        compression,
        migrations,
        &limits,
    )
}

/// `encode_dynamic` in `format`, only `Binary` or `Json`, with the limits `decode_dynamic` will
/// read the file with.
pub fn encode_dynamic_with(
    value: &Value,
    meta: &Meta,
    format: Format,
    compression: Compression,
    migrations: &Migrations,
    limits: &Limits,
) -> Result<Vec<u8>> {
    let (header, schema) = latest_header(format, compression, migrations)?;
    match format {
        Format::Json => {
            let budget = Cell::new(limits.max_payload);
            let too_large = Cell::new(false);
            let typed = Typed::root(schema, value, &budget, &too_large);
            encode_text(&typed, meta, &header, limits, usize::MAX)
                .map_err(|e| dynamic_json_error(schema, value, limits, &too_large, e))
        }
        _ => {
            let payload = encode_value_checked(schema, value, limits.max_payload)?;
            encode_payload(&payload, meta, &header, limits)
        }
    }
}

/// `encode_dynamic_with` with the payload encrypted by the current key of `keys`.
#[cfg(feature = "encrypt")]
pub fn encode_dynamic_encrypted(
    value: &Value,
    meta: &Meta,
    format: Format,
    compression: Compression,
    migrations: &Migrations,
    keys: &KeyRing,
    limits: &Limits,
) -> Result<Vec<u8>> {
    let (header, schema) = latest_header(format, compression, migrations)?;
    match format {
        Format::Json => {
            let budget = Cell::new(limits.max_payload);
            let too_large = Cell::new(false);
            let typed = Typed::root(schema, value, &budget, &too_large);
            let payload = serialize(format, &typed)
                .map_err(|e| dynamic_json_error(schema, value, limits, &too_large, e))?;
            encode_payload_encrypted(&payload, meta, &header, keys, limits)
        }
        _ => {
            let payload = encode_value_checked(schema, value, limits.max_payload)?;
            encode_payload_encrypted(&payload, meta, &header, keys, limits)
        }
    }
}

fn dynamic_json_error(
    schema: &Schema,
    value: &Value,
    limits: &Limits,
    too_large: &Cell<bool>,
    error: Error,
) -> Error {
    if too_large.get() {
        return Error::PayloadTooLarge {
            limit: limits.max_payload,
        };
    }
    if matches!(error, Error::Encode(_))
        && let Err(detailed) = encode_value(schema, value)
    {
        return detailed;
    }
    error
}

/// Header and latest schema of `migrations` for a dynamic save in `format`.
fn latest_header(
    format: Format,
    compression: Compression,
    migrations: &Migrations,
) -> Result<(Header, &Schema)> {
    if !matches!(format, Format::Binary | Format::Json) {
        return Err(Error::UnsupportedContainer);
    }
    let latest = migrations.latest();
    let schema = migrations
        .schema(latest)
        .expect("a chain has its latest version");
    let header = Header {
        format,
        compression,
        schema_version: latest,
        schema_hash: schema.hash(),
    };
    Ok((header, schema))
}

/// Decodes a file of any known version and brings its value to the latest one.
/// The header returned is the one of the file, with the version it was written with.
pub fn decode_dynamic(
    bytes: &[u8],
    migrations: &Migrations,
    options: &LoadOptions,
) -> Result<Loaded<Value>> {
    migrate_payload(decode_payload(bytes, &options.limits)?, migrations, options)
}

/// `decode_dynamic` that also reads the files encrypted with one of `keys`.
#[cfg(feature = "encrypt")]
pub fn decode_dynamic_encrypted(
    bytes: &[u8],
    migrations: &Migrations,
    options: &LoadOptions,
    keys: &KeyRing,
) -> Result<Loaded<Value>> {
    let decoded = decode_payload_encrypted(bytes, keys, &options.limits)?;
    migrate_payload(decoded, migrations, options)
}

fn migrate_payload(
    (header, meta, payload): (Header, Meta, Vec<u8>),
    migrations: &Migrations,
    options: &LoadOptions,
) -> Result<Loaded<Value>> {
    if !matches!(header.format, Format::Binary | Format::Json) {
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
    load_with(
        path.as_ref(),
        migrations.latest(),
        options.rewrite,
        |bytes| decode_dynamic(bytes, migrations, options),
        |l| rewritten(l, migrations, options),
    )
}

/// The file of `loaded` at the latest version, with the format and compression it had.
fn rewritten(
    loaded: &Loaded<Value>,
    migrations: &Migrations,
    options: &LoadOptions,
) -> Result<Vec<u8>> {
    let (header, limits) = (&loaded.header, &options.limits);
    encode_dynamic_with(
        &loaded.value,
        &loaded.meta,
        header.format,
        header.compression,
        migrations,
        limits,
    )
}

/// `load_dynamic` that also reads the files encrypted with one of `keys`; `rewrite` encrypts the
/// file by the current key, even if it was not encrypted.
#[cfg(feature = "encrypt")]
pub fn load_dynamic_encrypted(
    path: impl AsRef<Path>,
    migrations: &Migrations,
    options: &LoadOptions,
    keys: &KeyRing,
) -> Result<Loaded<Value>> {
    load_with(
        path.as_ref(),
        migrations.latest(),
        options.rewrite,
        |bytes| decode_dynamic_encrypted(bytes, migrations, options, keys),
        |l| rewritten_encrypted(l, migrations, options, keys),
    )
}

/// `rewritten`, encrypted by the current key of `keys`.
#[cfg(feature = "encrypt")]
fn rewritten_encrypted(
    loaded: &Loaded<Value>,
    migrations: &Migrations,
    options: &LoadOptions,
    keys: &KeyRing,
) -> Result<Vec<u8>> {
    let (header, limits) = (&loaded.header, &options.limits);
    encode_dynamic_encrypted(
        &loaded.value,
        &loaded.meta,
        header.format,
        header.compression,
        migrations,
        keys,
        limits,
    )
}

fn load_with(
    path: &Path,
    latest: u16,
    rewrite: bool,
    decode: impl Fn(&[u8]) -> Result<Loaded<Value>>,
    encode: impl Fn(&Loaded<Value>) -> Result<Vec<u8>>,
) -> Result<Loaded<Value>> {
    let bytes = fs::read(path)?;
    let loaded = decode(&bytes)?;
    let version = loaded.header.schema_version;
    if version < latest {
        // Before any write: it can fail, and then the files stay as they were.
        let rewritten = rewrite.then(|| encode(&loaded)).transpose()?;
        write_atomic(version_backup_path(path, version), &bytes)?;
        if let Some(rewritten) = rewritten {
            write_atomic(path, &rewritten)?;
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
/// backup of its version; backups (`.bak…`) and files that are not binary or JSON saves are
/// skipped. A dry run decodes, migrates and encodes in memory only.
pub fn migrate_folder(
    dir: impl AsRef<Path>,
    migrations: &Migrations,
    options: &LoadOptions,
    dry_run: bool,
) -> Result<FolderReport> {
    let rewrite = LoadOptions {
        rewrite: true,
        ..*options
    };
    migrate_folder_with(
        dir.as_ref(),
        migrations.latest(),
        &options.limits,
        |path, bytes| match dry_run {
            true => {
                let loaded = decode_dynamic(bytes, migrations, options)?;
                if loaded.header.schema_version < migrations.latest() {
                    rewritten(&loaded, migrations, options)?;
                }
                Ok(loaded)
            }
            false => load_dynamic(path, migrations, &rewrite),
        },
    )
}

/// `migrate_folder` that also reads the files encrypted with one of `keys`; the migrated files are
/// encrypted by the current key.
#[cfg(feature = "encrypt")]
pub fn migrate_folder_encrypted(
    dir: impl AsRef<Path>,
    migrations: &Migrations,
    options: &LoadOptions,
    dry_run: bool,
    keys: &KeyRing,
) -> Result<FolderReport> {
    let rewrite = LoadOptions {
        rewrite: true,
        ..*options
    };
    migrate_folder_with(
        dir.as_ref(),
        migrations.latest(),
        &options.limits,
        |path, bytes| match dry_run {
            true => {
                let loaded = decode_dynamic_encrypted(bytes, migrations, options, keys)?;
                if loaded.header.schema_version < migrations.latest() {
                    rewritten_encrypted(&loaded, migrations, options, keys)?;
                }
                Ok(loaded)
            }
            false => load_dynamic_encrypted(path, migrations, &rewrite, keys),
        },
    )
}

fn migrate_folder_with(
    dir: &Path,
    latest: u16,
    limits: &Limits,
    load: impl Fn(&Path, &[u8]) -> Result<Loaded<Value>>,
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
        latest,
        migrated: Vec::new(),
        up_to_date: Vec::new(),
        failed: Vec::new(),
    };
    for path in paths {
        let bytes = match fs::read(&path) {
            Ok(bytes) if !is_save(&bytes, limits) => continue,
            Ok(bytes) => bytes,
            Err(e) => {
                report.failed.push((path, e.into()));
                continue;
            }
        };
        match load(&path, &bytes) {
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
