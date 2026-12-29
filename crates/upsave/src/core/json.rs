//! Dynamic values as the JSON `serde` writes and reads for the Rust types their schema describes.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt;

use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::ser::{Error as _, SerializeMap};
use serde::{Serialize, Serializer};
use serde_json::value::RawValue;

use super::value::{Fail, Step, components, float_of, key_order, named, nest, spend};
use crate::{Field, Limits, Result, Schema, Type, TypeDef, Value};

/// A value already checked against its type by `encode_value`.
pub(super) struct Typed<'a> {
    pub schema: &'a Schema,
    pub ty: &'a Type,
    pub value: &'a Value,
}

impl Serialize for Typed<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        let schema = self.schema;
        let typed = |ty, value| Typed { schema, ty, value };
        // `serde_json` would write `null`, which does not load.
        let finite = |f: f64| match f.is_finite() {
            true => Ok(f),
            false => Err(S::Error::custom(
                "JSON cannot hold an infinite or NaN number",
            )),
        };
        match (self.ty, self.value) {
            (_, Value::Null) => s.serialize_none(),
            (Type::Option(inner), value) => typed(inner, value).serialize(s),
            // Rounded first: a large `f64` becomes infinite.
            (Type::F32, value) => {
                let f = float_of(value).unwrap_or(f64::NAN) as f32;
                finite(f.into())?;
                s.serialize_f32(f)
            }
            (Type::F64, value) => s.serialize_f64(finite(float_of(value).unwrap_or(f64::NAN))?),
            (_, Value::Bool(b)) => s.serialize_bool(*b),
            (_, Value::Int(i)) => s.serialize_i64(*i),
            (_, Value::UInt(u)) => s.serialize_u64(*u),
            (_, Value::String(text)) => s.serialize_str(text),
            (Type::List(inner), Value::List(items)) => {
                s.collect_seq(items.iter().map(|item| typed(inner, item)))
            }
            // The components of a Godot value type.
            (_, Value::List(items)) => {
                s.collect_seq(items.iter().map(|item| typed(&Type::F32, item)))
            }
            (Type::Map(key_ty, value_ty), Value::Map(entries)) => {
                let mut sorted: Vec<_> = entries.iter().collect();
                sorted.sort_by(|a, b| key_order(&a.0, &b.0));
                s.collect_map(
                    sorted
                        .into_iter()
                        .map(|(k, v)| (typed(key_ty, k), typed(value_ty, v))),
                )
            }
            (Type::Ref(name), value) => {
                let def = schema.types.get(name);
                match (def, value) {
                    (Some(TypeDef::Struct(fields)), Value::Struct(values)) => Fields {
                        schema,
                        fields,
                        values,
                    }
                    .serialize(s),
                    (Some(TypeDef::Enum(variants)), Value::Enum { variant, fields }) => {
                        match variants.iter().find(|v| &v.name == variant) {
                            Some(v) if !v.fields.is_empty() => {
                                let content = Fields {
                                    schema,
                                    fields: &v.fields,
                                    values: fields,
                                };
                                s.collect_map([(variant, content)])
                            }
                            _ => s.serialize_str(variant),
                        }
                    }
                    _ => Err(S::Error::custom(format!("expected {name}"))),
                }
            }
            (ty, _) => Err(S::Error::custom(format!("expected {ty:?}"))),
        }
    }
}

/// The fields of a struct or of an enum variant.
struct Fields<'a> {
    schema: &'a Schema,
    fields: &'a [Field],
    values: &'a BTreeMap<String, Value>,
}

/// Whether the fields are the ones of a Rust tuple, which `serde` writes without names.
fn is_tuple(fields: &[Field]) -> bool {
    fields.first().is_some_and(|f| f.name == "0")
}

impl<'a> Serialize for Fields<'a> {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        let typed = |field: &'a Field| Typed {
            schema: self.schema,
            ty: &field.ty,
            value: &self.values[&field.name],
        };
        match self.fields {
            [only] if is_tuple(self.fields) => typed(only).serialize(s),
            fields if is_tuple(fields) => s.collect_seq(fields.iter().map(typed)),
            fields => {
                let mut map = s.serialize_map(Some(fields.len()))?;
                for field in fields {
                    map.serialize_entry(&field.name, &typed(field))
                        .map_err(|e| S::Error::custom(format!("{}: {e}", field.name)))?;
                }
                map.end()
            }
        }
    }
}

