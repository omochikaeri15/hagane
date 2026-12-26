use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;

use crate::platform::Platform;
use crate::systems::turn::{self, Area};

use super::drawer;

const KEPT_ACROSS: f64 = 50.0;
const KEPT_DOWN: f64 = 30.0;
const BASE_LAYER: usize = 50;
const TOP_LAYER: usize = 59;
const BATTLE_CLEARANCE: usize = 12;

#[derive(Clone, Copy)]
pub(crate) struct Popups {
    order: Signal<Vec<u32>>,
    next: Signal<u32>,
    scene: Signal<&'static str>,
}

pub(crate) fn provide() -> Popups {
    use_context_provider(|| Popups { order: Signal::new(Vec::new()), next: Signal::new(0), scene: Signal::new("") })
}

pub(crate) fn stage(scene: &'static str) {
    let mut held = use_context::<Popups>().scene;

    if *held.peek() != scene {
        held.set(scene);
    }
}

impl Popups {
    fn register(mut self) -> u32 {
        let id = *self.next.peek();

        self.next.set(id + 1);

        id
    }

    fn raise(mut self, id: u32) {
        if self.order.peek().last() == Some(&id) {
            return;
        }

        let mut order = self.order.write();

        order.retain(|held| *held != id);
        order.push(id);
    }

    fn forget(mut self, id: u32) {
        if self.order.peek().contains(&id) {
            self.order.write().retain(|held| *held != id);
        }
    }

