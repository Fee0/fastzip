use std::collections::HashSet;
use std::path::{Path, PathBuf};

use fastzip_core::{
    ExistingFiles, Level, archive_name_from_input, default_archive_name, format_size,
};
use icedcn::theme::text::Muted;
use icedcn::widget::text::Ellipsis;
use icedcn::widget::{
    Id, alert_dialog, button, collapsible, column, container, empty, field, input, row, scrollable,
    segmented, select, separator, space, text,
};
use icedcn::{Center, Fill, View};

use crate::action::Action;
use crate::dialogs;
use crate::icon::Icon;
use crate::operation::Compression;
use crate::ui::{self, Page};

const NAME_FOR_SEVERAL_INPUTS: &str = "Archive.zip";
const MOST_SHOWN_INPUTS: usize = 200;
const OPTIONS_WIDTH: f32 = 320.0;

#[derive(Clone, Debug)]
pub enum Message {
    Back,
    AddFiles,
    AddFolders,
    Added(Vec<PathBuf>),
    Remove(usize),
    NameChanged(String),
    ChangeFolder,
    FolderPicked(Option<PathBuf>),
    LevelChosen(Level),
    LevelNumberChosen(String),
    ExclusionsChanged(String),
    AdvancedToggled(bool),
    Create,
    ReplaceConfirmed,
    ReplaceDismissed,
}

pub enum Instruction {
    Leave,
    Compress(Compression),
}

enum InputKind {
    Folder,
    File { size: u64 },
    Unreadable,
}

struct InputItem {
    path: PathBuf,
    kind: InputKind,
}

impl InputItem {
    fn new(path: PathBuf) -> Self {
        let kind = match path.metadata() {
            Ok(metadata) if metadata.is_dir() => InputKind::Folder,
            Ok(metadata) => InputKind::File {
                size: metadata.len(),
            },
            Err(_) => InputKind::Unreadable,
        };
        Self { path, kind }
    }
}

enum Name {
    Suggested(String),
    Typed(String),
}

impl Name {
    fn as_str(&self) -> &str {
        match self {
            Self::Suggested(name) | Self::Typed(name) => name,
        }
    }
}

pub struct State {
    inputs: Vec<InputItem>,
    name: Name,
    folder: Option<PathBuf>,
    level: Level,
    exclusions: String,
    is_advanced_open: bool,
    replace_question: Option<String>,
}

impl State {
    pub fn new(paths: Vec<PathBuf>) -> Self {
        let mut state = Self {
            inputs: Vec::new(),
            name: Name::Suggested(String::new()),
            folder: None,
            level: Level::default(),
            exclusions: String::new(),
            is_advanced_open: false,
            replace_question: None,
        };
        state.add(paths);
        state
    }

    pub fn add(&mut self, paths: Vec<PathBuf>) {
        let mut known: HashSet<PathBuf> =
            self.inputs.iter().map(|input| input.path.clone()).collect();
        for path in paths {
            let path = std::path::absolute(&path).unwrap_or(path);
            if known.insert(path.clone()) {
                self.inputs.push(InputItem::new(path));
            }
        }
        self.suggest_name();
        self.replace_question = None;
        if self.folder.is_none() {
            self.folder = self
                .inputs
                .first()
                .and_then(|input| input.path.parent())
                .map(Path::to_path_buf);
        }
    }

    fn suggest_name(&mut self) {
        if let Name::Suggested(name) = &mut self.name {
            *name = match self.inputs.as_slice() {
                [] => String::new(),
                [input] => default_archive_name(&input.path)
                    .map_or(NAME_FOR_SEVERAL_INPUTS.into(), |name| {
                        name.to_string_lossy().into_owned()
                    }),
                _ => NAME_FOR_SEVERAL_INPUTS.to_owned(),
            };
        }
    }

