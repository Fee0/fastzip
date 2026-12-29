use crate::checksum::Crc32;
use std::ops::Range;
use std::sync::{Mutex, MutexGuard};

use super::chain::SplitStream;
use super::plan::{Plan, SelectedFile, WorkUnit};
use super::split_worker::{ConfirmedPiece, write_follow_up};
use super::target::{LargeOutput, LargeWriter, Outcome, Target};
use super::write_order::{LeftMemory, Place, Turn, WritingTurn};
use crate::Error;
use crate::archive::{Archive, ArchiveView, Entry, LONGEST_PIECE, decode};
use crate::codec::{BlockDecompressor, BlockPosition};
use crate::engine::WorkQueue;
use crate::format::{
    ArchiveOffset, BlockSize, FormatError, UncompressedLen, content_start_in_local_entry,
};
use crate::progress::Progress;
use crate::resume::Filler;

const WAITING_CHUNKS_PER_THREAD: usize = 4;

pub(super) struct DecodedChunk {
    pub(super) large_file: usize,
    pub(super) offset: u64,
    pub(super) bytes: Vec<u8>,
}

pub(super) enum FollowUp {
    Chunk(DecodedChunk),
    ConfirmedChunk { offset: u64, bytes: Vec<u8> },
    Piece(ConfirmedPiece),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum IsPiece {
    Yes,
    No,
}

pub(super) struct FinishedBlock {
    pub(super) bytes: Vec<u8>,
    pub(super) content: Range<usize>,
    pub(super) checksum: Crc32,
    pub(super) is_piece: IsPiece,
}

pub(super) struct Shared<'r, 'c> {
    pub(super) archive: &'r Archive<'r>,
    pub(super) files: &'r [SelectedFile<'r>],
    pub(super) plan: &'r Plan,
    pub(super) outputs: Vec<LargeOutput>,
    pub(super) target: &'r Target,
    pub(super) queue: WorkQueue<'c, FollowUp>,
    pub(super) progress: &'r Progress<'r>,
    pub(super) threads: usize,
    pub(super) spare_buffers: Mutex<Vec<Vec<u8>>>,
    pub(super) split_stream: Option<SplitStream>,
}

impl Shared<'_, '_> {
    fn spare_buffers(&self) -> MutexGuard<'_, Vec<Vec<u8>>> {
        self.spare_buffers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(super) fn split_stream(&self) -> &SplitStream {
        let Some(split) = &self.split_stream else {
            unreachable!("pieces are planned only together with a split stream");
        };
        split
    }

    pub(super) fn recycle(&self, buffer: Vec<u8>) {
        self.spare_buffers().push(buffer);
    }

    pub(super) fn finish_block(&self, block: FinishedBlock) {
        match block.is_piece {
            IsPiece::Yes => {
                self.split_stream().buffers.put_back(block.bytes);
                self.queue.close_unit();
            }
            IsPiece::No => self.recycle(block.bytes),
        }
    }

    pub(super) fn buffer_with(&self, content: &[u8]) -> Vec<u8> {
        let mut buffer = self.spare_buffers().pop().unwrap_or_default();
        buffer.clear();
        buffer.extend_from_slice(content);
        buffer
    }
}

#[derive(Default)]
pub(super) struct Tally {
    pub(super) extracted: u64,
    pub(super) extracted_bytes: u64,
    pub(super) skipped_existing: u64,
}

impl Tally {
    fn count(&mut self, outcome: Outcome, entry: &Entry) {
        match outcome {
            Outcome::Extracted => {
                self.extracted += 1;
                self.extracted_bytes += entry.size();
            }
            Outcome::SkippedExisting => self.skipped_existing += 1,
        }
    }
}

pub(super) struct Worker<'r, 'c, D> {
    pub(super) shared: &'r Shared<'r, 'c>,
    pub(super) view: ArchiveView<'r>,
    pub(super) filler: Option<Filler>,
    decompressor: D,
    compressed: Vec<u8>,
    content: Vec<u8>,
    pub(super) tally: Tally,
}

