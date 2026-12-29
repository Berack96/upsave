//! Conversions between Godot variants and the dynamic values of a schema.

use std::collections::BTreeMap;

use godot::classes::{Object, ProjectSettings, Script};
use godot::prelude::*;
use upsave::{Error, Field, Limits, Schema, Type, TypeDef, Value};

type Converted<T> = Result<T, String>;
type Encoded<T = ()> = Result<T, Error>;

const MAX_DEPTH: usize = 128;

/// Encodes `variant` as the `postcard` payload of `schema`, enforcing `limits.max_payload` on
/// decoded `Value` memory without building an intermediate `Value` tree.
pub fn encode_variant(schema: &Schema, variant: &Variant, limits: &Limits) -> Encoded<Vec<u8>> {
    let mut encoder = BinaryEncoder {
        schema,
        out: Vec::new(),
        budget: limits.max_payload,
        limit: limits.max_payload,
    };
    encoder.encode(&schema.root, variant, 0)?;
    Ok(encoder.out)
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum MapKey {
    Bool(bool),
    Int(i64),
    String(String),
}

struct BinaryEncoder<'a> {
    schema: &'a Schema,
    out: Vec<u8>,
    budget: usize,
    limit: usize,
}

impl BinaryEncoder<'_> {
    fn spend(&mut self, bytes: usize) -> Encoded {
        self.budget = self
            .budget
            .checked_sub(bytes)
            .ok_or(Error::PayloadTooLarge { limit: self.limit })?;
        Ok(())
    }

    fn push_varint(&mut self, mut n: u64) {
        while n >= 0x80 {
            self.out.push(n as u8 | 0x80);
            n >>= 7;
        }
        self.out.push(n as u8);
    }

    fn push_f32s(&mut self, values: &[f32]) {
        for &f in values {
            self.out.extend_from_slice(&f.to_le_bytes());
        }
    }

    fn encode(&mut self, ty: &Type, variant: &Variant, depth: usize) -> Encoded {
        let depth = if matches!(ty, Type::List(_) | Type::Map(..) | Type::Ref(_)) {
            if depth == MAX_DEPTH {
                return Err(Error::Encode("nested too deep".into()));
            }
            depth + 1
        } else {
            depth
        };
        let kind = variant.get_type();
        let wrong = || Error::Encode(format!("expected {ty:?}, got {kind:?}"));
        if !matches!(ty, Type::Option(_)) || variant.is_nil() {
            self.spend(size_of::<Value>())?;
        }
        match ty {
            Type::Option(_) if variant.is_nil() => self.out.push(0),
            Type::Option(inner) => {
                self.out.push(1);
                self.encode(inner, variant, depth)?;
            }
            Type::Bool if kind == VariantType::BOOL => {
                self.out.push(variant.to::<bool>() as u8);
            }
            Type::U8 if kind == VariantType::INT => {
                self.out
                    .push(unsigned_in_range(ty, variant.to(), u8::MAX as u64)? as u8);
            }
            Type::U16 if kind == VariantType::INT => {
                let n = unsigned_in_range(ty, variant.to(), u16::MAX as u64)?;
                self.push_varint(n);
            }
            Type::U32 if kind == VariantType::INT => {
                let n = unsigned_in_range(ty, variant.to(), u32::MAX as u64)?;
                self.push_varint(n);
            }
            Type::U64 if kind == VariantType::INT => {
                let n = unsigned_in_range(ty, variant.to(), u64::MAX)?;
                self.push_varint(n);
            }
            Type::I8 if kind == VariantType::INT => {
                let n = signed_in_range(ty, variant.to(), i8::MIN as i64, i8::MAX as i64)?;
                self.out.push(n as i8 as u8);
            }
            Type::I16 if kind == VariantType::INT => {
                let n = signed_in_range(ty, variant.to(), i16::MIN as i64, i16::MAX as i64)?;
                self.push_varint(zigzag(n));
            }
            Type::I32 if kind == VariantType::INT => {
                let n = signed_in_range(ty, variant.to(), i32::MIN as i64, i32::MAX as i64)?;
                self.push_varint(zigzag(n));
            }
            Type::I64 if kind == VariantType::INT => {
                let n: i64 = variant.to();
                self.push_varint(zigzag(n));
            }
            Type::F32 if kind == VariantType::FLOAT => {
                let f = variant.to::<f64>() as f32;
                self.out.extend_from_slice(&f.to_le_bytes());
            }
            Type::F32 if kind == VariantType::INT => {
                let f = variant.to::<i64>() as f64 as f32;
                self.out.extend_from_slice(&f.to_le_bytes());
            }
            Type::F64 if kind == VariantType::FLOAT => {
                let f: f64 = variant.to();
                self.out.extend_from_slice(&f.to_le_bytes());
            }
            Type::F64 if kind == VariantType::INT => {
                let f = variant.to::<i64>() as f64;
                self.out.extend_from_slice(&f.to_le_bytes());
            }
            Type::String | Type::StringName if kind == VariantType::STRING => {
                let s = variant.to::<GString>().to_string();
                self.spend(s.len())?;
                self.push_varint(s.len() as u64);
                self.out.extend_from_slice(s.as_bytes());
            }
            Type::String | Type::StringName if kind == VariantType::STRING_NAME => {
                let s = variant.to::<StringName>().to_string();
                self.spend(s.len())?;
                self.push_varint(s.len() as u64);
                self.out.extend_from_slice(s.as_bytes());
            }
            Type::Vector2 if kind == VariantType::VECTOR2 => {
                self.spend(2 * size_of::<Value>())?;
                let v: Vector2 = variant.to();
                self.push_f32s(&[v.x, v.y]);
            }
            Type::Vector3 if kind == VariantType::VECTOR3 => {
                self.spend(3 * size_of::<Value>())?;
                let v: Vector3 = variant.to();
                self.push_f32s(&[v.x, v.y, v.z]);
            }
            Type::Vector4 if kind == VariantType::VECTOR4 => {
                self.spend(4 * size_of::<Value>())?;
                let v: Vector4 = variant.to();
                self.push_f32s(&[v.x, v.y, v.z, v.w]);
            }
            Type::Color if kind == VariantType::COLOR => {
                self.spend(4 * size_of::<Value>())?;
                let c: Color = variant.to();
                self.push_f32s(&[c.r, c.g, c.b, c.a]);
            }
            Type::Rect2 if kind == VariantType::RECT2 => {
                self.spend(4 * size_of::<Value>())?;
                let r: Rect2 = variant.to();
                self.push_f32s(&[r.position.x, r.position.y, r.size.x, r.size.y]);
            }
            Type::Quaternion if kind == VariantType::QUATERNION => {
                self.spend(4 * size_of::<Value>())?;
                let q: Quaternion = variant.to();
                self.push_f32s(&[q.x, q.y, q.z, q.w]);
            }
            Type::List(inner) if kind == VariantType::ARRAY => {
                let array: AnyArray = variant.to();
                self.push_varint(array.len() as u64);
                for (i, item) in array.iter_shared().enumerate() {
                    self.encode(inner, &item, depth)
                        .map_err(|e| at_err(&i.to_string(), e))?;
                }
            }
            Type::Map(key_ty, value_ty) if kind == VariantType::DICTIONARY => {
                self.encode_map(key_ty, value_ty, variant, depth)?;
            }
            Type::Ref(name) => match self.schema.types.get(name) {
                Some(TypeDef::Struct(fields)) => {
                    self.encode_struct_fields(fields, variant, depth)?;
                }
                Some(TypeDef::Enum(variants)) if kind == VariantType::DICTIONARY => {
                    let dict: AnyDictionary = variant.to();
                    let variant_name = dict
                        .get("variant")
                        .ok_or_else(|| Error::Encode("missing the key variant".into()))?
                        .stringify()
                        .to_string();
                    let Some(index) = variants.iter().position(|v| v.name == variant_name) else {
                        return Err(Error::Encode(format!(
                            "{name} has no variant {variant_name}"
                        )));
                    };
                    self.push_varint(index as u64);
                    for field in &variants[index].fields {
                        let value = dict.get(field.name.as_str()).unwrap_or_default();
                        self.encode(&field.ty, &value, depth)
                            .map_err(|e| at_err(&field.name, e))?;
                    }
                }
                _ => return Err(wrong()),
            },
            _ => return Err(wrong()),
        }
        Ok(())
    }

    #[inline(never)]
    fn encode_map(
        &mut self,
        key_ty: &Type,
        value_ty: &Type,
        variant: &Variant,
        depth: usize,
    ) -> Encoded {
        let dict: AnyDictionary = variant.to();
        let min_mem = dict
            .len()
            .checked_mul(2 * size_of::<Value>())
            .ok_or(Error::PayloadTooLarge { limit: self.limit })?;
        if min_mem > self.budget {
            return Err(Error::PayloadTooLarge { limit: self.limit });
        }
        let mut entries = Vec::with_capacity(dict.len());
        for (k, v) in dict.iter_shared() {
            let key = read_map_key(key_ty, &k).map_err(|e| at_err("key", e))?;
            entries.push((key, v));
        }
        if !entries.windows(2).all(|w| w[0].0 < w[1].0) {
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            if entries.windows(2).any(|w| w[0].0 == w[1].0) {
                return Err(Error::Encode("the same key twice".into()));
            }
        }
        self.push_varint(entries.len() as u64);
        for (key, val) in entries {
            self.spend(size_of::<Value>())?;
            match (key_ty, &key) {
                (Type::Bool, MapKey::Bool(b)) => self.out.push(*b as u8),
                (Type::U8, MapKey::Int(i)) => self.out.push(*i as u8),
                (Type::U16 | Type::U32 | Type::U64, MapKey::Int(i)) => self.push_varint(*i as u64),
                (Type::I8, MapKey::Int(i)) => self.out.push(*i as i8 as u8),
                (Type::I16 | Type::I32 | Type::I64, MapKey::Int(i)) => self.push_varint(zigzag(*i)),
                (Type::String, MapKey::String(s)) => {
                    self.spend(s.len())?;
                    self.push_varint(s.len() as u64);
                    self.out.extend_from_slice(s.as_bytes());
                }
                _ => unreachable!("checked by read_map_key"),
            }
            self.encode(value_ty, &val, depth).map_err(|e| {
                let name = match &key {
                    MapKey::Bool(b) => b.to_string(),
                    MapKey::Int(i) => i.to_string(),
                    MapKey::String(s) => s.clone(),
                };
                at_err(&name, e)
            })?;
        }
        Ok(())
    }

    fn encode_struct_fields(
        &mut self,
        fields: &[Field],
        variant: &Variant,
        depth: usize,
    ) -> Encoded {
        match variant.get_type() {
            VariantType::OBJECT => {
                let object: Gd<Object> =
                    variant.try_to().map_err(|e| Error::Encode(e.to_string()))?;
                for field in fields {
                    let value = object.get(field.name.as_str());
                    self.encode(&field.ty, &value, depth)
                        .map_err(|e| at_err(&field.name, e))?;
                }
            }
            VariantType::DICTIONARY => {
                let dict: AnyDictionary = variant.to();
                for key in dict.keys_shared() {
                    let key = key.stringify().to_string();
                    if !fields.iter().any(|f| f.name == key) {
                        return Err(Error::Encode(format!("unknown field {key}")));
                    }
                }
                for field in fields {
                    let Some(value) = dict.get(field.name.as_str()) else {
                        return Err(Error::Encode(format!("missing field {}", field.name)));
                    };
                    self.encode(&field.ty, &value, depth)
                        .map_err(|e| at_err(&field.name, e))?;
                }
            }
            kind => return Err(Error::Encode(format!("expected a struct, got {kind:?}"))),
        }
        Ok(())
    }
}

