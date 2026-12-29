use dioxus::prelude::*;

use foundry::common::layout;

use crate::theme::px;

use super::Tip;

const ROOMY: usize = 8;

#[component]
pub(crate) fn SplitBadge(label: String, value: String) -> Element {
    let glyphs = value.chars().count();
    let size = px(layout::BADGE_TEXT_SIZE) * ROOMY as f32 / glyphs.max(ROOMY) as f32;
    let floor = px(layout::BADGE_FLOOR);
    let cut = size < floor;
    let style = if glyphs > ROOMY { format!("font-size: {}px;", size.max(floor)) } else { String::new() };
    let badge = rsx! {
        div { class: "split-badge",
            span { class: "badge-name", "{label}" }
            span { class: "badge-worth", style: "{style}",
                span { class: "badge-text", "{value}" }
            }
        }
    };

    if cut {
        return rsx! { Tip { text: value.clone(), {badge} } };
    }

    badge
}

#[component]
pub(crate) fn HeaderCell(title: String, #[props(default)] paired: bool, children: Element) -> Element {
    rsx! {
        div { class: "orb-header",
            span { class: "bold orb-header-title", "{title}" }
            div { class: if paired { "cell-body paired" } else { "cell-body" }, {children} }
        }
    }
}
