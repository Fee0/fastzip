use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use fastzip_core::{Timestamps, has_archive_extension};
use iced::keyboard::{self, Key};
use iced::theme::Mode;
use iced::{Subscription, Task, system, task, window};
use icedcn::theme::text::Muted;
use icedcn::theme::{Bg, Fg};
use icedcn::widget::{
    Id, alert, button, center, column, container, dialog, field, responsive, row, segmented, stack,
    switch, text,
};
use icedcn::{Center, Element, Fill, Theme, View, radius};

use crate::archive;
use crate::compress;
use crate::dialogs;
use crate::failure::Failure;
use crate::finished;
use crate::icon::Icon;
use crate::job;
use crate::listing::OpenedArchive;
use crate::operation::{Ending, Operation};
use crate::preferences::{Appearance, Preferences, Store};
use crate::start;
use crate::theme;
use crate::ui::{self, Page};
use crate::working;

const APP_NAME: &str = "fastzip";
const TIME_UNTIL_OPENING_IS_SLOW: Duration = Duration::from_millis(150);
const TIME_BETWEEN_DROPPED_FILES: Duration = Duration::from_millis(60);

#[derive(Clone, Debug)]
pub enum Message {
    Start(start::Message),
    Archive(archive::Message),
    Compress(compress::Message),
    Working(working::Message),
    Finished(finished::Message),
    ArchivePicked(Option<PathBuf>),
    OpeningIsSlow,
    ArchiveOpened(Result<Arc<OpenedArchive>, Failure>),
    NoticeDismissed,
    FileHovering,
    FileLeft,
    FileDropped(PathBuf),
    DropCompleted,
    KeyPressed(Key, keyboard::Modifiers),
    ModifiersChanged(keyboard::Modifiers),
    SystemModeChanged(Mode),
    SettingsToggled(bool),
    AppearanceChosen(Appearance),
    OpenFolderToggled(bool),
    TimestampsToggled(bool),
    CloseRequested,
}

enum Document {
    None,
    Archive(Box<archive::State>),
    Compress(Box<compress::State>),
}

enum Activity {
    Working {
        state: working::State,
        closes_app: bool,
    },
    Finished(finished::State),
}

struct Opening {
    path: PathBuf,
    is_slow: bool,
    task: task::Handle,
}

impl Drop for Opening {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub struct App {
    document: Document,
    activity: Option<Activity>,
    opening: Option<Opening>,
    notice: Option<Failure>,
    system_mode: Mode,
    modifiers: keyboard::Modifiers,
    store: Store,
    preferences: Preferences,
    has_unsaved_preferences: bool,
    is_settings_open: bool,
    is_file_hovering: bool,
    dropped: Vec<PathBuf>,
}

impl App {
    pub fn new(store: Store, opened_with: Vec<PathBuf>) -> (Self, Task<Message>) {
        let mut app = Self {
            document: Document::None,
            activity: None,
            opening: None,
            notice: None,
            system_mode: Mode::None,
            modifiers: keyboard::Modifiers::default(),
            preferences: store.load(),
            store,
            has_unsaved_preferences: false,
            is_settings_open: false,
            is_file_hovering: false,
            dropped: Vec::new(),
        };
        let open = app.take_files(opened_with);
        let theme = system::theme().map(Message::SystemModeChanged);
        (app, Task::batch([theme, open]))
    }

    pub fn title(&self) -> String {
        let subject = match (&self.activity, &self.document) {
            (Some(Activity::Working { state, .. }), _) => state.window_title(),
            (_, Document::Archive(state)) => ui::file_name(&state.archive.path),
            _ => return APP_NAME.to_owned(),
        };
        format!("{subject} \u{2013} {APP_NAME}")
    }

    pub fn theme(&self) -> Theme {
        theme::create(match self.preferences.appearance {
            Appearance::System => self.system_mode,
            Appearance::Light => Mode::Light,
            Appearance::Dark => Mode::Dark,
        })
    }

