use std::ops::Range;

use super::plan::{Plan, SelectedFile, WorkUnit};
use super::target::{LargeOutput, Outcome, Target};
use crate::Error;
use crate::archive::{Archive, Entry, decode};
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
        let span =
            shared
                .archive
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
                None => shared.archive.read_content(entry, &mut oversized_header)?,
            };
            let content = decode(entry, compressed, &mut self.decompressor, &mut self.content)?;
            let outcome = shared.target.write_whole(file, content)?;
            self.tally.count(outcome, entry);
            shared.progress.advance(entry.size(), entry.name());
        }
        Ok(())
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

        let start = shared
            .archive
            .content_start(file.entry, &mut self.compressed)?
            .after(large.block_starts[block]);
        let compressed =
            shared
                .archive
                .read_at(start, record.compressed as usize, &mut self.compressed)?;
        if self.content.len() < len {
            self.content.resize(len, 0);
        }
        let content = &mut self.content[..len];
        let position = BlockPosition::of(block as u64, blocks.len() as u64);
        self.decompressor
            .decompress_block(compressed, position, content)
            .map_err(|_| damaged())?;
        let mut checksum = crc32fast::Hasher::new();
        checksum.update(content);
        if checksum.clone().finalize() != record.crc32 {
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
        let offset = BlockSize::STANDARD.start_of(block);
        let len = BlockSize::STANDARD.len_of(block, UncompressedLen(file.entry.size()));
        let start = shared
            .archive
            .content_start(file.entry, &mut self.compressed)?
            .after(offset);
        let content = shared.archive.read_at(start, len, &mut self.compressed)?;
        let mut checksum = crc32fast::Hasher::new();
        checksum.update(content);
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
        let mut next = shared
            .archive
            .content_start(file.entry, &mut self.compressed)?;
        let end = next.after(file.entry.compressed_size());
        let crowd = shared.threads * WAITING_CHUNKS_PER_THREAD;
        let mut offset = 0;

        let (compressed, tally) = (&mut self.compressed, &mut self.tally);
        let result: Result<(), StreamError> = self.decompressor.decompress_stream(
            |input| {
                let len = ((end.0 - next.0) as usize).min(STREAM_INPUT_LEN);
                input.extend_from_slice(shared.archive.read_at(next, len, compressed)?);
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
                let chunk = DecodedChunk {
                    large_file,
                    offset,
                    bytes: output.to_vec(),
                };
                offset += output.len() as u64;
                if offset > file.entry.size() {
                    return Err(StreamError::Corrupt);
                }
                if let Err(chunk) = shared.queue.push_unless_crowded(chunk, crowd) {
                    write_chunk(shared, &chunk, tally)?;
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

    pub(super) fn write_chunk(&mut self, chunk: &DecodedChunk) -> Result<(), Error> {
        write_chunk(self.shared, chunk, &mut self.tally)
    }
}

fn write_chunk(
    shared: &Shared<'_, '_>,
    chunk: &DecodedChunk,
    tally: &mut Tally,
) -> Result<(), Error> {
    if chunk.bytes.is_empty() {
        return Ok(());
    }
    let mut checksum = crc32fast::Hasher::new();
    checksum.update(&chunk.bytes);
    write_part(
        shared,
        chunk.large_file,
        chunk.offset,
        &chunk.bytes,
        checksum,
        tally,
    )
}

fn write_part(
    shared: &Shared<'_, '_>,
    large_file: usize,
    offset: u64,
    content: &[u8],
    checksum: crc32fast::Hasher,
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
