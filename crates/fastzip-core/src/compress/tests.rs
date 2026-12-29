use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Read, Seek};
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicU64, Ordering};

use tempfile::TempDir;

use super::*;
use crate::codec::contract::{random_bytes, repetitive_text};

type Files = BTreeMap<String, Vec<u8>>;

const MIB: usize = 1 << 20;

fn varied_files() -> Files {
    let mut half_random = repetitive_text(3 * MIB);
    half_random.extend(random_bytes(3 * MIB));
    let mut files: Files = [
        ("empty.txt", Vec::new()),
        ("one byte", vec![b'x']),
        ("exactly one block", repetitive_text(MIB)),
        ("one byte over a block", repetitive_text(MIB + 1)),
        ("exactly three blocks", repetitive_text(3 * MIB)),
        ("random small", random_bytes(1000)),
        ("random large", random_bytes(5 * MIB + 17)),
        ("half random", half_random),
        ("folder/ünïcode.txt", b"hello".to_vec()),
    ]
    .into_iter()
    .map(|(name, content)| (name.to_owned(), content))
    .collect();
    for index in 0..300 {
        files.insert(format!("many/{index:03}.txt"), repetitive_text(index * 37));
    }
    files
}

fn write_files(files: &Files) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for (name, content) in files {
        let path = folder.path().join("input").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
    folder
}

fn read_with_the_zip_crate(archive: impl Read + Seek) -> Files {
    let mut archive = zip::ZipArchive::new(archive).unwrap();
    (0..archive.len())
        .filter_map(|index| {
            let mut entry = archive.by_index(index).unwrap();
            let mut content = Vec::new();
            entry.read_to_end(&mut content).unwrap();
            entry
                .is_file()
                .then(|| (entry.name().unwrap().into_owned(), content))
        })
        .collect()
}

fn threads(count: usize) -> Threads {
    Threads::Exactly(NonZeroUsize::new(count).unwrap())
}

fn inputs_from(files: &Files) -> Vec<Input<'_>> {
    files
        .iter()
        .map(|(name, content)| Input::memory(name.as_str(), content.as_slice()))
        .collect()
}

#[test]
fn folders_are_readable_by_another_library_at_every_level() {
    let files = varied_files();
    let folder = write_files(&files);
    let expected: Files = files
        .into_iter()
        .map(|(name, content)| (format!("input/{name}"), content))
        .collect();
    for level in 0..=9 {
        let archive = folder.path().join(format!("{level}.zip"));
        let summary = Compressor::new()
            .level(Level::new(level).unwrap())
            .compress([folder.path().join("input")], &archive)
            .unwrap();
        assert!(read_with_the_zip_crate(fs::File::open(&archive).unwrap()) == expected);
        assert_eq!(summary.files, expected.len() as u64);
        assert_eq!(summary.directories, 3);
        assert_eq!(summary.archive_bytes, fs::metadata(&archive).unwrap().len());
    }
}

#[test]
fn plain_writers_get_a_readable_archive_without_seeking() {
    let files = varied_files();
    let (summary, archive) = Compressor::new()
        .compress_to_writer(inputs_from(&files), Vec::new())
        .unwrap();
    assert_eq!(summary.archive_bytes, archive.len() as u64);
    assert!(read_with_the_zip_crate(Cursor::new(archive)) == files);
}

#[test]
fn the_archive_does_not_depend_on_thread_count_or_memory() {
    let folder = write_files(&varied_files());
    let archive_with = |thread_count, memory| {
        let archive = folder.path().join("out.zip");
        Compressor::new()
            .threads(threads(thread_count))
            .memory_limit_bytes(memory)
            .existing_files(ExistingFiles::Overwrite)
            .compress([folder.path().join("input")], &archive)
            .unwrap();
        fs::read(archive).unwrap()
    };
    let expected = archive_with(1, u64::MAX);
    assert!(archive_with(16, u64::MAX) == expected);
    assert!(archive_with(16, 0) == expected);
    assert!(archive_with(3, 8 << 20) == expected);
}

#[test]
fn a_failed_run_leaves_no_files_behind() {
    let folder = write_files(&varied_files());
    let output = tempfile::tempdir().unwrap();
    let archive = output.path().join("out.zip");
    let cancel = CancelToken::new();
    let result = Compressor::new()
        .cancel_with(&cancel)
        .on_progress(|_| cancel.cancel())
        .compress([folder.path().join("input")], &archive);
    assert!(matches!(result, Err(Error::Cancelled)));
    assert_eq!(fs::read_dir(output.path()).unwrap().count(), 0);
}

