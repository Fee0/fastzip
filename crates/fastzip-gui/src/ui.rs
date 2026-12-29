use std::path::Path;
use std::time::{Duration, SystemTime};

use fastzip::without_control_characters;
use iced::Length;
use iced::widget::slider;
use icedcn::core::{Color, oklch};
use icedcn::theme::container::{Style, Transparent};
use icedcn::theme::text::Muted;
use icedcn::theme::{Bg, Fg};
use icedcn::widget::text::{Ellipsis, Wrapping};
use icedcn::widget::{Text, button, center, column, container, row, text, tooltip};
use icedcn::{Center, Fill, Size, Theme, View, radius};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::icon::Icon;

pub const NARROW_WIDTH: f32 = 720.0;
pub const PAGE_PADDING: f32 = 20.0;
const NARROW_PAGE_PADDING: f32 = 12.0;
const FOLDER_COLOR_ON_DARK: Color = oklch(0.707, 0.165, 254.6);
pub const SHORTEST_SCROLLBAR_HANDLE: u16 = 36;
const SCROLLBAR_ALPHA: f32 = 0.35;
const HOVERED_SCROLLBAR_ALPHA: f32 = 0.7;
const BACK_ARROW_SIZE: f32 = 18.0;
const CARD_WIDTH: f32 = 520.0;
const ICON_TILE_SIDE: f32 = 40.0;
const SECONDS_PER_MINUTE: u64 = 60;
const MINUTES_PER_HOUR: u64 = 60;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Page {
    pub width: f32,
}

impl Page {
    pub fn is_narrow(self) -> bool {
        self.width < NARROW_WIDTH
    }

    pub fn padding(self) -> f32 {
        if self.is_narrow() {
            NARROW_PAGE_PADDING
        } else {
            PAGE_PADDING
        }
    }
}

pub fn one_line<'a>(content: impl AsRef<str>, ellipsis: Ellipsis) -> Text<'a> {
    text(without_control_characters(content.as_ref()).into_owned())
        .wrapping(Wrapping::None)
        .ellipsis(ellipsis)
        .selectable(false)
        .width(Fill)
}

pub fn path_line<'a>(path: &Path) -> Text<'a> {
    one_line(path.to_string_lossy(), Ellipsis::Middle)
}

pub fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    without_control_characters(&name.to_string_lossy()).into_owned()
}

pub fn header<'a, M: Clone + 'static>(
    page: Page,
    back: M,
    title: View<'a, M>,
    actions: View<'a, M>,
) -> View<'a, M> {
    container(
        row![
            back_button(page, back),
            container(title).width(Fill),
            actions,
        ]
        .spacing(12)
        .align_y(Center)
        .width(Fill),
    )
    .padding([12.0, page.padding()])
    .width(Fill)
    .into()
}

fn back_button<'a, M: Clone + 'static>(page: Page, press: M) -> View<'a, M> {
    if page.is_narrow() {
        return tooltip(
            button(Icon::ArrowLeft.view(BACK_ARROW_SIZE))
                .square()
                .style(button::Outline)
                .on_press(press),
            "Back",
        )
        .into();
    }
    button![
        Icon::ArrowLeft.view(BACK_ARROW_SIZE),
        text("Back").selectable(false)
    ]
    .style(button::Outline)
    .on_press(press)
    .into()
}

pub fn icon_button<'a, M: Clone + 'static>(icon: Icon, hint: &'a str, press: M) -> View<'a, M> {
    tooltip(
        button(icon.view(16.0))
            .square()
            .style(button::Ghost)
            .on_press(press),
        hint,
    )
    .into()
}

pub fn labelled_button<'a, M: Clone + 'static>(
    icon: Icon,
    label: &'a str,
) -> icedcn::widget::Button<'a, M> {
    button![icon.view(16.0), text(label)]
}

pub fn icon_tile<'a, M: 'a>(icon: Icon, background: Bg, foreground: Fg) -> View<'a, M> {
    container(icon.view(20.0))
        .center(Length::Fixed(ICON_TILE_SIDE))
        .style(Transparent + background + foreground + radius(radius::LG))
        .into()
}

