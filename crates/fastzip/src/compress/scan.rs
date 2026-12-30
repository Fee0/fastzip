use std::borrow::Cow;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs::{self, DirEntry, Metadata};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::input::{Input, InputSource};
use crate::engine::{Job, QueueLimits, WorkQueue, run_workers};
use crate::error::{Action, IoContext};
use crate::filter::NameFilter;
use crate::format::{
    BlockSize, EntryDescription, EntryKind, EntryName, Timestamp, UncompressedLen,
};
use crate::sync::IgnorePoison;
use crate::{CancelToken, Error, Result, Warning};

const DEFAULT_FILE_PERMISSIONS: u32 = 0o644;
#[cfg(not(unix))]
const DEFAULT_DIRECTORY_PERMISSIONS: u32 = 0o755;

pub(super) enum Content<'a> {
    Nothing,
    Memory(Cow<'a, [u8]>),
    File(PathBuf),
}

pub(super) struct ScannedEntry<'a> {
    pub(super) description: EntryDescription,
    pub(super) content: Content<'a>,
}

struct Child {
    path: PathBuf,
    name: EntryName,
    metadata: Metadata,
    folder: Option<usize>,
}

struct UnlistedFolder {
    index: usize,
    path: PathBuf,
    name: Option<EntryName>,
}

#[derive(Default)]
pub(super) struct Scan<'a> {
    pub(super) entries: Vec<ScannedEntry<'a>>,
    pub(super) warnings: Vec<Warning>,
    archive: Option<PathBuf>,
    filter: NameFilter,
    cancel: CancelToken,
    threads: usize,
}

impl<'a> Scan<'a> {
    pub(super) fn of(
        inputs: impl IntoIterator<Item = Input<'a>>,
        archive: Option<&Path>,
        filter: &NameFilter,
        cancel: &CancelToken,
        threads: usize,
    ) -> Result<Self> {
        let mut scan = Self {
            archive: archive.and_then(|path| fs::canonicalize(path).ok()),
            filter: filter.clone(),
            cancel: cancel.clone(),
            threads,
            ..Self::default()
        };
        let mut input_count = 0;
        for input in inputs {
            scan.add_input(input)?;
            input_count += 1;
        }
        let may_repeat_names = input_count > 1;
        if may_repeat_names {
            scan.refuse_duplicate_names()?;
        }
        Ok(scan)
    }

    pub(super) fn total_bytes(&self) -> u64 {
        self.entries.iter().map(|e| e.description.size.0).sum()
    }

    fn add_input(&mut self, input: Input<'a>) -> Result<()> {
        match input.0 {
            InputSource::Path(path) => {
                let name = match path.file_name() {
                    Some(name) => Some(EntryName::from_relative_path(Path::new(name))?),
                    None => None,
                };
                self.add_named_path(path, name)
            }
            InputSource::RenamedPath { path, name } => {
                let name = EntryName::from_user(&name)?;
                self.add_named_path(path, Some(name))
            }
            InputSource::Memory { name, content } => {
                let name = EntryName::from_user(&name)?;
                if !self.filter.admits(name.as_str()) {
                    return Ok(());
                }
                self.entries.push(ScannedEntry {
                    description: EntryDescription {
                        name,
                        kind: EntryKind::File,
                        permissions: DEFAULT_FILE_PERMISSIONS,
                        modified: Timestamp::UNKNOWN,
                        size: UncompressedLen(content.len() as u64),
                    },
                    content: Content::Memory(content),
                });
                Ok(())
            }
        }
    }

    fn add_named_path(&mut self, path: PathBuf, name: Option<EntryName>) -> Result<()> {
        let metadata = fs::metadata(&path).during(Action::Read, &path)?;
        if metadata.is_dir() {
            if let Some(name) = &name {
                self.add_directory(name.clone(), &metadata);
            }
            self.add_content(path, name)
        } else {
            let name = name.ok_or_else(|| Error::UnsupportedName(path.display().to_string()))?;
            self.add_file(path, name, &metadata);
            Ok(())
        }
    }

