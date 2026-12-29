use std::ops::RangeInclusive;

use super::split_worker::EntryStream;
use crate::archive::{Archive, Entry};
use crate::processors::usable_real_cores;
use crate::resume::{PieceLimits, has_block_headers_throughout};

const LONGEST_OUTPUT_PER_EXPECTED: usize = 4;

#[derive(Clone, Debug)]
pub(super) struct StreamSplitting {
    pub(super) fewest_threads: usize,
    pub(super) fewest_threads_on_real_cores: usize,
    pub(super) smallest_stream_bytes: u64,
    pub(super) output_per_compressed_percent: RangeInclusive<u64>,
    pub(super) piece_output_bytes: u64,
    pub(super) compressed_piece_bytes: RangeInclusive<u64>,
    pub(super) needs_frequent_headers: bool,
}

impl Default for StreamSplitting {
    fn default() -> Self {
        Self {
            fewest_threads: 6,
            fewest_threads_on_real_cores: 4,
            smallest_stream_bytes: 16 << 20,
            output_per_compressed_percent: 125..=1_600,
            piece_output_bytes: 768 << 10,
            compressed_piece_bytes: 64 << 10..=1 << 20,
            needs_frequent_headers: true,
        }
    }
}

impl StreamSplitting {
    #[cfg(any(test, fuzzing))]
    pub(super) fn even_tiny_streams(piece_output_bytes: u64) -> Self {
        Self {
            fewest_threads: 1,
            fewest_threads_on_real_cores: 1,
            smallest_stream_bytes: 0,
            output_per_compressed_percent: 0..=u64::MAX,
            piece_output_bytes,
            compressed_piece_bytes: 1..=1 << 20,
            needs_frequent_headers: false,
        }
    }

    pub(super) fn suits(&self, archive: &Archive<'_>, entry: &Entry, threads: usize) -> bool {
        self.has_enough_threads(threads, usable_real_cores)
            && entry.compressed_size() >= self.smallest_stream_bytes.max(1)
            && self
                .output_per_compressed_percent
                .contains(&output_per_compressed_percent(entry))
            && (!self.needs_frequent_headers
                || EntryStream::open(&archive.view(), entry)
                    .is_ok_and(|stream| has_block_headers_throughout(&stream)))
    }

    fn has_enough_threads(
        &self,
        threads: usize,
        real_cores: impl FnOnce() -> Option<usize>,
    ) -> bool {
        threads >= self.fewest_threads
            || threads >= self.fewest_threads_on_real_cores
                && real_cores().is_some_and(|cores| cores >= self.fewest_threads_on_real_cores)
    }

    pub(super) fn compressed_piece_len(&self, entry: &Entry) -> u64 {
        let percent = output_per_compressed_percent(entry).max(1);
        (self.piece_output_bytes * 100 / percent).clamp(
            *self.compressed_piece_bytes.start(),
            *self.compressed_piece_bytes.end(),
        )
    }

    pub(super) fn limits(&self, entry: &Entry) -> PieceLimits {
        let output_len =
            self.compressed_piece_len(entry) * output_per_compressed_percent(entry) / 100;
        let expected_output = output_len as usize * 5 / 4;
        PieceLimits {
            expected_output,
            longest_output: expected_output * LONGEST_OUTPUT_PER_EXPECTED,
        }
    }
}

fn output_per_compressed_percent(entry: &Entry) -> u64 {
    entry.size().saturating_mul(100) / entry.compressed_size().max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn splits_with(threads: usize, real_cores: Option<usize>) -> bool {
        StreamSplitting::default().has_enough_threads(threads, || real_cores)
    }

    #[test]
    fn four_threads_split_a_stream_only_on_four_real_cores() {
        assert!(splits_with(4, Some(4)));
        assert!(!splits_with(4, Some(2)));
        assert!(!splits_with(4, None));
        assert!(!splits_with(3, Some(8)));
    }

    #[test]
    fn six_threads_split_a_stream_on_any_cores() {
        assert!(splits_with(6, Some(3)));
        assert!(splits_with(6, None));
    }
}
