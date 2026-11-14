use std::collections::BTreeMap;

use upsave_core::{
    Frozen, LoadOptions, Meta, Migration, Migrations, Schema, Value, decode_dynamic,
    encode_dynamic, migrate_frozen,
};

#[test]
fn primitives_and_containers_go_through_values() {
    let map: BTreeMap<String, Vec<Option<i8>>> = [("a".to_string(), vec![Some(-1), None])].into();
    assert_eq!(
        map.clone().into_value(),
        Value::Map(vec![(
            Value::String("a".into()),
            Value::List(vec![Value::Int(-1), Value::Null])
        )])
    );
    assert_eq!(BTreeMap::from_value(map.clone().into_value()), Ok(map));
    assert_eq!(u64::MAX.into_value(), Value::UInt(u64::MAX));
    assert_eq!(1.5f32.into_value(), Value::Float(1.5));
    assert_eq!(f32::from_value(Value::Float(1.5)), Ok(1.5));
    assert_eq!(bool::from_value(Value::Bool(true)), Ok(true));
    assert_eq!(
        i64::from_value(Value::UInt(7)),
        Ok(7),
        "any integer in range"
    );
}

#[test]
fn a_value_of_another_type_is_rejected() {
    assert!(u8::from_value(Value::Int(256)).is_err());
    assert!(u8::from_value(Value::Int(-1)).is_err());
    assert!(String::from_value(Value::Int(1)).is_err());
    assert!(Vec::<u8>::from_value(Value::Null).is_err());
}

fn schema(root: &str) -> Schema {
    Schema::from_json(&format!(r#"{{"root":{root},"types":{{}}}}"#)).unwrap()
}

fn widen(old: Vec<u16>) -> Vec<Option<u32>> {
    old.into_iter().map(|n| Some(n as u32 * 2)).collect()
}

#[test]
fn a_typed_function_migrates_a_value() {
    let migration = |version, schema, migrate| Migration {
        version,
        name: "step".into(),
        schema,
        destructive: false,
        migrate,
    };
    let v1 = Migrations::new(vec![migration(1, schema(r#"{"list":"u16"}"#), None)]).unwrap();
    let both = Migrations::new(vec![
        migration(1, schema(r#"{"list":"u16"}"#), None),
        migration(
            2,
            schema(r#"{"list":{"option":"u32"}}"#),
            Some(migrate_frozen(widen)),
        ),
    ])
    .unwrap();

    let old = vec![1u16, 2].into_value();
    let bytes = encode_dynamic(&old, &Meta::default(), Default::default(), &v1).unwrap();
    let loaded = decode_dynamic(&bytes, &both, &LoadOptions::default()).unwrap();
    assert_eq!(
        Vec::<Option<u32>>::from_value(loaded.value),
        Ok(vec![Some(2), Some(4)])
    );
}
