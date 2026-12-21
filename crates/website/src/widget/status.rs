use dioxus::prelude::*;

use crate::platform::Platform;

const RELOAD: &str = "Reload";
pub(crate) const HALTED: &str = "The data engine stopped";

#[component]
pub(crate) fn Status(title: String, detail: Option<String>) -> Element {
    rsx! {
        div { class: "status",
            div { class: "title", "{title}" }
            if let Some(detail) = detail {
                div { class: "detail", "{detail}" }
            }
        }
    }
}

#[component]
pub(crate) fn Halted(title: String, detail: String) -> Element {
    let platform = use_context::<Platform>();

    rsx! {
        div { class: "status",
            div { class: "title", "{title}" }
            div { class: "detail", "{detail}" }
            button { class: "btn btn-primary", onclick: move |_| platform.host().reload(), "{RELOAD}" }
        }
    }
}
