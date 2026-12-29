use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::futures::{StreamExt, executor::block_on, stream};
use iced::keyboard::{self, Key, Modifiers, key::Named};
use iced::{Event, Point, Rectangle, Size, Task, mouse, window};
use iced_test::core::event::Status;
use iced_test::core::{renderer, shell, widget};
use iced_test::runtime::futures::subscription;
use iced_test::runtime::{Action, UserInterface, task, user_interface};
use iced_test::selector::{Candidate, Selector};
use tempfile::TempDir;

use crate::app::{App, Message};
use crate::listing::OpenedArchive;
use crate::preferences::{Appearance, Preferences, Store};
use crate::{archive, compress, fixture, icon, start, theme};

const WINDOW: Size = Size::new(980.0, 660.0);
const TALL_WINDOW: Size = Size::new(980.0, 1200.0);
const REDRAWS_UNTIL_SETTLED: usize = 3;
const DIALOG_ANIMATION: Duration = Duration::from_millis(500);
const REPLACE_FILES_QUESTION: &str = "Replace existing files?";
const REPLACE_ARCHIVE_QUESTION: &str = "Replace the archive?";

type Interface<'a> = UserInterface<'a, Message, icedcn::Theme, iced::Renderer>;

struct ShownText {
    content: String,
    visible: Option<Rectangle>,
}

struct Window {
    app: App,
    cache: Option<user_interface::Cache>,
    renderer: iced::Renderer,
    size: Size,
    cursor: mouse::Cursor,
    folder: TempDir,
}

fn store_in(folder: &Path) -> Store {
    Store::in_file(Some(folder.join("preferences.json")))
}

fn left_button(event: fn(mouse::Button) -> mouse::Event) -> Event {
    Event::Mouse(event(mouse::Button::Left))
}

fn move_to(position: Point) -> Event {
    Event::Mouse(mouse::Event::CursorMoved { position })
}

impl Window {
    fn new() -> Self {
        for font in [theme::TEXT_FONT, icon::FONT] {
            iced_test::renderer::graphics::text::font_system()
                .write()
                .unwrap()
                .load_font(font.into());
        }
        let folder = tempfile::tempdir().unwrap();
        store_in(folder.path())
            .save(&Preferences {
                open_folder_after_extracting: false,
                ..Preferences::default()
            })
            .unwrap();
        let (app, _) = App::new(store_in(folder.path()), Vec::new());
        Self {
            app,
            cache: Some(user_interface::Cache::default()),
            renderer: iced::Renderer::new(renderer::Settings {
                font: theme::TEXT_FONT_NAME.into(),
                ..Default::default()
            }),
            size: WINDOW,
            cursor: mouse::Cursor::Unavailable,
            folder,
        }
    }

    fn with_files(count: usize) -> Self {
        let mut window = Self::new();
        let files = (0..count).map(|index| (format!("f{index:05}"), "new"));
        let path = fixture::zip(&window.folder, "x.zip", files);
        window.open(path);
        window
    }

    fn open(&mut self, path: PathBuf) {
        let _ = self.app.update(Message::ArchivePicked(Some(path.clone())));
        let opened = Arc::new(OpenedArchive::open(&path).unwrap());
        self.send(Message::ArchiveOpened(Ok(opened)));
        self.redraw();
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn write(&self, name: &str, content: &str) -> PathBuf {
        let path = self.path(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, content).unwrap();
        path
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).unwrap()
    }

