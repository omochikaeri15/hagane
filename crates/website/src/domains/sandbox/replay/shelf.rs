use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;

use foundry::domains::sandbox::replay::{RackRow, parent_of};

use crate::domains::mods::finder::{MARKER, STRIDE, Stem, inset};
use crate::platform::Platform;
use crate::platform::battle::{Pick, ShelfCommand};
use crate::systems::turn;
use crate::widget::drawer::{self, Drawer};

use super::super::arena::{self, Battle};
use super::{Await, Browse, Confirm, LATEST_LABEL, arm};

const TOUCH: &str = "touch";
const TREE: &str = "replay-tree";
const TOUCH_STRIDE: f64 = 26.0;
const SLOP: f64 = 5.0;
const STILL: f64 = 8.0;
const HOLD_MS: u32 = 350;
const PATROL_MS: u32 = 16;
const TOUCH_EDGE: f64 = 32.0;
const MOUSE_EDGE: f64 = 24.0;
const EDGE_STEP: f64 = 6.0;
const CLICK_GUARD_MS: f64 = 500.0;
const GHOST_NUDGE: f64 = 6.0;
const BUFFER: usize = 30;
const DEFAULT_VIEWPORT: f64 = 360.0;
const DEEPEST_FOLDER: u32 = 4;
const CREATE_LABEL: &str = "Create Folder";
const DELETE_LABEL: &str = "Delete Folder";
const CONFIRM_LABEL: &str = "Continue?";
const EMPTY_LABEL: &str = "No Replays Found";
const SEARCH_HINT: &str = "Search Replays...";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Landing {
    Root,
    Row(usize),
}

#[derive(Clone, PartialEq)]
struct Drag {
    item: String,
    name: String,
    row: usize,
    grab: f64,
    scrolled: f64,
    from: (f64, f64),
    at: (f64, f64),
    moving: bool,
    touch: bool,
    round: u32,
    onto: Option<Landing>,
}

impl Drag {
    fn reached(&self, scrolled: f64, stride: f64) -> f64 {
        self.row as f64 * stride + self.grab + (self.at.1 - self.from.1) + (scrolled - self.scrolled)
    }

    fn aim(&self, scrolled: f64, stride: f64) -> f64 {
        self.reached(scrolled, stride) - if self.touch { stride * 0.5 } else { 0.0 }
    }
}

fn landing(rows: &[RackRow], item: &str, aim: f64, stride: f64) -> Option<Landing> {
    if aim < 0.0 {
        return None;
    }

    let under = (aim / stride).floor() as usize;
    let target = match rows.get(under) {
        Some(held) if held.folder => Landing::Row(under),
        Some(held) => held.parent.map_or(Landing::Root, Landing::Row),
        None => Landing::Root,
    };
    let inside = |path: &str| path == item || path.strip_prefix(item).is_some_and(|rest| rest.starts_with('/'));

    match target {
        Landing::Row(row) if rows.get(row).is_some_and(|held| inside(&held.path)) => None,
        target => Some(target),
    }
}

fn limit(compact: bool) -> Option<u32> {
    compact.then_some(DEEPEST_FOLDER)
}

