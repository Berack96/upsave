use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use upsave::{
    Compression, Format, Frozen, Header, Limits, LoadOptions, Meta, Migration, Migrations,
    Saveable, Value, decode, decode_dynamic, decode_value, encode, encode_dynamic_with,
    encode_value,
};
use upsave_derive::{Frozen, Saveable};

#[derive(Frozen, Saveable, Debug, Clone, PartialEq)]
enum Pet {
    None,
    Cat { lives: u8 },
    Dog(String, Option<u16>),
}

#[derive(Frozen, Saveable, Debug, Clone, PartialEq)]
struct Pos(f32, f32);

#[derive(Frozen, Saveable, Debug, Clone, PartialEq)]
struct Hero {
    r#type: String,
    pets: Vec<Pet>,
    pos: Pos,
    stats: BTreeMap<String, i64>,
}

fn hero() -> Hero {
    Hero {
        r#type: "knight".into(),
        pets: vec![
            Pet::None,
            Pet::Cat { lives: 9 },
            Pet::Dog("Rex".into(), None),
        ],
        pos: Pos(1.0, -2.5),
        stats: [("str".to_string(), 3)].into(),
    }
}

#[test]
fn a_frozen_struct_is_a_value_of_its_schema() {
    let value = hero().into_value();
    let schema = Hero::schema();
    let decoded = decode_value(&schema, &encode_value(&schema, &value).unwrap()).unwrap();
    assert_eq!(decoded, value);
    assert_eq!(Hero::from_value(decoded), Ok(hero()));
}

#[test]
fn fields_and_variants_are_named_as_in_the_schema() {
    let fields = |pairs: &[(&str, Value)]| -> BTreeMap<String, Value> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect()
    };
    assert_eq!(
        Pet::Dog("Rex".into(), Some(2)).into_value(),
        Value::Enum {
            variant: "Dog".into(),
            fields: fields(&[("0", Value::String("Rex".into())), ("1", Value::UInt(2))]),
        }
    );
    assert_eq!(
        Pos(1.0, 2.0).into_value(),
        Value::Struct(fields(&[
            ("0", Value::Float(1.0)),
            ("1", Value::Float(2.0))
        ]))
    );
    let Value::Struct(hero) = hero().into_value() else {
        panic!("not a struct")
    };
    assert!(hero.contains_key("type"), "raw identifiers without r#");
}

#[test]
fn a_value_of_another_shape_is_rejected() {
    let unknown = Value::Enum {
        variant: "Fish".into(),
        fields: BTreeMap::new(),
    };
    assert!(Pet::from_value(unknown).is_err());
    assert!(Pos::from_value(Value::Struct(BTreeMap::new())).is_err());
    assert!(Hero::from_value(Value::Null).is_err());
}

#[derive(Frozen, Saveable, Serialize, Deserialize, Debug, Clone, PartialEq)]
enum Item {
    Empty,
    Coins(u64),
    Named(String, Option<f32>),
    Placed { at: Cell, scale: f64 },
}

#[derive(Frozen, Saveable, Serialize, Deserialize, Debug, Clone, PartialEq)]
struct Cell(i32, i32);

#[derive(Frozen, Saveable, Serialize, Deserialize, Debug, Clone, PartialEq)]
struct Id(u8);

#[derive(Frozen, Saveable, Serialize, Deserialize, Debug, Clone, PartialEq)]
struct Bag {
    id: Id,
    items: Vec<Item>,
    weights: BTreeMap<i32, f32>,
    seen: BTreeMap<bool, Option<Cell>>,
}

#[test]
fn a_dynamic_json_file_is_the_one_of_the_typed_codec() {
    let bag = Bag {
        id: Id(200),
        items: vec![
            Item::Empty,
            Item::Coins(u64::MAX),
            Item::Named("a \"b\"\n".into(), Some(0.1)),
            Item::Named(String::new(), None),
            Item::Placed {
                at: Cell(-1, i32::MIN),
                scale: 5.0,
            },
        ],
        weights: [(10, 0.3), (-2, 1e-7)].into(),
        seen: [(true, Some(Cell(1, 2))), (false, None)].into(),
    };
    let schema = Bag::schema();
    let chain = Migrations::new(vec![Migration {
        version: 1,
        name: "init".into(),
        schema: schema.clone(),
        destructive: false,
        migrate: None,
    }])
    .unwrap();
    let (format, compression) = (Format::Json, Compression::None);
    let header = Header {
        format,
        compression,
        schema_version: 1,
        schema_hash: schema.hash(),
    };
    let value = bag.clone().into_value();
    let (meta, limits) = (Meta::default(), Limits::default());
    let bytes = encode_dynamic_with(&value, &meta, format, compression, &chain, &limits).unwrap();
    assert_eq!(bytes, encode(&bag, &Meta::default(), &header).unwrap());
    assert_eq!(decode::<Bag>(&bytes).unwrap().value, bag);
    let loaded = decode_dynamic(&bytes, &chain, &LoadOptions::default()).unwrap();
    assert_eq!(loaded.value, value);
}
