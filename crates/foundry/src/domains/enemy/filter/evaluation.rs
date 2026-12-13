use codex::combat::{get_ability, Entity, Faction, Identity};

use crate::domains::enemy::filter::{EnemyFilterState, ATTACK_TYPE_IDENTITIES};
use crate::domains::enemy::scanner::EnemyEntry;
use crate::systems::combat::criteria::{attributes_hold, Sections, Tally};
use crate::systems::combat::registry::{Magnification, StatContext, ENEMY_STATS_REGISTRY};
use crate::systems::combat::NameBook;
use crate::systems::treasure::Bonus;

fn get_stat_value(s: &Entity, stat: &str, anim_frames: Option<i32>, magnification: Magnification, treasure: &Bonus) -> i32 {
    let reg_name = match stat {
        "Atk Cycle (f)" => "Atk Cycle",
        _ => stat,
    };

    ENEMY_STATS_REGISTRY.iter()
        .find(|d| d.name == reg_name)
        .map_or(0, |def| (def.get_value)(&StatContext::enemy(s, anim_frames, magnification, treasure)))
}

pub fn get_identity_name(identity: Identity, names: &NameBook) -> String {
    names.ability(identity, Faction::Enemy).to_string()
}

pub fn entity_passes_filter(enemy: &EnemyEntry, filter: &EnemyFilterState, treasure: &Bonus) -> bool {
    passes_at(enemy, filter, target_magnification(filter).unwrap_or_default(), treasure)
}

pub(crate) fn target_magnification(filter: &EnemyFilterState) -> Option<Magnification> {
    filter.mag_input.trim().parse::<i32>().ok().map(Magnification::even)
}

pub(crate) fn passes_at(enemy: &EnemyEntry, filter: &EnemyFilterState, magnification: Magnification, treasure: &Bonus) -> bool {
    let stats = &enemy.stats;
    let mut ranged = Tally::default();

    for (stat_name, range) in filter.stat_ranges.iter().filter(|(_, range)| range.is_active()) {
        let val = f64::from(get_stat_value(stats, stat_name, enemy.atk_anim_frames, magnification, treasure));

        ranged.note(range.rule, range.holds(val, val));
    }

    if !ranged.passes() {
        return false;
    }

    let mut sections = Sections::default();

    for (identity, rule) in filter.identities.iter().filter(|(_, rule)| rule.is_set()) {
        let ability_def = get_ability(*identity);
        let has_inherent = ability_def.is_some_and(|def| !(def.attributes)(stats).is_empty());
        let held = has_inherent && attributes_hold(ability_def, stats, filter.adv_ranges.get(identity), treasure);

        sections.note(Some(*identity), ATTACK_TYPE_IDENTITIES.contains(identity), *rule, held);
    }

    sections.meets() && !sections.barred()
}
