use std::rc::Rc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use dioxus::prelude::*;

use crate::platform::Platform;
use crate::platform::mods::ModInfo;
use crate::widget::drawer;

use super::state;

const SEARCH_HINT: &str = "Search Mods...";
const ADD_LABEL: &str = "Add Mod";
const NONE_FOUND: &str = "No Mods Found";
const PNG_URL: &str = "data:image/png;base64,";

#[component]
pub(super) fn Panel() -> Element {
    let platform = use_context::<Platform>();
    let mut state = state();
    let drawers = drawer::drawers();
    let search = (state.search)();
    let query = search.to_lowercase();
    let held = (state.held)();
    let selected = (state.selected)();
    let enabled = (state.enabled)();
    let shown: Vec<Rc<ModInfo>> = held.iter().filter(|info| query.is_empty() || info.title.to_lowercase().contains(&query)).cloned().collect();
    let add_class = if (state.add_open)() { "btn btn-toggle active mods-add" } else { "btn btn-toggle mods-add" };

    rsx! {
        div { class: "roster-panel list-panel mods-list",
            input {
                class: "input mods-search",
                r#type: "search",
                placeholder: "{SEARCH_HINT}",
                value: "{search}",
                oninput: move |event| state.search.set(event.value()),
            }
            button { class: "{add_class}", onclick: move |_| state.add_open.set(true), "{ADD_LABEL}" }
            if shown.is_empty() {
                div { class: "mods-none", "{NONE_FOUND}" }
            }
            div { class: "mods-rows scroll",
                for info in shown {
                    {
                        let chosen = selected.as_deref() == Some(&*info.id);
                        let live = enabled.as_deref() == Some(&*info.id);
                        let class = match (chosen, live) {
                            (true, true) => "list-row mods-row selected enabled",
                            (true, false) => "list-row filled mods-row selected",
                            (false, true) => "list-row mods-row enabled",
                            (false, false) => "list-row filled mods-row",
                        };
                        let icon = info.icon.as_ref().map(|png| format!("{PNG_URL}{}", STANDARD.encode(png)));
                        let picker = platform.clone();
                        let id = info.id.clone();

                        rsx! {
                            button {
                                key: "{info.id}",
                                class: "{class}",
                                onclick: move |_| {
                                    state.select(&picker, Some(id.clone()));
                                    drawers.shut();
                                },
                                if let Some(url) = icon {
                                    img { class: "mods-icon", src: "{url}", alt: "" }
                                }
                                span { class: "mods-name", "{info.title}" }
                            }
                        }
                    }
                }
            }
        }
    }
}
