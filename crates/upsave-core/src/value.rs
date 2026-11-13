//! Dynamic values and the codec driven by a schema: the same bytes `postcard` writes for the
//! Rust types the schema describes.

use std::collections::BTreeMap;

use crate::{Result, Schema};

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
    String(String),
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
    let _ = (schema, value);
    todo!()
}

/// Decodes `bytes` as the root type of `schema`.
pub fn decode_value(schema: &Schema, bytes: &[u8]) -> Result<Value> {
    let _ = (schema, bytes);
    todo!()
}
