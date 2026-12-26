use std::sync::Arc;

use dioxus::prelude::*;

use codex::graphics::rig::{Animation, Rig};
use codex::graphics::tools::joint::{self, Joint};
use foundry::domains::settings::{Scope, Settings as GameSettings};
use foundry::systems::animation::authoring::{self, Maanim};
use foundry::systems::animation::posing::{self, Gizmo, Probe, Spot};

use crate::platform::Platform;
use crate::systems::animation::gizmo::{Grip, Posed, Sweep, Turn};
use crate::systems::animation::ViewerState;

use super::{StudioState, Tag, PINNED_NOTICE};

const X_FIELD: usize = 4;
const Y_FIELD: usize = 5;
const PIVOT_X_FIELD: usize = 6;
const PIVOT_Y_FIELD: usize = 7;
const SCALE_X_FIELD: usize = 8;
const SCALE_Y_FIELD: usize = 9;
const ANGLE_FIELD: usize = 10;
const OPACITY_FIELD: usize = 11;
const X_KIND: i32 = 4;
const Y_KIND: i32 = 5;
const PIVOT_X_KIND: i32 = 6;
const PIVOT_Y_KIND: i32 = 7;
const SCALE_X_KIND: i32 = 9;
const SCALE_Y_KIND: i32 = 10;
const ANGLE_KIND: i32 = 11;
const OPACITY_KIND: i32 = 12;
const TURN_PROBE: i32 = 8;
const ROOT_MOVE_NOTICE: &str = "The root ignores its model X and Y\nSwitch the Gizmo to Channel to move it";
const ROOT_PIVOT_NOTICE: &str = "The root ignores its model X and Y\nSwitch the Gizmo to Channel to move its pivot";

type Step = (usize, i32, f32);
type Moved = (usize, Vec<(usize, i32, i32)>);

#[derive(Clone)]
pub(super) struct Slide {
    part: usize,
    hand: Gizmo,
    travel: (f32, f32),
    carry: [(f32, f32); 2],
    shift: [(f32, f32); 2],
    rest: [i32; 4],
    children: Vec<Tether>,
}

#[derive(Clone)]
struct Tether {
    part: usize,
    reach: [(f32, f32); 2],
    rest: [i32; 2],
}

impl Slide {
    fn targets(&self) -> Option<Vec<Moved>> {
        let pivot = posing::split(self.shift, (-self.travel.0, -self.travel.1))?;
        let pivot = (pivot.0.round(), pivot.1.round());
        let strayed = weigh(self.shift, pivot);
        let carried = posing::split(self.carry, (-strayed.0, -strayed.1))?;
        let carried = (carried.0.round(), carried.1.round());
        let joint = weigh(self.carry, carried);
        let [x, y, pivot_x, pivot_y] = self.rest;
        let mut moved = vec![(
            self.part,
            vec![(X_FIELD, X_KIND, nudged(x, carried.0)), (Y_FIELD, Y_KIND, nudged(y, carried.1)), (PIVOT_X_FIELD, PIVOT_X_KIND, nudged(pivot_x, pivot.0)), (PIVOT_Y_FIELD, PIVOT_Y_KIND, nudged(pivot_y, pivot.1))],
        )];

        for tether in &self.children {
            let Some((across, down)) = posing::split(tether.reach, (-joint.0, -joint.1)) else {
                continue;
            };
            let [x, y] = tether.rest;

            moved.push((tether.part, vec![(X_FIELD, X_KIND, nudged(x, across.round())), (Y_FIELD, Y_KIND, nudged(y, down.round()))]));
        }

        Some(moved)
    }
}

fn weigh(reach: [(f32, f32); 2], by: (f32, f32)) -> (f32, f32) {
    (reach[0].0 * by.0 + reach[1].0 * by.1, reach[0].1 * by.0 + reach[1].1 * by.1)
}

fn nudged(rest: i32, by: f32) -> i32 {
    rest.saturating_add(by as i32)
}

fn drawn_within(part: usize, joints: &[Joint], drawn: &[usize]) -> Option<usize> {
    let mut frontier = vec![part];

    for _ in 0..=joints.len() {
        if let Some(found) = frontier.iter().find(|at| drawn.contains(at)) {
            return Some(*found);
        }

        frontier = joints.iter().filter(|joint| joint.parent.is_some_and(|parent| frontier.contains(&parent))).map(|joint| joint.part).collect();

        if frontier.is_empty() {
            return None;
        }
    }

    None
}

