use std::collections::HashMap;

use dioxus::prelude::*;
use tracing::warn;

use codex::graphics::rig::{ModelPart, Opaque, Rig, SpriteCut};
use codex::graphics::tools::timeline as curve;
use foundry::domains::settings::{Faults, Scope, Shown, StudioSettings, Switch, Tier};
use foundry::systems::animation::authoring::{self, Cadence, Maanim, EASES, FIELDS, NAME_FIELD};
use foundry::systems::animation::posing::Gizmo;

use crate::app::remember_settings;
use crate::platform::Platform;
use crate::systems::animation;
use crate::systems::context;
use crate::widget::Tip;

use super::blame::Blame;
use super::timeline::{self, Board};
use super::tree::{self, Subject, Summon, Tree};
use super::{state, Armed, Docs, Focus, Readout, StudioState, Tag, CLOSE_LABEL, CONFIRM_MARK, NO_SET_HINT, NO_SET_NOTICE, SEPARATOR, WRITE_FAILED_NOTICE};

const NO_MOTION_NOTICE: &str = "This animation has no channels to edit";
const EMPTY_TRACK_NOTICE: &str = "This channel holds no keyframes";
const NO_ENTRY_CHOSEN: &str = "Select a part or channel to edit";
const NO_PART_CHOSEN: &str = "Select a part to edit its rest pose";
const NO_SPRITE_NOTICE: &str = "none";
const PAST_ATLAS_NOTICE: &str = "past the atlas";
const BLANK_CUT_NOTICE: &str = "nothing visible";
const WHOLE_CUT_NOTICE: &str = "the whole cut";
const UNNAMED_CUT_NOTICE: &str = "unnamed";
const NO_PART_NOTICE: &str = "This channel drives a part the model does not declare";
const LOST_PART_NOTICE: &str = "This part is no longer in the loaded model";
const ROOT_FIELD_HINT: &str = "The root ignores this column; key an X or Y channel instead";
const LOOP_DEFAULT: i32 = 1;
const LOOP_HINT: &str = "1";
const CELL_HINT: &str = "0";
const BUFFER_MARK: char = '!';
const PAGE_DIALS: usize = 8;
const PAGE_BACK: &str = "\u{25c2}";
const PAGE_NEXT: &str = "\u{25b8}";
const PLACE_X_FIELD: usize = 4;
const PLACE_Y_FIELD: usize = 5;
const KEY_FIELDS: [&str; 3] = ["Frame", "Value", "Power"];
const FRAME_CELL: usize = 0;
const VALUE_CELL: usize = 1;
const POWER_CELL: usize = 3;
const SEGMENT_TOP: f32 = 0.3;
const SEGMENT_BOTTOM: f32 = 0.88;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Span {
    Head,
    Tail,
    Only,
}

impl Span {
    fn tint(self) -> f32 {
        match self {
            Span::Head => SEGMENT_TOP,
            Span::Tail | Span::Only => SEGMENT_BOTTOM,
        }
    }
}

fn spanned(at: usize, active: Option<usize>, rows: usize) -> Option<Span> {
    let anchor = active?;
    let reaching = anchor + 1;

    if reaching >= rows {
        return (at == anchor).then_some(Span::Only);
    }

    match at {
        _ if at == anchor => Some(Span::Head),
        _ if at == reaching => Some(Span::Tail),
        _ => None,
    }
}

fn stepped<T: Copy + PartialEq>(all: &[T], held: T) -> T {
    let at = all.iter().position(|known| *known == held).map_or(0, |at| at + 1);

    all.get(at % all.len().max(1)).copied().unwrap_or(held)
}

pub(super) fn shown(value: i32, default: i32) -> String {
    if value == default { String::new() } else { value.to_string() }
}

pub(super) fn settled(value: &str, default: i32) -> Option<i32> {
    if value.is_empty() {
        return Some(default);
    }

    value.parse().ok()
}

pub(super) fn typable(value: &str) -> bool {
    let mut chars = value.strip_prefix(BUFFER_MARK).unwrap_or(value).chars();

    match chars.next() {
        None => true,
        Some('-') => chars.all(|digit| digit.is_ascii_digit()),
        Some(first) if first.is_ascii_digit() => chars.all(|digit| digit.is_ascii_digit()),
        Some(_) => false,
    }
}

fn numeric(event: &KeyboardEvent) -> bool {
    let held = event.modifiers();

    match event.key() {
        Key::Character(typed) if !held.ctrl() && !held.meta() => typed.chars().all(|glyph| glyph.is_ascii_digit() || glyph == '-' || glyph == BUFFER_MARK),
        _ => true,
    }
}

