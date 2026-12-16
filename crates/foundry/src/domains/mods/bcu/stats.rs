use std::collections::BTreeMap;

use codex::bcu::manifest::{Attack, EnemyData, Entity, Proc, Unit, UnitData};
use codex::cat::unit::UnitBuy;
use codex::cat::unitid;
use codex::combat::Column;
use codex::enemy::t_unit;
use tracing::warn;

use super::cells::Cells;
use super::talents::Base;
use super::{counted, Note};

const DELIMITER: char = ',';

const HITS: usize = 3;
const SURGE_STEP: i64 = 20;
const QUARTER: i64 = 4;
const HALF: i64 = 2;
const WHOLE: i64 = 100;
const BASE_DESTROYER: i64 = 300;
const MINI: i64 = 20;
const DIES_AFTER: i64 = 2;
const NO_SOUL: i64 = -1;

const TOUCH_GROUND: i32 = 1;

const AB_GOOD: i32 = 1;
const AB_RESIST: i32 = 1 << 1;
const AB_MASSIVE: i32 = 1 << 2;
const AB_ONLY: i32 = 1 << 3;
const AB_METALIC: i32 = 1 << 4;
const AB_WAVES: i32 = 1 << 5;
const AB_SNIPERI: i32 = 1 << 6;
const AB_TIMEI: i32 = 1 << 7;
const AB_GHOST: i32 = 1 << 8;
const AB_ZKILL: i32 = 1 << 9;
const AB_WKILL: i32 = 1 << 10;
const AB_GLASS: i32 = 1 << 11;
const AB_THEMEI: i32 = 1 << 12;
const AB_EKILL: i32 = 1 << 13;
const AB_IMUSW: i32 = 1 << 14;
const AB_RESISTS: i32 = 1 << 15;
const AB_MASSIVES: i32 = 1 << 16;
const AB_BAKILL: i32 = 1 << 17;
const AB_CKILL: i32 = 1 << 18;
const AB_CSUR: i32 = 1 << 19;
const AB_SKILL: i32 = 1 << 20;
const AB_VKILL: i32 = 1 << 21;

const KEPT: [&str; 7] = [
    "intensity_effect",
    "hitbox_position",
    "legacy_strong_against",
    "legacy_weak_against",
    "spawn_animation_type",
    "spawn_animation_flag",
    "use_gudetama_soul",
];

const SHARED: [&str; 34] = [
    "STRONG", "LETHAL", "IMUKB", "IMUSTOP", "IMUSLOW", "IMUWAVE", "IMUVOLC", "IMUWEAK", "IMUWARP", "IMUCURSE", "IMUSEAL",
    "IMUSUMMON", "IMUPOI", "IMUPOIATK", "IMUMOVING", "IMUCANNON", "IMUARMOR", "IMUSPEED", "CRITI", "COUNTER", "IMUATK",
    "DMGCUT", "DMGCAP", "BURROW", "REVIVE", "BARRIER", "DEMONSHIELD", "DEATHSURGE", "BSTHUNT", "SPIRIT", "SPEEDUP",
    "HPREGEN", "IMUBLAST", "CDDEC",
];

const SHARED_LATE: [&str; 2] = ["IMULETH", "IMUDELAY"];

const ENEMY_TRAITS: [(i32, &str); 17] = [
    (0, "trait_red"),
    (1, "trait_floating"),
    (2, "trait_dark"),
    (3, "trait_metal"),
    (4, "trait_angel"),
    (5, "trait_alien"),
    (6, "trait_zombie"),
    (7, "trait_aku"),
    (8, "trait_relic"),
    (9, "trait_traitless"),
    (10, "trait_eva"),
    (11, "trait_witch"),
    (12, "trait_colossus"),
    (13, "trait_behemoth"),
    (14, "trait_sage"),
    (15, "trait_kaijin"),
    (16, "trait_dojo"),
];

const CAT_TRAITS: [(i32, &str); 12] = [
    (0, "trait_red"),
    (1, "trait_floating"),
    (2, "trait_dark"),
    (3, "trait_metal"),
    (4, "trait_angel"),
    (5, "trait_alien"),
    (6, "trait_zombie"),
    (7, "trait_aku"),
    (8, "trait_relic"),
    (9, "trait_traitless"),
    (10, "trait_eva"),
    (11, "trait_witch"),
];