fn read_map_key(ty: &Type, variant: &Variant) -> Encoded<MapKey> {
    let kind = variant.get_type();
    let wrong = || Error::Encode(format!("expected {ty:?}, got {kind:?}"));
    match ty {
        Type::Bool if kind == VariantType::BOOL => Ok(MapKey::Bool(variant.to())),
        Type::U8 if kind == VariantType::INT => {
            let i: i64 = variant.to();
            unsigned_in_range(ty, i, u8::MAX as u64)?;
            Ok(MapKey::Int(i))
        }
        Type::U16 if kind == VariantType::INT => {
            let i: i64 = variant.to();
            unsigned_in_range(ty, i, u16::MAX as u64)?;
            Ok(MapKey::Int(i))
        }
        Type::U32 if kind == VariantType::INT => {
            let i: i64 = variant.to();
            unsigned_in_range(ty, i, u32::MAX as u64)?;
            Ok(MapKey::Int(i))
        }
        Type::U64 if kind == VariantType::INT => {
            let i: i64 = variant.to();
            unsigned_in_range(ty, i, u64::MAX)?;
            Ok(MapKey::Int(i))
        }
        Type::I8 if kind == VariantType::INT => {
            let i: i64 = variant.to();
            signed_in_range(ty, i, i8::MIN as i64, i8::MAX as i64)?;
            Ok(MapKey::Int(i))
        }
        Type::I16 if kind == VariantType::INT => {
            let i: i64 = variant.to();
            signed_in_range(ty, i, i16::MIN as i64, i16::MAX as i64)?;
            Ok(MapKey::Int(i))
        }
        Type::I32 if kind == VariantType::INT => {
            let i: i64 = variant.to();
            signed_in_range(ty, i, i32::MIN as i64, i32::MAX as i64)?;
            Ok(MapKey::Int(i))
        }
        Type::I64 if kind == VariantType::INT => Ok(MapKey::Int(variant.to())),
        Type::String if kind == VariantType::STRING => {
            Ok(MapKey::String(variant.to::<GString>().to_string()))
        }
        Type::String if kind == VariantType::STRING_NAME => {
            Ok(MapKey::String(variant.to::<StringName>().to_string()))
        }
        _ => Err(wrong()),
    }
}

