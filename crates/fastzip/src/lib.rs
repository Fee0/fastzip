//! Fast, parallel ZIP compression and extraction in pure Rust.
//!
//! ```no_run
//! use fastzip::{Archive, Compressor, Extractor, Level};
//!
//! fn main() -> fastzip::Result<()> {
//!     Compressor::new()
//!         .level(Level::SMALLEST)
//!         .exclude("target")
//!         .compress(["my-folder"], "backup.zip")?;
//!
//!     let archive = Archive::open("backup.zip")?;
//!     Extractor::new().extract(&archive, "restored")?;
//!     Ok(())
//! }
//! ```
//!
//! [`compress`] and [`extract`] do the same with default settings in one call.
//! [`Archive`] lists entries and reads them into memory.

#![deny(
    clippy::dbg_macro,
    clippy::disallowed_methods,
    clippy::print_stderr,
    clippy::print_stdout
)]

mod archive;
mod buffers;
mod checksum;
mod codec;
mod compress;
mod engine;
mod error;
mod extract;
mod filter;
mod folder_tree;
mod format;
mod naming;
mod options;
mod processors;
mod progress;
mod resume;
mod storage;
mod sync;
#[cfg(test)]
mod test_support;
mod text;

pub use archive::{Archive, ArchiveReader, Entry};
pub use compress::{CompressSummary, Compressor, Input, compress};
pub use error::{Action, Counted, Error, FormatError, Result};
pub use extract::{ExtractSummary, Extractor, extract};
pub use folder_tree::{Folder, FolderId, FolderTree};
pub use format::{EntryKind, Method};
pub use naming::{
    ARCHIVE_EXTENSION, ExtractionFolder, archive_name_from_input, default_archive_name,
    has_archive_extension,
};
pub use options::{ExistingFiles, Level, Threads, Timestamps};
pub use progress::{CancelToken, Event, Warning};
pub use text::{bytes_per_second, format_size, format_speed, without_control_characters};