const COMMON_ITEMS: [&str; 26] = [
    "KB", "STOP", "SLOW", "CRIT", "ATKBASE", "WAVE", "MINIWAVE", "WEAK", "STRONG", "LETHAL", "IMUWAVE", "IMUKB", "IMUSTOP",
    "IMUSLOW", "IMUWEAK", "WARP", "IMUWARP", "CURSE", "IMUCURSE", "SATK", "IMUATK", "VOLC", "MINIVOLC", "IMUVOLC", "BLAST",
    "IMUBLAST",
];

const ENEMY_ITEMS: [&str; 7] = ["BURROW", "REVIVE", "BARRIER", "POIATK", "DEMONSHIELD", "DEATHSURGE", "DELAY"];

const CAT_ITEMS: [&str; 8] = ["BOUNTY", "BREAK", "IMUPOIATK", "SHIELDBREAK", "BSTHUNT", "METALKILL", "IMUDELAY", "CDDEC"];

const ONLY_FLAGS: [(i32, &str); 4] = [
    (AB_SNIPERI, "sniper immunity"),
    (AB_TIMEI, "time stop immunity"),
    (AB_GHOST, "ghost"),
    (AB_THEMEI, "theme immunity"),
];

struct Powers<'a> {
    rep: Option<&'a Proc>,
    hit: Option<&'a Proc>,
}

impl Powers<'_> {
    fn shared(item: &str) -> bool {
        SHARED.contains(&item) || SHARED_LATE.contains(&item)
    }

    fn source(&self, item: &str) -> Option<&Proc> {
        if Self::shared(item) { self.rep } else { self.hit }
    }

    fn value(&self, item: &str, field: &str) -> i64 {
        self.source(item).map_or(0, |held| held.value(item, field))
    }

    fn held(&self) -> Vec<&str> {
        let mut items = own(self.rep, true);

        items.extend(own(self.hit, false));
        items
    }
}

fn own(held: Option<&Proc>, shared: bool) -> Vec<&str> {
    held.map_or_else(Vec::new, |held| held.items().filter(|item| Powers::shared(item) == shared).collect())
}

struct Sheet<'a> {
    columns: &'a [Column],
    values: BTreeMap<usize, i64>,
    only: Vec<String>,
    notes: Vec<Note>,
    missing: Vec<&'static str>,
}

impl<'a> Sheet<'a> {
    fn new(columns: &'a [Column]) -> Self {
        let values = columns
            .iter()
            .filter(|column| !KEPT.contains(&column.field))
            .map(|column| (column.index, absent(column)))
            .collect();

        Self { columns, values, only: Vec::new(), notes: Vec::new(), missing: Vec::new() }
    }

    fn put(&mut self, field: &'static str, value: i64) {
        match self.columns.iter().find(|column| column.field == field) {
            Some(column) => {
                self.values.insert(column.index, value);
            }
            None => self.missing.push(field),
        }
    }

    fn flag(&mut self, field: &'static str, on: bool) {
        self.put(field, i64::from(on));
    }

    fn note(&mut self, text: String) {
        self.notes.push(Note { text: format!("Stats: {text}"), grave: false });
    }

    fn immune(&mut self, field: &'static str, powers: &Powers<'_>, item: &str, named: &str) {
        let share = powers.value(item, "mult");

        self.flag(field, share >= WHOLE);

        if share > 0 && share < WHOLE {
            self.only.push(format!("{share}% {named} resistance"));
        }
    }

    fn close(mut self) -> (BTreeMap<usize, i64>, Vec<Note>) {
        if !self.missing.is_empty() {
            warn!(fields = ?self.missing, "A BCU stat names a column the table does not have");
        }

        if !self.only.is_empty() {
            let text = format!("only BCU has {}", self.only.join(", "));

            self.note(text);
        }

        (self.values, self.notes)
    }
}

fn absent(column: &Column) -> i64 {
    column.default.parse().unwrap_or(0)
}

fn glass(entity: &Entity) -> bool {
    entity.abi & AB_GLASS != 0
}

fn powers(entity: &Entity) -> (Powers<'_>, [bool; HITS], usize) {
    let rep = entity.rep.as_ref().map(|rep| &rep.proc);
    let hits = entity.atks.listed();

    if entity.common {
        return (Powers { rep, hit: rep }, [true; HITS], 0);
    }

    let loaded = |hit: &&Attack| hit.proc.items().any(|item| !Powers::shared(item));
    let chosen = hits.iter().copied().find(|hit| loaded(hit));
    let mut flags = [false; HITS];
    let mut odd = 0;

    for (at, hit) in hits.iter().enumerate() {
        let same = chosen.is_some_and(|chosen| chosen.proc == hit.proc);

        match flags.get_mut(at) {
            Some(flag) => *flag = same,
            None => continue,
        }

        if !same && loaded(hit) {
            odd += 1;
        }
    }

    (Powers { rep, hit: chosen.map(|hit| &hit.proc) }, flags, odd)
}

