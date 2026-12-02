// SPDX-License-Identifier: MPL-2.0

//! The internal implementation of OQueues.
//!
//! See [`OQueueImplementation`].
//!
//! ## Terminology
//!
//! * By convention, methods which place their output into an untyped buffer are named `*_into` and
//!   take a pointer parameter `dest: *mut ()`.

// TODO(arthurp, https://github.com/ldos-project/asterinas/issues/155): Add support for sharing ring
// buffers between multiple observers.

// TODO(arthurp): Inline observer and consumer functions are called with the OQueue spinlock held
// (and interrupts disabled). This means that they are VERY limited in what they can do. Notably,
// they cannot publish to another OQueue. This needs to be relaxed and there needs to be a way for
// the inline handler to participate in the `try_`/`can_` machinery to enable async publications
// while inline handlers are attached.

use alloc::{
    alloc::AllocError,
    boxed::Box,
    sync::{Arc, Weak},
};
use core::{
    any::{Any, TypeId},
    fmt::Display,
    marker::PhantomData,
    ops::DerefMut,
    sync::atomic::{AtomicUsize, Ordering},
};

use log::warn;
use slotmap::{SlotMap, new_key_type};
use snafu::ensure;
use static_assertions::assert_obj_safe;

use crate::{
    info,
    orpc::{
        oqueue::{
            Cursor, ElementDescriptor, InlineStrongObserver, LifetimelessElementDescriptor,
            OQueueError, Projection, ResourceUnavailableSnafu,
            single_thread_ring_buffer::RingBuffer,
        },
        path::Path,
    },
    sync::{LocalIrqDisabled, SpinLock, WaitQueue, WakerKey},
    task::{Task, scheduler::switch_to_target},
};

new_key_type! {
    /// A unique identifier for an observer ring buffer.
    pub struct ObserverKey;
    /// A unique identifier for an inline strong observer.
    pub struct InlineObserverKey;
    /// A unique identifier for a wake hook.
    pub struct WakeHookKey;
}

/// The OQueue event a [`WakeHook`] waits on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum WakeEvent {
    /// A value was produced, so observers and consumers may have something to read.
    Produced,
    /// The last full buffer that blocked producers gained space, so a produce would not block.
    SpaceFreed,
}

/// A hook registered with `on_ready` on [`ValueProducer`](super::ValueProducer),
/// [`Consumer`](super::Consumer), or [`StrongObserver`](super::StrongObserver). The hook stays
/// registered until this is dropped.
pub struct WakeHook {
    oqueue: Weak<dyn UntypedOQueueImplementation>,
    event: WakeEvent,
    key: WakeHookKey,
}

impl WakeHook {
    /// Registers `hook` to run on each `event` of `oqueue`.
    ///
    /// The hook runs in atomic context, so it must not sleep or add or remove wake hooks on this
    /// OQueue.
    pub(super) fn register(
        oqueue: Arc<dyn UntypedOQueueImplementation>,
        event: WakeEvent,
        hook: Box<dyn Fn() + Send>,
    ) -> Self {
        let key = oqueue.add_wake_hook(event, hook);
        Self {
            oqueue: Arc::downgrade(&oqueue),
            event,
            key,
        }
    }
}

impl Drop for WakeHook {
    fn drop(&mut self) {
        // A dropped OQueue took its hooks with it, so there is nothing to unregister.
        if let Some(oqueue) = self.oqueue.upgrade() {
            oqueue.remove_wake_hook(self.event, self.key);
        }
    }
}

/// The registered [`WakeHook`]s of an OQueue, one list per [`WakeEvent`] so that a wake-up only
/// visits the hooks waiting on that event.
#[derive(Default)]
struct WakeHooks {
    produced: SlotMap<WakeHookKey, Box<dyn Fn() + Send>>,
    space_freed: SlotMap<WakeHookKey, Box<dyn Fn() + Send>>,
}

impl WakeHooks {
    /// Returns the hooks waiting on `event`.
    fn for_event(&mut self, event: WakeEvent) -> &mut SlotMap<WakeHookKey, Box<dyn Fn() + Send>> {
        match event {
            WakeEvent::Produced => &mut self.produced,
            WakeEvent::SpaceFreed => &mut self.space_freed,
        }
    }
}

/// The underlying implementation of OQueues. This is used within an `Arc` to reference the OQueue
/// internally. Externally, code will use [`super::OQueueRef`] and similar.
///
/// ## Adding implementations
///
/// This does not need to be a single unified implementation. This could be replaced by an enum of
/// different implementations and then have operations dispatched appropriately. This may be needed
/// to support locking and lock-free implementation. It could even provide a way to use a
/// hypothetical `dyn OQueueDynImplementation<T>` backend; however, `OQueueDynImplementation` would
/// require quite a few type-erased unsafe operations.
/// Note that creating an observer requires other synchronization with the producer to begin
/// production. Otherwise, the producer will not see that the oqueue `has_observers`.
pub(crate) struct OQueueImplementation<D: ElementDescriptor> {
    // TODO(arthurp): A number of methods perform allocation while this lock is held. Do we actually
    // want to disable IRQs?
    inner: SpinLock<OQueueInner<D>, LocalIrqDisabled>,
    /// Advisory count of attached observers and consumers. Read lock-free to decide whether
    /// producing is worth attempting. Intentionally racy — callers accept stale reads.
    n_attached: AtomicUsize,
    /// The size to use for the consumer and strong-observer ring-buffers.
    len: usize,
    supports_consume: bool,
    path: Option<Path>,
    /// Wait queue for observers. Awoken when there are elements to observe.
    observe_wait_queue: WaitQueue,
    /// Wait queue for consumers. Awoken when there are elements to consume. This is
    /// [switched-to](`WaitQueue::switch_to_one`), so it is separate from `observe_wait_queue`.
    pub(super) consume_wait_queue: WaitQueue,
    /// The last task to attach to this OQueue as a consumer. This is weak so as not to keep the
    /// [`Task`] alive if no other consumer appears for a long period of time.
    last_consumer: SpinLock<Option<Weak<Task>>, LocalIrqDisabled>,
    /// Wait queue for producers. Awoken when there is space for more elements.
    produce_wait_queue: WaitQueue,
    /// Hooks run alongside the waiter wake-ups, one list per event.
    wake_hooks: SpinLock<WakeHooks, LocalIrqDisabled>,
    /// The number of full buffers that block producers: the consumer ring and non-revocable
    /// strong-observer rings. A produce does not block iff this is 0.
    num_full_buffers: AtomicUsize,
}

