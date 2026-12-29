use std::sync::Arc;

use super::{ArchiveOffset, ClaimedDirectory, ClaimedEntry, LOCAL_HEADER_FIXED_LEN, Method};
use crate::FormatError;

const LARGEST_DEFLATE_RATIO: u64 = 1032;

#[derive(Clone, Debug)]
pub(crate) struct CheckedEntry {
    names: Arc<String>,
    claimed: ClaimedEntry,
    end_limit: ArchiveOffset,
}

impl CheckedEntry {
    pub(crate) fn name(&self) -> &str {
        &self.names[self.claimed.name.clone()]
    }

    pub(crate) fn claimed(&self) -> &ClaimedEntry {
        &self.claimed
    }

    pub(crate) fn end_limit(&self) -> ArchiveOffset {
        self.end_limit
    }

    fn has_enough_space(&self) -> bool {
        let available = self.end_limit.0.checked_sub(self.claimed.header_offset.0);
        let needed = self
            .claimed
            .content
            .compressed
            .0
            .checked_add(LOCAL_HEADER_FIXED_LEN as u64);
        matches!((available, needed), (Some(available), Some(needed)) if needed <= available)
    }

    fn has_possible_size(&self) -> bool {
        let compressed = self.claimed.content.compressed.0;
        let size = self.claimed.size.0;
        match self.claimed.content.method {
            Method::Stored => self.claimed.is_encrypted || compressed == size,
            Method::Deflated => size <= compressed.saturating_mul(LARGEST_DEFLATE_RATIO),
            Method::Other(_) => true,
        }
    }
}

pub(crate) fn check_entries(
    directory: ClaimedDirectory,
    directory_start: ArchiveOffset,
) -> Result<Vec<CheckedEntry>, FormatError> {
    let ClaimedDirectory {
        names,
        entries: claimed,
    } = directory;
    let names = Arc::new(names);
    let mut by_position: Vec<usize> = (0..claimed.len()).collect();
    if !claimed.is_sorted_by_key(|entry| entry.header_offset) {
        by_position.sort_unstable_by_key(|&index| claimed[index].header_offset);
    }
    let mut end_limits = vec![directory_start; claimed.len()];
    for pair in by_position.windows(2) {
        end_limits[pair[0]] = claimed[pair[1]].header_offset;
    }
    let mut entries = Vec::with_capacity(claimed.len());
    for (claimed, end_limit) in claimed.into_iter().zip(end_limits) {
        let entry = CheckedEntry {
            names: Arc::clone(&names),
            claimed,
            end_limit,
        };
        if !entry.has_enough_space() {
            return Err(FormatError::OverlappingEntries(entry.name().to_owned()));
        }
        if !entry.has_possible_size() {
            return Err(FormatError::ImpossibleSize(entry.name().to_owned()));
        }
        entries.push(entry);
    }
    Ok(entries)
}
