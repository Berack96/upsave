//! What is written in JSON is read back exactly, whatever type reads it.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use upsave::{Compression, Error, Format, Header, Meta, decode, encode};

const HEADER: Header = Header {
    format: Format::Json,
    compression: Compression::Fast,
    schema_version: 1,
    schema_hash: [0; 16],
};

fn round_trip<T: Serialize + serde::de::DeserializeOwned>(value: &T) -> T {
    let bytes = encode(value, &Meta::default(), &HEADER).unwrap();
    decode::<T>(&bytes).unwrap().value
}

/// Finite floats with random bits.
fn floats(count: usize) -> impl Iterator<Item = f64> {
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    std::iter::repeat_with(move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        f64::from_bits(seed)
    })
    .filter(|f| f.is_finite())
    .take(count)
}

#[test]
fn floats_keep_every_bit() {
    let mut doubles: Vec<f64> = floats(20_000).collect();
    doubles.extend(floats(20_000).map(|f| (f.to_bits() >> 12) as f64 / 1e13));
    doubles.extend([
        0.0,
        -0.0,
        f64::MIN_POSITIVE,
        5e-324,
        f64::MAX,
        f64::MIN,
        1e22,
        3.0,
    ]);
    let singles: Vec<f32> = (floats(20_000).map(|f| f32::from_bits(f.to_bits() as u32)))
        .filter(|f| f.is_finite())
        .collect();
    let loaded = round_trip(&(doubles.clone(), singles.clone()));
    assert!(
        loaded
            .0
            .iter()
            .zip(&doubles)
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );
    assert!(
        loaded
            .1
            .iter()
            .zip(&singles)
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Key(f64);

impl Eq for Key {}

impl Ord for Key {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

impl PartialOrd for Key {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
enum Shape {
    Empty,
    Circle(f64),
    Line(f64, i128),
    Box { side: f64, tag: char },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind")]
enum Tagged {
    Move { by: f64 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
enum Untagged {
    Int(i64),
    Float(f64),
    Many(Vec<Untagged>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Speed {
    speed: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Everything {
    some: Option<f64>,
    none: Option<f64>,
    unit: (),
    newtype: Key,
    keys: BTreeMap<Key, f64>,
    numbers: BTreeMap<i8, bool>,
    shapes: Vec<Shape>,
    tagged: Tagged,
    untagged: Vec<Untagged>,
    #[serde(flatten)]
    flat: Speed,
    any: serde_json::Value,
}

#[test]
fn every_kind_of_type_is_read_exactly() {
    for f in floats(300).chain([0.00039430133835633677]) {
        let value = Everything {
            some: Some(f),
            none: None,
            unit: (),
            newtype: Key(f),
            keys: [(Key(f), f), (Key(1.0), 2.0)].into(),
            numbers: [(-3, true), (7, false)].into(),
            shapes: vec![
                Shape::Empty,
                Shape::Circle(f),
                Shape::Line(f, i128::MIN),
                Shape::Box { side: f, tag: '"' },
            ],
            tagged: Tagged::Move { by: f },
            untagged: vec![
                Untagged::Int(i64::MIN),
                Untagged::Many(vec![Untagged::Float(f), Untagged::Int(5)]),
            ],
            flat: Speed { speed: f },
            any: serde_json::json!({"a": [f, null, true, "x", u64::MAX, -1], "b": {}}),
        };
        assert_eq!(round_trip(&value), value);
    }
}

#[test]
fn a_string_is_not_a_number() {
    let bytes = encode(&"1.5", &Meta::default(), &HEADER).unwrap();
    assert!(matches!(decode::<f64>(&bytes), Err(Error::Decode(_))));
    assert!(matches!(decode::<Untagged>(&bytes), Err(Error::Decode(_))));
}

/// Dynamic values are read with a depth of their own, starting again at each level.
#[test]
fn json_too_deep_to_load_is_not_written() {
    let nested = |depth: usize| (0..depth).fold(serde_json::json!(0.1), |v, _| [v].into());
    let value = nested(126);
    assert_eq!(round_trip(&value), value);
    for depth in [127, 5000] {
        // Built and dropped without recursion.
        let text = format!("{}0{}", "[".repeat(depth), "]".repeat(depth));
        let value = serde_json::value::RawValue::from_string(text).unwrap();
        match encode(&value, &Meta::default(), &HEADER) {
            Err(Error::Encode(message)) => assert!(message.contains("nesting"), "{message}"),
            result => panic!("{depth}: {result:?}"),
        }
    }
}
