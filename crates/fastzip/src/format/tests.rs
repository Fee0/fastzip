use std::time::{Duration, UNIX_EPOCH};

use super::*;
use crate::FormatError;

const PIECE: u64 = 1 << 20;
const FILE_NAME: &str = "file.bin";

fn description(name: &str, size: u64) -> EntryDescription {
    EntryDescription {
        name: EntryName::from_user(name).unwrap(),
        kind: EntryKind::File,
        permissions: 0o640,
        modified: Timestamp::from_system_time(UNIX_EPOCH + Duration::from_secs(1_766_000_001)),
        size: UncompressedLen(size),
    }
}

fn content(compressed: u64) -> EncodedContent {
    EncodedContent {
        method: Method::Deflated,
        crc32: 0xDEAD_BEEF,
        compressed: CompressedLen(compressed),
    }
}

pub(crate) fn deflated_entry_that_claims(size: u64) -> CheckedEntry {
    let directory = written_and_parsed(&description(FILE_NAME, size), size, 0);
    let entries = check_entries(directory, ArchiveOffset(u64::MAX)).unwrap();
    entries.into_iter().next().unwrap()
}

fn written_and_parsed(entry: &EntryDescription, compressed: u64, offset: u64) -> ClaimedDirectory {
    let mut bytes = Vec::new();
    entry.put_central_header(
        &content(compressed),
        SizesPlacement::InHeader,
        ArchiveOffset(offset),
        &mut bytes,
    );
    parse_directory(&bytes, EntryCount::Exact(1)).unwrap()
}

#[test]
fn central_headers_survive_a_round_trip() {
    for (size, compressed, offset) in [
        (10, 5, 0),
        (5 << 30, 1000, 77),
        (5 << 30, 5 << 30, 6 << 30),
        (10, 5, 6 << 30),
        (u64::from(u32::MAX), 5, u64::from(u32::MAX) - 1),
    ] {
        let entry = description("dir/ünïcode.txt", size);
        let directory = written_and_parsed(&entry, compressed, offset);
        assert_eq!(directory.names, "dir/ünïcode.txt");
        let parsed = &directory.entries[0];
        assert_eq!(parsed.size.0, size);
        assert_eq!(parsed.content.compressed.0, compressed);
        assert_eq!(parsed.header_offset.0, offset);
        assert_eq!(parsed.modified, entry.modified);
        assert_eq!(parsed.permissions, Some(0o640));
        assert_eq!(parsed.kind, EntryKind::File);
    }
}

#[test]
fn local_header_has_the_announced_length_so_its_space_can_be_reserved() {
    for size in [0, 10, 5 << 30] {
        let entry = description("file.bin", size);
        let mut header = Vec::new();
        entry.put_local_header(&content(3), SizesPlacement::InHeader, &mut header);
        assert_eq!(header.len(), entry.local_header_len());
        assert_eq!(content_start_in_local_entry(&header), Ok(header.len()));
    }
}

fn claimed(offset: u64, compressed: u64, size: u64) -> ClaimedEntry {
    written_and_parsed(&description(FILE_NAME, size), compressed, offset)
        .entries
        .remove(0)
}

fn check(entries: Vec<ClaimedEntry>, end: ArchiveOffset) -> Result<Vec<CheckedEntry>, FormatError> {
    let names = FILE_NAME.to_owned();
    check_entries(ClaimedDirectory { names, entries }, end)
}

#[test]
fn overlapping_entries_are_refused() {
    let end = ArchiveOffset(1000);
    assert!(check(vec![claimed(0, 100, 100), claimed(200, 100, 100)], end).is_ok());
    assert!(check(vec![claimed(200, 100, 100), claimed(0, 100, 100)], end).is_ok());
    for overlapping in [
        vec![claimed(0, 180, 200), claimed(200, 100, 100)],
        vec![claimed(0, 100, 100), claimed(0, 100, 100)],
        vec![claimed(950, 100, 100)],
        vec![claimed(2000, 1, 1)],
    ] {
        assert!(matches!(
            check(overlapping, end),
            Err(FormatError::OverlappingEntries(_))
        ));
    }
}

