mod bytes;
mod checked;
mod directory;
mod entry;
mod index;
mod name;
mod quantities;
#[cfg(test)]
pub(crate) mod tests;
mod timestamp;
mod zip64;

pub(crate) use checked::{CheckedEntry, check_entries};
#[cfg(test)]
pub(crate) use directory::EntryCount;
pub(crate) use directory::{
    ClaimedDirectory, DirectoryLocation, LONGEST_ARCHIVE_END, locate_directory, parse_directory,
    put_archive_end,
};
pub(crate) use entry::{
    ClaimedEntry, EncodedContent, EntryDescription, LOCAL_HEADER_FIXED_LEN, SizesPlacement,
    content_start_in_local_entry,
};
pub use entry::{EntryKind, Method};
pub(crate) use index::{
    BlockRecord, INDEX_FOOTER_LEN, IndexedFile, VerifiedIndex, index_len_from_footer, put_index,
};
pub(crate) use name::EntryName;
pub(crate) use quantities::{ArchiveOffset, BlockSize, CompressedLen, UncompressedLen};
pub(crate) use timestamp::Timestamp;

/// Why a file is not a valid ZIP archive.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum FormatError {
    #[error("this is not a zip archive")]
    NotAZip,
    #[error("the archive ends too early")]
    Truncated,
    #[error("the archive's file list is damaged")]
    DamagedDirectory,
    #[error("a file's header is missing")]
    MissingLocalHeader,
    #[error("'{0}' overlaps with other data in the archive")]
    OverlappingEntries(String),
    #[error("'{0}' claims a size its data cannot have")]
    ImpossibleSize(String),
}
