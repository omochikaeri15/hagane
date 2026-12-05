mod android;
mod bridge;
mod catalog;
mod context;
mod delivery;
mod engine;
mod host;
mod images;
mod ios;
mod logging;
mod memory;
mod pages;
pub mod paths;
mod picker;
mod platform;
mod roster;
mod settings;
mod update;
mod viewer;

use std::rc::Rc;

use slint::{ComponentHandle, PlatformError};
use tracing::{debug, info};

use foundry::common::architecture;
use foundry::domains::mods;

use paths::Home as DataHome;

slint::include_modules!();

pub fn run(home: DataHome) -> Result<(), PlatformError> {
    if !home.anchor() {
        return Err(PlatformError::Other("the data folder could not be prepared".to_owned()));
    }

    let saved = settings::Saved::load();

    logging::init(saved.settings.general.enable_logging);
    info!(version = env!("CARGO_PKG_VERSION"), "Hagane mobile is starting");
    architecture::work_cleanup();
    mods::settle_metadata();
    picker::sweep();

    let window = AppWindow::new()?;
    let state = Rc::new(settings::State::new(saved));

    #[cfg(target_os = "android")]
    {
        android::watch_window(&window);
    }

    #[cfg(target_os = "ios")]
    {
        ios::watch_window(&window);
    }

    host::install_renderer(&window);
    platform::set_fullscreen(state.fullscreen());
    platform::set_orientation(state.orientation());
    let memory = Rc::new(memory::Memory::load());

    window.global::<Shell>().set_game_empty(!architecture::game_present());
    window.global::<Shell>().on_measured(|width, height, top, bottom| debug!(width, height, top, bottom, "Window geometry"));
    window.global::<Shell>().on_fullscreen_changed(platform::set_fullscreen);
    window.global::<Shell>().set_hover_input(platform::hover_input());

    let engine = engine::Engine::start(&window, &state, &memory);
    let context = pages::Context::new(&window, state, memory, engine);

    pages::wire(&window, &context);

    window.run()
}