/// Decodes `json` as the root type of `schema`; `max_payload` bounds, roughly, the memory of the
/// decoded values.
pub(super) fn decode_json(schema: &Schema, json: &[u8], limits: &Limits) -> Result<Value> {
    let mut reader = Reader {
        schema,
        budget: limits.max_payload,
    };
    std::str::from_utf8(json)
        .map_err(|_| Fail::new("invalid UTF-8"))
        .and_then(|text| reader.value(&schema.root, text, 0))
        .map_err(|f| f.into_decode(limits.max_payload))
}

// shortcut: each level of nesting scans its text again; read in one pass with `DeserializeSeed`
// if large saves load slowly.
struct Reader<'a> {
    schema: &'a Schema,
    /// Memory the values decoded from here on may still take, in bytes.
    budget: usize,
}

/// The items of an array, with empty keys, or the entries of an object: at most `max`, checked
/// before collecting more.
struct Entries<'a> {
    max: usize,
    too_many: &'a Cell<bool>,
}

type Texts<'de> = Vec<(String, &'de RawValue)>;

impl Entries<'_> {
    fn push<'de, E: serde::de::Error>(
        &self,
        entries: &mut Texts<'de>,
        entry: (String, &'de RawValue),
    ) -> std::result::Result<(), E> {
        if entries.len() == self.max {
            self.too_many.set(true);
            return Err(E::custom("too many values"));
        }
        entries.push(entry);
        Ok(())
    }
}

impl<'de> Visitor<'de> for Entries<'_> {
    type Value = Texts<'de>;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("an array or an object")
    }

    fn visit_seq<A: SeqAccess<'de>>(
        self,
        mut items: A,
    ) -> std::result::Result<Self::Value, A::Error> {
        let mut entries = Vec::new();
        while let Some(item) = items.next_element()? {
            self.push(&mut entries, (String::new(), item))?;
        }
        Ok(entries)
    }

    fn visit_map<A: MapAccess<'de>>(
        self,
        mut items: A,
    ) -> std::result::Result<Self::Value, A::Error> {
        let mut entries = Vec::new();
        while let Some(entry) = items.next_entry()? {
            self.push(&mut entries, entry)?;
        }
        Ok(entries)
    }
}

fn parse<'a, T: Deserialize<'a>>(text: &'a str) -> Step<T> {
    serde_json::from_str(text).map_err(|e| Fail::new(e.to_string()))
}

/// Parsed by the standard library: `serde_json` without `float_roundtrip` can miss the last digit.
fn float<T: std::str::FromStr + Into<f64>>(text: &str) -> Step<Value> {
    match text.parse::<T>().map(Into::into) {
        Ok(f) if f.is_finite() => Ok(Value::Float(f)),
        _ => Err(Fail::new("expected a number")),
    }
}

