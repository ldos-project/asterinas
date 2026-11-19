// SPDX-License-Identifier: MPL-2.0

//! Observable Queues (OQueues)
//!
//! TODO: Copy docs from papers and presentation materials.
//!
//! ## Traits and types
//!
//! The OQueue interface is 3 traits:
//!
//! * [`OQueueBase<D>`] provides observation. This is the base trait provided by all OQueues.
//! * [`ConsumableOQueue<T: Send>`] provides produce by value and consume. Element ownership is
//!   passed from the producer to the consumer. This is used for OQueues which are communication
//!   channels between servers. The transfer of ownership allows the message to contain values that
//!   should not or can not be cloned.
//! * [`OQueue<D>`] provides produce by reference, but not consume. Element ownership is kept by the
//!   producer, so consumers cannot exist. This is used for OQueues which expose internal component
//!   state since it does not require copying the message before producing it. Only the observed
//!   parts of the message need to be copied.
//!
//! There are 4 reference types for OQueues. 3 concrete structs (or aliases there of) implement the
//! traits above: [`OQueueBaseRef<T>`], [`ConsumableOQueueRef<T: Send>`],
//! [`OQueueRef<T>`]. A 4th [`AnyOQueueRef<T>`] implements both `ConsumableOQueue<T>`
//! and `OQueue<T>`. It represents an OQueue of unknown type.
//!
//! This mix of aliases and structs is admittedly confusing (see the Element Descriptors section,
//! for details), but is required to support producing values with with lifetime parameters. What
//! you should actually write is fairly straight-forward:
//!
//! * If you are specifying the type of an OQueue or `GenericRefProducer` with a specific element type `T`,
//!   use [`OQueueBaseRef<T>`],  [`OQueueRef<T>`], [`AnyOQueueRef<T>`],
//!   [`RefProducer<T>`]. Do not use any of the `Element` aliases with an inferred type
//!   parameter.
//! * If you constructing an OQueue or using an inferred element type, use [`GenericOQueueBaseRef`],
//!   [`GenericOQueueRef`], [`GenericAnyOQueueRef`], [`GenericRefProducer`].
//! * If you are writing code that is generic over the element type of an OQueue, use a type
//!   parameter `D: ElementDescriptor` and [`GenericOQueueRef<D>`], etc.
//!
//! `ConsumableOQueueRef`, `ValueProducer`, observers, and consumers, are unaffected by this because
//! they never have arguments with lifetime parameters.
//!
//! Lifetime parameters are requires to allow making OQueue elements from the arguments to a
//! function, which is critical automatic OQueues on functions. Imagine a method:
//! ```ignore
//! fn f(&self, buf: &[u8], n: usize) { ... }
//! ```
//! This actually has the lifetimes `fn f<'a>(&'a self, buf: &'a [u8], n: usize)`. To capture these
//! arguments into a struct you need:
//! ```ignore
//! struct Args<'a> {
//!     self_: &'a Self,
//!     buf: &'a [u8],
//!     n: usize
//! }
//! ```
//! This kind of case creates the need for the complexity above.
//!
//! Attachment operations on OQueues can fail at call time if they are not supported or are not
//! allowed. This can occur because the OQueue is of the wrong kind (e.g., a `AnyOQueueRef`
//! referencing an observation queue cannot provide a consume handle), or if a specific kind of
//! attachment is banned for safety (e.g., an OQueue filled by the scheduler does not allow strong
//! observers to eliminate the risk of produce blocking).
//!
//! ## Elements in OQueues
//!
//! Anything placed in a OQueue must implement [`Element`]. This means it has an
//! [`ElementDescriptor`] which captures any lifetime parameter information in the type. This is
//! trivial for most types because they don't have lifetime parameters. All [`Copy`] types are
//! automatically `Element`, and other types, even those with lifetime parameters, can `derive` it.
//!
//! In many cases the descriptor can be inferred, so this will be an implementation detail. However,
//! trait bound errors may reference these traits and the user may need to specify them
//! occasionally.
//!
//! ## Observation
//!
//! Observation occurs via [`StrongObserver<U>`] and [`WeakObserver<U>`]. These are created on a
//! specific OQueue and include a projection. A projection extracts an observable value of type `U`
//! from a message in the OQueue of type `T`. Projections run in the producing context. The
//! observable value must be `Copy + Send` regardless of the message type. This allows the
//! observable value to be efficiently observed by multiple strong and weak observers.
//!
//! ## Implementation
//!
//! The types in this module are mostly wrappers around a single underlying implementation type (see
//! [`GenericOQueueRef`], for example). The wrappers carry additional information required to
//! correctly and safely use the underlying implementation. They also provide abstractions which
//! match the conceptual model of OQueues. Having this layer of wrappers will also simplify any
//! future changes to the implementation.
//!
//! ## Element Descriptors
//!
//! The concrete OQueue traits and types take an element descriptor type instead of the type
//! directly. This descriptor is a type implementing [`ElementDescriptor`]. It has a member
//! `Element<'a>` which represents the actual element type for any lifetime (`for<'a> Element<'a>`
//! in Rust terms). This is used in when producing values to accept values with any lifetime and
//! attaching observers to pass a value with any lifetime to the projection.
//!

// TODO: Do we need a 5th struct `UntypedOQueueRef` has no message type parameter and represents an
// unknown OQueue. It only supports casting dynamically to an `AnyOQueueRef<T>`.
use alloc::{
    boxed::Box,
    sync::{Arc, Weak},
    vec,
    vec::Vec,
};
use core::{
    any::TypeId,
    cell::Cell,
    marker::PhantomData,
    mem::MaybeUninit,
    ops::{Add, Sub},
};

pub mod default_projection;
mod element;
pub mod export;
mod implementation;
pub mod projection;
pub mod registry;
pub mod reply;
mod single_thread_ring_buffer;

pub use default_projection::{DefaultProjection, OID, OpaqueId, Projectable, projectable};
pub use element::{Element, ElementDescriptor, LifetimelessElementDescriptor};
pub use export::{CborProducer, CborReader, OQueueExport, ProduceCborError};
pub use implementation::WakeHook;
use ostd_macros::ostd_error;
pub use projection::Projection;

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

