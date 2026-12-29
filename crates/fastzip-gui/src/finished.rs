use std::path::{Path, PathBuf};

use fastzip_core::{Warning, format_size, format_speed, without_control_characters};
use icedcn::theme::container::Transparent;
use icedcn::theme::text::Muted;
use icedcn::theme::{Bg, Fg};
use icedcn::widget::text::Ellipsis;
use icedcn::widget::{button, column, container, row, scrollable, text};
use icedcn::{Center, Fill, View, radius};

use crate::failure::Failure;
use crate::icon::Icon;
use crate::operation::Ending;
use crate::reveal;
use crate::ui::{self, Page};

const MOST_SHOWN_WARNINGS: usize = 100;
const WARNINGS_HEIGHT: f32 = 140.0;

#[derive(Clone, Debug)]
pub enum Message {
    Reveal,
    OpenCreatedArchive(PathBuf),
    Back,
    Done,
}

pub struct State {
    ending: Ending,
    reveal_failure: Option<String>,
}

impl State {
    pub fn new(ending: Ending) -> Self {
        Self {
            ending,
            reveal_failure: None,
        }
    }

    pub fn reveal(&mut self) {
        let shown = match &self.ending {
            Ending::Extracted { folder, .. } => reveal::open_folder(folder),
            Ending::Compressed { archive, .. } => reveal::show_file(archive),
            _ => Ok(()),
        };
        self.reveal_failure = shown
            .err()
            .map(|error| format!("The folder could not be opened: {error}."));
    }

    pub fn view(&self, page: Page) -> View<'_, Message> {
        let content = match &self.ending {
            Ending::Extracted { summary, folder } => {
                let mut title = format!("Extracted {}", ui::count(summary.files, "file", "files"));
                if summary.skipped_existing > 0 {
                    title += &format!(", kept {} existing", summary.skipped_existing);
                }
                self.success(Success {
                    title,
                    location: Some(folder),
                    facts: [
                        ("Size", format_size(summary.output_bytes)),
                        ("Time", ui::duration(summary.elapsed)),
                        ("Speed", format_speed(summary.output_bytes, summary.elapsed)),
                    ],
                    warnings: &summary.warnings,
                    actions: row![
                        plain_button("Back to archive").on_press(Message::Back),
                        ui::labelled_button(Icon::FolderOpen, "Open folder")
                            .on_press(Message::Reveal),
                    ],
                })
            }
            Ending::Tested(summary) => self.success(Success {
                title: "No damage found".to_owned(),
                location: None,
                facts: [
                    ("Checked", ui::count(summary.files, "file", "files")),
                    ("Size", format_size(summary.output_bytes)),
                    ("Time", ui::duration(summary.elapsed)),
                ],
                warnings: &summary.warnings,
                actions: row![primary_button("Back to archive").on_press(Message::Back)],
            }),
            Ending::Compressed { summary, archive } => self.success(Success {
                title: format!("Compressed {}", ui::count(summary.files, "file", "files")),
                location: Some(archive),
                facts: [
                    ("Size", format_size(summary.archive_bytes)),
                    ("Before", format_size(summary.input_bytes)),
                    ("Time", ui::duration(summary.elapsed)),
                ],
                warnings: &summary.warnings,
                actions: row![
                    plain_button("Done").on_press(Message::Done),
                    plain_button("Open archive")
                        .on_press(Message::OpenCreatedArchive(archive.clone())),
                    ui::labelled_button(Icon::FolderOpen, "Show in folder")
                        .on_press(Message::Reveal),
                ],
            }),
            Ending::ExtractionCancelled => without_success(
                ui::icon_tile(Icon::X, Bg::Muted, Fg::MutedForeground),
                "Cancelled",
                "Files that were already finished are kept.",
            ),
            Ending::Cancelled => without_success(
                ui::icon_tile(Icon::X, Bg::Muted, Fg::MutedForeground),
                "Cancelled",
                "Nothing was changed.",
            ),
            Ending::Failed(Failure { title, detail }) => without_success(
                ui::icon_tile(Icon::CircleAlert, Bg::Destructive, Fg::PrimaryForeground),
                title,
                detail,
            ),
        };
        ui::centered_card(content, page)
    }

    fn success<'a>(&'a self, success: Success<'a>) -> View<'a, Message> {
        let mut heading = column![ui::one_line(success.title, Ellipsis::End).semibold()]
            .spacing(2)
            .width(Fill);
        if let Some(location) = success.location {
            heading = heading.push(ui::path_line(location).style(Muted).into());
        }
        let mut content = column![
            row![
                ui::icon_tile(Icon::CircleCheck, Bg::Success, Fg::SuccessForeground),
                heading,
            ]
            .spacing(12)
            .align_y(Center)
            .width(Fill),
            ui::facts(success.facts),
        ]
        .spacing(20)
        .width(Fill);
        if !success.warnings.is_empty() {
            content = content.push(warning_list(success.warnings));
        }
        if let Some(failure) = &self.reveal_failure {
            content = content.push(text::error(failure.as_str()).into());
        }
        content.push(action_row(success.actions)).into()
    }
}

struct Success<'a> {
    title: String,
    location: Option<&'a Path>,
    facts: [(&'static str, String); 3],
    warnings: &'a [Warning],
    actions: icedcn::widget::Row<View<'a, Message>>,
}

fn plain_button<'a>(label: &'a str) -> icedcn::widget::Button<'a, Message> {
    primary_button(label).style(button::Outline)
}

fn primary_button<'a>(label: &'a str) -> icedcn::widget::Button<'a, Message> {
    button(View::from(text(label)))
}

fn action_row<'a>(actions: icedcn::widget::Row<View<'a, Message>>) -> View<'a, Message> {
    container(actions.spacing(8).wrap().align_x(icedcn::Right))
        .width(Fill)
        .align_x(icedcn::Right)
        .into()
}

fn without_success<'a>(
    tile: View<'a, Message>,
    title: &'a str,
    detail: &'a str,
) -> View<'a, Message> {
    column![
        row![
            tile,
            column![
                text(title).semibold().width(Fill),
                text(detail).style(Muted).width(Fill),
            ]
            .spacing(4)
            .width(Fill),
        ]
        .spacing(12)
        .align_y(icedcn::Top)
        .width(Fill),
        action_row(row![primary_button("Back").on_press(Message::Back)]),
    ]
    .spacing(20)
    .width(Fill)
    .into()
}

fn warning_list(warnings: &[Warning]) -> View<'_, Message> {
    let shown = warnings.iter().take(MOST_SHOWN_WARNINGS).map(|warning| {
        View::from(
            text::xs(without_control_characters(&warning.to_string()).into_owned()).width(Fill),
        )
    });
    let mut lines = column(shown).spacing(6).width(Fill);
    if let Some(hidden) = warnings.len().checked_sub(MOST_SHOWN_WARNINGS + 1) {
        lines = lines.push(
            text::xs(format!("and {} more", hidden + 1))
                .style(Muted)
                .into(),
        );
    }
    let title = ui::count(warnings.len() as u64, "note", "notes");
    container(
        column![
            row![Icon::TriangleAlert.view(14.0), text::xs(title).medium()]
                .spacing(6)
                .align_y(Center),
            container(scrollable(lines).width(Fill)).height(iced::Shrink.max(WARNINGS_HEIGHT)),
        ]
        .spacing(8)
        .width(Fill),
    )
    .padding(12)
    .width(Fill)
    .style(Transparent + Bg::Muted + radius(radius::MD))
    .into()
}
