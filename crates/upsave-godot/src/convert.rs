//! Conversions between Godot variants and the dynamic values of a schema.

use std::collections::BTreeMap;

use godot::classes::{Object, ProjectSettings, Script};
use godot::prelude::*;
use upsave_core::{Field, Schema, Type, TypeDef, Value};

type Converted<T> = Result<T, String>;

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
