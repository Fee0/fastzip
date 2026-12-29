use std::collections::BTreeSet;
use std::ops::Range;
use std::path::Path;
use std::sync::OnceLock;

use super::path::SafePath;
use super::splitting::StreamSplitting;
use crate::archive::{Archive, Entry};
use crate::filter::NameFilter;
use crate::format::{ArchiveOffset, BlockSize, UncompressedLen};
use crate::resume::PieceLimits;
use crate::{EntryKind, Error, Method, Warning};

const FILES_WRITTEN_SIDE_BY_SIDE: usize = 16;
const USEFUL_WRITERS_PER_FILE: usize = 6;
const USEFUL_THREADS_PER_SPLIT_STREAM: usize = 8;
const BATCH_LEN_BYTES: u64 = 512 << 10;
const BATCH_MAX_ENTRIES: usize = 8;
const DISTANT_ARCHIVE_PARTS: usize = 16;
const IS_WRITING_FAR_AHEAD_SLOW: bool = cfg!(windows);
const SMALLEST_FILE_WRITTEN_IN_ORDER_BYTES: u64 = 64 << 20;
const LONGEST_LINK_TARGET: u64 = 64 << 10;

pub(super) struct SelectedFile<'a> {
    pub(super) entry: &'a Entry,
    pub(super) path: SafePath,
}

#[derive(Default)]
pub(super) struct Selection<'a> {
    pub(super) files: Vec<SelectedFile<'a>>,
    pub(super) symlinks: Vec<SelectedFile<'a>>,
    pub(super) directories: Vec<SelectedFile<'a>>,
}

impl<'a> Selection<'a> {
    pub(super) fn of(archive: &'a Archive<'_>, filter: &NameFilter) -> Result<Self, Error> {
        let mut selection = Self::default();
        selection.files.reserve(archive.entries().len());
        for entry in archive.entries() {
            if !filter.admits(entry.name()) {
                continue;
            }
            let path = SafePath::check(entry.name())?;
            let Some(path) = path else {
                if entry.kind() == EntryKind::Directory {
                    continue;
                }
                return Err(Error::UnsafePath(entry.name().to_owned()));
            };
            let selected = SelectedFile { entry, path };
            match entry.kind() {
                EntryKind::Directory => selection.directories.push(selected),
                EntryKind::File => {
                    entry.refuse_unsupported()?;
                    selection.files.push(selected);
                }
                EntryKind::Symlink => {
                    entry.refuse_unsupported()?;
                    if entry.size() > LONGEST_LINK_TARGET {
                        return Err(Error::UnsafePath(entry.name().to_owned()));
                    }
                    selection.symlinks.push(selected);
                }
            }
        }
        selection
            .files
            .sort_by_key(|file| file.entry.header_offset());
        Ok(selection)
    }

    pub(super) fn without_files<'s>(&'s self, folders: &BTreeSet<&'s str>) -> Vec<&'s str> {
        let mut with_files = BTreeSet::new();
        for file in &self.files {
            add_with_parents(file.path.parent(), &mut with_files);
        }
        folders.difference(&with_files).copied().collect()
    }

    pub(super) fn folders(&self) -> Result<BTreeSet<&str>, Error> {
        let mut folders = BTreeSet::new();
        for directory in &self.directories {
            add_with_parents(Some(directory.path.as_str()), &mut folders);
        }
        let mut previous = None;
        for file in self.files.iter().chain(&self.symlinks) {
            let parent = file.path.parent();
            if parent != previous {
                add_with_parents(parent, &mut folders);
                previous = parent;
            }
        }
        for link in &self.symlinks {
            if folders.contains(link.path.as_str()) {
                return Err(Error::UnsafePath(link.entry.name().to_owned()));
            }
        }
        Ok(folders)
    }

    pub(super) fn renamed(&self, root: &Path) -> Vec<Warning> {
        [&self.files, &self.symlinks, &self.directories]
            .into_iter()
            .flatten()
            .filter(|selected| selected.path.differs_from(selected.entry.name()))
            .map(|selected| Warning::Renamed {
                name: selected.entry.name().to_owned(),
                path: selected.path.inside(root),
            })
            .collect()
    }

