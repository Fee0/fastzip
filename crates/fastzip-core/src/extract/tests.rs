use std::collections::BTreeMap;
use std::io::Write;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use tempfile::TempDir;
use zip::write::SimpleFileOptions;

use super::*;
use crate::codec::contract::{random_bytes, repetitive_text};
use crate::resume::words_in_random_order;
use crate::{Compressor, EntryKind, FormatError, Input, Level};

type Files = BTreeMap<String, Vec<u8>>;

const MIB: usize = 1 << 20;

fn varied_files() -> Files {
    let mut files: Files = [
        ("empty.txt", Vec::new()),
        ("exactly one block", repetitive_text(MIB)),
        ("one byte over a block", repetitive_text(MIB + 1)),
        ("text", repetitive_text(7 * MIB + 3)),
        ("random", random_bytes(3 * MIB + 5)),
        ("deep/er/ünïcode.txt", b"hello".to_vec()),
    ]
    .into_iter()
    .map(|(name, content)| (name.to_owned(), content))
    .collect();
    for index in 0..200 {
        files.insert(format!("many/{index:03}.txt"), repetitive_text(index * 37));
    }
    files
}

fn packed_by_us(files: &Files, level: Level) -> Vec<u8> {
    let inputs = files
        .iter()
        .map(|(name, content)| Input::memory(name.as_str(), content.as_slice()));
    let compressor = Compressor::new().level(level);
    compressor.compress_to_writer(inputs, Vec::new()).unwrap().1
}

fn packed_by_the_zip_crate(files: &Files) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    for (name, content) in files {
        writer
            .start_file(name.as_str(), SimpleFileOptions::default())
            .unwrap();
        writer.write_all(content).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn read_folder(root: &Path) -> Files {
    let mut files = Files::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let name = path.strip_prefix(root).unwrap().to_str().unwrap();
                files.insert(name.replace('\\', "/"), fs::read(&path).unwrap());
            }
        }
    }
    files
}

fn threads(count: usize) -> Threads {
    Threads::Exactly(NonZeroUsize::new(count).unwrap())
}

fn without_index(mut archive: Vec<u8>) -> Vec<u8> {
    let marker = archive.windows(4).rposition(|w| w == b"FZIX").unwrap();
    archive[marker] ^= 1;
    archive
}

#[test]
fn archives_of_any_origin_extract_completely_with_any_thread_count() {
    let files = varied_files();
    let deflated = packed_by_us(&files, Level::default());
    let archives = [
        ("deflated", deflated.clone()),
        ("stored", packed_by_us(&files, Level::STORE)),
        ("no index", without_index(deflated)),
        ("zip crate", packed_by_the_zip_crate(&files)),
    ];
    for (origin, bytes) in archives {
        let archive = Archive::from_bytes(bytes).unwrap();
        for count in [1, 2, 16] {
            let folder = tempfile::tempdir().unwrap();
            let summary = Extractor::new()
                .threads(threads(count))
                .extract(&archive, folder.path())
                .unwrap();
            assert!(read_folder(folder.path()) == files, "{origin}, {count}");
            assert_eq!(summary.files, files.len() as u64);
            assert_eq!(
                summary.output_bytes,
                files.values().map(|f| f.len() as u64).sum::<u64>()
            );
        }
        assert_eq!(archive.verify().unwrap().files, files.len() as u64);
    }
}

#[test]
fn single_entries_are_readable_from_disk_and_memory() {
    let files = varied_files();
    let bytes = packed_by_us(&files, Level::default());
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.zip");
    fs::write(&path, &bytes).unwrap();
    for archive in [
        Archive::open(&path).unwrap(),
        Archive::from_bytes(bytes).unwrap(),
    ] {
        for (name, content) in &files {
            assert!(archive.read(name).unwrap() == *content, "{name}");
        }
        assert!(matches!(archive.read("nope"), Err(Error::NoSuchEntry(_))));
    }
}

