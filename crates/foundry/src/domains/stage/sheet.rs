use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use codex::cat::unit::UnitBuy;
use codex::chapter::Category;
use codex::chapter::map::{BonusType, Growth, LockSkipDataEntry, Pace, RARITY_COUNT, RuleEffect, RuleType, ScoreBonusMapEntry, SpecialRulesMapEntry};
use codex::chapter::stage::{BossType, EnemyAmount, RewardStructure, ScatCpuSetting};
use codex::common::{BreakHandling, strip_html_tags};
use tracing::warn;

use crate::Vfs;
use crate::common::context::GlobalContext;
use crate::domains::cat::orbs;
use crate::domains::enemy::scanner::{self as enemy_scanner, EnemyEntry};
use crate::systems::combat::registry::Magnification;
use crate::systems::statblock::{StageContinuation, StageCrown, StageDrop, StageDropTable, StageGround, StageIcon, StageMaterial, StageMaterials, StageNote, StagePlate, StageSheet, StageSpawn};
use crate::systems::treasure;

use super::continuation;
use super::treasure::DropArt;
use super::{GlobalStageId, Map, Stage, cost, files, materials, restrictions, treasure as drops};

const ENEMY_COLUMN: u16 = 4;
const COUNT_COLUMN: u16 = 5;
const MAG_COLUMN: u16 = 9;
const BASE_COLUMN: u16 = 6;
const SPAWN_COLUMN: u16 = 6;
const RESPAWN_COLUMN: u16 = 9;
const LAYER_COLUMN: u16 = 6;
const BOSS_COLUMN: u16 = 8;
const SCORE_COLUMN: u16 = 5;
const KILLS_COLUMN: u16 = 5;
const MATERIAL_ROW: usize = 4;
const MATERIAL_HALF: usize = 8;
const UNLIMITED_RULE: i32 = -2;
const SILENT_SWITCH: u32 = 100;
const RARITY_NAMES: [&str; RARITY_COUNT] = ["Normal", "Special", "Rare", "Super Rare", "Uber Rare", "Legend Rare"];

pub struct Subject<'a> {
    pub stage: &'a Stage,
    pub map: &'a Map,
    pub stages: &'a HashMap<GlobalStageId, Stage>,
    pub crown: u8,
    pub enemies: &'a HashMap<u32, EnemyEntry>,
    pub drop_charas: &'a HashMap<u32, u32>,
    pub unit_buys: &'a HashMap<u32, UnitBuy>,
    pub lock_skips: &'a HashMap<u32, LockSkipDataEntry>,
    pub cpu: &'a ScatCpuSetting,
    pub ctx: GlobalContext<'a>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Savings {
    pub war_funds: i32,
    pub expenses: i32,
}

pub fn stacked(name: &str) -> String {
    let mut words = name.split_whitespace();

    match (words.next(), words.next(), words.next()) {
        (Some(first), Some(second), None) => format!("{first}\n{second}"),
        _ => name.to_owned(),
    }
}

fn dash_unless(shown: bool, text: impl FnOnce() -> String) -> String {
    if shown { text() } else { "-".to_owned() }
}

fn span(low: impl ToString, high: impl ToString, suffix: &str, joint: &str) -> String {
    let (low, high) = (low.to_string(), high.to_string());

    if low == high { format!("{low}{suffix}") } else { format!("{low}{suffix}{joint}{high}{suffix}") }
}

fn base(stage: &Stage, width: usize) -> (String, String) {
    if stage.anim_base_id != 0 {
        return ("Base Enemy".to_owned(), format!("{:0width$}-E", stage.anim_base_id.saturating_sub(2)));
    }

    ("Base Img".to_owned(), stage.base_id.to_string())
}

fn skip(subject: &Subject<'_>) -> String {
    let stage = subject.stage;
    let excluded = stage
        .category
        .global_map_id(stage.map_id)
        .is_some_and(|global| subject.lock_skips.get(&global).is_some_and(|entry| entry.excluded_map_id == global));

    if excluded {
        return "N/A".to_owned();
    }

    let consumed = subject.cpu.super_cpu_consume_amount;

    dash_unless(consumed > 0, || format!("{consumed} CPUs"))
}

