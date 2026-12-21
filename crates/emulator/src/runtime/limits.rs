use crate::engine::{
    AppContext, ENEMY_ROW_CAPACITY, ENEMY_ROWS, EX_MAP_CAPACITY, EX_MAPS, ITEM_CAPACITY, ITEMS, LABEL_SPARES, Limits, NEG5_MAPS, TALENT_GROUPS, UNIT_CAPACITY,
    UNITS,
};

const ENEMY_ROW_GROUP: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostLimits {
    pub units: usize,
    pub enemy_rows: usize,
    pub talent_groups: usize,
    pub ex_maps: usize,
    pub neg5_maps: usize,
    pub items: usize,
}

pub fn set_limits(ctx: &mut AppContext, host: HostLimits) -> HostLimits {
    let applied = HostLimits {
        units: host.units.clamp(UNITS, UNIT_CAPACITY),
        enemy_rows: host.enemy_rows.next_multiple_of(ENEMY_ROW_GROUP).clamp(ENEMY_ROWS, ENEMY_ROW_CAPACITY),
        talent_groups: host.talent_groups.max(TALENT_GROUPS),
        ex_maps: host.ex_maps.clamp(EX_MAPS, EX_MAP_CAPACITY),
        neg5_maps: host.neg5_maps.max(NEG5_MAPS),
        items: host.items.clamp(ITEMS, ITEM_CAPACITY),
    };

    ctx.limits = Limits {
        units: applied.units as i32,
        enemy_rows: applied.enemy_rows as i32,
        talent_groups: applied.talent_groups as i32,
        ex_maps: applied.ex_maps as i32,
        neg5_maps: applied.neg5_maps as i32,
        items: applied.items as i32,
    };

    ctx.label_texts.resize(applied.units + LABEL_SPARES, None);

    applied
}
