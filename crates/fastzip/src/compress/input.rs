use std::borrow::Cow;
use std::fmt;
use std::path::{Path, PathBuf};

/// Something to compress: a path, a path under another name, or content in memory.
///
/// Paths convert into it on their own.
#[derive(Clone)]
pub struct Input<'a>(pub(super) InputSource<'a>);

#[derive(Clone)]
pub(super) enum InputSource<'a> {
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
    /// A file or folder that gets another name in the archive.
    pub fn renamed(path: impl Into<PathBuf>, name: impl Into<String>) -> Self {
        Self(InputSource::RenamedPath {
            path: path.into(),
            name: name.into(),
        })
    }

    /// A file whose content is already in memory.
    pub fn memory(name: impl Into<Cow<'a, str>>, content: impl Into<Cow<'a, [u8]>>) -> Self {
        Self(InputSource::Memory {
            name: name.into(),
            content: content.into(),
        })
    }
}

impl fmt::Debug for Input<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut input = f.debug_struct("Input");
        match &self.0 {
            InputSource::Path(path) => input.field("path", path),
            InputSource::RenamedPath { path, name } => {
                input.field("path", path).field("name", name)
            }
            InputSource::Memory { name, content } => {
                input.field("name", name).field("len", &content.len())
            }
        }
        .finish()
    }
}

impl From<PathBuf> for Input<'_> {
    fn from(path: PathBuf) -> Self {
        Self(InputSource::Path(path))
    }
}

impl From<&Path> for Input<'_> {
    fn from(path: &Path) -> Self {
        Self(InputSource::Path(path.to_path_buf()))
    }
}

impl From<&PathBuf> for Input<'_> {
    fn from(path: &PathBuf) -> Self {
        Self(InputSource::Path(path.clone()))
    }
}

impl From<&str> for Input<'_> {
    fn from(path: &str) -> Self {
        Self(InputSource::Path(path.into()))
    }
}

impl From<String> for Input<'_> {
    fn from(path: String) -> Self {
        Self(InputSource::Path(path.into()))
    }
}