impl<'r, 'c, D: BlockDecompressor> Worker<'r, 'c, D> {
    pub(super) fn new(shared: &'r Shared<'r, 'c>) -> Self {
        Self {
            shared,
            view: shared.archive.view(),
            filler: None,
            decompressor: D::new(),
            compressed: Vec::new(),
            content: Vec::new(),
            tally: Tally::default(),
        }
    }

    pub(super) fn extract(&mut self, unit: &WorkUnit) -> Result<(), Error> {
        match unit {
            WorkUnit::Batch(files) => self.extract_batch(&self.shared.files[files.clone()]),
            WorkUnit::IndexedBlock { large_file, block } => {
                self.extract_indexed_block(*large_file, *block)
            }
            WorkUnit::StoredBlock { large_file, block } => {
                self.extract_stored_block(*large_file, *block)
            }
            WorkUnit::WholeStream { large_file } => self.extract_stream(*large_file),
            WorkUnit::StreamPiece { piece } => self.decode_stream_piece(*piece),
        }
    }

    fn extract_batch(&mut self, files: &'r [SelectedFile<'r>]) -> Result<(), Error> {
        let (Some(first), Some(last)) = (files.first(), files.last()) else {
            return Ok(());
        };
        let shared = self.shared;
        let start = first.entry.header_offset();
        let end = last
            .entry
            .header_offset()
            .after(last.entry.expected_len_in_archive());
        let span = self
            .view
            .read_at(start, (end.0 - start.0) as usize, &mut self.compressed)?;
        for file in files {
            if shared.target.skips(file) {
                self.tally.count(Outcome::SkippedExisting, file.entry);
                continue;
            }
            let entry = file.entry;
            let entry_start = (entry.header_offset().0 - start.0) as usize;
            let mut oversized_header = Vec::new();
            let compressed = match content_within(&span[entry_start..], entry)? {
                Some(compressed) => compressed,
                None => self.view.read_content(entry, &mut oversized_header)?,
            };
            let content = decode(entry, compressed, &mut self.decompressor, &mut self.content)?;
            let outcome = shared.target.write_whole(file, content)?;
            self.tally.count(outcome, entry);
            shared.progress.advance(entry.size(), entry.name());
        }
        Ok(())
    }

    pub(super) fn content_start(&mut self, large_file: usize) -> Result<ArchiveOffset, Error> {
        let large = &self.shared.plan.large_files[large_file];
        if let Some(&start) = large.content_start.get() {
            return Ok(start);
        }
        let entry = self.shared.files[large.file].entry;
        let start = self.view.content_start(entry, &mut self.compressed)?;
        Ok(*large.content_start.get_or_init(|| start))
    }

    fn extract_indexed_block(&mut self, large_file: usize, block: usize) -> Result<(), Error> {
        let shared = self.shared;
        let large = &shared.plan.large_files[large_file];
        let file = &shared.files[large.file];
        let index = shared.archive.index();
        let Some(blocks) = index.blocks_of(file.entry.checked()) else {
            unreachable!("indexed blocks are planned from the index");
        };
        let record = blocks[block];
        let size = UncompressedLen(file.entry.size());
        let offset = index.block_size.start_of(block as u64);
        let len = index.block_size.len_of(block as u64, size);
        let part = offset..offset + len as u64;
        let place = place_in_order(shared, large_file, part.clone());
        let damaged = || Error::DamagedContent {
            name: file.entry.name().to_owned(),
            bytes: part.clone(),
        };

        let start = self
            .content_start(large_file)?
            .after(large.block_starts[block]);
        let compressed =
            self.view
                .read_at(start, record.compressed as usize, &mut self.compressed)?;
        if self.content.len() < len {
            self.content.resize(len, 0);
        }
        let content = &mut self.content[..len];
        let position = BlockPosition::of(block as u64, blocks.len() as u64);
        self.decompressor
            .decompress_block(compressed, position, content)
            .map_err(|_| damaged())?;
        let checksum = Crc32::of(content);
        if checksum.value() != record.crc32 {
            return Err(damaged());
        }
        let tally = &mut self.tally;
        match place {
            Some(place) => {
                write_block_in_order(shared, large_file, place, content, checksum, tally)
            }
            None => write_part(shared, large_file, offset, content, checksum, tally),
        }
    }

    fn extract_stored_block(&mut self, large_file: usize, block: u64) -> Result<(), Error> {
        let shared = self.shared;
        let file = &shared.files[shared.plan.large_files[large_file].file];
        let offset = BlockSize::STORED_COPY.start_of(block);
        let len = BlockSize::STORED_COPY.len_of(block, UncompressedLen(file.entry.size()));
        let place = place_in_order(shared, large_file, offset..offset + len as u64);
        let start = self.content_start(large_file)?.after(offset);
        let content = self.view.read_at(start, len, &mut self.compressed)?;
        let checksum = Crc32::of(content);
        let tally = &mut self.tally;
        match place {
            Some(place) => {
                write_block_in_order(shared, large_file, place, content, checksum, tally)
            }
            None => write_part(shared, large_file, offset, content, checksum, tally),
        }
    }

    fn extract_stream(&mut self, large_file: usize) -> Result<(), Error> {
        let shared = self.shared;
        let entry = shared.files[shared.plan.large_files[large_file].file].entry;
        let crowd = (shared.threads - 1) * WAITING_CHUNKS_PER_THREAD;
        let tally = &mut self.tally;
        self.view.inflate_in_chunks(
            entry,
            LONGEST_PIECE,
            &mut self.compressed,
            &mut self.decompressor,
            |offset, content| {
                if shared.queue.is_stopped() {
                    return Err(Error::Cancelled);
                }
                if shared.queue.has_waiting_follow_ups(crowd) {
                    return write_chunk(shared, large_file, offset, content, tally);
                }
                shared.queue.push_follow_ups([FollowUp::Chunk(DecodedChunk {
                    large_file,
                    offset,
                    bytes: shared.buffer_with(content),
                })]);
                Ok(())
            },
        )
    }

    pub(super) fn write(&mut self, follow_up: FollowUp) -> Result<(), Error> {
        write_follow_up(self.shared, follow_up, &mut self.filler, &mut self.tally)
    }
}

