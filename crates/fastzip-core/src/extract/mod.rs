mod chain;
mod clash;
mod path;
mod plan;
mod split_worker;
mod splitting;
mod target;
#[cfg(test)]
mod tests;
mod worker;
mod write_order;

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::archive::Archive;
use crate::codec::DefaultDecompressor;
use crate::engine::{Job, QueueLimits, WorkQueue, run_workers};
use crate::error::{Action, IoContext};
use crate::filter::NameFilter;
use crate::progress::{EventHandler, Progress};
use crate::resume::PieceStarts;
use crate::{CancelToken, Error, Event, ExistingFiles, Threads, Timestamps, Warning};
use chain::SplitStream;
pub(crate) use path::is_usable_file_name;
use plan::{Plan, SelectedFile, Selection, WorkUnit};
use splitting::StreamSplitting;
use target::{LargeOutput, Target};
use worker::{Shared, Tally, Worker};

const OPEN_PIECES_PER_THREAD: usize = 2;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ExtractSummary {
    pub files: u64,
    pub directories: u64,
    pub symlinks: u64,
    pub skipped_existing: u64,
    pub output_bytes: u64,
    pub elapsed: Duration,
    pub warnings: Vec<Warning>,
}

pub fn extract(
    archive: impl AsRef<Path>,
    folder: impl AsRef<Path>,
) -> Result<ExtractSummary, Error> {
    Extractor::new().extract(&Archive::open(archive)?, folder)
}

pub struct Extractor<'h> {
    threads: Threads,
    existing_files: ExistingFiles,
    timestamps: Timestamps,
    filter: NameFilter,
    max_total_bytes: Option<u64>,
    max_entries: Option<u64>,
    cancel: CancelToken,
    on_event: Option<EventHandler<'h>>,
    splitting: StreamSplitting,
}

impl Default for Extractor<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'h> Extractor<'h> {
    pub fn new() -> Self {
        Self {
            threads: Threads::default(),
            existing_files: ExistingFiles::default(),
            timestamps: Timestamps::default(),
            filter: NameFilter::default(),
            max_total_bytes: None,
            max_entries: None,
            cancel: CancelToken::new(),
            on_event: None,
            splitting: StreamSplitting::default(),
        }
    }

    pub fn threads(mut self, threads: Threads) -> Self {
        self.threads = threads;
        self
    }

    pub fn existing_files(mut self, existing_files: ExistingFiles) -> Self {
        self.existing_files = existing_files;
        self
    }

    pub fn timestamps(mut self, timestamps: Timestamps) -> Self {
        self.timestamps = timestamps;
        self
    }

    pub fn only<N: Into<String>>(mut self, names: impl IntoIterator<Item = N>) -> Self {
        self.filter.only(names.into_iter().map(Into::into));
        self
    }

    pub fn include(mut self, pattern: impl Into<String>) -> Self {
        self.filter.include(pattern);
        self
    }

    pub fn exclude(mut self, pattern: impl Into<String>) -> Self {
        self.filter.exclude(pattern);
        self
    }

    pub fn max_total_bytes(mut self, limit: u64) -> Self {
        self.max_total_bytes = Some(limit);
        self
    }

    pub fn max_entries(mut self, limit: u64) -> Self {
        self.max_entries = Some(limit);
        self
    }

