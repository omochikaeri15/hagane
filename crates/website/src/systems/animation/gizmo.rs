use crate::platform::Shape;

use super::overlay::View;

const HANDLE: f32 = 7.0;
const GRAB: f32 = 10.0;
const INSET: f32 = HANDLE / 2.0;
const EDGE_SHARE: f32 = 1.0 / 3.0;
const NECK_SHARE: f32 = 0.45;
const NECK_FLOOR: f32 = 18.0;
const KNOB: f32 = 5.5;
const KNOB_GRAB: f32 = 11.0;
const DEGENERATE: f32 = 0.5;
const ORBIT: f32 = 8.0;
const BLEED: f32 = 0.02;
const SLACK: f32 = 1.5;
const SINGULAR: f32 = 1.0e-4;
const OUTLINE: f32 = 2.5;
const FLAT: f32 = 1.0;
const OPACITY_STEP: f32 = 0.04;
const INK: [f32; 4] = [0.64, 0.42, 0.94, 1.0];
const LIVE_INK: [f32; 4] = [0.79, 0.60, 1.0, 1.0];
const TURN_INK: [f32; 4] = [0.38, 0.20, 0.62, 1.0];
const TURN_LIVE: [f32; 4] = [0.55, 0.32, 0.85, 1.0];
const ORBIT_INK: [f32; 4] = [0.46, 0.26, 0.76, 0.85];
const ORBIT_WIDTH: f32 = 1.0;
const ORBIT_SEGMENTS: usize = 48;
const PIVOT_DOT: f32 = 5.0;
const PIVOT_GRAB: f32 = 7.0;
const PIVOT_ROOM: f32 = 21.0;
const PIVOT_INK: [f32; 4] = [0.1, 0.46, 0.7, 1.0];
const PIVOT_LIVE: [f32; 4] = [0.3, 0.64, 0.9, 1.0];
const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
const RIM: f32 = 1.0;

pub(crate) const CLICK_SLOP: f32 = 3.0;

