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
use syn::{Attribute, Data, DeriveInput, Expr, Fields, Ident, Lit, Meta, visit::Visit};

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
        let ty: syn::Type = syn::parse_quote!(&'a [crate::Message; 2 + 2]);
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
