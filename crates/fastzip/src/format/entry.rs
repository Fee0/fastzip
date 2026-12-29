use std::ops::Range;

use crate::checksum::crc32;

use super::bytes::{Cursor, PutLittleEndian};
use super::name::{self, Backslash, EntryName};
use super::zip64::{VERSION_ZIP64, ZIP64_EXTRA_ID, ZipField32, is_escaped_u32};
use super::{ArchiveOffset, CompressedLen, Timestamp, UncompressedLen};
use crate::FormatError;

const LOCAL_SIGNATURE: u32 = 0x0403_4B50;
const CENTRAL_SIGNATURE: u32 = 0x0201_4B50;
const DESCRIPTOR_SIGNATURE: u32 = 0x0807_4B50;
pub(crate) const LOCAL_HEADER_FIXED_LEN: usize = 30;
const EXTRA_FIELD_HEADER_LEN: usize = 4;
const LOCAL_ZIP64_EXTRA_LEN: usize = EXTRA_FIELD_HEADER_LEN + 16;
const UNICODE_NAME_EXTRA_ID: u16 = 0x7075;
const UNICODE_NAME_VERSION: u8 = 1;
const TIMESTAMP_EXTRA_ID: u16 = 0x5455;
const TIMESTAMP_EXTRA_LEN: u16 = 5;
const TIMESTAMP_HAS_MODIFIED: u8 = 1;
const VERSION_DEFLATE: u16 = 20;
const CREATED_ON_DOS: u16 = 0;
const CREATED_ON_UNIX: u16 = 3;
const CREATED_ON_NTFS: u16 = 10;
const FLAG_ENCRYPTED: u16 = 1;
const FLAG_DESCRIPTOR: u16 = 1 << 3;
const FLAG_UTF8: u16 = 1 << 11;
const DOS_DIRECTORY: u32 = 0x10;
const UNIX_TYPE_MASK: u32 = 0o170_000;
const UNIX_TYPE_SYMLINK: u32 = 0o120_000;
const UNIX_TYPE_DIRECTORY: u32 = 0o040_000;
const UNIX_TYPE_FILE: u32 = 0o100_000;
const UNIX_PERMISSIONS_MASK: u32 = 0o777;
const LARGEST_DEFLATE_GROWTH_DIVISOR: u64 = 4096;

/// How an entry is compressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Method {
    Stored,
    Deflated,
    /// A method that fastzip cannot read, with its number from the ZIP specification.
    Other(u16),
}

impl std::fmt::Display for Method {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self {
            Self::Stored => "stored",
            Self::Deflated => "Deflate",
            Self::Other(9) => "Deflate64",
            Self::Other(12) => "BZIP2",
            Self::Other(14) => "LZMA",
            Self::Other(93) => "Zstandard",
            Self::Other(95) => "XZ",
            Self::Other(98) => "PPMd",
            Self::Other(number) => return write!(f, "number {number}"),
        };
        f.write_str(name)
    }
}

impl Method {
    fn from_field(field: u16) -> Self {
        match field {
            0 => Self::Stored,
            8 => Self::Deflated,
            other => Self::Other(other),
        }
    }

    /// The number of this method in the ZIP specification.
    pub fn number(self) -> u16 {
        match self {
            Self::Stored => 0,
            Self::Deflated => 8,
            Self::Other(field) => field,
        }
    }
}

/// What an entry is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EntryKind {
    File,
    Directory,
    Symlink,
}

impl EntryKind {
    fn unix_type(self) -> u32 {
        match self {
            Self::File => UNIX_TYPE_FILE,
            Self::Directory => UNIX_TYPE_DIRECTORY,
            Self::Symlink => UNIX_TYPE_SYMLINK,
        }
    }

