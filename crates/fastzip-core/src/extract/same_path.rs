use std::borrow::Cow;
use std::collections::HashMap;
use std::collections::HashSet;
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hasher};
use std::io;
use std::path::Path;

use tempfile::TempDir;

use super::path::SafePath;
use super::plan::{SelectedFile, Selection};
use crate::storage::temporary_name;
use crate::{Error, ExistingFiles, Warning};

const USUALLY_IGNORES_CASE: bool = cfg!(any(windows, target_os = "macos"));

impl Selection<'_> {
    pub(super) fn keep_one_entry_per_path(
        &mut self,
        root: &Path,
        existing: ExistingFiles,
    ) -> Result<Vec<Warning>, Error> {
        if !self.may_repeat_a_path() {
            return Ok(Vec::new());
        }
        let mut warnings = self.keep_one_per(exact_path, existing, |_, _| true)?;
        let mut names = NameComparison::inside(root);
        let is_same_path = |a: &SafePath, b: &SafePath| names.finds_the_same_file(a, b);
        warnings.extend(self.keep_one_per(path_without_case, existing, is_same_path)?);
        Ok(warnings)
    }

    fn may_repeat_a_path(&self) -> bool {
        let mut hashes: Vec<u64> = self
            .files
            .iter()
            .chain(&self.symlinks)
            .map(|file| {
                let mut hasher = DefaultHasher::new();
                hasher.write(path_without_case(&file.path).as_bytes());
                hasher.finish()
            })
            .collect();
        hashes.sort_unstable();
        hashes.windows(2).any(|pair| pair[0] == pair[1])
    }

    fn keep_one_per(
        &mut self,
        key: for<'p> fn(&'p SafePath) -> Cow<'p, str>,
        existing: ExistingFiles,
        mut is_same_path: impl FnMut(&SafePath, &SafePath) -> bool,
    ) -> Result<Vec<Warning>, Error> {
        let mut candidates: Vec<_> = self.files.iter().chain(&self.symlinks).collect();
        candidates.sort_unstable_by_key(|candidate| candidate.position);
        let mut kept: HashMap<_, Vec<&SelectedFile<'_>>> = HashMap::with_capacity(candidates.len());
        let mut skipped = Vec::new();
        for candidate in candidates {
            let similar = kept.entry(key(&candidate.path)).or_default();
            let earlier = similar
                .iter_mut()
                .find(|earlier| is_same_path(&earlier.path, &candidate.path));
            let Some(earlier) = earlier else {
                similar.push(candidate);
                continue;
            };
            let keeps_later =
                existing != ExistingFiles::Skip || earlier.entry.name() == candidate.entry.name();
            if keeps_later {
                skipped.push((std::mem::replace(earlier, candidate), candidate));
            } else {
                skipped.push((candidate, *earlier));
            }
        }
        let mut warnings = Vec::with_capacity(skipped.len());
        let mut skipped_positions = HashSet::with_capacity(skipped.len());
        for (skipped, kept) in skipped {
            let (name, kept) = (skipped.entry.name(), kept.entry.name());
            if existing == ExistingFiles::Fail && name != kept {
                return Err(Error::SamePath {
                    first: name.to_owned(),
                    second: kept.to_owned(),
                });
            }
            warnings.push(Warning::SkippedSamePath {
                name: name.to_owned(),
                kept: kept.to_owned(),
            });
            skipped_positions.insert(skipped.position);
        }
        for files in [&mut self.files, &mut self.symlinks] {
            files.retain(|file| !skipped_positions.contains(&file.position));
        }
        Ok(warnings)
    }
}

fn exact_path(path: &SafePath) -> Cow<'_, str> {
    path.as_str().into()
}

fn path_without_case(path: &SafePath) -> Cow<'_, str> {
    let path = path.as_str();
    if path
        .bytes()
        .any(|b| b.is_ascii_uppercase() || !b.is_ascii())
    {
        path.chars().flat_map(char::to_lowercase).collect()
    } else {
        path.into()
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

    fn finds_the_same_file(&mut self, a: &SafePath, b: &SafePath) -> bool {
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

fn is_every_name_found_by_the_other(
    trial_folder: &Path,
    a: &SafePath,
    b: &SafePath,
) -> io::Result<bool> {
    for (a, b) in a.components().zip(b.components()) {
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