fn hits(sheet: &mut Sheet<'_>, entity: &Entity, flags: [bool; HITS]) {
    const DAMAGE: [&str; HITS] = ["attack_1_damage", "attack_2_damage", "attack_3_damage"];
    const TIME: [&str; HITS] = ["time_until_attack_1", "time_until_attack_2", "time_until_attack_3"];
    const ABILITIES: [&str; HITS] = ["attack_1_abilities", "attack_2_abilities", "attack_3_abilities"];
    const LONG: [(&str, &str, &str); 2] = [
        ("long_distance_2_flag", "long_distance_2_anchor", "long_distance_2_span"),
        ("long_distance_3_flag", "long_distance_3_anchor", "long_distance_3_span"),
    ];

    let listed = entity.atks.listed();
    let first = listed.first().copied();
    let mut elapsed = 0i64;

    for at in 0..HITS {
        let hit = listed.get(at).copied();

        elapsed += hit.map_or(0, |hit| i64::from(hit.pre));
        sheet.put(DAMAGE[at], hit.map_or(0, |hit| i64::from(hit.atk)));
        sheet.put(TIME[at], if hit.is_some() { elapsed } else { 0 });
        sheet.flag(ABILITIES[at], hit.is_some() && flags[at]);
    }

    sheet.flag("area_attack", first.is_some_and(|hit| hit.range));
    sheet.put("long_distance_1_anchor", first.map_or(0, |hit| i64::from(hit.ld0)));
    sheet.put("long_distance_1_span", first.map_or(0, |hit| i64::from(hit.ld1) - i64::from(hit.ld0)));

    for (at, (flag, anchor, span)) in LONG.into_iter().enumerate() {
        let own = listed.get(at + 1).copied().filter(|hit| first.is_some_and(|first| (hit.ld0, hit.ld1) != (first.ld0, first.ld1)));

        sheet.flag(flag, own.is_some());
        sheet.put(anchor, own.map_or(0, |hit| i64::from(hit.ld0)));
        sheet.put(span, own.map_or(0, |hit| i64::from(hit.ld1) - i64::from(hit.ld0)));
    }

    if listed.len() > HITS {
        sheet.note(format!("the game takes 3 hits, {} left out", counted(listed.len() - HITS, "more hit")));
    }

    if listed.iter().take(HITS).any(|hit| first.is_some_and(|first| hit.range != first.range)) {
        sheet.note("the game has one area flag for every hit, the first hit's was used".to_owned());
    }

    let special = |hit: &&Attack| hit.dire != 1 || hit.count != -1 || hit.targ != TOUCH_GROUND || hit.alt != 0 || hit.movement != 0 || hit.special_trait;

    if listed.iter().any(special) {
        sheet.only.push("hit direction, count, target or movement rules".to_owned());
    }
}

fn surge(sheet: &mut Sheet<'_>, powers: &Powers<'_>) {
    let item = if powers.value("VOLC", "prob") == 0 && powers.value("MINIVOLC", "prob") != 0 { "MINIVOLC" } else { "VOLC" };
    let near = powers.value(item, "dis_0");

    sheet.put("surge_chance", powers.value(item, "prob"));
    sheet.put("surge_spawn_anchor", near * QUARTER);
    sheet.put("surge_spawn_span", (powers.value(item, "dis_1") - near) * QUARTER);
    sheet.put("surge_level", powers.value(item, "time") / SURGE_STEP);
    sheet.flag("mini_surge_flag", item == "MINIVOLC");

    if item == "MINIVOLC" && powers.value(item, "mult") != MINI {
        sheet.only.push(format!("a {}% mini surge", powers.value(item, "mult")));
    }
}

fn wave(sheet: &mut Sheet<'_>, powers: &Powers<'_>) {
    let item = if powers.value("WAVE", "prob") == 0 && powers.value("MINIWAVE", "prob") != 0 { "MINIWAVE" } else { "WAVE" };

    sheet.put("wave_chance", powers.value(item, "prob"));
    sheet.put("wave_level", powers.value(item, "lv"));
    sheet.flag("mini_wave_flag", item == "MINIWAVE");

    if item == "MINIWAVE" && powers.value(item, "multi") != MINI {
        sheet.only.push(format!("a {}% mini wave", powers.value(item, "multi")));
    }
}