pub(super) fn write_chunk(
    shared: &Shared<'_, '_>,
    large_file: usize,
    offset: u64,
    content: &[u8],
    tally: &mut Tally,
) -> Result<(), Error> {
    if content.is_empty() {
        return Ok(());
    }
    let checksum = Crc32::of(content);
    write_part(shared, large_file, offset, content, checksum, tally)
}

fn write_part(
    shared: &Shared<'_, '_>,
    large_file: usize,
    offset: u64,
    content: &[u8],
    checksum: Crc32,
    tally: &mut Tally,
) -> Result<(), Error> {
    let writer = writer_for(shared, large_file)?;
    writer.write_at(content, offset)?;
    let part = offset..offset + content.len() as u64;
    count_written_part(shared, large_file, writer, part, checksum, tally)
}

fn place_in_order<'r>(
    shared: &'r Shared<'_, '_>,
    large_file: usize,
    part: Range<u64>,
) -> Option<Place<'r, FinishedBlock>> {
    let is_in_order = shared.plan.file_written_in_order == Some(large_file);
    is_in_order.then(|| shared.outputs[large_file].block_order.place_for(part))
}

fn write_block_in_order(
    shared: &Shared<'_, '_>,
    large_file: usize,
    place: Place<'_, FinishedBlock>,
    content: &[u8],
    checksum: Crc32,
    tally: &mut Tally,
) -> Result<(), Error> {
    let part = place.part();
    let writer = writer_for(shared, large_file)?;
    let LargeWriter::File(_) = writer else {
        place.nothing_to_write();
        return count_written_part(shared, large_file, writer, part, checksum, tally);
    };
    drop(writer);
    match place.turn(LeftMemory::LimitedHere) {
        Turn::NeverBecauseAnEarlierPartFailed => Ok(()),
        Turn::Now(turn) => {
            let end = part.end;
            write_part(shared, large_file, part.start, content, checksum, tally)?;
            turn.written_up_to(end);
            write_left_blocks(shared, large_file, turn, tally)
        }
        Turn::Later(room) => {
            let block = FinishedBlock {
                bytes: shared.buffer_with(content),
                content: 0..content.len(),
                checksum,
                is_piece: IsPiece::No,
            };
            match room.leave(block) {
                Some(turn) => write_left_blocks(shared, large_file, turn, tally),
                None => Ok(()),
            }
        }
    }
}

