use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use dioxus::html::geometry::WheelDelta;
use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;

use foundry::systems::animation::authoring::{self, CUT_FIELDS, CUT_NAME_FIELD};

use crate::platform::Platform;

use super::panel::{settled, Num};
use super::{state, Armed, Docs, StudioState, Tag, CLOSE_LABEL, CONFIRM_MARK, NO_SET_NOTICE, WRITE_FAILED_NOTICE};

const SPRITE_KIND: i32 = 2;
const ALPHA_FLOOR: u8 = 8;
const NO_CUTS_NOTICE: &str = "This atlas declares no regions";
const OUT_OF_BOUNDS: &str = "Coordinate is out of bounds";
const FRAME_HINT: &str = "Right click & drag to set the cut";
const SIZE_JOINT: &str = " \u{00d7} ";
const ZOOM_MIN: f32 = 0.1;
const ZOOM_MAX: f32 = 10.0;
const ZOOM_RATE_PER_PIXEL: f32 = 0.004;
const WORLD_PADDING: f32 = 0.75;
const CRISP_MAGNIFICATION: f32 = 1.8;
const THIN_WIDTH: f32 = 1.0;
const BOLD_WIDTH: f32 = 2.5;
const BOUNDS_WIDTH: f32 = 2.0;
const CLICK_SLOP: f32 = 4.0;
const MIN_FRAME_AREA: f32 = 25.0;
const LINE_PIXELS: f32 = 60.0;
const WHEEL_NOTCH: f32 = 100.0;
const ZOOM_DECAY_RATE: f32 = 16.0;
const ZOOM_EPSILON: f32 = 0.05;
const GLIDE_MS: u32 = 16;
const CANVAS_ID: &str = "studio-canvas";

fn outside(docs: &Docs, span: (i32, i32), at: usize, cell: usize) -> bool {
    let Some(cut) = docs.imgcut.cut(at) else {
        return false;
    };

    match cell {
        0 => cut.x < 0 || cut.x > span.0,
        1 => cut.y < 0 || cut.y > span.1,
        2 => cut.width < 0 || cut.x.saturating_add(cut.width) > span.0,
        3 => cut.height < 0 || cut.y.saturating_add(cut.height) > span.1,
        _ => false,
    }
}

fn span_of(docs: &Docs) -> (i32, i32) {
    docs.sheet.image_data.as_ref().map_or((0, 0), |art| (art.width() as i32, art.height() as i32))
}

fn opaque(docs: &Docs, at: usize) -> Option<[i32; 4]> {
    let cut = docs.imgcut.cut(at)?;
    let art = docs.sheet.image_data.as_ref()?;
    let (span_x, span_y) = (art.width() as i32, art.height() as i32);
    let left = cut.x.clamp(0, span_x);
    let top = cut.y.clamp(0, span_y);
    let right = cut.x.saturating_add(cut.width).clamp(0, span_x);
    let bottom = cut.y.saturating_add(cut.height).clamp(0, span_y);
    let raw = art.as_raw();
    let stride = span_x as usize * 4;
    let mut seen: Option<[i32; 4]> = None;

    for y in top..bottom {
        let row = y as usize * stride;

        for x in left..right {
            if raw.get(row + x as usize * 4 + 3).copied().unwrap_or(0) < ALPHA_FLOOR {
                continue;
            }

            seen = Some(match seen {
                None => [x, y, x, y],
                Some([near_x, near_y, far_x, far_y]) => [near_x.min(x), near_y.min(y), far_x.max(x), far_y.max(y)],
            });
        }
    }

    let [near_x, near_y, far_x, far_y] = seen?;
    let region = [near_x, near_y, far_x - near_x + 1, far_y - near_y + 1];

    (region != [cut.x, cut.y, cut.width, cut.height]).then_some(region)
}

fn over(docs: &Docs, at: (f32, f32)) -> Option<usize> {
    let (x, y) = (at.0.floor() as i32, at.1.floor() as i32);

    (0..docs.imgcut.count()).rev().find(|held| docs.imgcut.cut(*held).is_some_and(|cut| x >= cut.x && y >= cut.y && x < cut.x + cut.width && y < cut.y + cut.height))
}

