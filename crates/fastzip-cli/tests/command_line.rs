use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::Value;
use tempfile::TempDir;

fn fastzip(folder: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fastzip"))
        .args(arguments)
        .current_dir(folder)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn exit_code(output: &Output) -> i32 {
    output.status.code().unwrap()
}

fn succeed(folder: &Path, arguments: &[&str]) -> String {
    let output = fastzip(folder, arguments);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert_eq!(exit_code(&output), 0, "{arguments:?}: {errors}");
    String::from_utf8(output.stdout).unwrap()
}

fn json_lines(output: &Output) -> Vec<Value> {
    let text = std::str::from_utf8(&output.stdout).unwrap();
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn folder_with_photos() -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    let photos = folder.path().join("photos");
    fs::create_dir_all(photos.join("2026")).unwrap();
    fs::write(photos.join("a.txt"), "first".repeat(1000)).unwrap();
    fs::write(photos.join("2026").join("b.log"), "second").unwrap();
    folder
}

#[test]
fn compress_and_extract_choose_matching_default_names() {
    let folder = folder_with_photos();
    let path = folder.path();
    succeed(path, &["compress", "photos"]);
    fs::remove_dir_all(path.join("photos")).unwrap();
    succeed(path, &["extract", "photos.zip"]);
    assert_eq!(fs::read(path.join("photos/2026/b.log")).unwrap(), b"second");
    assert!(!path.join("photos/photos").exists());
}

#[test]
fn an_archive_without_a_shared_folder_gets_a_new_one() {
    let folder = folder_with_photos();
    let path = folder.path();
    succeed(
        path,
        &["c", "photos/a.txt", "photos/2026", "-o", "mixed.zip"],
    );
    succeed(path, &["x", "mixed.zip"]);
    assert!(path.join("mixed/a.txt").exists());
    assert!(path.join("mixed/2026/b.log").exists());
}

#[test]
fn several_inputs_need_a_name_for_the_archive() {
    let folder = folder_with_photos();
    let output = fastzip(folder.path(), &["c", "photos/a.txt", "photos/2026"]);
    assert_eq!(exit_code(&output), 2);
}

#[test]
fn existing_files_are_only_replaced_on_request() {
    let folder = folder_with_photos();
    let path = folder.path();
    succeed(path, &["c", "photos"]);
    assert_eq!(exit_code(&fastzip(path, &["c", "photos"])), 1);
    assert_eq!(exit_code(&fastzip(path, &["x", "photos.zip"])), 1);
    succeed(path, &["c", "photos", "--overwrite"]);

    fs::write(path.join("photos/a.txt"), "mine").unwrap();
    succeed(path, &["x", "photos.zip", "--skip-existing"]);
    assert_eq!(fs::read(path.join("photos/a.txt")).unwrap(), b"mine");
    succeed(path, &["x", "photos.zip", "--overwrite"]);
    assert_ne!(fs::read(path.join("photos/a.txt")).unwrap(), b"mine");
}

#[test]
fn listing_shows_every_entry() {
    let folder = folder_with_photos();
    succeed(folder.path(), &["c", "photos", "--exclude", "*.log"]);
    let listing = succeed(folder.path(), &["l", "photos.zip"]);
    assert!(listing.contains("photos/a.txt"));
    assert!(!listing.contains("b.log"));
}

#[test]
fn json_output_starts_with_the_size_and_ends_with_totals() {
    let folder = folder_with_photos();
    let output = fastzip(folder.path(), &["c", "photos", "--json"]);
    let lines = json_lines(&output);
    assert_eq!(lines[0]["type"], "start");
    assert_eq!(lines[0]["totalBytes"], 5006);
    let done = lines.last().unwrap();
    assert_eq!(done["type"], "done");
    assert_eq!(done["v"], 1);
    assert_eq!(done["files"], 2);
    assert_eq!(done["contentBytes"], 5006);

    let entries = json_lines(&fastzip(folder.path(), &["l", "photos.zip", "--json"]));
    let entry = entries.iter().find(|line| line["name"] == "photos/a.txt");
    assert_eq!(entry.unwrap()["size"], 5000);
}

#[test]
fn failures_have_the_agreed_codes() {
    let folder = folder_with_photos();
    let path = folder.path();
    fs::write(path.join("broken.zip"), "not an archive").unwrap();
    succeed(path, &["c", "photos"]);
    for (arguments, code, name) in [
        (vec!["t", "broken.zip", "--json"], 4, "corruptArchive"),
        (vec!["t", "missing.zip", "--json"], 1, "failure"),
        (vec!["c", "photos", "--json"], 1, "destinationExists"),
        (vec!["c", "--json"], 2, "usage"),
        (vec!["c", "photos", "-l", "12", "--json"], 2, "usage"),
        (
            vec!["x", "photos.zip", "-d", "y", "--max-size", "1k", "--json"],
            1,
            "failure",
        ),
    ] {
        let output = fastzip(path, &arguments);
        assert_eq!(exit_code(&output), code, "{arguments:?}");
        let last = json_lines(&output).pop().unwrap();
        assert_eq!(last["type"], "error", "{arguments:?}");
        assert_eq!(last["code"], name, "{arguments:?}");
    }
}

#[test]
fn testing_finds_damage() {
    let folder = folder_with_photos();
    let path = folder.path();
    succeed(path, &["c", "photos", "-l", "0"]);
    succeed(path, &["t", "photos.zip"]);
    let archive = path.join("photos.zip");
    let mut bytes = fs::read(&archive).unwrap();
    let content = bytes.windows(6).position(|w| w == b"second").unwrap();
    bytes[content] = b'S';
    fs::write(&archive, bytes).unwrap();
    let output = fastzip(path, &["t", "photos.zip"]);
    assert_eq!(exit_code(&output), 4);
    assert!(String::from_utf8_lossy(&output.stderr).contains("photos/2026/b.log"));
}

#[test]
fn a_reader_that_stops_early_neither_damages_files_nor_hides_failures() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path();
    let content = "some text to compress ".repeat(3_000_000);
    fs::write(path.join("large"), &content).unwrap();
    succeed(path, &["compress", "large", "-l", "1"]);
    let exit_code_without_a_reader = |arguments: &[&str]| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_fastzip"))
            .args(arguments)
            .current_dir(path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        drop(child.stdout.take());
        child.wait().unwrap().code().unwrap()
    };
    let extract = ["extract", "large.zip", "-d", "out", "--json"];
    assert_eq!(exit_code_without_a_reader(&extract), 0);
    assert!(fs::read_to_string(path.join("out/large")).unwrap() == content);

    let mut damaged = fs::read(path.join("large.zip")).unwrap();
    let middle = damaged.len() / 2;
    damaged[middle] ^= 0xff;
    fs::write(path.join("damaged.zip"), damaged).unwrap();
    assert_eq!(
        exit_code_without_a_reader(&["test", "damaged.zip", "--json"]),
        4
    );
    assert_eq!(exit_code_without_a_reader(&["list", "large.zip"]), 0);
}