#[test]
fn data_before_the_archive_is_tolerated_as_in_self_extracting_files() {
    let files = varied_files();
    let mut bytes = random_bytes(12_345);
    bytes.extend(packed_by_us(&files, Level::default()));
    let archive = Archive::from_bytes(bytes).unwrap();
    assert!(archive.read("text").unwrap() == files["text"]);
    archive.verify().unwrap();
}

#[test]
fn damage_is_reported_with_the_affected_block() {
    let files = Files::from([("text".to_owned(), repetitive_text(5 * MIB))]);
    let mut bytes = packed_by_us(&files, Level::default());
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0xFF;
    let archive = Archive::from_bytes(bytes).unwrap();
    let Err(Error::DamagedContent { name, bytes }) = archive.verify() else {
        panic!("damage went unnoticed");
    };
    assert_eq!(name, "text");
    assert_eq!(bytes, 2 * MIB as u64..3 * MIB as u64);
}

#[test]
fn damaged_files_are_not_left_behind() {
    for name in ["exactly one block", "text"] {
        let files = Files::from([(name.to_owned(), varied_files()[name].clone())]);
        for mut bytes in [
            packed_by_us(&files, Level::default()),
            packed_by_us(&files, Level::STORE),
            packed_by_the_zip_crate(&files),
        ] {
            let middle = bytes.len() / 2;
            bytes[middle] ^= 0xFF;
            let folder = tempfile::tempdir().unwrap();
            let archive = Archive::from_bytes(bytes).unwrap();
            let error = Extractor::new()
                .extract(&archive, folder.path())
                .unwrap_err();
            assert!(matches!(error, Error::DamagedContent { .. }), "{error}");
            assert_eq!(read_folder(folder.path()), Files::new());
        }
    }
}

#[test]
fn any_single_damaged_byte_gives_an_error_or_the_right_content() {
    let files = Files::from([
        ("a".to_owned(), repetitive_text(300)),
        ("b".to_owned(), random_bytes(50)),
    ]);
    let intact = packed_by_us(&files, Level::default());
    for position in 0..intact.len() {
        let mut bytes = intact.clone();
        bytes[position] ^= 0x55;
        let Ok(archive) = Archive::from_bytes(bytes) else {
            continue;
        };
        for entry in archive.entries() {
            if let Ok(content) = archive.reader().read(entry)
                && entry.kind() == EntryKind::File
                && files.contains_key(entry.name())
            {
                assert!(*content == files[entry.name()], "byte {position}");
            }
        }
    }
}

fn archive_with_one_block_cut_differently() -> Vec<u8> {
    let content = repetitive_text(2 * MIB);
    let files = Files::from([("text".to_owned(), content)]);
    let mut bytes = packed_by_us(&files, Level::default());
    let marker = bytes.windows(4).rposition(|w| w == b"FZIX").unwrap();
    let footer = marker - 22;
    let blocks = footer - 16;
    let field = |bytes: &[u8], at: usize| {
        u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
    };
    let (first, second) = (field(&bytes, blocks), field(&bytes, blocks + 8));
    bytes[blocks..blocks + 4].copy_from_slice(&(first - 1).to_le_bytes());
    bytes[blocks + 8..blocks + 12].copy_from_slice(&(second + 1).to_le_bytes());
    let index_start = blocks - 24;
    let crc32 = crate::checksum::crc32(&bytes[index_start..footer + 16]);
    bytes[footer + 16..footer + 20].copy_from_slice(&crc32.to_le_bytes());
    bytes
}

#[test]
fn an_index_that_cuts_blocks_differently_is_an_error_not_different_content() {
    let archive = Archive::from_bytes(archive_with_one_block_cut_differently()).unwrap();
    assert!(
        archive
            .index()
            .blocks_of(archive.entries()[0].checked())
            .is_some()
    );
    assert!(matches!(
        archive.verify(),
        Err(Error::DamagedContent { .. })
    ));
}

fn extract_twice(existing: ExistingFiles) -> (Result<ExtractSummary, Error>, Files, TempDir) {
    let files = varied_files();
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("text"), "mine").unwrap();
    fs::write(folder.path().join("empty.txt"), "mine").unwrap();
    let bytes = packed_by_us(&files, Level::default());
    let result = Extractor::new()
        .existing_files(existing)
        .extract(&Archive::from_bytes(bytes).unwrap(), folder.path());
    (result, read_folder(folder.path()), folder)
}

