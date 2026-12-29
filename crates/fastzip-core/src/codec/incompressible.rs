use super::{BlockCompressor, BlockPosition, Effort};

pub(crate) const SAMPLE_LEN_BYTES: usize = 16 << 10;
const SAMPLES_PER_BLOCK: usize = 4;
const SMALLEST_PROBED_INPUT: usize = SAMPLES_PER_BLOCK * SAMPLE_LEN_BYTES;
const LEAST_SAVING_DIVISOR: usize = 100;

pub(crate) struct IncompressibleProbe<C> {
    fastest: Option<C>,
    output: Vec<u8>,
}

impl<C: BlockCompressor> IncompressibleProbe<C> {
    pub(crate) fn new() -> Self {
        Self {
            fastest: None,
            output: Vec::new(),
        }
    }

    pub(crate) fn finds_no_savings_in(&mut self, block: &[u8]) -> bool {
        block.len() >= SMALLEST_PROBED_INPUT
            && evenly_spread_samples(block).all(|sample| self.sample_does_not_shrink(sample))
    }

    pub(crate) fn sample_does_not_shrink(&mut self, sample: &[u8]) -> bool {
        self.output.clear();
        self.fastest
            .get_or_insert_with(|| C::new(Effort::FASTEST))
            .compress_block(sample, BlockPosition::Last, &mut self.output);
        self.output.len() + sample.len() / LEAST_SAVING_DIVISOR > sample.len()
    }
}

fn evenly_spread_samples(block: &[u8]) -> impl Iterator<Item = &[u8]> {
    let last_start = block.len() - SAMPLE_LEN_BYTES;
    (0..SAMPLES_PER_BLOCK).map(move |sample| {
        let start = last_start * sample / (SAMPLES_PER_BLOCK - 1);
        &block[start..start + SAMPLE_LEN_BYTES]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::DefaultCompressor;
    use crate::test_support::{random_bytes, repetitive_text};

    fn is_stored(block: &[u8]) -> bool {
        IncompressibleProbe::<DefaultCompressor>::new().finds_no_savings_in(block)
    }

    #[test]
    fn random_data_is_stored() {
        assert!(is_stored(&random_bytes(1 << 20)));
    }

    #[test]
    fn text_is_compressed() {
        assert!(!is_stored(&repetitive_text(1 << 20)));
    }

    #[test]
    fn one_compressible_sample_is_enough_to_compress_the_block() {
        let mut block = random_bytes(1 << 20);
        let len = block.len();
        block[len - 2 * SAMPLE_LEN_BYTES..].fill(b'a');
        assert!(!is_stored(&block));
    }

    #[test]
    fn small_inputs_are_always_compressed_because_probing_costs_as_much() {
        assert!(!is_stored(&random_bytes(SAMPLE_LEN_BYTES)));
    }
}
