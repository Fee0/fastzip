use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::Method;
use crate::text::shown;

/// The result of every fallible function in this library.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Why an operation failed. Can be displayed as text.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("cannot {action} '{}': {source}", shown(path))]
    Io {
        action: Action,
        path: PathBuf,
        source: io::Error,
    },
    #[error("cannot write the output: {0}")]
    Output(#[source] io::Error),
    #[error("'{}' already exists", shown(.0))]
    AlreadyExists(PathBuf),
    #[error("the folder '{}' does not exist", shown(.0))]
    NoSuchFolder(PathBuf),
    #[error("'{}' is a file, not a folder", shown(.0))]
    NotAFolder(PathBuf),
    #[error("'{}' became shorter while it was being compressed", shown(.0))]
    ChangedWhileReading(PathBuf),
    #[error("cannot use '{0}' as a name in the archive")]
    UnsupportedName(String),
    #[error("two inputs have the same name in the archive: '{0}'")]
    DuplicateName(String),
    #[error("there is nothing to compress")]
    NothingToCompress,
    #[error("the compression level must be between 0 and 9, not {0}")]
    InvalidLevel(u8),
    #[error("'{0}' would be extracted outside the target folder or is not a valid file name here")]
    UnsafePath(String),
    #[error("'{name}' is damaged between bytes {} and {}", bytes.start, bytes.end)]
    DamagedContent { name: String, bytes: Range<u64> },
    #[error("'{0}' does not fit into memory")]
    DoesNotFitInMemory(String),
    #[error("'{0}' is encrypted, which is not supported")]
    Encrypted(String),
    #[error("'{name}' uses an unsupported compression method: {method}")]
    UnsupportedMethod { name: String, method: Method },
    #[error("there is no '{0}' in the archive")]
    NoSuchEntry(String),
    #[error("the archive holds {actual} {counted}, more than the limit of {limit}")]
    LimitExceeded {
        counted: Counted,
        actual: u64,
        limit: u64,
    },
    #[error(transparent)]
    Format(#[from] FormatError),
    #[error("cancelled")]
    Cancelled,
}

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

/// What was being done when reading or writing failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Action {
    Read,
    Create,
    Write,
    List,
}

impl std::fmt::Display for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Read => "read",
            Self::Create => "create",
            Self::Write => "write",
            Self::List => "list",
        })
    }
}

/// Which limit was exceeded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Counted {
    Entries,
    Bytes,
}

impl std::fmt::Display for Counted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Entries => "entries",
            Self::Bytes => "bytes",
        })
    }
}

pub(crate) trait IoContext<T> {
    fn during(self, action: Action, path: &Path) -> Result<T>;
}

impl<T> IoContext<T> for io::Result<T> {
    fn during(self, action: Action, path: &Path) -> Result<T> {
        self.map_err(|source| Error::Io {
            action,
            path: path.to_path_buf(),
            source,
        })
    }
}
