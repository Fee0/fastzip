//! Splits foreign streams into tiny pieces, damaged or not, and expects the same answer as from reading them in one go.
#![no_main]
use fastzip_core::*;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: (u8, u8, u16, Vec<(u8, u16)>, Vec<(u16, u8)>)| {
    let (level, threads, piece, parts, damage) = input;
    let mut x = 1u32;
    let mut content = Vec::new();
    for (kind, len) in parts.into_iter().take(12) {
        for i in 0..len as usize * 4 {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            let noise = (x >> 24) as u8;
            content.push(match kind % 5 { 0 => noise, 1 => kind, 2 => b'a' + noise % 20, 3 => b"some words that repeat "[i % 23], _ => if noise < 40 { noise } else { b' ' } });
        }
    }
    if content.len() < 2 << 10 {
        return;
    }
    // Only entries over 1 MiB count as large.
    while content.len() <= 1 << 20 {
        content.extend_from_within(..);
    }
    let mut raw = vec![0; content.len() * 2 + 1000];
    let mut compressor = libdeflater::Compressor::new(libdeflater::CompressionLvl::new((level % 12 + 1).into()).unwrap());
    let len = compressor.deflate_compress(&content, &mut raw).unwrap();
    raw.truncate(len);
    for (at, value) in damage.into_iter().take(4) {
        let at = at as usize * 7 % raw.len();
        raw[at] ^= value;
    }
    let archive = zip(&raw, crc_fast::crc32_iso_hdlc(&content), content.len());
    let archive = Archive::from_bytes(archive).unwrap();
    let whole = archive.read("f");
    if let Ok(read) = &whole {
        assert!(*read == content);
    }
    let threads = Threads::Exactly(std::num::NonZeroUsize::new(threads as usize % 5 + 1).unwrap());
    let split = Extractor::new().threads(threads).split_even_tiny_streams(piece as u64 * 8 + 3000);
    assert_eq!(split.verify(&archive).is_ok(), whole.is_ok());
    let folder = std::env::temp_dir().join(format!("fastzip-split-{}", std::process::id()));
    assert_eq!(split.extract(&archive, &folder).is_ok(), whole.is_ok());
    if whole.is_ok() {
        assert!(std::fs::read(folder.join("f")).unwrap() == content);
    }
    let _ = std::fs::remove_dir_all(&folder);
});

fn zip(raw: &[u8], crc: u32, len: usize) -> Vec<u8> {
    let mut sizes = crc.to_le_bytes().to_vec();
    sizes.extend((raw.len() as u32).to_le_bytes());
    sizes.extend((len as u32).to_le_bytes());
    let common = [&[20, 0, 0, 0, 8, 0, 0, 0, 0x21, 0x50][..], &sizes, &[1, 0, 0, 0]].concat();
    let mut out = [&b"PK\x03\x04"[..], &common, b"f", raw].concat();
    let start = out.len() as u32;
    out.extend([&b"PK\x01\x02\x14\0"[..], &common, &[0; 14], b"f"].concat());
    let directory = out.len() as u32 - start;
    out.extend([&b"PK\x05\x06\0\0\0\0\x01\0\x01\0"[..], &directory.to_le_bytes(), &start.to_le_bytes(), &[0, 0]].concat());
    out
}