    fn name_problem(&self) -> Option<&'static str> {
        if self.name.as_str().trim().is_empty() {
            Some("Enter a name for the archive.")
        } else if archive_name_from_input(self.name.as_str()).is_none() {
            Some("A file cannot have this name. Avoid / \\ : * ? \" < > |")
        } else {
            None
        }
    }

    fn archive_path(&self) -> Option<PathBuf> {
        if self.inputs.is_empty() {
            return None;
        }
        let name = archive_name_from_input(self.name.as_str())?;
        Some(self.folder.as_ref()?.join(name))
    }

    pub fn update(&mut self, message: Message) -> Action<Instruction, Message> {
        match message {
            Message::Back => return Action::instruction(Instruction::Leave),
            Message::AddFiles => return Action::task(dialogs::pick_files().map(Message::Added)),
            Message::AddFolders => {
                return Action::task(dialogs::pick_folders().map(Message::Added));
            }
            Message::Added(paths) => self.add(paths),
            Message::Remove(index) => {
                if index < self.inputs.len() {
                    self.inputs.remove(index);
                    self.suggest_name();
                }
            }
            Message::NameChanged(name) => self.name = Name::Typed(name),
            Message::ChangeFolder => {
                let current = self.folder.clone().unwrap_or_default();
                return Action::task(
                    dialogs::pick_destination("Save archive in", &current)
                        .map(Message::FolderPicked),
                );
            }
            Message::FolderPicked(folder) => {
                if folder.is_some() {
                    self.folder = folder;
                    self.replace_question = None;
                }
            }
            Message::LevelChosen(level) => self.level = level,
            Message::LevelNumberChosen(number) => {
                if let Some(level) = Level::all().find(|&level| level_number(level) == number) {
                    self.level = level;
                }
            }
            Message::ExclusionsChanged(exclusions) => self.exclusions = exclusions,
            Message::AdvancedToggled(is_open) => self.is_advanced_open = is_open,
            Message::Create => {
                if let Some(archive) = self.archive_path() {
                    if archive.symlink_metadata().is_err() {
                        return self.create(ExistingFiles::Fail);
                    }
                    self.replace_question = Some(format!(
                        "\u{201C}{}\u{201D} is already in this folder. Replacing it deletes the old archive.",
                        ui::file_name(&archive)
                    ));
                }
            }
            Message::ReplaceConfirmed => {
                if self.replace_question.take().is_some() {
                    return self.create(ExistingFiles::Overwrite);
                }
            }
            Message::ReplaceDismissed => self.replace_question = None,
        }
        Action::none()
    }

    fn create(&self, existing: ExistingFiles) -> Action<Instruction, Message> {
        let Some(archive) = self.archive_path() else {
            return Action::none();
        };
        let excluded = self
            .exclusions
            .split(',')
            .map(str::trim)
            .filter(|pattern| !pattern.is_empty())
            .map(str::to_owned)
            .collect();
        Action::instruction(Instruction::Compress(Compression {
            inputs: self.inputs.iter().map(|input| input.path.clone()).collect(),
            archive,
            level: self.level,
            excluded,
            existing,
        }))
    }

    pub fn view(&self, page: Page) -> View<'_, Message> {
        let title = text("New archive").semibold();
        let content: View<'_, Message> = if page.is_narrow() {
            scrollable(
                container(
                    column![self.input_section(), self.options()]
                        .spacing(24)
                        .width(Fill),
                )
                .padding(page.padding())
                .width(Fill),
            )
            .width(Fill)
            .height(Fill)
            .into()
        } else {
            row![
                scrollable(
                    container(self.input_section())
                        .padding(page.padding())
                        .width(Fill)
                )
                .width(Fill)
                .height(Fill),
                separator().orientation(icedcn::Vertical),
                scrollable(
                    container(self.options())
                        .padding(page.padding())
                        .width(Fill)
                )
                .width(OPTIONS_WIDTH)
                .height(Fill),
            ]
            .width(Fill)
            .height(Fill)
            .into()
        };
        column![
            ui::header(
                page,
                Message::Back,
                title.into(),
                space::horizontal().width(0).into()
            ),
            separator(),
            content,
            separator(),
            self.footer(page),
            self.replace_dialog(),
        ]
        .width(Fill)
        .height(Fill)
        .into()
    }

    fn input_section(&self) -> View<'_, Message> {
        let actions = row![
            ui::small_button("Add files").on_press(Message::AddFiles),
            ui::small_button("Add folders").on_press(Message::AddFolders),
        ]
        .spacing(8);
        let heading = row![
            container(text(ui::count(self.inputs.len() as u64, "item", "items")).medium())
                .width(Fill),
            actions,
        ]
        .align_y(Center)
        .width(Fill);
        let list: View<'_, Message> = if self.inputs.is_empty() {
            container(
                empty::empty()
                    .media(empty::media(Icon::FilePlus.view(20.0)).style(empty::Icon))
                    .title("Nothing to compress yet")
                    .description(
                        "Drop files and folders here, or add them with the buttons above.",
                    ),
            )
            .center_x(Fill)
            .into()
        } else {
            let hidden = self.inputs.len().saturating_sub(MOST_SHOWN_INPUTS);
            let mut rows = column(
                self.inputs
                    .iter()
                    .take(MOST_SHOWN_INPUTS)
                    .enumerate()
                    .map(|(index, input)| input_row(index, input)),
            )
            .spacing(4)
            .width(Fill);
            if hidden > 0 {
                let more = format!("and {} more", ui::count(hidden as u64, "item", "items"));
                rows = rows.push(text::xs(more).style(Muted).into());
            }
            rows.into()
        };
        column![heading, list].spacing(12).width(Fill).into()
    }

    fn options(&self) -> View<'_, Message> {
        let name = field(
            input("Archive.zip")
                .value(self.name.as_str())
                .on_input(Message::NameChanged)
                .on_submit(Message::Create)
                .width(Fill),
        )
        .label("Name")
        .error_maybe(self.name_problem().filter(|_| !self.inputs.is_empty()))
        .width(Fill);
        let folder = self.folder.as_deref();
        let location = column![
            text("Save in").medium(),
            row![
                match folder {
                    Some(folder) => ui::path_line(folder),
                    None => ui::one_line("Choose a folder", Ellipsis::End),
                }
                .style(Muted),
                ui::small_button("Change").on_press(Message::ChangeFolder),
            ]
            .spacing(12)
            .align_y(Center)
            .width(Fill),
        ]
        .spacing(8)
        .width(Fill);
        let presets = segmented(
            level_id(self.level),
            [
                ("Fast", Level::FASTEST),
                ("Balanced", Level::default()),
                ("Smallest", Level::SMALLEST),
            ]
            .map(|(label, level)| {
                segmented::item(level_id(level), label, Message::LevelChosen(level))
            }),
        )
        .width(Fill);
        let compression = column![text("Compression").medium(), presets]
            .spacing(8)
            .width(Fill);
        column![name, location, compression, self.advanced()]
            .spacing(20)
            .width(Fill)
            .into()
    }

    fn advanced(&self) -> View<'_, Message> {
        collapsible(move |section| {
            let level = select(
                Level::all().map(|level| select::item(level_number(level), level_label(level))),
            )
            .value(level_number(self.level))
            .on_value_change(Message::LevelNumberChosen)
            .width(Fill);
            let exclusions = input("*.tmp, node_modules")
                .value(self.exclusions.as_str())
                .on_input(Message::ExclusionsChanged)
                .width(Fill);
            column![
                section
                    .trigger(button![section.indicator(), text("Advanced")].style(button::Ghost)),
                section.content(
                    column![
                        field(level).label("Exact level").width(Fill),
                        field(exclusions)
                            .label("Leave out")
                            .description("Names or patterns, separated by commas.")
                            .width(Fill),
                    ]
                    .spacing(16)
                    .padding([8, 0])
                    .width(Fill)
                ),
            ]
            .width(Fill)
        })
        .open(self.is_advanced_open)
        .on_open_change(Message::AdvancedToggled)
        .width(Fill)
        .into()
    }

    fn footer(&self, page: Page) -> View<'_, Message> {
        let create = ui::labelled_button(Icon::Archive, "Create archive")
            .disabled(self.archive_path().is_none())
            .on_press(Message::Create);
        let create = if page.is_narrow() {
            create.width(Fill)
        } else {
            create
        };
        container(create)
            .padding([12.0, page.padding()])
            .width(Fill)
            .align_x(icedcn::Right)
            .style(ui::footer_bar)
            .into()
    }

    fn replace_dialog(&self) -> View<'_, Message> {
        let question = self.replace_question.as_deref().unwrap_or_default();
        alert_dialog(
            |_| space::horizontal().width(0).height(0),
            move |dialog| {
                column![
                    dialog.header("Replace the archive?", question),
                    dialog.footer([
                        View::from(dialog.cancel(button("Cancel").style(button::Outline))),
                        View::from(
                            dialog.action(button("Replace").on_press(Message::ReplaceConfirmed)),
                        ),
                    ]),
                ]
                .width(Fill)
            },
        )
        .open(self.replace_question.is_some())
        .on_open_change(|_| Message::ReplaceDismissed)
        .into()
    }
}

