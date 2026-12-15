//! Schema: the canonical description of the saved data, and its hash.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// The saved data of one version: the root type and the named types it refers to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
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
    /// Godot value types, as fixed lists of `f32` components.
    Vector2,
    Vector3,
    Vector4,
    /// `r`, `g`, `b`, `a`.
    Color,
    /// `position.x`, `position.y`, `size.x`, `size.y`.
    Rect2,
    /// `x`, `y`, `z`, `w`.
    Quaternion,
    /// Encoded as a `string`.
    StringName,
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
#[serde(deny_unknown_fields)]
pub struct Field {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: Type,
}

/// A variant of an enum: no fields for a unit variant, `"0"`, `"1"`… for a tuple variant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Variant {
    pub name: String,
    pub fields: Vec<Field>,
}

impl Schema {
    /// Parses and validates a `schema.json`.
    pub fn from_json(json: &str) -> Result<Schema> {
        let schema: Schema = serde_json::from_str(json).map_err(|e| invalid(e.to_string()))?;
        schema.validate()?;
        Ok(schema)
    }

    /// Canonical form: compact JSON, named types sorted by name.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("a schema always serializes")
    }

    /// BLAKE3 of the canonical form, truncated to 16 bytes.
    pub fn hash(&self) -> [u8; 16] {
        let hash = blake3::hash(self.to_json().as_bytes());
        hash.as_bytes()[..16].try_into().unwrap()
    }

    /// Checks that every reference resolves, names are unique, map keys are `bool`, integers or
    /// `string`, and no `option` directly contains another.
    pub fn validate(&self) -> Result<()> {
        self.check(&self.root, "root")?;
        for (name, def) in &self.types {
            match def {
                TypeDef::Struct(fields) => self.check_fields(fields, name)?,
                TypeDef::Enum(variants) => {
                    unique(variants.iter().map(|v| &v.name), name)?;
                    for variant in variants {
                        self.check_fields(&variant.fields, &format!("{name}::{}", variant.name))?;
                    }
                }
            }
        }
        Ok(())
    }

    fn check_fields(&self, fields: &[Field], at: &str) -> Result<()> {
        unique(fields.iter().map(|f| &f.name), at)?;
        for field in fields {
            self.check(&field.ty, &format!("{at}.{}", field.name))?;
        }
        Ok(())
    }

    fn check(&self, ty: &Type, at: &str) -> Result<()> {
        match ty {
            Type::Option(inner) if matches!(**inner, Type::Option(_)) => {
                Err(invalid(format!("{at}: option of option")))
            }
            Type::Option(inner) | Type::List(inner) => self.check(inner, at),
            Type::Map(key, value) => {
                if !key.is_key() {
                    return Err(invalid(format!("{at}: map key of type {key:?}")));
                }
                self.check(value, at)
            }
            Type::Ref(name) if !self.types.contains_key(name) => {
                Err(invalid(format!("{at}: unknown type {name}")))
            }
            _ => Ok(()),
        }
    }
}

impl Type {
    /// Whether the type can be the key of a map.
    pub(crate) fn is_key(&self) -> bool {
        matches!(
            self,
            Type::Bool
                | Type::U8
                | Type::U16
                | Type::U32
                | Type::U64
                | Type::I8
                | Type::I16
                | Type::I32
                | Type::I64
                | Type::String
        )
    }
}

fn unique<'a>(names: impl Iterator<Item = &'a String>, at: &str) -> Result<()> {
    let mut seen = std::collections::BTreeSet::new();
    for name in names {
        if !seen.insert(name) {
            return Err(invalid(format!("{at}: {name} is declared twice")));
        }
    }
    Ok(())
}

fn invalid(message: String) -> Error {
    Error::InvalidSchema(message)
}
