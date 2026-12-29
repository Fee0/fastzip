use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use fastzip_core::{CancelToken, ExistingFiles, ExtractionFolder, FolderId, format_size};
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::widget::operation::{self, Animation, scrollable::AbsoluteOffset};
use iced::widget::vertical_slider;
use iced::{Task, mouse, task};
use icedcn::theme::container::Transparent;
use icedcn::theme::text::Muted;
use icedcn::theme::{Bg, Fg};
use icedcn::widget::input_group::addon;
use icedcn::widget::scrollable::{Direction as ScrollDirection, Scrollbar, Viewport};
use icedcn::widget::text::Ellipsis;
use icedcn::widget::{
    Id, alert_dialog, breadcrumb, button, checkbox, column, container, empty, input, input_group,
    mouse_area, responsive, row, scrollable, separator, space, stack, text, tooltip,
};
use icedcn::{Center, Element, Fill, Size, View, radius};

use crate::action::Action;
use crate::dialogs;
use crate::failure::Failure;
use crate::icon::Icon;
use crate::job;
use crate::listing::{Column, Direction, Item, OpenedArchive, Sort};
use crate::operation::Extraction;
use crate::ui::{self, Page};

const ROW_HEIGHT: f32 = 36.0;
const HIDDEN_ROWS_KEPT_READY: usize = 6;
const LIST_ID: &str = "entries";
pub const SEARCH_ID: &str = "search";
const SIZE_WIDTH: f32 = 90.0;
const COMPRESSED_WIDTH: f32 = 100.0;
const MODIFIED_WIDTH: f32 = 130.0;
const LIST_WIDTH_FOR_MODIFIED: f32 = 540.0;
const LIST_WIDTH_FOR_COMPRESSED: f32 = 680.0;
const SCROLLBAR_WIDTH: f32 = 8.0;
const MOST_SHOWN_PARENT_FOLDERS: usize = 3;
const NARROW_MOST_SHOWN_PARENT_FOLDERS: usize = 1;
const LONGEST_FOLDER_NAME_IN_PATH: usize = 24;
const SEARCH_WIDTH: f32 = 240.0;

#[derive(Clone, Debug)]
pub enum Message {
    Back,
    OpenFolder(FolderId),
    SearchChanged(String),
    SortBy(Column),
    RowPressed(usize),
    RowActivated(usize),
    RowHovered(usize),
    RowLeft(usize),
    RowChecked(usize, bool),
    AllChecked(bool),
    Scrolled(Viewport),
    ScrollbarMoved(f32),
    KeyPressed(Key, Modifiers),
    ChangeDestination,
    DestinationPicked(Option<PathBuf>),
    Test,
    Extract,
    ConflictSearched(Result<Option<PathBuf>, Failure>),
    ConflictResolved(ExistingFiles),
    ConflictDismissed,
}

pub enum Instruction {
    Leave,
    Extract(Extraction),
    Test,
    Report(Failure),
}

struct RunningSearch {
    extraction: Extraction,
    cancel: CancelToken,
    task: task::Handle,
}

impl Drop for RunningSearch {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.task.abort();
    }
}

pub struct State {
    pub archive: Arc<OpenedArchive>,
    destination: ExtractionFolder,
    folder: FolderId,
    search: String,
    sort: Sort,
    items: Vec<Item>,
    selected: HashSet<Item>,
    cursor: Option<usize>,
    range_start: Option<usize>,
    hovered: Option<usize>,
    scroll_offset: f32,
    list_height: Option<f32>,
    running_search: Option<RunningSearch>,
    conflict: Option<Conflict>,
}

struct Conflict {
    description: String,
    extraction: Extraction,
}

impl State {
    pub fn new(archive: Arc<OpenedArchive>) -> Self {
        let mut state = Self {
            destination: archive.suggested_folder.clone(),
            archive,
            folder: FolderId::ROOT,
            search: String::new(),
            sort: Sort::default(),
            items: Vec::new(),
            selected: HashSet::new(),
            cursor: None,
            range_start: None,
            hovered: None,
            scroll_offset: 0.0,
            list_height: None,
            running_search: None,
            conflict: None,
        };
        state.list_items();
        state
    }

