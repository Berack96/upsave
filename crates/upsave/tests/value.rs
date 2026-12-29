use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use upsave::{
    Compression, Error, Format, Limits, LoadOptions, Meta, Migration, Migrations, Schema, Value,
    decode_dynamic, decode_value, encode_dynamic_with, encode_value, replace_meta, verify,
};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct All {
    b: bool,
    u8_: u8,
    u16_: u16,
    u32_: u32,
    u64_: u64,
    i8_: i8,
    i16_: i16,
    i32_: i32,
    i64_: i64,
    f32_: f32,
    f64_: f64,
    s: String,
    some: Option<u32>,
    none: Option<u32>,
    list: Vec<i16>,
    map: BTreeMap<String, u8>,
    int_map: BTreeMap<i32, bool>,
    pets: Vec<Pet>,
    inner: Inner,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
enum Pet {
    None,
    Cat { lives: u8 },
    Named(String),
    Pair(u8, i8),
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Inner {
    x: i64,
}

const SCHEMA: &str = r#"{"root":{"ref":"All"},"types":{
    "All":{"struct":[
        {"name":"b","type":"bool"},
        {"name":"u8_","type":"u8"},
        {"name":"u16_","type":"u16"},
        {"name":"u32_","type":"u32"},
        {"name":"u64_","type":"u64"},
        {"name":"i8_","type":"i8"},
        {"name":"i16_","type":"i16"},
        {"name":"i32_","type":"i32"},
        {"name":"i64_","type":"i64"},
        {"name":"f32_","type":"f32"},
        {"name":"f64_","type":"f64"},
        {"name":"s","type":"string"},
        {"name":"some","type":{"option":"u32"}},
        {"name":"none","type":{"option":"u32"}},
        {"name":"list","type":{"list":"i16"}},
        {"name":"map","type":{"map":["string","u8"]}},
        {"name":"int_map","type":{"map":["i32","bool"]}},
        {"name":"pets","type":{"list":{"ref":"Pet"}}},
        {"name":"inner","type":{"ref":"Inner"}}
    ]},
    "Pet":{"enum":[
        {"name":"None","fields":[]},
        {"name":"Cat","fields":[{"name":"lives","type":"u8"}]},
        {"name":"Named","fields":[{"name":"0","type":"string"}]},
        {"name":"Pair","fields":[{"name":"0","type":"u8"},{"name":"1","type":"i8"}]}
    ]},
    "Inner":{"struct":[{"name":"x","type":"i64"}]}
}}"#;

fn schema() -> Schema {
    Schema::from_json(SCHEMA).unwrap()
}

fn rust() -> All {
    All {
        b: true,
        u8_: 255,
        u16_: u16::MAX,
        u32_: 300,
        u64_: u64::MAX,
        i8_: i8::MIN,
        i16_: -1,
        i32_: -70_000,
        i64_: i64::MIN,
        f32_: 1.5,
        f64_: -0.1,
        s: "héllo ✓".into(),
        some: Some(7),
        none: None,
        list: vec![-300, 0, 300],
        map: [("b".to_string(), 2), ("a".to_string(), 1)].into(),
        int_map: [(3, false), (-5, true)].into(),
        pets: vec![
            Pet::None,
            Pet::Cat { lives: 9 },
            Pet::Named("Rex".into()),
            Pet::Pair(1, -1),
        ],
        inner: Inner { x: 42 },
    }
}

fn fields<const N: usize>(entries: [(&str, Value); N]) -> BTreeMap<String, Value> {
    entries
        .into_iter()
        .map(|(name, value)| (name.to_string(), value))
        .collect()
}

fn pet(variant: &str, entries: Vec<(&str, Value)>) -> Value {
    Value::Enum {
        variant: variant.into(),
        fields: entries
            .into_iter()
            .map(|(name, value)| (name.to_string(), value))
            .collect(),
    }
}

