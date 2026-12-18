//! Frozen types: the Rust types of a past version, which migrations written in Rust work on.

use std::collections::BTreeMap;

use crate::{MigrateFn, Value};

/// A Rust type of a schema snapshot, converted to and from the dynamic values of the chain:
/// implemented by `#[derive(Frozen)]` for structs and enums, and here for the primitives,
/// `String`, `Vec`, `Option` and `BTreeMap`.
pub trait Frozen: Sized {
    fn from_value(value: Value) -> Result<Self, String>;
    fn into_value(self) -> Value;
}

/// The step of a chain that converts the value of version `N - 1` into the one of version `N`
/// with `migrate`, written on frozen types.
pub fn migrate_frozen<A: Frozen + 'static, B: Frozen + 'static>(migrate: fn(A) -> B) -> MigrateFn {
    Box::new(move |value| Ok(migrate(A::from_value(value)?).into_value()))
}

/// Takes the field `name` out of the fields of a struct or variant: used by `#[derive(Frozen)]`.
#[doc(hidden)]
pub fn take_field<T: Frozen>(
    fields: &mut BTreeMap<String, Value>,
    name: &str,
) -> Result<T, String> {
    let value = fields
        .remove(name)
        .ok_or_else(|| format!("missing field {name}"))?;
    T::from_value(value).map_err(|e| format!("{name}: {e}"))
}

fn mismatch<T>(expected: &str, value: &Value) -> Result<T, String> {
    Err(format!("expected {expected}, got {value:?}"))
}

macro_rules! integer {
    ($($rust:ty => $variant:ident),*) => {$(
        impl Frozen for $rust {
            fn from_value(value: Value) -> Result<Self, String> {
                let n = match value {
                    Value::Int(i) => i.try_into().ok(),
                    Value::UInt(u) => u.try_into().ok(),
                    _ => None,
                };
                n.map_or_else(|| mismatch(stringify!($rust), &value), Ok)
            }
            fn into_value(self) -> Value {
                Value::$variant(self.into())
            }
        }
    )*};
}

integer!(
    u8 => UInt, u16 => UInt, u32 => UInt, u64 => UInt, i8 => Int, i16 => Int, i32 => Int,
    i64 => Int
);

impl Frozen for f32 {
    fn from_value(value: Value) -> Result<Self, String> {
        f64::from_value(value).map(|f| f as f32)
    }
    fn into_value(self) -> Value {
        Value::Float(self.into())
    }
}

impl Frozen for f64 {
    fn from_value(value: Value) -> Result<Self, String> {
        match value {
            Value::Float(f) => Ok(f),
            _ => mismatch("float", &value),
        }
    }
    fn into_value(self) -> Value {
        Value::Float(self)
    }
}

#[cfg(feature = "glam")]
macro_rules! glam_frozen {
    ($($ty:ty => [$($component:ident),+]),+ $(,)?) => {$(
        impl Frozen for $ty {
            fn from_value(value: Value) -> Result<Self, String> {
                let Value::List(components) = value else {
                    return mismatch(stringify!($ty), &value);
                };
                let [$($component),+] = components
                    .try_into()
                    .map_err(|_| format!("invalid component count for {}", stringify!($ty)))?;
                Ok(Self::from_array([$(f32::from_value($component)?),+]))
            }

            fn into_value(self) -> Value {
                Value::List(self.to_array().into_iter().map(Frozen::into_value).collect())
            }
        }
    )+};
}

#[cfg(feature = "glam")]
glam_frozen!(
    glam::Vec2 => [x, y],
    glam::Vec3 => [x, y, z],
    glam::Vec4 => [x, y, z, w],
    glam::Quat => [x, y, z, w],
);

impl Frozen for bool {
    fn from_value(value: Value) -> Result<Self, String> {
        match value {
            Value::Bool(b) => Ok(b),
            _ => mismatch("bool", &value),
        }
    }
    fn into_value(self) -> Value {
        Value::Bool(self)
    }
}

impl Frozen for String {
    fn from_value(value: Value) -> Result<Self, String> {
        match value {
            Value::String(s) => Ok(s),
            _ => mismatch("string", &value),
        }
    }
    fn into_value(self) -> Value {
        Value::String(self)
    }
}

impl<T: Frozen> Frozen for Option<T> {
    fn from_value(value: Value) -> Result<Self, String> {
        match value {
            Value::Null => Ok(None),
            value => T::from_value(value).map(Some),
        }
    }
    fn into_value(self) -> Value {
        self.map_or(Value::Null, T::into_value)
    }
}

impl<T: Frozen> Frozen for Vec<T> {
    fn from_value(value: Value) -> Result<Self, String> {
        match value {
            Value::List(items) => items.into_iter().map(T::from_value).collect(),
            _ => mismatch("list", &value),
        }
    }
    fn into_value(self) -> Value {
        Value::List(self.into_iter().map(T::into_value).collect())
    }
}

impl<K: Frozen + Ord, V: Frozen> Frozen for BTreeMap<K, V> {
    fn from_value(value: Value) -> Result<Self, String> {
        match value {
            Value::Map(entries) => entries
                .into_iter()
                .map(|(k, v)| Ok((K::from_value(k)?, V::from_value(v)?)))
                .collect(),
            _ => mismatch("map", &value),
        }
    }
    fn into_value(self) -> Value {
        Value::Map(
            self.into_iter()
                .map(|(k, v)| (k.into_value(), v.into_value()))
                .collect(),
        )
    }
}
