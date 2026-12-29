use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::{Condvar, Mutex, MutexGuard};

const MAX_LEFT_BYTES: u64 = 8 << 20;

pub(super) struct WriteOrder<P> {
    state: Mutex<State<P>>,
    changed: Condvar,
}

struct State<P> {
    next_offset: u64,
    is_being_written: bool,
    left_bytes: u64,
    left_parts: BTreeMap<u64, (Range<u64>, P)>,
    is_abandoned: bool,
}

impl<P> State<P> {
    fn may_write(&self, offset: u64) -> bool {
        !self.is_being_written && self.next_offset == offset
    }

    fn has_room_for(&self, part: &Range<u64>) -> bool {
        self.left_bytes + (part.end - part.start) <= MAX_LEFT_BYTES
    }

    fn abandon(&mut self) {
        self.is_abandoned = true;
        self.left_parts.clear();
    }
}

impl<P> Default for WriteOrder<P> {
    fn default() -> Self {
        Self {
            state: Mutex::new(State {
                next_offset: 0,
                is_being_written: false,
                left_bytes: 0,
                left_parts: BTreeMap::new(),
                is_abandoned: false,
            }),
            changed: Condvar::new(),
        }
    }
}

impl<P> WriteOrder<P> {
    pub(super) fn place_for(&self, part: Range<u64>) -> Place<'_, P> {
        Place {
            claim: Claim::on(self),
            part,
        }
    }

    fn lock(&self) -> MutexGuard<'_, State<P>> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

struct Claim<'o, P> {
    order: &'o WriteOrder<P>,
    is_settled: bool,
}

impl<'o, P> Claim<'o, P> {
    fn on(order: &'o WriteOrder<P>) -> Self {
        Self {
            order,
            is_settled: false,
        }
    }
}

impl<P> Drop for Claim<'_, P> {
    fn drop(&mut self) {
        if !self.is_settled {
            self.order.lock().abandon();
            self.order.changed.notify_all();
        }
    }
}

#[must_use]
pub(super) struct Place<'o, P> {
    claim: Claim<'o, P>,
    part: Range<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LeftMemory {
    LimitedHere,
    LimitedElsewhere,
}

pub(super) enum Turn<'o, P> {
    Now(WritingTurn<'o, P>),
    Later(RoomToLeave<'o, P>),
    NeverBecauseAnEarlierPartFailed,
}

impl<'o, P> Place<'o, P> {
    pub(super) fn part(&self) -> Range<u64> {
        self.part.clone()
    }

    pub(super) fn nothing_to_write(mut self) {
        self.claim.is_settled = true;
    }

    pub(super) fn turn(self, memory: LeftMemory) -> Turn<'o, P> {
        let order = self.claim.order;
        let mut state = order
            .changed
            .wait_while(order.lock(), |state| {
                !state.is_abandoned
                    && !state.may_write(self.part.start)
                    && memory == LeftMemory::LimitedHere
                    && !state.has_room_for(&self.part)
            })
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if state.is_abandoned {
            drop(state);
            return Turn::NeverBecauseAnEarlierPartFailed;
        }
        if state.may_write(self.part.start) {
            state.is_being_written = true;
            return Turn::Now(WritingTurn { claim: self.claim });
        }
        state.left_bytes += self.part.end - self.part.start;
        Turn::Later(RoomToLeave { place: self })
    }
}

#[must_use]
pub(super) struct RoomToLeave<'o, P> {
    place: Place<'o, P>,
}

impl<'o, P> RoomToLeave<'o, P> {
    pub(super) fn leave(self, content: P) -> Option<WritingTurn<'o, P>> {
        let Place { mut claim, part } = self.place;
        let mut state = claim.order.lock();
        if state.is_abandoned {
            drop(state);
            return None;
        }
        let may_write = state.may_write(part.start);
        state.left_parts.insert(part.start, (part, content));
        if may_write {
            state.is_being_written = true;
            drop(state);
            return Some(WritingTurn { claim });
        }
        drop(state);
        claim.is_settled = true;
        None
    }
}

#[must_use]
pub(super) struct WritingTurn<'o, P> {
    claim: Claim<'o, P>,
}

impl<'o, P> WritingTurn<'o, P> {
    pub(super) fn written_up_to(&self, end: u64) {
        self.claim.order.lock().next_offset = end;
        self.claim.order.changed.notify_all();
    }

