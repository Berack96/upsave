//! Rust types that describe their own schema, and their typed save and load.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::{Compression, LoadOptions, Loaded, Meta, Migrations, Result, Schema, Type, TypeDef};

/// A Rust type that describes its schema: implemented by `#[derive(Saveable)]` for structs and
/// enums, and here for the primitives, `String`, `Vec`, `Option` and `BTreeMap`.
pub trait Saveable {
    /// Returns the type of `Self`, adding the named types it refers to to `registry`.
    fn describe(registry: &mut Registry) -> Type;

    /// The schema with `Self` as the root.
    fn schema() -> Schema {
        todo!()
    }

    /// The renames declared with `#[upsave(renamed_from = "…")]`, nested types included.
    fn renames() -> Vec<Rename> {
        todo!()
    }
}

/// The named types and renames collected while describing a type.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Registry {
    pub types: BTreeMap<String, TypeDef>,
    pub renames: Vec<Rename>,
}

/// A field renamed since the previous snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rename {
    /// The type of the field, `Type::Variant` for a field of an enum variant.
    pub at: String,
    pub from: String,
    pub to: String,
}

/// Encodes `value` with the latest version of `migrations`, which must be the schema of `T`.
pub fn encode_saveable<T: Saveable + Serialize>(
    value: &T,
    meta: &Meta,
    compression: Compression,
    migrations: &Migrations,
) -> Result<Vec<u8>> {
    let _ = (value, meta, compression, migrations);
    todo!()
}

/// `decode_dynamic` into `T`, which must have the schema of the latest version of `migrations`.
pub fn decode_saveable<T: Saveable + DeserializeOwned>(
    bytes: &[u8],
    migrations: &Migrations,
    options: &LoadOptions,
) -> Result<Loaded<T>> {
    let _ = (bytes, migrations, options);
    todo!()
}

/// `load_dynamic` into `T`, which must have the schema of the latest version of `migrations`.
pub fn load_saveable<T: Saveable + DeserializeOwned>(
    path: impl AsRef<Path>,
    migrations: &Migrations,
    options: &LoadOptions,
) -> Result<Loaded<T>> {
    let _ = (path, migrations, options);
    todo!()
}

macro_rules! primitive {
    ($($rust:ty => $ty:ident),*) => {$(
        impl Saveable for $rust {
            fn describe(_: &mut Registry) -> Type {
                todo!()
            }
        }
    )*};
}

primitive!(
    bool => Bool, u8 => U8, u16 => U16, u32 => U32, u64 => U64, i8 => I8, i16 => I16,
    i32 => I32, i64 => I64, f32 => F32, f64 => F64, String => String
);

impl<T: Saveable> Saveable for Option<T> {
    fn describe(_: &mut Registry) -> Type {
        todo!()
    }
}

impl<T: Saveable> Saveable for Vec<T> {
    fn describe(_: &mut Registry) -> Type {
        todo!()
    }
}

impl<K: Saveable, V: Saveable> Saveable for BTreeMap<K, V> {
    fn describe(_: &mut Registry) -> Type {
        todo!()
    }
}
