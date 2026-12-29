use super::{BitPosition, CompressedStream};
use crate::Error;
use crate::codec::{CorruptData, StreamDecoder, StreamRest};

const EMPTY_FIXED_BLOCK: (u64, usize) = (0b010, 10);
const FINAL_FIXED_BLOCK_START: (u64, usize) = (0b011, 3);
const END_OF_FIXED_BLOCK: (u64, usize) = (0, 7);
const TEST_LITERALS: [u8; 3] = [0x55, 0x0F, 0x71];
const FIRST_FIXED_LITERAL_CODE: u8 = 0x30;

#[derive(Default)]
struct BitWriter {
    bytes: Vec<u8>,
    bit_len: usize,
}

impl BitWriter {
    fn put(&mut self, (value, count): (u64, usize)) {
        for place in 0..count {
            if self.bit_len.is_multiple_of(8) {
                self.bytes.push(0);
            }
            if let Some(last) = self.bytes.last_mut() {
                *last |= ((value >> place & 1) as u8) << (self.bit_len % 8);
            }
            self.bit_len += 1;
        }
    }

    fn put_whole_bytes(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
        self.bit_len += 8 * bytes.len();
    }

    fn put_stored_block(&mut self, content: &[u8]) {
        let len = content.len() as u64;
        self.put((0, 8));
        self.put((len, 16));
        self.put((!len & 0xffff, 16));
        self.put_whole_bytes(content);
    }

    fn put_empty_dynamic_block_of_odd_length(&mut self) {
        let literal_count = (0, 5);
        let distance_count = (0, 5);
        let code_length_count = (14, 4);
        for field in [(0b100, 3), literal_count, distance_count, code_length_count] {
            self.put(field);
        }
        for place in 0..18 {
            let is_repeated_zero_or_one = place == 2 || place == 17;
            self.put((u64::from(is_repeated_zero_or_one), 3));
        }
        let one = (0, 1);
        let zeros = |repeats: u64| [(1, 1), (repeats - 11, 7)];
        let end_of_block = (1, 1);
        self.put(one);
        zeros(138).into_iter().for_each(|bits| self.put(bits));
        zeros(117).into_iter().for_each(|bits| self.put(bits));
        self.put(one);
        self.put(one);
        self.put(end_of_block);
    }
}

fn stream_with_output(history: &[u8], bit_in_last_byte: usize) -> Vec<u8> {
    let mut stream = BitWriter::default();
    stream.put_stored_block(history);
    if bit_in_last_byte % 2 == 1 {
        stream.put_empty_dynamic_block_of_odd_length();
    }
    while stream.bit_len % 8 != bit_in_last_byte {
        stream.put(EMPTY_FIXED_BLOCK);
    }
    stream.bytes
}

pub(crate) struct ResumePoint {
    at: BitPosition,
    shared_byte: u8,
}

impl ResumePoint {
    pub(crate) fn new(stream: &impl CompressedStream, at: BitPosition) -> Result<Self, Error> {
        let shared_byte = match at.bit_in_byte() {
            0 => 0,
            _ => stream.read(at.byte(), 1, &mut Vec::new())?[0],
        };
        Ok(Self { at, shared_byte })
    }

    pub(crate) fn decoder<D: StreamDecoder>(
        &self,
        history: &[u8],
        output: &mut [u8],
    ) -> Result<D, CorruptData> {
        let bit = self.at.bit_in_byte();
        let mut beginning = stream_with_output(history, bit);
        if bit > 0
            && let Some(last) = beginning.last_mut()
        {
            *last |= self.shared_byte >> bit << bit;
        }
        let mut decoder = D::new();
        decoder.decode(&beginning, StreamRest::MoreFollows, output)?;
        Ok(decoder)
    }
}

pub(crate) struct BlockBorder {
    bits_before: (u64, usize),
}

impl BlockBorder {
    pub(crate) const LONGEST_TEST_OUTPUT: usize = 512;

    pub(crate) fn at(stream: &impl CompressedStream, at: BitPosition) -> Result<Self, Error> {
        let count = at.bit_in_byte();
        let bits = if count == 0 {
            0
        } else {
            stream.read(at.byte(), 1, &mut Vec::new())?[0] & ((1 << count) - 1)
        };
        Ok(Self {
            bits_before: (u64::from(bits), count),
        })
    }

    pub(crate) fn is_where<D: StreamDecoder>(
        &self,
        decoder: &D,
        output: &mut [u8],
        filled: usize,
    ) -> bool {
        self.ends_with(&[], decoder, output, filled)
            && self.ends_with(&TEST_LITERALS, decoder, output, filled)
    }

    fn ends_with<D: StreamDecoder>(
        &self,
        literals: &[u8],
        decoder: &D,
        output: &mut [u8],
        filled: usize,
    ) -> bool {
        let mut ending = BitWriter::default();
        ending.put(self.bits_before);
        ending.put(FINAL_FIXED_BLOCK_START);
        for literal in literals {
            let code = FIRST_FIXED_LITERAL_CODE + literal;
            ending.put((u64::from(code.reverse_bits()), 8));
        }
        ending.put(END_OF_FIXED_BLOCK);
        let mut decoder = decoder.clone();
        match decoder.decode(&ending.bytes, StreamRest::Nothing, output) {
            Ok(end) => {
                end.is_done
                    && end.consumed == ending.bytes.len()
                    && output[filled..filled + end.produced] == *literals
            }
            Err(CorruptData) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::DefaultStreamDecoder;

    #[test]
    fn made_up_beginnings_output_the_history_and_end_at_any_bit() {
        for history_len in [0, 1, 300, super::super::HISTORY_LEN] {
            let history: Vec<u8> = (0..history_len).map(|index| index as u8).collect();
            for bit in 0..8 {
                let mut stream = stream_with_output(&history, bit);
                let whole_bytes = if bit == 0 {
                    stream.len()
                } else {
                    stream.len() - 1
                };
                let mut ending = BitWriter::default();
                ending.put((
                    u64::from(stream.get(whole_bytes).copied().unwrap_or(0)),
                    bit,
                ));
                ending.put(FINAL_FIXED_BLOCK_START);
                ending.put(END_OF_FIXED_BLOCK);
                stream.truncate(whole_bytes);
                stream.extend(ending.bytes);
                let mut output = vec![0; history_len + 64];
                let end = DefaultStreamDecoder::new()
                    .decode(&stream, StreamRest::Nothing, &mut output)
                    .unwrap();
                assert!(end.is_done, "bit {bit}");
                assert_eq!(&output[..end.produced], history);
            }
        }
    }
}