fn lessen(pulled: (f32, f32), held: (f32, f32)) -> (f32, f32) {
    (pulled.0 - held.0, pulled.1 - held.1)
}

struct Hand<'a> {
    state: StudioState,
    platform: &'a Platform,
    hand: Gizmo,
    rig: Arc<Rig>,
    anim: Option<Arc<Animation>>,
    doc: Option<Maanim>,
    frame: i32,
    row: Option<usize>,
    zoom: f32,
    placed: Vec<Posed>,
    posed: Vec<Posed>,
}

impl Hand<'_> {
    fn rooted(&self, part: usize) -> bool {
        self.rig.model.parts.get(part).is_some_and(|held| usize::try_from(held.parent).is_err())
    }

    fn pinned(&self, part: usize) -> bool {
        self.row.and_then(|row| self.rig.model.alignment.get(row)).is_some_and(|align| usize::try_from(align.part).is_ok_and(|named| named == part))
    }

    fn worldly(&self, travel: (f32, f32)) -> Option<(f32, f32)> {
        (self.zoom.abs() > f32::EPSILON).then(|| (travel.0 / self.zoom, travel.1 / self.zoom))
    }

    fn probe(&self, part: usize, seen: usize) -> Probe {
        let held = Probe::new(Arc::clone(&self.rig), self.anim.clone(), self.frame, self.row, part).watching(seen);

        match self.placed.iter().find(|posed| posed.part == seen) {
            Some(posed) => held.seeded(posed.quad),
            None => held,
        }
    }

    fn held(&self, part: usize, field: usize, kind: i32) -> Option<i32> {
        let rest = || Some(authoring::neutral_value(kind, part, Some(&self.rig.model)));

        match self.hand {
            Gizmo::Model => {
                let held = self.state.docs.peek();

                held.as_ref()?.model.field(part, field).or_else(rest)
            }
            Gizmo::Channel => self.doc.as_ref()?.posed(part, kind, self.frame).or_else(rest),
        }
    }

    fn reach(&self, part: usize, seen: usize, fields: (usize, usize), kinds: (i32, i32), spots: &[Spot]) -> Option<Vec<[(f32, f32); 2]>> {
        let mut probe = self.probe(part, seen);

        match self.hand {
            Gizmo::Model => probe.rest_reach(fields, spots),
            Gizmo::Channel => {
                let held = (self.held(part, fields.0, kinds.0)?, self.held(part, fields.1, kinds.1)?);

                probe.channel_reach(self.doc.as_ref()?, kinds, held, spots)
            }
        }
    }

    fn pivot_reach(&self, part: usize) -> Option<[(f32, f32); 2]> {
        self.reach(part, part, (X_FIELD, Y_FIELD), (X_KIND, Y_KIND), &[Spot::Pivot])?.first().copied()
    }

    fn corner_reach(&self, part: usize, seen: usize, fields: (usize, usize), kinds: (i32, i32)) -> Option<[(f32, f32); 2]> {
        self.reach(part, seen, fields, kinds, &[Spot::Corner(0)])?.first().copied()
    }

    fn carry(&self, field: usize, step: f32) -> i32 {
        let mut drift = self.state.drift;
        let carried = drift.peek().iter().find(|(at, _)| *at == field).map_or(0.0, |(_, held)| *held);
        let wanted = step + carried;
        let taken = wanted.round();
        let mut held = drift.write();

        match held.iter_mut().find(|(at, _)| *at == field) {
            Some(slot) => slot.1 = wanted - taken,
            None => held.push((field, wanted - taken)),
        }

        taken as i32
    }

    fn apply(&self, part: usize, steps: &[Step]) {
        let moved: Vec<(usize, i32, i32)> = steps
            .iter()
            .filter(|(_, _, step)| step.is_finite() && *step != 0.0)
            .filter_map(|(field, kind, step)| {
                let taken = self.carry(*field, *step);
                let held = self.held(part, *field, *kind)?;

                (taken != 0).then(|| (*field, *kind, held.saturating_add(taken)))
            })
            .collect();

        self.commit(part, &[(part, moved)]);
    }

    fn commit(&self, lead: usize, moved: &[Moved]) {
        if moved.iter().all(|(_, fields)| fields.is_empty()) {
            return;
        }

        let tag = Tag::Gizmo(lead, self.hand);
        let frame = self.frame;

        match self.hand {
            Gizmo::Model => {
                self.state.edit(self.platform, tag, |docs| {
                    let cuts = docs.sheet.cuts.len();
                    let mut changed = false;

                    for (part, fields) in moved {
                        for (field, _, value) in fields {
                            let bounded = authoring::bound(docs.model.model(), cuts, *field, *value);

                            changed |= docs.model.set_field(*part, *field, bounded);
                        }
                    }

                    match changed {
                        true => vec![docs.model_name.clone()],
                        false => Vec::new(),
                    }
                });
            }
            Gizmo::Channel => {
                let anim = self.state.anim.peek().clone();
                let mut track = self.state.track;

                self.state.edit(self.platform, tag, |docs| {
                    let super::Docs { model, anims, .. } = docs;
                    let Some((name, doc)) = anims.iter().position(|(held, _)| Some(&**held) == anim.as_deref()).and_then(|at| anims.get_mut(at)) else {
                        return Vec::new();
                    };
                    let fresh = moved.iter().any(|(part, fields)| {
                        let wanted = i32::try_from(*part).ok();

                        fields.iter().any(|(_, kind, _)| wanted.and_then(|at| doc.effective(at, *kind)).is_none())
                    });
                    let seeded = fresh.then(|| model.model().clone());
                    let mut changed = false;

                    for (part, fields) in moved {
                        for (_, kind, value) in fields {
                            changed |= doc.pose(*part, *kind, frame, *value, seeded.as_ref());
                        }
                    }

                    if track.peek().is_some_and(|at| at >= doc.tracks().len()) {
                        track.set(None);
                    }

                    match changed {
                        true => vec![name.clone()],
                        false => Vec::new(),
                    }
                });
            }
        }
    }

    fn shove(&self, part: usize, travel: (f32, f32)) {
        if self.hand == Gizmo::Model && self.rooted(part) {
            return self.state.raise(self.platform, ROOT_MOVE_NOTICE.to_owned());
        }

        if self.hand == Gizmo::Channel && self.pinned(part) {
            return self.state.raise(self.platform, PINNED_NOTICE.to_owned());
        }

        let split = self.worldly(travel).zip(self.pivot_reach(part)).and_then(|(travel, reach)| posing::split(reach, travel));

        if let Some((across, down)) = split {
            self.apply(part, &[(X_FIELD, X_KIND, across), (Y_FIELD, Y_KIND, down)]);
        }
    }

    fn tether(&self, child: usize, joints: &[Joint], drawn: &[usize]) -> Option<Tether> {
        if self.hand == Gizmo::Channel && self.pinned(child) {
            return None;
        }

        let seen = drawn_within(child, joints, drawn)?;
        let reach = self.corner_reach(child, seen, (X_FIELD, Y_FIELD), (X_KIND, Y_KIND))?;
        let rest = [self.held(child, X_FIELD, X_KIND)?, self.held(child, Y_FIELD, Y_KIND)?];

        Some(Tether { part: child, reach, rest })
    }

    fn brace(&self, part: usize) -> Option<Slide> {
        let carry = self.pivot_reach(part)?;
        let shift = self.corner_reach(part, part, (PIVOT_X_FIELD, PIVOT_Y_FIELD), (PIVOT_X_KIND, PIVOT_Y_KIND))?;
        let rest = [self.held(part, X_FIELD, X_KIND)?, self.held(part, Y_FIELD, Y_KIND)?, self.held(part, PIVOT_X_FIELD, PIVOT_X_KIND)?, self.held(part, PIVOT_Y_FIELD, PIVOT_Y_KIND)?];
        let joints = joint::resolve(&self.rig, self.anim.as_deref(), self.frame, self.row);
        let drawn: Vec<usize> = self.posed.iter().map(|posed| posed.part).collect();
        let children = joints.iter().filter(|joint| joint.parent == Some(part)).filter_map(|joint| self.tether(joint.part, &joints, &drawn)).collect();

        Some(Slide { part, hand: self.hand, travel: (0.0, 0.0), carry, shift, rest, children })
    }

    fn slide(&self, part: usize, travel: (f32, f32)) {
        if self.hand == Gizmo::Model && self.rooted(part) {
            return self.state.raise(self.platform, ROOT_PIVOT_NOTICE.to_owned());
        }

        if self.hand == Gizmo::Channel && self.pinned(part) {
            return self.state.raise(self.platform, PINNED_NOTICE.to_owned());
        }

        let Some(travel) = self.worldly(travel) else {
            return;
        };
        let mut sliding = self.state.sliding;

        if !sliding.peek().as_ref().is_some_and(|held| held.part == part && held.hand == self.hand) {
            sliding.set(self.brace(part));
        }

        let targets = {
            let mut held = sliding.write();
            let Some(slide) = held.as_mut() else {
                return;
            };

            slide.travel = (slide.travel.0 + travel.0, slide.travel.1 + travel.1);
            slide.targets()
        };
        let Some(targets) = targets else {
            return;
        };
        let moved: Vec<Moved> = targets
            .into_iter()
            .map(|(at, fields)| (at, fields.into_iter().filter(|(field, kind, value)| self.held(at, *field, *kind) != Some(*value)).collect()))
            .filter(|(_, fields): &Moved| !fields.is_empty())
            .collect();

        self.commit(part, &moved);
    }

    fn stretch(&self, part: usize, sweep: Sweep) {
        let Grip::Scale { across, down } = sweep.grip else {
            return;
        };
        let (Some(travel), Some((grabbed, anchor))) = (self.worldly(sweep.travel), sweep.grip.corners()) else {
            return;
        };
        let spots = [Spot::Corner(grabbed), Spot::Corner(anchor)];
        let Some(levers) = self.reach(part, part, (SCALE_X_FIELD, SCALE_Y_FIELD), (SCALE_X_KIND, SCALE_Y_KIND), &spots) else {
            return;
        };
        let (Some(pulled), Some(held)) = (levers.first(), levers.get(1)) else {
            return;
        };
        let apart = [lessen(pulled[0], held[0]), lessen(pulled[1], held[1])];
        let grown = match (across != 0, down != 0) {
            (true, true) => posing::split(apart, travel),
            (true, false) => posing::along(apart[0], travel).map(|step| (step, 0.0)),
            (false, true) => posing::along(apart[1], travel).map(|step| (0.0, step)),
            (false, false) => None,
        };
        let Some((widen, heighten)) = grown else {
            return;
        };
        let strayed = (-(held[0].0 * widen + held[1].0 * heighten), -(held[0].1 * widen + held[1].1 * heighten));
        let settled = self.pivot_reach(part).and_then(|reach| posing::split(reach, strayed)).unwrap_or((0.0, 0.0));

        self.apply(part, &[(SCALE_X_FIELD, SCALE_X_KIND, widen), (SCALE_Y_FIELD, SCALE_Y_KIND, heighten), (X_FIELD, X_KIND, settled.0), (Y_FIELD, Y_KIND, settled.1)]);
    }

    fn spin(&self, part: usize, spun: f32) {
        let unit = self.rig.model.angle_unit.max(1) as f32;
        let step = spun / std::f32::consts::TAU * unit * *self.state.winding.peek();

        self.apply(part, &[(ANGLE_FIELD, ANGLE_KIND, step)]);
    }

    fn wound(&self, part: usize) -> Option<f32> {
        let spots = [Spot::Corner(0), Spot::Corner(3)];
        let mut probe = self.probe(part, part);
        let swept = match self.hand {
            Gizmo::Model => probe.rest_sweep(ANGLE_FIELD, TURN_PROBE, &spots),
            Gizmo::Channel => probe.channel_sweep(self.doc.as_ref()?, ANGLE_KIND, self.held(part, ANGLE_FIELD, ANGLE_KIND)?, TURN_PROBE, &spots),
        }?;
        let found = self.posed.iter().find(|entry| entry.part == part)?;
        let seat = |at: usize| (found.quad[at * 2], found.quad[at * 2 + 1]);
        let turning = [0, 3]
            .into_iter()
            .zip(swept)
            .map(|(corner, reach)| {
                let arm = (seat(corner).0 - found.origin.0, seat(corner).1 - found.origin.1);

                arm.0 * reach.1 - arm.1 * reach.0
            })
            .max_by(|turn, other| turn.abs().total_cmp(&other.abs()))?;

        (turning.abs() > f32::EPSILON).then(|| turning.signum())
    }

    fn haul(&self, part: usize, sweep: Sweep) {
        match sweep.grip {
            Grip::Move => self.shove(part, sweep.travel),
            Grip::Scale { .. } => self.stretch(part, sweep),
            Grip::Rotate => self.spin(part, sweep.spun),
            Grip::Pivot => self.slide(part, sweep.travel),
        }
    }
}

