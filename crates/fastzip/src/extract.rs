mod chain;
mod clash;
mod large_write;
mod links;
mod path;
mod plan;
mod split_worker;
mod splitting;
mod target;
#[cfg(test)]
mod tests;
mod worker;
mod write_order;

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::archive::Archive;
use crate::buffers::BufferPool;
use crate::codec::DefaultDecompressor;
use crate::engine::{Job, QueueLimits, WorkQueue, run_workers};
use crate::error::{Action, Counted, IoContext};
use crate::filter::{NameFilter, name_and_parent_folders};
use crate::progress::{EventHandler, Progress};
use crate::storage::refuse_file_as_folder;
use crate::sync::IgnorePoison;
use crate::{
    CancelToken, Entry, EntryKind, Error, Event, ExistingFiles, Result, Threads, Timestamps,
    Warning,
};
use links::{LinkOutcome, LinkTargets, create_link, refuse_links_below_links};
pub(crate) use path::is_usable_file_name;
use plan::{Plan, Purpose, SelectedFile, Selection, WorkUnit, total_bytes};
use splitting::StreamSplitting;
use target::{Target, TargetFolder};
use worker::{Shared, Worker};

const FOLDERS_WORTH_A_THREAD: usize = 16;
const OPEN_PIECES_PER_THREAD: usize = 2;

/// What a finished extraction or check did.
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

/// Extracts an archive into a folder with the default settings.
///
/// Fails if a file already exists. Use [`Extractor`] to change that.
pub fn extract(archive: impl AsRef<Path>, folder: impl AsRef<Path>) -> Result<ExtractSummary> {
    Extractor::new().extract(&Archive::open(archive)?, folder)
}

/// Extracts and checks archives on several threads.
///
/// Entries that would land outside the target folder are refused.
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

