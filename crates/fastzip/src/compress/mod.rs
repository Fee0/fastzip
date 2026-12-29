mod input;
mod layout;
mod output;
mod plan;
mod scan;
#[cfg(test)]
mod tests;
mod worker;

use std::fmt;
use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub use input::Input;

use crate::buffers::BufferPool;
use crate::codec::DefaultCompressor;
use crate::engine::{Job, QueueLimits, WorkQueue, run_workers};
use crate::error::Action;
use crate::filter::NameFilter;
use crate::format::{BlockSize, EntryKind};
use crate::progress::{EventHandler, Progress};
use crate::sync::IgnorePoison;
use crate::{CancelToken, Error, Event, ExistingFiles, Level, Threads, Warning};
use layout::{Layout, PlacedBytes};
use output::{ArchiveOutput, PendingArchive, StreamOutput};
use plan::{Plan, WorkUnit};
use scan::Scan;
use worker::Worker;

const DEFAULT_MEMORY_LIMIT_BYTES: u64 = 256 << 20;
const LONGEST_KEPT_BUFFER_BYTES: usize = 2 << 20;
const OPEN_UNITS_PER_THREAD: usize = 4;

/// What a finished compression did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct CompressSummary {
    pub files: u64,
    pub directories: u64,
    pub symlinks: u64,
    /// Size of all files before compression.
    pub input_bytes: u64,
    pub archive_bytes: u64,
    pub elapsed: Duration,
    pub warnings: Vec<Warning>,
    /// The archive already existed and [`ExistingFiles::Skip`] was set, so nothing was written.
    pub skipped_existing_archive: bool,
}

/// Compresses files and folders into a new archive with the default settings.
///
/// Fails if the archive already exists. Use [`Compressor`] to change that.
pub fn compress<'a, I>(inputs: I, archive: impl AsRef<Path>) -> Result<CompressSummary, Error>
where
    I: IntoIterator,
    I::Item: Into<Input<'a>>,
{
    Compressor::new().compress(inputs, archive)
}

/// Creates archives. Large files are split into blocks that are compressed in parallel.
pub struct Compressor<'h> {
    level: Level,
    threads: Threads,
    existing_files: ExistingFiles,
    memory_limit_bytes: u64,
    filter: NameFilter,
    cancel: CancelToken,
    on_event: Option<EventHandler<'h>>,
}

impl fmt::Debug for Compressor<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Compressor")
            .field("level", &self.level)
            .field("threads", &self.threads)
            .field("existing_files", &self.existing_files)
            .field("memory_limit_bytes", &self.memory_limit_bytes)
            .field("filter", &self.filter)
            .finish_non_exhaustive()
    }
}

impl Default for Compressor<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'h> Compressor<'h> {
    pub fn new() -> Self {
        Self {
            level: Level::default(),
            threads: Threads::default(),
            existing_files: ExistingFiles::default(),
            memory_limit_bytes: DEFAULT_MEMORY_LIMIT_BYTES,
            filter: NameFilter::default(),
            cancel: CancelToken::new(),
            on_event: None,
        }
    }

    pub fn level(mut self, level: Level) -> Self {
        self.level = level;
        self
    }

    pub fn threads(mut self, threads: Threads) -> Self {
        self.threads = threads;
        self
    }

    /// What to do if the archive already exists. The default is to fail.
    pub fn existing_files(mut self, existing_files: ExistingFiles) -> Self {
        self.existing_files = existing_files;
        self
    }

    /// Roughly limits the memory for buffers, 256 MiB by default. A low limit can reduce the number of threads.
    pub fn memory_limit_bytes(mut self, limit: u64) -> Self {
        self.memory_limit_bytes = limit;
        self
    }

    /// Only takes matching files and folders. Can be called several times.
    ///
    /// `*` and `?` match within a name, `**` also across folders. A pattern without `/` applies in every folder.
    pub fn include(mut self, pattern: impl Into<String>) -> Self {
        self.filter.include(pattern);
        self
    }

    /// Leaves out matching files and folders, even included ones. Patterns work as in [`include`](Self::include).
    pub fn exclude(mut self, pattern: impl Into<String>) -> Self {
        self.filter.exclude(pattern);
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

    /// Compresses files and folders into an archive.
    ///
    /// The archive only appears under its name once it is complete.
    pub fn compress<'a, I>(
        &self,
        inputs: I,
        archive: impl AsRef<Path>,
    ) -> Result<CompressSummary, Error>
    where
        I: IntoIterator,
        I::Item: Into<Input<'a>>,
    {
        let archive = archive.as_ref();
        let started = Instant::now();
        if archive.symlink_metadata().is_ok() {
            match self.existing_files {
                ExistingFiles::Overwrite => {}
                ExistingFiles::Fail => return Err(Error::AlreadyExists(archive.to_path_buf())),
                ExistingFiles::Skip => {
                    return Ok(CompressSummary {
                        skipped_existing_archive: true,
                        ..CompressSummary::default()
                    });
                }
            }
        }
        let scan = Scan::of(
            inputs.into_iter().map(Into::into),
            Some(archive),
            &self.filter,
            &self.cancel,
        )?;
        let pending = PendingArchive::beside(archive)?;
        let written =
            self.write_archive::<File>(&scan, pending.file())
                .map_err(|error| match error {
                    Error::Output(source) => Error::Io {
                        action: Action::Write,
                        path: archive.to_path_buf(),
                        source,
                    },
                    other => other,
                })?;
        pending.commit(self.existing_files)?;
        Ok(summarize(scan, written, started))
    }

