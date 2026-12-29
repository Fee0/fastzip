use std::path::{Path, PathBuf};
use std::sync::Arc;

use iced::theme::Mode;
use iced::{Rectangle, Size};
use iced_test::Simulator;
use iced_test::selector::Candidate;
use icedcn::Theme;
use tempfile::TempDir;

use crate::app::{App, Message};
use crate::failure::Failure;
use crate::job::{Sample, Update};
use crate::listing::OpenedArchive;
use crate::operation::Ending;
use crate::preferences::{Preferences, Store};
use crate::{archive, compress, fixture, icon, start, theme, ui, working};

const SCENES_WITH_LAYERS: [&str; 3] = ["start-hovering", "settings", "archive-conflict"];
const SCREENSHOT_FOLDER_VARIABLE: &str = "FASTZIP_SCREENSHOTS";
const LARGEST_ROUNDING_ERROR: f32 = 0.5;

struct Scene {
    app: App,
    folder: TempDir,
}

impl Scene {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::in_file(Some(folder.path().join("preferences.json")));
        let preferences = Preferences {
            open_folder_after_extracting: false,
            recent_archives: vec![
                folder.path().join("Holiday photos 2026.zip"),
                folder.path().join("quarterly-report-with-a-very-long-file-name-that-does-not-fit-anywhere-final-v2 (copy).zip"),
            ],
            ..Preferences::default()
        };
        store.save(&preferences).unwrap();
        let (app, _) = App::new(store, Vec::new());
        Self { app, folder }
    }

    fn send(&mut self, message: Message) {
        let _ = self.app.update(message);
    }

    fn with_archive(files: impl IntoIterator<Item = (String, usize)>) -> Self {
        let mut scene = Self::new();
        let files = files.into_iter().map(|(name, len)| (name, vec![b'a'; len]));
        let path = fixture::zip(&scene.folder, "Holiday photos 2026.zip", files);
        let opened = Arc::new(OpenedArchive::open(&path).unwrap());
        scene.send(Message::ArchivePicked(Some(path)));
        scene.send(Message::ArchiveOpened(Ok(opened)));
        scene
    }

    fn with_photos() -> Self {
        let deep = "originals/raw/2026/summer/a folder with quite a long name indeed/beach.raw";
        let mut files = vec![
            (deep.to_owned(), 5_400_000),
            ("a-very-long-file-name-that-keeps-going-and-going-until-it-no-longer-fits-in-its-column-at-any-size.jpeg".to_owned(), 1_200_000),
            ("Übersicht 写真 صور.txt".to_owned(), 812),
            ("empty.txt".to_owned(), 0),
        ];
        files.extend((0..40).map(|index| (format!("IMG_{index:04}.jpg"), 90_000 + index * 7_321)));
        Self::with_archive(files)
    }

    fn extracting() -> Self {
        let mut scene = Self::with_photos();
        scene.send(Message::Archive(archive::Message::Extract));
        scene.send(Message::Archive(archive::Message::ConflictSearched(Ok(
            None,
        ))));
        scene.send(working_update(Update::Sampled(sample(0))));
        std::thread::sleep(std::time::Duration::from_millis(600));
        scene.send(working_update(Update::Sampled(sample(3_400_000_000))));
        scene
    }

    fn simulator(&self, size: Size) -> Simulator<'_, Message, Theme> {
        let settings = iced::Settings {
            fonts: vec![theme::TEXT_FONT.into(), icon::FONT.into()],
            font: theme::TEXT_FONT_NAME.into(),
            ..Default::default()
        };
        Simulator::with_size(settings, size, self.app.view())
    }
}

fn working_update(update: Update<Ending>) -> Message {
    Message::Working(working::Message::Updated(update))
}

fn sample(done_bytes: u64) -> Sample {
    Sample {
        total_bytes: Some(8_000_000_000),
        done_bytes,
        entry: "originals/raw/2026/summer/a folder with quite a long name indeed/beach.raw"
            .to_owned(),
    }
}

