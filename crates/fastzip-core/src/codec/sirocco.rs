use sirocco::Format;
use sirocco::deflate::{Encoder, Flush, Level, compress_bound};
use sirocco::inflate::Decoder;

use super::{BlockCompressor, BlockDecompressor, BlockPosition, CorruptData, Effort, StreamInput};

const SYNC_FLUSH_LEN: usize = 16;
const EMPTY_FINAL_BLOCK: [u8; 2] = [0x03, 0x00];
const HISTORY_LEN: usize = 32 << 10;
const STREAM_OUTPUT_LEN: usize = (1 << 20) + HISTORY_LEN;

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
}

impl BlockDecompressor for SiroccoDecompressor {
    fn new() -> Self {
        Self {
            decoder: Box::new(Decoder::new(Format::Deflate)),
            stream_output: Vec::new(),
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

    fn decompress_stream<E: From<CorruptData>>(
        &mut self,
        mut next_input: impl FnMut(&mut Vec<u8>) -> Result<StreamInput, E>,
        mut emit: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<(), E> {
        self.decoder.reset();
        self.stream_output.resize(STREAM_OUTPUT_LEN, 0);
        let output = &mut self.stream_output[..];
        let mut input = Vec::new();
        let (mut filled, mut emitted) = (0, 0);
        loop {
            input.clear();
            let is_end = next_input(&mut input)? == StreamInput::End;
            let mut unread = &input[..];
            loop {
                let progress = self
                    .decoder
                    .decompress(unread, output, is_end)
                    .map_err(|_| CorruptData)?;
                unread = &unread[progress.consumed..];
                filled += progress.output.len();
                let (is_done, is_full) = (progress.done, progress.full);
                if is_done || is_full {
                    emit(&output[emitted..filled])?;
                    emitted = filled;
                }
                if is_done {
                    return if is_end && unread.is_empty() {
                        Ok(())
                    } else {
                        Err(CorruptData.into())
                    };
                }
                if is_full {
                    let dropped = self.decoder.make_room(output);
                    filled -= dropped;
                    emitted -= dropped;
                } else if unread.is_empty() {
                    break;
                }
            }
            if is_end {
                return Err(CorruptData.into());
            }
        }
    }
}
