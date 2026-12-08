// SPDX-License-Identifier: MPL-2.0

use std::{
    collections::hash_map::DefaultHasher,
    env, fs,
    hash::{Hash, Hasher},
    path::PathBuf,
};

use proc_macro::Span;
use proc_macro2::TokenStream;
use quote::{ToTokens, quote};
use serde_json::{Map, Value, json};
use syn::{
    Attribute, Data, DeriveInput, Expr, Fields, GenericParam, Ident, Lit, Meta, Type, visit::Visit,
};

pub(crate) fn record_type(
    input: &DeriveInput,
    projection: impl FnOnce() -> Option<String>,
) -> syn::Result<()> {
    write("type", &input.ident.to_string(), || {
        Ok(json!({
            "docs": docs(&input.attrs),
            "visibility": format_visibility(&input.vis),
            "shape": build_shape(&input.data),
            "default_projection": projection(),
            "module_suffix": module(&input.attrs),
        }))
    })
}

pub(crate) fn record_projection(
    source: &DeriveInput,
    name: &Ident,
    definition: TokenStream,
) -> syn::Result<()> {
    write("projection", &name.to_string(), || {
        let projection: DeriveInput = syn::parse2(definition)?;
        Ok(json!({
            "for_type": source.ident.to_string(),
            "shape": build_shape(&projection.data),
            "module_suffix": module(&source.attrs),
        }))
    })
}

pub(crate) fn build_shape(data: &Data) -> Value {
    match data {
        Data::Struct(data) => json!({"fields": build_fields(&data.fields)}),
        Data::Enum(data) => {
            let cases: Map<_, _> = data
                .variants
                .iter()
                .map(|variant| {
                    (
                        variant.ident.to_string(),
                        json!({
                            "docs": docs(&variant.attrs),
                            "fields": build_fields(&variant.fields),
                        }),
                    )
                })
                .collect();
            json!({"cases": cases})
        }
        Data::Union(_) => json!({}),
    }
}

fn build_fields(fields: &Fields) -> Map<String, Value> {
    fields
        .iter()
        .enumerate()
        .map(|(index, field)| {
            (
                field_name(index, field),
                json!({
                    "type": format_type(&field.ty),
                    "docs": docs(&field.attrs),
                }),
            )
        })
        .collect()
}

pub(crate) fn field_name(index: usize, field: &syn::Field) -> String {
    field
        .ident
        .as_ref()
        .map_or_else(|| index.to_string(), ToString::to_string)
}

