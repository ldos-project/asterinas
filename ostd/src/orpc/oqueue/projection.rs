// SPDX-License-Identifier: MPL-2.0

//! Queries for extracting information from an OQueue in the form needed by observers.

use alloc::sync::Arc;

use crate::orpc::oqueue::{ElementDescriptor, LifetimelessElementDescriptor};

/// A function to extract an observable value from a message. This function must be callable from
/// anywhere.
#[expect(type_alias_bounds)]
type ExtractionFunction<D: ElementDescriptor, U> =
    dyn for<'a> Fn(&D::Element<'a>) -> Option<U> + Sync + Send + 'static;

/// A projection to run on a message of type `T`, returning a value of type `U` (or `None`). This is used
/// for observers to extract the values they need from messages in an OQueue.
pub struct Projection<D: ElementDescriptor, U> {
    /// The extractor function to call to extract the observed value from the message.
    extractor: Arc<ExtractionFunction<D, U>>,
    // TODO(arthurp): This could be optimized for non-capturing cases by storing `fn(&T) ->
    // Option<U>` instead of `dyn Fn(&T) -> Option<U>`. This would avoid a dereference and an
    // allocation.

    // TODO(arthurp): This could carry an ID based on the code provided (for a macro) or the
    // `fn`-pointer. That ID could be used to avoid constructing a new ring buffer if the same projection
    // is already present in an OQueue.
}

impl<D: ElementDescriptor, U> Clone for Projection<D, U> {
    fn clone(&self) -> Self {
        Self {
            extractor: self.extractor.clone(),
        }
    }
}

impl<D: ElementDescriptor, U> Projection<D, U> {
    /// Create a projection which extracts a value from the message.
    ///
    /// This function **must** be fast and side-effect free. It is called on the publication path
    /// for any OQueue it is used to observer. It may not contain references to OQueues or handles.
    pub fn new(extractor: impl for<'a> Fn(&D::Element<'a>) -> U + Sync + Send + 'static) -> Self {
        Self {
            extractor: Arc::new(move |v| Some(extractor(v))),
        }
    }

    /// Create a projection which extracts a value from the message or discards it.
    ///
    /// This function **must** be fast and side-effect free. It is called on the publication path
    /// for any OQueue it is used to observer. It may not contain references to OQueues or handles.
    pub fn new_filter(
        extractor: impl for<'a> Fn(&D::Element<'a>) -> Option<U> + Sync + Send + 'static,
    ) -> Self {
        Self {
            extractor: Arc::new(extractor),
        }
    }

    /// Execute the projection on a given value.
    pub(super) fn call<'a, 'b>(&'a self, msg: &'a D::Element<'b>) -> Option<U> {
        (self.extractor)(msg)
    }
}

impl<T: Copy + 'static> Projection<LifetimelessElementDescriptor<T>, T> {
    /// A projection which observes the entire message.
    ///
    /// This is equivalent to `Projection::new(|x| *x)`, but may be optimized.
    pub fn identity() -> Self {
        Self {
            extractor: Arc::new(|x: &T| -> Option<T> { Some(*x) }),
        }
    }
}

#[cfg(ktest)]
mod test {
    use super::*;
    use crate::prelude::*;

    #[ktest]
    fn new_extractor() {
        let projection = Projection::<LifetimelessElementDescriptor<usize>, usize>::new(|v| *v + 1);
        assert_eq!(projection.call(&41), Some(42));
    }

    #[ktest]
    fn new_filter() {
        let projection =
            Projection::<LifetimelessElementDescriptor<isize>, isize>::new_filter(|v| {
                if *v > 0 { Some(*v + 1) } else { None }
            });
        assert_eq!(projection.call(&5), Some(6));
        assert_eq!(projection.call(&-1), None);
    }
}