fn treasure_rule(drop_rule: i32) -> &'static str {
    match drop_rule {
        1 | 2 => "First Drop Once",
        -2..=0 => "Unlimited",
        -3 => "Guaranteed (Once)",
        -4 => "Guaranteed (Unlimited)",
        _ => "Unknown Rule",
    }
}

fn filled(mut description: String, parameters: impl Iterator<Item = u32>) -> String {
    for parameter in parameters {
        description = description.replacen("%d", &parameter.to_string(), 1);
    }

    description
}

fn rule_parameters(rule: &RuleType) -> &[u32] {
    match rule {
        RuleType::TrustFund(parameters)
        | RuleType::CooldownEquality(parameters)
        | RuleType::LineupLimit(parameters)
        | RuleType::RarityLimit(parameters)
        | RuleType::CheapLabor(parameters)
        | RuleType::CatCost(parameters)
        | RuleType::CatProduction(parameters)
        | RuleType::TotalDeployLimit(parameters)
        | RuleType::MoreThanOne(parameters)
        | RuleType::MegaCatCannon(parameters)
        | RuleType::UniformMotion(parameters)
        | RuleType::CompoundingCost(parameters)
        | RuleType::Fever(parameters)
        | RuleType::Unknown(_, parameters) => parameters,
    }
}

fn bonus_parameters(bonus: &BonusType) -> &[u32] {
    match bonus {
        BonusType::Weaken(parameters)
        | BonusType::Freeze(parameters)
        | BonusType::Slow(parameters)
        | BonusType::Knockback(parameters)
        | BonusType::StrongAttack(parameters)
        | BonusType::MassiveDamage(parameters)
        | BonusType::StrongDefense(parameters)
        | BonusType::Resist(parameters)
        | BonusType::Unknown(_, parameters) => parameters,
    }
}

fn rule_title(rule: &RuleType) -> String {
    match rule {
        RuleType::TrustFund(parameters) => format!("Trust Fund {parameters:?}"),
        RuleType::CooldownEquality(parameters) => format!("Cooldown Equality {parameters:?}"),
        RuleType::LineupLimit(parameters) => format!("Lineup Limit {parameters:?}"),
        RuleType::RarityLimit(parameters) => format!("Rarity Limit {parameters:?}"),
        RuleType::CheapLabor(parameters) => format!("Cheap Labor {parameters:?}"),
        RuleType::CatCost(parameters) => format!("Cat Cost {parameters:?}"),
        RuleType::CatProduction(parameters) => format!("Cat Production {parameters:?}"),
        RuleType::TotalDeployLimit(parameters) => format!("Total Deploy Limit {parameters:?}"),
        RuleType::MoreThanOne(parameters) => format!("More Than One {parameters:?}"),
        RuleType::MegaCatCannon(parameters) => format!("Mega Cat Cannon {parameters:?}"),
        RuleType::UniformMotion(parameters) => format!("Uniform Motion {parameters:?}"),
        RuleType::CompoundingCost(parameters) => format!("Compounding Cost {parameters:?}"),
        RuleType::Fever(parameters) => format!("Fever {parameters:?}"),
        RuleType::Unknown(id, parameters) => format!("Unknown Rule {id} {parameters:?}"),
    }
}

fn by_rarity(values: &[u32; RARITY_COUNT], idle: Option<u32>, suffix: &str) -> String {
    let [first, rest @ ..] = values;

    if rest.iter().all(|value| value == first) {
        return format!("{first}{suffix} for every rarity");
    }

    RARITY_NAMES.iter().zip(values).filter(|(_, value)| Some(**value) != idle).map(|(name, value)| format!("{name} {value}{suffix}")).collect::<Vec<_>>().join(", ")
}

fn rarities(mask: u32) -> String {
    let held: Vec<&str> = RARITY_NAMES.iter().enumerate().filter(|(bit, _)| mask >> bit & 1 != 0).map(|(_, name)| *name).collect();

    match held.len() {
        0 => "no rarity".to_owned(),
        RARITY_COUNT => "every rarity".to_owned(),
        _ => held.join(", "),
    }
}

