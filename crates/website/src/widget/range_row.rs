use dioxus::prelude::*;

use foundry::systems::combat::criteria::{Rule, RULES};

pub(crate) fn rule_style(rule: Rule) -> String {
    rule.tone().map_or_else(String::new, |tone| format!("--rule: rgba({}, {}, {}, {});", tone[0], tone[1], tone[2], f32::from(tone[3]) / 255.0))
}

#[component]
pub(crate) fn RangeRow(label: String, min: String, max: String, on_min: EventHandler<String>, on_max: EventHandler<String>) -> Element {
    rsx! {
        div { class: "range-row",
            span { class: "range-label", "{label}:" }
            input { class: "input range-input", r#type: "text", inputmode: "numeric", placeholder: "Any", value: "{min}", oninput: move |event| on_min.call(event.value()) }
            span { "~" }
            input { class: "input range-input", r#type: "text", inputmode: "numeric", placeholder: "Any", value: "{max}", oninput: move |event| on_max.call(event.value()) }
        }
    }
}

#[component]
pub(crate) fn RuleRow(label: String, rule: Rule, min: String, max: String, on_cycle: EventHandler<()>, on_min: EventHandler<String>, on_max: EventHandler<String>) -> Element {
    rsx! {
        div { class: "range-row",
            button { class: "range-label rule-label", style: rule_style(rule), onclick: move |_| on_cycle.call(()), "{label}:" }
            input { class: "input range-input", r#type: "text", inputmode: "numeric", placeholder: "Any", value: "{min}", oninput: move |event| on_min.call(event.value()) }
            span { "~" }
            input { class: "input range-input", r#type: "text", inputmode: "numeric", placeholder: "Any", value: "{max}", oninput: move |event| on_max.call(event.value()) }
        }
    }
}

#[component]
pub(crate) fn RuleLegend() -> Element {
    rsx! {
        div { class: "rule-legend",
            span { class: "weak", "Click to cycle" }
            for rule in RULES {
                span { class: "rule-chip", style: rule_style(rule), "{rule.label()}" }
            }
        }
    }
}
