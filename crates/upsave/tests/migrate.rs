use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use upsave::{
    Compression, Error, Format, Header, Limits, LoadOptions, Meta, Migration, Migrations, Schema,
    Value, decode, decode_dynamic, encode, encode_dynamic, encode_dynamic_with, load_dynamic,
    migrate_folder, version_backup_path,
};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct PlayerV1 {
    name: String,
    hp: i32,
    legacy_score: u32,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct PlayerV2 {
    name: String,
    hp: i32,
    legacy_score: u32,
    inventory: Vec<u32>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct PlayerV3 {
    name: String,
    hp: i32,
    inventory: Vec<u32>,
}

fn golden(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/golden")
        .join(name)
}

const NAMES: [&str; 3] = ["0001_init", "0002_add_inventory", "0003_drop_legacy"];

fn snapshot(version: u16) -> Schema {
    let dir = NAMES[version as usize - 1];
    let json = fs::read_to_string(golden(&format!("migrations/{dir}/schema.json"))).unwrap();
    Schema::from_json(&json).unwrap()
}

fn fields(value: Value) -> BTreeMap<String, Value> {
    match value {
        Value::Struct(fields) => fields,
        other => panic!("not a struct: {other:?}"),
    }
}

fn add_inventory(old: Value) -> Result<Value, String> {
    let mut player = fields(old);
    player.insert("inventory".into(), Value::List(vec![]));
    Ok(Value::Struct(player))
}

fn drop_legacy(old: Value) -> Result<Value, String> {
    let mut player = fields(old);
    player.remove("legacy_score");
    Ok(Value::Struct(player))
}

fn migration(version: u16) -> Migration {
    let (destructive, migrate): (bool, Option<upsave::MigrateFn>) = match version {
        1 => (false, None),
        2 => (false, Some(Box::new(add_inventory))),
        3 => (true, Some(Box::new(drop_legacy))),
        _ => unreachable!(),
    };
    Migration {
        version,
        name: NAMES[version as usize - 1][5..].to_string(),
        schema: snapshot(version),
        destructive,
        migrate,
    }
}

fn chain(versions: &[u16]) -> Migrations {
    Migrations::new(versions.iter().map(|&v| migration(v)).collect()).unwrap()
}

fn meta() -> Meta {
    Meta {
        slot_name: "Slot 1".into(),
        ..Meta::default()
    }
}

fn header(version: u16, schema: &Schema) -> Header {
    Header {
        compression: Compression::Fast,
        schema_version: version,
        schema_hash: schema.hash(),
        ..Header::default()
    }
}

/// A file of version 1, written with the typed codec.
fn v1_file() -> Vec<u8> {
    let player = PlayerV1 {
        name: "Ada".into(),
        hp: 30,
        legacy_score: 999,
    };
    encode(&player, &meta(), &header(1, &snapshot(1))).unwrap()
}

fn v3_value() -> Value {
    Value::Struct(
        [
            ("name".to_string(), Value::String("Ada".into())),
            ("hp".to_string(), Value::Int(30)),
            ("inventory".to_string(), Value::List(vec![])),
        ]
        .into(),
    )
}

fn allow() -> LoadOptions {
    LoadOptions {
        allow_destructive: true,
        ..LoadOptions::default()
    }
}

#[test]
fn a_valid_chain_knows_its_versions() {
    let migrations = chain(&[1, 2, 3]);
    assert_eq!(migrations.latest(), 3);
    assert_eq!(migrations.schema(2), Some(&snapshot(2)));
    assert_eq!(migrations.schema(0), None);
    assert_eq!(migrations.schema(4), None);
    assert_eq!(chain(&[3, 1, 2]).latest(), 3, "any order");
}

fn assert_chain_error(list: Vec<Migration>, expected: impl Fn(&Error) -> bool, why: &str) {
    match Migrations::new(list) {
        Err(e) if expected(&e) => {}
        Err(e) => panic!("{why}: {e:?}"),
        Ok(_) => panic!("{why}: accepted"),
    }
}

#[test]
fn an_incomplete_chain_is_rejected() {
    let missing = |version: u16| move |e: &Error| matches!(e, Error::MissingMigration { version: v } if *v == version);
    assert_chain_error(vec![], missing(1), "empty");
    assert_chain_error(vec![migration(2), migration(3)], missing(1), "no version 1");
    assert_chain_error(vec![migration(1), migration(3)], missing(2), "gap");

    let mut no_function = migration(2);
    no_function.migrate = None;
    assert_chain_error(vec![migration(1), no_function], missing(2), "no conversion");
}

#[test]
fn a_repeated_version_is_rejected() {
    assert_chain_error(
        vec![migration(1), migration(2), migration(2)],
        |e| matches!(e, Error::DuplicateMigration { version: 2 }),
        "duplicate",
    );
}

#[test]
fn an_invalid_snapshot_is_rejected() {
    let mut broken = migration(2);
    broken.schema.root = upsave::Type::Ref("Missing".into());
    assert_chain_error(
        vec![migration(1), broken],
        |e| matches!(e, Error::InvalidSchema(_)),
        "invalid schema",
    );
}

#[test]
fn encode_dynamic_writes_the_latest_version_like_the_typed_codec() {
    let bytes =
        encode_dynamic(&v3_value(), &meta(), Compression::Fast, &chain(&[1, 2, 3])).unwrap();
    let typed = PlayerV3 {
        name: "Ada".into(),
        hp: 30,
        inventory: vec![],
    };
    assert_eq!(
        bytes,
        encode(&typed, &meta(), &header(3, &snapshot(3))).unwrap()
    );
}

#[test]
fn encode_dynamic_rejects_a_value_of_another_schema() {
    let result = encode_dynamic(&v3_value(), &meta(), Compression::Fast, &chain(&[1]));
    assert!(matches!(result, Err(Error::Encode(_))), "{result:?}");
}

#[test]
fn a_file_of_the_latest_version_is_not_migrated() {
    let migrations = chain(&[1, 2, 3]);
    let bytes = encode_dynamic(&v3_value(), &meta(), Compression::None, &migrations).unwrap();
    let loaded = decode_dynamic(&bytes, &migrations, &LoadOptions::default()).unwrap();
    assert_eq!(loaded.value, v3_value());
    assert_eq!(loaded.meta, meta());
    assert_eq!(loaded.header.schema_version, 3);
    assert_eq!(loaded.header.compression, Compression::None);
}

#[test]
fn golden_v1_file_loads_as_v3_through_two_migrations() {
    let bytes = fs::read(golden("v1-player.sav")).unwrap();
    let loaded = decode_dynamic(&bytes, &chain(&[1, 2, 3]), &allow()).unwrap();
    assert_eq!(loaded.value, v3_value());
    assert_eq!(loaded.meta, meta());
    assert_eq!(
        loaded.header.schema_version, 1,
        "the header of the file as read"
    );
}

#[test]
fn a_destructive_migration_needs_the_flag() {
    let result = decode_dynamic(&v1_file(), &chain(&[1, 2, 3]), &LoadOptions::default());
    match result {
        Err(Error::DestructiveMigrationBlocked { migrations }) => {
            assert_eq!(migrations, vec![(3, "drop_legacy".to_string())]);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_chain_without_destructive_steps_needs_no_flag() {
    let loaded = decode_dynamic(&v1_file(), &chain(&[1, 2]), &LoadOptions::default()).unwrap();
    let player = fields(loaded.value);
    assert_eq!(player["legacy_score"], Value::UInt(999));
    assert_eq!(player["inventory"], Value::List(vec![]));
}

#[test]
fn a_file_after_the_destructive_step_needs_no_flag() {
    let typed = PlayerV3 {
        name: "Ada".into(),
        hp: 30,
        inventory: vec![4],
    };
    let bytes = encode(&typed, &meta(), &header(3, &snapshot(3))).unwrap();
    decode_dynamic(&bytes, &chain(&[1, 2, 3]), &LoadOptions::default()).unwrap();
}

#[test]
fn a_file_of_a_newer_version_is_rejected() {
    // A schema the game does not know: the version is checked before the hash.
    let future = Schema::from_json(r#"{"root":"u8","types":{}}"#).unwrap();
    let bytes = encode(&7u8, &meta(), &header(4, &future)).unwrap();
    let result = decode_dynamic(&bytes, &chain(&[1, 2, 3]), &allow());
    assert!(
        matches!(
            result,
            Err(Error::FutureSchema {
                version: 4,
                latest: 3
            })
        ),
        "{result:?}"
    );
}

#[test]
fn a_file_of_version_zero_has_no_migration() {
    let bytes = encode(&7u8, &meta(), &header(0, &snapshot(1))).unwrap();
    let result = decode_dynamic(&bytes, &chain(&[1, 2, 3]), &allow());
    assert!(
        matches!(result, Err(Error::MissingMigration { version: 0 })),
        "{result:?}"
    );
}

#[test]
fn a_file_written_with_another_schema_is_rejected() {
    let typed = PlayerV2 {
        name: "Ada".into(),
        hp: 30,
        legacy_score: 1,
        inventory: vec![],
    };
    // Version 2 in the header, but the hash of the schema of version 1.
    let bytes = encode(&typed, &meta(), &header(2, &snapshot(1))).unwrap();
    let result = decode_dynamic(&bytes, &chain(&[1, 2, 3]), &allow());
    assert!(matches!(result, Err(Error::SchemaMismatch)), "{result:?}");
}

#[test]
fn a_failing_migration_reports_its_version() {
    let mut failing = migration(2);
    failing.migrate = Some(Box::new(|_| Err("boom".to_string())));
    let migrations = Migrations::new(vec![migration(1), failing, migration(3)]).unwrap();
    match decode_dynamic(&v1_file(), &migrations, &allow()) {
        Err(Error::MigrationFailed {
            version: 2,
            message,
        }) => assert!(message.contains("boom")),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_migration_returning_the_wrong_shape_is_rejected() {
    let mut wrong = migration(2);
    wrong.migrate = Some(Box::new(Ok));
    let migrations = Migrations::new(vec![migration(1), wrong, migration(3)]).unwrap();
    let result = decode_dynamic(&v1_file(), &migrations, &allow());
    assert!(
        matches!(result, Err(Error::MigrationFailed { version: 2, .. })),
        "{result:?}"
    );
}

#[test]
fn decode_dynamic_applies_the_limits() {
    let options = LoadOptions {
        limits: Limits { max_payload: 3 },
        ..allow()
    };
    let result = decode_dynamic(&v1_file(), &chain(&[1, 2, 3]), &options);
    assert!(
        matches!(result, Err(Error::PayloadTooLarge { limit: 3 })),
        "{result:?}"
    );
}

#[test]
fn version_backup_path_appends_the_version() {
    assert_eq!(
        version_backup_path(Path::new("saves/slot1.sav"), 1),
        Path::new("saves/slot1.sav.v1.bak")
    );
}

fn slot_with(bytes: &[u8]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot1.sav");
    fs::write(&path, bytes).unwrap();
    (dir, path)
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn load_dynamic_keeps_a_backup_of_the_old_version() {
    let (dir, path) = slot_with(&v1_file());
    let loaded = load_dynamic(&path, &chain(&[1, 2, 3]), &allow()).unwrap();
    assert_eq!(loaded.value, v3_value());
    assert_eq!(fs::read(version_backup_path(&path, 1)).unwrap(), v1_file());
    assert_eq!(fs::read(&path).unwrap(), v1_file(), "not rewritten");
    assert_eq!(names(dir.path()), ["slot1.sav", "slot1.sav.v1.bak"]);
}

#[test]
fn load_dynamic_rewrites_the_file_when_asked() {
    let (dir, path) = slot_with(&v1_file());
    let options = LoadOptions {
        rewrite: true,
        ..allow()
    };
    let migrations = chain(&[1, 2, 3]);
    load_dynamic(&path, &migrations, &options).unwrap();

    let rewritten = fs::read(&path).unwrap();
    let typed = decode::<PlayerV3>(&rewritten).unwrap();
    assert_eq!(
        typed.header,
        header(3, &snapshot(3)),
        "same compression, latest version"
    );
    assert_eq!(typed.meta, meta());
    let again = load_dynamic(&path, &migrations, &LoadOptions::default()).unwrap();
    assert_eq!(again.value, v3_value());
    assert_eq!(fs::read(version_backup_path(&path, 1)).unwrap(), v1_file());
    assert_eq!(names(dir.path()), ["slot1.sav", "slot1.sav.v1.bak"]);
}

#[test]
fn a_blocked_load_leaves_the_folder_as_it_is() {
    let (dir, path) = slot_with(&v1_file());
    let options = LoadOptions {
        rewrite: true,
        ..LoadOptions::default()
    };
    let result = load_dynamic(&path, &chain(&[1, 2, 3]), &options);
    assert!(matches!(
        result,
        Err(Error::DestructiveMigrationBlocked { .. })
    ));
    assert_eq!(fs::read(&path).unwrap(), v1_file());
    assert_eq!(names(dir.path()), ["slot1.sav"]);
}

#[test]
fn load_dynamic_of_the_latest_version_makes_no_backup() {
    let migrations = chain(&[1, 2, 3]);
    let bytes = encode_dynamic(&v3_value(), &meta(), Compression::Fast, &migrations).unwrap();
    let (dir, path) = slot_with(&bytes);
    let options = LoadOptions {
        rewrite: true,
        ..LoadOptions::default()
    };
    load_dynamic(&path, &migrations, &options).unwrap();
    assert_eq!(names(dir.path()), ["slot1.sav"]);
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

/// Writes the golden v1 file: only when the container format changes on purpose.
#[test]
#[ignore]
fn bless_golden_v1_player() {
    fs::write(golden("v1-player.sav"), v1_file()).unwrap();
}

#[test]
fn decode_dynamic_limits_the_memory_of_the_values() {
    let schema = Schema::from_json(r#"{"root":{"list":"bool"},"types":{}}"#).unwrap();
    let migrations = Migrations::new(vec![Migration {
        version: 1,
        name: "init".into(),
        schema: schema.clone(),
        destructive: false,
        migrate: None,
    }])
    .unwrap();
    // 10 MB of bools: within the default limit as bytes, far over it as values.
    let bytes = encode(&vec![true; 10_000_000], &meta(), &header(1, &schema)).unwrap();
    let result = decode_dynamic(&bytes, &migrations, &LoadOptions::default());
    assert!(
        matches!(result, Err(Error::PayloadTooLarge { limit }) if limit == upsave::DEFAULT_MAX_PAYLOAD),
        "{result:?}"
    );
}

/// A folder with a v1 save, a v3 save, a backup and a file that is not a save.
fn saves() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let v3 = encode_dynamic(&v3_value(), &meta(), Compression::Fast, &chain(&[1, 2, 3])).unwrap();
    fs::write(dir.path().join("a.sav"), v1_file()).unwrap();
    fs::write(dir.path().join("b.sav"), v3).unwrap();
    fs::write(dir.path().join("a.sav.bak1"), v1_file()).unwrap();
    fs::write(dir.path().join("notes.txt"), "not a save").unwrap();
    dir
}

#[test]
fn migrate_folder_in_a_dry_run_writes_nothing() {
    let dir = saves();
    let report = migrate_folder(dir.path(), &chain(&[1, 2, 3]), &allow(), true).unwrap();
    assert_eq!(report.migrated, [(dir.path().join("a.sav"), 1)]);
    assert_eq!(report.up_to_date, [dir.path().join("b.sav")]);
    assert!(report.failed.is_empty(), "notes.txt is not a save");
    assert_eq!(fs::read(dir.path().join("a.sav")).unwrap(), v1_file());
    assert_eq!(
        names(dir.path()),
        ["a.sav", "a.sav.bak1", "b.sav", "notes.txt"]
    );
    let text = report.to_string();
    assert!(text.contains("a.sav: version 1 -> 3"), "{text}");
}

#[test]
fn migrate_folder_rewrites_the_old_saves_with_a_backup() {
    let dir = saves();
    let migrations = chain(&[1, 2, 3]);
    migrate_folder(dir.path(), &migrations, &allow(), false).unwrap();
    assert_eq!(
        names(dir.path()),
        ["a.sav", "a.sav.bak1", "a.sav.v1.bak", "b.sav", "notes.txt"]
    );
    let migrated = fs::read(dir.path().join("a.sav")).unwrap();
    assert_eq!(
        decode::<PlayerV3>(&migrated).unwrap().header.schema_version,
        3
    );
    let again = migrate_folder(dir.path(), &migrations, &allow(), false).unwrap();
    assert!(again.migrated.is_empty());
}

#[test]
fn migrate_folder_reports_a_blocked_save() {
    let dir = saves();
    let options = LoadOptions::default();
    let report = migrate_folder(dir.path(), &chain(&[1, 2, 3]), &options, false).unwrap();
    assert!(report.migrated.is_empty());
    assert!(matches!(
        report.failed[0],
        (ref path, Error::DestructiveMigrationBlocked { .. }) if path.ends_with("a.sav")
    ));
    assert_eq!(fs::read(dir.path().join("a.sav")).unwrap(), v1_file());
}

/// The folder with one JSON save of version 1 in LZ4.
fn json_save() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.sav");
    let old = decode_dynamic(&v1_file(), &chain(&[1]), &allow()).unwrap();
    let (limits, fast) = (Limits::default(), Compression::Fast);
    let bytes = encode_dynamic_with(
        &old.value,
        &meta(),
        Format::Json,
        fast,
        &chain(&[1]),
        &limits,
    );
    fs::write(&path, bytes.unwrap()).unwrap();
    (dir, path)
}

#[test]
fn migrate_folder_skips_the_json_that_is_not_a_save() {
    let (dir, save) = json_save();
    let other = r#"{"plugins":{"upsave":{"enabled":true}},"names":["upsave"]}"#;
    fs::write(dir.path().join("plugins.json"), other).unwrap();
    let damaged = dir.path().join("b.sav");
    fs::write(&damaged, r#"{"upsave":{"container_version":2,"#).unwrap();
    let null = dir.path().join("c.sav");
    fs::write(&null, r#"{"upsave":null,"meta":{},"data":{}}"#).unwrap();
    let twice = dir.path().join("d.sav");
    fs::write(&twice, r#"{"upsave":{},"upsave":null}"#).unwrap();
    let report = migrate_folder(dir.path(), &chain(&[1, 2, 3]), &allow(), true).unwrap();
    assert_eq!(report.migrated, [(save, 1)]);
    let failed: Vec<_> = report.failed.iter().map(|(path, _)| path).collect();
    assert_eq!(failed, [&damaged, &null, &twice]);
}

/// Over the limit, what a compressed file holds is not known.
#[test]
fn migrate_folder_reads_a_compressed_file_up_to_the_given_limit() {
    let dir = tempfile::tempdir().unwrap();
    let mut lz4 = lz4_flex::frame::FrameEncoder::new(Vec::new());
    lz4.write_all(&[b' '; 1000]).unwrap();
    fs::write(dir.path().join("other.lz4"), lz4.finish().unwrap()).unwrap();
    let mut options = allow();
    let report = migrate_folder(dir.path(), &chain(&[1]), &options, true).unwrap();
    assert!(report.failed.is_empty(), "{report:?}");
    options.limits.max_payload = 100;
    let report = migrate_folder(dir.path(), &chain(&[1]), &options, true).unwrap();
    assert!(
        matches!(
            report.failed[..],
            [(_, Error::PayloadTooLarge { limit: 100 })]
        ),
        "{report:?}"
    );
}

#[test]
fn a_dry_run_reports_a_number_json_cannot_hold() {
    let schema = Schema::from_json(r#"{"root":"f64","types":{}}"#).unwrap();
    let migration = |version| Migration {
        version,
        name: "numbers".into(),
        schema: schema.clone(),
        destructive: false,
        migrate: (version > 1)
            .then(|| Box::new(|_| Ok(Value::Float(f64::INFINITY))) as upsave::MigrateFn),
    };
    let dir = tempfile::tempdir().unwrap();
    let old = Migrations::new(vec![migration(1)]).unwrap();
    let new = Migrations::new(vec![migration(1), migration(2)]).unwrap();
    let (json, none) = (Format::Json, Compression::None);
    let value = Value::Float(1.0);
    let bytes = encode_dynamic_with(&value, &meta(), json, none, &old, &Limits::default()).unwrap();
    let path = dir.path().join("a.sav");
    fs::write(&path, &bytes).unwrap();
    for dry_run in [true, false] {
        let report = migrate_folder(dir.path(), &new, &LoadOptions::default(), dry_run).unwrap();
        assert!(
            matches!(report.failed[..], [(_, Error::Encode(_))]),
            "dry run {dry_run}: {report:?}"
        );
    }
    assert_eq!(fs::read(&path).unwrap(), bytes);
}