    fn list_items(&mut self) {
        let search = self.search.trim();
        self.items = if search.is_empty() {
            self.archive.items_in(self.folder, self.sort)
        } else {
            self.archive.items_matching(self.folder, search, self.sort)
        };
        self.cursor = None;
        self.range_start = None;
        self.hovered = None;
    }

    fn show_from_the_top(&mut self) -> Action<Instruction, Message> {
        self.list_items();
        self.selected.clear();
        self.scroll_offset = 0.0;
        Action::task(scroll_list_to(0.0))
    }

    pub fn update(
        &mut self,
        message: Message,
        modifiers: Modifiers,
    ) -> Action<Instruction, Message> {
        match message {
            Message::Back => return Action::instruction(Instruction::Leave),
            Message::OpenFolder(folder) => return self.open_folder(folder),
            Message::SearchChanged(search) => {
                self.search = search;
                return self.show_from_the_top();
            }
            Message::SortBy(column) => {
                self.sort = self.sort.after_clicking(column);
                self.list_items();
            }
            Message::RowPressed(index) => self.press_row(index, modifiers),
            Message::RowActivated(index) => return self.activate_row(index),
            Message::RowHovered(index) => self.hovered = Some(index),
            Message::RowLeft(index) => {
                if self.hovered == Some(index) {
                    self.hovered = None;
                }
            }
            Message::RowChecked(index, is_checked) => {
                if let Some(&item) = self.items.get(index) {
                    self.set_selected(item, is_checked);
                    self.cursor = Some(index);
                    self.range_start = Some(index);
                }
            }
            Message::AllChecked(is_checked) => self.select_all(is_checked),
            Message::Scrolled(viewport) => {
                self.scroll_offset = viewport.absolute_offset().y;
                self.list_height = Some(viewport.bounds.height);
            }
            Message::ScrollbarMoved(offset) => {
                self.scroll_offset = offset;
                return Action::task(scroll_list_to(offset));
            }
            Message::KeyPressed(key, modifiers) => {
                return self.press_key(&key, modifiers);
            }
            Message::ChangeDestination => {
                return Action::task(
                    dialogs::pick_destination("Extract to", self.destination.shown())
                        .map(Message::DestinationPicked),
                );
            }
            Message::DestinationPicked(folder) => {
                if let Some(folder) = folder {
                    self.destination = ExtractionFolder::exactly(folder);
                }
            }
            Message::Test => {
                self.running_search = None;
                return Action::instruction(Instruction::Test);
            }
            Message::Extract => return self.search_for_conflicts(),
            Message::ConflictSearched(found) => {
                let Some(search) = self.running_search.take() else {
                    return Action::none();
                };
                let extraction = search.extraction.clone();
                match found {
                    Ok(None) => return Action::instruction(Instruction::Extract(extraction)),
                    Ok(Some(path)) => {
                        let description = format!(
                            "\u{201C}{}\u{201D} and maybe other files are already in {}.",
                            ui::file_name(&path),
                            ui::file_name(extraction.folder.shown()),
                        );
                        self.conflict = Some(Conflict {
                            description,
                            extraction,
                        });
                    }
                    Err(failure) => return Action::instruction(Instruction::Report(failure)),
                }
            }
            Message::ConflictResolved(existing) => {
                if let Some(Conflict { extraction, .. }) = self.conflict.take() {
                    let extraction = Extraction {
                        existing,
                        ..extraction
                    };
                    return Action::instruction(Instruction::Extract(extraction));
                }
            }
            Message::ConflictDismissed => self.conflict = None,
        }
        Action::none()
    }

    fn open_folder(&mut self, folder: FolderId) -> Action<Instruction, Message> {
        self.folder = folder;
        self.search.clear();
        self.show_from_the_top()
    }