fn scenes() -> Vec<(&'static str, Scene)> {
    let mut failed = Scene::new();
    let broken = failed.folder.path().join("broken.zip");
    failed.send(Message::ArchivePicked(Some(broken)));
    let failure = Failure::new("", "The archive ends too early.");
    failed.send(Message::ArchiveOpened(Err(failure)));

    let mut settings = Scene::new();
    settings.send(Message::SettingsToggled(true));

    let mut selected = Scene::with_photos();
    for index in [0, 2, 3] {
        selected.send(Message::Archive(archive::Message::RowChecked(index, true)));
    }
    selected.send(Message::Archive(archive::Message::RowHovered(5)));

    let mut deep = Scene::with_photos();
    for _ in 0..5 {
        deep.send(Message::Archive(archive::Message::RowActivated(0)));
    }

    let mut searching = Scene::with_photos();
    searching.send(Message::Archive(archive::Message::SearchChanged(
        "beach".to_owned(),
    )));

    let mut nothing_found = Scene::with_photos();
    nothing_found.send(Message::Archive(archive::Message::SearchChanged(
        "zzz".to_owned(),
    )));

    let mut conflict = Scene::with_photos();
    let existing = conflict.folder.path().join("IMG_0001.jpg");
    conflict.send(Message::Archive(archive::Message::Extract));
    let found = archive::Message::ConflictSearched(Ok(Some(existing)));
    conflict.send(Message::Archive(found));

    let mut empty_compress = Scene::new();
    empty_compress.send(Message::Start(start::Message::NewArchive));

    let mut compress = Scene::new();
    compress.send(Message::Start(start::Message::NewArchive));
    let mut inputs: Vec<PathBuf> = (0..9)
        .map(|index| compress.folder.path().join(format!("document {index}.pdf")))
        .collect();
    for input in &inputs {
        std::fs::write(input, vec![0; 123_456]).unwrap();
    }
    inputs.push(compress.folder.path().to_path_buf());
    inputs.push(compress.folder.path().join("missing.txt"));
    compress.send(Message::Compress(compress::Message::Added(inputs)));
    compress.send(Message::Compress(compress::Message::AdvancedToggled(true)));

    let mut invalid = Scene::new();
    invalid.send(Message::Start(start::Message::NewArchive));
    let input = vec![invalid.folder.path().join("a")];
    invalid.send(Message::Compress(compress::Message::Added(input)));
    invalid.send(Message::Compress(compress::Message::NameChanged(
        "a/b".to_owned(),
    )));

    let mut extracted = Scene::extracting();
    let folder = extracted.folder.path().join("Holiday photos 2026");
    let mut summary = fastzip_core::ExtractSummary::default();
    summary.files = 1_234;
    summary.output_bytes = 8_000_000_000;
    summary.elapsed = std::time::Duration::from_millis(6_300);
    summary.skipped_existing = 3;
    summary.warnings = (0..12)
        .map(|index| fastzip_core::Warning::Renamed {
            name: format!("what is this? {index}"),
            path: folder.join(format!("what is this_ {index}")),
        })
        .collect();
    extracted.send(working_update(Update::Finished(Ending::Extracted {
        summary,
        folder,
    })));

    let mut damaged = Scene::extracting();
    let error = fastzip_core::Error::DamagedContent {
        name: "originals/raw/2026/summer/a folder with quite a long name indeed/beach.raw"
            .to_owned(),
        bytes: 1_048_576..2_097_152,
    };
    damaged.send(working_update(Update::Finished(Ending::Failed(
        error.into(),
    ))));

    let mut hovering = Scene::new();
    hovering.send(Message::FileHovering);

    let mut compressed = Scene::new();
    compressed.send(Message::Start(start::Message::NewArchive));
    let input = compressed.folder.path().join("notes.txt");
    std::fs::write(&input, "hello").unwrap();
    compressed.send(Message::Compress(compress::Message::Added(vec![input])));
    compressed.send(Message::Compress(compress::Message::Create));
    let mut summary = fastzip_core::CompressSummary::default();
    summary.files = 1;
    summary.input_bytes = 2_000_000;
    summary.archive_bytes = 700_000;
    summary.elapsed = std::time::Duration::from_millis(40);
    compressed.send(working_update(Update::Finished(Ending::Compressed {
        summary,
        archive: compressed.folder.path().join("notes.txt.zip"),
    })));

    vec![
        ("start", Scene::new()),
        ("start-failed", failed),
        ("start-hovering", hovering),
        ("settings", settings),
        ("archive", Scene::with_photos()),
        ("archive-selected", selected),
        ("archive-deep", deep),
        ("archive-search", searching),
        ("archive-nothing-found", nothing_found),
        ("archive-conflict", conflict),
        ("compress-empty", empty_compress),
        ("compress", compress),
        ("compress-invalid", invalid),
        ("working", Scene::extracting()),
        ("finished-extracted", extracted),
        ("finished-compressed", compressed),
        ("finished-damaged", damaged),
    ]
}

