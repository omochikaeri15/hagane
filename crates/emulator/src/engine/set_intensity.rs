use crate::Fault;

use super::{AppContext, Entity};

pub fn set_intensity(
    ctx: &mut AppContext,
    faction: i32,
    slot: i32,
    threshold: i32,
    effect: i32,
    chance: i32,
    duration: i32,
) -> Result<(), Fault> {
    ctx.set_i32_at(
        AppContext::entity_field(faction, slot, Entity::INTENSITY_THRESHOLD),
        threshold,
    )?;
    ctx.set_i32_at(
        AppContext::entity_field(faction, slot, Entity::INTENSITY_EFFECT),
        effect,
    )?;
    ctx.set_i32_at(
        AppContext::entity_field(faction, slot, Entity::INTENSITY_CHANCE),
        chance,
    )?;
    ctx.set_i32_at(
        AppContext::entity_field(faction, slot, Entity::INTENSITY_DURATION),
        duration,
    )
}
