//! Drives zmash the way fastzip does, with one compressor for many blocks and with CPU features taken away,
//! and reads every block back with C libdeflate.
#![no_main]
use arbitrary::Arbitrary;
use libfuzzer_sys::fuzz_target;
use zmash::{Flush, Format, Status, StreamCompressor, compress_bound};

#[derive(Arbitrary, Debug)]
enum Piece {
    Bytes(Vec<u8>),
    Run(u8, u16),
    Noise(u8, u16),
    Copy { distance: u16, len: u16 },
    Skipping { distance: u8, step: u8, len: u16 },
}

#[derive(Arbitrary, Debug)]
struct Block {
    pieces: Vec<Piece>,
    doublings: u8,
    is_last: bool,
}

#[derive(Arbitrary, Debug)]
struct Case {
    level: u8,
    cpu_features: u8,
    blocks: Vec<Block>,
}

const LONGEST_BLOCK: usize = 1 << 20;

fn content(block: &Block, noise: &mut u32) -> Vec<u8> {
    let mut out = Vec::new();
    for piece in block.pieces.iter().take(64) {
        match *piece {
            Piece::Bytes(ref bytes) => out.extend_from_slice(bytes),
            Piece::Run(byte, len) => out.resize(out.len() + len as usize, byte),
            Piece::Noise(symbols, len) => out.extend((0..len).map(|_| {
                *noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
                ((*noise >> 16) % (symbols as u32 + 1)) as u8
            })),
            Piece::Copy { distance, len } => {
                let distance = distance as usize + 1;
                for _ in 0..if distance <= out.len() { len } else { 0 } {
                    out.push(out[out.len() - distance]);
                }
            }
            Piece::Skipping { distance, step, len } => {
                let distance = distance as usize + 1;
                for i in 0..if distance <= out.len() { len } else { 0 } {
                    let old = out[out.len() - distance];
                    out.push(old ^ (i % (step as u16 + 1) == 0) as u8);
                }
            }
        }
    }
    for _ in 0..block.doublings % 6 {
        if out.len() * 2 > LONGEST_BLOCK {
            break;
        }
        out.extend_from_within(..);
    }
    out.truncate(LONGEST_BLOCK);
    out
}

fuzz_target!(|case: Case| {
    // Half of all cases use everything that this CPU has.
    let features = if case.cpu_features & 1 == 0 { !0 } else { case.cpu_features as u32 & !1 };
    zmash::internals::limit_cpu_features(features);
    let level = case.level as u32 % 9 + 1;
    let mut stream = StreamCompressor::new(level, Format::Raw).unwrap();
    let mut decompressor = libdeflater::Decompressor::new();
    let mut noise = 1;
    for block in case.blocks.iter().take(6) {
        let input = content(block, &mut noise);
        let mut compressed;
        if block.is_last {
            compressed = vec![0; compress_bound(Format::Raw, input.len())];
            let len = stream.whole().compress(Format::Raw, &input, &mut compressed).unwrap();
            compressed.truncate(len);
        } else {
            stream.reset(Format::Raw);
            compressed = vec![0; stream.compress_bound(input.len())];
            let done = stream.compress(&input, &mut compressed, Flush::Sync).unwrap();
            assert!(done.status == Status::NeedsInput && done.read == input.len());
            compressed.truncate(done.written);
            compressed.extend([3, 0]);
        }
        let mut out = vec![0; input.len()];
        let len = decompressor.deflate_decompress(&compressed, &mut out).unwrap();
        assert!(len == input.len() && out == input);
    }
});
