use crate::Fault;

use super::{AppContext, Entity, is_intensified};

pub fn intensified_chance(
    ctx: &AppContext,
    faction: i32,
    slot: i32,
    effect: i32,
    chance: i32,
) -> Result<i32, Fault> {
    if chance == 0 {
        return Ok(0);
    }

    if !is_intensified(ctx, faction, slot, effect)? {
        return Ok(chance);
    }

    Ok(chance.wrapping_add(ctx.i32_at(AppContext::entity_field(
        faction,
        slot,
        Entity::INTENSITY_CHANCE,
    ))?))
}