/// Configures an OQueue before it is created.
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
    fn named(&self) -> Option<Path> {
        match self {
            Self::Named(path) => Some(path.clone()),
            Self::Unset | Self::Anonymous => None,
        }
    }

    fn into_option(self) -> Option<Path> {
        match self {
            Self::Named(path) => Some(path),
            Self::Anonymous => None,
            Self::Unset => panic!("an OQueue needs a path or must be anonymous"),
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

    /// Allows consumers and production by value.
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
        let path = self.path.into_option();
        GenericOQueueRef {
            inner: Arc::new(implementation::OQueueImplementation::new(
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
        let path = self.path.into_option();
        ConsumableOQueueRef {
            inner: Arc::new(implementation::OQueueImplementation::new(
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
        let path = self.path.named();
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
        let path = self.path.named();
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
        let path = self.path.named();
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

    /// Builds an OQueue without requiring `DefaultProjection`.
    pub fn build_unprojectable<D: ElementDescriptor + 'static>(self) -> GenericOQueueRef<D> {
        let path = self.path.named();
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

    /// Builds a consumable OQueue without requiring `DefaultProjection`.
    pub fn build_unprojectable<T: Send + 'static>(self) -> ConsumableOQueueRef<T> {
        let path = self.path.named();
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

    /// Builds an OQueue without requiring `DefaultProjection`.
    pub fn build_unprojectable<D: ElementDescriptor + 'static>(self) -> GenericOQueueRef<D> {
        self.build_raw()
    }
}

impl OQueueBuilder<true, NoVisibility> {
    /// Builds a consumable OQueue whose elements implement `DefaultProjection`.
    pub fn build<T: Send + DefaultProjection + 'static>(self) -> ConsumableOQueueRef<T> {
        self.build_unprojectable()
    }

    /// Builds a consumable OQueue without requiring `DefaultProjection`.
    pub fn build_unprojectable<T: Send + 'static>(self) -> ConsumableOQueueRef<T> {
        self.build_raw()
    }
}

use snafu::Snafu;

use self::implementation::{InlineObserverKey, ObserverKey, WakeEvent};
use crate::{
    orpc::{
        path::{Path, StaticPath},
        sync::Blocker,
    },
    sync::WakerKey,
};

#[cfg(ktest)]
pub(crate) mod generic_test;

/// Errors for OQueue operations.
#[non_exhaustive]
#[ostd_error]
#[derive(Debug, Snafu)]
#[snafu(visibility(pub(super)))]
pub enum OQueueError {
    /// The handle has been revoked. Once this is returned, all future operations will return
    /// it. This can happen because access has been revoked (for instance, due to the observer
    /// being too slow), or the OQueue has been deleted.
    #[snafu(display("Handle revoked ({context})"))]
    Revoked,
    /// The operation is supported by this OQueue but the required resources are missing (e.g.,
    /// observer slots or memory).
    #[snafu(display("Resource unavailable ({context})"))]
    ResourceUnavailable,
    /// The operation is not supported or not allowed by this OQueue. An operation may not be
    /// supported if, for example, the OQueue does not support consumers and a client tries to
    /// attach one. An operation may also be disallowed to prevent problems such as potential hangs
    /// or crashes. For example, strong observers may not be allowed on an OQueue to prevent
    /// `produce` from blocking.
    #[snafu(display("Operation unsupported or disallowed ({context})"))]
    Unsupported,
}

/// An error returned during non-blocking value produce. It is needed to return the owned value to
/// the caller when produce fails.
#[derive(Debug, Snafu)]
pub enum TryProduceError<T> {
    /// There is no space available to produce. This returns the value that would have been produced
    /// to the caller.
    #[snafu(display("No space in OQueue"))]
    NoSpace {
        /// The value which would have been produced into the OQueue.
        v: T,
    },
    /// There was an error during production. This returns the value that would have been produced
    /// to the caller.
    #[snafu(display("OQueue error occurred"))]
    #[snafu(context(name(TryProduceSnafu)))]
    Error {
        /// The OQueue error which occurred.
        source: OQueueError,
        /// The value which would have been produced into the OQueue.
        v: T,
    },
}

/// The interface provided by all OQueues.
pub trait OQueueBase<D: ElementDescriptor + 'static> {
    /// Attach a strong observer which will observe values of type `U` which are extracted from
    /// the messages using the projection.
    fn attach_strong_observer<U>(
        &self,
        projection: Projection<D, U>,
    ) -> Result<StrongObserver<U>, OQueueError>
    where
        U: Copy + Send + 'static;

    /// Attach a *revocable* strong observer which extracts values of type `U` using the projection.
    ///
    /// Unlike [`Self::attach_strong_observer`], which applies backpressure to producers when its
    /// ring fills, a revocable observer is silently dropped in that situation: the producer keeps
    /// running and the observer sees [`OQueueError::Revoked`] on its next observe. Use this for
    /// untrusted or userspace-facing observers that must never be able to stall kernel execution.
    fn attach_revocable_strong_observer<U>(
        &self,
        projection: Projection<D, U>,
    ) -> Result<StrongObserver<U>, OQueueError>
    where
        U: Copy + Send + 'static;

    /// Attach a strong observer to the OQueue by calling a strong observer function with each
    /// value.
    ///
    /// Note: This is different from [`StrongObserver::strong_observe_inline`] because this
    /// observes the entire message without requiring a filter.
    ///
    ///  ## WARNING
    ///
    /// `f` **must** be fast and non-blocking. It will be run on the producers thread. It may not
    /// contain references to OQueues or handles related to the OQueue it is used to project (doing
    /// so will cause deadlocks during some detach operations).
    fn attach_inline_strong_observer(
        &self,
        f: impl for<'a> Fn(&'a D::Element<'a>) + Send + 'static,
    ) -> Result<InlineStrongObserver, OQueueError>;

    /// Attach a weak observer which will observer values of type `U` which are extracted from
    /// the messages using the projection. The history length specifies how many previous values the
    /// observer wishes to see.
    fn attach_weak_observer<U>(
        &self,
        history_len: usize,
        projection: Projection<D, U>,
    ) -> Result<WeakObserver<U>, OQueueError>
    where
        U: Copy + Send + 'static;

    /// Return the path of this OQueue, or `None` if it is anonymous.
    fn path(&self) -> Option<&Path>;

    /// Erase the kind of OQueue. This will not allow additional operations to succeed. It
    /// simply makes the checks dynamic.
    fn as_any_oqueue(&self) -> GenericAnyOQueueRef<D>;
}

#[cfg(not(baseline_asterinas))]
#[doc(hidden)]
pub fn trace_structured_data_with_len<'a, D: ElementDescriptor, U>(
    path: StaticPath,
    value: &'a D::Element<'a>,
    length: usize,
    producer: &'static spin::Once<GenericRefProducer<D>>,
) where
    for<'b> D::Element<'b>: DefaultProjection<Projection = U>,
    U: Copy + Send + serde::Serialize + 'static,
{
    trace_structured_data_at_path(|| Path::Static(path), value, length, producer);
}

#[cfg(not(baseline_asterinas))]
#[doc(hidden)]
pub fn trace_structured_data_at_path<'a, D, U, F>(
    path_fn: F,
    value: &'a D::Element<'a>,
    length: usize,
    producer: &'static spin::Once<GenericRefProducer<D>>,
) where
    D: ElementDescriptor,
    for<'b> D::Element<'b>: DefaultProjection<Projection = U>,
    U: Copy + Send + serde::Serialize + 'static,
    F: FnOnce() -> Path,
{
    let producer = producer.call_once(|| {
        let path = path_fn();
        let oqueue = registry::lookup_by_path::<D>(&path).unwrap_or_else(|| {
            OQueueBuilder::new()
                .default_buffer_length(length)
                .path(path.clone())
                .build::<D, U>()
                .as_any_oqueue()
        });
        oqueue.attach_ref_producer().unwrap()
    });

    producer.produce_ref(value);
}

/// An OQueue for communication which support producing by value and consumers.
pub trait ConsumableOQueue<T>: OQueueBase<LifetimelessElementDescriptor<T>>
where
    T: Send + 'static,
{
    /// Attach a producer to the queue which will use it for communication by moving messaged
    /// into the OQueue.
    fn attach_value_producer(&self) -> Result<ValueProducer<T>, OQueueError>;

    /// Attach a consumer to the queue which will receive ownership of each message that is
    /// produced.
    fn attach_consumer(&self) -> Result<Consumer<T>, OQueueError>;

    /// Produce a value, giving up ownership. This is used to pass an object to the consumer.
    fn produce(&self, v: T) -> Result<(), OQueueError>;

    /// Try to produce a value without blocking. Returns `Err(NoSpace(v))` if the operation would
    /// block or `Err(Error(e, v))` if there was an error.
    fn try_produce(&self, v: T) -> Result<(), TryProduceError<T>>;
}

/// An OQueue for observation which support producing by reference and does not allow consumers.
pub trait OQueue<D: ElementDescriptor + 'static>: OQueueBase<D> {
    /// Attach a producer to the queue which will be used to observe state, instead of communicate.
    /// OQueues used this way cannot have consumers.
    fn attach_ref_producer(&self) -> Result<GenericRefProducer<D>, OQueueError>;

    /// Produce a value for observation. The value can be taken by reference, since only observers
    /// are allowed, meaning that only values extracted from the the value need to be stored.
    fn produce_ref<'a>(&self, v: &'a D::Element<'a>) -> Result<(), OQueueError>;

    /// Try to produce a value for observation without blocking. Returns `Ok(false)` if the
    /// operation would block and was not produced, `Ok(true)` if the value was successfully
    /// produced.
    fn try_produce_ref<'a>(&self, v: &'a D::Element<'a>) -> Result<bool, OQueueError>;
}

/// Generate an impl which forwards the OQueueBase trait to a member.
///
/// `$generic` is the impl's own generic parameter (bounded by `$generic_bound`), and `$md` is the
/// [`ElementDescriptor`] type to implement `OQueueBase` for (usually `$generic` itself, except for
/// wrappers like `ConsumableOQueueRef<T>` whose own parameter `T` is not a `ElementDescriptor`, but
/// which implement `OQueueBase<LifetimelessElementDescriptor<T>>`).
macro_rules! impl_oqueue_base_forward {
    ($type_name:ident, $generic:ident : $generic_bound:path, $md:ty, $member:ident) => {
        impl<$generic: $generic_bound + 'static> OQueueBase<$md> for $type_name<$generic> {
            fn attach_strong_observer<U>(
                &self,
                projection: Projection<$md, U>,
            ) -> Result<StrongObserver<U>, OQueueError>
            where
                U: Copy + Send + 'static,
            {
                self.$member.attach_strong_observer(projection)
            }

            fn attach_revocable_strong_observer<U>(
                &self,
                projection: Projection<$md, U>,
            ) -> Result<StrongObserver<U>, OQueueError>
            where
                U: Copy + Send + 'static,
            {
                self.$member.attach_revocable_strong_observer(projection)
            }

            fn attach_weak_observer<U>(
                &self,
                history_len: usize,
                projection: Projection<$md, U>,
            ) -> Result<WeakObserver<U>, OQueueError>
            where
                U: Copy + Send + 'static,
            {
                self.$member.attach_weak_observer(history_len, projection)
            }

            fn attach_inline_strong_observer(
                &self,
                f: impl for<'a> Fn(&'a <$md as ElementDescriptor>::Element<'a>) + Send + 'static,
            ) -> Result<InlineStrongObserver, OQueueError> {
                self.$member.attach_inline_strong_observer(f)
            }

            fn path(&self) -> Option<&Path> {
                self.$member.path()
            }

            fn as_any_oqueue(&self) -> GenericAnyOQueueRef<$md> {
                self.$member.as_any_oqueue()
            }
        }
    };
}

/// Generate an impl which forwards the ConsumableOQueue trait to a member.
///
/// `$self_ty` is the full `Self` type of the impl (usually `$type_name<T>`, except for
/// `AnyOQueueRef`, whose own parameter is a [`ElementDescriptor`], so it implements
/// `ConsumableOQueue<T>` only for `AnyOQueueRef<LifetimelessElementDescriptor<T>>`).
macro_rules! impl_consumable_oqueue_forward {
    ($self_ty:ty, $member:ident) => {
        impl<T: Send + 'static> ConsumableOQueue<T> for $self_ty {
            fn attach_value_producer(&self) -> Result<ValueProducer<T>, OQueueError> {
                self.$member.attach_value_producer()
            }

            fn attach_consumer(&self) -> Result<Consumer<T>, OQueueError> {
                self.$member.attach_consumer()
            }

            fn produce(&self, v: T) -> Result<(), OQueueError> {
                Ok(self.$member.produce(v))
            }

            fn try_produce(&self, v: T) -> Result<(), TryProduceError<T>> {
                self.$member
                    .try_produce(v)
                    .map_err(|v| NoSpaceSnafu { v }.build())
            }
        }
    };
}

/// Generate an impl which forwards the OQueue trait to a member.
macro_rules! impl_oqueue_forward {
    ($type_name:ident, $member:ident) => {
        impl<D: ElementDescriptor + 'static> OQueue<D> for $type_name<D> {
            fn attach_ref_producer(&self) -> Result<GenericRefProducer<D>, OQueueError> {
                self.$member.attach_ref_producer()
            }

            fn produce_ref<'a>(&self, v: &'a D::Element<'a>) -> Result<(), OQueueError> {
                Ok(self.$member.produce_ref(v))
            }

            fn try_produce_ref<'a>(&self, v: &'a D::Element<'a>) -> Result<bool, OQueueError> {
                Ok(self.$member.try_produce_ref(v))
            }
        }
    };
}