    fn set_selected(&mut self, item: Item, is_selected: bool) {
        if is_selected {
            self.selected.insert(item);
        } else {
            self.selected.remove(&item);
        }
    }

    fn select_all(&mut self, is_selected: bool) {
        self.selected.clear();
        if is_selected {
            self.selected.extend(&self.items);
        }
    }

    fn press_row(&mut self, index: usize, modifiers: Modifiers) {
        match self.items.get(index) {
            Some(&item) if modifiers.command() && !modifiers.shift() => {
                self.set_selected(item, !self.selected.contains(&item));
                self.range_start = Some(index);
                self.cursor = Some(index);
            }
            Some(&item) => self.select_row(index, item, modifiers),
            None => {}
        }
    }

    fn select_row(&mut self, index: usize, item: Item, modifiers: Modifiers) {
        if modifiers.shift() {
            self.select_range_to(index);
        } else {
            self.selected = HashSet::from([item]);
            self.range_start = Some(index);
        }
        self.cursor = Some(index);
    }

    fn select_range_to(&mut self, index: usize) {
        let start = *self.range_start.get_or_insert(index);
        let range = start.min(index)..=start.max(index);
        self.selected = self.items[range].iter().copied().collect();
    }

    fn activate_row(&mut self, index: usize) -> Action<Instruction, Message> {
        match self.items.get(index) {
            Some(&Item::Folder(folder)) => self.open_folder(folder),
            _ => Action::none(),
        }
    }

    fn press_key(&mut self, key: &Key, modifiers: Modifiers) -> Action<Instruction, Message> {
        if self.running_search.is_some() || self.conflict.is_some() {
            return Action::none();
        }
        let rows_per_page = self.list_height.map_or(self.items.len(), |height| {
            ((height / ROW_HEIGHT) as usize).max(1)
        });
        let last = self.items.len().saturating_sub(1);
        let target = match key {
            Key::Named(Named::ArrowDown) => self.cursor.map_or(0, |cursor| cursor + 1),
            Key::Named(Named::ArrowUp) => self.cursor.map_or(0, |cursor| cursor.saturating_sub(1)),
            Key::Named(Named::PageDown) => self.cursor.unwrap_or(0) + rows_per_page,
            Key::Named(Named::PageUp) => self.cursor.unwrap_or(0).saturating_sub(rows_per_page),
            Key::Named(Named::Home) => 0,
            Key::Named(Named::End) => last,
            Key::Named(Named::Enter) => {
                return match self.cursor {
                    Some(cursor) => self.activate_row(cursor),
                    None => Action::none(),
                };
            }
            Key::Named(Named::Backspace) => {
                return match self.archive.tree.folder(self.folder).parent() {
                    Some(parent) => self.open_folder(parent),
                    None => Action::none(),
                };
            }
            Key::Named(Named::Escape) => {
                if self.search.is_empty() {
                    self.selected.clear();
                    return Action::none();
                }
                self.search.clear();
                return self.show_from_the_top();
            }
            Key::Character(character) if modifiers.command() => {
                match character.to_lowercase().as_str() {
                    "a" => self.select_all(true),
                    "e" => return self.search_for_conflicts(),
                    "f" => return Action::task(operation::focus(Id::new(SEARCH_ID))),
                    _ => {}
                }
                return Action::none();
            }
            _ => return Action::none(),
        };
        self.move_cursor_to(target.min(last), modifiers)
    }

    fn move_cursor_to(
        &mut self,
        index: usize,
        modifiers: Modifiers,
    ) -> Action<Instruction, Message> {
        let Some(&item) = self.items.get(index) else {
            return Action::none();
        };
        self.select_row(index, item, modifiers);
        let Some(list_height) = self.list_height else {
            return Action::none();
        };
        let row_top = index as f32 * ROW_HEIGHT;
        let lowest_offset = (row_top + ROW_HEIGHT - list_height).clamp(0.0, row_top);
        let offset = self.scroll_offset.clamp(lowest_offset, row_top);
        if offset == self.scroll_offset {
            return Action::none();
        }
        self.scroll_offset = offset;
        Action::task(scroll_list_to(offset))
    }

