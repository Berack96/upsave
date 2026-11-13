use upsave_core::{Error, Field, Schema, Type, TypeDef, Variant};

/// Canonical form of `player()`, written by hand.
const PLAYER_JSON: &str = concat!(
    r#"{"root":{"ref":"Player"},"types":{"#,
    r#""Pet":{"enum":[{"name":"None","fields":[]},{"name":"Cat","fields":[{"name":"lives","type":"u8"}]}]},"#,
    r#""Player":{"struct":["#,
    r#"{"name":"name","type":"string"},"#,
    r#"{"name":"hp","type":"i32"},"#,
    r#"{"name":"inventory","type":{"list":"u32"}},"#,
    r#"{"name":"pet","type":{"option":{"ref":"Pet"}}},"#,
    r#"{"name":"stats","type":{"map":["string","f32"]}}"#,
    r#"]}}}"#
);

fn field(name: &str, ty: Type) -> Field {
    Field {
        name: name.into(),
        ty,
    }
}

fn player() -> Schema {
    let player = TypeDef::Struct(vec![
        field("name", Type::String),
        field("hp", Type::I32),
        field("inventory", Type::List(Box::new(Type::U32))),
        field("pet", Type::Option(Box::new(Type::Ref("Pet".into())))),
        field(
            "stats",
            Type::Map(Box::new(Type::String), Box::new(Type::F32)),
        ),
    ]);
    let pet = TypeDef::Enum(vec![
        Variant {
            name: "None".into(),
            fields: vec![],
        },
        Variant {
            name: "Cat".into(),
            fields: vec![field("lives", Type::U8)],
        },
    ]);
    Schema {
        root: Type::Ref("Player".into()),
        types: [("Player".to_string(), player), ("Pet".to_string(), pet)].into(),
    }
}

fn struct_fields<'a>(schema: &'a mut Schema, name: &str) -> &'a mut Vec<Field> {
    match schema.types.get_mut(name) {
        Some(TypeDef::Struct(fields)) => fields,
        other => panic!("{name} is not a struct: {other:?}"),
    }
}

#[test]
fn canonical_form_is_compact_json_with_sorted_types() {
    assert_eq!(player().to_json(), PLAYER_JSON);
}

#[test]
fn from_json_reads_the_canonical_form() {
    assert_eq!(Schema::from_json(PLAYER_JSON).unwrap(), player());
}

#[test]
fn from_json_ignores_whitespace_and_key_order() {
    let json = r#"
    {
        "types": {
            "Player": { "struct": [
                { "type": "string", "name": "name" },
                { "name": "hp", "type": "i32" },
                { "name": "inventory", "type": { "list": "u32" } },
                { "name": "pet", "type": { "option": { "ref": "Pet" } } },
                { "name": "stats", "type": { "map": ["string", "f32"] } }
            ] },
            "Pet": { "enum": [
                { "fields": [], "name": "None" },
                { "name": "Cat", "fields": [ { "name": "lives", "type": "u8" } ] }
            ] }
        },
        "root": { "ref": "Player" }
    }"#;
    let schema = Schema::from_json(json).unwrap();
    assert_eq!(schema, player());
    assert_eq!(schema.to_json(), PLAYER_JSON);
    assert_eq!(schema.hash(), player().hash());
}

#[test]
fn hash_is_truncated_blake3_of_the_canonical_form() {
    let full = blake3::hash(PLAYER_JSON.as_bytes());
    assert_eq!(player().hash(), full.as_bytes()[..16]);
}

