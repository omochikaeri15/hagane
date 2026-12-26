use std::collections::HashSet;

use dioxus::html::geometry::PixelsVector2D;
use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;
use tracing::warn;

use codex::graphics::rig::{AnimModification, Model, ModelPart};
use foundry::systems::animation::authoring::{self, Maanim};

use crate::platform::Platform;
use crate::systems::animation::{self, ViewerState};
use crate::theme::{TRIANGLE_GAP, TRIANGLE_LEAD, TRIANGLE_MIDDLE, TRIANGLE_REACH, TRIANGLE_ROW};
use crate::widget::Tip;

use super::blame::{Alarm, Blame};
use super::{state, Armed, Docs, Focus, Mode, StudioState, Tag, CONFIRM_LABEL, CONFIRM_SHORT_LABEL, SEPARATOR};

pub(super) const ROW_HEIGHT: f32 = 21.0;
const ROW_PADDING: f32 = 6.0;
const INDENT: f32 = 11.0;
const MARKER_SIZE: f32 = ROW_HEIGHT * TRIANGLE_ROW;
const MARKER_WIDTH: f32 = 14.0;
const LINE: f32 = 1.0;
const LEVELS: u16 = 64;
const FOLDER_OPEN: &str = "\u{25be}";
const FOLDER_SHUT: &str = "\u{25b8}";
const LOOSE_LABEL: &str = "Channels with no declared part";
const SHADOWED_MARK: &str = "overridden";
const LABEL_ROOM: usize = 48;
const NEST_BAND: f32 = 0.28;
const DRAG_MS: f64 = 100.0;
const TREE_ID: &str = "studio-tree";
const MIN_TREE_ROWS: f32 = 8.0;
const ARROW: &str = "\u{25b6}";
const NO_CHANNEL_NOTICE: &str = "This part has no channels in this animation";
const UNALIGNED_NOTICE: &str = "This model declares no unit divisors, and the revision that reads offsets reads those too";
const NO_OFFSET_NOTICE: &str = "This model declares no offset rows to remove";
const NOT_DRAWN_NOTICE: &str = "This part is not drawn on the current frame";
const EVERY_CHANNEL_NOTICE: &str = "This part already has every channel";
const NO_MOTION_NOTICE: &str = "Select an animation to add channels";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Held {
    pub(super) part: i32,
    pub(super) kind: i32,
    pub(super) ordinal: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) struct Guide {
    trunks: u64,
    last: bool,
    first: bool,
}

#[derive(Default)]
struct Tracer {
    open: u64,
}