    fn layer(self, id: u32) -> usize {
        let rank = self.order.read().iter().position(|held| *held == id).unwrap_or(0);

        (BASE_LAYER + rank).min(TOP_LAYER)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Summons(Signal<u32>);

pub(crate) fn summons() -> Summons {
    Summons(use_signal(|| 0))
}

impl Summons {
    pub(crate) fn call(mut self) {
        let next = self.0.peek().wrapping_add(1);

        self.0.set(next);
    }
}

const EDGES: [(&str, f64, f64); 8] = [
    ("top", 0.0, -1.0),
    ("bottom", 0.0, 1.0),
    ("left", -1.0, 0.0),
    ("right", 1.0, 0.0),
    ("top-left", -1.0, -1.0),
    ("top-right", 1.0, -1.0),
    ("bottom-left", -1.0, 1.0),
    ("bottom-right", 1.0, 1.0),
];

#[derive(Clone, Copy, PartialEq)]
struct Pull {
    edge: usize,
    from: (f64, f64),
    size: (f64, f64),
    offset: (f64, f64),
    floor: (f64, f64),
}

impl Pull {
    fn stretched(&self, at: (f64, f64), across: f64, down: f64) -> ((f64, f64), (f64, f64)) {
        let wide = (self.size.0 + across * (at.0 - self.from.0)).max(self.floor.0);
        let tall = (self.size.1 + down * (at.1 - self.from.1)).max(self.floor.1);
        let shift = (across * (wide - self.size.0) / 2.0, down * (tall - self.size.1) / 2.0);

        ((wide, tall), (self.offset.0 + shift.0, self.offset.1 + shift.1))
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Grip {
    from: (f64, f64),
    offset: (f64, f64),
    low: (f64, f64),
    high: (f64, f64),
}

impl Grip {
    fn carried(&self, at: (f64, f64)) -> (f64, f64) {
        let across = self.offset.0 + at.0 - self.from.0;
        let down = self.offset.1 + at.1 - self.from.1;

        (across.max(self.low.0).min(self.high.0), down.max(self.low.1).min(self.high.1))
    }
}

#[component]
pub(crate) fn Popup(title: String, open: Signal<bool>, #[props(default)] over_battle: bool, #[props(default)] upright: bool, #[props(default = 600.0)] width: f32, #[props(default)] modal: bool, #[props(default)] roaming: bool, #[props(default)] class: String, #[props(default)] summons: Option<Summons>, children: Element) -> Element {
    let platform = use_context::<Platform>();
    let drawers = drawer::drawers();
    let stack = use_context::<Popups>();
    let turn = turn::turn();
    let id = use_hook(|| stack.register());
    let mut offset = use_signal(|| (0.0f64, 0.0f64));
    let mut grip: Signal<Option<Grip>> = use_signal(|| None);
    let mut frame: Signal<Option<MountedEvent>> = use_signal(|| None);
    let mut held: Signal<Option<(f64, f64)>> = use_signal(|| None);
    let mut floor: Signal<Option<(f64, f64)>> = use_signal(|| None);
    let mut pull: Signal<Option<Pull>> = use_signal(|| None);
    let mut fitted = use_signal(|| width);
    let mut home: Signal<Option<&'static str>> = use_signal(|| None);

    if *fitted.peek() != width {
        fitted.set(width);
        held.set(None);
        floor.set(None);
    }

    use_effect(move || {
        if let Some(Summons(asked)) = summons {
            asked.read();
        }

        if open() {
            stack.raise(id);
            home.set(Some(*stack.scene.peek()));
        } else {
            stack.forget(id);
            home.set(None);
        }
    });
    use_drop(move || stack.forget(id));

    let away = !modal && !over_battle && !roaming && home().is_some_and(|home| home != (stack.scene)());

    if !open() || away {
        return rsx! {};
    }

    let upright = upright && turn.righted();
    let backdrop = match (modal, upright) {
        (true, true) => "scrim modal upright",
        (true, false) => "scrim modal",
        (false, true) => "scrim upright",
        (false, false) => "scrim",
    };
    let place = move |x: f64, y: f64| if upright { (x, y) } else { turn.point(x, y) };
    let layer = stack.layer(id) + if over_battle { BATTLE_CLEARANCE } else { 0 };
    let (across, down) = offset();
    let stretched = held();
    let pulled = pull().map(|pull| pull.edge);
    let placed = match stretched {
        Some((wide, tall)) => format!("left: {across}px; top: {down}px; width: {wide}px; min-width: {wide}px; height: {tall}px; min-height: {tall}px;"),
        None => format!("max-width: {width}px; left: {across}px; top: {down}px;"),
    };
    let handle = format!("popup-handle-{id}");
    let gripped = handle.clone();

    rsx! {
        div {
            class: "{backdrop}",
            style: "z-index: {layer};",
            onclick: move |_| open.set(false),
            onpointerdown: move |event| drawers.claim(event.data().pointer_id()),
            div {
                class: if stretched.is_some() { "popup resized {class}" } else { "popup {class}" },
                style: "{placed}",
                onmounted: move |event| frame.set(Some(event)),
                onclick: move |event| event.stop_propagation(),
                onpointerdown: move |event| {
                    stack.raise(id);
                    drawers.claim(event.data().pointer_id());
                },
                div {
                    id: "{handle}",
                    class: "popup-header",
                    onpointerdown: move |event| {
                        if event.data().trigger_button() != Some(MouseButton::Primary) {
                            return;
                        }

                        let point = event.data().client_coordinates();
                        let held = *offset.peek();

                        platform.host().capture_pointer(&gripped, event.data().pointer_id());
                        grip.set(Some(Grip { from: place(point.x, point.y), offset: held, low: (f64::NEG_INFINITY, f64::NEG_INFINITY), high: (f64::INFINITY, f64::INFINITY) }));

                        if let Some(mounted) = frame.peek().clone() {
                            spawn(async move {
                                let Ok(rect) = mounted.get_client_rect().await else {
                                    return;
                                };
                                let (area, (wide, tall)) = if upright {
                                    (Area { x: rect.origin.x, y: rect.origin.y, width: rect.size.width, height: rect.size.height }, turn.screen())
                                } else {
                                    (turn.area(rect.origin.x, rect.origin.y, rect.size.width, rect.size.height), turn.extent())
                                };
                                let (left, top) = (area.x - held.0, area.y - held.1);

                                if wide <= 0.0 || tall <= 0.0 {
                                    return;
                                }

                                if let Some(gripped) = grip.write().as_mut() {
                                    gripped.low = (KEPT_ACROSS - area.width - left, -top);
                                    gripped.high = (wide - KEPT_ACROSS - left, tall - KEPT_DOWN - top);
                                }
                            });
                        }
                    },
                    onpointermove: move |event| {
                        let Some(held) = *grip.peek() else {
                            return;
                        };

                        if event.data().held_buttons().is_empty() {
                            grip.set(None);

                            return;
                        }

                        let point = event.data().client_coordinates();
                        let next = held.carried(place(point.x, point.y));

                        if next != *offset.peek() {
                            offset.set(next);
                        }
                    },
                    onpointerup: move |_| grip.set(None),
                    onpointercancel: move |_| grip.set(None),
                    span { class: "popup-title", "{title}" }
                    button { class: "popup-close symbols", onpointerdown: move |event| {
                        event.stop_propagation();
                        stack.raise(id);
                        drawers.claim(event.data().pointer_id());
                    }, onclick: move |_| open.set(false), "\u{2715}" }
                }
                div { class: "popup-body", {children} }
                for (at, (name, across, down)) in EDGES.into_iter().enumerate() {
                    div {
                        key: "{at}",
                        id: "popup-edge-{id}-{at}",
                        class: if pulled == Some(at) { "popup-edge pulled {name}" } else { "popup-edge {name}" },
                        onpointerdown: {
                            let platform = platform.clone();

                            move |event| {
                                if event.data().trigger_button() != Some(MouseButton::Primary) {
                                    return;
                                }

                                event.stop_propagation();
                                stack.raise(id);
                                platform.host().capture_pointer(&format!("popup-edge-{id}-{at}"), event.data().pointer_id());

                                let point = event.data().client_coordinates();
                                let from = place(point.x, point.y);
                                let Some(mounted) = frame.peek().clone() else {
                                    return;
                                };

                                spawn(async move {
                                    let Ok(rect) = mounted.get_client_rect().await else {
                                        return;
                                    };
                                    let area = if upright {
                                        Area { x: rect.origin.x, y: rect.origin.y, width: rect.size.width, height: rect.size.height }
                                    } else {
                                        turn.area(rect.origin.x, rect.origin.y, rect.size.width, rect.size.height)
                                    };
                                    let measured = (area.width, area.height);
                                    let least = *floor.peek();

                                    if least.is_none() {
                                        floor.set(Some(measured));
                                    }

                                    held.set(Some(measured));
                                    pull.set(Some(Pull { edge: at, from, size: measured, offset: *offset.peek(), floor: least.unwrap_or(measured) }));
                                });
                            }
                        },
                        onpointermove: move |event| {
                            let Some(pulling) = *pull.peek() else {
                                return;
                            };

                            if event.data().held_buttons().is_empty() {
                                pull.set(None);

                                return;
                            }

                            let point = event.data().client_coordinates();
                            let (reached, moved) = pulling.stretched(place(point.x, point.y), across, down);

                            if Some(reached) != *held.peek() {
                                held.set(Some(reached));
                            }

                            if moved != *offset.peek() {
                                offset.set(moved);
                            }
                        },
                        onpointerup: move |_| pull.set(None),
                        onpointercancel: move |_| pull.set(None),
                        onlostpointercapture: move |_| pull.set(None),
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pull() -> Pull {
        Pull { edge: 0, from: (500.0, 300.0), size: (440.0, 452.0), offset: (10.0, -20.0), floor: (440.0, 452.0) }
    }

    // the popup is centered, so growing one side means moving the middle by half of what was added
    #[test]
    fn the_right_edge_widens_and_the_left_edge_stays_put() {
        let ((wide, tall), (across, down)) = pull().stretched((600.0, 300.0), 1.0, 0.0);
        let left = |wide: f64, across: f64| across - wide / 2.0;

        assert_eq!((wide, tall), (540.0, 452.0));
        assert_eq!(left(wide, across), left(440.0, 10.0));
        assert_eq!(down, -20.0);
    }

    #[test]
    fn the_left_edge_widens_and_the_right_edge_stays_put() {
        let ((wide, _), (across, _)) = pull().stretched((380.0, 300.0), -1.0, 0.0);
        let right = |wide: f64, across: f64| across + wide / 2.0;

        assert_eq!(wide, 560.0);
        assert_eq!(right(wide, across), right(440.0, 10.0));
    }

    // the size a popup opens at is the smallest it goes, and pushing past it moves nothing
    #[test]
    fn a_pull_inward_stops_at_the_opening_size() {
        assert_eq!(pull().stretched((300.0, 100.0), 1.0, 1.0), ((440.0, 452.0), (10.0, -20.0)));
    }

    #[test]
    fn a_corner_grows_both_ways() {
        let ((wide, tall), (across, down)) = pull().stretched((560.0, 340.0), 1.0, 1.0);

        assert_eq!((wide, tall), (500.0, 492.0));
        assert_eq!((across, down), (40.0, 0.0));
    }
}
