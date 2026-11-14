//! Derive macros of upsave.

use std::fs;
use std::path::{Path, PathBuf};

use proc_macro::TokenStream;
use proc_macro2::TokenStream as Tokens;
use quote::quote;
use syn::{Data, DeriveInput, GenericArgument, Ident, LitStr, PathArguments, parse_macro_input};
use upsave_core::{Field, Schema, Type, TypeDef, Variant};

/// Implements `upsave::Saveable` for a struct or an enum whose fields are `Saveable`.
///
/// A field renamed since the previous snapshot declares its old name with
/// `#[upsave(renamed_from = "old_name")]`.
///
/// When a folder `upsave/migrations` is found going up from the source file to its package root,
/// the type must match its definition in the `schema.json` of the latest migration there:
/// otherwise compilation fails with "schema changed, run `upsave makemigrations`".
#[proc_macro_derive(Saveable, attributes(upsave))]
pub fn derive_saveable(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// A field of the type: its schema name, Rust type and old name.
struct Desc {
    name: String,
    ty: syn::Type,
    renamed_from: Option<String>,
}

fn expand(input: &DeriveInput) -> syn::Result<Tokens> {
    let ident = &input.ident;
    if !input.generics.params.is_empty() {
        let message = "Saveable does not support generic types";
        return Err(syn::Error::new_spanned(&input.generics, message));
    }
    let name = ident.to_string();
    // The fields of the struct, or of each variant of the enum.
    let groups = match &input.data {
        Data::Struct(data) => vec![(None, fields(&data.fields)?)],
        Data::Enum(data) => data
            .variants
            .iter()
            .map(|v| Ok((Some(v.ident.to_string()), fields(&v.fields)?)))
            .collect::<syn::Result<_>>()?,
        Data::Union(_) => return Err(syn::Error::new_spanned(ident, "unions are not Saveable")),
    };

    let field_tokens = |descs: &[Desc]| {
        let fields = descs.iter().map(|Desc { name, ty, .. }| {
            quote!(::upsave::Field {
                name: #name.into(),
                ty: <#ty as ::upsave::Saveable>::describe(registry),
            })
        });
        quote!(::std::vec![#(#fields),*])
    };
    let def = match &input.data {
        Data::Struct(_) => {
            let fields = field_tokens(&groups[0].1);
            quote!(::upsave::TypeDef::Struct(#fields))
        }
        _ => {
            let variants = groups.iter().map(|(variant, descs)| {
                let fields = field_tokens(descs);
                quote!(::upsave::Variant { name: #variant.into(), fields: #fields })
            });
            quote!(::upsave::TypeDef::Enum(::std::vec![#(#variants),*]))
        }
    };
    let renames = groups.iter().flat_map(|(variant, descs)| {
        let at = match variant {
            Some(variant) => format!("{name}::{variant}"),
            None => name.clone(),
        };
        descs.iter().filter_map(move |desc| {
            let (from, to) = (desc.renamed_from.as_ref()?, &desc.name);
            Some(quote!(::upsave::Rename { at: #at.into(), from: #from.into(), to: #to.into() }))
        })
    });

    let check = check_snapshot(ident, &type_def(&input.data, &groups))
        .unwrap_or_else(syn::Error::into_compile_error);
    Ok(quote! {
        impl ::upsave::Saveable for #ident {
            fn describe(registry: &mut ::upsave::Registry) -> ::upsave::Type {
                if !registry.types.contains_key(#name) {
                    // A placeholder first: a recursive type finds itself and stops.
                    let placeholder = ::upsave::TypeDef::Struct(::std::vec::Vec::new());
                    registry.types.insert(#name.into(), placeholder);
                    let def = #def;
                    registry.types.insert(#name.into(), def);
                    registry.renames.extend([#(#renames),*]);
                }
                ::upsave::Type::Ref(#name.into())
            }
        }
        #check
    })
}

/// Named fields keep their name, tuple fields are `"0"`, `"1"`…
fn fields(fields: &syn::Fields) -> syn::Result<Vec<Desc>> {
    let mut descs = Vec::new();
    for (i, field) in fields.iter().enumerate() {
        let mut renamed_from = None;
        for attr in field.attrs.iter().filter(|a| a.path().is_ident("upsave")) {
            attr.parse_nested_meta(|meta| {
                if !meta.path.is_ident("renamed_from") {
                    return Err(meta.error("expected `renamed_from = \"…\"`"));
                }
                renamed_from = Some(meta.value()?.parse::<LitStr>()?.value());
                Ok(())
            })?;
        }
        let name = match &field.ident {
            Some(ident) => ident.to_string(),
            None => i.to_string(),
        };
        descs.push(Desc {
            name,
            ty: field.ty.clone(),
            renamed_from,
        });
    }
    Ok(descs)
}

/// The definition of the type as `Saveable::describe` builds it, read from the source.
fn type_def(data: &Data, groups: &[(Option<String>, Vec<Desc>)]) -> TypeDef {
    let fields = |descs: &[Desc]| {
        let field = |d: &Desc| Field {
            name: d.name.clone(),
            ty: type_of(&d.ty),
        };
        descs.iter().map(field).collect()
    };
    match data {
        Data::Struct(_) => TypeDef::Struct(fields(&groups[0].1)),
        _ => TypeDef::Enum(
            groups
                .iter()
                .map(|(variant, descs)| Variant {
                    name: variant.clone().unwrap_or_default(),
                    fields: fields(descs),
                })
                .collect(),
        ),
    }
}

/// The schema type of a Rust type, by its name.
// shortcut: type aliases and types with a hand-written `Saveable` become a `ref` to their name,
// so the snapshot check reports them as changed; resolve them if a game needs them.
fn type_of(ty: &syn::Type) -> Type {
    let syn::Type::Path(path) = ty else {
        return Type::Ref(quote!(#ty).to_string());
    };
    let last = path.path.segments.last().expect("a path has a segment");
    let mut args = Vec::new();
    if let PathArguments::AngleBracketed(generics) = &last.arguments {
        for arg in &generics.args {
            if let GenericArgument::Type(ty) = arg {
                args.push(type_of(ty));
            }
        }
    }
    let name = last.ident.to_string();
    match (name.as_str(), args.as_slice()) {
        ("bool", []) => Type::Bool,
        ("u8", []) => Type::U8,
        ("u16", []) => Type::U16,
        ("u32", []) => Type::U32,
        ("u64", []) => Type::U64,
        ("i8", []) => Type::I8,
        ("i16", []) => Type::I16,
        ("i32", []) => Type::I32,
        ("i64", []) => Type::I64,
        ("f32", []) => Type::F32,
        ("f64", []) => Type::F64,
        ("String", []) => Type::String,
        ("Option", [ty]) => Type::Option(Box::new(ty.clone())),
        ("Vec", [ty]) => Type::List(Box::new(ty.clone())),
        ("BTreeMap", [key, value]) => Type::Map(Box::new(key.clone()), Box::new(value.clone())),
        _ => Type::Ref(name),
    }
}

/// Compares `def` with the type in the latest snapshot, if the package has one, and includes the
/// snapshot so that cargo recompiles when it changes.
fn check_snapshot(ident: &Ident, def: &TypeDef) -> syn::Result<Tokens> {
    let Some(dir) = proc_macro::Span::call_site()
        .local_file()
        .and_then(|file| migrations_dir(&file))
    else {
        return Ok(Tokens::new());
    };
    // Folders are `NNNN_name`: the latest sorts last.
    let latest = fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.join("schema.json").is_file())
        .max();
    let Some(latest) = latest else {
        return Ok(Tokens::new());
    };
    let path = latest.join("schema.json");
    let error = |message: String| syn::Error::new_spanned(ident, message);
    let snapshot = fs::read_to_string(&path)
        .map_err(|e| e.to_string())
        .and_then(|json| Schema::from_json(&json).map_err(|e| e.to_string()))
        .map_err(|e| error(format!("{}: {e}", path.display())))?;

    let name = ident.to_string();
    if snapshot.types.get(&name) != Some(def) {
        let version = latest.file_name().unwrap_or_default().to_string_lossy();
        return Err(error(format!(
            "`{name}` differs from the snapshot {version}: schema changed, run `upsave makemigrations`"
        )));
    }
    let path = path.canonicalize().unwrap_or(path);
    let path = path.to_string_lossy();
    Ok(quote!(
        const _: &str = include_str!(#path);
    ))
}

/// The first `upsave/migrations` going up from the folder of `file` to its package root.
fn migrations_dir(file: &Path) -> Option<PathBuf> {
    for dir in file.ancestors().skip(1) {
        let candidate = dir.join("upsave/migrations");
        if candidate.is_dir() {
            return Some(candidate);
        }
        if dir.join("Cargo.toml").is_file() {
            return None;
        }
    }
    None
}
