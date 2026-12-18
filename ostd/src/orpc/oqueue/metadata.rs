// SPDX-License-Identifier: MPL-2.0

//! Runtime type descriptions used by the OQueue filesystem.

pub use alloc::vec;
use alloc::{collections::BTreeMap, vec::Vec};

pub use inventory;
use spin::Once;

/// A field in an OQueue type or enum case.
pub struct Field {
    /// The field name or zero-based tuple index.
    pub name: &'static str,
    /// The field type's Rust `type_name`.
    pub type_name: &'static str,
    /// The field's documentation.
    pub docs: &'static str,
    /// Resolved types nested inside references, arrays, and generic arguments.
    pub related_types: Vec<&'static str>,
}

/// A case in an OQueue enum.
pub struct Case {
    /// The enum variant's name.
    pub name: &'static str,
    /// The enum variant's documentation.
    pub docs: &'static str,
    /// The fields of this variant.
    pub fields: Vec<Field>,
}

/// The structure described for a Rust type.
pub enum Shape {
    /// The fields of a struct.
    Fields(Vec<Field>),
    /// The variants of an enum.
    Cases(Vec<Case>),
    /// A type without structural details in its metadata.
    Opaque,
}

/// An alias whose resolved type name is the enclosing metadata entry's name.
pub struct Alias {
    /// The module-qualified alias name.
    pub name: &'static str,
    /// The alias's documentation.
    pub docs: &'static str,
    /// The aliased type's Rust `type_name`.
    pub target: &'static str,
}

/// The runtime description of a Rust type.
pub struct TypeMetadata {
    /// The type's Rust `type_name`.
    pub name: &'static str,
    /// The type's documentation.
    pub docs: &'static str,
    /// The type's Rust visibility modifier.
    pub visibility: &'static str,
    /// The type's structure.
    pub shape: Shape,
    /// The Rust `type_name` of the default projection's output type, if present.
    pub default_projection: Option<&'static str>,
    /// The known aliases for this type.
    pub aliases: Vec<Alias>,
}

/// A registry entry for a type description.
pub struct Registration {
    /// Returns the description of the registered type.
    pub describe: fn() -> TypeMetadata,
}

/// A registry entry for a type alias.
pub struct AliasRegistration {
    /// The module-qualified alias name.
    pub name: &'static str,
    /// The alias's documentation.
    pub docs: &'static str,
    /// Returns the aliased type's Rust `type_name`.
    pub target: fn() -> &'static str,
}

inventory::collect!(Registration);
inventory::collect!(AliasRegistration);

static CATALOG: Once<BTreeMap<&'static str, TypeMetadata>> = Once::new();

fn merge(existing: &mut TypeMetadata, new: TypeMetadata) {
    if existing.docs.is_empty() {
        existing.docs = new.docs;
    }
    if existing.visibility.is_empty() {
        existing.visibility = new.visibility;
    }
    if matches!(existing.shape, Shape::Opaque) {
        existing.shape = new.shape;
    }
    if existing.default_projection.is_none() {
        existing.default_projection = new.default_projection;
    }
}

/// Descriptions of the types reachable from `roots`, keyed by their resolved names.
///
/// A type without a generated description is included as an opaque leaf. The same type can be
/// included in any number of OQueue metadata files, but only once within each file.
pub fn reachable(roots: &[&'static str]) -> BTreeMap<&'static str, Option<&'static TypeMetadata>> {
    let catalog = CATALOG.call_once(|| {
        let mut catalog = BTreeMap::<&'static str, TypeMetadata>::new();
        for registration in inventory::iter::<Registration> {
            let description = (registration.describe)();
            match catalog.entry(description.name) {
                alloc::collections::btree_map::Entry::Occupied(mut entry) => {
                    merge(entry.get_mut(), description);
                }
                alloc::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(description);
                }
            }
        }
        for alias in inventory::iter::<AliasRegistration> {
            let target = (alias.target)();
            let description = catalog.entry(target).or_insert_with(|| TypeMetadata {
                name: target,
                docs: "",
                visibility: "",
                shape: Shape::Opaque,
                default_projection: None,
                aliases: Vec::new(),
            });
            description.aliases.push(Alias {
                name: alias.name,
                docs: alias.docs,
                target,
            });
        }
        for description in catalog.values_mut() {
            description.aliases.sort_by_key(|alias| alias.name);
            description.aliases.dedup_by_key(|alias| alias.name);
        }
        catalog
    });

    let mut result = BTreeMap::new();
    let mut pending = roots.to_vec();
    while let Some(name) = pending.pop() {
        if result.contains_key(name) {
            continue;
        }
        let description = catalog.get(name);
        if let Some(description) = description {
            if let Some(projection) = description.default_projection {
                pending.push(projection);
            }
            let fields = match &description.shape {
                Shape::Fields(fields) => fields.iter().collect::<Vec<_>>(),
                Shape::Cases(cases) => cases.iter().flat_map(|case| &case.fields).collect(),
                Shape::Opaque => Vec::new(),
            };
            for field in fields {
                pending.push(field.type_name);
                pending.extend(field.related_types.iter().copied());
            }
        }
        result.insert(name, description);
    }
    result
}

#[cfg(ktest)]
mod tests {
    use super::*;
    use crate::prelude::*;

    /// An inner value documented for OQueue metadata.
    #[derive(crate::orpc::oqueue::Projectable)]
    struct Inner {
        /// The value carried by the inner type.
        #[expect(dead_code)]
        value: u8,
    }

    #[derive(crate::orpc::oqueue::Projectable)]
    struct Outer {
        #[expect(dead_code)]
        inner: Option<Inner>,
    }

    /// Another name for the inner type.
    #[crate::orpc::oqueue::projectable]
    type InnerAlias = Inner;

    /// Another name for a primitive with no runtime type registration.
    #[crate::orpc::oqueue::projectable]
    type Counter = u128;

    #[ktest]
    fn reachable_attaches_alias_to_an_opaque_target() {
        let name = core::any::type_name::<Counter>();
        let types = reachable(&[name]);
        let description = types[name].unwrap();
        assert!(matches!(description.shape, Shape::Opaque));
        assert!(description.aliases.iter().any(|alias| {
            alias.name == concat!(module_path!(), "::Counter") && alias.target == name
        }));
    }

    #[ktest]
    fn reachable_deduplicates_unknown_leaves() {
        let types = reachable(&["missing::Type", "missing::Type"]);
        assert_eq!(types.len(), 1);
        assert!(types["missing::Type"].is_none());
    }

    #[ktest]
    fn reachable_resolves_nested_field_names_and_aliases() {
        let types = reachable(&[core::any::type_name::<Outer>()]);
        let inner = types[core::any::type_name::<Inner>()].unwrap();
        let Shape::Fields(fields) = &inner.shape else {
            panic!("Inner should have fields");
        };
        assert_eq!(fields[0].name, "value");
        assert_eq!(fields[0].type_name, core::any::type_name::<u8>());
        assert_eq!(
            inner.aliases[0].name,
            concat!(module_path!(), "::InnerAlias")
        );
        assert!(types.contains_key(core::any::type_name::<Option<Inner>>()));
    }
}
