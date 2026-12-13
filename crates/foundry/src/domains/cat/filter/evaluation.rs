use std::collections::HashMap;

use tracing::trace;

use crate::domains::cat::filter::icons::{weigh_icons, TalentBuilds};
use crate::domains::cat::filter::stats::weigh_stats;
use crate::domains::cat::filter::{CatFilterState, RangeInput, Rule, TalentFilterMode};
use crate::domains::cat::game::stats::apply_level;
use crate::domains::cat::game::talents::apply_talent_stats;
use crate::domains::cat::level;
use crate::domains::cat::scanner::CatEntry;
use crate::systems::combat::criteria::Tally;
use crate::systems::treasure::Bonus;

#[derive(Clone, Copy)]
struct Wanted {
    normal_talents: bool,
    ultra_talents: bool,
    stats: bool,
    icons: bool,
}

impl Wanted {
    fn of(filter: &CatFilterState) -> Self {
        Self {
            normal_talents: filter.talent_mode == TalentFilterMode::Only,
            ultra_talents: filter.ultra_talent_mode == TalentFilterMode::Only,
            stats: filter.stat_ranges.values().any(RangeInput::is_active),
            icons: filter.icons.values().any(|rule| rule.is_set()),
        }
    }

    fn nothing(self) -> bool {
        !self.normal_talents && !self.ultra_talents && !self.stats && !self.icons
    }
}

#[derive(Clone, Copy, Default)]
struct Verdict {
    meets: bool,
    barred: bool,
}

pub fn entity_passes_filter(cat: &CatEntry, filter: &CatFilterState, treasure: &Bonus) -> bool {
    if !combos_pass(cat, filter) || !rarity_passes(cat, filter) {
        return false;
    }

    let unwanted = filter.forms.iter().zip(cat.forms).any(|(rule, exists)| *rule == Rule::Reject && exists);

    if unwanted {
        return false;
    }

    let wanted = Wanted::of(filter);
    let scoped = filter.forms.iter().any(|rule| matches!(rule, Rule::Require | Rule::Allow));
    let verdicts: [Verdict; 4] = std::array::from_fn(|form_index| {
        let viewed = cat.forms[form_index] && (!scoped || filter.forms[form_index].is_set());

        if !viewed {
            return Verdict::default();
        }

        if wanted.nothing() { Verdict { meets: true, barred: false } } else { weigh_form(cat, form_index, filter, treasure, wanted) }
    });

    if verdicts.iter().any(|verdict| verdict.barred) {
        return false;
    }

    if !scoped {
        return verdicts.iter().any(|verdict| verdict.meets);
    }

    let mut tally = Tally::default();

    for (rule, verdict) in filter.forms.iter().zip(verdicts) {
        tally.note(*rule, verdict.meets);
    }

    tally.passes()
}

fn combos_pass(cat: &CatEntry, filter: &CatFilterState) -> bool {
    let mut tally = Tally::default();

    for (effect, rule) in &filter.combos {
        tally.note(*rule, filter.combo_units.get(effect).is_some_and(|units| units.contains(&cat.id)));
    }

    tally.passes()
}

fn rarity_passes(cat: &CatEntry, filter: &CatFilterState) -> bool {
    let held = usize::try_from(cat.unitbuy.rarity).ok();
    let mut tally = Tally::default();

    for (rarity_index, rule) in filter.rarities.iter().copied().enumerate() {
        tally.note(rule, held == Some(rarity_index));
    }

    tally.passes()
}

