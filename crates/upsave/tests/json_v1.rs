//! JSON files of `container_version` 1, written by the code that had it, still load.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use upsave::{
    Compression, Error, Format, Header, Meta, Source, backup_path, decode, encode, load_or_recover,
    read_meta, replace_meta, verify, write_with_backups,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
enum Pet {
    None,
    Cat { lives: u8 },
    Dog(String, f64),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct State {
    name: String,
    decimals: Vec<f64>,
    singles: Vec<f32>,
    pets: Vec<Pet>,
    slots: BTreeMap<u32, Option<i64>>,
}

/// With numbers `serde_json` reads with another last digit.
fn state() -> State {
    let mut decimals: Vec<f64> = (1..200).map(|i| 1.0 / f64::from(i * 7919)).collect();
    decimals.extend([0.00039430133835633677, -0.0, 1e300, f64::MIN_POSITIVE, 0.1]);
    State {
        name: "Città \"di\"\n🐈".into(),
        singles: decimals
            .iter()
            .map(|&f| f as f32)
            .filter(|f| f.is_finite())
            .collect(),
        decimals,
        pets: vec![
            Pet::None,
            Pet::Cat { lives: 9 },
            Pet::Dog("Rex".into(), 1.0 / 3.0),
        ],
        slots: [(2, None), (10, Some(i64::MIN))].into(),
    }
}

fn meta() -> Meta {
    Meta {
        slot_name: "Game 1".into(),
        saved_at: 1_763_000_000,
        play_time_secs: 3_725,
        fields: [("level".to_string(), "Forest".to_string())].into(),
        screenshot: Some((0..=255).collect()),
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

fn golden(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../tests/golden/{name}"))
}

const FILES: [(&str, Compression); 2] = [
    ("v1-json-none.sav", Compression::None),
    ("v1-json-lz4.sav", Compression::Fast),
];

/// `==` on floats does not tell `-0.0` from `0.0`.
fn bits(state: &State) -> (Vec<u64>, Vec<u32>) {
    (
        state.decimals.iter().map(|f| f.to_bits()).collect(),
        state.singles.iter().map(|f| f.to_bits()).collect(),
    )
}

#[test]
fn golden_json_files_of_version_1_load_with_exact_numbers() {
    for (name, compression) in FILES {
        let bytes = fs::read(golden(name)).unwrap();
        let loaded = decode::<State>(&bytes).unwrap();
        assert_eq!(loaded.header, header(Format::Json, compression), "{name}");
        assert_eq!(loaded.meta, meta(), "{name}");
        assert_eq!(loaded.value, state(), "{name}");
        assert_eq!(bits(&loaded.value), bits(&state()), "{name}");
        assert_eq!(read_meta(bytes.as_slice()).unwrap().1, meta(), "{name}");
        assert!(verify(&bytes).unwrap(), "{name}");
    }
}

/// Version 1 took a missing screenshot as none.
#[test]
fn a_file_of_version_1_can_lack_the_screenshot() {
    let text = r#"{"data":1,"meta":{"fields":{},"play_time_secs":0,"saved_at":0,"slot_name":""},"upsave":{"container_version":1,DIGEST"format":1,"schema_hash":"00000000000000000000000000000000","schema_version":0}}"#;
    let digest = xxhash_rust::xxh3::xxh3_64(text.replace("DIGEST", "").as_bytes());
    let text = text.replace("DIGEST", &format!(r#""digest":"{digest:016x}","#));
    let loaded = decode::<u8>(text.as_bytes()).unwrap();
    assert_eq!((loaded.value, loaded.meta), (1, Meta::default()));
}

#[test]
fn a_damaged_file_of_version_1_is_detected() {
    let text = fs::read_to_string(golden(FILES[0].0)).unwrap();
    for (from, to) in [
        ("\"container_version\": 1", "\"container_version\": 2"),
        ("\"lives\": 9", "\"lives\": 8"),
        ("      255\n", "      254\n"),
    ] {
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
fn a_file_of_version_1_becomes_a_backup_and_is_recovered() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot1.sav");
    for (name, compression) in FILES {
        let old = fs::read(golden(name)).unwrap();
        fs::write(&path, &old).unwrap();
        let new = encode(&state(), &meta(), &header(Format::Json, compression)).unwrap();
        write_with_backups(&path, &new, 1).unwrap();
        assert_eq!(fs::read(backup_path(&path, 1)).unwrap(), old, "{name}");
        fs::write(&path, &new[..new.len() / 2]).unwrap();
        let (loaded, source) = load_or_recover::<State>(&path, 1).unwrap();
        assert_eq!((loaded.value, source), (state(), Source::Backup(1)));
    }
}

#[test]
fn new_metadata_writes_a_file_of_version_1_as_the_current_version() {
    for (name, compression) in FILES {
        let old = fs::read(golden(name)).unwrap();
        let new = encode(&state(), &meta(), &header(Format::Json, compression)).unwrap();
        assert_ne!(old, new, "{name}");
        assert_eq!(replace_meta(&old, &meta()).unwrap(), new, "{name}");
    }
}