#[test]
fn existing_files_are_kept_replaced_or_reported() {
    let (failed, files, _folder) = extract_twice(ExistingFiles::Fail);
    assert!(matches!(failed, Err(Error::AlreadyExists(_))));
    assert_eq!(files["text"], b"mine");

    let (skipped, files, _folder) = extract_twice(ExistingFiles::Skip);
    assert_eq!(skipped.unwrap().skipped_existing, 2);
    assert_eq!(files["text"], b"mine");
    assert_eq!(files["empty.txt"], b"mine");
    assert_eq!(files.len(), varied_files().len());

    let (replaced, files, _folder) = extract_twice(ExistingFiles::Overwrite);
    assert_eq!(replaced.unwrap().skipped_existing, 0);
    assert!(files == varied_files());
}

#[test]
fn a_damaged_replacement_keeps_the_existing_file() {
    let files = Files::from([("text".to_owned(), repetitive_text(3 * MIB))]);
    let mut bytes = packed_by_us(&files, Level::default());
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0xFF;
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("text"), "mine").unwrap();
    Extractor::new()
        .existing_files(ExistingFiles::Overwrite)
        .extract(&Archive::from_bytes(bytes).unwrap(), folder.path())
        .unwrap_err();
    let left = Files::from([("text".to_owned(), b"mine".to_vec())]);
    assert_eq!(read_folder(folder.path()), left);
}

#[test]
fn unsafe_names_are_refused_before_anything_is_written() {
    let files = Files::from([
        ("fine".to_owned(), b"x".to_vec()),
        ("aa/evil".to_owned(), b"x".to_vec()),
    ]);
    let mut bytes = packed_by_the_zip_crate(&files);
    while let Some(at) = bytes.windows(7).position(|w| w == b"aa/evil") {
        bytes[at..at + 2].copy_from_slice(b"..");
    }
    let folder = tempfile::tempdir().unwrap();
    let error = Extractor::new()
        .extract(&Archive::from_bytes(bytes).unwrap(), folder.path())
        .unwrap_err();
    assert!(matches!(error, Error::UnsafePath(_)));
    assert_eq!(read_folder(folder.path()), Files::new());
}

fn archive_with_symlink(name: &str, target: &str, other_file: &str) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    writer.add_symlink(name, target, options).unwrap();
    writer.start_file(other_file, options).unwrap();
    writer.write_all(b"content").unwrap();
    writer.finish().unwrap().into_inner()
}

#[test]
fn symlinks_cannot_lead_out_of_the_target_folder() {
    for (name, target, other_file) in [
        ("link", "../outside", "file"),
        ("link", "/etc", "file"),
        ("link", "folder", "link/file"),
    ] {
        let bytes = archive_with_symlink(name, target, other_file);
        let folder = tempfile::tempdir().unwrap();
        let result = Extractor::new().extract(&Archive::from_bytes(bytes).unwrap(), folder.path());
        assert!(
            matches!(result, Err(Error::UnsafePath(_))),
            "{name} -> {target}"
        );
    }
}

#[test]
fn symlinks_are_created_or_reported_as_a_warning() {
    let bytes = archive_with_symlink("link", "file", "file");
    let folder = tempfile::tempdir().unwrap();
    let summary = Extractor::new()
        .extract(&Archive::from_bytes(bytes).unwrap(), folder.path())
        .unwrap();
    assert_eq!(summary.symlinks + summary.warnings.len() as u64, 1);
    if summary.symlinks == 1 {
        assert_eq!(fs::read(folder.path().join("link")).unwrap(), b"content");
    }
}

