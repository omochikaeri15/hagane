use dioxus::html::geometry::WheelDelta;
use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;

use foundry::systems::animation::authoring::{self, Beat, Cadence, Cycle, Maanim};

use crate::platform::Platform;
use crate::systems::animation;
use crate::systems::context;

use super::panel::cadence;
use super::{state, Tag};

const LANE_HEIGHT: f32 = 30.0;
const LANE_INSET: f32 = 5.0;
const LABEL_INSET: f32 = 5.0;
const CARD_PAD: f32 = 6.0;
const CARD_BLEED: f32 = 3.0;
const TICK_ROOM: f32 = 62.0;
const TICK_HEIGHT: f32 = 4.0;
const TICK_TINT: f32 = 0.45;
const GUTTER_MIN: f32 = 34.0;
const GUTTER_MAX: f32 = 96.0;
const CAPTION_SIZE: f32 = 10.0;
const GLYPH_SHARE: f32 = 0.62;
const CAPTION_ROOM: f32 = 7.0;
const OUTLINE: f32 = 1.0;
const SEPARATOR: f32 = 1.5;
const DARKEN_EDGE: f32 = 0.55;
const DARKEN_SEAM: f32 = 0.42;
const GHOST_TINT: f32 = 0.38;
const SHADOW_TINT: f32 = 0.45;
const HELD_HEIGHT: f32 = 3.0;
const PLAYHEAD_WIDTH: f32 = 1.5;
const MARK_WIDTH: f32 = 1.0;
const MARGIN: f64 = 0.06;
const LEEWAY_SHARE: f64 = 0.18;
const NARROWEST: f64 = 4.0;
const WIDEST_SHARE: f64 = 4.0;
const LINE_PIXELS: f32 = 40.0;
const ZOOM_RATE: f64 = 1.18;
const CLICK_SLOP: f32 = 3.0;
const MIN_PASS: f32 = 3.0;
const GRAIN_FLOOR: f32 = 1.0;
const GRAB: f32 = 6.0;
const RADIUS: f32 = 4.0;
const FLOOR: i64 = i32::MIN as i64;
const CEILING: i64 = i32::MAX as i64;
const START_INK: [f32; 3] = [0.24, 0.72, 0.36];
const LOOP_INK: [f32; 3] = [0.46, 0.64, 0.16];
const FOLDED_INK: [f32; 3] = [0.92, 0.78, 0.20];
const WHITE: [f32; 3] = [1.0, 1.0, 1.0];
const DIGIT: &str = "0";
const NO_PART_NOTICE: &str = "Select a part to see its channels";
const NO_CHANNEL_NOTICE: &str = "This part has no channels";
const TITLE: &str = "Timeline";
const BOARD_ID: &str = "studio-timeline";
const FRAME_CELL: usize = 0;
const WHEEL_NOTCH: f32 = 100.0;
const STRIPE_PICKED: &str = "var(--primary-weak)";
const STRIPE_EVEN: &str = "var(--bg)";
const STRIPE_ODD: &str = "var(--bg-weak)";
const RULER_INK: &str = "var(--text)";

const CHANNEL_INKS: [[f32; 3]; 15] = [
    [0.34, 0.80, 0.86],
    [0.17, 0.24, 0.81],
    [0.69, 0.34, 0.86],
    [0.17, 0.31, 0.81],
    [0.63, 0.34, 0.86],
    [0.17, 0.38, 0.81],
    [0.57, 0.34, 0.86],
    [0.17, 0.45, 0.81],
    [0.51, 0.34, 0.86],
    [0.17, 0.52, 0.81],
    [0.45, 0.34, 0.86],
    [0.17, 0.59, 0.81],
    [0.40, 0.34, 0.86],
    [0.17, 0.67, 0.81],
    [0.34, 0.34, 0.86],
];

fn ink(kind: i32) -> [f32; 3] {
    CHANNEL_INKS[usize::try_from(kind).unwrap_or(0) % CHANNEL_INKS.len()]
}

