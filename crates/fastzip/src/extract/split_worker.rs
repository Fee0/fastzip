use super::chain::{Confirmed, NextLink, SplitStream};
use super::large_write::{BlockContent, FinishedBlock, IsPiece};
use super::worker::{FollowUp, Shared, Worker};
use crate::Error;
use crate::archive::{ArchiveView, Entry, LONGEST_CHUNK_BYTES};
use crate::checksum::Crc32;
use crate::codec::{BlockDecompressor, DefaultStreamDecoder, StreamDecoder, StreamRest};
use crate::format::ArchiveOffset;
use crate::resume::{
    BitPosition, BlockBorder, CompressedStream, Filler, HISTORY_LEN, Piece, PieceEnd, ResumePoint,
    decode_piece,
};

const WAITING_CONFIRMED_CHUNKS_PER_THREAD: usize = 2;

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
        let start = view.content_start(entry, &mut Vec::new())?;
        Ok(Self::starting_at(start, view, entry))
    }

    fn starting_at(start: ArchiveOffset, view: &'v ArchiveView<'r>, entry: &Entry) -> Self {
        Self {
            view,
            start,
            len: entry.compressed_size(),
        }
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
        let stream = EntryStream::starting_at(start, &self.view, entry_of(shared, split));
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
        shared.queue.close_units(split.deposit(piece, decoded));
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
                shared.queue.close_units(1);
                end
            }
        };
        if end == PieceEnd::AtStreamEnd && offset != entry.size() {
            return Err(entry.damaged());
        }
        shared
            .queue
            .close_units(split.confirm(end, offset, history));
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
        let stream = EntryStream::starting_at(start, &self.view, entry);
        let mut decoder = KnownHistoryDecoder::resume(entry, &stream, &confirmed)?;
        let mut chunks = ConfirmedChunks {
            shared,
            entry,
            next_offset: confirmed.offset,
            filler: &mut self.filler,
        };
        let mut compressed = Vec::new();
        let mut at = confirmed.position.next_whole_byte();
        let mut later = index + 1;
        let end = loop {
            let border = split.starts.of(later, &stream);
            let stop =
                border.map_or_else(|| split.starts.end_of(later, &stream), BitPosition::byte);
            while at < stop {
                let input = stream.read_until(stop, at, &mut compressed)?;
                at += input.len() as u64;
                let rest = StreamRest::after(at, stream.len());
                decoder.feed(input, rest, |content| chunks.push(content))?;
            }
            if let Some(border) = border
                && decoder.is_at(&BlockBorder::at(&stream, border)?)
            {
                break PieceEnd::AtPiece(later, border);
            }
            if decoder.is_done {
                break PieceEnd::AtStreamEnd;
            }
            if at == stream.len() {
                return Err(entry.damaged());
            }
            shared.queue.close_units(split.pass_over(later));
            later += 1;
        };
        chunks.push(decoder.not_emitted_yet())?;
        Ok((end, chunks.next_offset, decoder.recent_history()))
    }
}

struct KnownHistoryDecoder<'e> {
    entry: &'e Entry,
    decoder: DefaultStreamDecoder,
    output: Vec<u8>,
    filled: usize,
    emitted: usize,
    is_done: bool,
}

impl<'e> KnownHistoryDecoder<'e> {
    fn resume(
        entry: &'e Entry,
        stream: &EntryStream<'_, '_>,
        confirmed: &Confirmed,
    ) -> Result<Self, Error> {
        let mut output = vec![0; HISTORY_LEN + LONGEST_CHUNK_BYTES];
        let decoder = ResumePoint::new(stream, confirmed.position)?
            .decoder(&confirmed.history, &mut output)
            .map_err(|_| entry.damaged())?;
        Ok(Self {
            entry,
            decoder,
            output,
            filled: confirmed.history.len(),
            emitted: confirmed.history.len(),
            is_done: false,
        })
    }