impl<D: ElementDescriptor + 'static> OQueueImplementation<D> {
    /// Create a new OQueue.
    ///
    /// * `len` is the ring buffer length used for consumers and strong-observers.
    /// * `supports_consume` specifies the attachment it allows later.
    /// * `paths` are the paths associated with this OQueue; pass an empty `Vec` for anonymous
    ///   queues.
    pub(crate) fn new(mut len: usize, supports_consume: bool, path: Option<Path>) -> Self {
        if len < 2 {
            warn!(
                "Creating an OQueue with length {len} is automatically increased to 2. Ring buffers smaller than 2 are not supported."
            );
            len = 2;
        }
        Self {
            inner: SpinLock::new(OQueueInner {
                consumer_ring_buffer: Default::default(),
                n_consumers: 0,
                observer_ring_buffers: Default::default(),
                inline_strong_observers: Default::default(),
                inline_consumer: None,
            }),
            n_attached: AtomicUsize::new(0),
            len,
            supports_consume,
            path,
            observe_wait_queue: WaitQueue::new(),
            consume_wait_queue: WaitQueue::new(),
            last_consumer: SpinLock::new(None),
            produce_wait_queue: WaitQueue::new(),
            wake_hooks: SpinLock::new(WakeHooks::default()),
            num_full_buffers: AtomicUsize::new(0),
        }
    }

    /// Return the path associated with this OQueue, or `None` for anonymous queues.
    pub(super) fn path(&self) -> Option<&Path> {
        self.path.as_ref()
    }

    /// Detach a consumer. This will free the consumer ring buffer if there are no consumers left.
    pub(super) fn detach_consumer(self: &Arc<Self>) {
        let mut inner = self.inner.lock();
        inner.n_consumers -= 1;
        let mut freed = false;
        if inner.n_consumers == 0 {
            let ring_buffer = inner.consumer_ring_buffer.take();
            freed = self.unfull(ring_buffer.is_some_and(|rb| !rb.can_produce()));
        }
        drop(inner);
        if freed {
            self.wake_space_freed();
        }
        self.n_attached.fetch_sub(1, Ordering::Relaxed);
    }

    pub(super) fn detach_inline_consumer(&self) {
        let mut inner = self.inner.lock();
        inner.inline_consumer = None;
        self.n_attached.fetch_sub(1, Ordering::Relaxed);
    }

    /// Create a new ring buffer for values of type `U` and attach it to this `self` as an
    /// observation ring buffer.
    fn new_observation_ring_buffer<U>(
        self: &Arc<Self>,
        projection: Projection<D, U>,
        len: usize,
        is_strong: bool,
        revocable: bool,
    ) -> Result<ObserverKey, OQueueError>
    where
        U: Copy + Send + 'static,
    {
        let mut ring_buffer = ObservationRingBuffer::new::<U>(projection, len)
            .map_err(|_| ResourceUnavailableSnafu.build())?;
        ring_buffer.revocable = revocable;

        if is_strong {
            let id = ring_buffer
                .ring_buffer
                .as_mut()
                .expect("newly created observation ring buffer is present")
                .new_strong_reader();
            // We don't reuse ring buffers, so for now this is always 0.
            assert_eq!(id, 0);
        }

        let mut inner = self.inner.lock();
        let observer_key = inner.observer_ring_buffers.insert(ring_buffer);
        self.n_attached.fetch_add(1, Ordering::Relaxed);
        Ok(observer_key)
    }

    /// Attach a strong observer.
    pub(super) fn attach_strong_observer<U>(
        self: &Arc<Self>,
        projection: Projection<D, U>,
    ) -> Result<super::StrongObserver<U>, OQueueError>
    where
        U: Copy + Send + 'static,
    {
        self.attach_strong_observer_inner(projection, false)
    }

    /// Attach a revocable strong observer that is dropped, rather than blocking producers, when it
    /// falls too far behind.
    pub(super) fn attach_revocable_strong_observer<U>(
        self: &Arc<Self>,
        projection: Projection<D, U>,
    ) -> Result<super::StrongObserver<U>, OQueueError>
    where
        U: Copy + Send + 'static,
    {
        self.attach_strong_observer_inner(projection, true)
    }

    fn attach_strong_observer_inner<U>(
        self: &Arc<Self>,
        projection: Projection<D, U>,
        revocable: bool,
    ) -> Result<super::StrongObserver<U>, OQueueError>
    where
        U: Copy + Send + 'static,
    {
        let observer_key =
            self.new_observation_ring_buffer(projection, self.len, true, revocable)?;
        let oqueue: Arc<dyn UntypedOQueueImplementation> = self.clone();
        Ok(super::StrongObserver {
            oqueue,
            observer_id: observer_key,
            convert_to_inline: Self::convert_strong_observer_to_inline,
            _phantom: PhantomData,
        })
    }

    /// Attach a strong observer to the OQueue by calling a strong observer function with each
    /// value.
    ///
    /// This cannot be combined with the below projection based one because the "identity projection" cannot
    /// exist for `T: !Copy`.
    pub(super) fn attach_inline_strong_observer(
        self: &Arc<Self>,
        f: impl for<'a> Fn(&'a D::Element<'a>) + Send + 'static,
    ) -> Result<InlineStrongObserver, OQueueError> {
        let mut inner = self.inner.lock();
        let key = inner.inline_strong_observers.insert(Box::new(f));
        self.n_attached.fetch_add(1, Ordering::Relaxed);
        Ok(InlineStrongObserver {
            oqueue: self.clone(),
            inline_observer_id: key,
            _phantom: PhantomData,
        })
    }

    /// Attach a strong observer to the OQueue by calling a strong observer function with each
    /// value. The value is passed through a projection. This is used for converting a strong-observer
    /// attachment into an inline.
    ///
    /// This removes the ring buffer associated with `observer_id` so it is no longer valid (and may
    /// be reallocated). This should *only* be called from something which take ownership of
    /// observer_id and converts it into the new form.
    ///
    /// This returns a new ID associated with the registered inline attachment. This will not be the
    /// same as the argument.
    pub(super) fn convert_strong_observer_to_inline<U: Send + Copy + 'static>(
        this: &dyn UntypedOQueueImplementation,
        observer_id: ObserverKey,
        f: Box<dyn Fn(&U) + Send + 'static>,
    ) -> Result<InlineObserverKey, OQueueError> {
        let this: &Self = (this as &dyn Any).downcast_ref().unwrap();
        let mut inner = this.inner.lock();

        // Move the ring buffer out
        let mut observation_ring_buffer = inner
            .observer_ring_buffers
            .remove(observer_id)
            .expect("tried to attach inline strong observer for observer_id which did not exist");
        let freed = this.unfull(observation_ring_buffer.blocks_producers());
        let projection = (observation_ring_buffer.projection as Box<dyn Any>)
            .downcast::<Projection<D, U>>()
            .expect("tried to attach inline strong observer with a different type from original attachment");

        // Drain the ring buffer into the function. A revoked observer has no buffer, so there is
        // nothing to drain.
        // TODO: Use a real head_id when we share ring buffers.
        if let Some(ring_buffer) = &mut observation_ring_buffer.ring_buffer {
            let head_id = 0;
            while let Some(v) = ring_buffer.try_strong_observe::<U>(head_id) {
                f(&v)
            }
        }

        // Register the actual handler. The type ascription (rather than letting `insert` infer
        // it) is required for rustc to unify the closure's argument lifetime with `MD::Message`'s
        // own GAT lifetime, as `for<'a> Fn(&'a MD::Element<'a>)` requires.
        #[expect(clippy::type_complexity)]
        let handler: Box<dyn for<'a> Fn(&'a D::Element<'a>) + Send> = Box::new(move |v| {
            if let Some(v) = projection.call(v) {
                f(&v)
            }
        });
        let key = inner.inline_strong_observers.insert(handler);
        // Count the inline attachment before the original observer is dropped.
        this.n_attached.fetch_add(1, Ordering::Relaxed);
        drop(inner);
        if freed {
            this.wake_space_freed();
        }

        Ok(key)
    }

    /// Attach a weak observer.
    pub(super) fn attach_weak_observer<U>(
        self: &Arc<Self>,
        history_len: usize,
        projection: Projection<D, U>,
    ) -> Result<super::WeakObserver<U>, OQueueError>
    where
        U: Copy + Send + 'static,
    {
        // weak observer doesn't have the "blocking producer" issue so the discussion of
        // whether it's buffer is revokable is not applicable. Always set to false.
        let observer_key =
            self.new_observation_ring_buffer(projection, history_len, false, false)?;
        Ok(super::WeakObserver {
            oqueue: self.clone(),
            observer_id: observer_key,
            last_observed: Cursor(0).into(),
            _phantom: PhantomData,
        })
    }

    /// Create a new reference to `self` without its OQueue kind.
    pub(super) fn as_any_oqueue(self: &Arc<Self>) -> super::GenericAnyOQueueRef<D> {
        super::GenericAnyOQueueRef {
            inner: self.clone(),
        }
    }
}