pub(crate) type Point = (f32, f32);
pub(crate) type Quad = [Point; 4];

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Posed {
    pub(crate) part: usize,
    pub(crate) quad: [f32; 8],
    pub(crate) origin: Point,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Grip {
    Move,
    Rotate,
    Pivot,
    Scale { across: i8, down: i8 },
}

impl Grip {
    pub(crate) fn corners(self) -> Option<(usize, usize)> {
        let Grip::Scale { across, down } = self else {
            return None;
        };
        let seat = |right: bool, bottom: bool| usize::from(right) * 2 + usize::from(bottom);
        let (grabbed_right, grabbed_bottom) = (across > 0, down > 0);
        let flip = |side: i8, held: bool| if side == 0 { held } else { !held };

        Some((seat(grabbed_right, grabbed_bottom), seat(flip(across, grabbed_right), flip(down, grabbed_bottom))))
    }

    pub(crate) fn cursor(self) -> &'static str {
        match self {
            Grip::Move => "move",
            Grip::Rotate => "grab",
            Grip::Pivot => "crosshair",
            Grip::Scale { .. } => "nwse-resize",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Sweep {
    pub(crate) grip: Grip,
    pub(crate) travel: Point,
    pub(crate) spun: f32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Turn {
    Halt,
    Pick(usize),
    Seize(usize),
    Begin(usize, Grip),
    Drag(Sweep),
    Drop,
    Fade(f32),
}

#[derive(Clone, Copy, Default)]
pub(super) struct Track {
    pub(super) grip: Option<Grip>,
    pub(super) from: Point,
    pub(super) lag: f32,
    pub(super) pending: f32,
    pub(super) sighted: Option<Point>,
}

pub(super) fn seated(view: &View, posed: &Posed) -> (Quad, Point) {
    let quad = std::array::from_fn(|at| view.to_screen(posed.quad[at * 2], posed.quad[at * 2 + 1]));

    (quad, view.to_screen(posed.origin.0, posed.origin.1))
}

pub(super) fn held(view: &View, posed: &[Posed], picked: Option<usize>) -> Option<(Quad, Point)> {
    posed.iter().find(|entry| Some(entry.part) == picked).map(|found| seated(view, found))
}

pub(super) fn claimed(view: &View, posed: &[Posed], picked: Option<usize>, at: Point) -> Option<Grip> {
    let (quad, origin) = held(view, posed, picked)?;

    if pivoting(&quad, origin, at) {
        return Some(Grip::Pivot);
    }

    let grip = reachable(&quad, origin, at).then(|| grip_at(&quad, origin, at))?;

    if grip == Grip::Move && topmost(view, posed, at) != picked {
        return None;
    }

    Some(grip)
}

pub(super) fn topmost(view: &View, posed: &[Posed], at: Point) -> Option<usize> {
    posed.iter().rev().find(|entry| inside(&seated(view, entry).0, at)).map(|entry| entry.part)
}

fn grip_at(quad: &Quad, origin: Point, at: Point) -> Grip {
    if turning(quad, origin, at) {
        return Grip::Rotate;
    }

    let Some((across, down)) = coords(quad, at) else {
        return Grip::Move;
    };
    let side = |ratio: f32, reach: f32| {
        let band = INSET.min(reach * EDGE_SHARE);

        match (ratio * reach, (1.0 - ratio) * reach) {
            (near, _) if (-GRAB..=band).contains(&near) => -1,
            (_, far) if (-GRAB..=band).contains(&far) => 1,
            _ => 0,
        }
    };
    let (wide, tall) = sides(quad);

    match (side(across, wide), side(down, tall)) {
        (0, 0) => Grip::Move,
        (across, down) => Grip::Scale { across, down },
    }
}

fn pivoting(quad: &Quad, origin: Point, at: Point) -> bool {
    let (wide, tall) = sides(quad);
    let grab = match wide.min(tall) >= PIVOT_ROOM {
        true => PIVOT_GRAB,
        false => PIVOT_DOT,
    };

    (at.0 - origin.0).hypot(at.1 - origin.1) <= grab
}

fn reachable(quad: &Quad, origin: Point, at: Point) -> bool {
    if turning(quad, origin, at) {
        return true;
    }

    let Some((across, down)) = coords(quad, at) else {
        let center = centroid(quad);

        return (at.0 - center.0).hypot(at.1 - center.1) <= GRAB;
    };
    let over = |ratio: f32, reach: f32| (if ratio < 0.0 { -ratio } else { ratio - 1.0 }).max(0.0) * reach;
    let (wide, tall) = sides(quad);

    over(across, wide) <= GRAB && over(down, tall) <= GRAB
}

struct Ring {
    origin: Point,
    knob: Point,
    lag: f32,
    slack: f32,
    pending: f32,
}

impl Ring {
    fn new(origin: Point, knob: Point, lag: f32, zoom: f32, pending: f32) -> Self {
        let reach = (knob.0 - origin.0).hypot(knob.1 - origin.1) / zoom.max(f32::EPSILON);

        Self { origin, knob, lag, slack: (SLACK / reach.max(1.0)).min(BLEED), pending }
    }
}

fn swept(ring: &Ring, from: Point, at: Point, grip: Grip) -> Sweep {
    let away = |point: Point| (point.0 - ring.origin.0).hypot(point.1 - ring.origin.1) > ORBIT;

    Sweep {
        grip,
        travel: (at.0 - from.0, at.1 - from.1),
        spun: match away(from) && away(at) {
            true => tracked(ring, from, at),
            false => 0.0,
        },
    }
}

fn lagging(origin: Point, at: Point, knob: Point) -> f32 {
    wrapped(turn_at(origin, knob) - turn_at(origin, at))
}

fn tracked(ring: &Ring, from: Point, at: Point) -> f32 {
    let seen = turn_at(ring.origin, at);
    let walked = wrapped(seen - turn_at(ring.origin, from));
    let standing = wrapped(seen + ring.lag - turn_at(ring.origin, ring.knob) - ring.pending);
    let adrift = standing - walked;

    walked + (adrift.abs() - ring.slack).clamp(0.0, BLEED) * adrift.signum()
}

fn turn_at(center: Point, at: Point) -> f32 {
    (at.1 - center.1).atan2(at.0 - center.0)
}

fn wrapped(mut angle: f32) -> f32 {
    while angle > std::f32::consts::PI {
        angle -= std::f32::consts::TAU;
    }

    while angle < -std::f32::consts::PI {
        angle += std::f32::consts::TAU;
    }

    angle
}

fn turning(quad: &Quad, origin: Point, at: Point) -> bool {
    let knob = lever(quad, origin).1;

    (at.0 - knob.0).hypot(at.1 - knob.1) <= KNOB_GRAB
}

fn neck(quad: &Quad) -> f32 {
    let (across, down) = sides(quad);

    ((across + down) / 2.0 * NECK_SHARE).max(NECK_FLOOR)
}

fn lever(quad: &Quad, origin: Point) -> (Point, Point) {
    let [top_left, bottom_left, top_right, _] = *quad;
    let up = ((top_left.0 + top_right.0) / 2.0, (top_left.1 + top_right.1) / 2.0);
    let aim = (up.0 - origin.0, up.1 - origin.1);
    let reach = aim.0.hypot(aim.1);
    let lead = neck(quad);

    if reach < DEGENERATE {
        return (up, (up.0, up.1 - lead));
    }

    let seat = |across: f32, down: f32| {
        (
            top_left.0 + across * (top_right.0 - top_left.0) + down * (bottom_left.0 - top_left.0),
            top_left.1 + across * (top_right.1 - top_left.1) + down * (bottom_left.1 - top_left.1),
        )
    };
    let Some(start) = coords(quad, origin) else {
        return (up, (up.0 + aim.0 / reach * lead, up.1 + aim.1 / reach * lead));
    };
    let step = (0.5 - start.0, -start.1);
    let leaving = |from: f32, by: f32| match by.abs() < SINGULAR {
        true => f32::INFINITY,
        false => ((if by > 0.0 { 1.0 } else { 0.0 }) - from) / by,
    };
    let out = leaving(start.0, step.0).min(leaving(start.1, step.1)).max(1.0);
    let exit = seat(start.0 + out * step.0, start.1 + out * step.1);

    (exit, (exit.0 + aim.0 / reach * lead, exit.1 + aim.1 / reach * lead))
}

pub(super) fn fade(delta: f32) -> f32 {
    delta * OPACITY_STEP * 1000.0
}

fn coords(quad: &Quad, at: Point) -> Option<(f32, f32)> {
    let [top_left, bottom_left, top_right, _] = *quad;
    let across = (top_right.0 - top_left.0, top_right.1 - top_left.1);
    let down = (bottom_left.0 - top_left.0, bottom_left.1 - top_left.1);
    let turned = across.0 * down.1 - across.1 * down.0;

    if turned.abs() <= FLAT {
        return None;
    }

    let reach = (at.0 - top_left.0, at.1 - top_left.1);

    Some(((reach.0 * down.1 - reach.1 * down.0) / turned, (across.0 * reach.1 - across.1 * reach.0) / turned))
}

fn sides(quad: &Quad) -> (f32, f32) {
    let [top_left, bottom_left, top_right, _] = *quad;

    ((top_right.0 - top_left.0).hypot(top_right.1 - top_left.1), (bottom_left.0 - top_left.0).hypot(bottom_left.1 - top_left.1))
}

fn inside(quad: &Quad, at: Point) -> bool {
    coords(quad, at).is_some_and(|(across, down)| (0.0..=1.0).contains(&across) && (0.0..=1.0).contains(&down))
}

fn centroid(quad: &Quad) -> Point {
    let sum = quad.iter().fold((0.0, 0.0), |held, point| (held.0 + point.0, held.1 + point.1));

    (sum.0 / 4.0, sum.1 / 4.0)
}

pub(super) fn begun(track: &mut Track, view: &View, posed: &[Posed], picked: Option<usize>, at: Point) -> Turn {
    let seize = |track: &mut Track| match topmost(view, posed, at) {
        Some(part) => {
            *track = Track { grip: Some(Grip::Move), from: at, ..Track::default() };

            Turn::Seize(part)
        }
        None => Turn::Halt,
    };
    let Some((quad, origin)) = held(view, posed, picked) else {
        return seize(track);
    };

    match (claimed(view, posed, picked, at), picked) {
        (Some(grip), Some(part)) => {
            let knob = lever(&quad, origin).1;

            *track = Track { grip: Some(grip), from: at, lag: lagging(origin, at, knob), pending: 0.0, sighted: Some(knob) };

            Turn::Begin(part, grip)
        }
        _ => seize(track),
    }
}

pub(super) fn dragged(track: &mut Track, view: &View, posed: &[Posed], picked: Option<usize>, at: Point) -> Option<Turn> {
    let grip = track.grip?;
    let (quad, origin) = held(view, posed, picked)?;
    let knob = lever(&quad, origin).1;

    if track.sighted != Some(knob) {
        track.sighted = Some(knob);
        track.pending = 0.0;
    }

    let ring = Ring::new(origin, knob, track.lag, view.zoom, track.pending);
    let sweep = swept(&ring, track.from, at, grip);

    track.from = at;
    track.pending = wrapped(track.pending + sweep.spun);

    Some(Turn::Drag(sweep))
}

fn ring_of(from: Point, radius: f32, color: [f32; 4], width: f32, shapes: &mut Vec<Shape>) {
    let point = |segment: usize| {
        let angle = segment as f32 / ORBIT_SEGMENTS as f32 * std::f32::consts::TAU;

        (from.0 + angle.cos() * radius, from.1 + angle.sin() * radius)
    };

    for segment in 0..ORBIT_SEGMENTS {
        shapes.push(Shape::Line { from: point(segment), to: point(segment + 1), color, width });
    }
}

fn dot(center: Point, radius: f32, color: [f32; 4], shapes: &mut Vec<Shape>) {
    shapes.push(Shape::Circle { center, radius: radius + RIM / 2.0, color: BLACK });
    shapes.push(Shape::Circle { center, radius: radius - RIM / 2.0, color });
}

pub(super) fn shapes(view: &View, posed: &[Posed], picked: Option<usize>, live: Option<Grip>, shapes: &mut Vec<Shape>) {
    let Some((quad, origin)) = held(view, posed, picked) else {
        return;
    };
    let ink = if live.is_some() { LIVE_INK } else { INK };
    let [top_left, bottom_left, top_right, bottom_right] = quad;

    for (from, to) in [(top_left, top_right), (top_right, bottom_right), (bottom_right, bottom_left), (bottom_left, top_left)] {
        shapes.push(Shape::Line { from, to, color: ink, width: OUTLINE });
    }

    let turn = if live.is_some() { TURN_LIVE } else { TURN_INK };
    let (edge, knob) = lever(&quad, origin);

    if live == Some(Grip::Rotate) {
        ring_of(origin, (knob.0 - origin.0).hypot(knob.1 - origin.1), ORBIT_INK, ORBIT_WIDTH, shapes);
    }

    shapes.push(Shape::Line { from: edge, to: knob, color: turn, width: OUTLINE });
    dot(knob, KNOB, turn, shapes);

    let midpoint = |a: Point, b: Point| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let handles = [
        top_left,
        top_right,
        bottom_left,
        bottom_right,
        midpoint(top_left, top_right),
        midpoint(bottom_left, bottom_right),
        midpoint(top_left, bottom_left),
        midpoint(top_right, bottom_right),
    ];

    for handle in handles {
        let (min, max) = ((handle.0 - HANDLE / 2.0, handle.1 - HANDLE / 2.0), (handle.0 + HANDLE / 2.0, handle.1 + HANDLE / 2.0));

        shapes.push(Shape::Rect { min, max, fill: ink, stroke: Some((BLACK, RIM)) });
    }

    dot(origin, PIVOT_DOT, if live.is_some() { PIVOT_LIVE } else { PIVOT_INK }, shapes);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad() -> Quad {
        [(0.0, 0.0), (0.0, 100.0), (100.0, 0.0), (100.0, 100.0)]
    }

    // the handles sit on the edge, so the band reaches out and only half a handle in
    #[test]
    fn the_scale_band_bleeds_outward_from_the_edge_not_inward() {
        let (box_at, mid) = (quad(), (50.0, 50.0));

        assert_eq!(grip_at(&box_at, mid, (-6.0, 50.0)), Grip::Scale { across: -1, down: 0 });
        assert_eq!(grip_at(&box_at, mid, (2.0, 50.0)), Grip::Scale { across: -1, down: 0 });
        assert_eq!(grip_at(&box_at, mid, (10.0, 50.0)), Grip::Move);
        assert_eq!(grip_at(&box_at, mid, (103.0, 50.0)), Grip::Scale { across: 1, down: 0 });
        assert_eq!(grip_at(&box_at, mid, (2.0, 103.0)), Grip::Scale { across: -1, down: 1 });
    }

    // joints usually sit on an edge, right where the scale band lives, so the dot has to win
    #[test]
    fn a_pivot_on_an_edge_is_grabbed_before_the_scale_band_under_it() {
        let edge = (0.0, 50.0);

        assert!(pivoting(&quad(), edge, (3.0, 52.0)));
        assert!(!pivoting(&quad(), edge, (10.0, 50.0)));
    }

    #[test]
    fn a_scale_grip_names_the_corner_it_pulls_and_the_one_it_pins() {
        assert_eq!(Grip::Scale { across: 1, down: 1 }.corners(), Some((3, 0)));
        assert_eq!(Grip::Scale { across: -1, down: 0 }.corners(), Some((0, 2)));
        assert_eq!(Grip::Move.corners(), None);
    }
}
