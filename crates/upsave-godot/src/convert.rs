//! Conversions between Godot variants and the dynamic values of a schema.

use std::collections::BTreeMap;

use godot::classes::{Object, ProjectSettings, Script};
use godot::prelude::*;
use upsave::{Error, Fail, Field, Limits, Schema, Type, TypeDef, Value};

type Converted<T> = Result<T, String>;
type Step<T = ()> = Result<T, Fail>;

const MAX_DEPTH: usize = 128;

/// Encodes `variant` as the `postcard` payload of `schema`, enforcing `limits.max_payload` on
/// decoded `Value` memory without building an intermediate `Value` tree.
pub fn encode_variant(
    schema: &Schema,
    variant: &Variant,
    limits: &Limits,
) -> Result<Vec<u8>, Error> {
    let cache = KeyCache::new(schema);
    let mut encoder = BinaryEncoder {
        cache: &cache,
        out: Vec::new(),
        budget: limits.max_payload,
    };
    encoder
        .encode(&schema.root, variant, 0)
        .map_err(|f| f.into_encode(limits.max_payload))?;
    Ok(encoder.out)
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum MapKey {
    Bool(bool),
    Int(i64),
    String(String),
}

enum CachedDef<'a> {
    Struct(Vec<(&'a Field, StringName)>),
    Enum(Vec<(&'a str, Vec<(&'a Field, Variant)>)>),
}

/// Pre-built Godot `StringName` and `Variant` keys for one `Schema`, avoiding repeated FFI
/// allocations across many objects.
struct KeyCache<'a> {
    defs: BTreeMap<&'a str, CachedDef<'a>>,
    variant_key: Variant,
}

impl<'a> KeyCache<'a> {
    fn new(schema: &'a Schema) -> Self {
        let defs = schema
            .types
            .iter()
            .map(|(name, def)| {
                let cached = match def {
                    TypeDef::Struct(fields) => CachedDef::Struct(
                        fields
                            .iter()
                            .map(|f| (f, StringName::from(f.name.as_str())))
                            .collect(),
                    ),
                    TypeDef::Enum(variants) => CachedDef::Enum(
                        variants
                            .iter()
                            .map(|v| {
                                let fs = v
                                    .fields
                                    .iter()
                                    .map(|f| (f, f.name.as_str().to_variant()))
                                    .collect();
                                (v.name.as_str(), fs)
                            })
                            .collect(),
                    ),
                };
                (name.as_str(), cached)
            })
            .collect();
        Self {
            defs,
            variant_key: "variant".to_variant(),
        }
    }
}

struct BinaryEncoder<'a> {
    cache: &'a KeyCache<'a>,
    out: Vec<u8>,
    budget: usize,
}