fn input_row(index: usize, input: &InputItem) -> View<'_, Message> {
    let (icon, detail) = match input.kind {
        InputKind::Folder => (Icon::Folder, "Folder".to_owned()),
        InputKind::File { size } => (Icon::File, format_size(size)),
        InputKind::Unreadable => (Icon::TriangleAlert, "Cannot be read".to_owned()),
    };
    row![
        icon.view(16.0).style(Muted),
        column![
            ui::one_line(ui::file_name(&input.path), Ellipsis::Middle),
            ui::path_line(input.path.parent().unwrap_or(&input.path))
                .size(text::size::XS)
                .style(Muted),
        ]
        .spacing(2)
        .width(Fill),
        text::xs(detail).style(Muted).selectable(false),
        ui::icon_button(Icon::X, "Remove", Message::Remove(index)),
    ]
    .spacing(12)
    .align_y(Center)
    .width(Fill)
    .into()
}

fn level_label(level: Level) -> String {
    let number = level.number();
    let description = if level == Level::STORE {
        " (no compression)"
    } else if level == Level::FASTEST {
        " (fastest)"
    } else if level == Level::default() {
        " (balanced)"
    } else if level == Level::SMALLEST {
        " (smallest)"
    } else {
        ""
    };
    format!("{number}{description}")
}

