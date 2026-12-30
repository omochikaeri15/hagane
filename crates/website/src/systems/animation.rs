mod controls;
mod export;
mod quick;
pub(crate) mod gizmo;
mod overlay;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use dioxus::core::spawn_forever;
use dioxus::html::geometry::WheelDelta;
use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;
use tracing::warn;

use codex::graphics::animate::{FrameData, resolve_frame};
use codex::graphics::rig::{self, Animation, BoundingBox, Model, Rig};
use codex::graphics::tools::{joint, part};
use foundry::domains::cat::animation as cat_animation;
use foundry::domains::cat::scanner::CatEntry;
use foundry::domains::enemy::animation as enemy_animation;
use foundry::domains::enemy::scanner::EnemyEntry;
use foundry::domains::settings::{CombatLayer, Overlays, Scope, ScrubBehavior, Settings, StudioSettings};
use foundry::{Source, Vfs};
use foundry::systems::animation::collision::{self, Combatant};
use foundry::systems::animation::{Loop, MotionSet, NO_OFFSET, Placement, Rigging, cycle, loop_frame};
use foundry::systems::combat::Bodies;

use crate::app::remember_settings;
use crate::domains::cat::{self, SelectedCat};
use crate::domains::enemy::SelectedEnemy;
use crate::platform::{Atlas, Painted, Platform, Scene, Surface};
use crate::systems::context::{self, Shared};
use crate::systems::library::Library;
use crate::theme::AppTheme;
use crate::widget::{Live, Toggle, drawer};

use controls::Controls;
use gizmo::{Grip, Posed, Track, Turn};
use overlay::{Pose, View};

thread_local! {
    static VIEWERS: Cell<u32> = const { Cell::new(0) };
}

fn next_viewer() -> u32 {
    VIEWERS.with(|count| {
        let next = count.get() + 1;

        count.set(next);
        next
    })
}
const RIG_BUDGET: usize = 128 * 1024 * 1024;
const ZOOM_MIN: f32 = 0.1;
const ZOOM_MAX: f32 = 10.0;
const ZOOM_RATE_PER_PIXEL: f32 = 0.0016;
const ZOOM_SCROLL_STRENGTH: f32 = 2.0;
const ZOOM_DECAY_RATE: f32 = 16.0;
const ZOOM_EPSILON: f32 = 0.05;
const LINE_PIXELS: f32 = 60.0;
const PAGE_LINES: f32 = 10.0;
const WHEEL_NOTCH_PIXELS: f32 = 100.0;
const WHEEL_NOTCH_LINES: f32 = 3.0;
const FRAME_ADVANCE_PER_TICK: f32 = 0.5;
const TICK_MS: f64 = 1000.0 / 60.0;
const LONGEST_TICK_MS: f64 = 100.0;
const HOLD_DELAY_MS: f64 = 200.0;
const HOLD_FRAMES_PER_SEC: f32 = 30.0;
const NO_TINT: [f32; 4] = [0.0, 0.0, 0.0, 0.0];
const CULL_SCALE: f32 = 100.0;
const MIN_SELECTION_AREA: f32 = 25.0;
const TOUCH: &str = "touch";
const MOUSE: &str = "mouse";
const SELECT_HINT: &str = "Drag to set the camera";
const MOUSE_SELECT_HINT: &str = "Right click & drag to set camera";
const EXPANDED_LABEL: &str = "Animation Expanded";
const RESTORE_LABEL: &str = "Restore View";
const EXPAND_SPAN: f32 = 14.0;
const EXPAND_ARM: f32 = 5.0;
const EXPAND_THICKNESS: f32 = 2.0;
const EXPAND_CORNERS: [(f32, f32); 4] = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)];

fn expand_marks() -> Vec<(f32, f32, f32, f32)> {
    EXPAND_CORNERS
        .iter()
        .flat_map(|&(fx, fy)| {
            let (arm_x, arm_y) = (fx * (EXPAND_SPAN - EXPAND_ARM), fy * (EXPAND_SPAN - EXPAND_ARM));
            let (edge_x, edge_y) = (fx * (EXPAND_SPAN - EXPAND_THICKNESS), fy * (EXPAND_SPAN - EXPAND_THICKNESS));

            [(arm_x, edge_y, EXPAND_ARM, EXPAND_THICKNESS), (edge_x, arm_y, EXPAND_THICKNESS, EXPAND_ARM)]
        })
        .collect()
}
const COLUMNS: usize = 4;
const DEFAULT_SLOTS: usize = 8;
const MISSING_FILES_NOTICE: &str = "Missing essential files needed to load Entity";

#[derive(Clone, Copy)]
pub(crate) struct ViewerState {
    selected_label: Signal<Option<String>>,
    playing: Signal<bool>,
    frame: Signal<f32>,
    pan: Signal<(f32, f32)>,
    zoom: Signal<f32>,
    loop_start: Signal<Option<f32>>,
    loop_end: Signal<Option<f32>>,
    range_inputs: Signal<(String, String)>,
    placement: Signal<Placement>,
    controls_expanded: Signal<bool>,
    expanded: Signal<bool>,
    hold: Signal<Option<(i8, f64)>>,
    size: Signal<(f32, f32)>,
    drag: Signal<Option<(f32, f32)>>,
    active: Signal<Option<Active>>,
    zoom_pending: Signal<f32>,
    selecting: Signal<bool>,
    selection: Signal<Option<Drag>>,
    region: Signal<Option<Region>>,
    last_set: Signal<Option<String>>,
    tables: Memo<Option<Shared>>,
}

fn unit_of(set: &str) -> &str {
    set.split('_').next().unwrap_or(set)
}

type Drag = ((f32, f32), (f32, f32));

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Region {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) w: f32,
    pub(super) h: f32,
}

pub(crate) fn provide() -> ViewerState {
    export::provide();

    let tables = context::shared();

    use_context_provider(|| ViewerState {
        selected_label: Signal::new(None),
        playing: Signal::new(true),
        frame: Signal::new(0.0),
        pan: Signal::new((0.0, 0.0)),
        zoom: Signal::new(1.0),
        loop_start: Signal::new(None),
        loop_end: Signal::new(None),
        range_inputs: Signal::new((String::new(), String::new())),
        placement: Signal::new(Placement::default()),
        controls_expanded: Signal::new(true),
        expanded: Signal::new(false),
        hold: Signal::new(None),
        size: Signal::new((0.0, 0.0)),
        drag: Signal::new(None),
        active: Signal::new(None),
        zoom_pending: Signal::new(0.0),
        selecting: Signal::new(false),
        selection: Signal::new(None),
        region: Signal::new(None),
        last_set: Signal::new(None),
        tables,
    })
}

fn state() -> ViewerState {
    use_context::<ViewerState>()
}

pub(crate) fn viewer() -> ViewerState {
    state()
}

impl ViewerState {
    pub(crate) fn chosen(&self) -> Option<String> {
        (self.selected_label)()
    }

