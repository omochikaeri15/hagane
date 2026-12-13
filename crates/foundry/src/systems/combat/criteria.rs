use std::collections::HashMap;
use std::hash::Hash;

use codex::combat::{Ability, AttrUnit, AttrValue, Entity, Identity};

use crate::systems::combat::registry::{get_display_def, DisplayGroup};
use crate::systems::combat::{displayed, TONE_HIT, TONE_INERT, TONE_MISS};
use crate::systems::treasure::Bonus;

pub const RULES: [Rule; 3] = [Rule::Require, Rule::Allow, Rule::Reject];

#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
pub enum Rule {
    #[default]
    Off,
    Require,
    Allow,
    Reject,
}

impl Rule {
    pub fn next(self) -> Self {
        match self {
            Rule::Off => Rule::Require,
            Rule::Require => Rule::Allow,
            Rule::Allow => Rule::Reject,
            Rule::Reject => Rule::Off,
        }
    }

    pub fn is_set(self) -> bool {
        self != Rule::Off
    }

    pub fn tone(self) -> Option<[u8; 4]> {
        match self {
            Rule::Off => None,
            Rule::Require => Some(TONE_HIT),
            Rule::Allow => Some(TONE_INERT),
            Rule::Reject => Some(TONE_MISS),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Rule::Off => "",
            Rule::Require => "Must Have",
            Rule::Allow => "Can Have",
            Rule::Reject => "Cannot Have",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Default, Debug)]
pub struct RangeInput {
    pub min: String,
    pub max: String,
    pub rule: Rule,
}

impl RangeInput {
    pub fn set_min(&mut self, value: String) {
        self.min = value;
        self.arm();
    }

    pub fn set_max(&mut self, value: String) {
        self.max = value;
        self.arm();
    }

    pub fn cycle(&mut self) {
        self.rule = self.rule.next();
    }

    pub fn is_blank(&self) -> bool {
        self.min.is_empty() && self.max.is_empty()
    }

    pub fn is_active(&self) -> bool {
        self.rule.is_set() && !self.is_blank()
    }

    fn arm(&mut self) {
        if !self.rule.is_set() && !self.is_blank() {
            self.rule = Rule::Require;
        }
    }

    pub(crate) fn holds(&self, low: f64, high: f64) -> bool {
        let floor = self.min.parse::<i32>().map_or(f64::NEG_INFINITY, f64::from);
        let ceiling = self.max.parse::<i32>().map_or(f64::INFINITY, f64::from);

        low <= ceiling && high >= floor
    }
}

pub(crate) fn cycle<K: Eq + Hash>(rules: &mut HashMap<K, Rule>, key: K) {
    let next = rules.get(&key).copied().unwrap_or_default().next();

    if next.is_set() {
        rules.insert(key, next);
    } else {
        rules.remove(&key);
    }
}

#[derive(Default)]
pub(crate) struct Tally {
    missed: bool,
    barred: bool,
    offered: bool,
    taken: bool,
}

impl Tally {
    pub(crate) fn note(&mut self, rule: Rule, holds: bool) {
        match rule {
            Rule::Off => {}
            Rule::Require => self.missed |= !holds,
            Rule::Allow => {
                self.offered = true;
                self.taken |= holds;
            }
            Rule::Reject => self.barred |= holds,
        }
    }

    pub(crate) fn meets(&self) -> bool {
        !self.missed && (!self.offered || self.taken)
    }

    pub(crate) fn barred(&self) -> bool {
        self.barred
    }

    pub(crate) fn passes(&self) -> bool {
        self.meets() && !self.barred
    }
}

#[derive(Default)]
pub(crate) struct Sections {
    traits: Tally,
    attacks: Tally,
    abilities: Tally,
}

impl Sections {
    pub(crate) fn note(&mut self, identity: Option<Identity>, attack: bool, rule: Rule, holds: bool) {
        let tally = if attack {
            &mut self.attacks
        } else if identity.is_some_and(|identity| get_display_def(identity).group == DisplayGroup::Trait) {
            &mut self.traits
        } else {
            &mut self.abilities
        };

        tally.note(rule, holds);
    }

    pub(crate) fn meets(&self) -> bool {
        self.traits.meets() && self.attacks.meets() && self.abilities.meets()
    }

    pub(crate) fn barred(&self) -> bool {
        self.traits.barred() || self.attacks.barred() || self.abilities.barred()
    }
}

fn span(identity: Identity, stats: &Entity, value: AttrValue, unit: AttrUnit, treasure: &Bonus) -> (f64, f64) {
    match (unit, value) {
        (AttrUnit::Frames, AttrValue::Finite(frames)) => {
            let (shortest, longest) = treasure.lasting(stats, identity, frames);

            (f64::from(shortest), f64::from(longest))
        }
        _ => {
            let shown = displayed(value, unit);

            (shown, shown)
        }
    }
}

pub(crate) fn attributes_hold(ability: Option<&Ability>, stats: &Entity, ranges: Option<&HashMap<&'static str, RangeInput>>, treasure: &Bonus) -> bool {
    let Some(ranges) = ranges else {
        return true;
    };

    let attributes = ability.map(|ability| (ability.attributes)(stats)).unwrap_or_default();
    let mut tally = Tally::default();

    for (key, range) in ranges.iter().filter(|(_, range)| range.is_active()) {
        let held = attributes.iter().find(|(name, _, _)| name == key).zip(ability);
        let (low, high) = held.map_or((0.0, 0.0), |((_, value, unit), ability)| span(ability.identity, stats, *value, *unit, treasure));

        tally.note(range.rule, range.holds(low, high));
    }

    tally.passes()
}

#[cfg(test)]
mod tests {
    use codex::chapter::treasure::{TreasureData, TreasureEffect, TreasureGroup, Treasures, SLOTS, STAGES};
    use codex::combat::{get_ability, Faction};

