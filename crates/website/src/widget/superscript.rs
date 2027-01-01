use std::rc::Rc;

use dioxus::prelude::*;

use foundry::common::layout;
use foundry::common::text::superscript::{Segment, segments};
use foundry::common::text::table;

use crate::theme::px;

const SUPERSCRIPT_SHRINK: f32 = px(layout::RAISED_SHRINK);

pub(crate) type Peers = Rc<Vec<Vec<String>>>;

pub(crate) fn peers<'a>(texts: impl IntoIterator<Item = &'a str>) -> Peers {
    Rc::new(table::peers(texts).into_iter().map(|column| column.into_iter().map(str::to_owned).collect()).collect())
}

fn parts(line: &str, small: f32, class: &'static str) -> Element {
    rsx! {
        span { class: "{class}",
            for segment in segments(line) {
                match segment {
                    Segment::Plain(body) => rsx! { span { "{body}" } },
                    Segment::Raised(body) => rsx! { span { class: "sup-raised", style: "font-size: {small}px;", "{body}" } },
                }
            }
        }
    }
}

#[component]
pub(crate) fn Superscript(text: String, size: f32, #[props(default)] bold: bool, #[props(default)] white: bool, #[props(default)] peers: Peers) -> Element {
    let small = (size - SUPERSCRIPT_SHRINK).max(1.0);
    let mut class = String::from("sup-text");

    if bold {
        class.push_str(" bold");
    }

    if white {
        class.push_str(" white");
    }

    rsx! {
        div { class: "{class}", style: "font-size: {size}px;",
            for line in text.split('\n') {
                if let Some(held) = table::cells(line) {
                    div { class: "sup-line sup-table",
                        for (at, cell) in held.iter().copied().enumerate() {
                            if at + 1 < held.len() {
                                span { class: if at == 0 { "sup-cell lead" } else { "sup-cell" },
                                    {parts(cell, small, "sup-part")}
                                    for peer in peers.get(at).into_iter().flatten().filter(|peer| peer.as_str() != cell) {
                                        {parts(peer, small, "sup-part sup-ghost")}
                                    }
                                }
                            } else {
                                {parts(cell, small, "sup-part")}
                            }
                        }
                    }
                } else {
                    div { class: "sup-line",
                        for segment in segments(line) {
                            match segment {
                                Segment::Plain(body) => rsx! { span { "{body}" } },
                                Segment::Raised(body) => rsx! { span { class: "sup-raised", style: "font-size: {small}px;", "{body}" } },
                            }
                        }
                    }
                }
            }
        }
    }
}
