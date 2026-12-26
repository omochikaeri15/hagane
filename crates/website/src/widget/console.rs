use dioxus::prelude::*;

#[component]
pub(crate) fn Console(log: String) -> Element {
    let shown = log.trim_end();

    rsx! {
        div { class: "console console-box scroll",
            div { class: "console-text", "{shown}" }
        }
    }
}