fn level_number(level: Level) -> String {
    level.number().to_string()
}

fn level_id(level: Level) -> Id {
    Id::from(level_number(level))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn created(state: &mut State) -> Option<Compression> {
        match state.update(Message::Create).instruction {
            Some(Instruction::Compress(compression)) => Some(compression),
            _ => None,
        }
    }

    #[test]
    fn the_suggested_name_follows_the_inputs_until_one_is_typed() {
        let folder = tempfile::tempdir().unwrap();
        let mut state = State::new(vec![folder.path().join("a.txt")]);
        assert_eq!(state.name.as_str(), "a.txt.zip");
        state.add(vec![folder.path().join("b"), folder.path().join("b")]);
        assert_eq!(state.inputs.len(), 2);
        assert_eq!(state.name.as_str(), NAME_FOR_SEVERAL_INPUTS);
        let _ = state.update(Message::NameChanged("mine".to_owned()));
        let _ = state.update(Message::Remove(0));
        let compression = created(&mut state).unwrap();
        assert_eq!(compression.archive, folder.path().join("mine.zip"));
        assert_eq!(compression.inputs, [folder.path().join("b")]);
    }

    #[test]
    fn an_existing_archive_is_only_replaced_after_asking() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.zip"), "old").unwrap();
        let mut state = State::new(vec![folder.path().join("a")]);
        assert!(created(&mut state).is_none());
        assert!(state.replace_question.is_some());
        let action = state.update(Message::ReplaceConfirmed);
        let Some(Instruction::Compress(compression)) = action.instruction else {
            panic!("confirming starts the compression");
        };
        assert_eq!(compression.existing, ExistingFiles::Overwrite);
    }

    #[test]
    fn an_archive_needs_a_usable_name() {
        for name in ["", "../a"] {
            let mut state = State::new(vec![PathBuf::from("a")]);
            let _ = state.update(Message::NameChanged(name.to_owned()));
            assert!(state.name_problem().is_some());
            assert!(created(&mut state).is_none(), "{name}");
        }
    }
}
