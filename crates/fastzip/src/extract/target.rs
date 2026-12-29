use crate::checksum::Crc32;
use crate::sync::IgnorePoison;
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;

use tempfile::NamedTempFile;

use super::large_write::FinishedBlock;
use super::plan::SelectedFile;
use super::write_order::WriteOrder;
use crate::archive::Entry;
use crate::error::{Action, IoContext};
use crate::storage::{PositionalFile, renamable, temporary_file_beside};
use crate::{Error, ExistingFiles, Timestamps};

pub(super) enum Target {
    Discard,
    Folder(TargetFolder),
}

pub(super) struct TargetFolder {
    pub(super) root: PathBuf,
    pub(super) existing: ExistingFiles,
    pub(super) timestamps: Timestamps,
}

impl TargetFolder {
    fn create(&self, file: &SelectedFile<'_>) -> Result<Option<UnfinishedFile>, Error> {
        let path = file.path.inside(&self.root);
        let entry = file.entry;
        let content = match create_with_folder(&path, &new_file_options(entry)) {
            Ok(file) => Unfinished::New(file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => match self.existing {
                ExistingFiles::Fail => return Err(Error::AlreadyExists(path)),
                ExistingFiles::Skip => return Ok(None),
                ExistingFiles::Overwrite => Unfinished::Replacement(
                    replacement_for(&path, entry).during(Action::Create, &path)?,
                ),
            },
            Err(error) => return Err(error).during(Action::Create, &path),
        };
        Ok(Some(UnfinishedFile {
            content: Some(content),
            path,
            modified: match self.timestamps {
                Timestamps::Restore => entry.modified(),
                Timestamps::Ignore => None,
            },
        }))
    }
}

enum Unfinished {
    New(File),
    Replacement(NamedTempFile),
}

pub(super) struct UnfinishedFile {
    content: Option<Unfinished>,
    path: PathBuf,
    modified: Option<SystemTime>,
}

impl Drop for UnfinishedFile {
    fn drop(&mut self) {
        if let Some(Unfinished::New(file)) = self.content.take() {
            drop(file);
            let _ = fs::remove_file(&self.path);
        }
    }
}

impl UnfinishedFile {
    fn file(&self) -> &File {
        match self.content.as_ref() {
            Some(Unfinished::New(file)) => file,
            Some(Unfinished::Replacement(file)) => file.as_file(),
            None => unreachable!("only finishing or dropping takes the content"),
        }
    }

    pub(super) fn write_at(&self, bytes: &[u8], offset: u64) -> Result<(), Error> {
        self.file()
            .write_fully_at(bytes, offset)
            .during(Action::Write, &self.path)
    }

    fn finish(mut self) -> Result<(), Error> {
        if let Some(modified) = self.modified {
            self.file()
                .set_modified(modified)
                .during(Action::Write, &self.path)?;
        }
        if let Some(Unfinished::Replacement(file)) = self.content.take() {
            let destination = renamable(&self.path).during(Action::Create, &self.path)?;
            file.persist(destination)
                .map_err(|failed| failed.error)
                .during(Action::Create, &self.path)?;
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
    temporary_file_beside(path, entry.unix_permissions().unwrap_or(0o666))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Extracted,
    SkippedExisting,
}

impl Target {
    pub(super) fn skips(&self, file: &SelectedFile<'_>) -> bool {
        match self {
            Self::Folder(folder) if folder.existing == ExistingFiles::Skip => {
                file.path.inside(&folder.root).symlink_metadata().is_ok()
            }
            _ => false,
        }
    }

    pub(super) fn write_whole(
        &self,
        file: &SelectedFile<'_>,
        content: &[u8],
    ) -> Result<Outcome, Error> {
        if let Self::Folder(folder) = self {
            let Some(unfinished) = folder.create(file)? else {
                return Ok(Outcome::SkippedExisting);
            };
            unfinished.write_at(content, 0)?;
            unfinished.finish()?;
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
    Finished,
}

struct LargeState {
    destination: LargeDestination,
    missing_bytes: u64,
    checksums: BTreeMap<u64, Crc32>,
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
        self.state.lock().ignore_poison()
    }

    pub(super) fn is_finished(&self) -> bool {
        matches!(self.lock().destination, LargeDestination::Finished)
    }

    pub(super) fn open(
        &self,
        file: &SelectedFile<'_>,
        target: &Target,
    ) -> Result<Option<Arc<UnfinishedFile>>, Error> {
        let mut state = self.lock();
        if let LargeDestination::NotOpened = state.destination {
            state.destination = match target {
                Target::Discard => LargeDestination::Discarded,
                Target::Folder(folder) => match folder.create(file)? {
                    None => LargeDestination::Skipped,
                    Some(unfinished) => {
                        unfinished
                            .file()
                            .set_len(file.entry.size())
                            .during(Action::Write, &unfinished.path)?;
                        LargeDestination::File(Arc::new(unfinished))
                    }
                },
            };
        }
        Ok(match &state.destination {
            LargeDestination::File(file) => Some(Arc::clone(file)),
            _ => None,
        })
    }

    pub(super) fn part_done(
        &self,
        file: &SelectedFile<'_>,
        opened: Option<Arc<UnfinishedFile>>,
        part: Range<u64>,
        checksum: Crc32,
    ) -> Result<Option<Outcome>, Error> {
        drop(opened);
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
            state.destination = LargeDestination::Finished;
            return Err(file.entry.damaged());
        }
        let destination = std::mem::replace(&mut state.destination, LargeDestination::Finished);
        drop(state);
        match destination {
            LargeDestination::File(shared) => {
                let Some(unfinished) = Arc::into_inner(shared) else {
                    unreachable!("every part returns its file before the last one finishes");
                };
                unfinished.finish()?;
            }
            LargeDestination::Skipped => return Ok(Some(Outcome::SkippedExisting)),
            LargeDestination::NotOpened
            | LargeDestination::Discarded
            | LargeDestination::Finished => {}
        }
        Ok(Some(Outcome::Extracted))
    }
}
