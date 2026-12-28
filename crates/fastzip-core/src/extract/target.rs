use crate::checksum::Crc32;
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;

use tempfile::NamedTempFile;

use super::plan::SelectedFile;
use super::worker::FinishedBlock;
use super::write_order::WriteOrder;
use crate::archive::Entry;
use crate::error::{Action, IoContext};
use crate::storage::PositionalFile;
use crate::{Error, ExistingFiles, Timestamps};

pub(super) enum Target {
    Discard,
    Folder {
        root: PathBuf,
        existing: ExistingFiles,
        timestamps: Timestamps,
    },
}

enum Unfinished {
    New { file: File, path: PathBuf },
    Replacement { file: NamedTempFile, path: PathBuf },
}

pub(super) struct UnfinishedFile {
    state: Option<Unfinished>,
    modified: Option<SystemTime>,
}

impl Drop for UnfinishedFile {
    fn drop(&mut self) {
        if let Some(Unfinished::New { file, path }) = self.state.take() {
            drop(file);
            let _ = fs::remove_file(path);
        }
    }
}

impl UnfinishedFile {
    fn create(
        path: PathBuf,
        existing: ExistingFiles,
        timestamps: Timestamps,
        entry: &Entry,
    ) -> Result<Option<Self>, Error> {
        let state = match create_with_folder(&path, &new_file_options(entry)) {
            Ok(file) => Unfinished::New { file, path },
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => match existing {
                ExistingFiles::Fail => return Err(Error::AlreadyExists(path)),
                ExistingFiles::Skip => return Ok(None),
                ExistingFiles::Overwrite => Unfinished::Replacement {
                    file: replacement_for(&path, entry).during(Action::Create, &path)?,
                    path,
                },
            },
            Err(error) => return Err(error).during(Action::Create, &path),
        };
        Ok(Some(Self {
            state: Some(state),
            modified: match timestamps {
                Timestamps::Restore => entry.modified(),
                Timestamps::Ignore => None,
            },
        }))
    }

    fn file(&self) -> &File {
        match self.state.as_ref() {
            Some(Unfinished::New { file, .. }) => file,
            Some(Unfinished::Replacement { file, .. }) => file.as_file(),
            None => unreachable!("only finishing or dropping takes the state"),
        }
    }

    fn path(&self) -> &Path {
        match self.state.as_ref() {
            Some(Unfinished::New { path, .. } | Unfinished::Replacement { path, .. }) => path,
            None => unreachable!("only finishing or dropping takes the state"),
        }
    }

    fn write_at(&self, bytes: &[u8], offset: u64) -> Result<(), Error> {
        self.file()
            .write_fully_at(bytes, offset)
            .during(Action::Write, self.path())
    }

    fn restore_modified(&self) -> Result<(), Error> {
        match self.modified {
            Some(modified) => self
                .file()
                .set_modified(modified)
                .during(Action::Write, self.path()),
            None => Ok(()),
        }
    }

    fn keep(mut self) -> Result<(), Error> {
        if let Some(Unfinished::Replacement { file, path }) = self.state.take() {
            file.persist(&path)
                .map_err(|failed| failed.error)
                .during(Action::Create, &path)?;
        }
        Ok(())
    }
}

fn create_with_folder(path: &Path, options: &OpenOptions) -> io::Result<File> {
    match (options.open(path), path.parent()) {
        (Err(error), Some(folder)) if error.kind() == io::ErrorKind::NotFound => {
            fs::create_dir_all(folder).map_err(not_a_folder_instead_of_already_exists)?;
            options.open(path)
        }
        (result, _) => result,
    }
}

fn not_a_folder_instead_of_already_exists(error: io::Error) -> io::Error {
    match error.kind() {
        io::ErrorKind::AlreadyExists => io::ErrorKind::NotADirectory.into(),
        _ => error,
    }
}

fn new_file_options(entry: &Entry) -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if let Some(permissions) = entry.unix_permissions() {
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, permissions);
    }
    #[cfg(not(unix))]
    let _ = entry;
    options
}

fn replacement_for(path: &Path, entry: &Entry) -> io::Result<NamedTempFile> {
    if path.is_dir() {
        return Err(io::ErrorKind::IsADirectory.into());
    }
    let folder = path.parent().unwrap_or(Path::new("."));
    let mut builder = tempfile::Builder::new();
    builder.prefix(".fastzip-").suffix(".tmp");
    #[cfg(unix)]
    builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(
        entry.unix_permissions().unwrap_or(0o666),
    ));
    #[cfg(not(unix))]
    let _ = entry;
    builder.tempfile_in(folder)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Extracted,
    SkippedExisting,
}

