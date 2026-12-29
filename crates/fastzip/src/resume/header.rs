use std::ops::Range;

const DYNAMIC_BLOCK_WITH_MORE_TO_COME: u64 = 0b100;
const FIXED_HEADER_BITS: usize = 17;
const CODE_LENGTH_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];
const CODE_LENGTH_CODE_BITS: usize = 7;
const COMPLETE_CODE_LENGTH_CODE: u16 = 1 << CODE_LENGTH_CODE_BITS;
const COMPLETE_SYMBOL_CODE: u32 = 1 << 15;
const MOST_SYMBOL_LENGTHS: usize = 320;
const END_OF_BLOCK: usize = 256;
const POSITIONS_TESTED_AT_ONCE: usize = 44;

pub(super) const LONGEST_HEADER_BYTES: usize = 1 << 10;

static CODE_SPACE_OF_FOUR_LENGTHS: [u16; 4096] = {
    let mut sums = [0; 4096];
    let mut lengths = 0;
    while lengths < sums.len() {
        let mut shift = 0;
        while shift < 12 {
            let length = lengths >> shift & 7;
            if length > 0 {
                sums[lengths] += COMPLETE_CODE_LENGTH_CODE >> length;
            }
            shift += 3;
        }
        lengths += 1;
    }
    sums
};

fn bits_at(bytes: &[u8], bit: usize) -> u64 {
    let start = bit / 8;
    let word = match bytes.get(start..start + 8) {
        Some(eight) => u64::from_le_bytes(eight.try_into().unwrap_or_default()),
        None => {
            let mut padded = [0; 8];
            let available = &bytes[start.min(bytes.len())..];
            padded[..available.len()].copy_from_slice(available);
            u64::from_le_bytes(padded)
        }
    };
    word >> (bit % 8)
}

pub(super) fn first_block_header(bytes: &[u8], bits: Range<usize>) -> Option<usize> {
    let mut at = bits.start;
    while at < bits.end {
        let mut candidates = possible_headers(bits_at(bytes, at));
        while candidates > 0 {
            let candidate = at + candidates.trailing_zeros() as usize;
            if is_header(bytes, candidate) {
                return (candidate < bits.end).then_some(candidate);
            }
            candidates &= candidates - 1;
        }
        at += POSITIONS_TESTED_AT_ONCE;
    }
    None
}

fn possible_headers(bits: u64) -> u64 {
    let is_dynamic_with_more_to_come = !bits & !(bits >> 1) & bits >> 2;
    let is_count_too_high = |count: u64| count & count >> 1 & count >> 2 & count >> 3;
    let literal_count_high_bits = bits >> 4;
    let distance_count_high_bits = bits >> 9;
    is_dynamic_with_more_to_come
        & !is_count_too_high(literal_count_high_bits)
        & !is_count_too_high(distance_count_high_bits)
        & ((1 << POSITIONS_TESTED_AT_ONCE) - 1)
}

fn is_header(bytes: &[u8], at: usize) -> bool {
    let bits = bits_at(bytes, at);
    let literal_field = (bits >> 3 & 31) as usize;
    let distance_field = (bits >> 8 & 31) as usize;
    if bits & 7 != DYNAMIC_BLOCK_WITH_MORE_TO_COME || literal_field > 29 || distance_field > 29 {
        return false;
    }
    let literal_count = literal_field + 257;
    let distance_count = distance_field + 1;
    let code_length_count = (bits >> 13 & 15) as usize + 4;
    let packed_lengths = bits_at(bytes, at + FIXED_HEADER_BITS);
    let Some(code) = CodeLengthCode::unpack(packed_lengths, code_length_count) else {
        return false;
    };
    let lengths_start = at + FIXED_HEADER_BITS + 3 * code_length_count;
    let Some(lengths) = code.read_lengths(bytes, lengths_start, literal_count + distance_count)
    else {
        return false;
    };
    let (literals, rest) = lengths.split_at(literal_count);
    let distances = &rest[..distance_count];
    let used_distances = distances.iter().filter(|&&length| length > 0).count();
    literals[END_OF_BLOCK] > 0
        && code_space(literals) == COMPLETE_SYMBOL_CODE
        && (used_distances <= 1 || code_space(distances) == COMPLETE_SYMBOL_CODE)
}

fn code_space(lengths: &[u8]) -> u32 {
    lengths
        .iter()
        .filter(|&&length| length > 0)
        .map(|&length| COMPLETE_SYMBOL_CODE >> length)
        .sum()
}

struct CodeLengthCode {
    symbol_and_length: [(u8, u8); 1 << CODE_LENGTH_CODE_BITS],
}

impl CodeLengthCode {
    fn unpack(packed_lengths: u64, count: usize) -> Option<Self> {
        let used = packed_lengths & ((1 << (3 * count)) - 1);
        let space: u16 = (0..5)
            .map(|four| CODE_SPACE_OF_FOUR_LENGTHS[(used >> (12 * four) & 4095) as usize])
            .sum();
        if space != COMPLETE_CODE_LENGTH_CODE {
            return None;
        }
        let mut lengths = [0u8; 19];
        for (place, symbol) in CODE_LENGTH_ORDER.into_iter().take(count).enumerate() {
            lengths[symbol] = (used >> (3 * place) & 7) as u8;
        }
        let mut symbol_and_length = [(0, 0); 1 << CODE_LENGTH_CODE_BITS];
        let mut code = 0usize;
        for length in 1..=CODE_LENGTH_CODE_BITS as u8 {
            for symbol in (0..19).filter(|&symbol| lengths[symbol] == length) {
                let reversed = code.reverse_bits() >> (usize::BITS - u32::from(length));
                for place in (reversed..symbol_and_length.len()).step_by(1 << length) {
                    symbol_and_length[place] = (symbol as u8, length);
                }
                code += 1;
            }
            code <<= 1;
        }
        Some(Self { symbol_and_length })
    }

    fn read_lengths(
        &self,
        bytes: &[u8],
        start: usize,
        count: usize,
    ) -> Option<[u8; MOST_SYMBOL_LENGTHS]> {
        let mut lengths = [0; MOST_SYMBOL_LENGTHS];
        let mut at = start;
        let mut known = 0;
        while known < count {
            let bits = bits_at(bytes, at);
            let (symbol, code_length) = self.symbol_and_length[bits as usize & 127];
            let extra = (bits >> code_length) as usize;
            let (value, repeats, extra_bits) = match symbol {
                16 => (*lengths.get(known.checked_sub(1)?)?, 3 + (extra & 3), 2),
                17 => (0, 3 + (extra & 7), 3),
                18 => (0, 11 + (extra & 127), 7),
                length => (length, 1, 0),
            };
            if known + repeats > count {
                return None;
            }
            lengths[known..known + repeats].fill(value);
            known += repeats;
            at += usize::from(code_length) + extra_bits;
        }
        Some(lengths)
    }
}