impl Tracer {
    fn back(&mut self, depth: u16, above: Option<u16>) -> Guide {
        let bit = 1u64 << depth.min(LEVELS - 1);
        let guide = Guide { trunks: self.open >> 1 & (bit - 1), last: self.open & bit == 0, first: above.is_some_and(|above| above + 1 == depth) };

        self.open = self.open & (bit - 1) | bit;

        guide
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Cargo {
    Part(usize),
    Track(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Landing {
    Onto(usize),
    Seam(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mark {
    Nest,
    Above,
    Below,
}

impl Landing {
    fn mark(self, row: usize, last: usize) -> Option<Mark> {
        match self {
            Landing::Onto(at) if at == row => Some(Mark::Nest),
            Landing::Seam(gap) if gap == row => Some(Mark::Above),
            Landing::Seam(gap) if gap == row + 1 && row == last => Some(Mark::Below),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Drag {
    #[default]
    Idle,
    Pressed {
        row: usize,
        cargo: Option<Cargo>,
        since: f64,
    },
    Moving {
        cargo: Cargo,
        at: (f32, f32),
        onto: Option<Landing>,
    },
}

#[derive(Clone, PartialEq, Debug)]
pub(super) struct TreeRow {
    pub(super) label: String,
    pub(super) depth: u16,
    pub(super) mark: &'static str,
    pub(super) part: Option<usize>,
    pub(super) owner: Option<usize>,
    pub(super) track: Option<usize>,
    pub(super) warn: bool,
    pub(super) bucket: bool,
    pub(super) alarm: Option<Alarm>,
    pub(super) guide: Guide,
}

impl TreeRow {
    fn cargo(&self) -> Option<Cargo> {
        match (self.part, self.track) {
            (Some(part), _) => Some(Cargo::Part(part)),
            (None, Some(track)) => Some(Cargo::Track(track)),
            _ => None,
        }
    }
}

fn owning(part: i32, count: usize) -> Option<usize> {
    usize::try_from(part).ok().filter(|held| *held < count)
}

fn shadowing(tracks: &[AnimModification], count: usize) -> Vec<bool> {
    let mut flags = vec![false; tracks.len()];
    let mut seen = vec![0u32; count];
    let mut stray: Vec<(i32, i32)> = Vec::new();

    for (at, track) in tracks.iter().enumerate().rev() {
        let bit = u32::try_from(track.kind).ok().filter(|kind| *kind < u32::BITS).map(|kind| 1 << kind);

        match (owning(track.part, count), bit) {
            (Some(part), Some(bit)) => {
                flags[at] = seen[part] & bit != 0;
                seen[part] |= bit;
            }
            _ => {
                let pair = (track.part, track.kind);

                flags[at] = stray.contains(&pair);

                if !flags[at] {
                    stray.push(pair);
                }
            }
        }
    }

    flags
}

fn bucketed(tracks: &[AnimModification], count: usize) -> (Vec<usize>, Vec<usize>, Vec<usize>) {
    let mut heads = vec![0usize; count + 1];

    for track in tracks {
        if let Some(part) = owning(track.part, count) {
            heads[part + 1] += 1;
        }
    }

    for at in 0..count {
        heads[at + 1] += heads[at];
    }

    let mut owned = vec![0usize; heads[count]];
    let mut fill = heads.clone();
    let mut loose = Vec::new();

    for (at, track) in tracks.iter().enumerate() {
        match owning(track.part, count) {
            Some(part) => {
                owned[fill[part]] = at;
                fill[part] += 1;
            }
            None => loose.push(at),
        }
    }

    (heads, owned, loose)
}

fn curve_label(track: &AnimModification, shadowed: bool) -> String {
    let mut label = String::with_capacity(LABEL_ROOM);

    label.push_str(authoring::kind_label(track.kind));
    label.push_str(SEPARATOR);
    label.push_str(&authoring::key_label(track.keyframes.len()));

    if track.loop_count != 1 {
        label.push_str(SEPARATOR);
        label.push_str(authoring::loop_label(track.loop_count));
    }

    if shadowed {
        label.push_str(SEPARATOR);
        label.push_str(SHADOWED_MARK);
    }

    label
}

fn part_label(model: &Model, at: usize) -> String {
    let Some(declared) = model.parts.get(at) else {
        return format!("Part {at}");
    };
    let mut label = match declared.name.trim() {
        "" => format!("Part {at}"),
        name => format!("Part {at}{SEPARATOR}{name}"),
    };

    if let Some(mark) = hidden(declared) {
        label.push_str(SEPARATOR);
        label.push_str(mark);
    }

    label
}

fn leaf(label: String, depth: u16, track: Option<usize>, warn: bool, alarm: Option<Alarm>) -> TreeRow {
    TreeRow { label, depth, mark: "", part: None, owner: None, track, warn, bucket: false, alarm, guide: Guide::default() }
}

pub(super) fn listing(doc: Option<&Maanim>, model: Option<&Model>, expanded: &HashSet<usize>, loose_open: bool, blame: &Blame) -> Vec<TreeRow> {
    let mut listed = listed(doc, model, expanded, loose_open, blame);
    let mut tracer = Tracer::default();

    for index in (0..listed.len()).rev() {
        let depth = listed[index].depth;
        let above = index.checked_sub(1).map(|prev| listed[prev].depth);

        listed[index].guide = tracer.back(depth, above);
    }

    listed
}

fn listed(doc: Option<&Maanim>, model: Option<&Model>, expanded: &HashSet<usize>, loose_open: bool, blame: &Blame) -> Vec<TreeRow> {
    let tracks: &[AnimModification] = doc.map_or(&[], Maanim::tracks);
    let shadowed = shadowing(tracks, model.map_or(0, |model| model.parts.len()));
    let Some(model) = model else {
        return tracks
            .iter()
            .enumerate()
            .map(|(at, track)| {
                let warn = shadowed[at];

                leaf(curve_label(track, warn), 0, Some(at), warn, blame.track(at))
            })
            .collect();
    };
    let count = model.parts.len();
    let brood = lineage(model);
    let (heads, owned, loose) = bucketed(tracks, count);
    let walked = walk(&brood, count, expanded);
    let mut listed = Vec::with_capacity(walked.len() + tracks.len().min(count) + 1);

    for (part, depth) in walked {
        let curves = &owned[heads[part]..heads[part + 1]];
        let open = expanded.contains(&part);
        let depth = depth as u16;
        let barest = curves.is_empty() && brood.barren(part);

        listed.push(TreeRow {
            label: part_label(model, part),
            depth,
            mark: match (barest, open) {
                (true, _) => "",
                (_, true) => FOLDER_OPEN,
                (_, false) => FOLDER_SHUT,
            },
            part: Some(part),
            owner: Some(part),
            track: None,
            warn: false,
            bucket: false,
            alarm: blame.part(part),
            guide: Guide::default(),
        });

        if !open {
            continue;
        }

        for at in curves.iter().copied() {
            let warn = shadowed[at];

            listed.push(leaf(curve_label(&tracks[at], warn), depth + 1, Some(at), warn, blame.track(at)));
        }
    }

    if loose.is_empty() {
        return listed;
    }

    let mut label = String::with_capacity(LABEL_ROOM);

    label.push_str(LOOSE_LABEL);
    label.push_str(SEPARATOR);
    label.push_str(&authoring::key_label(loose.len()));

    listed.push(TreeRow {
        label,
        depth: 0,
        mark: if loose_open { FOLDER_OPEN } else { FOLDER_SHUT },
        part: None,
        owner: None,
        track: None,
        warn: true,
        bucket: true,
        alarm: blame.bucket(),
        guide: Guide::default(),
    });

    if !loose_open {
        return listed;
    }

    for at in loose {
        let warn = shadowed[at];

        listed.push(leaf(curve_label(&tracks[at], warn), 1, Some(at), warn, blame.track(at)));
    }

    listed
}

struct Brood {
    heads: Vec<usize>,
    kids: Vec<usize>,
    roots: Vec<usize>,
}

impl Brood {
    fn of(&self, at: usize) -> &[usize] {
        &self.kids[self.heads[at]..self.heads[at + 1]]
    }

    fn barren(&self, at: usize) -> bool {
        self.heads[at] == self.heads[at + 1]
    }
}

fn lineage(model: &Model) -> Brood {
    let count = model.parts.len();
    let mut heads = vec![0usize; count + 1];
    let mut roots = Vec::new();
    let parent = |at: usize, part: &ModelPart| owning(part.parent, count).filter(|held| *held != at);

    for (at, part) in model.parts.iter().enumerate() {
        match parent(at, part) {
            Some(held) => heads[held + 1] += 1,
            None => roots.push(at),
        }
    }

    for at in 0..count {
        heads[at + 1] += heads[at];
    }

    let mut kids = vec![0usize; heads[count]];
    let mut fill = heads.clone();

    for (at, part) in model.parts.iter().enumerate() {
        if let Some(held) = parent(at, part) {
            kids[fill[held]] = at;
            fill[held] += 1;
        }
    }

    Brood { heads, kids, roots }
}

pub(super) fn roots(model: &Model) -> Vec<usize> {
    lineage(model).roots
}

fn walk(brood: &Brood, count: usize, expanded: &HashSet<usize>) -> Vec<(usize, usize)> {
    let mut listed = Vec::with_capacity(count);
    let mut seen = vec![false; count];

    for root in &brood.roots {
        descend(*root, 0, brood, expanded, &mut seen, &mut listed, true);
    }

    for at in 0..count {
        descend(at, 0, brood, expanded, &mut seen, &mut listed, true);
    }

    listed
}

fn descend(at: usize, depth: usize, brood: &Brood, expanded: &HashSet<usize>, seen: &mut [bool], listed: &mut Vec<(usize, usize)>, visible: bool) {
    if seen.get(at).copied().unwrap_or(true) {
        return;
    }

    seen[at] = true;

    if visible {
        listed.push((at, depth));
    }

    let open = visible && expanded.contains(&at);

    for child in brood.of(at) {
        descend(*child, depth + 1, brood, expanded, seen, listed, open);
    }
}

fn hidden(part: &ModelPart) -> Option<&'static str> {
    if part.id < 0 {
        return Some("not drawn");
    }

    if part.sprite < 0 {
        return Some("no sprite");
    }

    if part.opacity == 0 {
        return Some("transparent");
    }

    if part.scale_x == 0 || part.scale_y == 0 {
        return Some("no scale");
    }

    None
}

pub(super) fn held_curve(doc: &Maanim, at: usize) -> Option<Held> {
    let track = doc.track(at)?;
    let ordinal = doc.tracks().iter().take(at).filter(|other| other.part == track.part && other.kind == track.kind).count();

    Some(Held { part: track.part, kind: track.kind, ordinal })
}

pub(super) fn locate_curve(doc: &Maanim, held: &Held) -> Option<usize> {
    doc.tracks().iter().enumerate().filter(|(_, track)| track.part == held.part && track.kind == held.kind).nth(held.ordinal).map(|(at, _)| at)
}

fn animated(state: StudioState, docs: &Docs) -> Option<usize> {
    docs.anim(state.anim.peek().as_deref())
}

fn rows_of(state: StudioState, blame: &Blame) -> Vec<TreeRow> {
    let held = state.docs.read();
    let Some(docs) = held.as_ref() else {
        return Vec::new();
    };
    let doc = match (state.mode)() {
        Mode::Entity => docs.anim((state.anim)().as_deref()).and_then(|at| docs.anims.get(at)).map(|(_, doc)| doc),
        Mode::Atlas => None,
    };

    listing(doc, Some(docs.model.model()), &state.expanded.read(), (state.loose_open)(), blame)
}

fn select(state: StudioState, rows: &[TreeRow], index: usize) {
    let Some(row) = rows.get(index) else {
        return;
    };
    let (mut loose_open, mut expanded) = (state.loose_open, state.expanded);

    if row.bucket {
        let opened = *loose_open.peek();

        loose_open.set(!opened);

        return;
    }

    if let Some(track) = row.track {
        state.select_track(track);

        return;
    }

    let Some(part) = row.part else {
        return;
    };
    let held = *state.focus.peek() == Focus::Part && *state.part.peek() == Some(part);

    state.select_part(Some(part));

    if held && !expanded.write().remove(&part) {
        expanded.write().insert(part);
    }
}

fn rehome(rows: &[TreeRow], row: usize) -> Option<usize> {
    let row = rows.get(row)?;

    row.part.or(row.owner)
}

fn seam(rows: &[TreeRow], gap: usize, docs: &Docs) -> Option<usize> {
    let above = gap.checked_sub(1).and_then(|row| rows.get(row)).and_then(|row| row.part)?;
    let below = rows.get(gap).and_then(|row| row.part);

    match below.and_then(|below| docs.model.parent(below)) {
        Some(parent) if parent == above => Some(above),
        _ => docs.model.parent(above),
    }
}

fn settle(rows: &[TreeRow], docs: &Docs, part: usize, onto: Landing) -> Option<Option<usize>> {
    let parent = match onto {
        Landing::Onto(row) => Some(rows.get(row)?.part?),
        Landing::Seam(gap) => seam(rows, gap, docs),
    };

    match parent.filter(|anchor| docs.model.descends(*anchor, part)) {
        Some(_) => None,
        None => Some(parent),
    }
}

fn landing(state: StudioState, rows: &[TreeRow], cargo: Cargo, down: f32) -> Option<Landing> {
    if down < 0.0 || rows.is_empty() {
        return None;
    }

    let row = ((down / ROW_HEIGHT).floor() as usize).min(rows.len() - 1);
    let within = (down - row as f32 * ROW_HEIGHT) / ROW_HEIGHT;
    let Cargo::Part(part) = cargo else {
        return rehome(rows, row).map(|_| Landing::Onto(row));
    };
    let landing = match within {
        _ if (NEST_BAND..1.0 - NEST_BAND).contains(&within) => Landing::Onto(row),
        _ if within < NEST_BAND => Landing::Seam(row),
        _ => Landing::Seam(row + 1),
    };
    let held = state.docs.peek();

    settle(rows, held.as_ref()?, part, landing).map(|_| landing)
}

fn land(state: StudioState, platform: &Platform, rows: &[TreeRow], cargo: Cargo, onto: Landing) {
    let mut expanded = state.expanded;

    match cargo {
        Cargo::Part(part) => {
            let parent = {
                let held = state.docs.peek();
                let Some(docs) = held.as_ref() else {
                    return;
                };
                let Some(parent) = settle(rows, docs, part, onto) else {
                    return;
                };

                if docs.model.parent(part) == parent {
                    return;
                }

                parent
            };
            let moved = state.edit(platform, Tag::Parts, |docs| match docs.model.reparent(part, parent) {
                true => vec![docs.model_name.clone()],
                false => Vec::new(),
            });

            if !moved {
                return;
            }

            if let Some(parent) = parent {
                expanded.write().insert(parent);
            }

            state.select_part(Some(part));
        }
        Cargo::Track(track) => {
            let Landing::Onto(row) = onto else {
                return;
            };
            let Some(wanted) = rehome(rows, row).and_then(|part| i32::try_from(part).ok()) else {
                return;
            };
            let moved = state.edit(platform, Tag::Keys, |docs| {
                let Some((name, doc)) = animated(state, docs).and_then(|at| docs.anims.get_mut(at)) else {
                    return Vec::new();
                };

                match doc.edit(track) {
                    Some(held) if held.part != wanted => {
                        held.part = wanted;

                        vec![name.clone()]
                    }
                    _ => Vec::new(),
                }
            });

            if moved && let Ok(part) = usize::try_from(wanted) {
                expanded.write().insert(part);
            }
        }
    }
}

pub(super) fn add_part(state: StudioState, platform: &Platform, parent: Option<usize>) {
    let mut expanded = state.expanded;
    let mut added = None;

    state.edit(platform, Tag::Parts, |docs| {
        added = Some(docs.model.add_part(parent));

        vec![docs.model_name.clone()]
    });

    if let Some(parent) = parent {
        expanded.write().insert(parent);
    }

    if added.is_some() {
        state.select_part(added);
    }
}

fn drop_part(state: StudioState, platform: &Platform, part: usize) {
    let (mut expanded, mut chosen, mut track) = (state.expanded, state.part, state.track);
    let mut shifted: Option<Vec<Option<usize>>> = None;
    let anim = state.anim.peek().clone();
    let held = state
        .docs
        .peek()
        .as_ref()
        .and_then(|docs| docs.anim(anim.as_deref()).and_then(|at| docs.anims.get(at)).and_then(|(_, doc)| held_curve(doc, (*track.peek())?)));

    state.edit(platform, Tag::Bulk, |docs| {
        let Some(moved) = docs.model.remove_part(part) else {
            return Vec::new();
        };
        let mut touched = vec![docs.model_name.clone()];

        for (name, doc) in &mut docs.anims {
            if doc.retarget(&moved) {
                touched.push(name.clone());
            }
        }

        shifted = Some(moved);

        touched
    });

    let Some(moved) = shifted else {
        return;
    };
    let kept: HashSet<usize> = expanded.peek().iter().filter_map(|at| moved.get(*at).copied().flatten()).collect();
    let seated = chosen.peek().and_then(|at| moved.get(at).copied().flatten());
    let recovered = held.and_then(|held| {
        let landed = moved.get(usize::try_from(held.part).ok()?).copied().flatten()?;
        let wanted = Held { part: i32::try_from(landed).ok()?, ..held };
        let docs = state.docs.peek();

        docs.as_ref().and_then(|docs| docs.anim(anim.as_deref()).and_then(|at| docs.anims.get(at))).and_then(|(_, doc)| locate_curve(doc, &wanted))
    });
    expanded.set(kept);
    chosen.set(seated);
    track.set(recovered);
}

fn drop_channel(state: StudioState, platform: &Platform, track: usize) {
    let mut chosen = state.track;
    let anim = state.anim.peek().clone();
    let held = state
        .docs
        .peek()
        .as_ref()
        .and_then(|docs| docs.anim(anim.as_deref()).and_then(|at| docs.anims.get(at)).and_then(|(_, doc)| held_curve(doc, (*chosen.peek()).filter(|at| *at != track)?)));
    let dropped = state.edit(platform, Tag::Keys, |docs| {
        let Some((name, doc)) = docs.anim(anim.as_deref()).and_then(|at| docs.anims.get_mut(at)) else {
            return Vec::new();
        };

        doc.remove(track).map_or_else(Vec::new, |_| vec![name.clone()])
    });

    if !dropped {
        return;
    }

    let recovered = held.and_then(|held| {
        let docs = state.docs.peek();

        docs.as_ref().and_then(|docs| docs.anim(anim.as_deref()).and_then(|at| docs.anims.get(at))).and_then(|(_, doc)| locate_curve(doc, &held))
    });

    chosen.set(recovered);
}

fn add_channel(state: StudioState, platform: &Platform, part: usize, kind: i32) {
    let mut expanded = state.expanded;
    let anim = state.anim.peek().clone();
    let mut added = None;

    state.edit(platform, Tag::Keys, |docs| {
        let Docs { model, anims, .. } = docs;
        let Some((name, doc)) = anims.iter().position(|(held, _)| Some(&**held) == anim.as_deref()).and_then(|at| anims.get_mut(at)) else {
            return Vec::new();
        };
        let at = doc.tracks().len();

        doc.insert(at, authoring::blank_curve(part, kind, Some(model.model())));
        added = Some(at);

        vec![name.clone()]
    });

    if let Some(at) = added {
        expanded.write().insert(part);
        state.select_track(at);
    }
}

fn locate(state: StudioState, viewer: &mut ViewerState, part: usize) {
    state.spotlight(part);

    let anchor = state.staged.posed.peek().iter().find(|posed| posed.part == part).map(|posed| posed.origin);

    if let Some(anchor) = anchor {
        viewer.center(anchor);
    }
}

fn drop_picked(state: StudioState, platform: &Platform) {
    match *state.focus.peek() {
        Focus::Part => {
            if let Some(part) = *state.part.peek() {
                drop_part(state, platform, part);
            }
        }
        Focus::Curve => {
            if let Some(track) = *state.track.peek() {
                drop_channel(state, platform, track);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Subject {
    Part(usize),
    Fields,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Summon {
    pub(super) at: (f64, f64),
    pub(super) subject: Subject,
}

#[derive(Clone, Copy, PartialEq)]
enum Verb {
    Locate(usize),
    AddPart(usize),
    AddChannel(usize, i32),
    DropChannel(usize),
    DropPart(usize),
    AddOffset,
    DropOffset(usize),
}

#[derive(Clone, PartialEq)]
struct Item {
    label: String,
    verb: Option<Verb>,
    notice: Option<&'static str>,
    confirm: bool,
    terse: bool,
    nested: Vec<Item>,
}

impl Item {
    fn new(label: String, verb: Verb) -> Self {
        Self { label, verb: Some(verb), notice: None, confirm: false, terse: false, nested: Vec::new() }
    }

    fn disabled(label: String, notice: &'static str) -> Self {
        Self { label, verb: None, notice: Some(notice), confirm: false, terse: false, nested: Vec::new() }
    }

    fn list(label: String, nested: Vec<Item>) -> Self {
        Self { label, verb: None, notice: None, confirm: false, terse: false, nested }
    }

    fn confirming(mut self) -> Self {
        self.confirm = true;

        self
    }

    fn confirming_terse(mut self) -> Self {
        self.confirm = true;
        self.terse = true;

        self
    }
}

fn offsets(docs: &Docs) -> Vec<Item> {
    let rows = docs.model.offsets();
    let label = format!("New offset at \"Row {rows}\"");
    let adding = match docs.model.alignable() {
        true => Item::new(label, Verb::AddOffset),
        false => Item::disabled(label, UNALIGNED_NOTICE),
    };
    let dropping = match rows {
        0 => Item::disabled("No offsets".to_owned(), NO_OFFSET_NOTICE),
        1 => Item::new("Remove \"Row 0\"".to_owned(), Verb::DropOffset(0)).confirming(),
        rows => Item::list("Remove offset".to_owned(), (0..rows).map(|row| Item::new(format!("Row {row}"), Verb::DropOffset(row)).confirming_terse()).collect()),
    };

    vec![adding, dropping]
}

fn channels(state: StudioState, docs: &Docs, part: usize) -> Vec<Item> {
    let subject = format!("Part {part}");
    let doc = docs.anim((state.anim)().as_deref()).and_then(|at| docs.anims.get(at)).map(|(_, doc)| doc);
    let wanted = i32::try_from(part).ok();
    let held: Vec<(i32, usize)> = doc.map_or_else(Vec::new, |doc| doc.tracks().iter().enumerate().filter(|(_, track)| Some(track.part) == wanted).map(|(at, track)| (track.kind, at)).collect());
    let absent: Vec<(i32, String)> = authoring::kinds().into_iter().filter(|kind| !held.iter().any(|(known, _)| known == kind)).map(|kind| (kind, authoring::kind_label(kind).to_owned())).collect();
    let adding = match (doc.is_some(), absent.as_slice()) {
        (false, _) => Item::disabled(format!("Add channel to \"{subject}\""), NO_MOTION_NOTICE),
        (_, []) => Item::disabled(format!("Add channel to \"{subject}\""), EVERY_CHANNEL_NOTICE),
        (_, [(kind, label)]) => Item::new(format!("Add \"{label}\" to \"{subject}\""), Verb::AddChannel(part, *kind)),
        _ => Item::list(format!("Add channel to \"{subject}\""), absent.into_iter().map(|(kind, label)| Item::new(label, Verb::AddChannel(part, kind))).collect()),
    };
    let dropping = match held.as_slice() {
        [] => Item::disabled(format!("Remove channel from \"{subject}\""), NO_CHANNEL_NOTICE),
        [(kind, track)] => Item::new(format!("Remove \"{}\" from \"{subject}\"", authoring::kind_label(*kind)), Verb::DropChannel(*track)).confirming(),
        _ => Item::list(
            format!("Remove channel from \"{subject}\""),
            held.iter().map(|(kind, track)| Item::new(authoring::kind_label(*kind).to_owned(), Verb::DropChannel(*track)).confirming_terse()).collect(),
        ),
    };
    let locatable = state.staged.posed.peek().iter().any(|posed| posed.part == part);
    let finding = match locatable {
        true => Item::new(format!("Find \"{subject}\""), Verb::Locate(part)),
        false => Item::disabled(format!("Find \"{subject}\""), NOT_DRAWN_NOTICE),
    };

    vec![finding, Item::new(format!("New part in \"{subject}\""), Verb::AddPart(part)), adding, dropping, Item::new(format!("Delete \"{subject}\""), Verb::DropPart(part)).confirming()]
}

fn run(state: StudioState, platform: &Platform, viewer: &mut ViewerState, verb: Verb) {
    match verb {
        Verb::Locate(part) => locate(state, viewer, part),
        Verb::AddPart(parent) => add_part(state, platform, Some(parent)),
        Verb::AddChannel(part, kind) => add_channel(state, platform, part, kind),
        Verb::DropChannel(track) => drop_channel(state, platform, track),
        Verb::DropPart(part) => drop_part(state, platform, part),
        Verb::AddOffset => {
            state.edit(platform, Tag::Parts, |docs| match docs.model.add_offset() {
                Some(_) => vec![docs.model_name.clone()],
                None => Vec::new(),
            });
        }
        Verb::DropOffset(row) => {
            state.edit(platform, Tag::Parts, |docs| match docs.model.remove_offset(row) {
                true => vec![docs.model_name.clone()],
                false => Vec::new(),
            });
        }
    }
}

#[component]
pub(super) fn Menu() -> Element {
    let platform = use_context::<Platform>();
    let state = state();
    let mut viewer = animation::viewer();
    let mut summoned = state.menu;
    let mut opened: Signal<Option<usize>> = use_signal(|| None);
    let mut bounds: Signal<Option<(f64, f64)>> = use_signal(|| None);
    let mut extent: Signal<Option<(f64, f64)>> = use_signal(|| None);
    let held = state.docs.read();
    let (Some(summon), Some(docs)) = (summoned(), held.as_ref()) else {
        return rsx! {};
    };
    let (left, top) = match (bounds(), extent()) {
        (Some((wide, tall)), Some((across, down))) => (summon.at.0.min(wide - across).max(0.0), summon.at.1.min(tall - down).max(0.0)),
        _ => summon.at,
    };
    let items = match summon.subject {
        Subject::Part(part) => channels(state, docs, part),
        Subject::Fields => offsets(docs),
    };
    let press = move |item: &Item, slot: usize| {
        let Some(verb) = item.verb else {
            return;
        };

        if item.confirm && !state.confirmed(&platform, Armed::Item(slot)) {
            return;
        }

        run(state, &platform, &mut viewer, verb);
        summoned.set(None);
        opened.set(None);
        extent.set(None);
    };
    let label = |item: &Item, slot: usize| match (state.armed_for(Armed::Item(slot)), item.terse) {
        (true, true) => CONFIRM_SHORT_LABEL.to_owned(),
        (true, false) => CONFIRM_LABEL.to_owned(),
        (false, _) => item.label.clone(),
    };

    rsx! {
        div {
            class: "studio-menu-scrim",
            onmounted: move |event| {
                spawn(async move {
                    if let Ok(rect) = event.get_client_rect().await {
                        bounds.set(Some((rect.width(), rect.height())));
                    }
                });
            },
            onpointerdown: move |_| {
                summoned.set(None);
                opened.set(None);
                extent.set(None);
            },
            oncontextmenu: move |event| event.prevent_default(),
        }
        div {
            class: "studio-menu",
            style: "left: {left}px; top: {top}px;",
            onmounted: move |event| {
                spawn(async move {
                    if let Ok(rect) = event.get_client_rect().await {
                        extent.set(Some((rect.width(), rect.height())));
                    }
                });
            },
            for (at, item) in items.iter().enumerate() {
                {
                    let (held, mut press) = (item.clone(), press.clone());
                    let slot = at * 100;
                    let nested = !item.nested.is_empty();
                    let class = match (item.verb.is_some() || nested, state.armed_for(Armed::Item(slot))) {
                        (false, _) => "studio-menu-item disabled",
                        (true, true) => "studio-menu-item armed",
                        (true, false) => "studio-menu-item",
                    };

                    let noted = item.notice.filter(|words| !words.is_empty());
                    let row = rsx! {
                        div {
                            class: "{class}",
                            onpointerenter: move |_| opened.set(nested.then_some(at)),
                            onclick: move |_| press(&held, slot),
                            span { class: "studio-menu-label", "{label(item, slot)}" }
                            if nested {
                                span { class: "studio-menu-arrow", "{ARROW}" }
                            }
                            if nested && opened() == Some(at) {
                                div { class: "studio-menu nested",
                                    for (inner, entry) in item.nested.iter().enumerate() {
                                        {
                                            let (held, mut press) = (entry.clone(), press.clone());
                                            let slot = at * 100 + inner + 1;

                                            rsx! {
                                                div {
                                                    key: "{inner}",
                                                    class: if state.armed_for(Armed::Item(slot)) { "studio-menu-item armed" } else { "studio-menu-item" },
                                                    onclick: move |event| {
                                                        event.stop_propagation();
                                                        press(&held, slot);
                                                    },
                                                    span { class: "studio-menu-label", "{label(entry, slot)}" }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    };

                    rsx! {
                        div { key: "{at}", class: "studio-menu-seat",
                            match noted {
                                Some(words) => rsx! { Tip { text: words.to_owned(), hover: true, {row} } },
                                None => row,
                            }
                        }
                    }
                }
            }
        }
    }
}

fn guides(row: &TreeRow) -> Vec<(f32, f32, f32, f32)> {
    let mut lines = Vec::new();

    if row.depth == 0 {
        return lines;
    }

    let ink = TRIANGLE_MIDDLE * MARKER_SIZE;
    let stem = |level: u16| (ROW_PADDING + INDENT * f32::from(level) + ink - LINE * 0.5).round();
    let middle = (ROW_HEIGHT * 0.5 - LINE * 0.5).round();

    for level in 0..(row.depth - 1).min(LEVELS) {
        if row.guide.trunks & 1 << level != 0 {
            lines.push((stem(level), 0.0, LINE, ROW_HEIGHT));
        }
    }

    let elbow = stem(row.depth - 1);
    let fall = (TRIANGLE_REACH + TRIANGLE_GAP) * MARKER_SIZE - LINE;
    let rise = if row.guide.first { (ROW_HEIGHT * 0.5 - fall).max(0.0) } else { 0.0 };
    let foot = if row.guide.last { middle + LINE } else { ROW_HEIGHT };
    let tip = match row.mark {
        "" => MARKER_WIDTH - TRIANGLE_GAP * MARKER_SIZE,
        FOLDER_OPEN => (TRIANGLE_LEAD + TRIANGLE_REACH * 0.5 - TRIANGLE_GAP) * MARKER_SIZE,
        _ => (TRIANGLE_LEAD - TRIANGLE_GAP) * MARKER_SIZE,
    };
    let close = ROW_PADDING + INDENT * f32::from(row.depth) + tip;

    lines.push((elbow, -rise, LINE, foot + rise));
    lines.push((elbow, middle, (close - elbow).max(0.0), LINE));

    lines
}

#[component]
pub(super) fn Tree(blame: ReadSignal<Blame>) -> Element {
    let platform = use_context::<Platform>();
    let state = state();
    let mut drag = use_signal(Drag::default);
    let mut scroll = use_signal(|| 0.0f32);
    let mut summoned = state.menu;
    let rows = use_memo(move || rows_of(state, &blame.read()));
    let by_part = (state.focus)() == Focus::Part;
    let picked = match by_part {
        true => (state.part)(),
        false => (state.track)(),
    };
    let (carried, onto) = match drag() {
        Drag::Moving { cargo, onto, .. } => (Some(cargo), onto),
        _ => (None, None),
    };
    let ghost = match drag() {
        Drag::Moving { cargo, at, .. } => rows.read().iter().find(|row| row.cargo() == Some(cargo)).map(|row| (row.label.clone(), at)),
        _ => None,
    };
    let last = rows.read().len().saturating_sub(1);
    let capturer = platform.clone();
    let lander = platform.clone();
    let deleter = platform.clone();
    let mut reveal = state.reveal;
    let mut frame: Signal<Option<MountedEvent>> = use_signal(|| None);
    let mut window = use_signal(|| ROW_HEIGHT * MIN_TREE_ROWS);

    use_effect(move || {
        let Some(part) = reveal() else {
            return;
        };

        reveal.set(None);

        let Some(row) = rows.peek().iter().position(|row| row.part == Some(part) && row.track.is_none()) else {
            return;
        };
        let seat = row as f32 * ROW_HEIGHT;
        let room = window.peek().max(ROW_HEIGHT * MIN_TREE_ROWS);

        if seat >= *scroll.peek() && seat + ROW_HEIGHT <= *scroll.peek() + room {
            return;
        }

        let Some(mounted) = frame.peek().clone() else {
            return;
        };
        let wanted = f64::from((seat - room / 2.0).max(0.0));

        spawn(async move {
            if let Err(err) = mounted.scroll(PixelsVector2D::new(0.0, wanted), ScrollBehavior::Instant).await {
                warn!("The part tree could not be scrolled to the chosen part: {err}");
            }
        });
    });

    rsx! {
        div {
            id: "{TREE_ID}",
            class: if carried.is_some() { "studio-tree console scroll carrying" } else { "studio-tree console scroll" },
            tabindex: "-1",
            onkeydown: move |event| {
                if event.key() == Key::Delete {
                    drop_picked(state, &deleter);
                }
            },
            onmounted: move |event| frame.set(Some(event)),
            onresize: move |event| {
                if let Ok(size) = event.data().get_content_box_size() {
                    window.set(size.height as f32);
                }
            },
            onscroll: move |event| scroll.set(event.data().scroll_top() as f32),
            onpointermove: move |event| {
                let held = *drag.peek();
                let now = lander.host().now();
                let cargo = match held {
                    Drag::Moving { cargo, .. } => Some(cargo),
                    Drag::Pressed { cargo: Some(cargo), since, .. } if now - since >= DRAG_MS => Some(cargo),
                    _ => None,
                };
                let Some(cargo) = cargo else {
                    return;
                };
                let (inside, client) = (event.data().element_coordinates(), event.data().client_coordinates());
                let down = inside.y as f32 + *scroll.peek();

                drag.set(Drag::Moving { cargo, at: (client.x as f32, client.y as f32), onto: landing(state, &rows.peek(), cargo, down) });
            },
            onpointerup: move |_| {
                let settled = std::mem::take(&mut *drag.write());

                match settled {
                    Drag::Pressed { row, .. } => select(state, &rows.peek(), row),
                    Drag::Moving { cargo, onto: Some(onto), .. } => land(state, &platform, &rows.peek(), cargo, onto),
                    _ => {}
                }
            },
            onpointercancel: move |_| drag.set(Drag::Idle),
            onlostpointercapture: move |_| {
                if matches!(*drag.peek(), Drag::Moving { .. }) {
                    drag.set(Drag::Idle);
                }
            },
            div { class: "studio-tree-rows",
                for (index, row) in rows.read().iter().enumerate() {
                    {
                        let held = if by_part { row.part } else { row.track };
                        let selected = held.is_some() && held == picked;
                        let cargo = row.cargo();
                        let mark = onto.and_then(|onto| onto.mark(index, last));
                        let menu = row.owner.or_else(|| {
                            let docs = state.docs.peek();
                            let doc = docs.as_ref().and_then(|docs| animated(state, docs).and_then(|at| docs.anims.get(at)))?;

                            usize::try_from(doc.1.track(row.track?)?.part).ok()
                        });
                        let class = format!(
                            "studio-row{}{}{}{}{}",
                            if selected { " chosen" } else { "" },
                            if carried.is_some() && cargo == carried { " carried" } else { "" },
                            match row.alarm {
                                Some(Alarm::Faulted) => " faulted",
                                Some(Alarm::Tainted) => " tainted",
                                None => "",
                            },
                            match mark {
                                Some(Mark::Nest) => " nest",
                                Some(Mark::Above) => " above",
                                Some(Mark::Below) => " below",
                                None => "",
                            },
                            if row.warn { " warn" } else { "" },
                        );
                        let inset = ROW_PADDING + INDENT * f32::from(row.depth);
                        let grabber = capturer.clone();

                        rsx! {
                            div {
                                key: "{index}",
                                class: "{class}",
                                onpointerdown: move |event| {
                                    if event.data().trigger_button() != Some(MouseButton::Primary) {
                                        return;
                                    }

                                    grabber.host().capture_pointer(TREE_ID, event.data().pointer_id());
                                    drag.set(Drag::Pressed { row: index, cargo, since: grabber.host().now() });
                                },
                                oncontextmenu: move |event| {
                                    event.prevent_default();
                                    event.stop_propagation();

                                    if let Some(part) = menu {
                                        let at = event.data().client_coordinates();

                                        summoned.set(Some(Summon { at: (at.x, at.y), subject: Subject::Part(part) }));
                                    }
                                },
                                for (at, (x, y, wide, tall)) in guides(row).into_iter().enumerate() {
                                    span { key: "{at}", class: "studio-guide", style: "left: {x}px; top: {y}px; width: {wide}px; height: {tall}px;" }
                                }
                                span { class: "studio-row-body", style: "padding-left: {inset}px;",
                                    span { class: if row.mark == FOLDER_OPEN { "studio-marker symbols open" } else { "studio-marker symbols" }, "{row.mark}" }
                                    span { class: "studio-row-label", "{row.label}" }
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some((label, at)) = ghost {
            div { class: "studio-ghost", style: "left: {at.0}px; top: {at.1}px;", "{label}" }
        }
    }
}

#[cfg(test)]
mod tests {
    use codex::graphics::rig::ModelPart;

    use super::*;

    const SAMPLE: &str = "[modelanim:animation]\n1\n2\n0,11,-1,0,0,\n1\n0,0,0,0\n1,4,-1,0,0,\n1\n0,0,0,0\n";

    fn model(parents: &[i32]) -> Model {
        Model { parts: parents.iter().map(|parent| ModelPart { parent: *parent, ..ModelPart::default() }).collect(), ..Model::default() }
    }

    fn doc() -> Maanim {
        Maanim::parse(SAMPLE.as_bytes()).expect("the sample parses")
    }

    // part 0 is the root and part 1 hangs off it, each driven by one channel
    #[test]
    fn a_part_owns_its_channels_and_its_children_sit_beside_them() {
        let listed = listing(Some(&doc()), Some(&model(&[-1, 0])), &HashSet::from([0, 1]), false, &Blame::default());
        let shape: Vec<(u16, bool)> = listed.iter().map(|row| (row.depth, row.track.is_some())).collect();

        assert_eq!(shape, vec![(0, false), (1, true), (1, false), (2, true)]);
    }

    #[test]
    fn a_tree_starts_fully_collapsed() {
        let listed = listing(Some(&doc()), Some(&model(&[-1, 0])), &HashSet::new(), false, &Blame::default());

        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].mark, FOLDER_SHUT);
    }

    // the file is not bound checked, so two parts pointing at each other must stay listed
    #[test]
    fn a_parent_cycle_still_lists_every_part() {
        let listed = walk(&lineage(&model(&[-1, 2, 1])), 3, &HashSet::from([0, 1, 2]));

        assert_eq!(listed.len(), 3);
    }

    #[test]
    fn a_seam_between_a_parent_and_its_first_child_lands_inside_the_parent() {
        let rows = listing(None, Some(&model(&[-1, 0, 0])), &HashSet::from([0]), false, &Blame::default());

        assert_eq!(Landing::Seam(1).mark(1, 2), Some(Mark::Above));
        assert_eq!(Landing::Seam(3).mark(2, 2), Some(Mark::Below));
        assert_eq!(rehome(&rows, 1), Some(1));
    }
}
