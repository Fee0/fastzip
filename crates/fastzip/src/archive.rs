use crate::checksum::{Crc32, crc32};
use crate::sync::IgnorePoison;
use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;
use std::fs::File;
use std::io::Write;
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::SystemTime;

use crate::codec::{
    BlockDecompressor, BlockPosition, CorruptData, DefaultDecompressor, StreamRest,
};
use crate::error::{Action, IoContext};
use crate::filter::last_component;
use crate::format::{
    ArchiveOffset, CheckedEntry, DirectoryLocation, INDEX_FOOTER_LEN, LOCAL_HEADER_FIXED_LEN,
    LONGEST_ARCHIVE_END, VerifiedIndex, check_entries, content_start_in_local_entry,
    index_len_from_footer, locate_directory, parse_directory,
};
use crate::storage::{PositionalFile, independent_handle};
use crate::{EntryKind, Error, ExtractSummary, Extractor, FormatError, Method};

const LARGEST_IDLE_BUFFER_BYTES: usize = 1 << 20;
pub(crate) const LONGEST_CHUNK_BYTES: usize = 1 << 20;
const CACHE_FRIENDLY_CHUNK_LEN: usize = 512 << 10;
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
            Self::File { file, path } => read_file(file, path, start, len, buffer),
        }
    }

    fn independent_handle(&self) -> Option<File> {
        match self {
            Self::Memory(_) => None,
            Self::File { file, .. } => independent_handle(file).ok(),
        }
    }
}

fn read_file<'b>(
    file: &File,
    path: &Path,
    start: u64,
    len: usize,
    buffer: &'b mut Vec<u8>,
) -> Result<&'b [u8], Error> {
    if buffer.len() < len {
        *buffer = vec![0; len];
    }
    let buffer = &mut buffer[..len];
    file.read_exactly_at(buffer, start)
        .during(Action::Read, path)?;
    Ok(buffer)
}

/// A file, folder or symlink in an archive.
#[derive(Clone)]
pub struct Entry(CheckedEntry);

impl fmt::Debug for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Entry")
            .field("name", &self.name())
            .field("kind", &self.kind())
            .field("size", &self.size())
            .field("compressed_size", &self.compressed_size())
            .field("method", &self.method())
            .finish_non_exhaustive()
    }
}

impl Entry {
    /// The full name in the archive, with `/` between folders.
    pub fn name(&self) -> &str {
        self.0.name()
    }

    /// The last part of the name, without its folders.
    pub fn file_name(&self) -> &str {
        last_component(self.name().trim_end_matches('/'))
    }

    pub fn kind(&self) -> EntryKind {
        self.0.claimed().kind
    }

    /// The size after decompression, as stated by the archive.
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

    /// The modification time, if the archive holds a valid one.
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

    pub(crate) fn content_start(&self, local_header: &[u8]) -> Result<ArchiveOffset, Error> {
        let start = self
            .header_offset()
            .after(content_start_in_local_entry(local_header)? as u64);
        if start.after(self.compressed_size()) > self.0.end_limit() {
            return Err(FormatError::OverlappingEntries(self.name().to_owned()).into());
        }
        Ok(start)
    }

    pub(crate) fn expected_len_in_archive(&self) -> u64 {
        let expected = LOCAL_HEADER_FIXED_LEN as u64
            + self.name().len() as u64
            + EXPECTED_LOCAL_EXTRA_LEN
            + self.compressed_size();
        expected.min(self.0.end_limit().0 - self.header_offset().0)
    }
}

/// An opened archive. It can be shared between threads.
pub struct Archive<'a> {
    source: Source<'a>,
    file_len: u64,
    bytes_before_archive: u64,
    entries: Vec<Entry>,
    index: VerifiedIndex,
    positions_by_name: OnceLock<HashMap<Box<str>, usize>>,
    idle_readers: Mutex<Vec<IdleReader>>,
}

impl fmt::Debug for Archive<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Archive")
            .field("entry_count", &self.entries.len())
            .field("file_len", &self.file_len)
            .finish_non_exhaustive()
    }
}

impl Archive<'static> {
    /// Opens an archive and reads its list of entries, but no content yet.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        let path = path.as_ref().to_path_buf();
        let file = File::open(&path).during(Action::Read, &path)?;
        Self::from_source(Source::File { file, path })
    }
}

