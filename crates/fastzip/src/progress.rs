use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::text::shown;
use crate::{Error, Result};

/// A progress update.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Event<'a> {
    Started {
        total_bytes: u64,
    },
    /// `done_bytes` counts uncompressed bytes. `entry` is one of the files being worked on.
    Advanced {
        done_bytes: u64,
        entry: &'a str,
    },
}

/// Something was skipped or changed, but the operation went on. Can be displayed as text.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Warning {
    SkippedArchiveItself(PathBuf),
    SkippedSpecialFile(PathBuf),
    SymlinkNotCreated(PathBuf),
    SkippedUnsafeSymlink { name: String, target: String },
    SymlinkLeavesArchive(PathBuf),
    Renamed { name: String, path: PathBuf },
}

impl std::fmt::Display for Warning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SkippedArchiveItself(path) => {
                write!(f, "skipped '{}': it is the archive itself", shown(path))
            }
            Self::SkippedSpecialFile(path) => {
                write!(f, "skipped '{}': not a regular file", shown(path))
            }
            Self::Renamed { name, path } => {
                write!(f, "'{name}' is stored as '{}'", shown(path))
            }
            Self::SkippedUnsafeSymlink { name, target } => write!(
                f,
                "skipped the symlink '{name}': its target '{target}' is not inside the extracted folder"
            ),
            Self::SymlinkLeavesArchive(path) => write!(
                f,
                "the symlink '{}' points to something outside the archive, so extracting will skip it",
                shown(path)
            ),
            Self::SymlinkNotCreated(path) => write!(
                f,
                "skipped '{}': this system did not allow creating the symlink",
                shown(path)
            ),
        }
    }
}

/// Cancels a running operation from another thread. Clones share the same state.
#[derive(Clone, Debug, Default)]
pub struct CancelToken {
    is_cancelled: Arc<AtomicBool>,
}

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.is_cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.is_cancelled.load(Ordering::Relaxed)
    }

    pub(crate) fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }
}

pub(crate) type EventHandler<'h> = Box<dyn Fn(Event<'_>) + Send + Sync + 'h>;

pub(crate) struct Progress<'a> {
    handler: Option<&'a EventHandler<'a>>,
    done_bytes: AtomicU64,
}

impl<'a> Progress<'a> {
    pub(crate) fn start(handler: Option<&'a EventHandler<'a>>, total_bytes: u64) -> Self {
        if let Some(handler) = handler {
            handler(Event::Started { total_bytes });
        }
        Self {
            handler,
            done_bytes: AtomicU64::new(0),
        }
    }

    pub(crate) fn advance(&self, bytes: u64, entry: &str) {
        if let Some(handler) = self.handler {
            let done_bytes = self.done_bytes.fetch_add(bytes, Ordering::Relaxed) + bytes;
            handler(Event::Advanced { done_bytes, entry });
        }
    }
}