impl Reader<'_> {
    /// The items of the array `text`, or the entries of the object `text` if `object`: no more
    /// than the budget has room for.
    fn entries<'a>(&self, text: &'a str, object: bool) -> Step<Texts<'a>> {
        let too_many = Cell::new(false);
        let entries = Entries {
            max: self.budget / size_of::<Value>(),
            too_many: &too_many,
        };
        let mut json = serde_json::Deserializer::from_str(text);
        let result = match object {
            true => json.deserialize_map(entries),
            false => json.deserialize_seq(entries),
        };
        result
            .and_then(|entries| json.end().map(|_| entries))
            .map_err(|e| match too_many.get() {
                true => Fail::too_large(),
                false => Fail::new(e.to_string()),
            })
    }

    fn value(&mut self, ty: &Type, text: &str, depth: usize) -> Step<Value> {
        let depth = nest(ty, depth)?;
        // An option is one `Value`: the inner one, or `Null`.
        if !matches!(ty, Type::Option(_)) || text == "null" {
            spend(&mut self.budget, size_of::<Value>())?;
        }
        Ok(match ty {
            Type::Bool => Value::Bool(parse(text)?),
            Type::U8 => Value::UInt(parse::<u8>(text)?.into()),
            Type::U16 => Value::UInt(parse::<u16>(text)?.into()),
            Type::U32 => Value::UInt(parse::<u32>(text)?.into()),
            Type::U64 => Value::UInt(parse(text)?),
            Type::I8 => Value::Int(parse::<i8>(text)?.into()),
            Type::I16 => Value::Int(parse::<i16>(text)?.into()),
            Type::I32 => Value::Int(parse::<i32>(text)?.into()),
            Type::I64 => Value::Int(parse(text)?),
            Type::F32 => float::<f32>(text)?,
            Type::F64 => float::<f64>(text)?,
            Type::String | Type::StringName => self.string(parse(text)?)?,
            Type::Vector2
            | Type::Vector3
            | Type::Vector4
            | Type::Color
            | Type::Rect2
            | Type::Quaternion => {
                let items = self.entries(text, false)?;
                if components(ty) != Some(items.len()) {
                    return Err(Fail::new(format!("expected {ty:?}")));
                }
                self.list(&Type::F32, items, depth)?
            }
            Type::Option(_) if text == "null" => Value::Null,
            Type::Option(inner) => self.value(inner, text, depth)?,
            Type::List(inner) => self.list(inner, self.entries(text, false)?, depth)?,
            Type::Map(key_ty, value_ty) => {
                let texts = self.entries(text, true)?;
                // Taken for all of them now, and given back to each one as it is read.
                let each = 2 * size_of::<Value>();
                spend(&mut self.budget, texts.len() * each)?;
                let mut entries = Vec::new();
                for (key, value) in texts {
                    self.budget += each;
                    let value = self
                        .value(value_ty, value.get(), depth)
                        .map_err(|f| f.at(key.clone()))?;
                    let key = match **key_ty {
                        Type::String => {
                            spend(&mut self.budget, size_of::<Value>())?;
                            self.string(key)?
                        }
                        // The text of the key is the JSON of the integer or bool.
                        _ => self
                            .value(key_ty, &key, depth)
                            .map_err(|f| f.at(format!("key {key}")))?,
                    };
                    entries.push((key, value));
                }
                entries.sort_by(|a, b| key_order(&a.0, &b.0));
                if entries
                    .windows(2)
                    .any(|w| key_order(&w[0].0, &w[1].0).is_eq())
                {
                    return Err(Fail::new("the same key twice"));
                }
                Value::Map(entries)
            }
            Type::Ref(name) => match named(self.schema, name)? {
                TypeDef::Struct(fields) => Value::Struct(self.fields(fields, text, depth)?),
                TypeDef::Enum(variants) => {
                    let (variant, content) = match text.starts_with('"') {
                        true => (parse(text)?, None),
                        false => match <[_; 1]>::try_from(self.entries(text, true)?) {
                            Ok([(variant, content)]) => (variant, Some(content)),
                            _ => return Err(Fail::new(format!("expected a variant of {name}"))),
                        },
                    };
                    let Some(found) = variants.iter().find(|v| v.name == variant) else {
                        return Err(Fail::new(format!("{name} has no variant {variant}")));
                    };
                    let content = content.map_or("{}", |c| c.get());
                    let fields = self
                        .fields(&found.fields, content, depth)
                        .map_err(|f| f.at(variant.clone()))?;
                    Value::Enum { variant, fields }
                }
            },
        })
    }

    fn string(&mut self, text: String) -> Step<Value> {
        spend(&mut self.budget, text.len())?;
        Ok(Value::String(text))
    }

    fn list(&mut self, ty: &Type, items: Texts, depth: usize) -> Step<Value> {
        // Taken for all of them now, and given back to each one as it is read.
        spend(&mut self.budget, items.len() * size_of::<Value>())?;
        let mut values = Vec::new();
        for (i, (_, item)) in items.iter().enumerate() {
            self.budget += size_of::<Value>();
            values.push(
                self.value(ty, item.get(), depth)
                    .map_err(|f| f.at(i.to_string()))?,
            );
        }
        Ok(Value::List(values))
    }

    fn fields(
        &mut self,
        fields: &[Field],
        text: &str,
        depth: usize,
    ) -> Step<BTreeMap<String, Value>> {
        let mut texts: BTreeMap<String, &str> = match fields {
            [only] if is_tuple(fields) => [(only.name.clone(), text)].into(),
            _ if is_tuple(fields) => (self.entries(text, false)?.into_iter())
                .enumerate()
                .map(|(i, (_, item))| (i.to_string(), item.get()))
                .collect(),
            _ => (self.entries(text, true)?.into_iter())
                .map(|(name, item)| (name, item.get()))
                .collect(),
        };
        if let Some(extra) = texts.keys().find(|k| !fields.iter().any(|f| &f.name == *k)) {
            return Err(Fail::new(format!("unknown field {extra}")));
        }
        let mut values = BTreeMap::new();
        for field in fields {
            let Some(text) = texts.remove(&field.name) else {
                return Err(Fail::new(format!("missing field {}", field.name)));
            };
            let value = self
                .value(&field.ty, text, depth)
                .map_err(|f| f.at(field.name.clone()))?;
            values.insert(field.name.clone(), value);
        }
        Ok(values)
    }
}

