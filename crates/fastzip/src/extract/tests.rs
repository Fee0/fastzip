use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use tempfile::TempDir;
use zip::write::SimpleFileOptions;

use super::large_write::{FinishedBlock, IsPiece};
use super::split_worker::write_confirmed;
use super::*;
use crate::checksum::Crc32;
use crate::test_support::{
    Files, MIB, inputs_from, named_files, random_bytes, repetitive_text, threads,
    words_in_random_order,
};
use crate::{Compressor, EntryKind, FormatError, Level};

fn varied_files() -> Files {
    let mut files = named_files([
        ("empty.txt", Vec::new()),
        ("exactly one block", repetitive_text(MIB)),
        ("one byte over a block", repetitive_text(MIB + 1)),
        ("text", repetitive_text(7 * MIB + 3)),
        ("random", random_bytes(3 * MIB + 5)),
        ("deep/er/ünïcode.txt", b"hello".to_vec()),
    ]);
    for index in 0..200 {
        files.insert(format!("many/{index:03}.txt"), repetitive_text(index * 37));
    }
    files
}

fn packed_by_us(files: &Files, level: Level) -> Vec<u8> {
    let compressor = Compressor::new().level(level);
    let packed = compressor.compress_to_writer(inputs_from(files), Vec::new());
    packed.unwrap().1
}

fn packed_by_the_zip_crate(files: &Files) -> Vec<u8> {
    packed_by_the_zip_crate_with(SimpleFileOptions::default(), files)
}

fn packed_by_the_zip_crate_with(options: SimpleFileOptions, files: &Files) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    for (name, content) in files {
        writer.start_file(name.as_str(), options).unwrap();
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

fn extract_twice(existing: ExistingFiles) -> (Result<ExtractSummary>, Files, TempDir) {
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
    let archive = Archive::from_bytes(bytes).unwrap();
    let error = Extractor::new()
        .extract(&archive, folder.path())
        .unwrap_err();
    assert!(matches!(error, Error::UnsafePath(_)));
    assert_eq!(read_folder(folder.path()), Files::new());
    assert_eq!(archive.verify().unwrap().files, 2);
}

fn archive_with_symlink(name: &str, target: &str, other_file: &str) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    writer.add_symlink(name, target, options).unwrap();
    writer.start_file(other_file, options).unwrap();
    writer.write_all(b"content").unwrap();
    writer.finish().unwrap().into_inner()
}

fn extract_into(folder: &Path, bytes: Vec<u8>, existing: ExistingFiles) -> Result<ExtractSummary> {
    Extractor::new()
        .existing_files(existing)
        .extract(&Archive::from_bytes(bytes)?, folder)
}

#[test]
fn symlinks_that_lead_out_of_the_target_folder_are_skipped_with_a_warning() {
    for target in ["../outside", "/etc", "a/../../outside"] {
        let bytes = archive_with_symlink("link", target, "zz file");
        let archive = Archive::from_bytes(bytes).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let expected = [Warning::SkippedUnsafeSymlink {
            name: "link".to_owned(),
            target: target.to_owned(),
        }];
        let summary = Extractor::new().extract(&archive, folder.path()).unwrap();
        assert_eq!(summary.warnings, expected);
        assert_eq!(summary.symlinks, 0);
        assert_eq!(archive.verify().unwrap().warnings, expected);
        assert_eq!(fs::read(folder.path().join("zz file")).unwrap(), b"content");
        assert!(folder.path().join("link").symlink_metadata().is_err());
    }
}

#[test]
fn a_symlink_that_is_also_a_folder_is_refused() {
    let bytes = archive_with_symlink("link", "folder", "link/file");
    let folder = tempfile::tempdir().unwrap();
    let result = extract_into(folder.path(), bytes, ExistingFiles::Fail);
    assert!(matches!(result, Err(Error::UnsafePath(_))));
}

fn can_create_symlinks(folder: &Path) -> bool {
    let bytes = archive_with_symlink("probe", "target", "target");
    let summary = extract_into(&folder.join("probe"), bytes, ExistingFiles::Fail).unwrap();
    summary.symlinks == 1
}

#[test]
fn several_archives_cannot_climb_out_of_the_target_folder_through_links() {
    let outer = tempfile::tempdir().unwrap();
    if !can_create_symlinks(outer.path()) {
        return;
    }
    let target = outer.path().join("target");
    fs::create_dir(outer.path().join("outside")).unwrap();
    let first = archive_with_symlink("deep/er/up", "../..", "some file");
    extract_into(&target, first, ExistingFiles::Fail).unwrap();
    let second = archive_with_symlink("deep/er/up/link", "../outside", "other file");
    let result = extract_into(&target, second, ExistingFiles::Fail);
    assert!(matches!(result, Err(Error::UnsafePath(_))));
    assert!(!target.join("other file").exists());
    assert!(target.join("link").symlink_metadata().is_err());
}

