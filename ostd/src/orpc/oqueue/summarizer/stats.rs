// SPDX-License-Identifier: MPL-2.0

use core::marker::PhantomData;

use crate::{
    orpc::oqueue::Summarizer,
    sync::{LocalIrqDisabled, SpinLock},
};

/// The mean and population variance of values extracted from published elements.
///
/// Due to numerical overflow, very large values (for example, a ns timestamp) can cause the summary
/// to fail and return `None`.
pub struct StatsSummarizer<T: Into<usize>> {
    totals: SpinLock<Option<Totals>, LocalIrqDisabled>,
    _phantom: PhantomData<fn(T) -> T>,
}

// TODO: If stat overflow becomes an issue, accumulate deviations from a fixed offset (e.g., the
// first sample) instead of raw values, so large-magnitude samples do not overflow `sum_of_squares`.
// See https://en.wikipedia.org/wiki/Algorithms_for_calculating_variance#Computing_shifted_data

#[derive(Clone, Copy, Default)]
struct Totals {
    count: usize,
    sum: u128,
    sum_of_squares: u128,
}

impl Totals {
    fn update(self, value: usize) -> Option<Self> {
        let value = value as u128;
        Some(Self {
            count: self.count.checked_add(1)?,
            // The sum of at most usize::MAX usize values fits in u128.
            sum: self.sum + value,
            sum_of_squares: self.sum_of_squares.checked_add(value * value)?,
        })
    }

    fn variance_numerator(self) -> Option<u128> {
        // Var(X) = (n * sum(x²) - sum(x)²) / n². Delay division to preserve fractions.
        let scaled_squares = (self.count as u128).checked_mul(self.sum_of_squares)?;
        Some(scaled_squares - self.sum * self.sum)
    }
}

impl<T: Copy + Into<usize> + 'static> Summarizer<T> for StatsSummarizer<T> {
    fn update(&self, value: &T) {
        let mut totals = self.totals.lock();
        *totals = totals.and_then(|totals| totals.update((*value).into()));
    }
}

impl<T: Into<usize>> StatsSummarizer<T> {
    /// Creates an empty summary using `value_fn` to extract one sample per element.
    pub fn new() -> Self {
        Self {
            totals: SpinLock::new(Some(Totals::default())),
            _phantom: PhantomData,
        }
    }

    /// Returns the mean and population variance from the same snapshot.
    ///
    /// Returns `None` before the first sample, if the count exceeds `usize::MAX`, or if the
    /// count times the sum of squared samples exceeds `u128::MAX`.
    pub fn get_float(&self) -> Option<(f32, f32)> {
        let totals = (*self.totals.lock()).filter(|totals| totals.count != 0)?;
        let count = totals.count as f64;
        let variance = totals.variance_numerator()? as f64 / (count * count);
        Some(((totals.sum as f64 / count) as f32, variance as f32))
    }

    /// Returns the mean and population variance, each rounded down.
    ///
    /// Returns `None` under the same conditions as [`Self::get_float`] or if the variance
    /// exceeds the integer result range after rounding.
    pub fn get_usize(&self) -> Option<(usize, usize)> {
        let totals = (*self.totals.lock()).filter(|totals| totals.count != 0)?;
        let count = totals.count as u128;
        let variance = totals.variance_numerator()? / (count * count);
        Some(((totals.sum / count) as usize, variance.try_into().ok()?))
    }
}

impl<T: Into<usize>> Default for StatsSummarizer<T> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(ktest)]
mod test {
    use super::*;
    use crate::{
        orpc::oqueue::{Element, OQueue, OQueueBase, OQueueBuilder, OQueueRef, Projection},
        prelude::*,
    };

    #[ktest]
    fn stats_track_projected_values() {
        #[derive(Element)]
        struct Sample<'a> {
            bytes: &'a [u8],
        }

        let queue: OQueueRef<Sample> = OQueueBuilder::new().anonymous().build_unprojectable();
        let observer = queue
            .attach_strong_observer(Projection::new(|sample: &Sample| sample.bytes.len()))
            .unwrap()
            .summarize(StatsSummarizer::new())
            .unwrap();
        let stats = observer.summarizer();
        assert_eq!(stats.get_usize(), None);
        assert_eq!(stats.get_float(), None);

        let bytes = [0; 4];
        queue.produce_ref(&Sample { bytes: &bytes[..1] }).unwrap();
        queue.produce_ref(&Sample { bytes: &bytes }).unwrap();
        assert_eq!(stats.get_float(), Some((2.5, 2.25)));
        assert_eq!(stats.get_usize(), Some((2, 2)));
    }

    #[ktest]
    fn stats_handle_large_samples() {
        let queue: OQueueRef<usize> = OQueueBuilder::new().anonymous().build();
        let observer = queue
            .attach_strong_observer(Projection::identity())
            .unwrap()
            .summarize(StatsSummarizer::new())
            .unwrap();
        let stats = observer.summarizer();
        queue.produce_ref(&usize::MAX).unwrap();
        assert_eq!(stats.get_usize(), Some((usize::MAX, 0)));
        queue.produce_ref(&usize::MAX).unwrap();
        assert_eq!(stats.get_usize(), None);
        assert_eq!(stats.get_float(), None);
    }
}