impl<D: ElementDescriptor + 'static> OQueueImplementation<D> {
    /// True if try_produce into self is *expected* to succeed. It may still fail if there is a
    /// concurrent producer.
    pub(super) fn can_produce(&self) -> bool {
        self.num_full_buffers.load(Ordering::Acquire) == 0
    }

    /// Produce a value by reference, blocking until it completes.
    pub(super) fn produce_ref<'a>(&self, v: &'a D::Element<'a>) {
        self.produce_wait_queue.wait_until(|| {
            if self.try_produce_ref(v) {
                Some(())
            } else {
                None
            }
        })
    }

    /// Attempt to produce a value by reference. This executes all the projections on `v` and places the
    /// projection results into the appropriate observation ring buffers.
    pub(super) fn try_produce_ref<'a>(&self, v: &'a D::Element<'a>) -> bool {
        if self.n_attached.load(Ordering::Relaxed) == 0 {
            return true;
        }
        let mut inner = self.inner.lock();
        assert!(inner.consumer_ring_buffer.is_none());
        // A slow observer must never block a producer, so drop any whose ring is full. As this is
        // an observation OQueue (no consumers), this also means production always succeeds.
        inner.revoke_full_observers();
        debug_assert_eq!(
            inner.can_produce(),
            self.can_produce(),
            "num_full_buffers is out of sync with the ring buffers"
        );
        if inner.can_produce() {
            // Every counted ring has room here, so a counted ring that is full afterwards has just
            // become full.
            let mut newly_full = 0;
            for ObservationRingBuffer {
                projection,
                ring_buffer,
                revocable,
                ..
            } in inner.observer_ring_buffers.values_mut()
            {
                if let Some(ring_buffer) = ring_buffer {
                    projection.call_into(v, ring_buffer);
                    if !*revocable && !ring_buffer.can_produce() {
                        newly_full += 1;
                    }
                }
            }
            for f in inner.inline_strong_observers.values() {
                f(v)
            }
            self.num_full_buffers
                .fetch_add(newly_full, Ordering::Relaxed);
            drop(inner);

            self.wake_after_produce();

            true
        } else {
            false
        }
    }

    /// Wake observers and consumers after a successful produce.
    fn wake_after_produce(&self) {
        self.observe_wait_queue.wake_all();
        self.run_wake_hooks(WakeEvent::Produced);

        // Try to wake a consumer which is blocked on this OQueue. If no OQueue was awoken and there
        // was some task which consumed on this OQueue before, wake that.
        if !self.consume_wait_queue.switch_to_one() {
            let mut last_consumer = self.last_consumer.lock();
            if let Some(task) = last_consumer.as_ref().and_then(Weak::upgrade) {
                drop(last_consumer);

                switch_to_target(task);
            } else {
                *last_consumer = None;
            }
        }
    }

    /// Updates `num_full_buffers` after a counted buffer changed or was removed, where `was_full`
    /// says whether that buffer had been full and now no longer is. Call this with `inner` held.
    ///
    /// Returns whether no full buffer is left, in which case the caller must call
    /// [`Self::wake_space_freed`] once `inner` is dropped.
    fn unfull(&self, was_full: bool) -> bool {
        if !was_full {
            return false;
        }
        let previous = self.num_full_buffers.fetch_sub(1, Ordering::Release);
        previous == 1
    }

    /// Wakes blocked producers and runs the [`WakeEvent::SpaceFreed`] hooks.
    fn wake_space_freed(&self) {
        self.produce_wait_queue.wake_all();
        self.run_wake_hooks(WakeEvent::SpaceFreed);
    }

    /// Runs the hooks registered for `event`.
    fn run_wake_hooks(&self, event: WakeEvent) {
        for hook in self.wake_hooks.lock().for_event(event).values() {
            hook();
        }
    }

    /// Attach an producer expecting references to the OQueue if it has no consumers.
    pub(super) fn attach_ref_producer(
        self: &Arc<Self>,
    ) -> Result<super::GenericRefProducer<D>, OQueueError> {
        if self.supports_consume {
            return super::UnsupportedSnafu.fail();
        }
        Ok(super::GenericRefProducer {
            oqueue: self.clone(),
        })
    }

    /// True if at least one observer or consumer is currently attached.
    ///
    /// Reads the advisory `n_attached` counter without acquiring the lock. This is
    /// intentionally racy — callers accept stale values.
    pub(super) fn has_observers(&self) -> bool {
        self.n_attached.load(Ordering::Relaxed) > 0
    }
}

