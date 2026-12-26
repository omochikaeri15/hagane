use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use dioxus::html::geometry::WheelDelta;
use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;

use foundry::systems::editor::panel::{CONFIRM_LABEL, CONFIRM_MARK, CONFIRM_SHORT_LABEL, Entry, FAILURE_LABEL, Guard, Lens, Node, Paint, Piece, STAGE_GRAIN, SYNC_LABEL, Shell, Tone, View};

use crate::platform::Platform;
use crate::platform::edit::EditCommand;
use crate::systems::images;
use crate::widget::{Tip, Toggle};

const SYNC_ID: u32 = u32::MAX;

const BUFFER_ROWS: usize = 6;
const FALLBACK_PITCH: f64 = 30.0;
const ICON_SIZE: u32 = 32;
const LINE_PIXELS: f32 = 60.0;
const PAGE_LINES: f32 = 10.0;
const WHEEL_NOTCH_PIXELS: f32 = 100.0;
const WHEEL_NOTCH_LINES: f32 = 3.0;
const ZOOM_SCROLL_STRENGTH: f32 = 2.5;
const ZOOM_DECAY_RATE: f32 = 16.0;
const ZOOM_EPSILON: f32 = 0.05;
const BOOTSTRAP_MS: f64 = 16.0;
const LONGEST_TICK_MS: f64 = 100.0;
const HOLD_DELAY_MS: f64 = 200.0;
const STEP_MS: f64 = 1000.0 / 30.0;
const SHROUD_REACH: i32 = 100_000;
const LENS_GRAIN: f32 = 1_000_000.0;

#[derive(Clone, PartialEq)]
pub(super) enum Deed {
    Send(EditCommand),
    Choose(u32, String),
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Brush {
    pub(super) form: Signal<Option<Rc<View>>>,
    pub(super) typed: Signal<HashMap<u32, String>>,
    pub(super) armed: Signal<Option<u32>>,
    pub(super) failing: Signal<bool>,
    pub(super) query: Signal<String>,
    pub(super) send: Callback<EditCommand>,
    pub(super) keep: Callback<(u32, String)>,
    pub(super) press: Callback<(u32, Guard, Deed)>,
    pub(super) over: bool,
}

pub(super) fn over_extent(family: &str) -> (f32, f32) {
    match family {
        "enemy-pick" => (288.0, 168.0),
        "nameplate" => (580.0, 300.0),
        "portrait" => (700.0, 580.0),
        _ => (420.0, 300.0),
    }
}

fn classes(base: &str, tag: &str) -> String {
    tag.split_whitespace().fold(base.to_owned(), |mut held, word| {
        held.push_str(" n-");
        held.push_str(word);
        held
    })
}

fn tone(tone: Tone) -> &'static str {
    match tone {
        Tone::Plain => "n-text",
        Tone::Heading => "n-text n-heading",
        Tone::Label => "n-text n-label",
        Tone::Note => "n-text n-note",
        Tone::Hint => "n-text n-hint",
        Tone::Danger => "n-text n-danger",
        Tone::Muted => "n-text n-muted",
        Tone::Faint => "n-text n-faint",
    }
}

fn paint(paint: Paint, armed: bool) -> &'static str {
    match (paint, armed) {
        (_, true) | (Paint::Danger, _) => "btn btn-danger n-btn",
        (Paint::Primary, _) => "btn btn-primary n-btn",
        (Paint::Success, _) => "btn btn-success n-btn",
        (Paint::Neutral, _) => "btn btn-neutral n-btn",
        (Paint::Inert, _) => "btn btn-inert n-btn",
    }
}

fn shell(shell: Shell) -> &'static str {
    match shell {
        Shell::Outlined => "card-outlined n-card",
        Shell::Muted => "card-muted n-card",
        Shell::Danger => "card-danger n-card",
        Shell::Plain => "card n-card",
    }
}

fn guarded(label: &str, guard: Guard, armed: bool) -> &str {
    match (armed, guard) {
        (true, Guard::Short) => CONFIRM_SHORT_LABEL,
        (true, Guard::Long) => CONFIRM_LABEL,
        (true, Guard::Mark) => CONFIRM_MARK,
        _ => label,
    }
}