/// `rust()` as a dynamic value, with the maps in the order of their keys.
fn dynamic() -> Value {
    Value::Struct(fields([
        ("b", Value::Bool(true)),
        ("u8_", Value::UInt(255)),
        ("u16_", Value::UInt(u16::MAX as u64)),
        ("u32_", Value::UInt(300)),
        ("u64_", Value::UInt(u64::MAX)),
        ("i8_", Value::Int(i8::MIN as i64)),
        ("i16_", Value::Int(-1)),
        ("i32_", Value::Int(-70_000)),
        ("i64_", Value::Int(i64::MIN)),
        ("f32_", Value::Float(1.5)),
        ("f64_", Value::Float(-0.1)),
        ("s", Value::String("héllo ✓".into())),
        ("some", Value::UInt(7)),
        ("none", Value::Null),
        (
            "list",
            Value::List(vec![Value::Int(-300), Value::Int(0), Value::Int(300)]),
        ),
        (
            "map",
            Value::Map(vec![
                (Value::String("a".into()), Value::UInt(1)),
                (Value::String("b".into()), Value::UInt(2)),
            ]),
        ),
        (
            "int_map",
            Value::Map(vec![
                (Value::Int(-5), Value::Bool(true)),
                (Value::Int(3), Value::Bool(false)),
            ]),
        ),
        (
            "pets",
            Value::List(vec![
                pet("None", vec![]),
                pet("Cat", vec![("lives", Value::UInt(9))]),
                pet("Named", vec![("0", Value::String("Rex".into()))]),
                pet("Pair", vec![("0", Value::UInt(1)), ("1", Value::Int(-1))]),
            ]),
        ),
        ("inner", Value::Struct(fields([("x", Value::Int(42))]))),
    ]))
}

fn postcard_bytes() -> Vec<u8> {
    postcard::to_stdvec(&rust()).unwrap()
}

fn set(value: &mut Value, field: &str, new: Value) {
    let Value::Struct(fields) = value else {
        panic!("not a struct")
    };
    fields.insert(field.into(), new);
}

#[test]
fn decodes_the_bytes_postcard_writes() {
    assert_eq!(
        decode_value(&schema(), &postcard_bytes()).unwrap(),
        dynamic()
    );
}

#[test]
fn encodes_the_bytes_postcard_reads() {
    let bytes = encode_value(&schema(), &dynamic()).unwrap();
    assert_eq!(bytes, postcard_bytes());
    assert_eq!(postcard::from_bytes::<All>(&bytes).unwrap(), rust());
}

#[test]
fn maps_are_encoded_sorted_by_key() {
    let mut value = dynamic();
    set(
        &mut value,
        "map",
        Value::Map(vec![
            (Value::String("b".into()), Value::UInt(2)),
            (Value::String("a".into()), Value::UInt(1)),
        ]),
    );
    set(
        &mut value,
        "int_map",
        Value::Map(vec![
            (Value::Int(3), Value::Bool(false)),
            (Value::Int(-5), Value::Bool(true)),
        ]),
    );
    assert_eq!(encode_value(&schema(), &value).unwrap(), postcard_bytes());
}

#[test]
fn integers_of_either_sign_are_accepted_in_range() {
    let mut value = dynamic();
    set(&mut value, "u32_", Value::Int(300));
    set(&mut value, "i16_", Value::UInt(0));
    set(&mut value, "f64_", Value::Int(-2));
    set(&mut value, "f32_", Value::UInt(3));
    let decoded = decode_value(&schema(), &encode_value(&schema(), &value).unwrap()).unwrap();
    let Value::Struct(fields) = decoded else {
        panic!()
    };
    assert_eq!(fields["u32_"], Value::UInt(300));
    assert_eq!(fields["i16_"], Value::Int(0));
    assert_eq!(fields["f64_"], Value::Float(-2.0));
    assert_eq!(fields["f32_"], Value::Float(3.0));
}

