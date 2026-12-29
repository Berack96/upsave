//! JSON read as `serde_json` reads it, but with exact floats: without its `float_roundtrip`
//! feature, which would change the digests of the files of version 1, it can miss the last digit.

use std::fmt;

use serde::Deserialize;
use serde::de::{
    DeserializeOwned, DeserializeSeed, Deserializer, EnumAccess, Error, MapAccess, SeqAccess,
    VariantAccess, Visitor,
};
use serde_json::value::RawValue;

use super::canonical::{ARBITRARY_PRECISION, RAW};

/// About the nesting `serde_json` accepts, whose own count `deserialize_any` starts again.
const MAX_DEPTH: usize = 128;

pub(super) fn from_slice<T: DeserializeOwned>(json: &[u8]) -> serde_json::Result<T> {
    let mut reader = serde_json::Deserializer::from_slice(json);
    let value = T::deserialize(Exact {
        inner: &mut reader,
        depth: 0,
        key: false,
    })?;
    reader.end()?;
    Ok(value)
}

/// Whether `serde_json` writes `f` as `text`, from an `f64` or an `f32`: they use exponents from
/// different magnitudes.
fn is_written_as(f: f64, text: &str) -> bool {
    serde_json::to_string(&f).is_ok_and(|same| same == text)
        || serde_json::to_string(&(f as f32)).is_ok_and(|same| same == text)
}

/// Wraps a deserializer of `serde_json`, or what it passes to a visitor.
struct Exact<T> {
    inner: T,
    depth: usize,
    /// Whether it reads the key of an object, whose numbers are in quotes.
    key: bool,
}

impl<T> Exact<T> {
    fn wrap<U>(&self, inner: U) -> Exact<U> {
        Exact {
            inner,
            depth: self.depth,
            key: self.key,
        }
    }

    /// Wraps the content of a list, an object or an enum.
    fn nested<U, E: Error>(self, inner: U) -> Result<Exact<U>, E> {
        if self.depth == MAX_DEPTH {
            return Err(E::custom("recursion limit exceeded"));
        }
        Ok(Exact {
            inner,
            depth: self.depth + 1,
            key: false,
        })
    }
}

impl<'de, D: Deserializer<'de>> Exact<D> {
    fn float<F: std::str::FromStr + Into<f64> + Copy>(self) -> Result<F, D::Error> {
        let key = self.key;
        let text = <&RawValue>::deserialize(self.inner)?.get();
        let number = match key {
            true => text.trim_matches('"'),
            false => text,
        };
        match number.parse::<F>() {
            Ok(f) if f.into().is_finite() => Ok(f),
            _ => Err(D::Error::custom(format!(
                "expected a number, got {text:.40}"
            ))),
        }
    }
}

macro_rules! forward {
    ($($method:ident($($arg:ident: $ty:ty),*))*) => {$(
        fn $method<V: Visitor<'de>>(self, $($arg: $ty,)* visitor: V) -> Result<V::Value, D::Error> {
            let visitor = self.wrap(visitor);
            self.inner.$method($($arg,)* visitor)
        }
    )*};
}