fn kids(node: &Node) -> usize {
    match &node.piece {
        Piece::Column(items) | Piece::Row(items) | Piece::Wrap(items) | Piece::Card(_, items) | Piece::Scroll(items) | Piece::Haul { rows: items, .. } => items.len(),
        Piece::List { entries, .. } => entries.len(),
        _ => 0,
    }
}

fn kid(node: &Node, at: usize) -> Option<&Node> {
    match &node.piece {
        Piece::Column(items) | Piece::Row(items) | Piece::Wrap(items) | Piece::Card(_, items) | Piece::Scroll(items) | Piece::Haul { rows: items, .. } => items.get(at),
        Piece::List { entries, .. } => entries.get(at).map(|entry| &entry.node),
        _ => None,
    }
}

fn locate<'a>(view: &'a View, over: bool, path: &[usize]) -> Option<&'a Node> {
    let root = match over {
        true => view.over.as_deref()?.body.as_ref()?,
        false => view.body.as_ref()?,
    };

    path.iter().try_fold(root, |node, at| kid(node, *at))
}

fn group(node: &Node, path: &mut Vec<usize>, brush: Brush) -> Vec<Element> {
    (0..kids(node))
        .filter_map(|at| {
            let item = kid(node, at)?;

            path.push(at);

            let drawn = draw(item, path, brush);

            path.pop();

            Some(drawn)
        })
        .collect()
}

pub(super) fn draw(node: &Node, path: &mut Vec<usize>, brush: Brush) -> Element {
    let drawn = plain(node, path, brush);

    match node.note.as_ref().filter(|note| !note.is_empty()) {
        Some(note) => rsx! {
            span { class: classes("n-tipped", &node.tag),
                Tip { text: note.clone(), hover: true, {drawn} }
            }
        },
        None => drawn,
    }
}

