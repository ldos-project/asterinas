// SPDX-License-Identifier: MPL-2.0

//! Projection-backed ring buffers with independently positioned buffered and inline readers.

use alloc::{alloc::AllocError, boxed::Box};
use core::any::Any;

use slotmap::{SlotMap, new_key_type};

use crate::orpc::oqueue::{
    Cursor, ElementDescriptor, Projection, single_thread_ring_buffer::RingBuffer,
};

new_key_type! {
    pub(super) struct ReaderKey;
}

pub(super) enum ReaderMode {
    Strong,
    RevocableStrong,
    Weak,
}

pub(super) enum ReadPosition {
    Next,
    At(Cursor),
}

/// A boxed typed callback, downcast once when attaching it to a ring buffer.
/// The callback's input type `U` is erased until it reaches that ring buffer.
pub(in crate::orpc::oqueue) type ErasedHandler = Box<dyn Any + Send>;

/// A projection-backed sequence of observations and the readers attached to it.
///
/// Each buffer evaluates one projection and retains its results for buffered readers.
/// Strong readers have independent heads; weak readers access
/// retained results by cursor. Inline readers receive results directly without a ring head.
/// The projection's output type `U` is erased, while its input descriptor remains `D`.
pub(super) trait ObservationRingBuffer<D: ElementDescriptor>: Send {
    /// Attaches a reader with the requested mode.
    fn attach_reader(&mut self, mode: ReaderMode) -> Result<ReaderKey, AllocError>;

    /// Returns whether the reader is still attached.
    fn contains_reader(&self, reader: ReaderKey) -> bool;

    /// Detaches a reader, returning whether none remain.
    fn detach_reader(&mut self, reader: ReaderKey) -> bool;

    /// Returns whether a full, non-revocable reader blocks production.
    fn blocks_production(&self) -> bool;

    /// Removes full revocable readers, returning how many were removed.
    fn revoke_full_readers(&mut self) -> usize;

    /// Returns whether any readers remain.
    fn has_readers(&self) -> bool;

    /// Runs the projection and produces any result to attached readers.
    fn produce<'a>(&mut self, value: &'a D::Element<'a>);

    /// Returns whether a strong reader has an observation.
    fn can_get(&self, reader: ReaderKey) -> bool;

    /// Returns the oldest and newest retained cursors.
    fn cursor_bounds(&self) -> (Cursor, Cursor);

    /// Writes an observation iff this returns `true`.
    ///
    /// # Safety
    /// `dest` must point to aligned, writable storage for this ring buffer's output type.
    unsafe fn read_into(
        &mut self,
        reader: ReaderKey,
        position: ReadPosition,
        dest: *mut (),
    ) -> bool;

    /// Drains this reader and switches it to inline observation, preserving other readers.
    fn make_inline(&mut self, reader: ReaderKey, handler: ErasedHandler);
}

pub(super) struct TypedObservationRingBuffer<D: ElementDescriptor, U> {
    projection: Projection<D, U>,
    ring: Option<RingBuffer<U>>,
    len: usize,
    readers: SlotMap<ReaderKey, Reader<U>>,
}

enum Reader<U> {
    Strong { head: usize, revocable: bool },
    Weak,
    Inline(Box<dyn Fn(&U) + Send>),
}

impl<D: ElementDescriptor, U: Copy + Send + 'static> TypedObservationRingBuffer<D, U> {
    pub(super) fn new(projection: Projection<D, U>, len: usize) -> Self {
        Self {
            projection,
            ring: None,
            len,
            readers: SlotMap::with_key(),
        }
    }

    fn release_unused_ring(&mut self) {
        if !self
            .readers
            .values()
            .any(|r| matches!(r, Reader::Strong { .. } | Reader::Weak))
        {
            self.ring = None;
        }
    }
}