#[test]
fn every_primitive_has_its_name() {
    let names = [
        (Type::Bool, "bool"),
        (Type::U8, "u8"),
        (Type::U16, "u16"),
        (Type::U32, "u32"),
        (Type::U64, "u64"),
        (Type::I8, "i8"),
        (Type::I16, "i16"),
        (Type::I32, "i32"),
        (Type::I64, "i64"),
        (Type::F32, "f32"),
        (Type::F64, "f64"),
        (Type::String, "string"),
        (Type::Vector2, "vector2"),
        (Type::Vector3, "vector3"),
        (Type::Vector4, "vector4"),
        (Type::Color, "color"),
        (Type::Rect2, "rect2"),
        (Type::Quaternion, "quaternion"),
        (Type::StringName, "string_name"),
    ];
    for (ty, name) in names {
        let schema = Schema {
            root: ty,
            types: Default::default(),
        };
        assert_eq!(
            schema.to_json(),
            format!(r#"{{"root":"{name}","types":{{}}}}"#)
        );
    }
}

#[test]
fn any_change_changes_the_hash() {
    let base = player().hash();

    let mut renamed = player();
    struct_fields(&mut renamed, "Player")[1].name = "health".into();
    assert_ne!(renamed.hash(), base, "renamed field");

    let mut reordered = player();
    struct_fields(&mut reordered, "Player").swap(0, 1);
    assert_ne!(reordered.hash(), base, "fields in another order");

    let mut retyped = player();
    struct_fields(&mut retyped, "Player")[1].ty = Type::I64;
    assert_ne!(retyped.hash(), base, "another type");

    let mut added = player();
    struct_fields(&mut added, "Player").push(field("gold", Type::U32));
    assert_ne!(added.hash(), base, "new field");

    let mut variant = player();
    if let Some(TypeDef::Enum(variants)) = variant.types.get_mut("Pet") {
        variants.push(Variant {
            name: "Dog".into(),
            fields: vec![],
        });
    }
    assert_ne!(variant.hash(), base, "new variant");
}

#[test]
fn a_valid_schema_validates() {
    player().validate().unwrap();
}

#[test]
fn recursive_types_are_valid() {
    let json = r#"{"root":{"ref":"Tree"},"types":{"Tree":{"struct":[
        {"name":"value","type":"i64"},
        {"name":"children","type":{"list":{"ref":"Tree"}}}
    ]}}}"#;
    Schema::from_json(json).unwrap();
}

fn assert_invalid(schema: Schema, why: &str) {
    let result = schema.validate();
    assert!(
        matches!(result, Err(Error::InvalidSchema(_))),
        "{why}: {result:?}"
    );
    let result = Schema::from_json(&schema.to_json());
    assert!(
        matches!(result, Err(Error::InvalidSchema(_))),
        "from_json, {why}: {result:?}"
    );
}

#[test]
fn unknown_reference_is_invalid() {
    let mut schema = player();
    schema.root = Type::Ref("Missing".into());
    assert_invalid(schema, "root");

    let mut schema = player();
    struct_fields(&mut schema, "Player")[0].ty = Type::List(Box::new(Type::Ref("Missing".into())));
    assert_invalid(schema, "field");

    let mut schema = player();
    schema.types.remove("Pet");
    assert_invalid(schema, "removed type");
}

#[test]
fn duplicate_names_are_invalid() {
    let mut schema = player();
    struct_fields(&mut schema, "Player").push(field("hp", Type::I64));
    assert_invalid(schema, "field");

    let mut schema = player();
    if let Some(TypeDef::Enum(variants)) = schema.types.get_mut("Pet") {
        variants.push(Variant {
            name: "Cat".into(),
            fields: vec![],
        });
    }
    assert_invalid(schema, "variant");

    let mut schema = player();
    if let Some(TypeDef::Enum(variants)) = schema.types.get_mut("Pet") {
        variants[1].fields.push(field("lives", Type::U8));
    }
    assert_invalid(schema, "field of a variant");
}

#[test]
fn map_keys_must_be_bool_integers_or_strings() {
    for key in [Type::Bool, Type::U8, Type::I64, Type::String] {
        let schema = Schema {
            root: Type::Map(Box::new(key.clone()), Box::new(Type::U8)),
            types: Default::default(),
        };
        schema.validate().unwrap_or_else(|e| panic!("{key:?}: {e}"));
    }
    for key in [
        Type::F32,
        Type::F64,
        Type::Ref("Pet".into()),
        Type::List(Box::new(Type::U8)),
        Type::Option(Box::new(Type::U8)),
    ] {
        let mut schema = player();
        schema.root = Type::Map(Box::new(key.clone()), Box::new(Type::U8));
        assert_invalid(schema, &format!("{key:?}"));
    }
}

#[test]
fn option_of_option_is_invalid() {
    let mut schema = player();
    schema.root = Type::Option(Box::new(Type::Option(Box::new(Type::U8))));
    assert_invalid(schema, "option of option");
}

#[test]
fn malformed_json_is_invalid() {
    for json in [
        "",
        "{",
        r#"{"root":"u128","types":{}}"#,
        r#"{"root":"u8"}"#,
        r#"{"root":"u8","types":{},"extra":1}"#,
        r#"{"root":"u8","types":{"A":{"union":[]}}}"#,
    ] {
        let result = Schema::from_json(json);
        assert!(
            matches!(result, Err(Error::InvalidSchema(_))),
            "{json}: {result:?}"
        );
    }
}