fn shared(sheet: &mut Sheet<'_>, entity: &Entity, traits: &[(i32, &'static str)], handled: &[&str]) {
    let (powers, flags, odd) = powers(entity);
    let cooldown = i64::from(entity.tba).abs();

    sheet.put("hitpoints", i64::from(entity.hp));
    sheet.put("knockbacks", i64::from(entity.hb));
    sheet.put("speed", i64::from(entity.speed));
    sheet.put("standing_range", i64::from(entity.range));
    sheet.put("hitbox_width", i64::from(entity.width));
    sheet.put("attack_cooldown", cooldown / HALF);
    sheet.put("attack_count_total", i64::from(entity.loops));
    sheet.put("attack_count_state", if glass(entity) { DIES_AFTER } else { 0 });

    if cooldown % HALF != 0 {
        sheet.note(format!("the game counts the wait between attacks in twos, {cooldown} became {}", cooldown - 1));
    }

    let soul = entity.death.as_ref();

    sheet.put("soul_animation_type", soul.filter(|soul| soul.vanilla()).map_or(NO_SOUL, |soul| i64::from(soul.id)));

    if soul.is_some_and(|soul| !soul.vanilla()) {
        sheet.note("the death soul is the pack's own, none was set".to_owned());
    }

    for (_, field) in traits {
        sheet.put(field, 0);
    }

    for held in entity.traits.iter().filter(|held| held.vanilla()) {
        match traits.iter().find(|(id, _)| *id == held.id) {
            Some((_, field)) => sheet.put(field, 1),
            None => sheet.only.push(format!("trait {}", held.id)),
        }
    }

    hits(sheet, entity, flags);

    if odd > 0 {
        sheet.note(format!("abilities differ on {}, the game shares one set", counted(odd, "hit")));
    }

    sheet.put("knockback_chance", powers.value("KB", "prob"));
    sheet.put("freeze_chance", powers.value("STOP", "prob"));
    sheet.put("freeze_duration", powers.value("STOP", "time"));
    sheet.put("slow_chance", powers.value("SLOW", "prob"));
    sheet.put("slow_duration", powers.value("SLOW", "time"));
    sheet.put("critical_chance", powers.value("CRIT", "prob"));
    sheet.flag("base_destroyer", powers.value("ATKBASE", "mult") != 0);
    wave(sheet, &powers);
    sheet.put("weaken_chance", powers.value("WEAK", "prob"));
    sheet.put("weaken_duration", powers.value("WEAK", "time"));
    sheet.put("weaken_to", powers.value("WEAK", "mult"));
    sheet.put("strengthen_threshold", powers.value("STRONG", "health"));
    sheet.put("strengthen_boost", powers.value("STRONG", "mult"));
    sheet.put("survive", powers.value("LETHAL", "prob"));
    sheet.immune("wave_immune", &powers, "IMUWAVE", "wave");
    sheet.flag("wave_block", entity.abi & AB_WAVES != 0);
    sheet.immune("knockback_immune", &powers, "IMUKB", "knockback");
    sheet.immune("freeze_immune", &powers, "IMUSTOP", "freeze");
    sheet.immune("slow_immune", &powers, "IMUSLOW", "slow");
    sheet.immune("weaken_immune", &powers, "IMUWEAK", "weaken");
    sheet.put("warp_chance", powers.value("WARP", "prob"));
    sheet.put("warp_duration", powers.value("WARP", "time"));
    sheet.put("warp_distance_anchor", powers.value("WARP", "dis") * QUARTER);
    sheet.put("warp_distance_span", powers.value("WARP", "dis_1") * QUARTER);
    sheet.immune("warp_immune", &powers, "IMUWARP", "warp");
    sheet.put("curse_chance", powers.value("CURSE", "prob"));
    sheet.put("curse_duration", powers.value("CURSE", "time"));
    sheet.immune("curse_immune", &powers, "IMUCURSE", "curse");
    sheet.put("savage_blow_chance", powers.value("SATK", "prob"));
    sheet.put("savage_blow_boost", powers.value("SATK", "mult"));
    sheet.put("dodge_chance", powers.value("IMUATK", "prob"));
    sheet.put("dodge_duration", powers.value("IMUATK", "time"));
    surge(sheet, &powers);
    sheet.immune("surge_immune", &powers, "IMUVOLC", "surge");
    sheet.flag("counter_surge", entity.abi & AB_CSUR != 0);

    let near = powers.value("BLAST", "dis_0");

    sheet.put("explosion_chance", powers.value("BLAST", "prob"));
    sheet.put("explosion_spawn_anchor", near * QUARTER);
    sheet.put("explosion_spawn_span", (powers.value("BLAST", "dis_1") - near) * QUARTER);
    sheet.immune("explosion_immune", &powers, "IMUBLAST", "explosion");

    let base = powers.value("ATKBASE", "mult");

    if base != 0 && base != BASE_DESTROYER {
        sheet.only.push(format!("a {base}% base destroyer"));
    }

    let stray: Vec<String> = powers
        .held()
        .into_iter()
        .filter(|item| !COMMON_ITEMS.contains(item) && !handled.contains(item))
        .map(str::to_lowercase)
        .collect();

    sheet.only.extend(stray);
    sheet.only.extend(ONLY_FLAGS.iter().filter(|(bit, _)| entity.abi & bit != 0).map(|(_, named)| (*named).to_owned()));

    let extras = [&entity.rev, &entity.res, &entity.bur, &entity.resu, &entity.revi, &entity.glas, &entity.cntr];

    if extras.iter().any(|held| held.is_some()) {
        sheet.only.push("attacks on death, burrow, revive or counter".to_owned());
    }

    if entity.touch != TOUCH_GROUND {
        sheet.only.push("its own touch rules".to_owned());
    }

    let reach = entity.atks.listed().first().map_or(0, |hit| hit.ld0);

    if entity.base != 0 && entity.base != entity.range && entity.base != reach {
        sheet.only.push(format!("a detection range of {}", entity.base));
    }
}