    fn extraction(&self, existing: ExistingFiles) -> Extraction {
        Extraction {
            archive: Arc::clone(&self.archive),
            selection: (!self.selected.is_empty()).then(|| self.selected.iter().copied().collect()),
            folder: self.destination.clone(),
            existing,
        }
    }

    fn search_for_conflicts(&mut self) -> Action<Instruction, Message> {
        if self.running_search.is_some() || self.conflict.is_some() {
            return Action::none();
        }
        let extraction = self.extraction(ExistingFiles::Fail);
        let cancel = CancelToken::new();
        let search_cancel = cancel.clone();
        let searched = extraction.clone();
        let (search, task) = job::run(move || searched.first_existing(&search_cancel)).abortable();
        self.running_search = Some(RunningSearch {
            extraction,
            cancel,
            task,
        });
        Action::task(search.map(Message::ConflictSearched))
    }

    pub fn view(&self, page: Page) -> View<'_, Message> {
        column![
            ui::header(page, Message::Back, self.title(), damage_check_button()),
            separator(),
            self.navigation(page),
            separator(),
            self.list(page),
            separator(),
            self.footer(page),
            self.conflict_dialog(),
        ]
        .width(Fill)
        .height(Fill)
        .into()
    }

    fn title(&self) -> View<'_, Message> {
        let root = self.archive.tree.folder(FolderId::ROOT);
        let facts = format!(
            "{}, {} compressed to {}",
            ui::count(root.file_count(), "file", "files"),
            format_size(root.size()),
            format_size(self.archive.archive.file_len()),
        );
        column![
            ui::one_line(ui::file_name(&self.archive.path), Ellipsis::Middle).semibold(),
            ui::one_line(facts, Ellipsis::End)
                .size(text::size::XS)
                .style(Muted),
        ]
        .spacing(2)
        .width(Fill)
        .into()
    }

    fn navigation(&self, page: Page) -> View<'_, Message> {
        let mut search = input_group(
            input("Search")
                .id(SEARCH_ID)
                .value(self.search.as_str())
                .on_input(Message::SearchChanged),
        )
        .addon(addon(Icon::Search.view(16.0)));
        if !self.search.is_empty() {
            search = search.addon(
                addon(
                    button(Icon::X.view(14.0))
                        .size(Size::Xs)
                        .square()
                        .style(button::Ghost)
                        .on_press(Message::SearchChanged(String::new())),
                )
                .align(input_group::Align::InlineEnd),
            );
        }
        let folders = container(self.breadcrumb(page)).width(Fill).clip(true);
        let bar: View<'_, Message> = if page.is_narrow() {
            column![search, folders].spacing(8).width(Fill).into()
        } else {
            row![folders, container(search).width(SEARCH_WIDTH)]
                .spacing(16)
                .align_y(Center)
                .width(Fill)
                .into()
        };
        container(bar)
            .padding([8.0, page.padding()])
            .width(Fill)
            .into()
    }

    fn breadcrumb(&self, page: Page) -> View<'_, Message> {
        let lineage = self.archive.tree.lineage(self.folder);
        let most_shown_parents = if page.is_narrow() {
            NARROW_MOST_SHOWN_PARENT_FOLDERS
        } else {
            MOST_SHOWN_PARENT_FOLDERS
        };
        let parents = lineage.len() - 1;
        let first_shown = parents.saturating_sub(most_shown_parents);
        let name_of = |id: FolderId, name: &str| {
            if id == FolderId::ROOT {
                "All files".to_owned()
            } else {
                shortened(name)
            }
        };
        let mut parts = Vec::new();
        if first_shown > 0 {
            parts.push(breadcrumb::link(
                name_of(FolderId::ROOT, ""),
                Message::OpenFolder(FolderId::ROOT),
            ));
        }
        if first_shown > 1 {
            let (hidden_parent, _) = lineage[first_shown - 1];
            parts.push(breadcrumb::link(
                "\u{2026}".to_owned(),
                Message::OpenFolder(hidden_parent),
            ));
        }
        for &(id, name) in &lineage[first_shown..parents] {
            parts.push(breadcrumb::link(name_of(id, name), Message::OpenFolder(id)));
        }
        let (id, name) = lineage[parents];
        parts.push(breadcrumb::page(name_of(id, name)));
        breadcrumb::breadcrumb(parts)
            .separator(|| Icon::ChevronRight.view(14.0))
            .into()
    }

    fn list(&self, page: Page) -> View<'_, Message> {
        if self.items.is_empty() {
            return self.empty_list();
        }
        let list = responsive(move |size: iced::Size| {
            let columns = Columns::fitting(size.width);
            let view: View<'_, Message> = column![
                self.list_header(columns, page),
                separator(),
                responsive(move |size: iced::Size| {
                    Element::from(self.rows(columns, page, size.height))
                }),
            ]
            .width(Fill)
            .height(Fill)
            .into();
            Element::from(view)
        });
        list.into()
    }

    fn empty_list(&self) -> View<'_, Message> {
        let (title, description) = if self.search.is_empty() {
            ("Nothing here", "This folder is empty.")
        } else {
            ("No matches", "Nothing in this folder has a name like that.")
        };
        container(
            empty::empty()
                .media(empty::media(Icon::Search.view(20.0)).style(empty::Icon))
                .title(title)
                .description(description),
        )
        .center(Fill)
        .into()
    }

    fn list_header(&self, columns: Columns, page: Page) -> View<'_, Message> {
        let is_everything_selected = self.selected.len() == self.items.len();
        let mut cells = row![
            checkbox()
                .checked(is_everything_selected)
                .on_checked_change(Message::AllChecked),
            container(self.column_title("Name", Column::Name)).width(Fill),
        ]
        .spacing(12)
        .align_y(Center)
        .width(Fill);
        if columns.has_modified {
            let title = self.column_title("Modified", Column::Modified);
            cells = cells.push(container(title).width(MODIFIED_WIDTH).into());
        }
        if columns.has_compressed {
            let title = self.column_title("Compressed", Column::Compressed);
            cells = cells.push(right_aligned(title, COMPRESSED_WIDTH));
        }
        cells = cells.push(right_aligned(
            self.column_title("Size", Column::Size),
            SIZE_WIDTH,
        ));
        container(cells)
            .padding([0.0, page.padding()])
            .center_y(ROW_HEIGHT)
            .width(Fill)
            .into()
    }

    fn column_title(&self, label: &'static str, column: Column) -> View<'_, Message> {
        let mut content = row![text::xs(label).medium().selectable(false)]
            .spacing(4)
            .align_y(Center);
        if self.sort.column == column {
            let arrow = match self.sort.direction {
                Direction::Ascending => Icon::ArrowUp,
                Direction::Descending => Icon::ArrowDown,
            };
            content = content.push(arrow.view(12.0).into());
        }
        button(View::from(content))
            .size(Size::Xs)
            .padding(0)
            .style(button::Link + Fg::MutedForeground)
            .on_press(Message::SortBy(column))
            .into()
    }

    fn rows(&self, columns: Columns, page: Page, height: f32) -> View<'_, Message> {
        let content_height = self.items.len() as f32 * ROW_HEIGHT;
        let largest_offset = (content_height - height).max(0.0);
        let offset = self.scroll_offset.min(largest_offset);
        let first = ((offset / ROW_HEIGHT) as usize)
            .saturating_sub(HIDDEN_ROWS_KEPT_READY)
            .min(self.items.len());
        let shown = (height / ROW_HEIGHT).ceil() as usize + 2 * HIDDEN_ROWS_KEPT_READY;
        let end = (first + shown).min(self.items.len());
        let rows_below = self.items.len() - end;
        let visible = (first..end).map(|index| self.row(index, columns, page));
        let content = column![
            space::vertical().height(first as f32 * ROW_HEIGHT),
            column(visible).width(Fill),
            space::vertical().height(rows_below as f32 * ROW_HEIGHT),
        ]
        .width(Fill);
        let has_usable_handle =
            height * height / content_height >= f32::from(ui::SHORTEST_SCROLLBAR_HANDLE);
        let list = scrollable(content)
            .id(Id::new(LIST_ID))
            .direction(ScrollDirection::Vertical(if has_usable_handle {
                Scrollbar::new()
                    .width(SCROLLBAR_WIDTH)
                    .scroller_width(SCROLLBAR_WIDTH)
            } else {
                Scrollbar::hidden()
            }))
            .on_scroll(Message::Scrolled)
            .width(Fill)
            .height(Fill);
        if has_usable_handle {
            return list.into();
        }
        let scrollbar = container(self.scrollbar_for_long_lists(largest_offset))
            .width(Fill)
            .height(Fill)
            .align_x(icedcn::Right);
        stack![list, scrollbar].width(Fill).height(Fill).into()
    }

    fn scrollbar_for_long_lists(&self, largest_offset: f32) -> View<'_, Message> {
        let slider = vertical_slider(
            0.0..=largest_offset,
            largest_offset - self.scroll_offset.min(largest_offset),
            move |distance_from_end| Message::ScrollbarMoved(largest_offset - distance_from_end),
        )
        .step(1.0)
        .width(SCROLLBAR_WIDTH)
        .height(Fill)
        .style(ui::scrollbar);
        slider.into()
    }

    fn row(&self, index: usize, columns: Columns, page: Page) -> View<'_, Message> {
        let item = self.items[index];
        let is_selected = self.selected.contains(&item);
        let icon: View<'_, Message> = match item {
            Item::Folder(_) => container(Icon::Folder.view(16.0))
                .style(ui::folder_icon)
                .into(),
            Item::File(_) => Icon::File.view(16.0).style(Muted).into(),
        };
        let name = if self.search.is_empty() {
            ui::one_line(self.archive.name(item), Ellipsis::Middle)
        } else {
            ui::one_line(self.archive.full_name(item), Ellipsis::Start)
        };
        let detail = |content: String| {
            text(content)
                .size(text::size::XS)
                .style(Muted)
                .selectable(false)
        };
        let mut cells = row![
            checkbox()
                .checked(is_selected)
                .on_checked_change(move |is_checked| Message::RowChecked(index, is_checked)),
            row![icon, name].spacing(8).align_y(Center).width(Fill),
        ]
        .spacing(12)
        .align_y(Center)
        .width(Fill);
        if columns.has_modified {
            let modified = self.archive.modified(item).map(ui::date_and_time);
            cells = cells.push(
                container(detail(modified.unwrap_or_default()))
                    .width(MODIFIED_WIDTH)
                    .into(),
            );
        }
        if columns.has_compressed {
            let compressed = detail(format_size(self.archive.compressed_size(item)));
            cells = cells.push(right_aligned(compressed.into(), COMPRESSED_WIDTH));
        }
        cells = cells.push(right_aligned(
            detail(format_size(self.archive.size(item))).into(),
            SIZE_WIDTH,
        ));
        let background = if is_selected {
            Some(Bg::Accent)
        } else if self.hovered == Some(index) {
            Some(Bg::Muted)
        } else {
            None
        };
        let surface = container(cells)
            .padding([0.0, page.padding()])
            .center_y(ROW_HEIGHT)
            .width(Fill);
        let surface = match background {
            Some(background) => surface.style(Transparent + background + radius(0.0)),
            None => surface,
        };
        mouse_area(surface)
            .on_press(Message::RowPressed(index))
            .on_double_click(Message::RowActivated(index))
            .on_enter(Message::RowHovered(index))
            .on_exit(Message::RowLeft(index))
            .interaction(mouse::Interaction::Idle)
            .into()
    }

    fn footer(&self, page: Page) -> View<'_, Message> {
        let is_searching = self.running_search.is_some();
        let label = match self.selected.len() {
            0 => "Extract all".to_owned(),
            selected => format!("Extract {}", ui::count(selected as u64, "item", "items")),
        };
        let extract = button![Icon::Download.view(16.0), text(label).selectable(false)]
            .disabled(is_searching)
            .on_press(Message::Extract);
        let destination = row![
            column![
                text::xs("Extract to").style(Muted).selectable(false),
                ui::path_line(self.destination.shown()),
            ]
            .spacing(2)
            .width(Fill),
            ui::small_button("Change").on_press(Message::ChangeDestination),
        ]
        .spacing(12)
        .align_y(Center)
        .width(Fill);
        let content: View<'_, Message> = if page.is_narrow() {
            column![destination, extract.width(Fill)]
                .spacing(12)
                .width(Fill)
                .into()
        } else {
            row![destination, extract]
                .spacing(16)
                .align_y(Center)
                .width(Fill)
                .into()
        };
        container(content)
            .padding([12.0, page.padding()])
            .width(Fill)
            .style(ui::footer_bar)
            .into()
    }

    fn conflict_dialog(&self) -> View<'_, Message> {
        let description = self
            .conflict
            .as_ref()
            .map_or("", |conflict| &conflict.description);
        alert_dialog(
            |_| space::horizontal().width(0).height(0),
            move |dialog| {
                column![
                    dialog.header("Replace existing files?", description),
                    dialog.footer([
                        View::from(dialog.cancel(button("Cancel").style(button::Outline))),
                        View::from(
                            dialog.action(
                                button("Keep existing")
                                    .style(button::Outline)
                                    .on_press(Message::ConflictResolved(ExistingFiles::Skip)),
                            ),
                        ),
                        View::from(
                            dialog.action(
                                button("Replace all")
                                    .on_press(Message::ConflictResolved(ExistingFiles::Overwrite)),
                            ),
                        ),
                    ]),
                ]
                .width(Fill)
            },
        )
        .open(self.conflict.is_some())
        .on_open_change(|_| Message::ConflictDismissed)
        .into()
    }
}

