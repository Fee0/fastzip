use std::sync::{Mutex, MutexGuard};

use crate::resume::{BitPosition, Piece, PieceBuffers, PieceEnd, PieceLimits, PieceStarts};

pub(super) struct SplitStream {
    pub(super) large_file: usize,
    pub(super) starts: PieceStarts,
    pub(super) limits: PieceLimits,
    pub(super) buffers: PieceBuffers,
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
            buffers: PieceBuffers::default(),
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
        self.chain
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(super) fn is_passed(&self, piece: usize) -> bool {
        piece < self.lock().next
    }

    #[must_use]
    pub(super) fn deposit(&self, index: usize, piece: Option<Piece>) -> Deposit {
        let mut chain = self.lock();
        if index < chain.next {
            drop(chain);
            if let Some(piece) = piece {
                piece.discard(&self.buffers);
            }
            return Deposit::NotNeeded;
        }
        chain.slots[index] = piece.map_or(Slot::Failed, Slot::Decoded);
        Deposit::Kept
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
        let mut chain = self.lock();
        chain.next = piece + 1;
        let slot = std::mem::replace(&mut chain.slots[piece], Slot::Passed);
        drop(chain);
        self.count_closed([slot])
    }

    #[must_use]
    pub(super) fn confirm(&self, end: PieceEnd, offset: u64, history: Vec<u8>) -> usize {
        let mut chain = self.lock();
        let (next, position) = match end {
            PieceEnd::AtPiece(next, position) => (next, position),
            PieceEnd::AtStreamEnd => (chain.slots.len(), BitPosition::default()),
        };
        let first_passed = chain.next;
        let passed: Vec<Slot> = chain.slots[first_passed..next]
            .iter_mut()
            .map(|slot| std::mem::replace(slot, Slot::Passed))
            .collect();
        chain.next = next;
        chain.confirmed = Some(Confirmed {
            position,
            offset,
            history,
        });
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Deposit {
    Kept,
    NotNeeded,
}
