use std::fs::File;
use std::ops::Range;

use super::plan::{LargeFile, WorkUnit};
use super::scan::{Content, ScannedEntry};
use crate::codec::{
    BlockCompressor, BlockPosition, IncompressibleProbe, SAMPLE_LEN_BYTES, compress_or_store,
    put_stored_block,
};
use crate::error::{Action, IoContext};
use crate::format::{
    BlockSize, CompressedLen, EncodedContent, Method, SizesPlacement, UncompressedLen,
};
use crate::storage::PositionalFile;
use crate::{Error, Level};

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
}

pub(super) struct CompressedBlock {
    pub(super) entry: usize,
    pub(super) method: Method,
    pub(super) is_first: bool,
    pub(super) is_last: bool,
    pub(super) crc: crc32fast::Hasher,
}

pub(super) struct Worker<'s, C> {
    entries: &'s [ScannedEntry<'s>],
    large_files: &'s [LargeFile],
    compressor: Option<C>,
    probe: IncompressibleProbe<C>,
    read_buffer: Vec<u8>,
}

impl<'s, C: BlockCompressor> Worker<'s, C> {
    pub(super) fn new(
        entries: &'s [ScannedEntry<'s>],
        large_files: &'s [LargeFile],
        level: Level,
    ) -> Self {
        Self {
            entries,
            large_files,
            compressor: level.effort().map(C::new),
            probe: IncompressibleProbe::new(),
            read_buffer: vec![0; BlockSize::STANDARD.bytes()],
        }
    }

    pub(super) fn compress(
        &mut self,
        unit: &WorkUnit,
        bytes: Vec<u8>,
    ) -> Result<CompressedUnit, Error> {
        match unit {
            WorkUnit::Batch(entries) => self.compress_batch(entries.clone(), bytes),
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
            let content = self.pack_entry(&self.entries[entry], &mut bytes)?;
            packed.push(PackedEntry {
                entry,
                offset_in_unit,
                content,
            });
        }
        Ok(CompressedUnit {
            bytes,
            content: UnitContent::Entries(packed),
        })
    }

    fn pack_entry(
        &mut self,
        entry: &ScannedEntry<'_>,
        bytes: &mut Vec<u8>,
    ) -> Result<EncodedContent, Error> {
        let description = &entry.description;
        let input = match &entry.content {
            Content::Nothing => &[][..],
            Content::Memory(content) => content,
            Content::File(path) => {
                let buffer = &mut self.read_buffer[..description.size.0 as usize];
                let file = File::open(path).during(Action::Read, path)?;
                let len = file.read_up_to(buffer, 0).during(Action::Read, path)?;
                if len < buffer.len() {
                    return Err(Error::ChangedWhileReading(path.clone()));
                }
                buffer
            }
        };

        let header_start = bytes.len();
        let content_start = header_start + description.local_header_len();
        bytes.resize(content_start, 0);
        let is_deflated = match &mut self.compressor {
            Some(compressor) if !input.is_empty() && !self.probe.finds_no_savings_in(input) => {
                compressor.compress_block(input, BlockPosition::Last, bytes);
                bytes.len() - content_start < input.len()
            }
            _ => false,
        };
        let method = if is_deflated {
            Method::Deflated
        } else {
            bytes.truncate(content_start);
            bytes.extend_from_slice(input);
            Method::Stored
        };
        let content = EncodedContent {
            method,
            crc32: crc32fast::hash(input),
            compressed: CompressedLen((bytes.len() - content_start) as u64),
        };

        let mut header = Vec::with_capacity(content_start - header_start);
        description.put_local_header(&content, SizesPlacement::InHeader, &mut header);
        bytes[header_start..content_start].copy_from_slice(&header);
        Ok(content)
    }

    fn compress_block(
        &mut self,
        large_file: &LargeFile,
        block: u64,
        mut bytes: Vec<u8>,
    ) -> Result<CompressedUnit, Error> {
        let entry = &self.entries[large_file.entry];
        let size = entry.description.size;
        let source = BlockSource::open(entry)?;
        let method = match self.compressor {
            None => Method::Stored,
            Some(_) => large_file.method_or_decide(|| self.choose_method(&source, size))?,
        };
        let start = BlockSize::STANDARD.start_of(block);
        let len = BlockSize::STANDARD.len_of(block, size);
        let input = source.read(start, len, &mut self.read_buffer)?;
        let position = BlockPosition::of(block, large_file.block_count);

        let mut crc = crc32fast::Hasher::new();
        crc.update(input);
        match (&mut self.compressor, method) {
            (Some(compressor), Method::Deflated) => {
                if self.probe.finds_no_savings_in(input) {
                    put_stored_block(input, position, &mut bytes);
                } else {
                    compress_or_store(compressor, input, position, &mut bytes);
                }
            }
            _ => bytes.extend_from_slice(input),
        }
        Ok(CompressedUnit {
            bytes,
            content: UnitContent::Block(CompressedBlock {
                entry: large_file.entry,
                method,
                is_first: block == 0,
                is_last: position == BlockPosition::Last,
                crc,
            }),
        })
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

enum BlockSource<'a> {
    Memory(&'a [u8]),
    File(File, &'a std::path::PathBuf),
}

impl<'a> BlockSource<'a> {
    fn open(entry: &'a ScannedEntry<'_>) -> Result<Self, Error> {
        Ok(match &entry.content {
            Content::Nothing => Self::Memory(&[]),
            Content::Memory(content) => Self::Memory(content),
            Content::File(path) => Self::File(File::open(path).during(Action::Read, path)?, path),
        })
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
