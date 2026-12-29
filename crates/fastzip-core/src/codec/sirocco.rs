use sirocco::Format;
use sirocco::deflate::{Encoder, Flush, Level, compress_bound};
use sirocco::inflate::Decoder;

use super::{
    BlockCompressor, BlockDecompressor, BlockPosition, CorruptData, Effort, StreamDecoder,
    StreamProgress, StreamRest,
};

const SYNC_FLUSH_LEN: usize = 16;
const EMPTY_FINAL_BLOCK: [u8; 2] = [0x03, 0x00];
const HISTORY_LEN: usize = 32 << 10;

pub(crate) struct SiroccoCompressor {
    encoder: Encoder,
}

impl BlockCompressor for SiroccoCompressor {
    const DEFAULT_LEVEL: u8 = 7;

    fn new(effort: Effort) -> Self {
        Self {
            encoder: Encoder::new(Format::Deflate, Level::new(effort.get().min(9))),
        }
    }

    fn compress_block(&mut self, input: &[u8], position: BlockPosition, out: &mut Vec<u8>) {
        let start = out.len();
        out.resize(
            start + compress_bound(Format::Deflate, input.len()) + SYNC_FLUSH_LEN,
            0,
        );
        let flush = match position {
            BlockPosition::Inner => Flush::Sync,
            BlockPosition::Last => Flush::Finish,
        };
        self.encoder.reset();
        let progress = self.encoder.compress(input, &mut out[start..], flush);
        let is_complete = !progress.full && progress.consumed == input.len();
        let compressed_len = progress.output.len();
        if is_complete {
            out.truncate(start + compressed_len);
        } else {
            out.truncate(start);
            super::put_stored_block(input, position, out);
        }
    }
}

pub(crate) struct SiroccoDecompressor {
    decoder: Box<Decoder>,
    stream_output: Vec<u8>,
    filled: usize,
    emitted: usize,
}

impl BlockDecompressor for SiroccoDecompressor {
    fn new() -> Self {
        Self {
            decoder: Box::new(Decoder::new(Format::Deflate)),
            stream_output: Vec::new(),
            filled: 0,
            emitted: 0,
        }
    }

    fn decompress_block(
        &mut self,
        block: &[u8],
        position: BlockPosition,
        out: &mut [u8],
    ) -> Result<(), CorruptData> {
        self.decoder.reset();
        let is_last = position == BlockPosition::Last;
        let progress = self
            .decoder
            .decompress(block, out, is_last)
            .map_err(|_| CorruptData)?;
        let used_exactly_its_bytes = progress.consumed == block.len() && progress.done == is_last;
        let finished = is_last
            || self
                .decoder
                .decompress(&EMPTY_FINAL_BLOCK, out, true)
                .is_ok_and(|end| end.done && end.consumed == EMPTY_FINAL_BLOCK.len());
        if used_exactly_its_bytes && finished && self.decoder.total_out() == out.len() as u64 {
            Ok(())
        } else {
            Err(CorruptData)
        }
    }

    fn start_stream(&mut self, longest_output: usize) {
        self.decoder.reset();
        self.stream_output.resize(HISTORY_LEN + longest_output, 0);
        self.filled = 0;
        self.emitted = 0;
    }

    fn continue_stream<E: From<CorruptData>>(
        &mut self,
        mut input: &[u8],
        rest: StreamRest,
        mut emit: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<(), E> {
        let is_end = rest == StreamRest::Nothing;
        let output = &mut self.stream_output[..];
        loop {
            let progress = self
                .decoder
                .decompress(input, output, is_end)
                .map_err(|_| CorruptData)?;
            input = &input[progress.consumed..];
            self.filled += progress.output.len();
            let (is_done, is_full) = (progress.done, progress.full);
            if is_done || is_full {
                emit(&output[self.emitted..self.filled])?;
                self.emitted = self.filled;
            }
            if is_done {
                return if is_end && input.is_empty() {
                    Ok(())
                } else {
                    Err(CorruptData.into())
                };
            }
            if is_full {
                let dropped = self.decoder.make_room(output);
                self.filled -= dropped;
                self.emitted -= dropped;
            } else if input.is_empty() {
                return if is_end {
                    Err(CorruptData.into())
                } else {
                    Ok(())
                };
            }
        }
    }
}

#[derive(Clone)]
pub(crate) struct SiroccoStreamDecoder {
    decoder: Box<Decoder>,
}

impl StreamDecoder for SiroccoStreamDecoder {
    fn new() -> Self {
        Self {
            decoder: Box::new(Decoder::new(Format::Deflate)),
        }
    }

    fn decode(
        &mut self,
        input: &[u8],
        rest: StreamRest,
        output_with_history: &mut [u8],
    ) -> Result<StreamProgress, CorruptData> {
        let is_end = rest == StreamRest::Nothing;
        let progress = self
            .decoder
            .decompress(input, output_with_history, is_end)
            .map_err(|_| CorruptData)?;
        Ok(StreamProgress {
            consumed: progress.consumed,
            produced: progress.output.len(),
            is_done: progress.done,
            is_full: progress.full,
        })
    }

    fn drop_old_history(&mut self, output_with_history: &mut [u8]) -> usize {
        self.decoder.make_room(output_with_history)
    }
}
