// SPDX-License-Identifier: MPL-2.0

//! Runtime type descriptions used by the OQueue filesystem.

pub use alloc::vec;
use alloc::{collections::BTreeMap, vec::Vec};

pub use inventory;

/// A field in an OQueue type or enum case.
pub struct Field {
    pub name: &'static str,
    pub type_name: &'static str,
    pub docs: &'static str,
    /// Resolved types nested inside references, arrays, and generic arguments.
    pub related_types: Vec<&'static str>,
}

/// A case in an OQueue enum.
pub struct Case {
    pub name: &'static str,
    pub docs: &'static str,
    pub fields: Vec<Field>,
}

/// The structure of a type whose OQueue metadata was emitted by a proc macro.
pub enum Shape {
    Fields(Vec<Field>),
    Cases(Vec<Case>),
    Opaque,
}

/// An alias whose resolved type name is the enclosing metadata entry's name.
pub struct Alias {
    pub name: &'static str,
    pub docs: &'static str,
    pub target: &'static str,
}

/// One runtime description of a Rust type.
pub struct TypeMetadata {
    pub name: &'static str,
    pub docs: &'static str,
    pub visibility: &'static str,
    pub shape: Shape,
    pub default_projection: Option<&'static str>,
    pub aliases: Vec<Alias>,
}

/// A proc-macro-generated description provider.
pub struct Registration {
    pub describe: fn() -> TypeMetadata,
}

/// A proc-macro-generated alias and its compiler-resolved target.
pub struct AliasRegistration {
    pub name: &'static str,
    pub docs: &'static str,
    pub target: fn() -> &'static str,
}

inventory::collect!(Registration);
inventory::collect!(AliasRegistration);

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
pub fn reachable(roots: &[&'static str]) -> BTreeMap<&'static str, TypeMetadata> {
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

    let mut result = BTreeMap::new();
    let mut pending = roots.to_vec();
    while let Some(name) = pending.pop() {
        if result.contains_key(name) {
            continue;
        }
        let description = catalog.remove(name).unwrap_or(TypeMetadata {
            name,
            docs: "",
            visibility: "",
            shape: Shape::Opaque,
            default_projection: None,
            aliases: Vec::new(),
        });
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
        value: u8,
    }

    #[derive(crate::orpc::oqueue::Projectable)]
    struct Outer {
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
        assert!(matches!(types["missing::Type"].shape, Shape::Opaque));
    }

    #[ktest]
    fn reachable_resolves_nested_field_names_and_aliases() {
        let types = reachable(&[core::any::type_name::<Outer>()]);
        let inner = &types[core::any::type_name::<Inner>()];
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