#[component]
pub(super) fn Num(
    shown: String,
    #[props(default = CELL_HINT.to_owned())] hint: String,
    #[props(default)] class: String,
    #[props(default)] inert: bool,
    #[props(default)] tip: String,
    #[props(default)] onseat: Option<EventHandler<MountedEvent>>,
    ontyped: EventHandler<String>,
) -> Element {
    let mut buffered: Signal<Option<String>> = use_signal(|| None);
    let mut local: Signal<Option<String>> = use_signal(|| None);
    let seen = local().unwrap_or(shown);

    let cell = rsx! {
        input {
            class: "input studio-cell {class}",
            r#type: "text",
            inputmode: "numeric",
            placeholder: "{hint}",
            readonly: inert,
            value: "{seen}",
            onblur: move |_| local.set(None),
            onmounted: move |event| {
                if let Some(seat) = onseat {
                    seat.call(event);
                }
            },
            onkeydown: move |event| {
                if !numeric(&event) {
                    event.prevent_default();
                }
            },
            oninput: move |event| {
                let typed = event.value();

                if inert || !typable(&typed) {
                    return;
                }

                local.set(Some(typed.clone()));

                match typed.strip_prefix(BUFFER_MARK) {
                    Some(held) => buffered.set(Some(held.to_owned())),
                    None => {
                        buffered.set(None);
                        ontyped.call(typed);
                    }
                }
            },
            onchange: move |_| {
                let held = buffered.write().take();

                local.set(None);

                if let Some(held) = held {
                    ontyped.call(held);
                }
            },
        }
    };

    if tip.is_empty() {
        return cell;
    }

    rsx! {
        span { class: "studio-tipped {class}",
            Tip { text: tip, hover: true, {cell} }
        }
    }
}

fn current(state: StudioState, docs: &Docs) -> Option<usize> {
    docs.anim(state.anim.peek().as_deref())
}

fn rekey(state: StudioState, platform: &Platform, tag: Tag, change: impl FnOnce(&mut Maanim) -> bool) -> bool {
    state.edit(platform, tag, |docs| {
        let Some((name, doc)) = current(state, docs).and_then(|at| docs.anims.get_mut(at)) else {
            return Vec::new();
        };

        match change(doc) {
            true => vec![name.clone()],
            false => Vec::new(),
        }
    })
}

fn neutral(state: StudioState, docs: &Docs) -> i32 {
    let track = (state.track)().and_then(|at| current(state, docs).and_then(|anim| docs.anims.get(anim)).and_then(|(_, doc)| doc.track(at)));

    match (state.chosen(), track) {
        (Some(part), Some(track)) => authoring::neutral_value(track.kind, part, Some(docs.model.model())),
        _ => 0,
    }
}

