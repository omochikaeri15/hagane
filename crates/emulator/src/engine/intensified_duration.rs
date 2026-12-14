use crate::Fault;

use super::{AppContext, Entity, is_intensified};

pub fn intensified_duration(
    ctx: &AppContext,
    faction: i32,
    slot: i32,
    effect: i32,
    duration: i32,
) -> Result<i32, Fault> {
    if duration == 0 {
        return Ok(0);
    }

    if !is_intensified(ctx, faction, slot, effect)? {
        return Ok(duration);
    }

    Ok(duration.wrapping_add(ctx.i32_at(AppContext::entity_field(
        faction,
        slot,
        Entity::INTENSITY_DURATION,
    ))?))
}
