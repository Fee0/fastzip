#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct ArchiveOffset(pub(crate) u64);

impl ArchiveOffset {
    pub(crate) fn after(self, bytes: u64) -> Self {
        Self(self.0 + bytes)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct CompressedLen(pub(crate) u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct UncompressedLen(pub(crate) u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BlockSize(u32);

impl BlockSize {
    pub(crate) const STORED_COPY: Self = Self(512 << 10);
    pub(crate) const STANDARD: Self = Self(1 << 20);
    const SMALLEST_READABLE: u32 = 1 << 16;
    const LARGEST_READABLE: u32 = 1 << 24;

    pub(super) fn from_archive(bytes: u32) -> Option<Self> {
        (Self::SMALLEST_READABLE..=Self::LARGEST_READABLE)
            .contains(&bytes)
            .then_some(Self(bytes))
    }

    pub(crate) fn bytes(self) -> usize {
        self.0 as usize
    }

    pub(super) fn field(self) -> u32 {
        self.0
    }

    pub(crate) fn count_in(self, len: UncompressedLen) -> u64 {
        len.0.div_ceil(self.0.into())
    }

    pub(crate) fn start_of(self, block: u64) -> u64 {
        block * u64::from(self.0)
    }

    pub(crate) fn len_of(self, block: u64, len: UncompressedLen) -> usize {
        (len.0 - self.start_of(block)).min(self.0.into()) as usize
    }
}