// This impl block is specific to `LifetimelessElementDescriptor<T>` (rather than generic over any
// `D: ElementDescriptor`) because producing/consuming by value requires an owned (`'static`)
// message.
impl<T: Send + 'static> OQueueImplementation<LifetimelessElementDescriptor<T>> {
    /// Produce into the OQueue. Blocking until space is available
    pub(super) fn produce(&self, v: T) {
        let mut v = v;
        loop {
            if let Err(ret) = self.try_produce(v) {
                v = ret;
                // TODO: PERFORMANCE: Using can_produce here and try_produce above requires 2
                // acquires.
                self.produce_wait_queue
                    .wait_until(|| if self.can_produce() { Some(()) } else { None })
            } else {
                return;
            }
        }
    }

    /// Attempt to produce into the OQueue. This either succeeds or returns the value that would
    /// have been produced.
    pub(super) fn try_produce(&self, v: T) -> Result<(), T> {
        if self.n_attached.load(Ordering::Relaxed) == 0 {
            return Ok(());
        }
        let mut inner = self.inner.lock();
        // A slow observer must never block a producer, so drop any whose ring is full.
        inner.revoke_full_observers();
        debug_assert_eq!(
            inner.can_produce(),
            self.can_produce(),
            "num_full_buffers is out of sync with the ring buffers"
        );
        if inner.can_produce() {
            // Every counted ring has room here, so a counted ring that is full afterwards has just
            // become full.
            let mut newly_full = 0;
            for ObservationRingBuffer {
                projection,
                ring_buffer,
                revocable,
                ..
            } in inner.observer_ring_buffers.values_mut()
            {
                if let Some(ring_buffer) = ring_buffer {
                    projection.call_into(&v, ring_buffer);
                    if !*revocable && !ring_buffer.can_produce() {
                        newly_full += 1;
                    }
                }
            }
            for f in inner.inline_strong_observers.values() {
                f(&v)
            }
            assert!(inner.consumer_ring_buffer.is_none() || inner.inline_consumer.is_none());
            if let Some(ring_buffer) = &mut inner.consumer_ring_buffer {
                let v = ring_buffer.try_produce(v);
                assert!(v.is_none());
                if !ring_buffer.can_produce() {
                    newly_full += 1;
                }
            } else if let Some(consumer) = &inner.inline_consumer {
                consumer(v);
            } else {
                // No consumer attached, this is often a bug since a command is being dropped, log it.
                info!(
                    "Produced a value into a ConsumableOQueue with no consumer attached: {}",
                    self.path
                        .as_ref()
                        .map_or(&"[anonymous]" as &dyn Display, |value| value
                            as &dyn Display)
                );
            }
            self.num_full_buffers
                .fetch_add(newly_full, Ordering::Relaxed);
            drop(inner);

            self.wake_after_produce();

            Ok(())
        } else {
            Err(v)
        }
    }

    /// Consume a value, blocking until it completes.
    pub(super) fn consume(&self) -> T {
        self.consume_wait_queue.wait_until(|| self.try_consume())
    }

    pub(super) fn can_consume(&self) -> bool {
        let inner = self.inner.lock();
        inner
            .consumer_ring_buffer
            .as_ref()
            .expect("consume not supported")
            .can_get_for_head(0)
    }

    /// Attempt to consume a value from the consumer ring buffer, taking ownership of the value.
    pub(super) fn try_consume(&self) -> Option<T> {
        let mut inner = self.inner.lock();
        let ring_buffer = inner
            .consumer_ring_buffer
            .as_mut()
            .expect("consume not supported");
        let was_full = !ring_buffer.can_produce();
        // SAFETY: The consumer ring buffer is never used for observation.
        let ret = unsafe { ring_buffer.try_consume() };
        let freed = ret.is_some() && self.unfull(was_full);
        drop(inner);
        *self.last_consumer.lock().deref_mut() =
            Task::current().map(|t| Arc::downgrade(&t.cloned()));
        if freed {
            self.wake_space_freed();
        }
        ret
    }

    /// Attach a by-value producer to the OQueue if this supports consumers.
    pub(super) fn attach_value_producer(
        self: &Arc<Self>,
    ) -> Result<super::ValueProducer<T>, OQueueError> {
        if !self.supports_consume {
            return super::UnsupportedSnafu.fail();
        }
        Ok(super::ValueProducer {
            oqueue: self.clone(),
        })
    }

    /// Attach a consumer to the OQueue if this does not support consumers.
    pub(super) fn attach_consumer(self: &Arc<Self>) -> Result<super::Consumer<T>, OQueueError> {
        if !self.supports_consume {
            return super::UnsupportedSnafu.fail();
        }
        let mut inner = self.inner.lock();
        if inner.consumer_ring_buffer.is_none() {
            let mut ring_buffer =
                RingBuffer::new::<T>(self.len).map_err(|_| ResourceUnavailableSnafu.build())?;
            let id = ring_buffer.new_strong_reader();
            assert_eq!(id, 0);
            inner.consumer_ring_buffer = Some(ring_buffer);
        }
        inner.n_consumers += 1;
        self.n_attached.fetch_add(1, Ordering::Relaxed);
        drop(inner);
        Ok(super::Consumer {
            oqueue: self.clone(),
            _phantom: PhantomData,
        })
    }

    pub(super) fn attach_inline_consumer(
        self: &Arc<Self>,
        f: impl Fn(T) + Send + 'static,
    ) -> Result<(), OQueueError> {
        let inline_consumer: Box<dyn Fn(T) + Send + 'static> = Box::new(f);
        let mut inner = self.inner.lock();
        ensure!(inner.inline_consumer.is_none(), ResourceUnavailableSnafu);
        inner.inline_consumer = Some(inline_consumer);
        self.n_attached.fetch_add(1, Ordering::Relaxed);
        drop(inner);
        Ok(())
    }

    /// True if at least one consumer is currently attached to this OQueue.
    pub(super) fn has_consumers(&self) -> bool {
        let inner = self.inner.lock();
        inner.n_consumers > 0 || inner.inline_consumer.is_some()
    }
}