fn darker(color: [f32; 3], share: f32) -> [f32; 3] {
    [color[0] * share, color[1] * share, color[2] * share]
}

fn paint(color: [f32; 3], alpha: f32) -> String {
    format!("rgba({}, {}, {}, {alpha})", (color[0] * 255.0).round(), (color[1] * 255.0).round(), (color[2] * 255.0).round())
}

fn blended(over: [f32; 3], under: &str, share: f32) -> String {
    format!("color-mix(in srgb, {} {}%, {under})", paint(over, 1.0), share * 100.0)
}

fn worded(label: &str) -> f32 {
    label.chars().count() as f32 * CAPTION_SIZE * GLYPH_SHARE
}

fn card_span(label: &str) -> (f32, f32) {
    let wide = worded(label) + CARD_PAD * 2.0;

    (wide, LABEL_INSET + wide)
}

fn fits(label: &str, room: f32) -> bool {
    worded(label) + CAPTION_ROOM <= room
}

fn gutter_of(lanes: &[Lane]) -> f32 {
    let widest = lanes.iter().map(|lane| worded(lane.label)).fold(0.0, f32::max);

    (widest + CARD_PAD * 2.0 + LABEL_INSET * 2.0).clamp(GUTTER_MIN, GUTTER_MAX)
}

fn stepped(span: f64, body: f32) -> f64 {
    let want = f64::from(body / TICK_ROOM).max(1.0);
    let raw = (span / want).max(1.0);
    let power = 10f64.powf(raw.log10().floor());
    let lifted = match raw / power {
        base if base <= 1.0 => 1.0,
        base if base <= 2.5 => 2.5,
        base if base <= 5.0 => 5.0,
        _ => 10.0,
    };

    (lifted * power).max(5.0)
}

#[derive(Clone, PartialEq)]
struct Lane {
    label: &'static str,
    beat: Beat,
    keys: Vec<i32>,
    track: usize,
    ink: [f32; 3],
    shadowed: bool,
}

impl Lane {
    fn penned(&self, key: usize) -> (i64, i64) {
        let below = key.checked_sub(1).and_then(|at| self.keys.get(at));
        let above = self.keys.get(key + 1);

        (below.map_or(FLOOR, |frame| i64::from(*frame) + 1), above.map_or(CEILING, |frame| i64::from(*frame) - 1))
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Window {
    from: f64,
    span: f64,
    lift: f32,
}

#[derive(Clone, Copy, Default)]
struct Grip {
    held: Option<(f32, f32)>,
    from: Option<Window>,
    walked: f32,
    sliding: Option<(usize, usize)>,
    aimed: Option<usize>,
    pinned: bool,
}

fn lanes(doc: &Maanim, part: usize) -> Vec<Lane> {
    let Ok(wanted) = i32::try_from(part) else {
        return Vec::new();
    };
    let tracks = doc.tracks();
    let mut lanes: Vec<Lane> = tracks
        .iter()
        .enumerate()
        .filter(|(_, track)| track.part == wanted)
        .filter_map(|(at, track)| {
            Some(Lane { label: authoring::kind_label(track.kind), beat: Beat::of(track)?, keys: track.keyframes.iter().map(|key| key.frame).collect(), track: at, ink: ink(track.kind), shadowed: false })
        })
        .collect();
    let mut seen: u32 = 0;
    let mut stray: Vec<i32> = Vec::new();

    for lane in lanes.iter_mut().rev() {
        let Some(kind) = tracks.get(lane.track).map(|track| track.kind) else {
            continue;
        };

        lane.shadowed = match u32::try_from(kind).ok().filter(|held| *held < u32::BITS) {
            Some(held) => {
                let known = seen & (1 << held) != 0;

                seen |= 1 << held;
                known
            }
            None => {
                let known = stray.contains(&kind);

                if !known {
                    stray.push(kind);
                }

                known
            }
        };
    }

    lanes
}

fn authored(lanes: &[Lane]) -> (i64, i64) {
    let low = lanes.iter().map(|lane| i64::from(lane.beat.first)).min().unwrap_or(0);
    let high = lanes.iter().map(|lane| i64::from(lane.beat.last)).max().unwrap_or(0);

    (low, high.max(low))
}

fn resting(cadence: Cadence, lanes: &[Lane]) -> Window {
    let (low, high) = authored(lanes);
    let from = cadence.lead.min(low) as f64;
    let span = ((high as f64) - from).max(NARROWEST);
    let pad = span * MARGIN;

    Window { from: from - pad, span: span + pad * 2.0, lift: 0.0 }
}

struct Lay<'a> {
    lanes: &'a [Lane],
    cadence: Cadence,
    window: Window,
    width: f32,
    height: f32,
}

impl Lay<'_> {
    fn gutter(&self) -> f32 {
        gutter_of(self.lanes)
    }