fn pace(pace: Pace) -> Option<String> {
    match pace {
        Pace::Unchanged => None,
        Pace::Fixed(speed) => Some(speed.to_string()),
        Pace::Scaled(percent) => Some(format!("{percent}%")),
    }
}

fn speed(cats: Pace, enemies: Pace) -> String {
    match (pace(cats), pace(enemies)) {
        (Some(cats), Some(enemies)) if cats == enemies => format!("Speed: {cats} for cats and enemies"),
        (None, None) => "Speed: unchanged".to_owned(),
        (cats, enemies) => cats.map(|cats| format!("Cat Speed: {cats}")).into_iter().chain(enemies.map(|enemies| format!("Enemy Speed: {enemies}"))).collect::<Vec<_>>().join("\n"),
    }
}

#[derive(Clone, Copy)]
struct Fund {
    money: i32,
    cooldown: i32,
}

fn rule_line(rule: &RuleType, fund: Option<Fund>) -> String {
    match rule.effect() {
        RuleEffect::TrustFund => fund.map_or_else(|| rule_title(rule), |fund| format!("Trust Funds: {}\nStarting Cooldown: {}%", fund.money, fund.cooldown)),
        RuleEffect::Cooldown(frames) => format!("Cooldown: {frames}f for every unit"),
        RuleEffect::LineupCaps(caps) => format!("Lineup Limit: {}", by_rarity(&caps, None, "")),
        RuleEffect::DeployCaps(caps) if caps == [0; RARITY_COUNT] => "Deploy Limit: none".to_owned(),
        RuleEffect::DeployCaps(caps) => format!("Deploy Limit: {} at once", by_rarity(&caps, Some(0), "")),
        RuleEffect::FlatCost(cost) => format!("Deploy Cost: {cost}¢ for every unit"),
        RuleEffect::CostPercent(percents) => format!("Deploy Cost: {}", by_rarity(&percents, Some(100), "%")),
        RuleEffect::CooldownPercent(percents) => format!("Cooldown: {}", by_rarity(&percents, Some(100), "%")),
        RuleEffect::TotalDeploys(cap) => format!("Total Deploys: {cap}"),
        RuleEffect::ExtraDeploys { rarity_mask, extra, gap } => format!("Extra Deploys: +{extra} for {}, {gap}f apart", rarities(rarity_mask)),
        RuleEffect::CannonPercent(percent) => format!("Cat Cannon Damage: {percent}%"),
        RuleEffect::Speed { cats, enemies } => speed(cats, enemies),
        RuleEffect::CompoundingCost { growth: Growth::OfCost, percent, cap } => format!("Deploy Cost: +{percent}% of its cost per deploy, up to {cap}¢"),
        RuleEffect::CompoundingCost { growth: Growth::OfLast, percent, cap } => format!("Deploy Cost: +{percent}% of its last cost per deploy, up to {cap}¢"),
        RuleEffect::CompoundingCost { growth: Growth::Held, cap, .. } => format!("Deploy Cost: up to {cap}¢"),
        RuleEffect::Fever { points, length, rule } => format!("Fever: every {points} points, for {length}f\nDuring Fever, {}", rule_line(&rule, None)),
        RuleEffect::Unread => rule_title(rule),
    }
}

fn rule_lines(rule: &SpecialRulesMapEntry, savings: Savings, squad_recast: Option<i32>) -> String {
    let fund = rule.trust_fund(savings.war_funds, savings.expenses).zip(rule.starting_cooldown(squad_recast)).map(|(money, cooldown)| Fund { money, cooldown });

    rule.rules.iter().map(|held| rule_line(held, fund)).collect::<Vec<_>>().join("\n")
}

