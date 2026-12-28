use std::borrow::Cow;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum Input<'a> {
    Path(PathBuf),
    RenamedPath {
        path: PathBuf,
        name: String,
    },
    Memory {
        name: Cow<'a, str>,
        content: Cow<'a, [u8]>,
    },
}

impl<'a> Input<'a> {
    pub fn renamed(path: impl Into<PathBuf>, name: impl Into<String>) -> Self {
        Self::RenamedPath {
            path: path.into(),
            name: name.into(),
        }
    }

    pub fn memory(name: impl Into<Cow<'a, str>>, content: impl Into<Cow<'a, [u8]>>) -> Self {
        Self::Memory {
            name: name.into(),
            content: content.into(),
        }
    }
}

impl From<PathBuf> for Input<'_> {
    fn from(path: PathBuf) -> Self {
        Self::Path(path)
    }
}

impl From<&Path> for Input<'_> {
    fn from(path: &Path) -> Self {
        Self::Path(path.to_path_buf())
    }
}

impl From<&PathBuf> for Input<'_> {
    fn from(path: &PathBuf) -> Self {
        Self::Path(path.clone())
    }
}

impl From<&str> for Input<'_> {
    fn from(path: &str) -> Self {
        Self::Path(path.into())
    }
}

impl From<String> for Input<'_> {
    fn from(path: String) -> Self {
        Self::Path(path.into())
    }
}
