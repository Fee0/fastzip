use std::sync::{Mutex, MutexGuard};

use crate::buffers::BufferPool;
use crate::resume::{BitPosition, Piece, PieceEnd, PieceLimits, PieceStarts};
use crate::sync::IgnorePoison;

const LONGEST_KEPT_BUFFER_IN_USUAL_LENGTHS: usize = 2;

pub(super) struct SplitStream {
    pub(super) large_file: usize,
    pub(super) starts: PieceStarts,
    pub(super) limits: PieceLimits,
    pub(super) buffers: BufferPool,
    chain: Mutex<Chain>,
}

enum Slot {
    NotDecodedYet,
    Decoded(Piece),
    Failed,
    Passed,
}

struct Chain {
    slots: Vec<Slot>,
    next: usize,
    confirmed: Option<Confirmed>,
}

pub(super) struct Confirmed {
    pub(super) position: BitPosition,
    pub(super) offset: u64,
    pub(super) history: Vec<u8>,
}

pub(super) struct NextLink {
    pub(super) index: usize,
    pub(super) piece: Option<Piece>,
    pub(super) confirmed: Confirmed,
}

impl SplitStream {
    pub(super) fn new(large_file: usize, starts: PieceStarts, limits: PieceLimits) -> Self {
        let slots = (0..starts.count()).map(|_| Slot::NotDecodedYet).collect();
        Self {
            large_file,
            starts,
            limits,
            buffers: BufferPool::keeping_up_to(
                limits.usual_buffer_len() * LONGEST_KEPT_BUFFER_IN_USUAL_LENGTHS,
            ),
            chain: Mutex::new(Chain {
                slots,
                next: 0,
                confirmed: Some(Confirmed {
                    position: BitPosition::default(),
                    offset: 0,
                    history: Vec::new(),
                }),
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Chain> {
        self.chain.lock().ignore_poison()
    }

    pub(super) fn is_passed(&self, piece: usize) -> bool {
        piece < self.lock().next
    }

    #[must_use]
    pub(super) fn deposit(&self, index: usize, piece: Option<Piece>) -> usize {
        let slot = piece.map_or(Slot::Failed, Slot::Decoded);
        let mut chain = self.lock();
        if index < chain.next {
            drop(chain);
            return self.count_closed([slot]);
        }
        chain.slots[index] = slot;
        0
    }

    pub(super) fn take_next_link(&self) -> Option<NextLink> {
        let mut chain = self.lock();
        let index = chain.next;
        if let Slot::NotDecodedYet = chain.slots.get(index)? {
            return None;
        }
        let confirmed = chain.confirmed.take()?;
        let slot = std::mem::replace(&mut chain.slots[index], Slot::Passed);
        Some(NextLink {
            index,
            piece: match slot {
                Slot::Decoded(piece) => Some(piece),
                _ => None,
            },
            confirmed,
        })
    }

    #[must_use]
    pub(super) fn pass_over(&self, piece: usize) -> usize {
        self.pass_until(piece + 1, None)
    }

    #[must_use]
    pub(super) fn confirm(&self, end: PieceEnd, offset: u64, history: Vec<u8>) -> usize {
        let (next, position) = match end {
            PieceEnd::AtPiece(next, position) => (next, position),
            PieceEnd::AtStreamEnd => (self.starts.count(), BitPosition::default()),
        };
        let confirmed = Confirmed {
            position,
            offset,
            history,
        };
        self.pass_until(next, Some(confirmed))
    }

    fn pass_until(&self, next: usize, confirmed: Option<Confirmed>) -> usize {
        let mut chain = self.lock();
        let passed_now = chain.next..next;
        let passed: Vec<Slot> = chain.slots[passed_now]
            .iter_mut()
            .map(|slot| std::mem::replace(slot, Slot::Passed))
            .collect();
        chain.next = next;
        chain.confirmed = confirmed;
        drop(chain);
        self.count_closed(passed)
    }

    fn count_closed(&self, passed: impl IntoIterator<Item = Slot>) -> usize {
        let mut no_longer_open = 0;
        for slot in passed {
            match slot {
                Slot::Decoded(piece) => {
                    piece.discard(&self.buffers);
                    no_longer_open += 1;
                }
                Slot::Failed => no_longer_open += 1,
                Slot::NotDecodedYet | Slot::Passed => {}
            }
        }
        no_longer_open
    }
}