pub fn special_rule(rule: &SpecialRulesMapEntry, ctx: &GlobalContext<'_>, savings: Savings) -> String {
    let key = if rule.explanation_label.is_empty() {
        rule.name_label.trim().strip_suffix("Name").map(|prefix| format!("{prefix}Explanation")).unwrap_or_default()
    } else {
        rule.explanation_label.clone()
    };
    let raw = if key.is_empty() { "" } else { ctx.localizable.lookup(&key).unwrap_or_default() };
    let description = strip_html_tags(raw, BreakHandling::Space);

    if description.is_empty() {
        if !key.is_empty() {
            warn!(key = %key, name_label = %rule.name_label, "missing localization for special rule explanation, falling back to raw enum parsing");
        }

        return rule_lines(rule, savings, ctx.param.battle_squad_recast);
    }

    filled(description, rule.rules.iter().flat_map(|held| rule_parameters(held).iter().copied()))
}

fn score_bonus(bonus: &ScoreBonusMapEntry, ctx: &GlobalContext<'_>) -> String {
    let key = if bonus.explanation_label.is_empty() { &bonus.name_label } else { &bonus.explanation_label };
    let description = strip_html_tags(ctx.localizable.lookup(key).unwrap_or_default(), BreakHandling::Space);

    if description.is_empty() {
        return format!("\u{3010}{key}\u{3011} Localization data missing.");
    }

    filled(description, bonus.bonuses.iter().flat_map(|held| bonus_parameters(held).iter().copied()))
}

fn information(subject: &Subject<'_>) -> [Vec<String>; 4] {
    let stage = subject.stage;
    let (vfs, items) = (&subject.ctx.vault.vfs, &subject.ctx.vault.vds.items);
    let hitpoints = stage.base_hitpoints(subject.crown.saturating_add(1));
    let dojo = matches!(stage.category, Category::DojoRankingEvents | Category::DojoHallOfInitiates);
    let (health_header, health) = if dojo { ("Time Limit", dash_unless(stage.time_limit != 0, || format!("{}m", stage.time_limit))) } else { ("Base HP", hitpoints.to_string()) };
    let energy = cost::resolve_cost(stage, items, vfs);
    let (base_header, base_value) = base(stage, enemy_scanner::vault_width(subject.ctx.vault));
    let boss_music = boss_track(stage).map_or_else(|| "-".to_owned(), |track| track.to_string());
    let owned = |labels: [&str; 7]| labels.map(str::to_owned).to_vec();

    [
        owned([health_header, "Width", &energy.header, "XP", "Boss Guard", "Max Enemy", "Respawn"]),
        vec![
            health,
            stage.width.to_string(),
            energy.value,
            stage.xp.to_string(),
            dash_unless(stage.is_base_indestructible, || "Active".to_owned()),
            stage.max_enemies.to_string(),
            span(stage.min_spawn, stage.max_spawn, "f", " ~ "),
        ],
        owned([&base_header, "Background", "Music", "Boss Music", "Difficulty", "CPU Skip", "Continues"]),
        vec![
            base_value,
            stage.background_id.to_string(),
            stage.init_track.to_string(),
            boss_music,
            dash_unless(stage.difficulty != 0, || format!("\u{2605}{}", stage.difficulty)),
            skip(subject),
            if stage.is_no_continues { "No" } else { "Yes" }.to_owned(),
        ],
    ]
}

fn material_drops(subject: &Subject<'_>) -> Option<StageMaterials> {
    let held = subject.map.drop_items.as_ref().filter(|held| held.has_materials())?;
    let (vfs, items) = (&subject.ctx.vault.vfs, &subject.ctx.vault.vds.items);
    let mut chunks = Vec::new();

    for (half, chances) in held.material_drops.chunks(MATERIAL_HALF).enumerate().take(2) {
        if chances.iter().all(|chance| *chance == 0) {
            continue;
        }

        for (row, chunk) in chances.chunks(MATERIAL_ROW).enumerate() {
            let offset = half * MATERIAL_HALF + row * MATERIAL_ROW;

            chunks.push(
                chunk
                    .iter()
                    .enumerate()
                    .map(|(slot, chance)| {
                        let drop = materials::resolve(vfs, offset + slot, *chance, items);

                        StageMaterial { name: drop.name, icon: drop.art.file().map(|path| vfs.source(path)), odds: materials::odds(held, offset + slot), empty: *chance == 0 }
                    })
                    .collect(),
            );
        }
    }

    Some(StageMaterials { heading: materials::heading(held, subject.stage, subject.crown), chunks })
}

