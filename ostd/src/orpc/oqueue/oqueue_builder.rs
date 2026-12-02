// SPDX-License-Identifier: MPL-2.0

use alloc::sync::Arc;
use core::marker::PhantomData;

use crate::orpc::{
    oqueue::{
        ConsumableOQueueRef, DefaultProjection, ElementDescriptor, GenericOQueueRef,
        OQueueBase as _, registry,
    },
    path::Path,
};

/// Where a named OQueue is registered.
pub struct Visibility;

/// Registers in the kernel and exports through `/oqfs`.
pub struct PublicVisibility;
/// Registers for kernel lookup only.
pub struct KernelVisibility;
/// Does not register the OQueue.
pub struct NoVisibility;

impl Visibility {
    /// Kernel lookup and userspace export.
    #[expect(non_upper_case_globals)]
    pub const Public: PublicVisibility = PublicVisibility;
    /// Kernel lookup only.
    #[expect(non_upper_case_globals)]
    pub const Kernel: KernelVisibility = KernelVisibility;
    /// No registration.
    #[expect(non_upper_case_globals)]
    pub const None: NoVisibility = NoVisibility;
}

/// A builder for [OQueues][super].
///
/// Create a builder with [`new`][Self::new] and finish it with a `build` method.
/// The type parameters are set by the builder's methods, not by the caller.
/// The configuration methods set the following:
///
/// * [`path`][Self::path] or [`anonymous`][Self::anonymous]: Sets the OQueue's path, which is its
///   identity in the registry and in `/oqfs`; or makes the OQueue anonymous (it has no path and is
///   not registered).
/// * [`visibility`][Self::visibility]: Sets where a named OQueue is registered:
///   [`Visibility::Public`] registers it in the kernel and exports it through `/oqfs`,
///   [`Visibility::Kernel`] registers it for kernel lookup only, and
///   [`Visibility::None`] registers it nowhere (so it cannot be looked up).
/// * [`default_buffer_length`][Self::default_buffer_length]: Sets the default ring buffer length
///   for consumers and strong observers.
/// * [`non_blocking_produce`][Self::non_blocking_produce]: Disallows strong observers that can
///   block producers.
/// * [`allow_consumers`][Self::allow_consumers]: Allows consumers and requires produce by value.
/// * [`userspace_producible`][Self::userspace_producible]: Enables userspace production and
///   consumption. It requires public visibility.
///
/// `build_unprojectable` enables building an OQueue without requiring `DefaultProjection`. Avoid it
/// unless you actually cannot implement `DefaultProjection` for your type. Try to derive
/// `DefaultProjection` for your type instead.
///
/// # Example
///
/// Constructing a named, consumable OQueue with element type `usize` and default buffer length 16:
///
/// ```rust,ignore
/// let queue = OQueueBuilder::new()
///     .path(path!(component.events))
///     .default_buffer_length(16)
///     .allow_consumers()
///     .build::<usize>();
/// ```
pub struct OQueueBuilder<
    const ALLOW_CONSUMERS: bool = false,
    V = PublicVisibility,
    const USERSPACE_PRODUCIBLE: bool = false,
> {
    len: usize,
    path: BuilderPath,
    supports_observer_blocking_produce: bool,
    visibility: PhantomData<V>,
}

enum BuilderPath {
    Unset,
    Named(Path),
    Anonymous,
}

impl BuilderPath {
    fn path(&self) -> Option<Path> {
        match self {
            Self::Named(path) => Some(path.clone()),
            Self::Anonymous => None,
            Self::Unset => panic!(
                "an OQueue needs a path or must be explicitly anonymous. Call one of builder.path(path) or builder.anonymous()."
            ),
        }
    }
}

impl Default for OQueueBuilder<false> {
    fn default() -> Self {
        Self::new()
    }
}

impl OQueueBuilder<false> {
    /// Creates a builder for an observation OQueue.
    pub fn new() -> Self {
        Self {
            len: 1024,
            path: BuilderPath::Unset,
            supports_observer_blocking_produce: true,
            visibility: PhantomData,
        }
    }
}

