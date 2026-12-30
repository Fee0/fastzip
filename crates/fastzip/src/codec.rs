#[cfg(test)]
pub(crate) mod contract;
mod incompressible;
mod sirocco;
mod stored;
mod zmash;

use std::num::NonZeroU8;

pub(crate) const HISTORY_LEN: usize = 32 << 10;

pub(crate) use incompressible::{IncompressibleProbe, SAMPLE_LEN_BYTES};

pub(crate) type DefaultCompressor = zmash::ZmashCompressor;
pub(crate) type DefaultDecompressor = sirocco::SiroccoDecompressor;
pub(crate) type DefaultStreamDecoder = sirocco::SiroccoStreamDecoder;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BlockPosition {
    Inner,
    Last,
}

impl BlockPosition {
    pub(crate) fn of(block: u64, block_count: u64) -> Self {
        if block + 1 == block_count {
            Self::Last
        } else {
            Self::Inner
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Effort(NonZeroU8);

impl Effort {
    pub(crate) const FASTEST: Self = Self(NonZeroU8::MIN);

    pub(crate) fn new(effort: u8) -> Option<Self> {
        NonZeroU8::new(effort).map(Self)
    }

    fn get(self) -> u8 {
        self.0.get()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CorruptData;

pub(crate) trait BlockCompressor {
    const DEFAULT_LEVEL: u8;

    fn new(effort: Effort) -> Self;

    fn compress_block(&mut self, input: &[u8], position: BlockPosition, out: &mut Vec<u8>);
}

pub(crate) trait BlockDecompressor {
    fn new() -> Self;

    fn decompress_block(
        &mut self,
        block: &[u8],
        position: BlockPosition,
        out: &mut [u8],
    ) -> Result<(), CorruptData>;

    fn start_stream(&mut self, longest_output: usize);

    fn continue_stream<E: From<CorruptData>>(
        &mut self,
        input: &[u8],
        rest: StreamRest,
        emit: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<(), E>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StreamRest {
    MoreFollows,
    Nothing,
}

impl StreamRest {
    pub(crate) fn after(position: u64, stream_len: u64) -> Self {
        if position < stream_len {
            Self::MoreFollows
        } else {
            Self::Nothing
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StreamProgress {
    pub(crate) consumed: usize,
    pub(crate) produced: usize,
    pub(crate) is_done: bool,
    pub(crate) is_full: bool,
}

pub(crate) trait StreamDecoder: Clone {
    fn new() -> Self;

    fn decode(
        &mut self,
        input: &[u8],
        rest: StreamRest,
        output_with_history: &mut [u8],
    ) -> Result<StreamProgress, CorruptData>;

    fn drop_old_history(&mut self, output_with_history: &mut [u8]) -> usize;
}

pub(crate) fn compress_or_store<C: BlockCompressor>(
    compressor: &mut C,
    input: &[u8],
    position: BlockPosition,
    out: &mut Vec<u8>,
) {
    let start = out.len();
    compressor.compress_block(input, position, out);
    if out.len() - start > stored::stored_len(input.len()) {
        out.truncate(start);
        stored::put_stored_block(input, position, out);
    }
}

pub(crate) use stored::put_stored_block;
