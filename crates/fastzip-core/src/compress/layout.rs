use std::collections::BTreeMap;

use super::scan::ScannedEntry;
use super::worker::{CompressedBlock, CompressedUnit, UnitContent};
use crate::format::{
    ArchiveOffset, BlockRecord, BlockSize, CompressedLen, EncodedContent, IndexedFile, Method,
    SizesPlacement, put_archive_end, put_index,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LargeFileHeaders {
    FilledInAfterContent,
    BeforeContentWithDescriptor,
}

pub(super) struct PlacedBytes {
    pub(super) offset: ArchiveOffset,
    pub(super) bytes: Vec<u8>,
    pub(super) completes_unit: bool,
}

struct FinishedEntry {
    entry: usize,
    offset: ArchiveOffset,
    content: EncodedContent,
    sizes: SizesPlacement,
}

struct OpenFile {
    header_offset: ArchiveOffset,
    compressed: u64,
    crc: crc32fast::Hasher,
    blocks: Vec<BlockRecord>,
}

pub(super) struct Layout<'s> {
    entries: &'s [ScannedEntry<'s>],
    headers: LargeFileHeaders,
    next_unit: usize,
    waiting: BTreeMap<usize, CompressedUnit>,
    end: ArchiveOffset,
    open_file: Option<OpenFile>,
    finished: Vec<FinishedEntry>,
    indexed: Vec<IndexedFile>,
}

impl<'s> Layout<'s> {
    pub(super) fn new(entries: &'s [ScannedEntry<'s>], headers: LargeFileHeaders) -> Self {
        Self {
            entries,
            headers,
            next_unit: 0,
            waiting: BTreeMap::new(),
            end: ArchiveOffset::default(),
            open_file: None,
            finished: Vec::with_capacity(entries.len()),
            indexed: Vec::new(),
        }
    }

    pub(super) fn place(&mut self, unit_index: usize, unit: CompressedUnit) -> Vec<PlacedBytes> {
        self.waiting.insert(unit_index, unit);
        let mut placed = Vec::new();
        while let Some(unit) = self.waiting.remove(&self.next_unit) {
            self.next_unit += 1;
            match unit.content {
                UnitContent::Entries(packed) => {
                    let start = self.end;
                    self.finished
                        .extend(packed.into_iter().map(|packed| FinishedEntry {
                            entry: packed.entry,
                            offset: start.after(packed.offset_in_unit),
                            content: packed.content,
                            sizes: SizesPlacement::InHeader,
                        }));
                    self.append(unit.bytes, true, &mut placed);
                }
                UnitContent::Block(block) => self.place_block(block, unit.bytes, &mut placed),
            }
        }
        placed
    }

    fn append(&mut self, bytes: Vec<u8>, completes_unit: bool, placed: &mut Vec<PlacedBytes>) {
        let offset = self.end;
        self.end = offset.after(bytes.len() as u64);
        placed.push(PlacedBytes {
            offset,
            bytes,
            completes_unit,
        });
    }

    fn place_block(
        &mut self,
        block: CompressedBlock,
        bytes: Vec<u8>,
        placed: &mut Vec<PlacedBytes>,
    ) {
        let description = &self.entries[block.entry].description;
        if block.is_first {
            self.open_file = Some(OpenFile {
                header_offset: self.end,
                compressed: 0,
                crc: crc32fast::Hasher::new(),
                blocks: Vec::new(),
            });
            match self.headers {
                LargeFileHeaders::FilledInAfterContent => {
                    self.end = self.end.after(description.local_header_len() as u64);
                }
                LargeFileHeaders::BeforeContentWithDescriptor => {
                    let unknown = EncodedContent {
                        method: block.method,
                        crc32: 0,
                        compressed: CompressedLen(0),
                    };
                    let mut header = Vec::new();
                    description.put_local_header(
                        &unknown,
                        SizesPlacement::InDescriptorAfterContent,
                        &mut header,
                    );
                    self.append(header, false, placed);
                }
            }
        }

        let Some(mut open) = self.open_file.take() else {
            unreachable!("the first block of a file opens it");
        };
        open.compressed += bytes.len() as u64;
        open.blocks.push(BlockRecord {
            compressed: bytes.len() as u32,
            crc32: block.crc.clone().finalize(),
        });
        open.crc.combine(&block.crc);
        self.append(bytes, true, placed);
        if block.is_last {
            self.finish_file(block, open, placed);
        } else {
            self.open_file = Some(open);
        }
    }

    fn finish_file(
        &mut self,
        block: CompressedBlock,
        open: OpenFile,
        placed: &mut Vec<PlacedBytes>,
    ) {
        let description = &self.entries[block.entry].description;
        let content = EncodedContent {
            method: block.method,
            crc32: open.crc.finalize(),
            compressed: CompressedLen(open.compressed),
        };
        let mut bytes = Vec::new();
        let sizes = match self.headers {
            LargeFileHeaders::FilledInAfterContent => {
                description.put_local_header(&content, SizesPlacement::InHeader, &mut bytes);
                placed.push(PlacedBytes {
                    offset: open.header_offset,
                    bytes,
                    completes_unit: false,
                });
                SizesPlacement::InHeader
            }
            LargeFileHeaders::BeforeContentWithDescriptor => {
                description.put_descriptor(&content, &mut bytes);
                self.append(bytes, false, placed);
                SizesPlacement::InDescriptorAfterContent
            }
        };
        if block.method == Method::Deflated {
            self.indexed.push(IndexedFile {
                header_offset: open.header_offset,
                compressed: content.compressed,
                crc32: content.crc32,
                blocks: open.blocks,
            });
        }
        self.finished.push(FinishedEntry {
            entry: block.entry,
            offset: open.header_offset,
            content,
            sizes,
        });
    }

    pub(super) fn into_archive_end(self) -> PlacedBytes {
        let mut bytes = Vec::new();
        put_index(&self.indexed, BlockSize::STANDARD, &mut bytes);
        let index_len = bytes.len();
        for finished in &self.finished {
            self.entries[finished.entry].description.put_central_header(
                &finished.content,
                finished.sizes,
                finished.offset,
                &mut bytes,
            );
        }
        let directory_len = (bytes.len() - index_len) as u64;
        put_archive_end(
            self.end.after(index_len as u64),
            directory_len,
            self.finished.len() as u64,
            &mut bytes,
        );
        PlacedBytes {
            offset: self.end,
            bytes,
            completes_unit: false,
        }
    }
}
