use serde::{Deserialize, Serialize};
use upsave::{
    Compression, LoadOptions, Meta, Migration, Migrations, Saveable, Schema, Value,
    decode_saveable, encode_dynamic, encode_saveable,
};
use upsave_derive::Saveable;

/// Types of another crate: no `Saveable`, and they cannot get one here.
mod foreign {
    #[derive(Debug, Clone, PartialEq)]
    pub struct Point {
        pub x: f32,
        pub y: f32,
    }

    #[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct Blob {
        pub tags: Vec<String>,
        pub seed: u64,
    }

    #[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct Reserved {
        pub score: u8,
        #[serde(skip_deserializing)]
        pub reserved: u8,
    }

    #[derive(serde::Serialize, serde::Deserialize)]
    pub struct Sparse {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub note: Option<String>,
        pub seed: u64,
    }
}

#[derive(Saveable, Serialize, Deserialize)]
#[upsave(remote = "foreign::Point")]
#[serde(remote = "foreign::Point")]
struct PointDef {
    x: f32,
    y: f32,
}

#[derive(Debug, PartialEq, Saveable, Serialize, Deserialize)]
struct Hero {
    #[upsave(with = "PointDef")]
    #[serde(with = "PointDef")]
    pos: foreign::Point,
    #[upsave(opaque)]
    #[serde(with = "upsave::opaque")]
    blob: foreign::Blob,
    dir: glam::Vec3,
}

fn hero() -> Hero {
    Hero {
        pos: foreign::Point { x: 1.0, y: 2.0 },
        blob: foreign::Blob {
            tags: vec!["a".into()],
            seed: 7,
        },
        dir: glam::Vec3::new(0.0, 1.0, 0.5),
    }
}

fn version(version: u16, schema: Schema, migrate: Option<upsave::MigrateFn>) -> Migration {
    Migration {
        version,
        name: format!("v{version}"),
        schema,
        destructive: false,
        migrate,
    }
}

#[test]
fn foreign_fields_are_described_in_the_schema() {
    let json = r#"{"root":{"ref":"Hero"},"types":{"Hero":{"struct":[{"name":"pos","type":{"ref":"Point"}},{"name":"blob","type":{"list":"u8"}},{"name":"dir","type":"vector3"}]},"Point":{"struct":[{"name":"x","type":"f32"},{"name":"y","type":"f32"}]}}}"#;
    assert_eq!(Hero::schema().to_json(), json);
}

#[test]
fn foreign_fields_round_trip() {
    let chain = Migrations::new(vec![version(1, Hero::schema(), None)]).unwrap();
    let bytes = encode_saveable(&hero(), &Meta::default(), Compression::Fast, &chain).unwrap();
    let loaded = decode_saveable::<Hero>(&bytes, &chain, &LoadOptions::default()).unwrap();
    assert_eq!(loaded.value, hero());
}

#[test]
fn opaque_content_that_does_not_load_is_not_written() {
    #[derive(Saveable, Serialize, Deserialize)]
    struct Holder {
        #[upsave(opaque)]
        #[serde(with = "upsave::opaque")]
        sparse: foreign::Sparse,
    }
    let chain = Migrations::new(vec![version(1, Holder::schema(), None)]).unwrap();
    let encode = |note| {
        let sparse = foreign::Sparse { note, seed: 7 };
        encode_saveable(
            &Holder { sparse },
            &Meta::default(),
            Compression::Fast,
            &chain,
        )
    };
    assert!(encode(Some("a".into())).is_ok());
    assert!(matches!(encode(None), Err(upsave::Error::Encode(_))));
}

#[test]
fn opaque_content_with_a_field_not_read_back_is_written() {
    #[derive(Saveable, Serialize, Deserialize)]
    struct Keeper {
        #[upsave(opaque)]
        #[serde(with = "upsave::opaque")]
        content: foreign::Reserved,
    }
    let chain = Migrations::new(vec![version(1, Keeper::schema(), None)]).unwrap();
    let content = foreign::Reserved {
        score: 7,
        reserved: 0,
    };
    let keeper = Keeper { content };
    let bytes = encode_saveable(&keeper, &Meta::default(), Compression::Fast, &chain).unwrap();
    let loaded = decode_saveable::<Keeper>(&bytes, &chain, &LoadOptions::default()).unwrap();
    assert_eq!(loaded.value.content, keeper.content);
}

#[test]
fn a_migration_changes_a_field_inside_the_remote_mirror() {
    let mut old = Hero::schema();
    let upsave::TypeDef::Struct(fields) = old.types.get_mut("Point").unwrap() else {
        panic!("Point is a struct");
    };
    fields.retain(|f| f.name == "x");
    let add_y: upsave::MigrateFn = Box::new(|old| {
        let Value::Struct(mut hero) = old else {
            return Err("not a struct".into());
        };
        let Some(Value::Struct(pos)) = hero.get_mut("pos") else {
            return Err("no pos".into());
        };
        pos.insert("y".into(), Value::Float(2.0));
        Ok(Value::Struct(hero))
    });
    let v1 = Migrations::new(vec![version(1, old.clone(), None)]).unwrap();
    let chain = Migrations::new(vec![
        version(1, old, None),
        version(2, Hero::schema(), Some(add_y)),
    ])
    .unwrap();

    let bytes = encode_saveable(&hero(), &Meta::default(), Compression::Fast, &chain).unwrap();
    let mut value = upsave::decode_dynamic(&bytes, &chain, &LoadOptions::default())
        .unwrap()
        .value;
    let Value::Struct(fields) = &mut value else {
        panic!("a struct");
    };
    let Some(Value::Struct(pos)) = fields.get_mut("pos") else {
        panic!("pos");
    };
    pos.remove("y");
    let bytes = encode_dynamic(&value, &Meta::default(), Compression::Fast, &v1).unwrap();

    let loaded = decode_saveable::<Hero>(&bytes, &chain, &LoadOptions::default()).unwrap();
    assert_eq!(loaded.value, hero());
}

#[test]
fn a_glam_vector_is_the_vector3_of_the_dynamic_codec() {
    let chain = Migrations::new(vec![version(1, Hero::schema(), None)]).unwrap();
    let bytes = encode_saveable(&hero(), &Meta::default(), Compression::Fast, &chain).unwrap();
    let value = upsave::decode_dynamic(&bytes, &chain, &LoadOptions::default())
        .unwrap()
        .value;
    let Value::Struct(fields) = value else {
        panic!("a struct");
    };
    let floats = [0.0, 1.0, 0.5].map(Value::Float).to_vec();
    assert_eq!(fields["dir"], Value::List(floats));
}