fn enemy_sheet(data: &EnemyData) -> Sheet<'static> {
    let mut sheet = Sheet::new(t_unit::COLUMNS);
    let entity = &data.entity;

    shared(&mut sheet, entity, &ENEMY_TRAITS, &ENEMY_ITEMS);

    let (powers, _, _) = powers(entity);

    sheet.put("cash_drop", i64::from(data.drop));
    sheet.put("trait_starred_alien", i64::from(data.star));
    sheet.put("burrow_amount", powers.value("BURROW", "count"));
    sheet.put("burrow_distance", powers.value("BURROW", "dis") * QUARTER);
    sheet.put("revive_count", powers.value("REVIVE", "count"));
    sheet.put("revive_time", powers.value("REVIVE", "time"));
    sheet.put("revive_hp", powers.value("REVIVE", "health"));
    sheet.put("barrier_hitpoints", powers.value("BARRIER", "health"));
    sheet.put("toxic_chance", powers.value("POIATK", "prob"));
    sheet.put("toxic_damage", powers.value("POIATK", "mult"));
    sheet.put("shield_hitpoints", powers.value("DEMONSHIELD", "hp"));
    sheet.put("shield_regen", powers.value("DEMONSHIELD", "regen"));

    let near = powers.value("DEATHSURGE", "dis_0");

    sheet.put("death_surge_chance", powers.value("DEATHSURGE", "prob"));
    sheet.put("death_surge_spawn_anchor", near * QUARTER);
    sheet.put("death_surge_spawn_span", (powers.value("DEATHSURGE", "dis_1") - near) * QUARTER);
    sheet.put("death_surge_level", powers.value("DEATHSURGE", "time") / SURGE_STEP);
    sheet.put("drain_chance", powers.value("DELAY", "prob"));
    sheet.put("drain_percent", powers.value("DELAY", "strength"));

    sheet
}

pub(super) fn enemy(table: &[u8], id: u32, data: &EnemyData) -> Result<(Vec<u8>, Vec<Note>), String> {
    let line = t_unit::HEADER_LINES + id as usize;
    let (values, notes) = enemy_sheet(data).close();

    Ok((rewrite(table, line, &values, t_unit::COLUMNS)?, notes))
}

pub(super) fn base(data: &UnitData) -> Base {
    let (powers, _, _) = powers(&data.entity);
    let held = |item: &str, field: &str| i32::try_from(powers.value(item, field)).unwrap_or_default();

    Base {
        weakens: held("WEAK", "prob") != 0,
        strengthens: held("STRONG", "health") != 0,
        surge_time: held("VOLC", "time"),
        mini_surge_time: held("MINIVOLC", "time"),
        behemoth: (held("BSTHUNT", "prob"), held("BSTHUNT", "time")),
    }
}