    fn add_content(&mut self, folder: PathBuf, name: Option<EntryName>) -> Result<()> {
        let mut listed = self.search(UnlistedFolder {
            index: 0,
            path: folder,
            name,
        })?;
        let mut open_folders = vec![std::mem::take(&mut listed[0]).into_iter()];
        while let Some(children) = open_folders.last_mut() {
            let Some(child) = children.next() else {
                open_folders.pop();
                continue;
            };
            if let Some(folder) = child.folder {
                self.add_directory(child.name, &child.metadata);
                open_folders.push(std::mem::take(&mut listed[folder]).into_iter());
            } else if child.metadata.is_symlink() {
                self.add_symlink(&child.path, child.name, &child.metadata)?;
            } else {
                self.add_file(child.path, child.name, &child.metadata);
            }
        }
        Ok(())
    }

    fn search(&self, root: UnlistedFolder) -> Result<Vec<Vec<Child>>> {
        let only_follow_ups = QueueLimits {
            unit_count: 0,
            max_open_units: 0,
            max_running_follow_ups: usize::MAX,
        };
        let queue = WorkQueue::new(only_follow_ups, &self.cancel);
        let listed = Mutex::new(vec![Vec::new()]);
        let list_one = |folder: UnlistedFolder| {
            let mut children = self.list(&folder.path, folder.name.as_ref())?;
            let mut listed = listed.lock().ignore_poison();
            let subfolders = number_subfolders(&mut children, listed.len());
            listed.extend(subfolders.iter().map(|_| Vec::new()));
            listed[folder.index] = children;
            drop(listed);
            queue.push_follow_ups(subfolders);
            Ok(())
        };
        list_one(root)?;
        let subfolder_count = listed.lock().ignore_poison().len() - 1;
        run_workers(self.threads.min(subfolder_count), || {
            queue.run_jobs(|job| match job {
                Job::FollowUp(folder) => list_one(folder),
                Job::Unit(_) => unreachable!("folders are only queued as follow-ups"),
            });
        });
        queue.into_result()?;
        Ok(listed.into_inner().ignore_poison())
    }

    fn list(&self, folder: &Path, name: Option<&EntryName>) -> Result<Vec<Child>> {
        self.cancel.check()?;
        let mut children = Vec::new();
        for child in fs::read_dir(folder).during(Action::List, folder)? {
            let child = child.during(Action::List, folder)?;
            children.extend(self.unless_excluded(&child, name)?);
        }
        children.sort_unstable_by(|a, b| a.name.as_str().cmp(b.name.as_str()));
        Ok(children)
    }

    fn unless_excluded(
        &self,
        child: &DirEntry,
        folder: Option<&EntryName>,
    ) -> Result<Option<Child>> {
        let path = child.path();
        let name = match path.file_name().and_then(OsStr::to_str) {
            Some(file_name) => EntryName::child_of(folder, file_name)?,
            None => return Err(Error::UnsupportedName(path.display().to_string())),
        };
        if self.filter.excludes(name.as_str()) {
            return Ok(None);
        }
        let metadata = child.metadata().during(Action::Read, &path)?;
        Ok(Some(Child {
            path,
            name,
            metadata,
            folder: None,
        }))
    }

    fn add_directory(&mut self, name: EntryName, metadata: &Metadata) {
        if !self.filter.admits(name.as_str()) {
            return;
        }
        self.entries.push(ScannedEntry {
            description: describe(
                name.into_directory(),
                EntryKind::Directory,
                metadata,
                UncompressedLen(0),
            ),
            content: Content::Nothing,
        });
    }