    fn body(&self) -> f32 {
        (self.width - self.gutter()).max(1.0)
    }

    fn at(&self, frame: f64) -> f32 {
        self.gutter() + (((frame - self.window.from) / self.window.span) as f32) * self.body()
    }

    fn frame_at(&self, x: f32) -> f64 {
        self.window.from + f64::from((x - self.gutter()) / self.body()) * self.window.span
    }

    fn tallest(&self) -> f32 {
        (self.lanes.len() as f32 * LANE_HEIGHT - self.height).max(0.0)
    }

    fn lane_at(&self, at: (f32, f32)) -> Option<usize> {
        let seated = at.1 + self.window.lift;

        (seated >= 0.0).then(|| (seated / LANE_HEIGHT) as usize).filter(|at| *at < self.lanes.len())
    }

    fn boundary(&self, at: (f32, f32)) -> Option<(usize, usize)> {
        if at.0 < self.gutter() {
            return None;
        }

        let index = self.lane_at(at)?;
        let lane = self.lanes.get(index)?;
        let frame = self.frame_at(at.0);
        let (key, _) = lane.keys.iter().enumerate().map(|(key, held)| (key, (f64::from(*held) - frame).abs())).min_by(|left, right| left.1.total_cmp(&right.1))?;
        let seated = self.at(f64::from(*lane.keys.get(key)?));

        ((seated - at.0).abs() <= GRAB).then_some((index, key))
    }

    fn widest(&self) -> f64 {
        let (low, high) = authored(self.lanes);
        let reach = (self.cadence.extent - low.min(self.cadence.lead)).max(high - low);

        (reach as f64).max(NARROWEST) * WIDEST_SHARE
    }

    fn reframed(&self, window: Window) -> Window {
        let span = window.span.clamp(NARROWEST, self.widest());
        let (low, _) = authored(self.lanes);
        let leeway = span * LEEWAY_SHARE;
        let start = low.min(self.cadence.lead) as f64;
        let least = start - leeway;
        let rested = start - span * MARGIN / (1.0 + MARGIN * 2.0);
        let most = ((self.cadence.extent as f64) + leeway - span).max(rested);

        Window { from: window.from.clamp(least, most), span, lift: window.lift.clamp(0.0, self.tallest()) }
    }
}

#[derive(Clone, PartialEq)]
enum Drawn {
    Rect { x: f32, y: f32, wide: f32, tall: f32, round: (f32, f32), fill: String, stroke: Option<String> },
    Text { x: f32, y: f32, content: String, fill: String },
}

fn rect(x: f32, y: f32, wide: f32, tall: f32, fill: String) -> Drawn {
    Drawn::Rect { x, y, wide, tall, round: (0.0, 0.0), fill, stroke: None }
}