pub fn centered_card<'a, M: Clone + 'static>(content: View<'a, M>, page: Page) -> View<'a, M> {
    center(
        container(content)
            .padding(24)
            .width(Fill.max(CARD_WIDTH))
            .style(icedcn::theme::container::Card),
    )
    .padding(page.padding())
    .into()
}

pub fn facts<'a, M: 'a>(facts: impl IntoIterator<Item = (&'a str, String)>) -> View<'a, M> {
    row(facts.into_iter().map(|(label, value)| {
        View::from(
            column![text::xs(label).style(Muted), text(value).medium()]
                .spacing(4)
                .width(Fill),
        )
    }))
    .spacing(12)
    .width(Fill)
    .into()
}

pub fn folder_icon(theme: &Theme) -> Style {
    Style {
        text_color: Some(if theme.neutral.is_dark {
            FOLDER_COLOR_ON_DARK
        } else {
            theme.primary.base
        }),
        ..Style::default()
    }
}

pub fn footer_bar(theme: &Theme) -> Style {
    Style {
        background: Some(theme.card.base.into()),
        ..Style::default()
    }
}

pub fn scrollbar(theme: &Theme, status: slider::Status) -> slider::Style {
    let visibility = match status {
        slider::Status::Active => SCROLLBAR_ALPHA,
        slider::Status::Hovered | slider::Status::Dragged => HOVERED_SCROLLBAR_ALPHA,
    };
    let invisible = iced::Background::Color(iced::Color::TRANSPARENT);
    slider::Style {
        rail: slider::Rail {
            backgrounds: (invisible.clone(), invisible),
            width: 0.0,
            border: iced::Border::default(),
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Rectangle {
                width: SHORTEST_SCROLLBAR_HANDLE,
                border_radius: radius::SM.into(),
            },
            background: iced::Color::from(theme.muted.foreground.alpha(visibility)).into(),
            border_width: 0.0,
            border_color: iced::Color::TRANSPARENT,
        },
    }
}

pub fn small_button<'a, M: Clone + 'static>(label: &'a str) -> icedcn::widget::Button<'a, M> {
    button(View::from(text(label)))
        .size(Size::Sm)
        .style(button::Outline)
}

pub fn count(amount: u64, one: &str, many: &str) -> String {
    let digits = amount.to_string();
    let mut grouped = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    format!("{grouped} {}", if amount == 1 { one } else { many })
}

pub fn date_and_time(time: SystemTime) -> String {
    Timestamp::try_from(time).map_or_else(
        |_| String::new(),
        |time| {
            time.to_zoned_datetime(TimeZone::system())
                .strftime("%Y-%m-%d %H:%M")
                .to_string()
        },
    )
}

pub fn duration(duration: Duration) -> String {
    let seconds = duration.as_secs();
    let minutes = seconds / SECONDS_PER_MINUTE;
    match (minutes / MINUTES_PER_HOUR, minutes) {
        (0, 0) if seconds < 10 => format!("{:.1} s", duration.as_secs_f64()),
        (0, 0) => format!("{seconds} s"),
        (0, _) => format!("{minutes} min {} s", seconds % SECONDS_PER_MINUTE),
        (hours, _) => format!("{hours} h {} min", minutes % MINUTES_PER_HOUR),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_are_grouped_and_agree_in_number() {
        assert_eq!(count(1, "file", "files"), "1 file");
        assert_eq!(count(1_234_567, "file", "files"), "1,234,567 files");
    }

    #[test]
    fn durations_get_coarser_as_they_grow() {
        for (milliseconds, shown) in [
            (1_240, "1.2 s"),
            (42_900, "42 s"),
            (125_000, "2 min 5 s"),
            (3_720_000, "1 h 2 min"),
        ] {
            assert_eq!(duration(Duration::from_millis(milliseconds)), shown);
        }
    }
}
