//! Any bytes: opening, reading and verifying must end in a result, never in a panic.
#![no_main]
use fastzip_core::*;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(archive) = Archive::from_bytes(data) else { return };
    let total: u64 = archive.entries().iter().map(|e| e.size()).fold(0, u64::saturating_add);
    if total > 16 << 20 {
        return;
    }
    let mut all_fine = true;
    for entry in archive.entries() {
        let _ = (entry.modified(), archive.entry(entry.name()).is_some());
        let mut pieces = Vec::new();
        let in_pieces = archive.reader().read_to(entry, &mut pieces);
        match archive.reader().read(entry) {
            Ok(content) => {
                assert_eq!(content.len() as u64, entry.size());
                assert!(in_pieces.is_ok() && pieces == content);
            }
            Err(_) => {
                assert!(in_pieces.is_err());
                all_fine = false;
            }
        }
    }
    let one = Extractor::new().threads(Threads::Exactly(std::num::NonZeroUsize::MIN));
    if one.verify(&archive).is_ok() {
        assert!(all_fine || archive.entries().iter().any(|e| e.kind() == EntryKind::Directory));
    }
});
