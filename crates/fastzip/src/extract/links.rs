use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::path::parent_folder;
use super::plan::SelectedFile;
use crate::archive::Archive;
use crate::error::{Action, IoContext};
use crate::storage::temporary_name;
use crate::{CancelToken, Error, ExistingFiles, Warning};

#[derive(Default)]
pub(super) struct LinkTargets {
    by_position: HashMap<usize, String>,
    pub(super) warnings: Vec<Warning>,
}

impl LinkTargets {
    pub(super) fn read(
        archive: &Archive<'_>,
        links: &[SelectedFile<'_>],
        cancel: &CancelToken,
    ) -> Result<Self, Error> {
        let mut targets = Self::default();
        let mut reader = archive.reader();
        for link in links {
            cancel.check()?;
            let content = reader.read(link.entry)?;
            match std::str::from_utf8(content) {
                Ok(target) if link.path.keeps_link_target_inside(target) => {
                    let target = target.to_owned();
                    targets.by_position.insert(link.position, target);
                }
                _ => targets.warnings.push(Warning::SkippedUnsafeSymlink {
                    name: link.entry.name().to_owned(),
                    target: String::from_utf8_lossy(content).into_owned(),
                }),
            }
        }
        Ok(targets)
    }

    pub(super) fn of(&self, link: &SelectedFile<'_>) -> Option<&str> {
        self.by_position.get(&link.position).map(String::as_str)
    }
}

pub(super) enum LinkOutcome {
    Created,
    SkippedExisting,
    NotCreated(Warning),
}

pub(super) fn create_link(
    path: PathBuf,
    target: &str,
    existing: ExistingFiles,
) -> Result<LinkOutcome, Error> {
    let created = if path.symlink_metadata().is_err() {
        make_symlink(target, &path)
    } else {
        match existing {
            ExistingFiles::Fail => return Err(Error::AlreadyExists(path)),
            ExistingFiles::Skip => return Ok(LinkOutcome::SkippedExisting),
            ExistingFiles::Overwrite => replace_with_link(&path, target)?,
        }
    };
    Ok(match created {
        Ok(()) => LinkOutcome::Created,
        Err(_) => LinkOutcome::NotCreated(Warning::SymlinkNotCreated(path)),
    })
}

fn replace_with_link(path: &Path, target: &str) -> Result<io::Result<()>, Error> {
    let folder = path.parent().unwrap_or(Path::new("."));
    let made = temporary_name().make_in(folder, |temporary| make_symlink(target, temporary));
    let mut temporary = match made {
        Ok(temporary) => temporary,
        Err(error) => return Ok(Err(error)),
    };
    let replaced = fs::rename(temporary.path(), path);
    if replaced.is_ok() {
        temporary.disable_cleanup(true);
    } else if cfg!(windows) {
        let _ = fs::remove_dir(temporary.path());
    }
    replaced.during(Action::Create, path).map(Ok)
}

pub(super) fn refuse_links_below_links(
    links: &[SelectedFile<'_>],
    root: &Path,
) -> Result<(), Error> {
    let mut checked = BTreeSet::new();
    for link in links {
        let mut next = link.path.parent();
        while let Some(folder) = next
            && checked.insert(folder)
        {
            let found = root.join(folder).symlink_metadata();
            if found.is_ok_and(|found| found.is_symlink()) {
                return Err(Error::UnsafePath(link.entry.name().to_owned()));
            }
            next = parent_folder(folder);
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
