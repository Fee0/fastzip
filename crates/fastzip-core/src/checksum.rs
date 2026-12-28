const REVERSED_POLYNOMIAL: u32 = 0xEDB8_8320;
const ONE: u32 = 1 << 31;
const X: u32 = 1 << 30;
const LOG2_BITS_PER_BYTE: usize = 3;
const X_TO_POWERS_OF_TWO: [u32; 32] = repeated_squares_of_x();

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Crc32 {
    value: u32,
    covered_len: u64,
}

impl Crc32 {
    pub(crate) fn of(bytes: &[u8]) -> Self {
        Self {
            value: crc32(bytes),
            covered_len: bytes.len() as u64,
        }
    }

    pub(crate) fn append(&mut self, following: Self) {
        let shifted = multiply(self.value, power_of_x_for_bytes(following.covered_len));
        self.value = shifted ^ following.value;
        self.covered_len += following.covered_len;
    }

    pub(crate) fn value(self) -> u32 {
        self.value
    }
}

const fn repeated_squares_of_x() -> [u32; 32] {
    let mut squares = [X; 32];
    let mut exponent_log2 = 1;
    while exponent_log2 < squares.len() {
        let root = squares[exponent_log2 - 1];
        squares[exponent_log2] = multiply(root, root);
        exponent_log2 += 1;
    }
    squares
}

const fn multiply(left: u32, right: u32) -> u32 {
    let mut product = 0;
    let mut left_terms = left;
    let mut shifted_right = right;
    while left_terms != 0 {
        product ^= shifted_right & (left_terms >> 31).wrapping_neg();
        left_terms <<= 1;
        shifted_right =
            (shifted_right >> 1) ^ (REVERSED_POLYNOMIAL & (shifted_right & 1).wrapping_neg());
    }
    product
}

fn power_of_x_for_bytes(byte_count: u64) -> u32 {
    let mut power = ONE;
    let mut rest = byte_count;
    let mut exponent_log2 = LOG2_BITS_PER_BYTE;
    while rest != 0 {
        if rest & 1 == 1 {
            power = multiply(X_TO_POWERS_OF_TWO[exponent_log2 % 32], power);
        }
        rest >>= 1;
        exponent_log2 += 1;
    }
    power
}

pub(crate) fn crc32(bytes: &[u8]) -> u32 {
    crc_fast::crc32_iso_hdlc(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::contract::random_bytes;

    #[test]
    fn known_value_is_right() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn appended_parts_equal_the_whole_at_every_kind_of_split() {
        let bytes = random_bytes(5_000);
        for split in [0, 1, 15, 16, 255, 256, 1023, 1024, 4_097, 5_000] {
            let mut crc = Crc32::of(&bytes[..split]);
            crc.append(Crc32::of(&bytes[split..]));
            assert_eq!(crc.value(), crc32(&bytes), "split at {split}");
        }
    }

    #[test]
    fn joining_agrees_with_another_implementation_for_huge_lengths() {
        for covered_len in [
            0,
            1,
            1 << 20,
            (1 << 29) - 1,
            1 << 29,
            5 << 30,
            u64::MAX >> 4,
        ] {
            let (first, second) = (0x1234_5678, 0x9ABC_DEF0);
            let mut joined = Crc32 {
                value: first,
                covered_len: 7,
            };
            joined.append(Crc32 {
                value: second,
                covered_len,
            });
            let expected = crc_fast::checksum_combine(
                crc_fast::CrcAlgorithm::Crc32IsoHdlc,
                first.into(),
                second.into(),
                covered_len,
            );
            assert_eq!(u64::from(joined.value()), expected, "{covered_len}");
        }
    }

    #[test]
    fn every_length_agrees_with_a_simple_implementation() {
        let bytes = random_bytes(1_200);
        for len in 0..bytes.len() {
            assert_eq!(crc32(&bytes[..len]), bit_by_bit(&bytes[..len]), "{len}");
        }
    }

    fn bit_by_bit(bytes: &[u8]) -> u32 {
        !bytes.iter().fold(!0, |crc, &byte| {
            (0..8).fold(crc ^ u32::from(byte), |crc, _| {
                (crc >> 1) ^ (REVERSED_POLYNOMIAL & (crc & 1).wrapping_neg())
            })
        })
    }
}