#[test]
fn f32_keeps_the_precision_of_f32() {
    let mut value = dynamic();
    set(&mut value, "f32_", Value::Float(0.1));
    let decoded = decode_value(&schema(), &encode_value(&schema(), &value).unwrap()).unwrap();
    let Value::Struct(fields) = decoded else {
        panic!()
    };
    assert_eq!(fields["f32_"], Value::Float(0.1f32 as f64));
}

#[test]
fn values_of_the_wrong_type_are_rejected() {
    let cases = [
        ("i32_", Value::String("12".into())),
        ("u8_", Value::UInt(256)),
        ("u8_", Value::Int(-1)),
        ("i8_", Value::Int(128)),
        ("u64_", Value::Int(-1)),
        ("i64_", Value::UInt(u64::MAX)),
        ("i32_", Value::Float(1.0)),
        ("b", Value::Int(1)),
        ("s", Value::Null),
        ("list", Value::Struct(BTreeMap::new())),
        ("list", Value::List(vec![Value::String("x".into())])),
        ("map", Value::Map(vec![(Value::Int(1), Value::UInt(1))])),
        ("pets", Value::List(vec![pet("Dog", vec![])])),
        (
            "pets",
            Value::List(vec![pet("Cat", vec![("lives", Value::String("9".into()))])]),
        ),
        ("pets", Value::List(vec![pet("Cat", vec![])])),
        ("inner", Value::Struct(BTreeMap::new())),
        (
            "inner",
            Value::Struct(fields([("x", Value::Int(1)), ("y", Value::Int(2))])),
        ),
    ];
    for (field, wrong) in cases {
        let mut value = dynamic();
        set(&mut value, field, wrong.clone());
        let result = encode_value(&schema(), &value);
        assert!(
            matches!(result, Err(Error::Encode(_))),
            "{field} = {wrong:?}: {result:?}"
        );
    }
}

#[test]
fn a_missing_field_is_rejected() {
    let mut value = dynamic();
    let Value::Struct(fields) = &mut value else {
        panic!()
    };
    fields.remove("s");
    assert!(matches!(
        encode_value(&schema(), &value),
        Err(Error::Encode(_))
    ));
}

fn assert_decode_error(schema: &Schema, bytes: &[u8], why: &str) {
    let result = decode_value(schema, bytes);
    assert!(matches!(result, Err(Error::Decode(_))), "{why}: {result:?}");
}