fn drop_row(subject: &Subject<'_>, faces: &OnceCell<orbs::Faces>, left: String, item: u32, amount: u32) -> StageDrop {
    let vault = subject.ctx.vault;
    let vfs = &vault.vfs;
    let resolved = drops::resolve_drop(vault, subject.ctx.names, item, amount, subject.drop_charas, subject.unit_buys);
    let icon = match &resolved.art {
        DropArt::Missing => None,
        DropArt::File(path) => Some(StageIcon::File(vfs.source(path))),
        DropArt::Orb(orb) => vault.vds.cats.orbs(vfs).get(*orb as usize).and_then(|held| faces.get_or_init(|| orbs::Faces::load(vfs)).face(held)).map(StageIcon::Drawn),
    };

    StageDrop { left, icon, name: resolved.name, amount: resolved.amount_display }
}

fn drop_tables(subject: &Subject<'_>) -> Vec<StageDropTable> {
    let rewards = &subject.stage.rewards;
    let rule = match rewards {
        RewardStructure::Treasure { drop_rule, .. } => *drop_rule,
        RewardStructure::Timed { .. } => UNLIMITED_RULE,
        RewardStructure::None => return Vec::new(),
    };
    let faces = OnceCell::new();
    let rolled: Vec<StageDrop> = rewards
        .drops()
        .iter()
        .zip(rewards.odds())
        .filter(|(_, held)| held.first > 0.0 || held.repeat > 0.0)
        .map(|(drop, held)| drop_row(subject, &faces, drops::odds(held), drop.item_id, drop.amount))
        .collect();
    let mut tables = Vec::new();

    if !rolled.is_empty() {
        tables.push(StageDropTable { title: format!("Treasure | {}", treasure_rule(rule)), first_header: "Chance".to_owned(), rows: rolled });
    }

    if let RewardStructure::Timed { scores, .. } = rewards
        && !scores.is_empty()
    {
        let rows = scores.iter().map(|score| drop_row(subject, &faces, score.score.to_string(), score.item_id, score.amount)).collect();

        tables.push(StageDropTable { title: "Timed Score Rewards".to_owned(), first_header: "Score".to_owned(), rows });
    }

    tables
}

fn continuations(subject: &Subject<'_>) -> Vec<StageContinuation> {
    let vfs = &subject.ctx.vault.vfs;

    continuation::resolve(subject.stage, subject.stages, vfs)
        .into_iter()
        .map(|held| StageContinuation { chance: held.chance, plate: StagePlate { image: held.banner.as_deref().map(|path| vfs.source(path)), name: held.name } })
        .collect()
}

fn notes(subject: &Subject<'_>) -> Vec<StageNote> {
    let mut notes = Vec::new();
    let restricted = restrictions::parse_restrictions(subject.stage, subject.crown as i8, subject.ctx);

    if !restricted.is_empty() {
        notes.push(StageNote { title: "Restrictions".to_owned(), lines: restricted });
    }

    if let Some(rule) = &subject.map.special_rules {
        let mut lines = vec![special_rule(rule, &subject.ctx, Savings::default())];

        if !subject.map.invalid_combos.is_empty() {
            lines.push(format!("Disabled Combos: {} total", subject.map.invalid_combos.len()));
        }

        notes.push(StageNote { title: "Rules".to_owned(), lines });
    }

    if let Some(bonus) = &subject.map.score_bonuses {
        notes.push(StageNote { title: "Score Bonus".to_owned(), lines: vec![score_bonus(bonus, &subject.ctx)] });
    }

    notes
}