#[test]
fn sizes_deflate_cannot_reach_are_refused_before_memory_is_reserved() {
    assert!(matches!(
        check(vec![claimed(0, 100, 1 << 40)], ArchiveOffset(1000)),
        Err(FormatError::ImpossibleSize(_))
    ));
}

fn indexed_entry() -> (IndexedFile, Vec<CheckedEntry>) {
    let blocks = vec![
        BlockRecord {
            compressed: 1700,
            crc32: 1,
        },
        BlockRecord {
            compressed: 300,
            crc32: 2,
        },
    ];
    let file = IndexedFile {
        header_offset: ArchiveOffset(0),
        compressed: CompressedLen(2000),
        crc32: 0xDEAD_BEEF,
        blocks,
    };
    let entry = claimed(0, 2000, PIECE + 5);
    (file, check(vec![entry], ArchiveOffset(4000)).unwrap())
}

fn index_of(file: &IndexedFile) -> Vec<u8> {
    let mut index = Vec::new();
    put_index(std::slice::from_ref(file), &mut index);
    index
}

#[test]
fn index_survives_a_round_trip() {
    let (file, entries) = indexed_entry();
    let index = index_of(&file);
    let footer = index.last_chunk().unwrap();
    assert_eq!(index_len_from_footer(footer), Some(index.len() as u64));
    let verified = VerifiedIndex::verify(&index, &entries).unwrap();
    assert_eq!(verified.blocks_of(&entries[0]), Some(&file.blocks[..]));
}

#[test]
fn damaged_index_is_refused_at_every_byte() {
    let (file, entries) = indexed_entry();
    let index = index_of(&file);
    for position in 0..index.len() {
        let mut damaged = index.clone();
        damaged[position] ^= 1;
        assert!(
            VerifiedIndex::verify(&damaged, &entries).is_err(),
            "byte {position}"
        );
        assert!(VerifiedIndex::verify(&index[position + 1..], &entries).is_err());
    }
}

#[test]
fn index_of_an_unknown_version_is_ignored() {
    let (file, _) = indexed_entry();
    let mut index = index_of(&file);
    let version = index.len() - 6;
    index[version] = 2;
    assert_eq!(index_len_from_footer(index.last_chunk().unwrap()), None);
}

#[test]
fn index_that_disagrees_with_the_file_list_is_refused() {
    let (original, entries) = indexed_entry();
    let changes: [fn(&mut IndexedFile); 6] = [
        |file| file.header_offset = ArchiveOffset(1),
        |file| file.compressed = CompressedLen(1999),
        |file| file.crc32 = 0,
        |file| file.blocks[0].compressed = 1701,
        |file| {
            file.blocks.push(BlockRecord {
                compressed: 0,
                crc32: 0,
            })
        },
        |file| file.blocks.truncate(1),
    ];
    for change in changes {
        let mut file = original.clone();
        change(&mut file);
        assert!(VerifiedIndex::verify(&index_of(&file), &entries).is_err());
    }
}

#[test]
fn random_bytes_never_panic_the_parsers() {
    let noise = crate::test_support::random_bytes(20_000);
    for window in noise.windows(200).step_by(7) {
        let mut directory = b"PK\x01\x02".to_vec();
        directory.extend_from_slice(window);
        let _ = parse_directory(&directory, EntryCount::Exact(1));
        let mut end = window.to_vec();
        end.extend_from_slice(b"PK\x06\x06");
        end.extend_from_slice(&window[..52]);
        end.extend_from_slice(b"PK\x06\x07");
        end.extend_from_slice(&window[..16]);
        end.extend_from_slice(b"PK\x05\x06");
        end.extend_from_slice(&[0xFF; 16]);
        end.extend_from_slice(&[0, 0]);
        let _ = locate_directory(&end, 0);
    }
}