impl<'a> Archive<'a> {
    /// Opens an archive that is already in memory.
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
            file_len: len,
            bytes_before_archive: directory.bytes_before_archive,
            entries: entries.into_iter().map(Entry).collect(),
            index,
            positions_by_name: OnceLock::new(),
            idle_readers: Mutex::new(Vec::new()),
        })
    }

    /// All entries, in the order of the archive.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The size of the archive itself in bytes.
    pub fn file_len(&self) -> u64 {
        self.file_len
    }

    /// The name of the folder that holds everything, if there is one.
    pub fn only_top_folder(&self) -> Option<&str> {
        let mut top_folders = self
            .entries
            .iter()
            .map(|entry| entry.name().split_once('/').map(|(top, _)| top));
        let first = top_folders.next()??;
        top_folders.all(|top| top == Some(first)).then_some(first)
    }

    /// Finds an entry by its full name. If several share the name, the last one is returned.
    pub fn entry(&self, name: &str) -> Option<&Entry> {
        let positions = self.positions_by_name.get_or_init(|| {
            self.entries
                .iter()
                .enumerate()
                .map(|(position, entry)| (entry.name().into(), position))
                .collect()
        });
        positions.get(name).map(|&position| &self.entries[position])
    }

    /// Reads one entry into memory. For many entries, [`reader`](Self::reader) is faster.
    pub fn read(&self, name: &str) -> Result<Vec<u8>, Error> {
        let entry = self
            .entry(name)
            .ok_or_else(|| Error::NoSuchEntry(name.to_owned()))?;
        let mut reader = self.reader();
        let content = reader.read(entry)?;
        refuse_impossible_allocation(content.len(), name)?;
        Ok(content.to_vec())
    }

    /// A reader that reuses its buffers. Use one per thread.
    pub fn reader(&self) -> ArchiveReader<'_> {
        let idle = self.idle_readers().pop();
        let IdleReader { handle, scratch } = idle.unwrap_or_else(|| IdleReader {
            handle: self.source.independent_handle(),
            scratch: Box::new(Scratch::new()),
        });
        ArchiveReader {
            view: ArchiveView {
                archive: self,
                handle,
            },
            scratch: ManuallyDrop::new(scratch),
        }
    }

    fn idle_readers(&self) -> MutexGuard<'_, Vec<IdleReader>> {
        self.idle_readers.lock().ignore_poison()
    }

    /// Checks all entries for damage without writing anything.
    pub fn verify(&self) -> Result<ExtractSummary, Error> {
        Extractor::new().verify(self)
    }

    pub(crate) fn index(&self) -> &VerifiedIndex {
        &self.index
    }

    pub(crate) fn view(&self) -> ArchiveView<'_> {
        ArchiveView {
            archive: self,
            handle: self.source.independent_handle(),
        }
    }
}

pub(crate) struct ArchiveView<'r> {
    archive: &'r Archive<'r>,
    handle: Option<File>,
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

impl ArchiveView<'_> {
    pub(crate) fn inflate_in_chunks<D: BlockDecompressor>(
        &self,
        entry: &Entry,
        longest_chunk: usize,
        compressed: &mut Vec<u8>,
        decompressor: &mut D,
        mut emit: impl FnMut(u64, &[u8]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut next = self.content_start(entry, compressed)?;
        let end = next.after(entry.compressed_size());
        let mut done_len = 0;
        let mut emit_checked = |content: &[u8]| {
            let offset = done_len;
            done_len += content.len() as u64;
            if done_len > entry.size() {
                return Err(StreamError::Corrupt);
            }
            Ok(emit(offset, content)?)
        };
        decompressor.start_stream(longest_chunk);
        let mut result = Ok(());
        let mut rest = StreamRest::MoreFollows;
        while result.is_ok() && rest == StreamRest::MoreFollows {
            let len = (end.0 - next.0).min(LONGEST_CHUNK_BYTES as u64) as usize;
            let input = self.read_at(next, len, compressed)?;
            next = next.after(len as u64);
            rest = StreamRest::after(next.0, end.0);
            result = decompressor.continue_stream(input, rest, &mut emit_checked);
        }
        match result {
            Ok(()) if done_len == entry.size() => Ok(()),
            Ok(()) | Err(StreamError::Corrupt) => Err(entry.damaged()),
            Err(StreamError::Other(error)) => Err(error),
        }
    }

    fn copy_in_chunks(
        &self,
        entry: &Entry,
        buffer: &mut Vec<u8>,
        mut emit: impl FnMut(&[u8]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut next = self.content_start(entry, buffer)?;
        let end = next.after(entry.compressed_size());
        while next < end {
            let len = (end.0 - next.0).min(LONGEST_CHUNK_BYTES as u64) as usize;
            emit(self.read_at(next, len, buffer)?)?;
            next = next.after(len as u64);
        }
        Ok(())
    }

    pub(crate) fn read_at<'b>(
        &'b self,
        start: ArchiveOffset,
        len: usize,
        buffer: &'b mut Vec<u8>,
    ) -> Result<&'b [u8], Error> {
        let start = start.0 + self.archive.bytes_before_archive;
        match (&self.archive.source, &self.handle) {
            (Source::File { path, .. }, Some(handle)) => {
                read_file(handle, path, start, len, buffer)
            }
            (source, _) => source.read(start, len, buffer),
        }
    }

    pub(crate) fn content_start(
        &self,
        entry: &Entry,
        buffer: &mut Vec<u8>,
    ) -> Result<ArchiveOffset, Error> {
        let header = self.read_at(entry.header_offset(), LOCAL_HEADER_FIXED_LEN, buffer)?;
        entry.content_start(header)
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

struct Scratch {
    decompressor: DefaultDecompressor,
    compressed: Vec<u8>,
    content: Vec<u8>,
}

impl Scratch {
    fn new() -> Self {
        Self {
            decompressor: DefaultDecompressor::new(),
            compressed: Vec::new(),
            content: Vec::new(),
        }
    }

    fn release_large_buffers(&mut self) {
        for buffer in [&mut self.compressed, &mut self.content] {
            if buffer.capacity() > LARGEST_IDLE_BUFFER_BYTES {
                *buffer = Vec::new();
            }
        }
    }
}

struct IdleReader {
    handle: Option<File>,
    scratch: Box<Scratch>,
}

/// Reads entries one after another, reusing its buffers.
pub struct ArchiveReader<'r> {
    view: ArchiveView<'r>,
    scratch: ManuallyDrop<Box<Scratch>>,
}

