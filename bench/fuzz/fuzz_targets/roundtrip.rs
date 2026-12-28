//! Compresses anything and reads it back with fastzip and with C libdeflate, across block borders.
#![no_main]
use fastzip_core::*;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: (u8, u8, u16, Vec<u8>)| {
    let (level, repeats, cut, seed) = input;
    if seed.is_empty() {
        return;
    }
    // Repeated up to a few MiB in some cases, as only files over 1 MiB are split into blocks.
    let target = if repeats % 4 == 0 { (1 << 20) + ((repeats as usize) << 12) } else { seed.len() };
    let mut content: Vec<u8> = seed.iter().copied().cycle().take(target).collect();
    let cut = cut as usize % (content.len() + 1);
    content[cut..].reverse();

    let files = [("big", content.as_slice()), ("seed", &seed[..]), ("empty", &[])];
    let archive = Compressor::new()
        .level(Level::new(level % 10).unwrap())
        .threads(Threads::Exactly(std::num::NonZeroUsize::new(2).unwrap()))
        .compress_to_writer(files.map(|(n, d)| Input::memory(n, d)), Vec::new()).unwrap().1;
    let opened = Archive::from_bytes(&archive[..]).unwrap();
    opened.verify().unwrap();
    for (name, data) in files {
        assert!(opened.read(name).unwrap() == data);
        let entry = opened.entry(name).unwrap();
        if entry.method() == Method::Deflated {
            let raw = raw_content(&archive, name, entry.compressed_size() as usize);
            let mut out = vec![0; data.len()];
            let len = libdeflater::Decompressor::new().deflate_decompress(raw, &mut out).unwrap();
            assert!(out[..len] == *data);
        }
    }
});

fn raw_content<'a>(archive: &'a [u8], name: &str, len: usize) -> &'a [u8] {
    let mut at = 0;
    loop {
        let field = |o: usize| u16::from_le_bytes([archive[at + o], archive[at + o + 1]]) as usize;
        let (name_len, extra) = (field(26), field(28));
        let start = at + 30 + name_len + extra;
        if &archive[at + 30..at + 30 + name_len] == name.as_bytes() {
            return &archive[start..start + len];
        }
        // Names are written in input order, so the next local header follows this one's data.
        at = start + 1 + archive[start + 1..].windows(4).position(|w| w == b"PK\x03\x04").unwrap();
    }
}