fn plain(node: &Node, path: &mut Vec<usize>, brush: Brush) -> Element {
    match &node.piece {
        Piece::Column(_) | Piece::Row(_) | Piece::Wrap(_) | Piece::Card(..) | Piece::Scroll(_) => {
            let base = match &node.piece {
                Piece::Column(_) => "n-col",
                Piece::Row(_) => "n-row",
                Piece::Wrap(_) => "n-wrap",
                Piece::Card(held, _) => shell(*held),
                _ => "n-scroll scroll",
            };
            let class = classes(base, &node.tag);
            let drawn = group(node, path, brush);

            rsx! {
                div { class,
                    for item in drawn {
                        {item}
                    }
                }
            }
        }
        Piece::List { .. } => rsx! { Lines { path: path.clone(), tag: node.tag.clone(), brush } },
        Piece::Text(value, held) => rsx! { div { class: classes(tone(*held), &node.tag), "{value}" } },
        Piece::Input { id, value, hint, submit } => {
            let (id, submit) = (*id, *submit);
            let shown = brush.typed.read().get(&id).cloned().unwrap_or_else(|| value.clone());

            rsx! {
                input {
                    class: classes("input n-input", &node.tag),
                    r#type: "text",
                    placeholder: "{hint}",
                    value: shown,
                    oninput: move |event| {
                        let value = event.value();

                        brush.keep.call((id, value.clone()));
                        brush.send.call(EditCommand::Changed { id, value });
                    },
                    onkeydown: move |event| {
                        if let (Key::Enter, Some(pressed)) = (event.key(), submit) {
                            brush.send.call(EditCommand::Pressed(pressed));
                        }
                    },
                }
            }
        }
        Piece::Pick { id, options, current, blank } => {
            let (id, current) = (*id, *current);

            rsx! {
                select {
                    class: classes("combo n-pick", &node.tag),
                    onchange: move |event: FormEvent| {
                        if let Ok(at) = event.value().parse::<u32>() {
                            brush.send.call(EditCommand::Picked { id, at });
                        }
                    },
                    if current.is_none() {
                        option { value: "", selected: true, disabled: true, hidden: true, "{blank}" }
                    }
                    for (at, label) in options.iter().enumerate() {
                        option { value: "{at}", selected: current == Some(at), "{label}" }
                    }
                }
            }
        }
        Piece::Switch { id, on, label } => {
            let id = *id;

            rsx! {
                div { class: classes("n-switch", &node.tag),
                    Toggle { value: *on, label: label.clone(), onchange: move |_| brush.send.call(EditCommand::Toggled(id)) }
                }
            }
        }
        Piece::Button { id, label, paint: held, live, guard } => {
            let (id, guard) = (*id, *guard);
            let armed = (brush.armed)() == Some(id);
            let shown = guarded(label, guard, armed);

            rsx! {
                button {
                    class: classes(paint(*held, armed), &node.tag),
                    disabled: !*live,
                    onclick: move |_| brush.press.call((id, guard, Deed::Send(EditCommand::Pressed(id)))),
                    "{shown}"
                }
            }
        }
        Piece::Upload { id, label, accept, paint: held, guard } => {
            let (id, guard, accept) = (*id, *guard, accept.clone());
            let armed = (brush.armed)() == Some(id);
            let shown = guarded(label, guard, armed);

            rsx! {
                button {
                    class: classes(paint(*held, armed), &node.tag),
                    onclick: move |_| brush.press.call((id, guard, Deed::Choose(id, accept.clone()))),
                    "{shown}"
                }
            }
        }
        Piece::Slider { id, value, low, high } => rsx! { Slide { id: *id, value: *value, low: *low, high: *high, tag: node.tag.clone(), brush } },
        Piece::Sync => {
            let failed = (brush.failing)() && brush.form.read().as_ref().is_some_and(|view| view.failed);
            let armed = (brush.armed)() == Some(SYNC_ID);
            let shown = match (failed, armed) {
                (true, _) => FAILURE_LABEL,
                (false, true) => CONFIRM_LABEL,
                (false, false) => SYNC_LABEL,
            };

            rsx! {
                button {
                    class: classes("btn btn-danger n-btn n-sync", &node.tag),
                    onclick: move |_| brush.press.call((SYNC_ID, Guard::Long, Deed::Send(EditCommand::Restore))),
                    "{shown}"
                }
            }
        }
        Piece::Search(hint) => {
            let mut query = brush.query;

            rsx! {
                input { class: classes("input n-input n-search", &node.tag), r#type: "search", placeholder: "{hint}", value: "{query}", oninput: move |event| query.set(event.value()) }
            }
        }
        Piece::Picture(held) => rsx! { img { class: classes("n-picture", &node.tag), draggable: false, src: "data:image/png;base64,{STANDARD.encode(&held.0)}" } },
        Piece::Tile { id, file, label, paint: held } => rsx! { Tile { id: *id, file: file.clone(), label: label.clone(), look: paint(*held, false), tag: node.tag.clone(), brush } },
        Piece::Icon { id, file } => rsx! { Face { id: *id, file: file.clone(), tag: node.tag.clone(), brush } },
        Piece::Haul { id, grip, rows } => {
            let drawn = group(node, path, brush);
            let tags: Vec<String> = rows.iter().map(|row| row.tag.clone()).collect();

            rsx! { Haul { id: *id, grip: grip.clone(), tags, tag: node.tag.clone(), brush, rows: drawn } }
        }
        Piece::Stage { id, picture, plate, live, shroud, edged, lens } => rsx! {
            Stage {
                id: *id,
                lens: *lens,
                source: picture.as_ref().map(|held| STANDARD.encode(&held.0)),
                plate: plate.as_ref().map(|held| STANDARD.encode(&held.0)),
                shroud: shroud.clone(),
                edged: *edged,
                live: *live,
                tag: node.tag.clone(),
                brush,
            }
        },
        Piece::Step { id, label, live } => rsx! { Step { id: *id, label: label.clone(), live: *live, tag: node.tag.clone(), brush } },
        Piece::Player { bytes, kind, play, stop } => rsx! {
            Player { source: bytes.as_ref().map(|held| format!("data:{kind};base64,{}", STANDARD.encode(&held.0))), play: play.clone(), stop: stop.clone(), tag: node.tag.clone() }
        },
        Piece::Space => rsx! { div { class: classes("n-space", &node.tag) } },
    }
}

#[component]
fn Face(id: u32, file: String, tag: String, brush: Brush) -> Element {
    let pictures = images::pictures();
    let _ = pictures.watch();
    let url = pictures.boxed(Path::new(&file), ICON_SIZE);

    rsx! {
        button { class: classes("btn-text n-icon", &tag), onclick: move |_| brush.send.call(EditCommand::Pressed(id)),
            if let Some(url) = url {
                img { class: "n-icon-picture", draggable: false, src: "{url}" }
            }
        }
    }
}

#[component]
fn Tile(id: u32, file: Option<String>, label: String, look: &'static str, tag: String, brush: Brush) -> Element {
    let pictures = images::pictures();
    let _ = pictures.watch();
    let shown = file.as_ref().and_then(|file| pictures.trimmed(Path::new(file)));

    rsx! {
        button { class: classes(look, &format!("tile {tag}")), onclick: move |_| brush.send.call(EditCommand::Pressed(id)),
            match shown {
                Some(sized) => rsx! { img { class: "n-tile-picture", draggable: false, src: "{sized.url}" } },
                None => rsx! { "{label}" },
            }
        }
    }
}

#[component]
fn Haul(id: u32, grip: String, tags: Vec<String>, tag: String, brush: Brush, rows: Vec<Element>) -> Element {
    let mut seat: Signal<Option<usize>> = use_signal(|| None);
    let carried = seat();

    rsx! {
        div {
            class: classes(if carried.is_some() { "n-haul n-hauling" } else { "n-haul" }, &tag),
            onpointerup: move |_| seat.set(None),
            onpointerleave: move |_| seat.set(None),
            for (at, (row, held)) in rows.into_iter().zip(tags).enumerate() {
                div {
                    key: "{at}",
                    class: classes(if carried == Some(at) { "n-hauled n-carried" } else { "n-hauled" }, &held),
                    onpointerenter: move |_| {
                        let lifted = *seat.peek();

                        if let Some(from) = lifted
                            && from != at
                        {
                            seat.set(Some(at));
                            brush.send.call(EditCommand::Moved { id, from: from as u32, to: at as u32 });
                        }
                    },
                    span {
                        class: "n-grip",
                        onpointerdown: move |event| {
                            if event.data().trigger_button() == Some(MouseButton::Primary) {
                                event.prevent_default();
                                seat.set(Some(at));
                            }
                        },
                        "{grip}"
                    }
                    {row}
                }
            }
        }
    }
}

#[component]
fn Player(source: Option<String>, play: String, stop: String, tag: String) -> Element {
    let mut playing = use_signal(|| false);
    let silent = source.is_none();

    rsx! {
        div { class: classes("n-row n-player", &tag),
            button { class: "btn btn-primary n-btn n-big n-fill", disabled: silent, onclick: move |_| playing.set(true), "{play}" }
            button { class: "btn btn-neutral n-btn n-big n-fill", onclick: move |_| playing.set(false), "{stop}" }
            if let Some(source) = source.filter(|_| playing()) {
                audio { class: "n-hidden", autoplay: true, src: source, onended: move |_| playing.set(false) }
            }
        }
    }
}

#[derive(Clone, Default)]
struct Slid {
    shown: Option<String>,
    wanted: Option<String>,
    busy: bool,
}

fn slide(id: u32, mut slid: Signal<Slid>, brush: Brush) {
    if slid.peek().busy {
        return;
    }

    let wanted = slid.write().wanted.take();

    if let Some(value) = wanted {
        slid.write().busy = true;
        brush.send.call(EditCommand::Changed { id, value });
    }
}

#[component]
fn Slide(id: u32, value: i32, low: i32, high: i32, tag: String, brush: Brush) -> Element {
    let mut slid = use_signal(Slid::default);
    let shown = slid.read().shown.clone().unwrap_or_else(|| value.to_string());

    use_effect(move || {
        let _ = brush.form.read();

        if slid.peek().busy {
            slid.write().busy = false;
        }

        slide(id, slid, brush);

        if !slid.peek().busy && slid.peek().shown.is_some() {
            slid.write().shown = None;
        }
    });

    rsx! {
        input {
            class: classes("n-slider", &tag),
            r#type: "range",
            min: "{low}",
            max: "{high}",
            value: "{shown}",
            oninput: move |event| {
                let value = event.value();

                slid.with_mut(|slid| (slid.shown, slid.wanted) = (Some(value.clone()), Some(value)));
                slide(id, slid, brush);
            },
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Flow {
    across: i32,
    down: i32,
    left: f32,
    owed: f32,
    room: Option<(u32, u32)>,
    told: Option<(u32, u32)>,
    sent: Option<(usize, i32, i32, f32)>,
    busy: bool,
    easing: bool,
}

fn shown(brush: Brush) -> usize {
    brush.form.peek().as_ref().map_or(0, |view| Rc::as_ptr(view) as *const () as usize)
}

fn ahead(flow: &Flow, lens: Lens, shown: usize) -> Option<(f32, f32, f32)> {
    let rate = lens.rate as f32 / LENS_GRAIN;
    let (across, down, rolled) = flow.sent.filter(|(at, ..)| *at == shown).map_or((0, 0, 0.0), |(_, across, down, rolled)| (across, down, rolled));
    let first = rolled.clamp(lens.floor as f32, lens.ceiling as f32);
    let second = flow.owed.clamp(lens.floor as f32 - first, lens.ceiling as f32 - first);
    let (near, far) = ((first * rate).exp(), (second * rate).exp());
    let moved = ((across + flow.across) as f32 * far, (down + flow.down) as f32 * far);

    (moved != (0.0, 0.0) || near * far != 1.0).then_some((moved.0, moved.1, near * far))
}

fn pump(id: u32, mut flow: Signal<Flow>, brush: Brush) {
    let held = *flow.peek();
    let rolled = held.owed.round();

    if held.busy {
        return;
    }

    let command = match held.room.filter(|room| held.told != Some(*room)) {
        Some((across, down)) => {
            flow.write().told = held.room;

            EditCommand::Sized { id, across, down }
        }
        None if held.across != 0 || held.down != 0 => {
            flow.with_mut(|flow| (flow.across, flow.down, flow.sent) = (0, 0, Some((shown(brush), held.across, held.down, 0.0))));

            EditCommand::Dragged { id, across: held.across, down: held.down }
        }
        None if rolled != 0.0 => {
            flow.with_mut(|flow| (flow.owed, flow.sent) = (flow.owed - rolled, Some((shown(brush), 0, 0, rolled))));

            EditCommand::Rolled { id, by: rolled as i32 }
        }
        None => return,
    };

    flow.write().busy = true;
    brush.send.call(command);
}

#[component]
fn Stage(id: u32, source: Option<String>, plate: Option<String>, shroud: Vec<(i32, i32)>, edged: bool, lens: Option<Lens>, live: bool, tag: String, brush: Brush) -> Element {
    let platform = use_context::<Platform>();
    let mut grip: Signal<Option<(f64, f64)>> = use_signal(|| None);
    let mut flow = use_signal(Flow::default);
    let element = format!("n-stage-{id}");
    let (captured, capturer, ticker) = (element.clone(), platform.clone(), platform);
    let seat = |value: i32| f64::from(value) / f64::from(STAGE_GRAIN);
    let outline = shroud.iter().enumerate().fold(String::new(), |mut held, (at, (x, y))| {
        held.push_str(&format!("{}{} {}", if at == 0 { "M" } else { "L" }, seat(*x), seat(*y)));
        held
    });
    let dim = format!("M-{SHROUD_REACH} -{SHROUD_REACH}H{SHROUD_REACH}V{SHROUD_REACH}H-{SHROUD_REACH}Z{outline}Z");
    let reply = brush.form.read().as_ref().map_or(0, |view| Rc::as_ptr(view) as *const () as usize);
    let lead = lens.and_then(|lens| ahead(&flow.read(), lens, reply));
    let (carried, swept) = lead.map_or_else(
        || (String::new(), String::new()),
        |(across, down, scale)| (format!("transform: translate(-50%, -50%) translate({across}px, {down}px) scale({scale});"), format!("translate({across} {down}) scale({scale})")),
    );

    use_effect(move || {
        let _ = brush.form.read();

        flow.write().busy = false;
        pump(id, flow, brush);
    });

    rsx! {
        div {
            id: "{element}",
            class: classes(if live { "n-stage n-live" } else { "n-stage" }, &tag),
            onresize: move |event| {
                if let Ok(size) = event.data().get_content_box_size() {
                    let room = (size.width.round() as u32, size.height.round() as u32);

                    if room.0 > 0 && room.1 > 0 && flow.peek().room != Some(room) {
                        flow.write().room = Some(room);
                        pump(id, flow, brush);
                    }
                }
            },
            onpointerdown: move |event| {
                if live && event.data().trigger_button() == Some(MouseButton::Primary) {
                    let point = event.data().element_coordinates();

                    grip.set(Some((point.x, point.y)));
                    capturer.host().capture_pointer(&captured, event.data().pointer_id());
                }
            },
            onpointermove: move |event| {
                let Some((across, down)) = *grip.peek() else {
                    return;
                };
                let point = event.data().element_coordinates();
                let (moved, fell) = ((point.x - across).round(), (point.y - down).round());

                if moved != 0.0 || fell != 0.0 {
                    grip.set(Some((across + moved, down + fell)));
                    flow.with_mut(|flow| (flow.across, flow.down) = (flow.across + moved as i32, flow.down + fell as i32));
                    pump(id, flow, brush);
                }
            },
            onpointerup: move |_| grip.set(None),
            onpointercancel: move |_| grip.set(None),
            onlostpointercapture: move |_| grip.set(None),
            onwheel: move |event| {
                if !live {
                    return;
                }

                event.prevent_default();

                let pixels = match event.data().delta() {
                    WheelDelta::Pixels(vector) => vector.y as f32 / WHEEL_NOTCH_PIXELS * LINE_PIXELS,
                    WheelDelta::Lines(vector) => vector.y as f32 / WHEEL_NOTCH_LINES * LINE_PIXELS,
                    WheelDelta::Pages(vector) => vector.y as f32 * LINE_PIXELS * PAGE_LINES,
                };

                if pixels == 0.0 {
                    return;
                }

                flow.with_mut(|flow| flow.left -= pixels * ZOOM_SCROLL_STRENGTH);

                if flow.peek().easing {
                    return;
                }

                let host = ticker.clone();

                flow.write().easing = true;
                spawn(async move {
                    let mut last: Option<f64> = None;

                    while flow.peek().left != 0.0 {
                        let now = host.host().frame().await;
                        let spent = last.map_or(BOOTSTRAP_MS, |last| (now - last).clamp(0.0, LONGEST_TICK_MS));
                        let left = flow.peek().left;
                        let step = if left.abs() < ZOOM_EPSILON { left } else { left * (1.0 - (-ZOOM_DECAY_RATE * (spent / 1000.0) as f32).exp()) };

                        last = Some(now);
                        flow.with_mut(|flow| (flow.left, flow.owed) = (flow.left - step, flow.owed + step));
                        pump(id, flow, brush);
                    }

                    flow.write().easing = false;
                });
            },
            if let Some(source) = source {
                img { class: "n-stage-picture", style: "{carried}", draggable: false, src: "data:image/png;base64,{source}" }
            }
            if let Some(plate) = plate {
                img { class: "n-stage-plate", draggable: false, src: "data:image/png;base64,{plate}" }
            }
            if !shroud.is_empty() {
                svg { class: "n-stage-shroud",
                    svg { x: "50%", y: "50%", style: "overflow: visible;",
                        g { transform: "{swept}",
                            path { class: "n-stage-dim", d: "{dim}", fill_rule: "evenodd" }
                            if edged {
                                path { class: "n-stage-edge", d: "{outline}Z" }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Step(id: u32, label: String, live: bool, tag: String, brush: Brush) -> Element {
    let platform = use_context::<Platform>();
    let mut press: Signal<Option<(u32, f64)>> = use_signal(|| None);
    let mut round = use_signal(|| 0u32);
    let (starter, clock) = (platform.clone(), platform);

    rsx! {
        button {
            class: classes("step-btn symbols n-step", &tag),
            disabled: !live,
            onpointerdown: move |event| {
                if event.data().trigger_button() != Some(MouseButton::Primary) {
                    return;
                }

                let token = *round.peek() + 1;
                let since = starter.host().now();
                let host = starter.clone();

                round.set(token);
                press.set(Some((token, since)));
                spawn(async move {
                    let mut sent: Option<(f64, Option<*const View>)> = None;

                    loop {
                        host.host().frame().await;

                        let now = host.host().now();

                        if press.peek().is_none_or(|(held, _)| held != token) {
                            break;
                        }

                        let seen = brush.form.peek().as_ref().map(Rc::as_ptr);

                        if now - since <= HOLD_DELAY_MS || sent.is_some_and(|(at, form)| now - at < STEP_MS || form == seen) {
                            continue;
                        }

                        sent = Some((now, seen));
                        brush.send.call(EditCommand::Pressed(id));
                    }
                });
            },
            onpointerup: move |_| {
                let held = *press.peek();

                press.set(None);

                if held.is_some_and(|(_, since)| clock.host().now() - since <= HOLD_DELAY_MS) {
                    brush.send.call(EditCommand::Pressed(id));
                }
            },
            onpointerleave: move |_| press.set(None),
            onpointercancel: move |_| press.set(None),
            "{label}"
        }
    }
}

fn matching<'a>(entries: &'a [Entry], needle: &str) -> Vec<(usize, &'a Entry)> {
    entries.iter().enumerate().filter(|(_, entry)| needle.is_empty() || entry.key.to_lowercase().contains(needle)).collect()
}

#[component]
fn Lines(path: Vec<usize>, tag: String, brush: Brush) -> Element {
    let mut top = use_signal(|| 0.0f64);
    let mut tall = use_signal(|| 0.0f64);
    let mut pitch = use_signal(|| FALLBACK_PITCH);
    let view = (brush.form)();
    let needle = brush.query.read().trim().to_lowercase();
    let Some(Piece::List { entries, empty }) = view.as_deref().and_then(|view| locate(view, brush.over, &path)).map(|node| &node.piece) else {
        return rsx! {};
    };
    let shown = matching(entries, &needle);

    if shown.is_empty() {
        return rsx! { div { class: "n-text n-danger n-center", "{empty}" } };
    }

    let stride = pitch().max(1.0);
    let first = ((top() / stride).floor().max(0.0) as usize).saturating_sub(BUFFER_ROWS);
    let count = (tall() / stride).ceil() as usize + BUFFER_ROWS * 2;
    let mut trail = path.clone();
    let rows: Vec<(usize, Element)> = shown
        .iter()
        .skip(first)
        .take(count)
        .map(|(at, entry)| {
            trail.push(*at);

            let drawn = draw(&entry.node, &mut trail, brush);

            trail.pop();

            (*at, drawn)
        })
        .collect();

    rsx! {
        div {
            class: classes("n-list scroll", &tag),
            onscroll: move |event| {
                let above = event.data().scroll_top();

                if (*top.peek() - above).abs() >= stride {
                    top.set(above);
                }
            },
            onresize: move |event| {
                if let Ok(size) = event.data().get_content_box_size()
                    && *tall.peek() != size.height
                {
                    tall.set(size.height);
                }
            },
            div { class: "n-list-spacer", style: "height: {shown.len() as f64 * stride}px;",
                div { class: "n-list-rows", style: "top: {first as f64 * stride}px;",
                    for (order, (at, row)) in rows.into_iter().enumerate() {
                        div {
                            key: "{at}",
                            class: "n-line",
                            onresize: move |event| {
                                if order == 0
                                    && let Ok(size) = event.data().get_border_box_size()
                                    && size.height > 0.0
                                    && *pitch.peek() != size.height
                                {
                                    pitch.set(size.height);
                                }
                            },
                            {row}
                        }
                    }
                }
            }
        }
    }
}
