use codex::combat::{range_of, Body, Entity, Foe, Identity, Rules, Terms};

use crate::systems::combat::lens::{self, Lens, Pace};
use crate::systems::combat::registry::StatContext;
use crate::systems::combat::{AbilityGroups, AbilityItem};

const SLAYERS: [Identity; 5] = [Identity::ColossusSlayer, Identity::BehemothSlayer, Identity::SageSlayer, Identity::WitchKiller, Identity::EvaKiller];
const AIMED: [Identity; 3] = [Identity::StrongAgainst, Identity::MassiveDamage, Identity::InsaneDamage];
const BOOSTS: [Identity; 9] = [
    Identity::CriticalHit,
    Identity::SavageBlow,
    Identity::Strengthen,
    Identity::KillAttackUp,
    Identity::WaveAttack,
    Identity::MiniWave,
    Identity::SurgeAttack,
    Identity::MiniSurge,
    Identity::Explosion,
];

pub(crate) const RAISES: [Identity; 3] = [Identity::AttackBuff, Identity::AttackBuffPlus, Identity::TbaDown];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Curve {
    pub start: i32,
    pub rates: Vec<f64>,
    pub standing: i32,
}

impl Curve {
    pub(crate) fn reach(&self) -> (f32, f32) {
        let last = self.start.saturating_add(self.rates.len().saturating_sub(1) as i32);

        if self.rates.is_empty() { (0.0, self.standing as f32) } else { (range_of(self.start), range_of(last)) }
    }

    pub(crate) fn peak(&self) -> f64 {
        self.rates.iter().copied().fold(0.0, f64::max)
    }

    pub(crate) fn at(&self, position: i32) -> f64 {
        usize::try_from(position.saturating_sub(self.start)).ok().and_then(|index| self.rates.get(index)).copied().unwrap_or(0.0)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Rows {
    pub targets: Vec<AbilityItem>,
    pub aimed: Vec<AbilityItem>,
    pub slayers: Vec<AbilityItem>,
    pub boosts: Vec<AbilityItem>,
    pub raises: Vec<AbilityItem>,
}

impl Rows {
    pub(crate) fn groups(&self) -> Vec<&[AbilityItem]> {
        [&self.aimed, &self.slayers, &self.boosts, &self.raises].into_iter().map(Vec::as_slice).filter(|group| !group.is_empty()).collect()
    }
}

pub(crate) fn dialed(lens: Lens) -> Lens {
    let held = if lens.versus { lens } else { Lens::default() };

    Lens { versus: true, ..held }
}

pub fn typical<'a>(units: impl IntoIterator<Item = &'a Entity>) -> Body {
    let mut held: Vec<(Body, usize)> = Vec::new();

    for body in units.into_iter().map(Entity::body) {
        match held.iter_mut().find(|(seen, _)| *seen == body) {
            Some((_, count)) => *count += 1,
            None => held.push((body, 1)),
        }
    }

    held.into_iter().rev().max_by_key(|(_, count)| *count).map_or_else(Body::default, |(body, _)| body)
}

pub(crate) fn curve(stats: &StatContext<'_>, rules: &Rules, target: Body, foe: Foe, terms: Terms, lens: Lens) -> Curve {
    let unit = stats.stats;
    let pace = Pace::of(stats);
    let pulse = lens::pulse(unit, pace);
    let standing = unit.standing_range;
    let Some((low, high)) = unit.coverage(target, pace.length, rules) else {
        return Curve { start: 0, rates: Vec::new(), standing };
    };
    let rates = (low..=high)
        .map(|spot| unit.exposure_at(spot, target, pace.cycle, pace.recharge, pace.length, rules).damage(unit, stats.strikes(), foe, terms, lens.mode, lens.switches) * pulse)
        .collect();

    Curve { start: low, rates, standing }
}

pub(crate) fn rows(stats: &Entity, foe: Foe, (targets, headline_1, headline_2, body_1, body_2, footer): AbilityGroups) -> Rows {
    let touched = stats.touched(foe);
    let bears = |identity: Identity| touched.iter().any(|(held, _)| *held == identity);
    let mut held: Vec<AbilityItem> = [headline_1, headline_2, body_1, body_2, footer].into_iter().flatten().collect();
    let mut picked = |wanted: &[Identity], bound: bool| -> Vec<AbilityItem> {
        let (taken, kept): (Vec<AbilityItem>, Vec<AbilityItem>) = std::mem::take(&mut held).into_iter().partition(|item| wanted.contains(&item.identity));

        held = kept;
        taken.into_iter().map(|item| AbilityItem { dimmed: item.dimmed || (bound && !bears(item.identity)), ..item }).collect()
    };

    let aimed = picked(&AIMED, true);
    let targets = targets.into_iter().filter(|item| foe.has(item.identity) || !aimed.is_empty()).collect();

    Rows { targets, aimed, slayers: picked(&SLAYERS, true), boosts: picked(&BOOSTS, false), raises: picked(&RAISES, false) }
}

#[cfg(test)]
mod tests {
    use codex::combat::Mode;

    use crate::systems::combat::{CustomIcon, Mark};
    use crate::systems::treasure::Bonus;

    use super::*;

    fn item(identity: Identity) -> AbilityItem {
        AbilityItem { identity, icon_id: None, text: String::new(), custom_icon: CustomIcon::None, border_id: None, mark: Mark::None, dimmed: false, switchable: false }
    }

