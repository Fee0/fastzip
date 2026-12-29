use crate::checksum::crc32;
use std::collections::HashMap;

use super::bytes::{Cursor, PutLittleEndian};
use super::{ArchiveOffset, BlockSize, CheckedEntry, CompressedLen, Method};
use crate::FormatError;

const MARKER: [u8; 4] = *b"FZIX";
const VERSION: u16 = 1;
pub(crate) const INDEX_FOOTER_LEN: usize = 26;
const CHECKED_FOOTER_LEN: usize = 16;
const FILE_RECORD_LEN: usize = 24;
const BLOCK_RECORD_LEN: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BlockRecord {
    pub(crate) compressed: u32,
    pub(crate) crc32: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct IndexedFile {
    pub(crate) header_offset: ArchiveOffset,
    pub(crate) compressed: CompressedLen,
    pub(crate) crc32: u32,
    pub(crate) blocks: Vec<BlockRecord>,
}

pub(crate) fn put_index(files: &[IndexedFile], out: &mut Vec<u8>) {
    if files.is_empty() {
        return;
    }
    let start = out.len();
    for file in files {
        out.put_u64(file.header_offset.0);
        out.put_u64(file.compressed.0);
        out.put_u32(file.crc32);
        out.put_u32(file.blocks.len() as u32);
        for block in &file.blocks {
            out.put_u32(block.compressed);
            out.put_u32(block.crc32);
        }
    }
    let body_len = (out.len() - start) as u64;
    out.put_u32(BlockSize::STANDARD.field());
    out.put_u32(files.len() as u32);
    out.put_u64(body_len);
    let crc32 = crc32(&out[start..]);
    out.put_u32(crc32);
    out.put_u16(VERSION);
    out.extend_from_slice(&MARKER);
}

pub(crate) fn index_len_from_footer(footer: &[u8; INDEX_FOOTER_LEN]) -> Option<u64> {
    let (checked, fixed) = footer.split_at(CHECKED_FOOTER_LEN);
    let mut fixed = Cursor::new(fixed);
    fixed.skip(4).ok()?;
    if fixed.u16().ok()? != VERSION || fixed.take(MARKER.len()).ok()? != MARKER {
        return None;
    }
    let mut checked = Cursor::new(checked);
    checked.skip(8).ok()?;
    checked.u64().ok()?.checked_add(INDEX_FOOTER_LEN as u64)
}

#[derive(Debug)]
pub(crate) struct UnusableIndex;

impl From<FormatError> for UnusableIndex {
    fn from(_: FormatError) -> Self {
        Self
    }
}

#[derive(Debug)]
pub(crate) struct VerifiedIndex {
    pub(crate) block_size: BlockSize,
    blocks_by_file: HashMap<ArchiveOffset, Vec<BlockRecord>>,
}

impl VerifiedIndex {
    pub(crate) fn none() -> Self {
        Self {
            block_size: BlockSize::STANDARD,
            blocks_by_file: HashMap::new(),
        }
    }

    pub(crate) fn blocks_of(&self, entry: &CheckedEntry) -> Option<&[BlockRecord]> {
        self.blocks_by_file
            .get(&entry.claimed().header_offset)
            .map(Vec::as_slice)
    }

    pub(crate) fn verify(index: &[u8], entries: &[CheckedEntry]) -> Result<Self, UnusableIndex> {
        let (body, footer) = index
            .split_last_chunk::<INDEX_FOOTER_LEN>()
            .ok_or(UnusableIndex)?;
        if index_len_from_footer(footer) != Some(index.len() as u64) {
            return Err(UnusableIndex);
        }
        let mut footer = Cursor::new(footer);
        let block_size = BlockSize::from_archive(footer.u32()?).ok_or(UnusableIndex)?;
        let file_count = footer.u32()?;
        footer.skip(8)?;
        if footer.u32()? != crc32(&index[..body.len() + CHECKED_FOOTER_LEN]) {
            return Err(UnusableIndex);
        }

        let mut unmatched: HashMap<ArchiveOffset, &CheckedEntry> = entries
            .iter()
            .filter(|entry| block_size.count_in(entry.claimed().size) > 1)
            .map(|entry| (entry.claimed().header_offset, entry))
            .collect();
        let mut files = Cursor::new(body);
        let mut blocks_by_file = HashMap::new();
        for _ in 0..file_count {
            let file = parse_file(&mut files)?;
            let entry = unmatched.remove(&file.header_offset).ok_or(UnusableIndex)?;
            if !describes(&file, entry, block_size) {
                return Err(UnusableIndex);
            }
            blocks_by_file.insert(file.header_offset, file.blocks);
        }
        if !files.is_empty() {
            return Err(UnusableIndex);
        }
        Ok(Self {
            block_size,
            blocks_by_file,
        })
    }
}

fn parse_file(cursor: &mut Cursor<'_>) -> Result<IndexedFile, UnusableIndex> {
    let mut record = Cursor::new(cursor.take(FILE_RECORD_LEN)?);
    let header_offset = ArchiveOffset(record.u64()?);
    let compressed = CompressedLen(record.u64()?);
    let crc32 = record.u32()?;
    let block_count = record.u32()? as usize;
    let blocks = cursor
        .take(
            block_count
                .checked_mul(BLOCK_RECORD_LEN)
                .ok_or(UnusableIndex)?,
        )?
        .as_chunks::<BLOCK_RECORD_LEN>()
        .0
        .iter()
        .map(|block| {
            let mut block = Cursor::new(block);
            Ok(BlockRecord {
                compressed: block.u32()?,
                crc32: block.u32()?,
            })
        })
        .collect::<Result<_, FormatError>>()?;
    Ok(IndexedFile {
        header_offset,
        compressed,
        crc32,
        blocks,
    })
}

fn describes(file: &IndexedFile, entry: &CheckedEntry, block_size: BlockSize) -> bool {
    let claimed = entry.claimed();
    let compressed_sum: u64 = file.blocks.iter().map(|b| u64::from(b.compressed)).sum();
    claimed.content.method == Method::Deflated
        && !claimed.is_encrypted
        && file.compressed == claimed.content.compressed
        && file.crc32 == claimed.content.crc32
        && file.blocks.len() as u64 == block_size.count_in(claimed.size)
        && file
            .blocks
            .iter()
            .all(|block| block.compressed as usize <= 2 * block_size.bytes())
        && compressed_sum == claimed.content.compressed.0
}
