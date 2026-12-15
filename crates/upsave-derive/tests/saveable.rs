use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use upsave::{
    Compression, Error, LoadOptions, Meta, Migration, Migrations, Rename, Saveable, Schema, Value,
    decode_saveable, encode_saveable,
};
use upsave_derive::Saveable;

fn repo(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

fn snapshot(path: &str) -> Schema {
    Schema::from_json(&fs::read_to_string(repo(path)).unwrap()).unwrap()
}

/// The `PlayerData` of the GDScript tests, at version 2: GDScript `int` is `i64`.
#[derive(Saveable)]
#[allow(dead_code)]
struct PlayerData {
    name: String,
    hp: i64,
    legacy_score: i64,
    inventory: Vec<i64>,
}

#[test]
fn derived_schema_is_the_one_of_the_gdscript_description() {
    let gdscript = snapshot("tests/godot/upsave/migrations/0002_add_inventory/schema.json");
    assert_eq!(PlayerData::schema(), gdscript);
    assert_eq!(PlayerData::schema().hash(), gdscript.hash());
}

#[derive(Saveable)]
#[allow(dead_code)]
enum Pet {
    None,
    Cat { lives: u8 },
    Dog(String, Option<u16>),
}

#[derive(Saveable)]
#[allow(dead_code)]
struct Hero {
    name: String,
    pet: Option<Pet>,
    stats: BTreeMap<String, f32>,
    flags: Vec<bool>,
}

#[test]
fn derived_schema_of_nested_structs_and_enums() {
    let json = concat!(
        r#"{"root":{"ref":"Hero"},"types":{"#,
        r#""Hero":{"struct":["#,
        r#"{"name":"name","type":"string"},"#,
        r#"{"name":"pet","type":{"option":{"ref":"Pet"}}},"#,
        r#"{"name":"stats","type":{"map":["string","f32"]}},"#,
        r#"{"name":"flags","type":{"list":"bool"}}]},"#,
        r#""Pet":{"enum":["#,
        r#"{"name":"None","fields":[]},"#,
        r#"{"name":"Cat","fields":[{"name":"lives","type":"u8"}]},"#,
        r#"{"name":"Dog","fields":[{"name":"0","type":"string"},{"name":"1","type":{"option":"u16"}}]}"#,
        r#"]}}}"#
    );
    assert_eq!(Hero::schema().to_json(), json);
    assert_eq!(
        Hero::schema().hash(),
        Schema::from_json(json).unwrap().hash()
    );
}

#[derive(Saveable)]
#[allow(dead_code)]
struct Node {
    value: u32,
    children: Vec<Node>,
}

#[test]
fn derived_schema_of_a_recursive_type() {
    let json = r#"{"root":{"ref":"Node"},"types":{"Node":{"struct":[{"name":"value","type":"u32"},{"name":"children","type":{"list":{"ref":"Node"}}}]}}}"#;
    assert_eq!(Node::schema().to_json(), json);
}

mod player {
    #[derive(upsave_derive::Saveable)]
    #[allow(dead_code)]
    pub struct Stats {
        hp: u32,
    }
}

mod enemy {
    #[derive(upsave_derive::Saveable)]
    #[upsave(name = "EnemyStats")]
    #[allow(dead_code)]
    pub struct Stats {
        damage: f32,
    }
}

#[derive(Saveable)]
#[allow(dead_code)]
struct Fight {
    player: player::Stats,
    enemy: enemy::Stats,
}

#[test]
fn a_type_can_be_saved_under_another_name() {
    let json = r#"{"root":{"ref":"Fight"},"types":{"EnemyStats":{"struct":[{"name":"damage","type":"f32"}]},"Fight":{"struct":[{"name":"player","type":{"ref":"Stats"}},{"name":"enemy","type":{"ref":"EnemyStats"}}]},"Stats":{"struct":[{"name":"hp","type":"u32"}]}}}"#;
    assert_eq!(Fight::schema().to_json(), json);
}

#[derive(Saveable)]
#[allow(dead_code, non_camel_case_types)]
enum r#Kind {
    r#Item { r#type: u8 },
}

#[test]
fn raw_identifiers_are_saved_without_the_prefix() {
    let json = r#"{"root":{"ref":"Kind"},"types":{"Kind":{"enum":[{"name":"Item","fields":[{"name":"type","type":"u8"}]}]}}}"#;
    assert_eq!(Kind::schema().to_json(), json);
}

#[derive(Saveable)]
#[allow(dead_code)]
enum Weapon {
    Sword {
        #[upsave(renamed_from = "damage")]
        attack: u32,
    },
}

#[derive(Saveable)]
#[allow(dead_code)]
struct Knight {
    #[upsave(renamed_from = "hp")]
    health: i32,
    weapon: Weapon,
}

