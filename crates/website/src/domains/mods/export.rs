use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;

use foundry::domains::mods::store::{LEVEL_DEFAULT, LEVEL_MAX, LEVEL_MIN};

use crate::platform::mods::ModCommand;
use crate::platform::{Platform, Progress};
use crate::widget::{Console, Popup, Slider, drawer, lasting};

use super::{Caches, state};

const TITLE: &str = "Export Mod";
const WIDTH: f32 = 470.0;
const NARROW_WIDTH: f32 = 360.0;
const BLURB: &str = "Package mod into a standalone .bcm archive";
const TITLE_LABEL: &str = "Title";
const LEVEL_LABEL: &str = "Compression";
const CREATE_LABEL: &str = "Create BCM Package";
const STEPS: usize = 10;

fn say(mut log: Signal<String>, line: &str) {
    let mut held = log.write();

    held.push_str(line);
    held.push('\n');
}

#[component]
pub(super) fn ExportMod(caches: Caches) -> Element {
    let platform = use_context::<Platform>();
    let state = state();
    let narrow = (drawer::drawers().narrow)();
    let chosen = state.chosen();
    let mut title = use_signal(String::new);
    let mut level = use_signal(|| LEVEL_DEFAULT);
    let mut running = lasting(|| false);
    let mut log = lasting(String::new);
    let busy = running();
    let subject = chosen.as_ref().map(|info| (info.id.clone(), info.title.clone()));

    use_effect(use_reactive!(|subject| title.set(subject.map_or_else(String::new, |(_, held)| held))));

    let id = chosen.map(|info| info.id.clone());
    let ready = id.is_some();

    rsx! {
        Popup { title: TITLE, open: state.export_open, width: if narrow { NARROW_WIDTH } else { WIDTH }, class: "mods-popup",
            div { class: "mods-popup-body",
                div { class: "mods-form",
                    div { "{BLURB}" }
                    label { class: "mods-field",
                        span { class: "mods-label", "{TITLE_LABEL}" }
                        input { class: "input mods-entry wide", r#type: "text", value: "{title}", disabled: busy, oninput: move |event| title.set(event.value()) }
                    }
                    div { class: "mods-field",
                        span { class: "mods-label", "{LEVEL_LABEL}" }
                        Slider { class: "mods-level", min: LEVEL_MIN, max: LEVEL_MAX, value: level(), oninput: move |next: i32| level.set(next) }
                        span { class: "mods-level-value", "{level}" }
                    }
                    button {
                        class: "btn btn-primary btn-manage",
                        disabled: busy || !ready,
                        onclick: move |_| {
                            let Some(id) = id.clone() else {
                                return;
                            };
                            let tenth = Rc::new(Cell::new(0usize));

                            running.set(true);
                            log.set(String::new());
                            say(log, "Preparing files...");
                            say(log, "Packaging mod...");
                            state.run(
                                &platform,
                                &caches,
                                ModCommand::Export { id, title: title.peek().clone(), level: *level.peek() },
                                move |progress: Progress| {
                                    let reached = progress.done * STEPS / progress.total.max(1);

                                    if reached > tenth.get() {
                                        tenth.set(reached);
                                        say(log, &format!("Packed {} files", progress.done));
                                    }
                                },
                                move |_, outcome| {
                                    running.set(false);

                                    match outcome {
                                        Ok(()) => say(log, "\nSuccessfully Created the BCM Package!"),
                                        Err(reason) => say(log, &format!("  ! {reason}")),
                                    }
                                },
                            );
                        },
                        "{CREATE_LABEL}"
                    }
                }
                div { class: "rule" }
                Console { log: log() }
            }
        }
    }
}