fn weigh_form(cat: &CatEntry, form_index: usize, filter: &CatFilterState, treasure: &Bonus, wanted: Wanted) -> Verdict {
    let Some(Some(raw_stats)) = cat.stats.get(form_index) else {
        return Verdict::default();
    };

    if !check_talent_presence_only(cat, form_index, wanted.normal_talents, wanted.ultra_talents) {
        return Verdict::default();
    }

    if !wanted.stats && !wanted.icons {
        return Verdict { meets: true, barred: false };
    }

    trace!(cat_id = cat.id, form = form_index, "evaluating entity form filter tree");

    let filter_level = level::within(filter.level_input.parse::<i32>().unwrap_or(50), cat.unitbuy.level_caps());
    let base_leveled = apply_level(raw_stats, cat.curve.as_ref(), filter_level, treasure);

    let mut state_normal = base_leveled.clone();
    let mut state_ultra = base_leveled.clone();
    let mut stats_min = base_leveled.clone();
    let mut stats_max = base_leveled.clone();

    let has_talent_data = form_index >= 2 && cat.talent_data.is_some();

    if has_talent_data
        && let Some(talent_data) = cat.talent_data.as_ref() {
        let mut min_levels = HashMap::new();
        let mut max_levels = HashMap::new();
        let mut normal_map = HashMap::new();
        let mut ultra_map = HashMap::new();

        for (talent_index, talent_group) in talent_data.groups.iter().enumerate() {
            let is_ultra_talent = talent_group.limit == 1;
            let current_mode = if is_ultra_talent { filter.ultra_talent_mode } else { filter.talent_mode };
            let talent_id_key = talent_index as u8;

            if current_mode == TalentFilterMode::Only {
                min_levels.insert(talent_id_key, talent_group.max_level);
                max_levels.insert(talent_id_key, talent_group.max_level);
            } else if current_mode == TalentFilterMode::Consider {
                max_levels.insert(talent_id_key, talent_group.max_level);
            }

            if is_ultra_talent {
                ultra_map.insert(talent_id_key, talent_group.max_level);
            } else {
                normal_map.insert(talent_id_key, talent_group.max_level);
                ultra_map.insert(talent_id_key, talent_group.max_level);
            }
        }

        state_normal = apply_talent_stats(&base_leveled, talent_data, &normal_map);
        state_ultra = apply_talent_stats(&base_leveled, talent_data, &ultra_map);
        stats_min = apply_talent_stats(&base_leveled, talent_data, &min_levels);
        stats_max = apply_talent_stats(&base_leveled, talent_data, &max_levels);
    }

    let builds = TalentBuilds { base: &base_leveled, normal: &state_normal, ultra: &state_ultra };
    let ranged = weigh_stats(cat, form_index, filter, &stats_min, &stats_max, treasure);
    let sections = weigh_icons(cat, form_index, filter, &builds, treasure);

    Verdict { meets: ranged.meets() && sections.meets(), barred: ranged.barred() || sections.barred() }
}