fn unsigned_in_range(ty: &Type, i: i64, max: u64) -> Encoded<u64> {
    if i >= 0 && i as u64 <= max {
        Ok(i as u64)
    } else {
        Err(Error::Encode(format!("expected {ty:?}, got integer")))
    }
}

fn signed_in_range(ty: &Type, i: i64, min: i64, max: i64) -> Encoded<i64> {
    if (min..=max).contains(&i) {
        Ok(i)
    } else {
        Err(Error::Encode(format!("expected {ty:?}, got integer")))
    }
}

fn zigzag(i: i64) -> u64 {
    ((i << 1) ^ (i >> 63)) as u64
}

fn at_err(name: &str, error: Error) -> Error {
    match error {
        Error::Encode(message) => Error::Encode(format!("{name}: {message}")),
        other => other,
    }
}

fn at(name: &str) -> impl Fn(String) -> String + '_ {
    move |e| format!("{name}: {e}")
}

/// `variant` as a value of `ty`: structs from `SaveData` objects or dictionaries.
pub fn to_value(schema: &Schema, ty: &Type, variant: &Variant) -> Converted<Value> {
    let kind = variant.get_type();
    let wrong = || format!("expected {ty:?}, got {kind:?}");
    let floats =
        |values: &[f32]| Value::List(values.iter().map(|&f| Value::Float(f as f64)).collect());
    Ok(match ty {
        Type::Option(_) if variant.is_nil() => Value::Null,
        Type::Option(inner) => to_value(schema, inner, variant)?,
        Type::Bool if kind == VariantType::BOOL => Value::Bool(variant.to()),
        Type::U8
        | Type::U16
        | Type::U32
        | Type::U64
        | Type::I8
        | Type::I16
        | Type::I32
        | Type::I64
            if kind == VariantType::INT =>
        {
            Value::Int(variant.to())
        }
        Type::F32 | Type::F64 if kind == VariantType::FLOAT => Value::Float(variant.to()),
        Type::F32 | Type::F64 if kind == VariantType::INT => {
            Value::Float(variant.to::<i64>() as f64)
        }
        Type::String | Type::StringName if kind == VariantType::STRING => {
            Value::String(variant.to::<GString>().to_string())
        }
        Type::String | Type::StringName if kind == VariantType::STRING_NAME => {
            Value::String(variant.to::<StringName>().to_string())
        }
        Type::Vector2 if kind == VariantType::VECTOR2 => {
            let v: Vector2 = variant.to();
            floats(&[v.x, v.y])
        }
        Type::Vector3 if kind == VariantType::VECTOR3 => {
            let v: Vector3 = variant.to();
            floats(&[v.x, v.y, v.z])
        }
        Type::Vector4 if kind == VariantType::VECTOR4 => {
            let v: Vector4 = variant.to();
            floats(&[v.x, v.y, v.z, v.w])
        }
        Type::Color if kind == VariantType::COLOR => {
            let c: Color = variant.to();
            floats(&[c.r, c.g, c.b, c.a])
        }
        Type::Rect2 if kind == VariantType::RECT2 => {
            let r: Rect2 = variant.to();
            floats(&[r.position.x, r.position.y, r.size.x, r.size.y])
        }
        Type::Quaternion if kind == VariantType::QUATERNION => {
            let q: Quaternion = variant.to();
            floats(&[q.x, q.y, q.z, q.w])
        }
        Type::List(inner) if kind == VariantType::ARRAY => {
            let array: AnyArray = variant.to();
            let mut items = Vec::with_capacity(array.len());
            for (i, item) in array.iter_shared().enumerate() {
                items.push(to_value(schema, inner, &item).map_err(at(&i.to_string()))?);
            }
            Value::List(items)
        }
        Type::Map(key_ty, value_ty) if kind == VariantType::DICTIONARY => {
            let dict: AnyDictionary = variant.to();
            let mut entries = Vec::with_capacity(dict.len());
            for (k, v) in dict.iter_shared() {
                let key = to_value(schema, key_ty, &k).map_err(at("key"))?;
                entries.push((
                    key,
                    to_value(schema, value_ty, &v).map_err(at(&k.stringify().to_string()))?,
                ));
            }
            Value::Map(entries)
        }
        Type::Ref(name) => match schema.types.get(name) {
            Some(TypeDef::Struct(fields)) => Value::Struct(struct_fields(schema, fields, variant)?),
            Some(TypeDef::Enum(variants)) if kind == VariantType::DICTIONARY => {
                let dict: AnyDictionary = variant.to();
                let variant_name = dict
                    .get("variant")
                    .ok_or("missing the key variant")?
                    .stringify()
                    .to_string();
                let Some(found) = variants.iter().find(|v| v.name == variant_name) else {
                    return Err(format!("{name} has no variant {variant_name}"));
                };
                let mut fields = BTreeMap::new();
                for field in &found.fields {
                    let value = dict.get(field.name.as_str()).unwrap_or_default();
                    fields.insert(
                        field.name.clone(),
                        to_value(schema, &field.ty, &value).map_err(at(&field.name))?,
                    );
                }
                Value::Enum {
                    variant: variant_name,
                    fields,
                }
            }
            _ => return Err(wrong()),
        },
        _ => return Err(wrong()),
    })
}