#[derive(Clone, Copy)]
struct Columns {
    has_modified: bool,
    has_compressed: bool,
}

impl Columns {
    fn fitting(list_width: f32) -> Self {
        Self {
            has_modified: list_width >= LIST_WIDTH_FOR_MODIFIED,
            has_compressed: list_width >= LIST_WIDTH_FOR_COMPRESSED,
        }
    }
}

fn right_aligned<'a>(content: View<'a, Message>, width: f32) -> View<'a, Message> {
    container(content)
        .width(width)
        .align_x(icedcn::Right)
        .into()
}

fn scroll_list_to(offset: f32) -> Task<Message> {
    operation::scrollable::scroll_to(
        Id::new(LIST_ID),
        AbsoluteOffset {
            x: None,
            y: Some(offset),
        },
        Animation::Instant,
    )
}

fn shortened(name: &str) -> String {
    let name = fastzip_core::without_control_characters(name);
    if name.chars().count() <= LONGEST_FOLDER_NAME_IN_PATH {
        return name.into_owned();
    }
    let mut short: String = name.chars().take(LONGEST_FOLDER_NAME_IN_PATH - 1).collect();
    short.push('\u{2026}');
    short
}

fn damage_check_button<'a>() -> View<'a, Message> {
    tooltip(
        button(View::from(text("Check for damage").selectable(false)))
            .style(button::Outline)
            .on_press(Message::Test),
        "Reads every file without extracting anything",
    )
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture;

    fn state(names: impl IntoIterator<Item = String>) -> (tempfile::TempDir, State) {
        let folder = tempfile::tempdir().unwrap();
        let files = names.into_iter().map(|name| (name, "content"));
        let path = fixture::zip(&folder, "test.zip", files);
        let opened = OpenedArchive::open(&path).unwrap();
        (folder, State::new(Arc::new(opened)))
    }

    fn letters() -> (tempfile::TempDir, State) {
        state(["a", "b", "c", "d/inner"].map(str::to_owned))
    }

    fn send(state: &mut State, message: Message) -> Option<Instruction> {
        state.update(message, Modifiers::empty()).instruction
    }

    fn click(state: &mut State, index: usize, modifiers: Modifiers) {
        let _ = state.update(Message::RowPressed(index), modifiers);
    }

    fn press(state: &mut State, key: Named, modifiers: Modifiers) {
        send(state, Message::KeyPressed(Key::Named(key), modifiers));
    }

    fn selected_names(state: &State) -> Vec<String> {
        let selected = state.selected.iter();
        let mut names: Vec<_> = selected
            .map(|&item| state.archive.full_name(item))
            .collect();
        names.sort();
        names
    }

    #[test]
    fn clicks_select_one_row_a_range_or_single_additions() {
        let (_folder, mut state) = letters();
        click(&mut state, 1, Modifiers::empty());
        assert_eq!(selected_names(&state), ["a"]);
        click(&mut state, 3, Modifiers::SHIFT);
        assert_eq!(selected_names(&state), ["a", "b", "c"]);
        click(&mut state, 2, Modifiers::COMMAND);
        assert_eq!(selected_names(&state), ["a", "c"]);
    }

    #[test]
    fn the_keyboard_moves_opens_folders_and_goes_back() {
        let (_folder, mut state) = letters();
        press(&mut state, Named::ArrowDown, Modifiers::empty());
        press(&mut state, Named::Enter, Modifiers::empty());
        assert_eq!(state.items.len(), 1);
        press(&mut state, Named::Backspace, Modifiers::empty());
        assert_eq!(state.items.len(), 4);
        press(&mut state, Named::End, Modifiers::SHIFT);
        assert_eq!(selected_names(&state), ["c"]);
        press(&mut state, Named::Home, Modifiers::SHIFT);
        assert_eq!(state.selected.len(), 4);
        press(&mut state, Named::Escape, Modifiers::empty());
        assert!(state.selected.is_empty());
    }

    #[test]
    fn existing_files_are_only_touched_after_asking() {
        let (folder, mut state) = letters();
        let destination = folder.path().join("test");
        std::fs::create_dir(&destination).unwrap();
        std::fs::write(destination.join("b"), "old").unwrap();
        assert!(send(&mut state, Message::Extract).is_none());
        let found = state
            .extraction(ExistingFiles::Fail)
            .first_existing(&CancelToken::new());
        assert!(matches!(found, Ok(Some(_))));
        let searched = Message::ConflictSearched(found);
        assert!(send(&mut state, searched).is_none());
        let instruction = send(&mut state, Message::ConflictResolved(ExistingFiles::Skip));
        let Some(Instruction::Extract(extraction)) = instruction else {
            panic!("answering starts the extraction");
        };
        assert_eq!(extraction.existing, ExistingFiles::Skip);
    }

    #[test]
    fn a_list_of_a_hundred_thousand_files_only_draws_what_is_visible() {
        let (_folder, mut state) = state((0..100_000).map(|index| format!("{index:06}")));
        state.scroll_offset = 50_000.0 * ROW_HEIGHT;
        let page = Page { width: 980.0 };
        let view: Element<'_, Message, icedcn::Theme> = state.view(page).into();
        let mut ui = iced_test::Simulator::with_size(
            iced::Settings::default(),
            iced::Size::new(980.0, 660.0),
            view,
        );
        assert!(ui.find("050000").is_ok());
        assert!(ui.find("049000").is_err());
    }
}
