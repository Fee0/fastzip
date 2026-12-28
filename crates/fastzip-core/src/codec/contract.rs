use super::sirocco::{SiroccoCompressor, SiroccoDecompressor};
use super::*;

pub(crate) fn random_bytes(len: usize) -> Vec<u8> {
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    std::iter::repeat_with(|| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 32) as u8
    })
    .take(len)
    .collect()
}

pub(crate) fn repetitive_text(len: usize) -> Vec<u8> {
    let mut text = Vec::with_capacity(len + 64);
    let mut line = 0_u32;
    while text.len() < len {
        line = line.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        text.extend_from_slice(format!("line {} says hello\n", line >> 20).as_bytes());
    }
    text.truncate(len);
    text
}

struct StoreOnly;

impl BlockCompressor for StoreOnly {
    const DEFAULT_LEVEL: u8 = 1;

    fn new(_: Effort) -> Self {
        Self
    }

    fn compress_block(&mut self, input: &[u8], position: BlockPosition, out: &mut Vec<u8>) {
        put_stored_block(input, position, out);
    }
}

fn inputs() -> Vec<Vec<u8>> {
    let mut mixed = repetitive_text(200_000);
    mixed.extend(random_bytes(200_000));
    mixed.extend(vec![0; 200_000]);
    vec![
        Vec::new(),
        vec![7],
        repetitive_text(100),
        random_bytes(100),
        vec![0; 1 << 20],
        random_bytes(1 << 20),
        repetitive_text((1 << 20) + 1),
        random_bytes(65_535),
        random_bytes(65_536),
        mixed,
    ]
}

fn split_into_blocks(input: &[u8], block_len: usize) -> Vec<(&[u8], BlockPosition)> {
    if input.is_empty() {
        return vec![(input, BlockPosition::Last)];
    }
    let count = input.len().div_ceil(block_len) as u64;
    input
        .chunks(block_len)
        .zip(0..)
        .map(|(block, index)| (block, BlockPosition::of(index, count)))
        .collect()
}

fn blocks_join_into_one_stream<C: BlockCompressor>() {
    for effort in (1..=9).filter_map(Effort::new) {
        let mut compressor = C::new(effort);
        for input in inputs() {
            let mut stream = Vec::new();
            for (block, position) in split_into_blocks(&input, 150_000) {
                compress_or_store(&mut compressor, block, position, &mut stream);
            }
            let decoded = miniz_oxide::inflate::decompress_to_vec(&stream).unwrap();
            assert!(decoded == input, "effort {effort:?}, len {}", input.len());
        }
    }
}

fn blocks_decode_alone<C: BlockCompressor, D: BlockDecompressor>() {
    let mut compressor = C::new(Effort::FASTEST);
    let mut decompressor = D::new();
    for input in inputs() {
        for (block, position) in split_into_blocks(&input, 150_000) {
            let mut compressed = Vec::new();
            compressor.compress_block(block, position, &mut compressed);
            let mut decoded = vec![0; block.len()];
            decompressor
                .decompress_block(&compressed, position, &mut decoded)
                .unwrap();
            assert!(decoded == block, "len {}", input.len());
        }
    }
}

fn appends_without_touching_earlier_output<C: BlockCompressor>() {
    let mut out = b"header".to_vec();
    C::new(Effort::FASTEST).compress_block(b"content", BlockPosition::Last, &mut out);
    assert!(out.starts_with(b"header") && out.len() > 6);
}

fn malformed_blocks_are_refused<D: BlockDecompressor>() {
    let input = repetitive_text(50_000);
    let mut inner = Vec::new();
    let mut last = Vec::new();
    let mut compressor = SiroccoCompressor::new(Effort::FASTEST);
    compressor.compress_block(&input, BlockPosition::Inner, &mut inner);
    compressor.compress_block(&input, BlockPosition::Last, &mut last);

    let mut decompressor = D::new();
    let mut refuses = |block: &[u8], position, len: usize| {
        let mut out = vec![0; len];
        decompressor.decompress_block(block, position, &mut out) == Err(CorruptData)
    };
    let len = input.len();
    assert!(
        refuses(&last, BlockPosition::Inner, len),
        "ends the stream early"
    );
    assert!(
        refuses(&inner, BlockPosition::Last, len),
        "never ends the stream"
    );
    assert!(
        refuses(&last, BlockPosition::Last, len - 1),
        "too much output"
    );
    assert!(
        refuses(&last, BlockPosition::Last, len + 1),
        "too little output"
    );
    assert!(
        refuses(&last[..last.len() - 9], BlockPosition::Last, len),
        "cut off"
    );
    let with_trailing_byte = [&last[..], &[0]].concat();
    assert!(
        refuses(&with_trailing_byte, BlockPosition::Last, len),
        "unused bytes"
    );
    let two_blocks = [&last[..], &inner[..]].concat();
    assert!(
        refuses(&two_blocks, BlockPosition::Inner, len),
        "hidden data after the end"
    );
}

fn streams_decode_from_any_input_pieces<D: BlockDecompressor>() {
    let input = [repetitive_text(3 << 20), random_bytes(1 << 20)].concat();
    let compressed = miniz_oxide::deflate::compress_to_vec(&input, 6);
    let mut decompressor = D::new();
    for longest_output in [1 << 16, 1 << 20] {
        for piece_len in [1000, 1 << 16, compressed.len()] {
            let mut decoded = Vec::new();
            decompressor.start_stream(longest_output);
            let mut pieces = compressed.chunks(piece_len).peekable();
            while let Some(piece) = pieces.next() {
                let rest = match pieces.peek() {
                    Some(_) => StreamRest::MoreFollows,
                    None => StreamRest::Nothing,
                };
                let result: Result<(), CorruptData> =
                    decompressor.continue_stream(piece, rest, |output| {
                        decoded.extend_from_slice(output);
                        Ok(())
                    });
                assert_eq!(result, Ok(()));
            }
            assert!(decoded == input, "pieces of {piece_len}");
        }
    }
}

fn cut_off_streams_are_refused<D: BlockDecompressor>() {
    let compressed = miniz_oxide::deflate::compress_to_vec(&repetitive_text(100_000), 6);
    let mut decompressor = D::new();
    decompressor.start_stream(1 << 16);
    let first_half = &compressed[..compressed.len() / 2];
    let result: Result<(), CorruptData> =
        decompressor.continue_stream(first_half, StreamRest::Nothing, |_| Ok(()));
    assert_eq!(result, Err(CorruptData));
}

macro_rules! compressor_contract {
    ($name:ident, $compressor:ty) => {
        mod $name {
            use super::*;

            #[test]
            fn joins() {
                blocks_join_into_one_stream::<$compressor>();
            }

            #[test]
            fn decodes_alone() {
                blocks_decode_alone::<$compressor, SiroccoDecompressor>();
            }

            #[test]
            fn appends() {
                appends_without_touching_earlier_output::<$compressor>();
            }
        }
    };
}

macro_rules! decompressor_contract {
    ($name:ident, $decompressor:ty) => {
        mod $name {
            use super::*;

            #[test]
            fn refuses_malformed_blocks() {
                malformed_blocks_are_refused::<$decompressor>();
            }

            #[test]
            fn decodes_streams() {
                streams_decode_from_any_input_pieces::<$decompressor>();
            }

            #[test]
            fn refuses_cut_off_streams() {
                cut_off_streams_are_refused::<$decompressor>();
            }
        }
    };
}

compressor_contract!(sirocco_compressor, SiroccoCompressor);
compressor_contract!(store_only_compressor, StoreOnly);
decompressor_contract!(sirocco_decompressor, SiroccoDecompressor);
