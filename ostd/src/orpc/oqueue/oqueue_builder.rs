// SPDX-License-Identifier: MPL-2.0

use alloc::sync::Arc;
use core::marker::PhantomData;

use self::path_state::{HasPath, PathState};
use crate::orpc::{
    oqueue::{
        ConsumableOQueueRef, DefaultProjection, ElementDescriptor, GenericOQueueRef,
        OQueueBase as _, registry,
    },
    path::Path,
};

/// Where a named OQueue is registered.
pub struct Visibility;

/// Registers in the kernel and exports through `/oqueues`.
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
/// * [`path`][Self::path]: Sets the OQueue's path, which is its identity in the registry and in
///   `/oqueues`. Public (the default) and kernel visibility require a path before building.
/// * [`visibility`][Self::visibility]: Sets where a named OQueue is registered:
///   [`Visibility::Public`] registers it in the kernel and exports it through `/oqueues`,
///   [`Visibility::Kernel`] registers it for kernel lookup only, and [`Visibility::None`] registers
///   it nowhere (so it cannot be looked up).
/// * [`default_buffer_length`][Self::default_buffer_length]: Sets the default ring buffer length
///   for consumers and strong observers.
/// * [`non_blocking_produce`][Self::non_blocking_produce]: Disallows strong observers that can
///   block producers.
/// * [`allow_consumers`][Self::allow_consumers]: Allows consumers and requires produce by value.
/// * [`userspace_producible`][Self::userspace_producible]: Enables userspace production and
///   consumption. It requires public visibility.
///
/// You can then build the OQueue with `build()`. `build_unprojectable()` enables building an OQueue
/// without requiring `DefaultProjection`. Avoid it unless you actually cannot implement
/// `DefaultProjection` for your type. Try to derive `DefaultProjection` for your type instead.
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
    const HAS_PATH: bool = false,
> {
    len: usize,
    path: Option<Path>,
    supports_observer_blocking_produce: bool,
    visibility: PhantomData<V>,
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
            path: None,
            supports_observer_blocking_produce: true,
            visibility: PhantomData,
        }
    }
}