    pub fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            system::theme_changes().map(Message::SystemModeChanged),
            window::close_requests().map(|_| Message::CloseRequested),
            window::events().filter_map(|(_, event)| match event {
                window::Event::FileHovered(_) => Some(Message::FileHovering),
                window::Event::FilesHoveredLeft => Some(Message::FileLeft),
                window::Event::FileDropped(path) => Some(Message::FileDropped(path)),
                _ => None,
            }),
            keyboard::listen().filter_map(|event| match event {
                keyboard::Event::KeyPressed { key, modifiers, .. } => {
                    Some(Message::KeyPressed(key, modifiers))
                }
                _ => None,
            }),
            iced::event::listen_with(|event, _, _| match event {
                iced::Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                    Some(Message::ModifiersChanged(modifiers))
                }
                _ => None,
            }),
        ])
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Start(message) => self.update_start(message),
            Message::Archive(message) => self.update_archive(message),
            Message::Compress(message) => self.update_compress(message),
            Message::Working(message) => self.update_working(message),
            Message::Finished(message) => self.update_finished(message),
            Message::ArchivePicked(path) => path.map_or_else(Task::none, |path| self.open(path)),
            Message::OpeningIsSlow => {
                if let Some(opening) = &mut self.opening {
                    opening.is_slow = true;
                }
                Task::none()
            }
            Message::ArchiveOpened(result) => {
                self.receive_opened_archive(result);
                Task::none()
            }
            Message::NoticeDismissed => {
                self.notice = None;
                Task::none()
            }
            Message::FileHovering => {
                self.is_file_hovering = true;
                Task::none()
            }
            Message::FileLeft => {
                self.is_file_hovering = false;
                Task::none()
            }
            Message::FileDropped(path) => {
                self.is_file_hovering = false;
                self.dropped.push(path);
                if self.dropped.len() > 1 {
                    return Task::none();
                }
                job::after(TIME_BETWEEN_DROPPED_FILES).map(|()| Message::DropCompleted)
            }
            Message::DropCompleted => {
                let files = std::mem::take(&mut self.dropped);
                self.take_files(files)
            }
            Message::KeyPressed(key, modifiers) => self.press_key(key, modifiers),
            Message::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers;
                Task::none()
            }
            Message::SystemModeChanged(mode) => {
                self.system_mode = mode;
                Task::none()
            }
            Message::SettingsToggled(is_open) => {
                self.is_settings_open = is_open;
                Task::none()
            }
            Message::AppearanceChosen(appearance) => {
                self.change_preferences(|preferences| preferences.appearance = appearance)
            }
            Message::OpenFolderToggled(is_on) => self.change_preferences(|preferences| {
                preferences.open_folder_after_extracting = is_on;
            }),
            Message::TimestampsToggled(is_on) => self.change_preferences(|preferences| {
                preferences.restore_modification_times = is_on;
            }),
            Message::CloseRequested => match &mut self.activity {
                Some(Activity::Working { state, closes_app }) => {
                    *closes_app = true;
                    state.cancel();
                    Task::none()
                }
                _ => iced::exit(),
            },
        }
    }

    fn change_preferences(&mut self, change: impl FnOnce(&mut Preferences)) -> Task<Message> {
        if !self.has_unsaved_preferences
            && let Some(saved_by_any_window) = self.store.saved()
        {
            self.preferences = saved_by_any_window;
        }
        change(&mut self.preferences);
        let saved = self.store.save(&self.preferences);
        self.has_unsaved_preferences = saved.is_err();
        if let Err(error) = saved {
            self.notice = Some(Failure::new(
                "Your settings could not be saved",
                format!("{error}."),
            ));
        }
        Task::none()
    }

    fn take_files(&mut self, files: Vec<PathBuf>) -> Task<Message> {
        if self.is_working() {
            return Task::none();
        }
        match files.as_slice() {
            [] => Task::none(),
            _ if let (None, Document::Compress(state)) = (&self.activity, &mut self.document) => {
                state.add(files);
                Task::none()
            }
            [file] if has_archive_extension(file) && !file.is_dir() => self.open(file.clone()),
            _ => {
                self.show(Document::Compress(Box::new(compress::State::new(files))));
                Task::none()
            }
        }
    }

    fn is_working(&self) -> bool {
        matches!(self.activity, Some(Activity::Working { .. }))
    }

    fn show(&mut self, document: Document) {
        self.document = document;
        self.activity = None;
        self.opening = None;
        self.is_settings_open = false;
    }

    fn open(&mut self, path: PathBuf) -> Task<Message> {
        if self.is_working() {
            return Task::none();
        }
        self.notice = None;
        let opened = path.clone();
        let open = job::run(move || OpenedArchive::open(&opened).map(Arc::new));
        let hint = job::after(TIME_UNTIL_OPENING_IS_SLOW).map(|()| Message::OpeningIsSlow);
        let (task, handle) = Task::batch([open.map(Message::ArchiveOpened), hint]).abortable();
        self.opening = Some(Opening {
            path,
            is_slow: false,
            task: handle,
        });
        task
    }

    fn receive_opened_archive(&mut self, result: Result<Arc<OpenedArchive>, Failure>) {
        let Some(opening) = self.opening.take() else {
            return;
        };
        match result {
            Ok(archive) => {
                let path = archive.path.clone();
                self.show(Document::Archive(Box::new(archive::State::new(archive))));
                let _ = self.change_preferences(|preferences| preferences.remember(&path));
            }
            Err(failure) => {
                self.notice = Some(Failure {
                    title: format!("{} could not be opened", ui::file_name(&opening.path)),
                    ..failure
                });
            }
        }
    }

    fn press_key(&mut self, key: Key, modifiers: keyboard::Modifiers) -> Task<Message> {
        if self.is_settings_open {
            return Task::none();
        }
        if modifiers.command() && !self.is_working() {
            match key.as_ref() {
                Key::Character("o") => return self.update_start(start::Message::OpenArchive),
                Key::Character("n") => return self.update_start(start::Message::NewArchive),
                _ => {}
            }
        }
        if self.activity.is_some() {
            return Task::none();
        }
        self.update_archive(archive::Message::KeyPressed(key, modifiers))
    }

    fn update_start(&mut self, message: start::Message) -> Task<Message> {
        match message {
            start::Message::OpenArchive => dialogs::pick_archive().map(Message::ArchivePicked),
            start::Message::NewArchive => {
                self.show(Document::Compress(Box::new(compress::State::new(
                    Vec::new(),
                ))));
                Task::none()
            }
            start::Message::OpenRecent(path) => self.open(path),
            start::Message::ForgetRecent(path) => {
                self.change_preferences(|preferences| preferences.forget(&path))
            }
        }
    }

    fn update_archive(&mut self, message: archive::Message) -> Task<Message> {
        let Document::Archive(state) = &mut self.document else {
            return Task::none();
        };
        let action = state.update(message, self.modifiers);
        let task = action.task.map(Message::Archive);
        match action.instruction {
            None => task,
            Some(archive::Instruction::Leave) => {
                self.show(Document::None);
                task
            }
            Some(archive::Instruction::Test) => {
                let archive = Arc::clone(&state.archive);
                self.start(Operation::Test(archive))
            }
            Some(archive::Instruction::Extract(extraction)) => {
                let timestamps = if self.preferences.restore_modification_times {
                    Timestamps::Restore
                } else {
                    Timestamps::Ignore
                };
                self.start(Operation::Extract(extraction, timestamps))
            }
            Some(archive::Instruction::Report(failure)) => {
                self.finish(failure.into());
                task
            }
        }
    }

    fn update_compress(&mut self, message: compress::Message) -> Task<Message> {
        let Document::Compress(state) = &mut self.document else {
            return Task::none();
        };
        let action = state.update(message);
        let task = action.task.map(Message::Compress);
        match action.instruction {
            None => task,
            Some(compress::Instruction::Leave) => {
                self.show(Document::None);
                task
            }
            Some(compress::Instruction::Compress(compression)) => {
                self.start(Operation::Compress(compression))
            }
        }
    }

    fn start(&mut self, operation: Operation) -> Task<Message> {
        self.opening = None;
        self.notice = None;
        let (state, task) = working::State::start(operation);
        self.activity = Some(Activity::Working {
            state,
            closes_app: false,
        });
        task.map(Message::Working)
    }

    fn update_working(&mut self, message: working::Message) -> Task<Message> {
        let Some(Activity::Working { state, closes_app }) = &mut self.activity else {
            return Task::none();
        };
        match state.update(message) {
            None => Task::none(),
            Some(_) if *closes_app => iced::exit(),
            Some(ending) => {
                self.finish(ending);
                Task::none()
            }
        }
    }

    fn finish(&mut self, ending: Ending) {
        let opens_folder = self.preferences.open_folder_after_extracting
            && matches!(ending, Ending::Extracted { .. });
        let mut state = finished::State::new(ending);
        if opens_folder {
            state.reveal();
        }
        self.activity = Some(Activity::Finished(state));
    }

    fn update_finished(&mut self, message: finished::Message) -> Task<Message> {
        let Some(Activity::Finished(state)) = &mut self.activity else {
            return Task::none();
        };
        match message {
            finished::Message::Reveal => state.reveal(),
            finished::Message::OpenCreatedArchive(path) => return self.open(path),
            finished::Message::Back => self.activity = None,
            finished::Message::Done => self.show(Document::None),
        }
        Task::none()
    }

    pub fn view(&self) -> Element<'_, Message, Theme> {
        let content = responsive(move |size: iced::Size| {
            let page = Page { width: size.width };
            Element::from(self.page(page))
        });
        let mut layers = vec![content.into()];
        if self.is_file_hovering {
            layers.push(self.drop_hint());
        } else if let Some(opening) = self.opening.as_ref().filter(|opening| opening.is_slow) {
            layers.push(opening_hint(&opening.path));
        }
        container(stack(layers))
            .width(Fill)
            .height(Fill)
            .style(icedcn::theme::container::PageBackground)
            .into()
    }

    fn page(&self, page: Page) -> View<'_, Message> {
        let content = match (&self.activity, &self.document) {
            (Some(Activity::Working { state, .. }), _) => state.view(page).map(Message::Working),
            (Some(Activity::Finished(state)), _) => state.view(page).map(Message::Finished),
            (None, Document::None) => self.start_page(page),
            (None, Document::Archive(state)) => state.view(page).map(Message::Archive),
            (None, Document::Compress(state)) => state.view(page).map(Message::Compress),
        };
        match &self.notice {
            Some(failure) => column![notice(failure, page), content]
                .width(Fill)
                .height(Fill)
                .into(),
            None => content,
        }
    }

    fn start_page(&self, page: Page) -> View<'_, Message> {
        let recent = &self.preferences.recent_archives;
        let content = start::view(recent, page).map(Message::Start);
        let bar = container(
            row![
                container(text(APP_NAME).semibold().selectable(false)).width(Fill),
                self.settings(),
            ]
            .align_y(Center)
            .width(Fill),
        )
        .padding([12.0, page.padding()])
        .width(Fill);
        column![bar, content].width(Fill).height(Fill).into()
    }

    fn settings(&self) -> View<'_, Message> {
        dialog(
            |dialog| {
                dialog.trigger(
                    button(Icon::Settings.view(16.0))
                        .square()
                        .style(button::Ghost),
                )
            },
            move |_| {
                let appearance = segmented(
                    appearance_id(self.preferences.appearance),
                    [Appearance::System, Appearance::Light, Appearance::Dark].map(|appearance| {
                        segmented::item(
                            appearance_id(appearance),
                            appearance_label(appearance),
                            Message::AppearanceChosen(appearance),
                        )
                    }),
                )
                .width(Fill);
                column![
                    text("Settings").semibold(),
                    column![text("Appearance").medium(), appearance]
                        .spacing(8)
                        .width(Fill),
                    setting(
                        "Open the folder after extracting",
                        "Shows the extracted files as soon as they are ready.",
                        self.preferences.open_folder_after_extracting,
                        Message::OpenFolderToggled,
                    ),
                    setting(
                        "Keep modification times",
                        "Slower for archives with many small files.",
                        self.preferences.restore_modification_times,
                        Message::TimestampsToggled,
                    ),
                ]
                .spacing(20)
                .width(Fill)
            },
        )
        .open(self.is_settings_open)
        .on_open_change(Message::SettingsToggled)
        .into()
    }

    fn drop_hint(&self) -> View<'_, Message> {
        let hint = match (&self.activity, &self.document) {
            (Some(Activity::Working { .. }), _) => "Wait until this is finished",
            (None, Document::Compress(_)) => "Drop to add to the archive",
            _ => "Drop to open a ZIP or compress files",
        };
        center(
            column![
                ui::icon_tile(Icon::Download, Bg::Primary, Fg::PrimaryForeground),
                text(hint).semibold(),
            ]
            .spacing(12)
            .align_x(Center),
        )
        .style(icedcn::theme::container::PageBackground)
        .into()
    }
}