    fn dos_attributes(self) -> u32 {
        match self {
            Self::Directory => DOS_DIRECTORY,
            Self::File | Self::Symlink => 0,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct EntryDescription {
    pub(crate) name: EntryName,
    pub(crate) kind: EntryKind,
    pub(crate) permissions: u32,
    pub(crate) modified: Timestamp,
    pub(crate) size: UncompressedLen,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct EncodedContent {
    pub(crate) method: Method,
    pub(crate) crc32: u32,
    pub(crate) compressed: CompressedLen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SizesPlacement {
    InHeader,
    InDescriptorAfterContent,
}

impl EntryDescription {
    pub(crate) fn local_header_len(&self) -> usize {
        let zip64 = if self.may_need_zip64_sizes() {
            LOCAL_ZIP64_EXTRA_LEN
        } else {
            0
        };
        LOCAL_HEADER_FIXED_LEN + self.name.as_str().len() + zip64
    }

    fn may_need_zip64_sizes(&self) -> bool {
        let largest_compressed = self.size.0 + self.size.0 / LARGEST_DEFLATE_GROWTH_DIVISOR;
        largest_compressed >= u32::MAX.into()
    }

    fn version_needed(&self) -> u16 {
        if self.may_need_zip64_sizes() {
            VERSION_ZIP64
        } else {
            VERSION_DEFLATE
        }
    }

    fn flags(&self, sizes: SizesPlacement) -> u16 {
        let utf8 = if self.name.as_str().is_ascii() {
            0
        } else {
            FLAG_UTF8
        };
        match sizes {
            SizesPlacement::InHeader => utf8,
            SizesPlacement::InDescriptorAfterContent => utf8 | FLAG_DESCRIPTOR,
        }
    }

    pub(crate) fn put_local_header(
        &self,
        content: &EncodedContent,
        sizes: SizesPlacement,
        out: &mut Vec<u8>,
    ) {
        let known = match sizes {
            SizesPlacement::InHeader => (content.crc32, content.compressed.0, self.size.0),
            SizesPlacement::InDescriptorAfterContent => (0, 0, 0),
        };
        let (crc32, compressed, uncompressed) = known;
        let has_zip64 = self.may_need_zip64_sizes();
        out.put_u32(LOCAL_SIGNATURE);
        out.put_u16(self.version_needed());
        out.put_u16(self.flags(sizes));
        out.put_u16(content.method.number());
        out.put_u32(self.modified.dos_local_time);
        out.put_u32(crc32);
        if has_zip64 {
            out.put_u32(u32::MAX);
            out.put_u32(u32::MAX);
        } else {
            out.put_u32(compressed as u32);
            out.put_u32(uncompressed as u32);
        }
        out.put_u16(self.name.as_str().len() as u16);
        out.put_u16(if has_zip64 {
            LOCAL_ZIP64_EXTRA_LEN as u16
        } else {
            0
        });
        out.extend_from_slice(self.name.as_str().as_bytes());
        if has_zip64 {
            put_zip64_extra(&[uncompressed, compressed], out);
        }
    }

    pub(crate) fn put_descriptor(&self, content: &EncodedContent, out: &mut Vec<u8>) {
        out.put_u32(DESCRIPTOR_SIGNATURE);
        out.put_u32(content.crc32);
        if self.may_need_zip64_sizes() {
            out.put_u64(content.compressed.0);
            out.put_u64(self.size.0);
        } else {
            out.put_u32(content.compressed.0 as u32);
            out.put_u32(self.size.0 as u32);
        }
    }

    pub(crate) fn put_central_header(
        &self,
        content: &EncodedContent,
        sizes: SizesPlacement,
        header_offset: ArchiveOffset,
        out: &mut Vec<u8>,
    ) {
        let uncompressed = ZipField32::new(self.size.0);
        let compressed = ZipField32::new(content.compressed.0);
        let offset = ZipField32::new(header_offset.0);
        let moved: Vec<u64> = [&uncompressed, &compressed, &offset]
            .into_iter()
            .filter_map(ZipField32::moved)
            .collect();

        let mut extra = Vec::new();
        if !moved.is_empty() {
            put_zip64_extra(&moved, &mut extra);
        }
        if let Some(seconds) = self.modified.unix_seconds {
            extra.put_u16(TIMESTAMP_EXTRA_ID);
            extra.put_u16(TIMESTAMP_EXTRA_LEN);
            extra.push(TIMESTAMP_HAS_MODIFIED);
            extra.extend_from_slice(&seconds.to_le_bytes());
        }
        let version = if moved.is_empty() {
            self.version_needed()
        } else {
            VERSION_ZIP64
        };
        let mode = self.kind.unix_type() | self.permissions & UNIX_PERMISSIONS_MASK;

        out.put_u32(CENTRAL_SIGNATURE);
        out.put_u16(CREATED_ON_UNIX << 8 | version);
        out.put_u16(version);
        out.put_u16(self.flags(sizes));
        out.put_u16(content.method.number());
        out.put_u32(self.modified.dos_local_time);
        out.put_u32(content.crc32);
        out.put_u32(compressed.field());
        out.put_u32(uncompressed.field());
        out.put_u16(self.name.as_str().len() as u16);
        out.put_u16(extra.len() as u16);
        let (comment_len, disk, internal_attributes) = (0, 0, 0);
        out.put_u16(comment_len);
        out.put_u16(disk);
        out.put_u16(internal_attributes);
        out.put_u32(mode << 16 | self.kind.dos_attributes());
        out.put_u32(offset.field());
        out.extend_from_slice(self.name.as_str().as_bytes());
        out.extend_from_slice(&extra);
    }
}

fn put_zip64_extra(values: &[u64], out: &mut Vec<u8>) {
    out.put_u16(ZIP64_EXTRA_ID);
    out.put_u16(size_of_val(values) as u16);
    for &value in values {
        out.put_u64(value);
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ClaimedEntry {
    pub(super) name: Range<usize>,
    pub(crate) kind: EntryKind,
    pub(crate) permissions: Option<u32>,
    pub(crate) modified: Timestamp,
    pub(crate) content: EncodedContent,
    pub(crate) size: UncompressedLen,
    pub(crate) header_offset: ArchiveOffset,
    pub(crate) is_encrypted: bool,
}

impl ClaimedEntry {
    pub(super) fn parse(cursor: &mut Cursor<'_>, names: &mut String) -> Result<Self, FormatError> {
        if cursor.u32()? != CENTRAL_SIGNATURE {
            return Err(FormatError::DamagedDirectory);
        }
        let made_by = cursor.u16()?;
        let _version_needed = cursor.u16()?;
        let flags = cursor.u16()?;
        let method = Method::from_field(cursor.u16()?);
        let dos_local_time = cursor.u32()?;
        let crc32 = cursor.u32()?;
        let compressed_field = cursor.u32()?;
        let uncompressed_field = cursor.u32()?;
        let name_len = cursor.u16()?;
        let extra_len = cursor.u16()?;
        let comment_len = cursor.u16()?;
        let _disk = cursor.u16()?;
        let _internal_attributes = cursor.u16()?;
        let external_attributes = cursor.u32()?;
        let offset_field = cursor.u32()?;
        let raw_name = cursor.take(name_len.into())?;
        let extra = cursor.take(extra_len.into())?;
        let unicode_name = unicode_name(extra, raw_name);
        let name_start = names.len();
        name::decode_onto(
            names,
            unicode_name.unwrap_or(raw_name),
            unicode_name.is_some() || flags & FLAG_UTF8 != 0,
            match made_by >> 8 {
                CREATED_ON_DOS | CREATED_ON_NTFS => Backslash::Separator,
                _ => Backslash::Character,
            },
        );
        let name = name_start..names.len();
        cursor.skip(comment_len.into())?;

        let mut sizes = Zip64Fields {
            uncompressed: uncompressed_field.into(),
            compressed: compressed_field.into(),
            offset: offset_field.into(),
        };
        let unix_seconds = sizes.read_extra_fields(extra)?;
        let unix_mode = (made_by >> 8 == CREATED_ON_UNIX).then_some(external_attributes >> 16);
        Ok(Self {
            kind: kind_of(&names[name.clone()], unix_mode, external_attributes),
            name,
            permissions: unix_mode
                .map(|mode| mode & UNIX_PERMISSIONS_MASK)
                .filter(|&permissions| permissions != 0),
            modified: Timestamp {
                dos_local_time,
                unix_seconds,
            },
            content: EncodedContent {
                method,
                crc32,
                compressed: CompressedLen(sizes.compressed),
            },
            size: UncompressedLen(sizes.uncompressed),
            header_offset: ArchiveOffset(sizes.offset),
            is_encrypted: flags & FLAG_ENCRYPTED != 0,
        })
    }
}

fn unicode_name<'a>(extra: &'a [u8], raw_name: &[u8]) -> Option<&'a [u8]> {
    if raw_name.is_empty() || extra.is_empty() {
        return None;
    }
    let mut fields = Cursor::new(extra);
    while let (Ok(id), Ok(len)) = (fields.u16(), fields.u16()) {
        let data = fields.take(len.into()).ok()?;
        if id == UNICODE_NAME_EXTRA_ID
            && let [UNICODE_NAME_VERSION, a, b, c, d, name @ ..] = data
        {
            let is_current = u32::from_le_bytes([*a, *b, *c, *d]) == crc32(raw_name);
            return (is_current && !name.is_empty() && std::str::from_utf8(name).is_ok())
                .then_some(name);
        }
    }
    None
}

fn kind_of(name: &str, unix_mode: Option<u32>, external_attributes: u32) -> EntryKind {
    let unix_type = unix_mode.map(|mode| mode & UNIX_TYPE_MASK);
    if unix_type == Some(UNIX_TYPE_SYMLINK) {
        EntryKind::Symlink
    } else if name.ends_with('/')
        || unix_type == Some(UNIX_TYPE_DIRECTORY)
        || external_attributes & DOS_DIRECTORY != 0
    {
        EntryKind::Directory
    } else {
        EntryKind::File
    }
}

struct Zip64Fields {
    uncompressed: u64,
    compressed: u64,
    offset: u64,
}

impl Zip64Fields {
    fn read_extra_fields(&mut self, extra: &[u8]) -> Result<Option<i32>, FormatError> {
        let mut unix_seconds = None;
        let mut fields = Cursor::new(extra);
        while let (Ok(id), Ok(len)) = (fields.u16(), fields.u16()) {
            let Ok(data) = fields.take(len.into()) else {
                break;
            };
            match id {
                ZIP64_EXTRA_ID => self.replace_escaped(&mut Cursor::new(data))?,
                TIMESTAMP_EXTRA_ID => {
                    if let [flags, a, b, c, d, ..] = *data
                        && flags & TIMESTAMP_HAS_MODIFIED != 0
                    {
                        unix_seconds = Some(i32::from_le_bytes([a, b, c, d]));
                    }
                }
                _ => {}
            }
        }
        Ok(unix_seconds)
    }

    fn replace_escaped(&mut self, values: &mut Cursor<'_>) -> Result<(), FormatError> {
        for field in [
            &mut self.uncompressed,
            &mut self.compressed,
            &mut self.offset,
        ] {
            if is_escaped_u32(*field as u32) {
                *field = values.u64()?;
            }
        }
        Ok(())
    }
}

pub(crate) fn content_start_in_local_entry(entry: &[u8]) -> Result<usize, FormatError> {
    let mut cursor = Cursor::new(entry);
    if cursor.u32()? != LOCAL_SIGNATURE {
        return Err(FormatError::MissingLocalHeader);
    }
    const FIELDS_BEFORE_NAME_LEN: usize = 22;
    cursor.skip(FIELDS_BEFORE_NAME_LEN)?;
    let name_len = cursor.u16()?;
    let extra_len = cursor.u16()?;
    Ok(LOCAL_HEADER_FIXED_LEN + usize::from(name_len) + usize::from(extra_len))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unicode_extra(raw_name: &[u8], name: &str) -> Vec<u8> {
        let mut extra = vec![0xFE, 0xCA, 0, 0];
        extra.put_u16(UNICODE_NAME_EXTRA_ID);
        extra.put_u16(name.len() as u16 + 5);
        extra.push(UNICODE_NAME_VERSION);
        extra.put_u32(crc32(raw_name));
        extra.extend_from_slice(name.as_bytes());
        extra
    }

    #[test]
    fn a_unicode_name_counts_only_while_it_belongs_to_the_raw_name() {
        let extra = unicode_extra(b"_re.txt", "øre.txt");
        assert_eq!(unicode_name(&extra, b"_re.txt"), Some("øre.txt".as_bytes()));
        assert_eq!(unicode_name(&extra, b"renamed.txt"), None);
        assert_eq!(unicode_name(&extra[..10], b"_re.txt"), None);
    }
}
