use crate::checksum::Crc32;
use std::ops::Range;
use std::sync::{Mutex, MutexGuard};

use super::plan::{Plan, SelectedFile, WorkUnit};
use super::target::{LargeOutput, Outcome, Target};
use crate::Error;
use crate::archive::{Archive, ArchiveView, Entry, decode};
use crate::codec::{BlockDecompressor, BlockPosition, CorruptData, StreamInput};
use crate::engine::WorkQueue;
use crate::format::{
    ArchiveOffset, BlockSize, FormatError, UncompressedLen, content_start_in_local_entry,
};
use crate::progress::Progress;

const STREAM_INPUT_LEN: usize = 1 << 20;
const WAITING_CHUNKS_PER_THREAD: usize = 4;

pub(super) struct DecodedChunk {
    large_file: usize,
    offset: u64,
    bytes: Vec<u8>,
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

enum StreamError {
    Corrupt,
    Other(Error),
}

impl From<CorruptData> for StreamError {
    fn from(_: CorruptData) -> Self {
        Self::Corrupt
    }
}

impl From<Error> for StreamError {
    fn from(error: Error) -> Self {
        Self::Other(error)
    }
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
        write_part(
            shared,
            large_file,
            offset,
            content,
            checksum,
            &mut self.tally,
        )
    }

    fn extract_stored_block(&mut self, large_file: usize, block: u64) -> Result<(), Error> {
        let shared = self.shared;
        let file = &shared.files[shared.plan.large_files[large_file].file];
        let offset = BlockSize::STORED_COPY.start_of(block);
        let len = BlockSize::STORED_COPY.len_of(block, UncompressedLen(file.entry.size()));
        let start = self.content_start(large_file)?.after(offset);
        let content = self.view.read_at(start, len, &mut self.compressed)?;
        let checksum = Crc32::of(content);
        write_part(
            shared,
            large_file,
            offset,
            content,
            checksum,
            &mut self.tally,
        )
    }

    fn extract_stream(&mut self, large_file: usize) -> Result<(), Error> {
        let shared = self.shared;
        let file = &shared.files[shared.plan.large_files[large_file].file];
        let mut next = self.content_start(large_file)?;
        let end = next.after(file.entry.compressed_size());
        let crowd = (shared.threads - 1) * WAITING_CHUNKS_PER_THREAD;
        let mut offset = 0;

        let (view, compressed, tally) = (&self.view, &mut self.compressed, &mut self.tally);
        let result: Result<(), StreamError> = self.decompressor.decompress_stream(
            |input| {
                let len = ((end.0 - next.0) as usize).min(STREAM_INPUT_LEN);
                input.extend_from_slice(view.read_at(next, len, compressed)?);
                next = next.after(len as u64);
                Ok(if next == end {
                    StreamInput::End
                } else {
                    StreamInput::MoreFollows
                })
            },
            |output| {
                if shared.queue.is_stopped() {
                    return Err(Error::Cancelled.into());
                }
                let start = offset;
                offset += output.len() as u64;
                if offset > file.entry.size() {
                    return Err(StreamError::Corrupt);
                }
                if shared.queue.has_waiting_follow_ups(crowd) {
                    write_chunk(shared, large_file, start, output, tally)?;
                } else {
                    shared.queue.push_follow_ups([DecodedChunk {
                        large_file,
                        offset: start,
                        bytes: shared.buffer_with(output),
                    }]);
                }
                Ok(())
            },
        );
        match result {
            Ok(()) if offset == file.entry.size() => Ok(()),
            Ok(()) | Err(StreamError::Corrupt) => Err(file.entry.damaged()),
            Err(StreamError::Other(error)) => Err(error),
        }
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
    let file = &shared.files[shared.plan.large_files[large_file].file];
    let output = &shared.outputs[large_file];
    let writer = output.writer(file, shared.target)?;
    writer.write_at(content, offset)?;
    let part: Range<u64> = offset..offset + content.len() as u64;
    if let Some(outcome) = output.part_done(file, writer, part, checksum)? {
        tally.count(outcome, file.entry);
    }
    shared
        .progress
        .advance(content.len() as u64, file.entry.name());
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