    pub fn on_progress(mut self, handler: impl Fn(Event<'_>) + Send + Sync + 'h) -> Self {
        self.on_event = Some(Box::new(handler));
        self
    }

    pub fn cancel_with(mut self, token: &CancelToken) -> Self {
        self.cancel = token.clone();
        self
    }

    #[cfg(fuzzing)]
    pub fn split_even_tiny_streams(mut self, piece_output_bytes: u64) -> Self {
        self.splitting = StreamSplitting::even_tiny_streams(piece_output_bytes);
        self
    }

    pub fn extract(
        &self,
        archive: &Archive<'_>,
        folder: impl AsRef<Path>,
    ) -> Result<ExtractSummary, Error> {
        let root = folder.as_ref();
        let started = Instant::now();
        let mut selection = self.select(archive)?;
        selection.number_clashing_files()?;
        let folders = selection.folders()?;
        fs::create_dir_all(root).during(Action::Create, root)?;

        let target = Target::Folder {
            root: root.to_path_buf(),
            existing: self.existing_files,
            timestamps: self.timestamps,
        };
        let mut summary = self.run(archive, &selection, &target)?;
        create_folders(root, &selection.without_files(&folders))?;
        summary.warnings = selection.renamed(root);
        for link in &selection.symlinks {
            self.create_symlink(archive, link, root, &mut summary)?;
        }
        restore_folder_attributes(&selection.directories, root, self.timestamps);
        summary.directories = folders.len() as u64;
        summary.elapsed = started.elapsed();
        Ok(summary)
    }

    pub fn first_existing(
        &self,
        archive: &Archive<'_>,
        folder: impl AsRef<Path>,
    ) -> Result<Option<PathBuf>, Error> {
        let root = folder.as_ref();
        if !root.exists() {
            return Ok(None);
        }
        let mut selection = self.select(archive)?;
        selection.number_clashing_files()?;
        let mut folder_exists = HashMap::new();
        for file in selection.files.iter().chain(&selection.symlinks) {
            if self.cancel.is_cancelled() {
                return Err(Error::Cancelled);
            }
            let path = file.path.inside(root);
            let folder = path.parent().unwrap_or(root);
            let is_in_existing_folder = match folder_exists.get(folder) {
                Some(&exists) => exists,
                None => {
                    let exists = folder.exists();
                    folder_exists.insert(folder.to_path_buf(), exists);
                    exists
                }
            };
            if is_in_existing_folder && path.symlink_metadata().is_ok() {
                return Ok(Some(path));
            }
        }
        Ok(None)
    }

    pub fn verify(&self, archive: &Archive<'_>) -> Result<ExtractSummary, Error> {
        let started = Instant::now();
        let mut selection = self.select(archive)?;
        let links = std::mem::take(&mut selection.symlinks);
        let mut reader = archive.reader();
        for link in &links {
            reader.read(link.entry)?;
        }
        let summary = self.run(archive, &selection, &Target::Discard)?;
        Ok(ExtractSummary {
            symlinks: links.len() as u64,
            directories: selection.directories.len() as u64,
            elapsed: started.elapsed(),
            ..summary
        })
    }

    fn select<'a>(&self, archive: &'a Archive<'_>) -> Result<Selection<'a>, Error> {
        let selection = Selection::of(archive, &self.filter)?;
        let entries =
            selection.files.len() + selection.symlinks.len() + selection.directories.len();
        refuse_above("files", entries as u64, self.max_entries)?;
        refuse_above("bytes", selection.total_bytes(), self.max_total_bytes)?;
        Ok(selection)
    }

    fn run(
        &self,
        archive: &Archive<'_>,
        selection: &Selection<'_>,
        target: &Target,
    ) -> Result<ExtractSummary, Error> {
        let plan = Plan::for_files(
            archive,
            &selection.files,
            &self.splitting,
            self.threads.count(),
        );
        let progress = Progress::start(self.on_event.as_ref(), selection.total_bytes());
        let threads = match target {
            Target::Discard => self.threads.count(),
            Target::Folder { .. } => self.threads.count().min(plan.useful_writing_threads()),
        };
        let outputs = plan
            .large_files
            .iter()
            .map(|large| LargeOutput::new(selection.files[large.file].entry.size()))
            .collect();
        let queue = WorkQueue::new(
            QueueLimits {
                unit_count: plan.units.len(),
                max_open_units: match plan.split_stream {
                    Some(_) => threads * OPEN_PIECES_PER_THREAD,
                    None => usize::MAX,
                },
                max_running_follow_ups: usize::MAX,
            },
            &self.cancel,
        );
        let shared = Shared {
            archive,
            files: &selection.files,
            plan: &plan,
            outputs,
            target,
            queue,
            progress: &progress,
            threads,
            spare_buffers: Mutex::new(Vec::new()),
            split_stream: plan.split_stream.as_ref().map(|split| {
                let stream_len = selection.files[plan.large_files[split.large_file].file]
                    .entry
                    .compressed_size();
                let starts = PieceStarts::new(stream_len, split.compressed_piece_len);
                SplitStream::new(split.large_file, starts, split.limits)
            }),
        };
        let total = Mutex::new(ExtractSummary::default());
        run_workers(threads, || {
            let tally = work(&shared);
            let mut total = total
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            total.files += tally.extracted;
            total.output_bytes += tally.extracted_bytes;
            total.skipped_existing += tally.skipped_existing;
        });
        shared.queue.into_result()?;
        Ok(total
            .into_inner()
            .unwrap_or_else(|poisoned| poisoned.into_inner()))
    }

    fn create_symlink(
        &self,
        archive: &Archive<'_>,
        link: &SelectedFile<'_>,
        root: &Path,
        summary: &mut ExtractSummary,
    ) -> Result<(), Error> {
        let path = link.path.inside(root);
        let content = archive.reader().read(link.entry)?.to_vec();
        let target = String::from_utf8(content)
            .ok()
            .filter(|target| link.path.keeps_link_target_inside(target))
            .ok_or_else(|| Error::UnsafePath(link.entry.name().to_owned()))?;
        if path.symlink_metadata().is_ok() {
            match self.existing_files {
                ExistingFiles::Fail => return Err(Error::AlreadyExists(path)),
                ExistingFiles::Skip => {
                    summary.skipped_existing += 1;
                    return Ok(());
                }
                ExistingFiles::Overwrite => {
                    fs::remove_file(&path).during(Action::Create, &path)?;
                }
            }
        }
        match make_symlink(&target, &path) {
            Ok(()) => summary.symlinks += 1,
            Err(_) => summary.warnings.push(Warning::SymlinkNotCreated(path)),
        }
        Ok(())
    }
}

fn work(shared: &Shared<'_, '_>) -> Tally {
    let mut worker: Worker<'_, '_, DefaultDecompressor> = Worker::new(shared);
    while let Some((job, _running)) = shared.queue.next_job() {
        let outcome = match job {
            Job::Unit(unit) => {
                let unit = &shared.plan.units[unit];
                let outcome = worker.extract(unit);
                if !matches!(unit, WorkUnit::StreamPiece { .. }) {
                    shared.queue.close_unit();
                }
                outcome
            }
            Job::FollowUp(follow_up) => worker.write(follow_up),
        };
        if let Err(error) = outcome {
            shared.queue.fail(error);
        }
    }
    worker.tally
}

fn refuse_above(what: &'static str, actual: u64, limit: Option<u64>) -> Result<(), Error> {
    match limit {
        Some(limit) if actual > limit => Err(Error::LimitExceeded {
            what,
            actual,
            limit,
        }),
        _ => Ok(()),
    }
}

fn create_folders(root: &Path, folders: &[&str]) -> Result<(), Error> {
    for folder in folders {
        let path = root.join(folder);
        match fs::create_dir(&path) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && path.is_dir() => {}
            created => created.during(Action::Create, &path)?,
        }
    }
    Ok(())
}