fn laid(lay: &Lay<'_>, picked: Option<usize>) -> Vec<Drawn> {
    let mut drawn = Vec::new();
    let width = lay.width;
    let gutter = lay.gutter();
    let near = |at: f32| at.clamp(-width, width * 2.0);
    let low = lay.window.from.floor() as i64 - 1;
    let reach = (lay.window.from + lay.window.span).ceil() as i64 + 1;
    let stripe_of = |index: usize, lane: &Lane| match (index % 2, picked == Some(lane.track)) {
        (_, true) => STRIPE_PICKED,
        (0, _) => STRIPE_EVEN,
        _ => STRIPE_ODD,
    };

    for (index, lane) in lay.lanes.iter().enumerate() {
        let top = index as f32 * LANE_HEIGHT - lay.window.lift;

        if top + LANE_HEIGHT < 0.0 || top > lay.height {
            continue;
        }

        drawn.push(rect(0.0, top, width, LANE_HEIGHT, stripe_of(index, lane).to_owned()));

        let dim = if lane.shadowed { SHADOW_TINT } else { 1.0 };
        let body = top + LANE_INSET;
        let tall = (LANE_HEIGHT - LANE_INSET * 2.0).max(1.0);
        let outlined = |x: f32, wide: f32, round: (f32, f32), alpha: f32| Drawn::Rect { x, y: body, wide, tall, round, fill: paint(lane.ink, alpha), stroke: Some(paint(darker(lane.ink, DARKEN_EDGE), alpha)) };
        let (_, card_right) = card_span(lane.label);
        let motion = card_right - CARD_BLEED;

        if let Some(settles) = lane.beat.settles().filter(|settles| *settles < reach) {
            let start = near(lay.at(settles as f64)).max(motion);
            let end = near(lay.at(reach as f64)).max(motion);

            drawn.push(rect(start, top + (LANE_HEIGHT - HELD_HEIGHT) / 2.0, (end - start).max(0.0), HELD_HEIGHT, paint(lane.ink, GHOST_TINT * dim)));
        }

        if lane.keys.len() < 2 {
            let tick = near(lay.at(f64::from(lane.beat.first)));

            if tick >= card_right {
                drawn.push(outlined(tick - SEPARATOR, SEPARATOR * 2.0, (SEPARATOR, SEPARATOR), dim));
            }

            continue;
        }

        let stride = (f64::from(lane.beat.span) / lay.window.span) as f32 * lay.body();
        let grain = stride / lane.keys.len().saturating_sub(1).max(1) as f32;

        if stride < MIN_PASS {
            let stop = lane.beat.settles().unwrap_or(reach).min(reach);
            let start = near(lay.at(f64::from(lane.beat.first))).max(motion);
            let end = near(lay.at(stop as f64)).max(motion);

            drawn.push(rect(start, body, (end - start).max(0.0), tall, paint(lane.ink, GHOST_TINT * dim)));

            continue;
        }

        for pass in lane.beat.repeats(low, reach) {
            let shift = lane.beat.shifted(pass) as f64;
            let alpha = if pass == 0 { dim } else { GHOST_TINT * dim };
            let opens = lay.at(f64::from(lane.beat.first) + shift);
            let closes = lay.at(f64::from(lane.beat.last) + shift);

            if closes < card_right || opens > width {
                continue;
            }

            let met = opens < card_right;
            let (opens, closes) = (near(opens).max(motion), near(closes));

            drawn.push(outlined(opens, (closes - opens).max(1.0), if met { (0.0, RADIUS) } else { (RADIUS, RADIUS) }, alpha));

            if grain < GRAIN_FLOOR {
                continue;
            }

            for (step, pair) in lane.keys.windows(2).enumerate() {
                let start = lay.at(f64::from(pair[0]) + shift);
                let end = lay.at(f64::from(pair[1]) + shift);

                if end < card_right || start > width {
                    continue;
                }

                if step > 0 && start > card_right {
                    drawn.push(rect(start - SEPARATOR / 2.0, body, SEPARATOR, tall, paint(darker(lane.ink, DARKEN_SEAM), alpha)));
                }

                let room = end - start;

                if !fits(DIGIT, room) {
                    continue;
                }

                let caption = pair[0].to_string();
                let middle = (start + end) / 2.0;
                let reaches = middle - worded(&caption) / 2.0 - CAPTION_ROOM;

                if fits(&caption, room) && reaches > card_right && middle < width {
                    drawn.push(Drawn::Text { x: middle, y: top + LANE_HEIGHT / 2.0, content: caption, fill: paint(WHITE, alpha) });
                }
            }
        }
    }

    for (index, lane) in lay.lanes.iter().enumerate() {
        let top = index as f32 * LANE_HEIGHT - lay.window.lift;

        if top + LANE_HEIGHT < 0.0 || top > lay.height {
            continue;
        }

        let (card_width, card_right) = card_span(lane.label);

        if card_right + LABEL_INSET > gutter {
            continue;
        }

        let stripe = stripe_of(index, lane);
        let dim = if lane.shadowed { SHADOW_TINT } else { 1.0 };

        drawn.push(Drawn::Rect {
            x: LABEL_INSET,
            y: top + LANE_INSET,
            wide: card_width,
            tall: (LANE_HEIGHT - LANE_INSET * 2.0).max(1.0),
            round: (RADIUS, RADIUS),
            fill: blended(lane.ink, stripe, dim),
            stroke: Some(blended(darker(lane.ink, DARKEN_EDGE), stripe, dim)),
        });
        drawn.push(Drawn::Text { x: LABEL_INSET + card_width / 2.0, y: top + LANE_HEIGHT / 2.0, content: lane.label.to_owned(), fill: paint(WHITE, dim) });
    }

    let mut rule = |at: f32, color: [f32; 3], thick: f32| {
        let at = near(at);

        if at >= gutter {
            drawn.push(rect(at - thick / 2.0, 0.0, thick, lay.height, paint(color, 1.0)));
        }
    };

    if let Cycle::Every(_) = lay.cadence.cycle {
        rule(lay.at(lay.cadence.settled as f64), LOOP_INK, MARK_WIDTH);
    }

    rule(lay.at(0.0), START_INK, MARK_WIDTH);

    drawn
}

