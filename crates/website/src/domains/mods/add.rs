use std::cell::Cell;
use std::rc::Rc;

use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use tracing::warn;

use crate::platform::mods::ModCommand;
use crate::platform::{Chosen, Platform, Progress};
use crate::systems::lock;
use crate::widget::{Console, Popup, drawer};

use super::{Caches, state};

const TITLE: &str = "Add Mod";
const WIDTH: f32 = 500.0;
const NARROW_WIDTH: f32 = 360.0;
const BCM_ACCEPT: &str = ".bcm";
const NEW_TAB: &str = "New";
const BCM_TAB: &str = "BCM";
const NEW_BLURB: &str = "Start a blank mod with the standard internal layout";
const BCM_BLURB: &str = "Import packaged .bcm mod archives";
const NAME_LABEL: &str = "Name";
const NAME_HINT: &str = "My Mod";
const CREATE_LABEL: &str = "Create Mod";
const SELECT_LABEL: &str = "Select Archive";
const START_LABEL: &str = "Start Import";
const PICKED_MAX: usize = 22;
const PICKED_TAIL: usize = 6;
const STEPS: usize = 10;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    New,
    Bcm,
}

fn picked_label(name: &str) -> String {
    let glyphs: Vec<char> = name.chars().collect();

    if glyphs.len() <= PICKED_MAX {
        return name.to_owned();
    }

    let head: String = glyphs[..PICKED_MAX - PICKED_TAIL - 3].iter().collect();
    let tail: String = glyphs[glyphs.len() - PICKED_TAIL..].iter().collect();

    format!("{head}\u{2026}{tail}")
}

fn say(mut log: Signal<String>, line: &str) {
    let mut held = log.write();

    held.push_str(line);
    held.push('\n');
}

#[component]
pub(super) fn AddMod(caches: Caches) -> Element {
    let platform = use_context::<Platform>();
    let state = state();
    let lock = lock::lock();
    let narrow = (drawer::drawers().narrow)();
    let mut tab = use_signal(|| Tab::New);
    let mut name = use_signal(String::new);
    let mut picked: Signal<Option<Chosen>> = use_signal(|| None);
    let mut running = use_signal(|| false);
    let mut log = use_signal(String::new);
    let current = tab();
    let busy = running();
    let named = !name.read().trim().is_empty();
    let create_class = if named { "btn btn-primary btn-manage" } else { "btn btn-neutral btn-manage" };
    let (select_label, select_class) = picked.read().as_ref().map_or_else(|| (SELECT_LABEL.to_owned(), "btn btn-neutral btn-manage"), |chosen| (picked_label(&chosen.name), "btn btn-success btn-manage"));
    let start_class = if picked.read().is_some() { "btn btn-primary btn-manage" } else { "btn btn-neutral btn-manage" };
    let creator = platform.clone();
    let creating = caches.clone();
    let chooser = platform.clone();
    let starter = platform;
    let starting = caches;

    rsx! {
        Popup { title: TITLE, open: state.add_open, width: if narrow { NARROW_WIDTH } else { WIDTH }, class: "mods-popup",
            div { class: "mods-popup-body",
                div { class: "mods-tabs",
                    button { class: if current == Tab::New { "btn btn-toggle active mods-tab" } else { "btn btn-toggle mods-tab" }, onclick: move |_| tab.set(Tab::New), "{NEW_TAB}" }
                    button { class: if current == Tab::Bcm { "btn btn-toggle active mods-tab" } else { "btn btn-toggle mods-tab" }, onclick: move |_| tab.set(Tab::Bcm), "{BCM_TAB}" }
                }
                div { class: "rule" }
                match current {
                    Tab::New => rsx! {
                        div { class: "mods-form",
                            div { "{NEW_BLURB}" }
                            label { class: "mods-field",
                                span { class: "mods-label", "{NAME_LABEL}" }
                                input { class: "input mods-entry", r#type: "text", placeholder: "{NAME_HINT}", value: "{name}", disabled: busy, oninput: move |event| name.set(event.value()) }
                            }
                            button {
                                class: "{create_class}",
                                disabled: busy || !named,
                                onclick: move |_| {
                                    if lock.refused() {
                                        return;
                                    }

                                    let wanted = name.peek().trim().to_owned();

                                    running.set(true);
                                    log.set(String::new());
                                    say(log, "Validating permissions...");
                                    say(log, "Permission granted.");
                                    creator.host().persist_storage();
                                    state.run(&creator, &creating, ModCommand::New { title: wanted }, |_| {}, move |_, outcome| {
                                        running.set(false);

                                        match outcome {
                                            Ok(()) => {
                                                let saved = state.chosen().map_or_else(String::new, |info| info.title.clone());

                                                name.set(String::new());
                                                say(log, &format!("\nCreation Complete! Saved as '{saved}'"));
                                            }
                                            Err(reason) => say(log, &format!("ERROR: {reason}")),
                                        }
                                    });
                                },
                                "{CREATE_LABEL}"
                            }
                        }
                    },
                    Tab::Bcm => rsx! {
                        div { class: "mods-form",
                            div { "{BCM_BLURB}" }
                            button {
                                class: "{select_class}",
                                disabled: busy,
                                onclick: move |_| {
                                    let choosing = chooser.host().choose_file(BCM_ACCEPT);

                                    spawn_forever(async move {
                                        match choosing.await {
                                            Ok(Some(chosen)) => picked.set(Some(chosen)),
                                            Ok(None) => {}
                                            Err(fault) => warn!("A mod could not be picked for uploading: {fault}"),
                                        }
                                    });
                                },
                                "{select_label}"
                            }
                            button {
                                class: "{start_class}",
                                disabled: busy || picked.read().is_none(),
                                onclick: move |_| {
                                    let Some(chosen) = picked.take() else {
                                        return;
                                    };
                                    let tenth = Rc::new(Cell::new(0usize));

                                    running.set(true);
                                    log.set(String::new());
                                    say(log, &format!("Extracting {:?}...", chosen.name));
                                    starter.host().persist_storage();
                                    state.run(
                                        &starter,
                                        &starting,
                                        ModCommand::Upload { name: chosen.name, file: chosen.token },
                                        move |progress: Progress| {
                                            let reached = progress.done * STEPS / progress.total.max(1);

                                            if reached > tenth.get() && reached < STEPS {
                                                tenth.set(reached);
                                                say(log, &format!("Extracting... {}%", reached * STEPS));
                                            }
                                        },
                                        move |_, outcome| {
                                            running.set(false);

                                            match outcome {
                                                Ok(()) => {
                                                    let (saved, files) = state.chosen().map_or_else(|| (String::new(), 0), |info| (info.title.clone(), info.files));

                                                    say(log, &format!("Extracted {files} Files"));
                                                    say(log, &format!("\nImport Complete! Saved as '{saved}'"));
                                                }
                                                Err(reason) => say(log, &format!("ERROR: {reason}")),
                                            }
                                        },
                                    );
                                },
                                "{START_LABEL}"
                            }
                        }
                    },
                }
                div { class: "rule" }
                Console { log: log() }
            }
        }
    }
}