impl<const ALLOW_CONSUMERS: bool, V, const USERSPACE_PRODUCIBLE: bool>
    OQueueBuilder<ALLOW_CONSUMERS, V, USERSPACE_PRODUCIBLE>
{
    /// Sets the path of the OQueue.
    pub fn path(mut self, path: Path) -> Self {
        self.path = BuilderPath::Named(path);
        self
    }

    /// Makes the OQueue anonymous and unregistered.
    pub fn anonymous(self) -> OQueueBuilder<ALLOW_CONSUMERS, NoVisibility, USERSPACE_PRODUCIBLE> {
        let mut builder = self.visibility(Visibility::None);
        builder.path = BuilderPath::Anonymous;
        builder
    }

    /// Sets where the named OQueue is registered.
    pub fn visibility<W>(
        self,
        _visibility: W,
    ) -> OQueueBuilder<ALLOW_CONSUMERS, W, USERSPACE_PRODUCIBLE> {
        OQueueBuilder {
            len: self.len,
            path: self.path,
            supports_observer_blocking_produce: self.supports_observer_blocking_produce,
            visibility: PhantomData,
        }
    }

    /// Sets the default ring buffer length for consumers and strong observers.
    pub fn default_buffer_length(mut self, len: usize) -> Self {
        self.len = len;
        self
    }

    /// Disallows observers that can block producers.
    pub fn non_blocking_produce(mut self) -> Self {
        self.supports_observer_blocking_produce = false;
        self
    }

    /// Allows consumers and production by value. Do not use this unless you actually expect
    /// consumers.
    pub fn allow_consumers(self) -> OQueueBuilder<true, V, USERSPACE_PRODUCIBLE> {
        OQueueBuilder {
            len: self.len,
            path: self.path,
            supports_observer_blocking_produce: self.supports_observer_blocking_produce,
            visibility: PhantomData,
        }
    }
}

impl<const ALLOW_CONSUMERS: bool> OQueueBuilder<ALLOW_CONSUMERS, PublicVisibility> {
    /// Enables userspace production and consumption.
    pub fn userspace_producible(self) -> OQueueBuilder<true, PublicVisibility, true> {
        OQueueBuilder {
            len: self.len,
            path: self.path,
            supports_observer_blocking_produce: self.supports_observer_blocking_produce,
            visibility: PhantomData,
        }
    }
}

impl<V, const USERSPACE_PRODUCIBLE: bool> OQueueBuilder<false, V, USERSPACE_PRODUCIBLE> {
    fn build_raw<D: ElementDescriptor + 'static>(self) -> GenericOQueueRef<D> {
        let path = self.path.path();
        GenericOQueueRef {
            inner: Arc::new(super::implementation::OQueueImplementation::new(
                self.len,
                false,
                self.supports_observer_blocking_produce,
                path,
            )),
        }
    }
}

impl<V, const USERSPACE_PRODUCIBLE: bool> OQueueBuilder<true, V, USERSPACE_PRODUCIBLE> {
    fn build_raw<T: Send + 'static>(self) -> ConsumableOQueueRef<T> {
        let path = self.path.path();
        ConsumableOQueueRef {
            inner: Arc::new(super::implementation::OQueueImplementation::new(
                self.len,
                true,
                self.supports_observer_blocking_produce,
                path,
            )),
        }
    }
}

impl OQueueBuilder<false> {
    /// Builds an OQueue and exports its default projection when named.
    pub fn build<D, U>(self) -> GenericOQueueRef<D>
    where
        D: ElementDescriptor + 'static,
        for<'a> D::Element<'a>: DefaultProjection<Projection = U>,
        U: Copy + Send + serde::Serialize + 'static,
    {
        let path = self.path.path();
        let queue = self.build_raw();
        if let Some(path) = path {
            registry::register_with::<D, U>(&path, &queue.as_any_oqueue());
        }
        queue
    }
}

impl OQueueBuilder<true> {
    /// Builds a consumable OQueue and exports its default projection when named.
    pub fn build<T>(self) -> ConsumableOQueueRef<T>
    where
        T: Send + DefaultProjection + 'static,
    {
        let path = self.path.path();
        let queue = self.build_raw();
        if let Some(path) = path {
            registry::register_with(&path, &queue.as_any_oqueue());
        }
        queue
    }
}

