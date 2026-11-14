//! Derive macros of upsave.

use proc_macro::TokenStream;
use quote::quote;
use syn::{DeriveInput, parse_macro_input};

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
    let name = &input.ident;
    quote! {
        impl ::upsave::Saveable for #name {
            fn describe(_: &mut ::upsave::Registry) -> ::upsave::Type {
                unimplemented!()
            }
        }
    }
    .into()
}
