use serde::{Deserialize, Serialize};

use super::{Entity, Faction};

pub(super) const RANGE_STEPS: i32 = 4;
pub(super) const WAVE_STRIDE: i32 = 800;
pub(super) const WAVE_LEAD: i32 = 270;
const STEPS_PER_PIXEL: f32 = 10.0;
const KNOCKBACK_STEP: i32 = 10;

pub const KNOCKBACK_FRAMES: i32 = 12;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    pub near: f32,
    pub far: f32,
}

impl Span {
    fn ordered(from: f32, to: f32) -> Self {
        Self { near: from.min(to), far: from.max(to) }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Body {
    pub position: i32,
    pub width: i32,
}

impl Body {
    pub fn reach(self, range: i32) -> (i32, i32) {
        (self.width.saturating_neg(), range.saturating_sub(self.position / RANGE_STEPS))
    }

    pub fn stretch(self, standing: f32) -> Span {
        Span { near: -pixels(self.width), far: standing - self.position as f32 / STEPS_PER_PIXEL }
    }
}

impl Entity {
    pub fn strike_frames(&self) -> Vec<i32> {
        [self.time_until_attack_1, self.time_until_attack_2, self.time_until_attack_3]
            .into_iter()
            .take_while(|frame| *frame != 0)
            .collect()
    }

    pub fn fires(&self, length: Option<i32>) -> [bool; 3] {
        let frames = self.strike_frames();

        std::array::from_fn(|hit| {
            frames.get(hit).is_some_and(|frame| {
                *frame >= 1 && length.is_none_or(|end| *frame < end) && !frames[..hit].contains(frame)
            })
        })
    }

    fn long_band(&self, attack: usize) -> Option<(i32, i32)> {
        let first = (self.long_distance_1_anchor, self.long_distance_1_span);

        let (flag, own) = match attack {
            1 => (self.long_distance_2_flag, (self.long_distance_2_anchor, self.long_distance_2_span)),
            2 => (self.long_distance_3_flag, (self.long_distance_3_anchor, self.long_distance_3_span)),
            _ => (0, first),
        };

        let (anchor, span) = if flag != 0 { own } else { first };
        let end = anchor.wrapping_add(span);

        (anchor != 0).then_some((anchor.min(end), anchor.max(end)))
    }

    pub fn strike_plain(&self, attack: usize) -> bool {
        self.long_band(attack).is_none()
    }

    pub(super) fn strike_band(&self, attack: usize) -> (i32, i32) {
        self.long_band(attack).unwrap_or((0, self.standing_range))
    }

    pub(super) fn strike_span(&self, attack: usize, target: Body) -> (i32, i32) {
        self.long_band(attack).map_or_else(
            || (target.width.saturating_mul(RANGE_STEPS).saturating_neg(), self.standing_range.saturating_mul(RANGE_STEPS).saturating_sub(target.position)),
            |(near, far)| (near.saturating_mul(RANGE_STEPS), far.saturating_mul(RANGE_STEPS)),
        )
    }

    pub fn body(&self) -> Body {
        Body { position: self.hitbox_position, width: self.hitbox_width }
    }

    pub fn strike_reach(&self, attack: usize) -> Span {
        let (near, far) = self.strike_band(attack);

        Span { near: pixels(near), far: pixels(far) }
    }

    pub fn standing_reach(&self) -> f32 {
        pixels(self.standing_range)
    }

    pub fn hurtbox(&self) -> Span {
        Span::ordered(self.hitbox_position as f32 / STEPS_PER_PIXEL, pixels(self.hitbox_width))
    }

    pub(crate) fn wave_front(&self) -> i32 {
        let span = WAVE_STRIDE.saturating_mul(self.wave_level.max(1).saturating_add(1));

        match self.faction {
            Faction::Cat => span.saturating_sub(WAVE_LEAD),
            Faction::Enemy => span.saturating_add(WAVE_LEAD),
        }
    }

    pub fn wave_reach(&self) -> f32 {
        range_of(self.wave_front())
    }
}

pub fn range_of(position: i32) -> f32 {
    position as f32 / RANGE_STEPS as f32
}

pub fn knockback_push(fruit: i32, raise: i32, resist: i32) -> i32 {
    (1..KNOCKBACK_FRAMES)
        .map(|frame| {
            let phase = (KNOCKBACK_FRAMES - frame) % KNOCKBACK_FRAMES * KNOCKBACK_STEP;
            let fruited = fruit * phase / 1000 + phase;
            let raised = (100 + raise) * fruited / 100;

            (100 - resist) * raised / 100
        })
        .sum()
}

pub fn knockback_reach(fruit: i32, raise: i32, resist: i32) -> f32 {
    range_of(knockback_push(fruit, raise, resist))
}

fn pixels(range: i32) -> f32 {
    range as f32 * RANGE_STEPS as f32 / STEPS_PER_PIXEL
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_attacker_reaches_from_itself_out_to_its_range() {
        let stats = Entity { standing_range: 140, time_until_attack_1: 8, ..Entity::default() };

        assert_eq!(stats.strike_reach(0), Span { near: 0.0, far: 56.0 });
        assert!(stats.strike_plain(0));
        assert_eq!(Body { position: 20, width: 320 }.stretch(stats.standing_reach()), Span { near: -128.0, far: 54.0 }, "a plain hit starts at the back of the body it lands on");
        assert_eq!(stats.strike_frames(), vec![8]);
    }

    #[test]
    fn a_later_hit_borrows_the_first_band_unless_its_own_flag_is_set() {
        let mut stats = Entity {
            long_distance_1_anchor: 100,
            long_distance_1_span: 200,
            long_distance_2_anchor: 500,
            long_distance_2_span: -100,
            ..Entity::default()
        };

        assert_eq!(stats.strike_reach(1), Span { near: 40.0, far: 120.0 });
        assert!(!stats.strike_plain(1));

        stats.long_distance_2_flag = 1;

        // A negative span runs back toward the unit, so the ends swap.
        assert_eq!(stats.strike_reach(1), Span { near: 160.0, far: 200.0 });
    }

    #[test]
    fn a_flagged_hit_with_no_anchor_falls_back_to_standing_range() {
        let stats = Entity {
            standing_range: 50,
            long_distance_1_anchor: 100,
            long_distance_1_span: 200,
            long_distance_3_flag: 1,
            ..Entity::default()
        };

        assert_eq!(stats.strike_reach(2), Span { near: 0.0, far: 20.0 });
        assert!(stats.strike_plain(2), "a flagged hit with no anchor is a plain one");
    }

    // The engine steps a wave 800 positions at a time, and a range unit is four positions,
    // which is where the community's .5 comes from.
    #[test]
    fn a_wave_reaches_the_community_distances() {
        let cat = |wave_level| Entity { wave_level, ..Entity::default() };
        let enemy = |wave_level| Entity { faction: Faction::Enemy, wave_level, ..Entity::default() };

        assert_eq!(cat(1).wave_front(), 1330);
        assert_eq!(cat(0).wave_front(), 1330, "the first sprite is sent before the level is read");
        assert_eq!(cat(1).wave_reach(), 332.5);
        assert_eq!(cat(3).wave_reach(), 732.5);
        assert_eq!(enemy(1).wave_reach(), 467.5);
        assert_eq!(enemy(2).wave_reach(), 667.5);
    }

    #[test]
    fn knockback_rounds_every_frame_of_its_push() {
        assert_eq!(knockback_reach(0, 0, 0), 165.0);
        assert_eq!(knockback_reach(300, 0, 0), 214.5);
        assert_eq!(knockback_reach(0, 0, 50), 82.5);
        assert_eq!(knockback_reach(300, 0, 50), 106.5, "halving 13 per step drops a half on every odd frame");
        assert_eq!(knockback_reach(0, 20, 0), 198.0);
    }

    #[test]
    fn hits_stop_counting_at_the_first_empty_foreswing() {
        let stats = Entity { time_until_attack_1: 5, time_until_attack_3: 30, ..Entity::default() };

        assert_eq!(stats.strike_frames(), vec![5]);
    }

    #[test]
    fn a_hit_fires_only_inside_the_attack_and_on_a_frame_of_its_own() {
        // The attack is drawn on frames 1 to length - 1, and on a frame two hits share only
        // the earlier one goes off.
        let triple = Entity { time_until_attack_1: 10, time_until_attack_2: 10, time_until_attack_3: 40, ..Entity::default() };

        assert_eq!(triple.fires(Some(30)), [true, false, false]);
        assert_eq!(triple.fires(Some(41)), [true, false, true]);
        assert_eq!(triple.fires(None), [true, false, true], "an unknown length takes every frame on trust");
        assert_eq!(Entity { time_until_attack_1: 5, ..Entity::default() }.fires(Some(1)), [false; 3]);
    }

    #[test]
    fn the_wait_starts_on_the_last_hit_or_never() {
        let unit = Entity { time_until_attack_1: 10, time_until_attack_2: 20, attack_cooldown: 30, attack_count_total: -1, ..Entity::default() };

        assert_eq!(unit.attack_cycle(Some(25)), 49, "the last hit at 20 waits 30 more");
        assert_eq!(unit.attack_cycle(Some(80)), 80, "a long attack outlasts the wait");
        assert_eq!(unit.attack_cycle(Some(15)), 15, "the last hit never lands, so the attack just repeats");
        assert_eq!(unit.attack_cycle(Some(10)), 0, "nothing lands at all");
        assert_eq!(unit.attack_cycle(None), 49);
        assert_eq!(Entity { attack_count_total: 0, ..unit }.attack_cycle(Some(25)), 0, "no attacks to make");
    }
}