/// The part of [`OQueueImplementation`] which is protected by a lock.
struct OQueueInner<D: ElementDescriptor> {
    /// The ring buffer used for consumers.
    consumer_ring_buffer: Option<RingBuffer>,
    /// The number of attached consumers. This is required to detect when the `consumer_ring_buffer`
    /// can be discarded.
    n_consumers: usize,
    /// The ring buffers used for observers. If a ring buffer is no longer needed, due to a
    /// detachment, its slot will be set to `None` and ignored. `None` slots are reused for later
    /// attachments.
    observer_ring_buffers: SlotMap<ObserverKey, ObservationRingBuffer<D>>,
    // TODO: PERFORMANCE: There will be a bunch of cases where there is *only* a consumer ring
    // buffer, or *only* a single observer ring. It would be nice if either could be inlined. As of
    // now, the consumer is always inlined even when it's not in use, and the observer never is.
    // TODO: PERFORMANCE: This needs a way to share ring buffers when multiple consumers use the
    // same projection.
    /// Inline strong observers of the message type. These will be called during production.
    #[expect(clippy::type_complexity)]
    inline_strong_observers:
        SlotMap<InlineObserverKey, Box<dyn for<'a> Fn(&'a D::Element<'a>) + Send>>,
    /// The inline consumer if there is one.
    ///
    /// This is only ever populated when `MD = LifetimelessElementDescriptor<T>` (see
    /// `OQueueImplementation<LifetimelessElementDescriptor<T>>`'s by-value impl block), since only an
    /// owned, `'static` message can be consumed by value.
    inline_consumer: Option<Box<dyn Fn(D::Element<'static>) + Send>>,
}

impl<D: ElementDescriptor> OQueueInner<D> {
    /// True if a produce can succeed without blocking.
    fn can_produce(&self) -> bool {
        // Revoked observers are never produced to, and a full revocable observer is revoked by the
        // produce rather than blocking it.
        self.observer_ring_buffers
            .values()
            .all(|r| r.revocable || r.ring_buffer.as_ref().is_none_or(|rb| rb.can_produce()))
            && self.consumer_ring_buffer.iter().all(|r| r.can_produce())
    }

