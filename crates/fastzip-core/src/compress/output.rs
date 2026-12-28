use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use tempfile::NamedTempFile;

use super::layout::{LargeFileHeaders, PlacedBytes};
use crate::engine::FollowUpOrder;
use crate::error::{Action, IoContext};
use crate::storage::PositionalFile;
use crate::{Error, ExistingFiles};

pub(super) trait ArchiveOutput: Sync {
    const LARGE_FILE_HEADERS: LargeFileHeaders;
    const WRITE_ORDER: FollowUpOrder;

    fn write(&self, placed: &PlacedBytes) -> io::Result<()>;
}

impl ArchiveOutput for File {
    const LARGE_FILE_HEADERS: LargeFileHeaders = LargeFileHeaders::FilledInAfterContent;
    const WRITE_ORDER: FollowUpOrder = FollowUpOrder::Parallel;

    fn write(&self, placed: &PlacedBytes) -> io::Result<()> {
        self.write_fully_at(&placed.bytes, placed.offset.0)
    }
}

pub(super) struct StreamOutput<W> {
    writer: Mutex<W>,
}

impl<W: Write + Send> StreamOutput<W> {
    pub(super) fn new(writer: W) -> Self {
        Self {
            writer: Mutex::new(writer),
        }
    }

    pub(super) fn into_inner(self) -> W {
        self.writer
            .into_inner()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl<W: Write + Send> ArchiveOutput for StreamOutput<W> {
    const LARGE_FILE_HEADERS: LargeFileHeaders = LargeFileHeaders::BeforeContentWithDescriptor;
    const WRITE_ORDER: FollowUpOrder = FollowUpOrder::OneAtATime;

    fn write(&self, placed: &PlacedBytes) -> io::Result<()> {
        self.writer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .write_all(&placed.bytes)
    }
}

pub(super) struct PendingArchive {
    file: NamedTempFile,
    destination: PathBuf,
}

impl PendingArchive {
    pub(super) fn beside(destination: &Path) -> Result<Self, Error> {
        let folder = match destination.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        let mut builder = tempfile::Builder::new();
        builder.prefix(".fastzip-").suffix(".tmp");
        #[cfg(unix)]
        builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));
        Ok(Self {
            file: builder
                .tempfile_in(folder)
                .during(Action::Create, destination)?,
            destination: destination.to_path_buf(),
        })
    }

    pub(super) fn file(&self) -> &File {
        self.file.as_file()
    }

    pub(super) fn commit(self, existing: ExistingFiles) -> Result<(), Error> {
        let outcome = match existing {
            ExistingFiles::Overwrite => self.file.persist(&self.destination),
            ExistingFiles::Fail | ExistingFiles::Skip => {
                self.file.persist_noclobber(&self.destination)
            }
        };
        match outcome {
            Ok(_) => Ok(()),
            Err(failed) if failed.error.kind() == io::ErrorKind::AlreadyExists => {
                Err(Error::AlreadyExists(self.destination))
            }
            Err(failed) => Err(failed.error).during(Action::Create, &self.destination),
        }
    }
}
