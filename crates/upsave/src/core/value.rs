//! Dynamic values and the codec driven by a schema: the same bytes `postcard` writes for the
//! Rust types the schema describes.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use crate::{Error, Field, Limits, Result, Schema, Type, TypeDef};

/// A value of any schema, without a Rust type: what GDScript and C# migrations work on.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// `option` without a value.
    Null,
    Bool(bool),
    /// Signed integers; when encoding, any integer type in range.
    Int(i64),
    /// Unsigned integers; when encoding, any integer type in range.
    UInt(u64),
    /// `f32` and `f64`.
    Float(f64),
    /// `string` and `string_name`.
    String(String),
    /// `list`, and the Godot value types as their `Float` components.
    List(Vec<Value>),
    /// Encoded sorted by key, whatever the order here.
    Map(Vec<(Value, Value)>),
    Struct(BTreeMap<String, Value>),
    Enum {
        variant: String,
        fields: BTreeMap<String, Value>,
    },
}

/// Encodes `value` as the root type of `schema`, checking that it matches.
pub fn encode_value(schema: &Schema, value: &Value) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    encode(schema, &schema.root, value, 0, &mut out).map_err(|f| Error::Encode(f.message()))?;
    Ok(out)
}

/// Decodes `bytes` as the root type of `schema`, with the default limits.
pub fn decode_value(schema: &Schema, bytes: &[u8]) -> Result<Value> {
    decode_value_with(schema, bytes, &Limits::default())
}

/// `decode_value` with the given limits: `max_payload` bounds, roughly, the memory of the
/// decoded values.
pub fn decode_value_with(schema: &Schema, bytes: &[u8], limits: &Limits) -> Result<Value> {
    read::<true>(schema, bytes, limits)
}

/// Fails when `decode_value_with` does, without keeping the values, and for a repeated map key,
/// which `encode_value` rejects.
pub(super) fn check_value(schema: &Schema, bytes: &[u8], limits: &Limits) -> Result<()> {
    read::<false>(schema, bytes, limits).map(drop)
}

/// Without `BUILD`, the values read are left empty.
fn read<const BUILD: bool>(schema: &Schema, bytes: &[u8], limits: &Limits) -> Result<Value> {
    let limit = limits.max_payload;
    let mut reader = Reader {
        bytes,
        pos: 0,
        budget: limit,
    };
    let value = reader
        .value::<BUILD>(schema, &schema.root, 0)
        .map_err(|f| f.into_decode(limit))?;
    if reader.pos != bytes.len() {
        return Err(Error::Decode("bytes left after the data".into()));
    }
    Ok(value)
}

/// Lists, maps and named types nested deeper than this are rejected, when reading and when
/// writing: crafted data could overflow the stack.
const MAX_DEPTH: usize = 128;

/// The depth inside `ty`, for a value at `depth`.
pub(super) fn nest(ty: &Type, depth: usize) -> Step<usize> {
    if !matches!(ty, Type::List(_) | Type::Map(..) | Type::Ref(_)) {
        return Ok(depth);
    }
    if depth == MAX_DEPTH {
        return Err(Fail::new("nested too deep"));
    }
    Ok(depth + 1)
}

/// An error with the path to the value, filled while unwinding.
pub struct Fail {
    path: Vec<String>,
    message: String,
    /// The decoded values would take more memory than `Limits::max_payload`.
    too_large: bool,
}

impl Fail {
    pub fn new(message: impl Into<String>) -> Fail {
        Fail {
            path: Vec::new(),
            message: message.into(),
            too_large: false,
        }
    }

    pub fn too_large() -> Fail {
        Fail {
            too_large: true,
            ..Fail::new("the values take too much memory")
        }
    }

    pub fn at(mut self, name: impl Into<String>) -> Fail {
        self.path.push(name.into());
        self
    }

    fn message(mut self) -> String {
        if self.path.is_empty() {
            return self.message;
        }
        self.path.reverse();
        format!("{}: {}", self.path.join("."), self.message)
    }

    /// The error of encoding with `max_payload` set to `limit`.
    pub fn into_encode(self, limit: usize) -> Error {
        match self.too_large {
            true => Error::PayloadTooLarge { limit },
            false => Error::Encode(self.message()),
        }
    }

    /// The error of a decoding with `max_payload` set to `limit`.
    pub(super) fn into_decode(self, limit: usize) -> Error {
        match self.too_large {
            true => Error::PayloadTooLarge { limit },
            false => Error::Decode(self.message()),
        }
    }
}

