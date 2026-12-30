//! Rust types that describe their own schema, and their typed save and load.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;
use serde::de::DeserializeOwned;

use super::container::encode_payload;
use super::value::check_value;
use crate::{
    Compression, Error, Format, Header, Limits, LoadOptions, Loaded, Meta, Migrations, Result,
    Schema, Type, TypeDef, Value, decode_dynamic, encode_value, load_dynamic,
};

/// A Rust type that describes its schema: implemented by `#[derive(Saveable)]` for structs and
/// enums, and here for the primitives, `String`, `Vec`, `Option` and `BTreeMap`.
pub trait Saveable {
    /// The name of the type in the schema, or the schema type of a leaf like `glam::Vec3`;
    /// empty means its Rust name.
    const NAME: &'static str = "";
    /// The Rust path of a derived type, to tell apart types with the same name.
    #[doc(hidden)]
    const TYPE_PATH: &'static str = "";

    /// Returns the type of `Self`, adding the named types it refers to to `registry`.
    fn describe(registry: &mut Registry) -> Type;

    /// The schema with `Self` as the root.
    fn schema() -> Schema {
        let mut registry = Registry::default();
        let root = Self::describe(&mut registry);
        Schema {
            root,
            types: registry.types,
        }
    }

    /// The renames declared with `#[upsave(renamed_from = "…")]`, nested types included.
    fn renames() -> Vec<Rename> {
        let mut registry = Registry::default();
        Self::describe(&mut registry);
        registry.renames
    }
}

/// `a == b` in a `const`, for the snapshot check of the derive.
#[doc(hidden)]
pub const fn same_name(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// `false` if two `(name, path)` have the same name and different known paths.
#[doc(hidden)]
pub const fn distinct_names(types: &[(&str, &str)]) -> bool {
    let mut i = 0;
    while i < types.len() {
        let mut j = i + 1;
        while j < types.len() {
            let ((name, path), (other, other_path)) = (types[i], types[j]);
            let known = !path.is_empty() && !other_path.is_empty();
            if known && same_name(name, other) && !same_name(path, other_path) {
                return false;
            }
            j += 1;
        }
        i += 1;
    }
    true
}

/// The named types and renames collected while describing a type.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Registry {
    pub types: BTreeMap<String, TypeDef>,
    pub renames: Vec<Rename>,
    /// The Rust type (`std::any::type_name`) behind each derived entry of `types`.
    pub owners: BTreeMap<String, &'static str>,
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
    encode_saveable_with(value, meta, compression, migrations, &Limits::default())
}

/// `encode_saveable` with the limits `decode_saveable` will read the file with.
pub fn encode_saveable_with<T: Saveable + Serialize>(
    value: &T,
    meta: &Meta,
    compression: Compression,
    migrations: &Migrations,
    limits: &Limits,
) -> Result<Vec<u8>> {
    let schema = registered::<T>(migrations)?;
    let header = Header {
        format: Format::Binary,
        compression,
        schema_version: migrations.latest(),
        schema_hash: schema.hash(),
    };
    let payload = postcard::to_stdvec(value).map_err(|e| Error::Encode(e.to_string()))?;
    // Loading goes through `Value`, whose memory counts against the limits too. A type with its own
    // `Serialize` may also write what does not load.
    check_value(schema, &payload, limits)?;
    encode_payload(&payload, meta, &header, limits)
}

/// `decode_dynamic` into `T`, which must have the schema of the latest version of `migrations`.
pub fn decode_saveable<T: Saveable + DeserializeOwned>(
    bytes: &[u8],
    migrations: &Migrations,
    options: &LoadOptions,
) -> Result<Loaded<T>> {
    let schema = registered::<T>(migrations)?;
    typed(decode_dynamic(bytes, migrations, options)?, schema)
}

/// `load_dynamic` into `T`, which must have the schema of the latest version of `migrations`.
pub fn load_saveable<T: Saveable + DeserializeOwned>(
    path: impl AsRef<Path>,
    migrations: &Migrations,
    options: &LoadOptions,
) -> Result<Loaded<T>> {
    let schema = registered::<T>(migrations)?;
    typed(load_dynamic(path, migrations, options)?, schema)
}