#[cfg(test)]
mod tests {
    use super::super::value::memory;
    use super::*;
    use crate::{Error, decode_value_with, encode_value};

    /// Writing counts the memory of a value without reading it back: the count must be the same.
    #[test]
    fn memory_is_what_the_readers_count() {
        let schema = Schema::from_json(
            r#"{"root":{"ref":"All"},"types":{
                "All":{"struct":[
                    {"name":"flag","type":"bool"}, {"name":"int","type":"i64"},
                    {"name":"float","type":"f64"}, {"name":"text","type":"string"},
                    {"name":"color","type":"color"}, {"name":"none","type":{"option":"u8"}},
                    {"name":"some","type":{"option":{"ref":"Empty"}}},
                    {"name":"names","type":{"map":["string",{"list":"string_name"}]}},
                    {"name":"ids","type":{"map":["u32","vector2"]}},
                    {"name":"empties","type":{"list":{"ref":"Empty"}}},
                    {"name":"choices","type":{"list":{"ref":"Choice"}}}
                ]},
                "Empty":{"struct":[]},
                "Choice":{"enum":[
                    {"name":"Unit","fields":[]},
                    {"name":"One","fields":[{"name":"0","type":{"list":"u8"}}]},
                    {"name":"Two","fields":[{"name":"0","type":"u8"},{"name":"1","type":"string"}]},
                    {"name":"Named","fields":[{"name":"at","type":"vector3"}]}
                ]}
            }}"#,
        )
        .unwrap();
        let json = r#"{
            "flag":true, "int":-5, "float":0.1, "text":"Città 🐈", "color":[0,0.5,1,1],
            "none":null, "some":{}, "names":{"a":[],"bb":["x","yy"]}, "ids":{"1":[1,2],"30":[3,4]},
            "empties":[{},{},{}],
            "choices":["Unit",{"One":[1,2,3]},{"Two":[5,"five"]},{"Named":{"at":[1,2,3]}}]
        }"#;
        let value = decode_json(&schema, json.as_bytes(), &Limits::default()).unwrap();
        let bytes = encode_value(&schema, &value).unwrap();
        let exact = Limits {
            max_payload: memory(&value),
        };
        let less = Limits {
            max_payload: memory(&value) - 1,
        };
        assert_eq!(
            decode_json(&schema, json.as_bytes(), &exact).unwrap(),
            value
        );
        assert_eq!(decode_value_with(&schema, &bytes, &exact).unwrap(), value);
        for result in [
            decode_json(&schema, json.as_bytes(), &less),
            decode_value_with(&schema, &bytes, &less),
        ] {
            assert!(matches!(result, Err(Error::PayloadTooLarge { .. })));
        }
    }
}
