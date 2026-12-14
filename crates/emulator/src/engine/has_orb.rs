use crate::Fault;

use super::{AppContext, get_equipped_orb, is_roguelike_map};

pub fn has_orb(ctx: &mut AppContext, unit_id: i32, ability: i32) -> Result<bool, Fault> {
    if is_roguelike_map(ctx, -1, -1)? {
        return Ok(false);
    }

    let mut slot = 0i32;

    loop {
        let slot_count = if ctx.orb_store.slot_counts.contains_key(&unit_id) {
            ctx.orb_store.slot_counts.get(&unit_id).map(|row| row.count).ok_or(Fault::key_not_found(unit_id as i64))?
        } else {
            0
        };

        if slot >= slot_count {
            return Ok(slot < slot_count);
        }

        let orb_index = get_equipped_orb(ctx, unit_id, slot)?;

        if orb_index != -1 {
            let orb = ctx
                .orb_store
                .orbs
                .get(orb_index as i64 as usize)
                .ok_or(Fault::index_out_of_range(orb_index as i64, ctx.orb_store.orbs.len() as i64))?;

            if orb.ability == ability {
                return Ok(slot < slot_count);
            }
        }

        slot += 1;
    }
}