#[test]
fn modification_times_and_folders_survive_a_round_trip() {
    let source = tempfile::tempdir().unwrap();
    let time: SystemTime = UNIX_EPOCH + Duration::from_secs(1_500_000_001);
    let input = source.path().join("input");
    fs::create_dir_all(input.join("empty folder")).unwrap();
    fs::write(input.join("file"), "content").unwrap();
    fs::File::options()
        .write(true)
        .open(input.join("file"))
        .unwrap()
        .set_modified(time)
        .unwrap();
    open_folder(&input.join("empty folder"))
        .and_then(|folder| folder.set_modified(time))
        .unwrap();

    let archive = source.path().join("a.zip");
    crate::compress([&input], &archive).unwrap();
    let output: PathBuf = source.path().join("output");
    let summary = Extractor::new()
        .timestamps(Timestamps::Restore)
        .extract(&Archive::open(&archive).unwrap(), &output)
        .unwrap();
    assert_eq!((summary.files, summary.directories), (1, 2));
    for name in ["input/file", "input/empty folder"] {
        let modified = fs::metadata(output.join(name)).unwrap().modified().unwrap();
        assert_eq!(modified, time, "{name}");
    }
}

#[test]
fn timestamps_are_restored_only_on_request() {
    let source = TempDir::new().unwrap();
    let input = source.path().join("input");
    let old: SystemTime = UNIX_EPOCH + Duration::from_secs(1_500_000_001);
    fs::create_dir(&input).unwrap();
    for (name, len) in [("small", 10), ("large", 3 * MIB)] {
        fs::write(input.join(name), repetitive_text(len)).unwrap();
        let file = fs::File::options().write(true).open(input.join(name));
        file.unwrap().set_modified(old).unwrap();
    }
    open_folder(&input)
        .and_then(|folder| folder.set_modified(old))
        .unwrap();
    let bytes = crate::Compressor::new()
        .compress_to_writer([&input], Vec::new())
        .unwrap()
        .1;
    let archive = Archive::from_bytes(bytes).unwrap();
    for (extractor, expects_old) in [
        (Extractor::new(), false),
        (Extractor::new().timestamps(Timestamps::Restore), true),
    ] {
        let output = TempDir::new().unwrap();
        extractor.extract(&archive, output.path()).unwrap();
        for name in ["input", "input/small", "input/large"] {
            let modified = fs::metadata(output.path().join(name))
                .and_then(|metadata| metadata.modified())
                .unwrap();
            assert_eq!(modified == old, expects_old, "{name}");
        }
    }
}

#[test]
fn limits_are_checked_before_anything_is_written() {
    let bytes = packed_by_us(&varied_files(), Level::default());
    let archive = Archive::from_bytes(bytes).unwrap();
    for extractor in [
        Extractor::new().max_total_bytes(MIB as u64),
        Extractor::new().max_entries(10),
    ] {
        let folder = tempfile::tempdir().unwrap();
        let result = extractor.extract(&archive, folder.path());
        assert!(matches!(result, Err(Error::LimitExceeded { .. })));
        assert_eq!(read_folder(folder.path()), Files::new());
    }
}

#[test]
fn filters_choose_what_is_extracted() {
    let bytes = packed_by_us(&varied_files(), Level::default());
    let folder = tempfile::tempdir().unwrap();
    Extractor::new()
        .include("many")
        .exclude("*5.txt")
        .extract(&Archive::from_bytes(bytes).unwrap(), folder.path())
        .unwrap();
    let files = read_folder(folder.path());
    assert_eq!(files.len(), 180);
    assert!(files.keys().all(|name| name.starts_with("many/")));
}

#[test]
fn cancelling_stops_and_leaves_no_unfinished_files() {
    let files = Files::from([("text".to_owned(), repetitive_text(30 * MIB))]);
    for bytes in [
        packed_by_us(&files, Level::default()),
        packed_by_the_zip_crate(&files),
    ] {
        let folder = tempfile::tempdir().unwrap();
        let cancel = CancelToken::new();
        let result = Extractor::new()
            .cancel_with(&cancel)
            .on_progress(|_| cancel.cancel())
            .extract(&Archive::from_bytes(bytes).unwrap(), folder.path());
        assert!(matches!(result, Err(Error::Cancelled)));
        assert_eq!(read_folder(folder.path()), Files::new());
    }
}