/// Derive `Clone` without requiring `T: Clone`. The body simply clones `inner`.
macro_rules! clone_without_t {
    ($t:ident, $($bounds:tt)*) => {
        impl<T $($bounds)*> Clone for $t<T> {
            fn clone(&self) -> Self {
                Self { inner: self.inner.clone() }
            }
        }

        impl<T $($bounds)*> $t<T> {
            #[doc = "Convert a strong OQueue reference (as in [`alloc::sync::Arc`]) to a weak OQueue reference (as in [`alloc::sync::Weak`])."]
            pub fn downgrade(&self) -> WeakAnyOQueueRef<T> {
                WeakAnyOQueueRef { inner: Arc::downgrade(&self.inner) }
            }
        }
    };
}

/// A dynamically typed OQueue that allows attempting any kind of attachment, but dynamically
/// returns errors for unsupported ones.
///
/// Use [`AnyOQueueRef`] any time you would need to explicitly specify the type parameter.
pub struct GenericAnyOQueueRef<D: ElementDescriptor> {
    inner: Arc<implementation::OQueueImplementation<D>>,
}

/// A short-hand for [`GenericAnyOQueueRef`] using the [`Element::Descriptor`]. Use the underlying type
/// directly if you are not explicitly specifying the type parameter.
pub type AnyOQueueRef<T> = GenericAnyOQueueRef<<T as Element>::Descriptor>;

clone_without_t!(GenericAnyOQueueRef, : ElementDescriptor + 'static);

// Manually forward do that we control the the exposed methods from OQueueImplementation
impl_oqueue_base_forward!(GenericAnyOQueueRef, D: ElementDescriptor, D, inner);
impl_consumable_oqueue_forward!(GenericAnyOQueueRef<LifetimelessElementDescriptor<T>>, inner);
impl_oqueue_forward!(GenericAnyOQueueRef, inner);

/// A reference to an OQueue of an unknown kind, meaning only observation is allowed.
///
/// Use [`OQueueBaseRef`] any time you would need to explicitly specify the type parameter.
pub struct GenericOQueueBaseRef<D: ElementDescriptor> {
    inner: Arc<implementation::OQueueImplementation<D>>,
}

/// A short-hand for [`GenericOQueueBaseRef`] using the [`Element::Descriptor`]. Use the underlying type
/// directly if you are not explicitly specifying the type parameter.
pub type OQueueBaseRef<T> = GenericOQueueBaseRef<<T as Element>::Descriptor>;

clone_without_t!(GenericOQueueBaseRef, : ElementDescriptor + 'static);

// Manually forward do that we control the the exposed methods from OQueueImplementation
impl_oqueue_base_forward!(GenericOQueueBaseRef, D: ElementDescriptor, D, inner);

/// A reference to an OQueue which supports consumers. These OQueues support publication is by value
/// so that ownership of the message can be transferred to the consumer. Because of this, only
/// `'static` types are supported.
///
/// (The [`ElementDescriptor`] will always be [`LifetimelessElementDescriptor<T>`], so this does not
/// need to take a descriptor.)
pub struct ConsumableOQueueRef<T: 'static> {
    inner: Arc<implementation::OQueueImplementation<LifetimelessElementDescriptor<T>>>,
}

// Not using `clone_without_t!` because, unlike the other `*Ref` wrappers, `inner`'s type parameter
// (`LifetimelessElementDescriptor<T>`) is not the same as this type's own parameter (`T`).
impl<T: 'static> Clone for ConsumableOQueueRef<T> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

impl<T: 'static> ConsumableOQueueRef<T> {
    /// Convert a strong OQueue reference (as in [`alloc::sync::Arc`]) to a weak OQueue reference
    /// (as in [`alloc::sync::Weak`]).
    pub fn downgrade(&self) -> WeakAnyOQueueRef<LifetimelessElementDescriptor<T>> {
        WeakAnyOQueueRef {
            inner: Arc::downgrade(&self.inner),
        }
    }
}

impl<T: Send + 'static> ConsumableOQueueRef<T> {
    /// Create a new OQueue with the specified buffer length and support for produce by value and
    /// consumers.
    pub fn new(len: usize, path: Path) -> Self {
        let inner = Arc::new(implementation::OQueueImplementation::new(
            len,
            true,
            true,
            Some(path.clone()),
        ));
        let ret = Self { inner };
        registry::register_no_export(&path, &ret.as_any_oqueue());
        ret
    }

    /// Create a new anonymous OQueue with the specified buffer length and support for produce by
    /// value and consumers. This should only be used when the OQueue should never be discovered for
    /// observation such as for ephemeral queues.
    pub fn new_anonymous(len: usize) -> Self {
        Self {
            inner: Arc::new(implementation::OQueueImplementation::new(
                len, true, true, None,
            )),
        }
    }
}

// Manually forward do that we control the the exposed methods from OQueueImplementation
impl_oqueue_base_forward!(ConsumableOQueueRef, T: Send, LifetimelessElementDescriptor<T>, inner);
impl_consumable_oqueue_forward!(ConsumableOQueueRef<T>, inner);

/// A reference to an observation OQueue. Observation OQueues do not have consumers and can publish
/// values by reference.
pub struct GenericOQueueRef<D: ElementDescriptor + 'static> {
    inner: Arc<implementation::OQueueImplementation<D>>,
}

/// A short-hand for [`GenericOQueueRef`] using the [`Element::Descriptor`]. Use the underlying type
/// directly if you are not explicitly specifying the type parameter.
pub type OQueueRef<T> = GenericOQueueRef<<T as Element>::Descriptor>;

clone_without_t!(GenericOQueueRef, : ElementDescriptor + 'static);

impl<D: ElementDescriptor + 'static> GenericOQueueRef<D> {
    /// Create a new observation OQueue with the specified buffer length.
    pub fn new(len: usize, path: Path) -> Self {
        let ret = Self {
            inner: Arc::new(implementation::OQueueImplementation::new(
                len,
                false,
                true,
                Some(path.clone()),
            )),
        };
        registry::register_no_export(&path, &ret.as_any_oqueue());
        ret
    }

    /// Create a new observation OQueue with the specified buffer length. This should only be used
    /// when the OQueue should never be discovered for observation such as for ephemeral queues.
    pub fn new_anonymous(len: usize) -> Self {
        Self {
            inner: Arc::new(implementation::OQueueImplementation::new(
                len, false, true, None,
            )),
        }
    }
}

// Manually forward do that we control the the exposed methods from OQueueImplementation
impl_oqueue_base_forward!(GenericOQueueRef, D: ElementDescriptor, D, inner);
impl_oqueue_forward!(GenericOQueueRef, inner);

/// A weak reference to an OQueue. This has the same semantics as [`alloc::sync::Weak`].
pub struct WeakAnyOQueueRef<D: ElementDescriptor + 'static> {
    inner: Weak<implementation::OQueueImplementation<D>>,
}

/// A short-hand for [`WeakAnyOQueueRef`] using the [`Element::Descriptor`]. Use the underlying type
/// directly if you are not explicitly specifying the type parameter.
pub type ElementWeakAnyOQueueRef<T> = WeakAnyOQueueRef<<T as Element>::Descriptor>;

impl<D: ElementDescriptor + 'static> Clone for WeakAnyOQueueRef<D> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

impl<D: ElementDescriptor + 'static> WeakAnyOQueueRef<D> {
    /// Get a strong reference to the OQueue if it still exists.
    pub fn upgrade(&self) -> Option<GenericAnyOQueueRef<D>> {
        self.inner
            .upgrade()
            .map(|inner| GenericAnyOQueueRef { inner })
    }
}

/// An attachment to an OQueue which allows transferring ownership of messages from the producer to
/// the consumer without copying or cloning.
pub struct ValueProducer<T: 'static> {
    oqueue: Arc<implementation::OQueueImplementation<LifetimelessElementDescriptor<T>>>,
}

impl<T: Send + 'static> ValueProducer<T> {
    /// Produce a value, giving up ownership. This is used to pass an object to the consumer.
    pub fn produce(&self, v: T) {
        self.oqueue.produce(v)
    }

    /// Try to produce a value without blocking. Returns `Err(v)` if the operation would block,
    /// `None` if the value was successfully produced.
    pub fn try_produce(&self, v: T) -> Result<(), T> {
        self.oqueue.try_produce(v)
    }

    /// True if at least one consumer is currently attached to this OQueue.
    pub fn has_consumers(&self) -> bool {
        self.oqueue.has_consumers()
    }

    /// True if at least one observer is currently attached to this OQueue.
    pub fn has_observers(&self) -> bool {
        self.oqueue.has_observers()
    }

    /// True if [`Self::produce`] would currently not block. This is a hint: other attachments may
    /// change the OQueue immediately afterwards.
    fn can_produce(&self) -> bool {
        self.oqueue.can_produce()
    }

    /// Registers `hook` to be called when [`Self::produce`] may stop blocking, i.e. when
    /// [`Self::try_produce`] may succeed again, until the returned [`WakeHook`] is dropped. The
    /// hook may be called even though the operation would still fail, so treat it as a prompt to
    /// retry.
    ///
    /// ## WARNING
    ///
    /// `hook` **must** be fast and non-blocking. It is called with a lock held and interrupts
    /// disabled, on the thread whose consume, observe, or detach made room, so a slow hook delays every other user of this OQueue. It must not
    /// create or drop a [`WakeHook`] for this OQueue.
    pub fn on_ready(&self, hook: Box<dyn Fn() + Send>) -> WakeHook {
        WakeHook::register(self.oqueue.clone(), WakeEvent::SpaceFreed, hook)
    }
}

/// An attachment to an OQueue which allows producing values values by reference for observation.
/// There can be no consumers since the message is not moved into the OQueue.
///
/// Use [`RefProducer`] any time you would need to explicitly specify the type parameter.
pub struct GenericRefProducer<D: ElementDescriptor> {
    oqueue: Arc<implementation::OQueueImplementation<D>>,
}

