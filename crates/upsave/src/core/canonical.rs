//! The canonical text of a JSON document of version 1, which its digest covers.

use std::borrow::Cow;
use std::fmt;
use std::sync::LazyLock;

use serde::de::{DeserializeSeed, Deserializer, Error, IgnoredAny, MapAccess, SeqAccess, Visitor};

/// The text `serde_json` writes for `json` read as a `serde_json::Value`, without the digest of
/// the header. That `Value` could take a hundred times the memory of the text: here only the text
/// is kept.
pub(super) fn canonical_json(json: &[u8]) -> serde_json::Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut reader = serde_json::Deserializer::from_slice(json);
    let skip = &["upsave", "digest"];
    Canonical {
        out: &mut out,
        skip,
    }
    .deserialize(&mut reader)?;
    reader.end()?;
    Ok(out)
}

/// `false` if a crate of the game enables `preserve_order` of `serde_json`: its objects, and so
/// the digests, keep the order of the file.
static SORTED: LazyLock<bool> = LazyLock::new(|| {
    let keys = ["b", "a"].map(|k| (k.to_string(), serde_json::Value::Null));
    let map = serde_json::Map::from_iter(keys);
    map.keys().next().is_some_and(|k| k == "a")
});

/// Key of the object `serde_json` passes for a number, and reads as one, if a crate of the game
/// enables `arbitrary_precision`: otherwise it is a key like any other.
const NUMBER: &str = "$serde_json::private::Number";

pub(super) static ARBITRARY_PRECISION: LazyLock<bool> = LazyLock::new(|| {
    let json = format!(r#"{{"{NUMBER}":"1"}}"#);
    serde_json::from_str::<serde_json::Value>(&json).is_ok_and(|value| value.is_number())
});

/// A `Value` reads an object that starts with this key as the JSON in its string.
pub(super) const RAW: &str = "$serde_json::private::RawValue";

/// Writes to `out` the value it reads.
struct Canonical<'a> {
    out: &'a mut Vec<u8>,
    /// Path of the field left out.
    skip: &'static [&'static str],
}

impl<'de> DeserializeSeed<'de> for Canonical<'_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, reader: D) -> Result<(), D::Error> {
        reader.deserialize_any(self)
    }
}

impl Canonical<'_> {
    fn write<E: Error>(self, value: impl serde::Serialize) -> Result<(), E> {
        serde_json::to_writer(self.out, &value).map_err(E::custom)
    }
}

impl<'de> Visitor<'de> for Canonical<'_> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("any JSON value")
    }

    fn visit_unit<E: Error>(self) -> Result<(), E> {
        self.write(())
    }

    fn visit_bool<E: Error>(self, value: bool) -> Result<(), E> {
        self.write(value)
    }

    fn visit_i64<E: Error>(self, value: i64) -> Result<(), E> {
        self.write(value)
    }

    fn visit_u64<E: Error>(self, value: u64) -> Result<(), E> {
        self.write(value)
    }

    fn visit_f64<E: Error>(self, value: f64) -> Result<(), E> {
        self.write(value)
    }

    fn visit_str<E: Error>(self, value: &str) -> Result<(), E> {
        self.write(value)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<(), A::Error> {
        self.out.push(b'[');
        let start = self.out.len();
        loop {
            let end = self.out.len();
            if end > start {
                self.out.push(b',');
            }
            let item = Canonical {
                out: &mut *self.out,
                skip: &[],
            };
            if items.next_element_seed(item)?.is_none() {
                self.out.truncate(end);
                break;
            }
        }
        self.out.push(b']');
        Ok(())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut entries: A) -> Result<(), A::Error> {
        let object = self.out.len();
        self.out.push(b'{');
        // Where each `"key":value,` starts.
        let mut starts = Vec::new();
        let mut first = true;
        while let Some(key) = entries.next_key::<Cow<str>>()? {
            if std::mem::take(&mut first) {
                if key == NUMBER && *ARBITRARY_PRECISION {
                    let number: String = entries.next_value()?;
                    self.out.truncate(object);
                    self.out.extend_from_slice(number.as_bytes());
                    return Ok(());
                }
                if key == RAW {
                    let json: String = entries.next_value()?;
                    self.out.truncate(object);
                    let mut reader = serde_json::Deserializer::from_str(&json);
                    return self
                        .deserialize(&mut reader)
                        .and_then(|()| reader.end())
                        .map_err(A::Error::custom);
                }
            }
            let skip = match self.skip {
                [only] if *only == key => {
                    entries.next_value::<IgnoredAny>()?;
                    continue;
                }
                [first, rest @ ..] if *first == key => rest,
                _ => &[],
            };
            starts.push(self.out.len());
            serde_json::to_writer(&mut *self.out, &key).map_err(A::Error::custom)?;
            self.out.push(b':');
            entries.next_value_seed(Canonical {
                out: &mut *self.out,
                skip,
            })?;
            self.out.push(b',');
        }
        if *SORTED {
            sort(self.out, &starts);
        }
        if self.out.last() == Some(&b',') {
            self.out.pop();
        }
        self.out.push(b'}');
        Ok(())
    }
}

