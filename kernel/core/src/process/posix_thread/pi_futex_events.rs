// SPDX-License-Identifier: MPL-2.0

//! The `futex.pi.events` OQueue, which reports how threads contend on PI futexes.
//!
//! Together with `scheduler.events`, this lets a policy see who waits on whom. Every event carries
//! an optional snapshot of the current owner and its scheduling policy. `Block` details name the
//! waiter and its policy, while `WaitEnd` and `Handoff` details report how long the wait lasted
//! and who the lock went to.
//!
//! Event delivery never waits for observers. If a strong observer's ring is
//! full, the event is dropped. The queue is exported at `/oqueues/futex/pi/events`.

use ostd::orpc::oqueue::Projectable;
use serde::Serialize;

use crate::{
    prelude::*,
    process::Pid,
    sched::SchedPolicyView,
    thread::{Thread, Tid},
    time::clocks::MonotonicClock,
};

/// An event on a PI futex.
#[derive(Clone, Copy, Debug, Serialize, Projectable)]
pub(crate) struct PiFutexEvent {
    /// The monotonic time of the event, in nanoseconds.
    pub time_ns: u64,
    /// The process whose address space holds the futex.
    pub pid: Pid,
    /// The user-space address of the futex word.
    pub futex_addr: u64,
    /// The current owner sampled while preparing the event, not the original blocking owner.
    ///
    /// `None` means the futex is unowned or a consistent owner snapshot was unavailable (for
    /// example, the word was unmapped, the owner exited, or ownership changed during sampling).
    /// Ownership and policy can change again before the event is published or observed.
    pub owner: Option<PiFutexOwner>,
    pub details: PiFutexEventDetails,
}

/// A snapshot of a PI futex owner's identity and scheduling policy.
#[derive(Clone, Copy, Debug, Serialize, Projectable)]
pub(crate) struct PiFutexOwner {
    pub tid: Tid,
    pub policy: SchedPolicyView,
}

/// The details specific to a PI futex event.
#[derive(Clone, Copy, Debug, Serialize, Projectable)]
pub(crate) enum PiFutexEventDetails {
    /// `waiter` started to wait for the futex.
    Block {
        waiter: Tid,
        waiter_policy: SchedPolicyView,
    },
    /// `waiter` stopped waiting after `waited_ns` nanoseconds.
    WaitEnd {
        waiter: Tid,
        waited_ns: u64,
        outcome: PiWaitOutcome,
    },
    /// `from` released the futex directly to the waiter `to`, leaving `waiters_left` other
    /// threads waiting.
    Handoff {
        from: Tid,
        to: Tid,
        waiters_left: u32,
    },
}

/// Why a PI futex waiter stopped waiting.
#[derive(Clone, Copy, Debug, Serialize, Projectable)]
pub(crate) enum PiWaitOutcome {
    /// The waiter was handed the lock.
    Acquired,
    /// The waiter was woken without the lock (e.g., the owner died) and will try again.
    Retry,
    TimedOut,
    Interrupted,
}

impl PiFutexEvent {
    pub(crate) fn new(
        futex_addr: Vaddr,
        owner: Option<PiFutexOwner>,
        details: PiFutexEventDetails,
    ) -> Self {
        Self {
            time_ns: now_ns(),
            pid: current!().pid(),
            futex_addr: futex_addr as u64,
            owner,
            details,
        }
    }
}

/// Returns the current monotonic time in nanoseconds.
pub(crate) fn now_ns() -> u64 {
    MonotonicClock::get().read_time().as_nanos() as u64
}

pub(crate) fn policy_of(thread: &Thread) -> SchedPolicyView {
    thread.sched_attr().policy().into()
}

// TODO: This module follows the pattern used for `scheduler.events` and `lockprio.decisions`: a
// `Once` holding the producer, an `init` that creates and registers the OQueue, a `produce`
// wrapper, and a no-op copy of both for `baseline_asterinas`. Factor this into a general
// structure, perhaps with utilities to create it, and use it consistently instead of repeating it.
#[cfg(not(baseline_asterinas))]
mod imp {
    use ostd::{
        orpc::oqueue::{GenericOQueueRef, OQueue as _, OQueueBase as _, RefProducer, registry},
        path,
    };
    use spin::Once;

    use super::PiFutexEvent;

    static PRODUCER: Once<RefProducer<PiFutexEvent>> = Once::new();

    pub(crate) fn init() {
        PRODUCER.call_once(|| {
            let path = path!(futex.pi.events);
            let oqueue = GenericOQueueRef::new(1024, path.clone());
            registry::register(&path, &oqueue.as_any_oqueue());
            oqueue
                .attach_ref_producer()
                .expect("a new OQueue always allows a ref producer")
        });
    }

    pub(crate) fn produce(event: impl FnOnce() -> PiFutexEvent) {
        if let Some(producer) = PRODUCER.get() {
            // A slow observer must not block a thread holding a futex bucket lock.
            // TODO(aneesh): use either revocable observers or only allow weak observers
            let _ = producer.try_produce_ref(&event());
        }
    }
}

#[cfg(baseline_asterinas)]
mod imp {
    use super::PiFutexEvent;

    pub(crate) fn init() {}

    pub(crate) fn produce(_event: impl FnOnce() -> PiFutexEvent) {}
}

pub(crate) use imp::{init, produce};

#[cfg(ktest)]
mod tests;