fn form_sheet(data: &UnitData) -> Sheet<'static> {
    let mut sheet = Sheet::new(unitid::COLUMNS);
    let entity = &data.entity;
    let has = |bit: i32| entity.abi & bit != 0;

    shared(&mut sheet, entity, &CAT_TRAITS, &CAT_ITEMS);

    let (powers, _, _) = powers(entity);

    sheet.put("eoc1_cost", i64::from(data.price));
    sheet.put("cooldown", i64::from(data.resp) / HALF);
    sheet.put("minimum_z_layer", i64::from(data.back));
    sheet.put("maximum_z_layer", i64::from(data.front));
    sheet.flag("strong_against", has(AB_GOOD));
    sheet.flag("resist", has(AB_RESIST));
    sheet.flag("massive_damage", has(AB_MASSIVE));
    sheet.flag("attack_only", has(AB_ONLY));
    sheet.flag("double_bounty", powers.value("BOUNTY", "mult") != 0);
    sheet.flag("is_metal", has(AB_METALIC));
    sheet.flag("zombie_killer", has(AB_ZKILL));
    sheet.flag("witch_killer", has(AB_WKILL));
    sheet.flag("boss_wave_immune", has(AB_IMUSW));
    sheet.put("barrier_breaker_chance", powers.value("BREAK", "prob"));
    sheet.flag("eva_killer", has(AB_EKILL));
    sheet.flag("insanely_tough", has(AB_RESISTS));
    sheet.flag("insane_damage", has(AB_MASSIVES));
    sheet.immune("toxic_immune", &powers, "IMUPOIATK", "toxic");
    sheet.put("shield_pierce_chance", powers.value("SHIELDBREAK", "prob"));
    sheet.flag("colossus_slayer", has(AB_BAKILL));
    sheet.flag("soulstrike", has(AB_CKILL));
    sheet.flag("behemoth_slayer", powers.value("BSTHUNT", "active") != 0);
    sheet.put("behemoth_dodge_chance", powers.value("BSTHUNT", "prob"));
    sheet.put("behemoth_dodge_duration", powers.value("BSTHUNT", "time"));
    sheet.flag("sage_slayer", has(AB_SKILL));
    sheet.put("metal_killer_percent", powers.value("METALKILL", "mult"));
    sheet.immune("drain_immune", &powers, "IMUDELAY", "drain");
    sheet.put("recharge_cut", powers.value("CDDEC", "mult"));
    sheet.put("conjure_unit_id", -1);

    if i64::from(data.resp) % HALF != 0 {
        sheet.note(format!("the game counts the recharge in twos, {} became {}", data.resp, data.resp - 1));
    }

    if has(AB_VKILL) {
        sheet.only.push("a slayer the game has no column for".to_owned());
    }

    sheet
}

pub(super) fn form(table: &[u8], form: usize, data: &UnitData) -> Result<(Vec<u8>, Vec<Note>), String> {
    let (values, notes) = form_sheet(data).close();

    Ok((rewrite(table, form, &values, unitid::COLUMNS)?, notes))
}

pub(super) fn caps(table: &[u8], id: u32, unit: &Unit) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(table).ok()?;
    let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
    let line = id as usize;
    let mut row = Cells::read(lines.get(line).copied()?, DELIMITER);
    let at = |field: &str| UnitBuy::COLUMNS.iter().find(|column| column.field == field).map(|column| column.index);

    for (field, value) in [("rarity", unit.rarity), ("level_cap_catseye", unit.max), ("level_cap_plus", unit.maxp)] {
        row.put(at(field)?, value.to_string());
    }

    let rebuilt = row.write(DELIMITER);

    lines[line] = &rebuilt;

    Some(lines.concat().into_bytes())
}

fn rewrite(table: &[u8], line: usize, values: &BTreeMap<usize, i64>, columns: &[Column]) -> Result<Vec<u8>, String> {
    let text = std::str::from_utf8(table).map_err(|_| "The table is not text".to_string())?;
    let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
    let held = lines.get(line).copied().ok_or_else(|| "The table has no row for this unit".to_string())?;

    let fallback = |index: usize| columns.iter().find(|column| column.index == index).map_or(0, absent);
    let reach = values.iter().filter(|(index, value)| **value != fallback(**index)).map(|(index, _)| index + 1).max().unwrap_or(0);
    let mut row = Cells::read(held, DELIMITER);

    row.grow(reach, |index| fallback(index).to_string());

    for (index, value) in values {
        if let Some(cell) = row.cells.get_mut(*index) {
            *cell = value.to_string();
        }
    }

    let rebuilt = row.write(DELIMITER);

    lines[line] = &rebuilt;

    Ok(lines.concat().into_bytes())
}

#[cfg(test)]
mod tests {
    use codex::bcu::manifest::{Enemy, Form};