impl Target {
    pub(super) fn skips(&self, file: &SelectedFile<'_>) -> bool {
        match self {
            Self::Folder {
                root,
                existing: ExistingFiles::Skip,
                ..
            } => file.path.inside(root).symlink_metadata().is_ok(),
            _ => false,
        }
    }

    pub(super) fn write_whole(
        &self,
        file: &SelectedFile<'_>,
        content: &[u8],
    ) -> Result<Outcome, Error> {
        if let Self::Folder {
            root,
            existing,
            timestamps,
        } = self
        {
            let path = file.path.inside(root);
            let Some(unfinished) =
                UnfinishedFile::create(path, *existing, *timestamps, file.entry)?
            else {
                return Ok(Outcome::SkippedExisting);
            };
            unfinished.write_at(content, 0)?;
            unfinished.restore_modified()?;
            unfinished.keep()?;
        }
        Ok(Outcome::Extracted)
    }
}

pub(super) struct LargeOutput {
    pub(super) block_order: WriteOrder<FinishedBlock>,
    state: Mutex<LargeState>,
}

enum LargeDestination {
    NotOpened,
    Skipped,
    Discarded,
    File(Arc<UnfinishedFile>),
}

struct LargeState {
    destination: LargeDestination,
    missing_bytes: u64,
    checksums: BTreeMap<u64, Crc32>,
}

pub(super) enum LargeWriter {
    Skip,
    Discard,
    File(Arc<UnfinishedFile>),
}

impl LargeWriter {
    pub(super) fn write_at(&self, bytes: &[u8], offset: u64) -> Result<(), Error> {
        match self {
            Self::File(file) => file.write_at(bytes, offset),
            Self::Skip | Self::Discard => Ok(()),
        }
    }
}

impl LargeOutput {
    pub(super) fn new(size: u64) -> Self {
        Self {
            block_order: WriteOrder::default(),
            state: Mutex::new(LargeState {
                destination: LargeDestination::NotOpened,
                missing_bytes: size,
                checksums: BTreeMap::new(),
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, LargeState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(super) fn writer(
        &self,
        file: &SelectedFile<'_>,
        target: &Target,
    ) -> Result<LargeWriter, Error> {
        let mut state = self.lock();
        if let LargeDestination::NotOpened = state.destination {
            state.destination = match target {
                Target::Discard => LargeDestination::Discarded,
                Target::Folder {
                    root,
                    existing,
                    timestamps,
                } => {
                    match UnfinishedFile::create(
                        file.path.inside(root),
                        *existing,
                        *timestamps,
                        file.entry,
                    )? {
                        None => LargeDestination::Skipped,
                        Some(unfinished) => {
                            unfinished
                                .file()
                                .set_len(file.entry.size())
                                .during(Action::Write, unfinished.path())?;
                            LargeDestination::File(Arc::new(unfinished))
                        }
                    }
                }
            };
        }
        Ok(match &state.destination {
            LargeDestination::NotOpened | LargeDestination::Skipped => LargeWriter::Skip,
            LargeDestination::Discarded => LargeWriter::Discard,
            LargeDestination::File(file) => LargeWriter::File(Arc::clone(file)),
        })
    }

    pub(super) fn part_done(
        &self,
        file: &SelectedFile<'_>,
        writer: LargeWriter,
        part: Range<u64>,
        checksum: Crc32,
    ) -> Result<Option<Outcome>, Error> {
        drop(writer);
        let mut state = self.lock();
        state.checksums.insert(part.start, checksum);
        state.missing_bytes = state
            .missing_bytes
            .checked_sub(part.end - part.start)
            .ok_or_else(|| file.entry.damaged())?;
        if state.missing_bytes > 0 {
            return Ok(None);
        }
        let mut whole = Crc32::default();
        for part in std::mem::take(&mut state.checksums).values() {
            whole.append(*part);
        }
        if whole.value() != file.entry.crc32() {
            state.destination = LargeDestination::Skipped;
            return Err(file.entry.damaged());
        }
        let destination = std::mem::replace(&mut state.destination, LargeDestination::Skipped);
        drop(state);
        match destination {
            LargeDestination::File(shared) => {
                let Some(unfinished) = Arc::into_inner(shared) else {
                    unreachable!("every part returns its writer before the last one finishes");
                };
                unfinished.restore_modified()?;
                unfinished.keep()?;
            }
            LargeDestination::Skipped => return Ok(Some(Outcome::SkippedExisting)),
            LargeDestination::NotOpened | LargeDestination::Discarded => {}
        }
        Ok(Some(Outcome::Extracted))
    }
}