impl<'de, D: Deserializer<'de>> Deserializer<'de> for Exact<D> {
    type Error = D::Error;

    forward! {
        deserialize_bool() deserialize_char() deserialize_str() deserialize_string()
        deserialize_i8() deserialize_i16() deserialize_i32() deserialize_i64() deserialize_i128()
        deserialize_u8() deserialize_u16() deserialize_u32() deserialize_u64() deserialize_u128()
        deserialize_bytes() deserialize_byte_buf() deserialize_option() deserialize_unit()
        deserialize_seq() deserialize_map() deserialize_identifier() deserialize_ignored_any()
        deserialize_unit_struct(name: &'static str)
        deserialize_tuple(len: usize)
        deserialize_tuple_struct(name: &'static str, len: usize)
        deserialize_struct(name: &'static str, fields: &'static [&'static str])
        deserialize_enum(name: &'static str, variants: &'static [&'static str])
    }

    fn deserialize_f32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, D::Error> {
        visitor.visit_f32(self.float()?)
    }

    fn deserialize_f64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, D::Error> {
        visitor.visit_f64(self.float()?)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        visitor: V,
    ) -> Result<V::Value, D::Error> {
        if name == RAW {
            return self.inner.deserialize_newtype_struct(name, visitor);
        }
        let visitor = self.wrap(visitor);
        self.inner.deserialize_newtype_struct(name, visitor)
    }

    // shortcut: each level of nesting scans its text again; only the types that read any value,
    // as the untagged enums, come here.
    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, D::Error> {
        if self.key {
            return self.inner.deserialize_any(visitor);
        }
        let (depth, key) = (self.depth, self.key);
        let text = <&RawValue>::deserialize(self.inner)?.get();
        let number = text.starts_with(|c: char| c == '-' || c.is_ascii_digit());
        let integer = text != "-0" && !text.contains(['.', 'e', 'E']);
        if number {
            if integer && let Ok(n) = text.parse() {
                return visitor.visit_u64(n);
            }
            if integer && let Ok(n) = text.parse() {
                return visitor.visit_i64(n);
            }
            let float = text.parse().ok().filter(|f: &f64| f.is_finite());
            // With `arbitrary_precision` a `Number` keeps the digits an `f64` cannot hold.
            let keep = |f: &f64| !*ARBITRARY_PRECISION || is_written_as(*f, text);
            match float.filter(keep) {
                Some(f) => return visitor.visit_f64(f),
                None if !*ARBITRARY_PRECISION => {
                    return Err(D::Error::custom("number out of range"));
                }
                None => {}
            }
        }
        let mut reader = serde_json::Deserializer::from_str(text);
        let result = match number {
            true => reader.deserialize_any(visitor),
            false => reader.deserialize_any(Exact {
                inner: visitor,
                depth,
                key,
            }),
        };
        result.map_err(D::Error::custom)
    }
}

macro_rules! visit {
    ($($method:ident($ty:ty))*) => {$(
        fn $method<E: Error>(self, value: $ty) -> Result<V::Value, E> {
            self.inner.$method(value)
        }
    )*};
}

impl<'de, V: Visitor<'de>> Visitor<'de> for Exact<V> {
    type Value = V::Value;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.inner.expecting(f)
    }

    visit! {
        visit_bool(bool) visit_char(char) visit_str(&str) visit_borrowed_str(&'de str)
        visit_string(String) visit_bytes(&[u8]) visit_borrowed_bytes(&'de [u8])
        visit_byte_buf(Vec<u8>) visit_i64(i64) visit_i128(i128) visit_u64(u64) visit_u128(u128)
        visit_f64(f64)
    }

    fn visit_none<E: Error>(self) -> Result<V::Value, E> {
        self.inner.visit_none()
    }

    fn visit_unit<E: Error>(self) -> Result<V::Value, E> {
        self.inner.visit_unit()
    }

    fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<V::Value, D::Error> {
        let d = self.wrap(d);
        self.inner.visit_some(d)
    }

    fn visit_newtype_struct<D: Deserializer<'de>>(self, d: D) -> Result<V::Value, D::Error> {
        let d = self.wrap(d);
        self.inner.visit_newtype_struct(d)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, items: A) -> Result<V::Value, A::Error> {
        let Exact { inner, depth, key } = self;
        let items = Exact {
            inner: (),
            depth,
            key,
        }
        .nested(items)?;
        inner.visit_seq(items)
    }

    fn visit_map<A: MapAccess<'de>>(self, entries: A) -> Result<V::Value, A::Error> {
        let Exact { inner, depth, key } = self;
        let entries = Exact {
            inner: (),
            depth,
            key,
        }
        .nested(entries)?;
        inner.visit_map(entries)
    }

    fn visit_enum<A: EnumAccess<'de>>(self, data: A) -> Result<V::Value, A::Error> {
        let Exact { inner, depth, key } = self;
        let data = Exact {
            inner: (),
            depth,
            key,
        }
        .nested(data)?;
        inner.visit_enum(data)
    }
}

impl<'de, S: DeserializeSeed<'de>> DeserializeSeed<'de> for Exact<S> {
    type Value = S::Value;

    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<S::Value, D::Error> {
        let d = self.wrap(d);
        self.inner.deserialize(d)
    }
}

impl<'de, A: SeqAccess<'de>> SeqAccess<'de> for Exact<A> {
    type Error = A::Error;

    fn next_element_seed<S: DeserializeSeed<'de>>(
        &mut self,
        seed: S,
    ) -> Result<Option<S::Value>, A::Error> {
        let seed = self.wrap(seed);
        self.inner.next_element_seed(seed)
    }
}

impl<'de, A: MapAccess<'de>> MapAccess<'de> for Exact<A> {
    type Error = A::Error;

    fn next_key_seed<S: DeserializeSeed<'de>>(
        &mut self,
        seed: S,
    ) -> Result<Option<S::Value>, A::Error> {
        self.inner.next_key_seed(Exact {
            key: true,
            ..self.wrap(seed)
        })
    }

    fn next_value_seed<S: DeserializeSeed<'de>>(&mut self, seed: S) -> Result<S::Value, A::Error> {
        let seed = self.wrap(seed);
        self.inner.next_value_seed(seed)
    }
}

impl<'de, A: EnumAccess<'de>> EnumAccess<'de> for Exact<A> {
    type Error = A::Error;
    type Variant = Exact<A::Variant>;

    fn variant_seed<S: DeserializeSeed<'de>>(
        self,
        seed: S,
    ) -> Result<(S::Value, Self::Variant), A::Error> {
        let (depth, key) = (self.depth, self.key);
        let (value, inner) = self.inner.variant_seed(seed)?;
        Ok((value, Exact { inner, depth, key }))
    }
}

impl<'de, A: VariantAccess<'de>> VariantAccess<'de> for Exact<A> {
    type Error = A::Error;

    fn unit_variant(self) -> Result<(), A::Error> {
        self.inner.unit_variant()
    }

    fn newtype_variant_seed<S: DeserializeSeed<'de>>(self, seed: S) -> Result<S::Value, A::Error> {
        let seed = self.wrap(seed);
        self.inner.newtype_variant_seed(seed)
    }

    fn tuple_variant<V: Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value, A::Error> {
        let visitor = self.wrap(visitor);
        self.inner.tuple_variant(len, visitor)
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, A::Error> {
        let visitor = self.wrap(visitor);
        self.inner.struct_variant(fields, visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::is_written_as;

    #[test]
    fn floats_of_both_sizes_are_told_from_longer_numbers() {
        for f in [1e-6_f32, 0.1, 1.5, 1e13, 1e14, 1e15, 1e16, f32::MAX] {
            let text = serde_json::to_string(&f).unwrap();
            assert!(is_written_as(text.parse().unwrap(), &text), "{text}");
        }
        for text in ["0.1000000000000000000001", "123456789012345678901234567890"] {
            assert!(!is_written_as(text.parse().unwrap(), text), "{text}");
        }
    }
}