    /// Revoke every *revocable* strong observer whose ring buffer is full (a.k.a !can_produce()).
    ///
    /// Revoking frees the ring buffer, so a repeatedly-revoked-and-reattached observer cannot grow
    /// memory without bound.
    fn revoke_full_observers(&mut self) {
        for observer in self.observer_ring_buffers.values_mut() {
            if observer.revocable
                && observer
                    .ring_buffer
                    .as_ref()
                    .is_some_and(|rb| !rb.can_produce())
            {
                observer.ring_buffer = None;
            }
        }
    }
}

/// A partially type erased [`Projection`] with `U` (the projection output type) erased, but `MD`
/// (the message descriptor) retained statically. This is used in the OQueue machinery to dispatch
/// to the projection and produce it's result into a [`RingBuffer`].
trait ErasedProjection<D: ElementDescriptor>: Send + Any {
    /// Call the projection and then produce the value into the provided ring buffer. The ring buffer
    /// must have a type matching the result of the projection (`U` below). Returns false if the value
    /// could not be produced into `ring_buffer`.
    fn call_into<'a>(&self, v: &'a D::Element<'a>, ring_buffer: &mut RingBuffer) -> bool;
}

impl<D: ElementDescriptor + 'static, U: Send + 'static> ErasedProjection<D> for Projection<D, U> {
    fn call_into<'a>(&self, v: &'a D::Element<'a>, ring_buffer: &mut RingBuffer) -> bool {
        if let Some(v) = self.call(v) {
            ring_buffer.try_produce(v).is_none()
        } else {
            true
        }
    }
}

/// A wrapper over [`RingBuffer`] which provides the information needed to perform produce and
/// observe operations without exposing the type of the observed value (`U`).
struct ObservationRingBuffer<D: ElementDescriptor> {
    // TODO: PERFORMANCE: Replace the dyn ref and optimize based on the known structure of
    // Projection. This should remove a level of pointer indirection.
    /// The projection to filter the message and place the result into the ring buffer.
    projection: Box<dyn ErasedProjection<D>>,
    /// Function to extract a value from the ring buffer with strong observer semantics and place it
    /// in the memory pointed to by `dest`. This indirection is needed since the type `U` in the
    /// ring buffer is not statically known.
    ///
    /// ## Safety
    ///
    /// `dest` must point to memory appropriate for the type `U` with which `ring_buffer` was
    /// constructed.
    try_strong_observe_into: unsafe fn(ring_buffer: &mut RingBuffer, dest: *mut ()) -> bool,
    /// Function to extract a value from the ring buffer and place it in the memory pointed to by
    /// `dest`. This indirection is needed since the type `U` in the ring buffer is not statically
    /// known.
    ///
    /// ## Safety
    ///
    /// `dest` must point to memory appropriate for the type `U` with which `ring_buffer` was
    /// constructed.
    weak_observe_into: unsafe fn(ring_buffer: &mut RingBuffer, Cursor, dest: *mut ()) -> bool,
    /// The actual ring buffer storing the data, or `None` once this observer has been revoked.
    ///
    /// A revoked observer no longer gates production and its next observe returns
    /// [`OQueueError::Revoked`](super::OQueueError::Revoked). Revoking frees the (potentially large)
    /// ring buffer so that an observer which is repeatedly revoked and reattached cannot grow memory
    /// without bound. The lighter-weight `projection` is retained so the slot can still report the
    /// revoked state and be converted to an inline observer.
    ring_buffer: Option<RingBuffer>,
    /// Whether this observer may be revoked (dropped) when its ring fills, instead of applying
    /// backpressure to producers. Set for userspace-facing observers where kernel liveness must
    /// not depend on the reader keeping up.
    revocable: bool,
}

impl<D: ElementDescriptor> ObservationRingBuffer<D> {
    /// True if this ring is full and blocks producers, i.e. it counts in `num_full_buffers`.
    fn blocks_producers(&self) -> bool {
        !self.revocable
            && self
                .ring_buffer
                .as_ref()
                .is_some_and(|rb| !rb.can_produce())
    }
}

impl<D: ElementDescriptor + 'static> ObservationRingBuffer<D> {
    /// Create a new ring buffer for a message descriptor `MD` and an observed type of `U`. This
    /// will be used to store values of type `U` for observation.
    fn new<U: Copy + Send + 'static>(
        projection: Projection<D, U>,
        len: usize,
    ) -> Result<Self, AllocError> {
        let ring_buffer = RingBuffer::new::<U>(len)?;

        unsafe fn try_strong_observe_into<U: Copy + Send + 'static>(
            r: &mut RingBuffer,
            d: *mut (),
        ) -> bool {
            // TODO: Use a real head_id when we share ring buffers.
            let head_id = 0;
            if let Some(v) = r.try_strong_observe::<U>(head_id) {
                // SAFETY: The safety requirements of ObservationRingBuffer::try_strong_observe_into
                // specify that d must be appropriate for a value of type U.
                unsafe {
                    (d as *mut U).write(v);
                }
                true
            } else {
                false
            }
        }

        unsafe fn weak_observe_into<U: Copy + Send + 'static>(
            r: &mut RingBuffer,
            c: Cursor,
            d: *mut (),
        ) -> bool {
            if let Some(v) = r.try_weak_observe::<U>(c) {
                // SAFETY: The safety requirements of ObservationRingBuffer::weak_observe_into
                // specify that d must be appropriate for a value of type U.
                unsafe {
                    (d as *mut U).write(v);
                }
                true
            } else {
                false
            }
        }

        Ok(ObservationRingBuffer {
            projection: Box::new(projection),
            try_strong_observe_into: try_strong_observe_into::<U>,
            weak_observe_into: weak_observe_into::<U>,
            ring_buffer: Some(ring_buffer),
            revocable: false,
        })
    }
}

