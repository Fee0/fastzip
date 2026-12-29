use crate::checksum::Crc32;
use std::fs::File;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use super::plan::{LargeFile, WorkUnit};
use super::scan::{Content, ScannedEntry, modified_time};
use crate::codec::{
    BlockCompressor, BlockPosition, IncompressibleProbe, SAMPLE_LEN_BYTES, compress_or_store,
    put_stored_block,
};
use crate::error::{Action, IoContext};
use crate::format::{
    BlockSize, CompressedLen, EncodedContent, EntryDescription, Method, SizesPlacement,
    UncompressedLen,
};
use crate::storage::{PositionalFile, independent_handle};
use crate::{CancelToken, Error, Level};

const SAMPLES_PER_LARGE_FILE: u64 = 16;

pub(super) struct CompressedUnit {
    pub(super) bytes: Vec<u8>,
    pub(super) content: UnitContent,
}

pub(super) enum UnitContent {
    Entries(Vec<PackedEntry>),
    Block(CompressedBlock),
}

pub(super) struct PackedEntry {
    pub(super) entry: usize,
    pub(super) offset_in_unit: u64,
    pub(super) content: EncodedContent,
    pub(super) corrected_description: Option<EntryDescription>,
}

pub(super) struct CompressedBlock {
    pub(super) entry: usize,
    pub(super) method: Method,
    pub(super) is_last: bool,
    pub(super) crc: Crc32,
}

pub(super) struct Worker<'s, C> {
    entries: &'s [ScannedEntry<'s>],
    large_files: &'s [LargeFile],
    compressor: Option<C>,
    probe: IncompressibleProbe<C>,
    read_buffer: Vec<u8>,
    cancel: &'s CancelToken,
    own_handle: Option<OwnHandle>,
}

struct OwnHandle {
    entry: usize,
    file: Arc<File>,
}

impl<'s, C: BlockCompressor> Worker<'s, C> {
    pub(super) fn new(
        entries: &'s [ScannedEntry<'s>],
        large_files: &'s [LargeFile],
        level: Level,
        cancel: &'s CancelToken,
    ) -> Self {
        Self {
            entries,
            large_files,
            compressor: level.effort().map(C::new),
            probe: IncompressibleProbe::new(),
            read_buffer: vec![0; BlockSize::STANDARD.bytes()],
            cancel,
            own_handle: None,
        }
    }

    pub(super) fn compress(
        &mut self,
        unit: &WorkUnit,
        bytes: Vec<u8>,
    ) -> Result<CompressedUnit, Error> {
        match unit {
            WorkUnit::Batch(entries) => {
                self.own_handle = None;
                self.compress_batch(entries.clone(), bytes)
            }
            WorkUnit::Block { large_file, block } => {
                self.compress_block(&self.large_files[*large_file], *block, bytes)
            }
        }
    }

    fn compress_batch(
        &mut self,
        range: Range<usize>,
        mut bytes: Vec<u8>,
    ) -> Result<CompressedUnit, Error> {
        let mut packed = Vec::with_capacity(range.len());
        for entry in range {
            let offset_in_unit = bytes.len() as u64;
            let scanned = &self.entries[entry];
            let source = BlockSource::open(scanned)?;
            let corrected_description = source.corrected(&scanned.description)?;
            let description = corrected_description
                .as_ref()
                .unwrap_or(&scanned.description);
            let content = self.pack_entry(description, &source, &mut bytes)?;
            packed.push(PackedEntry {
                entry,
                offset_in_unit,
                content,
                corrected_description,
            });
        }
        Ok(CompressedUnit {
            bytes,
            content: UnitContent::Entries(packed),
        })
    }

    fn pack_entry(
        &mut self,
        description: &EntryDescription,
        source: &BlockSource<'_>,
        bytes: &mut Vec<u8>,
    ) -> Result<EncodedContent, Error> {
        let header_start = bytes.len();
        let content_start = header_start + description.local_header_len();
        bytes.resize(content_start, 0);
        let (method, crc) = if BlockSize::STANDARD.count_in(description.size) > 1 {
            self.pack_blocks(description.size, source, bytes)?
        } else {
            self.pack_whole(description.size, source, bytes)?
        };
        let content = EncodedContent {
            method,
            crc32: crc.value(),
            compressed: CompressedLen((bytes.len() - content_start) as u64),
        };

        let mut header = Vec::with_capacity(content_start - header_start);
        description.put_local_header(&content, SizesPlacement::InHeader, &mut header);
        bytes[header_start..content_start].copy_from_slice(&header);
        Ok(content)
    }

    fn pack_whole(
        &mut self,
        size: UncompressedLen,
        source: &BlockSource<'_>,
        bytes: &mut Vec<u8>,
    ) -> Result<(Method, Crc32), Error> {
        let input = source.read(0, size.0 as usize, &mut self.read_buffer)?;
        let content_start = bytes.len();
        let crc = Crc32::of(input);
        if let Some(compressor) = &mut self.compressor
            && !input.is_empty()
            && !self.probe.finds_no_savings_in(input)
        {
            compressor.compress_block(input, BlockPosition::Last, bytes);
            if bytes.len() - content_start < input.len() {
                return Ok((Method::Deflated, crc));
            }
            bytes.truncate(content_start);
        }
        bytes.extend_from_slice(input);
        Ok((Method::Stored, crc))
    }

    fn pack_blocks(
        &mut self,
        size: UncompressedLen,
        source: &BlockSource<'_>,
        bytes: &mut Vec<u8>,
    ) -> Result<(Method, Crc32), Error> {
        let method = match self.compressor {
            None => Method::Stored,
            Some(_) => Method::Deflated,
        };
        let block_count = BlockSize::STANDARD.count_in(size);
        let mut crc = Crc32::default();
        for block in 0..block_count {
            self.cancel.check()?;
            let start = BlockSize::STANDARD.start_of(block);
            let len = BlockSize::STANDARD.len_of(block, size);
            let input = source.read(start, len, &mut self.read_buffer)?;
            crc.append(Crc32::of(input));
            let position = BlockPosition::of(block, block_count);
            append_block(
                input,
                position,
                method,
                &mut self.compressor,
                &mut self.probe,
                bytes,
            );
        }
        Ok((method, crc))
    }

    fn compress_block(
        &mut self,
        large_file: &LargeFile,
        block: u64,
        mut bytes: Vec<u8>,
    ) -> Result<CompressedUnit, Error> {
        let entry = &self.entries[large_file.entry];
        let size = entry.description.size;
        let source = self.source_of_block(large_file, entry)?;
        let method = match self.compressor {
            None => Method::Stored,
            Some(_) => large_file.method_or_decide(|| self.choose_method(&source, size))?,
        };
        let start = BlockSize::STANDARD.start_of(block);
        let len = BlockSize::STANDARD.len_of(block, size);
        let input = source.read(start, len, &mut self.read_buffer)?;
        let position = BlockPosition::of(block, large_file.block_count);

        let crc = Crc32::of(input);
        append_block(
            input,
            position,
            method,
            &mut self.compressor,
            &mut self.probe,
            &mut bytes,
        );
        Ok(CompressedUnit {
            bytes,
            content: UnitContent::Block(CompressedBlock {
                entry: large_file.entry,
                method,
                is_last: position == BlockPosition::Last,
                crc,
            }),
        })
    }

    fn source_of_block(
        &mut self,
        large_file: &LargeFile,
        entry: &'s ScannedEntry<'_>,
    ) -> Result<BlockSource<'s>, Error> {
        let Content::File(path) = &entry.content else {
            return BlockSource::open(entry);
        };
        let shared =
            large_file.file_for_one_block(|| File::open(path).during(Action::Read, path))?;
        let file = match &self.own_handle {
            Some(own) if own.entry == large_file.entry => Arc::clone(&own.file),
            _ => {
                let file = independent_handle(&shared).map_or(shared, Arc::new);
                self.own_handle = Some(OwnHandle {
                    entry: large_file.entry,
                    file: Arc::clone(&file),
                });
                file
            }
        };
        Ok(BlockSource::File(file, path))
    }

    fn choose_method(
        &mut self,
        source: &BlockSource<'_>,
        size: UncompressedLen,
    ) -> Result<Method, Error> {
        let last_start = size.0 - SAMPLE_LEN_BYTES as u64;
        for sample in 0..SAMPLES_PER_LARGE_FILE {
            let start = last_start / (SAMPLES_PER_LARGE_FILE - 1) * sample;
            let content = source.read(start, SAMPLE_LEN_BYTES, &mut self.read_buffer)?;
            if !self.probe.sample_does_not_shrink(content) {
                return Ok(Method::Deflated);
            }
        }
        Ok(Method::Stored)
    }
}

