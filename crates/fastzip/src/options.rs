use std::num::NonZeroUsize;

use crate::codec::{BlockCompressor, DefaultCompressor, Effort};
use crate::processors::usable_processors;
use crate::{Error, Result};

const HIGHEST_LEVEL: u8 = 9;

/// Compression level from 0 (only store) to 9 (smallest). The default is 7.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Level(u8);

impl Level {
    pub const STORE: Self = Self(0);
    pub const FASTEST: Self = Self(1);
    pub const SMALLEST: Self = Self(HIGHEST_LEVEL);

    pub fn new(level: u8) -> Result<Self> {
        if level <= HIGHEST_LEVEL {
            Ok(Self(level))
        } else {
            Err(Error::InvalidLevel(level))
        }
    }

    pub fn all() -> impl Iterator<Item = Self> {
        (0..=HIGHEST_LEVEL).map(Self)
    }

    pub fn number(self) -> u8 {
        self.0
    }

    pub(crate) fn effort(self) -> Option<Effort> {
        Effort::new(self.0)
    }
}

impl Default for Level {
    fn default() -> Self {
        Self(DefaultCompressor::DEFAULT_LEVEL)
    }
}

/// How many threads to use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Threads {
    /// One per processor that this process may use.
    #[default]
    Auto,
    Exactly(NonZeroUsize),
}

impl Threads {
    pub(crate) fn count(self) -> usize {
        match self {
            Self::Auto => usable_processors(),
            Self::Exactly(count) => count.get(),
        }
    }
}

/// What to do if a file already exists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExistingFiles {
    #[default]
    Fail,
    Overwrite,
    Skip,
}

/// Whether extracted files get the modification times from the archive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Timestamps {
    /// Files get the current time.
    #[default]
    Ignore,
    Restore,
}