/// Sorts by key the entries at the end of `out`, keeping the last one of each key.
fn sort(out: &mut Vec<u8>, starts: &[usize]) {
    let Some(&first) = starts.first() else {
        return;
    };
    if starts
        .windows(2)
        .all(|pair| key(&out[pair[0]..]) < key(&out[pair[1]..]))
    {
        return;
    }
    let mut order: Vec<usize> = (0..starts.len()).collect();
    order.sort_by(|&a, &b| key(&out[starts[a]..]).cmp(&key(&out[starts[b]..])));
    let mut sorted = Vec::with_capacity(out.len() - first);
    for (n, &i) in order.iter().enumerate() {
        let next = order.get(n + 1);
        if next.is_some_and(|&next| key(&out[starts[i]..]) == key(&out[starts[next]..])) {
            continue;
        }
        let end = starts.get(i + 1).copied().unwrap_or(out.len());
        sorted.extend_from_slice(&out[starts[i]..end]);
    }
    out.truncate(first);
    out.append(&mut sorted);
}

/// The key at the start of `entry`, without its escapes.
fn key(entry: &[u8]) -> Cow<'_, [u8]> {
    let text = &entry[1..];
    let end = text.iter().position(|b| matches!(b, b'"' | b'\\'));
    match end {
        Some(end) if text[end] == b'"' => Cow::Borrowed(&text[..end]),
        _ => serde_json::Deserializer::from_slice(entry)
            .into_iter::<String>()
            .next()
            .and_then(Result::ok)
            .unwrap_or_default()
            .into_bytes()
            .into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_is_the_one_of_a_value() {
        let objects = [
            r##"{"upsave":{"z":1,"digest":"x"},"data":{"b":[],"a":{},"":null}}"##,
            r##" { "digest" : [ {"digest":1} , true ] , "a" : "\u00e8\n\ud83d\udc08" } "##,
            r##"{"b":1,"a":2,"b":{"c":3,"c":[4]},"\"":5,"!":6,"#":7,"\u0062":8}"##,
            r##"{"n":[-0,-0.0,1e5,1e16,18446744073709551615,18446744073709551616,-9223372036854775809]}"##,
            // Keys `serde_json` uses for itself.
            r##"{"a":{"$serde_json::private::Number":"12"},"b":{"$serde_json::private::RawValue":"{\"d\":1, \"c\":2}"}}"##,
            r##"{"a":{"b":1,"$serde_json::private::RawValue":"x","$serde_json::private::Number":"12"}}"##,
            // Read by `serde_json` with another last digit: old digests cover that one.
            r##"{"n":0.00039430133835633677}"##,
        ];
        for json in objects {
            let mut value: serde_json::Value = serde_json::from_str(json).unwrap();
            if let Some(upsave) = value.get_mut("upsave") {
                upsave.as_object_mut().unwrap().remove("digest");
            }
            assert_eq!(
                String::from_utf8(canonical_json(json.as_bytes()).unwrap()).unwrap(),
                value.to_string()
            );
        }
        for json in ["{", "{}x", r#"{"a" 1}"#, r#"{"a":1,}"#, "[1 2]"] {
            assert!(canonical_json(json.as_bytes()).is_err(), "{json}");
        }
    }
}