    fn interface<T>(
        &mut self,
        act: impl FnOnce(&mut Interface<'_>, &mut iced::Renderer) -> T,
    ) -> T {
        let cache = self.cache.take().unwrap();
        let mut interface =
            UserInterface::build(self.app.view(), self.size, cache, &mut self.renderer);
        let result = act(&mut interface, &mut self.renderer);
        self.cache = Some(interface.into_cache());
        result
    }

    fn send(&mut self, message: Message) {
        let task = self.app.update(message);
        self.finish(task);
    }

    fn finish(&mut self, task: Task<Message>) {
        let Some(actions) = task::into_stream(task) else {
            return;
        };
        for action in block_on(actions.collect::<Vec<_>>()) {
            match action {
                Action::Output(message) => self.send(message),
                Action::Widget(operation) => self.operate(operation),
                _ => {}
            }
        }
    }

    fn operate(&mut self, operation: Box<dyn widget::Operation>) {
        self.interface(|interface, renderer| {
            let mut next = Some(operation);
            while let Some(mut operation) = next.take() {
                interface.operate(renderer, &mut operation);
                if let widget::operation::Outcome::Chain(chained) = operation.finish() {
                    next = Some(chained);
                }
            }
        });
    }

    fn receive(&mut self, event: Event) -> Status {
        if let Event::Mouse(mouse::Event::CursorMoved { position }) = event {
            self.cursor = mouse::Cursor::Available(position);
        }
        let cursor = self.cursor;
        let mut messages = shell::Bus::new();
        let status = self.interface(|interface, renderer| {
            let events = [event.clone()];
            let waker = shell::Waker::noop();
            interface
                .update(
                    &window::Headless,
                    &waker,
                    &events,
                    cursor,
                    renderer,
                    &mut messages,
                )
                .1[0]
        });
        for message in messages {
            self.send(message);
        }
        for listener in subscription::into_recipes(self.app.subscription()) {
            let interaction = subscription::Event::Interaction {
                window: window::Id::unique(),
                event: event.clone(),
                status,
            };
            let heard = listener.stream(stream::iter([interaction]).boxed());
            for message in block_on(heard.collect::<Vec<_>>()) {
                self.send(message);
            }
        }
        status
    }

    fn redraw(&mut self) {
        for _ in 0..REDRAWS_UNTIL_SETTLED {
            self.receive(Event::Window(
                window::Event::RedrawRequested(Instant::now()),
            ));
        }
    }

    fn resize(&mut self, size: Size) {
        self.size = size;
        self.redraw();
    }

    fn press(&mut self, key: Named) {
        self.receive(iced_test::simulator::press_key(Key::Named(key), None));
        self.redraw();
    }

    fn hold(&mut self, modifiers: Modifiers) -> Status {
        self.receive(Event::Keyboard(keyboard::Event::ModifiersChanged(
            modifiers,
        )))
    }

    fn texts(&mut self) -> Vec<ShownText> {
        let mut texts = Vec::new();
        self.interface(|interface, renderer| {
            let collect = |candidate: Candidate<'_>| -> Option<()> {
                if let Candidate::Text { content, .. } = &candidate {
                    texts.push(ShownText {
                        content: content.to_string(),
                        visible: candidate.visible_bounds(),
                    });
                }
                None
            };
            let mut find = collect.find();
            interface.operate(renderer, &mut widget::operation::black_box(&mut find));
        });
        texts
    }

    fn position(&mut self, content: &str) -> Option<Point> {
        self.texts()
            .into_iter()
            .find(|text| text.content == content)?
            .visible
            .map(|bounds| bounds.center())
    }

    fn shows(&mut self, content: &str) -> bool {
        self.position(content).is_some()
    }

    fn click(&mut self, content: &str) {
        let position = self
            .position(content)
            .unwrap_or_else(|| panic!("{content} is not shown"));
        self.receive(move_to(position));
        self.receive(left_button(mouse::Event::ButtonPressed));
        self.receive(left_button(mouse::Event::ButtonReleased));
        self.redraw();
    }

    fn wait_for_dialog(&mut self) {
        self.redraw();
        std::thread::sleep(DIALOG_ANIMATION);
        self.redraw();
    }

    fn start_extracting(&mut self) -> Task<Message> {
        let search = self.app.update(Message::Archive(archive::Message::Extract));
        self.redraw();
        search
    }
}

#[test]
fn no_row_disappears_when_the_keyboard_moves_through_a_list_that_fits() {
    let mut window = Window::with_files(12);
    window.press(Named::End);
    assert!(window.shows("f00000") && window.shows("f00011"));
    window.press(Named::Home);
    window.press(Named::PageDown);
    window.press(Named::Escape);
    for _ in 0..9 {
        window.press(Named::ArrowUp);
    }
    assert!(window.shows("f00000") && window.shows("f00011"));
}

#[test]
fn no_row_disappears_when_a_scrolled_window_grows() {
    let mut window = Window::with_files(25);
    window.press(Named::End);
    assert!(!window.shows("f00000"));
    window.resize(TALL_WINDOW);
    assert!(window.shows("f00000") && window.shows("f00024"));
}

