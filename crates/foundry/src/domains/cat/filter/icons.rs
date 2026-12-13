use codex::combat::{Ability, Entity, Faction, REGISTRY};
use tracing::trace;

use crate::domains::cat::filter::{CatFilterState, TalentFilterMode, ATTACK_TYPE_ICONS};
use crate::domains::cat::scanner::CatEntry;
use crate::systems::combat::abilities::talent_grants;
use crate::systems::combat::criteria::{attributes_hold, Sections};
use crate::systems::combat::registry::{get_display_def, AbilityIcon};
use crate::systems::combat::NameBook;
use crate::systems::treasure::Bonus;

fn definition_for_icon(icon: &AbilityIcon) -> Option<&'static Ability> {
    REGISTRY.iter().find(|pure_definition| &get_display_def(pure_definition.identity).icon == icon)
}

pub fn get_icon_name(icon: &AbilityIcon, names: &NameBook) -> String {
    definition_for_icon(icon).map_or_else(
        || "Unknown".to_string(),
        |pure_definition| names.ability(pure_definition.identity, Faction::Cat).to_string(),
    )
}

pub(crate) struct TalentBuilds<'a> {
    pub(crate) base: &'a Entity,
    pub(crate) normal: &'a Entity,
    pub(crate) ultra: &'a Entity,
}

pub(crate) fn weigh_icons(
    cat: &CatEntry,
    form_index: usize,
    filter: &CatFilterState,
    builds: &TalentBuilds<'_>,
    treasure: &Bonus
) -> Sections {
    let mut sections = Sections::default();
    trace!("evaluating icon filters");

    for (target_icon, rule) in filter.icons.iter().filter(|(_, rule)| rule.is_set()) {
        let pure_ability_definition = definition_for_icon(target_icon);
        let has_inherent_ability = pure_ability_definition.is_some_and(|pure_def| !(pure_def.attributes)(builds.base).is_empty());

        let mut has_normal_talent = false;
        let mut has_ultra_talent = false;

        if form_index >= 2
            && let Some(talent_data) = cat.talent_data.as_ref() {
            for talent_group in &talent_data.groups {
                let matches_target_icon = pure_ability_definition.is_some_and(|pure_def| {
                    pure_def.talent_id.is_some_and(|talent_id| talent_grants(talent_group, talent_data.type_id, talent_id))
                });

                if matches_target_icon {
                    if talent_group.limit == 1 {
                        has_ultra_talent = true;
                    } else {
                        has_normal_talent = true;
                    }
                }
            }
        }

        let is_inherent_valid = filter.talent_mode != TalentFilterMode::Only && filter.ultra_talent_mode != TalentFilterMode::Only && has_inherent_ability;
        let is_normal_valid = filter.talent_mode != TalentFilterMode::Ignore && has_normal_talent;
        let is_ultra_valid = filter.ultra_talent_mode != TalentFilterMode::Ignore && has_ultra_talent;

        let ranges = filter.adv_ranges.get(target_icon);
        let held = [(is_inherent_valid, builds.base), (is_normal_valid, builds.normal), (is_ultra_valid, builds.ultra)]
            .into_iter()
            .any(|(valid, build)| valid && attributes_hold(pure_ability_definition, build, ranges, treasure));

        sections.note(pure_ability_definition.map(|pure_def| pure_def.identity), ATTACK_TYPE_ICONS.contains(target_icon), *rule, held);
    }

    sections
}
