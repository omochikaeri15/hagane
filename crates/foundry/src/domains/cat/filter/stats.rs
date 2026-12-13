use codex::cat::unit::UnitBuy;
use codex::combat::Entity;
use tracing::trace;

use crate::domains::cat::filter::CatFilterState;
use crate::domains::cat::scanner::CatEntry;
use crate::systems::combat::criteria::Tally;
use crate::systems::combat::registry::{StatContext, CAT_STATS_REGISTRY};
use crate::systems::treasure::Bonus;

fn get_stat_value(battle_stats: &Entity, stat_name: &str, animation_frames: Option<i32>, unitbuy: Option<&UnitBuy>, treasure: &Bonus) -> i32 {
    let registry_name = match stat_name {
        "Cooldown (f)" => "Cooldown",
        "Atk Cycle (f)" => "Atk Cycle",
        _ => stat_name,
    };

    CAT_STATS_REGISTRY.iter()
        .find(|stat_definition| stat_definition.name == registry_name)
        .map_or(0, |definition| (definition.get_value)(&StatContext::cat(battle_stats, animation_frames, unitbuy, treasure)))
}

pub(crate) fn weigh_stats(
    cat: &CatEntry,
    form_index: usize,
    filter: &CatFilterState,
    stats_min: &Entity,
    stats_max: &Entity,
    treasure: &Bonus
) -> Tally {
    let animation_frames = cat.atk_anim_frames[form_index];
    let unitbuy_ref = Some(&cat.unitbuy);
    let mut tally = Tally::default();
    trace!("evaluating statistical filters");

    for (stat_name, target_range) in filter.stat_ranges.iter().filter(|(_, range)| range.is_active()) {
        let value_a = get_stat_value(stats_min, stat_name, animation_frames, unitbuy_ref, treasure);
        let value_b = get_stat_value(stats_max, stat_name, animation_frames, unitbuy_ref, treasure);

        tally.note(target_range.rule, target_range.holds(f64::from(value_a.min(value_b)), f64::from(value_a.max(value_b))));
    }

    tally
}