    fn add_symlink(&mut self, path: &Path, name: EntryName, metadata: &Metadata) -> Result<()> {
        if !self.filter.admits(name.as_str()) {
            return Ok(());
        }
        let target = fs::read_link(path).during(Action::Read, path)?;
        let target = target
            .to_str()
            .ok_or_else(|| Error::UnsupportedName(target.display().to_string()))?;
        let target = if cfg!(windows) {
            target.replace('\\', "/")
        } else {
            target.to_owned()
        };
        if name.is_left_by_link_to(&target) {
            self.warnings
                .push(Warning::SymlinkLeavesArchive(path.to_path_buf()));
        }
        let target = target.into_bytes();
        self.entries.push(ScannedEntry {
            description: describe(
                name,
                EntryKind::Symlink,
                metadata,
                UncompressedLen(target.len() as u64),
            ),
            content: Content::Memory(target.into()),
        });
        Ok(())
    }

    fn add_file(&mut self, path: PathBuf, name: EntryName, metadata: &Metadata) {
        if !self.filter.admits(name.as_str()) {
            return;
        }
        if self.is_the_archive(&path) {
            self.warnings.push(Warning::SkippedArchiveItself(path));
        } else if !metadata.is_file() {
            self.warnings.push(Warning::SkippedSpecialFile(path));
        } else {
            let exact = if may_matter_that_listings_are_outdated(metadata) {
                fs::metadata(&path).ok()
            } else {
                None
            };
            let metadata = exact.as_ref().unwrap_or(metadata);
            let size = UncompressedLen(metadata.len());
            self.entries.push(ScannedEntry {
                description: describe(name, EntryKind::File, metadata, size),
                content: Content::File(path),
            });
        }
    }

    fn is_the_archive(&self, path: &Path) -> bool {
        self.archive.as_ref().is_some_and(|archive| {
            archive.file_name() == path.file_name()
                && fs::canonicalize(path).is_ok_and(|path| path == *archive)
        })
    }

    fn refuse_duplicate_names(&self) -> Result<()> {
        let mut seen = HashSet::with_capacity(self.entries.len());
        for entry in &self.entries {
            let name = entry.description.name.as_str();
            if !seen.insert(name.trim_end_matches('/')) {
                return Err(Error::DuplicateName(name.to_owned()));
            }
        }
        Ok(())
    }
}

fn number_subfolders(children: &mut [Child], first_index: usize) -> Vec<UnlistedFolder> {
    let subfolders = children.iter_mut().filter(|child| child.metadata.is_dir());
    subfolders
        .zip(first_index..)
        .map(|(child, index)| {
            child.folder = Some(index);
            UnlistedFolder {
                index,
                path: child.path.clone(),
                name: Some(child.name.clone()),
            }
        })
        .collect()
}

fn may_matter_that_listings_are_outdated(listed: &Metadata) -> bool {
    let is_split_up = BlockSize::STANDARD.count_in(UncompressedLen(listed.len())) > 1;
    cfg!(windows) && (listed.len() == 0 || is_split_up)
}

fn describe(
    name: EntryName,
    kind: EntryKind,
    metadata: &Metadata,
    size: UncompressedLen,
) -> EntryDescription {
    EntryDescription {
        name,
        kind,
        permissions: permissions(kind, metadata),
        modified: modified_time(metadata),
        size,
    }
}

pub(super) fn modified_time(metadata: &Metadata) -> Timestamp {
    metadata
        .modified()
        .map_or(Timestamp::UNKNOWN, Timestamp::from_system_time)
}

#[cfg(unix)]
fn permissions(_: EntryKind, metadata: &Metadata) -> u32 {
    std::os::unix::fs::MetadataExt::mode(metadata)
}

#[cfg(not(unix))]
fn permissions(kind: EntryKind, _: &Metadata) -> u32 {
    match kind {
        EntryKind::Directory => DEFAULT_DIRECTORY_PERMISSIONS,
        EntryKind::File | EntryKind::Symlink => DEFAULT_FILE_PERMISSIONS,
    }
}
