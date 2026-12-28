mod prose;

use dioxus::prelude::*;

use crate::platform::Platform;

use prose::{Block, Span};

const PAGE_KEY: &str = "manual-page";

#[derive(Clone, Copy)]
struct Page {
    label: &'static str,
    body: &'static str,
}

static MOUSED: [Page; 6] = [
    Page { label: "General", body: include_str!("../../help/desktop/0-GENERAL.md") },
    Page { label: "Sandbox", body: include_str!("../../help/desktop/1-SANDBOX.md") },
    Page { label: "Mods", body: include_str!("../../help/desktop/2-MODS.md") },
    Page { label: "Editor", body: include_str!("../../help/desktop/3-EDITOR.md") },
    Page { label: "Studio", body: include_str!("../../help/desktop/4-STUDIO.md") },
    Page { label: "Filter", body: include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../desktop/help/5-FILTER.md")) },
];

static TOUCHED: [Page; 4] = [
    Page { label: "General", body: include_str!("../../help/mobile/0-GENERAL.md") },
    Page { label: "Sandbox", body: include_str!("../../help/mobile/1-SANDBOX.md") },
    Page { label: "Mods", body: include_str!("../../help/mobile/2-MODS.md") },
    Page { label: "Filter", body: include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../mobile/help/4-FILTER.md")) },
];

fn listed(moused: bool) -> &'static [Page] {
    if moused { &MOUSED } else { &TOUCHED }
}

fn written(spans: &[Span]) -> Element {
    rsx! {
        for span in spans {
            match span {
                Span::Plain(text) => rsx! { "{text}" },
                Span::Code(text) => rsx! { code { "{text}" } },
                Span::Bold(inner) => rsx! { strong { {written(inner)} } },
            }
        }
    }
}

fn drawn(block: &Block) -> Element {
    match block {
        Block::Heading(1, spans) => rsx! { h1 { {written(spans)} } },
        Block::Heading(2, spans) => rsx! { h2 { {written(spans)} } },
        Block::Heading(_, spans) => rsx! { h3 { {written(spans)} } },
        Block::Paragraph(spans) => rsx! { p { {written(spans)} } },
        Block::Bullets(items) => rsx! {
            ul {
                for item in items {
                    li { {written(item)} }
                }
            }
        },
        Block::Steps(items) => rsx! {
            ol {
                for item in items {
                    li { {written(item)} }
                }
            }
        },
    }
}

#[component]
pub(crate) fn Manual() -> Element {
    let platform = use_context::<Platform>();
    let mut chosen = use_signal(|| platform.host().recall(PAGE_KEY).unwrap_or_default());
    let pages = listed(platform.host().fine_pointer());
    let at = pages.iter().position(|page| *page.label == *chosen.read()).unwrap_or(0);
    let Page { label, body } = pages[at];
    let blocks = use_memo(use_reactive!(|body| prose::parse(body)));

    rsx! {
        div { class: "manual-page",
            div { class: "manual-tabs scroll",
                for (index, page) in pages.iter().enumerate() {
                    button {
                        key: "{page.label}",
                        class: if index == at { "list-row filled selected manual-tab" } else { "list-row filled manual-tab" },
                        onclick: {
                            let platform = platform.clone();

                            move |_| {
                                platform.host().remember(PAGE_KEY, page.label);
                                chosen.set(page.label.to_owned());
                            }
                        },
                        "{page.label}"
                    }
                }
            }
            div { class: "rule manual-rule" }
            for shown in [label] {
                div { key: "{shown}", class: "manual-body scroll",
                    div { class: "manual-text",
                        for block in blocks.read().iter() {
                            {drawn(block)}
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::prose::{parse, Block, Span};
    use super::{listed, MOUSED, TOUCHED};

    fn labels(moused: bool) -> Vec<&'static str> {
        listed(moused).iter().map(|page| page.label).collect()
    }

    fn unmarked(spans: &[Span]) -> bool {
        spans.iter().all(|span| match span {
            Span::Plain(text) => !text.contains('`') && !text.contains("**"),
            Span::Code(_) => true,
            Span::Bold(inner) => unmarked(inner),
        })
    }

    #[test]
    fn only_a_mouse_gets_the_pages_that_need_one() {
        assert_eq!(labels(true), ["General", "Sandbox", "Mods", "Editor", "Studio", "Filter"]);
        assert_eq!(labels(false), ["General", "Sandbox", "Mods", "Filter"]);
    }

    // A stray backtick or star in a page would show up as typed
    #[test]
    fn every_page_reads_without_leftover_marks() {
        for page in MOUSED.iter().chain(&TOUCHED) {
            let blocks = parse(page.body);

            assert!(matches!(blocks.first(), Some(Block::Heading(1, _))), "{} has no title", page.label);

            for block in &blocks {
                let clean = match block {
                    Block::Heading(_, spans) | Block::Paragraph(spans) => unmarked(spans),
                    Block::Bullets(items) | Block::Steps(items) => items.iter().all(|item| unmarked(item)),
                };

                assert!(clean, "{} holds an unclosed mark in {block:?}", page.label);
            }
        }
    }
}
