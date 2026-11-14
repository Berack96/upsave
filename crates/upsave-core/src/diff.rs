//! Differences between two schemas: what a new migration has to handle.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::{Field, Schema, Type};

/// What changed from an old schema to a new one. Empty exactly when their hashes are equal.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct SchemaDiff {
    /// The migration loses data: a removed type, field or variant, or a type that is not `compatible`.
    pub destructive: bool,
    pub root: Option<TypeChange>,
    /// Names of the new types. A type that turned from struct to enum, or back, is both here and
    /// in `types_removed`.
    pub types_added: Vec<String>,
    pub types_removed: Vec<String>,
    /// The types in both schemas with a different definition.
    pub types: BTreeMap<String, TypeDiff>,
}

/// Differences of a named type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TypeDiff {
    Struct(FieldsDiff),
    Enum(VariantsDiff),
}

/// Differences of the fields of a struct or of an enum variant.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct FieldsDiff {
    pub added: Vec<Field>,
    pub removed: Vec<Field>,
    /// Fields with the same name and another type.
    pub changed: BTreeMap<String, TypeChange>,
    /// The fields in both are in another order.
    pub reordered: bool,
    /// Possible renames, to confirm with the user: each removed field with each added field
    /// whose type holds its values, as `(removed, added)`.
    pub renames: Vec<(String, String)>,
}

/// Differences of the variants of an enum.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct VariantsDiff {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    /// The variants in both with different fields.
    pub changed: BTreeMap<String, FieldsDiff>,
    /// The variants in both are in another order.
    pub reordered: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TypeChange {
    pub old: Type,
    pub new: Type,
    /// Every old value fits the new type (e.g. `i32 → i64`, `u8 → option of u8`), so it can be
    /// copied; otherwise the type was narrowed or replaced.
    pub compatible: bool,
}

impl SchemaDiff {
    /// Whether the two schemas are equal.
    pub fn is_empty(&self) -> bool {
        *self == SchemaDiff::default()
    }
}

impl Schema {
    /// Compares this schema, the latest snapshot, with the `new` one.
    pub fn diff(&self, new: &Schema) -> SchemaDiff {
        let _ = new;
        todo!()
    }
}