/// The fields of a struct from an object, or from a dictionary with exactly those keys.
fn struct_fields(
    schema: &Schema,
    fields: &[Field],
    variant: &Variant,
) -> Converted<BTreeMap<String, Value>> {
    let mut values = BTreeMap::new();
    match variant.get_type() {
        VariantType::OBJECT => {
            let object: Gd<Object> = variant.try_to().map_err(|e| e.to_string())?;
            for field in fields {
                let value = object.get(field.name.as_str());
                values.insert(
                    field.name.clone(),
                    to_value(schema, &field.ty, &value).map_err(at(&field.name))?,
                );
            }
        }
        VariantType::DICTIONARY => {
            let dict: AnyDictionary = variant.to();
            for key in dict.keys_shared() {
                let key = key.stringify().to_string();
                if !fields.iter().any(|f| f.name == key) {
                    return Err(format!("unknown field {key}"));
                }
            }
            for field in fields {
                let Some(value) = dict.get(field.name.as_str()) else {
                    return Err(format!("missing field {}", field.name));
                };
                values.insert(
                    field.name.clone(),
                    to_value(schema, &field.ty, &value).map_err(at(&field.name))?,
                );
            }
        }
        kind => return Err(format!("expected a struct, got {kind:?}")),
    }
    Ok(values)
}

