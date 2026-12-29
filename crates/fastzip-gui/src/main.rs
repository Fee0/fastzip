#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod action;
mod app;
mod archive;
mod compress;
mod dialogs;
mod failure;
mod finished;
mod icon;
mod job;
mod listing;
mod operation;
mod preferences;
mod reveal;
mod start;
mod theme;
mod ui;
mod working;

#[cfg(test)]
mod fixture;
#[cfg(test)]
mod flow_tests;
#[cfg(test)]
mod interaction_tests;
#[cfg(test)]
mod visual_tests;

use std::path::PathBuf;

use app::App;

const WINDOW_SIZE: [f32; 2] = [980.0, 660.0];
const SMALLEST_WINDOW_SIZE: [f32; 2] = [420.0, 460.0];
const WINDOW_ICON: &[u8] = include_bytes!("../assets/icon-64x64.rgba");
const WINDOW_ICON_SIDE: u32 = 64;

fn main() -> iced::Result {
    let opened_with = std::env::args_os().skip(1).map(PathBuf::from).collect();
    application(preferences::Store::for_user, opened_with).run()
}

fn application(
    store: impl Fn() -> preferences::Store,
    opened_with: Vec<PathBuf>,
) -> iced::Application<impl iced::Program<Message = app::Message, State = App, Theme = icedcn::Theme>>
{
    iced::application(
        move || App::new(store(), opened_with.clone()),
        App::update,
        App::view,
    )
    .title(App::title)
    .theme(App::theme)
    .subscription(App::subscription)
    .window(iced::window::Settings {
        size: WINDOW_SIZE.into(),
        min_size: Some(SMALLEST_WINDOW_SIZE.into()),
        icon: iced::window::icon::from_rgba(
            WINDOW_ICON.to_vec(),
            WINDOW_ICON_SIDE,
            WINDOW_ICON_SIDE,
        )
        .ok(),
        ..Default::default()
    })
    .exit_on_close_request(false)
    .fonts([theme::TEXT_FONT, icon::FONT])
    .font(theme::TEXT_FONT_NAME.into())
}
