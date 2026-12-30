use std::collections::BTreeMap;
use std::fs;
use std::io::Read;

use serde::{Deserialize, Serialize};
use upsave::{
    Compression, Error, Format, Header, Meta, backup_path, decode, encode, read_meta, replace_meta,
    write_with_backups,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
enum Pet {
    None,
    Cat { lives: u8 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct State {
    name: String,
    hp: i32,
    seed: u64,
    inventory: Vec<u32>,
    pet: Pet,
    stats: BTreeMap<String, f32>,
    slots: BTreeMap<u32, String>,
}

fn state() -> State {
    State {
        name: "Ada".into(),
        hp: -7,
        seed: 0xDEAD_BEEF_CAFE,
        inventory: (0..300).collect(),
        pet: Pet::Cat { lives: 9 },
        stats: [("speed".to_string(), 1.5), ("luck".to_string(), 0.25)].into(),
        slots: [(2, "sword".to_string()), (10, "shield".to_string())].into(),
    }
}

fn meta() -> Meta {
    Meta {
        slot_name: "Game 1".into(),
        saved_at: 1_763_000_000,
        play_time_secs: 3_725,
        fields: [("level".to_string(), "Forest".to_string())].into(),
        screenshot: Some(vec![1, 2, 3, 4]),
    }
}

fn header(format: Format, compression: Compression) -> Header {
    Header {
        format,
        compression,
        schema_version: 0x0203,
        schema_hash: core::array::from_fn(|i| i as u8 + 0xA0),
    }
}

fn formats() -> Vec<Format> {
    vec![
        Format::Binary,
        Format::Json,
        #[cfg(feature = "ron")]
        Format::Ron,
        #[cfg(feature = "msgpack")]
        Format::MessagePack,
        #[cfg(feature = "toml")]
        Format::Toml,
    ]
}

fn compressions() -> Vec<Compression> {
    vec![
        Compression::None,
        Compression::Fast,
        #[cfg(feature = "zstd")]
        Compression::Small,
    ]
}

fn json(compression: Compression) -> Vec<u8> {
    encode(&state(), &meta(), &header(Format::Json, compression)).unwrap()
}

/// A document whose strings have no spaces but the one of the slot name.
fn without_spacing(text: &str) -> String {
    text.split_whitespace()
        .collect::<String>()
        .replacen("Game1", "Game 1", 1)
}

#[test]
fn default_format_is_binary() {
    assert_eq!(Format::default(), Format::Binary);
    assert_eq!(Header::default().format, Format::Binary);
}

#[test]
fn same_state_round_trips_in_all_formats() {
    for format in formats() {
        for compression in compressions() {
            let header = header(format, compression);
            let loaded = decode::<State>(&encode(&state(), &meta(), &header).unwrap()).unwrap();
            assert_eq!(loaded.header, header);
            assert_eq!(loaded.meta, meta());
            assert_eq!(loaded.value, state());
        }
    }
}

#[test]
fn replace_meta_keeps_the_data_in_all_formats() {
    let new_meta = Meta {
        slot_name: "Renamed".into(),
        ..meta()
    };
    for format in formats() {
        for compression in compressions() {
            let header = header(format, compression);
            let bytes = encode(&state(), &meta(), &header).unwrap();
            assert_eq!(
                replace_meta(&bytes, &new_meta).unwrap(),
                encode(&state(), &new_meta, &header).unwrap(),
                "{format:?} {compression:?}"
            );
        }
    }
}

#[test]
fn encode_is_deterministic_in_all_formats() {
    for format in formats() {
        let header = header(format, Compression::Fast);
        let first = encode(&state(), &meta(), &header).unwrap();
        assert_eq!(first, encode(&state(), &meta(), &header).unwrap());
    }
}

#[test]
fn uncompressed_json_is_readable_in_a_text_editor() {
    let text = String::from_utf8(json(Compression::None)).unwrap();
    assert!(text.lines().count() > 10, "one value per line:\n{text}");
    let doc: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(doc["upsave"]["container_version"], 2);
    assert_eq!(doc["upsave"]["format"], 1);
    assert_eq!(doc["upsave"]["schema_version"], 0x0203);
    assert_eq!(
        doc["upsave"]["schema_hash"],
        "a0a1a2a3a4a5a6a7a8a9aaabacadaeaf"
    );
    assert_eq!(doc["meta"]["slot_name"], "Game 1");
    assert_eq!(doc["meta"]["screenshot"], "AQIDBA==");
    assert_eq!(doc["data"]["name"], "Ada");
    assert_eq!(doc["data"]["pet"]["Cat"]["lives"], 9);
}

#[test]
fn compressed_text_opens_with_the_compressor() {
    let mut text = String::new();
    lz4_flex::frame::FrameDecoder::new(json(Compression::Fast).as_slice())
        .read_to_string(&mut text)
        .unwrap();
    assert_eq!(text.as_bytes(), json(Compression::None));
    #[cfg(feature = "zstd")]
    assert_eq!(
        zstd::decode_all(json(Compression::Small).as_slice()).unwrap(),
        json(Compression::None)
    );
}

#[test]
fn edited_text_gives_digest_mismatch() {
    let text = String::from_utf8(json(Compression::None)).unwrap();
    let edits = [
        ("\"Ada\"", "\"Bob\""),
        ("\"Game 1\"", "\"Game 2\""),
        ("\"schema_version\": 515", "\"schema_version\": 514"),
        ("\"container_version\": 2", "\"container_version\": 1"),
        ("\"container_version\": 2", "\"container_version\": 3"),
        ("\"format\": 1", "\"format\": 2"),
        ("\"a0a1", "\"b0a1"),
    ];
    for (from, to) in edits {
        let edited = text.replacen(from, to, 1);
        assert_ne!(edited, text, "{from} not found");
        let result = decode::<State>(edited.as_bytes());
        assert!(
            matches!(result, Err(Error::DigestMismatch)),
            "{to}: {result:?}"
        );
    }
}

#[test]
fn reformatted_text_still_loads() {
    let text = String::from_utf8(json(Compression::None)).unwrap();
    let compact = without_spacing(&text);
    assert!(compact.len() < text.len());
    assert_eq!(decode::<State>(compact.as_bytes()).unwrap().value, state());
}

#[cfg(feature = "ron")]
#[test]
fn ron_digest_covers_names_and_strings_but_not_spacing() {
    let text = String::from_utf8(
        encode(&state(), &meta(), &header(Format::Ron, Compression::None)).unwrap(),
    )
    .unwrap();
    for (from, to) in [("Cat(", "Dog("), ("\"Ada\"", "\"A da\"")] {
        let edited = text.replacen(from, to, 1);
        assert_ne!(edited, text, "{from} not found");
        let result = decode::<serde::de::IgnoredAny>(edited.as_bytes());
        assert!(
            matches!(result, Err(Error::DigestMismatch)),
            "{to}: {result:?}"
        );
    }
    let respaced = text.replace("    ", "\t").replacen("Cat(", "Cat (", 1);
    assert_eq!(decode::<State>(respaced.as_bytes()).unwrap().value, state());
}

#[cfg(feature = "ron")]
#[test]
fn ron_digest_reads_a_quote_char_as_a_char() {
    let value = ('"', "a b".to_string());
    let header = header(Format::Ron, Compression::None);
    let text = String::from_utf8(encode(&value, &meta(), &header).unwrap()).unwrap();
    let respaced = text.replace("    ", "\t");
    assert_ne!(respaced, text);
    assert_eq!(
        decode::<(char, String)>(respaced.as_bytes()).unwrap().value,
        value
    );
    let edited = text.replacen("a b", "a  b", 1);
    let result = decode::<(char, String)>(edited.as_bytes());
    assert!(matches!(result, Err(Error::DigestMismatch)), "{result:?}");
}

#[cfg(feature = "toml")]
#[test]
fn value_the_format_cannot_hold_gives_encode_error() {
    let result = encode(
        &u128::MAX,
        &meta(),
        &header(Format::Toml, Compression::None),
    );
    assert!(matches!(result, Err(Error::Encode(_))), "{result:?}");
}

/// `serde_json` writes the text of a `RawValue` as it is, and any type can take its form.
#[test]
fn json_that_does_not_parse_is_not_written() {
    struct Raw(&'static str);
    impl Serialize for Raw {
        fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            use serde::ser::SerializeStruct;
            let name = "$serde_json::private::RawValue";
            let mut raw = s.serialize_struct(name, 1)?;
            raw.serialize_field(name, self.0)?;
            raw.end()
        }
    }
    let header = header(Format::Json, Compression::None);
    assert!(encode(&Raw("[1, 2]"), &meta(), &header).is_ok());
    for text in ["", "[1,", "1 2", "\"open", "1}"] {
        let result = encode(&Raw(text), &meta(), &header);
        assert!(
            matches!(result, Err(Error::Encode(_))),
            "{text}: {result:?}"
        );
    }
    #[cfg(feature = "encrypt")]
    for text in ["[1,", "\"open", "1}"] {
        let keys = upsave::KeyRing::new(1, [1; 32]);
        let result = upsave::encode_encrypted(&Raw(text), &meta(), &header, &keys);
        assert!(matches!(result, Err(Error::Encode(_))), "{text}: encrypted");
    }
}

/// `data = 5` would come before the tables that tell a TOML save.
#[cfg(feature = "toml")]
#[test]
fn toml_with_a_root_other_than_a_table_is_not_written() {
    let header = header(Format::Toml, Compression::None);
    for result in [
        encode(&5, &meta(), &header),
        encode(&vec![1, 2], &meta(), &header),
        encode(&Pet::None, &meta(), &header),
        encode(&None::<State>, &meta(), &header),
    ] {
        assert!(matches!(result, Err(Error::Encode(_))), "{result:?}");
    }
    let tables = vec![state(), state()];
    let bytes = encode(&tables, &meta(), &header).unwrap();
    assert_eq!(decode::<Vec<State>>(&bytes).unwrap().value, tables);
}

#[test]
fn text_with_another_version_or_format_is_unsupported() {
    let text = without_spacing(&String::from_utf8(json(Compression::None)).unwrap());
    let at = text.find("\"digest\":\"").unwrap() + "\"digest\":\"".len();
    let without_digest = [&text[..at], &text[at + 16..]].concat();
    for (from, to) in [
        ("\"container_version\":2", "\"container_version\":2"),
        ("\"container_version\":2", "\"container_version\":3"),
        ("\"container_version\":2", "\"container_version\":0"),
        ("\"format\":1", "\"format\":0"),
    ] {
        let altered = without_digest.replacen(from, to, 1);
        let digest = xxhash_rust::xxh3::xxh3_64(altered.as_bytes());
        let altered = format!("{}{digest:016x}{}", &altered[..at], &altered[at..]);
        let result = decode::<State>(altered.as_bytes());
        match from == to {
            true => assert_eq!(altered, text),
            false => assert!(
                matches!(result, Err(Error::UnsupportedContainer)),
                "{to}: {result:?}"
            ),
        }
    }
}

#[test]
fn read_meta_reads_a_text_file() {
    for compression in compressions() {
        let (header, meta) = read_meta(json(compression).as_slice()).unwrap();
        assert_eq!(header, self::header(Format::Json, compression));
        assert_eq!(meta, self::meta());
    }
}

#[cfg(feature = "msgpack")]
#[test]
fn message_pack_uses_the_binary_container() {
    let bytes = encode(
        &state(),
        &meta(),
        &header(Format::MessagePack, Compression::None),
    )
    .unwrap();
    assert_eq!(&bytes[..4], b"UPSV");
    assert_eq!(bytes[6], 3, "format");
}

#[test]
fn text_file_is_kept_as_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot1.json");
    write_with_backups(&path, &json(Compression::None), 2).unwrap();
    write_with_backups(&path, &json(Compression::Fast), 2).unwrap();
    assert_eq!(
        fs::read(backup_path(&path, 1)).unwrap(),
        json(Compression::None)
    );
}