impl fmt::Debug for ArchiveReader<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ArchiveReader").finish_non_exhaustive()
    }
}

impl ArchiveReader<'_> {
    /// Reads an entry into the internal buffer and verifies its checksum.
    pub fn read(&mut self, entry: &Entry) -> Result<&[u8], Error> {
        entry.refuse_unsupported()?;
        let scratch = &mut **self.scratch;
        let compressed = self.view.read_content(entry, &mut scratch.compressed)?;
        decode(
            entry,
            compressed,
            &mut scratch.decompressor,
            &mut scratch.content,
        )
    }

    /// Writes the content of an entry to `output` piece by piece.
    ///
    /// The checksum is only known at the end, so `output` may hold damaged data if this fails.
    pub fn read_to(&mut self, entry: &Entry, output: &mut impl Write) -> Result<(), Error> {
        entry.refuse_unsupported()?;
        let scratch = &mut **self.scratch;
        let mut checksum = Crc32::default();
        let mut write = |content: &[u8]| {
            checksum.append(Crc32::of(content));
            output.write_all(content).map_err(Error::Output)
        };
        match entry.method() {
            Method::Deflated => self.view.inflate_in_chunks(
                entry,
                CACHE_FRIENDLY_CHUNK_LEN,
                &mut scratch.compressed,
                &mut scratch.decompressor,
                |_, content| write(content),
            )?,
            _ => self
                .view
                .copy_in_chunks(entry, &mut scratch.compressed, write)?,
        }
        if checksum.value() == entry.crc32() {
            Ok(())
        } else {
            Err(entry.damaged())
        }
    }
}

impl Drop for ArchiveReader<'_> {
    fn drop(&mut self) {
        // SAFETY: this is the only take, and nothing uses the field after `drop`.
        let mut scratch = unsafe { ManuallyDrop::take(&mut self.scratch) };
        scratch.release_large_buffers();
        self.view.archive.idle_readers().push(IdleReader {
            handle: self.view.handle.take(),
            scratch,
        });
    }
}

fn refuse_impossible_allocation(len: usize, name: &str) -> Result<(), Error> {
    let mut trial = Vec::<u8>::new();
    let outcome = trial.try_reserve_exact(len);
    std::hint::black_box(&trial);
    outcome.map_err(|_| Error::DoesNotFitInMemory(name.to_owned()))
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
                refuse_impossible_allocation(len, entry.name())?;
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
    if crc32(content) == entry.crc32() {
        Ok(content)
    } else {
        Err(entry.damaged())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::DefaultDecompressor;
    use crate::format::tests::deflated_entry_that_claims;

    #[test]
    fn a_size_that_cannot_fit_into_memory_is_an_error_instead_of_a_crash() {
        let entry = Entry(deflated_entry_that_claims(usize::MAX as u64 / 4));
        let mut buffer = Vec::new();
        let outcome = decode(&entry, &[], &mut DefaultDecompressor::new(), &mut buffer);
        assert!(matches!(outcome, Err(Error::DoesNotFitInMemory(_))));
    }
}
