pub mod evaluation;
pub mod icons;
pub mod stats;

use std::collections::{HashMap, HashSet};

use codex::combat::Identity;

use crate::domains::cat::combo::ComboEffects;
use crate::systems::combat::criteria;

pub use crate::systems::combat::criteria::{RangeInput, Rule, RULES};

pub const ATTACK_TYPES: [Identity; 5] = [Identity::SingleAttack, Identity::AreaAttack, Identity::OmniStrike, Identity::LongDistance, Identity::MultiHit];

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum TalentFilterMode {
    #[default]
    Ignore,
    Consider,
    Only,
}

impl TalentFilterMode {
    pub fn label(&self) -> &'static str {
        match self {
            TalentFilterMode::Ignore => "Ignore",
            TalentFilterMode::Consider => "Consider",
            TalentFilterMode::Only => "Only",
        }
    }
}

#[derive(Clone, PartialEq, Default)]
pub struct CatFilterState {
    pub is_open: bool,
    pub identities: HashMap<Identity, Rule>,
    pub rarities: [Rule; 6],
    pub forms: [Rule; 4],
    pub talent_mode: TalentFilterMode,
    pub ultra_talent_mode: TalentFilterMode,
    pub adv_ranges: HashMap<Identity, HashMap<&'static str, RangeInput>>,
    pub level_input: String,
    pub stat_ranges: HashMap<&'static str, RangeInput>,
    pub combos: HashMap<i32, Rule>,
    pub(crate) combo_units: HashMap<i32, HashSet<u32>>,
}

impl CatFilterState {
    pub fn rule(&self, identity: Identity) -> Rule {
        self.identities.get(&identity).copied().unwrap_or_default()
    }

    pub fn cycle(&mut self, identity: Identity) {
        criteria::cycle(&mut self.identities, identity);
    }

    pub fn combo_rule(&self, effect: i32) -> Rule {
        self.combos.get(&effect).copied().unwrap_or_default()
    }

    pub fn cycle_combo(&mut self, effect: i32, effects: &ComboEffects) {
        criteria::cycle(&mut self.combos, effect);
        self.settle_combos(effects);
    }

    pub fn settle_combos(&mut self, effects: &ComboEffects) {
        self.combos.retain(|effect, rule| rule.is_set() && effects.units.contains_key(effect));
        self.combo_units = self.combos.keys().filter_map(|effect| effects.units.get(effect).map(|units| (*effect, units.clone()))).collect();
    }

    pub fn clear(&mut self) {
        *self = Self { is_open: self.is_open, ..Self::default() };
    }

    pub fn is_active(&self) -> bool {
        let has_icons = self.identities.values().any(|rule| rule.is_set());
        let has_rarities = self.rarities.iter().any(|rule| rule.is_set());
        let has_forms = self.forms.iter().any(|rule| rule.is_set());
        let normal_talent_required = self.talent_mode == TalentFilterMode::Only;
        let ultra_talent_required = self.ultra_talent_mode == TalentFilterMode::Only;
        let has_stat_ranges = self.stat_ranges.values().any(RangeInput::is_active);
        let has_combos = self.combos.values().any(|rule| rule.is_set());

        has_icons || has_rarities || has_forms || normal_talent_required || ultra_talent_required || has_stat_ranges || has_combos
    }
}
