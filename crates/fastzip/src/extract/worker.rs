use crate::buffers::BufferPool;
use crate::checksum::Crc32;
use crate::sync::IgnorePoison;
use std::sync::{Mutex, MutexGuard};

use super::ExtractSummary;
use super::chain::SplitStream;
use super::large_write::{FinishedBlock, IsPiece, LargeFileWriting};
use super::plan::{Plan, SelectedFile, WorkUnit};
use super::split_worker::{ConfirmedPiece, write_follow_up};
use super::target::{Outcome, Target};
use crate::Error;
use crate::archive::{Archive, ArchiveView, Entry, LONGEST_CHUNK_BYTES, decode};
use crate::codec::{BlockDecompressor, BlockPosition};
use crate::engine::WorkQueue;
use crate::format::{ArchiveOffset, BlockRecord, BlockSize, UncompressedLen};
use crate::progress::Progress;
use crate::resume::Filler;

const WAITING_CHUNKS_PER_THREAD: usize = 4;

pub(super) enum FollowUp {
    Chunk {
        large_file: usize,
        offset: u64,
        bytes: Vec<u8>,
    },
    ConfirmedChunk {
        offset: u64,
        bytes: Vec<u8>,
    },
    Piece(ConfirmedPiece),
}

pub(super) struct Shared<'r, 'c> {
    pub(super) archive: &'r Archive<'r>,
    pub(super) files: &'r [SelectedFile<'r>],
    pub(super) plan: &'r Plan,
    pub(super) target: &'r Target,
    pub(super) queue: WorkQueue<'c, FollowUp>,
    pub(super) progress: &'r Progress<'r>,
    pub(super) threads: usize,
    pub(super) spare_buffers: BufferPool,
    pub(super) summary: Mutex<ExtractSummary>,
}

impl<'r, 'c> Shared<'r, 'c> {
    pub(super) fn writing(&self, large_file: usize) -> LargeFileWriting<'_, 'r, 'c> {
        LargeFileWriting {
            shared: self,
            large_file,
        }
    }

    pub(super) fn large_file(&self, large_file: usize) -> &'r SelectedFile<'r> {
        &self.files[self.plan.large_files[large_file].file]
    }

    pub(super) fn count_skipped_large_files(&self) {
        for &file in &self.plan.skipped_large_files {
            let entry = self.files[file].entry;
            self.summary().count(Outcome::SkippedExisting, entry);
            self.progress.advance(entry.size(), entry.name());
        }
    }

    pub(super) fn summary(&self) -> MutexGuard<'_, ExtractSummary> {
        self.summary.lock().ignore_poison()
    }

    pub(super) fn split_stream(&self) -> &SplitStream {
        let Some(split) = &self.plan.split_stream else {
            unreachable!("pieces are planned only together with a split stream");
        };
        split
    }

    pub(super) fn finish_block(&self, block: FinishedBlock) {
        match block.is_piece {
            IsPiece::Yes => {
                self.split_stream().buffers.put_back(block.bytes);
                self.queue.close_units(1);
            }
            IsPiece::No => self.spare_buffers.put_back(block.bytes),
        }
    }

    pub(super) fn buffer_with(&self, content: &[u8]) -> Vec<u8> {
        let mut buffer = self.spare_buffers.take_empty();
        buffer.extend_from_slice(content);
        buffer
    }
}

impl ExtractSummary {
    pub(super) fn count(&mut self, outcome: Outcome, entry: &Entry) {
        match outcome {
            Outcome::Extracted => {
                self.files += 1;
                self.output_bytes += entry.size();
            }
            Outcome::SkippedExisting => self.skipped_existing += 1,
        }
    }

    fn add(&mut self, batch: &Self) {
        self.files += batch.files;
        self.output_bytes += batch.output_bytes;
        self.skipped_existing += batch.skipped_existing;
    }
}

