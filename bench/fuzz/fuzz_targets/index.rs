//! Changes our own archives, repairs the index checksum and expects either an error or the right content.
#![no_main]
use fastzip_core::*;
use libfuzzer_sys::fuzz_target;
use std::sync::OnceLock;

fn original() -> &'static (Vec<u8>, Vec<u8>) {
    static ORIGINAL: OnceLock<(Vec<u8>, Vec<u8>)> = OnceLock::new();
    ORIGINAL.get_or_init(|| {
        let mut x = 1u32;
        let content: Vec<u8> = (0..(2 << 20) + 5000).map(|i| {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            if i % 4096 < 40 { (x >> 24) as u8 } else { b'a' }
        }).collect();
        let input = Input::memory("f", content.as_slice());
        let archive = Compressor::new().level(Level::FASTEST).compress_to_writer([input], Vec::new()).unwrap().1;
        (content, archive)
    })
}

fuzz_target!(|changes: Vec<(u16, u8)>| {
    let (content, archive) = original();
    let mut bytes = archive.clone();
    let marker = bytes.windows(4).rposition(|w| w == b"FZIX").unwrap();
    let footer = marker - 22;
    let index = footer - 24 - 3 * 8;
    for (position, value) in changes.into_iter().take(8) {
        // Mostly the index, sometimes anything else in the archive.
        let at = if position < 0xF000 { index + position as usize % (footer + 26 - index) } else { position as usize % bytes.len() };
        bytes[at] = value;
    }
    let crc = crc_fast::crc32_iso_hdlc(&bytes[index..footer + 16]);
    bytes[footer + 16..footer + 20].copy_from_slice(&crc.to_le_bytes());

    let Ok(archive) = Archive::from_bytes(bytes) else { return };
    let folder = std::env::temp_dir().join(format!("fastzip-fuzz-{}", std::process::id()));
    let one = Extractor::new().threads(Threads::Exactly(std::num::NonZeroUsize::MIN));
    if one.extract(&archive, &folder).is_ok() {
        for entry in archive.entries().iter().filter(|e| e.kind() == EntryKind::File) {
            let written = std::fs::read(folder.join(entry.name())).unwrap();
            assert!(written == *content || entry.size() != content.len() as u64);
        }
    }
    let _ = std::fs::remove_dir_all(&folder);
});