#[test]
fn renamed_from_is_listed_and_not_part_of_the_schema() {
    let rename = |at: &str, from: &str, to: &str| Rename {
        at: at.into(),
        from: from.into(),
        to: to.into(),
    };
    let mut renames = Knight::renames();
    renames.sort_by(|a, b| a.at.cmp(&b.at));
    assert_eq!(
        renames,
        [
            rename("Knight", "hp", "health"),
            rename("Weapon::Sword", "damage", "attack")
        ]
    );
    let json = Knight::schema().to_json();
    assert!(json.contains(r#""name":"health""#) && !json.contains("hp"));
}

/// The `Player` of the golden files, at version 3.
#[derive(Debug, PartialEq, Saveable, Serialize, Deserialize)]
struct Player {
    name: String,
    hp: i32,
    inventory: Vec<u32>,
}

fn golden_chain() -> Migrations {
    let names = ["0001_init", "0002_add_inventory", "0003_drop_legacy"];
    let steps: [Option<upsave::MigrateFn>; 3] = [
        None,
        Some(Box::new(|old| match old {
            Value::Struct(mut fields) => {
                fields.insert("inventory".into(), Value::List(vec![]));
                Ok(Value::Struct(fields))
            }
            _ => Err("not a struct".into()),
        })),
        Some(Box::new(|old| match old {
            Value::Struct(mut fields) => {
                fields.remove("legacy_score");
                Ok(Value::Struct(fields))
            }
            _ => Err("not a struct".into()),
        })),
    ];
    let list = names
        .into_iter()
        .zip(steps)
        .enumerate()
        .map(|(i, (name, migrate))| Migration {
            version: i as u16 + 1,
            name: name[5..].into(),
            schema: snapshot(&format!("tests/golden/migrations/{name}/schema.json")),
            destructive: i == 2,
            migrate,
        });
    Migrations::new(list.collect()).unwrap()
}

/// A chain of one version with `schema` as its snapshot.
fn single(schema: Schema) -> Migrations {
    Migrations::new(vec![Migration {
        version: 1,
        name: "init".into(),
        schema,
        destructive: false,
        migrate: None,
    }])
    .unwrap()
}

fn ada() -> Player {
    Player {
        name: "Ada".into(),
        hp: 30,
        inventory: vec![1, 2],
    }
}

fn allow() -> LoadOptions {
    LoadOptions {
        allow_destructive: true,
        ..LoadOptions::default()
    }
}

#[test]
fn typed_round_trip_at_the_latest_version() {
    let chain = golden_chain();
    let bytes = encode_saveable(&ada(), &Meta::default(), Compression::Fast, &chain).unwrap();
    let loaded = decode_saveable::<Player>(&bytes, &chain, &LoadOptions::default()).unwrap();
    assert_eq!(loaded.value, ada());
    assert_eq!(loaded.header.schema_version, 3);
    assert_eq!(loaded.header.schema_hash, Player::schema().hash());
}

#[test]
fn typed_load_migrates_an_old_file() {
    let bytes = fs::read(repo("tests/golden/v1-player.sav")).unwrap();
    let loaded = decode_saveable::<Player>(&bytes, &golden_chain(), &allow()).unwrap();
    assert_eq!(
        loaded.value,
        Player {
            name: "Ada".into(),
            hp: 30,
            inventory: vec![],
        }
    );
}

#[test]
fn a_file_written_with_another_schema_gives_schema_mismatch() {
    // Written as version 1 with the schema of `Player`, registered with another one.
    let unmigrated = single(Player::schema());
    let bytes = encode_saveable(&ada(), &Meta::default(), Compression::Fast, &unmigrated).unwrap();
    let registered = Migrations::new(vec![
        Migration {
            version: 1,
            name: "init".into(),
            schema: snapshot("tests/golden/migrations/0001_init/schema.json"),
            destructive: false,
            migrate: None,
        },
        Migration {
            version: 2,
            name: "player".into(),
            schema: Player::schema(),
            destructive: false,
            migrate: Some(Box::new(Ok)),
        },
    ])
    .unwrap();
    let result = decode_saveable::<Player>(&bytes, &registered, &allow());
    assert!(matches!(result, Err(Error::SchemaMismatch)));
}

#[test]
fn a_type_other_than_the_latest_snapshot_gives_schema_mismatch() {
    let chain = single(PlayerData::schema());
    let result = encode_saveable(&ada(), &Meta::default(), Compression::Fast, &chain);
    assert!(matches!(result, Err(Error::SchemaMismatch)));

    let bytes = encode_saveable(&ada(), &Meta::default(), Compression::Fast, &golden_chain());
    let result = decode_saveable::<Player>(&bytes.unwrap(), &chain, &LoadOptions::default());
    assert!(matches!(result, Err(Error::SchemaMismatch)));
}