    // Only what moves the line is kept, in four groups, and a boost tied to a trait is dim until
    // that trait is picked. A unit's own targets are listed only when a boost is aimed at them.
    #[test]
    fn rows_keep_what_moves_the_line() {
        let unit = Entity { trait_red: 1, massive_damage: 1, colossus_slayer: 1, critical_chance: 5, attack_1_damage: 10, attack_1_abilities: 1, time_until_attack_1: 5, attack_count_total: -1, ..Entity::default() };
        let groups = || {
            (
                vec![item(Identity::TraitRed)],
                vec![item(Identity::AreaAttack)],
                vec![item(Identity::AttackBuff), item(Identity::ColossusSlayer)],
                vec![item(Identity::CriticalHit), item(Identity::MassiveDamage), item(Identity::Freeze)],
                Vec::new(),
                vec![item(Identity::ImmuneWave)],
            )
        };
        let read = |held: &[AbilityItem]| held.iter().map(|item| (item.identity, item.dimmed)).collect::<Vec<_>>();
        let plain = rows(&unit, Foe::default(), groups());
        let red = rows(&unit, Foe::default().with(Identity::TraitRed).with(Identity::TraitColossus), groups());

        assert_eq!(read(&plain.slayers), [(Identity::ColossusSlayer, true)]);
        assert_eq!(read(&plain.aimed), [(Identity::MassiveDamage, true)]);
        assert_eq!(read(&plain.boosts), [(Identity::CriticalHit, false)]);
        assert_eq!(read(&plain.raises), [(Identity::AttackBuff, false)]);
        assert_eq!(read(&red.slayers), [(Identity::ColossusSlayer, false)]);
        assert_eq!(read(&red.aimed), [(Identity::MassiveDamage, false)]);
        assert_eq!(red.groups().iter().map(|group| group.len()).collect::<Vec<_>>(), [1, 1, 1, 1]);
        assert_eq!(rows(&Entity::default(), Foe::default(), (Vec::new(), Vec::new(), Vec::new(), vec![item(Identity::CriticalHit)], Vec::new(), Vec::new())).groups().len(), 1);

        let slower = |foe: Foe| read(&rows(&Entity { trait_red: 1, ..Entity::default() }, foe, (vec![item(Identity::TraitRed), item(Identity::TraitAngel)], Vec::new(), Vec::new(), vec![item(Identity::Slow)], Vec::new(), Vec::new())).targets);

        assert_eq!(slower(Foe::default()), []);
        assert_eq!(slower(Foe::default().with(Identity::TraitAngel)), [(Identity::TraitAngel, false)], "a picked trait always shows");
        assert_eq!(read(&plain.targets), [(Identity::TraitRed, false)]);
    }

    // The line is DPS at each distance: nothing short of a long-distance band, the hit inside it. A plain hit
    // also reaches back by the width of the body it is measured against.
    #[test]
    fn the_curve_is_dps_by_distance() {
        let treasure = Bonus::default();
        let unit = Entity { attack_1_damage: 300, time_until_attack_1: 10, attack_cooldown: 51, standing_range: 400, long_distance_1_anchor: 300, long_distance_1_span: 400, attack_count_total: -1, ..Entity::default() };
        let stats = StatContext::cat(&unit, Some(30), None, &treasure);
        let seen = Lens { mode: Mode::Average, versus: true, ..Lens::default() };
        let wide = Body { position: 0, width: 320 };
        let drawn = curve(&stats, &Rules::default(), wide, Foe::default(), Terms::default(), seen);
        let whole = lens::measure(&stats, &Rules::default(), Foe::default(), Terms::default(), seen);

        assert_eq!(drawn.reach(), (300.0, 700.0));
        assert_eq!((drawn.at(1199), drawn.at(2801)), (0.0, 0.0));
        assert!((drawn.at(1600) - whole.dps).abs() < 1e-9 && whole.dps > 0.0);
        assert_eq!(drawn.peak(), drawn.at(1200));
        assert_eq!(curve(&StatContext::cat(&Entity { attack_count_total: 0, ..unit.clone() }, Some(30), None, &treasure), &Rules::default(), wide, Foe::default(), Terms::default(), Lens::default()).reach(), (0.0, 400.0));

        let plain = Entity { long_distance_1_anchor: 0, ..unit };

        assert_eq!(curve(&StatContext::cat(&plain, Some(30), None, &treasure), &Rules::default(), wide, Foe::default(), Terms::default(), seen).reach(), (-320.0, 400.0));
        assert_eq!(curve(&StatContext::cat(&plain, Some(30), None, &treasure), &Rules::default(), Body::default(), Foe::default(), Terms::default(), seen).reach(), (0.0, 400.0));
    }

    // The body a line is measured against is the one most units of the other side have, so a mod that changes
    // them all moves it and one odd unit does not.
    #[test]
    fn the_typical_body_is_the_most_common_one() {
        let sized = |position: i32, width: i32| Entity { hitbox_position: position, hitbox_width: width, ..Entity::default() };
        let units = [sized(0, 320), sized(0, 100), sized(0, 320), sized(8, 320)];

        assert_eq!(typical(&units), Body { position: 0, width: 320 });
        assert_eq!(typical(&units[1..2]), Body { position: 0, width: 100 });
        assert_eq!(typical(&[sized(0, 100), sized(0, 320)]), Body { position: 0, width: 100 }, "a tie goes to the first seen");
        assert_eq!(typical(&[]), Body::default());
    }
}
