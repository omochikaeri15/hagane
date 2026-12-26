use dioxus::prelude::*;

use crate::platform::Platform;
use crate::platform::edit::{EditCommand, FinderRow, Tint};
use crate::systems::context;
use crate::systems::library::Library;
use crate::theme::{TRIANGLE_GAP, TRIANGLE_LEAD, TRIANGLE_MIDDLE, TRIANGLE_REACH, TRIANGLE_ROW};
use crate::widget::{Popup, drawer};

use super::{Caches, state};

const WIDTH: f32 = 440.0;
const NARROW_WIDTH: f32 = 360.0;
const ROW_HEIGHT: f64 = 24.0;
const TOUCH_ROW_HEIGHT: f64 = 32.0;
const BUFFER: usize = 30;
const MARGIN: usize = 8;
const DEFAULT_VIEWPORT: f64 = 360.0;
const CONFIRM_MS: u32 = 2000;
const SYNC_LABEL: &str = "Sync With \"game\"";
const CONFIRM_LABEL: &str = "Are You Sure?";
const READING: &str = "Reading files...";
const FOLDER_OPEN: &str = "\u{25be}";
const FOLDER_SHUT: &str = "\u{25b8}";
const FALLBACK_TITLE: &str = "Edit File";
const ROW_PADDING: f64 = 6.0;
const INDENT: f64 = 12.0;
const MARKER_SIZE: f64 = ROW_HEIGHT * TRIANGLE_ROW as f64;
const MARKER_WIDTH: f64 = 16.0;
const LINE: f64 = 1.0;

pub(crate) const STRIDE: f64 = ROW_HEIGHT;
pub(crate) const MARKER: f64 = MARKER_SIZE;

pub(crate) fn inset(depth: u16) -> f64 {
    ROW_PADDING + INDENT * f64::from(depth)
}

#[component]
pub(crate) fn Stem(depth: u16, folder: bool, open: bool, first: bool, last: bool, trunks: u64, stride: f64, #[props(default)] flush: bool) -> Element {
    let row = FinderRow { label: Box::from(""), depth, folder, open, picked: false, tint: Tint::Same, trunks, last, first };

    rsx! {
        if depth > 0 {
            for level in (0..depth - 1).filter(|level| trunks & (1 << level) != 0) {
                span { key: "{level}", class: "finder-guide", style: "left: {stem(level)}px; top: 0; width: 1px; height: 100%;" }
            }
            span { class: "finder-guide", style: "left: {elbow(depth)}px; top: {-rise(&row, stride)}px; width: 1px; height: {foot(&row, stride) + rise(&row, stride)}px;" }
            span { class: "finder-guide", style: "left: {elbow(depth)}px; top: {(stride * 0.5).floor()}px; width: {reach(&row)}px; height: 1px;" }
        }
        if !flush {
            span { class: if open { "finder-marker symbols open" } else { "finder-marker symbols" },
                if folder {
                    if open { "{FOLDER_OPEN}" } else { "{FOLDER_SHUT}" }
                }
            }
        }
    }
}

fn stem(level: u16) -> f64 {
    (inset(level) + f64::from(TRIANGLE_MIDDLE) * MARKER_SIZE - LINE * 0.5).round()
}

fn elbow(depth: u16) -> f64 {
    stem(depth.saturating_sub(1))
}

fn rise(row: &FinderRow, stride: f64) -> f64 {
    let fall = f64::from(TRIANGLE_REACH + TRIANGLE_GAP) * MARKER_SIZE - LINE;

    if row.first { (stride * 0.5 - fall).max(0.0) } else { 0.0 }
}

fn reach(row: &FinderRow) -> f64 {
    let tip = match (row.folder, row.open) {
        (false, _) => MARKER_WIDTH - f64::from(TRIANGLE_GAP) * MARKER_SIZE,
        (true, true) => f64::from(TRIANGLE_LEAD + TRIANGLE_REACH * 0.5 - TRIANGLE_GAP) * MARKER_SIZE,
        (true, false) => f64::from(TRIANGLE_LEAD - TRIANGLE_GAP) * MARKER_SIZE,
    };

    (inset(row.depth) + tip - elbow(row.depth)).max(0.0)
}

fn foot(row: &FinderRow, stride: f64) -> f64 {
    if row.last { (stride * 0.5).floor() + 1.0 } else { stride }
}

fn row_class(row: &FinderRow) -> &'static str {
    match (row.picked, row.tint) {
        (true, _) => "finder-row picked",
        (false, Tint::Changed) => "finder-row changed",
        (false, Tint::Added) => "finder-row added",
        (false, Tint::Same) => "finder-row",
    }
}