impl<D: ElementDescriptor + 'static> GenericRefProducer<D> {
    /// Produce a value for observation. The value can be taken by reference, since only observers
    /// are allowed, meaning that only values extracted from the the value need to be stored.
    pub fn produce_ref<'a>(&self, v: &'a D::Element<'a>) {
        self.oqueue.produce_ref(v)
    }

    /// Try to produce a value for observation without blocking. Returns `false` if the operation
    /// would block, `true` if the value was successfully produced.
    pub fn try_produce_ref<'a>(&self, v: &'a D::Element<'a>) -> bool {
        self.oqueue.try_produce_ref(v)
    }

    /// True if at least one observer is currently attached to this OQueue.
    pub fn has_observers(&self) -> bool {
        self.oqueue.has_observers()
    }
}

/// A short-hand for [`GenericRefProducer`] using the [`Element::Descriptor`]. Use the underlying type
/// directly if you are not explicitly specifying the type parameter.
pub type RefProducer<T> = GenericRefProducer<<T as Element>::Descriptor>;

/// An attachment to an OQueue which allows consuming values from the OQueue. Consuming the value
/// takes ownership.
pub struct Consumer<T: 'static> {
    oqueue: Arc<implementation::OQueueImplementation<LifetimelessElementDescriptor<T>>>,
    _phantom: PhantomData<Cell<()>>,
}

impl<T> Drop for Consumer<T> {
    fn drop(&mut self) {
        self.oqueue.detach_consumer();
    }
}

impl<T: Send + 'static> Blocker for Consumer<T> {
    fn should_try(&self) -> bool {
        self.oqueue.can_consume()
    }

    fn enqueue(&self, waker: &Arc<crate::sync::Waker>) -> WakerKey {
        self.oqueue.consume_wait_queue.enqueue(waker.clone())
    }

    fn remove(&self, key: WakerKey) {
        self.oqueue.consume_wait_queue.remove(key);
    }
}

impl<T: Send + 'static> Consumer<T> {
    /// Consume a value from the queue, taking ownership of that value.
    pub fn consume(&self) -> T {
        self.oqueue.consume()
    }

    /// Try to consume a value without blocking. Returns `None` if no value is available.
    pub fn try_consume(&self) -> Option<T> {
        self.oqueue.try_consume()
    }

    /// Registers `hook` to be called when [`Self::consume`] may stop blocking, i.e. when
    /// [`Self::try_consume`] may return a value, until the returned [`WakeHook`] is dropped. The
    /// hook may be called even though the operation would still fail, so treat it as a prompt to
    /// retry.
    ///
    /// ## WARNING
    ///
    /// `hook` **must** be fast and non-blocking. It is called with a lock held and interrupts
    /// disabled, on the producer's thread, so a slow hook delays every other user of this OQueue. It must not
    /// create or drop a [`WakeHook`] for this OQueue.
    pub fn on_ready(&self, hook: Box<dyn Fn() + Send>) -> WakeHook {
        WakeHook::register(self.oqueue.clone(), WakeEvent::Produced, hook)
    }

    /// Register a function to be called by the OQueue to observe each message. This function does
    /// run in the producer context.
    ///
    /// This consumes `self`, because the messages will now be consumed via a different mechanism.
    /// This will return an error if switching to inline is impossible or meaningless, for example
    /// if there are other consumers present.
    ///
    /// ## WARNING
    ///
    /// `f` **must** be fast and non-blocking. It will be run on the producers thread.
    pub fn consume_inline(
        self,
        f: impl Fn(T) + Send + 'static,
    ) -> Result<InlineConsumer<T>, OQueueError> {
        self.oqueue.attach_inline_consumer(f)?;
        Ok(InlineConsumer {
            oqueue: self.oqueue.clone(),
            _phantom: PhantomData,
        })
    }
}

/// A handle to an inline consumer. That consumer will be detached and no longer called when this is
/// dropped.
pub struct InlineConsumer<T: 'static> {
    oqueue: Arc<implementation::OQueueImplementation<LifetimelessElementDescriptor<T>>>,
    _phantom: PhantomData<Cell<()>>,
}

impl<T> Drop for InlineConsumer<T> {
    fn drop(&mut self) {
        self.oqueue.detach_inline_consumer();
    }
}

/// A function to convert a `StrongObserver` into an `InlineStrongObserver`. This erases the message
/// type `T` by having the function itself perform a downcast to the specific types. The function
/// will also use the observer key to get the projection function used by the existing non-inline strong
/// observer.
///
/// This is always an instance of
/// [`implementation::OQueueImplementation::convert_strong_observer_to_inline`].
type ConvertToInlineFn<U> = fn(
    &(dyn implementation::UntypedOQueueImplementation + 'static),
    ObserverKey,
    Box<dyn Fn(&U) + Send + 'static>,
) -> Result<InlineObserverKey, OQueueError>;

/// An attachment to an OQueue which allows observing events from the OQueue.
pub struct StrongObserver<U> {
    oqueue: Option<Arc<dyn implementation::UntypedOQueueImplementation>>,
    observer_id: ObserverKey,
    convert_to_inline: ConvertToInlineFn<U>,
    _phantom: PhantomData<Cell<U>>,
}

impl<U> StrongObserver<U> {
    fn oqueue(&self) -> &Arc<dyn implementation::UntypedOQueueImplementation> {
        self.oqueue.as_ref().expect("observer is attached")
    }
}

impl<U> Drop for StrongObserver<U> {
    fn drop(&mut self) {
        if let Some(oqueue) = &self.oqueue {
            oqueue.detach_observer(self.observer_id);
        }
    }
}

impl<U> Blocker for StrongObserver<U> {
    fn should_try(&self) -> bool {
        self.oqueue().can_strong_observe(self.observer_id)
    }

    fn enqueue(&self, waker: &Arc<crate::sync::Waker>) -> WakerKey {
        self.oqueue().enqueue_observe_waker(waker)
    }

    fn remove(&self, key: WakerKey) {
        self.oqueue().remove_observe_waker(key)
    }
}

impl<U: Copy + Send + 'static> StrongObserver<U> {
    /// Observe a value from the queue. This value will have been extracted from the message by the
    /// projection provided on attachment.
    pub fn strong_observe(&self) -> Result<U, OQueueError> {
        let mut ret = MaybeUninit::uninit();

        // SAFETY: U matches the call to `attach_strong_observer` which created self and
        // `observer_id`.
        unsafe {
            self.oqueue().strong_observe_into(
                self.observer_id,
                TypeId::of::<U>(),
                ret.as_mut_ptr() as *mut (),
            )
        }?;

        // SAFETY: `strong_observe_into` always fills `ret` if it returns Ok.
        unsafe { Ok(ret.assume_init()) }
    }

    /// Try to observe a value without blocking. Returns `None` if no value is available.
    pub fn try_strong_observe(&self) -> Result<Option<U>, OQueueError> {
        let mut ret = MaybeUninit::uninit();

        // SAFETY: U matches the call to `attach_strong_observer` which created self and
        // `observer_id`.
        let success = unsafe {
            self.oqueue().try_strong_observe_into(
                self.observer_id,
                TypeId::of::<U>(),
                ret.as_mut_ptr() as *mut (),
            )
        }?;
        if success {
            // SAFETY: try_strong_observe_into returned Ok(true).
            Ok(Some(unsafe { ret.assume_init() }))
        } else {
            Ok(None)
        }
    }

    /// Registers `hook` to be called when [`Self::strong_observe`] may stop blocking, i.e. when
    /// [`Self::try_strong_observe`] may return a value or report that this observer was revoked,
    /// until the returned [`WakeHook`] is dropped. The hook may be called even though the
    /// operation would still find nothing, so treat it as a prompt to retry.
    ///
    /// ## WARNING
    ///
    /// `hook` **must** be fast and non-blocking. It is called with a lock held and interrupts
    /// disabled, on the producer's thread, so a slow hook delays every other user of this OQueue. It must not
    /// create or drop a [`WakeHook`] for this OQueue.
    pub fn on_ready(&self, hook: Box<dyn Fn() + Send>) -> WakeHook {
        WakeHook::register(self.oqueue().clone(), WakeEvent::Produced, hook)
    }

    /// Register a function to be called by the OQueue to observe each message. This function does
    /// run in the producer context.
    ///
    /// This consumes `self`, because the messages will now be observed via a different mechanism.
    /// Returns [`OQueueError::Revoked`] if this observer has been revoked.
    ///
    ///  ## WARNING
    ///
    /// `f` **must** be fast and non-blocking. It will be run on the producers thread. It may not
    /// contain references to OQueues or handles related to the OQueue it is used to project (doing
    /// so will cause deadlocks during some detach operations).
    pub fn strong_observe_inline(
        mut self,
        f: impl Fn(&U) + Send + 'static,
    ) -> Result<InlineStrongObserver, OQueueError> {
        let inline_observer_id =
            (self.convert_to_inline)(self.oqueue().as_ref(), self.observer_id, Box::new(f))?;
        Ok(InlineStrongObserver {
            oqueue: self.oqueue.take().unwrap(),
            inline_observer_id,
            _phantom: PhantomData,
        })
    }
}

/// A handle for an inline strong observer. The strong observer function will no longer be called
/// when this value is dropped.
pub struct InlineStrongObserver {
    oqueue: Arc<dyn implementation::UntypedOQueueImplementation>,
    inline_observer_id: InlineObserverKey,
    _phantom: PhantomData<Cell<()>>,
}

impl Drop for InlineStrongObserver {
    fn drop(&mut self) {
        self.oqueue
            .detach_inline_strong_observer(self.inline_observer_id);
    }
}

/// A cursor into an OQueue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Cursor(usize);

impl Add<usize> for Cursor {
    type Output = Cursor;

    fn add(self, rhs: usize) -> Self::Output {
        Cursor(self.0 + rhs)
    }
}