#[test]
fn an_archive_named_with_dots_does_not_choose_the_parent_folder() {
    let folder = folder_with_photos();
    let path = folder.path();
    let inner = path.join("inner");
    fs::create_dir(&inner).unwrap();
    for name in ["...zip", "..zip"] {
        succeed(
            path,
            &[
                "compress",
                "photos/a.txt",
                "photos/2026",
                "-o",
                "x.zip",
                "--overwrite",
            ],
        );
        fs::rename(path.join("x.zip"), inner.join(name)).unwrap();
        let output = fastzip(&inner, &["extract", name]);
        assert_eq!(exit_code(&output), 2, "{name}");
        assert!(!path.join("a.txt").exists());
    }
}

#[cfg(windows)]
#[test]
fn an_archive_whose_name_ends_in_a_space_needs_a_folder() {
    let folder = folder_with_photos();
    let path = folder.path();
    succeed(
        path,
        &[
            "compress",
            "photos/a.txt",
            "photos/2026",
            "-o",
            "photos .zip",
        ],
    );
    assert_eq!(exit_code(&fastzip(path, &["extract", "photos .zip"])), 2);
}

#[cfg(target_os = "linux")]
#[test]
fn output_that_cannot_be_written_is_a_visible_failure() {
    let folder = folder_with_photos();
    let path = folder.path();
    succeed(path, &["compress", "photos"]);
    fs::write(path.join("damaged.zip"), "no zip").unwrap();
    for (arguments, expected) in [
        (["list", "photos.zip", "--json"], 1),
        (["test", "photos.zip", "--json"], 1),
        (["test", "damaged.zip", "--json"], 4),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_fastzip"))
            .args(arguments)
            .current_dir(path)
            .stdout(fs::File::options().write(true).open("/dev/full").unwrap())
            .output()
            .unwrap();
        assert_eq!(exit_code(&output), expected, "{arguments:?}");
        assert!(!output.stderr.is_empty(), "{arguments:?}");
    }
}