/// Takes `bytes` from the memory the decoded values may still use.
pub(super) fn spend(budget: &mut usize, bytes: usize) -> Step {
    *budget = budget.checked_sub(bytes).ok_or_else(Fail::too_large)?;
    Ok(())
}

pub(super) type Step<T = ()> = std::result::Result<T, Fail>;

/// The memory the readers count for `value`, already checked against its type.
pub(super) fn memory(value: &Value) -> usize {
    let inner = match value {
        Value::String(text) => text.len(),
        Value::List(items) => items.iter().map(memory).sum(),
        Value::Map(entries) => entries.iter().map(|(k, v)| memory(k) + memory(v)).sum(),
        Value::Struct(fields) | Value::Enum { fields, .. } => fields.values().map(memory).sum(),
        _ => 0,
    };
    size_of::<Value>() + inner
}

fn mismatch(ty: &Type, value: &Value) -> Fail {
    let kind = match value {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Int(_) | Value::UInt(_) => "integer",
        Value::Float(_) => "float",
        Value::String(_) => "string",
        Value::List(_) => "list",
        Value::Map(_) => "map",
        Value::Struct(_) => "struct",
        Value::Enum { .. } => "enum",
    };
    Fail::new(format!("expected {ty:?}, got {kind}"))
}

fn encode(schema: &Schema, ty: &Type, value: &Value, depth: usize, out: &mut Vec<u8>) -> Step {
    let depth = nest(ty, depth)?;
    let unsigned = |max: u64| match *value {
        Value::Int(i) if i >= 0 && i as u64 <= max => Ok(i as u64),
        Value::UInt(u) if u <= max => Ok(u),
        _ => Err(mismatch(ty, value)),
    };
    let signed = |min: i64, max: i64| match *value {
        Value::Int(i) if (min..=max).contains(&i) => Ok(i),
        Value::UInt(u) if u <= max as u64 => Ok(u as i64),
        _ => Err(mismatch(ty, value)),
    };
    let float = || float_of(value).ok_or_else(|| mismatch(ty, value));
    match (ty, value) {
        (Type::Bool, Value::Bool(b)) => out.push(*b as u8),
        (Type::U8, _) => out.push(unsigned(u8::MAX as u64)? as u8),
        (Type::U16, _) => varint(unsigned(u16::MAX as u64)?, out),
        (Type::U32, _) => varint(unsigned(u32::MAX as u64)?, out),
        (Type::U64, _) => varint(unsigned(u64::MAX)?, out),
        (Type::I8, _) => out.push(signed(i8::MIN as i64, i8::MAX as i64)? as i8 as u8),
        (Type::I16, _) => varint(zigzag(signed(i16::MIN as i64, i16::MAX as i64)?), out),
        (Type::I32, _) => varint(zigzag(signed(i32::MIN as i64, i32::MAX as i64)?), out),
        (Type::I64, _) => varint(zigzag(signed(i64::MIN, i64::MAX)?), out),
        (Type::F32, _) => out.extend_from_slice(&(float()? as f32).to_le_bytes()),
        (Type::F64, _) => out.extend_from_slice(&float()?.to_le_bytes()),
        (Type::String | Type::StringName, Value::String(s)) => {
            varint(s.len() as u64, out);
            out.extend_from_slice(s.as_bytes());
        }
        (_, Value::List(items)) if components(ty) == Some(items.len()) => {
            for (i, item) in items.iter().enumerate() {
                let f =
                    float_of(item).ok_or_else(|| mismatch(&Type::F32, item).at(i.to_string()))?;
                out.extend_from_slice(&(f as f32).to_le_bytes());
            }
        }
        (Type::Option(_), Value::Null) => out.push(0),
        (Type::Option(inner), _) => {
            out.push(1);
            encode(schema, inner, value, depth, out)?;
        }
        (Type::List(inner), Value::List(items)) => {
            varint(items.len() as u64, out);
            for (i, item) in items.iter().enumerate() {
                encode(schema, inner, item, depth, out).map_err(|f| f.at(i.to_string()))?;
            }
        }
        (Type::Map(key_ty, value_ty), Value::Map(entries)) => {
            // Keys checked before sorting, so that `key_order` only compares keys of one kind.
            let mut scratch = Vec::new();
            for (i, (k, _)) in entries.iter().enumerate() {
                encode(schema, key_ty, k, depth, &mut scratch)
                    .map_err(|f| f.at(format!("key {i}")))?;
            }
            let mut sorted: Vec<_> = entries.iter().collect();
            sorted.sort_by(|a, b| key_order(&a.0, &b.0));
            if sorted
                .windows(2)
                .any(|w| key_order(&w[0].0, &w[1].0).is_eq())
            {
                return Err(Fail::new("the same key twice"));
            }
            varint(sorted.len() as u64, out);
            for (i, (k, v)) in sorted.into_iter().enumerate() {
                encode(schema, key_ty, k, depth, out).map_err(|f| f.at(format!("key {i}")))?;
                encode(schema, value_ty, v, depth, out).map_err(|f| f.at(i.to_string()))?;
            }
        }
        (Type::Ref(name), _) => match (named(schema, name)?, value) {
            (TypeDef::Struct(fields), Value::Struct(values)) => {
                encode_fields(schema, fields, values, depth, out)?
            }
            (TypeDef::Enum(variants), Value::Enum { variant, fields }) => {
                let Some(index) = variants.iter().position(|v| &v.name == variant) else {
                    return Err(Fail::new(format!("{name} has no variant {variant}")));
                };
                varint(index as u64, out);
                encode_fields(schema, &variants[index].fields, fields, depth, out)
                    .map_err(|f| f.at(variant.clone()))?;
            }
            _ => return Err(mismatch(ty, value)),
        },
        _ => return Err(mismatch(ty, value)),
    }
    Ok(())
}

