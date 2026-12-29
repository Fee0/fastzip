use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use iced::futures::channel::mpsc;
use iced::{Program, Size};
use iced_test::emulator::{Emulator, Event, Mode};
use iced_test::instruction::Instruction;
use tempfile::TempDir;

use crate::app::{App, Message};
use crate::application;
use crate::fixture;
use crate::preferences::{Preferences, Store};

const LONGEST_FLOW: Duration = Duration::from_secs(60);
const WINDOW: Size = Size::new(980.0, 660.0);

fn store_in(folder: &Path) -> Store {
    Store::in_file(Some(folder.join("preferences.json")))
}

fn run_flow(folder: &TempDir, opened_with: Vec<PathBuf>, steps: &[&str]) {
    let folder = folder.path().to_path_buf();
    store_in(&folder)
        .save(&Preferences {
            open_folder_after_extracting: false,
            ..Preferences::default()
        })
        .unwrap();
    let program = application(move || store_in(&folder), opened_with);
    perform(&program, steps);
}

fn perform<P>(program: &P, steps: &[&str])
where
    P: Program<Message = Message, State = App> + 'static,
{
    let (sender, mut receiver) = mpsc::channel(64);
    let mut emulator = Emulator::new(sender, program, Mode::Zen, WINDOW);
    let mut steps = steps.iter();
    let deadline = Instant::now() + LONGEST_FLOW;
    while Instant::now() < deadline {
        match receiver.try_recv() {
            Ok(Event::Action(action)) => emulator.perform(program, action),
            Ok(Event::Failed(step)) => panic!("this step failed: {step}"),
            Ok(Event::Ready) => match steps.next() {
                Some(step) => emulator.run(program, &Instruction::parse(step).unwrap()),
                None => return,
            },
            Err(_) => std::thread::sleep(Duration::from_millis(1)),
        }
    }
    panic!("the flow took too long");
}

fn content(path: PathBuf) -> String {
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn an_archive_is_opened_tested_and_extracted() {
    let folder = tempfile::tempdir().unwrap();
    let archive = fixture::zip(
        &folder,
        "photos.zip",
        [("a.txt", "one"), ("b/c.txt", "two")],
    );
    run_flow(
        &folder,
        vec![archive.clone()],
        &[
            r#"expect "photos.zip""#,
            r#"click "Check for damage""#,
            r#"expect "No damage found""#,
            r#"click "Back to archive""#,
            r#"click "Extract all""#,
            r#"expect "Extracted 2 files""#,
        ],
    );
    let extracted = folder.path().join("photos");
    assert_eq!(content(extracted.join("a.txt")), "one");
    assert_eq!(content(extracted.join("b/c.txt")), "two");
    assert_eq!(store_in(folder.path()).load().recent_archives, [archive]);
}

#[test]
fn only_the_selected_file_is_extracted_and_existing_files_can_be_kept() {
    let folder = tempfile::tempdir().unwrap();
    let archive = fixture::zip(&folder, "photos.zip", [("a.txt", "one"), ("b.txt", "two")]);
    let extracted = folder.path().join("photos");
    std::fs::create_dir(&extracted).unwrap();
    std::fs::write(extracted.join("a.txt"), "mine").unwrap();
    run_flow(
        &folder,
        vec![archive.clone()],
        &[
            r#"click "b.txt""#,
            r#"click "Extract 1 item""#,
            r#"expect "Extracted 1 file""#,
            r#"click "Back to archive""#,
            r#"click "a.txt""#,
            r#"click "Extract 1 item""#,
            r#"expect "Replace existing files?""#,
            r#"click "Keep existing""#,
            r#"expect "Extracted 0 files, kept 1 existing""#,
        ],
    );
    assert_eq!(content(extracted.join("a.txt")), "mine");
    assert_eq!(content(extracted.join("b.txt")), "two");
}

#[test]
fn files_are_compressed_and_the_new_archive_opens() {
    let folder = tempfile::tempdir().unwrap();
    let inputs = ["one.txt", "two.txt"].map(|name| folder.path().join(name));
    for input in &inputs {
        std::fs::write(input, "some text").unwrap();
    }
    run_flow(
        &folder,
        inputs.to_vec(),
        &[
            r#"expect "2 items""#,
            r#"click "Smallest""#,
            r#"click "Create archive""#,
            r#"expect "Compressed 2 files""#,
            r#"click "Open archive""#,
            r#"expect "Archive.zip""#,
            r#"expect "two.txt""#,
        ],
    );
    assert!(folder.path().join("Archive.zip").is_file());
}

#[test]
fn a_file_that_is_no_archive_says_so_on_the_start_page() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("broken.zip");
    std::fs::write(&path, "this is no archive").unwrap();
    run_flow(
        &folder,
        vec![path],
        &[
            r#"expect "broken.zip could not be opened""#,
            r#"expect "Open archive""#,
        ],
    );
}
