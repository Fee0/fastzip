use super::{ArchiveOffset, ClaimedEntry, FormatError, LOCAL_HEADER_FIXED_LEN, Method};

const LARGEST_DEFLATE_RATIO: u64 = 1032;

#[derive(Clone, Debug)]
pub(crate) struct CheckedEntry {
    claimed: ClaimedEntry,
    end_limit: ArchiveOffset,
}

impl CheckedEntry {
    pub(crate) fn claimed(&self) -> &ClaimedEntry {
        &self.claimed
    }

    pub(crate) fn end_limit(&self) -> ArchiveOffset {
        self.end_limit
    }
}

pub(crate) fn check_entries(
    claimed: Vec<ClaimedEntry>,
    directory_start: ArchiveOffset,
) -> Result<Vec<CheckedEntry>, FormatError> {
    let mut by_position: Vec<usize> = (0..claimed.len()).collect();
    if !claimed.is_sorted_by_key(|entry| entry.header_offset) {
        by_position.sort_unstable_by_key(|&index| claimed[index].header_offset);
    }
    let mut end_limits = vec![directory_start; claimed.len()];
    for pair in by_position.windows(2) {
        end_limits[pair[0]] = claimed[pair[1]].header_offset;
    }
    claimed
        .into_iter()
        .zip(end_limits)
        .map(|(claimed, end_limit)| {
            check_space(&claimed, end_limit)?;
            check_ratio(&claimed)?;
            Ok(CheckedEntry { claimed, end_limit })
        })
        .collect()
}

fn check_space(claimed: &ClaimedEntry, end_limit: ArchiveOffset) -> Result<(), FormatError> {
    let available = end_limit.0.checked_sub(claimed.header_offset.0);
    let needed = claimed
        .content
        .compressed
        .0
        .checked_add(LOCAL_HEADER_FIXED_LEN as u64);
    match (available, needed) {
        (Some(available), Some(needed)) if needed <= available => Ok(()),
        _ => Err(FormatError::OverlappingEntries(claimed.name.clone())),
    }
}

fn check_ratio(claimed: &ClaimedEntry) -> Result<(), FormatError> {
    let compressed = claimed.content.compressed.0;
    let is_possible = match claimed.content.method {
        Method::Stored => claimed.is_encrypted || compressed == claimed.size.0,
        Method::Deflated => claimed.size.0 <= compressed.saturating_mul(LARGEST_DEFLATE_RATIO),
        Method::Other(_) => true,
    };
    if is_possible {
        Ok(())
    } else {
        Err(FormatError::ImpossibleSize(claimed.name.clone()))
    }
}