pub(super) fn float_of(value: &Value) -> Option<f64> {
    match *value {
        Value::Float(f) => Some(f),
        Value::Int(i) => Some(i as f64),
        Value::UInt(u) => Some(u as f64),
        _ => None,
    }
}

/// Number of `f32` components of a Godot value type.
pub(super) fn components(ty: &Type) -> Option<usize> {
    match ty {
        Type::Vector2 => Some(2),
        Type::Vector3 => Some(3),
        Type::Vector4 | Type::Color | Type::Rect2 | Type::Quaternion => Some(4),
        _ => None,
    }
}

fn encode_fields(
    schema: &Schema,
    fields: &[Field],
    values: &BTreeMap<String, Value>,
    depth: usize,
    out: &mut Vec<u8>,
) -> Step {
    if let Some(extra) = values
        .keys()
        .find(|k| !fields.iter().any(|f| &f.name == *k))
    {
        return Err(Fail::new(format!("unknown field {extra}")));
    }
    for field in fields {
        let Some(value) = values.get(&field.name) else {
            return Err(Fail::new(format!("missing field {}", field.name)));
        };
        encode(schema, &field.ty, value, depth, out).map_err(|f| f.at(field.name.clone()))?;
    }
    Ok(())
}

/// The order of the keys of a Rust `BTreeMap`, for keys already checked against the key type.
pub(super) fn key_order(a: &Value, b: &Value) -> Ordering {
    let number = |v: &Value| match *v {
        Value::Int(i) => Some(i as i128),
        Value::UInt(u) => Some(u as i128),
        _ => None,
    };
    match (a, b) {
        (Value::String(a), Value::String(b)) => a.cmp(b),
        (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
        _ => match (number(a), number(b)) {
            (Some(a), Some(b)) => a.cmp(&b),
            _ => Ordering::Less,
        },
    }
}

pub(super) fn named<'a>(schema: &'a Schema, name: &str) -> Step<&'a TypeDef> {
    schema
        .types
        .get(name)
        .ok_or_else(|| Fail::new(format!("unknown type {name}")))
}