fn ground(subject: &Subject<'_>) -> StageGround {
    let stage = subject.stage;
    let crowns = subject.crown.saturating_add(1);
    let chapter = treasure::chapter(&stage.category, stage.map_id);
    let scored = stage.enemies.iter().any(|enemy| enemy.score > 0);
    let dojo = stage.enemies.iter().any(|enemy| enemy.base_hp_perc > 100);
    let split = stage.enemies.iter().any(|enemy| Magnification::spawned(stage, enemy, crowns).split());
    let mut headers = vec![
        ("Enemy".to_owned(), ENEMY_COLUMN),
        ("Count".to_owned(), COUNT_COLUMN),
        (if split { "Magnification %\n(HP% / ATK%)" } else { "Magnification %" }.to_owned(), MAG_COLUMN),
        (if dojo { "Dmg #" } else { "Base %" }.to_owned(), BASE_COLUMN),
        ("Spawn".to_owned(), SPAWN_COLUMN),
        ("Respawn".to_owned(), RESPAWN_COLUMN),
        ("Layer".to_owned(), LAYER_COLUMN),
        ("Boss".to_owned(), BOSS_COLUMN),
    ];

    if scored {
        headers.push(("Score".to_owned(), SCORE_COLUMN));
    }

    headers.push(("Kills".to_owned(), KILLS_COLUMN));

    let names = subject.ctx.vault.vds.enemies.names(&subject.ctx.vault.vfs);
    let width = enemy_scanner::vault_width(subject.ctx.vault);
    let alike = subject.ctx.vault.vds.enemies.twins(&subject.ctx.vault.vfs, subject.enemies);
    let spawned: HashSet<u32> = subject.stages.values().chain([stage]).flat_map(|held| held.enemies.iter().map(|spawn| spawn.enemy_id)).collect();
    let spawns = stage
        .enemies
        .iter()
        .map(|spawn| {
            let entry = subject.enemies.get(&spawn.enemy_id);
            let gap = entry.map_or(0, |entry| subject.ctx.treasure.weakening(&entry.stats, chapter));
            let (health, attack) = Magnification::spawned(stage, spawn, crowns).shown(gap);
            let single = spawn.amount == EnemyAmount::Limit(1);
            let mut cells = vec![
                match spawn.amount {
                    EnemyAmount::Infinite => "\u{221e}".to_owned(),
                    EnemyAmount::Limit(limit) => limit.to_string(),
                },
                span(health, attack, "%", " / "),
                if dojo { spawn.base_hp_perc.to_string() } else { dash_unless(spawn.base_hp_perc != 100, || format!("{}%", spawn.base_hp_perc)) },
                dash_unless(spawn.base_hp_perc == 100 || spawn.time_flag != 0, || format!("{}f", spawn.start_frame)),
                dash_unless(!single, || span(spawn.respawn_min, spawn.respawn_max, "f", " ~ ")),
                span(spawn.layer_min, spawn.layer_max, "", " ~ "),
                match spawn.boss_type {
                    BossType::None => "-",
                    BossType::Boss => "Boss",
                    BossType::ScreenShake => "Shake",
                    BossType::Unknown(_) => "Unknown",
                }
                .to_owned(),
            ];

            if scored {
                cells.push(dash_unless(spawn.score != 0, || spawn.score.to_string()));
            }

            cells.push(dash_unless(spawn.kill_count != 0, || spawn.kill_count.to_string()));

            StageSpawn {
                icon: entry.and_then(|entry| entry.icon_path.as_deref()).map(|path| subject.ctx.vault.vfs.source(path)),
                name: names.get(spawn.enemy_id as usize).filter(|name| !name.is_empty()).map(|name| stacked(name)),
                fallback: format!("{:0width$}", spawn.enemy_id),
                twin: alike.of(spawn.enemy_id).any(|other| spawned.contains(&other)),
                cells,
            }
        })
        .collect();

    StageGround { headers, spawns }
}

pub fn boss_track(stage: &Stage) -> Option<u32> {
    u32::try_from(stage.boss_track).ok().filter(|track| *track != stage.init_track && stage.bgm_change_percent != SILENT_SWITCH)
}

pub fn plates(stage: &Stage, map: &Map, vfs: &Vfs) -> (StagePlate, StagePlate) {
    let shown = |found: Option<PathBuf>| found.map(|path| vfs.source(&path));

    (
        StagePlate { image: shown(files::map_banner(vfs, &stage.category, stage.map_id)), name: map.name.clone() },
        StagePlate { image: shown(files::stage_banner(vfs, &stage.category, stage.map_id, stage.stage_id)), name: stage.name.clone() },
    )
}

