use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hasher};
use std::io;
use std::path::Path;

use tempfile::TempDir;

use super::path::path_components;
use super::plan::{SelectedFile, Selection};
use crate::Error;
use crate::storage::temporary_name;

const NUMBER_OF_SECOND_FILE: u64 = 2;
const USUALLY_IGNORES_CASE: bool = cfg!(any(windows, target_os = "macos"));

impl Selection<'_> {
    pub(super) fn number_clashing_files(&mut self, root: &Path) -> Result<(), Error> {
        let folders = self.folders()?;
        if !self.may_have_clashes(&folders) {
            return Ok(());
        }
        let mut taken = TakenPaths::inside(root);
        for folder in folders {
            taken.take(folder);
        }
        let mut next_number: HashMap<String, u64> = HashMap::new();
        let clashing: Vec<&mut SelectedFile<'_>> = self
            .files
            .iter_mut()
            .chain(&mut self.symlinks)
            .filter(|file| !taken.take(file.path.as_str()))
            .collect();
        for file in clashing {
            let number = next_number
                .entry(spelling_shared_by_possible_clashes(file.path.as_str()).into_owned())
                .or_insert(NUMBER_OF_SECOND_FILE);
            loop {
                let path = file.path.numbered(*number);
                *number += 1;
                if taken.take(path.as_str()) {
                    file.path = path;
                    break;
                }
            }
        }
        Ok(())
    }

    fn may_have_clashes(&self, folders: &BTreeSet<&str>) -> bool {
        let files = self.files.iter().chain(&self.symlinks);
        let mut hashes: Vec<u64> = files
            .map(|file| file.path.as_str())
            .chain(folders.iter().copied())
            .map(|path| {
                let mut hasher = DefaultHasher::new();
                hasher.write(spelling_shared_by_possible_clashes(path).as_bytes());
                hasher.finish()
            })
            .collect();
        hashes.sort_unstable();
        hashes.windows(2).any(|pair| pair[0] == pair[1])
    }
}

fn spelling_shared_by_possible_clashes(path: &str) -> Cow<'_, str> {
    if !path.is_ascii() {
        decomposed(&without_case(&decomposed(path)))
            .into_owned()
            .into()
    } else if path.bytes().any(|b| b.is_ascii_uppercase()) {
        path.to_ascii_lowercase().into()
    } else {
        path.into()
    }
}

fn without_case(path: &str) -> String {
    path.chars()
        .flat_map(char::to_uppercase)
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(target_os = "macos")]
fn decomposed(path: &str) -> Cow<'_, str> {
    use unicode_normalization::UnicodeNormalization;

    path.nfd().collect()
}

#[cfg(not(target_os = "macos"))]
fn decomposed(path: &str) -> Cow<'_, str> {
    path.into()
}

struct TakenPaths<'r> {
    by_shared_spelling: HashMap<String, Vec<String>>,
    names: NameComparison<'r>,
}

impl<'r> TakenPaths<'r> {
    fn inside(root: &'r Path) -> Self {
        Self {
            by_shared_spelling: HashMap::new(),
            names: NameComparison::inside(root),
        }
    }

    fn take(&mut self, path: &str) -> bool {
        let similar = self
            .by_shared_spelling
            .entry(spelling_shared_by_possible_clashes(path).into_owned())
            .or_default();
        let is_free = !similar
            .iter()
            .any(|taken| self.names.finds_the_same_file(taken, path));
        if is_free {
            similar.push(path.to_owned());
        }
        is_free
    }
}

struct NameComparison<'r> {
    root: &'r Path,
    trial_folder: Option<io::Result<TempDir>>,
}

impl<'r> NameComparison<'r> {
    fn inside(root: &'r Path) -> Self {
        Self {
            root,
            trial_folder: None,
        }
    }

    fn finds_the_same_file(&mut self, a: &str, b: &str) -> bool {
        if a == b {
            return true;
        }
        let trial_folder = self
            .trial_folder
            .get_or_insert_with(|| temporary_folder_near(self.root));
        let found = match trial_folder {
            Ok(folder) => is_every_name_found_by_the_other(folder.path(), a, b),
            Err(_) => return USUALLY_IGNORES_CASE,
        };
        found.unwrap_or(USUALLY_IGNORES_CASE)
    }
}

fn temporary_folder_near(root: &Path) -> io::Result<TempDir> {
    let existing_folder = root.ancestors().find(|folder| folder.is_dir());
    temporary_name().tempdir_in(existing_folder.unwrap_or(Path::new(".")))
}

fn is_every_name_found_by_the_other(trial_folder: &Path, a: &str, b: &str) -> io::Result<bool> {
    for (a, b) in path_components(a).zip(path_components(b)) {
        if a == b {
            continue;
        }
        let trial = trial_folder.join(a);
        File::create(&trial)?;
        let is_found = trial_folder.join(b).symlink_metadata().is_ok();
        fs::remove_file(trial)?;
        if !is_found {
            return Ok(false);
        }
    }
    Ok(true)
}