fn hand<'a>(state: StudioState, platform: &'a Platform, settings: Signal<GameSettings>, viewer: &ViewerState) -> Option<Hand<'a>> {
    let rig = state.staged.rig.peek().clone()?;
    let studio = settings.peek().studio.clone();
    let doc = {
        let held = state.docs.peek();

        held.as_ref().and_then(|docs| docs.anim(state.anim.peek().as_deref()).and_then(|at| docs.anims.get(at))).map(|(_, doc)| doc.clone())
    };
    let hand = match doc.is_some() {
        true => studio.gizmo,
        false => Gizmo::Model,
    };
    let row = viewer.row(Some(&rig));

    Some(Hand {
        state,
        platform,
        hand,
        anim: doc.as_ref().map(Maanim::shared),
        doc,
        frame: viewer.seated(),
        row,
        zoom: viewer.zoom(),
        placed: state.staged.placed(studio.entity),
        posed: state.staged.placed(Scope::Rig),
        rig,
    })
}

fn grasp(state: StudioState, viewer: &mut ViewerState, hand: Option<&Hand<'_>>, part: usize, grip: Grip) {
    let (mut shown, mut held, mut drift, mut sliding, mut winding) = (state.staged.shown, state.staged.grip, state.drift, state.sliding, state.winding);

    shown.set(true);
    held.set(Some(grip));
    state.hold();
    viewer.pause();
    drift.set(Vec::new());
    sliding.set(None);

    if grip == Grip::Rotate {
        winding.set(hand.and_then(|hand| hand.wound(part)).unwrap_or(1.0));
    }
}