impl<const ALLOW_CONSUMERS: bool, V, const USERSPACE_PRODUCIBLE: bool, const HAS_PATH: bool>
    OQueueBuilder<ALLOW_CONSUMERS, V, USERSPACE_PRODUCIBLE, HAS_PATH>
{
    /// Sets the path of the OQueue. This is required for public and kernel visibility OQueues.
    pub fn path(self, path: Path) -> OQueueBuilder<ALLOW_CONSUMERS, V, USERSPACE_PRODUCIBLE, true> {
        OQueueBuilder {
            len: self.len,
            path: Some(path),
            supports_observer_blocking_produce: self.supports_observer_blocking_produce,
            visibility: PhantomData,
        }
    }

    /// Sets the visibility of the OQueue in user and kernel space. The default is public
    /// visibility.
    ///
    /// * [`Visibility::Public`] makes it visible in kernel-space and user-space (through `/oqueues`),
    /// * [`Visibility::Kernel`] makes it visible only in kernel-space, and
    /// * [`Visibility::None`] hides it from both kernel-space and user-space.
    pub fn visibility<W>(
        self,
        _visibility: W,
    ) -> OQueueBuilder<ALLOW_CONSUMERS, W, USERSPACE_PRODUCIBLE, HAS_PATH> {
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

    /// Disallows observers that can block producers. If consumers are allowed, they may still block
    /// producers, so you should generally avoid using this along with [`Self::allow_consumers()`].
    pub fn non_blocking_produce(mut self) -> Self {
        self.supports_observer_blocking_produce = false;
        self
    }

    /// Allows consumers and production by value. Do not use this unless you actually expect
    /// consumers.
    pub fn allow_consumers(self) -> OQueueBuilder<true, V, USERSPACE_PRODUCIBLE, HAS_PATH> {
        OQueueBuilder {
            len: self.len,
            path: self.path,
            supports_observer_blocking_produce: self.supports_observer_blocking_produce,
            visibility: PhantomData,
        }
    }
}

impl<const ALLOW_CONSUMERS: bool, const HAS_PATH: bool>
    OQueueBuilder<ALLOW_CONSUMERS, PublicVisibility, false, HAS_PATH>
{
    /// Enables userspace production and consumption.
    pub fn userspace_producible(self) -> OQueueBuilder<true, PublicVisibility, true, HAS_PATH> {
        OQueueBuilder {
            len: self.len,
            path: self.path,
            supports_observer_blocking_produce: self.supports_observer_blocking_produce,
            visibility: PhantomData,
        }
    }
}

impl<V, const USERSPACE_PRODUCIBLE: bool, const HAS_PATH: bool>
    OQueueBuilder<false, V, USERSPACE_PRODUCIBLE, HAS_PATH>
{
    fn build_raw<D: ElementDescriptor + 'static>(self) -> GenericOQueueRef<D> {
        let path = self.path;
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

impl<V, const USERSPACE_PRODUCIBLE: bool, const HAS_PATH: bool>
    OQueueBuilder<true, V, USERSPACE_PRODUCIBLE, HAS_PATH>
{
    fn build_raw<T: Send + 'static>(self) -> ConsumableOQueueRef<T> {
        let path = self.path;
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

impl<const ALLOW_CONSUMERS: bool, V, const USERSPACE_PRODUCIBLE: bool, const HAS_PATH: bool>
    OQueueBuilder<ALLOW_CONSUMERS, V, USERSPACE_PRODUCIBLE, HAS_PATH>
where
    PathState<HAS_PATH>: HasPath,
{
    fn required_path(&self) -> &Path {
        self.path.as_ref().expect("the builder has a path")
    }
}

impl<const HAS_PATH: bool> OQueueBuilder<false, PublicVisibility, false, HAS_PATH> {
    /// Builds an OQueue and exports its default projection to userspace.
    pub fn build<D, U>(self) -> GenericOQueueRef<D>
    where
        D: ElementDescriptor + 'static,
        for<'a> D::Element<'a>: DefaultProjection<Projection = U>,
        U: Copy + Send + serde::Serialize + 'static,
        PathState<HAS_PATH>: HasPath,
    {
        let path = self.required_path().clone();
        let queue = self.build_raw();
        registry::register_with::<D, U>(&path, &queue.as_any_oqueue());
        queue
    }
}

impl<const HAS_PATH: bool> OQueueBuilder<true, PublicVisibility, false, HAS_PATH> {
    /// Builds a consumable OQueue and exports its default projection to userspace.
    pub fn build<T>(self) -> ConsumableOQueueRef<T>
    where
        T: Send + DefaultProjection + 'static,
        PathState<HAS_PATH>: HasPath,
    {
        let path = self.required_path().clone();
        let queue = self.build_raw();
        registry::register_with(&path, &queue.as_any_oqueue());
        queue
    }
}

impl<const HAS_PATH: bool> OQueueBuilder<true, PublicVisibility, true, HAS_PATH> {
    /// Builds an OQueue with userspace observation, production, and consumption.
    pub fn build<T>(self) -> ConsumableOQueueRef<T>
    where
        T: Send + serde::Serialize + serde::de::DeserializeOwned + DefaultProjection + 'static,
        PathState<HAS_PATH>: HasPath,
    {
        let path = self.required_path().clone();
        let queue = self.build_raw();
        registry::register_public_producible(&path, &queue);
        queue
    }
}

impl<const HAS_PATH: bool> OQueueBuilder<false, KernelVisibility, false, HAS_PATH> {
    /// Builds an OQueue which is accessible only from kernel space.
    pub fn build<D, U>(self) -> GenericOQueueRef<D>
    where
        D: ElementDescriptor + 'static,
        for<'a> D::Element<'a>: DefaultProjection<Projection = U>,
        U: Copy + Send + serde::Serialize + 'static,
        PathState<HAS_PATH>: HasPath,
    {
        self.build_unprojectable()
    }

    /// Builds an OQueue which is accessible only from kernel space without requiring
    /// `DefaultProjection`.
    ///
    /// Do not use this unless the type cannot have a reasonable default projection. Try to derive
    /// `DefaultProjection` for your type instead.
    pub fn build_unprojectable<D: ElementDescriptor + 'static>(self) -> GenericOQueueRef<D>
    where
        PathState<HAS_PATH>: HasPath,
    {
        let path = self.required_path().clone();
        let queue = self.build_raw();
        registry::register_no_export(&path, &queue.as_any_oqueue());
        queue
    }
}

impl<const HAS_PATH: bool> OQueueBuilder<true, KernelVisibility, false, HAS_PATH> {
    /// Builds an OQueue which is accessible only from kernel space.
    pub fn build<T: Send + DefaultProjection + 'static>(self) -> ConsumableOQueueRef<T>
    where
        PathState<HAS_PATH>: HasPath,
    {
        self.build_unprojectable()
    }

    /// Builds a consumable OQueue which is accessible only from kernel space without requiring
    /// `DefaultProjection`.
    ///
    /// Do not use this unless the type cannot have a reasonable default projection. Try to derive
    /// `DefaultProjection` for your type instead.
    pub fn build_unprojectable<T: Send + 'static>(self) -> ConsumableOQueueRef<T>
    where
        PathState<HAS_PATH>: HasPath,
    {
        let path = self.required_path().clone();
        let queue = self.build_raw();
        registry::register_no_export(&path, &queue.as_any_oqueue());
        queue
    }
}

impl<const HAS_PATH: bool> OQueueBuilder<false, NoVisibility, false, HAS_PATH> {
    /// Builds an OQueue which is not available for observation.
    pub fn build<D, U>(self) -> GenericOQueueRef<D>
    where
        D: ElementDescriptor + 'static,
        for<'a> D::Element<'a>: DefaultProjection<Projection = U>,
        U: Copy + Send + serde::Serialize + 'static,
    {
        self.build_unprojectable()
    }

    /// Builds an OQueue which is not available for observation without requiring `DefaultProjection`.
    ///
    /// Do not use this unless the type cannot have a reasonable default projection. Try to derive
    /// `DefaultProjection` for your type instead.
    pub fn build_unprojectable<D: ElementDescriptor + 'static>(self) -> GenericOQueueRef<D> {
        self.build_raw()
    }
}

impl<const HAS_PATH: bool> OQueueBuilder<true, NoVisibility, false, HAS_PATH> {
    /// Builds a consumable OQueue which is not available for observation.
    pub fn build<T: Send + DefaultProjection + 'static>(self) -> ConsumableOQueueRef<T> {
        self.build_unprojectable()
    }

    /// Builds a consumable OQueue which is not available for observation, without requiring
    /// `DefaultProjection`.
    ///
    /// Do not use this unless the type cannot have a reasonable default projection. Try to derive
    /// `DefaultProjection` for your type instead.
    pub fn build_unprojectable<T: Send + 'static>(self) -> ConsumableOQueueRef<T> {
        self.build_raw()
    }
}

mod path_state {
    pub struct PathState<const HAS_PATH: bool>;

    #[diagnostic::on_unimplemented(
        message = "a visible OQueue requires a path",
        label = "this builder has no path",
        note = "call `.path(...)` before building"
    )]
    pub trait HasPath {}

    impl HasPath for PathState<true> {}
}

#[cfg(doctest)]
mod compile_fail {
    //! ```compile_fail,E0277
    //! use ostd::orpc::oqueue::OQueueBuilder;
    //!
    //! OQueueBuilder::new().allow_consumers().build::<usize>();
    //! ```
    //!
    //! ```compile_fail,E0277
    //! use ostd::orpc::oqueue::{OQueueBuilder, Visibility};
    //!
    //! OQueueBuilder::new()
    //!     .visibility(Visibility::Kernel)
    //!     .allow_consumers()
    //!     .build_unprojectable::<usize>();
    //! ```
    //!
    //! ```compile_fail,E0277
    //! use ostd::orpc::oqueue::OQueueBuilder;
    //!
    //! OQueueBuilder::new().userspace_producible().build::<usize>();
    //! ```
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
            .visibility(Visibility::None)
            .allow_consumers()
            .build_unprojectable::<u32>();
        assert_eq!(anon.path(), None);
    }
}
