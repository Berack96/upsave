use std::fs;
use std::path::PathBuf;

use serde::Deserialize;
use upsave::{
    Error, LoadOptions, Migration, Migrations, Schema, Value, decode_dynamic, encode_dynamic,
    load_saveable, version_backup_path,
};
use upsave_derive::Saveable;

fn golden(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/golden")
        .join(path)
}

/// The chain of the golden migrations, written in Rust on frozen types.
fn frozen() -> Migrations {
    upsave_derive::include_migrations!("../../tests/golden/migrations").unwrap()
}

/// The same chain on dynamic values.
fn dynamic() -> Migrations {
    let names = ["0001_init", "0002_add_inventory", "0003_drop_legacy"];
    let step = |version: u16, destructive, migrate| {
        let dir = names[version as usize - 1];
        let json = fs::read_to_string(golden(&format!("migrations/{dir}/schema.json"))).unwrap();
        Migration {
            version,
            name: dir[5..].to_string(),
            schema: Schema::from_json(&json).unwrap(),
            destructive,
            migrate,
        }
    };
    let edit = |f: fn(&mut std::collections::BTreeMap<String, Value>)| -> upsave::MigrateFn {
        Box::new(move |value| match value {
            Value::Struct(mut fields) => {
                f(&mut fields);
                Ok(Value::Struct(fields))
            }
            other => Err(format!("{other:?}")),
        })
    };
    Migrations::new(vec![
        step(1, false, None),
        step(
            2,
            false,
            Some(edit(|p| {
                p.insert("inventory".into(), Value::List(vec![]));
            })),
        ),
        step(
            3,
            true,
            Some(edit(|p| {
                p.remove("legacy_score");
            })),
        ),
    ])
    .unwrap()
}

fn allow() -> LoadOptions {
    LoadOptions {
        allow_destructive: true,
        ..LoadOptions::default()
    }
}

#[test]
fn the_folder_is_the_chain_of_its_migrations() {
    let migrations = frozen();
    assert_eq!(migrations.latest(), 3);
    assert_eq!(migrations.schema(3), dynamic().schema(3));
}

#[test]
fn golden_v1_file_loads_as_v3_like_the_schema_driven_codec() {
    let bytes = fs::read(golden("v1-player.sav")).unwrap();
    let write_back = |migrations: &Migrations| {
        let loaded = decode_dynamic(&bytes, migrations, &allow()).unwrap();
        let compression = loaded.header.compression;
        encode_dynamic(&loaded.value, &loaded.meta, compression, migrations).unwrap()
    };
    assert_eq!(write_back(&frozen()), write_back(&dynamic()));
}

#[test]
fn a_destructive_rust_migration_needs_the_flag() {
    let bytes = fs::read(golden("v1-player.sav")).unwrap();
    match decode_dynamic(&bytes, &frozen(), &LoadOptions::default()) {
        Err(Error::DestructiveMigrationBlocked { migrations }) => {
            assert_eq!(migrations, vec![(3, "drop_legacy".to_string())]);
        }
        other => panic!("{other:?}"),
    }
}

#[derive(Saveable, Deserialize, Debug, PartialEq)]
struct Player {
    name: String,
    hp: i32,
    inventory: Vec<u32>,
}

#[test]
fn a_typed_load_migrates_and_keeps_the_v1_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot1.sav");
    fs::copy(golden("v1-player.sav"), &path).unwrap();

    let loaded = load_saveable::<Player>(&path, &frozen(), &allow()).unwrap();
    let expected = Player {
        name: "Ada".into(),
        hp: 30,
        inventory: vec![],
    };
    assert_eq!(loaded.value, expected);
    assert_eq!(
        fs::read(version_backup_path(&path, 1)).unwrap(),
        fs::read(golden("v1-player.sav")).unwrap()
    );
}