impl fmt::Debug for Extractor<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Extractor")
            .field("threads", &self.threads)
            .field("existing_files", &self.existing_files)
            .field("timestamps", &self.timestamps)
            .field("filter", &self.filter)
            .field("max_total_bytes", &self.max_total_bytes)
            .field("max_entries", &self.max_entries)
            .finish_non_exhaustive()
    }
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

    /// What to do with files that already exist. The default is to fail.
    pub fn existing_files(mut self, existing_files: ExistingFiles) -> Self {
        self.existing_files = existing_files;
        self
    }

    /// Whether to restore modification times, which is slower for many small files.
    pub fn timestamps(mut self, timestamps: Timestamps) -> Self {
        self.timestamps = timestamps;
        self
    }

    /// Only extracts the entries with these exact names, and everything inside them if they are folders.
    pub fn only<N: Into<String>>(mut self, names: impl IntoIterator<Item = N>) -> Self {
        self.filter.only(names.into_iter().map(Into::into));
        self
    }

    /// Only extracts matching files and folders. Patterns work as in [`Compressor::include`](crate::Compressor::include).
    pub fn include(mut self, pattern: impl Into<String>) -> Self {
        self.filter.include(pattern);
        self
    }

    /// Leaves out matching files and folders, even included ones.
    pub fn exclude(mut self, pattern: impl Into<String>) -> Self {
        self.filter.exclude(pattern);
        self
    }

    /// Refuses archives whose selected files are larger than this in total. Useful against ZIP bombs.
    pub fn max_total_bytes(mut self, limit: u64) -> Self {
        self.max_total_bytes = Some(limit);
        self
    }

    /// Refuses archives with more selected entries than this.
    pub fn max_entries(mut self, limit: u64) -> Self {
        self.max_entries = Some(limit);
        self
    }

    /// Calls the handler with progress updates, possibly from several threads.
    pub fn on_progress(mut self, handler: impl Fn(Event<'_>) + Send + Sync + 'h) -> Self {
        self.on_event = Some(Box::new(handler));
        self
    }

    /// Stops with [`Error::Cancelled`] once the token is cancelled.
    pub fn cancel_with(mut self, token: &CancelToken) -> Self {
        self.cancel = token.clone();
        self
    }

    #[cfg(fuzzing)]
    pub fn split_even_tiny_streams(mut self, piece_output_bytes: u64) -> Self {
        self.splitting = StreamSplitting::even_tiny_streams(piece_output_bytes);
        self
    }

    /// Extracts the selected entries into a folder, which is created if needed.
    ///
    /// Every checksum is verified. Files whose names clash on this system are numbered, with a [`Warning::Renamed`].
    pub fn extract(
        &self,
        archive: &Archive<'_>,
        folder: impl AsRef<Path>,
    ) -> Result<ExtractSummary> {
        let root = folder.as_ref();
        let started = Instant::now();
        let (selection, targets) = self.select_for_writing(archive, root)?;
        let folders = selection.folders()?;
        refuse_links_below_links(&selection.symlinks, root)?;
        refuse_file_as_folder(root)?;
        fs::create_dir_all(root).during(Action::Create, root)?;

        let target = Target::Folder(TargetFolder {
            root: root.to_path_buf(),
            existing: self.existing_files,
            timestamps: self.timestamps,
        });
        let mut summary = self.run(archive, &selection, &target)?;
        create_folders(root, &selection.without_files(&folders))?;
        let mut warnings = selection.renamed(root);
        warnings.extend(targets.warnings.iter().cloned());
        for link in &selection.symlinks {
            self.cancel.check()?;
            let Some(target) = targets.of(link) else {
                continue;
            };
            match create_link(link.path.inside(root), target, self.existing_files)? {
                LinkOutcome::Created => summary.symlinks += 1,
                LinkOutcome::SkippedExisting => summary.skipped_existing += 1,
                LinkOutcome::NotCreated(warning) => warnings.push(warning),
            }
        }
        if self.timestamps == Timestamps::Restore {
            restore_folder_times(&selection.directories, root, self.threads.count());
        }
        #[cfg(unix)]
        restore_folder_permissions(&selection.directories, root);
        summary.warnings = warnings;
        summary.directories = folders.len() as u64;
        summary.elapsed = started.elapsed();
        Ok(summary)
    }

    /// Finds a file that extracting would run into, without writing anything.
    pub fn first_existing(
        &self,
        archive: &Archive<'_>,
        folder: impl AsRef<Path>,
    ) -> Result<Option<PathBuf>> {
        let root = folder.as_ref();
        if !root.exists() {
            return Ok(None);
        }
        let (selection, _) = self.select_for_writing(archive, root)?;
        let mut folder_exists = HashMap::new();
        for file in selection.files.iter().chain(&selection.symlinks) {
            self.cancel.check()?;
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

    fn select_for_writing<'a>(
        &self,
        archive: &'a Archive<'_>,
        root: &Path,
    ) -> Result<(Selection<'a>, LinkTargets)> {
        let mut selection = self.select(archive, Purpose::Extract)?;
        let targets = LinkTargets::read(archive, &selection.symlinks, &self.cancel)?;
        selection.symlinks.retain(|link| targets.of(link).is_some());
        selection.number_clashing_files(root)?;
        Ok((selection, targets))
    }

    /// The entries that the names and patterns select.
    ///
    /// Fails with [`Error::NoSuchEntry`] if a name given to [`only`](Self::only) is not in the archive.
    pub fn selected<'a>(&self, archive: &'a Archive<'_>) -> Result<Vec<&'a Entry>> {
        let mut missing: HashSet<&str> = self.filter.selected_names().collect();
        for entry in archive.entries() {
            if missing.is_empty() {
                break;
            }
            for name in name_and_parent_folders(entry.name().trim_end_matches('/')) {
                missing.remove(name);
            }
        }
        if let Some(name) = missing.into_iter().min() {
            return Err(Error::NoSuchEntry(name.to_owned()));
        }
        let entries = archive.entries().iter();
        Ok(entries
            .filter(|entry| self.filter.admits(entry.name()))
            .collect())
    }

    /// Checks all selected files, even after finding a damaged one, and returns the damaged ones.
    ///
    /// [`verify`](Self::verify) is faster, but stops at the first damaged file.
    pub fn damaged_entries<'a>(&self, archive: &'a Archive<'_>) -> Result<Vec<&'a Entry>> {
        let entries = self.selected(archive)?;
        let next = AtomicUsize::new(0);
        let damaged = Mutex::new(Vec::new());
        let failure = Mutex::new(None);
        run_workers(self.threads.count().min(entries.len()), || {
            let mut reader = archive.reader();
            let mut discard = Discard(&self.cancel);
            loop {
                let position = next.fetch_add(1, Ordering::Relaxed);
                let Some(entry) = entries.get(position) else {
                    return;
                };
                if entry.kind() == EntryKind::Directory {
                    continue;
                }
                match reader.read_to(entry, &mut discard) {
                    Ok(()) => {}
                    Err(Error::DamagedContent { .. } | Error::Format(_)) => {
                        damaged.lock().ignore_poison().push(position);
                    }
                    Err(error) => {
                        failure.lock().ignore_poison().get_or_insert(error);
                        next.store(entries.len(), Ordering::Relaxed);
                    }
                }
            }
        });
        self.cancel.check()?;
        if let Some(error) = failure.into_inner().ignore_poison() {
            return Err(error);
        }
        let mut damaged = damaged.into_inner().ignore_poison();
        damaged.sort_unstable();
        Ok(damaged.into_iter().map(|index| entries[index]).collect())
    }

    /// Decompresses the selected entries and checks them without writing anything.
    pub fn verify(&self, archive: &Archive<'_>) -> Result<ExtractSummary> {
        let started = Instant::now();
        let mut selection = self.select(archive, Purpose::Verify)?;
        let symlinks = std::mem::take(&mut selection.symlinks);
        let targets = LinkTargets::read(archive, &symlinks, &self.cancel)?;
        let summary = self.run(archive, &selection, &Target::Discard)?;
        Ok(ExtractSummary {
            symlinks: symlinks.len() as u64,
            warnings: targets.warnings,
            directories: selection.directories.len() as u64,
            elapsed: started.elapsed(),
            ..summary
        })
    }

    fn select<'a>(&self, archive: &'a Archive<'_>, purpose: Purpose) -> Result<Selection<'a>> {
        let selection = Selection::of(archive, &self.filter, purpose)?;
        let entries =
            selection.files.len() + selection.symlinks.len() + selection.directories.len();
        refuse_above(Counted::Entries, entries as u64, self.max_entries)?;
        refuse_above(
            Counted::Bytes,
            selection.total_bytes(),
            self.max_total_bytes,
        )?;
        Ok(selection)
    }

    fn run(
        &self,
        archive: &Archive<'_>,
        selection: &Selection<'_>,
        target: &Target,
    ) -> Result<ExtractSummary> {
        let plan = Plan::for_files(
            archive,
            &selection.files,
            target,
            &self.splitting,
            self.threads.count(),
        );
        let progress = Progress::start(self.on_event.as_ref(), total_bytes(&selection.files));
        let useful_threads = match target {
            Target::Discard => plan.useful_checking_threads(),
            Target::Folder(_) => plan.useful_writing_threads(),
        };
        let threads = self.threads.count().min(useful_threads);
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
            target,
            queue,
            progress: &progress,
            threads,
            spare_buffers: BufferPool::default(),
            summary: Mutex::new(ExtractSummary::default()),
        };
        shared.count_skipped_large_files();
        run_workers(threads, || work(&shared));
        shared.queue.into_result()?;
        plan.refuse_unfinished(&selection.files)?;
        Ok(shared.summary.into_inner().ignore_poison())
    }
}

