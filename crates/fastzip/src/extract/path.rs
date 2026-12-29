use std::borrow::Cow;
use std::path::{Path, PathBuf, is_separator};

use crate::{Error, Result};

#[cfg(windows)]
const REPLACEMENT: &str = "_";

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct SafePath(String);

pub(super) fn parent_folder(path: &str) -> Option<&str> {
    path.rsplit_once(std::path::MAIN_SEPARATOR)
        .map(|(parent, _)| parent)
}

pub(super) fn path_components(path: &str) -> impl Iterator<Item = &str> {
    path.split(std::path::MAIN_SEPARATOR)
}

impl SafePath {
    pub(super) fn check(name: &str) -> Result<Option<Self>> {
        let refuse = || Err(Error::UnsafePath(name.to_owned()));
        if name.starts_with(is_separator) {
            return refuse();
        }
        let mut path = String::with_capacity(name.len());
        for component in name.split(is_separator) {
            if component.is_empty() || component == "." {
                continue;
            }
            if component == ".." {
                return refuse();
            }
            let Some(component) = usable_file_name(component) else {
                return refuse();
            };
            if !path.is_empty() {
                path.push(std::path::MAIN_SEPARATOR);
            }
            path.push_str(&component);
        }
        Ok((!path.is_empty()).then_some(Self(path)))
    }

    pub(super) fn never_written() -> Self {
        Self(String::new())
    }

    pub(super) fn differs_from(&self, name: &str) -> bool {
        let wanted = name
            .split(is_separator)
            .filter(|component| !matches!(*component, "" | "."));
        !self.0.split(std::path::MAIN_SEPARATOR).eq(wanted)
    }

    pub(super) fn parent(&self) -> Option<&str> {
        parent_folder(&self.0)
    }

    pub(super) fn as_str(&self) -> &str {
        &self.0
    }

    pub(super) fn numbered(&self, number: u64) -> Self {
        let name_start = self.parent().map_or(0, |parent| parent.len() + 1);
        let name = &self.0[name_start..];
        let stem_len = match name.rfind('.') {
            None | Some(0) => name.len(),
            Some(dot) => dot,
        };
        let (before, extension) = self.0.split_at(name_start + stem_len);
        Self(format!("{before} ({number}){extension}"))
    }

    pub(super) fn inside(&self, folder: &Path) -> PathBuf {
        folder.join(&self.0)
    }

    pub(super) fn keeps_link_target_inside(&self, target: &str) -> bool {
        let depth = self.0.matches(std::path::MAIN_SEPARATOR).count();
        if target.is_empty() || target.starts_with(is_separator) {
            return false;
        }
        let mut parents = 0;
        let mut has_left_parents = false;
        for component in target.split(is_separator) {
            match component {
                "" | "." => {}
                ".." if has_left_parents => return false,
                ".." => parents += 1,
                name => {
                    has_left_parents = true;
                    if usable_file_name(name).is_none_or(|usable| usable != name) {
                        return false;
                    }
                }
            }
        }
        parents <= depth
    }
}

pub(crate) fn is_usable_file_name(name: &str) -> bool {
    !name.contains(std::path::is_separator)
        && usable_file_name(name).is_some_and(|usable| usable == name)
}

#[cfg(windows)]
fn usable_file_name(name: &str) -> Option<Cow<'_, str>> {
    const RESERVED_CHARACTERS: &[char] = &['<', '>', ':', '"', '|', '?', '*'];
    let is_reserved = |c: char| c.is_control() || RESERVED_CHARACTERS.contains(&c);
    let mut usable = Cow::Borrowed(name);
    if name.contains(is_reserved) {
        usable = name.replace(is_reserved, REPLACEMENT).into();
    }
    if usable.ends_with(['.', ' ']) {
        usable.to_mut().push_str(REPLACEMENT);
    }
    if is_device_name(&usable) {
        usable.to_mut().insert_str(0, REPLACEMENT);
    }
    Some(usable)
}

#[cfg(windows)]
fn is_device_name(name: &str) -> bool {
    const DEVICES: &[&str] = &["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let is_numbered_port = stem.char_indices().nth(3).is_some_and(|(at, digit)| {
        let (port, rest) = stem.split_at(at);
        rest.chars().count() == 1
            && matches!(digit, '1'..='9' | '¹' | '²' | '³')
            && ["COM", "LPT"].iter().any(|p| p.eq_ignore_ascii_case(port))
    });
    is_numbered_port || DEVICES.iter().any(|d| d.eq_ignore_ascii_case(stem))
}

#[cfg(not(windows))]
fn usable_file_name(name: &str) -> Option<Cow<'_, str>> {
    (!name.contains('\0')).then_some(Cow::Borrowed(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_refused(name: &str) -> bool {
        SafePath::check(name).is_err()
    }

    #[test]
    fn names_leaving_the_target_folder_are_refused() {
        for name in ["../a", "a/../../b", "/etc/passwd", "a/..", ".."] {
            assert!(is_refused(name), "{name}");
        }
    }

    #[test]
    fn harmless_oddities_are_cleaned_up() {
        let path = SafePath::check("./a//b/./c").unwrap().unwrap();
        assert_eq!(
            path.inside(Path::new("")),
            Path::new("a").join("b").join("c")
        );
        assert_eq!(SafePath::check("./").unwrap(), None);
    }

    #[cfg(windows)]
    #[test]
    fn backslashes_cannot_be_used_to_leave_the_target_folder_on_windows() {
        for name in ["\\a", "..\\a", "a\\..\\..\\b"] {
            assert!(is_refused(name), "{name}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn names_windows_cannot_store_are_changed_and_reported() {
        for (name, usable) in [
            ("C:/a", "C_\\a"),
            ("a:stream", "a_stream"),
            ("what?", "what_"),
            ("NUL", "_NUL"),
            ("nul.txt", "_nul.txt"),
            ("a/COM1.log", "a\\_COM1.log"),
            ("LPT¹", "_LPT¹"),
            ("a.", "a._"),
            (".. ", ".. _"),
            ("...", "..._"),
        ] {
            let path = SafePath::check(name).unwrap().unwrap();
            assert_eq!(path.as_str(), usable);
            assert!(path.differs_from(name), "{name}");
        }
        for name in ["console.txt", "COM10", "nullable", ".hidden", "./über//x"] {
            let path = SafePath::check(name).unwrap().unwrap();
            assert!(!path.differs_from(name), "{name}");
        }
    }

    #[test]
    fn links_may_only_point_inside_the_target_folder() {
        let link = SafePath::check("a/b/link").unwrap().unwrap();
        for inside in ["file", "../file", "../../file", "./x/y"] {
            assert!(link.keeps_link_target_inside(inside), "{inside}");
        }
        for outside in ["", "/etc", "../../../file", "../../.."] {
            assert!(!link.keeps_link_target_inside(outside), "{outside}");
        }
    }

    #[test]
    fn going_up_after_a_name_is_refused_because_the_name_may_itself_be_a_link() {
        let link = SafePath::check("a/b/link").unwrap().unwrap();
        assert!(!link.keeps_link_target_inside("other_link/.."));
    }
}