#[test]
fn other_files_are_not_mistaken_for_archives() {
    for bytes in [Vec::new(), b"hello".to_vec(), random_bytes(100_000)] {
        assert!(matches!(
            Archive::from_bytes(bytes),
            Err(Error::Format(FormatError::NotAZip))
        ));
    }
}

#[test]
fn a_shared_top_folder_is_recognised() {
    let named = |names: &[&str]| {
        let files = names.iter().map(|name| ((*name).to_owned(), Vec::new()));
        Archive::from_bytes(packed_by_us(&files.collect(), Level::default())).unwrap()
    };
    let shared = named(&["photos/a", "photos/b/c"]);
    assert_eq!(shared.only_top_folder(), Some("photos"));
    assert_eq!(named(&["photos/a", "b"]).only_top_folder(), None);
    assert_eq!(named(&["photos/a", "photos2/b"]).only_top_folder(), None);
}

#[test]
fn large_entries_can_be_read_piece_by_piece() {
    let files = varied_files();
    for bytes in [
        packed_by_us(&files, Level::default()),
        packed_by_us(&files, Level::STORE),
        packed_by_the_zip_crate(&files),
    ] {
        let archive = Archive::from_bytes(bytes).unwrap();
        let mut reader = archive.reader();
        for (name, content) in &files {
            let mut copy = Vec::new();
            reader
                .read_to(archive.entry(name).unwrap(), &mut copy)
                .unwrap();
            assert!(copy == *content, "{name}");
        }
    }
}

#[test]
fn reading_piece_by_piece_notices_damage() {
    for level in [Level::default(), Level::STORE] {
        let files = Files::from([("random".to_owned(), varied_files()["random"].clone())]);
        let mut bytes = packed_by_us(&files, level);
        let middle = bytes.len() / 2;
        bytes[middle] ^= 0xFF;
        let archive = Archive::from_bytes(bytes).unwrap();
        let result = archive
            .reader()
            .read_to(&archive.entries()[0], &mut io::sink());
        assert!(matches!(result, Err(Error::DamagedContent { .. })));
    }
}

#[test]
fn folders_without_files_are_created_at_every_depth() {
    let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for folder in ["alone/", "outer/inner/deepest/", "mixed/", "mixed/empty/"] {
        writer.add_directory(folder, options).unwrap();
    }
    writer.start_file("mixed/file", options).unwrap();
    let archive = Archive::from_bytes(writer.finish().unwrap().into_inner()).unwrap();
    for thread_count in [1, 8] {
        let folder = TempDir::new().unwrap();
        let summary = Extractor::new()
            .threads(threads(thread_count))
            .extract(&archive, folder.path())
            .unwrap();
        for expected in ["alone", "outer/inner/deepest", "mixed/empty"] {
            assert!(folder.path().join(expected).is_dir(), "{expected}");
        }
        assert!(folder.path().join("mixed/file").is_file());
        assert_eq!(summary.directories, 6);
    }
}

#[test]
fn a_file_in_place_of_a_needed_folder_is_an_error_and_stays() {
    let files = Files::from([("folder/file".to_owned(), b"new".to_vec())]);
    let archive = Archive::from_bytes(packed_by_us(&files, Level::default())).unwrap();
    let target = TempDir::new().unwrap();
    fs::write(target.path().join("folder"), "mine").unwrap();
    for existing in [
        ExistingFiles::Fail,
        ExistingFiles::Overwrite,
        ExistingFiles::Skip,
    ] {
        let result = Extractor::new()
            .existing_files(existing)
            .extract(&archive, target.path());
        assert!(matches!(result, Err(Error::Io { .. })), "{result:?}");
        assert_eq!(fs::read(target.path().join("folder")).unwrap(), b"mine");
    }
}

#[cfg(unix)]
#[test]
fn a_folder_holding_only_a_link_is_created() {
    let bytes = archive_with_symlink("links/link", "../target", "target");
    let folder = TempDir::new().unwrap();
    Extractor::new()
        .extract(&Archive::from_bytes(bytes).unwrap(), folder.path())
        .unwrap();
    assert!(folder.path().join("links/link").is_symlink());
}

