#[cfg(test)]
pub(crate) mod contract;
mod incompressible;
mod sirocco;
mod stored;

use std::num::NonZeroU8;

pub(crate) use incompressible::{IncompressibleProbe, SAMPLE_LEN_BYTES};

pub(crate) type DefaultCompressor = sirocco::SiroccoCompressor;
pub(crate) type DefaultDecompressor = sirocco::SiroccoDecompressor;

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