impl Sub<usize> for Cursor {
    type Output = Cursor;

    /// Subtracts `rhs` from this cursor using wrapping arithmetic.
    ///
    /// This intentionally uses `wrapping_sub` so that cursor underflow wraps
    /// instead of panicking or saturating. This is safe under the assumption that
    /// `Cursor` values never reach the larger end of `usize`, which takes impractically
    /// amount of time.
    ///
    /// See PR #228 for the design rationale:
    /// <https://github.com/ldos-project/asterinas/pull/228>
    fn sub(self, rhs: usize) -> Self::Output {
        Cursor(self.0.wrapping_sub(rhs))
    }
}

/// An attachment to an OQueue which allows reading values from the history of the OQueue.
pub struct WeakObserver<U: Copy + Send> {
    oqueue: Arc<dyn implementation::UntypedOQueueImplementation>,
    observer_id: ObserverKey,
    last_observed: Cell<Cursor>,
    _phantom: PhantomData<Cell<U>>,
}

impl<U: Copy + Send + 'static> WeakObserver<U> {
    /// Wait until new values are available (that is values that have not yet been observed by some
    /// method on `self`). This does not guarantee that the caller will be able to observe those
    /// specific values. Only, that the caller will run eventually when new values are produced.
    pub fn wait(&self) {
        self.oqueue.wait(self.observer_id, self.last_observed.get());
    }

    /// Get the cursor for most recent value in the OQueue. This is concurrent and the returned
    /// value is immediately stale.
    pub fn newest_cursor(&self) -> Cursor {
        self.oqueue.newest_cursor(self.observer_id)
    }

    /// Get the cursor for oldest value still in the OQueue when this is called. This is concurrent
    /// and the returned value is immediately stale.
    pub fn oldest_cursor(&self) -> Cursor {
        self.oqueue.oldest_cursor(self.observer_id)
    }

    /// Get the value at a specific cursor if it is still available. It will always return the value
    /// requested or `None`.
    pub fn weak_observe(&self, i: Cursor) -> Result<Option<U>, OQueueError> {
        self.last_observed.set(self.last_observed.get().max(i));
        let mut ret = MaybeUninit::uninit();

        // SAFETY: U matches the call to `attach_weak_observer` which created self and
        // `observer_id`.
        let success = unsafe {
            self.oqueue.weak_observe_into(
                self.observer_id,
                TypeId::of::<U>(),
                i,
                ret.as_mut_ptr() as *mut (),
            )
        }?;
        if success {
            // SAFETY: weak_observe_into returned Ok(true).
            Ok(Some(unsafe { ret.assume_init() }))
        } else {
            Ok(None)
        }
    }

    /// Observe the most recent `n` values. Any values that cannot be accessed (due to the history
    /// being too short or them being concurrently overwritten) will be replaced by `None`. The
    /// returned `Vec` always has length `n`.
    pub fn weak_observe_recent(&self, n: usize) -> Result<Vec<Option<U>>, OQueueError> {
        let mut ret: Vec<_> = vec![None; n];
        self.weak_observe_recent_into(&mut ret)?;
        Ok(ret)
    }

    /// Observe the most recent `buf.len()` values. Any values that cannot be accessed (due to the
    /// history being too short or them being concurrently overwritten) will be replaced by `None`.
    pub fn weak_observe_recent_into(&self, buf: &mut [Option<U>]) -> Result<(), OQueueError> {
        let recent = self.newest_cursor();
        for i in 0..buf.len() {
            buf[i] = self.weak_observe(recent - (buf.len() - i - 1))?;
        }
        Ok(())
    }
}

impl<U: Copy + Send> Drop for WeakObserver<U> {
    fn drop(&mut self) {
        self.oqueue.detach_observer(self.observer_id);
    }
}

#[cfg(ktest)]
mod test {
    use alloc::string::String;
    use core::{
        assert_matches,
        sync::atomic::{AtomicBool, AtomicUsize, Ordering},
        time::Duration,
    };

    use super::*;
    use crate::{
        prelude::*,
        static_path,
        sync::SpinLock,
        task::{TaskOptions, disable_preempt},
        trace_structured_data,
    };

    #[derive(Debug, Clone, PartialEq, Eq, Element)]
    struct Message {
        id: u32,
        payload: String,
    }

    fn new_message(id: u32, payload: &str) -> Message {
        Message {
            id,
            payload: String::from(payload),
        }
    }

    #[ktest]
    fn consumable_oqueue_consume() {
        let queue = OQueueBuilder::new()
            .visibility(Visibility::Kernel)
            .default_buffer_length(4)
            .path(Path::test())
            .allow_consumers()
            .build_unprojectable();
        let producer = queue.attach_value_producer().unwrap();
        let consumer = queue.attach_consumer().unwrap();

        producer.produce(new_message(7, "hello"));
        let consumed = consumer.consume();

        assert_eq!(consumed, new_message(7, "hello"));
    }

    #[ktest]
    fn slow_strong_observer_is_revoked_not_blocking() {
        // A tiny observation queue with a strong observer that never observes.
        let queue = OQueueBuilder::new()
            .default_buffer_length(4)
            .anonymous()
            .build_unprojectable::<<u32 as Element>::Descriptor>();
        let producer = queue.attach_ref_producer().unwrap();
        let observer = queue
            .attach_revocable_strong_observer(Projection::identity())
            .unwrap();

        // Publish far more than the ring can hold. If a full strong observer blocked the producer,
        // `produce_ref` would hang here and this test would time out. Kernel liveness comes first,
        // so instead the slow observer is revoked and production keeps going.
        for value in 0..100u32 {
            producer.produce_ref(&value);
        }

        // The revoked observer now reports the stream as revoked.
        assert!(matches!(
            observer.try_strong_observe(),
            Err(OQueueError::Revoked { .. })
        ));
    }

    #[ktest]
    fn space_freed_tracks_full_buffers() {
        // A length of 2 holds a single value, so one produce fills each ring.
        let queue = OQueueBuilder::new()
            .visibility(Visibility::Kernel)
            .default_buffer_length(2)
            .path(Path::test())
            .allow_consumers()
            .build_unprojectable::<u32>();
        let producer = queue.attach_value_producer().unwrap();
        let consumer = queue.attach_consumer().unwrap();
        let observer = queue
            .attach_strong_observer(Projection::identity())
            .unwrap();
        let freed = Arc::new(AtomicUsize::new(0));
        let _hook = producer.on_ready({
            let freed = freed.clone();
            Box::new(move || {
                freed.fetch_add(1, Ordering::Relaxed);
            })
        });

        // One produce fills both the consumer ring and the observer ring.
        producer.try_produce(1).unwrap();
        assert!(!producer.can_produce());

        // Draining one full buffer is not enough; draining the last one frees space.
        assert_eq!(consumer.try_consume(), Some(1));
        assert!(!producer.can_produce());
        assert_eq!(freed.load(Ordering::Relaxed), 0);
        assert_eq!(observer.try_strong_observe().unwrap(), Some(1));
        assert!(producer.can_produce());
        assert_eq!(freed.load(Ordering::Relaxed), 1);

        // Detaching full buffers frees space too: first the observer, then the last consumer.
        producer.try_produce(2).unwrap();
        drop(observer);
        assert!(!producer.can_produce());
        drop(consumer);
        assert!(producer.can_produce());
        assert_eq!(freed.load(Ordering::Relaxed), 2);

        // So does converting a full strong observer to an inline one.
        let observer = queue
            .attach_strong_observer(Projection::identity())
            .unwrap();
        producer.try_produce(3).unwrap();
        assert!(!producer.can_produce());
        let _inline = observer.strong_observe_inline(|_| {}).unwrap();
        assert!(producer.can_produce());
        assert_eq!(freed.load(Ordering::Relaxed), 3);
    }

    #[ktest]
    fn blocked_producer_is_not_held_back_by_full_revocable_observer() {
        // A length of 2 holds a single value, so one produce fills each ring.
        let queue = OQueueBuilder::new()
            .visibility(Visibility::Kernel)
            .default_buffer_length(2)
            .path(Path::test())
            .allow_consumers()
            .build_unprojectable::<u32>();
        let producer = queue.attach_value_producer().unwrap();
        let consumer = queue.attach_consumer().unwrap();

        // Fill the consumer ring and block a second producer on it.
        producer.produce(1);
        let produced = Arc::new(AtomicBool::new(false));
        TaskOptions::new({
            let blocked_producer = queue.attach_value_producer().unwrap();
            let produced = produced.clone();
            move || {
                blocked_producer.produce(2);
                produced.store(true, Ordering::Relaxed);
            }
        })
        .spawn()
        .unwrap();
        crate::assertion::sleep(Duration::from_millis(10));
        assert!(!produced.load(Ordering::Relaxed));

        // Swap the consumed value for one that also fills a newly attached revocable observer,
        // without letting the blocked producer run in between.
        let observer = queue
            .attach_revocable_strong_observer(Projection::identity())
            .unwrap();
        {
            let _guard = disable_preempt();
            assert_eq!(consumer.try_consume(), Some(1));
            producer.try_produce(3).unwrap();
        }

        // Once the consumer ring drains, only the full revocable observer is left, and a produce
        // revokes it instead of blocking, so the blocked producer must get through.
        assert_eq!(consumer.consume(), 3);
        assert_eventually!(produced.load(Ordering::Relaxed));
        assert_eq!(consumer.try_consume(), Some(2));
        assert!(matches!(
            observer.try_strong_observe(),
            Err(OQueueError::Revoked { .. })
        ));
    }

    #[ktest]
    fn consumable_oqueue_strong_observe() {
        let queue = OQueueBuilder::new()
            .visibility(Visibility::Kernel)
            .default_buffer_length(4)
            .path(Path::test())
            .allow_consumers()
            .build_unprojectable();
        let producer = queue.attach_value_producer().unwrap();
        let observer = queue
            .attach_strong_observer(Projection::new(|m: &Message| m.id))
            .unwrap();

        producer.produce(new_message(3, "world"));

        let observed_id = observer.strong_observe().unwrap();

        assert_eq!(observed_id, 3);
    }

