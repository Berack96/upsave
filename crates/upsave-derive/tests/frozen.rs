use std::collections::BTreeMap;

use upsave::{Frozen, Saveable, Value, decode_value, encode_value};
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