/// Formats a type from Syn or generated tokens.
pub(crate) fn format_type(ty: &impl ToTokens) -> String {
    let tokens = ty.to_token_stream();
    let Ok(file) = syn::parse2(quote!(type T = #tokens;)) else {
        return tokens.to_string();
    };

    // Prettyplease can panic on verbatim nodes. Keep the original tokens when Syn
    // leaves syntax unparsed, including the insides of macro calls.
    #[derive(Default)]
    struct HasOpaqueTokens(bool);

    impl<'ast> Visit<'ast> for HasOpaqueTokens {
        fn visit_token_stream(&mut self, _: &'ast TokenStream) {
            self.0 = true;
        }
    }

    let mut has_opaque_tokens = HasOpaqueTokens::default();
    has_opaque_tokens.visit_file(&file);
    if has_opaque_tokens.0 {
        return tokens.to_string();
    }

    let formatted = prettyplease::unparse(&file);
    formatted
        .strip_prefix("type T = ")
        .and_then(|ty| ty.strip_suffix(";\n"))
        .map_or_else(|| tokens.to_string(), str::to_owned)
}

/// Formats a visibility modifier from Syn.
pub(crate) fn format_visibility(visibility: &impl ToTokens) -> String {
    let Ok(file) = syn::parse2(quote!(#visibility struct T;)) else {
        return visibility.to_token_stream().to_string();
    };
    let formatted = prettyplease::unparse(&file);
    formatted.strip_suffix("struct T;\n").map_or_else(
        || visibility.to_token_stream().to_string(),
        |vis| vis.trim_end().to_owned(),
    )
}

/// Emits an inventory entry that describes a type using compiler-resolved names.
/// Type and const generic definitions cannot be submitted to inventory without a concrete
/// instantiation; they remain named leaves when encountered in an OQueue schema.
///
/// Input:
/// ```rust,ignore
/// #[derive(OQueueTypeMetadata)]
/// struct Packet { sequence: u32 }
/// ```
///
/// Output:
/// ```rust,ignore
/// struct Packet { sequence: u32 }
///
/// #[cfg(not(baseline_asterinas))]
/// const _: () = {
///     fn describe() -> ::ostd::orpc::oqueue::metadata::TypeMetadata {
///         ::ostd::orpc::oqueue::metadata::TypeMetadata {
///             name: ::core::any::type_name::<Packet>(),
///             docs: "",
///             visibility: "",
///             shape: ::ostd::orpc::oqueue::metadata::Shape::Fields(
///                 ::ostd::orpc::oqueue::metadata::vec![
///                     ::ostd::orpc::oqueue::metadata::Field {
///                         name: "sequence",
///                         type_name: ::core::any::type_name::<u32>(),
///                         docs: "",
///                         related_types: ::ostd::orpc::oqueue::metadata::vec![],
///                     },
///                 ],
///             ),
///             default_projection: None,
///             aliases: ::ostd::orpc::oqueue::metadata::vec![],
///         }
///     }
///     ::ostd::orpc::oqueue::metadata::inventory::submit! {
///         ::ostd::orpc::oqueue::metadata::Registration { describe }
///     }
/// };
/// ```
pub(crate) fn runtime_registration(
    input: &DeriveInput,
    default_projection: Option<TokenStream>,
) -> TokenStream {
    if input
        .generics
        .params
        .iter()
        .any(|param| !matches!(param, GenericParam::Lifetime(_)))
    {
        return TokenStream::new();
    }
    let name = &input.ident;
    let (_, type_generics, where_clause) = input.generics.split_for_impl();
    let lifetimes = input.generics.params.iter().collect::<Vec<_>>();
    let fn_generics = if lifetimes.is_empty() {
        quote!()
    } else {
        quote!(<#(#lifetimes),*>)
    };
    let docs = docs(&input.attrs);
    let visibility = format_visibility(&input.vis);
    let shape = runtime_shape(&input.data);
    let projection = default_projection.map_or_else(
        || quote!(None),
        |ty| quote!(Some(::core::any::type_name::<#ty>())),
    );
    let metadata = quote!(::ostd::orpc::oqueue::metadata);
    quote! {
        #[cfg(not(baseline_asterinas))]
        const _: () = {
            fn describe #fn_generics () -> #metadata::TypeMetadata #where_clause {
                #metadata::TypeMetadata {
                    name: ::core::any::type_name::<#name #type_generics>(),
                    docs: #docs,
                    visibility: #visibility,
                    shape: #shape,
                    default_projection: #projection,
                    aliases: #metadata::vec![],
                }
            }
            #metadata::inventory::submit! { #metadata::Registration { describe } }
        };
    }
}

/// Registers a projectable alias with its compiler-resolved target.
pub(crate) fn runtime_alias(alias: &syn::ItemType) -> TokenStream {
    if !alias.generics.params.is_empty() {
        return TokenStream::new();
    }
    let name = &alias.ident;
    let docs = docs(&alias.attrs);
    let metadata = quote!(::ostd::orpc::oqueue::metadata);
    quote! {
        #[cfg(not(baseline_asterinas))]
        const _: () = {
            #metadata::inventory::submit! {
                #metadata::AliasRegistration {
                    name: concat!(module_path!(), "::", stringify!(#name)),
                    docs: #docs,
                    target: ::core::any::type_name::<#name>,
                }
            }
        };
    }
}

/// Converts a struct or enum body into a runtime metadata shape.
///
/// Input:
/// ```rust,ignore
/// enum State { Ready }
/// ```
///
/// Output:
/// ```rust,ignore
/// ::ostd::orpc::oqueue::metadata::Shape::Cases(
///     ::ostd::orpc::oqueue::metadata::vec![
///         ::ostd::orpc::oqueue::metadata::Case {
///             name: "Ready",
///             docs: "",
///             fields: ::ostd::orpc::oqueue::metadata::vec![],
///         },
///     ],
/// )
/// ```
fn runtime_shape(data: &Data) -> TokenStream {
    let metadata = quote!(::ostd::orpc::oqueue::metadata);
    match data {
        Data::Struct(data) => {
            let fields = runtime_fields(&data.fields);
            quote!(#metadata::Shape::Fields(#metadata::vec![#(#fields),*]))
        }
        Data::Enum(data) => {
            let cases = data.variants.iter().map(|variant| {
                let name = variant.ident.to_string();
                let docs = docs(&variant.attrs);
                let fields = runtime_fields(&variant.fields);
                quote!(#metadata::Case {
                    name: #name,
                    docs: #docs,
                    fields: #metadata::vec![#(#fields),*],
                })
            });
            quote!(#metadata::Shape::Cases(#metadata::vec![#(#cases),*]))
        }
        Data::Union(_) => quote!(#metadata::Shape::Opaque),
    }
}

/// Converts source fields into metadata entries with resolved type names.
///
/// Input:
/// ```rust,ignore
/// struct Packet { sequence: u32 }
/// ```
///
/// Output:
/// ```rust,ignore
/// ::ostd::orpc::oqueue::metadata::Field {
///     name: "sequence",
///     type_name: ::core::any::type_name::<u32>(),
///     docs: "",
///     related_types: ::ostd::orpc::oqueue::metadata::vec![],
/// }
/// ```
fn runtime_fields(fields: &Fields) -> Vec<TokenStream> {
    let metadata = quote!(::ostd::orpc::oqueue::metadata);
    fields
        .iter()
        .enumerate()
        .map(|(index, field)| {
            let name = field_name(index, field);
            let ty = &field.ty;
            let docs = docs(&field.attrs);
            let related = related_types(ty);
            quote!(#metadata::Field {
                name: #name,
                type_name: ::core::any::type_name::<#ty>(),
                docs: #docs,
                related_types: #metadata::vec![#(::core::any::type_name::<#related>()),*],
            })
        })
        .collect()
}

fn related_types(ty: &Type) -> Vec<Type> {
    struct RelatedTypes(Vec<Type>);

    impl<'ast> Visit<'ast> for RelatedTypes {
        fn visit_type(&mut self, ty: &'ast Type) {
            self.0.push(ty.clone());
            syn::visit::visit_type(self, ty);
        }
    }

    let mut related = RelatedTypes(Vec::new());
    syn::visit::visit_type(&mut related, ty);
    related.0
}

pub(crate) fn module(attrs: &[Attribute]) -> Option<String> {
    attrs.iter().find_map(|attr| {
        if !attr.path().is_ident("oqueue_metadata") {
            return None;
        }
        let value = attr.parse_args::<syn::MetaNameValue>().ok()?;
        if !value.path.is_ident("module") {
            return None;
        }
        let Expr::Lit(expr) = value.value else {
            return None;
        };
        let Lit::Str(module) = expr.lit else {
            return None;
        };
        Some(module.value())
    })
}

pub(crate) fn docs(attrs: &[Attribute]) -> String {
    attrs
        .iter()
        .filter_map(|attr| {
            if let Meta::NameValue(meta) = &attr.meta
                && meta.path.is_ident("doc")
                && let Expr::Lit(expr) = &meta.value
                && let Lit::Str(text) = &expr.lit
            {
                return Some(text.value().trim().to_owned());
            }
            None
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub(crate) fn write(
    kind: &str,
    name: &str,
    data: impl FnOnce() -> syn::Result<Value>,
) -> syn::Result<()> {
    let Some(root) = env::var_os("OQUEUE_METADATA_DIR") else {
        return Ok(());
    };
    let span = Span::call_site();
    let source = span.file();
    let source_abs = PathBuf::from(&source).canonicalize().ok();
    let record = json!({
        "version": 1,
        "crate": env::var("CARGO_CRATE_NAME").unwrap_or_default(),
        "manifest_dir": env::var("CARGO_MANIFEST_DIR").unwrap_or_default(),
        "source": source,
        "source_abs": source_abs,
        "line": span.start().line(),
        "kind": kind,
        "name": name,
        "data": data()?,
    });
    let bytes = serde_json::to_vec_pretty(&record)
        .map_err(|error| syn::Error::new(proc_macro2::Span::call_site(), error))?;
    let mut hash = DefaultHasher::new();
    bytes.hash(&mut hash);
    let crate_name = record["crate"].as_str().unwrap_or("unknown");
    let dir = PathBuf::from(root).join(crate_name);
    fs::create_dir_all(&dir)
        .and_then(|()| {
            fs::write(
                dir.join(format!("{:016x}.oqueue.json", hash.finish())),
                bytes,
            )
        })
        .map_err(|error| {
            syn::Error::new(
                proc_macro2::Span::call_site(),
                format!("cannot write OQueue metadata: {error}"),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_rust_types_and_visibility() {
        let ty = quote!(<crate::Message<'a> as crate::Projectable>::Projection);
        assert_eq!(
            format_type(&ty),
            "<crate::Message<'a> as crate::Projectable>::Projection",
        );
        let ty: Type = syn::parse_quote!(&'a [crate::Message; 2 + 2]);
        assert_eq!(format_type(&ty), "&'a [crate::Message; 2 + 2]");
        let vis: syn::Visibility = syn::parse_quote!(pub(in crate::submodule));
        assert_eq!(format_visibility(&vis), "pub(in crate::submodule)");
        assert_eq!(format_visibility(&syn::Visibility::Inherited), "");
    }

    #[test]
    fn preserves_opaque_type_tokens() {
        let ty = quote!([u8; len!("a  ::  b")]);
        assert_eq!(format_type(&ty), ty.to_string());
    }
}