#[cfg(unix)]
fn make_symlink(target: &str, path: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, path)
}

#[cfg(windows)]
fn make_symlink(target: &str, path: &Path) -> io::Result<()> {
    let target = target.replace('/', "\\");
    let points_to_folder = path
        .parent()
        .is_some_and(|parent| parent.join(&target).is_dir());
    if points_to_folder {
        std::os::windows::fs::symlink_dir(target, path)
    } else {
        std::os::windows::fs::symlink_file(target, path)
    }
}

fn restore_folder_attributes(
    directories: &[SelectedFile<'_>],
    root: &Path,
    timestamps: Timestamps,
) {
    for directory in directories.iter().rev() {
        let path = directory.path.inside(root);
        if timestamps == Timestamps::Restore
            && let Some(modified) = directory.entry.modified()
            && let Ok(folder) = open_folder(&path)
        {
            let _ = folder.set_modified(modified);
        }
        #[cfg(unix)]
        if let Some(permissions) = directory.entry.unix_permissions() {
            let _ = fs::set_permissions(
                &path,
                std::os::unix::fs::PermissionsExt::from_mode(permissions),
            );
        }
    }
}

#[cfg(windows)]
fn open_folder(path: &Path) -> io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    fs::OpenOptions::new()
        .access_mode(FILE_WRITE_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
}

#[cfg(unix)]
fn open_folder(path: &Path) -> io::Result<fs::File> {
    fs::File::open(path)
}
