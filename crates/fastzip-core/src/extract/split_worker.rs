use super::chain::{Confirmed, Deposit, NextLink, SplitStream};
use super::worker::{
    FinishedBlock, FollowUp, IsPiece, Shared, Tally, Worker, write_chunk, write_finished_block,
};
use crate::Error;
use crate::archive::{ArchiveView, Entry, LONGEST_PIECE};
use crate::checksum::Crc32;
use crate::codec::{BlockDecompressor, DefaultStreamDecoder, StreamDecoder, StreamRest};
use crate::format::ArchiveOffset;
use crate::resume::{
    BitPosition, BlockBorder, CompressedStream, Filler, HISTORY_LEN, Piece, PieceEnd, READ_LEN,
    ResumePoint, decode_piece,
};
use std::ops::Range;

const WAITING_CHUNKS_PER_THREAD: usize = 2;

pub(super) struct ConfirmedPiece {
    piece: Piece,
    offset: u64,
    history: Vec<u8>,
}

pub(super) struct EntryStream<'v, 'r> {
    view: &'v ArchiveView<'r>,
    start: ArchiveOffset,
    len: u64,
}

impl<'v, 'r> EntryStream<'v, 'r> {
    pub(super) fn open(view: &'v ArchiveView<'r>, entry: &Entry) -> Result<Self, Error> {
        Ok(Self {
            view,
            start: view.content_start(entry, &mut Vec::new())?,
            len: entry.compressed_size(),
        })
    }
}

impl CompressedStream for EntryStream<'_, '_> {
    fn len(&self) -> u64 {
        self.len
    }

    fn read<'b>(
        &'b self,
        start: u64,
        len: usize,
        buffer: &'b mut Vec<u8>,
    ) -> Result<&'b [u8], Error> {
        self.view.read_at(self.start.after(start), len, buffer)
    }
}

impl<'r, 'c, D: BlockDecompressor> Worker<'r, 'c, D> {
    pub(super) fn decode_stream_piece(&mut self, piece: usize) -> Result<(), Error> {
        let shared = self.shared;
        let split = shared.split_stream();
        let start = self.content_start(split.large_file)?;
        let stream = EntryStream {
            view: &self.view,
            start,
            len: entry_of(shared, split).compressed_size(),
        };
        let decoded = if split.is_passed(piece) {
            None
        } else {
            decode_piece::<DefaultStreamDecoder>(
                &stream,
                &split.starts,
                piece,
                split.limits,
                &split.buffers,
            )
        };
        if split.deposit(piece, decoded) == Deposit::NotNeeded {
            shared.queue.close_unit();
        }
        while let Some(link) = split.take_next_link() {
            self.advance_chain(split, start, link)?;
        }
        Ok(())
    }

    fn advance_chain(
        &mut self,
        split: &SplitStream,
        start: ArchiveOffset,
        link: NextLink,
    ) -> Result<(), Error> {
        let shared = self.shared;
        let entry = entry_of(shared, split);
        let NextLink {
            index,
            piece,
            confirmed,
        } = link;
        let is_history_complete = index == 0 || confirmed.history.len() == HISTORY_LEN;
        let (end, offset, history) = match piece {
            Some(piece) if is_history_complete => {
                let end = piece.end;
                let offset = confirmed.offset + piece.len() as u64;
                if offset > entry.size() {
                    return Err(entry.damaged());
                }
                let history = piece.history_after(&confirmed.history);
                shared
                    .queue
                    .push_follow_ups([FollowUp::Piece(ConfirmedPiece {
                        piece,
                        offset: confirmed.offset,
                        history: confirmed.history,
                    })]);
                (end, offset, history)
            }
            unusable => {
                if let Some(piece) = unusable {
                    piece.discard(&split.buffers);
                }
                let end = self.decode_with_known_history(split, start, index, confirmed)?;
                shared.queue.close_unit();
                end
            }
        };
        if end == PieceEnd::AtStreamEnd && offset != entry.size() {
            return Err(entry.damaged());
        }
        for _ in 0..split.confirm(end, offset, history) {
            shared.queue.close_unit();
        }
        Ok(())
    }