fn files_with_one_stream_of_every_kind() -> Vec<Files> {
    let words = words_in_random_order(3 * MIB);
    let mut mixed = random_bytes(MIB);
    mixed.extend(repetitive_text(2 * MIB));
    mixed.extend(&words[..MIB]);
    mixed.extend(vec![0; 3 * MIB]);
    mixed.extend(&words[..2 * MIB]);
    [
        words,
        mixed,
        repetitive_text(4 * MIB),
        random_bytes(2 * MIB),
    ]
    .into_iter()
    .map(|content| {
        Files::from([
            ("large".to_owned(), content),
            ("small.txt".to_owned(), b"small".to_vec()),
        ])
    })
    .collect()
}

#[test]
fn split_streams_extract_completely_with_any_thread_count_and_piece_size() {
    for files in files_with_one_stream_of_every_kind() {
        let archive = Archive::from_bytes(packed_by_the_zip_crate(&files)).unwrap();
        for piece_output_bytes in [40_000, 300_000, 2 << 20] {
            for count in [1, 2, 5, 16] {
                let folder = TempDir::new().unwrap();
                let mut extractor = Extractor::new().threads(threads(count));
                extractor.splitting = StreamSplitting::even_tiny_streams(piece_output_bytes);
                extractor.verify(&archive).unwrap();
                extractor.extract(&archive, folder.path()).unwrap();
                assert!(read_folder(folder.path()) == files, "{count} threads");
            }
        }
    }
}

#[test]
fn damage_in_a_split_stream_gives_an_error_or_the_right_content() {
    let files = &files_with_one_stream_of_every_kind()[1];
    let intact = packed_by_the_zip_crate(files);
    for step in 0..60 {
        let mut damaged = intact.clone();
        let position = 100 + step * (intact.len() - 400) / 60;
        damaged[position] ^= 1 << (step % 8);
        let Ok(archive) = Archive::from_bytes(damaged) else {
            continue;
        };
        let folder = TempDir::new().unwrap();
        let mut extractor = Extractor::new().threads(threads(1 + step % 7));
        extractor.splitting = StreamSplitting::even_tiny_streams(100_000);
        match extractor.extract(&archive, folder.path()) {
            Ok(_) => assert!(read_folder(folder.path()) == *files),
            Err(_) => assert!(!folder.path().join("large").exists()),
        }
    }
}

#[test]
fn cancelling_stops_a_split_stream() {
    let files = &files_with_one_stream_of_every_kind()[0];
    let archive = Archive::from_bytes(packed_by_the_zip_crate(files)).unwrap();
    for count in [1, 2, 16] {
        let folder = TempDir::new().unwrap();
        let token = CancelToken::new();
        let mut extractor = Extractor::new()
            .threads(threads(count))
            .cancel_with(&token)
            .on_progress(|_| token.cancel());
        extractor.splitting = StreamSplitting::even_tiny_streams(100_000);
        let outcome = extractor.extract(&archive, folder.path());
        assert!(matches!(outcome, Err(Error::Cancelled)));
        assert!(!folder.path().join("large").exists());
    }
}

fn one_file_large_enough_to_be_written_in_order() -> Files {
    let mut content = repetitive_text(MIB + 1).repeat(66);
    for (index, block) in content.chunks_mut(MIB).enumerate() {
        block[0] = index as u8;
    }
    Files::from([("large".to_owned(), content)])
}