#[test]
fn dragging_the_scrollbar_of_a_long_list_reaches_the_last_row() {
    let mut window = Window::with_files(5_000);
    let scrollbar = |y| move_to(Point::new(WINDOW.width - 4.0, y));
    window.receive(scrollbar(150.0));
    window.receive(left_button(mouse::Event::ButtonPressed));
    for y in [300.0, 500.0, WINDOW.height - 5.0] {
        window.receive(scrollbar(y));
        window.redraw();
    }
    window.receive(left_button(mouse::Event::ButtonReleased));
    window.redraw();
    assert!(window.shows("f04999"));
}

#[test]
fn a_key_released_over_a_dialog_is_not_held_afterwards() {
    let mut window = Window::with_files(5);
    window.write("x/f00001", "old");
    window.click("f00001");
    window.hold(Modifiers::CTRL);
    let search = window.start_extracting();
    window.finish(search);
    window.wait_for_dialog();
    assert!(window.shows(REPLACE_FILES_QUESTION));
    assert_eq!(window.hold(Modifiers::empty()), Status::Captured);
    window.click("Cancel");
    window.wait_for_dialog();
    assert!(!window.shows(REPLACE_FILES_QUESTION));
    window.click("f00003");
    assert!(window.shows("Extract 1 item"));
}

#[test]
fn only_what_was_chosen_when_extracting_began_is_written() {
    let mut window = Window::with_files(5);
    window.write("x/f00001", "old");
    window.write("elsewhere/f00001", "precious");
    window.click("f00001");
    let search = window.start_extracting();
    window.click("f00003");
    window.finish(search);
    let elsewhere = Some(window.path("elsewhere"));
    window.send(Message::Archive(archive::Message::DestinationPicked(
        elsewhere,
    )));
    window.wait_for_dialog();
    window.click("Replace all");
    assert_eq!(window.read("x/f00001"), "new");
    assert_eq!(window.read("elsewhere/f00001"), "precious");
    assert_eq!(std::fs::read_dir(window.path("x")).unwrap().count(), 1);
}

#[test]
fn testing_replaces_an_extraction_that_has_not_begun() {
    let mut window = Window::with_files(5);
    let search = window.start_extracting();
    window.send(Message::Archive(archive::Message::Test));
    window.finish(search);
    window.send(Message::Archive(archive::Message::ConflictSearched(Ok(
        None,
    ))));
    window.redraw();
    assert!(window.shows("No damage found"));
    assert!(!window.path("x").exists());
}

#[test]
fn an_archive_picked_during_an_operation_does_not_hide_it() {
    let mut window = Window::with_files(5);
    let other = fixture::zip(&window.folder, "other.zip", [("a", "a")]);
    let testing = window.app.update(Message::Archive(archive::Message::Test));
    window.send(Message::ArchivePicked(Some(other)));
    assert!(window.app.title().contains("Checking x.zip"));
    window.finish(testing);
    window.redraw();
    assert!(window.shows("No damage found"));
}

#[test]
fn only_the_archive_named_in_the_question_is_replaced() {
    let mut window = Window::new();
    let first = window.write("a.txt", "a");
    let second = window.write("b.txt", "b");
    window.write("a.txt.zip", "precious");
    window.write("Archive.zip", "precious");
    window.send(Message::Start(start::Message::NewArchive));
    window.send(Message::Compress(compress::Message::Added(vec![first])));
    window.redraw();
    window.click("Create archive");
    window.wait_for_dialog();
    assert!(window.shows(REPLACE_ARCHIVE_QUESTION));
    window.send(Message::FileDropped(second));
    window.wait_for_dialog();
    assert!(!window.shows(REPLACE_ARCHIVE_QUESTION));
    window.send(Message::Compress(compress::Message::ReplaceConfirmed));
    assert_eq!(window.read("a.txt.zip"), "precious");
    assert_eq!(window.read("Archive.zip"), "precious");
}

#[test]
fn settings_changed_in_another_window_are_kept() {
    let mut window = Window::with_files(1);
    let (mut other, _) = App::new(store_in(window.folder.path()), Vec::new());
    let _ = other.update(Message::AppearanceChosen(Appearance::Dark));
    window.send(Message::TimestampsToggled(true));
    let saved = store_in(window.folder.path()).load();
    assert_eq!(saved.appearance, Appearance::Dark);
    assert!(saved.restore_modification_times);
}