/// A dyn-compatible trait to type erase `T` from [`OQueueImplementation<T>`]. The operations here
/// conceptually take the observed type `U` as a type parameter, but this is not possible in a
/// dyn-compatible trait.
///
/// TODO(arthurp): PERFORMANCE: These methods could be lifted out of the [`OQueueImplementation`]
/// and written directly on the untyped representation, since they are not actually going to involve
/// `T`. This would avoid an indirect function call and allow inlining. This would require using
/// `repr(C)` and direct manipulation of the representation.
pub(super) trait UntypedOQueueImplementation: Sync + Send + Any {
    /// Release any resources held by observer with the given ID. Using that `observer_id` again may
    /// produce UB.
    fn detach_observer(&self, observer_id: ObserverKey);

    /// Release any resources held by inline observer with the given key.
    fn detach_inline_strong_observer(&self, inline_observer_id: InlineObserverKey);

    fn can_strong_observe(&self, observer_id: ObserverKey) -> bool;

    /// Enqueue a waker for an observer into the wait queue. This is used to implement `Blocker` for
    /// `StrongObserver`.
    fn enqueue_observe_waker(&self, waker: &Arc<crate::sync::Waker>) -> WakerKey;

    /// Remove a waker for an observer from the wait queue. This is used to implement `Blocker` for
    /// `StrongObserver`.
    fn remove_observe_waker(&self, key: WakerKey);

    /// Copy the next value available to the specified observer into `dest` if it is available. This
    /// returns `Ok(true)` if the value was copied, `Ok(false)` if there was not value available
    /// yet, and an error if some other failure happened.
    ///
    /// ## Safety
    ///
    /// The caller must guarantee that:
    ///
    /// * `dest` points to memory which is of the correct size and alignment for a value of the type
    ///   with the provided `type_id`.
    /// * `type_id` matches the type of buffer created in `attach_strong_observer` when it returned
    ///   this `observer_id`.
    ///
    /// After this returns, `dest` will be initialed iff this returns `Ok(true)`.
    ///
    /// NOTE: `type_id` may not actually be used in release mode (which is why it must match the
    /// observer_id). However, in debug mode it may be checked to catch bugs in the handles.
    unsafe fn try_strong_observe_into(
        &self,
        observer_id: ObserverKey,
        type_id: TypeId,
        dest: *mut (),
    ) -> Result<bool, OQueueError>;

    /// A blocking version of [`UntypedOQueueInner::try_strong_observe_into`]. All the safety
    /// requirements on that apply here, except that this will never return `Ok` without filling
    /// `dest`, since it blocks waiting for a value.
    unsafe fn strong_observe_into(
        &self,
        observer_id: ObserverKey,
        type_id: TypeId,
        dest: *mut (),
    ) -> Result<(), OQueueError>;

    /// Copy the value at index `cursor` into `dest` if it is available. This returns `Ok(true)` if
    /// the value was copied, `Ok(false)` if there was not value available, and an error if some
    /// other failure happened.
    ///
    /// ## Safety
    ///
    /// The caller must guarantee that:
    ///
    /// * `dest` points to memory which is of the correct size and alignment for a value of the type
    ///   with the provided `type_id`.
    /// * `type_id` matches the type of buffer created in `attach_weak_observer` when it returned
    ///   this `observer_id`.
    ///
    /// After this returns, `dest` will be initialed iff this returns `Ok(true)`.
    ///
    /// NOTE: `type_id` may not actually be used in release mode (which is why it must match the
    /// observer_id). However, in debug mode it may be checked to catch bugs in the handles.
    unsafe fn weak_observe_into(
        &self,
        observer_id: ObserverKey,
        type_id: TypeId,
        cursor: Cursor,
        dest: *mut (),
    ) -> Result<bool, OQueueError>;

    /// Wait until new values are available for the specific observer.
    fn wait(&self, observer_id: ObserverKey, cursor: Cursor);

    /// Get the most recent cursor which will return a value.
    fn newest_cursor(&self, observer_id: ObserverKey) -> Cursor;

    /// Get the oldest cursor which will return a value.
    fn oldest_cursor(&self, observer_id: ObserverKey) -> Cursor;

    /// Register a hook to run where the OQueue wakes its waiters. This is used to implement
    /// [`WakeHook`].
    fn add_wake_hook(&self, event: WakeEvent, hook: Box<dyn Fn() + Send>) -> WakeHookKey;

    /// Unregister a hook added by [`Self::add_wake_hook`] for `event`.
    fn remove_wake_hook(&self, event: WakeEvent, key: WakeHookKey);
}

assert_obj_safe!(UntypedOQueueImplementation);

