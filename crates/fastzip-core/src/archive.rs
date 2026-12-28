use std::borrow::Cow;
use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::SystemTime;

use crate::codec::{BlockDecompressor, BlockPosition, DefaultDecompressor};
use crate::error::{Action, IoContext};
use crate::format::{
    ArchiveOffset, CheckedEntry, DirectoryLocation, INDEX_FOOTER_LEN, LOCAL_HEADER_FIXED_LEN,
    LONGEST_ARCHIVE_END, VerifiedIndex, check_entries, content_start_in_local_entry,
    index_len_from_footer, locate_directory, parse_directory,
};
use crate::storage::PositionalFile;
use crate::{EntryKind, Error, ExtractSummary, Extractor, FormatError, Method};

const EXPECTED_LOCAL_EXTRA_LEN: u64 = 64;

pub(crate) enum Source<'a> {
    Memory(Cow<'a, [u8]>),
    File { file: File, path: PathBuf },
}

impl Source<'_> {
    fn len(&self) -> Result<u64, Error> {
        match self {
            Self::Memory(bytes) => Ok(bytes.len() as u64),
            Self::File { file, path } => file
                .metadata()
                .map(|metadata| metadata.len())
                .during(Action::Read, path),
        }
    }

    fn read<'b>(
        &'b self,
        start: u64,
        len: usize,
        buffer: &'b mut Vec<u8>,
    ) -> Result<&'b [u8], Error> {
        match self {
            Self::Memory(bytes) => {
                let start = usize::try_from(start).map_err(|_| FormatError::Truncated)?;
                let end = start.checked_add(len).ok_or(FormatError::Truncated)?;
                Ok(bytes.get(start..end).ok_or(FormatError::Truncated)?)
            }
            Self::File { file, path } => {
                if buffer.len() < len {
                    buffer.resize(len, 0);
                }
                let buffer = &mut buffer[..len];
                file.read_exactly_at(buffer, start)
                    .during(Action::Read, path)?;
                Ok(buffer)
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Entry(CheckedEntry);

impl Entry {
    pub fn name(&self) -> &str {
        &self.0.claimed().name
    }

    pub fn kind(&self) -> EntryKind {
        self.0.claimed().kind
    }

    pub fn size(&self) -> u64 {
        self.0.claimed().size.0
    }

    pub fn compressed_size(&self) -> u64 {
        self.0.claimed().content.compressed.0
    }

    pub fn method(&self) -> Method {
        self.0.claimed().content.method
    }

    pub fn crc32(&self) -> u32 {
        self.0.claimed().content.crc32
    }

    pub fn modified(&self) -> Option<SystemTime> {
        self.0.claimed().modified.to_system_time()
    }

    pub fn unix_permissions(&self) -> Option<u32> {
        self.0.claimed().permissions
    }

    pub fn is_encrypted(&self) -> bool {
        self.0.claimed().is_encrypted
    }

    pub(crate) fn checked(&self) -> &CheckedEntry {
        &self.0
    }

    pub(crate) fn header_offset(&self) -> ArchiveOffset {
        self.0.claimed().header_offset
    }

    pub(crate) fn refuse_unsupported(&self) -> Result<(), Error> {
        if self.is_encrypted() {
            return Err(Error::Encrypted(self.name().to_owned()));
        }
        match self.method() {
            Method::Stored | Method::Deflated => Ok(()),
            method @ Method::Other(_) => Err(Error::UnsupportedMethod {
                name: self.name().to_owned(),
                method,
            }),
        }
    }

    pub(crate) fn damaged(&self) -> Error {
        Error::DamagedContent {
            name: self.name().to_owned(),
            bytes: 0..self.size(),
        }
    }

    pub(crate) fn expected_len_in_archive(&self) -> u64 {
        let expected = LOCAL_HEADER_FIXED_LEN as u64
            + self.name().len() as u64
            + EXPECTED_LOCAL_EXTRA_LEN
            + self.compressed_size();
        expected.min(self.0.end_limit().0 - self.header_offset().0)
    }
}

pub struct Archive<'a> {
    source: Source<'a>,
    directory: DirectoryLocation,
    entries: Vec<Entry>,
    index: VerifiedIndex,
    positions_by_name: OnceLock<HashMap<String, usize>>,
}

impl Archive<'static> {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        let path = path.as_ref().to_path_buf();
        let file = File::open(&path).during(Action::Read, &path)?;
        Self::from_source(Source::File { file, path })
    }
}

impl<'a> Archive<'a> {
    pub fn from_bytes(bytes: impl Into<Cow<'a, [u8]>>) -> Result<Self, Error> {
        Self::from_source(Source::Memory(bytes.into()))
    }

