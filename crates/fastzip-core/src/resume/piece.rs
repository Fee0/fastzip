use std::ops::Range;
use std::sync::{Mutex, MutexGuard};

use super::{
    BitPosition, BlockBorder, CompressedStream, HISTORY_LEN, NearestStart, PieceStarts, READ_LEN,
    ResumePoint,
};
use crate::codec::{CorruptData, StreamDecoder, StreamRest};

const HISTORIES: [fn(usize) -> u8; 2] = [
    |position| position as u8,
    |position| position as u8 ^ (high_byte(position) + 1),
];

const fn high_byte(position: usize) -> u8 {
    (position >> 8) as u8
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PieceEnd {
    AtPiece(usize, BitPosition),
    AtStreamEnd,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PieceLimits {
    pub(crate) expected_output: usize,
    pub(crate) longest_output: usize,
}

struct Attempt<D> {
    decoder: D,
    output: Vec<u8>,
    filled: usize,
    is_done: bool,
}

impl<D: StreamDecoder> Attempt<D> {
    fn start(
        start: &ResumePoint,
        history: &[u8],
        mut output: Vec<u8>,
        limits: PieceLimits,
    ) -> Result<Self, CorruptData> {
        let usual_len = HISTORY_LEN + limits.expected_output + BlockBorder::LONGEST_TEST_OUTPUT;
        if output.len() < usual_len {
            output.resize(usual_len, 0);
        }
        let decoder = start.decoder(history, &mut output)?;
        Ok(Self {
            decoder,
            output,
            filled: history.len(),
            is_done: false,
        })
    }

    fn feed(
        &mut self,
        mut input: &[u8],
        rest: StreamRest,
        longest_output: usize,
    ) -> Result<(), CorruptData> {
        loop {
            if self.is_done || self.filled > HISTORY_LEN + longest_output {
                return Err(CorruptData);
            }
            let progress = self.decoder.decode(input, rest, &mut self.output)?;
            self.filled += progress.produced;
            input = &input[progress.consumed..];
            self.is_done = progress.is_done;
            if self.is_done {
                return if input.is_empty() {
                    Ok(())
                } else {
                    Err(CorruptData)
                };
            }
            if progress.is_full {
                let doubled = self.output.len() * 2;
                self.output.resize(doubled, 0);
            } else if input.is_empty() {
                return Ok(());
            }
        }
    }

    fn is_at(&mut self, border: &BlockBorder) -> bool {
        let needed = self.filled + BlockBorder::LONGEST_TEST_OUTPUT;
        if self.output.len() < needed {
            self.output.resize(needed, 0);
        }
        !self.is_done && border.is_where(&self.decoder, &mut self.output, self.filled)
    }

    fn recent(&self) -> &[u8] {
        &self.output[self.filled - HISTORY_LEN..self.filled]
    }
}

struct Attempts<'b, D> {
    buffers: &'b PieceBuffers,
    limits: PieceLimits,
    main: Attempt<D>,
    other: Option<Attempt<D>>,
    output_after_other_history: Vec<u8>,
    may_differ_until: usize,
    content_start: usize,
}

impl<'b, D: StreamDecoder> Attempts<'b, D> {
    fn at_stream_start(
        start: &ResumePoint,
        limits: PieceLimits,
        buffers: &'b PieceBuffers,
    ) -> Result<Self, CorruptData> {
        Ok(Self {
            buffers,
            limits,
            main: Attempt::start(start, &[], buffers.take(), limits)?,
            other: None,
            output_after_other_history: Vec::new(),
            may_differ_until: 0,
            content_start: 0,
        })
    }

    fn with_unknown_history(
        start: &ResumePoint,
        limits: PieceLimits,
        buffers: &'b PieceBuffers,
    ) -> Result<Self, CorruptData> {
        let [main, other] = HISTORIES.map(|byte_at| {
            let history: Vec<u8> = (0..HISTORY_LEN).map(byte_at).collect();
            Attempt::start(start, &history, buffers.take(), limits)
        });
        Ok(Self {
            buffers,
            limits,
            main: main?,
            other: Some(other?),
            output_after_other_history: Vec::new(),
            may_differ_until: HISTORY_LEN,
            content_start: HISTORY_LEN,
        })
    }

    fn feed(&mut self, input: &[u8], rest: StreamRest) -> Result<(), CorruptData> {
        let longest = self.limits.longest_output;
        self.main.feed(input, rest, longest)?;
        let Some(other) = &mut self.other else {
            return Ok(());
        };
        other.feed(input, rest, longest)?;
        self.may_differ_until = other.filled;
        if other.filled >= 2 * HISTORY_LEN && other.recent() == self.main.recent() {
            self.stop_comparing();
        }
        Ok(())
    }

    fn stop_comparing(&mut self) {
        if let Some(other) = self.other.take() {
            self.output_after_other_history = other.output;
        }
    }

    fn into_piece(mut self, end: PieceEnd) -> Piece {
        self.stop_comparing();
        Piece {
            content: self.content_start..self.main.filled,
            output: self.main.output,
            output_after_other_history: self.output_after_other_history,
            may_differ_until: self.may_differ_until,
            end,
        }
    }

    fn discard(self) {
        let buffers = self.buffers;
        self.into_piece(PieceEnd::AtStreamEnd).discard(buffers);
    }
}

pub(crate) struct Piece {
    output: Vec<u8>,
    content: Range<usize>,
    output_after_other_history: Vec<u8>,
    may_differ_until: usize,
    pub(crate) end: PieceEnd,
}

#[derive(Default)]
pub(crate) struct PieceBuffers {
    spare: Mutex<Vec<Vec<u8>>>,
}

impl PieceBuffers {
    fn lock(&self) -> MutexGuard<'_, Vec<Vec<u8>>> {
        self.spare
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn take(&self) -> Vec<u8> {
        self.lock().pop().unwrap_or_default()
    }

    pub(crate) fn put_back(&self, buffer: Vec<u8>) {
        if buffer.capacity() > 0 {
            self.lock().push(buffer);
        }
    }
}

pub(crate) fn decode_piece<D: StreamDecoder>(
    stream: &impl CompressedStream,
    starts: &PieceStarts,
    piece: usize,
    limits: PieceLimits,
    buffers: &PieceBuffers,
) -> Option<Piece> {
    let start = starts.of(piece, stream)?;
    let resume_point = ResumePoint::new(stream, start).ok()?;
    let mut attempts = if piece == 0 {
        Attempts::<D>::at_stream_start(&resume_point, limits, buffers)
    } else {
        Attempts::with_unknown_history(&resume_point, limits, buffers)
    }
    .ok()?;
    match decode_until_a_later_start(stream, starts, piece, start, &mut attempts) {
        Some(end) => Some(attempts.into_piece(end)),
        None => {
            attempts.discard();
            None
        }
    }
}

fn decode_until_a_later_start<D: StreamDecoder>(
    stream: &impl CompressedStream,
    starts: &PieceStarts,
    piece: usize,
    start: BitPosition,
    attempts: &mut Attempts<'_, D>,
) -> Option<PieceEnd> {
    let mut compressed = Vec::new();
    let mut at = start.next_whole_byte();
    let mut next = starts.nearest_after(piece, stream);
    loop {
        let stop = match next {
            NearestStart::At(_, border) => border.byte(),
            NearestStart::NoneUntilStreamEnd => stream.len(),
            NearestStart::TooFarAway => return None,
        };
        while at < stop {
            let longest = (stop - at).min(READ_LEN as u64) as usize;
            let input = stream.read(at, longest, &mut compressed).ok()?;
            at += input.len() as u64;
            attempts
                .feed(input, StreamRest::after(at, stream.len()))
                .ok()?;
        }
        let NearestStart::At(later, border) = next else {
            return attempts.main.is_done.then_some(PieceEnd::AtStreamEnd);
        };
        if attempts.main.is_at(&BlockBorder::at(stream, border).ok()?) {
            return Some(PieceEnd::AtPiece(later, border));
        }
        next = starts.nearest_after(later, stream);
    }
}

pub(crate) struct FinishedPiece {
    pub(crate) output: Vec<u8>,
    pub(crate) content: Range<usize>,
    pub(crate) spare: Vec<u8>,
}

impl Piece {
    pub(crate) fn len(&self) -> usize {
        self.content.len()
    }

    pub(crate) fn history_after(&self, history: &[u8]) -> Vec<u8> {
        let start = self.content.end.saturating_sub(HISTORY_LEN);
        (start..self.content.end)
            .map(|place| {
                let byte = self.output[place];
                if place >= self.may_differ_until {
                    return byte;
                }
                match byte ^ self.output_after_other_history[place] {
                    0 => byte,
                    difference => history[usize::from(difference - 1) << 8 | usize::from(byte)],
                }
            })
            .collect()
    }

    pub(crate) fn fill_in(mut self, history: &[u8], filler: &mut Filler) -> FinishedPiece {
        let uncertain = self.content.start..self.may_differ_until.max(self.content.start);
        if !uncertain.is_empty() {
            filler.expect(history);
            let table = &*filler.byte_by_difference;
            let other = &self.output_after_other_history[uncertain.clone()];
            for (byte, other) in self.output[uncertain].iter_mut().zip(other) {
                *byte = table[usize::from(*byte ^ other) << 8 | usize::from(*byte)];
            }
        }
        FinishedPiece {
            output: self.output,
            content: self.content,
            spare: self.output_after_other_history,
        }
    }

    pub(crate) fn discard(self, buffers: &PieceBuffers) {
        buffers.put_back(self.output);
        buffers.put_back(self.output_after_other_history);
    }
}

pub(crate) struct Filler {
    byte_by_difference: Box<[u8; 1 << 16]>,
}

impl Filler {
    pub(crate) fn new() -> Self {
        let mut byte_by_difference = Box::new([0; 1 << 16]);
        for (byte, place) in (0..=u8::MAX).zip(byte_by_difference.iter_mut()) {
            *place = byte;
        }
        Self { byte_by_difference }
    }

    fn expect(&mut self, history: &[u8]) {
        self.byte_by_difference[256..256 + HISTORY_LEN].copy_from_slice(history);
    }
}