impl<D: ElementDescriptor + 'static> UntypedOQueueImplementation for OQueueImplementation<D> {
    fn detach_observer(&self, observer_id: ObserverKey) {
        let mut inner = self.inner.lock();
        let freed = inner
            .observer_ring_buffers
            .remove(observer_id)
            .is_some_and(|r| self.unfull(r.blocks_producers()));
        self.n_attached.fetch_sub(1, Ordering::Relaxed);
        drop(inner);
        if freed {
            self.wake_space_freed();
        }
    }

    fn detach_inline_strong_observer(&self, inline_observer_id: InlineObserverKey) {
        let mut inner = self.inner.lock();
        inner.inline_strong_observers.remove(inline_observer_id);
        self.n_attached.fetch_sub(1, Ordering::Relaxed);
    }

    unsafe fn try_strong_observe_into(
        &self,
        observer_id: ObserverKey,
        _type_id: TypeId,
        dest: *mut (),
    ) -> Result<bool, OQueueError> {
        let mut inner = self.inner.lock();
        let ObservationRingBuffer {
            try_strong_observe_into,
            ring_buffer,
            revocable,
            ..
        } = inner
            .observer_ring_buffers
            .get_mut(observer_id)
            .expect("should only be called with an id returned from new_observation_ring_buffer");

        // The observer was dropped because it fell behind and its buffer was freed; report the
        // stream as revoked.
        let Some(ring_buffer) = ring_buffer else {
            return super::RevokedSnafu.fail();
        };

        let was_full = !*revocable && !ring_buffer.can_produce();
        // SAFETY: weak_observe_into and ring_buffer where created together with the same type U.
        let ret = unsafe { try_strong_observe_into(ring_buffer, dest) };
        let freed = ret && self.unfull(was_full);
        drop(inner);
        if freed {
            self.wake_space_freed();
        }
        Ok(ret)
    }

    unsafe fn strong_observe_into(
        &self,
        observer_id: ObserverKey,
        _type_id: TypeId,
        dest: *mut (),
    ) -> Result<(), OQueueError> {
        self.observe_wait_queue.wait_until(|| {
            // SAFETY: The requirements of try_strong_observe_into are the same as this function.
            let r = unsafe { self.try_strong_observe_into(observer_id, _type_id, dest) };
            if let Ok(false) = r { None } else { Some(r) }
        })?;
        Ok(())
    }

    unsafe fn weak_observe_into(
        &self,
        observer_id: ObserverKey,
        _type_id: TypeId,
        cursor: Cursor,
        dest: *mut (),
    ) -> Result<bool, OQueueError> {
        let mut inner = self.inner.lock();
        let ObservationRingBuffer {
            weak_observe_into,
            ring_buffer,
            ..
        } = inner
            .observer_ring_buffers
            .get_mut(observer_id)
            .expect("should only be called with an id returned from new_observation_ring_buffer");
        // Weak observers are never revocable, so their ring buffer is never freed.
        let ring_buffer = ring_buffer
            .as_mut()
            .expect("weak observers are never revoked");
        // SAFETY: weak_observe_into and ring_buffer where created together with the same type U.
        Ok(unsafe { weak_observe_into(ring_buffer, cursor, dest) })
    }

    fn wait(&self, observer_id: ObserverKey, cursor: Cursor) {
        self.observe_wait_queue.wait_until(|| {
            if self.newest_cursor(observer_id) > cursor {
                Some(())
            } else {
                None
            }
        })
    }

    fn newest_cursor(&self, observer_id: ObserverKey) -> Cursor {
        let mut inner = self.inner.lock();
        let ObservationRingBuffer { ring_buffer, .. } = inner
            .observer_ring_buffers
            .get_mut(observer_id)
            .expect("should only be called with an id returned from new_observation_ring_buffer");
        // Weak observers are never revocable, so their ring buffer is never freed.
        ring_buffer
            .as_ref()
            .expect("weak observers are never revoked")
            .newest_cursor()
    }

    fn oldest_cursor(&self, observer_id: ObserverKey) -> Cursor {
        let mut inner = self.inner.lock();
        let ObservationRingBuffer { ring_buffer, .. } = inner
            .observer_ring_buffers
            .get_mut(observer_id)
            .expect("should only be called with an id returned from new_observation_ring_buffer");
        // Weak observers are never revocable, so their ring buffer is never freed.
        ring_buffer
            .as_ref()
            .expect("weak observers are never revoked")
            .oldest_cursor()
    }

    fn can_strong_observe(&self, observer_id: ObserverKey) -> bool {
        let mut inner = self.inner.lock();
        let ObservationRingBuffer { ring_buffer, .. } = inner
            .observer_ring_buffers
            .get_mut(observer_id)
            .expect("should only be called with an id returned from new_observation_ring_buffer");
        let head_id = 0;
        // A revoked observer has no buffer; report it as ready so a blocked observer wakes and
        // observes the revoked state (an `Err`) rather than blocking forever.
        ring_buffer
            .as_ref()
            .is_none_or(|rb| rb.can_get_for_head(head_id))
    }

    fn enqueue_observe_waker(&self, waker: &Arc<crate::sync::Waker>) -> WakerKey {
        self.observe_wait_queue.enqueue(waker.clone())
    }

    fn remove_observe_waker(&self, key: WakerKey) {
        self.observe_wait_queue.remove(key);
    }

    fn add_wake_hook(&self, event: WakeEvent, hook: Box<dyn Fn() + Send>) -> WakeHookKey {
        self.wake_hooks.lock().for_event(event).insert(hook)
    }

    fn remove_wake_hook(&self, event: WakeEvent, key: WakeHookKey) {
        self.wake_hooks.lock().for_event(event).remove(key);
    }
}

#[cfg(ktest)]
mod test {
    use super::*;
    use crate::prelude::*;

    /// Producing takes `last_consumer`, and some OQueues are produced from IRQ context (e.g.
    /// `scheduler.events` wakeups from a block I/O completion). If the lock left IRQs enabled, a
    /// handler producing to the same OQueue could interrupt a holder and spin on it forever.
    #[ktest]
    fn last_consumer_lock_disables_local_irqs() {
        let queue = OQueueImplementation::<LifetimelessElementDescriptor<u32>>::new(4, true, None);
        assert!(crate::arch::irq::is_local_enabled());

        let guard = queue.last_consumer.lock();
        assert!(!crate::arch::irq::is_local_enabled());
        drop(guard);

        assert!(crate::arch::irq::is_local_enabled());
    }
}
