// SPDX-License-Identifier: MPL-2.0

//! Summaries updated inline as elements are produced to an OQueue.

mod count;
mod stats;

pub use count::CountSummarizer;
pub use stats::StatsSummarizer;

/// A summary of elements produced to an OQueue. The specific type should provide accessors for the
/// summaries themselves. This trait is used by the OQueue to update the summary as elements are
/// produced.
///
/// This is attached to an OQueue using [`StrongObserver::summarize`].
pub trait Summarizer<T>: Send + Sync + 'static {
    /// Updates the summary with a new element.
    ///
    /// This runs in the producer's context with the queue locked and local interrupts disabled. It
    /// must be fast and must not block or reenter the queue.
    fn update(&self, value: &T);
}
