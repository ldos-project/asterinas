// SPDX-License-Identifier: MPL-2.0

//! Regression-test support for OQFS metadata and the `produce`, `consume`, `strong_observe`,
//! and `weak_observe` file operations.
//!
//! When enabled via the `oqfs_test.enable` kernel command-line flag, this module registers four
//! OQueues under the `oqfs_test` OQFS subtree and spawns a single kernel thread. That thread blocks
//! on the `trigger` queue and, each time userspace writes to `trigger/produce`, produces the batch
//! `0..BATCH` into the `observe` queue, which userspace reads through `strong_observe` or
//! `weak_observe`. The `userspace_produce_consume` queue is produced and consumed entirely in
//! userspace; the kernel only keeps it alive. The `metadata` queue supplies a projected schema.
//!
//! The userspace drivers under `test/initramfs/src/regression/oqfs/` drive the queues through the
//! `/oqueues/oqfs_test/...` filesystem and verify the values they observe.

use core::sync::atomic::{AtomicBool, Ordering};

use ostd::{
    orpc::oqueue::{
        ConsumableOQueue, ConsumableOQueueRef, Consumer, DefaultProjection, Element, OQueueBuilder,
        OQueueRef, Projectable, ValueProducer, projectable,
    },
    path,
};

use crate::thread::kernel_thread::ThreadOptions;

/// Master switch (`oqfs_test.enable`); the module is inert unless set.
static ENABLE: AtomicBool = AtomicBool::new(false);
aster_cmdline::define_flag_param!("oqfs_test.enable", ENABLE);

/// Number of values produced into the observe queue per trigger.
const BATCH: u32 = 16;

/// Capacity of the `userspace_produce_consume` and `observe` queues.
const CAPACITY: usize = 64;

/// A message exported through its default projection.
#[derive(Element, DefaultProjection)]
pub(super) struct MetadataMessage {
    /// The result carried by the message.
    result: MetadataResult,
}

/// A result reachable from the exported message.
#[derive(Clone, Copy, Projectable, serde::Serialize)]
enum MetadataValue {
    /// A reading with a numeric value.
    #[expect(
        dead_code,
        reason = "described by the metadata test without producing a message"
    )]
    Reading {
        /// The measured value.
        value: u32,
    },
}

/// An alias for the result type.
#[projectable]
type MetadataResult = MetadataValue;

/// The prepared OQFS test endpoints.
struct OqfsTest {
    /// Strong handle keeping the `userspace_produce_consume` queue alive; it is produced and consumed entirely in
    /// userspace and never read by the kernel.
    #[expect(
        dead_code,
        reason = "held only to keep the userspace_produce_consume OQueue (and its OQFS export) alive"
    )]
    userspace_produce_consume: ConsumableOQueueRef<u32>,
    observe_producer: ValueProducer<u32>,
    trigger_consumer: Consumer<u32>,
    #[expect(
        dead_code,
        reason = "held only to keep the projected OQueue export alive"
    )]
    metadata: OQueueRef<MetadataMessage>,
}

impl OqfsTest {
    /// Creates and exports the OQueues on the `oqfs_test` OQFS subtree, or returns `None`
    /// if `oqfs_test.enable` is not set.
    fn prepare() -> Option<Self> {
        if !ENABLE.load(Ordering::Relaxed) {
            return None;
        }

        // The `userspace_produce_consume` queue is produced and consumed entirely in userspace; the kernel keeps only
        // the strong reference so the queue (and its OQFS export) stays alive.
        let userspace_produce_consume = OQueueBuilder::new()
            .default_buffer_length(CAPACITY)
            .path(path!(oqfs_test.userspace_produce_consume))
            .userspace_producible()
            .build::<u32>();

        // The `observe` queue is observable: the kernel produces into it and userspace reads it
        // through `strong_observe` or `weak_observe`.
        let observe = OQueueBuilder::new()
            .default_buffer_length(CAPACITY)
            .path(path!(oqfs_test.observe))
            .allow_consumers()
            .build::<u32>();
        let observe_producer = observe
            .attach_value_producer()
            .expect("the oqfs_test observe OQueue always allows a value producer");

        // The `trigger` queue is produced by userspace and consumed by the test thread.
        let trigger = OQueueBuilder::new()
            .default_buffer_length(4)
            .path(path!(oqfs_test.trigger))
            .userspace_producible()
            .build::<u32>();
        let trigger_consumer = trigger
            .attach_consumer()
            .expect("the oqfs_test trigger OQueue always allows attaching its consumer");

        let metadata_path = path!(oqfs_test.metadata);
        let metadata: OQueueRef<MetadataMessage> =
            OQueueBuilder::new().path(metadata_path.clone()).build();

        Some(Self {
            userspace_produce_consume,
            observe_producer,
            trigger_consumer,
            metadata,
        })
    }

    /// The test thread body: block on the trigger queue and produce the batch on each trigger.
    fn run(self) {
        loop {
            // Block (without spinning) until userspace writes to the trigger queue.
            let _ = self.trigger_consumer.consume();
            // Produce the batch that userspace observes through strong/weak observation.
            for value in 0..BATCH {
                self.observe_producer.produce(value);
            }
        }
    }
}

/// Starts the OQFS test endpoints on their own kernel thread.
pub(crate) fn init_after_init_process() {
    let Some(test) = OqfsTest::prepare() else {
        return;
    };
    ThreadOptions::new(move || test.run()).spawn();
}
