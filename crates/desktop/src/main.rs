#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

pub mod app;
pub mod common;
pub mod domains;
pub mod editor;
pub(crate) mod systems;
pub mod widget;

use std::fs;
use std::panic;

use iced::window;
use iced::Size;

use foundry::common::system::architecture;
use foundry::common::assets;
#[cfg(target_os = "linux")]
use foundry::common::system::dirs::APP_DIR;

pub fn main() -> iced::Result {
    architecture::anchor();
    common::fonts::adopt();

    let (backend, auto) = app::startup::saved_graphics();

    app::graphics::configure(backend, auto);

    panic::set_hook(Box::new(|panic_info| {
        let msg = format!("Hagane crashed!\n{}\n", panic_info);
        let _ = fs::write(app::logging::CRASH, msg);
    }));

    let (size, fullscreen) = app::startup::saved_window();

    iced::application(
        app::HaganeApp::new,
        app::HaganeApp::update,
        app::HaganeApp::view,
    )
        .title("Hagane")
        .theme(app::HaganeApp::theme)
        .font(assets::FONT_LATIN)
        .font(assets::FONT_LATIN_STRONG)
        .font(assets::FONT_JP)
        .font(assets::FONT_KR)
        .font(assets::FONT_TC)
        .font(assets::FONT_TH)
        .font(assets::FONT_SYMBOLS)
        .window(window::Settings {
            size,
            fullscreen,
            min_size: Some(Size::new(800.0, 600.0)),
            visible: false,
            icon: load_icon(),
            platform_specific: platform_specific_settings(),
            ..Default::default()
        })
        .exit_on_close_request(false)
        .subscription(app::HaganeApp::subscription)
        .run()
}

#[cfg(target_os = "linux")]
fn platform_specific_settings() -> window::settings::PlatformSpecific {
    window::settings::PlatformSpecific { application_id: APP_DIR.to_string(), ..Default::default() }
}

#[cfg(not(target_os = "linux"))]
fn platform_specific_settings() -> window::settings::PlatformSpecific {
    window::settings::PlatformSpecific::default()
}

fn load_icon() -> Option<window::icon::Icon> {
    image::load_from_memory(assets::ICON).ok().and_then(|image| {
        let rgba = image.into_rgba8();
        let (width, height) = rgba.dimensions();
        let raw_pixels = rgba.into_raw();
        window::icon::from_rgba(raw_pixels, width, height).ok()
    })
}