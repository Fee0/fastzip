use std::num::NonZeroUsize;

use crate::Error;
use crate::codec::{BlockCompressor, DefaultCompressor, Effort};

const HIGHEST_LEVEL: u8 = 9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Level(u8);

impl Level {
    pub const STORE: Self = Self(0);
    pub const FASTEST: Self = Self(1);
    pub const SMALLEST: Self = Self(HIGHEST_LEVEL);

    pub fn new(level: u8) -> Result<Self, Error> {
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Threads {
    #[default]
    Auto,
    Exactly(NonZeroUsize),
}

impl Threads {
    pub(crate) fn count(self) -> usize {
        match self {
            Self::Auto => std::thread::available_parallelism().map_or(1, NonZeroUsize::get),
            Self::Exactly(count) => count.get(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExistingFiles {
    #[default]
    Fail,
    Overwrite,
    Skip,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Timestamps {
    #[default]
    Ignore,
    Restore,
}