/// The latest snapshot of `migrations`, which must be the schema of `T`.
fn registered<T: Saveable>(migrations: &Migrations) -> Result<&Schema> {
    let schema = migrations
        .schema(migrations.latest())
        .expect("a chain has its latest version");
    if schema.hash() != T::schema().hash() {
        return Err(Error::SchemaMismatch);
    }
    Ok(schema)
}

/// Converts a value of `schema` into `T`.
// shortcut: goes through `Value` even for a file already at the latest version; decode with
// postcard directly if load time matters.
fn typed<T: DeserializeOwned>(loaded: Loaded<Value>, schema: &Schema) -> Result<Loaded<T>> {
    let payload = encode_value(schema, &loaded.value)?;
    let value = postcard::from_bytes(&payload).map_err(|e| Error::Decode(e.to_string()))?;
    Ok(Loaded {
        header: loaded.header,
        meta: loaded.meta,
        value,
    })
}

macro_rules! primitive {
    ($($rust:ty => $ty:ident),*) => {$(
        impl Saveable for $rust {
            fn describe(_: &mut Registry) -> Type {
                Type::$ty
            }
        }
    )*};
}

primitive!(
    bool => Bool, u8 => U8, u16 => U16, u32 => U32, u64 => U64, i8 => I8, i16 => I16,
    i32 => I32, i64 => I64, f32 => F32, f64 => F64, String => String
);

/// `glam` vectors are the Godot value types of the schema, as `glam` serializes them.
#[cfg(feature = "glam")]
macro_rules! leaf {
    ($($rust:ty => $ty:ident $tag:literal),*) => {$(
        impl Saveable for $rust {
            const NAME: &'static str = $tag;

            fn describe(_: &mut Registry) -> Type {
                Type::$ty
            }
        }
    )*};
}

#[cfg(feature = "glam")]
leaf!(
    glam::Vec2 => Vector2 "vector2", glam::Vec3 => Vector3 "vector3",
    glam::Vec4 => Vector4 "vector4", glam::Quat => Quaternion "quaternion"
);

/// For `#[serde(with = "upsave::opaque")]` next to `#[upsave(opaque)]`: the field is saved as a
/// `list<u8>` of its `postcard` bytes, whatever the format of the file.
///
/// A last resort for a foreign type with no remote mirror: its content has no schema, so no
/// migration can change it, and a change in how its crate serializes it breaks loading.
///
/// `postcard` cannot read back every type: a field left out by `skip_serializing_if`, or an
/// `untagged` or `flatten`ed one, makes saving fail. **Not detected**: an enum with
/// `#[serde(skip)]` on a variant that is not the last one can load as another variant. Do not use
/// `opaque` for it.
pub mod opaque {
    use serde::de::{DeserializeOwned, Error as _};
    use serde::ser::Error as _;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<T: Serialize + DeserializeOwned, S: Serializer>(
        value: &T,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let bytes = postcard::to_stdvec(value).map_err(S::Error::custom)?;
        match postcard::take_from_bytes::<T>(&bytes) {
            Ok((_, [])) => bytes.serialize(serializer),
            _ => Err(S::Error::custom("the opaque value would not load")),
        }
    }

    pub fn deserialize<'de, T: DeserializeOwned, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<T, D::Error> {
        let bytes = Vec::<u8>::deserialize(deserializer)?;
        postcard::from_bytes(&bytes).map_err(D::Error::custom)
    }
}

impl<T: Saveable> Saveable for Option<T> {
    fn describe(registry: &mut Registry) -> Type {
        Type::Option(Box::new(T::describe(registry)))
    }
}

impl<T: Saveable> Saveable for Vec<T> {
    fn describe(registry: &mut Registry) -> Type {
        Type::List(Box::new(T::describe(registry)))
    }
}

impl<K: Saveable, V: Saveable> Saveable for BTreeMap<K, V> {
    fn describe(registry: &mut Registry) -> Type {
        let key = K::describe(registry);
        Type::Map(Box::new(key), Box::new(V::describe(registry)))
    }
}
