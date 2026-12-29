//! Exact output bytes across formats, compressions, metadata, and typed/dynamic/encrypted paths.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use upsave::{
    Compression, Error, Field, Format, Header, Limits, Meta, Migration, Migrations, Registry,
    Saveable, Type, TypeDef, Value, Variant, decode_with, encode_dynamic_with,
    encode_saveable_with, encode_with, verify_with,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
enum Choice {
    Unit,
    One(String),
    Pair(u16, i16),
    Named { power: f32, active: bool },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct State {
    name: String,
    hp: i32,
    seed: u64,
    ratio: f64,
    opt_none: Option<u8>,
    opt_some: Option<u32>,
    items: Vec<u32>,
    stats: BTreeMap<String, f32>,
    slots: BTreeMap<u32, String>,
    choices: Vec<Choice>,
}

impl Saveable for Choice {
    fn describe(registry: &mut Registry) -> Type {
        registry.types.insert(
            "Choice".into(),
            TypeDef::Enum(vec![
                Variant {
                    name: "Unit".into(),
                    fields: vec![],
                },
                Variant {
                    name: "One".into(),
                    fields: vec![Field {
                        name: "0".into(),
                        ty: Type::String,
                    }],
                },
                Variant {
                    name: "Pair".into(),
                    fields: vec![
                        Field {
                            name: "0".into(),
                            ty: Type::U16,
                        },
                        Field {
                            name: "1".into(),
                            ty: Type::I16,
                        },
                    ],
                },
                Variant {
                    name: "Named".into(),
                    fields: vec![
                        Field {
                            name: "power".into(),
                            ty: Type::F32,
                        },
                        Field {
                            name: "active".into(),
                            ty: Type::Bool,
                        },
                    ],
                },
            ]),
        );
        Type::Ref("Choice".into())
    }
}

impl Saveable for State {
    fn describe(registry: &mut Registry) -> Type {
        let choice = Choice::describe(registry);
        registry.types.insert(
            "State".into(),
            TypeDef::Struct(vec![
                Field {
                    name: "name".into(),
                    ty: Type::String,
                },
                Field {
                    name: "hp".into(),
                    ty: Type::I32,
                },
                Field {
                    name: "seed".into(),
                    ty: Type::U64,
                },
                Field {
                    name: "ratio".into(),
                    ty: Type::F64,
                },
                Field {
                    name: "opt_none".into(),
                    ty: Type::Option(Box::new(Type::U8)),
                },
                Field {
                    name: "opt_some".into(),
                    ty: Type::Option(Box::new(Type::U32)),
                },
                Field {
                    name: "items".into(),
                    ty: Type::List(Box::new(Type::U32)),
                },
                Field {
                    name: "stats".into(),
                    ty: Type::Map(Box::new(Type::String), Box::new(Type::F32)),
                },
                Field {
                    name: "slots".into(),
                    ty: Type::Map(Box::new(Type::U32), Box::new(Type::String)),
                },
                Field {
                    name: "choices".into(),
                    ty: Type::List(Box::new(choice)),
                },
            ]),
        );
        Type::Ref("State".into())
    }
}

fn state() -> State {
    State {
        name: "Città \"1\" \\ 🐈".into(),
        hp: -42,
        seed: 0xDEAD_BEEF_CAFE_0123,
        ratio: 0.125,
        opt_none: None,
        opt_some: Some(777),
        items: (0..250).collect(),
        stats: [
            ("dex".into(), 1.5),
            ("luck".into(), 0.25),
            ("str".into(), 12.75),
        ]
        .into(),
        slots: [
            (1, "sword".into()),
            (10, "shield".into()),
            (2, "bow".into()),
        ]
        .into(),
        choices: vec![
            Choice::Unit,
            Choice::One("relic \"A\"".into()),
            Choice::Pair(9, -3),
            Choice::Named {
                power: 3.5,
                active: true,
            },
        ],
    }
}

/// Same data as `state()`, with unsorted map keys to exercise key sorting.
fn dynamic_state() -> Value {
    Value::Struct(
        [
            ("name".into(), Value::String("Città \"1\" \\ 🐈".into())),
            ("hp".into(), Value::Int(-42)),
            ("seed".into(), Value::UInt(0xDEAD_BEEF_CAFE_0123)),
            ("ratio".into(), Value::Float(0.125)),
            ("opt_none".into(), Value::Null),
            ("opt_some".into(), Value::Int(777)),
            (
                "items".into(),
                Value::List((0..250).map(Value::UInt).collect()),
            ),
            (
                "stats".into(),
                Value::Map(vec![
                    (Value::String("str".into()), Value::Float(12.75)),
                    (Value::String("dex".into()), Value::Float(1.5)),
                    (Value::String("luck".into()), Value::Float(0.25)),
                ]),
            ),
            (
                "slots".into(),
                Value::Map(vec![
                    (Value::UInt(10), Value::String("shield".into())),
                    (Value::Int(1), Value::String("sword".into())),
                    (Value::UInt(2), Value::String("bow".into())),
                ]),
            ),
            (
                "choices".into(),
                Value::List(vec![
                    Value::Enum {
                        variant: "Unit".into(),
                        fields: BTreeMap::new(),
                    },
                    Value::Enum {
                        variant: "One".into(),
                        fields: [("0".into(), Value::String("relic \"A\"".into()))].into(),
                    },
                    Value::Enum {
                        variant: "Pair".into(),
                        fields: [("0".into(), Value::Int(9)), ("1".into(), Value::Int(-3))].into(),
                    },
                    Value::Enum {
                        variant: "Named".into(),
                        fields: [
                            ("power".into(), Value::Float(3.5)),
                            ("active".into(), Value::Bool(true)),
                        ]
                        .into(),
                    },
                ]),
            ),
        ]
        .into(),
    )
}

fn meta(with_screenshot: bool) -> Meta {
    Meta {
        slot_name: "Slot \"1\"  A".into(),
        saved_at: 1_760_000_000,
        play_time_secs: 9_876,
        fields: [
            ("chapter".into(), "Act II".into()),
            ("zone".into(), "Keep".into()),
        ]
        .into(),
        screenshot: with_screenshot.then(|| (0..=255u8).cycle().take(1024).collect()),
    }
}

fn migrations() -> Migrations {
    Migrations::new(vec![Migration {
        version: 1,
        name: "init".into(),
        schema: State::schema(),
        destructive: false,
        migrate: None,
    }])
    .unwrap()
}

fn blake3_hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

#[test]
fn encoded_bytes_stay_identical_across_formats_and_paths() {
    let chain = migrations();
    let schema = chain.schema(1).unwrap();
    let typed = state();
    let dynamic = dynamic_state();
    let limits = Limits::default();

    // Pinned BLAKE3 hashes of the bytes emitted for each format, compression, and metadata variant.
    let cases: &[(&str, Format, Compression, &str, &str)] = &[
        (
            "bin_none",
            Format::Binary,
            Compression::None,
            "75a66a07299086da97c85f69d5bb207f5dad73963c5ae35d2bbc9d7a9279802c",
            "7141aae2b654a2f2ff58e908a0d69c0bfdea4e326fdf8530b93a19a040e08471",
        ),
        (
            "bin_fast",
            Format::Binary,
            Compression::Fast,
            "5443c6f2775b8a1a9b6639b2e9f3596d4b637a623a1cc43a285488b5cae6148c",
            "92b189a490abf7786af5805c303e4d8ee7249b0cb245160c26d323acc2042505",
        ),
        (
            "json_none",
            Format::Json,
            Compression::None,
            "0ab584b9a7ed2fc158cf026ff646c18d0190fdc970cd4d405eb84e0346b3f274",
            "e04237d6f565ae281c7db2cfb929c74e73b05a1cdd0cbd9a55fb41ac3d03666f",
        ),
        (
            "json_fast",
            Format::Json,
            Compression::Fast,
            "3e8bbb9b2f1040921bb72fdd3a7272e26656bdf6e0c0f626d54ef8c6c307c731",
            "0351ab8e5adce2d43e516e4ba298cf0ef1ffe422071ae339d1eea09e753f9623",
        ),
        #[cfg(feature = "ron")]
        (
            "ron_none",
            Format::Ron,
            Compression::None,
            "df21718fb5557f8d985d441af2c6d41e27b870e8e7d25ed3f8319bcacf98b529",
            "742e41bd78b8318759c0e15128c9df08ff0e89db3930d06891853302cec1b161",
        ),
        #[cfg(feature = "msgpack")]
        (
            "msgpack_fast",
            Format::MessagePack,
            Compression::Fast,
            "7c431b8a6e2eecfc8e3a65bc3eb56d538fad9f2c34619d37958ef93ea782ca94",
            "8e34ce0655ce74f1c55ebe0eeee2508a31b606bad4d961505a1cfab3013f194d",
        ),
        #[cfg(feature = "toml")]
        (
            "toml_none",
            Format::Toml,
            Compression::None,
            "9ea462f6226c4ff27f7163a988f21610de83907a5fe717618c3161dae310c48b",
            "293b9d03b167af117030e96072f1d93d59fabc8c9b66e4a0a2144bc66c31f3f4",
        ),
    ];

    for with_screenshot in [false, true] {
        let meta = meta(with_screenshot);
        for &(label, format, compression, plain_hash, shot_hash) in cases {
            let expected = if with_screenshot {
                shot_hash
            } else {
                plain_hash
            };
            let header = Header {
                format,
                compression,
                schema_version: 1,
                schema_hash: schema.hash(),
            };
            let typed_bytes = encode_with(&typed, &meta, &header, &limits).unwrap();
            assert_eq!(
                blake3_hex(&typed_bytes),
                expected,
                "{label} shot={with_screenshot}"
            );
            assert!(verify_with(&typed_bytes, &limits).unwrap(), "{label}");
            assert_eq!(
                decode_with::<State>(&typed_bytes, &limits).unwrap().value,
                typed,
                "{label}"
            );
            if matches!(format, Format::Binary | Format::Json) {
                let dyn_bytes =
                    encode_dynamic_with(&dynamic, &meta, format, compression, &chain, &limits)
                        .unwrap();
                assert_eq!(dyn_bytes, typed_bytes, "{label} shot={with_screenshot}");
            }
            if format == Format::Binary {
                let sav_bytes =
                    encode_saveable_with(&typed, &meta, compression, &chain, &limits).unwrap();
                assert_eq!(sav_bytes, typed_bytes, "{label} shot={with_screenshot}");
            }
        }
    }
}

#[cfg(feature = "encrypt")]
#[test]
fn encrypted_saves_decrypt_to_identical_state_and_metadata() {
    let chain = migrations();
    let schema = chain.schema(1).unwrap();
    let typed = state();
    let dynamic = dynamic_state();
    let keys = upsave::KeyRing::new(3, [9u8; 32]);
    let limits = Limits::default();

    for with_screenshot in [false, true] {
        let meta = meta(with_screenshot);
        for format in [Format::Binary, Format::Json] {
            for compression in [Compression::None, Compression::Fast] {
                let header = Header {
                    format,
                    compression,
                    schema_version: 1,
                    schema_hash: schema.hash(),
                };
                let typed_enc =
                    upsave::encode_encrypted_with(&typed, &meta, &header, &keys, &limits).unwrap();
                let dyn_enc = upsave::encode_dynamic_encrypted(
                    &dynamic,
                    &meta,
                    format,
                    compression,
                    &chain,
                    &keys,
                    &limits,
                )
                .unwrap();
                // Header prefix (0..30) and plaintext metadata (58..58+meta_len) are identical;
                // only the random nonce, ciphertext, and header CRC differ.
                assert_eq!(&typed_enc[..30], &dyn_enc[..30]);
                let meta_len = u32::from_le_bytes(typed_enc[10..14].try_into().unwrap()) as usize;
                assert_eq!(
                    &typed_enc[upsave::HEADER_LEN..upsave::HEADER_LEN + meta_len],
                    &dyn_enc[upsave::HEADER_LEN..upsave::HEADER_LEN + meta_len]
                );
                let dec_typed =
                    upsave::decode_encrypted::<State>(&typed_enc, &keys, &limits).unwrap();
                let dec_dyn = upsave::decode_encrypted::<State>(&dyn_enc, &keys, &limits).unwrap();
                assert_eq!(dec_typed.value, typed);
                assert_eq!(dec_dyn.value, typed);
                assert_eq!(dec_typed.meta, meta);
                assert_eq!(dec_dyn.meta, meta);
            }
        }
    }
}

fn sign_json(doc: &str) -> Vec<u8> {
    let v: serde_json::Value = serde_json::from_str(doc).unwrap();
    let old = v["upsave"]["digest"].as_str().unwrap().to_owned();
    let canon: String = doc
        .replace(&format!("\"{old}\""), "\"\"")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let digest = format!("{:016x}", xxhash_rust::xxh3::xxh3_64(canon.as_bytes()));
    doc.replacen(&old, &digest, 1).into_bytes()
}

#[test]
fn verify_json_rejects_malformed_root_in_spec_order() {
    let limits = Limits::default();
    let simple = String::from_utf8(
        encode_with(
            &42u32,
            &Meta::default(),
            &Header {
                format: Format::Json,
                compression: Compression::None,
                ..Header::default()
            },
            &limits,
        )
        .unwrap(),
    )
    .unwrap();
    assert!(verify_with(simple.as_bytes(), &limits).unwrap());

    // Duplicate `upsave` key -> WrongMagic.
    let dup_upsave = r#"{"upsave":{"container_version":2,"format":1,"schema_version":1,"schema_hash":"00000000000000000000000000000000","digest":"0000000000000000"},"upsave":{},"meta":{},"data":{}}"#;
    assert!(matches!(
        verify_with(dup_upsave.as_bytes(), &limits),
        Err(Error::WrongMagic)
    ));

    // Wrong digest even when `meta` and `data` are missing -> DigestMismatch (checked before meta).
    let bad_digest = r#"{"upsave":{"container_version":2,"format":1,"schema_version":1,"schema_hash":"00000000000000000000000000000000","digest":"0000000000000000"}}"#;
    assert!(matches!(
        verify_with(bad_digest.as_bytes(), &limits),
        Err(Error::DigestMismatch)
    ));

    // Valid digest with bad `meta`, missing `data`, or duplicate `meta` -> Decode.
    let bad_meta = simple.replacen("\"slot_name\": \"\"", "\"slot_name\": 123", 1);
    assert!(matches!(
        verify_with(&sign_json(&bad_meta), &limits),
        Err(Error::Decode(_))
    ));
    let no_data = format!(
        "{}}}",
        simple
            .split("\"data\":")
            .next()
            .unwrap()
            .trim_end()
            .trim_end_matches(',')
    );
    assert!(matches!(
        verify_with(&sign_json(&no_data), &limits),
        Err(Error::Decode(_))
    ));
    let dup_data = simple.replacen("\"data\": 42", "\"data\": 42, \"data\": 42", 1);
    assert!(matches!(
        verify_with(&sign_json(&dup_data), &limits),
        Err(Error::Decode(_))
    ));
}

#[cfg(feature = "ron")]
#[test]
fn ron_rejects_map_keys_that_cannot_verify_on_read() {
    #[derive(Serialize, Ord, PartialOrd, Eq, PartialEq)]
    enum Key {
        A,
    }
    let header = Header {
        format: Format::Ron,
        compression: Compression::None,
        ..Header::default()
    };
    let enum_map: BTreeMap<Key, u32> = [(Key::A, 1)].into();
    let tuple_map: BTreeMap<(i32, i32), u8> = [((1, 2), 3)].into();
    assert!(matches!(
        encode_with(&enum_map, &Meta::default(), &header, &Limits::default()),
        Err(Error::Encode(_))
    ));
    assert!(matches!(
        encode_with(&tuple_map, &Meta::default(), &header, &Limits::default()),
        Err(Error::Encode(_))
    ));
}

#[test]
fn dynamic_json_errors_keep_full_field_path() {
    let chain = migrations();
    let mut bad = dynamic_state();
    let Value::Struct(ref mut fields) = bad else {
        panic!();
    };
    let Value::List(ref mut items) = *fields.get_mut("items").unwrap() else {
        panic!();
    };
    items[2] = Value::Bool(true);
    let err = encode_dynamic_with(
        &bad,
        &Meta::default(),
        Format::Json,
        Compression::None,
        &chain,
        &Limits::default(),
    )
    .unwrap_err();
    assert!(
        matches!(&err, Error::Encode(msg) if msg.contains("items.2")),
        "{err:?}"
    );
}
