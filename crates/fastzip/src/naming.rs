use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use crate::Archive;
use crate::extract::is_usable_file_name;

pub const ARCHIVE_EXTENSION: &str = "zip";

/// The usual archive name for an input: its own name with `.zip` added.
pub fn default_archive_name(input: &Path) -> Option<OsString> {
    let absolute = std::path::absolute(input).ok();
    let name = input
        .file_name()
        .or_else(|| absolute.as_deref().and_then(Path::file_name))?;
    Some(with_archive_extension(name))
}

pub fn has_archive_extension(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(ARCHIVE_EXTENSION))
}

/// Turns a typed name into a file name ending in `.zip`, or `None` if it is not valid on this system.
pub fn archive_name_from_input(typed: &str) -> Option<OsString> {
    let typed = typed.trim();
    let name = if has_archive_extension(Path::new(typed)) {
        typed.into()
    } else {
        with_archive_extension(OsStr::new(typed))
    };
    (!is_only_dots_and_spaces(typed) && is_usable_file_name(name.to_str()?)).then_some(name)
}

fn is_only_dots_and_spaces(name: &str) -> bool {
    name.trim_matches(['.', ' ']).is_empty()
}

fn loses_its_last_character(folder_name: &OsStr) -> bool {
    cfg!(windows) && folder_name.to_string_lossy().ends_with(' ')
}

fn with_archive_extension(name: &OsStr) -> OsString {
    let mut name = name.to_os_string();
    name.push(".");
    name.push(ARCHIVE_EXTENSION);
    name
}

/// Where to extract an archive without nesting a file or folder in a folder of the same name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractionFolder {
    root: PathBuf,
    shown: PathBuf,
}

impl ExtractionFolder {
    pub fn exactly(folder: PathBuf) -> Self {
        Self {
            root: folder.clone(),
            shown: folder,
        }
    }

    /// A folder named after the archive inside `parent`, or `parent` itself if the archive only holds a file or folder of that name.
    pub fn suggested_by(archive_path: &Path, archive: &Archive<'_>, parent: &Path) -> Option<Self> {
        archive_path.extension()?;
        let name = archive_path.file_stem()?;
        if name.to_str().is_some_and(is_only_dots_and_spaces) || loses_its_last_character(name) {
            return None;
        }
        let is_in_archive = archive
            .only_top_folder()
            .is_some_and(|top| name.to_str() == Some(top));
        let is_only_file =
            matches!(archive.entries(), [file] if name.to_str() == Some(file.name()));
        let parent_folder = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        if is_only_file {
            return Some(Self::exactly(parent_folder.to_path_buf()));
        }
        let shown = parent.join(name);
        let root = if is_in_archive {
            parent_folder.to_path_buf()
        } else {
            shown.clone()
        };
        Some(Self { root, shown })
    }

    /// The folder to pass to [`Extractor::extract`](crate::Extractor::extract).
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The folder in which the user will find the files.
    pub fn shown(&self) -> &Path {
        &self.shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Compressor, Input};

    fn archive_with(name: &str) -> Archive<'static> {
        let inputs = [Input::memory(name, b"content".as_slice())];
        let (_, bytes) = Compressor::new()
            .compress_to_writer(inputs, Vec::new())
            .unwrap();
        Archive::from_bytes(bytes).unwrap()
    }

    fn root_of(path: &str, entry: &str) -> PathBuf {
        let parent = Path::new("downloads");
        ExtractionFolder::suggested_by(Path::new(path), &archive_with(entry), parent)
            .unwrap()
            .root
    }

    #[test]
    fn an_archive_is_named_after_its_input() {
        assert_eq!(
            default_archive_name(Path::new("a/notes.txt")).unwrap(),
            "notes.txt.zip"
        );
        assert!(default_archive_name(Path::new(".")).is_some());
    }

    #[test]
    fn a_folder_is_added_unless_the_archive_brings_it() {
        let downloads = Path::new("downloads");
        assert_eq!(root_of("photos.zip", "photos/a"), downloads);
        assert_eq!(root_of("photos.zip", "a"), downloads.join("photos"));
        assert_eq!(root_of("photos.zip", "other/a"), downloads.join("photos"));
    }

    #[test]
    fn a_compressed_file_returns_to_its_own_folder() {
        let downloads = Path::new("downloads");
        assert_eq!(root_of("notes.txt.zip", "notes.txt"), downloads);
        assert_eq!(root_of("notes.zip", "notes.txt"), downloads.join("notes"));
    }

    #[test]
    fn a_name_without_extension_suggests_no_folder() {
        let (path, archive) = (Path::new("photos"), archive_with("a"));
        assert_eq!(
            ExtractionFolder::suggested_by(path, &archive, Path::new("")),
            None
        );
    }

    #[test]
    fn a_name_of_only_dots_cannot_lead_to_another_folder() {
        for path in ["..zip", "...zip", "....zip", ". .zip", " .zip"] {
            let suggested =
                ExtractionFolder::suggested_by(Path::new(path), &archive_with("a"), Path::new(""));
            assert_eq!(suggested, None, "{path}");
        }
    }

    #[test]
    fn typed_names_get_the_extension_once() {
        assert_eq!(archive_name_from_input(" mine ").unwrap(), "mine.zip");
        assert_eq!(archive_name_from_input("mine.ZIP").unwrap(), "mine.ZIP");
        assert_eq!(archive_name_from_input("a.tar").unwrap(), "a.tar.zip");
    }

    #[test]
    fn typed_names_cannot_leave_their_folder() {
        for typed in ["", " ", "..", "../a", "a/b", "/a", "a\0"] {
            assert_eq!(archive_name_from_input(typed), None, "{typed:?}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn typed_names_must_be_possible_on_windows() {
        for typed in ["a\\b", "C:a", "a?", "nul", "COM1.zip"] {
            assert_eq!(archive_name_from_input(typed), None, "{typed:?}");
        }
    }
}