    fn decode_with_known_history(
        &mut self,
        split: &SplitStream,
        start: ArchiveOffset,
        index: usize,
        confirmed: Confirmed,
    ) -> Result<(PieceEnd, u64, Vec<u8>), Error> {
        let shared = self.shared;
        let entry = entry_of(shared, split);
        let stream = EntryStream {
            view: &self.view,
            start,
            len: entry.compressed_size(),
        };
        let mut output = vec![0; HISTORY_LEN + LONGEST_PIECE];
        let mut decoder: DefaultStreamDecoder = ResumePoint::new(&stream, confirmed.position)?
            .decoder(&confirmed.history, &mut output)
            .map_err(|_| entry.damaged())?;
        let mut filled = confirmed.history.len();
        let mut emitted = filled;
        let mut offset = confirmed.offset;
        let (tally, filler) = (&mut self.tally, &mut self.filler);
        let mut emit = |content: &[u8]| {
            if shared.queue.is_stopped() {
                return Err(Error::Cancelled);
            }
            let chunk_offset = offset;
            offset += content.len() as u64;
            if offset > entry.size() {
                return Err(entry.damaged());
            }
            shared.queue.push_follow_ups([FollowUp::ConfirmedChunk {
                offset: chunk_offset,
                bytes: shared.buffer_with(content),
            }]);
            while shared
                .queue
                .has_waiting_follow_ups(shared.threads * WAITING_CHUNKS_PER_THREAD)
            {
                if let Some(follow_up) = shared.queue.take_follow_up() {
                    write_follow_up(shared, follow_up, filler, tally)?;
                }
            }
            Ok(())
        };
        let mut compressed = Vec::new();
        let mut at = confirmed.position.next_whole_byte();
        let mut is_done = false;
        let mut later = index + 1;
        let end = loop {
            let border = if later < split.starts.count() {
                split.starts.of(later, &stream)
            } else {
                None
            };
            let stop =
                border.map_or_else(|| split.starts.end_of(later, &stream), BitPosition::byte);
            while at < stop {
                let longest = (stop - at).min(READ_LEN as u64) as usize;
                let mut input = stream.read(at, longest, &mut compressed)?;
                at += input.len() as u64;
                let rest = StreamRest::after(at, stream.len());
                loop {
                    let progress = decoder
                        .decode(input, rest, &mut output)
                        .map_err(|_| entry.damaged())?;
                    input = &input[progress.consumed..];
                    filled += progress.produced;
                    is_done = progress.is_done;
                    let has_room_for_test =
                        output.len() - filled >= BlockBorder::LONGEST_TEST_OUTPUT;
                    if progress.is_full || (!is_done && !has_room_for_test) {
                        emit(&output[emitted..filled])?;
                        let dropped = decoder.drop_old_history(&mut output);
                        filled -= dropped;
                        emitted = filled;
                    } else if input.is_empty() || is_done {
                        break;
                    }
                }
                if is_done && !(input.is_empty() && at == stream.len()) {
                    return Err(entry.damaged());
                }
            }
            if let Some(border) = border
                && BlockBorder::at(&stream, border)?.is_where(&decoder, &mut output, filled)
            {
                break PieceEnd::AtPiece(later, border);
            }
            if at == stream.len() {
                if is_done {
                    break PieceEnd::AtStreamEnd;
                }
                return Err(entry.damaged());
            }
            if later < split.starts.count() {
                for _ in 0..split.pass_over(later) {
                    shared.queue.close_unit();
                }
            }
            later += 1;
        };
        emit(&output[emitted..filled])?;
        let history = output[filled.saturating_sub(HISTORY_LEN)..filled].to_vec();
        Ok((end, offset, history))
    }
}

pub(super) fn write_follow_up(
    shared: &Shared<'_, '_>,
    follow_up: FollowUp,
    filler: &mut Option<Filler>,
    tally: &mut Tally,
) -> Result<(), Error> {
    match follow_up {
        FollowUp::Chunk(chunk) => {
            write_chunk(shared, chunk.large_file, chunk.offset, &chunk.bytes, tally)
                .map(|()| shared.recycle(chunk.bytes))
        }
        FollowUp::ConfirmedChunk { offset, bytes } => {
            let content = 0..bytes.len();
            write_confirmed(shared, offset, bytes, content, IsPiece::No, tally)
        }
        FollowUp::Piece(confirmed) => {
            let filler = filler.get_or_insert_with(Filler::new);
            let finished = confirmed.piece.fill_in(&confirmed.history, filler);
            shared.split_stream().buffers.put_back(finished.spare);
            write_confirmed(
                shared,
                confirmed.offset,
                finished.output,
                finished.content,
                IsPiece::Yes,
                tally,
            )
        }
    }
}

fn write_confirmed(
    shared: &Shared<'_, '_>,
    offset: u64,
    bytes: Vec<u8>,
    content: Range<usize>,
    is_piece: IsPiece,
    tally: &mut Tally,
) -> Result<(), Error> {
    let large_file = shared.split_stream().large_file;
    let part = offset..offset + content.len() as u64;
    let block = FinishedBlock {
        checksum: Crc32::default(),
        bytes,
        content,
        is_piece,
    };
    if part.is_empty() {
        shared.finish_block(block);
        return Ok(());
    }
    let place = shared.outputs[large_file].block_order.place_for(part);
    let block = FinishedBlock {
        checksum: Crc32::of(&block.bytes[block.content.clone()]),
        ..block
    };
    write_finished_block(shared, large_file, place, block, tally)
}

fn entry_of<'r>(shared: &Shared<'r, '_>, split: &SplitStream) -> &'r Entry {
    shared.files[shared.plan.large_files[split.large_file].file].entry
}