fn stored_by_the_zip_crate(files: &Files) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, content) in files {
        writer.start_file(name.as_str(), options).unwrap();
        writer.write_all(content).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

#[test]
fn files_written_in_order_extract_completely_with_any_thread_count() {
    let files = one_file_large_enough_to_be_written_in_order();
    for archive in [
        packed_by_us(&files, Level::default()),
        stored_by_the_zip_crate(&files),
    ] {
        let archive = Archive::from_bytes(&archive).unwrap();
        for count in [1, 2, 16] {
            let folder = TempDir::new().unwrap();
            let extractor = Extractor::new().threads(threads(count));
            extractor.extract(&archive, folder.path()).unwrap();
            assert!(read_folder(folder.path()) == files, "{count} threads");
        }
        Extractor::new().verify(&archive).unwrap();
    }
}

#[test]
fn damage_in_a_file_written_in_order_ends_with_an_error_and_no_file() {
    let files = one_file_large_enough_to_be_written_in_order();
    let intact = packed_by_us(&files, Level::default());
    for position in [100, intact.len() / 2] {
        let mut damaged = intact.clone();
        damaged[position] ^= 0x55;
        let archive = Archive::from_bytes(&damaged).unwrap();
        for count in [1, 2, 16] {
            let folder = TempDir::new().unwrap();
            let extractor = Extractor::new().threads(threads(count));
            let outcome = extractor.extract(&archive, folder.path());
            assert!(matches!(outcome, Err(Error::DamagedContent { .. })));
            assert!(read_folder(folder.path()).is_empty());
        }
    }
}

#[test]
fn cancelling_stops_while_a_file_is_written_in_order() {
    let files = one_file_large_enough_to_be_written_in_order();
    let archive = packed_by_us(&files, Level::default());
    let archive = Archive::from_bytes(&archive).unwrap();
    for count in [1, 2, 16] {
        let folder = TempDir::new().unwrap();
        let token = CancelToken::new();
        let extractor = Extractor::new()
            .threads(threads(count))
            .cancel_with(&token)
            .on_progress(|_| token.cancel());
        let outcome = extractor.extract(&archive, folder.path());
        assert!(matches!(outcome, Err(Error::Cancelled)));
        assert!(read_folder(folder.path()).is_empty());
    }
}

#[test]
fn only_a_single_very_large_file_is_written_in_order() {
    let one = one_file_large_enough_to_be_written_in_order();
    let mut with_medium_file = one.clone();
    with_medium_file.insert("medium".to_owned(), repetitive_text(3 * MIB));
    let mut two = one.clone();
    two.insert("other".to_owned(), one["large"].clone());
    for (files, name) in [
        (&one, Some("large")),
        (&with_medium_file, Some("large")),
        (&two, None),
    ] {
        let archive = Archive::from_bytes(stored_by_the_zip_crate(files)).unwrap();
        let selection = Selection::of(&archive, &NameFilter::default()).unwrap();
        let plan = Plan::for_files(&archive, &selection.files, &StreamSplitting::default(), 4);
        let in_order = plan.file_written_in_order.map(|large_file| {
            selection.files[plan.large_files[large_file].file]
                .entry
                .name()
        });
        assert_eq!(in_order, name.filter(|_| cfg!(windows)));
    }
}

#[test]
fn only_the_selected_entries_are_extracted() {
    let files: Files = ["readme.txt", "src/readme.txt", "docs/a/one", "docs/two"]
        .map(|name| (name.to_owned(), name.as_bytes().to_vec()))
        .into();
    let archive = Archive::from_bytes(packed_by_us(&files, Level::default())).unwrap();
    let folder = TempDir::new().unwrap();
    Extractor::new()
        .only(["readme.txt", "docs/a"])
        .extract(&archive, folder.path())
        .unwrap();
    let extracted = read_folder(folder.path());
    assert!(extracted.keys().eq(["docs/a/one", "readme.txt"]));
}

#[test]
fn an_existing_file_is_found_before_anything_is_written() {
    let files: Files = ["a/one", "a/two", "b/three"]
        .map(|name| (name.to_owned(), Vec::new()))
        .into();
    let archive = Archive::from_bytes(packed_by_us(&files, Level::default())).unwrap();
    let folder = TempDir::new().unwrap();
    let extractor = Extractor::new();
    let first_existing = || extractor.first_existing(&archive, folder.path()).unwrap();
    assert_eq!(first_existing(), None);
    let existing = folder.path().join("b").join("three");
    fs::create_dir(folder.path().join("b")).unwrap();
    assert_eq!(first_existing(), None);
    fs::write(&existing, "mine").unwrap();
    assert_eq!(first_existing(), Some(existing.clone()));
    let unrelated = Extractor::new().only(["a"]);
    let found = unrelated.first_existing(&archive, folder.path()).unwrap();
    assert_eq!(found, None);
    assert_eq!(fs::read(&existing).unwrap(), b"mine");
}

fn archive_renaming(files: &[(&str, &str)], old: &str, new: &str) -> Archive<'static> {
    assert_eq!(old.len(), new.len());
    let files = files
        .iter()
        .map(|&(name, content)| (name.to_owned(), content.into()))
        .collect();
    let mut bytes = packed_by_the_zip_crate(&files);
    for start in 0..bytes.len() - old.len() {
        if bytes[start..].starts_with(old.as_bytes()) {
            bytes[start..start + old.len()].copy_from_slice(new.as_bytes());
        }
    }
    Archive::from_bytes(bytes).unwrap()
}