pub(super) fn write_finished_block(
    shared: &Shared<'_, '_>,
    large_file: usize,
    place: Place<'_, FinishedBlock>,
    block: FinishedBlock,
    tally: &mut Tally,
) -> Result<(), Error> {
    let part = place.part();
    let write = |tally: &mut Tally| {
        let content = &block.bytes[block.content.clone()];
        write_part(
            shared,
            large_file,
            part.start,
            content,
            block.checksum,
            tally,
        )
    };
    let is_written_to_disk = matches!(writer_for(shared, large_file)?, LargeWriter::File(_));
    if is_written_to_disk {
        let left_memory = match block.is_piece {
            IsPiece::Yes => LeftMemory::LimitedElsewhere,
            IsPiece::No => LeftMemory::LimitedHere,
        };
        let turn = match place.turn(left_memory) {
            Turn::NeverBecauseAnEarlierPartFailed => return Ok(()),
            Turn::Now(turn) => {
                write(tally)?;
                shared.finish_block(block);
                turn.written_up_to(part.end);
                Some(turn)
            }
            Turn::Later(room) => room.leave(block),
        };
        turn.map_or(Ok(()), |turn| {
            write_left_blocks(shared, large_file, turn, tally)
        })
    } else {
        place.nothing_to_write();
        write(tally)?;
        shared.finish_block(block);
        Ok(())
    }
}

fn write_left_blocks(
    shared: &Shared<'_, '_>,
    large_file: usize,
    turn: WritingTurn<'_, FinishedBlock>,
    tally: &mut Tally,
) -> Result<(), Error> {
    let mut next = turn.next_left_part();
    while let Some((turn, part, block)) = next {
        write_part(
            shared,
            large_file,
            part.start,
            &block.bytes[block.content.clone()],
            block.checksum,
            tally,
        )?;
        shared.finish_block(block);
        turn.written_up_to(part.end);
        next = turn.next_left_part();
    }
    Ok(())
}

fn writer_for(shared: &Shared<'_, '_>, large_file: usize) -> Result<LargeWriter, Error> {
    let file = &shared.files[shared.plan.large_files[large_file].file];
    shared.outputs[large_file].writer(file, shared.target)
}

fn count_written_part(
    shared: &Shared<'_, '_>,
    large_file: usize,
    writer: LargeWriter,
    part: Range<u64>,
    checksum: Crc32,
    tally: &mut Tally,
) -> Result<(), Error> {
    let file = &shared.files[shared.plan.large_files[large_file].file];
    let len = part.end - part.start;
    if let Some(outcome) = shared.outputs[large_file].part_done(file, writer, part, checksum)? {
        tally.count(outcome, file.entry);
    }
    shared.progress.advance(len, file.entry.name());
    Ok(())
}

fn content_within<'b>(span: &'b [u8], entry: &Entry) -> Result<Option<&'b [u8]>, Error> {
    let start = content_start_in_local_entry(span)?;
    let end = start + entry.compressed_size() as usize;
    let end_in_archive: ArchiveOffset = entry.header_offset().after(end as u64);
    if end_in_archive > entry.checked().end_limit() {
        return Err(FormatError::OverlappingEntries(entry.name().to_owned()).into());
    }
    Ok(span.get(start..end))
}