fn varint(mut n: u64, out: &mut Vec<u8>) {
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

fn zigzag(i: i64) -> u64 {
    ((i << 1) ^ (i >> 63)) as u64
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
    /// Memory the values decoded from here on may still take, in bytes.
    budget: usize,
}

impl Reader<'_> {
    fn spend(&mut self, bytes: usize) -> Step {
        spend(&mut self.budget, bytes)
    }

    fn take(&mut self, n: usize) -> Step<&[u8]> {
        if n > self.bytes.len() - self.pos {
            return Err(Fail::new("the data ends too early"));
        }
        let slice = &self.bytes[self.pos..self.pos + n];
        self.pos += n;
        Ok(slice)
    }

    fn byte(&mut self) -> Step<u8> {
        Ok(self.take(1)?[0])
    }

    fn varint(&mut self, max: u64) -> Step<u64> {
        let mut n: u64 = 0;
        for shift in (0..64).step_by(7) {
            let byte = self.byte()?;
            let bits = (byte & 0x7F) as u64;
            if shift == 63 && bits > 1 {
                return Err(Fail::new("integer too large"));
            }
            n |= bits << shift;
            if byte & 0x80 == 0 {
                return if n <= max {
                    Ok(n)
                } else {
                    Err(Fail::new("integer too large"))
                };
            }
        }
        Err(Fail::new("integer too long"))
    }

    fn signed(&mut self, min: i64, max: i64) -> Step<Value> {
        let n = self.varint(u64::MAX)?;
        let i = (n >> 1) as i64 ^ -((n & 1) as i64);
        if !(min..=max).contains(&i) {
            return Err(Fail::new("integer out of range"));
        }
        Ok(Value::Int(i))
    }

    /// A length, never more than the bytes left: every element takes at least one.
    fn len(&mut self) -> Step<usize> {
        let len = self.varint(u64::MAX)?;
        if len > (self.bytes.len() - self.pos) as u64 {
            return Err(Fail::new("length larger than the data"));
        }
        Ok(len as usize)
    }

    fn value<const BUILD: bool>(
        &mut self,
        schema: &Schema,
        ty: &Type,
        depth: usize,
    ) -> Step<Value> {
        let depth = nest(ty, depth)?;
        // An option is one `Value`: the inner one, or `Null`.
        if !matches!(ty, Type::Option(_)) {
            self.spend(size_of::<Value>())?;
        }
        let text = |s: &str| if BUILD { s.to_owned() } else { String::new() };
        Ok(match ty {
            Type::Bool => match self.byte()? {
                0 => Value::Bool(false),
                1 => Value::Bool(true),
                _ => return Err(Fail::new("bool other than 0 or 1")),
            },
            Type::U8 => Value::UInt(self.byte()? as u64),
            Type::U16 => Value::UInt(self.varint(u16::MAX as u64)?),
            Type::U32 => Value::UInt(self.varint(u32::MAX as u64)?),
            Type::U64 => Value::UInt(self.varint(u64::MAX)?),
            Type::I8 => Value::Int(self.byte()? as i8 as i64),
            Type::I16 => self.signed(i16::MIN as i64, i16::MAX as i64)?,
            Type::I32 => self.signed(i32::MIN as i64, i32::MAX as i64)?,
            Type::I64 => self.signed(i64::MIN, i64::MAX)?,
            Type::F32 => Value::Float(f32::from_le_bytes(self.take(4)?.try_into().unwrap()) as f64),
            Type::F64 => Value::Float(f64::from_le_bytes(self.take(8)?.try_into().unwrap())),
            Type::String | Type::StringName => {
                let len = self.len()?;
                self.spend(len)?;
                let bytes = self.take(len)?;
                let s = std::str::from_utf8(bytes).map_err(|_| Fail::new("invalid UTF-8"))?;
                Value::String(text(s))
            }
            Type::Vector2
            | Type::Vector3
            | Type::Vector4
            | Type::Color
            | Type::Rect2
            | Type::Quaternion => {
                let n = components(ty).expect("a Godot value type");
                let mut items = Vec::with_capacity(if BUILD { n } else { 0 });
                for _ in 0..n {
                    self.spend(size_of::<Value>())?;
                    let f = f32::from_le_bytes(self.take(4)?.try_into().unwrap());
                    if BUILD {
                        items.push(Value::Float(f as f64));
                    }
                }
                Value::List(items)
            }
            Type::Option(inner) => match self.byte()? {
                0 => {
                    self.spend(size_of::<Value>())?;
                    Value::Null
                }
                1 => self.value::<BUILD>(schema, inner, depth)?,
                _ => return Err(Fail::new("option tag other than 0 or 1")),
            },
            Type::List(inner) => {
                // Empty structs take no bytes: only the budget bounds how many they are.
                let len = self.varint(u64::MAX)?;
                // Bytes are all valid: a list that is whole and in the budget is checked at once.
                if !BUILD && matches!(**inner, Type::U8 | Type::I8) {
                    let memory = len.saturating_mul(size_of::<Value>() as u64);
                    if len <= (self.bytes.len() - self.pos) as u64 && memory <= self.budget as u64 {
                        self.pos += len as usize;
                        self.budget -= memory as usize;
                        return Ok(Value::Null);
                    }
                }
                let mut items = Vec::new();
                for i in 0..len {
                    let item = self
                        .value::<BUILD>(schema, inner, depth)
                        .map_err(|f| f.at(i.to_string()))?;
                    if BUILD {
                        items.push(item);
                    }
                }
                Value::List(items)
            }
            Type::Map(key_ty, value_ty) => {
                let len = self.len()?;
                let mut entries = Vec::new();
                let mut keys = Vec::new();
                for i in 0..len {
                    let k = self
                        .value::<true>(schema, key_ty, depth)
                        .map_err(|f| f.at(format!("key {i}")))?;
                    let v = self
                        .value::<BUILD>(schema, value_ty, depth)
                        .map_err(|f| f.at(i.to_string()))?;
                    if BUILD {
                        entries.push((k, v));
                    } else {
                        keys.push(k);
                    }
                }
                // Linear for the keys of a `BTreeMap`, already in this order.
                keys.sort_by(key_order);
                if keys.windows(2).any(|w| key_order(&w[0], &w[1]).is_eq()) {
                    return Err(Fail::new("the same key twice"));
                }
                Value::Map(entries)
            }
            Type::Ref(name) => match named(schema, name)? {
                TypeDef::Struct(fields) => {
                    Value::Struct(self.fields::<BUILD>(schema, fields, depth)?)
                }
                TypeDef::Enum(variants) => {
                    let index = self.varint(u32::MAX as u64)?;
                    let Some(variant) = variants.get(index as usize) else {
                        return Err(Fail::new(format!("{name} has no variant {index}")));
                    };
                    let fields = self
                        .fields::<BUILD>(schema, &variant.fields, depth)
                        .map_err(|f| f.at(variant.name.clone()))?;
                    Value::Enum {
                        variant: text(&variant.name),
                        fields,
                    }
                }
            },
        })
    }

    fn fields<const BUILD: bool>(
        &mut self,
        schema: &Schema,
        fields: &[Field],
        depth: usize,
    ) -> Step<BTreeMap<String, Value>> {
        let mut values = BTreeMap::new();
        for field in fields {
            let value = self
                .value::<BUILD>(schema, &field.ty, depth)
                .map_err(|f| f.at(field.name.clone()))?;
            if BUILD {
                values.insert(field.name.clone(), value);
            }
        }
        Ok(values)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checking_fails_exactly_when_decoding_does() {
        let schema = Schema::from_json(
            r#"{"root":{"ref":"All"},"types":{
                "All":{"struct":[
                    {"name":"flag","type":"bool"}, {"name":"byte","type":"i8"},
                    {"name":"short","type":"u16"}, {"name":"int","type":"i32"},
                    {"name":"small","type":"f32"}, {"name":"float","type":"f64"},
                    {"name":"at","type":"vector2"}, {"name":"tiles","type":{"list":"u8"}},
                    {"name":"names","type":{"map":["string",{"option":"u64"}]}},
                    {"name":"choices","type":{"list":{"ref":"Choice"}}},
                    {"name":"empties","type":{"list":{"ref":"Empty"}}}
                ]},
                "Empty":{"struct":[]},
                "Choice":{"enum":[
                    {"name":"Unit","fields":[]},
                    {"name":"One","fields":[{"name":"0","type":"string_name"}]}
                ]}
            }}"#,
        )
        .unwrap();
        let mut good = vec![1, 0xFF, 0x80, 2, 5];
        good.extend([0; 4 + 8 + 2 * 4]);
        good.extend(b"\x03\x09\x00\xFF");
        good.extend(b"\x02\x01a\x00\x03\xC3\xA8b\x01\x07\x02\x00\x01\x02hi\x03");
        decode_value(&schema, &good).unwrap();

        let mut payloads: Vec<_> = (0..=good.len()).map(|n| good[..n].to_vec()).collect();
        payloads.push([&good[..], &[0]].concat());
        for i in 0..good.len() {
            for byte in [0, 1, 2, 3, 0x7F, 0x80, 0xFF] {
                let mut bytes = good.clone();
                bytes[i] = byte;
                payloads.push(bytes);
            }
        }
        for bytes in payloads {
            for max_payload in (0..2000).step_by(size_of::<Value>() / 2).chain([1 << 16]) {
                let limits = Limits { max_payload };
                let checked = check_value(&schema, &bytes, &limits);
                let decoded = decode_value_with(&schema, &bytes, &limits);
                assert_eq!(
                    format!("{checked:?}"),
                    format!("{:?}", decoded.map(drop)),
                    "{bytes:?} within {max_payload}"
                );
            }
        }
    }
}