fn notice(failure: &Failure, page: Page) -> View<'_, Message> {
    container(
        alert()
            .icon(Icon::CircleAlert.view(16.0))
            .title(failure.title.as_str())
            .description(failure.detail.as_str())
            .style(alert::Destructive)
            .action(ui::icon_button(
                Icon::X,
                "Dismiss",
                Message::NoticeDismissed,
            )),
    )
    .padding([12.0, page.padding()])
    .width(Fill)
    .into()
}

fn opening_hint<'a>(path: &Path) -> View<'a, Message> {
    container(
        container(text(format!("Opening {}\u{2026}", ui::file_name(path))).style(Muted))
            .padding([8, 16])
            .style(icedcn::theme::container::Card + radius(radius::LG)),
    )
    .width(Fill)
    .height(Fill)
    .align_x(Center)
    .align_y(icedcn::Bottom)
    .padding(24)
    .into()
}

fn setting<'a>(
    label: &'a str,
    description: &'a str,
    is_on: bool,
    on_change: fn(bool) -> Message,
) -> View<'a, Message> {
    field(switch().checked(is_on).on_checked_change(on_change))
        .orientation(icedcn::Horizontal)
        .control_last()
        .label(label)
        .description(description)
        .width(Fill)
        .into()
}

fn appearance_id(appearance: Appearance) -> Id {
    Id::new(appearance_label(appearance))
}

fn appearance_label(appearance: Appearance) -> &'static str {
    match appearance {
        Appearance::System => "System",
        Appearance::Light => "Light",
        Appearance::Dark => "Dark",
    }
}
