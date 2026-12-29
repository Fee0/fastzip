use std::sync::OnceLock;

use super::header::{LONGEST_HEADER_BYTES, first_block_header};
use super::{BitPosition, CompressedStream, READ_LEN};

const MOST_PIECES_SEARCHED_AHEAD: usize = 4;
const HEADER_SAMPLES: u64 = 4;
const MOST_SAMPLES_WITHOUT_HEADER: usize = 2;
const HEADER_SAMPLE_LEN: usize = 64 << 10;

pub(super) enum NearestStart {
    At(usize, BitPosition),
    NoneUntilStreamEnd,
    TooFarAway,
}

pub(crate) fn has_block_headers_throughout(stream: &impl CompressedStream) -> bool {
    let mut buffer = Vec::new();
    let mut has_header_at = |sample: u64| {
        let start = stream.len() / (HEADER_SAMPLES + 1) * (sample + 1);
        stream
            .read_up_to(start, HEADER_SAMPLE_LEN, &mut buffer)
            .is_ok_and(|bytes| {
                let searched = bytes.len().saturating_sub(LONGEST_HEADER_BYTES);
                first_block_header(bytes, 0..searched * 8).is_some()
            })
    };
    let misses_until_clear = (0..HEADER_SAMPLES)
        .filter(|&sample| !has_header_at(sample))
        .take(MOST_SAMPLES_WITHOUT_HEADER + 1)
        .count();
    misses_until_clear <= MOST_SAMPLES_WITHOUT_HEADER
}

pub(crate) struct PieceStarts {
    compressed_piece_len: u64,
    found: Vec<OnceLock<Option<BitPosition>>>,
}

impl PieceStarts {
    pub(crate) fn new(stream_len: u64, compressed_piece_len: u64) -> Self {
        let count = stream_len.div_ceil(compressed_piece_len) as usize;
        Self {
            compressed_piece_len,
            found: (0..count).map(|_| OnceLock::new()).collect(),
        }
    }

    pub(crate) fn count(&self) -> usize {
        self.found.len()
    }

    pub(crate) fn of(&self, piece: usize, stream: &impl CompressedStream) -> Option<BitPosition> {
        *self.found.get(piece)?.get_or_init(|| {
            if piece == 0 {
                Some(BitPosition::default())
            } else {
                self.search(piece as u64, stream)
            }
        })
    }

    pub(crate) fn end_of(&self, piece: usize, stream: &impl CompressedStream) -> u64 {
        ((piece as u64 + 1) * self.compressed_piece_len).min(stream.len())
    }

    pub(super) fn nearest_after(
        &self,
        piece: usize,
        stream: &impl CompressedStream,
    ) -> NearestStart {
        let later = piece + 1..self.count().min(piece + 1 + MOST_PIECES_SEARCHED_AHEAD);
        let reaches_end = later.end == self.count();
        match later
            .filter_map(|later| Some((later, self.of(later, stream)?)))
            .next()
        {
            Some((later, start)) => NearestStart::At(later, start),
            None if reaches_end => NearestStart::NoneUntilStreamEnd,
            None => NearestStart::TooFarAway,
        }
    }

    fn search(&self, piece: u64, stream: &impl CompressedStream) -> Option<BitPosition> {
        let mut at = piece * self.compressed_piece_len;
        let end = (at + self.compressed_piece_len).min(stream.len());
        let mut buffer = Vec::new();
        while at < end {
            let searched = (end - at).min(READ_LEN as u64) as usize;
            let bytes = stream
                .read_up_to(at, searched + LONGEST_HEADER_BYTES, &mut buffer)
                .ok()?;
            if let Some(bit) = first_block_header(bytes, 0..searched * 8) {
                return Some(BitPosition(at * 8 + bit as u64));
            }
            at += searched as u64;
        }
        None
    }
}