impl OQueueBuilder<true, PublicVisibility, true> {
    /// Builds an OQueue with userspace observation, production, and consumption.
    pub fn build<T>(self) -> ConsumableOQueueRef<T>
    where
        T: Send + serde::Serialize + serde::de::DeserializeOwned + DefaultProjection + 'static,
    {
        let path = self.path.path();
        let queue = self.build_raw();
        if let Some(path) = path {
            registry::register_public_producible(&path, &queue);
        }
        queue
    }
}

impl OQueueBuilder<false, KernelVisibility> {
    /// Builds an OQueue whose elements implement `DefaultProjection`.
    pub fn build<D, U>(self) -> GenericOQueueRef<D>
    where
        D: ElementDescriptor + 'static,
        for<'a> D::Element<'a>: DefaultProjection<Projection = U>,
        U: Copy + Send + serde::Serialize + 'static,
    {
        self.build_unprojectable()
    }

    /// Builds an OQueue without requiring `DefaultProjection`. Do not use this unless the type
    /// cannot have a reasonable default projection. Try to derive `DefaultProjection` for your
    /// type instead.
    pub fn build_unprojectable<D: ElementDescriptor + 'static>(self) -> GenericOQueueRef<D> {
        let path = self.path.path();
        let queue = self.build_raw();
        if let Some(path) = path {
            registry::register_no_export(&path, &queue.as_any_oqueue());
        }
        queue
    }
}

impl OQueueBuilder<true, KernelVisibility> {
    /// Builds a consumable OQueue whose elements implement `DefaultProjection`.
    pub fn build<T: Send + DefaultProjection + 'static>(self) -> ConsumableOQueueRef<T> {
        self.build_unprojectable()
    }

    /// Builds a consumable OQueue without requiring `DefaultProjection`. Do not use this unless the
    /// type cannot have a reasonable default projection. Try to derive `DefaultProjection` for your
    /// type instead.
    pub fn build_unprojectable<T: Send + 'static>(self) -> ConsumableOQueueRef<T> {
        let path = self.path.path();
        let queue = self.build_raw();
        if let Some(path) = path {
            registry::register_no_export(&path, &queue.as_any_oqueue());
        }
        queue
    }
}

impl OQueueBuilder<false, NoVisibility> {
    /// Builds an OQueue whose elements implement `DefaultProjection`.
    pub fn build<D, U>(self) -> GenericOQueueRef<D>
    where
        D: ElementDescriptor + 'static,
        for<'a> D::Element<'a>: DefaultProjection<Projection = U>,
        U: Copy + Send + serde::Serialize + 'static,
    {
        self.build_unprojectable()
    }

    /// Builds an OQueue without requiring `DefaultProjection`. Do not use this unless the type
    /// cannot have a reasonable default projection. Try to derive `DefaultProjection` for your
    /// type instead.
    pub fn build_unprojectable<D: ElementDescriptor + 'static>(self) -> GenericOQueueRef<D> {
        self.build_raw()
    }
}

impl OQueueBuilder<true, NoVisibility> {
    /// Builds a consumable OQueue whose elements implement `DefaultProjection`.
    pub fn build<T: Send + DefaultProjection + 'static>(self) -> ConsumableOQueueRef<T> {
        self.build_unprojectable()
    }

    /// Builds a consumable OQueue without requiring `DefaultProjection`. Do not use this unless the
    /// type cannot have a reasonable default projection. Try to derive `DefaultProjection` for your
    /// type instead.
    pub fn build_unprojectable<T: Send + 'static>(self) -> ConsumableOQueueRef<T> {
        self.build_raw()
    }
}

#[cfg(ktest)]
mod test {
    use ostd::prelude::*;

    use super::*;

    #[ktest]
    fn oqueue_path() {
        let named = OQueueBuilder::new()
            .visibility(Visibility::Kernel)
            .default_buffer_length(4)
            .path(Path::test())
            .allow_consumers()
            .build_unprojectable::<u32>();
        assert_eq!(named.path(), Some(&Path::test()));

        let anon = OQueueBuilder::new()
            .default_buffer_length(4)
            .anonymous()
            .allow_consumers()
            .build_unprojectable::<u32>();
        assert_eq!(anon.path(), None);
    }
}
