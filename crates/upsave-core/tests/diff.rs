use upsave_core::{
    Field, FieldsDiff, Schema, SchemaDiff, Type, TypeChange, TypeDef, TypeDiff, Variant,
    VariantsDiff,
};

fn field(name: &str, ty: Type) -> Field {
    Field {
        name: name.into(),
        ty,
    }
}

fn variant(name: &str, fields: Vec<Field>) -> Variant {
    Variant {
        name: name.into(),
        fields,
    }
}

fn schema(types: Vec<(&str, TypeDef)>) -> Schema {
    Schema {
        root: Type::Ref("Player".into()),
        types: types.into_iter().map(|(n, t)| (n.to_string(), t)).collect(),
    }
}

/// A schema with only the struct `Player`.
fn player(fields: Vec<Field>) -> Schema {
    schema(vec![("Player", TypeDef::Struct(fields))])
}

/// A schema with `Player` and the enum `Pet`.
fn with_pet(variants: Vec<Variant>) -> Schema {
    schema(vec![
        (
            "Player",
            TypeDef::Struct(vec![field("pet", Type::Ref("Pet".into()))]),
        ),
        ("Pet", TypeDef::Enum(variants)),
    ])
}

fn change(old: Type, new: Type, compatible: bool) -> TypeChange {
    TypeChange {
        old,
        new,
        compatible,
    }
}

/// The diff of the fields of `Player`, the only difference between `old` and `new`.
fn player_diff(old: &Schema, new: &Schema) -> (bool, FieldsDiff) {
    let diff = old.diff(new);
    assert_eq!(diff.root, None);
    assert!(diff.types_added.is_empty() && diff.types_removed.is_empty());
    assert_eq!(diff.types.len(), 1);
    match &diff.types["Player"] {
        TypeDiff::Struct(fields) => (diff.destructive, fields.clone()),
        other => panic!("not a struct: {other:?}"),
    }
}

fn pet_diff(old: &Schema, new: &Schema) -> (bool, VariantsDiff) {
    let diff = old.diff(new);
    assert_eq!(diff.types.len(), 1);
    match &diff.types["Pet"] {
        TypeDiff::Enum(variants) => (diff.destructive, variants.clone()),
        other => panic!("not an enum: {other:?}"),
    }
}

#[test]
fn the_default_diff_is_empty() {
    assert!(SchemaDiff::default().is_empty());
}

#[test]
fn equal_schemas_have_no_differences() {
    let old = player(vec![field("hp", Type::I32)]);
    let diff = old.diff(&old.clone());
    assert!(diff.is_empty());
    assert!(!diff.destructive);
}

#[test]
fn an_added_field_is_not_destructive() {
    let old = player(vec![field("hp", Type::I32)]);
    let new = player(vec![
        field("hp", Type::I32),
        field("inventory", Type::List(Box::new(Type::U32))),
    ]);
    let (destructive, fields) = player_diff(&old, &new);
    assert!(!destructive);
    assert_eq!(
        fields,
        FieldsDiff {
            added: vec![field("inventory", Type::List(Box::new(Type::U32)))],
            ..Default::default()
        }
    );
}

#[test]
fn a_removed_field_is_destructive() {
    let old = player(vec![field("hp", Type::I32), field("score", Type::U64)]);
    let new = player(vec![field("hp", Type::I32)]);
    let (destructive, fields) = player_diff(&old, &new);
    assert!(destructive);
    assert_eq!(
        fields,
        FieldsDiff {
            removed: vec![field("score", Type::U64)],
            ..Default::default()
        }
    );
}

#[test]
fn a_widened_type_is_compatible() {
    let option = |ty| Type::Option(Box::new(ty));
    let list = |ty| Type::List(Box::new(ty));
    let map = |k, v| Type::Map(Box::new(k), Box::new(v));
    for (from, to) in [
        (Type::I32, Type::I64),
        (Type::U8, Type::U16),
        (Type::U8, Type::I16),
        (Type::F32, Type::F64),
        (Type::String, Type::StringName),
        (Type::StringName, Type::String),
        (Type::U8, option(Type::U8)),
        (Type::U8, option(Type::U32)),
        (list(Type::I8), list(Type::I16)),
        (option(Type::I8), option(Type::I16)),
        (map(Type::U8, Type::F32), map(Type::U16, Type::F64)),
    ] {
        let old = player(vec![field("hp", from.clone())]);
        let new = player(vec![field("hp", to.clone())]);
        let (destructive, fields) = player_diff(&old, &new);
        assert!(!destructive, "{from:?} → {to:?}");
        assert_eq!(
            fields,
            FieldsDiff {
                changed: [("hp".to_string(), change(from, to, true))].into(),
                ..Default::default()
            }
        );
    }
}

#[test]
fn a_narrowed_or_replaced_type_is_destructive() {
    let option = |ty| Type::Option(Box::new(ty));
    let list = |ty| Type::List(Box::new(ty));
    for (from, to) in [
        (Type::I64, Type::I32),
        (Type::I8, Type::U64),
        (Type::U32, Type::I32),
        (Type::F64, Type::F32),
        (Type::I32, Type::String),
        (option(Type::U8), Type::U8),
        (list(Type::I16), list(Type::I8)),
        (Type::Vector2, Type::Vector3),
    ] {
        let old = player(vec![field("hp", from.clone())]);
        let new = player(vec![field("hp", to.clone())]);
        let (destructive, fields) = player_diff(&old, &new);
        assert!(destructive, "{from:?} → {to:?}");
        assert_eq!(
            fields.changed,
            [("hp".to_string(), change(from, to, false))].into()
        );
    }
}

