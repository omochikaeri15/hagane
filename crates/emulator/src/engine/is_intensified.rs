use crate::{Fault, ops};

use super::{AppContext, Entity};

const FREEZE: i32 = 0;
const SLOW: i32 = 1;
const KNOCKBACK: i32 = 2;
const WARP: i32 = 3;
const CURSE: i32 = 4;
const DRAIN: i32 = 5;

pub fn is_intensified(ctx: &AppContext, faction: i32, slot: i32, effect: i32) -> Result<bool, Fault> {
    let held = ctx.i32_at(AppContext::entity_field(faction, slot, Entity::INTENSITY_EFFECT))?;
    let hp = ctx.i32_at(AppContext::entity_field(faction, slot, Entity::HP))?;
    let max_hp = ctx.i32_at(AppContext::entity_field(faction, slot, Entity::MAX_HP))?;
    let scaled = max_hp.wrapping_mul(ctx.i32_at(AppContext::entity_field(
        faction,
        slot,
        Entity::INTENSITY_THRESHOLD,
    ))?);

    if hp > ops::div_100(scaled as i64) as i32 {
        return Ok(false);
    }

    let max_hp = ctx.i32_at(AppContext::entity_field(faction, slot, Entity::MAX_HP))?;
    let scaled = max_hp.wrapping_mul(ctx.i32_at(AppContext::entity_field(
        faction,
        slot,
        Entity::INTENSITY_THRESHOLD,
    ))?);

    if scaled < 0x64 {
        return Ok(false);
    }

    if effect != -1 {
        return Ok(held == -1 || held == effect);
    }

    let case = held.wrapping_add(1) as u32;

    if case <= 1
        && ctx.i32_at(AppContext::entity_field(faction, slot, Entity::WEAKEN_CHANCE))? != 0
    {
        return Ok(true);
    }

    let mut step = if case > 0x20 {
        match held {
            0x3c => CURSE,
            0x53 => DRAIN,
            _ => return Ok(false),
        }
    } else {
        match case {
            0 | 3 => FREEZE,
            4 => SLOW,
            0xd => KNOCKBACK,
            0x20 => WARP,
            _ => return Ok(false),
        }
    };

    if step == FREEZE {
        if ctx.i32_at(AppContext::entity_field(faction, slot, Entity::FREEZE_CHANCE))? != 0 {
            return Ok(true);
        }

        if held != -1 {
            return Ok(false);
        }

        step = SLOW;
    }

    if step == SLOW {
        if ctx.i32_at(AppContext::entity_field(faction, slot, Entity::SLOW_CHANCE))? != 0 {
            return Ok(true);
        }

        if held != -1 {
            return Ok(false);
        }

        step = KNOCKBACK;
    }

    if step == KNOCKBACK {
        if ctx.i32_at(AppContext::entity_field(faction, slot, Entity::KNOCKBACK_CHANCE))? != 0 {
            return Ok(true);
        }

        if held != -1 {
            return Ok(false);
        }

        step = WARP;
    }

    if step == WARP {
        if ctx.i32_at(AppContext::entity_field(faction, slot, Entity::WARP_CHANCE))? != 0 {
            return Ok(true);
        }

        if held != -1 {
            return Ok(false);
        }

        step = CURSE;
    }

    if step == CURSE {
        if ctx.i32_at(AppContext::entity_field(faction, slot, Entity::CURSE_CHANCE))? != 0 {
            return Ok(true);
        }

        if held != -1 {
            return Ok(false);
        }
    }

    Ok(ctx.i32_at(AppContext::entity_field(faction, slot, Entity::DRAIN_CHANCE))? != 0)
}