struct ShownText {
    content: String,
    bounds: Rectangle,
    visible: Option<Rectangle>,
}

fn shown_texts(ui: &mut Simulator<'_, Message, Theme>) -> Vec<ShownText> {
    let mut texts = Vec::new();
    let _ = ui.find(|candidate: Candidate<'_>| -> Option<()> {
        if let Candidate::Text { content, .. } = &candidate {
            texts.push(ShownText {
                content: content.to_string(),
                bounds: candidate.bounds(),
                visible: candidate.visible_bounds(),
            });
        }
        None
    });
    texts
}

fn layout_problems(texts: &[ShownText], window: Size) -> Vec<String> {
    let mut problems = Vec::new();
    for text in texts {
        let Some(visible) = text.visible else {
            continue;
        };
        let is_cut_off = visible.width + LARGEST_ROUNDING_ERROR < text.bounds.width;
        let is_outside = text.bounds.x < -LARGEST_ROUNDING_ERROR
            || text.bounds.x + text.bounds.width > window.width + LARGEST_ROUNDING_ERROR;
        if is_cut_off || is_outside {
            problems.push(format!(
                "{:?} does not fit: {:?}",
                text.content, text.bounds
            ));
        }
    }
    problems
}

fn overlaps(texts: &[ShownText]) -> Vec<String> {
    let mut problems = Vec::new();
    for (index, one) in texts.iter().enumerate() {
        for other in &texts[index + 1..] {
            let (Some(a), Some(b)) = (one.visible, other.visible) else {
                continue;
            };
            let overlap = a.intersection(&b).is_some_and(|shared| {
                shared.width > LARGEST_ROUNDING_ERROR && shared.height > LARGEST_ROUNDING_ERROR
            });
            if overlap {
                problems.push(format!("{:?} overlaps {:?}", one.content, other.content));
            }
        }
    }
    problems
}

#[test]
fn every_screen_fits_the_smallest_window() {
    check_every_screen("smallest", Size::new(420.0, 460.0));
}

#[test]
fn every_screen_fits_a_narrow_window() {
    check_every_screen("narrow", Size::new(600.0, 800.0));
}

#[test]
fn every_screen_fits_a_window_just_wide_enough_for_two_columns() {
    check_every_screen("medium", Size::new(ui::NARROW_WIDTH, 500.0));
}

#[test]
fn every_screen_fits_the_default_window() {
    check_every_screen("default", Size::new(980.0, 660.0));
}

#[test]
fn every_screen_fits_a_large_window() {
    check_every_screen("large", Size::new(1720.0, 1000.0));
}

fn check_every_screen(size_name: &str, size: Size) {
    let screenshots = std::env::var_os(SCREENSHOT_FOLDER_VARIABLE).map(PathBuf::from);
    let mut problems = Vec::new();
    for (name, mut scene) in scenes() {
        let texts = shown_texts(&mut scene.simulator(size));
        assert!(!texts.is_empty(), "{name} shows nothing");
        let mut found = layout_problems(&texts, size);
        if !SCENES_WITH_LAYERS.contains(&name) {
            found.extend(overlaps(&texts));
        }
        problems.extend(found.iter().map(|problem| format!("{name}: {problem}")));
        let Some(folder) = &screenshots else {
            continue;
        };
        for (mode_name, mode) in [("light", Mode::Light), ("dark", Mode::Dark)] {
            scene.send(Message::SystemModeChanged(mode));
            let theme = scene.app.theme();
            let file = folder.join(format!("{name}-{size_name}-{mode_name}"));
            save_screenshot(&mut scene.simulator(size), &theme, &file);
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

fn save_screenshot(ui: &mut Simulator<'_, Message, Theme>, theme: &Theme, file: &Path) {
    let snapshot = ui.snapshot(theme).unwrap();
    snapshot.matches_image(file).unwrap();
}