    fn feed(
        &mut self,
        mut input: &[u8],
        rest: StreamRest,
        mut emit: impl FnMut(&[u8]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        loop {
            let progress = self
                .decoder
                .decode(input, rest, &mut self.output)
                .map_err(|_| self.entry.damaged())?;
            input = &input[progress.consumed..];
            self.filled += progress.produced;
            self.is_done = progress.is_done;
            if self.is_done {
                return if input.is_empty() && rest == StreamRest::Nothing {
                    Ok(())
                } else {
                    Err(self.entry.damaged())
                };
            }
            let has_room_for_test =
                self.output.len() - self.filled >= BlockBorder::LONGEST_TEST_OUTPUT;
            if progress.is_full || !has_room_for_test {
                emit(self.not_emitted_yet())?;
                self.filled -= self.decoder.drop_old_history(&mut self.output);
                self.emitted = self.filled;
            } else if input.is_empty() {
                return Ok(());
            }
        }
    }

    fn is_at(&mut self, border: &BlockBorder) -> bool {
        !self.is_done && border.is_where(&self.decoder, &mut self.output, self.filled)
    }

    fn not_emitted_yet(&self) -> &[u8] {
        &self.output[self.emitted..self.filled]
    }

    fn recent_history(&self) -> Vec<u8> {
        self.output[self.filled.saturating_sub(HISTORY_LEN)..self.filled].to_vec()
    }
}

struct ConfirmedChunks<'w, 'r, 'c> {
    shared: &'w Shared<'r, 'c>,
    entry: &'r Entry,
    next_offset: u64,
    filler: &'w mut Option<Filler>,
}

impl ConfirmedChunks<'_, '_, '_> {
    fn push(&mut self, content: &[u8]) -> Result<(), Error> {
        let queue = &self.shared.queue;
        if queue.is_stopped() {
            return Err(Error::Cancelled);
        }
        let offset = self.next_offset;
        self.next_offset += content.len() as u64;
        if self.next_offset > self.entry.size() {
            return Err(self.entry.damaged());
        }
        queue.push_follow_ups([FollowUp::ConfirmedChunk {
            offset,
            bytes: self.shared.buffer_with(content),
        }]);
        let crowd = self.shared.threads * WAITING_CONFIRMED_CHUNKS_PER_THREAD;
        while queue.has_waiting_follow_ups(crowd) {
            if let Some(follow_up) = queue.take_follow_up() {
                write_follow_up(self.shared, follow_up, self.filler)?;
            }
        }
        Ok(())
    }
}

pub(super) fn write_follow_up(
    shared: &Shared<'_, '_>,
    follow_up: FollowUp,
    filler: &mut Option<Filler>,
) -> Result<(), Error> {
    match follow_up {
        FollowUp::Chunk {
            large_file,
            offset,
            bytes,
        } => {
            let writing = shared.writing(large_file);
            writing.write_part(offset, &bytes, Crc32::of(&bytes))?;
            shared.spare_buffers.put_back(bytes);
            Ok(())
        }
        FollowUp::ConfirmedChunk { offset, bytes } => {
            write_confirmed(shared, offset, bytes.len(), || FinishedBlock {
                checksum: Crc32::of(&bytes),
                content: 0..bytes.len(),
                bytes,
                is_piece: IsPiece::No,
            })
        }
        FollowUp::Piece(confirmed) => {
            let ConfirmedPiece {
                piece,
                offset,
                history,
            } = confirmed;
            write_confirmed(shared, offset, piece.len(), || {
                let filler = filler.get_or_insert_with(Filler::new);
                let finished = piece.fill_in(&history, filler);
                shared.split_stream().buffers.put_back(finished.spare);
                FinishedBlock {
                    checksum: Crc32::of(&finished.output[finished.content.clone()]),
                    bytes: finished.output,
                    content: finished.content,
                    is_piece: IsPiece::Yes,
                }
            })
        }
    }
}

pub(super) fn write_confirmed(
    shared: &Shared<'_, '_>,
    offset: u64,
    len: usize,
    finish: impl FnOnce() -> FinishedBlock,
) -> Result<(), Error> {
    if len == 0 {
        shared.finish_block(finish());
        return Ok(());
    }
    let writing = shared.writing(shared.split_stream().large_file);
    let place = writing.place_for(offset..offset + len as u64);
    writing.write_in_order(place, BlockContent::Owned(finish()))
}

fn entry_of<'r>(shared: &Shared<'r, '_>, split: &SplitStream) -> &'r Entry {
    shared.large_file(split.large_file).entry
}