#[test]
fn a_removed_field_and_an_added_one_of_a_compatible_type_may_be_a_rename() {
    let old = player(vec![
        field("hp", Type::I32),
        field("name", Type::String),
        field("big", Type::I64),
    ]);
    let new = player(vec![
        field("health", Type::I64),
        field("mana", Type::I32),
        field("level", Type::U8),
    ]);
    let (destructive, fields) = player_diff(&old, &new);
    assert!(destructive);
    assert_eq!(fields.removed.len(), 3);
    assert_eq!(fields.added.len(), 3);
    assert_eq!(
        fields.renames,
        vec![
            ("hp".to_string(), "health".to_string()),
            ("hp".to_string(), "mana".to_string()),
            ("big".to_string(), "health".to_string()),
        ]
    );
}

#[test]
fn reordered_fields_are_a_difference() {
    let old = player(vec![field("hp", Type::I32), field("name", Type::String)]);
    let new = player(vec![field("name", Type::String), field("hp", Type::I32)]);
    let (destructive, fields) = player_diff(&old, &new);
    assert!(!destructive);
    assert_eq!(
        fields,
        FieldsDiff {
            reordered: true,
            ..Default::default()
        }
    );
}

#[test]
fn an_added_field_does_not_reorder_the_others() {
    let old = player(vec![field("hp", Type::I32), field("name", Type::String)]);
    let new = player(vec![
        field("hp", Type::I32),
        field("mana", Type::I32),
        field("name", Type::String),
    ]);
    assert!(!player_diff(&old, &new).1.reordered);
}

#[test]
fn enum_variants_added_and_removed() {
    let old = with_pet(vec![variant("None", vec![]), variant("Dog", vec![])]);
    let new = with_pet(vec![variant("None", vec![]), variant("Cat", vec![])]);
    let (destructive, variants) = pet_diff(&old, &new);
    assert!(destructive);
    assert_eq!(
        variants,
        VariantsDiff {
            added: vec!["Cat".to_string()],
            removed: vec!["Dog".to_string()],
            ..Default::default()
        }
    );

    let (destructive, variants) = pet_diff(&with_pet(vec![variant("None", vec![])]), &new);
    assert!(!destructive);
    assert_eq!(variants.added, vec!["Cat".to_string()]);
}

#[test]
fn enum_variants_changed_and_reordered() {
    let old = with_pet(vec![
        variant("None", vec![]),
        variant("Cat", vec![field("lives", Type::U8)]),
    ]);
    let new = with_pet(vec![variant("Cat", vec![]), variant("None", vec![])]);
    let (destructive, variants) = pet_diff(&old, &new);
    assert!(destructive);
    assert_eq!(
        variants,
        VariantsDiff {
            changed: [(
                "Cat".to_string(),
                FieldsDiff {
                    removed: vec![field("lives", Type::U8)],
                    ..Default::default()
                }
            )]
            .into(),
            reordered: true,
            ..Default::default()
        }
    );
}

#[test]
fn types_added_and_removed() {
    let old = player(vec![field("hp", Type::I32)]);
    let mut new = old.clone();
    new.types.insert("Pet".into(), TypeDef::Enum(vec![]));

    let diff = old.diff(&new);
    assert_eq!(diff.types_added, vec!["Pet".to_string()]);
    assert!(diff.types_removed.is_empty() && diff.types.is_empty());
    assert!(!diff.destructive);

    let diff = new.diff(&old);
    assert_eq!(diff.types_removed, vec!["Pet".to_string()]);
    assert!(diff.types_added.is_empty() && diff.types.is_empty());
    assert!(diff.destructive);
}

#[test]
fn a_struct_that_becomes_an_enum_is_removed_and_added() {
    let old = player(vec![field("hp", Type::I32)]);
    let new = schema(vec![("Player", TypeDef::Enum(vec![]))]);
    let diff = old.diff(&new);
    assert_eq!(diff.types_added, vec!["Player".to_string()]);
    assert_eq!(diff.types_removed, vec!["Player".to_string()]);
    assert!(diff.types.is_empty());
    assert!(diff.destructive);
}

#[test]
fn a_changed_root() {
    let old = player(vec![field("hp", Type::I32)]);
    let mut new = old.clone();
    new.root = Type::Option(Box::new(old.root.clone()));

    let diff = old.diff(&new);
    assert_eq!(
        diff.root,
        Some(change(old.root.clone(), new.root.clone(), true))
    );
    assert!(!diff.destructive);

    let diff = new.diff(&old);
    assert_eq!(
        diff.root,
        Some(change(new.root.clone(), old.root.clone(), false))
    );
    assert!(diff.destructive);
}

#[test]
fn the_diff_is_empty_only_for_equal_hashes() {
    let schemas = [
        player(vec![field("hp", Type::I32)]),
        player(vec![field("hp", Type::I64)]),
        player(vec![field("hp", Type::I32), field("name", Type::String)]),
        player(vec![field("name", Type::String), field("hp", Type::I32)]),
        with_pet(vec![variant("None", vec![]), variant("Cat", vec![])]),
        with_pet(vec![variant("Cat", vec![]), variant("None", vec![])]),
        with_pet(vec![variant("Cat", vec![field("lives", Type::U8)])]),
        schema(vec![("Player", TypeDef::Enum(vec![]))]),
    ];
    for old in &schemas {
        for new in &schemas {
            assert_eq!(
                old.diff(new).is_empty(),
                old.hash() == new.hash(),
                "{old:?} → {new:?}"
            );
        }
    }
}
