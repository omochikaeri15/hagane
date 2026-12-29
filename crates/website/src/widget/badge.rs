use dioxus::prelude::*;

#[component]
pub(crate) fn SplitBadge(label: String, value: String) -> Element {
    rsx! {
        div { class: "split-badge",
            span { class: "badge-name", "{label}" }
            span { class: "badge-worth", "{value}" }
        }
    }
}