fn append_block<C: BlockCompressor>(
    input: &[u8],
    position: BlockPosition,
    method: Method,
    compressor: &mut Option<C>,
    probe: &mut IncompressibleProbe<C>,
    bytes: &mut Vec<u8>,
) {
    match (compressor, method) {
        (Some(compressor), Method::Deflated) => {
            if probe.finds_no_savings_in(input) {
                put_stored_block(input, position, bytes);
            } else {
                compress_or_store(compressor, input, position, bytes);
            }
        }
        _ => bytes.extend_from_slice(input),
    }
}

enum BlockSource<'a> {
    Memory(&'a [u8]),
    File(Arc<File>, &'a PathBuf),
}

impl<'a> BlockSource<'a> {
    fn open(entry: &'a ScannedEntry<'_>) -> Result<Self, Error> {
        Ok(match &entry.content {
            Content::Nothing => Self::Memory(&[]),
            Content::Memory(content) => Self::Memory(content),
            Content::File(path) => {
                Self::File(Arc::new(File::open(path).during(Action::Read, path)?), path)
            }
        })
    }

    fn corrected(&self, listed: &EntryDescription) -> Result<Option<EntryDescription>, Error> {
        let Self::File(file, path) = self else {
            return Ok(None);
        };
        let current = file.metadata().during(Action::Read, path)?;
        let size = UncompressedLen(current.len());
        let modified = modified_time(&current);
        let is_outdated = size != listed.size || modified != listed.modified;
        Ok(is_outdated.then(|| EntryDescription {
            size,
            modified,
            ..listed.clone()
        }))
    }

    fn read<'b>(&self, start: u64, len: usize, buffer: &'b mut [u8]) -> Result<&'b [u8], Error>
    where
        'a: 'b,
    {
        match self {
            Self::Memory(content) => Ok(&content[start as usize..start as usize + len]),
            Self::File(file, path) => {
                let buffer = &mut buffer[..len];
                let read = file.read_up_to(buffer, start).during(Action::Read, path)?;
                if read < len {
                    return Err(Error::ChangedWhileReading(path.to_path_buf()));
                }
                Ok(buffer)
            }
        }
    }
}