impl BinaryEncoder<'_> {
    fn spend(&mut self, bytes: usize) -> Step {
        self.budget = self.budget.checked_sub(bytes).ok_or_else(Fail::too_large)?;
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

    fn push_gstring(&mut self, gs: &GString) -> Step {
        let chars = gs.chars();
        let mut byte_len = 0usize;
        let mut ascii = true;
        for &ch in chars {
            let len = ch.len_utf8();
            byte_len += len;
            ascii &= len == 1;
        }
        self.spend(byte_len)?;
        self.push_varint(byte_len as u64);
        self.out.reserve(byte_len);
        if ascii {
            for &ch in chars {
                self.out.push(ch as u8);
            }
        } else {
            let mut buf = [0u8; 4];
            for &ch in chars {
                self.out
                    .extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
            }
        }
        Ok(())
    }

    fn encode(&mut self, ty: &Type, variant: &Variant, depth: usize) -> Step {
        let depth = if matches!(ty, Type::List(_) | Type::Map(..) | Type::Ref(_)) {
            if depth == MAX_DEPTH {
                return Err(Fail::new("nested too deep"));
            }
            depth + 1
        } else {
            depth
        };
        let kind = variant.get_type();
        let is_nil = kind == VariantType::NIL;
        let wrong = || Fail::new(format!("expected {ty:?}, got {kind:?}"));
        if !matches!(ty, Type::Option(_)) || is_nil {
            self.spend(size_of::<Value>())?;
        }
        match ty {
            Type::Option(_) if is_nil => self.out.push(0),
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
                let gs: GString = variant.to();
                self.push_gstring(&gs)?;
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
                let len = array.len();
                self.push_varint(len as u64);
                for i in 0..len {
                    let item = array.at(i);
                    self.encode(inner, &item, depth)
                        .map_err(|f| f.at(i.to_string()))?;
                }
            }
            Type::Map(key_ty, value_ty) if kind == VariantType::DICTIONARY => {
                self.encode_map(key_ty, value_ty, variant, depth)?;
            }
            Type::Ref(name) => match self.cache.defs.get(name.as_str()) {
                Some(CachedDef::Struct(fields)) => {
                    self.encode_struct_fields(fields, variant, depth)?;
                }
                Some(CachedDef::Enum(variants)) if kind == VariantType::DICTIONARY => {
                    self.encode_enum_dict(name, variants, variant, depth)?;
                }
                Some(_) => return Err(wrong()),
                None => return Err(Fail::new(format!("unknown type {name}"))),
            },
            _ => return Err(wrong()),
        }
        Ok(())
    }

    fn encode_enum_dict(
        &mut self,
        name: &str,
        variants: &[(&str, Vec<(&Field, Variant)>)],
        variant: &Variant,
        depth: usize,
    ) -> Step {
        let dict = variant.to::<AnyDictionary>().try_cast_var_dictionary();
        let v = match &dict {
            Ok(vd) => {
                let v = vd.get_or_nil(&self.cache.variant_key);
                if v.get_type() == VariantType::NIL && !vd.contains_key(&self.cache.variant_key) {
                    return Err(Fail::new("missing the key variant"));
                }
                v
            }
            Err(d) => d
                .get(&self.cache.variant_key)
                .ok_or_else(|| Fail::new("missing the key variant"))?,
        };
        let index = find_enum_variant(name, variants, &v)?;
        let (vname, fields) = &variants[index];
        self.push_varint(index as u64);
        for (field, key_var) in fields {
            let value = match &dict {
                Ok(vd) => vd.get_or_nil(key_var),
                Err(d) => d.get(key_var).unwrap_or_default(),
            };
            self.encode(&field.ty, &value, depth)
                .map_err(|f| f.at(&field.name).at(*vname))?;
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
    ) -> Step {
        let dict: AnyDictionary = variant.to();
        let len = dict.len();
        let min_mem = len
            .checked_mul(2 * size_of::<Value>())
            .ok_or_else(Fail::too_large)?;
        if min_mem > self.budget {
            return Err(Fail::too_large());
        }
        let mut entries = Vec::with_capacity(len);
        let keys = dict.keys_array();
        let values = dict.values_array();
        for i in 0..len {
            let key = read_map_key(key_ty, &keys.at(i)).map_err(|f| f.at(format!("key {i}")))?;
            entries.push((key, values.at(i)));
        }
        if !entries.windows(2).all(|w| w[0].0 < w[1].0) {
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            if entries.windows(2).any(|w| w[0].0 == w[1].0) {
                return Err(Fail::new("the same key twice"));
            }
        }
        self.push_varint(entries.len() as u64);
        for (i, (key, val)) in entries.into_iter().enumerate() {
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
            self.encode(value_ty, &val, depth)
                .map_err(|f| f.at(i.to_string()))?;
        }
        Ok(())
    }

    fn encode_struct_fields(
        &mut self,
        fields: &[(&Field, StringName)],
        variant: &Variant,
        depth: usize,
    ) -> Step {
        match variant.get_type() {
            VariantType::OBJECT => {
                let object: Gd<Object> = variant.try_to().map_err(|e| Fail::new(e.to_string()))?;
                for (field, sn) in fields {
                    let value = object.get(sn);
                    self.encode(&field.ty, &value, depth)
                        .map_err(|f| f.at(&field.name))?;
                }
            }
            VariantType::DICTIONARY => {
                let dict: AnyDictionary = variant.to();
                for key in dict.keys_shared() {
                    let key = key.stringify().to_string();
                    if !fields.iter().any(|(f, _)| f.name == key) {
                        return Err(Fail::new(format!("unknown field {key}")));
                    }
                }
                for (field, _) in fields {
                    let Some(value) = dict.get(field.name.as_str()) else {
                        return Err(Fail::new(format!("missing field {}", field.name)));
                    };
                    self.encode(&field.ty, &value, depth)
                        .map_err(|f| f.at(&field.name))?;
                }
            }
            kind => return Err(Fail::new(format!("expected a struct, got {kind:?}"))),
        }
        Ok(())
    }
}

fn find_enum_variant(
    name: &str,
    variants: &[(&str, Vec<(&Field, Variant)>)],
    value: &Variant,
) -> Step<usize> {
    let gs: GString = if value.get_type() == VariantType::STRING {
        value.to()
    } else {
        value.stringify()
    };
    variants
        .iter()
        .position(|(vname, _)| gs == *vname)
        .ok_or_else(|| Fail::new(format!("{name} has no variant {gs}")))
}

fn read_map_key(ty: &Type, variant: &Variant) -> Step<MapKey> {
    let kind = variant.get_type();
    let wrong = || Fail::new(format!("expected {ty:?}, got {kind:?}"));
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

fn unsigned_in_range(ty: &Type, i: i64, max: u64) -> Step<u64> {
    if i >= 0 && i as u64 <= max {
        Ok(i as u64)
    } else {
        Err(Fail::new(format!("expected {ty:?}, got integer")))
    }
}

fn signed_in_range(ty: &Type, i: i64, min: i64, max: i64) -> Step<i64> {
    if (min..=max).contains(&i) {
        Ok(i)
    } else {
        Err(Fail::new(format!("expected {ty:?}, got integer")))
    }
}

fn zigzag(i: i64) -> u64 {
    ((i << 1) ^ (i >> 63)) as u64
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