    pub(crate) fn seek(&mut self, frame: f32) {
        self.playing.set(false);
        self.frame.set(frame.max(0.0));
    }

    pub(crate) fn scrub(&mut self, frame: f32, behavior: ScrubBehavior) {
        match behavior {
            ScrubBehavior::Pause => self.seek(frame),
            ScrubBehavior::Retain => self.frame.set(frame.max(0.0)),
        }
    }

    pub(crate) fn bound(&mut self, start: f32, end: f32) {
        let (start, end) = (start.max(0.0), end.max(0.0));
        let (low, high) = (start.min(end), start.max(end));

        self.loop_start.set(Some(low));
        self.loop_end.set(Some(high));
        self.range_inputs.set(((low.trunc() as i32).to_string(), (high.trunc() as i32).to_string()));
        clamp_frame(*self);
    }

    pub(crate) fn pause(&mut self) {
        self.playing.set(false);
    }

    pub(crate) fn seated(&self) -> i32 {
        let frame = *self.frame.peek();

        self.active.peek().as_ref().map_or(frame, |active| active.playback_frame(frame)).floor() as i32
    }

    pub(crate) fn playhead(&self) -> i32 {
        let frame = (self.frame)();

        self.active.peek().as_ref().map_or(frame, |active| active.playback_frame(frame)).floor() as i32
    }

    pub(crate) fn animated(&self) -> bool {
        self.active.read().as_ref().is_some_and(|active| !active.model && active.anim.is_some())
    }

    pub(crate) fn zoom(&self) -> f32 {
        *self.zoom.peek()
    }

    pub(crate) fn row(&self, rig: Option<&Rig>) -> Option<usize> {
        offset_of(rig, *self.placement.peek())
    }

    pub(crate) fn placed(&self) -> Placement {
        (self.placement)()
    }

    pub(crate) fn center(&mut self, at: (f32, f32)) {
        self.pan.set((-at.0, -at.1));
    }

    pub(crate) fn choose(&mut self, label: Option<String>) {
        self.selected_label.set(label);
    }
}

#[derive(Clone)]
pub(crate) enum Recipe {
    Cat(Rc<CatEntry>, usize),
    Enemy(Rc<EnemyEntry>),
}

#[derive(Clone)]
pub(crate) struct Motions {
    key: String,
    set: Rc<MotionSet>,
    reads: Rc<[Box<str>]>,
    recipe: Option<Recipe>,
}

impl Motions {
    pub(crate) fn of(key: String, build: impl FnOnce() -> MotionSet) -> Self {
        let (set, reads) = Vfs::witnessed(build);

        Self { key, set: Rc::new(set), reads: reads.into_iter().collect(), recipe: None }
    }

    fn cooked(self, recipe: Recipe) -> Self {
        Self { recipe: Some(recipe), ..self }
    }

    pub(crate) fn set(&self) -> &MotionSet {
        &self.set
    }

    pub(crate) fn chosen(&self, label: Option<&str>) -> Option<usize> {
        selected_index(&self.set, &place(&self.set), label)
    }
}

impl PartialEq for Motions {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

struct Sheet {
    rig: Option<Arc<Rig>>,
    deferred: bool,
}

#[derive(Clone)]
struct Parsed(Rc<Sheet>);

impl PartialEq for Parsed {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

struct Loaded {
    rig: Option<Arc<Rig>>,
    anim: Option<Arc<Animation>>,
    failed: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct Staged {
    pub(crate) rig: Signal<Option<Arc<Rig>>>,
    pub(crate) anims: Signal<HashMap<Box<str>, Arc<Animation>>>,
    pub(crate) picked: Signal<Option<usize>>,
    pub(crate) handled: Signal<Option<usize>>,
    pub(crate) shown: Signal<bool>,
    pub(crate) grip: Signal<Option<Grip>>,
    pub(crate) posed: Signal<Rc<[Posed]>>,
    pub(crate) turn: Signal<Option<Callback<Turn>>>,
    pub(crate) alarms: Signal<Vec<usize>>,
}

pub(crate) fn shows(model: &Model, entity: Scope, picked: Option<usize>, part: usize) -> bool {
    let parent_of = |part: usize| model.parts.get(part).and_then(|held| usize::try_from(held.parent).ok());

    match entity {
        Scope::Rig => true,
        Scope::None => false,
        Scope::Selected => picked == Some(part),
        Scope::Hierarchy => picked == Some(part) || picked == parent_of(part),
    }
}

impl Staged {
    pub(crate) fn new() -> Self {
        Self {
            rig: Signal::new(None),
            anims: Signal::new(HashMap::new()),
            picked: Signal::new(None),
            handled: Signal::new(None),
            shown: Signal::new(false),
            grip: Signal::new(None),
            posed: Signal::new(Rc::from(Vec::new())),
            turn: Signal::new(None),
            alarms: Signal::new(Vec::new()),
        }
    }

    pub(crate) fn placed(&self, entity: Scope) -> Vec<Posed> {
        let picked = *self.picked.peek();
        let rig = self.rig.peek();
        let Some(rig) = rig.as_ref() else {
            return Vec::new();
        };

        self.posed.peek().iter().filter(|entry| shows(&rig.model, entity, picked, entry.part)).copied().collect()
    }

    fn tell(&self, turn: Turn) {
        if let Some(told) = *self.turn.peek() {
            told.call(turn);
        }
    }

    fn anim(&self, set: &MotionSet, index: Option<usize>) -> Option<Arc<Animation>> {
        let file = index.and_then(|index| set.motions.get(index))?.file.as_ref()?;
        let name = file.path.file_name()?.to_str()?;

        self.anims.read().get(name).cloned()
    }
}

#[derive(Clone)]
struct Held(Rc<Loaded>);

impl PartialEq for Held {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone)]
struct Active {
    model: bool,
    looping: Loop,
    anim: Option<Arc<Animation>>,
    combat: Option<Combatant>,
}

impl Active {
    fn loop_first(&self) -> i32 {
        match self.model {
            true => 0,
            false => self.anim.as_deref().map_or(0, |anim| self.looping.first(anim)),
        }
    }

    fn loop_bound(&self) -> Option<i32> {
        self.anim.as_deref().map_or(Some(0), |anim| self.looping.bound(anim))
    }

    fn export_bound(&self) -> Option<i32> {
        match (self.looping, self.anim.as_deref()) {
            (Loop::Pose(rig::Pose::Walk | rig::Pose::Idle), Some(anim)) => cycle(anim).map(|frames| frames - 1),
            (Loop::Pose(rig::Pose::Dig), Some(anim)) => Some(anim.declared_frames() - 1),
            _ => self.loop_bound(),
        }
    }

