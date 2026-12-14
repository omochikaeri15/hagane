use crate::Fault;

use super::{AppContext, has_fixed_lineup, is_roguelike_map};

pub fn apply_preset_treasures(ctx: &mut AppContext) -> Result<(), Fault> {
    let fixed = has_fixed_lineup(ctx, -1, -1, -1)?;
    let roguelike = is_roguelike_map(ctx, -1, -1)?;

    if fixed || roguelike {
        let source = if fixed {
            &ctx.fixed_lineup_store.treasure_values
        } else {
            &ctx.roguelike.lineup.treasure_values
        };
        let values: Vec<(i32, i32)> =
            source.iter().map(|(chapter, value)| (*chapter, *value)).collect();

        for (chapter, value) in values {
            for group in 0..0xbusize {
                if chapter == 3 {
                    continue;
                }

                let groups = ctx.treasure_store.get(chapter as i64 as usize).ok_or(
                    Fault::index_out_of_range(chapter as i64, 10),
                )?;
                let effect = groups
                    .get(group)
                    .ok_or(Fault::index_out_of_range(group as i64, groups.len() as i64))?
                    .effect;

                if (effect.wrapping_sub(7) as u32) < 2 {
                    continue;
                }

                ctx.set_i32_at(
                    AppContext::TREASURE_PROGRESS
                        .wrapping_add((chapter as i64 as usize).wrapping_mul(0x2c))
                        .wrapping_add(group * 4),
                    value,
                )?;
            }
        }
    }

    Ok(())
}