fn check_talent_presence_only(cat: &CatEntry, form_index: usize, require_normal: bool, require_ultra: bool) -> bool {
    if !require_normal && !require_ultra {
        return true;
    }

    let mut has_any_normal = false;
    let mut has_any_ultra = false;

    if form_index >= 2
        && let Some(talent_data) = cat.talent_data.as_ref() {
        for talent_group in &talent_data.groups {
            if talent_group.limit == 1 {
                has_any_ultra = true;
            } else {
                has_any_normal = true;
            }
        }
    }

    if require_normal && require_ultra {
        return has_any_normal || has_any_ultra;
    }

    if require_normal {
        return has_any_normal;
    }

    has_any_ultra
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::Arc;

    use codex::cat::unit::{LevelCurve, UnitBuy, UnitEvolve};
    use codex::combat::{Entity, Faction, Identity};

    use crate::domains::cat::combo::ComboEffects;
    use crate::systems::combat::registry::{get_display_def, AbilityIcon};

    use super::*;

    fn cat(id: u32, rarity: i32, held: &[Entity]) -> CatEntry {
        let mut forms = [false; 4];
        let mut stats: [Option<Entity>; 4] = Default::default();

        for (slot, entity) in held.iter().enumerate() {
            forms[slot] = true;
            stats[slot] = Some(entity.clone());
        }

        CatEntry {
            id,
            image_path: None,
            banner_paths: Default::default(),
            deploy_icon_paths: Default::default(),
            names: Default::default(),
            description: Default::default(),
            forms,
            stats,
            curve: Some(LevelCurve { increments: vec![20; 10] }),
            atk_anim_frames: Default::default(),
            egg_ids: None,
            talent_data: None,
            unitbuy: UnitBuy { rarity, ..UnitBuy::default() },
            evolve_text: UnitEvolve::default(),
            talent_costs: Arc::default(),
            skill_descriptions: Arc::default(),
        }
    }

    fn icon(identity: Identity) -> AbilityIcon {
        get_display_def(identity).icon
    }

    fn ruled(rules: &[(Identity, Rule)]) -> CatFilterState {
        CatFilterState { icons: rules.iter().map(|(identity, rule)| (icon(*identity), *rule)).collect(), ..CatFilterState::default() }
    }

    fn plain() -> Entity {
        Entity { faction: Faction::Cat, hitpoints: 1000, trait_red: 1, ..Entity::default() }
    }

    fn freezer() -> Entity {
        Entity { faction: Faction::Cat, hitpoints: 1000, area_attack: 1, trait_floating: 1, freeze_chance: 100, freeze_duration: 90, ..Entity::default() }
    }

    // The report this fixes: a stat bar is read against the treasures handed in with the
    // call, so no edit to the filter can leave it on bare stats.
    #[test]
    fn a_stat_range_counts_the_treasure() {
        let unit = cat(1, 0, &[plain()]);
        let mut filter = CatFilterState { level_input: "1".into(), ..CatFilterState::default() };

        filter.stat_ranges.entry("Hitpoints").or_default().set_min("2000".into());

        let mut treasure = Bonus::default();
        treasure.cat_health = 150;

        assert!(!entity_passes_filter(&unit, &filter, &Bonus::default()));
        assert!(entity_passes_filter(&unit, &filter, &treasure));
    }

    #[test]
    fn green_orange_and_red_each_do_their_part() {
        let unit = cat(1, 0, &[plain(), freezer()]);
        let passes = |filter: &CatFilterState| entity_passes_filter(&unit, filter, &Bonus::default());

        assert!(passes(&ruled(&[(Identity::Freeze, Rule::Require)])));
        assert!(!passes(&ruled(&[(Identity::Freeze, Rule::Require), (Identity::Slow, Rule::Require)])));
        assert!(passes(&ruled(&[(Identity::Freeze, Rule::Allow), (Identity::Slow, Rule::Allow)])));
        assert!(!passes(&ruled(&[(Identity::Slow, Rule::Allow), (Identity::Weaken, Rule::Allow)])));

        // Red takes the whole unit out when any form in view has it, so the second form's
        // freeze counts until the forms are narrowed to the first.
        let mut barred = ruled(&[(Identity::Freeze, Rule::Reject)]);
        assert!(!passes(&barred));

        barred.forms[0] = Rule::Allow;
        assert!(passes(&barred));

        // Green still asks one form to carry everything: no single form is both.
        assert!(!passes(&ruled(&[(Identity::Freeze, Rule::Require), (Identity::TraitRed, Rule::Require)])));
    }

    // Orange only competes inside its own section, so "red or floating" and "freeze or slow"
    // both have to be met, each by one of its own.
    #[test]
    fn each_section_keeps_its_own_or() {
        let unit = cat(1, 0, &[plain(), freezer()]);
        let passes = |filter: &CatFilterState| entity_passes_filter(&unit, filter, &Bonus::default());

        let traits = [(Identity::TraitRed, Rule::Allow), (Identity::TraitFloating, Rule::Allow)];
        let either = ruled(&[traits[0], traits[1], (Identity::Freeze, Rule::Allow), (Identity::Slow, Rule::Allow)]);
        let neither = ruled(&[traits[0], traits[1], (Identity::Slow, Rule::Allow), (Identity::Weaken, Rule::Allow)]);

        assert!(passes(&either));
        assert!(!passes(&neither));
    }

    #[test]
    fn forms_and_rarities_take_rules_too() {
        let unit = cat(1, 4, &[plain(), freezer()]);
        let passes = |filter: &CatFilterState| entity_passes_filter(&unit, filter, &Bonus::default());
        let with = |edit: &dyn Fn(&mut CatFilterState)| {
            let mut filter = CatFilterState::default();
            edit(&mut filter);

            filter
        };

        assert!(passes(&with(&|filter| filter.rarities[4] = Rule::Require)));
        assert!(!passes(&with(&|filter| filter.rarities[4] = Rule::Reject)));
        assert!(passes(&with(&|filter| { filter.rarities[4] = Rule::Allow; filter.rarities[5] = Rule::Allow; })));
        assert!(!passes(&with(&|filter| { filter.rarities[4] = Rule::Require; filter.rarities[5] = Rule::Require; })));

        assert!(!passes(&with(&|filter| filter.forms[1] = Rule::Reject)));
        assert!(passes(&with(&|filter| filter.forms[2] = Rule::Reject)));
        assert!(!passes(&with(&|filter| filter.forms[2] = Rule::Require)));
        assert!(passes(&with(&|filter| { filter.forms[1] = Rule::Allow; filter.forms[2] = Rule::Allow; })));
    }

    #[test]
    fn combo_rules_follow_membership() {
        let effects = ComboEffects { units: [(7, HashSet::from([1])), (8, HashSet::from([2]))].into(), ..ComboEffects::default() };
        let unit = cat(1, 0, &[plain()]);
        let cycled = |effect: i32, times: usize| {
            let mut filter = CatFilterState::default();

            for _ in 0..times {
                filter.cycle_combo(effect, &effects);
            }

            filter
        };

        assert!(entity_passes_filter(&unit, &cycled(7, 1), &Bonus::default()));
        assert!(!entity_passes_filter(&unit, &cycled(8, 1), &Bonus::default()));
        assert!(!entity_passes_filter(&unit, &cycled(7, 3), &Bonus::default()));
        assert!(entity_passes_filter(&unit, &cycled(8, 3), &Bonus::default()));
        assert!(!cycled(7, 4).is_active());
    }
}
