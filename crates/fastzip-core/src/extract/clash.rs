use std::collections::hash_map::Entry as Slot;
use std::collections::{BTreeSet, HashMap};
use std::hash::{DefaultHasher, Hasher};

use super::plan::{SelectedFile, Selection};
use crate::Error;

const NUMBER_OF_SECOND_FILE: u64 = 2;
const DOES_SYSTEM_IGNORE_CASE: bool = cfg!(any(windows, target_os = "macos"));

impl Selection<'_> {
    pub(super) fn number_clashing_files(&mut self) -> Result<(), Error> {
        let folders = self.folders()?;
        if !self.may_have_clashes(&folders) {
            return Ok(());
        }
        let mut next_number: HashMap<String, u64> = folders
            .into_iter()
            .map(|folder| (as_the_system_compares(folder), NUMBER_OF_SECOND_FILE))
            .collect();
        let files = self.files.iter_mut().chain(&mut self.symlinks);
        let clashing: Vec<&mut SelectedFile<'_>> = files
            .filter(
                |file| match next_number.entry(as_the_system_compares(file.path.as_str())) {
                    Slot::Vacant(free) => {
                        free.insert(NUMBER_OF_SECOND_FILE);
                        false
                    }
                    Slot::Occupied(_) => true,
                },
            )
            .collect();
        for file in clashing {
            let wanted = as_the_system_compares(file.path.as_str());
            let mut number = next_number[&wanted];
            loop {
                let path = file.path.numbered(number);
                number += 1;
                if let Slot::Vacant(free) = next_number.entry(as_the_system_compares(path.as_str()))
                {
                    free.insert(NUMBER_OF_SECOND_FILE);
                    file.path = path;
                    break;
                }
            }
            next_number.insert(wanted, number);
        }
        Ok(())
    }

    fn may_have_clashes(&self, folders: &BTreeSet<&str>) -> bool {
        let files = self.files.iter().chain(&self.symlinks);
        let mut hashes: Vec<u64> = files
            .map(|file| file.path.as_str())
            .chain(folders.iter().copied())
            .map(hash_as_the_system_compares)
            .collect();
        hashes.sort_unstable();
        !hashes.is_sorted_by(|before, after| before < after)
    }
}

fn hash_as_the_system_compares(path: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    if DOES_SYSTEM_IGNORE_CASE {
        for character in path.chars().flat_map(char::to_uppercase) {
            hasher.write_u32(character.into());
        }
    } else {
        hasher.write(path.as_bytes());
    }
    hasher.finish()
}

fn as_the_system_compares(path: &str) -> String {
    if DOES_SYSTEM_IGNORE_CASE {
        path.to_uppercase()
    } else {
        path.to_owned()
    }
}
