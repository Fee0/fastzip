use zmash::{Flush, Format, Status, StreamCompressor, compress_bound};

use super::{BlockCompressor, BlockPosition, Effort};

const HIGHEST_LEVEL: u8 = 9;

pub(crate) struct ZmashCompressor {
    stream: StreamCompressor,
}

impl ZmashCompressor {
    fn compress_inner(&mut self, input: &[u8], out: &mut Vec<u8>) -> Option<usize> {
        let start = out.len();
        self.stream.reset(Format::Raw);
        out.resize(start + self.stream.compress_bound(input.len()), 0);
        let progress = self
            .stream
            .compress(input, &mut out[start..], Flush::Sync)
            .ok()?;
        let is_complete = progress.status == Status::NeedsInput && progress.read == input.len();
        is_complete.then_some(progress.written)
    }

    fn compress_last(&mut self, input: &[u8], out: &mut Vec<u8>) -> Option<usize> {
        let start = out.len();
        out.resize(start + compress_bound(Format::Raw, input.len()), 0);
        self.stream
            .whole()
            .compress(Format::Raw, input, &mut out[start..])
            .ok()
    }
}

impl BlockCompressor for ZmashCompressor {
    const DEFAULT_LEVEL: u8 = 7;

    fn new(effort: Effort) -> Self {
        let level = effort.get().min(HIGHEST_LEVEL);
        Self {
            stream: StreamCompressor::new(level.into(), Format::Raw)
                .expect("zmash has all levels from 1 to 9"),
        }
    }

    fn compress_block(&mut self, input: &[u8], position: BlockPosition, out: &mut Vec<u8>) {
        let start = out.len();
        let compressed_len = match position {
            BlockPosition::Inner => self.compress_inner(input, out),
            BlockPosition::Last => self.compress_last(input, out),
        };
        if let Some(compressed_len) = compressed_len {
            out.truncate(start + compressed_len);
        } else {
            out.truncate(start);
            super::put_stored_block(input, position, out);
        }
    }
}
