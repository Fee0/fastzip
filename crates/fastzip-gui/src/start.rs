use std::path::{Path, PathBuf};

use icedcn::theme::text::Muted;
use icedcn::theme::{Bg, Fg};
use icedcn::widget::text::Wrapping;
use icedcn::widget::{button, column, container, row, scrollable, text};
use icedcn::{Center, Fill, Size, View};

use crate::icon::Icon;
use crate::ui::{self, Page};

const CONTENT_WIDTH: f32 = 640.0;

#[derive(Clone, Debug)]
pub enum Message {
    OpenArchive,
    NewArchive,
    OpenRecent(PathBuf),
    ForgetRecent(PathBuf),
}

pub fn view(recent: &[PathBuf], page: Page) -> View<'_, Message> {
    let mut content = column![drop_area(page)]
        .spacing(24)
        .width(Fill.max(CONTENT_WIDTH));
    if !recent.is_empty() {
        content = content.push(recent_archives(recent));
    }
    scrollable(
        container(content)
            .center_x(Fill)
            .padding([ui::PAGE_PADDING, page.padding()]),
    )
    .width(Fill)
    .height(Fill)
    .into()
}

fn drop_area<'a>(page: Page) -> View<'a, Message> {
    let open = ui::labelled_button(Icon::FolderOpen, "Open archive")
        .size(Size::Lg)
        .on_press(Message::OpenArchive);
    let compress = ui::labelled_button(Icon::Archive, "Compress files")
        .size(Size::Lg)
        .style(button::Outline)
        .on_press(Message::NewArchive);
    let actions = row![open, compress].spacing(12).wrap();
    container(
        column![
            ui::icon_tile(Icon::Download, Bg::Primary, Fg::PrimaryForeground),
            column![
                text::h4("Drop files here"),
                text("A ZIP archive opens. Anything else goes into a new archive.")
                    .style(Muted)
                    .wrapping(Wrapping::Word)
                    .align_x(Center),
            ]
            .spacing(6)
            .align_x(Center),
            actions,
        ]
        .spacing(20)
        .align_x(Center),
    )
    .center_x(Fill)
    .padding([if page.is_narrow() { 32.0 } else { 56.0 }, 24.0])
    .style(icedcn::theme::container::Card)
    .into()
}

fn recent_archives(recent: &[PathBuf]) -> View<'_, Message> {
    let rows = recent.iter().map(|path| recent_archive(path));
    column![
        text("Recent archives").medium(),
        column(rows).spacing(2).width(Fill),
    ]
    .spacing(8)
    .width(Fill)
    .into()
}

fn recent_archive(path: &Path) -> View<'_, Message> {
    let folder = path.parent().unwrap_or(path);
    let open = button(View::from(
        row![
            Icon::Archive.view(16.0).style(Muted),
            column![
                ui::one_line(ui::file_name(path), text::Ellipsis::Middle).medium(),
                ui::path_line(folder).size(text::size::XS).style(Muted),
            ]
            .spacing(2)
            .width(Fill),
        ]
        .spacing(12)
        .align_y(Center)
        .width(Fill),
    ))
    .style(button::Ghost)
    .height(48)
    .width(Fill)
    .on_press(Message::OpenRecent(path.to_path_buf()));
    row![
        open,
        ui::icon_button(
            Icon::X,
            "Remove from this list",
            Message::ForgetRecent(path.to_path_buf()),
        ),
    ]
    .spacing(4)
    .align_y(Center)
    .width(Fill)
    .into()
}