    use super::*;

    fn cells(table: &[u8], line: usize) -> Vec<i64> {
        std::str::from_utf8(table)
            .expect("text")
            .lines()
            .nth(line)
            .expect("the row")
            .split("//")
            .next()
            .expect("cells")
            .trim()
            .trim_end_matches(',')
            .split(',')
            .map(|cell| cell.trim().parse().expect("a number"))
            .collect()
    }

    fn at(columns: &[Column], field: &str) -> usize {
        columns.iter().find(|column| column.field == field).expect("a named column").index
    }

    const ENEMY: &str = r#"{"de": {
        "hp": 900, "hb": 3, "speed": 10, "range": 140, "abi": 2080, "width": 320, "loop": -1,
        "death": {"pack": "000000", "id": 2},
        "traits": [{"pack": "000000", "id": 0}, {"pack": "000000", "id": 7}, {"pack": "abc", "id": 0}],
        "rep": {"proc": {
            "KB": {"prob": 30}, "WAVE": {"prob": 40, "lv": 3}, "IMUSLOW": {"mult": 100}, "IMUKB": {"mult": 50},
            "VOLC": {"prob": 20, "dis_0": 100, "dis_1": 300, "time": 60}, "BURROW": {"count": 1, "dis": 200},
            "WARP": {"prob": 10, "time": 30, "dis": 50, "dis_1": 75}, "SUMMON": {"prob": 100}
        }},
        "atks": {"pool": [{"atk": 50, "pre": 8, "range": true}, {"atk": 70, "pre": 4, "range": true, "ld0": 100, "ld1": 400}], "data": [0, 1, 0, 1]},
        "tba": 21, "base": 0, "touch": 1, "common": true, "star": 1, "drop": 25
    }}"#;

    // Row 2 of the table is enemy 0: two header lines come first.
    fn table() -> String {
        let second: Vec<&str> = (0..66).map(|at| if at == 62 { "8" } else { "5" }).collect();

        format!("header\nheader\n1,1,1,1,1,1,1,7,1,9,\n{}, //second\r\n", second.join(","))
    }

    #[test]
    fn an_enemy_lands_on_its_own_row_and_leaves_the_rest_alone() {
        let held: Enemy = serde_json::from_str(ENEMY).expect("an enemy");
        let (written, notes) = enemy(table().as_bytes(), 1, &held.de).expect("written");
        let text = std::str::from_utf8(&written).expect("text");
        let row = cells(&written, 3);
        let read = |field: &str| row.get(at(t_unit::COLUMNS, field)).copied().unwrap_or(0);

        assert!(text.starts_with("header\nheader\n1,1,1,1,1,1,1,7,1,9,\n"), "other rows keep their bytes");
        assert!(text.ends_with(", //second\r\n"), "the row keeps its comment and line break");

        assert_eq!((read("hitpoints"), read("knockbacks"), read("speed"), read("standing_range")), (900, 3, 10, 140));
        assert_eq!(read("attack_cooldown"), 10);
        assert_eq!((read("cash_drop"), read("trait_starred_alien"), read("soul_animation_type")), (25, 1, 2));
        assert_eq!((read("trait_red"), read("trait_aku"), read("trait_floating")), (1, 1, 0));
        assert_eq!((read("attack_1_damage"), read("attack_2_damage"), read("attack_3_damage")), (50, 70, 50));
        assert_eq!((read("time_until_attack_1"), read("time_until_attack_2"), read("time_until_attack_3")), (8, 12, 20));
        assert_eq!((read("attack_1_abilities"), read("attack_2_abilities"), read("attack_3_abilities")), (1, 1, 1));
        assert_eq!((read("long_distance_2_flag"), read("long_distance_2_anchor"), read("long_distance_2_span")), (1, 100, 300));
        assert_eq!(read("long_distance_3_flag"), 0);
        assert_eq!((read("knockback_chance"), read("wave_chance"), read("wave_level"), read("mini_wave_flag")), (30, 40, 3, 0));
        assert_eq!((read("slow_immune"), read("knockback_immune"), read("wave_block")), (1, 0, 1));
        assert_eq!((read("surge_chance"), read("surge_spawn_anchor"), read("surge_spawn_span"), read("surge_level")), (20, 400, 800, 3));
        assert_eq!((read("burrow_amount"), read("burrow_distance")), (1, 800));
        assert_eq!((read("warp_distance_anchor"), read("warp_distance_span")), (200, 300));
        assert_eq!(read("attack_count_state"), 2);
        assert_eq!((read("hitbox_position"), read("spawn_animation_flag")), (5, 8), "columns BCU has no word for stay");
        assert_eq!(read("freeze_chance"), 0, "an ability the pack lacks is cleared");

        let said: Vec<&str> = notes.iter().map(|note| note.text.as_str()).collect();

        assert!(said.iter().any(|note| note.contains("21 became 20")), "{said:?}");
        assert!(said.iter().any(|note| note.contains("1 more hit left out")), "{said:?}");
        assert!(said.iter().any(|note| note.contains("only BCU has") && note.contains("summon") && note.contains("50% knockback resistance")), "{said:?}");
        assert!(!said.iter().any(|note| note.contains("custom trait")), "{said:?}");
    }

    const FORM: &str = r#"{"fid": 1, "du": {
        "hp": 400, "hb": 2, "speed": 12, "range": 200, "abi": 131585, "width": 320, "loop": 3,
        "traits": [{"pack": "000000", "id": 5}],
        "rep": {"proc": {"STRONG": {"health": 50, "mult": 100}}},
        "atks": {"pool": [{"atk": 10, "pre": 5, "range": false, "proc": {"CRIT": {"prob": 5}}}, {"atk": 20, "pre": 5, "range": false, "proc": {}}], "data": [0, 1]},
        "tba": 40, "common": false, "price": 750, "resp": 300, "back": 2, "front": 7
    }}"#;

    // A cat's file holds one row per form and may be narrower than the table, so a row only
    // grows as far as its last value that is not the column's own default.
    #[test]
    fn a_form_lands_on_its_row_and_only_grows_as_far_as_it_must() {
        let held: Form = serde_json::from_str(FORM).expect("a form");
        let (written, notes) = form(b"\xef\xbb\xbf1,2,3\n9,9,9,9\n", 1, &held.du).expect("written");
        let text = std::str::from_utf8(&written).expect("text");
        let row = cells(&written, 1);
        let read = |field: &str| row.get(at(unitid::COLUMNS, field)).copied();

        assert!(text.starts_with("\u{feff}1,2,3\n400,2,12,10,20,200,750,150,"), "{text}");
        assert_eq!((read("minimum_z_layer"), read("maximum_z_layer")), (Some(2), Some(7)));
        assert_eq!((read("strong_against"), read("zombie_killer"), read("colossus_slayer")), (Some(1), Some(1), Some(1)));
        assert_eq!(read("trait_alien"), Some(1));
        assert_eq!((read("critical_chance"), read("strengthen_threshold"), read("strengthen_boost")), (Some(5), Some(50), Some(100)));
        assert_eq!((read("attack_1_abilities"), read("attack_2_abilities")), (Some(1), Some(0)), "only the first hit rolls");
        assert_eq!((read("attack_count_total"), read("soul_animation_type")), (Some(3), Some(-1)));
        assert_eq!(row.len(), at(unitid::COLUMNS, "colossus_slayer") + 1, "nothing past the last value that matters");
        assert!(notes.is_empty(), "{notes:?}");
    }

    #[test]
    fn every_stat_names_a_column_the_tables_have() {
        let held: Enemy = serde_json::from_str(ENEMY).expect("an enemy");
        let unit: Form = serde_json::from_str(FORM).expect("a form");

        assert_eq!(enemy_sheet(&held.de).missing, Vec::<&str>::new());
        assert_eq!(form_sheet(&unit.du).missing, Vec::<&str>::new());
    }

    // Rarity and the two level caps live in the unit's row of another table, which has no header.
    #[test]
    fn rarity_and_level_caps_land_on_the_units_row() {
        let unit = Unit { rarity: 4, max: 50, maxp: 70, ..Unit::default() };
        let row: Vec<String> = (0..60).map(|_| "1".to_owned()).collect();
        let table = format!("{}\n{}\n", row.join(","), row.join(","));
        let written = caps(table.as_bytes(), 1, &unit).expect("written");
        let cells = cells(&written, 1);

        assert_eq!((cells[13], cells[50], cells[51]), (4, 50, 70));
        assert_eq!(std::str::from_utf8(&written).expect("text").lines().next(), Some(row.join(",").as_str()));
        assert!(caps(table.as_bytes(), 9, &unit).is_none());
    }

    #[test]
    fn a_table_without_the_row_is_refused() {
        let held: Enemy = serde_json::from_str(ENEMY).expect("an enemy");

        assert!(enemy(b"header\nheader\n1,2,3\n", 5, &held.de).is_err());
    }
}