fn ruled(gutter: f32, window: Window, width: f32) -> Vec<(f32, String)> {
    let body = (width - gutter).max(1.0);
    let step = stepped(window.span, body);
    let mut mark = (window.from / step).ceil() * step;
    let mut ticks = Vec::new();

    while mark < window.from + window.span {
        let at = gutter + (((mark - window.from) / window.span) as f32) * body;
        let label = format!("{}", mark as i64);

        if at >= gutter && at <= width - worded(&label) / 2.0 {
            ticks.push((at, label));
        }

        mark += step;
    }

    ticks
}

#[component]
pub(super) fn Vacant(notice: String) -> Element {
    rsx! {
        div { class: "studio-table-head zebra-header studio-ruler", span { class: "studio-ruler-title", "{TITLE}" } }
        div { class: "studio-blank", "{notice}" }
    }
}

#[component]
fn Playhead(gutter: f32, from: f64, span: f64, width: f32, lead: i64, settled: i64, cycle: Option<i64>, extent: i64) -> Element {
    let viewer = animation::viewer();
    let playhead = i64::from(viewer.playhead());
    let cadence = Cadence {
        lead,
        settled,
        cycle: match cycle {
            Some(period) if period > 0 => Cycle::Every(period),
            Some(_) => Cycle::Beyond,
            None => Cycle::Still,
        },
        extent,
    };
    let folded = cadence.fold(playhead);
    let body = (width - gutter).max(1.0);
    let at = (gutter + (((folded as f64 - from) / span) as f32) * body).clamp(-width, width * 2.0);
    let color = if folded == playhead { "var(--danger)".to_owned() } else { paint(FOLDED_INK, 1.0) };

    if at < gutter {
        return rsx! {};
    }

    rsx! {
        span { class: "studio-playhead", style: "left: {at - PLAYHEAD_WIDTH / 2.0}px; width: {PLAYHEAD_WIDTH}px; background: {color};" }
    }
}

