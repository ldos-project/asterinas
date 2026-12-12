// SPDX-License-Identifier: MPL-2.0

use core::sync::atomic::{AtomicUsize, Ordering};

use crate::orpc::oqueue::Summarizer;

/// A count of elements published.
#[derive(Default)]
pub struct CountSummarizer {
    count: AtomicUsize,
}

impl<T> Summarizer<T> for CountSummarizer {
    fn update(&self, _value: &T) {
        self.count.fetch_add(1, Ordering::Relaxed);
    }
}

impl CountSummarizer {
    /// Creates a counter starting at zero.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the number of observed elements, wrapping on overflow.
    pub fn get(&self) -> usize {
        self.count.load(Ordering::Relaxed)
    }
}

#[cfg(ktest)]
mod test {
    use super::*;
    use crate::{
        orpc::oqueue::{OQueue, OQueueBase, OQueueBuilder, OQueueRef, Projection},
        prelude::*,
    };

    #[ktest]
    fn count_tracks_publications_while_attached() {
        let queue: OQueueRef<[usize]> = OQueueBuilder::new().anonymous().build_unprojectable();
        let producer = queue.attach_ref_producer().unwrap();
        producer.produce_ref(&[1, 2]);

        let observer = queue
            .attach_strong_observer(Projection::new(|_| ()))
            .unwrap()
            .summarize(CountSummarizer::new())
            .unwrap();
        assert_eq!(observer.summarizer().get(), 0);
        producer.produce_ref(&[]);
        producer.produce_ref(&[1, 2, 3]);
        assert_eq!(observer.summarizer().get(), 2);

        drop(observer);
        assert!(!producer.has_observers());
    }
}