fn root(ty: &str) -> Schema {
    Schema::from_json(&format!(r#"{{"root":{ty},"types":{{}}}}"#)).unwrap()
}

#[test]
fn malformed_bytes_are_rejected() {
    let bytes = postcard_bytes();
    assert_decode_error(&schema(), &bytes[..bytes.len() - 1], "truncated");
    assert_decode_error(&schema(), &[], "empty");
    let mut longer = bytes.clone();
    longer.push(0);
    assert_decode_error(&schema(), &longer, "trailing byte");

    assert_decode_error(&root(r#""bool""#), &[2], "bool other than 0 or 1");
    assert_decode_error(&root(r#""string""#), &[2, 0xC3, 0x28], "invalid utf-8");
    assert_decode_error(&root(r#"{"option":"u8"}"#), &[2, 0], "option tag 2");
    assert_decode_error(&root(r#""u16""#), &[0xFF, 0xFF, 0x7F], "u16 out of range");
    assert_decode_error(
        &root(r#""u64""#),
        &[
            0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01,
        ],
        "varint too long",
    );
    assert_decode_error(
        &schema(),
        &{
            let mut b = postcard::to_stdvec(&rust()).unwrap();
            // The index of the first variant of `pets`, right after its length.
            let pets_at = b.len()
                - postcard::to_stdvec(&(&rust().pets, &rust().inner))
                    .unwrap()
                    .len();
            b[pets_at + 1] = 4;
            b
        },
        "variant index out of range",
    );
}

#[test]
fn a_huge_length_does_not_allocate() {
    let schema = root(r#"{"list":"u32"}"#);
    let len = postcard::to_stdvec(&(u64::MAX >> 1)).unwrap();
    assert_decode_error(&schema, &len, "list longer than the data");
}

fn tree(depth: usize) -> Vec<u8> {
    // Each level: value 0, then a list with one child; the last level has no children.
    let mut bytes = [0u8, 1].repeat(depth);
    bytes.extend_from_slice(&[0, 0]);
    bytes
}

#[test]
fn deep_nesting_is_rejected_without_overflowing_the_stack() {
    let schema = Schema::from_json(
        r#"{"root":{"ref":"Tree"},"types":{"Tree":{"struct":[
            {"name":"value","type":"i64"},
            {"name":"children","type":{"list":{"ref":"Tree"}}}
        ]}}}"#,
    )
    .unwrap();
    decode_value(&schema, &tree(50)).unwrap();
    assert_decode_error(&schema, &tree(100_000), "100 000 levels");
}

#[test]
fn map_keys_of_the_wrong_type_or_repeated_are_rejected() {
    for entries in [
        vec![
            (Value::String("a".into()), Value::UInt(1)),
            (Value::Int(1), Value::UInt(1)),
            (Value::Bool(true), Value::UInt(1)),
            (Value::String("b".into()), Value::UInt(1)),
        ],
        vec![
            (Value::String("a".into()), Value::UInt(1)),
            (Value::String("a".into()), Value::UInt(2)),
        ],
    ] {
        let mut value = dynamic();
        set(&mut value, "map", Value::Map(entries.clone()));
        let result = encode_value(&schema(), &value);
        assert!(
            matches!(result, Err(Error::Encode(_))),
            "{entries:?}: {result:?}"
        );
    }
}

#[test]
fn a_reference_to_a_missing_type_is_an_error_not_a_panic() {
    let schema = Schema {
        root: upsave::Type::Ref("Missing".into()),
        types: Default::default(),
    };
    let value = Value::Struct(BTreeMap::new());
    assert!(matches!(
        encode_value(&schema, &value),
        Err(Error::Encode(_))
    ));
    assert!(matches!(decode_value(&schema, &[0]), Err(Error::Decode(_))));
}

fn chain_schema() -> Schema {
    Schema::from_json(
        r#"{"root":{"ref":"Node"},"types":{"Node":{"struct":[
            {"name":"next","type":{"option":{"ref":"Node"}}}
        ]}}}"#,
    )
    .unwrap()
}

fn chain(len: usize) -> Value {
    let mut node = Value::Struct(fields([("next", Value::Null)]));
    for _ in 1..len {
        node = Value::Struct(fields([("next", node)]));
    }
    node
}

#[test]
fn a_chain_of_100_nodes_round_trips() {
    let bytes = encode_value(&chain_schema(), &chain(100)).unwrap();
    assert_eq!(decode_value(&chain_schema(), &bytes).unwrap(), chain(100));
}

#[test]
fn data_too_deep_to_load_is_not_written() {
    let result = encode_value(&chain_schema(), &chain(1_000));
    assert!(matches!(result, Err(Error::Encode(_))), "{result:?}");
}

/// In JSON the nesting has the same limit as in binary, and the error says what is wrong.
#[test]
fn json_holds_the_nesting_binary_holds() {
    // Unoptimized, reading 128 levels takes more than the stack of a test, in both formats.
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(nesting_in_both_formats)
        .unwrap()
        .join()
        .unwrap();
}

fn nesting_in_both_formats() {
    let migrations = Migrations::new(vec![Migration {
        version: 1,
        name: "init".into(),
        schema: chain_schema(),
        destructive: false,
        migrate: None,
    }])
    .unwrap();
    for format in [Format::Binary, Format::Json] {
        let encode = |len| {
            let (limits, none) = (Limits::default(), Compression::None);
            encode_dynamic_with(
                &chain(len),
                &Meta::default(),
                format,
                none,
                &migrations,
                &limits,
            )
        };
        let bytes = encode(128).unwrap();
        let loaded = decode_dynamic(&bytes, &migrations, &LoadOptions::default()).unwrap();
        assert_eq!(loaded.value, chain(128), "{format:?}");
        assert!(verify(&bytes).unwrap(), "{format:?}");
        assert_eq!(replace_meta(&bytes, &Meta::default()).unwrap(), bytes);
        match encode(129) {
            Err(Error::Encode(e)) => assert!(e.contains("nested too deep"), "{format:?}: {e}"),
            result => panic!("{format:?}: {result:?}"),
        }
    }
}

#[test]
fn the_memory_of_the_values_counts_against_the_limit() {
    let schema = root(r#"{"list":"bool"}"#);
    let bytes = postcard::to_stdvec(&vec![true; 1000]).unwrap();
    let limits = upsave::Limits {
        max_payload: bytes.len(),
    };
    // The bytes fit the limit, the 1000 values built from them do not.
    let result = upsave::decode_value_with(&schema, &bytes, &limits);
    assert!(
        matches!(result, Err(Error::PayloadTooLarge { limit }) if limit == bytes.len()),
        "{result:?}"
    );
    assert_eq!(
        decode_value(&schema, &bytes).unwrap(),
        Value::List(vec![Value::Bool(true); 1000])
    );
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct GodotTypes {
    v2: [f32; 2],
    v3: [f32; 3],
    v4: [f32; 4],
    color: [f32; 4],
    rect: [f32; 4],
    rotation: [f32; 4],
    id: String,
}

const GODOT_SCHEMA: &str = r#"{"root":{"ref":"G"},"types":{"G":{"struct":[
    {"name":"v2","type":"vector2"},
    {"name":"v3","type":"vector3"},
    {"name":"v4","type":"vector4"},
    {"name":"color","type":"color"},
    {"name":"rect","type":"rect2"},
    {"name":"rotation","type":"quaternion"},
    {"name":"id","type":"string_name"}
]}}}"#;

fn floats(values: &[f32]) -> Value {
    Value::List(values.iter().map(|&f| Value::Float(f as f64)).collect())
}

fn godot_value() -> Value {
    Value::Struct(fields([
        ("v2", floats(&[1.5, -2.0])),
        ("v3", floats(&[0.0, 1.0, 2.0])),
        ("v4", floats(&[1.0, 2.0, 3.0, 4.0])),
        ("color", floats(&[1.0, 0.5, 0.25, 1.0])),
        ("rect", floats(&[10.0, 20.0, 30.0, 40.0])),
        ("rotation", floats(&[0.0, 0.0, 0.0, 1.0])),
        ("id", Value::String("player".into())),
    ]))
}

fn godot_rust() -> GodotTypes {
    GodotTypes {
        v2: [1.5, -2.0],
        v3: [0.0, 1.0, 2.0],
        v4: [1.0, 2.0, 3.0, 4.0],
        color: [1.0, 0.5, 0.25, 1.0],
        rect: [10.0, 20.0, 30.0, 40.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        id: "player".into(),
    }
}

#[test]
fn godot_types_are_fixed_lists_of_f32() {
    let schema = Schema::from_json(GODOT_SCHEMA).unwrap();
    let bytes = postcard::to_stdvec(&godot_rust()).unwrap();
    assert_eq!(encode_value(&schema, &godot_value()).unwrap(), bytes);
    assert_eq!(decode_value(&schema, &bytes).unwrap(), godot_value());
}

#[test]
fn godot_types_need_their_number_of_components() {
    let schema = Schema::from_json(GODOT_SCHEMA).unwrap();
    for (field, wrong) in [
        ("v2", floats(&[1.0])),
        ("v2", floats(&[1.0, 2.0, 3.0])),
        ("color", floats(&[1.0, 1.0, 1.0])),
        ("rect", Value::String("x".into())),
        ("v3", Value::List(vec![Value::String("x".into()); 3])),
        ("id", Value::Int(1)),
    ] {
        let mut value = godot_value();
        set(&mut value, field, wrong.clone());
        let result = encode_value(&schema, &value);
        assert!(
            matches!(result, Err(Error::Encode(_))),
            "{field} = {wrong:?}: {result:?}"
        );
    }
}