/// `value` of `ty` as a variant, with structs as dictionaries: what migrations receive.
pub fn to_variant(schema: &Schema, ty: &Type, value: &Value) -> Converted<Variant> {
    let f = |i: usize| match value {
        Value::List(items) => match items.get(i) {
            Some(Value::Float(f)) => Ok(*f as f32),
            _ => Err(format!("expected {ty:?}")),
        },
        _ => Err(format!("expected {ty:?}")),
    };
    Ok(match (ty, value) {
        (_, Value::Null) => Variant::nil(),
        (Type::Option(inner), _) => to_variant(schema, inner, value)?,
        (_, Value::Bool(b)) => b.to_variant(),
        (_, Value::Int(i)) => i.to_variant(),
        (_, Value::UInt(u)) => i64::try_from(*u)
            .map_err(|_| format!("{u} is too large for Godot"))?
            .to_variant(),
        (_, Value::Float(f)) => f.to_variant(),
        (Type::StringName, Value::String(s)) => StringName::from(s.as_str()).to_variant(),
        (_, Value::String(s)) => GString::from(s.as_str()).to_variant(),
        (Type::Vector2, _) => Vector2::new(f(0)?, f(1)?).to_variant(),
        (Type::Vector3, _) => Vector3::new(f(0)?, f(1)?, f(2)?).to_variant(),
        (Type::Vector4, _) => Vector4::new(f(0)?, f(1)?, f(2)?, f(3)?).to_variant(),
        (Type::Color, _) => Color::from_rgba(f(0)?, f(1)?, f(2)?, f(3)?).to_variant(),
        (Type::Rect2, _) => {
            Rect2::new(Vector2::new(f(0)?, f(1)?), Vector2::new(f(2)?, f(3)?)).to_variant()
        }
        (Type::Quaternion, _) => Quaternion::new(f(0)?, f(1)?, f(2)?, f(3)?).to_variant(),
        (Type::List(inner), Value::List(items)) => {
            let mut array = VarArray::new();
            for item in items {
                array.push(&to_variant(schema, inner, item)?);
            }
            array.to_variant()
        }
        (Type::Map(key_ty, value_ty), Value::Map(entries)) => {
            let mut dict = VarDictionary::new();
            for (k, v) in entries {
                dict.set(
                    &to_variant(schema, key_ty, k)?,
                    &to_variant(schema, value_ty, v)?,
                );
            }
            dict.to_variant()
        }
        (Type::Ref(name), Value::Struct(values))
        | (Type::Ref(name), Value::Enum { fields: values, .. }) => {
            let fields = match (schema.types.get(name), value) {
                (Some(TypeDef::Struct(fields)), Value::Struct(_)) => fields,
                (Some(TypeDef::Enum(variants)), Value::Enum { variant, .. }) => {
                    &variants
                        .iter()
                        .find(|v| &v.name == variant)
                        .ok_or("unknown variant")?
                        .fields
                }
                _ => return Err(format!("expected {ty:?}")),
            };
            let mut dict = VarDictionary::new();
            if let Value::Enum { variant, .. } = value {
                dict.set(&"variant".to_variant(), &variant.as_str().to_variant());
            }
            for field in fields {
                let value = values
                    .get(&field.name)
                    .ok_or(format!("missing field {}", field.name))?;
                dict.set(
                    &field.name.as_str().to_variant(),
                    &to_variant(schema, &field.ty, value)?,
                );
            }
            dict.to_variant()
        }
        _ => return Err(format!("expected {ty:?}")),
    })
}