#[test]
fn overwriting_with_a_link_that_cannot_be_created_keeps_the_existing_file() {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("link"), "precious").unwrap();
    let bytes = archive_with_symlink("link", &"x".repeat(60_000), "file");
    let summary = extract_into(folder.path(), bytes, ExistingFiles::Overwrite).unwrap();
    assert!(matches!(
        summary.warnings[..],
        [Warning::SymlinkNotCreated(_)]
    ));
    assert_eq!(fs::read(folder.path().join("link")).unwrap(), b"precious");
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 2);
}

#[test]
fn links_to_files_and_folders_can_be_overwritten() {
    let folder = tempfile::tempdir().unwrap();
    if !can_create_symlinks(folder.path()) {
        return;
    }
    for (target, other_file) in [("folder", "folder/file"), ("file", "file")] {
        for _ in 0..2 {
            let bytes = archive_with_symlink("link", target, other_file);
            let summary = extract_into(folder.path(), bytes, ExistingFiles::Overwrite).unwrap();
            assert_eq!(summary.symlinks, 1);
        }
    }
    assert_eq!(fs::read(folder.path().join("link")).unwrap(), b"content");
}

#[test]
fn very_long_paths_can_be_compressed_to_and_overwritten() {
    let folder = tempfile::tempdir().unwrap();
    let deep = folder.path().join("a".repeat(120)).join("b".repeat(120));
    fs::create_dir_all(&deep).unwrap();
    let files = named_files([("file", b"content".to_vec())]);
    let archive = deep.join("archive.zip");
    for _ in 0..2 {
        Compressor::new()
            .existing_files(ExistingFiles::Overwrite)
            .compress(inputs_from(&files), &archive)
            .unwrap();
        Extractor::new()
            .existing_files(ExistingFiles::Overwrite)
            .extract(&Archive::open(&archive).unwrap(), deep.join("out"))
            .unwrap();
    }
    assert!(read_folder(&deep.join("out")) == files);
}

#[cfg(unix)]
#[test]
fn folder_permissions_are_never_made_wider_than_they_are() {
    use std::os::unix::fs::PermissionsExt;
    let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    for (name, mode) in [("private", 0o777), ("strict", 0o500)] {
        let options = SimpleFileOptions::default().unix_permissions(mode);
        writer.add_directory(name, options).unwrap();
    }
    let bytes = writer.finish().unwrap().into_inner();
    let folder = tempfile::tempdir().unwrap();
    let private = folder.path().join("private");
    fs::create_dir(&private).unwrap();
    fs::set_permissions(&private, fs::Permissions::from_mode(0o700)).unwrap();
    extract_into(folder.path(), bytes, ExistingFiles::Overwrite).unwrap();
    let mode = |name: &str| {
        let metadata = fs::metadata(folder.path().join(name)).unwrap();
        metadata.permissions().mode() & 0o777
    };
    assert_eq!((mode("private"), mode("strict")), (0o700, 0o500));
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
    let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    packed_by_the_zip_crate_with(stored, files)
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
        let selection = Selection::of(&archive, &NameFilter::default(), Purpose::Extract).unwrap();
        let plan = Plan::for_files(
            &archive,
            &selection.files,
            &Target::Discard,
            &StreamSplitting::default(),
            4,
        );
        let in_order = plan.file_written_in_order.map(|large_file| {
            selection.files[plan.large_files[large_file].file]
                .entry
                .name()
        });
        assert_eq!(in_order, name.filter(|_| cfg!(windows)));
    }
}

