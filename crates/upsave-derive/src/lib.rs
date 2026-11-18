//! Derive macros of upsave.

use std::fs;
use std::path::{Path, PathBuf};

use proc_macro::TokenStream;
use proc_macro2::TokenStream as Tokens;
use quote::quote;
use syn::ext::IdentExt;
use syn::{
    Attribute, Data, DeriveInput, GenericArgument, Ident, LitStr, PathArguments, parse_macro_input,
};
use upsave_core::{Field, Schema, Type, TypeDef, Variant};

/// Implements `upsave::Saveable` for a struct or an enum whose fields are `Saveable`.
///
/// A field renamed since the previous snapshot declares its old name with
/// `#[upsave(renamed_from = "old_name")]`.
///
/// The type is saved under its name: two `Saveable` types with the same name fail to compile in
/// one crate, even in different save roots, and across crates building a schema that holds both
/// panics. `#[upsave(name = "OtherName")]` on the type saves it under another name.
///
/// A field whose type comes from another crate, like `glam::Vec3`, needs a schema:
/// - a remote mirror, like serde's: `#[upsave(remote = "glam::Vec3")]` and
///   `#[serde(remote = "glam::Vec3")]` on a struct with the same fields, saved under the last
///   segment of the remote, then `#[upsave(with = "Vec3Def")]` and `#[serde(with = "Vec3Def")]`
///   on the field;
/// - the impls of the `glam` feature: `Vec2`, `Vec3`, `Vec4` and `Quat` are Godot value types;
/// - as a last resort `#[upsave(opaque)]` and `#[serde(with = "upsave::opaque")]`: see `opaque`.
///
/// When a folder `upsave/migrations` is found going up from the source file to its package root,
/// the type must match its definition in the `schema.json` of the latest migration there:
/// otherwise compilation fails with "schema changed, run `upsave makemigrations`". The check is
/// off while the environment variable `UPSAVE_MAKEMIGRATIONS` is set.
#[proc_macro_derive(Saveable, attributes(upsave))]
pub fn derive_saveable(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Implements `upsave::Frozen` for a struct or an enum whose fields are `Frozen`: the type of a
/// past version that migrations written in Rust convert from and to.
#[proc_macro_derive(Frozen)]
pub fn derive_frozen(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand_frozen(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

fn expand_frozen(input: &DeriveInput) -> syn::Result<Tokens> {
    let ident = &input.ident;
    if !input.generics.params.is_empty() {
        let message = "Frozen does not support generic types";
        return Err(syn::Error::new_spanned(&input.generics, message));
    }
    let (from, into) = match &input.data {
        Data::Struct(data) => {
            let (take, pattern, map) = frozen_shape(quote!(Self), &data.fields);
            (
                quote!(match value {
                    ::upsave::Value::Struct(mut fields) => {
                        #take
                        ::std::result::Result::Ok(#pattern)
                    }
                    other => ::std::result::Result::Err(::std::format!("expected a struct, got {other:?}")),
                }),
                quote!({
                    let #pattern = self;
                    ::upsave::Value::Struct(#map)
                }),
            )
        }
        Data::Enum(data) => {
            let (mut from, mut into) = (Vec::new(), Vec::new());
            for variant in &data.variants {
                let (v, name) = (&variant.ident, variant.ident.unraw().to_string());
                let (take, pattern, map) = frozen_shape(quote!(Self::#v), &variant.fields);
                from.push(quote!(#name => { #take ::std::result::Result::Ok(#pattern) }));
                into.push(quote!(#pattern => ::upsave::Value::Enum {
                    variant: ::std::string::String::from(#name),
                    fields: #map,
                }));
            }
            (
                quote!(match value {
                    ::upsave::Value::Enum { variant, mut fields } => match variant.as_str() {
                        #(#from,)*
                        other => ::std::result::Result::Err(::std::format!("unknown variant {other}")),
                    },
                    other => ::std::result::Result::Err(::std::format!("expected an enum, got {other:?}")),
                }),
                quote!(match self { #(#into,)* }),
            )
        }
        Data::Union(_) => return Err(syn::Error::new_spanned(ident, "unions are not Frozen")),
    };
    Ok(quote! {
        impl ::upsave::Frozen for #ident {
            #[allow(unused_mut, unused_variables)]
            fn from_value(value: ::upsave::Value) -> ::std::result::Result<Self, ::std::string::String> {
                #from
            }
            fn into_value(self) -> ::upsave::Value {
                #into
            }
        }
    })
}

/// For `fields` of the struct or variant at `path`: the statements that take them out of a
/// `fields` map into `__f0`, `__f1`…, the pattern binding them, and the map built from them.
fn frozen_shape(path: Tokens, fields: &syn::Fields) -> (Tokens, Tokens, Tokens) {
    let binds: Vec<Ident> = (0..fields.len())
        .map(|i| quote::format_ident!("__f{i}"))
        .collect();
    let names: Vec<String> = fields
        .iter()
        .enumerate()
        .map(|(i, f)| match &f.ident {
            Some(ident) => ident.unraw().to_string(),
            None => i.to_string(),
        })
        .collect();
    let take = quote!(#(let #binds = ::upsave::take_field(&mut fields, #names)?;)*);
    let pattern = match fields {
        syn::Fields::Named(_) => {
            let idents = fields.iter().map(|f| &f.ident);
            quote!(#path { #(#idents: #binds),* })
        }
        syn::Fields::Unnamed(_) => quote!(#path(#(#binds),*)),
        syn::Fields::Unit => path,
    };
    let map = quote!(::std::collections::BTreeMap::from([
        #((::std::string::String::from(#names), ::upsave::Frozen::into_value(#binds))),*
    ]));
    (take, pattern, map)
}

/// The chain of the migrations in a folder, relative to the package root:
/// `include_migrations!("upsave/migrations")` gives a `Result<Migrations>`.
///
/// Each `NNNN_name` folder has its `schema.json` and, after the first, a `migration.rs` with
/// `pub const DESTRUCTIVE: bool` and `pub fn migrate(old: <frozen type of N - 1>) -> <of N>`,
/// in that single file.
#[proc_macro]
pub fn include_migrations(input: TokenStream) -> TokenStream {
    let dir = parse_macro_input!(input as LitStr);
    expand_migrations(&dir)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

fn expand_migrations(dir: &LitStr) -> syn::Result<Tokens> {
    let error = |message: String| syn::Error::new_spanned(dir, message);
    let root = std::env::var("CARGO_MANIFEST_DIR").map_err(|e| error(e.to_string()))?;
    let path = Path::new(&root).join(dir.value());
    // Only the files of the existing folders are tracked: a new folder is noticed through the
    // `build.rs` of `upsave init`.
    let mut folders: Vec<PathBuf> = fs::read_dir(&path)
        .map_err(|e| error(format!("{}: {e}", path.display())))?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.is_dir())
        .collect();
    folders.sort();

    let (mut modules, mut steps) = (Vec::new(), Vec::new());
    for folder in folders {
        let folder = folder.canonicalize().unwrap_or(folder);
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        let Some((version, step)) = name
            .split_once('_')
            .and_then(|(n, step)| Some((n.parse::<u16>().ok()?, step)))
        else {
            return Err(error(format!(
                "{}: not a `NNNN_name` folder",
                folder.display()
            )));
        };
        let schema = folder.join("schema.json");
        fs::read_to_string(&schema)
            .map_err(|e| e.to_string())
            .and_then(|json| Schema::from_json(&json).map_err(|e| e.to_string()))
            .map_err(|e| error(format!("{}: {e}", schema.display())))?;
        let schema = schema.to_string_lossy();

        let migration = folder.join("migration.rs");
        let (destructive, migrate) = if migration.is_file() {
            let module = quote::format_ident!("migration_{version}");
            let migration = migration.to_string_lossy();
            modules.push(quote!(#[path = #migration] mod #module;));
            (
                quote!(#module::DESTRUCTIVE),
                quote!(::std::option::Option::Some(::upsave::migrate_frozen(#module::migrate))),
            )
        } else {
            (quote!(false), quote!(::std::option::Option::None))
        };
        steps.push(quote!(::upsave::Migration {
            version: #version,
            name: ::std::string::String::from(#step),
            schema: ::upsave::Schema::from_json(include_str!(#schema))
                .expect("checked by include_migrations!"),
            destructive: #destructive,
            migrate: #migrate,
        }));
    }
    Ok(quote!({
        #(#modules)*
        ::upsave::Migrations::new(::std::vec![#(#steps),*])
    }))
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
    let (name, remote) = schema_name(ident, &input.attrs)?;
    check_serde(&input.attrs, remote.as_deref().map(|r| ("remote", r)))?;
    // The fields of the struct, or of each variant of the enum.
    let groups = match &input.data {
        Data::Struct(data) => vec![(None, fields(&data.fields)?)],
        Data::Enum(data) => data
            .variants
            .iter()
            .map(|v| {
                check_serde(&v.attrs, None)?;
                no_upsave(&v.attrs)?;
                Ok((Some(v.ident.unraw().to_string()), fields(&v.fields)?))
            })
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

    let tys: Vec<&syn::Type> = groups
        .iter()
        .flat_map(|(_, d)| d.iter().map(|d| &d.ty))
        .collect();
    // A type and the types of its fields must not share a name, also across crates.
    let name_rust = ident.unraw().to_string();
    let field_types: Vec<Type> = tys.iter().map(|ty| type_of(ty)).collect();
    let mut field_refs = Vec::new();
    for (ty, of) in tys.iter().zip(&field_types) {
        refs(ty, of, &mut field_refs);
    }
    let entries = field_refs.iter().map(|(ty, rust)| {
        quote!(({
            let name = <#ty as ::upsave::Saveable>::NAME;
            if name.is_empty() { #rust } else { name }
        }, <#ty as ::upsave::Saveable>::TYPE_PATH))
    });
    let message = format!(
        "two Saveable types in `{name_rust}` are saved as the same name: set `#[upsave(name = \"…\")]` on one"
    );
    let distinct = quote! {
        const _: () = ::std::assert!(
            ::upsave::distinct_names(&[
                (#name, <#ident as ::upsave::Saveable>::TYPE_PATH),
                #(#entries),*
            ]),
            #message,
        );
    };
    let symbol = format!("upsave_two_Saveable_types_are_named_{name}");
    // Two types with the same name in one crate fail to compile on this symbol. Spanned at the
    // derive: a span in the source would trip `forbid(unsafe_code)` in the game crate.
    let unique = quote! {
        const _: () = {
            #[unsafe(export_name = #symbol)]
            static NAME: u8 = 0;
        };
    };
    let check = check_snapshot(ident, &name, &type_def(&input.data, &groups), &tys)
        .unwrap_or_else(syn::Error::into_compile_error);
    Ok(quote! {
        impl ::upsave::Saveable for #ident {
            const NAME: &'static str = #name;
            const TYPE_PATH: &'static str = ::std::concat!(::std::module_path!(), "::", #name_rust);

            fn describe(registry: &mut ::upsave::Registry) -> ::upsave::Type {
                let owner = ::std::any::type_name::<Self>();
                match registry.owners.insert(#name.into(), owner) {
                    Some(other) => ::std::assert!(
                        other == owner,
                        "two Saveable types are named `{}` ({} and {}): set `#[upsave(name = \"…\")]` on one",
                        #name, other, owner,
                    ),
                    None => {
                        // A placeholder first: a recursive type finds itself and stops.
                        let placeholder = ::upsave::TypeDef::Struct(::std::vec::Vec::new());
                        registry.types.insert(#name.into(), placeholder);
                        let def = #def;
                        registry.types.insert(#name.into(), def);
                        registry.renames.extend([#(#renames),*]);
                    }
                }
                ::upsave::Type::Ref(#name.into())
            }
        }
        #unique
        #distinct
        #check
    })
}

/// The name of the type in the schema and the type it mirrors, from `#[upsave(remote = "…")]`.
/// The name is `#[upsave(name = "…")]`, else the last segment of the remote, else the Rust name.
fn schema_name(ident: &Ident, attrs: &[Attribute]) -> syn::Result<(String, Option<String>)> {
    let (mut name, mut remote) = (None, None);
    for attr in attrs.iter().filter(|a| a.path().is_ident("upsave")) {
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("remote") {
                let lit = meta.value()?.parse::<LitStr>()?;
                let path = lit.parse::<syn::Path>()?;
                let last = path.segments.last().expect("a path has a segment");
                remote = Some((lit.value(), last.ident.unraw().to_string()));
                return Ok(());
            }
            if !meta.path.is_ident("name") {
                return Err(meta.error("expected `name = \"…\"` or `remote = \"…\"` on a type"));
            }
            let lit = meta.value()?.parse::<LitStr>()?;
            // Also part of a linker symbol.
            if syn::parse_str::<Ident>(&lit.value()).is_err() {
                return Err(syn::Error::new_spanned(
                    &lit,
                    "the name must be an identifier",
                ));
            }
            name = Some(lit.value());
            Ok(())
        })?;
    }
    let name = name
        .or_else(|| remote.as_ref().map(|(_, last)| last.clone()))
        .unwrap_or_else(|| ident.unraw().to_string());
    Ok((name, remote.map(|(path, _)| path)))
}

/// `#[serde(...)]` keys that leave the postcard bytes as the schema describes them.
const SERDE_SAFE: [&str; 10] = [
    "rename",
    "rename_all",
    "rename_all_fields",
    "alias",
    "default",
    "deny_unknown_fields",
    "bound",
    "borrow",
    "crate",
    "expecting",
];

/// Rejects the `#[serde(...)]` keys that change the layout: the schema would not match the bytes.
/// `paired` is a key required with that value, as the matching `#[upsave(...)]` declares it.
fn check_serde(attrs: &[Attribute], paired: Option<(&str, &str)>) -> syn::Result<()> {
    let mut seen = false;
    for attr in attrs.iter().filter(|a| a.path().is_ident("serde")) {
        let mut at_key = true;
        let tokens: Vec<_> = attr
            .meta
            .require_list()?
            .tokens
            .clone()
            .into_iter()
            .collect();
        for (i, token) in tokens.iter().enumerate() {
            match token {
                proc_macro2::TokenTree::Ident(key) if at_key => {
                    at_key = false;
                    let key_name = key.to_string();
                    if SERDE_SAFE.contains(&key_name.as_str()) {
                        continue;
                    }
                    let message = match paired {
                        Some((paired, value)) if paired == key_name => {
                            // `key = "value"`: the literal is two tokens after the key.
                            let lit = tokens.get(i + 2).cloned().map(Tokens::from);
                            let lit = lit.and_then(|t| syn::parse2::<LitStr>(t).ok());
                            if lit.is_some_and(|lit| lit.value() == value) {
                                seen = true;
                                continue;
                            }
                            format!(
                                "`#[serde({key})]` must be \"{value}\" here, as in `#[upsave(...)]`"
                            )
                        }
                        _ if key_name == "with" || key_name == "remote" => format!(
                            "`#[serde({key})]` needs the matching `#[upsave({key} = \"…\")]`"
                        ),
                        _ => format!(
                            "`#[serde({key})]` changes the saved data: not supported by Saveable"
                        ),
                    };
                    return Err(syn::Error::new_spanned(key, message));
                }
                proc_macro2::TokenTree::Punct(p) if p.as_char() == ',' => at_key = true,
                _ => {}
            }
        }
    }
    if let Some((key, value)) = paired.filter(|_| !seen) {
        // Without it serde writes the plain type, not what the schema describes.
        let message = format!("needs the matching `#[serde({key} = \"{value}\")]`");
        return Err(syn::Error::new(proc_macro2::Span::call_site(), message));
    }
    Ok(())
}

/// `#[upsave(...)]` goes on fields only.
fn no_upsave(attrs: &[Attribute]) -> syn::Result<()> {
    match attrs.iter().find(|a| a.path().is_ident("upsave")) {
        Some(attr) => Err(syn::Error::new_spanned(
            attr,
            "`#[upsave(...)]` goes on fields only",
        )),
        None => Ok(()),
    }
}

/// Named fields keep their name, tuple fields are `"0"`, `"1"`…
fn fields(fields: &syn::Fields) -> syn::Result<Vec<Desc>> {
    let mut descs = Vec::new();
    for (i, field) in fields.iter().enumerate() {
        let (mut renamed_from, mut with) = (None, None);
        for attr in field.attrs.iter().filter(|a| a.path().is_ident("upsave")) {
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("renamed_from") {
                    renamed_from = Some(meta.value()?.parse::<LitStr>()?.value());
                } else if meta.path.is_ident("with") || meta.path.is_ident("opaque") {
                    if with.is_some() {
                        return Err(meta.error("one of `with` and `opaque` per field"));
                    }
                    with = Some(match meta.path.is_ident("with") {
                        true => meta.value()?.parse::<LitStr>()?.value(),
                        false => "upsave::opaque".to_owned(),
                    });
                } else {
                    return Err(
                        meta.error("expected `renamed_from = \"…\"`, `with = \"…\"` or `opaque`")
                    );
                }
                Ok(())
            })?;
        }
        check_serde(&field.attrs, with.as_deref().map(|w| ("with", w)))?;
        // The schema comes from the mirror of `with`; an opaque field is its bytes.
        let ty = match with.as_deref() {
            None => field.ty.clone(),
            Some("upsave::opaque") => syn::parse_quote!(::std::vec::Vec<u8>),
            Some(mirror) => syn::parse_str(mirror)?,
        };
        let name = match &field.ident {
            Some(ident) => ident.unraw().to_string(),
            None => i.to_string(),
        };
        descs.push(Desc {
            name,
            ty,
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
    let args: Vec<Type> = type_args(ty).into_iter().map(type_of).collect();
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

/// The type arguments of a path type: `T` of `Vec<T>`.
fn type_args(ty: &syn::Type) -> Vec<&syn::Type> {
    let syn::Type::Path(path) = ty else {
        return Vec::new();
    };
    let last = path.path.segments.last().expect("a path has a segment");
    let PathArguments::AngleBracketed(generics) = &last.arguments else {
        return Vec::new();
    };
    let types = generics.args.iter().filter_map(|arg| match arg {
        GenericArgument::Type(ty) => Some(ty),
        _ => None,
    });
    types.collect()
}

/// The parts of `ty` where `snapshot` has a `ref`, with the name it refers to.
fn refs<'a>(ty: &'a syn::Type, snapshot: &'a Type, out: &mut Vec<(&'a syn::Type, &'a str)>) {
    match (snapshot, type_args(ty).as_slice()) {
        (Type::Ref(name), _) => out.push((ty, name)),
        (Type::Option(inner) | Type::List(inner), [arg]) => refs(arg, inner, out),
        (Type::Map(key, value), [k, v]) => {
            refs(k, key, out);
            refs(v, value, out);
        }
        (saved, _) => {
            if let (Some(tag), Type::Ref(_)) = (leaf_tag(saved), type_of(ty)) {
                out.push((ty, tag));
            }
        }
    }
}

/// Compares `def`, whose fields have the Rust types `tys`, with the type in the latest snapshot,
/// if the package has one, and includes the snapshot so that cargo recompiles when it changes.
fn check_snapshot(
    ident: &Ident,
    name: &str,
    def: &TypeDef,
    tys: &[&syn::Type],
) -> syn::Result<Tokens> {
    // `upsave makemigrations` compiles the changed type to read its schema.
    if std::env::var_os("UPSAVE_MAKEMIGRATIONS").is_some() {
        return Ok(Tokens::new());
    }
    let Some(dir) = proc_macro::Span::call_site()
        .local_file()
        .and_then(|file| migrations_dir(&file))
    else {
        return Ok(Tokens::new());
    };
    // Only the latest `schema.json` is tracked: a newer migration folder is noticed through the
    // `build.rs` of `upsave init`. Folders are `NNNN_name`: the latest sorts last.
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

    let version = latest.file_name().unwrap_or_default().to_string_lossy();
    let changed = |problem: &str| {
        error(format!(
            "`{name}` {problem} the snapshot {version}: schema changed, run `upsave makemigrations`"
        ))
    };
    let saved = snapshot
        .types
        .get(name)
        .ok_or_else(|| changed("is not in"))?;
    if !same_shape(def, saved) {
        return Err(changed("differs from"));
    }
    // The Rust type of a field gives its saved name only once compiled: checked by a `const`.
    let saved_tys: Vec<&Type> = match saved {
        TypeDef::Struct(fields) => fields.iter().map(|f| &f.ty).collect(),
        TypeDef::Enum(variants) => variants
            .iter()
            .flat_map(|v| v.fields.iter().map(|f| &f.ty))
            .collect(),
    };
    let mut pairs = Vec::new();
    for (ty, saved) in tys.iter().zip(saved_tys) {
        refs(ty, saved, &mut pairs);
    }
    let asserts = pairs.iter().map(|(ty, expected)| {
        let rust = match type_of(ty) {
            Type::Ref(rust) => rust,
            _ => String::new(),
        };
        let message = format!(
            "`{name}` differs from the snapshot {version}: a field no longer refers to `{expected}`, run `upsave makemigrations`"
        );
        quote!(const _: () = {
            let saved = <#ty as ::upsave::Saveable>::NAME;
            let saved = if saved.is_empty() { #rust } else { saved };
            ::std::assert!(::upsave::same_name(saved, #expected), #message);
        };)
    });
    let path = path.canonicalize().unwrap_or(path);
    let path = path.to_string_lossy();
    Ok(quote!(
        const _: &str = include_str!(#path);
        #(#asserts)*
    ))
}

/// `def` read from the source against the saved one. A `ref` in the source is a Rust type that
/// may be saved under another name or as a Godot value type: checked by a `const` once compiled.
fn same_shape(def: &TypeDef, saved: &TypeDef) -> bool {
    fn ty(source: &Type, saved: &Type) -> bool {
        match (source, saved) {
            (Type::Ref(_), saved) => matches!(saved, Type::Ref(_)) || leaf_tag(saved).is_some(),
            (Type::Option(a), Type::Option(b)) | (Type::List(a), Type::List(b)) => ty(a, b),
            (Type::Map(k, v), Type::Map(saved_k, saved_v)) => ty(k, saved_k) && ty(v, saved_v),
            (a, b) => a == b,
        }
    }
    let fields = |a: &[Field], b: &[Field]| {
        a.len() == b.len()
            && a.iter()
                .zip(b)
                .all(|(a, b)| a.name == b.name && ty(&a.ty, &b.ty))
    };
    match (def, saved) {
        (TypeDef::Struct(a), TypeDef::Struct(b)) => fields(a, b),
        (TypeDef::Enum(a), TypeDef::Enum(b)) => {
            let variant =
                |(a, b): (&Variant, &Variant)| a.name == b.name && fields(&a.fields, &b.fields);
            a.len() == b.len() && a.iter().zip(b).all(variant)
        }
        _ => false,
    }
}

/// The `NAME` of a foreign type saved as a Godot value type, like `glam::Vec3`.
fn leaf_tag(ty: &Type) -> Option<&'static str> {
    match ty {
        Type::Vector2 => Some("vector2"),
        Type::Vector3 => Some("vector3"),
        Type::Vector4 => Some("vector4"),
        Type::Quaternion => Some("quaternion"),
        _ => None,
    }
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