/// Replaces the dictionaries of the structs in `variant` with new instances of their `SaveData` class.
pub fn to_objects(schema: &Schema, ty: &Type, variant: Variant) -> Converted<Variant> {
    if variant.is_nil() {
        return Ok(variant);
    }
    Ok(match ty {
        Type::Option(inner) => to_objects(schema, inner, variant)?,
        Type::List(inner) => {
            let array: VarArray = variant.to();
            let mut objects = VarArray::new();
            for item in array.iter_shared() {
                objects.push(&to_objects(schema, inner, item)?);
            }
            objects.to_variant()
        }
        Type::Map(_, value_ty) => {
            let dict: VarDictionary = variant.to();
            let mut objects = VarDictionary::new();
            for (k, v) in dict.iter_shared() {
                objects.set(&k, &to_objects(schema, value_ty, v)?);
            }
            objects.to_variant()
        }
        Type::Ref(name) => match schema.types.get(name) {
            Some(TypeDef::Struct(fields)) => {
                let dict: VarDictionary = variant.to();
                let mut object = instantiate(name)?;
                for field in fields {
                    let value =
                        to_objects(schema, &field.ty, dict.get_or_nil(field.name.as_str()))?;
                    let current = object.get(field.name.as_str());
                    // Typed arrays and dictionaries reject untyped ones: fill the property's own.
                    match current.get_type() {
                        VariantType::ARRAY | VariantType::DICTIONARY => {
                            current.call("assign", &[value]);
                        }
                        _ => object.set(field.name.as_str(), &value),
                    }
                }
                object.to_variant()
            }
            Some(TypeDef::Enum(variants)) => {
                let mut dict: VarDictionary = variant.to();
                let name = dict.get_or_nil("variant").stringify().to_string();
                let fields = variants
                    .iter()
                    .find(|v| v.name == name)
                    .map_or(&[][..], |v| &v.fields);
                for field in fields {
                    let value =
                        to_objects(schema, &field.ty, dict.get_or_nil(field.name.as_str()))?;
                    dict.set(&field.name.as_str().to_variant(), &value);
                }
                dict.to_variant()
            }
            None => variant,
        },
        _ => variant,
    })
}

/// A new instance of the global script class `name`.
fn instantiate(name: &str) -> Converted<Gd<Object>> {
    let classes = ProjectSettings::singleton().get_global_class_list();
    let path = classes
        .iter_shared()
        .find(|c| c.get_or_nil("class").stringify() == name)
        .map(|c| c.get_or_nil("path").stringify())
        .ok_or(format!("no class named {name}"))?;
    let script = try_load::<Script>(&path).map_err(|e| e.to_string())?;
    script
        .upcast::<Object>()
        .call("new", &[])
        .try_to::<Gd<Object>>()
        .map_err(|e| format!("cannot create a {name}: {e}"))
}