#[component]
pub(super) fn Finder(caches: Caches) -> Element {
    let platform = use_context::<Platform>();
    let settings = context::settings();
    let mods = state();
    let editing = mods.editing;
    let drawers = drawer::drawers();
    let compact = (drawers.compact)();
    let narrow = (drawers.narrow)();
    let stride = if compact { TOUCH_ROW_HEIGHT } else { ROW_HEIGHT };
    let mut query = use_signal(String::new);
    let mut first = use_signal(|| 0usize);
    let mut viewport = use_signal(|| DEFAULT_VIEWPORT);
    let mut confirming = use_signal(|| false);
    let mut confirm_round = use_signal(|| 0u32);
    let open = (editing.finder_open)();
    let view = (editing.finder)();
    let building = (editing.building)();
    let enabled = (mods.enabled)();
    let selected = (mods.selected)();
    let facing = enabled.is_some() && enabled == selected;
    let sender = Callback::new({
        let (platform, caches) = (platform.clone(), caches.clone());

        move |command: EditCommand| editing.send(mods, &platform, &caches, settings, command)
    });

    use_effect(use_reactive!(|open| {
        if !open && editing.finder.peek().is_some() {
            query.set(String::new());
            first.set(0);
            sender.call(EditCommand::Close);
        }
    }));

    use_effect(use_reactive!(|facing| {
        let mut open = editing.finder_open;

        if !facing && *open.peek() {
            open.set(false);
        }
    }));

    let total = view.as_ref().map_or(0, |view| view.total as usize);
    let held_from = view.as_ref().map_or(0, |view| view.from as usize);
    let held_rows = view.as_ref().map_or(0, |view| view.rows.len());
    let shown = (viewport() / stride).ceil().max(1.0) as usize;
    let top = first().min(total.saturating_sub(1));
    let covered = top >= held_from + MARGIN.min(top) && (top + shown + MARGIN).min(total) <= held_from + held_rows;

    use_effect(use_reactive!(|(top, shown, total, covered, open)| {
        if open && total > 0 && !covered {
            sender.call(EditCommand::Window { from: top.saturating_sub(BUFFER) as u32, count: (shown + BUFFER * 2) as u32 });
        }
    }));

    let title = view.as_ref().map_or_else(|| FALLBACK_TITLE.to_owned(), |view| view.title.to_string());
    let detail = Library::detail((editing.scanned)().done, (editing.scanned)().total);
    let sync_label = if confirming() { CONFIRM_LABEL } else { SYNC_LABEL };
    let sleeper = platform;

    rsx! {
        Popup { title, open: editing.finder_open, width: if narrow { NARROW_WIDTH } else { WIDTH }, class: "finder-popup",
            div { class: "finder-body", style: "--finder-row: {stride}px; --finder-marker: {MARKER_SIZE}px;",
                if let Some(view) = view.as_ref() {
                    div { class: "finder-note", "{view.note}" }
                    input {
                        class: "input finder-search",
                        r#type: "search",
                        placeholder: "{view.hint}",
                        value: "{query}",
                        oninput: move |event| {
                            query.set(event.value());
                            first.set(0);
                            sender.call(EditCommand::Search(event.value()));
                        },
                    }
                }
                div { class: "card-outlined finder-card",
                    match view.as_ref() {
                        Some(view) if !building && view.total == 0 => rsx! { div { class: "finder-empty", "{view.empty}" } },
                        Some(view) if !building => rsx! {
                            div {
                                class: "finder-list scroll",
                                onscroll: move |event| {
                                    let above = (event.data().scroll_top() / stride).floor().max(0.0) as usize;

                                    if *first.peek() != above {
                                        first.set(above);
                                    }
                                },
                                onresize: move |event| {
                                    if let Ok(size) = event.data().get_content_box_size()
                                        && *viewport.peek() != size.height
                                    {
                                        viewport.set(size.height);
                                    }
                                },
                                div { class: "finder-spacer", style: "height: {total as f64 * stride}px;",
                                    div { class: "finder-rows", style: "top: {view.from as f64 * stride}px;",
                                        for (at, row) in view.rows.iter().enumerate() {
                                            button {
                                                key: "{view.from as usize + at}",
                                                class: row_class(row),
                                                style: "padding-left: {inset(row.depth)}px;",
                                                onclick: {
                                                    let index = view.from + at as u32;

                                                    move |_| {
                                                        confirming.set(false);
                                                        sender.call(EditCommand::Activate(index));
                                                    }
                                                },
                                                if row.depth > 0 {
                                                    for level in (0..row.depth - 1).filter(|level| row.trunks & (1 << level) != 0) {
                                                        span { class: "finder-guide", style: "left: {stem(level)}px; top: 0; width: 1px; height: 100%;" }
                                                    }
                                                    span {
                                                        class: "finder-guide",
                                                        style: "left: {elbow(row.depth)}px; top: {-rise(row, stride)}px; width: 1px; height: {foot(row, stride) + rise(row, stride)}px;",
                                                    }
                                                    span {
                                                        class: "finder-guide",
                                                        style: "left: {elbow(row.depth)}px; top: {(stride * 0.5).floor()}px; width: {reach(row)}px; height: 1px;",
                                                    }
                                                }
                                                span { class: if row.open { "finder-marker symbols open" } else { "finder-marker symbols" },
                                                    if row.folder {
                                                        if row.open { "{FOLDER_OPEN}" } else { "{FOLDER_SHUT}" }
                                                    }
                                                }
                                                span { class: "finder-label", "{row.label}" }
                                            }
                                        }
                                    }
                                }
                            }
                        },
                        _ => rsx! {
                            div { class: "finder-empty reading",
                                div { "{READING}" }
                                if let Some(detail) = detail {
                                    div { class: "detail", "{detail}" }
                                }
                            }
                        },
                    }
                }
                button {
                    class: "btn btn-primary finder-btn",
                    disabled: building || !view.as_ref().is_some_and(|view| view.can_edit),
                    onclick: move |_| sender.call(EditCommand::Edit),
                    {view.as_ref().map_or_else(|| FALLBACK_TITLE.to_owned(), |view| view.action.to_string())}
                }
                button {
                    class: "btn btn-danger finder-btn",
                    disabled: building || !view.as_ref().is_some_and(|view| view.can_sync),
                    onclick: move |_| {
                        let next = *confirm_round.peek() + 1;

                        confirm_round.set(next);

                        if !confirming() {
                            confirming.set(true);

                            let sleeper = sleeper.clone();

                            spawn(async move {
                                sleeper.host().sleep(CONFIRM_MS).await;

                                if *confirm_round.peek() == next {
                                    confirming.set(false);
                                }
                            });

                            return;
                        }

                        confirming.set(false);
                        sender.call(EditCommand::Sync);
                    },
                    "{sync_label}"
                }
            }
        }
    }
}