#[component]
pub(super) fn Board(part: Option<usize>) -> Element {
    let platform = use_context::<Platform>();
    let settings = context::settings();
    let state = state();
    let mut viewer = animation::viewer();
    let mut size = use_signal(|| (0.0f32, 0.0f32));
    let mut framed: Signal<Option<(usize, Window)>> = use_signal(|| None);
    let mut grip = use_signal(Grip::default);
    let mut hover: Signal<&'static str> = use_signal(|| "");
    let held = state.docs.read();
    let doc = held.as_ref().and_then(|docs| docs.anim((state.anim)().as_deref()).and_then(|at| docs.anims.get(at))).map(|(_, doc)| doc);
    let (Some(part), Some(doc)) = (part, doc) else {
        return rsx! { Vacant { notice: NO_PART_NOTICE } };
    };
    let lanes = lanes(doc, part);

    if lanes.is_empty() {
        return rsx! { Vacant { notice: NO_CHANNEL_NOTICE } };
    }

    let cadence = cadence(Some(doc), Some(part));
    let window = match framed() {
        Some((seated, window)) if seated == part => window,
        _ => resting(cadence, &lanes),
    };
    let (width, height) = size();
    let lay = Lay { lanes: &lanes, cadence, window, width, height };
    let gutter = lay.gutter();
    let picked = (state.track)();
    let drawn = laid(&lay, picked);
    let ticks = ruled(gutter, window, width);
    let shared = std::rc::Rc::new(lanes.clone());
    let geometry = move |lanes: &std::rc::Rc<Vec<Lane>>| (std::rc::Rc::clone(lanes), cadence, window, *size.peek());
    let (presser, mover, lifter, wheeler, hoverer) = (std::rc::Rc::clone(&shared), std::rc::Rc::clone(&shared), std::rc::Rc::clone(&shared), std::rc::Rc::clone(&shared), std::rc::Rc::clone(&shared));
    let capturer = platform.clone();
    let cycle = match cadence.cycle {
        Cycle::Every(period) => Some(period),
        Cycle::Beyond => Some(0),
        Cycle::Still => None,
    };

    rsx! {
        div { class: "studio-table-head zebra-header studio-ruler",
            span { class: "studio-ruler-title", "{TITLE}" }
            for (at, (x, label)) in ticks.into_iter().enumerate() {
                span { key: "{at}", class: "studio-ruler-seat", style: "left: {x}px;",
                    span { class: "studio-ruler-tick", "{label}" }
                    span { class: "studio-ruler-mark", style: "width: {MARK_WIDTH}px; height: {TICK_HEIGHT}px; opacity: {TICK_TINT}; background: {RULER_INK};" }
                }
            }
        }
        div {
            id: "{BOARD_ID}",
            class: "studio-lanes",
            style: "cursor: {hover};",
            onresize: move |event| {
                if let Ok(held) = event.data().get_content_box_size() {
                    size.set((held.width as f32, held.height as f32));
                }
            },
            oncontextmenu: move |event| event.prevent_default(),
            onpointerdown: move |event| {
                let (lanes, cadence, window, (width, height)) = geometry(&presser);
                let lay = Lay { lanes: &lanes, cadence, window, width, height };
                let point = event.data().element_coordinates();
                let at = (point.x as f32, point.y as f32);

                capturer.host().capture_pointer(BOARD_ID, event.data().pointer_id());

                match event.data().trigger_button() {
                    Some(MouseButton::Primary) => grip.set(Grip { held: Some(at), from: Some(window), ..Grip::default() }),
                    Some(MouseButton::Secondary) => {
                        let next = Grip { held: Some(at), aimed: lay.lane_at(at), sliding: lay.boundary(at), ..Grip::default() };

                        grip.set(next);

                        if let Some(track) = next.sliding.map(|(lane, _)| lane).or(next.aimed).and_then(|lane| lanes.get(lane)).map(|lane| lane.track) {
                            state.select_track(track);
                        }
                    }
                    _ => {}
                }
            },
            onpointermove: move |event| {
                let (lanes, cadence, window, (width, height)) = geometry(&mover);
                let lay = Lay { lanes: &lanes, cadence, window, width, height };
                let point = event.data().element_coordinates();
                let at = (point.x as f32, point.y as f32);
                let mut held = *grip.peek();

                if let Some(from) = held.held {
                    held.walked = held.walked.max((at.0 - from.0).abs()).max((at.1 - from.1).abs());
                    grip.set(held);
                }

                if let Some((lane, key)) = held.sliding {
                    let Some(lane) = lanes.get(lane) else {
                        return;
                    };
                    let (low, high) = lane.penned(key);

                    if low > high {
                        return;
                    }

                    if !held.pinned {
                        held.pinned = true;
                        grip.set(held);
                        framed.set(Some((part, window)));

                        return;
                    }

                    let reach = at.0.clamp(lay.gutter(), width);
                    let landed = (lay.frame_at(reach).round() as i64).clamp(low, high);

                    if lane.keys.get(key).is_some_and(|frame| i64::from(*frame) == landed) {
                        return;
                    }

                    let (track, value) = (lane.track, landed as i32);

                    state.edit(&platform, Tag::Key(key, FRAME_CELL), |docs| {
                        let Some((name, doc)) = docs.anim(state.anim.peek().as_deref()).and_then(|at| docs.anims.get_mut(at)) else {
                            return Vec::new();
                        };

                        match doc.edit(track).and_then(|held| held.keyframes.get_mut(key)) {
                            Some(key) if key.frame != value => {
                                key.frame = value;

                                vec![name.clone()]
                            }
                            _ => Vec::new(),
                        }
                    });

                    return;
                }

                let (Some(from_at), Some(from)) = (held.held, held.from) else {
                    let wanted = match at.0 >= lay.gutter() {
                        true if lay.boundary(at).is_some() => "ew-resize",
                        true => "grab",
                        false => "",
                    };

                    if *hover.peek() != wanted {
                        hover.set(wanted);
                    }

                    return;
                };
                let shifted = f64::from(-(at.0 - from_at.0) / lay.body()) * from.span;
                let raised = from.lift - (at.1 - from_at.1);

                if *hover.peek() != "grabbing" {
                    hover.set("grabbing");
                }

                framed.set(Some((part, lay.reframed(Window { from: from.from + shifted, lift: raised, ..from }))));
            },
            onpointerup: move |event| {
                let (lanes, cadence, window, (width, height)) = geometry(&lifter);
                let lay = Lay { lanes: &lanes, cadence, window, width, height };
                let held = std::mem::take(&mut *grip.write());
                let aimed = held.sliding.is_some() || held.aimed.is_some();
                let Some(at) = held.held.filter(|_| !aimed && held.walked < CLICK_SLOP) else {
                    return;
                };

                if event.data().trigger_button() != Some(MouseButton::Primary) || at.0 < lay.gutter() {
                    return;
                }

                viewer.scrub(lay.frame_at(at.0).round() as i32 as f32, settings.peek().studio.scrub);
            },
            onpointercancel: move |_| grip.set(Grip::default()),
            onlostpointercapture: move |_| grip.set(Grip::default()),
            onpointerleave: move |_| {
                let _ = &hoverer;

                if grip.peek().held.is_none() && !hover.peek().is_empty() {
                    hover.set("");
                }
            },
            onwheel: move |event| {
                let (lanes, cadence, window, (width, height)) = geometry(&wheeler);
                let lay = Lay { lanes: &lanes, cadence, window, width, height };
                let point = event.data().element_coordinates();
                let at = (point.x as f32, point.y as f32);

                if at.0 < lay.gutter() {
                    return;
                }

                event.prevent_default();

                let step = match event.data().delta() {
                    WheelDelta::Pixels(vector) => -(vector.y as f32) / WHEEL_NOTCH,
                    WheelDelta::Lines(vector) => -(vector.y as f32) / 3.0,
                    WheelDelta::Pages(vector) => -(vector.y as f32) * LINE_PIXELS / 4.0,
                };
                let share = f64::from((at.0 - lay.gutter()) / lay.body());
                let anchor = window.from + share * window.span;
                let span = (window.span / ZOOM_RATE.powf(f64::from(step))).clamp(NARROWEST, lay.widest());

                framed.set(Some((part, lay.reframed(Window { from: anchor - share * span, span, lift: window.lift }))));
            },
            svg { class: "studio-lanes-art", width: "{width}", height: "{height}", view_box: "0 0 {width.max(1.0)} {height.max(1.0)}",
                for (at, mark) in drawn.into_iter().enumerate() {
                    match mark {
                        Drawn::Rect { x, y, wide, tall, round, fill, stroke } => rsx! {
                            path {
                                key: "{at}",
                                d: "M {x + round.0} {y} H {x + wide - round.1} Q {x + wide} {y} {x + wide} {y + round.1} V {y + tall - round.1} Q {x + wide} {y + tall} {x + wide - round.1} {y + tall} H {x + round.0} Q {x} {y + tall} {x} {y + tall - round.0} V {y + round.0} Q {x} {y} {x + round.0} {y} Z",
                                fill: "{fill}",
                                stroke: stroke.unwrap_or_else(|| "none".to_owned()),
                                stroke_width: "{OUTLINE}",
                            }
                        },
                        Drawn::Text { x, y, content, fill } => rsx! {
                            text { key: "{at}", x: "{x}", y: "{y}", fill: "{fill}", font_size: "{CAPTION_SIZE}", text_anchor: "middle", dominant_baseline: "central", "{content}" }
                        },
                    }
                }
            }
            Playhead { gutter, from: window.from, span: window.span, width, lead: cadence.lead, settled: cadence.settled, cycle, extent: cadence.extent }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "[modelanim:animation]\n1\n2\n1,11,-1,0,0,\n3\n0,0,0,0\n10,5,0,0\n25,9,0,0\n1,11,1,0,0,\n1\n4,0,0,0\n";

    fn doc() -> Maanim {
        Maanim::parse(SAMPLE.as_bytes()).expect("the sample parses")
    }

    // two channels of one kind on one part: the game only plays the later one
    #[test]
    fn the_earlier_of_two_same_kind_channels_is_shadowed() {
        let held = lanes(&doc(), 1);

        assert_eq!(held.len(), 2);
        assert!(held[0].shadowed && !held[1].shadowed);
        assert!(lanes(&doc(), 0).is_empty());
    }

    // a dragged key may never pass the keys beside it
    #[test]
    fn a_key_is_penned_between_its_neighbors() {
        let held = lanes(&doc(), 1);

        assert_eq!(held[0].penned(1), (1, 24));
        assert_eq!(held[0].penned(0).1, 9);
        assert_eq!(held[0].penned(2).0, 11);
    }

    #[test]
    fn the_resting_window_holds_every_key_with_a_margin() {
        let held = lanes(&doc(), 1);
        let window = resting(cadence(Some(&doc()), Some(1)), &held);

        assert!(window.from < 0.0 && window.from + window.span > 25.0);
    }

    // one key at frame 0 that holds forever: the first drag used to jump the board sideways
    #[test]
    fn a_lone_key_keeps_its_resting_window_when_first_dragged() {
        let lone = Maanim::parse(b"[modelanim:animation]\n1\n1\n7,12,-1,0,0,\n1\n0,0,0,0\n").expect("the sample parses");
        let held = lanes(&lone, 7);
        let cadence = cadence(Some(&lone), Some(7));
        let window = resting(cadence, &held);
        let lay = Lay { lanes: &held, cadence, window, width: 600.0, height: 200.0 };

        let still = lay.reframed(window);

        assert!((still.from - window.from).abs() < 1e-9 && (still.span - window.span).abs() < 1e-9);
        assert!(lay.reframed(Window { from: window.from - 50.0, ..window }).from < window.from - 0.1);
        assert!((lay.reframed(Window { from: window.from + 50.0, ..window }).from - window.from).abs() < 1e-9);
    }
}
