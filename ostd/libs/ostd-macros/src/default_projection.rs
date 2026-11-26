// SPDX-License-Identifier: MPL-2.0

use proc_macro::TokenStream;
use quote::{format_ident, quote, quote_spanned};
use syn::{
    Data, DeriveInput, Fields, Index, ext::IdentExt, parse_macro_input, parse_quote,
    spanned::Spanned as _,
};

use crate::metadata;

/// Expands a type into its projected type, `DefaultProjection` implementation, and type metadata.
///
/// For example, `#[derive(DefaultProjection)] struct Packet { sequence: u32 }` generates a
/// `PacketDefaultProjection` with a projected `sequence` field and an implementation that projects
/// `self.sequence` into it. The generated type and the source type are registered for OQFS.
pub(crate) fn derive(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    let result = expand(&input).and_then(|(tokens, generated)| {
        if let Some(definition) = generated {
            let name = format_ident!("{}DefaultProjection", input.ident);
            metadata::record_type(&input, || Some(name.to_string()))?;
            metadata::record_projection(&input, &name, definition)?;
        } else {
            metadata::record_type(&input, || Some("::ostd::orpc::oqueue::OID".to_owned()))?;
        }
        let name = &input.ident;
        let (_, generics, _) = input.generics.split_for_impl();
        let projection =
            quote!(<#name #generics as ::ostd::orpc::oqueue::DefaultProjection>::Projection);
        let runtime = metadata::runtime_registration(&input, Some(projection));
        Ok(quote!(#tokens #runtime))
    });
    result.unwrap_or_else(syn::Error::into_compile_error).into()
}

fn expand(
    input: &DeriveInput,
) -> syn::Result<(proc_macro2::TokenStream, Option<proc_macro2::TokenStream>)> {
    let name = &input.ident;
    let generics = &input.generics;
    let visibility = &input.vis;

    match &input.data {
        Data::Struct(data) => expand_struct(name, generics, &data.fields, visibility),
        Data::Enum(data) => expand_enum(name, generics, &data.variants, visibility),
        // A union has no discriminant that identifies which field is initialized.
        Data::Union(_) => return Ok((expand_opaque(name, generics), None)),
    }
    .map(|(tokens, definition)| (tokens, Some(definition)))
}

/// Projects a union to an opaque ID instead of inspecting its active field.
///
/// For example, `union Bits { integer: u32, float: f32 }` gets
/// `type Projection = ::ostd::orpc::oqueue::OID` and projects with `OID::of_ref::<Self>(self)`.
fn expand_opaque(name: &syn::Ident, generics: &syn::Generics) -> proc_macro2::TokenStream {
    let default_projection: syn::Path = parse_quote!(::ostd::orpc::oqueue::DefaultProjection);
    let (impl_generics, type_generics, where_clause) = generics.split_for_impl();

    quote! {
        impl #impl_generics #default_projection for #name #type_generics #where_clause {
            type Projection = ::ostd::orpc::oqueue::OID;

            fn default_projection(&self) -> Self::Projection {
                ::ostd::orpc::oqueue::OID::of_ref::<Self>(self)
            }
        }
    }
}

/// Projects each included struct field into a generated struct of the same shape.
///
/// For example, `struct Packet { sequence: u32 }` produces `PacketDefaultProjection` with
/// `sequence: <u32 as DefaultProjection>::Projection` and projects `self.sequence` into that field.
fn expand_struct(
    name: &syn::Ident,
    generics: &syn::Generics,
    fields: &Fields,
    visibility: &syn::Visibility,
) -> syn::Result<(proc_macro2::TokenStream, proc_macro2::TokenStream)> {
    let default_projection: syn::Path = parse_quote!(::ostd::orpc::oqueue::DefaultProjection);
    let projection_name = format_ident!("{}DefaultProjection", name);
    let mut projection_bounds = generics.clone();

    let mut named_fields = Vec::new();
    let mut named_initializers = Vec::new();
    let mut tuple_fields = Vec::new();
    let mut tuple_initializers = Vec::new();
    let mut projected_types = Vec::new();
    match fields {
        Fields::Named(fields) => {
            for field in &fields.named {
                let ident = field.ident.as_ref().unwrap();
                let Some((projected_ty, initializer)) = project_field(
                    field,
                    quote!(&self.#ident),
                    &mut projection_bounds,
                    &default_projection,
                )?
                else {
                    continue;
                };
                projected_types.push(projected_ty.clone());
                let docs = metadata::docs(&field.attrs);
                named_fields.push(quote!(#[doc = #docs] #ident: #projected_ty));
                named_initializers.push(quote!(#ident: #initializer));
            }
        }
        Fields::Unnamed(fields) => {
            for (index, field) in fields.unnamed.iter().enumerate() {
                let member = Index::from(index);
                let Some((projected_ty, initializer)) = project_field(
                    field,
                    quote!(&self.#member),
                    &mut projection_bounds,
                    &default_projection,
                )?
                else {
                    continue;
                };
                projected_types.push(projected_ty.clone());
                let docs = metadata::docs(&field.attrs);
                tuple_fields.push(quote!(#[doc = #docs] #projected_ty));
                tuple_initializers.push(initializer);
            }
        }
        Fields::Unit => {}
    }

    let helper_generics = projection_generics(generics, &projection_bounds, &projected_types);
    let serde_bound = serialize_bounds(&projected_types);
    let (impl_generics, type_generics, where_clause) = projection_bounds.split_for_impl();
    let (helper_impl_generics, helper_type_generics, helper_where_clause) =
        helper_generics.split_for_impl();

    let (projection_definition, projection_construction) = match fields {
        Fields::Named(_) => (
            quote! {
                #visibility struct #projection_name #helper_generics #helper_where_clause {
                    #(#named_fields,)*
                }
            },
            quote!(#projection_name { #(#named_initializers,)* }),
        ),
        Fields::Unnamed(_) => (
            quote! {
                #visibility struct #projection_name #helper_generics (
                    #(#tuple_fields,)*
                ) #helper_where_clause;
            },
            quote!(#projection_name(#(#tuple_initializers,)*)),
        ),
        Fields::Unit => (
            quote!(#visibility struct #projection_name #helper_generics #helper_where_clause;),
            quote!(#projection_name),
        ),
    };
    let output_type = quote!(#projection_name #helper_type_generics);

    let tokens = quote! {
        #[doc(hidden)]
        #[derive(::serde::Serialize, ::ostd::orpc::oqueue::OQueueTypeMetadata)]
        #[serde(bound(serialize = #serde_bound))]
        #projection_definition

        impl #helper_impl_generics ::core::clone::Clone for #projection_name #helper_type_generics #helper_where_clause {
            fn clone(&self) -> Self {
                *self
            }
        }

        impl #helper_impl_generics ::core::marker::Copy for #projection_name #helper_type_generics #helper_where_clause {}

        impl #impl_generics #default_projection for #name #type_generics #where_clause {
            type Projection = #output_type;

            fn default_projection(&self) -> Self::Projection {
                #projection_construction
            }
        }
    };
    Ok((tokens, projection_definition))
}

/// Projects enum variants into matching variants of a generated projection enum.
///
/// For example, `enum State { Ready, Count(u32) }` produces `StateDefaultProjection` with `Ready`
/// and `Count(<u32 as DefaultProjection>::Projection)` variants.
fn expand_enum(
    name: &syn::Ident,
    generics: &syn::Generics,
    variants: &syn::punctuated::Punctuated<syn::Variant, syn::Token![,]>,
    visibility: &syn::Visibility,
) -> syn::Result<(proc_macro2::TokenStream, proc_macro2::TokenStream)> {
    let default_projection: syn::Path = parse_quote!(::ostd::orpc::oqueue::DefaultProjection);
    let projection_name = format_ident!("{}DefaultProjection", name);
    let mut projection_bounds = generics.clone();
    let mut projection_variants = Vec::new();
    let mut match_arms = Vec::new();
    let mut projected_types = Vec::new();

    for variant in variants {
        let variant_name = &variant.ident;
        let docs = metadata::docs(&variant.attrs);
        match &variant.fields {
            Fields::Unit => {
                projection_variants.push(quote!(#[doc = #docs] #variant_name));
                match_arms.push(quote! {
                    Self::#variant_name => #projection_name::#variant_name
                });
            }
            Fields::Unnamed(fields) => {
                let mut bindings = Vec::new();
                let mut projected_field_types = Vec::new();
                let mut projected_field_values = Vec::new();

                for (index, field) in fields.unnamed.iter().enumerate() {
                    let binding = format_ident!("__field_{index}");
                    let projected = project_field(
                        field,
                        quote!(#binding),
                        &mut projection_bounds,
                        &default_projection,
                    )?;
                    if let Some((projected_ty, initializer)) = projected {
                        projected_types.push(projected_ty.clone());
                        let docs = metadata::docs(&field.attrs);
                        projected_field_types.push(quote!(#[doc = #docs] #projected_ty));
                        bindings.push(quote!(#binding));
                        projected_field_values.push(initializer);
                    } else {
                        bindings.push(quote!(_));
                    }
                }

                projection_variants.push(quote!(
                    #[doc = #docs] #variant_name(#(#projected_field_types),*)
                ));
                match_arms.push(quote! {
                    Self::#variant_name(#(#bindings),*) => {
                        #projection_name::#variant_name(#(#projected_field_values),*)
                    }
                });
            }
            Fields::Named(fields) => {
                let mut projected_fields = Vec::new();
                let mut bindings = Vec::new();
                let mut initializers = Vec::new();

                for field in &fields.named {
                    let ident = field.ident.as_ref().unwrap();
                    let binding = format_ident!("__field_{}", ident);
                    let projected = project_field(
                        field,
                        quote!(#binding),
                        &mut projection_bounds,
                        &default_projection,
                    )?;
                    if let Some((projected_ty, initializer)) = projected {
                        projected_types.push(projected_ty.clone());
                        let docs = metadata::docs(&field.attrs);
                        projected_fields.push(quote!(#[doc = #docs] #ident: #projected_ty));
                        bindings.push(quote!(#ident: #binding));
                        initializers.push(quote!(#ident: #initializer));
                    } else {
                        bindings.push(quote!(#ident: _));
                    }
                }

                projection_variants.push(quote! {
                    #[doc = #docs] #variant_name { #(#projected_fields,)* }
                });
                match_arms.push(quote! {
                    Self::#variant_name { #(#bindings,)* } => {
                        #projection_name::#variant_name { #(#initializers,)* }
                    }
                });
            }
        }
    }

    let helper_generics = projection_generics(generics, &projection_bounds, &projected_types);
    let serde_bound = serialize_bounds(&projected_types);
    let (impl_generics, type_generics, where_clause) = projection_bounds.split_for_impl();
    let (helper_impl_generics, helper_type_generics, helper_where_clause) =
        helper_generics.split_for_impl();
    let output_type = quote!(#projection_name #helper_type_generics);

    let projection_definition = quote! {
        #visibility enum #projection_name #helper_generics #helper_where_clause {
            #(#projection_variants,)*
        }
    };
    let tokens = quote! {
        #[doc(hidden)]
        #[derive(::serde::Serialize, ::ostd::orpc::oqueue::OQueueTypeMetadata)]
        #[serde(bound(serialize = #serde_bound))]
        #projection_definition

        impl #helper_impl_generics ::core::clone::Clone for #projection_name #helper_type_generics #helper_where_clause {
            fn clone(&self) -> Self {
                *self
            }
        }

        impl #helper_impl_generics ::core::marker::Copy for #projection_name #helper_type_generics #helper_where_clause {}

        impl #impl_generics #default_projection for #name #type_generics #where_clause {
            type Projection = #output_type;

            fn default_projection(&self) -> Self::Projection {
                match self {
                    #(#match_arms,)*
                }
            }
        }
    };
    Ok((tokens, projection_definition))
}

fn projection_generics(
    source: &syn::Generics,
    bounds: &syn::Generics,
    projected_types: &[proc_macro2::TokenStream],
) -> syn::Generics {
    use syn::{GenericParam, TypeParamBound};

    fn contains_ident(tokens: proc_macro2::TokenStream, ident: &syn::Ident) -> bool {
        tokens.into_iter().any(|token| match token {
            proc_macro2::TokenTree::Ident(token_ident) => token_ident == *ident,
            proc_macro2::TokenTree::Group(group) => contains_ident(group.stream(), ident),
            _ => false,
        })
    }

    let all_param_idents = source
        .params
        .iter()
        .map(|param| match param {
            GenericParam::Type(param) => param.ident.clone(),
            GenericParam::Lifetime(param) => param.lifetime.ident.clone(),
            GenericParam::Const(param) => param.ident.clone(),
        })
        .collect::<Vec<_>>();
    let used_param_idents = all_param_idents
        .iter()
        .filter(|ident| {
            projected_types
                .iter()
                .any(|ty| contains_ident(ty.clone(), ident))
        })
        .cloned()
        .collect::<Vec<_>>();

    let mut result = source.clone();
    result.params = source
        .params
        .iter()
        .filter(|param| {
            let ident = match param {
                GenericParam::Type(param) => &param.ident,
                GenericParam::Lifetime(param) => &param.lifetime.ident,
                GenericParam::Const(param) => &param.ident,
            };
            used_param_idents.contains(ident)
        })
        .cloned()
        .map(|mut param| {
            match &mut param {
                GenericParam::Type(param) => {
                    param.bounds = param
                        .bounds
                        .iter()
                        .filter(|bound| {
                            matches!(
                                bound,
                                TypeParamBound::Trait(bound)
                                    if matches!(
                                        bound.modifier,
                                        syn::TraitBoundModifier::Maybe(_)
                                    )
                                        && bound.path.is_ident("Sized")
                            )
                        })
                        .cloned()
                        .collect();
                    param.colon_token = (!param.bounds.is_empty()).then(Default::default);
                    param.eq_token = None;
                    param.default = None;
                }
                GenericParam::Lifetime(param) => param.bounds.clear(),
                GenericParam::Const(param) => {
                    param.eq_token = None;
                    param.default = None;
                }
            }
            param
        })
        .collect();

    let base_predicate_count = source
        .where_clause
        .as_ref()
        .map_or(0, |where_clause| where_clause.predicates.len());
    let source_predicates = source
        .where_clause
        .iter()
        .flat_map(|where_clause| &where_clause.predicates)
        .filter(|predicate| {
            let tokens = quote!(#predicate);
            all_param_idents.iter().all(|ident| {
                used_param_idents.contains(ident) || !contains_ident(tokens.clone(), ident)
            })
        });
    // Bounds that mention no generic parameter hold trivially, so they are left off the projection
    // type and its trait impls.
    let projection_predicates = bounds
        .where_clause
        .iter()
        .flat_map(|where_clause| &where_clause.predicates)
        .skip(base_predicate_count)
        .filter(|predicate| {
            let tokens = quote!(#predicate);
            used_param_idents
                .iter()
                .any(|ident| contains_ident(tokens.clone(), ident))
        });
    let predicates = source_predicates
        .chain(projection_predicates)
        .cloned()
        .collect::<syn::punctuated::Punctuated<_, syn::Token![,]>>();
    result.where_clause = if predicates.is_empty() {
        None
    } else {
        Some(syn::WhereClause {
            where_token: Default::default(),
            predicates,
        })
    };
    result
}

fn serialize_bounds(projected_types: &[proc_macro2::TokenStream]) -> syn::LitStr {
    let predicates = projected_types
        .iter()
        .map(|ty| format!("{}: ::serde::Serialize", quote!(#ty)))
        .collect::<Vec<_>>()
        .join(", ");
    syn::LitStr::new(&predicates, proc_macro2::Span::call_site())
}

/// Converts one field into its projected type and value expression.
///
/// For example, `#[projection(opaque)] task: Arc<Task>` becomes an `OID` field initialized from
/// `self.task`; `#[projection(omit)]` contributes no field or initializer.
fn project_field(
    field: &syn::Field,
    value: proc_macro2::TokenStream,
    generics: &mut syn::Generics,
    default_projection: &syn::Path,
) -> syn::Result<Option<(proc_macro2::TokenStream, proc_macro2::TokenStream)>> {
    let mut projection_kind = None;
    let mut has_projection_attribute = false;
    let mut deref = false;
    for attr in field
        .attrs
        .iter()
        .filter(|attr| attr.path().is_ident("projection"))
    {
        if has_projection_attribute {
            return Err(syn::Error::new_spanned(
                attr,
                "only one `projection` attribute is allowed per field",
            ));
        }
        has_projection_attribute = true;
        let options = attr.parse_args_with(|input: syn::parse::ParseStream| {
            syn::punctuated::Punctuated::<syn::Ident, syn::Token![,]>::parse_terminated_with(
                input,
                syn::Ident::parse_any,
            )
        })?;
        for option in options {
            if option == "deref" && !deref {
                deref = true;
            } else if (option == "opaque" || option == "omit" || option == "self")
                && projection_kind.is_none()
            {
                projection_kind = Some(option);
            } else {
                return Err(syn::Error::new_spanned(
                    option,
                    "invalid or duplicate projection option",
                ));
            }
        }
    }

    if projection_kind.as_ref().is_some_and(|kind| kind == "omit") {
        if deref {
            return Err(syn::Error::new_spanned(
                field,
                "`omit` cannot be combined with `deref`",
            ));
        }
        return Ok(None);
    }

    let ty = &field.ty;
    let projected_input = if deref {
        if let syn::Type::Reference(reference) = ty {
            let target = &reference.elem;
            quote!(#target)
        } else {
            quote!(<#ty as ::core::ops::Deref>::Target)
        }
    } else {
        quote!(#ty)
    };
    let projected_value = if deref { quote!(&**(#value)) } else { value };
    match projection_kind
        .as_ref()
        .map(syn::Ident::to_string)
        .as_deref()
    {
        Some("opaque") => {
            let use_opaque_id = if let syn::Type::Reference(reference) = ty {
                deref
                    && match reference.elem.as_ref() {
                        syn::Type::Reference(_) => true,
                        syn::Type::Path(path) => path.path.segments.last().is_some_and(|segment| {
                            segment.ident == "Arc" || segment.ident == "Box"
                        }),
                        _ => false,
                    }
            } else {
                false
            };
            Ok(Some((
                quote!(::ostd::orpc::oqueue::OID),
                if use_opaque_id {
                    quote!(<#projected_input as ::ostd::orpc::oqueue::OpaqueId>::opaque_id(#projected_value))
                } else if deref {
                    quote!(::ostd::orpc::oqueue::OID::of_ref::<#projected_input>(#projected_value))
                } else {
                    quote!(<#ty as ::ostd::orpc::oqueue::OpaqueId>::opaque_id(#projected_value))
                },
            )))
        }
        Some("self") => {
            let span = ty.span();
            generics
                .make_where_clause()
                .predicates
                .push(syn::parse_quote_spanned!(span => #projected_input: Copy + Send + ::serde::Serialize + 'static));
            Ok(Some((
                quote_spanned!(span => #projected_input),
                quote_spanned!(span => *#projected_value),
            )))
        }
        _ => {
            let span = ty.span();
            generics
                .make_where_clause()
                .predicates
                .push(syn::parse_quote_spanned!(span => #projected_input: #default_projection));
            Ok(Some((
                quote_spanned!(span => <#projected_input as #default_projection>::Projection),
                quote_spanned!(span => <#projected_input as #default_projection>::default_projection(#projected_value)),
            )))
        }
    }
}

/// Implements `Projectable` for a type and registers its self-projection metadata.
///
/// For example, `#[derive(Projectable)] struct Marker { tag: u8 }` emits
/// `impl Projectable for Marker {}` and records `Marker` as its own default projection.
pub(crate) fn projectable_derive(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    if let Err(error) = metadata::record_type(&input, || Some("self".to_owned())) {
        return error.into_compile_error().into();
    }
    let name = &input.ident;
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
    let runtime = metadata::runtime_registration(&input, Some(quote!(#name #ty_generics)));
    quote! {
        impl #impl_generics ::ostd::orpc::oqueue::Projectable for #name #ty_generics #where_clause {}
        #runtime
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projected_tuple_metadata_numbers_surviving_fields() {
        let struct_input = parse_quote! {
            struct Message(#[projection(omit)] Vec<u8>, /// Kept field.
                u32);
        };
        let enum_input = parse_quote! {
            enum Message { Tuple(#[projection(omit)] Vec<u8>, u32) }
        };
        let shape = |input| {
            let (_, definition) = expand(&input).unwrap();
            let projection: DeriveInput = syn::parse2(definition.unwrap()).unwrap();
            metadata::build_shape(&projection.data)
        };
        let struct_shape = shape(struct_input);
        let enum_shape = shape(enum_input);
        for fields in [
            &struct_shape["fields"],
            &enum_shape["cases"]["Tuple"]["fields"],
        ] {
            assert_eq!(fields.as_object().unwrap().len(), 1);
            assert!(fields["0"]["type"].as_str().unwrap().contains("u32"));
        }
        assert_eq!(struct_shape["fields"]["0"]["docs"], "Kept field.");
    }
}