struct Discard<'c>(&'c CancelToken);

impl io::Write for Discard<'_> {
    fn write(&mut self, content: &[u8]) -> io::Result<usize> {
        if self.0.is_cancelled() {
            return Err(io::Error::other("cancelled"));
        }
        Ok(content.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn work(shared: &Shared<'_, '_>) {
    let mut worker: Worker<'_, '_, DefaultDecompressor> = Worker::new(shared);
    shared.queue.run_jobs(|job| match job {
        Job::Unit(unit) => {
            let unit = &shared.plan.units[unit];
            let outcome = worker.extract(unit);
            if !matches!(unit, WorkUnit::StreamPiece { .. }) {
                shared.queue.close_units(1);
            }
            outcome
        }
        Job::FollowUp(follow_up) => worker.write(follow_up),
    });
}

fn refuse_above(counted: Counted, actual: u64, limit: Option<u64>) -> Result<()> {
    match limit {
        Some(limit) if actual > limit => Err(Error::LimitExceeded {
            counted,
            actual,
            limit,
        }),
        _ => Ok(()),
    }
}

fn create_folders(root: &Path, folders: &[&str]) -> Result<()> {
    for folder in folders {
        let path = root.join(folder);
        match fs::create_dir(&path) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && path.is_dir() => {}
            created => created.during(Action::Create, &path)?,
        }
    }
    Ok(())
}

fn restore_folder_times(directories: &[SelectedFile<'_>], root: &Path, threads: usize) {
    let next = AtomicUsize::new(0);
    let useful_threads = directories.len().div_ceil(FOLDERS_WORTH_A_THREAD);
    run_workers(threads.min(useful_threads), || {
        while let Some(directory) = directories.get(next.fetch_add(1, Ordering::Relaxed)) {
            if let Some(modified) = directory.entry.modified()
                && let Ok(folder) = open_folder(&directory.path.inside(root))
            {
                let _ = folder.set_modified(modified);
            }
        }
    });
}

#[cfg(unix)]
fn restore_folder_permissions(directories: &[SelectedFile<'_>], root: &Path) {
    use path::path_components;
    use std::cmp::Reverse;
    use std::os::unix::fs::PermissionsExt;
    const PERMISSION_BITS: u32 = 0o777;

    let mut deepest_first: Vec<_> = directories.iter().collect();
    deepest_first
        .sort_by_key(|directory| Reverse(path_components(directory.path.as_str()).count()));
    for directory in deepest_first {
        let path = directory.path.inside(root);
        if let Some(permissions) = directory.entry.unix_permissions()
            && let Ok(current) = path.symlink_metadata()
            && current.is_dir()
        {
            let never_wider = current.permissions().mode() & (permissions | !PERMISSION_BITS);
            let _ = fs::set_permissions(&path, PermissionsExt::from_mode(never_wider));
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
