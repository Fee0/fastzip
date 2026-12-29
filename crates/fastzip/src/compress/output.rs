use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use tempfile::NamedTempFile;

use super::layout::PlacedBytes;
use crate::error::{Action, IoContext};
use crate::format::SizesPlacement;
use crate::storage::{
    PositionalFile, folder_of, refuse_missing_folder, renamable, temporary_file_beside,
};
use crate::sync::IgnorePoison;
use crate::{Error, ExistingFiles, Result};

const ARCHIVE_PERMISSIONS: u32 = 0o666;

pub(super) trait ArchiveOutput: Sync {
    const LARGE_FILE_SIZES: SizesPlacement;
    const MAX_WRITERS: usize;

    fn write(&self, placed: &PlacedBytes) -> io::Result<()>;
}

impl ArchiveOutput for File {
    const LARGE_FILE_SIZES: SizesPlacement = SizesPlacement::InHeader;
    const MAX_WRITERS: usize = 4;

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
        self.writer.into_inner().ignore_poison()
    }
}

impl<W: Write + Send> ArchiveOutput for StreamOutput<W> {
    const LARGE_FILE_SIZES: SizesPlacement = SizesPlacement::InDescriptorAfterContent;
    const MAX_WRITERS: usize = 1;

    fn write(&self, placed: &PlacedBytes) -> io::Result<()> {
        self.writer.lock().ignore_poison().write_all(&placed.bytes)
    }
}

pub(super) struct PendingArchive {
    file: NamedTempFile,
    destination: PathBuf,
}

impl PendingArchive {
    pub(super) fn beside(destination: &Path) -> Result<Self> {
        refuse_missing_folder(folder_of(destination))?;
        Ok(Self {
            file: temporary_file_beside(destination, ARCHIVE_PERMISSIONS)
                .during(Action::Create, destination)?,
            destination: destination.to_path_buf(),
        })
    }

    pub(super) fn file(&self) -> &File {
        self.file.as_file()
    }

    pub(super) fn commit(self, existing: ExistingFiles) -> Result<()> {
        let destination = renamable(&self.destination).during(Action::Create, &self.destination)?;
        let outcome = match existing {
            ExistingFiles::Overwrite => self.file.persist(&destination),
            ExistingFiles::Fail | ExistingFiles::Skip => self.file.persist_noclobber(&destination),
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