fn empty_file_with_long_compressed_data() -> Vec<u8> {
    const EMPTY_STORED_BLOCK: [u8; 5] = [0, 0, 0, 0xff, 0xff];
    const FINAL_EMPTY_STORED_BLOCK: [u8; 5] = [1, 0, 0, 0xff, 0xff];
    let mut compressed = EMPTY_STORED_BLOCK.repeat(300_000);
    compressed.extend(FINAL_EMPTY_STORED_BLOCK);
    let compressed_len = (compressed.len() as u32).to_le_bytes();
    let version_flags_and_method = [20, 0, 0, 0, 8, 0];
    let time_and_checksum = [0; 8];

    let mut archive = b"PK\x03\x04".to_vec();
    archive.extend(version_flags_and_method);
    archive.extend(time_and_checksum);
    archive.extend(compressed_len);
    archive.extend([0, 0, 0, 0, 1, 0, 0, 0, b'e']);
    archive.extend(compressed);
    let directory_start = archive.len() as u32;
    archive.extend(b"PK\x01\x02");
    archive.extend([20, 0]);
    archive.extend(version_flags_and_method);
    archive.extend(time_and_checksum);
    archive.extend(compressed_len);
    archive.extend([0, 0, 0, 0, 1, 0]);
    archive.extend([0; 16]);
    archive.push(b'e');
    let directory_len = archive.len() as u32 - directory_start;
    archive.extend(b"PK\x05\x06");
    archive.extend([0, 0, 0, 0, 1, 0, 1, 0]);
    archive.extend(directory_len.to_le_bytes());
    archive.extend(directory_start.to_le_bytes());
    archive.extend([0, 0]);
    archive
}

#[test]
fn an_empty_file_is_created_however_long_its_compressed_data_is() {
    let bytes = empty_file_with_long_compressed_data();
    let archive = Archive::from_bytes(bytes).unwrap();
    let folder = TempDir::new().unwrap();
    let summary = Extractor::new().extract(&archive, folder.path()).unwrap();
    assert_eq!(summary.files, 1);
    assert_eq!(archive.verify().unwrap().files, 1);
    assert_eq!(fs::read(folder.path().join("e")).unwrap(), b"");
}

#[test]
fn progress_adds_up_to_the_total_even_with_skipped_files_and_links() {
    let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    writer.add_symlink("link", "small", options).unwrap();
    for (name, content) in [
        ("small", repetitive_text(1000)),
        ("new", repetitive_text(2000)),
        ("large", repetitive_text(3 * MIB)),
    ] {
        writer.start_file(name, options).unwrap();
        writer.write_all(&content).unwrap();
    }
    let archive = Archive::from_bytes(writer.finish().unwrap().into_inner()).unwrap();
    let folder = TempDir::new().unwrap();
    fs::write(folder.path().join("small"), "mine").unwrap();
    fs::write(folder.path().join("large"), "mine").unwrap();
    let (total, highest) = (AtomicU64::new(0), AtomicU64::new(0));
    let summary = Extractor::new()
        .existing_files(ExistingFiles::Skip)
        .on_progress(|event| match event {
            Event::Started { total_bytes } => total.store(total_bytes, Ordering::Relaxed),
            Event::Advanced { done_bytes, .. } => {
                highest.fetch_max(done_bytes, Ordering::Relaxed);
            }
        })
        .extract(&archive, folder.path())
        .unwrap();
    assert_eq!((summary.files, summary.skipped_existing), (1, 2));
    assert_eq!(total.into_inner(), highest.into_inner());
}

#[test]
fn large_files_that_are_skipped_are_not_even_read() {
    let files = Files::from([("large".to_owned(), random_bytes(3 * MIB))]);
    let mut damaged = packed_by_the_zip_crate(&files);
    let middle = damaged.len() / 2;
    damaged[middle] ^= 1;
    let folder = TempDir::new().unwrap();
    fs::write(folder.path().join("large"), "mine").unwrap();
    let summary = Extractor::new()
        .existing_files(ExistingFiles::Skip)
        .extract(&Archive::from_bytes(damaged).unwrap(), folder.path())
        .unwrap();
    assert_eq!(summary.skipped_existing, 1);
}

#[test]
fn a_panic_while_extracting_reaches_the_caller_instead_of_hanging() {
    let split = &files_with_one_stream_of_every_kind()[1];
    let in_order = one_file_large_enough_to_be_written_in_order();
    for archive in [
        packed_by_the_zip_crate(split),
        packed_by_us(&in_order, Level::FASTEST),
    ] {
        let archive = Archive::from_bytes(archive).unwrap();
        let folder = TempDir::new().unwrap();
        let mut extractor = Extractor::new().threads(threads(8)).on_progress(|event| {
            if let Event::Advanced { .. } = event {
                panic!("expected by this test");
            }
        });
        extractor.splitting = StreamSplitting::even_tiny_streams(100_000);
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            extractor.extract(&archive, folder.path())
        }));
        assert!(outcome.is_err());
    }
}

#[test]
fn printing_an_entry_shows_only_that_entry() {
    let archive = Archive::from_bytes(packed_by_us(&varied_files(), Level::default())).unwrap();
    let shown = format!("{:?}", archive.entry("text").unwrap());
    assert!(shown.contains("\"text\"") && !shown.contains("random"));
}

