use iced::theme::Mode;
use icedcn::core::design::Accent;
use icedcn::{Design, Theme};

pub const TEXT_FONT: &[u8] = include_bytes!("../assets/Geist.ttf");
pub const TEXT_FONT_NAME: &str = "Geist";

pub fn create(mode: Mode) -> Theme {
    Design::from(mode)
        .with_name("fastzip")
        .with_accent(Accent::Blue)
        .into()
}
