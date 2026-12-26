mod app;
mod arena;
mod battle;
mod bridge;
mod domains;
mod editing;
mod exporter;
mod film;
mod history;
mod mods;
mod platform;
mod protocol;
mod sets;
mod systems;
mod theme;
mod viewer;
mod widget;
mod worker;

use std::rc::Rc;

use dioxus::LaunchBuilder;
use dioxus::logger::tracing::Level;
use tracing::info;
use wasm_bindgen::JsCast;
use web_sys::DedicatedWorkerGlobalScope;

use app::App;
use bridge::WebHost;
use history::OneEntry;
use platform::Platform;

fn main() {
    if let Ok(scope) = js_sys::global().dyn_into::<DedicatedWorkerGlobalScope>() {
        match scope.name() == exporter::NAME {
            true => exporter::run(scope),
            false => worker::run(scope),
        }

        return;
    }

    console_error_panic_hook::set_once();
    battle::hide_renderer_info();

    if bridge::logging() {
        let _ = dioxus::logger::init(Level::INFO);
    }

    info!(ms = bridge::since_load() as u32, "The app is starting");

    LaunchBuilder::new()
        .with_cfg(dioxus::web::Config::new().history(Rc::new(OneEntry::default())))
        .with_context_provider(|| Box::new(Platform::new(WebHost::spawn())))
        .launch(App);
}
