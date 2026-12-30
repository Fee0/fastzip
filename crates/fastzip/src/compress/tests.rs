use std::fs;
use std::io::{Cursor, Read, Seek};
use std::sync::atomic::{AtomicU64, Ordering};

use tempfile::TempDir;

use super::*;
use crate::Archive;
use crate::test_support::{
    Files, MIB, inputs_from, named_files, random_bytes, repetitive_text, threads,
};

fn varied_files() -> Files {
    let mut half_random = repetitive_text(3 * MIB);
    half_random.extend(random_bytes(3 * MIB));
    let mut files = named_files([
        ("empty.txt", Vec::new()),
        ("one byte", vec![b'x']),
        ("exactly one block", repetitive_text(MIB)),
        ("one byte over a block", repetitive_text(MIB + 1)),
        ("exactly three blocks", repetitive_text(3 * MIB)),
        ("random small", random_bytes(1000)),
        ("random large", random_bytes(5 * MIB + 17)),
        ("half random", half_random),
        ("folder/ünïcode.txt", b"hello".to_vec()),
    ]);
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
    let _brings_listed_folder_times_up_to_date = archive_with(1, u64::MAX);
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

struct FullAfter(usize);

impl Write for FullAfter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.0 == 0 {
            return Err(std::io::ErrorKind::StorageFull.into());
        }
        let len = bytes.len().min(self.0);
        self.0 -= len;
        Ok(len)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_full_output_ends_with_an_error_and_never_hangs() {
    let files = varied_files();
    for count in [1, 2, 16] {
        for space in [0, 100, 70_000, 5 * MIB] {
            let outcome = Compressor::new()
                .threads(threads(count))
                .compress_to_writer(inputs_from(&files), FullAfter(space));
            assert!(matches!(outcome, Err(Error::Output(_))), "{space}");
        }
    }
}

#[test]
fn cancelling_stops_already_while_listing_folders() {
    let folder = write_files(&varied_files());
    let token = CancelToken::new();
    token.cancel();
    let inputs = [Input::from(folder.path())];
    let scan = Scan::of(inputs, None, &NameFilter::default(), &token, 1);
    assert!(matches!(scan.err(), Some(Error::Cancelled)));
}

#[test]
fn files_that_are_still_open_or_have_a_second_name_are_packed_completely() {
    let folder = TempDir::new().unwrap();
    let inputs = folder.path().join("inputs");
    fs::create_dir(&inputs).unwrap();
    let mut expected = Files::new();
    let mut still_open = Vec::new();
    for (listed_size, size) in [
        (100, 5000),
        (100, 3 * MIB),
        (2 * MIB, 4 * MIB),
        (3 * MIB, MIB),
    ] {
        let content = repetitive_text(size);
        let open_name = format!("open {size}");
        let mut open = fs::File::create(inputs.join(&open_name)).unwrap();
        open.write_all(&content).unwrap();
        still_open.push(open);
        expected.insert(format!("inputs/{open_name}"), content.clone());

        let original = folder.path().join(format!("original {size}"));
        let linked_name = format!("linked {size}");
        fs::write(&original, repetitive_text(listed_size)).unwrap();
        fs::hard_link(&original, inputs.join(&linked_name)).unwrap();
        fs::write(&original, &content).unwrap();
        expected.insert(format!("inputs/{linked_name}"), content);
    }
    for level in [Level::STORE, Level::default()] {
        let (_, bytes) = Compressor::new()
            .level(level)
            .compress_to_writer([inputs.as_path()], Vec::new())
            .unwrap();
        let archive = Archive::from_bytes(bytes).unwrap();
        archive.verify().unwrap();
        for (name, content) in &expected {
            assert!(archive.read(name).unwrap() == *content, "{name}");
        }
    }
}

#[test]
fn links_that_leave_the_archive_are_recognised() {
    let name = crate::format::EntryName::from_user("a/b/link").unwrap();
    for target in ["/usr/bin", "../../../x", "../../../a", "x/../../../../y"] {
        assert!(name.is_left_by_link_to(target), "{target}");
    }
    for target in ["x", "../x", "../../x", "./x/../y"] {
        assert!(!name.is_left_by_link_to(target), "{target}");
    }
}

#[test]
fn a_file_replaced_while_it_is_packed_never_becomes_a_mix() {
    for count in [1, 4] {
        let folder = TempDir::new().unwrap();
        let (large, replacement) = (folder.path().join("large"), folder.path().join("new"));
        fs::write(&large, vec![b'A'; 8 * MIB]).unwrap();
        fs::write(&replacement, vec![b'B'; 8 * MIB]).unwrap();
        let replace_once = std::sync::Once::new();
        let (_, bytes) = Compressor::new()
            .threads(threads(count))
            .on_progress(|event| {
                if let Event::Advanced { .. } = event {
                    replace_once.call_once(|| fs::rename(&replacement, &large).unwrap());
                }
            })
            .compress_to_writer([large.as_path()], Vec::new())
            .unwrap();
        let content = Archive::from_bytes(bytes).unwrap().read("large").unwrap();
        assert!(content == vec![b'A'; 8 * MIB]);
    }
}

#[test]
fn size_and_time_of_files_with_a_second_name_are_the_current_ones() {
    let folder = TempDir::new().unwrap();
    let inputs = folder.path().join("inputs");
    fs::create_dir(&inputs).unwrap();
    let old_time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    for (name, old, new) in [
        ("same length", "old", "new"),
        ("longer", "old", "much longer"),
    ] {
        let original = folder.path().join(name);
        fs::write(&original, old).unwrap();
        let options = fs::File::options().write(true).open(&original).unwrap();
        options.set_modified(old_time).unwrap();
        drop(options);
        fs::hard_link(&original, inputs.join(name)).unwrap();
        fs::write(&original, new).unwrap();
    }
    let (summary, bytes) = Compressor::new()
        .compress_to_writer([inputs.as_path()], Vec::new())
        .unwrap();
    assert_eq!(summary.input_bytes, 3 + 11);
    let archive = Archive::from_bytes(bytes).unwrap();
    for name in ["inputs/same length", "inputs/longer"] {
        assert!(archive.entry(name).unwrap().modified().unwrap() > old_time);
    }
}

#[test]
fn deeply_nested_folders_need_no_deep_stack() {
    const LONGEST_PATH_ON_MACOS: usize = 1024;
    const DEPTH: usize = if cfg!(target_os = "macos") {
        LONGEST_PATH_ON_MACOS * 2 / 5
    } else {
        1000
    };
    const SMALL_STACK_BYTES: usize = 256 << 10;
    let folder = TempDir::new().unwrap();
    let input = folder.path().join("a");
    let mut deepest = input.clone();
    deepest.extend(std::iter::repeat_n("a", DEPTH - 1));
    fs::create_dir_all(&deepest).unwrap();
    let pack = move || Compressor::new().compress_to_writer([input], Vec::new());
    let packing = std::thread::Builder::new()
        .stack_size(SMALL_STACK_BYTES)
        .spawn(pack)
        .unwrap();
    let (summary, _) = packing.join().unwrap().unwrap();
    assert_eq!(summary.directories, DEPTH as u64);
}

#[test]
fn nested_folders_are_found_in_the_same_order_by_any_number_of_threads() {
    let folder = TempDir::new().unwrap();
    for (outer, inner) in (0..12).flat_map(|outer| (0..12).map(move |inner| (outer, inner))) {
        let nested = folder.path().join(format!("{outer}/{inner}/deep"));
        fs::create_dir_all(&nested).unwrap();
        fs::write(nested.join("file"), "content").unwrap();
        fs::write(nested.with_file_name("beside"), "content").unwrap();
    }
    let names_found_by = |threads| {
        let inputs = [Input::renamed(folder.path(), "root")];
        let filter = NameFilter::default();
        let scan = Scan::of(inputs, None, &filter, &CancelToken::new(), threads).unwrap();
        let names = scan.entries.iter().map(|entry| &entry.description.name);
        names.cloned().collect::<Vec<_>>()
    };
    let alone = names_found_by(1);
    assert_eq!(alone.len(), 1 + 12 + 12 * 12 * 4);
    for threads in [2, 16] {
        assert_eq!(names_found_by(threads), alone);
    }
}

#[test]
fn all_blocks_of_a_large_file_share_one_opened_file() {
    let content = vec![0; 3 * MIB];
    let entries = Scan::of(
        [Input::memory("large", content)],
        None,
        &NameFilter::default(),
        &CancelToken::new(),
        1,
    );
    let plan = Plan::for_entries(&entries.unwrap().entries);
    let folder = TempDir::new().unwrap();
    let path = folder.path().join("file");
    fs::write(&path, "content").unwrap();
    let opened = std::cell::Cell::new(0);
    let open = || {
        opened.set(opened.get() + 1);
        Ok(fs::File::open(&path).unwrap())
    };
    let files: Vec<_> = (0..3)
        .map(|_| plan.large_files[0].file_for_one_block(open).unwrap())
        .collect();
    assert_eq!(opened.get(), 1);
    assert!(std::sync::Arc::ptr_eq(&files[0], &files[2]));
}

#[test]
fn an_archive_in_a_missing_folder_names_that_folder() {
    let folder = TempDir::new().unwrap();
    let input = folder.path().join("input");
    fs::write(&input, "content").unwrap();
    let missing = folder.path().join("missing");
    let outcome = Compressor::new().compress([&input], missing.join("a.zip"));
    assert!(matches!(outcome, Err(Error::NoSuchFolder(path)) if path == missing));
    let outcome = Compressor::new().compress([&input], input.join("a.zip"));
    assert!(matches!(outcome, Err(Error::NotAFolder(path)) if path == input));
}

#[cfg(unix)]
#[test]
fn a_folder_that_refuses_new_files_is_reported_without_the_temporary_name() {
    use std::os::unix::fs::PermissionsExt;

    let folder = TempDir::new().unwrap();
    let locked = folder.path().join("locked");
    fs::create_dir(&locked).unwrap();
    fs::set_permissions(&locked, PermissionsExt::from_mode(0o555)).unwrap();
    let is_root = fs::write(locked.join("probe"), "").is_ok();
    let outcome =
        Compressor::new().compress([Input::memory("a", b"a".as_slice())], locked.join("a.zip"));
    if !is_root {
        let message = outcome.unwrap_err().to_string();
        assert!(message.contains("a.zip"), "{message}");
        assert!(!message.contains(".fastzip-"), "{message}");
    }
}
