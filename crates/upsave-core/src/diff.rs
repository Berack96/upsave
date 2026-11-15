//! Differences between two schemas: what a new migration has to handle.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::{Field, Schema, Type, TypeDef, Variant};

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
        let mut diff = SchemaDiff::default();
        if self.root != new.root {
            let change = TypeChange::new(&self.root, &new.root);
            diff.destructive |= !change.compatible;
            diff.root = Some(change);
        }
        for (name, old_def) in &self.types {
            let type_diff = match (old_def, new.types.get(name)) {
                (_, Some(new_def)) if old_def == new_def => continue,
                (TypeDef::Struct(old), Some(TypeDef::Struct(new))) => {
                    TypeDiff::Struct(FieldsDiff::new(old, new, &mut diff.destructive))
                }
                (TypeDef::Enum(old), Some(TypeDef::Enum(new))) => {
                    TypeDiff::Enum(VariantsDiff::new(old, new, &mut diff.destructive))
                }
                (_, new_def) => {
                    diff.types_removed.push(name.clone());
                    if new_def.is_some() {
                        diff.types_added.push(name.clone());
                    }
                    diff.destructive = true;
                    continue;
                }
            };
            diff.types.insert(name.clone(), type_diff);
        }
        for name in new.types.keys() {
            if !self.types.contains_key(name) {
                diff.types_added.push(name.clone());
            }
        }
        diff.types_added.sort();
        diff
    }
}

impl FieldsDiff {
    fn new(old: &[Field], new: &[Field], destructive: &mut bool) -> FieldsDiff {
        fn find<'a>(fields: &'a [Field], name: &str) -> Option<&'a Field> {
            fields.iter().find(|f| f.name == name)
        }
        let mut diff = FieldsDiff::default();
        for field in old {
            match find(new, &field.name) {
                None => diff.removed.push(field.clone()),
                Some(to) if to.ty != field.ty => {
                    let change = TypeChange::new(&field.ty, &to.ty);
                    *destructive |= !change.compatible;
                    diff.changed.insert(field.name.clone(), change);
                }
                Some(_) => {}
            }
        }
        diff.added = new
            .iter()
            .filter(|f| find(old, &f.name).is_none())
            .cloned()
            .collect();
        *destructive |= !diff.removed.is_empty();
        for removed in &diff.removed {
            for added in &diff.added {
                if compatible(&removed.ty, &added.ty) {
                    diff.renames
                        .push((removed.name.clone(), added.name.clone()));
                }
            }
        }
        let names = |a: &[Field], b: &[Field]| -> Vec<String> {
            a.iter()
                .filter(|f| find(b, &f.name).is_some())
                .map(|f| f.name.clone())
                .collect()
        };
        diff.reordered = names(old, new) != names(new, old);
        diff
    }
}

impl VariantsDiff {
    fn new(old: &[Variant], new: &[Variant], destructive: &mut bool) -> VariantsDiff {
        fn find<'a>(variants: &'a [Variant], name: &str) -> Option<&'a Variant> {
            variants.iter().find(|v| v.name == name)
        }
        let mut diff = VariantsDiff::default();
        for variant in old {
            match find(new, &variant.name) {
                None => diff.removed.push(variant.name.clone()),
                Some(to) if to.fields != variant.fields => {
                    let fields = FieldsDiff::new(&variant.fields, &to.fields, destructive);
                    diff.changed.insert(variant.name.clone(), fields);
                }
                Some(_) => {}
            }
        }
        diff.added = new
            .iter()
            .filter(|v| find(old, &v.name).is_none())
            .map(|v| v.name.clone())
            .collect();
        *destructive |= !diff.removed.is_empty();
        let names = |a: &[Variant], b: &[Variant]| -> Vec<String> {
            a.iter()
                .filter(|v| find(b, &v.name).is_some())
                .map(|v| v.name.clone())
                .collect()
        };
        diff.reordered = names(old, new) != names(new, old);
        diff
    }
}

impl TypeChange {
    fn new(old: &Type, new: &Type) -> TypeChange {
        TypeChange {
            old: old.clone(),
            new: new.clone(),
            compatible: compatible(old, new),
        }
    }
}

/// Whether every value of `old` is also a value of `new`. A reference to the same named type is
/// compatible: the changes of that type are reported on their own.
pub fn compatible(old: &Type, new: &Type) -> bool {
    use Type::*;
    match (old, new) {
        _ if old == new => true,
        (String | StringName, String | StringName) | (F32, F64) => true,
        (Option(a), Option(b)) | (List(a), List(b)) => compatible(a, b),
        (Map(k1, v1), Map(k2, v2)) => compatible(k1, k2) && compatible(v1, v2),
        (_, Option(b)) => compatible(old, b),
        _ => match (integer(old), integer(new)) {
            (Some((s1, b1)), Some((s2, b2))) => match (s1, s2) {
                (false, true) => b2 > b1,
                (true, false) => false,
                _ => b2 >= b1,
            },
            _ => false,
        },
    }
}

/// Whether an integer type is signed, and its bits.
fn integer(ty: &Type) -> Option<(bool, u8)> {
    Some(match ty {
        Type::U8 => (false, 8),
        Type::U16 => (false, 16),
        Type::U32 => (false, 32),
        Type::U64 => (false, 64),
        Type::I8 => (true, 8),
        Type::I16 => (true, 16),
        Type::I32 => (true, 32),
        Type::I64 => (true, 64),
        _ => return None,
    })
}