fn extract_into_new_folder(archive: &Archive<'_>) -> (ExtractSummary, Files) {
    let folder = TempDir::new().unwrap();
    let summary = Extractor::new().extract(archive, folder.path()).unwrap();
    (summary, read_folder(folder.path()))
}

#[test]
fn files_with_the_same_name_are_all_kept() {
    let files = [
        ("in/one.txt", "1"),
        ("in/two (2).txt", "2"),
        ("in/two.txt", "3"),
    ];
    let archive = archive_renaming(&files, "in/one.txt", "in/two.txt");
    let (summary, extracted) = extract_into_new_folder(&archive);
    assert_eq!(summary.files, 3);
    assert_eq!(summary.warnings.len(), 1);
    assert_eq!(extracted["in/two.txt"], b"1");
    assert_eq!(extracted["in/two (2).txt"], b"2");
    assert_eq!(extracted["in/two (3).txt"], b"3");
}

#[test]
fn a_file_named_like_a_folder_is_kept_beside_it() {
    let files = [("abc", "file"), ("xyz/inside", "content")];
    let archive = archive_renaming(&files, "abc", "xyz");
    let (summary, extracted) = extract_into_new_folder(&archive);
    assert_eq!(summary.warnings.len(), 1);
    assert_eq!(extracted["xyz (2)"], b"file");
    assert_eq!(extracted["xyz/inside"], b"content");
}

#[test]
fn renamed_files_are_found_when_they_already_exist() {
    let archive = archive_renaming(&[("abc", "1"), ("xyz", "2")], "abc", "xyz");
    let folder = TempDir::new().unwrap();
    let extractor = Extractor::new();
    assert_eq!(
        extractor.first_existing(&archive, folder.path()).unwrap(),
        None
    );
    fs::write(folder.path().join("xyz (2)"), "mine").unwrap();
    assert_eq!(
        extractor.first_existing(&archive, folder.path()).unwrap(),
        Some(folder.path().join("xyz (2)"))
    );
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn names_that_differ_only_in_case_are_all_kept() {
    let files = Files::from([
        ("README".to_owned(), b"1".to_vec()),
        ("readme".to_owned(), b"2".to_vec()),
        ("Doc".to_owned(), b"3".to_vec()),
        ("doc/x".to_owned(), b"4".to_vec()),
    ]);
    let archive = Archive::from_bytes(packed_by_us(&files, Level::default())).unwrap();
    let (summary, extracted) = extract_into_new_folder(&archive);
    assert_eq!((summary.files, extracted.len()), (4, 4));
    assert_eq!(extracted["readme (2)"], b"2");
    assert_eq!(extracted["Doc (2)"], b"3");
}

#[cfg(windows)]
#[test]
fn names_made_equal_by_windows_rules_are_all_kept() {
    let files = Files::from([
        ("a?".to_owned(), b"1".to_vec()),
        ("a_".to_owned(), b"2".to_vec()),
    ]);
    let archive = Archive::from_bytes(packed_by_the_zip_crate(&files)).unwrap();
    let (_, extracted) = extract_into_new_folder(&archive);
    assert_eq!(extracted["a_"], b"1");
    assert_eq!(extracted["a_ (2)"], b"2");
}
