use std::path::{Component, Path};

use crate::Error;

const MAX_NAME_LEN: usize = u16::MAX as usize;
const FIRST_NON_ASCII: u8 = 0x80;
const CP437_UPPER_HALF: [char; 128] = [
    'Ç', 'ü', 'é', 'â', 'ä', 'à', 'å', 'ç', 'ê', 'ë', 'è', 'ï', 'î', 'ì', 'Ä', 'Å', 'É', 'æ', 'Æ',
    'ô', 'ö', 'ò', 'û', 'ù', 'ÿ', 'Ö', 'Ü', '¢', '£', '¥', '₧', 'ƒ', 'á', 'í', 'ó', 'ú', 'ñ', 'Ñ',
    'ª', 'º', '¿', '⌐', '¬', '½', '¼', '¡', '«', '»', '░', '▒', '▓', '│', '┤', '╡', '╢', '╖', '╕',
    '╣', '║', '╗', '╝', '╜', '╛', '┐', '└', '┴', '┬', '├', '─', '┼', '╞', '╟', '╚', '╔', '╩', '╦',
    '╠', '═', '╬', '╧', '╨', '╤', '╥', '╙', '╘', '╒', '╓', '╫', '╪', '┘', '┌', '█', '▄', '▌', '▐',
    '▀', 'α', 'ß', 'Γ', 'π', 'Σ', 'σ', 'µ', 'τ', 'Φ', 'Θ', 'Ω', 'δ', '∞', 'φ', 'ε', '∩', '≡', '±',
    '≥', '≤', '⌠', '⌡', '÷', '≈', '°', '∙', '·', '√', 'ⁿ', '²', '■', '\u{a0}',
];

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct EntryName(String);

impl EntryName {
    pub(crate) fn from_relative_path(path: &Path) -> Result<Self, Error> {
        let mut name = String::new();
        for component in path.components() {
            let Component::Normal(part) = component else {
                return Err(Error::UnsupportedName(path.display().to_string()));
            };
            if !name.is_empty() {
                name.push('/');
            }
            name.push_str(
                part.to_str()
                    .ok_or_else(|| Error::UnsupportedName(path.display().to_string()))?,
            );
        }
        Self::checked(name)
    }

    pub(crate) fn from_user(name: &str) -> Result<Self, Error> {
        Self::from_relative_path(Path::new(name))
    }

    pub(crate) fn child_of(folder: Option<&Self>, file_name: &str) -> Result<Self, Error> {
        Self::checked(match folder {
            Some(folder) => format!("{}/{file_name}", folder.0),
            None => file_name.to_owned(),
        })
    }

    fn checked(name: String) -> Result<Self, Error> {
        if name.is_empty() || name.len() >= MAX_NAME_LEN {
            return Err(Error::UnsupportedName(name));
        }
        Ok(Self(name))
    }

    pub(crate) fn is_left_by_link_to(&self, target: &str) -> bool {
        let target = Path::new(target);
        let mut depth = self.0.matches('/').count();
        target.has_root()
            || target.components().any(|component| match component {
                Component::Normal(_) => {
                    depth += 1;
                    false
                }
                Component::ParentDir if depth == 0 => true,
                Component::ParentDir => {
                    depth -= 1;
                    false
                }
                _ => false,
            })
    }

    pub(crate) fn into_directory(mut self) -> Self {
        self.0.push('/');
        self
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Backslash {
    Separator,
    Character,
}

pub(super) fn decode_onto(
    names: &mut String,
    bytes: &[u8],
    is_marked_utf8: bool,
    backslash: Backslash,
) {
    let start = names.len();
    match std::str::from_utf8(bytes) {
        Ok(name) => names.push_str(name),
        _ if is_marked_utf8 => names.push_str(&String::from_utf8_lossy(bytes)),
        _ => names.extend(bytes.iter().map(|&byte| decode_cp437(byte))),
    }
    if backslash == Backslash::Separator && names[start..].contains('\\') {
        let with_slashes = names[start..].replace('\\', "/");
        names.replace_range(start.., &with_slashes);
    }
}

fn decode_cp437(byte: u8) -> char {
    match byte.checked_sub(FIRST_NON_ASCII) {
        Some(index) => CP437_UPPER_HALF[usize::from(index)],
        None => char::from(byte),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_could_leave_the_target_folder_are_refused() {
        for name in ["", "../up", "/root", "a/../../b"] {
            assert!(EntryName::from_user(name).is_err(), "{name}");
        }
    }

    #[test]
    fn separators_become_forward_slashes() {
        let path = Path::new("a").join("b").join("c.txt");
        assert_eq!(
            EntryName::from_relative_path(&path).unwrap().as_str(),
            "a/b/c.txt"
        );
    }

    #[test]
    fn old_dos_names_are_read_as_cp437() {
        let mut names = String::new();
        decode_onto(&mut names, b"\x81ber.txt", false, Backslash::Character);
        decode_onto(
            &mut names,
            "über.txt".as_bytes(),
            true,
            Backslash::Character,
        );
        assert_eq!(names, "über.txtüber.txt");
    }

    #[test]
    fn backslashes_separate_folders_only_in_archives_made_on_windows() {
        let mut names = String::new();
        decode_onto(&mut names, b"a\\b\\", false, Backslash::Separator);
        decode_onto(&mut names, b"c\\d", false, Backslash::Character);
        assert_eq!(names, "a/b/c\\d");
    }

    #[test]
    fn unmarked_utf8_names_are_read_as_utf8() {
        let mut names = String::new();
        decode_onto(
            &mut names,
            "über/日本.txt".as_bytes(),
            false,
            Backslash::Character,
        );
        assert_eq!(names, "über/日本.txt");
    }
}