#[test]
fn a_panic_while_filling_in_a_piece_does_not_leave_later_parts_waiting() {
    const PART_LEN: usize = MIB;
    const MORE_PARTS_THAN_MAY_WAIT_IN_MEMORY: usize = 10;
    let files = named_files([("large", words_in_random_order(3 * MIB))]);
    let archive = Archive::from_bytes(packed_by_the_zip_crate(&files)).unwrap();
    let selection = Selection::of(&archive, &NameFilter::default(), Purpose::Extract).unwrap();
    let folder = TempDir::new().unwrap();
    let target = Target::Folder(TargetFolder {
        root: folder.path().to_path_buf(),
        existing: ExistingFiles::Fail,
        timestamps: Timestamps::Ignore,
    });
    let splitting = StreamSplitting::even_tiny_streams(100_000);
    let plan = Plan::for_files(&archive, &selection.files, &target, &splitting, 2);
    assert!(plan.split_stream.is_some());
    let cancel = CancelToken::new();
    let limits = QueueLimits {
        unit_count: 0,
        max_open_units: 1,
        max_running_follow_ups: usize::MAX,
    };
    let progress = Progress::start(None, 0);
    let shared = Shared {
        archive: &archive,
        files: &selection.files,
        plan: &plan,
        target: &target,
        queue: WorkQueue::new(limits, &cancel),
        progress: &progress,
        threads: 2,
        spare_buffers: BufferPool::default(),
        summary: Mutex::default(),
    };
    let part = || FinishedBlock {
        bytes: vec![0; PART_LEN],
        content: 0..PART_LEN,
        checksum: Crc32::default(),
        is_piece: IsPiece::No,
    };
    let (is_filling_in, wait_until_filling_in) = std::sync::mpsc::channel();
    let (is_released, wait_until_released) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        let shared = &shared;
        let first = scope.spawn(move || {
            write_confirmed(shared, 0, PART_LEN, || {
                is_filling_in.send(()).unwrap();
                std::thread::sleep(std::time::Duration::from_millis(50));
                panic!("expected by this test")
            })
        });
        wait_until_filling_in.recv().unwrap();
        scope.spawn(move || {
            for index in 1..MORE_PARTS_THAN_MAY_WAIT_IN_MEMORY {
                write_confirmed(shared, (index * PART_LEN) as u64, PART_LEN, part).unwrap();
            }
            is_released.send(()).unwrap();
        });
        assert!(first.join().is_err());
        let released = wait_until_released.recv_timeout(std::time::Duration::from_secs(20));
        #[expect(
            clippy::disallowed_methods,
            reason = "a hanging thread would keep the scope and the test from ever ending"
        )]
        if released.is_err() {
            std::process::abort();
        }
    });
}

fn entries_for(names: &[&str]) -> Files {
    names
        .iter()
        .map(|&name| (name.to_owned(), name.as_bytes().to_vec()))
        .collect()
}

#[test]
fn only_names_that_are_the_same_file_here_count_as_the_same_path() {
    for pair in [
        ["ΟΔΟΣ", "οδος"],
        ["ΟΔΟΣ", "οδοσ"],
        ["\u{212a}", "k"],
        ["É/a", "é/a"],
        ["\u{e9}", "e\u{301}"],
        ["\u{c9}/a", "e\u{301}/a"],
        ["straße", "STRASSE"],
        ["a", "b"],
    ] {
        let probe = tempfile::tempdir().unwrap();
        for name in pair {
            let path = probe.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, name).unwrap();
        }
        let expected = read_folder(probe.path()).len() as u64;
        let folder = tempfile::tempdir().unwrap();
        let bytes = packed_by_the_zip_crate(&entries_for(&pair));
        let summary = extract_into(folder.path(), bytes, ExistingFiles::Overwrite).unwrap();
        assert_eq!(summary.files, 2, "{pair:?}");
        assert_eq!(summary.warnings.len() as u64, 2 - expected, "{pair:?}");
        assert_eq!(read_folder(folder.path()).len(), 2, "{pair:?}");
    }
}