    pub(super) fn total_bytes(&self) -> u64 {
        self.files
            .iter()
            .chain(&self.symlinks)
            .fold(0, |sum, file| sum.saturating_add(file.entry.size()))
    }
}

fn add_with_parents<'p>(folder: Option<&'p str>, folders: &mut BTreeSet<&'p str>) {
    let mut next = folder;
    while let Some(folder) = next
        && folders.insert(folder)
    {
        next = folder
            .rsplit_once(std::path::MAIN_SEPARATOR)
            .map(|(parent, _)| parent);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum WorkUnit {
    Batch(Range<usize>),
    IndexedBlock { large_file: usize, block: usize },
    StoredBlock { large_file: usize, block: u64 },
    WholeStream { large_file: usize },
    StreamPiece { piece: usize },
}

pub(super) struct SplitPlan {
    pub(super) large_file: usize,
    pub(super) compressed_piece_len: u64,
    pub(super) limits: PieceLimits,
}

pub(super) struct LargeFile {
    pub(super) file: usize,
    pub(super) block_starts: Vec<u64>,
    pub(super) content_start: OnceLock<ArchiveOffset>,
}

#[derive(Default)]
pub(super) struct Plan {
    pub(super) units: Vec<WorkUnit>,
    pub(super) large_files: Vec<LargeFile>,
    pub(super) file_written_in_order: Option<usize>,
    pub(super) split_stream: Option<SplitPlan>,
    side_by_side: SideBySide,
}

#[derive(Default)]
struct SideBySide {
    files: Vec<Vec<WorkUnit>>,
}

impl SideBySide {
    fn alternate_between_files(&mut self) -> Vec<WorkUnit> {
        let longest = self.files.iter().map(Vec::len).max().unwrap_or(0);
        let mut files: Vec<_> = self.files.drain(..).map(Vec::into_iter).collect();
        (0..longest)
            .flat_map(|_| {
                files
                    .iter_mut()
                    .filter_map(Iterator::next)
                    .collect::<Vec<_>>()
            })
            .collect()
    }
}

impl Plan {
    pub(super) fn for_files(
        archive: &Archive<'_>,
        files: &[SelectedFile<'_>],
        splitting: &StreamSplitting,
        threads: usize,
    ) -> Self {
        let mut plan = Self::default();
        let stream_to_split = stream_holding_most_work(archive, files)
            .filter(|&file| splitting.suits(archive, files[file].entry, threads));
        let mut batch_start = 0;
        let mut batch_bytes = 0;
        let mut batch_first_offset = ArchiveOffset::default();
        for (index, file) in files.iter().enumerate() {
            let entry = file.entry;
            let cost = entry.size().max(entry.compressed_size());
            let is_large = cost > BlockSize::STANDARD.bytes() as u64;
            let span =
                entry.header_offset().0 + entry.expected_len_in_archive() - batch_first_offset.0;
            let is_batch_full = index - batch_start == BATCH_MAX_ENTRIES
                || batch_bytes + cost > BATCH_LEN_BYTES
                || span > 2 * BATCH_LEN_BYTES;
            if is_large || is_batch_full {
                plan.add_batch(batch_start..index);
                batch_start = index;
                batch_bytes = 0;
            }
            if is_large {
                if stream_to_split == Some(index) {
                    plan.add_split_stream(index, entry, splitting);
                } else {
                    plan.add_large_file(archive, index, entry);
                }
                batch_start = index + 1;
            } else {
                if batch_start == index {
                    batch_first_offset = entry.header_offset();
                }
                batch_bytes += cost;
            }
        }
        plan.add_batch(batch_start..files.len());
        plan.flush_side_by_side();
        plan.keep_threads_in_distant_folders();
        if IS_WRITING_FAR_AHEAD_SLOW {
            plan.file_written_in_order = plan.only_very_large_file(files);
        }
        plan
    }

    fn only_very_large_file(&self, files: &[SelectedFile<'_>]) -> Option<usize> {
        let mut very_large = (0..self.large_files.len()).filter(|&large_file| {
            let entry = files[self.large_files[large_file].file].entry;
            entry.size() >= SMALLEST_FILE_WRITTEN_IN_ORDER_BYTES
        });
        let first = very_large.next();
        first.filter(|_| very_large.next().is_none())
    }

    fn keep_threads_in_distant_folders(&mut self) {
        let batches: Vec<Range<usize>> = self
            .units
            .iter()
            .filter_map(|unit| match unit {
                WorkUnit::Batch(files) => Some(files.clone()),
                _ => None,
            })
            .collect();
        let part_len = batches.len().div_ceil(DISTANT_ARCHIVE_PARTS).max(1);
        let mut from_all_parts = (0..part_len)
            .flat_map(|place_in_part| batches.iter().skip(place_in_part).step_by(part_len));
        for unit in &mut self.units {
            if let WorkUnit::Batch(files) = unit
                && let Some(distant_files) = from_all_parts.next()
            {
                files.clone_from(distant_files);
            }
        }
    }

    pub(super) fn useful_writing_threads(&self) -> usize {
        let is_batch = |unit: &&WorkUnit| matches!(unit, WorkUnit::Batch(_));
        let batches = self.units.iter().filter(is_batch).count();
        let split_streams = usize::from(self.split_stream.is_some());
        let whole_files = self.large_files.len() - split_streams;
        let useful = batches
            + whole_files * USEFUL_WRITERS_PER_FILE
            + split_streams * USEFUL_THREADS_PER_SPLIT_STREAM;
        useful.max(1)
    }

    fn add_batch(&mut self, files: Range<usize>) {
        if !files.is_empty() {
            self.units.push(WorkUnit::Batch(files));
        }
    }

    fn add_side_by_side(&mut self, blocks: Vec<WorkUnit>) {
        self.side_by_side.files.push(blocks);
        if self.side_by_side.files.len() == FILES_WRITTEN_SIDE_BY_SIDE {
            self.flush_side_by_side();
        }
    }

    fn flush_side_by_side(&mut self) {
        self.units
            .extend(self.side_by_side.alternate_between_files());
    }

    fn add_split_stream(&mut self, file: usize, entry: &Entry, splitting: &StreamSplitting) {
        let compressed_piece_len = splitting.compressed_piece_len(entry);
        let piece_count = entry.compressed_size().div_ceil(compressed_piece_len) as usize;
        self.units
            .extend((0..piece_count).map(|piece| WorkUnit::StreamPiece { piece }));
        self.split_stream = Some(SplitPlan {
            large_file: self.large_files.len(),
            compressed_piece_len,
            limits: splitting.limits(entry),
        });
        self.large_files.push(LargeFile {
            file,
            block_starts: Vec::new(),
            content_start: OnceLock::new(),
        });
    }

    fn add_large_file(&mut self, archive: &Archive<'_>, file: usize, entry: &Entry) {
        let large_file = self.large_files.len();
        let mut block_starts = Vec::new();
        if let Some(blocks) = archive.index().blocks_of(entry.checked()) {
            let mut start = 0;
            let mut units = Vec::with_capacity(blocks.len());
            for (block, record) in blocks.iter().enumerate() {
                block_starts.push(start);
                start += u64::from(record.compressed);
                units.push(WorkUnit::IndexedBlock { large_file, block });
            }
            self.add_side_by_side(units);
        } else if entry.method() == Method::Stored {
            let block_count = BlockSize::STORED_COPY.count_in(UncompressedLen(entry.size()));
            let units = (0..block_count).map(|block| WorkUnit::StoredBlock { large_file, block });
            self.add_side_by_side(units.collect());
        } else {
            self.units.push(WorkUnit::WholeStream { large_file });
        }
        self.large_files.push(LargeFile {
            file,
            block_starts,
            content_start: OnceLock::new(),
        });
    }
}

fn stream_holding_most_work(archive: &Archive<'_>, files: &[SelectedFile<'_>]) -> Option<usize> {
    let compressed_len = |file: &SelectedFile<'_>| file.entry.compressed_size();
    let total: u64 = files.iter().map(compressed_len).sum();
    let (largest, file) = files
        .iter()
        .enumerate()
        .max_by_key(|(_, file)| compressed_len(file))?;
    let is_one_stream = file.entry.method() == Method::Deflated
        && archive.index().blocks_of(file.entry.checked()).is_none()
        && file.entry.size() > BlockSize::STANDARD.bytes() as u64;
    (is_one_stream && compressed_len(file) > total / 2).then_some(largest)
}
