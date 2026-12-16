// SPDX-License-Identifier: MPL-2.0

use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use serde_json::json;
use syn::{
    Expr, Ident, LitStr, Token, Type, braced,
    parse::{Parse, ParseStream},
    parse_macro_input,
};

use crate::metadata;

struct Input {
    path: TokenStream2,
    value: Expr,
    ty: Type,
    length: Expr,
    docs: Option<LitStr>,
}

impl Parse for Input {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let path_content;
        braced!(path_content in input);
        let path = path_content.parse()?;
        input.parse::<Token![,]>()?;
        let value = input.parse()?;
        input.parse::<Token![,]>()?;
        let ty = input.parse()?;
        let mut length = None;
        let mut docs = None;
        while !input.is_empty() {
            input.parse::<Token![,]>()?;
            if input.is_empty() {
                break;
            }
            let option: Ident = input.parse()?;
            input.parse::<Token![=]>()?;
            if option == "length" && length.is_none() {
                length = Some(input.parse()?);
            } else if option == "docs" && docs.is_none() {
                docs = Some(input.parse()?);
            } else {
                return Err(syn::Error::new_spanned(
                    option,
                    "expected `length` or `docs` once",
                ));
            }
        }
        Ok(Self {
            path,
            value,
            ty,
            length: length.unwrap_or_else(|| syn::parse_quote!(1024)),
            docs,
        })
    }
}

/// Replaces a structured trace call with a cached producer and an OQueue write.
///
/// Input:
/// ```rust,ignore
/// trace_structured_data!({ sample.packet }, value, Packet);
/// ```
///
/// Output:
/// ```rust,ignore
/// {
///     static PRODUCER: ::spin::Once<::ostd::orpc::oqueue::RefProducer<Packet>> =
///         ::spin::Once::new();
///     let path: ::ostd::orpc::path::StaticPath = ::ostd::static_path!(sample.packet);
///     ::ostd::orpc::oqueue::trace_structured_data_with_len(path, &(value), 1024, &PRODUCER)
/// };
/// ```
pub(crate) fn expand(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as Input);
    let path = &input.path;
    let value = &input.value;
    let ty = &input.ty;
    let length = &input.length;
    let name = path.to_string().replace(' ', "");
    if let Err(error) = metadata::write("oqueue", &name, || {
        Ok(json!({
            "type": metadata::format_type(ty),
            "docs": input.docs.as_ref().map_or(String::new(), LitStr::value),
            "visibility": "public",
        }))
    }) {
        return error.into_compile_error().into();
    }
    quote!({
        static PRODUCER: ::spin::Once<::ostd::orpc::oqueue::RefProducer<#ty>> = ::spin::Once::new();
        let path: ::ostd::orpc::path::StaticPath = ::ostd::static_path!(#path);
        ::ostd::orpc::oqueue::trace_structured_data_with_len(path, &(#value), #length, &PRODUCER)
    })
    .into()
}

#[cfg(test)]
mod tests {
    use quote::ToTokens;

    use super::*;

    #[test]
    fn parses_docs_and_length_in_either_order() {
        for input in [
            quote!(
                { mm.fault },
                value,
                Message,
                length = 32,
                docs = "Page faults"
            ),
            quote!(
                { mm.fault },
                value,
                Message,
                docs = "Page faults",
                length = 32
            ),
        ] {
            let parsed: Input = syn::parse2(input).unwrap();
            assert_eq!(parsed.path.to_string(), "mm . fault");
            assert_eq!(parsed.docs.unwrap().value(), "Page faults");
            assert_eq!(parsed.length.to_token_stream().to_string(), "32");
        }
    }
}