    /// Writes the archive to any writer, such as a `Vec<u8>` or a socket, and returns the writer.
    pub fn compress_to_writer<'a, I, W>(
        &self,
        inputs: I,
        writer: W,
    ) -> Result<(CompressSummary, W), Error>
    where
        I: IntoIterator,
        I::Item: Into<Input<'a>>,
        W: Write + Send,
    {
        let started = Instant::now();
        let scan = Scan::of(
            inputs.into_iter().map(Into::into),
            None,
            &self.filter,
            &self.cancel,
        )?;
        let output = StreamOutput::new(writer);
        let written = self.write_archive(&scan, &output)?;
        let mut writer = output.into_inner();
        writer.flush().map_err(Error::Output)?;
        Ok((summarize(scan, written, started), writer))
    }

    fn write_archive<O: ArchiveOutput>(
        &self,
        scan: &Scan<'_>,
        output: &O,
    ) -> Result<Written, Error> {
        if scan.entries.is_empty() {
            return Err(Error::NothingToCompress);
        }
        let plan = Plan::for_entries(&scan.entries);
        let progress = Progress::start(self.on_event.as_ref(), scan.total_bytes());
        let threads = self.threads.count().min(plan.units.len());
        let queue = WorkQueue::new(
            QueueLimits {
                unit_count: plan.units.len(),
                max_open_units: self.max_open_units(threads),
                max_running_follow_ups: O::MAX_WRITERS,
            },
            &self.cancel,
        );
        let run = Run {
            scan,
            plan: &plan,
            level: self.level,
            output,
            queue,
            layout: Mutex::new(Layout::new(&scan.entries, O::LARGE_FILE_SIZES)),
            spare_buffers: BufferPool::keeping_up_to(LONGEST_KEPT_BUFFER_BYTES),
            progress: &progress,
            cancel: &self.cancel,
        };
        run_workers(threads, || run.work());
        let Run { queue, layout, .. } = run;
        queue.into_result()?;

        let layout = layout.into_inner().ignore_poison();
        let input_bytes = layout.packed_bytes();
        let end = layout.into_archive_end();
        output.write(&end).map_err(Error::Output)?;
        Ok(Written {
            input_bytes,
            archive_bytes: end.offset.after(end.bytes.len() as u64).0,
        })
    }

    fn max_open_units(&self, threads: usize) -> usize {
        let bytes_per_unit = 2 * BlockSize::STANDARD.bytes() as u64;
        let affordable = usize::try_from(self.memory_limit_bytes / bytes_per_unit);
        affordable
            .unwrap_or(usize::MAX)
            .clamp(1, threads * OPEN_UNITS_PER_THREAD)
    }
}

struct Written {
    input_bytes: u64,
    archive_bytes: u64,
}

struct Run<'r, 'c, O> {
    scan: &'r Scan<'r>,
    plan: &'r Plan,
    level: Level,
    output: &'r O,
    queue: WorkQueue<'c, PlacedBytes>,
    layout: Mutex<Layout<'r>>,
    spare_buffers: BufferPool,
    progress: &'r Progress<'r>,
    cancel: &'r CancelToken,
}

impl<O: ArchiveOutput> Run<'_, '_, O> {
    fn work(&self) {
        let mut worker: Worker<'_, DefaultCompressor> = Worker::new(
            &self.scan.entries,
            &self.plan.large_files,
            self.level,
            self.cancel,
        );
        self.queue.run_jobs(|job| match job {
            Job::Unit(unit) => self.compress_unit(unit, &mut worker),
            Job::FollowUp(placed) => self.write(placed),
        });
    }

    fn compress_unit(
        &self,
        index: usize,
        worker: &mut Worker<'_, DefaultCompressor>,
    ) -> Result<(), Error> {
        let unit = &self.plan.units[index];
        let compressed = worker.compress(unit, self.spare_buffers.take_empty())?;
        self.report(unit);
        let mut layout = self.layout.lock().ignore_poison();
        self.queue.push_follow_ups(layout.place(index, compressed));
        Ok(())
    }

    fn write(&self, placed: PlacedBytes) -> Result<(), Error> {
        self.output.write(&placed).map_err(Error::Output)?;
        if placed.completes_unit {
            self.spare_buffers.put_back(placed.bytes);
            self.queue.close_units(1);
        }
        Ok(())
    }

    fn report(&self, unit: &WorkUnit) {
        let describe = |entry: usize| &self.scan.entries[entry].description;
        match unit {
            WorkUnit::Batch(entries) => {
                for description in entries.clone().map(describe) {
                    self.progress
                        .advance(description.size.0, description.name.as_str());
                }
            }
            WorkUnit::Block { large_file, block } => {
                let description = describe(self.plan.large_files[*large_file].entry);
                let len = BlockSize::STANDARD.len_of(*block, description.size);
                self.progress.advance(len as u64, description.name.as_str());
            }
        }
    }
}

fn summarize(scan: Scan<'_>, written: Written, started: Instant) -> CompressSummary {
    let count = |kind| {
        scan.entries
            .iter()
            .filter(|entry| entry.description.kind == kind)
            .count() as u64
    };
    CompressSummary {
        files: count(EntryKind::File),
        directories: count(EntryKind::Directory),
        symlinks: count(EntryKind::Symlink),
        input_bytes: written.input_bytes,
        archive_bytes: written.archive_bytes,
        elapsed: started.elapsed(),
        warnings: scan.warnings,
        skipped_existing_archive: false,
    }
}