    pub(super) fn next_left_part(mut self) -> Option<(Self, Range<u64>, P)> {
        let order = self.claim.order;
        let mut state = order.lock();
        let next_offset = state.next_offset;
        if let Some((part, content)) = state.left_parts.remove(&next_offset) {
            state.left_bytes -= part.end - part.start;
            drop(state);
            order.changed.notify_all();
            return Some((self, part, content));
        }
        state.is_being_written = false;
        drop(state);
        order.changed.notify_all();
        self.claim.is_settled = true;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PART_LEN: u64 = 1 << 20;

    fn part(index: u64) -> Range<u64> {
        index * PART_LEN..(index + 1) * PART_LEN
    }

    fn write_or_leave(place: Place<'_, u64>, index: u64, written: &Mutex<Vec<u64>>) {
        let end = place.part().end;
        let turn = match place.turn(LeftMemory::LimitedHere) {
            Turn::Now(turn) => {
                written.lock().unwrap().push(index);
                turn.written_up_to(end);
                Some(turn)
            }
            Turn::Later(room) => room.leave(index),
            Turn::NeverBecauseAnEarlierPartFailed => None,
        };
        let mut next = turn.and_then(WritingTurn::next_left_part);
        while let Some((turn, part, left)) = next {
            written.lock().unwrap().push(left);
            turn.written_up_to(part.end);
            next = turn.next_left_part();
        }
    }

    #[test]
    fn parts_finished_in_any_order_are_written_front_to_back() {
        for reverse in [false, true] {
            let order = WriteOrder::default();
            let written = Mutex::new(Vec::new());
            std::thread::scope(|scope| {
                for step in 0..64 {
                    let index = if reverse { 63 - step } else { step };
                    let place = order.place_for(part(index));
                    let written = &written;
                    scope.spawn(move || write_or_leave(place, index, written));
                }
            });
            assert_eq!(written.into_inner().unwrap(), (0..64).collect::<Vec<_>>());
        }
    }

    #[test]
    fn only_a_limited_amount_is_left_waiting() {
        let order = WriteOrder::<u64>::default();
        let first = order.place_for(part(0));
        let written = Mutex::new(Vec::new());
        let parts_with_room = MAX_LEFT_BYTES / PART_LEN;
        for index in 1..=parts_with_room {
            write_or_leave(order.place_for(part(index)), index, &written);
        }
        assert!(!order.lock().has_room_for(&part(parts_with_room + 1)));
        std::thread::scope(|scope| {
            let place = order.place_for(part(parts_with_room + 1));
            let waiting = scope.spawn(|| write_or_leave(place, parts_with_room + 1, &written));
            write_or_leave(first, 0, &written);
            waiting.join().unwrap();
        });
        assert_eq!(
            written.into_inner().unwrap(),
            (0..=parts_with_room + 1).collect::<Vec<_>>()
        );
        assert_eq!(order.lock().left_bytes, 0);
    }

    #[test]
    fn a_failed_part_releases_everyone_behind_it() {
        let order = WriteOrder::<u64>::default();
        let failing = order.place_for(part(0));
        let too_long_to_leave = order.place_for(PART_LEN..PART_LEN + MAX_LEFT_BYTES + 1);
        std::thread::scope(|scope| {
            let waiting = scope.spawn(|| {
                matches!(
                    too_long_to_leave.turn(LeftMemory::LimitedHere),
                    Turn::NeverBecauseAnEarlierPartFailed
                )
            });
            drop(failing);
            assert!(waiting.join().unwrap());
        });
    }

    #[test]
    fn a_panic_while_writing_releases_everyone_behind_it() {
        let order = WriteOrder::<u64>::default();
        let failing = order.place_for(part(0));
        let too_long_to_leave = order.place_for(PART_LEN..PART_LEN + MAX_LEFT_BYTES + 1);
        std::thread::scope(|scope| {
            let panicking = scope.spawn(move || {
                let _turn = failing.turn(LeftMemory::LimitedHere);
                panic!("expected by this test");
            });
            assert!(matches!(
                too_long_to_leave.turn(LeftMemory::LimitedHere),
                Turn::NeverBecauseAnEarlierPartFailed
            ));
            assert!(panicking.join().is_err());
        });
    }
}