fn error_text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn archive_with_two_damaged_files(path: &Path) {
    for (name, content) in [("a", "first"), ("b", "second"), ("c", "third")] {
        fs::write(path.join(name), content).unwrap();
    }
    succeed(path, &["c", "a", "b", "c", "-o", "damaged.zip", "-l", "0"]);
    let archive = path.join("damaged.zip");
    let mut bytes = fs::read(&archive).unwrap();
    for content in [b"first", b"third"] {
        let position = bytes.windows(5).position(|w| w == content).unwrap();
        bytes[position] ^= 1;
    }
    fs::write(&archive, bytes).unwrap();
}

#[test]
fn a_single_file_returns_to_where_it_came_from() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path();
    fs::write(path.join("notes.txt"), "content").unwrap();
    succeed(path, &["c", "notes.txt"]);
    fs::remove_file(path.join("notes.txt")).unwrap();
    let summary = succeed(path, &["x", "notes.txt.zip"]);
    assert_eq!(fs::read(path.join("notes.txt")).unwrap(), b"content");
    assert!(
        summary.starts_with("1 file extracted, 7 B in "),
        "{summary}"
    );
}

#[test]
fn single_files_and_folders_can_be_chosen_by_name() {
    let folder = folder_with_photos();
    let path = folder.path();
    succeed(path, &["c", "photos"]);
    succeed(path, &["x", "photos.zip", "photos/2026/", "-d", "some"]);
    assert!(path.join("some/photos/2026/b.log").exists());
    assert!(!path.join("some/photos/a.txt").exists());

    let listing = succeed(path, &["l", "photos.zip", "photos/a.txt"]);
    assert!(listing.contains("photos/a.txt") && !listing.contains("b.log"));
    let checked = succeed(path, &["t", "photos.zip", "--exclude", "*.log"]);
    assert!(checked.contains("OK, 1 file tested"), "{checked}");
}

#[test]
fn choosing_nothing_is_a_failure_that_writes_nothing() {
    let folder = folder_with_photos();
    let path = folder.path();
    succeed(path, &["c", "photos"]);
    for arguments in [
        ["x", "photos.zip", "missing.txt"].as_slice(),
        &["x", "photos.zip", "photos/a.txt", "photos/missing"],
        &["x", "photos.zip", "--include", "*.typo"],
        &["t", "photos.zip", "--include", "*.typo"],
        &["l", "photos.zip", "missing.txt"],
    ] {
        let output = fastzip(path, arguments);
        assert_eq!(exit_code(&output), 1, "{arguments:?}");
        assert!(output.stdout.is_empty(), "{arguments:?}");
        assert!(error_text(&output).contains("photos.zip: "));
    }
    assert!(!path.join("photos/photos").exists());
    let output = fastzip(path, &["x", "photos.zip", "*.txt"]);
    assert!(error_text(&output).contains("--include"));

    fs::create_dir(path.join("nothing")).unwrap();
    succeed(path, &["c", "nothing"]);
    succeed(path, &["x", "nothing.zip", "-d", "empty"]);
}