    fn playback_frame(&self, frame: f32) -> f32 {
        self.anim.as_deref().map_or(frame, |anim| self.looping.seat(anim, frame))
    }
}

#[derive(Clone, Copy)]
struct Request {
    slot: Option<usize>,
    trailing: bool,
}

fn place(set: &MotionSet) -> Vec<Option<usize>> {
    let requests: Vec<Request> = set.motions.iter().map(|motion| Request { slot: motion.slot, trailing: motion.file.is_none() }).collect();
    let mut slots: Vec<Option<usize>> = vec![None; DEFAULT_SLOTS];
    let settled = |request: &Request| !request.trailing;
    let mut anchored: Vec<(usize, usize)> =
        requests.iter().enumerate().filter(|(_, request)| settled(request)).filter_map(|(index, request)| Some((request.slot?, index))).collect();

    anchored.sort_by_key(|(slot, _)| *slot);

    for (slot, index) in anchored {
        settle(&mut slots, slot, 1, index);
    }

    for (index, _) in requests.iter().enumerate().filter(|(_, request)| settled(request) && request.slot.is_none()) {
        settle(&mut slots, 0, 1, index);
    }

    for (index, request) in requests.iter().enumerate().filter(|(_, request)| request.trailing) {
        settle(&mut slots, request.slot.unwrap_or(0), COLUMNS, index);
    }

    while !slots.len().is_multiple_of(COLUMNS) {
        slots.push(None);
    }

    slots
}

fn settle(slots: &mut Vec<Option<usize>>, from: usize, stride: usize, index: usize) {
    let mut at = from;

    loop {
        while at >= slots.len() {
            slots.push(None);
        }

        if slots[at].is_none() {
            slots[at] = Some(index);
            return;
        }

        at += stride;
    }
}

fn selected_index(set: &MotionSet, slots: &[Option<usize>], label: Option<&str>) -> Option<usize> {
    label.and_then(|label| set.motions.iter().position(|motion| motion.label() == label)).or_else(|| slots.iter().find_map(|slot| *slot))
}

fn offset_of(rig: Option<&Rig>, placement: Placement) -> Option<usize> {
    placement.offset(rig.map_or(0, |rig| rig.model.alignment.len()))
}

fn offset_choices(set: &MotionSet, rig: Option<&Rig>) -> Vec<(String, Placement)> {
    let bare = set.offsets.iter().find(|held| held.row.is_none()).map_or(NO_OFFSET, |held| held.name).to_owned();
    let rows = rig.map_or(0, |rig| rig.model.alignment.len());
    let name = |row: usize| set.offsets.iter().find(|held| held.row == Some(row)).map_or_else(|| format!("Row {row}"), |held| held.name.to_owned());

    std::iter::once((bare, Placement::Bare)).chain((0..rows).map(|row| (name(row), Placement::Row(row)))).collect()
}

struct Kept {
    rig: Option<Arc<Rig>>,
    used: u64,
    stale: bool,
}

impl Kept {
    fn weight(&self) -> usize {
        self.rig.as_ref().and_then(|rig| rig.sheet.image_data.as_ref()).map_or(0, |image| image.as_raw().len())
    }

    fn idle(&self) -> bool {
        self.rig.as_ref().is_some_and(|rig| Arc::strong_count(rig) == 1)
    }
}

fn trim(held: &mut HashMap<String, Kept>, budget: usize) {
    let mut total: usize = held.values().map(Kept::weight).sum();

    while total > budget {
        let Some(oldest) = held.iter().filter(|(_, kept)| kept.idle()).min_by_key(|(_, kept)| kept.used).map(|(id, _)| id.clone()) else {
            return;
        };

        total -= held.remove(&oldest).map_or(0, |dropped| dropped.weight());
    }
}

#[derive(Clone)]
pub(crate) struct Rigs {
    platform: Platform,
    held: Rc<RefCell<HashMap<String, Kept>>>,
    inflight: Rc<RefCell<HashSet<String>>>,
    tick: Signal<u32>,
    clock: Rc<Cell<u64>>,
}

pub(crate) fn provide_rigs(platform: &Platform) -> Rigs {
    let platform = platform.clone();

    use_context_provider(move || Rigs { platform, held: Rc::default(), inflight: Rc::default(), tick: Signal::new(0), clock: Rc::default() })
}

pub(crate) fn rigs() -> Rigs {
    use_context::<Rigs>()
}

fn file_name(source: &Source) -> Option<Box<str>> {
    source.path.file_name().and_then(|name| name.to_str()).map(Box::from)
}

impl Rigs {
    pub(crate) fn forget_all(&self) {
        self.held.borrow_mut().clear();

        let mut tick = self.tick;

        tick += 1;
    }

    pub(crate) fn renew_all(&self) {
        self.held.borrow_mut().values_mut().for_each(|kept| kept.stale = true);

        let mut tick = self.tick;

        tick += 1;
    }

    pub(crate) fn settled(&self) -> bool {
        self.inflight.borrow().is_empty()
    }

    fn stamp(&self) -> u64 {
        let next = self.clock.get() + 1;

        self.clock.set(next);
        next
    }

    pub(crate) fn watch(&self) {
        let _ = (self.tick)();
    }