fn choose(platform: &Platform, battle: Battle, browse: Browse, row: &RackRow) {
    let (mut expanded, mut folder, mut open) = (browse.expanded, battle.folder, browse.open);

    browse.settle(battle);

    match row.id {
        Some(id) => {
            folder.set(None);
            battle.pick(platform, Pick::Stored(id));
            open.set(false);
        }
        None => {
            let shut = expanded.peek().contains(&row.path);

            expanded.with_mut(|held| {
                if shut {
                    held.remove(&row.path);
                } else {
                    held.insert(row.path.clone());
                }
            });
            folder.set(Some(row.path.clone()));
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Tree {
    drag: Signal<Option<Drag>>,
    listed: Memo<Vec<RackRow>>,
    scrolled: Signal<f64>,
    viewport: Signal<f64>,
    stride: f64,
}

impl Tree {
    fn aimed(self, carried: &Drag) -> Option<Landing> {
        landing(&self.listed.peek(), &carried.item, carried.aim(*self.scrolled.peek(), self.stride), self.stride)
    }

    fn patrol(self, platform: &Platform, round: u32) {
        let Tree { mut drag, scrolled, viewport, stride, .. } = self;
        let platform = platform.clone();

        spawn(async move {
            loop {
                platform.host().sleep(PATROL_MS).await;

                let Some(mut carried) = drag.peek().clone().filter(|held| held.moving && held.round == round) else {
                    return;
                };
                let within = carried.reached(*scrolled.peek(), stride) - *scrolled.peek();
                let edge = if carried.touch { TOUCH_EDGE } else { MOUSE_EDGE };

                if within < edge {
                    platform.host().scroll_by(TREE, -EDGE_STEP);
                } else if within > *viewport.peek() - edge {
                    platform.host().scroll_by(TREE, EDGE_STEP);
                }

                let onto = self.aimed(&carried);

                if onto != carried.onto {
                    carried.onto = onto;
                    drag.set(Some(carried));
                }
            }
        });
    }
}

#[component]
pub(super) fn List(browse: Browse) -> Element {
    let platform = use_context::<Platform>();
    let battle = arena::battle();
    let turn = turn::turn();
    let drawers = drawer::drawers();
    let compact = (drawers.compact)();
    let stride = if compact { TOUCH_STRIDE } else { STRIDE };
    let listed = use_memo(move || battle.rack.read().rows(&browse.expanded.read(), &browse.search.read()));
    let rows = listed();
    let picked = (battle.picked)();
    let folder = (battle.folder)();
    let search = (browse.search)();
    let mut drag: Signal<Option<Drag>> = use_signal(|| None);
    let mut handled = use_signal(|| f64::NEG_INFINITY);
    let mut presses = use_signal(|| 0u32);
    let mut scrolled = use_signal(|| 0.0f64);
    let mut viewport = use_signal(|| DEFAULT_VIEWPORT);
    let tree = Tree { drag, listed, scrolled, viewport, stride };
    let total = rows.len();
    let first = (scrolled() / stride).floor().max(0.0) as usize;
    let from = first.saturating_sub(BUFFER).min(total);
    let until = (first + (viewport() / stride).ceil() as usize + 1 + BUFFER).min(total);
    let held = drag();
    let carrying = held.as_ref().filter(|drag| drag.moving);
    let aimed_root = carrying.is_some_and(|drag| drag.onto == Some(Landing::Root));
    let aimed_row = carrying.and_then(|drag| match drag.onto {
        Some(Landing::Row(row)) => Some(row),
        _ => None,
    });
    let carried = carrying.map(|drag| drag.item.clone());
    let ghost = carrying.filter(|drag| !drag.touch).map(|drag| (drag.name.clone(), drag.at));
    let bar = carrying.filter(|drag| drag.touch).map(|drag| (drag.name.clone(), (drag.aim(scrolled(), stride) - scrolled() - stride).clamp(0.0, (viewport() - stride).max(0.0))));
    let confirming = (browse.confirming)() == Some(Confirm::Folder);
    let creator = platform.clone();
    let deleter = platform.clone();
    let latest_platform = platform.clone();
    let mut finder = browse.search;
    let mut awaiting = browse.awaiting;
    let mut open = browse.open;
    let mut chosen = battle.folder;
    let frame = if aimed_root { "console replay-frame landing" } else { "console replay-frame" };

    rsx! {
        Drawer { open: browse.open,
            div { class: "list-panel replay-list",
                div { class: "replay-list-buttons",
                    button {
                        class: "btn btn-success replay-list-btn",
                        onclick: move |_| {
                            let parent = browse.creation_parent(battle);

                            awaiting.set(Some(Await::Folder));
                            battle.shelve(&creator, ShelfCommand::CreateFolder { parent, limit: limit(compact) });
                            open.set(false);
                        },
                        "{CREATE_LABEL}"
                    }
                    button {
                        class: "btn btn-danger replay-list-btn",
                        disabled: folder.is_none(),
                        onclick: move |_| {
                            let Some(path) = battle.folder.peek().clone() else {
                                return;
                            };

                            if arm(&deleter, browse.confirming, browse.confirm_round, Confirm::Folder) {
                                chosen.set(None);
                                battle.shelve(&deleter, ShelfCommand::Remove(path));
                            }
                        },
                        if confirming { "{CONFIRM_LABEL}" } else { "{DELETE_LABEL}" }
                    }
                }
                input { class: "input replay-search", r#type: "search", placeholder: SEARCH_HINT, value: "{search}", oninput: move |event| finder.set(event.value()) }
                button {
                    class: if picked == Pick::Latest && folder.is_none() { "btn btn-toggle active replay-latest" } else { "btn btn-toggle replay-latest" },
                    onclick: move |_| {
                        browse.settle(battle);
                        chosen.set(None);
                        battle.pick(&latest_platform, Pick::Latest);
                        open.set(false);
                    },
                    "{LATEST_LABEL}"
                }
                div { class: "{frame}", style: "--finder-row: {stride}px; --finder-marker: {MARKER}px;",
                    if rows.is_empty() {
                        div { class: "finder-empty", "{EMPTY_LABEL}" }
                    } else {
                        div {
                            id: TREE,
                            class: "finder-list replay-tree scroll",
                            onscroll: move |event| {
                                let above = event.data().scroll_top();

                                if *scrolled.peek() != above {
                                    scrolled.set(above);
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
                                div { class: "finder-rows", style: "top: {from as f64 * stride}px;",
                                    for (index, row) in rows.iter().enumerate().skip(from).take(until - from) {
                                        {
                                            let selected = match row.id {
                                                Some(id) => folder.is_none() && picked == Pick::Stored(id),
                                                None => folder.as_deref() == Some(row.path.as_str()),
                                            };
                                            let class = match (selected, carried.as_deref() == Some(row.path.as_str()), aimed_row == Some(index)) {
                                                (_, _, true) => "finder-row replay-row landing",
                                                (_, true, _) => "finder-row replay-row carried",
                                                (true, _, _) => "finder-row replay-row picked",
                                                _ => "finder-row replay-row",
                                            };
                                            let element = format!("replay-row-{index}");
                                            let (grabber, mover, dropper, clicker) = (platform.clone(), platform.clone(), platform.clone(), platform.clone());
                                            let (pressed, clicked) = (row.clone(), row.clone());
                                            let captured = element.clone();

                                            rsx! {
                                                button {
                                                    key: "{row.path}",
                                                    id: "{element}",
                                                    class: "{class}",
                                                    style: "padding-left: {inset(row.depth)}px;",
                                                    oncontextmenu: move |event| event.prevent_default(),
                                                    ontouchmove: move |event| {
                                                        if drag.peek().as_ref().is_some_and(|held| held.moving) {
                                                            event.prevent_default();
                                                        }
                                                    },
                                                    onpointerdown: move |event| {
                                                        if event.data().trigger_button() != Some(MouseButton::Primary) {
                                                            return;
                                                        }

                                                        let touch = event.data().pointer_type() == TOUCH;
                                                        let pointer = event.data().pointer_id();
                                                        let (client, local) = (event.data().client_coordinates(), event.data().element_coordinates());
                                                        let at = turn.point(client.x, client.y);
                                                        let round = presses.peek().wrapping_add(1);

                                                        presses.set(round);
                                                        drag.set(Some(Drag { item: pressed.path.clone(), name: pressed.name.clone(), row: index, grab: local.y, scrolled: *scrolled.peek(), from: at, at, moving: false, touch, round, onto: None }));

                                                        if !touch {
                                                            grabber.host().capture_pointer(&captured, pointer);

                                                            return;
                                                        }

                                                        let (lifter, seat) = (grabber.clone(), captured.clone());

                                                        spawn(async move {
                                                            lifter.host().sleep(HOLD_MS).await;

                                                            let Some(mut lifted) = drag.peek().clone().filter(|held| held.round == round && !held.moving) else {
                                                                return;
                                                            };

                                                            lifted.moving = true;
                                                            lifted.onto = tree.aimed(&lifted);
                                                            drag.set(Some(lifted));
                                                            drawers.seize();
                                                            lifter.host().capture_pointer(&seat, pointer);
                                                            tree.patrol(&lifter, round);
                                                        });
                                                    },
                                                    onpointermove: move |event| {
                                                        let Some(mut carried) = drag.peek().clone() else {
                                                            return;
                                                        };

                                                        if event.data().held_buttons().is_empty() {
                                                            drag.set(None);

                                                            return;
                                                        }

                                                        let client = event.data().client_coordinates();
                                                        let at = turn.point(client.x, client.y);
                                                        let strayed = (at.0 - carried.from.0).hypot(at.1 - carried.from.1);

                                                        if carried.touch && !carried.moving {
                                                            if strayed > STILL {
                                                                drag.set(None);
                                                            }

                                                            return;
                                                        }

                                                        let lifting = !carried.moving && strayed > SLOP;

                                                        carried.at = at;
                                                        carried.moving = carried.moving || lifting;

                                                        if carried.moving {
                                                            carried.onto = tree.aimed(&carried);
                                                        }

                                                        let round = carried.round;

                                                        drag.set(Some(carried));

                                                        if lifting {
                                                            tree.patrol(&mover, round);
                                                        }
                                                    },
                                                    onpointerup: move |_| {
                                                        let Some(carried) = drag.take() else {
                                                            return;
                                                        };

                                                        if carried.touch && !carried.moving {
                                                            return;
                                                        }

                                                        handled.set(dropper.host().now());

                                                        if !carried.moving {
                                                            let pressed = listed.peek().get(carried.row).cloned();

                                                            if let Some(row) = pressed {
                                                                choose(&dropper, battle, browse, &row);
                                                            }

                                                            return;
                                                        }

                                                        let target = match carried.onto {
                                                            Some(Landing::Root) => Some(String::new()),
                                                            Some(Landing::Row(row)) => listed.peek().get(row).map(|held| held.path.clone()),
                                                            None => None,
                                                        };

                                                        if let Some(target) = target.filter(|target| parent_of(&carried.item) != target) {
                                                            let (mut expanded, mut acted) = (browse.expanded, browse.acted);

                                                            if !target.is_empty() {
                                                                expanded.with_mut(|held| {
                                                                    held.insert(target.clone());
                                                                });
                                                            }

                                                            acted.set(Some(carried.item.clone()));
                                                            battle.shelve(&dropper, ShelfCommand::Move { item: carried.item, folder: target, limit: limit(compact) });
                                                        }
                                                    },
                                                    onpointercancel: move |_| drag.set(None),
                                                    onlostpointercapture: move |_| {
                                                        if drag.peek().is_some() {
                                                            drag.set(None);
                                                        }
                                                    },
                                                    onclick: move |_| {
                                                        if clicker.host().now() - *handled.peek() < CLICK_GUARD_MS {
                                                            return;
                                                        }

                                                        choose(&clicker, battle, browse, &clicked);
                                                    },
                                                    Stem { depth: row.depth, folder: row.folder, open: row.expanded, first: row.first, last: row.last, trunks: row.trunks, stride, flush: !row.folder && row.depth == 0 }
                                                    span { class: "finder-label replay-name", "{row.name}" }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if let Some((name, top)) = bar {
                        div { class: "replay-bar", style: "top: {top}px;", "{name}" }
                    }
                }
            }
        }
        if let Some((name, at)) = ghost {
            div { class: "replay-ghost", style: "left: {at.0 + GHOST_NUDGE}px; top: {at.1 + GHOST_NUDGE}px;", "{name}" }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use foundry::domains::sandbox::replay::Rack;

    use super::*;

    fn carried(row: usize, fallen: f64, touch: bool) -> Drag {
        Drag { item: String::new(), name: String::new(), row, grab: 10.0, scrolled: 0.0, from: (0.0, 0.0), at: (0.0, fallen), moving: true, touch, round: 0, onto: None }
    }

    // a drop lands in the folder under the pointer, in a replay's own folder, or at the top
    #[test]
    fn a_dragged_row_lands_where_the_pointer_is() {
        let mut rack = Rack::default();
        let sharks = rack.create_folder("", None).and_then(|made| rack.rename(&made, "Sharks").ok_or_else(String::new)).unwrap();

        rack.shelve(&sharks, "Great", false);
        rack.shelve("", "Top", false);

        let rows = rack.rows(&HashSet::from([sharks.clone()]), "");
        let names: Vec<&str> = rows.iter().map(|row| row.name.as_str()).collect();
        let aimed = |item: &str, row: usize, fallen: f64| landing(&rows, item, carried(row, fallen, false).aim(0.0, 24.0), 24.0);

        assert_eq!(names, ["Sharks", "Great", "Top"]);
        assert_eq!(aimed("Top", 2, -48.0), Some(Landing::Row(0)));
        assert_eq!(aimed("Top", 2, -24.0), Some(Landing::Row(0)));
        assert_eq!(aimed("Sharks/Great", 1, 24.0), Some(Landing::Root));
        assert_eq!(aimed("Sharks/Great", 1, 240.0), Some(Landing::Root));
        assert_eq!(aimed("Sharks", 0, 24.0), None);
        assert_eq!(aimed("Top", 2, -100.0), None);
    }

    // a finger hides what is under it, so it aims half a row higher, as the mobile app does, and a scroll under a still pointer moves the aim
    #[test]
    fn a_finger_aims_above_itself_and_a_scroll_moves_the_aim() {
        assert_eq!(carried(2, 0.0, false).aim(0.0, 26.0), 62.0);
        assert_eq!(carried(2, 0.0, true).aim(0.0, 26.0), 49.0);
        assert_eq!(carried(2, 0.0, false).aim(52.0, 26.0), 114.0);
    }
}
