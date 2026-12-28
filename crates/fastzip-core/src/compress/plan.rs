use std::ops::Range;
use std::sync::Mutex;

use super::scan::ScannedEntry;
use crate::Error;
use crate::format::{BlockSize, Method};

const BATCH_LEN_BYTES: u64 = 512 << 10;
const BATCH_MAX_ENTRIES: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum WorkUnit {
    Batch(Range<usize>),
    Block { large_file: usize, block: u64 },
}

pub(super) struct LargeFile {
    pub(super) entry: usize,
    pub(super) block_count: u64,
    method: Mutex<Option<Method>>,
}

impl LargeFile {
    pub(super) fn method_or_decide(
        &self,
        decide: impl FnOnce() -> Result<Method, Error>,
    ) -> Result<Method, Error> {
        let mut method = self
            .method
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(decided) = *method {
            return Ok(decided);
        }
        decide().inspect(|&decided| *method = Some(decided))
    }
}

pub(super) struct Plan {
    pub(super) units: Vec<WorkUnit>,
    pub(super) large_files: Vec<LargeFile>,
}

impl Plan {
    pub(super) fn for_entries(entries: &[ScannedEntry<'_>]) -> Self {
        let mut plan = Self {
            units: Vec::new(),
            large_files: Vec::new(),
        };
        let mut batch_start = 0;
        let mut batch_bytes = 0;
        for (index, entry) in entries.iter().enumerate() {
            let size = entry.description.size;
            let block_count = BlockSize::STANDARD.count_in(size);
            let is_large = block_count > 1;
            let is_batch_full =
                index - batch_start == BATCH_MAX_ENTRIES || batch_bytes + size.0 > BATCH_LEN_BYTES;
            if is_large || is_batch_full {
                plan.add_batch(batch_start..index);
                batch_start = index;
                batch_bytes = 0;
            }
            if is_large {
                plan.add_large_file(index, block_count);
                batch_start = index + 1;
            } else {
                batch_bytes += size.0;
            }
        }
        plan.add_batch(batch_start..entries.len());
        plan
    }

    fn add_batch(&mut self, entries: Range<usize>) {
        if !entries.is_empty() {
            self.units.push(WorkUnit::Batch(entries));
        }
    }

    fn add_large_file(&mut self, entry: usize, block_count: u64) {
        let large_file = self.large_files.len();
        self.large_files.push(LargeFile {
            entry,
            block_count,
            method: Mutex::new(None),
        });
        self.units
            .extend((0..block_count).map(|block| WorkUnit::Block { large_file, block }));
    }
}
