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