impl<D: ElementDescriptor, U: Copy + Send + 'static> ObservationRingBuffer<D>
    for TypedObservationRingBuffer<D, U>
{
    fn attach_reader(&mut self, mode: ReaderMode) -> Result<ReaderKey, AllocError> {
        if self.ring.is_none() {
            self.ring = Some(RingBuffer::new(self.len)?);
        }
        let reader = match mode {
            ReaderMode::Weak => Reader::Weak,
            _ => Reader::Strong {
                head: self.ring.as_mut().unwrap().new_strong_reader(),
                revocable: matches!(mode, ReaderMode::RevocableStrong),
            },
        };
        Ok(self.readers.insert(reader))
    }

    fn contains_reader(&self, reader: ReaderKey) -> bool {
        self.readers.contains_key(reader)
    }

    fn detach_reader(&mut self, reader: ReaderKey) -> bool {
        if let Some(Reader::Strong { head, .. }) = self.readers.remove(reader) {
            self.ring.as_mut().unwrap().remove_strong_reader(head);
        }
        self.release_unused_ring();
        self.readers.is_empty()
    }

    fn blocks_production(&self) -> bool {
        self.readers.values().any(|reader| match reader {
            Reader::Strong {
                head,
                revocable: false,
            } => self.ring.as_ref().unwrap().is_head_full(*head),
            _ => false,
        })
    }

    fn revoke_full_readers(&mut self) -> usize {
        let Some(ring) = &mut self.ring else {
            return 0;
        };
        let before = self.readers.len();
        self.readers.retain(|_, reader| {
            if let Reader::Strong {
                head,
                revocable: true,
            } = reader
                && ring.is_head_full(*head)
            {
                ring.remove_strong_reader(*head);
                return false;
            }
            true
        });
        let revoked = before - self.readers.len();
        if revoked != 0 {
            self.release_unused_ring();
        }
        revoked
    }

    fn has_readers(&self) -> bool {
        !self.readers.is_empty()
    }

    fn produce<'a>(&mut self, value: &'a D::Element<'a>) {
        if let Some(value) = self.projection.call(value) {
            if let Some(ring) = &mut self.ring {
                let rejected = ring.try_produce(value);
                debug_assert!(rejected.is_none());
            }
            for reader in self.readers.values() {
                if let Reader::Inline(handler) = reader {
                    handler(&value);
                }
            }
        }
    }

    fn can_get(&self, reader: ReaderKey) -> bool {
        match self.readers[reader] {
            Reader::Strong { head, .. } => self.ring.as_ref().unwrap().can_get_for_head(head),
            _ => unreachable!("only buffered strong observers have readiness checks"),
        }
    }

    fn cursor_bounds(&self) -> (Cursor, Cursor) {
        let ring = self
            .ring
            .as_ref()
            .expect("weak observers retain their ring");
        (ring.oldest_cursor(), ring.newest_cursor())
    }

    unsafe fn read_into(
        &mut self,
        reader: ReaderKey,
        position: ReadPosition,
        dest: *mut (),
    ) -> bool {
        let ring = self
            .ring
            .as_mut()
            .expect("buffered observers retain their ring");
        let value = match (&self.readers[reader], position) {
            (Reader::Strong { head, .. }, ReadPosition::Next) => ring.try_strong_observe(*head),
            (Reader::Weak, ReadPosition::At(cursor)) => ring.try_weak_observe(cursor),
            _ => unreachable!("read position must match observer kind"),
        };
        if let Some(value) = value {
            // SAFETY: The caller supplies storage for this ring buffer's U.
            unsafe { dest.cast::<U>().write(value) };
            true
        } else {
            false
        }
    }

    fn make_inline(&mut self, reader: ReaderKey, handler: ErasedHandler) {
        let handler = *handler
            .downcast::<Box<dyn Fn(&U) + Send>>()
            .expect("inline callback must match the ring buffer's output type");
        let Reader::Strong { head, .. } = self.readers[reader] else {
            unreachable!("only buffered strong observers can become inline");
        };
        let ring = self.ring.as_mut().unwrap();
        while let Some(value) = ring.try_strong_observe(head) {
            handler(&value);
        }
        ring.remove_strong_reader(head);
        self.readers[reader] = Reader::Inline(handler);
        self.release_unused_ring();
    }
}