    #[ktest]
    fn consumable_oqueue_weak_observe_recent() {
        let queue = OQueueBuilder::new()
            .visibility(Visibility::Kernel)
            .default_buffer_length(4)
            .path(Path::test())
            .allow_consumers()
            .build_unprojectable();
        let producer = queue.attach_value_producer().unwrap();
        let observer = queue
            .attach_weak_observer(1, Projection::new(|m: &Message| m.id))
            .unwrap();

        producer.produce(new_message(1, "abcde"));

        let observed = observer.weak_observe_recent(1).unwrap();

        assert_eq!(observed, vec![Some(1)]);
    }

    #[ktest]
    fn oqueue_strong_observe() {
        let queue = OQueueBuilder::new()
            .visibility(Visibility::Kernel)
            .default_buffer_length(4)
            .path(Path::test())
            .build_unprojectable::<<Message as Element>::Descriptor>();
        let producer = queue.attach_ref_producer().unwrap();
        let observer = queue
            .attach_strong_observer(Projection::new(|m: &Message| m.id))
            .unwrap();

        producer.produce_ref(&new_message(3, "world"));

        let observed_id = observer.strong_observe().unwrap();

        assert_eq!(observed_id, 3);
    }

    #[ktest]
    fn oqueue_strong_observe_unsized() {
        let msg = &[1, 2, 3];
        let queue = OQueueBuilder::new()
            .visibility(Visibility::Kernel)
            .default_buffer_length(4)
            .path(Path::test())
            .build_unprojectable::<<[u32] as Element>::Descriptor>();
        let producer = queue.attach_ref_producer().unwrap();
        let observer = queue
            .attach_strong_observer(Projection::new(|m: &[u32]| m.len()))
            .unwrap();

        producer.produce_ref(msg);

        let observed_id = observer.strong_observe().unwrap();

        assert_eq!(observed_id, 3);
    }

    fn setup_for_weak_observation(history: usize) -> (RefProducer<Message>, WeakObserver<u32>) {
        let queue = OQueueBuilder::new()
            .visibility(Visibility::Kernel)
            .default_buffer_length(4)
            .path(Path::test())
            .build_unprojectable::<<Message as Element>::Descriptor>();
        let producer = queue.attach_ref_producer().unwrap();
        let observer = queue
            .attach_weak_observer(history, Projection::new(|m: &Message| m.id))
            .unwrap();
        (producer, observer)
    }

    #[ktest]
    fn weak_observe_recent() {
        let (producer, observer) = setup_for_weak_observation(1);

        producer.produce_ref(&new_message(1, "abcde"));

        let observed = observer.weak_observe_recent(1).unwrap();

        assert_eq!(observed, vec![Some(1)]);
    }

    #[ktest]
    fn weak_observe_recent_into() {
        let (producer, observer) = setup_for_weak_observation(1);

        producer.produce_ref(&new_message(3, "len"));

        let mut buf = [None; 1];
        observer.weak_observe_recent_into(&mut buf).unwrap();

        assert_eq!(buf, [Some(3)]);
    }

    #[ktest]
    fn weak_observe_recent_multiple_values() {
        let (producer, observer) = setup_for_weak_observation(3);

        producer.produce_ref(&new_message(10, "a"));
        producer.produce_ref(&new_message(11, "bb"));
        producer.produce_ref(&new_message(12, "ccc"));

        let observed = observer.weak_observe_recent(3).unwrap();

        assert_eq!(observed, vec![Some(10), Some(11), Some(12)]);

        let observed = observer.weak_observe_recent(1).unwrap();

        assert_eq!(observed, vec![Some(12)]);
    }

    #[cfg(not(baseline_asterinas))]
    #[ktest]
    fn trace_structured_data_macro_default_length() {
        fn produce(value: u32) {
            trace_structured_data!({ ostd.oqueue.trace_structured_data.path }, value, u32);
        }

        let path: StaticPath = static_path!(ostd.oqueue.trace_structured_data.path);

        produce(10);

        let queue = registry::lookup_by_path::<<u32 as Element>::Descriptor>(&path.into())
            .expect("expected OQueue to exist");
        let observer = queue
            .attach_weak_observer(2, Projection::identity())
            .unwrap();

        produce(11);
        produce(12);

        let observed = observer.weak_observe_recent(2).unwrap();

        assert_eq!(observed, vec![Some(11u32), Some(12u32)]);
    }

    #[cfg(not(baseline_asterinas))]
    #[ktest]
    fn trace_structured_data_exports_borrowed_message() {
        #[derive(Element, DefaultProjection)]
        struct Borrowed<'a> {
            count: u32,
            #[projection(opaque)]
            pointer: &'a u32,
        }

        fn produce(count: u32) {
            trace_structured_data!(
                { ostd.oqueue.trace_borrowed.path },
                Borrowed {
                    count,
                    pointer: &count,
                },
                Borrowed,
                length = 4,
                docs = "Borrowed messages"
            );
        }

        produce(1);
        let path: StaticPath = static_path!(ostd.oqueue.trace_borrowed.path);
        let export = registry::lookup_export(&path.into()).unwrap();
        let observer = export.attach_strong_observer().unwrap();
        produce(2);

