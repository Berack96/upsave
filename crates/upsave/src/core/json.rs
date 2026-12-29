//! Dynamic values as the JSON `serde` writes and reads for the Rust types their schema describes.

use std::collections::BTreeMap;

use serde::de::Deserialize;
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
                let items: Vec<&RawValue> = parse(text)?;
                if components(ty) != Some(items.len()) {
                    return Err(Fail::new(format!("expected {ty:?}")));
                }
                self.list(&Type::F32, &items, depth)?
            }
            Type::Option(_) if text == "null" => Value::Null,
            Type::Option(inner) => self.value(inner, text, depth)?,
            Type::List(inner) => self.list(inner, &parse::<Vec<_>>(text)?, depth)?,
            Type::Map(key_ty, value_ty) => {
                let mut entries = Vec::new();
                for (key, value) in parse::<BTreeMap<String, &RawValue>>(text)? {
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
                Value::Map(entries)
            }
            Type::Ref(name) => match named(self.schema, name)? {
                TypeDef::Struct(fields) => Value::Struct(self.fields(fields, text, depth)?),
                TypeDef::Enum(variants) => {
                    let (variant, content) = match text.starts_with('"') {
                        true => (parse(text)?, None),
                        false => parse::<BTreeMap<String, &RawValue>>(text)?
                            .pop_first()
                            .map(|(variant, content)| (variant, Some(content)))
                            .ok_or_else(|| Fail::new(format!("expected a variant of {name}")))?,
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

    fn list(&mut self, ty: &Type, items: &[&RawValue], depth: usize) -> Step<Value> {
        let mut values = Vec::new();
        for (i, item) in items.iter().enumerate() {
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
            _ if is_tuple(fields) => parse::<Vec<&RawValue>>(text)?
                .into_iter()
                .enumerate()
                .map(|(i, item)| (i.to_string(), item.get()))
                .collect(),
            _ => parse::<BTreeMap<String, &RawValue>>(text)?
                .into_iter()
                .map(|(name, item)| (name, item.get()))
                .collect(),
        };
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
        match texts.keys().next() {
            Some(extra) => Err(Fail::new(format!("unknown field {extra}"))),
            None => Ok(values),
        }
    }
}
