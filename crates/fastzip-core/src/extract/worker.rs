use crate::checksum::Crc32;
use std::ops::Range;
use std::sync::{Mutex, MutexGuard};

use super::plan::{Plan, SelectedFile, WorkUnit};
use super::target::{LargeOutput, LargeWriter, Outcome, Target};
use super::write_order::{Place, Turn, WritingTurn};
use crate::Error;
use crate::archive::{Archive, ArchiveView, Entry, LONGEST_PIECE, decode};
use crate::codec::{BlockDecompressor, BlockPosition};
use crate::engine::WorkQueue;
use crate::format::{
    ArchiveOffset, BlockSize, FormatError, UncompressedLen, content_start_in_local_entry,
};
use crate::progress::Progress;

const WAITING_CHUNKS_PER_THREAD: usize = 4;
const IS_WRITING_FAR_AHEAD_SLOW: bool = cfg!(windows);
const SMALLEST_FILE_WRITTEN_IN_ORDER_BYTES: u64 = 64 << 20;

pub(super) struct DecodedChunk {
    large_file: usize,
    offset: u64,
    bytes: Vec<u8>,
}

pub(super) struct FinishedBlock {
    bytes: Vec<u8>,
    checksum: Crc32,
}

pub(super) struct Shared<'r, 'c> {
    pub(super) archive: &'r Archive<'r>,
    pub(super) files: &'r [SelectedFile<'r>],
    pub(super) plan: &'r Plan,
    pub(super) outputs: Vec<LargeOutput>,
    pub(super) target: &'r Target,
    pub(super) queue: WorkQueue<'c, DecodedChunk>,
    pub(super) progress: &'r Progress<'r>,
    pub(super) threads: usize,
    pub(super) spare_buffers: Mutex<Vec<Vec<u8>>>,
}

impl Shared<'_, '_> {
    fn spare_buffers(&self) -> MutexGuard<'_, Vec<Vec<u8>>> {
        self.spare_buffers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn buffer_with(&self, content: &[u8]) -> Vec<u8> {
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
    shared: &'r Shared<'r, 'c>,
    view: ArchiveView<'r>,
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

    fn content_start(&mut self, large_file: usize) -> Result<ArchiveOffset, Error> {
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
                shared.queue.push_follow_ups([DecodedChunk {
                    large_file,
                    offset,
                    bytes: shared.buffer_with(content),
                }]);
                Ok(())
            },
        )
    }

    pub(super) fn write_chunk(&mut self, chunk: DecodedChunk) -> Result<(), Error> {
        write_chunk(
            self.shared,
            chunk.large_file,
            chunk.offset,
            &chunk.bytes,
            &mut self.tally,
        )?;
        self.shared.spare_buffers().push(chunk.bytes);
        Ok(())
    }
}

fn write_chunk(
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
    let file = &shared.files[shared.plan.large_files[large_file].file];
    let is_large_enough = file.entry.size() >= SMALLEST_FILE_WRITTEN_IN_ORDER_BYTES;
    let is_worthwhile = IS_WRITING_FAR_AHEAD_SLOW && is_large_enough;
    is_worthwhile.then(|| shared.outputs[large_file].block_order.place_for(part))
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
    match place.turn() {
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
                checksum,
            };
            match room.leave(block) {
                Some(turn) => write_left_blocks(shared, large_file, turn, tally),
                None => Ok(()),
            }
        }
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
            &block.bytes,
            block.checksum,
            tally,
        )?;
        shared.spare_buffers().push(block.bytes);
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