    use crate::systems::tech::TechCaps;
    use crate::systems::treasure::Catalog;

    use super::*;

    fn range(min: &str, max: &str, rule: Rule) -> RangeInput {
        RangeInput { min: min.into(), max: max.into(), rule }
    }

    // Green is and, orange is or, red takes a match out. With no orange, nothing has to be offered.
    #[test]
    fn a_tally_reads_the_three_rules() {
        let judged = |notes: &[(Rule, bool)]| {
            let mut tally = Tally::default();

            for (rule, holds) in notes {
                tally.note(*rule, *holds);
            }

            tally.passes()
        };

        assert!(judged(&[]));
        assert!(judged(&[(Rule::Require, true), (Rule::Require, true)]));
        assert!(!judged(&[(Rule::Require, true), (Rule::Require, false)]));
        assert!(judged(&[(Rule::Allow, false), (Rule::Allow, true)]));
        assert!(!judged(&[(Rule::Allow, false), (Rule::Allow, false)]));
        assert!(!judged(&[(Rule::Require, true), (Rule::Reject, true)]));
        assert!(judged(&[(Rule::Require, true), (Rule::Reject, false)]));
        assert!(!judged(&[(Rule::Require, true), (Rule::Allow, false)]));
        assert!(judged(&[(Rule::Off, false)]));
    }

    #[test]
    fn typing_arms_a_range_and_a_click_cycles_it() {
        let mut held = RangeInput::default();
        assert!(!held.is_active());

        held.set_min("100".into());
        assert_eq!(held.rule, Rule::Require);

        held.cycle();
        held.cycle();
        assert_eq!(held.rule, Rule::Reject);

        // A rule the user picked survives more typing.
        held.set_max("200".into());
        assert_eq!(held.rule, Rule::Reject);

        held.cycle();
        assert!(!held.is_active());
    }

    fn red_fruit() -> Bonus {
        let red = TreasureGroup { count: 1, stages: vec![0, -1], percent: 100, effect: TreasureEffect::Red.id(), ..TreasureGroup::default() };
        let mut treasures = Treasures::default();
        let mut levels = [[0; STAGES]; SLOTS];

        treasures.slots[0] = Some(TreasureData { groups: vec![red] });
        levels[0][0] = 3;

        Bonus::from_levels(&Catalog::new(treasures, TechCaps::default(), Default::default(), Default::default(), None), &levels)
    }

    // A freeze of 90 frames lasts longer against a trait whose fruit is collected, so a
    // duration bar the raw number misses is cleared once the treasure counts.
    #[test]
    fn a_duration_range_counts_the_fruit() {
        let cat = Entity { faction: Faction::Cat, trait_red: 1, freeze_chance: 100, freeze_duration: 90, ..Entity::default() };
        let freeze = get_ability(Identity::Freeze);
        let ranges: HashMap<&'static str, RangeInput> = [("Duration", range("95", "", Rule::Require))].into();
        let treasure = red_fruit();

        assert!(treasure.lasting(&cat, Identity::Freeze, 90).1 > 90, "the fixture has to carry a red fruit");
        assert!(!attributes_hold(freeze, &cat, Some(&ranges), &Bonus::default()));
        assert!(attributes_hold(freeze, &cat, Some(&ranges), &treasure));
    }

    #[test]
    fn attribute_rules_follow_their_own_tally() {
        let cat = Entity { faction: Faction::Cat, freeze_chance: 40, freeze_duration: 90, ..Entity::default() };
        let freeze = get_ability(Identity::Freeze);
        let none = Bonus::default();
        let held = |ranges: &[(&'static str, RangeInput)]| {
            let ranges: HashMap<&'static str, RangeInput> = ranges.iter().cloned().collect();

            attributes_hold(freeze, &cat, Some(&ranges), &none)
        };

        assert!(held(&[("Chance", range("40", "", Rule::Require)), ("Duration", range("", "90", Rule::Require))]));
        assert!(!held(&[("Chance", range("50", "", Rule::Require)), ("Duration", range("", "90", Rule::Require))]));
        assert!(held(&[("Chance", range("50", "", Rule::Allow)), ("Duration", range("", "90", Rule::Allow))]));
        assert!(!held(&[("Chance", range("40", "", Rule::Reject))]));
        assert!(held(&[("Chance", range("50", "", Rule::Reject))]));
        assert!(held(&[("Chance", range("50", "", Rule::Off))]));
    }
}