#[component]
fn Keys() -> Element {
    let platform = use_context::<Platform>();
    let state = state();
    let mut viewer = animation::viewer();
    let mut cells: Signal<HashMap<(usize, usize), MountedEvent>> = use_signal(HashMap::new);
    let mut chase: Signal<Option<(usize, usize)>> = use_signal(|| None);

    use_effect(move || {
        let Some(wanted) = chase() else {
            return;
        };
        let seat = cells.peek().get(&wanted).cloned();

        chase.set(None);

        if let Some(seat) = seat {
            spawn(async move {
                if let Err(err) = seat.set_focus(true).await {
                    warn!("A keyframe cell could not take the caret after its row moved: {err}");
                }
            });
        }
    });

    let active = use_memo(move || {
        let frame = viewer.playhead();
        let held = state.docs.read();
        let doc = held.as_ref().and_then(|docs| docs.anim((state.anim)().as_deref()).and_then(|at| docs.anims.get(at)))?;

        curve::playhead(doc.1.track((state.track)()?)?, frame).map(|playhead| playhead.key)
    });
    let active = active();
    let held = state.docs.read();
    let Some(docs) = held.as_ref() else {
        return rsx! {};
    };
    let doc = docs.anim((state.anim)().as_deref()).and_then(|at| docs.anims.get(at)).map(|(_, doc)| doc);
    let track = (state.track)();
    let held_curve = track.and_then(|at| doc.and_then(|doc| doc.track(at)));
    let rows = held_curve.map_or(0, |curve| curve.keyframes.len());
    let rest = neutral(state, docs);
    let vacancy = match (doc.map(|_| track.is_some()), (state.anim)().is_some()) {
        (Some(true), _) => EMPTY_TRACK_NOTICE,
        (Some(false), _) => NO_ENTRY_CHOSEN,
        (None, _) => NO_MOTION_NOTICE,
    };
    let adder = platform.clone();
    let looper = platform.clone();
    let looping = held_curve.map_or(0, |curve| curve.loop_count);

    rsx! {
        div { class: "studio-table console",
            div { class: "studio-table-head zebra-header",
                span { class: "studio-index", "#" }
                for label in KEY_FIELDS {
                    span { class: "studio-fill", "{label}" }
                }
                span { class: "studio-ease", "Curve" }
                span { class: "studio-step", "Action" }
                span { class: "studio-drop", "{CLOSE_LABEL}" }
            }
            if rows == 0 {
                div { class: "studio-blank", "{vacancy}" }
            }
            if let Some((curve, track)) = held_curve.zip(track).filter(|_| rows > 0) {
                div { class: "studio-table-body scroll",
                    for (at, key) in curve.keyframes.iter().enumerate() {
                        {
                            let (framer, valuer, powerer, easer, dropper) = (platform.clone(), platform.clone(), platform.clone(), platform.clone(), platform.clone());
                            let (start, end) = (key.frame, curve.keyframes.get(at + 1).map_or(key.frame, |next| next.frame).max(key.frame));
                            let powered = authoring::ease_takes_power(key.ease);
                            let armed = state.armed_for(Armed::Key(at));
                            let style = match spanned(at, active, rows) {
                                Some(span) => format!("background: color-mix(in srgb, var(--primary) {}%, transparent);", span.tint() * 100.0),
                                None => String::new(),
                            };
                            rsx! {
                                div { key: "{at}", class: if at % 2 == 0 { "studio-key zebra-row-even" } else { "studio-key zebra-row-odd" }, style: "{style}",
                                    span { class: "studio-index", "{at}" }
                                    Num {
                                        shown: shown(key.frame, 0),
                                        class: "studio-fill",
                                        onseat: move |event| {
                                            cells.write().insert((at, FRAME_CELL), event);
                                        },
                                        ontyped: move |typed: String| {
                                            let Some(value) = settled(&typed, 0) else {
                                                return;
                                            };
                                            let mut landed = None;

                                            rekey(state, &framer, Tag::Key(at, FRAME_CELL), |doc| {
                                                let changed = doc.edit(track).and_then(|held| held.keyframes.get_mut(at)).is_some_and(|key| std::mem::replace(&mut key.frame, value) != value);

                                                if changed {
                                                    let order = doc.track(track).map(|held| {
                                                        let mut order: Vec<usize> = (0..held.keyframes.len()).collect();

                                                        order.sort_by_key(|at| held.keyframes[*at].frame);
                                                        order
                                                    });

                                                    if let Some(order) = order.filter(|order| order.iter().enumerate().any(|(to, from)| to != *from)) {
                                                        doc.sort_keys(track);
                                                        landed = order.iter().position(|from| *from == at);
                                                    }
                                                }

                                                changed
                                            });

                                            if let Some(to) = landed {
                                                chase.set(Some((to, FRAME_CELL)));
                                            }
                                        },
                                    }
                                    Num {
                                        shown: shown(key.value, rest),
                                        hint: rest.to_string(),
                                        class: "studio-fill",
                                        ontyped: move |typed: String| {
                                            let Some(value) = settled(&typed, rest) else {
                                                return;
                                            };

                                            rekey(state, &valuer, Tag::Key(at, VALUE_CELL), |doc| doc.edit(track).and_then(|held| held.keyframes.get_mut(at)).is_some_and(|key| std::mem::replace(&mut key.value, value) != value));
                                        },
                                    }
                                    Num {
                                        shown: shown(key.ease_power, 0),
                                        class: "studio-fill",
                                        inert: !powered,
                                        ontyped: move |typed: String| {
                                            let Some(value) = settled(&typed, 0) else {
                                                return;
                                            };

                                            rekey(state, &powerer, Tag::Key(at, POWER_CELL), |doc| doc.edit(track).and_then(|held| held.keyframes.get_mut(at)).is_some_and(|key| std::mem::replace(&mut key.ease_power, value) != value));
                                        },
                                    }
                                    select {
                                        class: "combo dial studio-ease",
                                        onchange: move |event: FormEvent| {
                                            let Some(value) = authoring::ease_value(&event.value()) else {
                                                return;
                                            };

                                            rekey(state, &easer, Tag::Ease(at), |doc| doc.edit(track).and_then(|held| held.keyframes.get_mut(at)).is_some_and(|key| std::mem::replace(&mut key.ease, value) != value));
                                        },
                                        for label in EASES {
                                            option { value: "{label}", selected: authoring::ease_label(key.ease) == label, "{label}" }
                                        }
                                    }
                                    span { class: "studio-step studio-acts",
                                        button { class: "btn btn-neutral studio-act", onclick: move |_| viewer.seek(start as f32), "View" }
                                        button { class: "btn btn-neutral studio-act", onclick: move |_| viewer.bound(start as f32, end as f32), "Bound" }
                                    }
                                    button {
                                        class: "btn btn-danger studio-drop",
                                        onclick: move |_| {
                                            if !state.confirmed(&dropper, Armed::Key(at)) {
                                                return;
                                            }

                                            rekey(state, &dropper, Tag::Keys, |doc| doc.remove_key(track, at));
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
            if let Some(track) = track.filter(|_| held_curve.is_some()) {
                div { class: "studio-loop card-primary",
                    span { "Loop" }
                    Num {
                        shown: shown(looping, LOOP_DEFAULT),
                        hint: LOOP_HINT,
                        class: "studio-loop-cell",
                        ontyped: move |typed: String| {
                            let Some(value) = settled(&typed, LOOP_DEFAULT) else {
                                return;
                            };

                            rekey(state, &looper, Tag::Loop, |doc| doc.edit(track).is_some_and(|held| std::mem::replace(&mut held.loop_count, value) != value));
                        },
                    }
                    span { "{authoring::loop_label(looping)}" }
                }
            }
            button {
                class: "btn btn-primary studio-foot-button",
                disabled: doc.is_none(),
                onclick: move |_| {
                    let Some(track) = *state.track.peek() else {
                        return;
                    };

                    rekey(state, &adder, Tag::Keys, |doc| doc.add_key(track).is_some());
                },
                "Add Keyframe"
            }
        }
    }
}

#[component]
fn Fields(row: Option<usize>) -> Element {
    let platform = use_context::<Platform>();
    let state = state();
    let mut summoned = state.menu;
    let held = state.docs.read();
    let Some(docs) = held.as_ref() else {
        return rsx! {};
    };
    let part = (state.part)().filter(|at| *at < docs.model.count());
    let hints = authoring::defaults(docs.model.model());
    let cuts = docs.sheet.cuts.len();
    let rooted = part.is_some_and(|part| docs.model.parent(part).is_none());
    let row = row.filter(|row| *row < docs.model.offsets());
    let (x, y) = row.and_then(|row| docs.model.offset(row)).unwrap_or_default();
    let adder = platform.clone();

    rsx! {
        div {
            class: "studio-table console",
            oncontextmenu: move |event| {
                event.prevent_default();
                event.stop_propagation();

                let at = event.data().client_coordinates();

                summoned.set(Some(Summon { at: (at.x, at.y), subject: Subject::Fields }));
            },
            div { class: "studio-table-head zebra-header",
                span { class: "studio-index", "#" }
                span { class: "studio-fact-label", "Field" }
                span { class: "studio-fill", "Value" }
            }
            match part {
                None => rsx! { div { class: "studio-blank", "{NO_PART_CHOSEN}" } },
                Some(part) => rsx! {
                    div { class: "studio-table-body scroll",
                        for (at, label) in FIELDS.iter().enumerate() {
                            {
                                let editor = platform.clone();
                                let named = at == NAME_FIELD;
                                let inert = matches!(at, PLACE_X_FIELD | PLACE_Y_FIELD) && rooted;
                                let fallback = hints.get(at).copied().unwrap_or(0);

                                rsx! {
                                    div { key: "{at}", class: if at % 2 == 0 { "studio-field zebra-row-even" } else { "studio-field zebra-row-odd" },
                                        span { class: "studio-index", if !named { "{at}" } }
                                        span { class: if inert { "studio-fact-label weak" } else { "studio-fact-label" }, "{label}" }
                                        if named {
                                            input {
                                                class: "input studio-cell studio-fill studio-name",
                                                r#type: "text",
                                                value: "{docs.model.name(part).unwrap_or_default()}",
                                                oninput: move |event| {
                                                    let typed = event.value();

                                                    if !authoring::nameable(&typed) {
                                                        return;
                                                    }

                                                    state.edit(&editor, Tag::Field(at), |docs| match docs.model.set_name(part, &typed) {
                                                        true => vec![docs.model_name.clone()],
                                                        false => Vec::new(),
                                                    });
                                                },
                                            }
                                        } else {
                                            Num {
                                                shown: docs.model.field(part, at).unwrap_or(0).to_string(),
                                                hint: fallback.to_string(),
                                                class: "studio-fill studio-name",
                                                inert,
                                                tip: if inert { ROOT_FIELD_HINT } else { "" },
                                                ontyped: move |typed: String| {
                                                    let Some(value) = settled(&typed, fallback) else {
                                                        return;
                                                    };

                                                    state.edit(&editor, Tag::Field(at), |docs| {
                                                        let bounded = authoring::bound(docs.model.model(), cuts, at, value);

                                                        match docs.model.set_field(part, at, bounded) {
                                                            true => vec![docs.model_name.clone()],
                                                            false => Vec::new(),
                                                        }
                                                    });
                                                },
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                },
            }
        }
        div { class: "studio-foot",
            div { class: "studio-loop card-primary",
                span { "Offset" }
                for (axis, value) in [x, y].into_iter().enumerate() {
                    {
                        let shifter = platform.clone();

                        rsx! {
                            Num {
                                key: "{axis}",
                                shown: value.to_string(),
                                class: "studio-align-cell",
                                inert: row.is_none(),
                                ontyped: move |typed: String| {
                                    let (Some(value), Some(row)) = (settled(&typed, 0), row) else {
                                        return;
                                    };

                                    state.edit(&shifter, Tag::Axis(axis), |docs| match docs.model.set_offset(row, axis, value) {
                                        true => vec![docs.model_name.clone()],
                                        false => Vec::new(),
                                    });
                                },
                            }
                        }
                    }
                }
            }
            button { class: "btn btn-primary studio-foot-button", onclick: move |_| tree::add_part(state, &adder, *state.part.peek()), "Add Part" }
        }
    }
}

#[component]
pub(super) fn Entity(blame: ReadSignal<Blame>) -> Element {
    let state = state();
    let viewer = animation::viewer();
    let failed = (state.failed)();
    let row = {
        let held = state.staged.rig.read();

        viewer.placed().offset(held.as_ref().map_or(0, |rig| rig.model.alignment.len()))
    };

    rsx! {
        Tree { blame }
        div { class: "studio-lower",
            if failed {
                div { class: "studio-failed", "{WRITE_FAILED_NOTICE}" }
            }
            if state.channeled() {
                Keys {}
            } else {
                Fields { row }
            }
        }
    }
}

#[component]
pub(super) fn VacantEntity() -> Element {
    rsx! {
        div { class: "studio-tree console studio-blank", "{NO_SET_NOTICE}" }
        div { class: "studio-lower",
            div { class: "studio-table console",
                div { class: "studio-table-head zebra-header",
                    span { class: "studio-index", "#" }
                    for label in KEY_FIELDS {
                        span { class: "studio-fill", "{label}" }
                    }
                    span { class: "studio-ease", "Curve" }
                    span { class: "studio-step", "Action" }
                    span { class: "studio-drop", "{CLOSE_LABEL}" }
                }
                div { class: "studio-blank", "{NO_SET_HINT}" }
            }
            div { class: "studio-foot",
                button { class: "btn btn-primary studio-foot-button", disabled: true, "Add Keyframe" }
            }
        }
    }
}

fn pair(left: i32, right: i32) -> String {
    format!("{left}, {right}")
}

fn margin(cut: Option<&SpriteCut>, opaque: Option<Opaque>) -> String {
    let Some(cut) = cut else {
        return String::new();
    };
    let Some(seen) = opaque else {
        return WHOLE_CUT_NOTICE.to_owned();
    };
    let left = seen.x.saturating_sub(cut.x);
    let top = seen.y.saturating_sub(cut.y);
    let right = cut.width.saturating_sub(left).saturating_sub(seen.width);
    let bottom = cut.height.saturating_sub(top).saturating_sub(seen.height);

    format!("{left}, {top}, {right}, {bottom}")
}

fn model_rows(index: Option<usize>, part: Option<&ModelPart>) -> [(&'static str, String); 8] {
    let named = match (index, part) {
        (Some(index), Some(part)) => match part.name.trim() {
            "" => index.to_string(),
            name => format!("{index}{SEPARATOR}{name}"),
        },
        (Some(index), None) => format!("{index}{SEPARATOR}{NO_PART_NOTICE}"),
        (None, _) => String::new(),
    };

    [
        ("Part", named),
        ("Parent", part.map_or_else(String::new, |part| part.parent.to_string())),
        ("Sprite", part.map_or_else(String::new, |part| part.sprite.to_string())),
        ("Z Order", part.map_or_else(String::new, |part| part.z.to_string())),
        ("Offset", part.map_or_else(String::new, |part| pair(part.x, part.y))),
        ("Pivot", part.map_or_else(String::new, |part| pair(part.pivot_x, part.pivot_y))),
        ("Scale", part.map_or_else(String::new, |part| pair(part.scale_x, part.scale_y))),
        ("Opacity", part.map_or_else(String::new, |part| part.opacity.to_string())),
    ]
}

fn atlas_rows(index: Option<usize>, part: Option<&ModelPart>, rig: Option<&Rig>) -> [(&'static str, String); 8] {
    let sheet = rig.map(|rig| &rig.sheet);
    let cuts = sheet.map_or(0, |sheet| sheet.cuts.len());
    let at = part.and_then(|part| usize::try_from(part.sprite).ok()).filter(|at| *at < cuts);
    let cut = at.zip(sheet).and_then(|(at, sheet)| sheet.cuts.get(at));
    let opaque = at.zip(sheet).and_then(|(at, sheet)| sheet.opaque.get(at).copied().flatten());
    let named = match (index, part) {
        (Some(index), Some(part)) => match part.name.trim() {
            "" => index.to_string(),
            name => format!("{index}{SEPARATOR}{name}"),
        },
        (Some(index), None) => format!("{index}{SEPARATOR}{LOST_PART_NOTICE}"),
        (None, _) => String::new(),
    };
    let sprite = match (part, at) {
        (None, _) => String::new(),
        (Some(_), Some(at)) => format!("{at} of {cuts}"),
        (Some(part), None) if part.sprite < 0 => NO_SPRITE_NOTICE.to_owned(),
        (Some(part), None) => format!("{}{SEPARATOR}{PAST_ATLAS_NOTICE}", part.sprite),
    };
    let span = |width: i32, height: i32| format!("{width} \u{00d7} {height}");
    let region = |name: &str| match name.trim() {
        "" => UNNAMED_CUT_NOTICE.to_owned(),
        named => named.to_owned(),
    };

    [
        ("Part", named),
        ("Sprite", sprite),
        ("Cut", cut.map_or_else(String::new, |cut| pair(cut.x, cut.y))),
        ("Size", cut.map_or_else(String::new, |cut| span(cut.width, cut.height))),
        ("Drawn", opaque.map_or_else(|| cut.map_or_else(String::new, |_| BLANK_CUT_NOTICE.to_owned()), |seen| span(seen.width, seen.height))),
        ("Margin", margin(cut, opaque)),
        ("Region", cut.map_or_else(String::new, |cut| region(&cut.name))),
        ("File", sheet.map_or_else(String::new, |sheet| sheet.image_name.clone())),
    ]
}

#[component]
fn Facts(focus: Focus, index: Option<usize>) -> Element {
    let state = state();
    let held = state.staged.rig.read();
    let rig = held.as_deref();
    let part = index.zip(rig).and_then(|(at, rig)| rig.model.parts.get(at));
    let (label, rows) = match focus {
        Focus::Curve => ("Model", model_rows(index, part)),
        Focus::Part => ("Atlas", atlas_rows(index, part, rig)),
    };

    rsx! {
        div { class: "studio-facts",
            div { class: "studio-table-head zebra-header", span { class: "studio-fill", "{label}" } }
            for (stripe, (label, value)) in rows.into_iter().enumerate() {
                div { key: "{stripe}", class: if stripe % 2 == 0 { "studio-fact zebra-row-even" } else { "studio-fact zebra-row-odd" },
                    span { class: "studio-fact-label", "{label}" }
                    span { class: "studio-fact-value", "{value}" }
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Dial {
    Gizmo,
    Onion,
    Module,
    Fault,
    Rig,
    Hierarchy,
    Selected,
    Origin,
    Entity,
    World,
}

impl Dial {
    const ALL: [Dial; 10] = [Dial::Gizmo, Dial::Onion, Dial::Entity, Dial::Rig, Dial::Hierarchy, Dial::Selected, Dial::World, Dial::Origin, Dial::Module, Dial::Fault];

    fn pages() -> usize {
        Dial::ALL.len().div_ceil(PAGE_DIALS).max(1)
    }

    fn page(page: usize) -> &'static [Dial] {
        let from = (page * PAGE_DIALS).min(Dial::ALL.len());
        let to = (from + PAGE_DIALS).min(Dial::ALL.len());

        &Dial::ALL[from..to]
    }

    fn label(self) -> &'static str {
        match self {
            Dial::Gizmo => "Gizmo",
            Dial::Onion => "Onionskin",
            Dial::Module => "Module",
            Dial::Fault => "Fault",
            Dial::Rig => "Rig",
            Dial::Hierarchy => "Hierarchy",
            Dial::Selected => "Selected",
            Dial::Origin => "Origin",
            Dial::Entity => "Entity",
            Dial::World => "World",
        }
    }

    fn live(self, animated: bool) -> bool {
        self != Dial::Gizmo || animated
    }

    fn tier(self, anim: &mut StudioSettings) -> Option<&mut Tier> {
        match self {
            Dial::Rig => Some(&mut anim.rig),
            Dial::Hierarchy => Some(&mut anim.hierarchy),
            Dial::Selected => Some(&mut anim.selected),
            _ => None,
        }
    }

    fn sight(self, anim: &mut StudioSettings) -> Option<&mut Shown> {
        match self {
            Dial::Origin => Some(&mut anim.origin),
            Dial::World => Some(&mut anim.world),
            _ => None,
        }
    }

    fn options(self) -> Vec<&'static str> {
        match self {
            Dial::Gizmo => Gizmo::ALL.iter().map(|held| held.label()).collect(),
            Dial::Onion => Switch::ALL.iter().map(|held| held.label()).collect(),
            Dial::Module => Readout::ALL.iter().map(|held| held.label()).collect(),
            Dial::Fault => Faults::ALL.iter().map(|held| held.label()).collect(),
            Dial::Entity => Scope::ALL.iter().map(|held| held.label()).collect(),
            Dial::Rig | Dial::Hierarchy | Dial::Selected => Tier::ALL.iter().map(|held| held.label()).collect(),
            Dial::Origin | Dial::World => Shown::ALL.iter().map(|held| held.label()).collect(),
        }
    }

    fn held(self, anim: &StudioSettings, animated: bool, readout: Readout) -> &'static str {
        match self {
            Dial::Gizmo if animated => anim.gizmo.label(),
            Dial::Gizmo => Gizmo::Model.label(),
            Dial::Onion => anim.onion.label(),
            Dial::Module => readout.label(),
            Dial::Fault => anim.faults.label(),
            Dial::Entity => anim.entity.label(),
            Dial::Rig => anim.rig.label(),
            Dial::Hierarchy => anim.hierarchy.label(),
            Dial::Selected => anim.selected.label(),
            Dial::Origin => anim.origin.label(),
            Dial::World => anim.world.label(),
        }
    }

    fn set(self, state: StudioState, anim: &mut StudioSettings, at: usize) {
        let (mut readout, mut onioning) = (state.readout, state.onioning);

        match self {
            Dial::Gizmo => anim.gizmo = Gizmo::ALL.get(at).copied().unwrap_or(anim.gizmo),
            Dial::Onion => {
                let next = Switch::ALL.get(at).copied().unwrap_or(anim.onion);

                anim.onion_arm(next.on());
                onioning.set(next.on());
            }
            Dial::Module => {
                if let Some(next) = Readout::ALL.get(at) {
                    readout.set(*next);
                }
            }
            Dial::Fault => anim.faults = Faults::ALL.get(at).copied().unwrap_or(anim.faults),
            Dial::Entity => anim.entity = Scope::ALL.get(at).copied().unwrap_or(anim.entity),
            Dial::Rig | Dial::Hierarchy | Dial::Selected => {
                if let Some((slot, tier)) = self.tier(anim).zip(Tier::ALL.get(at)) {
                    *slot = *tier;
                }
            }
            Dial::Origin | Dial::World => {
                if let Some((slot, shown)) = self.sight(anim).zip(Shown::ALL.get(at)) {
                    *slot = *shown;
                }
            }
        }
    }

    fn cycle(self, state: StudioState, anim: &mut StudioSettings) {
        let (mut readout, mut onioning) = (state.readout, state.onioning);

        match self {
            Dial::Gizmo => anim.gizmo = stepped(&Gizmo::ALL, anim.gizmo),
            Dial::Onion => {
                let next = stepped(&Switch::ALL, anim.onion);

                anim.onion_arm(next.on());
                onioning.set(next.on());
            }
            Dial::Module => {
                let next = stepped(&Readout::ALL, *readout.peek());

                readout.set(next);
            }
            Dial::Fault => anim.faults = stepped(&Faults::ALL, anim.faults),
            Dial::Entity => anim.entity = stepped(&Scope::ALL, anim.entity),
            Dial::Rig | Dial::Hierarchy | Dial::Selected => {
                if let Some(slot) = self.tier(anim) {
                    *slot = stepped(&Tier::ALL, *slot);
                }
            }
            Dial::Origin | Dial::World => {
                if let Some(slot) = self.sight(anim) {
                    *slot = stepped(&Shown::ALL, *slot);
                }
            }
        }
    }
}

#[component]
fn Options(animated: bool) -> Element {
    let platform = use_context::<Platform>();
    let mut settings = context::settings();
    let state = state();
    let mut dials = state.dials;
    let pages = Dial::pages();
    let page = dials().min(pages.saturating_sub(1));
    let listed = Dial::page(page);
    let anim = settings.read().studio.clone();
    let readout = (state.readout)();

    rsx! {
        div { class: "studio-options",
            div { class: "studio-table-head zebra-header", span { class: "studio-fill", "Option" } }
            for (stripe, dial) in listed.iter().copied().enumerate() {
                {
                    let live = dial.live(animated);
                    let held = dial.held(&anim, animated, readout);
                    let (cycler, setter) = (platform.clone(), platform.clone());

                    rsx! {
                        div { key: "{stripe}", class: if stripe % 2 == 0 { "studio-dial zebra-row-even" } else { "studio-dial zebra-row-odd" },
                            button {
                                class: "btn btn-primary studio-dial-name",
                                disabled: !live,
                                onclick: move |_| {
                                    dial.cycle(state, &mut settings.write().studio);
                                    remember_settings(&cycler, &settings.peek());
                                },
                                "{dial.label()}"
                            }
                            if live {
                                select {
                                    class: "combo dial studio-dial-combo",
                                    onchange: move |event: FormEvent| {
                                        let Ok(at) = event.value().parse::<usize>() else {
                                            return;
                                        };

                                        dial.set(state, &mut settings.write().studio, at);
                                        remember_settings(&setter, &settings.peek());
                                    },
                                    for (at, label) in dial.options().into_iter().enumerate() {
                                        option { value: "{at}", selected: label == held, "{label}" }
                                    }
                                }
                            } else {
                                span { class: "studio-dial-combo idle", "{held}" }
                            }
                        }
                    }
                }
            }
            for stripe in listed.len()..PAGE_DIALS {
                div { key: "{stripe}", class: if stripe % 2 == 0 { "studio-dial zebra-row-even" } else { "studio-dial zebra-row-odd" } }
            }
            div { class: "studio-pager zebra-footer",
                button { class: "btn btn-pager studio-pager-step", disabled: page == 0, onclick: move |_| dials.set(page.saturating_sub(1)), "{PAGE_BACK}" }
                span { class: "studio-fill", "{page + 1}/{pages}" }
                button { class: "btn btn-pager studio-pager-step", disabled: page + 1 >= pages, onclick: move |_| dials.set((page + 1).min(pages - 1)), "{PAGE_NEXT}" }
            }
        }
    }
}

#[component]
pub(super) fn Strip() -> Element {
    let state = state();
    let viewer = animation::viewer();
    let animated = viewer.animated();
    let chosen = state.chosen();

    rsx! {
        div { class: "studio-strip",
            div { class: "studio-board console",
                match (state.readout)() {
                    Readout::Facts => rsx! { Facts { focus: (state.focus)(), index: chosen } },
                    Readout::Timeline => rsx! { Board { part: chosen } },
                }
            }
            Options { animated }
        }
    }
}

#[component]
pub(super) fn VacantStrip() -> Element {
    let state = state();

    rsx! {
        div { class: "studio-strip",
            div { class: "studio-board console",
                match (state.readout)() {
                    Readout::Facts => rsx! { Facts { focus: Focus::Curve, index: None } },
                    Readout::Timeline => rsx! { timeline::Vacant { notice: NO_SET_NOTICE } },
                }
            }
            Options { animated: false }
        }
    }
}

pub(super) fn cadence(doc: Option<&Maanim>, part: Option<usize>) -> Cadence {
    match doc.zip(part.and_then(|part| i32::try_from(part).ok())) {
        Some((doc, part)) => doc.cadence(part),
        None => Cadence::of(&[]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // the strip marks a segment across both of its keys
    #[test]
    fn the_segment_spans_the_key_we_left_and_the_one_we_are_reaching() {
        assert_eq!(spanned(0, Some(0), 3), Some(Span::Head));
        assert_eq!(spanned(1, Some(0), 3), Some(Span::Tail));
        assert_eq!(spanned(2, Some(0), 3), None);
        assert_eq!(spanned(2, Some(2), 3), Some(Span::Only));
    }

    #[test]
    fn a_cell_takes_digits_a_sign_and_the_hold_mark_only() {
        assert!(typable("-12") && typable("!40") && typable(""));
        assert!(!typable("1-2") && !typable("x"));
        assert_eq!(settled("", 7), Some(7));
        assert_eq!(shown(7, 7), "");
    }
}