#[test]
fn existing_archives_are_kept_unless_overwriting_is_requested() {
    let folder = tempfile::tempdir().unwrap();
    let archive = folder.path().join("out.zip");
    fs::write(&archive, "precious").unwrap();
    let run = |existing| {
        Compressor::new()
            .existing_files(existing)
            .compress([Input::memory("a", &b"b"[..])], &archive)
    };
    assert!(matches!(
        run(ExistingFiles::Fail),
        Err(Error::AlreadyExists(_))
    ));
    assert!(run(ExistingFiles::Skip).unwrap().skipped_existing_archive);
    assert_eq!(fs::read(&archive).unwrap(), b"precious");
    run(ExistingFiles::Overwrite).unwrap();
    assert_eq!(
        read_with_the_zip_crate(fs::File::open(&archive).unwrap()).len(),
        1
    );
}

#[test]
fn the_old_archive_is_not_packed_into_the_new_one() {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("file"), "content").unwrap();
    let archive = folder.path().join("out.zip");
    fs::write(&archive, "old").unwrap();
    let summary = Compressor::new()
        .existing_files(ExistingFiles::Overwrite)
        .compress([folder.path()], &archive)
        .unwrap();
    assert_eq!(summary.files, 1);
    assert!(matches!(
        summary.warnings[..],
        [Warning::SkippedArchiveItself(_)]
    ));
}

#[test]
fn duplicate_and_unsafe_names_are_refused() {
    let compress_names = |names: &[&'static str]| {
        let inputs: Vec<_> = names
            .iter()
            .map(|&name| Input::memory(name, &b""[..]))
            .collect();
        Compressor::new()
            .compress_to_writer(inputs, Vec::new())
            .map(drop)
    };
    assert!(matches!(
        compress_names(&["a", "a"]),
        Err(Error::DuplicateName(_))
    ));
    assert!(matches!(
        compress_names(&["../a"]),
        Err(Error::UnsupportedName(_))
    ));
    assert!(matches!(compress_names(&[]), Err(Error::NothingToCompress)));
}

#[test]
fn missing_inputs_name_the_path() {
    let error = Compressor::new()
        .compress_to_writer(["does/not/exist"], Vec::new())
        .map(drop)
        .unwrap_err();
    assert!(error.to_string().contains("exist"), "{error}");
}

#[test]
fn progress_adds_up_to_the_total() {
    let files = varied_files();
    let (total, highest) = (AtomicU64::new(0), AtomicU64::new(0));
    Compressor::new()
        .on_progress(|event| match event {
            Event::Started { total_bytes } => total.store(total_bytes, Ordering::Relaxed),
            Event::Advanced { done_bytes, .. } => {
                highest.fetch_max(done_bytes, Ordering::Relaxed);
            }
        })
        .compress_to_writer(inputs_from(&files), Vec::new())
        .unwrap();
    assert_eq!(total.into_inner(), highest.into_inner());
}

#[test]
fn filters_choose_what_is_packed() {
    let files: Files = ["keep.txt", "keep/a.txt", "target/b.txt", "keep/c.log"]
        .into_iter()
        .map(|name| (name.to_owned(), b"x".to_vec()))
        .collect();
    let folder = write_files(&files);
    let archive = folder.path().join("out.zip");
    Compressor::new()
        .include("*.txt")
        .exclude("target")
        .compress([folder.path().join("input")], &archive)
        .unwrap();
    let packed = read_with_the_zip_crate(fs::File::open(&archive).unwrap());
    let names: Vec<_> = packed.keys().map(String::as_str).collect();
    assert_eq!(names, ["input/keep.txt", "input/keep/a.txt"]);
}

#[test]
fn cancelling_stops_while_input_folders_are_still_being_listed() {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("file"), "content").unwrap();
    let cancel = CancelToken::new();
    cancel.cancel();
    let has_started = std::sync::atomic::AtomicBool::new(false);
    let result = Compressor::new()
        .cancel_with(&cancel)
        .on_progress(|_| has_started.store(true, std::sync::atomic::Ordering::Relaxed))
        .compress_to_writer([folder.path().to_path_buf()], Vec::new());
    assert!(matches!(result, Err(Error::Cancelled)));
    assert!(!has_started.into_inner());
}
