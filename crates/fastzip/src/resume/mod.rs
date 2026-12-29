mod header;
mod piece;
mod splice;
mod starts;
#[cfg(test)]
mod tests;

pub(crate) use piece::{Filler, Piece, PieceEnd, PieceLimits, decode_piece};
pub(crate) use splice::{BlockBorder, ResumePoint};
use starts::NearestStart;
pub(crate) use starts::{PieceStarts, has_block_headers_throughout};

use crate::Error;
pub(crate) use crate::codec::HISTORY_LEN;

pub(crate) const READ_LEN: usize = 64 << 10;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct BitPosition(pub(crate) u64);

impl BitPosition {
    pub(crate) fn byte(self) -> u64 {
        self.0 / 8
    }

    pub(crate) fn next_whole_byte(self) -> u64 {
        self.0.div_ceil(8)
    }

    pub(crate) fn bit_in_byte(self) -> usize {
        (self.0 % 8) as usize
    }
}

pub(crate) trait CompressedStream {
    fn len(&self) -> u64;

    fn read<'b>(
        &'b self,
        start: u64,
        len: usize,
        buffer: &'b mut Vec<u8>,
    ) -> Result<&'b [u8], Error>;

    fn read_up_to<'b>(
        &'b self,
        start: u64,
        longest: usize,
        buffer: &'b mut Vec<u8>,
    ) -> Result<&'b [u8], Error> {
        let len = (self.len() - start).min(longest as u64) as usize;
        self.read(start, len, buffer)
    }

    fn read_until<'b>(
        &'b self,
        stop: u64,
        start: u64,
        buffer: &'b mut Vec<u8>,
    ) -> Result<&'b [u8], Error> {
        let len = (stop - start).min(READ_LEN as u64) as usize;
        self.read(start, len, buffer)
    }
}