fn reslice(state: StudioState, at: Option<usize>) {
    let mut cut = state.cut;
    let held = *cut.peek();

    cut.set(at.filter(|at| held != Some(*at)));
}

fn place(state: StudioState, platform: &Platform, at: usize, region: [i32; 4]) {
    state.edit(platform, Tag::Cuts, |docs| match docs.imgcut.place(at, region) && docs.recut() {
        true => vec![docs.cuts_name.clone()],
        false => Vec::new(),
    });
}

#[component]
fn Loaders() -> Element {
    let state = state();
    let held = state.docs.read();
    let facts = match held.as_ref() {
        Some(docs) => {
            let size = docs.sheet.image_data.as_ref().map_or_else(String::new, |art| format!("{}{SIZE_JOINT}{}", art.width(), art.height()));

            [("Sheet", docs.sheet_name.to_string()), ("Cuts", docs.cuts_name.to_string()), ("Size", size), ("Regions", docs.imgcut.count().to_string())]
        }
        None => [("Sheet", String::new()), ("Cuts", String::new()), ("Size", String::new()), ("Regions", String::new())],
    };

    rsx! {
        div { class: "studio-facts-card console",
            for (stripe, (label, value)) in facts.into_iter().enumerate() {
                div { key: "{stripe}", class: if stripe % 2 == 0 { "studio-fact zebra-row-even" } else { "studio-fact zebra-row-odd" },
                    span { class: "studio-fact-label", "{label}" }
                    span { class: "studio-fact-value", "{value}" }
                }
            }
        }
    }
}

#[component]
fn Header() -> Element {
    rsx! {
        div { class: "studio-table-head zebra-header",
            span { class: "studio-index", "#" }
            for (cell, label) in CUT_FIELDS.iter().enumerate() {
                span { key: "{cell}", class: if cell == CUT_NAME_FIELD { "studio-fill" } else { "studio-cut-cell" }, "{label}" }
            }
            span { class: "studio-cut-acts", "Action" }
            span { class: "studio-drop", "{CLOSE_LABEL}" }
        }
    }
}

#[component]
pub(super) fn Vacant() -> Element {
    rsx! {
        Loaders {}
        div { class: "studio-lower",
            div { class: "studio-table console",
                Header {}
                div { class: "studio-blank", "{NO_SET_NOTICE}" }
            }
            div { class: "studio-foot",
                button { class: "btn btn-primary studio-foot-button", disabled: true, "Add Cut" }
            }
        }
    }
}

