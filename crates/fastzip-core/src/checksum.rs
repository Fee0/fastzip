use crc_fast::CrcAlgorithm::Crc32IsoHdlc;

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
        self.value = crc_fast::checksum_combine(
            Crc32IsoHdlc,
            self.value.into(),
            following.value.into(),
            following.covered_len,
        ) as u32;
        self.covered_len += following.covered_len;
    }

    pub(crate) fn value(self) -> u32 {
        self.value
    }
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
    fn every_length_agrees_with_a_simple_implementation() {
        let bytes = random_bytes(1_200);
        for len in 0..bytes.len() {
            assert_eq!(crc32(&bytes[..len]), bit_by_bit(&bytes[..len]), "{len}");
        }
    }

    fn bit_by_bit(bytes: &[u8]) -> u32 {
        !bytes.iter().fold(!0, |crc, &byte| {
            (0..8).fold(crc ^ u32::from(byte), |crc, _| {
                (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg())
            })
        })
    }
}