#[test]
fn a_file_is_not_given_up_for_a_link_that_is_skipped() {
    let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    writer.start_file("one", options).unwrap();
    writer.write_all(b"real").unwrap();
    writer.add_symlink("two", "/etc/passwd", options).unwrap();
    let mut bytes = writer.finish().unwrap().into_inner();
    while let Some(at) = bytes.windows(3).position(|w| w == b"two") {
        bytes[at..at + 3].copy_from_slice(b"one");
    }
    let folder = tempfile::tempdir().unwrap();
    let summary = extract_into(folder.path(), bytes, ExistingFiles::Fail).unwrap();
    assert_eq!((summary.files, summary.warnings.len()), (1, 1));
    assert_eq!(fs::read(folder.path().join("one")).unwrap(), b"real");
}

#[cfg(unix)]
#[test]
fn folder_permissions_do_not_depend_on_the_order_in_the_archive() {
    use std::os::unix::fs::PermissionsExt;
    let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    for (name, mode) in [("p/c", 0o700), ("p", 0o600)] {
        let options = SimpleFileOptions::default().unix_permissions(mode);
        writer.add_directory(name, options).unwrap();
    }
    let bytes = writer.finish().unwrap().into_inner();
    let folder = tempfile::tempdir().unwrap();
    extract_into(folder.path(), bytes, ExistingFiles::Fail).unwrap();
    let parent = folder.path().join("p");
    fs::set_permissions(&parent, fs::Permissions::from_mode(0o700)).unwrap();
    let mode = fs::metadata(parent.join("c")).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
}

#[test]
fn a_different_file_in_between_does_not_hide_a_repeated_path() {
    let names = ["\u{212a}", "k", "K"];
    let probe = tempfile::tempdir().unwrap();
    let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    for name in names {
        fs::write(probe.path().join(name), name).unwrap();
        writer
            .start_file(name, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(name.as_bytes()).unwrap();
    }
    let bytes = writer.finish().unwrap().into_inner();
    let expected = read_folder(probe.path()).len();
    let folder = tempfile::tempdir().unwrap();
    let summary = extract_into(folder.path(), bytes, ExistingFiles::Overwrite).unwrap();
    assert_eq!(summary.files as usize, names.len());
    assert_eq!(summary.warnings.len(), names.len() - expected);
    assert_eq!(read_folder(folder.path()).len(), names.len());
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

#[test]
fn every_damaged_file_is_found() {
    let files = named_files([
        ("a", b"first".to_vec()),
        ("b", b"second".to_vec()),
        ("c", b"third".to_vec()),
        ("large", random_bytes(3 * MIB)),
    ]);
    let mut bytes = packed_by_us(&files, Level::STORE);
    for content in [
        b"first".as_slice(),
        b"third",
        &files["large"][2 * MIB..][..64],
    ] {
        let position = bytes.windows(content.len()).position(|w| w == content);
        bytes[position.unwrap()] ^= 1;
    }
    let archive = Archive::from_bytes(bytes).unwrap();
    let damaged = Extractor::new().damaged_entries(&archive).unwrap();
    let names: Vec<_> = damaged.iter().map(|entry| entry.name()).collect();
    assert_eq!(names, ["a", "c", "large"]);

    let undamaged = Extractor::new().only(["b"]).damaged_entries(&archive);
    assert!(undamaged.unwrap().is_empty());
}

#[test]
fn a_cancelled_search_for_damage_is_not_reported_as_damage() {
    let bytes = packed_by_us(&varied_files(), Level::FASTEST);
    let archive = Archive::from_bytes(bytes).unwrap();
    let cancel = CancelToken::new();
    cancel.cancel();
    let outcome = Extractor::new()
        .cancel_with(&cancel)
        .damaged_entries(&archive);
    assert!(matches!(outcome, Err(Error::Cancelled)));
}

#[test]
fn selecting_a_name_that_is_not_in_the_archive_fails() {
    let bytes = packed_by_us(&varied_files(), Level::STORE);
    let archive = Archive::from_bytes(bytes).unwrap();
    let selected = Extractor::new()
        .only(["deep/er", "text"])
        .selected(&archive);
    assert_eq!(selected.unwrap().len(), 2);
    let missing = Extractor::new().only(["text", "deep/e"]).selected(&archive);
    assert!(matches!(missing, Err(Error::NoSuchEntry(name)) if name == "deep/e"));
}

#[test]
fn a_file_in_the_place_of_a_folder_is_named() {
    let folder = TempDir::new().unwrap();
    let file = folder.path().join("file");
    fs::write(&file, "mine").unwrap();
    let archive = Archive::from_bytes(packed_by_us(&varied_files(), Level::STORE)).unwrap();
    for root in [file.clone(), file.join("below")] {
        let outcome = Extractor::new().extract(&archive, root);
        assert!(matches!(outcome, Err(Error::NotAFolder(path)) if path == file));
    }
}