#[component]
pub(super) fn Side(failed: bool) -> Element {
    let platform = use_context::<Platform>();
    let state = state();
    let held = state.docs.read();
    let Some(docs) = held.as_ref() else {
        return rsx! {};
    };
    let chosen = (state.cut)();
    let framing = (state.framing)();
    let span = span_of(docs);
    let adder = platform.clone();
    let mut framing_signal = state.framing;
    let mut sight = state.sight;

    rsx! {
        Loaders {}
        div { class: "studio-lower",
            if failed {
                div { class: "studio-failed", "{WRITE_FAILED_NOTICE}" }
            }
            div { class: "studio-table console",
                Header {}
                if docs.imgcut.count() == 0 {
                    div { class: "studio-blank", "{NO_CUTS_NOTICE}" }
                } else {
                    div { class: "studio-table-body scroll",
                        for at in 0..docs.imgcut.count() {
                            {
                                let (namer, trimmer, dropper) = (platform.clone(), platform.clone(), platform.clone());
                                let framed = framing == Some(at);
                                let armed = state.armed_for(Armed::Cut(at));
                                let class = match (chosen == Some(at), at % 2 == 0) {
                                    (true, _) => "studio-key studio-cut picked",
                                    (false, true) => "studio-key studio-cut zebra-row-even",
                                    (false, false) => "studio-key studio-cut zebra-row-odd",
                                };
                                let center = docs.imgcut.cut(at).map(|cut| (cut.x as f32 + cut.width as f32 / 2.0, cut.y as f32 + cut.height as f32 / 2.0));

                                rsx! {
                                    div { key: "{at}", class: "{class}",
                                        span { class: "studio-index", "{at}" }
                                        for cell in 0..CUT_NAME_FIELD {
                                            {
                                                let editor = platform.clone();
                                                let adrift = outside(docs, span, at, cell);
                                                let value = if framed { String::new() } else { docs.imgcut.field(at, cell).unwrap_or(0).to_string() };

                                                rsx! {
                                                    Num {
                                                        key: "{cell}",
                                                        shown: value,
                                                        class: if adrift { "studio-cut-cell adrift" } else { "studio-cut-cell" },
                                                        tip: if adrift { OUT_OF_BOUNDS } else { "" },
                                                        ontyped: move |typed: String| {
                                                            let Some(value) = settled(&typed, 0) else {
                                                                return;
                                                            };

                                                            state.edit(&editor, Tag::Cut(at, cell), |docs| match docs.imgcut.set_field(at, cell, value.max(0)) && docs.recut() {
                                                                true => vec![docs.cuts_name.clone()],
                                                                false => Vec::new(),
                                                            });
                                                        },
                                                    }
                                                }
                                            }
                                        }
                                        input {
                                            class: "input studio-cell studio-fill studio-name",
                                            r#type: "text",
                                            value: "{docs.imgcut.name(at).unwrap_or_default()}",
                                            oninput: move |event| {
                                                let typed = event.value();

                                                if !authoring::nameable(&typed) {
                                                    return;
                                                }

                                                state.edit(&namer, Tag::Cut(at, CUT_NAME_FIELD), |docs| match docs.imgcut.set_name(at, &typed) {
                                                    true => vec![docs.cuts_name.clone()],
                                                    false => Vec::new(),
                                                });
                                            },
                                        }
                                        span { class: "studio-cut-acts",
                                            button { class: if framed { "btn btn-toggle active studio-act" } else { "btn btn-neutral studio-act" }, onclick: move |_| framing_signal.set(if framed { None } else { Some(at) }), "Set" }
                                            button {
                                                class: "btn btn-neutral studio-act",
                                                onclick: move |_| {
                                                    let region = state.docs.peek().as_ref().and_then(|docs| opaque(docs, at));

                                                    if let Some(region) = region {
                                                        place(state, &trimmer, at, region);
                                                    }
                                                },
                                                "Trim"
                                            }
                                            button {
                                                class: "btn btn-neutral studio-act",
                                                onclick: move |_| {
                                                    if let Some((x, y)) = center {
                                                        let zoom = sight.peek().2;

                                                        sight.set((x - span.0 as f32 / 2.0, y - span.1 as f32 / 2.0, zoom));
                                                    }
                                                },
                                                "Find"
                                            }
                                            button { class: "btn btn-neutral studio-act", onclick: move |_| reslice(state, Some(at)), "Select" }
                                        }
                                        button {
                                            class: "btn btn-danger studio-drop",
                                            onclick: move |_| {
                                                if !state.confirmed(&dropper, Armed::Cut(at)) {
                                                    return;
                                                }

                                                let (mut cut, mut framing) = (state.cut, state.framing);

                                                state.edit(&dropper, Tag::Bulk, |docs| {
                                                    let Some(moved) = docs.imgcut.remove_cut(at) else {
                                                        return Vec::new();
                                                    };
                                                    let mut touched = vec![docs.cuts_name.clone()];

                                                    if docs.model.retarget_sprites(&moved) {
                                                        touched.push(docs.model_name.clone());
                                                    }

                                                    for (name, doc) in &mut docs.anims {
                                                        if doc.revalue(SPRITE_KIND, &moved) {
                                                            touched.push(name.clone());
                                                        }
                                                    }

                                                    docs.recut();

                                                    touched
                                                });
                                                cut.set(None);
                                                framing.set(None);
                                            },
                                            if armed { "{CONFIRM_MARK}" } else { "{CLOSE_LABEL}" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            div { class: "studio-foot",
                button {
                    class: "btn btn-primary studio-foot-button",
                    onclick: move |_| {
                        let mut added = None;

                        state.edit(&adder, Tag::Cuts, |docs| {
                            added = Some(docs.imgcut.add_cut());
                            docs.recut();

                            vec![docs.cuts_name.clone()]
                        });

                        if added.is_some() {
                            let mut cut = state.cut;

                            cut.set(None);
                            reslice(state, added);
                        }
                    },
                    "Add Cut"
                }
            }
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Interaction {
    drag: Option<(f32, f32)>,
    travel: f32,
    frame: Option<((f32, f32), (f32, f32))>,
}

#[derive(Clone, Copy)]
struct Lens {
    native: (f32, f32),
    bounds: (f32, f32),
    center: (f32, f32),
    zoom: f32,
}

impl Lens {
    fn fit(&self) -> f32 {
        if self.native.0 <= 0.0 || self.native.1 <= 0.0 || self.bounds.0 <= 0.0 || self.bounds.1 <= 0.0 {
            return 1.0;
        }

        (self.bounds.0 / self.native.0).min(self.bounds.1 / self.native.1).min(1.0)
    }

    fn scale(&self) -> f32 {
        self.fit() * self.zoom
    }

    fn frame(&self) -> (f32, f32, f32, f32) {
        let scale = self.scale();

        (self.bounds.0 / 2.0 - (self.native.0 / 2.0 + self.center.0) * scale, self.bounds.1 / 2.0 - (self.native.1 / 2.0 + self.center.1) * scale, self.native.0 * scale, self.native.1 * scale)
    }

    fn pixel(&self, local: (f32, f32)) -> Option<(f32, f32)> {
        let (x, y, wide, _) = self.frame();

        if wide <= 0.0 || self.native.0 <= 0.0 {
            return None;
        }

        let scale = wide / self.native.0;

        Some(((local.0 - x) / scale, (local.1 - y) / scale))
    }

    fn framed(&self, origin: (f32, f32), settled: (f32, f32)) -> Option<[f32; 4]> {
        let near = self.pixel(origin)?;
        let far = self.pixel(settled)?;
        let x = near.0.min(far.0).round();
        let y = near.1.min(far.1).round();
        let width = near.0.max(far.0).round() - x;
        let height = near.1.max(far.1).round() - y;

        (width >= 1.0 && height >= 1.0).then_some([x, y, width, height])
    }

    fn settle(&self, center: (f32, f32)) -> (f32, f32) {
        let padding = self.native.0.max(self.native.1) * WORLD_PADDING;
        let (horizontal, vertical) = (self.native.0 / 2.0 + padding, self.native.1 / 2.0 + padding);

        (center.0.clamp(-horizontal, horizontal), center.1.clamp(-vertical, vertical))
    }
}

#[component]
pub(super) fn Canvas() -> Element {
    let platform = use_context::<Platform>();
    let state = state();
    let mut sight = state.sight;
    let mut bounds = use_signal(|| (0.0f32, 0.0f32));
    let mut held = use_signal(Interaction::default);
    let mut pending = use_signal(|| 0.0f32);
    let mut gliding = use_signal(|| false);
    let glider = platform.clone();
    let source = use_memo(move || state.docs.read().as_ref().map_or_else(String::new, |docs| format!("data:image/png;base64,{}", STANDARD.encode(&docs.png))));
    let docs_held = state.docs.read();
    let Some(docs) = docs_held.as_ref() else {
        return rsx! {};
    };
    let (span_x, span_y) = span_of(docs);
    let native = (span_x as f32, span_y as f32);
    let (center_x, center_y, zoom) = sight();
    let lens = Lens { native, bounds: bounds(), center: (center_x, center_y), zoom };
    let (x, y, wide, tall) = lens.frame();
    let scale = lens.scale();
    let framing = (state.framing)();
    let chosen = (state.cut)();
    let drawing = held().frame.and_then(|(origin, now)| lens.framed(origin, now));
    let outlines: Vec<([f32; 4], bool)> = (0..docs.imgcut.count())
        .filter(|at| framing != Some(*at))
        .filter_map(|at| docs.imgcut.cut(at).map(|cut| ([cut.x as f32, cut.y as f32, cut.width as f32, cut.height as f32], chosen == Some(at))))
        .chain(drawing.map(|drawn| (drawn, true)))
        .collect();
    let cursor = match (held().frame.is_some(), held().drag.is_some(), framing.is_some()) {
        (true, ..) | (false, false, true) => "crosshair",
        (false, true, _) => "grabbing",
        (false, false, false) => "grab",
    };
    let shroud = drawing.filter(|_| framing.is_some()).map(|drawn| (x + drawn[0] * scale, y + drawn[1] * scale, drawn[2] * scale, drawn[3] * scale));
    let lensed = move || Lens { native, bounds: *bounds.peek(), center: (sight.peek().0, sight.peek().1), zoom: sight.peek().2 };
    let capturer = platform.clone();
    let mut framing_signal = state.framing;

    rsx! {
        div { class: "studio-stage",
            div {
                id: "{CANVAS_ID}",
                class: "studio-canvas console",
                style: "cursor: {cursor};",
                onresize: move |event| {
                    if let Ok(size) = event.data().get_content_box_size() {
                        bounds.set((size.width as f32, size.height as f32));
                    }
                },
                oncontextmenu: move |event| event.prevent_default(),
                onpointerdown: move |event| {
                    let point = event.data().element_coordinates();
                    let at = (point.x as f32, point.y as f32);

                    capturer.host().capture_pointer(CANVAS_ID, event.data().pointer_id());

                    match event.data().trigger_button() {
                        Some(MouseButton::Secondary) if state.framing.peek().is_some() => held.set(Interaction { frame: Some((at, at)), ..Interaction::default() }),
                        Some(MouseButton::Primary) => held.set(Interaction { drag: Some(at), ..Interaction::default() }),
                        _ => {}
                    }
                },
                onpointermove: move |event| {
                    let point = event.data().element_coordinates();
                    let local = (point.x as f32, point.y as f32);
                    let mut interaction = *held.peek();

                    if let Some((origin, _)) = interaction.frame {
                        interaction.frame = Some((origin, local));
                        held.set(interaction);

                        return;
                    }

                    let Some(origin) = interaction.drag else {
                        return;
                    };
                    let lens = lensed();
                    let scale = lens.scale();

                    if scale <= 0.0 {
                        return;
                    }

                    interaction.drag = Some(local);
                    interaction.travel += (local.0 - origin.0).abs() + (local.1 - origin.1).abs();
                    held.set(interaction);

                    let center = lens.settle((lens.center.0 - (local.0 - origin.0) / scale, lens.center.1 - (local.1 - origin.1) / scale));

                    sight.set((center.0, center.1, lens.zoom));
                },
                onpointerup: move |event| {
                    let interaction = std::mem::take(&mut *held.write());
                    let lens = lensed();

                    if let Some((origin, settled)) = interaction.frame {
                        let drawn = lens.framed(origin, settled).filter(|drawn| drawn[2] * drawn[3] >= MIN_FRAME_AREA);

                        if let Some((at, drawn)) = framing_signal.write().take().zip(drawn) {
                            place(state, &platform, at, [drawn[0] as i32, drawn[1] as i32, drawn[2] as i32, drawn[3] as i32]);
                        }

                        return;
                    }

                    if interaction.drag.is_none() || interaction.travel > CLICK_SLOP {
                        return;
                    }

                    let point = event.data().element_coordinates();
                    let hit = lens.pixel((point.x as f32, point.y as f32)).and_then(|at| state.docs.peek().as_ref().and_then(|docs| over(docs, at)));

                    reslice(state, hit);
                },
                onpointercancel: move |_| held.set(Interaction::default()),
                onlostpointercapture: move |_| held.set(Interaction::default()),
                onwheel: move |event| {
                    event.prevent_default();

                    let pixels = match event.data().delta() {
                        WheelDelta::Pixels(vector) => -(vector.y as f32) / WHEEL_NOTCH * LINE_PIXELS,
                        WheelDelta::Lines(vector) => -(vector.y as f32) / 3.0 * LINE_PIXELS,
                        WheelDelta::Pages(vector) => -(vector.y as f32) * LINE_PIXELS * 10.0,
                    };

                    if pixels == 0.0 {
                        return;
                    }

                    pending.with_mut(|left| *left += pixels);

                    if *gliding.peek() {
                        return;
                    }

                    let glider = glider.clone();

                    gliding.set(true);
                    spawn(async move {
                        loop {
                            glider.host().sleep(GLIDE_MS).await;

                            let left = *pending.peek();

                            if left == 0.0 {
                                break;
                            }

                            let step = if left.abs() < ZOOM_EPSILON { left } else { left * (1.0 - (-ZOOM_DECAY_RATE * GLIDE_MS as f32 / 1000.0).exp()) };
                            let (center_x, center_y, zoom) = *sight.peek();

                            pending.set(left - step);
                            sight.set((center_x, center_y, (zoom * (step * ZOOM_RATE_PER_PIXEL).exp()).clamp(ZOOM_MIN, ZOOM_MAX)));
                        }

                        gliding.set(false);
                    });
                },
                img {
                    class: if scale >= CRISP_MAGNIFICATION { "studio-sheet-art crisp" } else { "studio-sheet-art" },
                    style: "left: {x}px; top: {y}px; width: {wide}px; height: {tall}px;",
                    draggable: false,
                    src: "{source}",
                }
                if let Some((left, top, wide, tall)) = shroud {
                    div { class: "studio-shroud", style: "left: {left}px; top: {top}px; width: {wide}px; height: {tall}px;" }
                } else if framing.is_some() {
                    div { class: "studio-shroud whole" }
                }
                div { class: "studio-sheet-bounds", style: "left: {x}px; top: {y}px; width: {wide}px; height: {tall}px; border-width: {BOUNDS_WIDTH}px;" }
                for (at, (outline, bold)) in outlines.into_iter().enumerate().filter(|(_, (outline, _))| outline[2] * scale > 0.0 && outline[3] * scale > 0.0) {
                    {
                        let edge = if bold { BOLD_WIDTH } else { THIN_WIDTH };
                        let (left, top, wide, tall) = (x + outline[0] * scale, y + outline[1] * scale, outline[2] * scale, outline[3] * scale);

                        rsx! {
                            div { key: "{at}", class: "studio-outline", style: "left: {left}px; top: {top}px; width: {wide}px; height: {tall}px; border-width: {edge}px;" }
                        }
                    }
                }
                div { class: "toast-slot",
                    div { class: if framing.is_some() { "toast hint-banner" } else { "toast hint-banner hidden" }, "{FRAME_HINT}" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lens() -> Lens {
        Lens { native: (100.0, 50.0), bounds: (400.0, 400.0), center: (0.0, 0.0), zoom: 2.0 }
    }

    // a sheet smaller than the stage is never blown up to fit, only zoomed
    #[test]
    fn the_sheet_sits_centered_at_its_own_size_times_the_zoom() {
        assert_eq!(lens().frame(), (100.0, 150.0, 200.0, 100.0));
        assert_eq!(lens().pixel((100.0, 150.0)), Some((0.0, 0.0)));
        assert_eq!(lens().pixel((300.0, 250.0)), Some((100.0, 50.0)));
    }

    #[test]
    fn a_dragged_frame_comes_back_in_whole_sheet_pixels() {
        assert_eq!(lens().framed((121.0, 171.0), (160.0, 190.0)), Some([11.0, 11.0, 19.0, 9.0]));
        assert_eq!(lens().framed((120.0, 170.0), (120.5, 170.5)), None);
    }
}