pub(super) fn turned(state: StudioState, platform: &Platform, settings: Signal<GameSettings>, viewer: &mut ViewerState, turn: Turn) {
    let (mut shown, mut grip) = (state.staged.shown, state.staged.grip);

    match turn {
        Turn::Halt => {
            shown.set(false);
            state.release();
        }
        Turn::Pick(part) => {
            shown.set(false);

            match *state.part.peek() == Some(part) {
                true => state.select_part(None),
                false => state.spotlight(part),
            }
        }
        Turn::Seize(part) => {
            state.spotlight(part);
            grasp(state, viewer, hand(state, platform, settings, viewer).as_ref(), part, Grip::Move);
        }
        Turn::Begin(part, held) => grasp(state, viewer, hand(state, platform, settings, viewer).as_ref(), part, held),
        Turn::Drag(sweep) => {
            let Some(part) = *state.part.peek() else {
                return;
            };

            if let Some(hand) = hand(state, platform, settings, viewer) {
                hand.haul(part, sweep);
            }
        }
        Turn::Drop => {
            grip.set(None);
            state.release();
        }
        Turn::Fade(step) => {
            let Some(part) = *state.part.peek() else {
                return;
            };

            if let Some(hand) = hand(state, platform, settings, viewer) {
                hand.apply(part, &[(OPACITY_FIELD, OPACITY_KIND, step)]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slide(travel: (f32, f32)) -> Slide {
        Slide {
            part: 2,
            hand: Gizmo::Model,
            travel,
            carry: [(1.0, 0.0), (0.0, 1.0)],
            shift: [(-1.5, 0.0), (0.0, -1.5)],
            rest: [10, 20, 30, 40],
            children: vec![Tether { part: 3, reach: [(0.0, 2.0), (-2.0, 0.0)], rest: [5, 6] }],
        }
    }

    fn values(moved: &[Moved], part: usize) -> Vec<i32> {
        moved.iter().find(|(at, _)| *at == part).map(|(_, fields)| fields.iter().map(|field| field.2).collect()).unwrap_or_default()
    }

    // at 1.5x scale no whole pivot and X pair cancels exactly, so X has to cancel the rounded pivot
    #[test]
    fn a_scaled_pivot_drag_holds_the_sprite_within_rounding() {
        for step in 0..200 {
            let travel = (step as f32 * 0.37, step as f32 * -0.23);
            let moved = slide(travel).targets().expect("the reaches are invertible");
            let lead = values(&moved, 2);
            let (dx, dy, dpx, dpy) = ((lead[0] - 10) as f32, (lead[1] - 20) as f32, (lead[2] - 30) as f32, (lead[3] - 40) as f32);
            let sprite = (dx - 1.5 * dpx, dy - 1.5 * dpy);

            assert!(sprite.0.abs() <= 0.5 && sprite.1.abs() <= 0.5, "step {step}: {sprite:?}");
        }
    }
}