    fn from_source(source: Source<'a>) -> Result<Self, Error> {
        let mut buffer = Vec::new();
        let len = source.len()?;
        let tail_len = len.min(LONGEST_ARCHIVE_END as u64);
        let tail_start = len - tail_len;
        let tail = source.read(tail_start, tail_len as usize, &mut buffer)?;
        let directory = locate_directory(tail, tail_start)?;

        let directory_len = usize::try_from(directory.len).map_err(|_| FormatError::Truncated)?;
        let bytes = source.read(directory.start_in_file, directory_len, &mut buffer)?;
        let claimed = parse_directory(bytes, directory.entry_count)?;
        let entries = check_entries(claimed, directory.start_in_archive())?;
        let index = read_index(&source, &directory, &entries)?.unwrap_or_else(VerifiedIndex::none);
        Ok(Self {
            source,
            directory,
            entries: entries.into_iter().map(Entry).collect(),
            index,
            positions_by_name: OnceLock::new(),
        })
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn entry(&self, name: &str) -> Option<&Entry> {
        let positions = self.positions_by_name.get_or_init(|| {
            self.entries
                .iter()
                .enumerate()
                .map(|(position, entry)| (entry.name().to_owned(), position))
                .collect()
        });
        positions.get(name).map(|&position| &self.entries[position])
    }

    pub fn read(&self, name: &str) -> Result<Vec<u8>, Error> {
        let entry = self
            .entry(name)
            .ok_or_else(|| Error::NoSuchEntry(name.to_owned()))?;
        self.reader().read(entry).map(<[u8]>::to_vec)
    }

    pub fn reader(&self) -> ArchiveReader<'_> {
        ArchiveReader {
            archive: self,
            decompressor: DefaultDecompressor::new(),
            compressed: Vec::new(),
            content: Vec::new(),
        }
    }

    pub fn verify(&self) -> Result<ExtractSummary, Error> {
        Extractor::new().verify(self)
    }

    pub(crate) fn index(&self) -> &VerifiedIndex {
        &self.index
    }

    pub(crate) fn read_at<'b>(
        &'b self,
        start: ArchiveOffset,
        len: usize,
        buffer: &'b mut Vec<u8>,
    ) -> Result<&'b [u8], Error> {
        self.source
            .read(start.0 + self.directory.bytes_before_archive, len, buffer)
    }

    pub(crate) fn content_start(
        &self,
        entry: &Entry,
        buffer: &mut Vec<u8>,
    ) -> Result<ArchiveOffset, Error> {
        let header = self.read_at(entry.header_offset(), LOCAL_HEADER_FIXED_LEN, buffer)?;
        let start = entry
            .header_offset()
            .after(content_start_in_local_entry(header)? as u64);
        if start.after(entry.compressed_size()) > entry.checked().end_limit() {
            return Err(FormatError::OverlappingEntries(entry.name().to_owned()).into());
        }
        Ok(start)
    }

    pub(crate) fn read_content<'b>(
        &'b self,
        entry: &Entry,
        buffer: &'b mut Vec<u8>,
    ) -> Result<&'b [u8], Error> {
        let len = usize::try_from(entry.compressed_size()).map_err(|_| FormatError::Truncated)?;
        let start = self.content_start(entry, buffer)?;
        self.read_at(start, len, buffer)
    }
}

fn read_index(
    source: &Source<'_>,
    directory: &DirectoryLocation,
    entries: &[CheckedEntry],
) -> Result<Option<VerifiedIndex>, Error> {
    let Some(footer_start) = directory
        .start_in_archive()
        .0
        .checked_sub(INDEX_FOOTER_LEN as u64)
    else {
        return Ok(None);
    };
    let mut buffer = Vec::new();
    let footer = source.read(
        footer_start + directory.bytes_before_archive,
        INDEX_FOOTER_LEN,
        &mut buffer,
    )?;
    let index_len = footer.first_chunk().and_then(index_len_from_footer);
    let Some((len, start)) =
        index_len.and_then(|len| Some((len, directory.start_in_archive().0.checked_sub(len)?)))
    else {
        return Ok(None);
    };
    let Ok(len) = usize::try_from(len) else {
        return Ok(None);
    };
    let index = source.read(start + directory.bytes_before_archive, len, &mut buffer)?;
    Ok(VerifiedIndex::verify(index, entries).ok())
}

pub struct ArchiveReader<'r> {
    archive: &'r Archive<'r>,
    decompressor: DefaultDecompressor,
    compressed: Vec<u8>,
    content: Vec<u8>,
}

impl ArchiveReader<'_> {
    pub fn read(&mut self, entry: &Entry) -> Result<&[u8], Error> {
        entry.refuse_unsupported()?;
        let compressed = self.archive.read_content(entry, &mut self.compressed)?;
        let content = decode(entry, compressed, &mut self.decompressor, &mut self.content)?;
        Ok(content)
    }
}

pub(crate) fn decode<'b, D: BlockDecompressor>(
    entry: &Entry,
    compressed: &'b [u8],
    decompressor: &mut D,
    buffer: &'b mut Vec<u8>,
) -> Result<&'b [u8], Error> {
    let content = match entry.method() {
        Method::Deflated => {
            let len = usize::try_from(entry.size()).map_err(|_| FormatError::Truncated)?;
            if buffer.len() < len {
                *buffer = vec![0; len];
            }
            let content = &mut buffer[..len];
            decompressor
                .decompress_block(compressed, BlockPosition::Last, content)
                .map_err(|_| entry.damaged())?;
            content
        }
        _ => compressed,
    };
    if crc32fast::hash(content) == entry.crc32() {
        Ok(content)
    } else {
        Err(entry.damaged())
    }
}
