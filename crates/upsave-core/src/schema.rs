//! Schema: the canonical description of the saved data, and its hash.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Result;

/// The saved data of one version: the root type and the named types it refers to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schema {
    pub root: Type,
    pub types: BTreeMap<String, TypeDef>,
}

/// Type of a value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Type {
    Bool,
    U8,
    U16,
    U32,
    U64,
    I8,
    I16,
    I32,
    I64,
    F32,
    F64,
    String,
    Option(Box<Type>),
    List(Box<Type>),
    /// Sorted by key; keys are `bool`, integers or `string`.
    Map(Box<Type>, Box<Type>),
    /// A struct or enum of `Schema::types`.
    Ref(String),
}

/// A named type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TypeDef {
    Struct(Vec<Field>),
    Enum(Vec<Variant>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: Type,
}

/// A variant of an enum: no fields for a unit variant, `"0"`, `"1"`… for a tuple variant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Variant {
    pub name: String,
    pub fields: Vec<Field>,
}

impl Schema {
    /// Parses and validates a `schema.json`.
    pub fn from_json(json: &str) -> Result<Schema> {
        let _ = json;
        todo!()
    }

    /// Canonical form: compact JSON, named types sorted by name.
    pub fn to_json(&self) -> String {
        todo!()
    }

    /// BLAKE3 of the canonical form, truncated to 16 bytes.
    pub fn hash(&self) -> [u8; 16] {
        todo!()
    }

    /// Checks that every reference resolves, names are unique, map keys are `bool`, integers or
    /// `string`, and no `option` directly contains another.
    pub fn validate(&self) -> Result<()> {
        todo!()
    }
}