#[test]
fn an_existing_file_stops_the_extraction_before_anything_is_written() {
    let folder = folder_with_photos();
    let path = folder.path();
    succeed(path, &["c", "photos"]);
    fs::remove_file(path.join("photos/a.txt")).unwrap();
    let output = fastzip(path, &["x", "photos.zip"]);
    assert_eq!(exit_code(&output), 1);
    assert!(!path.join("photos/a.txt").exists());
    let message = error_text(&output);
    assert!(message.contains("--overwrite") && message.contains("--skip-existing"));
    assert!(!message.contains("'."), "{message}");
}

#[test]
fn testing_names_every_damaged_file() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path();
    archive_with_two_damaged_files(path);
    let output = fastzip(path, &["t", "damaged.zip"]);
    assert_eq!(exit_code(&output), 4);
    let expected = [
        "error: damaged.zip: 'a' is damaged",
        "error: damaged.zip: 'c' is damaged",
        "error: damaged.zip: 2 of 3 files are damaged",
    ];
    assert_eq!(error_text(&output).lines().collect::<Vec<_>>(), expected);

    let lines = json_lines(&fastzip(path, &["t", "damaged.zip", "--json"]));
    let damaged: Vec<_> = lines
        .iter()
        .filter(|line| line["type"] == "damaged")
        .map(|line| line["name"].as_str().unwrap())
        .collect();
    assert_eq!(damaged, ["a", "c"]);
}

#[test]
fn json_describes_entries_and_sizes() {
    let folder = folder_with_photos();
    let path = folder.path();
    succeed(path, &["c", "photos"]);
    let archive_len = fs::metadata(path.join("photos.zip")).unwrap().len();
    let lines = json_lines(&fastzip(path, &["l", "photos.zip", "--json"]));
    let entry = |name: &str| lines.iter().find(|line| line["name"] == name).unwrap();
    assert_eq!(entry("photos/")["kind"], "directory");
    assert_eq!(entry("photos/a.txt")["kind"], "file");
    assert_eq!(entry("photos/a.txt")["method"], 8);
    let done = lines.last().unwrap();
    assert_eq!(done["archiveBytes"], archive_len);
    assert!(done["compressedBytes"].as_u64().unwrap() < archive_len);
    let tested = json_lines(&fastzip(path, &["t", "photos.zip", "--json"]));
    assert_eq!(tested.last().unwrap()["archiveBytes"], archive_len);
}

#[test]
fn json_usage_errors_are_one_sentence() {
    let folder = folder_with_photos();
    let output = fastzip(folder.path(), &["c", "--json"]);
    let line = json_lines(&output).pop().unwrap();
    assert_eq!(
        line["message"],
        "the following required arguments were not provided: <INPUTS>..."
    );
}

#[test]
fn quiet_hides_the_summary_but_not_the_list_or_errors() {
    let folder = folder_with_photos();
    let path = folder.path();
    assert_eq!(succeed(path, &["c", "photos", "-q"]), "");
    assert_eq!(succeed(path, &["-q", "t", "photos.zip"]), "");
    assert!(succeed(path, &["l", "photos.zip", "-q"]).contains("photos/a.txt"));
    let output = fastzip(path, &["c", "photos", "-q"]);
    assert!(!output.stderr.is_empty());
}

#[test]
fn a_forgotten_command_is_suggested() {
    let folder = folder_with_photos();
    let path = folder.path();
    succeed(path, &["c", "photos"]);
    for (argument, command) in [("photos.zip", "extract"), ("photos", "compress")] {
        let output = fastzip(path, &[argument]);
        assert_eq!(exit_code(&output), 2);
        let suggestion = format!("fastzip {command} \"{argument}\"");
        assert!(error_text(&output).contains(&suggestion));
    }
}

#[test]
fn piped_output_has_no_styles() {
    let folder = folder_with_photos();
    let path = folder.path();
    succeed(path, &["c", "photos"]);
    assert!(!succeed(path, &["l", "photos.zip"]).contains('\u{1b}'));
    let output = fastzip(path, &["t", "missing.zip"]);
    assert!(!error_text(&output).contains('\u{1b}'));
}