pub(super) struct Worker<'r, 'c, D> {
    pub(super) shared: &'r Shared<'r, 'c>,
    pub(super) view: ArchiveView<'r>,
    pub(super) filler: Option<Filler>,
    decompressor: D,
    compressed: Vec<u8>,
    content: Vec<u8>,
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
        }
    }

    pub(super) fn extract(&mut self, unit: &WorkUnit) -> Result<(), Error> {
        match unit {
            WorkUnit::Batch(files) => self.extract_batch(&self.shared.files[files.clone()]),
            WorkUnit::IndexedBlock {
                large_file,
                block,
                start_in_content,
                record,
            } => self.extract_indexed_block(*large_file, *block, *start_in_content, *record),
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
        let mut batch = ExtractSummary::default();
        for file in files {
            if shared.target.skips(file) {
                batch.count(Outcome::SkippedExisting, file.entry);
                shared
                    .progress
                    .advance(file.entry.size(), file.entry.name());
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
            batch.count(outcome, entry);
            shared.progress.advance(entry.size(), entry.name());
        }
        shared.summary().add(&batch);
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

    fn extract_indexed_block(
        &mut self,
        large_file: usize,
        block: u64,
        start_in_content: u64,
        record: BlockRecord,
    ) -> Result<(), Error> {
        let shared = self.shared;
        let entry = shared.large_file(large_file).entry;
        let block_size = shared.archive.index().block_size;
        let size = UncompressedLen(entry.size());
        let offset = block_size.start_of(block);
        let len = block_size.len_of(block, size);
        let part = offset..offset + len as u64;
        let writing = shared.writing(large_file);
        let place = writing.place_if_in_order(part.clone());
        let damaged = || Error::DamagedContent {
            name: entry.name().to_owned(),
            bytes: part.clone(),
        };

        let start = self.content_start(large_file)?.after(start_in_content);
        let compressed =
            self.view
                .read_at(start, record.compressed as usize, &mut self.compressed)?;
        if self.content.len() < len {
            self.content.resize(len, 0);
        }
        let content = &mut self.content[..len];
        let position = BlockPosition::of(block, block_size.count_in(size));
        self.decompressor
            .decompress_block(compressed, position, content)
            .map_err(|_| damaged())?;
        let checksum = Crc32::of(content);
        if checksum.value() != record.crc32 {
            return Err(damaged());
        }
        writing.write_block(place, offset, content, checksum)
    }

    fn extract_stored_block(&mut self, large_file: usize, block: u64) -> Result<(), Error> {
        let shared = self.shared;
        let file = shared.large_file(large_file);
        let offset = BlockSize::STORED_COPY.start_of(block);
        let len = BlockSize::STORED_COPY.len_of(block, UncompressedLen(file.entry.size()));
        let writing = shared.writing(large_file);
        let place = writing.place_if_in_order(offset..offset + len as u64);
        let start = self.content_start(large_file)?.after(offset);
        let content = self.view.read_at(start, len, &mut self.compressed)?;
        let checksum = Crc32::of(content);
        writing.write_block(place, offset, content, checksum)
    }

    fn extract_stream(&mut self, large_file: usize) -> Result<(), Error> {
        let shared = self.shared;
        let entry = shared.large_file(large_file).entry;
        let writing = shared.writing(large_file);
        let crowd = (shared.threads - 1) * WAITING_CHUNKS_PER_THREAD;
        self.view.inflate_in_chunks(
            entry,
            LONGEST_CHUNK_BYTES,
            &mut self.compressed,
            &mut self.decompressor,
            |offset, content| {
                if content.is_empty() {
                    return Ok(());
                }
                if shared.queue.is_stopped() {
                    return Err(Error::Cancelled);
                }
                if shared.queue.has_waiting_follow_ups(crowd) {
                    return writing.write_part(offset, content, Crc32::of(content));
                }
                shared.queue.push_follow_ups([FollowUp::Chunk {
                    large_file,
                    offset,
                    bytes: shared.buffer_with(content),
                }]);
                Ok(())
            },
        )?;
        if entry.size() == 0 {
            writing.write_part(0, &[], Crc32::default())?;
        }
        Ok(())
    }

    pub(super) fn write(&mut self, follow_up: FollowUp) -> Result<(), Error> {
        write_follow_up(self.shared, follow_up, &mut self.filler)
    }
}

fn content_within<'b>(span: &'b [u8], entry: &Entry) -> Result<Option<&'b [u8]>, Error> {
    let start = (entry.content_start(span)?.0 - entry.header_offset().0) as usize;
    Ok(span.get(start..start + entry.compressed_size() as usize))
}