    fn lookup(&self, rigging: &Rigging) -> Sheet {
        let _ = (self.tick)();

        let known = self.held.borrow_mut().get_mut(&rigging.id).map(|known| {
            known.used = self.stamp();

            (known.rig.clone(), known.stale)
        });
        let waiting = match known {
            Some((rig, false)) => return Sheet { rig, deferred: false },
            Some((rig, true)) => Sheet { rig, deferred: false },
            None => Sheet { rig: None, deferred: true },
        };

        if !self.inflight.borrow_mut().insert(rigging.id.clone()) {
            return waiting;
        }

        let (Some(png), Some(cut), Some(model)) = (file_name(&rigging.png), file_name(&rigging.cut), file_name(&rigging.model)) else {
            self.inflight.borrow_mut().remove(&rigging.id);
            self.held.borrow_mut().insert(rigging.id.clone(), Kept { rig: None, used: self.stamp(), stale: false });
            return Sheet { rig: None, deferred: false };
        };
        let pending = self.platform.host().rig(png, cut, model);
        let rigs = self.clone();
        let mut tick = self.tick;
        let id = rigging.id.clone();

        spawn_forever(async move {
            let rig = match pending.await {
                Ok(Some(parts)) => Model::parse(&parts.model).inspect_err(|err| warn!("The model of {id} could not be parsed: {err}")).ok().map(|model| Arc::new(Rig { model, sheet: parts.sheet })),
                Ok(None) => None,
                Err(fault) => {
                    warn!("The rig {id} could not be prepared: {fault}");
                    None
                }
            };

            {
                let mut held = rigs.held.borrow_mut();

                held.insert(id.clone(), Kept { rig, used: rigs.stamp(), stale: false });
                trim(&mut held, RIG_BUDGET);
            }

            rigs.inflight.borrow_mut().remove(&id);
            tick += 1;
        });

        waiting
    }
}

fn load_rig(rigs: &Rigs, set: &MotionSet, id: Option<&str>) -> Sheet {
    let Some(rigging) = id.and_then(|id| set.motions.iter().find(|motion| motion.rig.id == id)).map(|motion| &motion.rig) else {
        return Sheet { rig: None, deferred: false };
    };

    rigs.lookup(rigging)
}

fn load_anim(set: &MotionSet, index: Option<usize>) -> Option<Arc<Animation>> {
    let motion = index.and_then(|index| set.motions.get(index))?;
    let bytes = motion.file.as_ref()?.read().ok()?;

    Animation::parse(&bytes).inspect_err(|err| warn!("An animation of {} could not be parsed: {err}", motion.rig.id)).ok().map(Arc::new)
}

fn to_world(state: ViewerState, point: (f32, f32)) -> (f32, f32) {
    let (width, height) = *state.size.peek();
    let zoom = *state.zoom.peek();
    let pan = *state.pan.peek();

    ((point.0 - width / 2.0) / zoom - pan.0, (point.1 - height / 2.0) / zoom - pan.1)
}

fn finish_selection(mut state: ViewerState) {
    let held = *state.selection.peek();

    state.selection.set(None);

    let Some((start, end)) = held else {
        state.selecting.set(false);
        return;
    };
    let area = (end.0 - start.0).abs() * (end.1 - start.1).abs();

    state.selecting.set(false);

    if area <= MIN_SELECTION_AREA {
        return;
    }

    let a = to_world(state, start);
    let b = to_world(state, end);

    state.region.set(Some(Region { x: a.0.min(b.0), y: a.1.min(b.1), w: (b.0 - a.0).abs(), h: (b.1 - a.1).abs() }));
}

fn cancel_selection(mut state: ViewerState) {
    state.selection.set(None);
    state.selecting.set(false);
}

fn holding(state: ViewerState) -> Option<(i8, f64)> {
    *state.hold.peek()
}

fn spread_of(fingers: &[(i32, (f32, f32))]) -> Option<(f32, (f32, f32))> {
    let [(_, first), (_, second), ..] = fingers else {
        return None;
    };
    let distance = (first.0 - second.0).hypot(first.1 - second.1);

    (distance > 0.0).then_some((distance, ((first.0 + second.0) / 2.0, (first.1 + second.1) / 2.0)))
}

fn pinch_to(mut state: ViewerState, last: (f32, (f32, f32)), next: (f32, (f32, f32))) {
    let (width, height) = *state.size.peek();
    let zoom = *state.zoom.peek();
    let pan = *state.pan.peek();
    let held = ((last.1.0 - width / 2.0) / zoom - pan.0, (last.1.1 - height / 2.0) / zoom - pan.1);
    let zoomed = (zoom * next.0 / last.0).clamp(ZOOM_MIN, ZOOM_MAX);

    state.zoom.set(zoomed);
    state.pan.set(((next.1.0 - width / 2.0) / zoomed - held.0, (next.1.1 - height / 2.0) / zoomed - held.1));
}

fn zoom_by(mut state: ViewerState, pixels: f32) {
    state.zoom_pending.with_mut(|pending| *pending += pixels);
}

fn settle_zoom(mut state: ViewerState, delta_ms: f64) {
    let pending = *state.zoom_pending.peek();

    if pending == 0.0 {
        return;
    }

    let step = if pending.abs() < ZOOM_EPSILON { pending } else { pending * (1.0 - (-ZOOM_DECAY_RATE * (delta_ms / 1000.0) as f32).exp()) };
    let factor = (step * ZOOM_RATE_PER_PIXEL).exp();

    state.zoom_pending.set(pending - step);
    state.zoom.with_mut(|zoom| *zoom = (*zoom * factor).clamp(ZOOM_MIN, ZOOM_MAX));
}

fn frame_bounds(state: ViewerState, active: Option<&Active>) -> (f32, Option<f32>) {
    if active.is_some_and(|active| active.model) {
        return (0.0, Some(0.0));
    }

    let min = state.loop_start.peek().unwrap_or_else(|| active.map_or(0, Active::loop_first) as f32).max(0.0);
    let max = state.loop_end.peek().or_else(|| active.and_then(Active::loop_bound).map(|bound| bound.max(0) as f32)).map(|max| max.max(min));

    (min, max)
}

fn clamp_frame(mut state: ViewerState) {
    let active = state.active.peek().clone();
    let (min, max) = frame_bounds(state, active.as_ref());
    let current = *state.frame.peek();
    let clamped = max.map_or(current.max(min), |max| current.clamp(min, max));

    if clamped != current {
        state.frame.set(clamped);
    }
}

fn step(mut state: ViewerState, direction: f32) {
    let active = state.active.peek().clone();
    let (min, max) = frame_bounds(state, active.as_ref());
    let stepped = *state.frame.peek() + direction;
    let next = if stepped < min {
        max.unwrap_or(min)
    } else if max.is_some_and(|max| stepped > max) {
        min
    } else {
        stepped
    };

    state.frame.set(next);
}

#[component]
pub(crate) fn CatViewer(cat: SelectedCat, globals: Shared) -> Element {
    let form = (cat::state().form)();
    let library = use_context::<Library>();
    let generation = library.generation();
    let key = format!("{}:{generation}", cat_animation::set_id(&cat.0, form));
    let motions = use_memo(use_reactive!(|(cat, form, key, globals)| Motions::of(key, || cat_animation::motions(&cat.0, form, &globals.0.vault().vfs)).cooked(Recipe::Cat(Rc::clone(&cat.0), form))));

    rsx! {
        Viewer { motions }
    }
}

#[component]
pub(crate) fn EnemyViewer(enemy: SelectedEnemy, globals: Shared) -> Element {
    let library = use_context::<Library>();
    let generation = library.generation();
    let key = format!("{}:{generation}", enemy_animation::set_id(&enemy.0));
    let motions = use_memo(use_reactive!(|(enemy, key, globals)| Motions::of(key, || enemy_animation::motions(&enemy.0, &globals.0.vault().vfs)).cooked(Recipe::Enemy(Rc::clone(&enemy.0)))));

    rsx! {
        Viewer { motions }
    }
}

#[component]
pub(crate) fn DebugToggles() -> Element {
    let platform = use_context::<Platform>();
    let settings = context::settings();
    let held = settings.read().animation.clone();
    let apply = |platform: Platform, change: fn(&mut Settings, bool)| {
        move |value: bool| {
            let mut settings = settings;

            change(&mut settings.write(), value);
            remember_settings(&platform, &settings.read());
        }
    };
    let (rig, origin, world, combat) = (platform.clone(), platform.clone(), platform.clone(), platform.clone());

    rsx! {
        div { class: "debug-toggles",
            Toggle { value: held.show_rig, label: "Show Rig", onchange: apply(rig, |next, value| next.animation.show_rig = value) }
            Toggle { value: held.show_origin, label: "Show Origin", onchange: apply(origin, |next, value| next.animation.show_origin = value) }
            Toggle { value: held.show_world, label: "Show World", onchange: apply(world, |next, value| next.animation.show_world = value) }
            Toggle { value: held.show_combat, label: "Show Combat", onchange: apply(combat, |next, value| next.animation.show_combat = value) }
        }
    }
}

#[component]
pub(crate) fn Viewer(motions: Memo<Motions>) -> Element {
    let platform = use_context::<Platform>();
    let settings = context::settings();
    let theme = use_context::<Signal<AppTheme>>();
    let mut state = state();
    let live = try_use_context::<Live>().is_none_or(|live| live.0);
    let mut surface: Signal<Option<Rc<dyn Surface>>> = use_signal(|| None);
    let slots = use_memo(move || place(&motions.read().set));
    let index = use_memo(move || {
        let motions = motions.read();
        let label = (state.selected_label)();

        selected_index(&motions.set, &slots.read(), label.as_deref())
    });
    let rig_id = use_memo(move || {
        let motions = motions.read();

        index().and_then(|index| motions.set.motions.get(index)).map(|motion| motion.rig.id.clone())
    });
    let rigs = rigs();
    let staged = try_use_context::<Staged>();
    let sheet = use_memo(move || {
        let motions = motions.read();
        let id = rig_id();

        if let Some(rig) = staged.and_then(|staged| (staged.rig)()) {
            return Parsed(Rc::new(Sheet { rig: Some(rig), deferred: false }));
        }

        Parsed(Rc::new(load_rig(&rigs, &motions.set, id.as_deref())))
    });
    let library = use_context::<Library>();
    let loaded = use_memo(move || {
        let motions = motions.read();

        if library.awaits(&motions.reads) {
            return Held(Rc::new(Loaded { rig: None, anim: None, failed: false }));
        }

        let sheet = sheet();
        let anim = staged.and_then(|staged| staged.anim(&motions.set, index())).or_else(|| load_anim(&motions.set, index()));

        Held(Rc::new(Loaded { rig: sheet.0.rig.clone(), anim, failed: !sheet.0.deferred && sheet.0.rig.is_none() }))
    });
    let mut mounted = use_signal(|| false);

    use_effect(move || {
        let held = loaded();
        let motions = motions.read();

        if !live {
            return;
        }

        let label = state.selected_label.peek().clone();
        let index = selected_index(&motions.set, &slots.peek(), label.as_deref());
        let motion = index.and_then(|index| motions.set.motions.get(index));
        let active = motion.map(|motion| Active {
            model: motion.file.is_none(),
            looping: motion.looping,
            anim: held.0.anim.clone(),
            combat: motion.combat.clone(),
        });

        state.active.set(active);

        let previous = state.last_set.peek().clone();

        if previous.as_deref() != Some(motions.set.name.as_str()) {
            if previous.as_deref().is_none_or(|last| unit_of(last) != unit_of(&motions.set.name)) {
                state.frame.set(0.0);
            }

            state.last_set.set(Some(motions.set.name.clone()));
        }

        clamp_frame(state);
    });

    let runner = platform.clone();

    use_hook(move || {
        if live {
            spawn(async move { run(runner, settings, theme, state, surface, loaded, staged).await });
        }
    });

    let failed = loaded.read().0.failed;
    let scale = platform.host().pixel_ratio();
    let (width, height) = (state.size)();
    let (pixel_width, pixel_height) = ((width * scale).round().max(1.0) as u32, (height * scale).round().max(1.0) as u32);
    let opener = platform.clone();
    let selecting = (state.selecting)();
    let expanded = (state.expanded)();
    let viewer_class = match (selecting, expanded) {
        (true, true) => "viewer expanded selecting",
        (true, false) => "viewer selecting",
        (false, true) => "viewer expanded",
        (false, false) => "viewer",
    };
    let expand_class = if expanded { "btn btn-toggle btn-overlay viewer-expand active" } else { "btn btn-toggle btn-overlay viewer-expand" };
    let serial = use_hook(next_viewer);
    let canvas_id = format!("viewer-canvas-{serial}");
    let overlay_id = format!("viewer-overlay-{serial}");
    let ids = (canvas_id.clone(), overlay_id.clone());
    let capturer = opener.clone();
    let drawers = drawer::drawers();
    let mut fingers: Signal<Vec<(i32, (f32, f32))>> = use_signal(Vec::new);
    let mut pinch: Signal<Option<(f32, (f32, f32))>> = use_signal(|| None);
    let mut lift = move |pointer: i32| {
        let mut held = fingers.write();

        held.retain(|(finger, _)| *finger != pointer);

        if held.len() < 2 {
            pinch.set(None);
        }
    };
    let captured_id = overlay_id.clone();
    let hinter = capturer.clone();
    let mut track = use_signal(Track::default);
    let mut idle: Signal<Option<(f32, f32)>> = use_signal(|| None);
    let mut swallowed = use_signal(|| false);
    let mut hover: Signal<Option<Grip>> = use_signal(|| None);
    let lens = move || View { size: *state.size.peek(), pan: *state.pan.peek(), zoom: *state.zoom.peek() };
    let reach = move |staged: &Staged| staged.placed(settings.peek().studio.entity);
    let cursor = match (staged.as_ref().is_some_and(|staged| (staged.shown)()), hover()) {
        (true, Some(grip)) => grip.cursor(),
        _ => "",
    };

    rsx! {
        if selecting {
            div { class: "select-scrim", onpointerdown: move |_| cancel_selection(state) }
        }
        if expanded {
            div { class: "viewer-placeholder",
                div { class: "viewer-placeholder-title", "{EXPANDED_LABEL}" }
                button { class: "btn btn-primary", onclick: move |_| state.expanded.set(false), "{RESTORE_LABEL}" }
            }
        }
        div {
            class: "{viewer_class}",
            onresize: move |event| {
                if let Ok(size) = event.data().get_content_box_size() {
                    state.size.set((size.width as f32, size.height as f32));
                }
            },
            if failed {
                div { class: "viewer-missing", "{MISSING_FILES_NOTICE}" }
            } else {
                canvas {
                    id: "{canvas_id}",
                    class: "viewer-canvas",
                    width: "{pixel_width}",
                    height: "{pixel_height}",
                    onmounted: move |_| {
                        if mounted() || !live {
                            return;
                        }

                        mounted.set(true);

                        let platform = opener.clone();
                        let (canvas, overlay) = ids.clone();

                        spawn(async move {
                            match platform.host().surface(&canvas, &overlay).await {
                                Ok(opened) => surface.set(Some(opened)),
                                Err(fault) => warn!("The animation canvas could not be opened: {fault}"),
                            }
                        });
                    },
                }
                canvas {
                    id: "{overlay_id}",
                    class: "viewer-overlay",
                    width: "{pixel_width}",
                    height: "{pixel_height}",
                    style: "cursor: {cursor};",
                    onpointerdown: move |event| {
                        let point = event.data().element_coordinates();
                        let at = (point.x as f32, point.y as f32);

                        if let Some(staged) = staged.as_ref().filter(|_| event.data().trigger_button() == Some(MouseButton::Secondary) && !*state.selecting.peek()) {
                            drawers.claim(event.data().pointer_id());
                            capturer.host().capture_pointer(&captured_id, event.data().pointer_id());
                            state.drag.set(None);
                            idle.set(None);

                            let turn = gizmo::begun(&mut track.write(), &lens(), &reach(staged), *staged.handled.peek(), at);

                            staged.tell(turn);

                            return;
                        }

                        let framing = *state.selecting.peek();
                        let moused = event.data().pointer_type() == MOUSE;

                        swallowed.set(false);

                        if framing && moused && event.data().trigger_button() == Some(MouseButton::Secondary) {
                            swallowed.set(true);
                            drawers.claim(event.data().pointer_id());
                            capturer.host().capture_pointer(&captured_id, event.data().pointer_id());
                            state.drag.set(None);
                            state.selection.set(Some((at, at)));

                            return;
                        }

                        if event.data().trigger_button() != Some(MouseButton::Primary) {
                            return;
                        }

                        idle.set(Some(at));
                        drawers.claim(event.data().pointer_id());
                        capturer.host().capture_pointer(&captured_id, event.data().pointer_id());

                        if event.data().pointer_type() == TOUCH {
                            fingers.write().push((event.data().pointer_id(), at));

                            if let Some(spread) = spread_of(&fingers.peek()) {
                                state.drag.set(None);
                                state.zoom_pending.set(0.0);
                                pinch.set(Some(spread));

                                if *state.selecting.peek() {
                                    cancel_selection(state);
                                }

                                return;
                            }
                        }

                        if framing && !moused {
                            state.selection.set(Some((at, at)));
                        } else {
                            state.drag.set(Some(at));
                        }
                    },
                    onpointermove: move |event| {
                        let point = event.data().element_coordinates();
                        let (x, y) = (point.x as f32, point.y as f32);

                        if event.data().pointer_type() == TOUCH {
                            let pointer = event.data().pointer_id();

                            if let Some(finger) = fingers.write().iter_mut().find(|(finger, _)| *finger == pointer) {
                                finger.1 = (x, y);
                            }

                            let pinching = *pinch.peek();

                            if let Some(last) = pinching {
                                if let Some(spread) = spread_of(&fingers.peek()) {
                                    pinch_to(state, last, spread);
                                    pinch.set(Some(spread));
                                }

                                return;
                            }
                        }

                        let started = state.selection.peek().as_ref().map(|(start, _)| *start);

                        if let Some(start) = started.filter(|_| *state.selecting.peek()) {
                            state.selection.set(Some((start, (x, y))));

                            return;
                        }

                        if let Some(staged) = staged.as_ref() {
                            if track.peek().grip.is_some() {
                                let turn = gizmo::dragged(&mut track.write(), &lens(), &reach(staged), *staged.handled.peek(), (x, y));

                                if let Some(turn) = turn {
                                    staged.tell(turn);
                                }

                                return;
                            }

                            let over = (*staged.shown.peek()).then(|| gizmo::claimed(&lens(), &reach(staged), *staged.handled.peek(), (x, y))).flatten();

                            if *hover.peek() != over {
                                hover.set(over);
                            }
                        }

                        let Some((last_x, last_y)) = *state.drag.peek() else {
                            return;
                        };
                        let zoom = *state.zoom.peek();

                        state.pan.with_mut(|pan| {
                            pan.0 += (x - last_x) / zoom;
                            pan.1 += (y - last_y) / zoom;
                        });
                        state.drag.set(Some((x, y)));
                    },
                    onpointerup: move |event| {
                        lift(event.data().pointer_id());
                        state.drag.set(None);

                        if let Some(staged) = staged.as_ref() {
                            let point = event.data().element_coordinates();
                            let at = (point.x as f32, point.y as f32);
                            let pressed = idle.write().take();

                            if track.write().grip.take().is_some() {
                                staged.tell(Turn::Drop);
                                hover.set(None);
                            } else if pressed.is_some_and(|from| (at.0 - from.0).hypot(at.1 - from.1) <= gizmo::CLICK_SLOP) && !*state.selecting.peek() {
                                staged.tell(gizmo::topmost(&lens(), &reach(staged), at).map_or(Turn::Halt, Turn::Pick));
                            }
                        }

                        if *state.selecting.peek() && state.selection.peek().is_some() {
                            finish_selection(state);
                        }
                    },
                    onpointercancel: move |event| {
                        lift(event.data().pointer_id());
                        state.drag.set(None);
                        idle.set(None);

                        if let Some(staged) = staged.as_ref()
                            && track.write().grip.take().is_some()
                        {
                            staged.tell(Turn::Drop);
                        }

                        if *state.selecting.peek() {
                            cancel_selection(state);
                        }
                    },
                    onlostpointercapture: move |event| {
                        lift(event.data().pointer_id());
                        state.drag.set(None);

                        if let Some(staged) = staged.as_ref()
                            && track.write().grip.take().is_some()
                        {
                            staged.tell(Turn::Drop);
                        }

                        if *state.selecting.peek() && state.selection.peek().is_some() {
                            cancel_selection(state);
                        }
                    },
                    oncontextmenu: move |event| {
                        event.prevent_default();

                        if swallowed() {
                            swallowed.set(false);
                            event.stop_propagation();
                        }
                    },
                    onpointerleave: move |_| {
                        if hover.peek().is_some() && track.peek().grip.is_none() {
                            hover.set(None);
                        }
                    },
                    onwheel: move |event| {
                        event.prevent_default();

                        let pixels = match event.data().delta() {
                            WheelDelta::Pixels(vector) => vector.y as f32 / WHEEL_NOTCH_PIXELS * LINE_PIXELS,
                            WheelDelta::Lines(vector) => vector.y as f32 / WHEEL_NOTCH_LINES * LINE_PIXELS,
                            WheelDelta::Pages(vector) => vector.y as f32 * LINE_PIXELS * PAGE_LINES,
                        };

                        if let Some(staged) = staged.as_ref().filter(|staged| track.peek().grip.is_some() && staged.grip.peek().is_some()) {
                            staged.tell(Turn::Fade(gizmo::fade(-pixels / LINE_PIXELS)));

                            return;
                        }

                        if pixels != 0.0 {
                            zoom_by(state, -pixels * ZOOM_SCROLL_STRENGTH);
                        }
                    },
                }
            }
            if selecting {
                div { class: "viewer-hint", div { class: "toast hint-banner", {if hinter.host().fine_pointer() { MOUSE_SELECT_HINT } else { SELECT_HINT }} } }
            }
            if !failed {
                button { class: "{expand_class}", onclick: move |_| state.expanded.toggle(),
                    svg { class: "expand-icon", width: "{EXPAND_SPAN}", height: "{EXPAND_SPAN}", view_box: "0 0 {EXPAND_SPAN} {EXPAND_SPAN}",
                        for (index, (x, y, w, h)) in expand_marks().into_iter().enumerate() {
                            rect { key: "{index}", x: "{x}", y: "{y}", width: "{w}", height: "{h}" }
                        }
                    }
                }
            }
            Controls { motions, loaded, slots, surface }
            if live {
                export::Exporter { motions, loaded }
            }
        }
    }
}

struct Reach {
    rig: usize,
    anim: usize,
    offset: Option<usize>,
    bounds: Option<BoundingBox>,
}

type Lit = (bool, u32, [i32; 4], u8, [bool; 12]);
type Shown = (bool, bool, bool, Lit);
type Stamp = (usize, usize, i32, (f32, f32), f32, (u32, u32), Shown, bool, Option<Drag>, Option<Region>);
type Authored = ((Option<usize>, Option<usize>), bool, Option<Grip>, u32, [u8; 6], [String; 6]);

fn authored(staged: &Staged, studio: &StudioSettings, played: f32) -> Authored {
    let shown = studio.overlays();

    (
        (*staged.picked.peek(), *staged.handled.peek()),
        *staged.shown.peek(),
        *staged.grip.peek(),
        if studio.onion_on() { played.to_bits() } else { 0 },
        [shown.rig.rank(), shown.selected.rank(), shown.hierarchy.rank(), shown.origin.on() as u8, shown.world.on() as u8, studio.entity as u8 + if studio.onion_on() { 8 } else { 0 }],
        [
            studio.onion_before_life.clone(),
            studio.onion_after_life.clone(),
            studio.onion_before_color.clone(),
            studio.onion_after_color.clone(),
            studio.onion_gap.clone(),
            studio.onion_alpha.clone(),
        ],
    )
}

fn midpoint(quad: &[f32; 8]) -> (f32, f32) {
    ((quad[0] + quad[2] + quad[4] + quad[6]) / 4.0, (quad[1] + quad[3] + quad[5] + quad[7]) / 4.0)
}

fn scoped(rig: &Rig, anim: Option<&Animation>, frame: i32, offset: Option<usize>, entity: Scope, picked: Option<usize>) -> Vec<FrameData> {
    match entity {
        Scope::Rig => resolve_frame(rig, anim, frame, offset),
        Scope::None => Vec::new(),
        _ => match part::resolve(rig, anim, frame, offset) {
            Ok(mapped) => mapped.into_iter().filter(|entry| shows(&rig.model, entity, picked, entry.part)).map(|entry| entry.frame).collect(),
            Err(_) => resolve_frame(rig, anim, frame, offset),
        },
    }
}

fn skins(studio: &StudioSettings, now: f32, seat: i32, trailed: impl Fn(f32) -> Option<i32>, drawn: impl Fn(i32) -> Vec<FrameData>) -> Vec<Painted> {
    let mut layered = Vec::new();
    let Some(gap) = studio.onion_step().filter(|_| studio.onion_on()) else {
        return layered;
    };
    let (behind, ahead) = (studio.onion_behind().unwrap_or(0), studio.onion_ahead().unwrap_or(0));
    let gap = gap as f32;
    let grid = (now / gap).floor() * gap;

    for (life, way, first, tint) in [(behind, -1.0, 0, studio.onion_before_wash()), (ahead, 1.0, 1, studio.onion_after_wash())] {
        for step in (first..first + studio.onion_skins(life)).rev() {
            let laid = grid + way * (step as f32) * gap;
            let fade = studio.onion_fade((laid - now) * way, life);

            if fade <= 0.0 {
                continue;
            }

            let Some(at) = trailed(laid).filter(|at| *at != seat) else {
                continue;
            };

            layered.extend(drawn(at).into_iter().filter_map(|mut ghost| {
                ghost.opacity *= fade;

                (ghost.opacity > 0.0).then_some(Painted { frame: ghost, tint })
            }));
        }
    }

    layered
}

async fn run(
    platform: Platform,
    settings: Signal<Settings>,
    theme: Signal<AppTheme>,
    mut state: ViewerState,
    surface: Signal<Option<Rc<dyn Surface>>>,
    loaded: Memo<Held>,
    staged: Option<Staged>,
) {
    let mut last_time: Option<f64> = None;
    let mut last_drawn: Option<Stamp> = None;
    let mut last_authored: Option<Authored> = None;
    let mut sized: Option<(u32, u32)> = None;
    let mut reach: Option<Reach> = None;
    let mut shown_rig = 0usize;

    loop {
        let now = platform.host().frame().await;
        let delta = last_time.map_or(TICK_MS, |last| (now - last).clamp(0.0, LONGEST_TICK_MS));

        last_time = Some(now);

        let Some(surface) = surface.peek().clone() else {
            continue;
        };

        settle_zoom(state, delta);

        let held = loaded.peek().clone();
        let active = state.active.peek().clone();
        let rig = held.0.rig.as_deref();
        let anim = held.0.anim.as_deref();

        if *state.playing.peek() && rig.is_some() {
            let advance = FRAME_ADVANCE_PER_TICK * (delta / TICK_MS) as f32;
            let current = *state.frame.peek() + advance;
            let start = state.loop_start.peek().unwrap_or_else(|| active.as_ref().map_or(0, Active::loop_first) as f32);
            let end = state.loop_end.peek().or_else(|| active.as_ref().and_then(Active::loop_bound).map(|bound| bound.max(0) as f32));
            let next = match end {
                Some(end) if current > end => start,
                _ => current,
            };

            state.frame.set(next);
        } else if let Some((direction, held_ms)) = holding(state) {
            let total = held_ms + delta;

            state.hold.set(Some((direction, total)));

            if total > HOLD_DELAY_MS {
                step(state, direction as f32 * HOLD_FRAMES_PER_SEC * (delta / 1000.0) as f32);
            }
        }

        let (width, height) = *state.size.peek();
        let scale = platform.host().pixel_ratio();
        let pixels = ((width * scale).round().max(1.0) as u32, (height * scale).round().max(1.0) as u32);

        if sized != Some(pixels) {
            surface.resize(pixels.0, pixels.1, scale);
            sized = Some(pixels);
        }

        let frame = active.as_ref().map_or(*state.frame.peek(), |active| active.playback_frame(*state.frame.peek())).floor() as i32;
        let pan = *state.pan.peek();
        let zoom = *state.zoom.peek();
        let show = settings.peek().animation.clone();
        let rig_key = held.0.rig.as_ref().map_or(0, |rig| Arc::as_ptr(rig) as usize);
        let anim_key = held.0.anim.as_ref().map_or(0, |anim| Arc::as_ptr(anim) as usize);
        let offset = offset_of(rig, *state.placement.peek());
        let selecting = *state.selecting.peek();
        let selection = *state.selection.peek();
        let region = *state.region.peek();
        let played = *state.frame.peek();
        let combat = active.as_ref().and_then(|active| active.combat.clone()).filter(|_| show.show_combat && staged.is_none());
        let studio = staged.map(|_| settings.peek().studio.clone());
        let overlays: Option<Overlays> = studio.as_ref().map(StudioSettings::overlays);
        let world = overlays.map_or(show.show_world, |shown| shown.world.on());
        let marked = staged.as_ref().zip(studio.as_ref()).map(|(staged, studio)| authored(staged, studio, played));
        let look = show.combat_look(state.tables.peek().as_ref().map_or_else(Bodies::default, |globals| globals.0.bodies()));
        let lit: Lit = (
            combat.is_some(),
            if combat.is_some() { played.to_bits() } else { 0 },
            [show.combat_hit_fade, show.combat_height, show.combat_offset, show.combat_opacity],
            show.combat_hit_positions as u8,
            CombatLayer::ALL.map(|layer| show.combat_layer(layer)),
        );
        let stamp: Stamp = (rig_key, anim_key, frame, pan, zoom, pixels, (show.show_rig, show.show_origin, show.show_world, lit), selecting, selection, region);

        if last_drawn == Some(stamp) && last_authored == marked && reach.as_ref().is_none_or(|held| held.offset == offset) {
            continue;
        }

        last_drawn = Some(stamp);
        last_authored = marked;

        let palette = theme.peek().palette();
        let [r, g, b] = palette.background.channels();
        let clear = [r, g, b, 1.0];
        let view = View { size: (width, height), pan, zoom };
        let camera = overlay::camera(&view, selecting, selection, region);
        let complete = anim.is_some() || active.as_ref().is_some_and(|active| active.model);
        let rig = match rig {
            Some(rig) if complete => rig,
            Some(_) if rig_key == shown_rig => continue,
            _ => {
                shown_rig = 0;
                surface.draw(&Scene { atlas: None, parts: &[], shapes: &camera, pan, zoom, clear });
                continue;
            }
        };

        shown_rig = rig_key;

        let picked = staged.as_ref().and_then(|staged| *staged.picked.peek());
        let entity = studio.as_ref().map_or(Scope::Rig, |studio| studio.entity);
        let frames: Vec<FrameData> = scoped(rig, anim, frame, offset, entity, picked);
        let mut parts: Vec<Painted> = match (studio.as_ref(), active.as_ref()) {
            (Some(studio), Some(active)) => {
                let trailed = |laid: f32| {
                    let seated = active.playback_frame(laid);

                    match seated >= 0.0 {
                        true => Some(seated.floor() as i32),
                        false => active.anim.as_deref().map(|anim| loop_frame(anim, seated).floor() as i32),
                    }
                };

                skins(studio, played, frame, trailed, |at| scoped(rig, anim, at, offset, entity, picked))
            }
            _ => Vec::new(),
        };

        parts.extend(frames.iter().map(|frame| Painted { frame: frame.clone(), tint: NO_TINT }));

        if let Some(mut staged) = staged {
            let joints = joint::resolve(rig, anim, frame, offset);
            let posed: Vec<Posed> = part::resolve(rig, anim, frame, offset)
                .map(|mapped| {
                    mapped
                        .into_iter()
                        .map(|entry| Posed { part: entry.part, quad: entry.frame.vertices, origin: joints.get(entry.part).and_then(|joint| joint.origin).unwrap_or_else(|| midpoint(&entry.frame.vertices)) })
                        .collect()
                })
                .unwrap_or_default();

            if **staged.posed.peek() != *posed {
                staged.posed.set(Rc::from(posed));
            }
        }

        let bounds = (world || combat.is_some()).then(|| {
            let stale = reach.as_ref().is_none_or(|held| held.rig != rig_key || held.anim != anim_key || held.offset != offset);

            if stale {
                let anims: Vec<&Animation> = anim.into_iter().collect();
                let bounds = rig.calculate_bounds(&anims, show.bounds_cull as f32 / CULL_SCALE, None, offset);

                reach = Some(Reach { rig: rig_key, anim: anim_key, offset, bounds });
            }

            reach.as_ref().and_then(|held| held.bounds)
        });
        let pose = Pose { rig, anim, frame, offset, frames: &frames };
        let mut shapes = Vec::new();

        if let Some(combatant) = combat.as_ref() {
            let settled = active.as_ref().is_some_and(|active| active.anim.as_ref().map(Arc::as_ptr) == held.0.anim.as_ref().map(Arc::as_ptr));
            let attacking = combatant.attacking && settled;
            let start = state.loop_start.peek().unwrap_or_else(|| active.as_ref().map_or(0, Active::loop_first) as f32);
            let end = state.loop_end.peek().or_else(|| active.as_ref().and_then(Active::loop_bound).map(|bound| bound.max(0) as f32));
            let period = end.map(|end| (end - start).floor() as i32 + 1);
            let stance = collision::Pose { rig, anim, frame, offset, zoom, crest: bounds.flatten().map(|reach| reach.min_y) };
            let glow = |_: usize, landed: i32| match attacking {
                true => collision::glow(look.fade, period, played, landed),
                false => 0.0,
            };

            shapes.extend(overlay::combat(collision::posed(&combatant.profile, look, &stance, |x, y| view.to_screen(x, y), glow)));
        }

        match (overlays, staged.as_ref()) {
            (Some(shown), Some(staged)) => {
                shapes.extend(overlay::tiered(&pose, bounds.flatten(), &view, shown, picked));

                if *staged.shown.peek() {
                    gizmo::shapes(&view, &staged.placed(entity), *staged.handled.peek(), *staged.grip.peek(), &mut shapes);
                }
            }
            _ => shapes.extend(overlay::shapes(&pose, bounds.flatten(), &view, &show)),
        }

        shapes.extend(camera);
        let atlas = rig.sheet.image_data.as_ref().map(|image| Atlas { key: Arc::as_ptr(image) as usize, width: image.width(), height: image.height(), pixels: image.as_raw() });

        surface.draw(&Scene { atlas, parts: &parts, shapes: &shapes, pan, zoom, clear });
    }
}

#[cfg(test)]
mod tests {
    use codex::graphics::rig::SpriteSheet;
    use image::RgbaImage;

    use super::*;

    fn kept(side: u32, used: u64) -> Kept {
        let sheet = SpriteSheet { image_data: Some(Arc::new(RgbaImage::new(side, side))), ..SpriteSheet::default() };

        Kept { rig: Some(Arc::new(Rig { model: Model::default(), sheet })), used, stale: false }
    }

    // a long browse must not keep every sheet it opened, but a sheet a viewer still draws has to stay
    #[test]
    fn the_oldest_idle_rig_goes_first_and_a_drawn_one_stays() {
        let mut held = HashMap::new();

        held.insert("old".to_owned(), kept(8, 1));
        held.insert("drawn".to_owned(), kept(8, 2));
        held.insert("new".to_owned(), kept(8, 3));
        held.insert("missing".to_owned(), Kept { rig: None, used: 0, stale: false });

        let drawn = held["drawn"].rig.clone();

        trim(&mut held, 600);
        assert!(!held.contains_key("old") && held.contains_key("drawn") && held.contains_key("new") && held.contains_key("missing"));

        trim(&mut held, 100);
        assert!(!held.contains_key("new") && held.contains_key("drawn"));
        assert!(drawn.is_some());
    }
}
