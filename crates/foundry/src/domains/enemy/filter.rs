pub mod evaluation;

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use codex::combat::Identity;

use crate::systems::combat::criteria;

pub use crate::systems::combat::criteria::{RangeInput, Rule, RULES};

pub const ATTACK_TYPE_IDENTITIES: &[Identity] = &[
    Identity::SingleAttack,
    Identity::AreaAttack,
    Identity::OmniStrike,
    Identity::LongDistance,
    Identity::MultiHit,
];

#[derive(Clone, PartialEq, Default, Debug)]
pub struct EnemyFilterState {
    pub is_open: bool,
    pub identities: HashMap<Identity, Rule>,
    pub adv_ranges: HashMap<Identity, HashMap<&'static str, RangeInput>>,
    pub mag_input: String,
    pub stat_ranges: HashMap<&'static str, RangeInput>,
}

impl EnemyFilterState {
    pub fn rule(&self, identity: Identity) -> Rule {
        self.identities.get(&identity).copied().unwrap_or_default()
    }

    pub fn cycle(&mut self, identity: Identity) {
        criteria::cycle(&mut self.identities, identity);
    }

    pub fn clear(&mut self) {
        *self = Self { is_open: self.is_open, ..Self::default() };
    }

    pub fn is_active(&self) -> bool {
        self.identities.values().any(|rule| rule.is_set()) || self.stat_ranges.values().any(RangeInput::is_active)
    }
}

fn unordered<T: Hash>(items: impl Iterator<Item = T>) -> u64 {
    items
        .map(|item| {
            let mut hasher = DefaultHasher::new();
            item.hash(&mut hasher);
            hasher.finish()
        })
        .fold(0, u64::wrapping_add)
}

impl Hash for EnemyFilterState {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.mag_input.hash(state);
        unordered(self.stat_ranges.iter()).hash(state);
        unordered(self.identities.iter().map(|(identity, rule)| {
            (identity, rule, unordered(self.adv_ranges.get(identity).into_iter().flatten()))
        })).hash(state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn digest(filter: &EnemyFilterState) -> u64 {
        let mut hasher = DefaultHasher::new();
        filter.hash(&mut hasher);

        hasher.finish()
    }

    // The stage list only re-filters when this hash moves, so every edit that changes what
    // matches has to move it, and opening the popup must not.
    #[test]
    fn the_hash_follows_what_the_filter_matches() {
        let blank = EnemyFilterState::default();

        let mut red = blank.clone();
        red.cycle(Identity::TraitRed);

        let mut barred = red.clone();
        barred.cycle(Identity::TraitRed);

        let mut ranged = red.clone();
        ranged.stat_ranges.entry("Attack").or_default().set_min("5000".into());

        let mut tuned = ranged.clone();
        tuned.adv_ranges.entry(Identity::TraitRed).or_default().entry("Chance").or_default().set_min("1".into());

        let mut turned = tuned.clone();
        turned.stat_ranges.entry("Attack").or_default().cycle();

        let digests = [digest(&blank), digest(&red), digest(&barred), digest(&ranged), digest(&tuned), digest(&turned)];

        for (index, one) in digests.iter().enumerate() {
            assert!(!digests[index + 1..].contains(one), "two different filters hashed alike");
        }

        let opened = EnemyFilterState { is_open: true, ..tuned.clone() };

        assert_eq!(digest(&opened), digest(&tuned));
    }
}