        let mut record = Vec::new();
        assert!(observer.try_read_into(&mut record).unwrap());
        let mut decoder = minicbor::Decoder::new(&record);
        assert_eq!(decoder.map().unwrap(), Some(2));
        assert_eq!(decoder.str().unwrap(), "count");
        assert_eq!(decoder.u32().unwrap(), 2);
        assert_eq!(decoder.str().unwrap(), "pointer");
        decoder.skip().unwrap();
        assert_eq!(decoder.position(), record.len());
    }

    #[cfg(not(baseline_asterinas))]
    #[ktest]
    fn trace_structured_data_macro_explicit_length() {
        fn produce(value: u32) {
            trace_structured_data!({ostd.oqueue.trace_structured_data_len.static}, value, u32, length = 1);
        }

        let path: StaticPath = static_path!(ostd.oqueue.trace_structured_data_len.static);

        produce(20);

        let queue = registry::lookup_by_path::<<u32 as Element>::Descriptor>(&path.into())
            .expect("expected OQueue to exist");
        let observer = queue
            .attach_weak_observer(2, Projection::identity())
            .unwrap();

        produce(21);
        produce(22);

        let observed = observer.weak_observe_recent(2).unwrap();

        assert_eq!(observed, vec![Some(21u32), Some(22u32)]);
    }

    #[cfg(not(baseline_asterinas))]
    #[ktest]
    fn trace_structured_data_macro_same_path_shares_oqueue() {
        // Two distinct callsites of `trace_structured_data!` that share the same path.
        fn produce_a(value: u32) {
            trace_structured_data!({ ostd.oqueue.same_path_shares_oqueue.path }, value, u32);
        }

        fn produce_b(value: u32) {
            trace_structured_data!({ ostd.oqueue.same_path_shares_oqueue.path }, value, u32);
        }

        let path: StaticPath = static_path!(ostd.oqueue.same_path_shares_oqueue.path);

        // Lazy initialize
        produce_a(10);
        produce_b(20);

        let queue = registry::lookup_by_path::<<u32 as Element>::Descriptor>(&path.into())
            .expect("expected a single OQueue at the shared path");
        let observer = queue
            .attach_weak_observer(4, Projection::identity())
            .unwrap();

        // Productions from both should appear in the same OQueue.
        produce_a(11);
        produce_b(21);

        let observed = observer.weak_observe_recent(2).unwrap();

        assert_eq!(observed, vec![Some(11u32), Some(21u32)]);
    }

    #[ktest]
    fn weak_observe() {
        let (producer, observer) = setup_for_weak_observation(2);

        producer.produce_ref(&new_message(2, "xyz"));
        producer.produce_ref(&new_message(3, "xyz"));

        let old = observer.oldest_cursor();
        let recent = observer.newest_cursor();
        assert!(old <= recent);
        assert_eq!(recent - 1, old);

        let observed = observer.weak_observe(recent).unwrap();
        assert_eq!(observed, Some(3));
    }

    #[ktest]
    fn unsupported_consumer() {
        let queue = OQueueBuilder::new()
            .visibility(Visibility::Kernel)
            .default_buffer_length(4)
            .path(Path::test())
            .build_unprojectable::<<u32 as Element>::Descriptor>();
        assert_matches!(
            queue.as_any_oqueue().attach_consumer().err().unwrap(),
            OQueueError::Unsupported { .. }
        );
    }

    #[ktest]
    fn builder_disallows_blocking_observers() {
        let queue: OQueueRef<u32> = OQueueBuilder::new()
            .anonymous()
            .default_buffer_length(2)
            .non_blocking_produce()
            .build_unprojectable();
        assert!(matches!(
            queue.attach_strong_observer(Projection::identity()),
            Err(OQueueError::Unsupported { .. })
        ));
        let observer = queue
            .attach_revocable_strong_observer(Projection::identity())
            .unwrap();
        let _weak = queue
            .attach_weak_observer(2, Projection::identity())
            .unwrap();
        let producer = queue.attach_ref_producer().unwrap();
        producer.produce_ref(&1);
        producer.produce_ref(&2);
        assert_matches!(
            observer.try_strong_observe(),
            Err(OQueueError::Revoked { .. })
        );
    }

    #[ktest]
    fn builder_allows_consumers() {
        let queue: ConsumableOQueueRef<u32> = OQueueBuilder::new()
            .anonymous()
            .default_buffer_length(2)
            .allow_consumers()
            .build_unprojectable();
        let producer = queue.attach_value_producer().unwrap();
        let consumer = queue.attach_consumer().unwrap();
        producer.produce(7);
        assert_eq!(consumer.try_consume(), Some(7));
    }

    #[ktest]
    fn builder_exports_observation() {
        let path = crate::path!(ostd.oqueue.builder_exported);
        let _queue: OQueueRef<u32> = OQueueBuilder::new().path(path.clone()).build();
        let export = registry::lookup_export(&path).unwrap();
        assert!(export.supports_observe());
        assert!(!export.supports_produce());
    }

    #[ktest]
    fn builder_registers_kernel_only() {
        struct Message;

        let path = crate::path!(ostd.oqueue.builder_kernel);
        let _queue: GenericOQueueRef<LifetimelessElementDescriptor<Message>> = OQueueBuilder::new()
            .path(path.clone())
            .visibility(Visibility::Kernel)
            .build_unprojectable();
        assert!(
            registry::lookup_by_path::<LifetimelessElementDescriptor<Message>>(&path).is_some()
        );
        assert!(registry::lookup_export(&path).is_none());
    }

    #[ktest]
    fn builder_registers_nowhere() {
        struct Message;

        let path = crate::path!(ostd.oqueue.builder_none);
        let _queue: GenericOQueueRef<LifetimelessElementDescriptor<Message>> = OQueueBuilder::new()
            .path(path.clone())
            .visibility(Visibility::None)
            .build_unprojectable();
        assert!(
            registry::lookup_by_path::<LifetimelessElementDescriptor<Message>>(&path).is_none()
        );
        assert!(registry::lookup_export(&path).is_none());
    }

    #[ktest]
    fn builder_anonymous_overrides_path() {
        let queue: OQueueRef<u32> = OQueueBuilder::new()
            .path(crate::path!(ostd.oqueue.builder_anonymous))
            .anonymous()
            .build_unprojectable();
        assert_eq!(queue.path(), None);
    }

    #[ktest]
    fn builder_exports_production() {
        let path = crate::path!(ostd.oqueue.builder_producible);
        let _queue = OQueueBuilder::new()
            .path(path.clone())
            .userspace_producible()
            .build::<u32>();
        let export = registry::lookup_export(&path).unwrap();
        assert!(export.supports_produce());
        assert!(export.supports_consume());
        assert!(export.supports_observe());
    }

    #[ktest]
    fn builder_exports_noncopy_message() {
        #[derive(serde::Serialize, serde::Deserialize)]
        struct Message(String);

        impl DefaultProjection for Message {
            type Projection = u32;

            fn default_projection(&self) -> Self::Projection {
                self.0.len() as u32
            }
        }

        let path = crate::path!(ostd.oqueue.builder_projection);
        let queue = OQueueBuilder::new()
            .path(path.clone())
            .userspace_producible()
            .build::<Message>();
        let export = registry::lookup_export(&path).unwrap();
        assert!(export.supports_produce());
        assert!(export.supports_consume());
        assert_eq!(export.type_name(), core::any::type_name::<Message>());
        let observer = export.attach_strong_observer().unwrap();
        queue
            .attach_value_producer()
            .unwrap()
            .produce(Message(String::from("abc")));

        let mut record = Vec::new();
        assert!(observer.try_read_into(&mut record).unwrap());
        assert_eq!(record, vec![3]);
    }

    #[ktest]
    fn builder_exports_borrowed_message() {
        #[derive(Element)]
        struct Borrowed<'a> {
            value: &'a u32,
        }

        impl DefaultProjection for Borrowed<'_> {
            type Projection = u32;

            fn default_projection(&self) -> Self::Projection {
                *self.value
            }
        }

        let path = crate::path!(ostd.oqueue.builder_borrowed);
        let queue: OQueueRef<Borrowed> = OQueueBuilder::new().path(path.clone()).build();
        let observer = registry::lookup_export(&path)
            .unwrap()
            .attach_strong_observer()
            .unwrap();
        let value = 5;
        queue
            .attach_ref_producer()
            .unwrap()
            .produce_ref(&Borrowed { value: &value });

        let mut record = Vec::new();
        assert!(observer.try_read_into(&mut record).unwrap());
        assert_eq!(record, vec![5]);
    }

    #[ktest]
    fn consumable_oqueue_strong_observe_filtered() {
        let queue = OQueueBuilder::new()
            .visibility(Visibility::Kernel)
            .default_buffer_length(4)
            .path(Path::test())
            .allow_consumers()
            .build_unprojectable();
        let producer = queue.attach_value_producer().unwrap();
        let observer = queue
            .attach_strong_observer(Projection::new_filter(|m: &Message| {
                if m.id.is_multiple_of(2) {
                    Some(m.id)
                } else {
                    None
                }
            }))
            .unwrap();

        producer.produce(new_message(3, "skip"));
        producer.produce(new_message(4, "observe"));

        let observed = observer.strong_observe().unwrap();
        assert_eq!(observed, 4);
    }

    #[ktest]
    fn oqueue_weak_observe_filtered() {
        let (producer, observer) = setup_for_weak_observation_filtered();

        producer.produce_ref(&new_message(1, "a"));
        producer.produce_ref(&new_message(2, "bb"));
        producer.produce_ref(&new_message(3, "ccc"));

        let observed = observer.weak_observe_recent(1).unwrap();
        // Only id=2 passes filter (even id)
        assert_eq!(observed, vec![Some(2)]);
    }

    fn setup_for_weak_observation_filtered() -> (RefProducer<Message>, WeakObserver<u32>) {
        let queue = OQueueBuilder::new()
            .visibility(Visibility::Kernel)
            .default_buffer_length(4)
            .path(Path::test())
            .build_unprojectable::<<Message as Element>::Descriptor>();
        let producer = queue.attach_ref_producer().unwrap();
        let observer = queue
            .attach_weak_observer(
                2,
                Projection::new_filter(|m: &Message| {
                    if m.id.is_multiple_of(2) {
                        Some(m.id)
                    } else {
                        None
                    }
                }),
            )
            .unwrap();
        (producer, observer)
    }

    #[ktest]
    fn consumable_oqueue_try_produce() {
        let queue = OQueueBuilder::new()
            .visibility(Visibility::Kernel)
            .default_buffer_length(2)
            .path(Path::test())
            .allow_consumers()
            .build_unprojectable();
        let producer = queue.attach_value_producer().unwrap();
        let _consumer = queue.attach_consumer().unwrap();

        let msg1 = new_message(1, "first");
        assert!(producer.try_produce(msg1.clone()).is_ok());

        let msg2 = new_message(2, "blocked");
        assert_eq!(
            producer.try_produce(msg2).unwrap_err(),
            new_message(2, "blocked")
        );
    }

    #[ktest]
    fn consumable_oqueue_try_consume() {
        let queue = OQueueBuilder::new()
            .visibility(Visibility::Kernel)
            .default_buffer_length(4)
            .path(Path::test())
            .allow_consumers()
            .build_unprojectable();
        let producer = queue.attach_value_producer().unwrap();
        let consumer = queue.attach_consumer().unwrap();

        assert_eq!(consumer.try_consume(), None);

        producer.produce(new_message(7, "hello"));
        assert_eq!(consumer.try_consume(), Some(new_message(7, "hello")));
        assert_eq!(consumer.try_consume(), None);
    }

    #[ktest]
    fn consumable_oqueue_try_strong_observe() {
        let queue = OQueueBuilder::new()
            .visibility(Visibility::Kernel)
            .default_buffer_length(4)
            .path(Path::test())
            .allow_consumers()
            .build_unprojectable();
        let producer = queue.attach_value_producer().unwrap();
        let observer = queue
            .attach_strong_observer(Projection::new(|m: &Message| m.id))
            .unwrap();

        assert_eq!(observer.try_strong_observe().unwrap(), None);

        producer.produce(new_message(5, "data"));
        assert_eq!(observer.try_strong_observe().unwrap(), Some(5));
        assert_eq!(observer.try_strong_observe().unwrap(), None);
    }

    #[ktest]
    fn consumable_oqueue_inline_consumer() {
        let queue = OQueueBuilder::new()
            .visibility(Visibility::Kernel)
            .default_buffer_length(4)
            .path(Path::test())
            .allow_consumers()
            .build_unprojectable();
        let producer = queue.attach_value_producer().unwrap();
        let consumer = queue.attach_consumer().unwrap();

        let received: Arc<SpinLock<Vec<Message>>> = Arc::new(SpinLock::new(Vec::new()));

        let inline_consumer = consumer
            .consume_inline({
                let received = received.clone();
                move |msg| {
                    let mut vec = received.lock();
                    vec.push(msg);
                }
            })
            .unwrap();

        producer.produce(new_message(1, "first"));
        producer.produce(new_message(2, "second"));

        let result = received.lock();
        assert_eq!(result.len(), 2);
        assert_eq!(result[0], new_message(1, "first"));
        assert_eq!(result[1], new_message(2, "second"));

        drop(inline_consumer);
    }

    #[ktest]
    fn consumable_oqueue_inline_strong_observer() {
        let queue = OQueueBuilder::new()
            .visibility(Visibility::Kernel)
            .default_buffer_length(4)
            .path(Path::test())
            .allow_consumers()
            .build_unprojectable();
        let producer = queue.attach_value_producer().unwrap();
        let observer = queue
            .attach_strong_observer(Projection::new(|m: &Message| m.id))
            .unwrap();

        let observed_ids: Arc<SpinLock<Vec<u32>>> = Arc::new(SpinLock::new(Vec::new()));

        let inline_observer = observer
            .strong_observe_inline({
                let observed_ids = observed_ids.clone();
                move |id| {
                    let mut vec = observed_ids.lock();
                    vec.push(*id);
                }
            })
            .unwrap();

        producer.produce(new_message(10, "msg1"));
        producer.produce(new_message(20, "msg2"));
        producer.produce(new_message(30, "msg3"));

        let result = observed_ids.lock();
        assert_eq!(result.len(), 3);
        assert_eq!(result[0], 10);
        assert_eq!(result[1], 20);
        assert_eq!(result[2], 30);

        drop(inline_observer);
    }

    #[ktest]
    fn oqueue_inline_strong_observer() {
        let queue = OQueueBuilder::new()
            .visibility(Visibility::Kernel)
            .default_buffer_length(4)
            .path(Path::test())
            .build_unprojectable::<<Message as Element>::Descriptor>();
        let producer = queue.attach_ref_producer().unwrap();
        let observer = queue
            .attach_strong_observer(Projection::new(|m: &Message| m.id))
            .unwrap();

        let observed_ids: Arc<SpinLock<Vec<u32>>> = Arc::new(SpinLock::new(Vec::new()));

        let inline_observer = observer
            .strong_observe_inline({
                let observed_ids = observed_ids.clone();
                move |id| {
                    let mut vec = observed_ids.lock();
                    vec.push(*id);
                }
            })
            .unwrap();

        producer.produce_ref(&new_message(5, "ref1"));
        producer.produce_ref(&new_message(15, "ref2"));

        let result = observed_ids.lock();
        assert_eq!(result.len(), 2);
        assert_eq!(result[0], 5);
        assert_eq!(result[1], 15);

        drop(inline_observer);
    }

    #[ktest]
    fn consumable_oqueue_attach_inline_strong_observer() {
        let queue = OQueueBuilder::new()
            .visibility(Visibility::Kernel)
            .default_buffer_length(4)
            .path(Path::test())
            .allow_consumers()
            .build_unprojectable::<Message>();
        let producer = queue.attach_value_producer().unwrap();

        let observed_messages: Arc<SpinLock<Vec<Message>>> = Arc::new(SpinLock::new(Vec::new()));

        let inline_observer = queue
            .attach_inline_strong_observer({
                let observed_messages = observed_messages.clone();
                move |msg| {
                    let mut vec = observed_messages.lock();
                    vec.push(msg.clone());
                }
            })
            .unwrap();

        producer.produce(new_message(7, "first"));
        producer.produce(new_message(8, "second"));
        producer.produce(new_message(9, "third"));

        let result = observed_messages.lock();
        assert_eq!(result.len(), 3);
        assert_eq!(result[0], new_message(7, "first"));
        assert_eq!(result[1], new_message(8, "second"));
        assert_eq!(result[2], new_message(9, "third"));

        drop(inline_observer);
    }

    #[ktest]
    fn oqueue_attach_inline_strong_observer() {
        let queue = OQueueBuilder::new()
            .visibility(Visibility::Kernel)
            .default_buffer_length(4)
            .path(Path::test())
            .build_unprojectable::<<Message as Element>::Descriptor>();
        let producer = queue.attach_ref_producer().unwrap();

        let observed_messages: Arc<SpinLock<Vec<Message>>> = Arc::new(SpinLock::new(Vec::new()));

        let inline_observer = queue
            .attach_inline_strong_observer({
                let observed_messages = observed_messages.clone();
                move |msg| {
                    let mut vec = observed_messages.lock();
                    vec.push(msg.clone());
                }
            })
            .unwrap();

        producer.produce_ref(&new_message(100, "ref1"));
        producer.produce_ref(&new_message(101, "ref2"));

        let result = observed_messages.lock();
        assert_eq!(result.len(), 2);
        assert_eq!(result[0], new_message(100, "ref1"));
        assert_eq!(result[1], new_message(101, "ref2"));

        drop(inline_observer);
    }

    // TODO: Deduplicate the tests and remove the generic package. Probably move all tests into a
    // module file.

    #[ktest]
    fn generic_produce_consume() {
        generic_test::test_produce_consume(
            OQueueBuilder::new()
                .visibility(Visibility::Kernel)
                .default_buffer_length(2)
                .path(Path::test())
                .allow_consumers()
                .build_unprojectable::<generic_test::TestMessage>(),
        );
    }

    #[ktest]
    fn generic_produce_direct() {
        generic_test::test_produce_direct(
            OQueueBuilder::new()
                .visibility(Visibility::Kernel)
                .default_buffer_length(2)
                .path(Path::test())
                .allow_consumers()
                .build_unprojectable::<generic_test::TestMessage>(),
        );
    }

    #[ktest]
    fn generic_produce_ref_direct() {
        generic_test::test_produce_ref_direct(
            OQueueBuilder::new()
                .visibility(Visibility::Kernel)
                .default_buffer_length(2)
                .path(Path::test())
                .build_unprojectable::<<generic_test::TestMessage as Element>::Descriptor>(),
        );
    }

    #[ktest]
    fn generic_produce_strong_observe() {
        generic_test::test_produce_strong_observe(
            OQueueBuilder::new()
                .visibility(Visibility::Kernel)
                .default_buffer_length(2)
                .path(Path::test())
                .allow_consumers()
                .build_unprojectable::<generic_test::TestMessage>(),
        );
    }

    #[ktest]
    fn generic_produce_weak_observe() {
        generic_test::test_produce_weak_observe(
            OQueueBuilder::new()
                .visibility(Visibility::Kernel)
                .default_buffer_length(3)
                .path(Path::test())
                .allow_consumers()
                .build_unprojectable::<generic_test::TestMessage>(),
        );
    }

    #[ktest]
    fn generic_send_receive_blocker() {
        let queue = OQueueBuilder::new()
            .visibility(Visibility::Kernel)
            .default_buffer_length(16)
            .path(Path::test())
            .allow_consumers()
            .build_unprojectable::<generic_test::TestMessage>();
        generic_test::test_send_receive_blocker(queue, 32, 3);
    }

    #[ktest]
    fn send_multi_receive_blocker_observable() {
        let oqueue1 = OQueueBuilder::new()
            .visibility(Visibility::Kernel)
            .default_buffer_length(16)
            .path(Path::test())
            .allow_consumers()
            .build_unprojectable::<generic_test::TestMessage>();
        let oqueue2 = OQueueBuilder::new()
            .visibility(Visibility::Kernel)
            .default_buffer_length(16)
            .path(Path::test())
            .allow_consumers()
            .build_unprojectable::<generic_test::TestMessage>();
        generic_test::test_send_multi_receive_blocker(oqueue1, oqueue2, 50);
    }

    #[ktest]
    fn generic_produce_strong_observe_only() {
        generic_test::test_produce_strong_observe_only(
            OQueueBuilder::new()
                .visibility(Visibility::Kernel)
                .default_buffer_length(2)
                .path(Path::test())
                .allow_consumers()
                .build_unprojectable::<generic_test::TestMessage>(),
        );
    }

    #[ktest]
    fn generic_consumer_late_attach() {
        generic_test::test_consumer_late_attach(
            OQueueBuilder::new()
                .visibility(Visibility::Kernel)
                .default_buffer_length(4)
                .path(Path::test())
                .allow_consumers()
                .build_unprojectable::<generic_test::TestMessage>(),
        );
    }

    #[ktest]
    fn generic_consumer_detach() {
        generic_test::test_consumer_detach(
            OQueueBuilder::new()
                .visibility(Visibility::Kernel)
                .default_buffer_length(4)
                .path(Path::test())
                .allow_consumers()
                .build_unprojectable::<generic_test::TestMessage>(),
        );
    }

    #[ktest]
    fn generic_strong_observer_detach() {
        generic_test::test_strong_observer_detach(
            OQueueBuilder::new()
                .visibility(Visibility::Kernel)
                .default_buffer_length(4)
                .path(Path::test())
                .allow_consumers()
                .build_unprojectable::<generic_test::TestMessage>(),
        );
    }

    #[ktest]
    fn generic_strong_observer_late_attach() {
        generic_test::test_strong_observer_late_attach(
            OQueueBuilder::new()
                .visibility(Visibility::Kernel)
                .default_buffer_length(4)
                .path(Path::test())
                .allow_consumers()
                .build_unprojectable::<generic_test::TestMessage>(),
        );
    }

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

    #[ktest]
    fn produce_ref_no_observers() {
        let queue = OQueueRef::<Message>::new(4, Path::test());
        let producer = queue.attach_ref_producer().unwrap();

        // Blocking produce should also complete without hanging.
        for i in 1..10 {
            producer.produce_ref(&new_message(i, "also fast"));
        }
    }

    #[ktest]
    fn produce_no_observers_no_consumer() {
        let queue = ConsumableOQueueRef::<Message>::new(4, Path::test());
        let producer = queue.attach_value_producer().unwrap();

        // Blocking produce should complete without hanging.
        for i in 1..10 {
            producer.produce(new_message(i, "also nowhere"));
        }
    }

    #[ktest]
    fn weak_observer_drop_cleanup() {
        let queue = OQueueRef::<Message>::new(4, Path::test());
        let producer = queue.attach_ref_producer().unwrap();
        let observer = queue
            .attach_weak_observer(2, Projection::new(|m: &Message| m.id))
            .unwrap();

        // Produce and observe to confirm the observer works.
        producer.produce_ref(&new_message(10, "before"));
        assert_eq!(observer.weak_observe_recent(1).unwrap(), vec![Some(10)]);

        // Drop the weak observer — this should clean up the ring buffer entry.
        drop(observer);

        // Produce again; should still succeed without panicking.
        producer.produce_ref(&new_message(20, "after"));
    }

    #[ktest]
    fn has_observers_lifecycle() {
        let queue = OQueueRef::<Message>::new(4, Path::test());
        let producer = queue.attach_ref_producer().unwrap();

        // No observers attached yet.
        assert!(!producer.has_observers());

        // Attach a strong observer.
        let strong = queue
            .attach_strong_observer(Projection::new(|m: &Message| m.id))
            .unwrap();
        assert!(producer.has_observers());

        // Attach a weak observer — still true.
        let weak = queue
            .attach_weak_observer(2, Projection::new(|m: &Message| m.id))
            .unwrap();
        assert!(producer.has_observers());

        // Drop the strong observer.
        drop(strong);
        assert!(producer.has_observers());

        // Drop the weak observer — now nothing is attached.
        drop(weak);
        assert!(!producer.has_observers());
    }
}