pub fn build(subject: Subject<'_>) -> StageSheet {
    let (stage, map) = (subject.stage, subject.map);
    let (map_plate, stage_plate) = plates(stage, map, &subject.ctx.vault.vfs);
    let crowns = if stage.max_crowns > 1 {
        (0..stage.max_crowns).map(|crown| StageCrown { selected: crown == subject.crown, enabled: stage.target_crowns == -1 || stage.target_crowns as u8 == crown }).collect()
    } else {
        Vec::new()
    };
    let [headers_1, values_1, headers_2, values_2] = information(&subject);

    StageSheet {
        id: GlobalStageId { category: stage.category.clone(), map: stage.map_id, stage: stage.stage_id }.code(),
        crown: subject.crown,
        map: map_plate,
        stage: stage_plate,
        crowns,
        headers_1,
        values_1,
        headers_2,
        values_2,
        materials: material_drops(&subject),
        tables: drop_tables(&subject),
        continuations: continuations(&subject),
        notes: notes(&subject),
        ground: ground(&subject),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A fund with no text of its own reads as the money the battle starts with, saved balance included.
    #[test]
    fn a_bare_trust_fund_lists_its_starting_money() {
        let rule = SpecialRulesMapEntry { contents_type: 2, rules: vec![RuleType::TrustFund(vec![4500]), RuleType::CatProduction(vec![50])], ..SpecialRulesMapEntry::default() };

        let bidding = SpecialRulesMapEntry { contents_type: 3, rules: vec![RuleType::TrustFund(vec![1_000_000, 75])], ..SpecialRulesMapEntry::default() };

        assert_eq!(rule_lines(&rule, Savings::default(), Some(75)), "Trust Funds: 4500\nStarting Cooldown: 25%\nCat Production [50]");
        assert_eq!(rule_lines(&rule, Savings { war_funds: 900, expenses: 700 }, Some(75)), "Trust Funds: 5200\nStarting Cooldown: 25%\nCat Production [50]");
        assert_eq!(rule_lines(&bidding, Savings { war_funds: 900, expenses: 700 }, Some(10)), "Trust Funds: 1000000\nStarting Cooldown: 25%");
    }

    // With no text from the game, a rule says what it changes, and only the rarities it touches.
    #[test]
    fn a_rule_without_text_says_what_it_changes() {
        let line = |id, parameters: &[u32]| rule_line(&RuleType::from_parts(id, parameters.to_vec()), None);

        assert_eq!(line(1, &[500]), "Cooldown: 500f for every unit");
        assert_eq!(line(2, &[1, 1, 1, 1, 1, 1]), "Lineup Limit: 1 for every rarity");
        assert_eq!(line(3, &[0, 0, 0, 0, 2, 0]), "Deploy Limit: Uber Rare 2 at once");
        assert_eq!(line(4, &[10]), "Deploy Cost: 10¢ for every unit");
        assert_eq!(line(5, &[100, 30, 100, 50, 100, 100]), "Deploy Cost: Special 30%, Super Rare 50%");
        assert_eq!(line(6, &[70, 70, 70, 70, 70, 70]), "Cooldown: 70% for every rarity");
        assert_eq!(line(7, &[60]), "Total Deploys: 60");
        assert_eq!(line(8, &[16, 2, 60]), "Extra Deploys: +2 for Uber Rare, 60f apart");
        assert_eq!(line(8, &[63, 1, 60]), "Extra Deploys: +1 for every rarity, 60f apart");
        assert_eq!(line(9, &[10_000]), "Cat Cannon Damage: 10000%");
        assert_eq!(line(10, &[1, 12, 1, 12]), "Speed: 12 for cats and enemies");
        assert_eq!(line(10, &[2, 200, 0, 0]), "Cat Speed: 200%");
        assert_eq!(line(11, &[0, 200, 99_999]), "Deploy Cost: +200% of its cost per deploy, up to 99999¢");
        assert_eq!(line(12, &[0, 25_000, 600, 6, 0, 0, 0, 0, 0, 0]), "Fever: every 25000 points, for 600f\nDuring Fever, Cooldown: 0% for every rarity");
        assert_eq!(line(13, &[7]), "Unknown Rule 13 [7]");
    }
}
