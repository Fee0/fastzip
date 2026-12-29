use crate::checksum::Crc32;
use std::collections::BTreeMap;

use super::scan::ScannedEntry;
use super::worker::{CompressedBlock, CompressedUnit, UnitContent};
use crate::format::{
    ArchiveOffset, BlockRecord, CompressedLen, EncodedContent, EntryDescription, IndexedFile,
    Method, SizesPlacement, put_archive_end, put_index,
};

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
    corrected_description: Option<EntryDescription>,
}

struct OpenFile {
    header_offset: ArchiveOffset,
    compressed: u64,
    crc: Crc32,
    blocks: Vec<BlockRecord>,
}

pub(super) struct Layout<'s> {
    entries: &'s [ScannedEntry<'s>],
    large_file_sizes: SizesPlacement,
    next_unit: usize,
    waiting: BTreeMap<usize, CompressedUnit>,
    end: ArchiveOffset,
    open_file: Option<OpenFile>,
    finished: Vec<FinishedEntry>,
    indexed: Vec<IndexedFile>,
}

impl<'s> Layout<'s> {
    pub(super) fn new(entries: &'s [ScannedEntry<'s>], large_file_sizes: SizesPlacement) -> Self {
        Self {
            entries,
            large_file_sizes,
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
                            corrected_description: packed.corrected_description,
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
        let mut open = match self.open_file.take() {
            Some(open) => open,
            None => self.start_file(&block, placed),
        };
        open.compressed += bytes.len() as u64;
        open.blocks.push(BlockRecord {
            compressed: bytes.len() as u32,
            crc32: block.crc.value(),
        });
        open.crc.append(block.crc);
        self.append(bytes, true, placed);
        if block.is_last {
            self.finish_file(block, open, placed);
        } else {
            self.open_file = Some(open);
        }
    }

    fn start_file(&mut self, first: &CompressedBlock, placed: &mut Vec<PlacedBytes>) -> OpenFile {
        let description = &self.entries[first.entry].description;
        let open = OpenFile {
            header_offset: self.end,
            compressed: 0,
            crc: Crc32::default(),
            blocks: Vec::new(),
        };
        match self.large_file_sizes {
            SizesPlacement::InHeader => {
                self.end = self.end.after(description.local_header_len() as u64);
            }
            SizesPlacement::InDescriptorAfterContent => {
                let unknown = EncodedContent {
                    method: first.method,
                    crc32: 0,
                    compressed: CompressedLen(0),
                };
                let mut header = Vec::new();
                description.put_local_header(&unknown, self.large_file_sizes, &mut header);
                self.append(header, false, placed);
            }
        }
        open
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
            crc32: open.crc.value(),
            compressed: CompressedLen(open.compressed),
        };
        let mut bytes = Vec::new();
        match self.large_file_sizes {
            SizesPlacement::InHeader => {
                description.put_local_header(&content, SizesPlacement::InHeader, &mut bytes);
                placed.push(PlacedBytes {
                    offset: open.header_offset,
                    bytes,
                    completes_unit: false,
                });
            }
            SizesPlacement::InDescriptorAfterContent => {
                description.put_descriptor(&content, &mut bytes);
                self.append(bytes, false, placed);
            }
        }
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
            sizes: self.large_file_sizes,
            corrected_description: None,
        });
    }

    pub(super) fn packed_bytes(&self) -> u64 {
        self.finished
            .iter()
            .map(|finished| self.description_of(finished).size.0)
            .sum()
    }

    fn description_of<'a>(&'a self, finished: &'a FinishedEntry) -> &'a EntryDescription {
        finished
            .corrected_description
            .as_ref()
            .unwrap_or(&self.entries[finished.entry].description)
    }

    pub(super) fn into_archive_end(self) -> PlacedBytes {
        let mut bytes = Vec::new();
        put_index(&self.indexed, &mut bytes);
        let index_len = bytes.len();
        for finished in &self.finished {
            let description = self.description_of(finished);
            description.put_central_header(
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
