use std::cmp::Reverse;
use std::collections::HashMap;

use codex::cat::unit::UnitBuy;
use codex::chapter::Stage;
use codex::chapter::stage::BattlegroundEntry;
use codex::combat::orb::{MASSIVE_UP, STRONG_UP, TOUGH_UP};
use codex::combat::{crowned, deploy_cost, knockback_reach, magnified, resisted, AttrValue, Body, Entity, Faction, Foe, Identity, Mode, Rules, KNOCKBACK_FRAMES};
use codex::chapter::treasure::TraitBonus;
use codex::files::{img015, Param};
use serde::{Deserialize, Serialize};

use crate::common::text::{decimal::trimmed, frames};
use crate::systems::combat::lens::Lens;
use crate::systems::combat::{Bodies, CustomIcon, NameBook};
use crate::systems::treasure::Bonus;

const WHOLE: i32 = 100;
const SHARES: i64 = 10_000;
const TENTHS: f64 = 1000.0;
const SPLITS: [char; 3] = ['/', '|', '\\'];
const CROWNS: [char; 4] = ['x', 'X', '*', '\u{d7}'];
const PERCENT: char = '%';
const CONTROL: &str = "all CC";

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Magnification {
    pub hitpoints: i32,
    pub attack: i32,
    pub crown: i32,
}

impl Default for Magnification {
    fn default() -> Self {
        Self { hitpoints: WHOLE, attack: WHOLE, crown: WHOLE }
    }
}

impl Magnification {
    pub fn even(percent: i32) -> Self {
        Self::pair(percent, percent)
    }

    pub fn pair(hitpoints: i32, attack: i32) -> Self {
        Self { hitpoints, attack, crown: WHOLE }
    }

    pub fn spawned(stage: &Stage, spawn: &BattlegroundEntry, crowns: u8) -> Self {
        let held = |percent: u32| i32::try_from(percent).unwrap_or(i32::MAX);
        let scale = stage.spawn_scale(spawn, crowns);

        Self { hitpoints: held(scale.hitpoints), attack: held(scale.attack), crown: held(scale.crown) }
    }

    pub fn split(self) -> bool {
        self.hitpoints != self.attack
    }

    pub fn folded(self, stats: &Entity) -> Self {
        let whole = |percent: i32| {
            let scaled = i64::from(percent) * i64::from(self.crown);

            i32::try_from(scaled / i64::from(WHOLE)).ok().filter(|_| scaled % i64::from(WHOLE) == 0)
        };
        let Some((hitpoints, attack)) = whole(self.hitpoints).zip(whole(self.attack)) else {
            return self;
        };
        let same = |stat: i32, percent: i32, merged: i32| crowned(stat, percent, self.crown, 0) == magnified(stat, merged, 0);
        let exact = [stats.hitpoints, stats.shield_hitpoints].into_iter().all(|stat| same(stat, self.hitpoints, hitpoints))
            && [stats.attack_1_damage, stats.attack_2_damage, stats.attack_3_damage].into_iter().all(|stat| same(stat, self.attack, attack));

        if exact { Self::pair(hitpoints, attack) } else { self }
    }

    pub fn shown(self, gap: i32) -> (String, String) {
        let share = |percent: i32| {
            let scaled = i64::from(percent) * i64::from(self.crown) * i64::from(WHOLE + gap);
            let text = format!("{}.{:04}", scaled / SHARES, (scaled % SHARES).abs());

            text.trim_end_matches('0').trim_end_matches('.').to_owned()
        };

        (share(self.hitpoints), share(self.attack))
    }

    pub fn typable(value: &str) -> bool {
        value.chars().all(|glyph| glyph.is_ascii_digit() || glyph == PERCENT || SPLITS.contains(&glyph) || CROWNS.contains(&glyph))
    }

    pub fn parse(input: &str) -> Self {
        let read = |part: &str| part.trim().trim_end_matches(PERCENT).trim().parse::<i32>().ok();
        let (stats, crown) = input.trim().split_once(CROWNS).map_or((input.trim(), None), |(stats, crown)| (stats, read(crown)));
        let mut parts = stats.split(SPLITS).map(read);
        let hitpoints = parts.next().flatten().unwrap_or(WHOLE);
        let attack = parts.next().flatten().unwrap_or(hitpoints);

        Self { hitpoints, attack, crown: crown.unwrap_or(WHOLE) }
    }

    pub fn text(self) -> String {
        let stats = if self.split() { format!("{}/{}", self.hitpoints, self.attack) } else { self.hitpoints.to_string() };

        if self.crown == WHOLE { stats } else { format!("{stats}x{}", self.crown) }
    }

    pub fn marked(self) -> String {
        let stats = if self.split() { format!("{}{PERCENT}/{}{PERCENT}", self.hitpoints, self.attack) } else { format!("{}{PERCENT}", self.hitpoints) };

        if self.crown == WHOLE { stats } else { format!("{stats}x{}", self.crown) }
    }
}

#[derive(PartialEq, Clone, Copy)]
pub enum DisplayGroup {
    Trait,
    Headline1,
    Headline2,
    Body1,
    Body2,
    Footer,
}

#[derive(PartialEq, Eq, Hash, Clone, Copy, Debug)]
pub enum AbilityIcon {
    Standard(usize),
    Custom(CustomIcon),
    None,
}

pub struct FormatContext<'a> {
    pub value: AttrValue,
    pub stats: &'a Entity,
    pub target: &'a str,
    pub duration: i32,
    pub magnification: Magnification,
    pub param: &'a Param,
    pub treasure: &'a Bonus,
    pub names: &'a NameBook,
    pub against: Option<Against>,
    pub rhythm: Option<Rhythm>,
    pub lens: Lens,
    pub targets: Bodies,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Against {
    pub fruit: TraitBonus,
    pub push: i32,
    pub sage: bool,
    pub foe: Foe,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rhythm {
    pub cycle: i32,
    pub recharge: i32,
    pub length: Option<i32>,
    pub rules: Rules,
}

pub struct AbilityDisplayDef {
    pub name: &'static str,
    pub fallback: &'static str,
    pub stock: AbilityIcon,
    pub group: DisplayGroup,
    pub formatter: fn(&FormatContext<'_>) -> String,
}

fn unmapped() -> AbilityDisplayDef {
    AbilityDisplayDef {
        name: "Unsupported",
        fallback: "Unsup",
        stock: AbilityIcon::None,
        group: DisplayGroup::Body2,
        formatter: |ctx| side(
            ctx,
            "This Cat has an ability this application does not recognize\nA newer version of this tool may support it",
            "This Enemy has an ability this application does not recognize\nA newer version of this tool may support it",
        ),
    }
}


fn pick<T>(faction: Faction, cat: T, enemy: T) -> T {
    if faction == Faction::Cat { cat } else { enemy }
}

fn side(ctx: &FormatContext<'_>, cat: &str, enemy: &str) -> String {
    pick(ctx.stats.faction, cat, enemy).to_string()
}

fn named<'a>(ctx: &FormatContext<'a>, identity: Identity) -> &'a str {
    ctx.names.ability(identity, ctx.stats.faction)
}

fn trait_of<'a>(ctx: &FormatContext<'a>, identity: Identity) -> &'a str {
    ctx.names.trait_label(identity)
}

fn targets(ctx: &FormatContext<'_>, identity: Identity) -> String {
    match ctx.stats.faction {
        Faction::Cat => format!("Targets {}", ctx.names.trait_plural(identity)),
        Faction::Enemy => trait_of(ctx, identity).to_owned(),
    }
}

fn fruit(ctx: &FormatContext<'_>, multiplier: impl Fn(TraitBonus) -> f64, reciprocal: bool) -> String {
    let (low, high) = ctx.against.map_or_else(|| ctx.treasure.fruit_span(ctx.stats), |against| (against.fruit, against.fruit));
    let label = |bonus: TraitBonus| {
        let value = multiplier(bonus);
        let shown = if reciprocal { format!("1/{}", trimmed(1.0 / value)) } else { trimmed(value) };

        format!("{shown}×")
    };

    if low == high { label(low) } else { format!("{}~{}", label(low), label(high)) }
}

fn shares(ctx: &FormatContext<'_>, share: impl Fn(TraitBonus, Foe) -> f64, taken: bool, reciprocal: bool) -> String {
    let values: Vec<f64> = match ctx.against {
        Some(against) => vec![share(against.fruit, against.foe)],
        None => ctx.treasure.fruit_traits(ctx.stats).into_iter().map(|(label, bonus)| share(bonus, Foe::default().with(label))).collect(),
    };

    if values.is_empty() || ctx.stats.orbs.is_empty() {
        let (low, high) = ctx.against.map_or_else(|| ctx.treasure.fruit_span(ctx.stats), |against| (against.fruit, against.fruit));

        return spanned(share(low, Foe::default()), share(high, Foe::default()), reciprocal);
    }

    let low = values.iter().copied().fold(f64::INFINITY, f64::min);
    let high = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);

    if taken { spanned(high, low, reciprocal) } else { spanned(low, high, reciprocal) }
}

fn spanned(first: f64, second: f64, reciprocal: bool) -> String {
    let label = |value: f64| {
        let shown = if reciprocal { format!("1/{}", trimmed(1.0 / value)) } else { trimmed(value) };

        format!("{shown}\u{d7}")
    };

    if label(first) == label(second) { label(first) } else { format!("{}~{}", label(first), label(second)) }
}

fn sage_resist(param: &Param, against: Against, identity: Identity) -> i32 {
    if !against.sage {
        return 0;
    }

    match identity {
        Identity::Freeze => param.sage_type_resist_freeze(),
        Identity::Slow => param.sage_type_resist_slow(),
        Identity::Weaken => param.sage_type_resist_weaken(),
        Identity::Curse => param.sage_type_resist_curse(),
        Identity::Knockback => param.sage_type_resist_knockback(),
        _ => 0,
    }
}

pub(crate) fn held_frames(stats: &Entity, param: &Param, against: Against, identity: Identity, frames: i32) -> i32 {
    resisted(against.fruit.scale_duration(frames, stats.effect_up(identity)), sage_resist(param, against, identity))
}

fn percent(share: f64) -> String {
    let mut tenths = (share * TENTHS).round() as i64;

    if share < 1.0 {
        tenths = tenths.min(TENTHS as i64 - 1);
    }

    if share > 0.0 {
        tenths = tenths.max(1);
    }

    match tenths % 10 {
        0 => format!("{}%", tenths / 10),
        rest => format!("{}.{rest}%", tenths / 10),
    }
}

fn picked<T: Copy>(lens: Lens, shortest: T, longest: T) -> (T, T) {
    if !lens.versus {
        return (shortest, longest);
    }

    match lens.mode {
        Mode::Base => (shortest, shortest),
        Mode::Average => (shortest, longest),
        Mode::Maximum => (longest, longest),
    }
}

fn held_span(ctx: &FormatContext<'_>, identity: Identity) -> (i32, i32) {
    match ctx.against.filter(|against| against.foe.targetable()) {
        Some(against) => {
            let held = held_frames(ctx.stats, ctx.param, against, identity, ctx.duration);

            (held, held)
        }
        None => {
            let resist = ctx.against.map_or(0, |against| sage_resist(ctx.param, against, identity));
            let (shortest, longest) = ctx.treasure.fruit_frames(ctx.stats, ctx.duration, ctx.stats.effect_up(identity));

            picked(ctx.lens, resisted(shortest, resist), resisted(longest, resist))
        }
    }
}

fn uptime(ctx: &FormatContext<'_>, identity: Identity, gap: &str) -> String {
    let Some(rhythm) = ctx.rhythm else {
        return String::new();
    };

    let (shortest, longest) = held_span(ctx, identity);
    let exposure = ctx.stats.exposure(rhythm.cycle, rhythm.recharge, rhythm.length, ctx.lens.hits, &rhythm.rules);
    let chance = finite(ctx.value);
    let (mode, switches) = (ctx.lens.mode, ctx.lens.switches);
    let (Some(least), Some(most)) = (exposure.uptime(chance, shortest, mode, switches), exposure.uptime(chance, longest, mode, switches)) else {
        return String::new();
    };
    let (low, high) = (percent(least), percent(most));

    if low == high { format!("{gap}with {low} uptime") } else { format!("{gap}with {low}~{high} uptime") }
}

fn fruit_time(ctx: &FormatContext<'_>, identity: Identity) -> String {
    let (shortest, longest) = held_span(ctx, identity);

    frames::span(shortest, longest)
}

fn knockback_distance(ctx: &FormatContext<'_>) -> String {
    let raise = ctx.stats.effect_up(Identity::Knockback);
    let shown = |fruit: i32, resist: i32| trimmed(f64::from(knockback_reach(fruit, raise, resist)));

    match ctx.against.filter(|against| against.foe.targetable()) {
        Some(against) => shown(against.push, sage_resist(ctx.param, against, Identity::Knockback)),
        None => {
            let resist = ctx.against.map_or(0, |against| sage_resist(ctx.param, against, Identity::Knockback));
            let (near, far) = ctx.treasure.push_span(ctx.stats);
            let (near, far) = picked(ctx.lens, near, far);

            if near == far { shown(near, resist) } else { format!("{}~{}", shown(near, resist), shown(far, resist)) }
        }
    }
}

fn finite(value: AttrValue) -> i32 {
    match value {
        AttrValue::Finite(amount) => amount,
        AttrValue::Infinite => -1,
    }
}

fn fmt_time(frames: i32) -> String {
    frames::label(frames)
}

fn fmt_range(min_range: i32, max_range: i32) -> String {
    if min_range == max_range {
        format!("at {}", min_range)
    } else {
        format!("between {}~{}", min_range, max_range)
    }
}

fn fmt_compress(min_val: i32, max_val: i32) -> String {
    if min_val == max_val {
        format!("{}", min_val)
    } else {
        format!("{}~{}", min_val, max_val)
    }
}

fn fmt_count(value: AttrValue) -> String {
    match value {
        AttrValue::Infinite => "infinitely".to_string(),
        AttrValue::Finite(1) => "1 time".to_string(),
        AttrValue::Finite(count) => format!("{} times", count),
    }
}

fn fmt_spawn_range(anchor: i32, span: i32) -> String {
    let start_bound = anchor;
    let end_bound = anchor + span;
    let (minimum_range, maximum_range) = if start_bound < end_bound { (start_bound, end_bound) } else { (end_bound, start_bound) };
    fmt_range(minimum_range, maximum_range)
}

fn fmt_attack_timing(stats: &Entity) -> String {
    let attack_cooldown = fmt_time(stats.attack_cooldown);

    if stats.strike_frames().len() > 1 {
        return format!("Attack cooldown {}", attack_cooldown);
    }

    format!("Attack cooldown {}\nTime before hit {}", attack_cooldown, fmt_time(stats.time_until_attack_1))
}

fn fmt_effective_range(stats: &Entity, target: Body) -> String {
    let primary_anchor = if stats.long_distance_1_anchor != 0 {
        stats.long_distance_1_anchor
    } else {
        stats.standing_range
    };

    let mut range_strings = Vec::new();

    let has_ld_or_omni = (stats.long_distance_1_span != 0 || stats.long_distance_1_anchor != 0) ||
        (stats.long_distance_2_flag > 0 && (stats.long_distance_2_span != 0 || stats.long_distance_2_anchor != 0)) ||
        (stats.long_distance_3_flag > 0 && (stats.long_distance_3_span != 0 || stats.long_distance_3_anchor != 0));

    if has_ld_or_omni {
        let hit_data = [
            (true, stats.long_distance_1_anchor, stats.long_distance_1_span, 1),
            (stats.strike_frames().len() > 1, stats.long_distance_2_anchor, stats.long_distance_2_span, stats.long_distance_2_flag),
            (stats.strike_frames().len() > 2, stats.long_distance_3_anchor, stats.long_distance_3_span, stats.long_distance_3_flag),
        ];

        for (is_active, anchor, span, flag) in hit_data {
            if !is_active { continue; }

            if flag > 0 && (span != 0 || anchor != 0) {
                let start = anchor;
                let end = anchor + span;
                let (min_r, max_r) = if start < end { (start, end) } else { (end, start) };
                range_strings.push(fmt_compress(min_r, max_r));
            } else if stats.long_distance_1_span != 0 || stats.long_distance_1_anchor != 0 {
                let start = stats.long_distance_1_anchor;
                let end = stats.long_distance_1_anchor + stats.long_distance_1_span;
                let (min_r, max_r) = if start < end { (start, end) } else { (end, start) };
                range_strings.push(fmt_compress(min_r, max_r));
            } else {
                range_strings.push(plain_band(stats, target));
            }
        }
    }

    if range_strings.len() > 1
        && let Some(first_string) = range_strings.first().cloned()
        && range_strings.iter().all(|entry| entry == &first_string) {
        range_strings.truncate(1);
    }

    let label_prefix = if range_strings.len() > 1 { "Range split" } else { "Effective Range" };
    let opposing_base = pick(stats.faction, "Enemy Base", "Cat Base");

    format!("{} {}\nStands at {} Range relative to {}", label_prefix, range_strings.join(" / "), primary_anchor, opposing_base)
}

fn fmt_multihit(stats: &Entity, magnification: Magnification, treasure: &Bonus) -> String {
    let scale = |damage: i32| treasure.scaled(stats, damage, magnification.attack, magnification.crown);

    let ability_flag_1 = if stats.attack_1_abilities > 0 { "True" } else { "False" };
    let ability_flag_2 = if stats.attack_2_abilities > 0 { "True" } else { "False" };
    let triple = stats.strike_frames().len() > 2;
    let ability_flag_3 = if !triple {
        ""
    } else if stats.attack_3_abilities > 0 {
        " / True"
    } else {
        " / False"
    };

    let damage_string = if triple {
        format!("{} / {} / {}", scale(stats.attack_1_damage), scale(stats.attack_2_damage), scale(stats.attack_3_damage))
    } else {
        format!("{} / {}", scale(stats.attack_1_damage), scale(stats.attack_2_damage))
    };

    let timing_string = if triple {
        format!("{} / {} / {}", fmt_time(stats.time_until_attack_1), fmt_time(stats.time_until_attack_2), fmt_time(stats.time_until_attack_3))
    } else {
        format!("{} / {}", fmt_time(stats.time_until_attack_1), fmt_time(stats.time_until_attack_2))
    };

    format!("Damage split {}\nTiming split {}\nAbility split {} / {}{}", damage_string, timing_string, ability_flag_1, ability_flag_2, ability_flag_3)
}

fn fmt_resistance_groups(base_description: &str, groups: HashMap<i32, Vec<&str>>) -> String {
    if groups.len() == 1
        && let Some((percentage, _)) = groups.iter().next() {
        return format!("{} {}%", base_description, percentage);
    }

    let mut sorted_groups: Vec<_> = groups.into_iter().collect();
    sorted_groups.sort_by_key(|group| Reverse(group.0));

    let mut formatted_lines = Vec::new();

    for (percentage, effect_names) in sorted_groups {
        let formatted_effect_list = match effect_names.len() {
            1 => effect_names[0].to_string(),
            2 => format!("{} and {}", effect_names[0], effect_names[1]),
            _ => effect_names
                .split_last()
                .map_or_else(String::new, |(last_effect, leading_effects)| format!("{}, and {}", leading_effects.join(", "), last_effect)),
        };
        formatted_lines.push(format!("{}% for {}", percentage, formatted_effect_list));
    }

    format!("{}\n{}", base_description, formatted_lines.join("\n"))
}

fn fmt_intensity(ctx: &FormatContext<'_>) -> String {
    let stats = ctx.stats;
    let gate = format!("When reduced to or below {}% HP", finite(ctx.value));
    let Some(reach) = stats.intensity_reach() else {
        return format!("{gate}\nImproves an effect the game does not have");
    };
    let name = reach.only.map_or(CONTROL, |effect| named(ctx, effect));
    let sign = if stats.intensity_duration > 0 { "+" } else { "" };
    let chance = (stats.intensity_chance != 0).then(|| format!("Adds {:+}% Chance to {name}", stats.intensity_chance));
    let lasting = (reach.timed && stats.intensity_duration != 0).then(|| format!("Adds {sign}{} Duration to {name}", fmt_time(stats.intensity_duration)));
    let gains: Vec<String> = [chance, lasting].into_iter().flatten().collect();

    if gains.is_empty() { format!("{gate}\nAdds nothing") } else { format!("{gate}\n{}", gains.join("\n")) }
}

fn fmt_sage_slayer(ctx: &FormatContext<'_>) -> String {
    let param = ctx.param;
    let mut groups: HashMap<i32, Vec<&str>> = HashMap::new();

    groups.entry(param.sage_slayer_resist_weaken()).or_default().push(named(ctx, Identity::Weaken));
    groups.entry(param.sage_slayer_resist_freeze()).or_default().push(named(ctx, Identity::Freeze));
    groups.entry(param.sage_slayer_resist_slow()).or_default().push(named(ctx, Identity::Slow));
    groups.entry(param.sage_slayer_resist_curse()).or_default().push(named(ctx, Identity::Curse));
    groups.entry(param.sage_slayer_resist_other()).or_default().push(named(ctx, Identity::Knockback));
    groups.entry(param.sage_slayer_resist_other()).or_default().push(named(ctx, Identity::Drain));
    groups.entry(param.sage_slayer_resist_warp()).or_default().push(named(ctx, Identity::Warp));

    let sages = ctx.names.trait_plural(Identity::TraitSage);
    let base_description = format!(
        "Deals {:.1}× Damage to and takes {:.1}× Damage from {sages}\nIgnores the Crowd Control resistance of {sages}\nCrowd Control effects originating from {sages} reduced by",
        param.sage_slayer_attack_multiplier() as f32 / 1000.0,
        param.sage_slayer_defense_multiplier() as f32 / 1000.0
    );

    fmt_resistance_groups(&base_description, groups)
}

fn fmt_sage_trait(ctx: &FormatContext<'_>) -> String {
    let param = ctx.param;
    let mut groups: HashMap<i32, Vec<&str>> = HashMap::new();

    groups.entry(param.sage_type_resist_weaken()).or_default().push(named(ctx, Identity::Weaken));
    groups.entry(param.sage_type_resist_freeze()).or_default().push(named(ctx, Identity::Freeze));
    groups.entry(param.sage_type_resist_slow()).or_default().push(named(ctx, Identity::Slow));
    groups.entry(param.sage_type_resist_curse()).or_default().push(named(ctx, Identity::Curse));
    groups.entry(param.sage_type_resist_knockback()).or_default().push(named(ctx, Identity::Knockback));

    fmt_resistance_groups(&format!("Crowd Control effects inflicted upon {} are reduced by", ctx.names.trait_plural(Identity::TraitSage)), groups)
}


#[derive(Clone, Copy)]
pub struct Figure {
    pub label: &'static str,
    pub read: fn(&Entity, Body) -> Option<String>,
    pub weigh: fn(&Entity) -> i32,
}

const ATTACK_BAND: Figure = Figure { label: "Effective Range", read: read_band, weigh: weigh_band };

const BASE_OFFSET: Figure = Figure { label: "VS Base", read: read_offset, weigh: weigh_offset };

const DAMAGE_SPLIT: Figure = Figure { label: "Damage split", read: read_damage, weigh: weigh_damage };

const TIMING_SPLIT: Figure = Figure { label: "Timing split", read: read_timing, weigh: weigh_timing };

const ABILITY_SPLIT: Figure = Figure { label: "Ability split", read: read_carriers, weigh: weigh_carriers };

pub fn is_trait(identity: Identity) -> bool {
    if matches!(get_display_def(identity).group, DisplayGroup::Trait) {
        return true;
    }

    matches!(
        identity,
        Identity::TraitDojo
            | Identity::TraitStarredAlien
            | Identity::TraitCatGod
            | Identity::TraitColossus
            | Identity::TraitBehemoth
            | Identity::TraitSage
            | Identity::TraitKaijin
    )
}

pub fn get_figures(identity: Identity) -> &'static [Figure] {
    match identity {
        Identity::OmniStrike | Identity::LongDistance => &const { [ATTACK_BAND, BASE_OFFSET] },
        Identity::MultiHit => &const { [DAMAGE_SPLIT, TIMING_SPLIT, ABILITY_SPLIT] },
        _ => &[],
    }
}

fn reach_slots(stats: &Entity) -> [(bool, i32, i32); 3] {
    [
        (true, stats.long_distance_1_anchor, stats.long_distance_1_span),
        (stats.long_distance_2_flag > 0, stats.long_distance_2_anchor, stats.long_distance_2_span),
        (stats.long_distance_3_flag > 0, stats.long_distance_3_anchor, stats.long_distance_3_span),
    ]
}

fn plain_band(stats: &Entity, target: Body) -> String {
    let (near, far) = target.reach(stats.standing_range);

    fmt_compress(near, far)
}

fn read_band(stats: &Entity, target: Body) -> Option<String> {
    let reach: Vec<String> = reach_slots(stats)
        .into_iter()
        .filter(|(active, anchor, span)| *active && (*anchor != 0 || *span != 0))
        .map(|(_, anchor, span)| {
            let edge = anchor + span;

            fmt_compress(anchor.min(edge), anchor.max(edge))
        })
        .collect();

    if reach.is_empty() {
        return Some(plain_band(stats, target));
    }

    Some(reach.join(", "))
}

fn anchor_range(stats: &Entity) -> i32 {
    if stats.long_distance_1_anchor != 0 {
        return stats.long_distance_1_anchor;
    }

    stats.standing_range
}

fn read_offset(stats: &Entity, _: Body) -> Option<String> {
    Some(anchor_range(stats).to_string())
}

fn weigh_offset(stats: &Entity) -> i32 {
    anchor_range(stats)
}

fn weigh_band(stats: &Entity) -> i32 {
    reach_slots(stats).into_iter().filter(|(active, _, _)| *active).map(|(_, _, span)| span.abs()).sum()
}

fn hits<T>(stats: &Entity, read: impl Fn(usize) -> T) -> Vec<T> {
    (0..stats.strike_frames().len()).map(read).collect()
}

fn joined(parts: Vec<String>) -> Option<String> {
    (!parts.is_empty()).then(|| parts.join(" / "))
}

fn read_damage(stats: &Entity, _: Body) -> Option<String> {
    let damage = [stats.attack_1_damage, stats.attack_2_damage, stats.attack_3_damage];

    joined(hits(stats, |hit| damage[hit].to_string()))
}

fn weigh_damage(stats: &Entity) -> i32 {
    stats.attack_1_damage + stats.attack_2_damage + stats.attack_3_damage
}

fn read_timing(stats: &Entity, _: Body) -> Option<String> {
    let timing = [stats.time_until_attack_1, stats.time_until_attack_2, stats.time_until_attack_3];

    joined(hits(stats, |hit| format!("{}f", timing[hit])))
}

fn weigh_timing(stats: &Entity) -> i32 {
    -(stats.time_until_attack_1 + stats.time_until_attack_2 + stats.time_until_attack_3)
}

fn read_carriers(stats: &Entity, _: Body) -> Option<String> {
    let carries = [stats.attack_1_abilities, stats.attack_2_abilities, stats.attack_3_abilities];

    joined(hits(stats, |hit| if carries[hit] > 0 { "True".to_string() } else { "False".to_string() }))
}

fn weigh_carriers(stats: &Entity) -> i32 {
    [stats.attack_1_abilities, stats.attack_2_abilities, stats.attack_3_abilities]
        .iter()
        .filter(|carries| **carries > 0)
        .count() as i32
}

pub fn get_display_def(identity: Identity) -> AbilityDisplayDef {
    match identity {
        Identity::TraitRed => AbilityDisplayDef {
            name: "Red",
            fallback: "Red",
            stock: AbilityIcon::None,
            group: DisplayGroup::Trait,
            formatter: |ctx| targets(ctx, Identity::TraitRed),
        },
        Identity::TraitFloating => AbilityDisplayDef {
            name: "Floating",
            fallback: "Float",
            stock: AbilityIcon::None,
            group: DisplayGroup::Trait,
            formatter: |ctx| targets(ctx, Identity::TraitFloating),
        },
        Identity::TraitDark => AbilityDisplayDef {
            name: "Dark",
            fallback: "Dark",
            stock: AbilityIcon::None,
            group: DisplayGroup::Trait,
            formatter: |ctx| targets(ctx, Identity::TraitDark),
        },
        Identity::TraitMetal => AbilityDisplayDef {
            name: "Metal",
            fallback: "Metal",
            stock: AbilityIcon::None,
            group: DisplayGroup::Trait,
            formatter: |ctx| targets(ctx, Identity::TraitMetal),
        },
        Identity::TraitTraitless => AbilityDisplayDef {
            name: "Traitless",
            fallback: "NoTrt",
            stock: AbilityIcon::None,
            group: DisplayGroup::Trait,
            formatter: |ctx| targets(ctx, Identity::TraitTraitless),
        },
        Identity::TraitAngel => AbilityDisplayDef {
            name: "Angel",
            fallback: "Angel",
            stock: AbilityIcon::None,
            group: DisplayGroup::Trait,
            formatter: |ctx| targets(ctx, Identity::TraitAngel),
        },
        Identity::TraitAlien => AbilityDisplayDef {
            name: "Alien",
            fallback: "Alien",
            stock: AbilityIcon::None,
            group: DisplayGroup::Trait,
            formatter: |ctx| targets(ctx, Identity::TraitAlien),
        },
        Identity::TraitZombie => AbilityDisplayDef {
            name: "Zombie",
            fallback: "Zomb",
            stock: AbilityIcon::None,
            group: DisplayGroup::Trait,
            formatter: |ctx| targets(ctx, Identity::TraitZombie),
        },
        Identity::TraitRelic => AbilityDisplayDef {
            name: "Relic",
            fallback: "Relic",
            stock: AbilityIcon::None,
            group: DisplayGroup::Trait,
            formatter: |ctx| targets(ctx, Identity::TraitRelic),
        },
        Identity::TraitAku => AbilityDisplayDef {
            name: "Aku",
            fallback: "Aku",
            stock: AbilityIcon::None,
            group: DisplayGroup::Trait,
            formatter: |ctx| targets(ctx, Identity::TraitAku),
        },
        Identity::TraitWitch => AbilityDisplayDef {
            name: "Witch",
            fallback: "Witch",
            stock: AbilityIcon::None,
            group: DisplayGroup::Trait,
            formatter: |ctx| targets(ctx, Identity::TraitWitch),
        },
        Identity::TraitEva => AbilityDisplayDef {
            name: "EVA Angel",
            fallback: "EVA",
            stock: AbilityIcon::None,
            group: DisplayGroup::Trait,
            formatter: |ctx| targets(ctx, Identity::TraitEva),
        },

        Identity::TraitDojo => AbilityDisplayDef {
            name: "Dojo",
            fallback: "Dojo",
            stock: AbilityIcon::Custom(CustomIcon::Dojo),
            group: DisplayGroup::Headline1,
            formatter: |ctx| trait_of(ctx, Identity::TraitDojo).to_owned(),
        },
        Identity::TraitStarredAlien => AbilityDisplayDef {
            name: "Starred Alien",
            fallback: "Star",
            stock: AbilityIcon::Custom(CustomIcon::StarredAlien),
            group: DisplayGroup::Headline1,
            formatter: |ctx| trait_of(ctx, Identity::TraitStarredAlien).to_owned(),
        },
        Identity::TraitCatGod => AbilityDisplayDef {
            name: "Cat God",
            fallback: "God",
            stock: AbilityIcon::Custom(CustomIcon::God),
            group: DisplayGroup::Headline1,
            formatter: |ctx| format!("CotC {} {}", finite(ctx.value) - 1, trait_of(ctx, Identity::TraitCatGod)),
        },
        Identity::TraitColossus => AbilityDisplayDef {
            name: "Colossus",
            fallback: "Colos",
            stock: AbilityIcon::None,
            group: DisplayGroup::Headline1,
            formatter: |ctx| format!("{} Enemy", trait_of(ctx, Identity::TraitColossus)),
        },
        Identity::TraitBehemoth => AbilityDisplayDef {
            name: "Behemoth",
            fallback: "Behem",
            stock: AbilityIcon::None,
            group: DisplayGroup::Headline1,
            formatter: |ctx| format!("{} Enemy", trait_of(ctx, Identity::TraitBehemoth)),
        },
        Identity::TraitSage => AbilityDisplayDef {
            name: "Sage",
            fallback: "Sage",
            stock: AbilityIcon::None,
            group: DisplayGroup::Headline1,
            formatter: |ctx| fmt_sage_trait(ctx),
        },
        Identity::TraitKaijin => AbilityDisplayDef {
            name: "Kaijin",
            fallback: "Villn",
            stock: AbilityIcon::None,
            group: DisplayGroup::Headline1,
            formatter: |ctx| format!("{} Enemy", trait_of(ctx, Identity::TraitKaijin)),
        },

        Identity::AttackOnly => AbilityDisplayDef {
            name: "Attack Only",
            fallback: "AtkOnly",
            stock: AbilityIcon::None,
            group: DisplayGroup::Headline1,
            formatter: |ctx| format!("Only damages {}", ctx.target),
        },
        Identity::StrongAgainst => AbilityDisplayDef {
            name: "Strong Against",
            fallback: "Strng",
            stock: AbilityIcon::None,
            group: DisplayGroup::Headline1,
            formatter: |ctx| {
                let raise = ctx.stats.effect_up(Identity::StrongAgainst);

                let dealt = shares(ctx, |bonus, foe| TraitBonus(bonus.0 + ctx.stats.orb_versus(STRONG_UP, 0, foe)).strong_dealt(raise), false, false);
                let taken = shares(ctx, |bonus, foe| bonus.strong_taken(raise + ctx.stats.orb_versus(STRONG_UP, 1, foe)), true, false);

                format!("Deals {dealt} Damage to and takes {taken} Damage from {}", ctx.target)
            },
        },
        Identity::MassiveDamage => AbilityDisplayDef {
            name: "Massive Damage",
            fallback: "Massv",
            stock: AbilityIcon::None,
            group: DisplayGroup::Headline1,
            formatter: |ctx| format!("Deals {} Damage to {}", shares(ctx, |bonus, foe| TraitBonus(bonus.0 + ctx.stats.orb_versus(MASSIVE_UP, 0, foe)).massive_dealt(ctx.stats.effect_up(Identity::MassiveDamage)), false, false), ctx.target),
        },
        Identity::InsaneDamage => AbilityDisplayDef {
            name: "Insane Damage",
            fallback: "InsDmg",
            stock: AbilityIcon::None,
            group: DisplayGroup::Headline1,
            formatter: |ctx| format!("Deals {} Damage to {}", fruit(ctx, TraitBonus::insane_dealt, false), ctx.target),
        },
        Identity::Resist => AbilityDisplayDef {
            name: "Resist",
            fallback: "Resist",
            stock: AbilityIcon::None,
            group: DisplayGroup::Headline1,
            formatter: |ctx| format!("Takes {} Damage from {}", shares(ctx, |bonus, foe| bonus.resist_taken(ctx.stats.effect_up(Identity::Resist) + ctx.stats.orb_versus(TOUGH_UP, 0, foe)), true, true), ctx.target),
        },
        Identity::InsanelyTough => AbilityDisplayDef {
            name: "Insanely Tough",
            fallback: "InsRes",
            stock: AbilityIcon::None,
            group: DisplayGroup::Headline1,
            formatter: |ctx| format!("Takes {} Damage from {}", fruit(ctx, TraitBonus::insanely_tough_taken, true), ctx.target),
        },

        Identity::IsMetal => AbilityDisplayDef {
            name: "Metal",
            fallback: "Metal",
            stock: AbilityIcon::None,
            group: DisplayGroup::Headline2,
            formatter: |ctx| format!("Damage taken is reduced to 1 for Non-{} attacks", named(ctx, Identity::CriticalHit)),
        },
        Identity::BaseDestroyer => AbilityDisplayDef {
            name: "Base Destroyer",
            fallback: "Base",
            stock: AbilityIcon::None,
            group: DisplayGroup::Headline2,
            formatter: |ctx| side(ctx, "Deals 4× Damage to the Enemy Base", "Deals 4× Damage to the Cat Base"),
        },
        Identity::DoubleBounty => AbilityDisplayDef {
            name: "Double Bounty",
            fallback: "2×$",
            stock: AbilityIcon::None,
            group: DisplayGroup::Headline2,
            formatter: |_| "Receives 2× Cash from Enemies".into(),
        },
        Identity::ZombieKiller => AbilityDisplayDef {
            name: "Zombie Killer",
            fallback: "Zkill",
            stock: AbilityIcon::None,
            group: DisplayGroup::Headline2,
            formatter: |ctx| format!("Prevents {} from reviving", ctx.names.trait_plural(Identity::TraitZombie)),
        },
        Identity::Soulstrike => AbilityDisplayDef {
            name: "Soulstrike",
            fallback: "SolStk",
            stock: AbilityIcon::None,
            group: DisplayGroup::Headline2,
            formatter: |ctx| format!("Will attack {} corpses", trait_of(ctx, Identity::TraitZombie)),
        },
        Identity::ColossusSlayer => AbilityDisplayDef {
            name: "Colossus Slayer",
            fallback: "Colos",
            stock: AbilityIcon::None,
            group: DisplayGroup::Headline2,
            formatter: |ctx| format!("Deals 1.6× Damage to and takes 0.7× Damage from {}", ctx.names.trait_plural(Identity::TraitColossus)),
        },
        Identity::SageSlayer => AbilityDisplayDef {
            name: "Sage Slayer",
            fallback: "Sage",
            stock: AbilityIcon::None,
            group: DisplayGroup::Headline2,
            formatter: |ctx| fmt_sage_slayer(ctx),
        },
        Identity::BehemothSlayer => AbilityDisplayDef {
            name: "Behemoth Slayer",
            fallback: "Behem",
            stock: AbilityIcon::None,
            group: DisplayGroup::Headline2,
            formatter: |ctx| {
                let behemoths = ctx.names.trait_plural(Identity::TraitBehemoth);
                let mut formatted_text = format!(
                    "Deals {:.1}× Damage to and takes {:.1}× Damage from {}",
                    ctx.param.behemoth_slayer_attack_multiplier() as f32 / 1000.0,
                    ctx.param.behemoth_slayer_defense_multiplier() as f32 / 1000.0,
                    behemoths
                );
                if ctx.stats.behemoth_dodge_chance > 0 {
                    formatted_text.push_str(&format!("\n{}% Chance to {} against {} for {}", ctx.stats.behemoth_dodge_chance, named(ctx, Identity::Dodge), behemoths, fmt_time(ctx.stats.behemoth_dodge_duration)));
                }
                formatted_text
            },
        },
        Identity::WitchKiller => AbilityDisplayDef {
            name: "Witch Killer",
            fallback: "Witch",
            stock: AbilityIcon::None,
            group: DisplayGroup::Headline2,
            formatter: |ctx| format!("Deals 5× Damage to and takes 0.1× Damage from {}", ctx.names.trait_plural(Identity::TraitWitch)),
        },
        Identity::EvaKiller => AbilityDisplayDef {
            name: "Eva Killer",
            fallback: "Eva",
            stock: AbilityIcon::None,
            group: DisplayGroup::Headline2,
            formatter: |ctx| format!("Deals 5× Damage to and takes 0.2× Damage from {}", ctx.names.trait_plural(Identity::TraitEva)),
        },
        Identity::WaveBlock => AbilityDisplayDef {
            name: "Wave Block",
            fallback: "W-Blk",
            stock: AbilityIcon::None,
            group: DisplayGroup::Headline2,
            formatter: |ctx| format!("When hit with a {}, nullifies its Damage and prevents its advancement", named(ctx, Identity::WaveAttack)),
        },
        Identity::CounterSurge => AbilityDisplayDef {
            name: "Counter Surge",
            fallback: "C-Srg",
            stock: AbilityIcon::None,
            group: DisplayGroup::Headline2,
            formatter: |ctx| format!("When hit with a {}, create a Surge of equal Type, Level, and Range", named(ctx, Identity::SurgeAttack)),
        },
        Identity::Kamikaze => AbilityDisplayDef {
            name: "Kamikaze",
            fallback: "Kamik",
            stock: AbilityIcon::Custom(CustomIcon::Kamikaze),
            group: DisplayGroup::Headline2,
            formatter: |ctx| match finite(ctx.value) {
                0 => "Unit disappears immediately".to_string(),
                1 => "Unit disappears after 1 attack".to_string(),
                attacks => format!("Unit disappears after {} attacks", attacks),
            },
        },
        Identity::TimeBeforeDeath => AbilityDisplayDef {
            name: "Time Before Death",
            fallback: "TBDth",
            stock: AbilityIcon::Custom(CustomIcon::DeathTimer),
            group: DisplayGroup::Headline2,
            formatter: |ctx| format!("Dies after {} when spawned", fmt_time(finite(ctx.value))),
        },
        Identity::Stop => AbilityDisplayDef {
            name: "Stop",
            fallback: "Stop",
            stock: AbilityIcon::Custom(CustomIcon::Stop),
            group: DisplayGroup::Headline2,
            formatter: |ctx| match finite(ctx.value) {
                0 => "Unit stops moving immediately".to_string(),
                1 => "Unit stops moving after 1 attack".to_string(),
                attacks => format!("Unit stops moving after {} attacks", attacks),
            },
        },

        Identity::SingleAttack => AbilityDisplayDef {
            name: "Single Attack",
            fallback: "Sngl",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body1,
            formatter: |ctx| fmt_attack_timing(ctx.stats),
        },
        Identity::AreaAttack => AbilityDisplayDef {
            name: "Area Attack",
            fallback: "Area",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body1,
            formatter: |ctx| fmt_attack_timing(ctx.stats),
        },
        Identity::MultiHit => AbilityDisplayDef {
            name: "Multi-Hit",
            fallback: "Multi",
            stock: AbilityIcon::Custom(CustomIcon::Multihit),
            group: DisplayGroup::Body1,
            formatter: |ctx| fmt_multihit(ctx.stats, ctx.magnification, ctx.treasure),
        },
        Identity::LongDistance => AbilityDisplayDef {
            name: "Long Distance",
            fallback: "LD",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body1,
            formatter: |ctx| fmt_effective_range(ctx.stats, ctx.targets.against(ctx.stats.faction)),
        },
        Identity::OmniStrike => AbilityDisplayDef {
            name: "Omni Strike",
            fallback: "Omni",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body1,
            formatter: |ctx| fmt_effective_range(ctx.stats, ctx.targets.against(ctx.stats.faction)),
        },
        Identity::Conjure => AbilityDisplayDef {
            name: "Conjure",
            fallback: "Spirit",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body1,
            formatter: |_| "Conjures a Spirit to the battlefield when tapped\nThis Cat may only be deployed one at a time".into(),
        },
        Identity::MetalKiller => AbilityDisplayDef {
            name: "Metal Killer",
            fallback: "MetKil",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body1,
            formatter: |ctx| format!("Reduces {} enemies current HP by {}% upon hit", trait_of(ctx, Identity::TraitMetal), finite(ctx.value)),
        },
        Identity::WaveAttack => AbilityDisplayDef {
            name: "Wave Attack",
            fallback: "Wave",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body1,
            formatter: |ctx| format!("{}% Chance to create a Level {} {}\nReaches {} Range", finite(ctx.value), ctx.stats.wave_level, named(ctx, Identity::WaveAttack), ctx.stats.wave_reach()),
        },
        Identity::MiniWave => AbilityDisplayDef {
            name: "Mini-Wave",
            fallback: "MiniW",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body1,
            formatter: |ctx| format!("{}% Chance to create a Level {} {}\nReaches {} Range", finite(ctx.value), ctx.stats.wave_level, named(ctx, Identity::MiniWave), ctx.stats.wave_reach()),
        },
        Identity::SurgeAttack => AbilityDisplayDef {
            name: "Surge Attack",
            fallback: "Surge",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body1,
            formatter: |ctx| format!(
                "{}% Chance to create a Level {} {}\n{} Range",
                finite(ctx.value),
                ctx.stats.surge_level,
                named(ctx, Identity::SurgeAttack),
                fmt_spawn_range(ctx.stats.surge_spawn_anchor, ctx.stats.surge_spawn_span)
            ),
        },
        Identity::MiniSurge => AbilityDisplayDef {
            name: "Mini-Surge",
            fallback: "MiniS",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body1,
            formatter: |ctx| format!(
                "{}% Chance to create a Level {} {}\n{} Range",
                finite(ctx.value),
                ctx.stats.surge_level,
                named(ctx, Identity::MiniSurge),
                fmt_spawn_range(ctx.stats.surge_spawn_anchor, ctx.stats.surge_spawn_span)
            ),
        },
        Identity::DeathSurge => AbilityDisplayDef {
            name: "Death Surge",
            fallback: "DSurg",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body1,
            formatter: |ctx| format!(
                "{}% Chance to create a Level {} {}\n{} Range upon death",
                finite(ctx.value),
                ctx.stats.death_surge_level,
                named(ctx, Identity::DeathSurge),
                fmt_spawn_range(ctx.stats.death_surge_spawn_anchor, ctx.stats.death_surge_spawn_span)
            ),
        },
        Identity::Explosion => AbilityDisplayDef {
            name: "Explosion",
            fallback: "Expl",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body1,
            formatter: |ctx| format!(
                "{}% Chance to create an {} {} Range",
                finite(ctx.value),
                named(ctx, Identity::Explosion),
                fmt_spawn_range(ctx.stats.explosion_spawn_anchor, ctx.stats.explosion_spawn_span)
            ),
        },
        Identity::SavageBlow => AbilityDisplayDef {
            name: "Savage Blow",
            fallback: "Savge",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body1,
            formatter: |ctx| format!("{}% Chance to {}\ndealing +{}% Damage", finite(ctx.value), named(ctx, Identity::SavageBlow), ctx.stats.savage_blow_boost),
        },
        Identity::CriticalHit => AbilityDisplayDef {
            name: "Critical Hit",
            fallback: "Crit",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body1,
            formatter: |ctx| format!("{}% Chance to {} dealing +100% Damage\nBypasses {} resistance", finite(ctx.value), named(ctx, Identity::CriticalHit), trait_of(ctx, Identity::TraitMetal)),
        },
        Identity::Strengthen => AbilityDisplayDef {
            name: "Strengthen",
            fallback: "Str+",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body1,
            formatter: |ctx| format!("When reduced to or below {}% HP\nDamage dealt increases by +{}%", ctx.stats.strengthen_threshold, ctx.stats.strengthen_boost),
        },
        Identity::Intensity => AbilityDisplayDef {
            name: "Intensity",
            fallback: "Intens",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body1,
            formatter: fmt_intensity,
        },
        Identity::Survive => AbilityDisplayDef {
            name: "Survive",
            fallback: "Surv",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body1,
            formatter: |ctx| format!("{}% Chance to {} a lethal strike", finite(ctx.value), named(ctx, Identity::Survive)),
        },
        Identity::BarrierBreaker => AbilityDisplayDef {
            name: "Barrier Breaker",
            fallback: "Brkr",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body1,
            formatter: |ctx| format!("{}% Chance to break an enemy {}", finite(ctx.value), named(ctx, Identity::Barrier)),
        },
        Identity::ShieldPiercer => AbilityDisplayDef {
            name: "Shield Piercer",
            fallback: "Spierc",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body1,
            formatter: |ctx| format!("{}% Chance to pierce an enemy {}", finite(ctx.value), named(ctx, Identity::AkuShield)),
        },

        Identity::Barrier => AbilityDisplayDef {
            name: "Barrier",
            fallback: "Barri",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body2,
            formatter: |ctx| format!("Has a {} with {} HP", named(ctx, Identity::Barrier), finite(ctx.value)),
        },
        Identity::AkuShield => AbilityDisplayDef {
            name: "Aku Shield",
            fallback: "Shiel",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body2,
            formatter: |ctx| {
                let scaled_hp = crowned(finite(ctx.value), ctx.magnification.hitpoints, ctx.magnification.crown, 0);
                let shield = named(ctx, Identity::AkuShield);

                if ctx.stats.shield_regen > 0 {
                    format!("Has a {} with {} HP\n{} regenerates {}% HP when knocked back", shield, scaled_hp, shield, ctx.stats.shield_regen)
                } else {
                    format!("Has a {} with {} HP", shield, scaled_hp)
                }
            },
        },
        Identity::Burrow => AbilityDisplayDef {
            name: "Burrow",
            fallback: "Burro",
            stock: AbilityIcon::Custom(CustomIcon::Burrow),
            group: DisplayGroup::Body2,
            formatter: |ctx| format!("Burrows {} Range {}", ctx.stats.burrow_distance, fmt_count(ctx.value)),
        },
        Identity::Revive => AbilityDisplayDef {
            name: "Revive",
            fallback: "Reviv",
            stock: AbilityIcon::Custom(CustomIcon::Revive),
            group: DisplayGroup::Body2,
            formatter: |ctx| format!(
                "Revives {} with {}% HP after {} \nDoesn't revive after {}",
                fmt_count(ctx.value),
                ctx.stats.revive_hp,
                fmt_time(ctx.stats.revive_time),
                named(ctx, Identity::ZombieKiller)
            ),
        },
        Identity::Toxic => AbilityDisplayDef {
            name: "Toxic",
            fallback: "Toxic",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body2,
            formatter: |ctx| format!("{}% Chance to deal {}% of a\nCat's Max HP in additional damage", finite(ctx.value), ctx.stats.toxic_damage),
        },
        Identity::Drain => AbilityDisplayDef {
            name: "Drain",
            fallback: "Drain",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body2,
            formatter: |ctx| format!("{}% Chance to extend\nongoing Cat cooldown by {}%", finite(ctx.value), ctx.stats.drain_percent),
        },
        Identity::Dodge => AbilityDisplayDef {
            name: "Dodge",
            fallback: "Dodge",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body2,
            formatter: |ctx| {
                let dodged = pick(ctx.stats.faction, ctx.target, "attacks");
                format!("{}% Chance to {} against {}\nfor {}", finite(ctx.value), named(ctx, Identity::Dodge), dodged, fruit_time(ctx, Identity::Dodge))
            },
        },
        Identity::BehemothDodge => AbilityDisplayDef {
            name: "Behemoth Dodge",
            fallback: "BDodge",
            stock: AbilityIcon::Custom(CustomIcon::BehemothDodge),
            group: DisplayGroup::Body2,
            formatter: |ctx| format!("{}% Chance to {} against {}\nfor {}", finite(ctx.value), named(ctx, Identity::Dodge), ctx.names.trait_plural(Identity::TraitBehemoth), fmt_time(ctx.duration)),
        },
        Identity::RechargeCut => AbilityDisplayDef {
            name: "Shortened Cooldown",
            fallback: "ShortCD",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body2,
            formatter: |ctx| format!("{} by {}% every second deploy", named(ctx, Identity::RechargeCut), finite(ctx.value)),
        },
        Identity::CatCombo => AbilityDisplayDef {
            name: "Cat Combo",
            fallback: "Combo",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body2,
            formatter: |ctx| format!("Unlocks a {}", named(ctx, Identity::CatCombo)),
        },
        Identity::ExtraSpawn => AbilityDisplayDef {
            name: "Extra Cat on Deploy",
            fallback: "Extra",
            stock: AbilityIcon::Standard(img015::ICON_EXTRA_SPAWN),
            group: DisplayGroup::Body2,
            formatter: |ctx| format!("Deploys {} more of itself\n{} after it is deployed", finite(ctx.value), fmt_time(ctx.duration)),
        },
        Identity::KillAttackUp => AbilityDisplayDef {
            name: "Attack Up on Kill",
            fallback: "KillAtk",
            stock: AbilityIcon::Standard(img015::ICON_KILL_ATTACK_UP),
            group: DisplayGroup::Body2,
            formatter: |ctx| format!("Gains +{}% Attack Power\nonce this Cat defeats {} enemies", finite(ctx.value), ctx.param.powerup_kills()),
        },
        Identity::StrongUp => AbilityDisplayDef {
            name: "Strong Effect Up",
            fallback: "StrongUp",
            stock: AbilityIcon::Standard(img015::ICON_STRONG_AGAINST_UP),
            group: DisplayGroup::Body2,
            formatter: |ctx| format!("{} Effect +{}%", named(ctx, Identity::StrongAgainst), finite(ctx.value)),
        },
        Identity::MassiveUp => AbilityDisplayDef {
            name: "Massive Damage Effect Up",
            fallback: "MassiveUp",
            stock: AbilityIcon::Standard(img015::ICON_MASSIVE_DAMAGE_UP),
            group: DisplayGroup::Body2,
            formatter: |ctx| format!("{} Effect +{}%", named(ctx, Identity::MassiveDamage), finite(ctx.value)),
        },
        Identity::ResistUp => AbilityDisplayDef {
            name: "Tough Effect Up",
            fallback: "ResistUp",
            stock: AbilityIcon::Standard(img015::ICON_RESIST_UP),
            group: DisplayGroup::Body2,
            formatter: |ctx| format!("{} Effect +{}%", named(ctx, Identity::Resist), finite(ctx.value)),
        },
        Identity::KnockbackUp => AbilityDisplayDef {
            name: "Knockback Effect Up",
            fallback: "KnockbackUp",
            stock: AbilityIcon::Standard(img015::ICON_KNOCKBACK_UP),
            group: DisplayGroup::Body2,
            formatter: |ctx| format!("{} Effect +{}%", named(ctx, Identity::Knockback), finite(ctx.value)),
        },
        Identity::SlowUp => AbilityDisplayDef {
            name: "Slow Effect Up",
            fallback: "SlowUp",
            stock: AbilityIcon::Standard(img015::ICON_SLOW_UP),
            group: DisplayGroup::Body2,
            formatter: |ctx| format!("{} Effect +{}%", named(ctx, Identity::Slow), finite(ctx.value)),
        },
        Identity::FreezeUp => AbilityDisplayDef {
            name: "Freeze Effect Up",
            fallback: "FreezeUp",
            stock: AbilityIcon::Standard(img015::ICON_FREEZE_UP),
            group: DisplayGroup::Body2,
            formatter: |ctx| format!("{} Effect +{}%", named(ctx, Identity::Freeze), finite(ctx.value)),
        },
        Identity::WeakenUp => AbilityDisplayDef {
            name: "Weaken Effect Up",
            fallback: "WeakenUp",
            stock: AbilityIcon::Standard(img015::ICON_WEAKEN_UP),
            group: DisplayGroup::Body2,
            formatter: |ctx| format!("{} Effect +{}%", named(ctx, Identity::Weaken), finite(ctx.value)),
        },
        Identity::Weaken => AbilityDisplayDef {
            name: "Weaken",
            fallback: "Weak",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body2,
            formatter: |ctx| format!(
                "{}% Chance to {} {}\nto {}% Attack Power for {}{}",
                finite(ctx.value),
                named(ctx, Identity::Weaken),
                ctx.target,
                ctx.stats.weaken_to,
                fruit_time(ctx, Identity::Weaken),
                uptime(ctx, Identity::Weaken, "\n")
            ),
        },
        Identity::Freeze => AbilityDisplayDef {
            name: "Freeze",
            fallback: "Freez",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body2,
            formatter: |ctx| format!("{}% Chance to {} {}\nfor {}{}", finite(ctx.value), named(ctx, Identity::Freeze), ctx.target, fruit_time(ctx, Identity::Freeze), uptime(ctx, Identity::Freeze, " ")),
        },
        Identity::Slow => AbilityDisplayDef {
            name: "Slow",
            fallback: "Slow",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body2,
            formatter: |ctx| format!("{}% Chance to {} {}\nfor {}{}", finite(ctx.value), named(ctx, Identity::Slow), ctx.target, fruit_time(ctx, Identity::Slow), uptime(ctx, Identity::Slow, " ")),
        },
        Identity::Knockback => AbilityDisplayDef {
            name: "Knockback",
            fallback: "KB",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body2,
            formatter: |ctx| {
                let chance = format!("{}% Chance to {} {}\n{} Range for {}", finite(ctx.value), named(ctx, Identity::Knockback), ctx.target, knockback_distance(ctx), fmt_time(KNOCKBACK_FRAMES));

                match ctx.stats.effect_up(Identity::Knockback) {
                    0 => chance,
                    raise => format!("{chance}\nPushes them {raise}% farther"),
                }
            },
        },
        Identity::Curse => AbilityDisplayDef {
            name: "Curse",
            fallback: "Curse",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body2,
            formatter: |ctx| format!("{}% Chance to {} {}\nfor {}{}", finite(ctx.value), named(ctx, Identity::Curse), ctx.target, fruit_time(ctx, Identity::Curse), uptime(ctx, Identity::Curse, " ")),
        },
        Identity::Warp => AbilityDisplayDef {
            name: "Warp",
            fallback: "Warp",
            stock: AbilityIcon::None,
            group: DisplayGroup::Body2,
            formatter: |ctx| format!(
                "{}% Chance to {} {}\n{} Range for {}",
                finite(ctx.value),
                named(ctx, Identity::Warp),
                ctx.target,
                fmt_compress(ctx.stats.warp_distance_anchor, ctx.stats.warp_distance_span),
                fmt_time(ctx.duration)
            ),
        },
        Identity::Unknown => AbilityDisplayDef {
            name: "Unknown",
            fallback: "Unkwn",
            stock: AbilityIcon::Custom(CustomIcon::Unknown),
            group: DisplayGroup::Body2,
            formatter: |ctx| side(
                ctx,
                "This Cat may have an unrecognized ability\nA newer version of this tool may support it",
                "This Enemy may have an unrecognized ability\nA newer version of this tool may support it",
            ),
        },

        Identity::ImmuneWave => AbilityDisplayDef {
            name: "Immune Wave",
            fallback: "NoWav",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |ctx| named(ctx, Identity::ImmuneWave).to_owned(),
        },
        Identity::ImmuneSurge => AbilityDisplayDef {
            name: "Immune Surge",
            fallback: "NoSrg",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |ctx| named(ctx, Identity::ImmuneSurge).to_owned(),
        },
        Identity::ImmuneExplosion => AbilityDisplayDef {
            name: "Immune Explosion",
            fallback: "NoExp",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |ctx| named(ctx, Identity::ImmuneExplosion).to_owned(),
        },
        Identity::ImmuneWeaken => AbilityDisplayDef {
            name: "Immune Weaken",
            fallback: "NoWk",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |ctx| named(ctx, Identity::ImmuneWeaken).to_owned(),
        },
        Identity::ImmuneFreeze => AbilityDisplayDef {
            name: "Immune Freeze",
            fallback: "NoFrz",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |ctx| named(ctx, Identity::ImmuneFreeze).to_owned(),
        },
        Identity::ImmuneSlow => AbilityDisplayDef {
            name: "Immune Slow",
            fallback: "NoSlw",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |ctx| named(ctx, Identity::ImmuneSlow).to_owned(),
        },
        Identity::ImmuneKnockback => AbilityDisplayDef {
            name: "Immune Knockback",
            fallback: "NoKB",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |ctx| named(ctx, Identity::ImmuneKnockback).to_owned(),
        },
        Identity::ImmuneCurse => AbilityDisplayDef {
            name: "Immune Curse",
            fallback: "NoCur",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |ctx| named(ctx, Identity::ImmuneCurse).to_owned(),
        },
        Identity::ImmuneDrain => AbilityDisplayDef {
            name: "Immune Drain",
            fallback: "NoDrn",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |ctx| named(ctx, Identity::ImmuneDrain).to_owned(),
        },
        Identity::ImmuneWarp => AbilityDisplayDef {
            name: "Immune Warp",
            fallback: "NoWrp",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |ctx| named(ctx, Identity::ImmuneWarp).to_owned(),
        },
        Identity::ImmuneToxic => AbilityDisplayDef {
            name: "Immune Toxic",
            fallback: "NoTox",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |ctx| named(ctx, Identity::ImmuneToxic).to_owned(),
        },
        Identity::ImmuneBossWave => AbilityDisplayDef {
            name: "Immune Boss Wave",
            fallback: "NoBos",
            stock: AbilityIcon::Custom(CustomIcon::BossWave),
            group: DisplayGroup::Footer,
            formatter: |_| "Immune to Boss Shockwaves".into(),
        },

        Identity::ResistWeaken => AbilityDisplayDef {
            name: "Resist Weaken",
            fallback: "ReWkn",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |ctx| format!("{} ({}%)", named(ctx, Identity::ResistWeaken), finite(ctx.value)),
        },
        Identity::ResistFreeze => AbilityDisplayDef {
            name: "Resist Freeze",
            fallback: "ReFrz",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |ctx| format!("{} ({}%)", named(ctx, Identity::ResistFreeze), finite(ctx.value)),
        },
        Identity::ResistSlow => AbilityDisplayDef {
            name: "Resist Slow",
            fallback: "ReSlw",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |ctx| format!("{} ({}%)", named(ctx, Identity::ResistSlow), finite(ctx.value)),
        },
        Identity::ResistKnockback => AbilityDisplayDef {
            name: "Resist Knockback",
            fallback: "ReKB",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |ctx| format!("{} ({}%)", named(ctx, Identity::ResistKnockback), finite(ctx.value)),
        },
        Identity::ResistWave => AbilityDisplayDef {
            name: "Resist Wave",
            fallback: "ReWav",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |ctx| format!("{} ({}%)", named(ctx, Identity::ResistWave), finite(ctx.value)),
        },
        Identity::ResistWarp => AbilityDisplayDef {
            name: "Resist Warp",
            fallback: "ReWrp",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |ctx| format!("{} ({}%)", named(ctx, Identity::ResistWarp), finite(ctx.value)),
        },
        Identity::ResistCurse => AbilityDisplayDef {
            name: "Resist Curse",
            fallback: "ReCur",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |ctx| format!("{} ({}%)", named(ctx, Identity::ResistCurse), finite(ctx.value)),
        },
        Identity::ResistToxic => AbilityDisplayDef {
            name: "Resist Toxic",
            fallback: "ReTox",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |ctx| format!("{} ({}%)", named(ctx, Identity::ResistToxic), finite(ctx.value)),
        },
        Identity::ResistSurge => AbilityDisplayDef {
            name: "Resist Surge",
            fallback: "ReSrg",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |ctx| format!("{} ({}%)", named(ctx, Identity::ResistSurge), finite(ctx.value)),
        },

        Identity::CostDown => AbilityDisplayDef {
            name: "Cost Down",
            fallback: "Cost-",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |_| String::new(),
        },
        Identity::RecoverSpeedUp => AbilityDisplayDef {
            name: "Recover Speed Up",
            fallback: "Rec+",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |_| String::new(),
        },
        Identity::MoveSpeedUp => AbilityDisplayDef {
            name: "Move Speed Up",
            fallback: "Spd",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |_| String::new(),
        },
        Identity::AttackBuff => AbilityDisplayDef {
            name: "Attack Buff",
            fallback: "Atk+",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |_| String::new(),
        },
        Identity::HealthBuff => AbilityDisplayDef {
            name: "Health Buff",
            fallback: "HP+",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |_| String::new(),
        },
        Identity::AttackBuffPlus => AbilityDisplayDef {
            name: "Attack Buff +",
            fallback: "Atk++",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |_| String::new(),
        },
        Identity::HealthBuffPlus => AbilityDisplayDef {
            name: "Health Buff +",
            fallback: "HP++",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |_| String::new(),
        },
        Identity::TbaDown => AbilityDisplayDef {
            name: "TBA Down",
            fallback: "TBA-",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |_| String::new(),
        },
        Identity::ImproveKnockbacks => AbilityDisplayDef {
            name: "Improve Knockbacks",
            fallback: "KB+",
            stock: AbilityIcon::None,
            group: DisplayGroup::Footer,
            formatter: |_| String::new(),
        },
        _ => unmapped(),
    }
}

pub struct StatContext<'a> {
    pub stats: &'a Entity,
    pub attack_length: Option<i32>,
    pub magnification: Magnification,
    pub unitbuy: Option<&'a UnitBuy>,
    pub treasure: &'a Bonus,
}

impl<'a> StatContext<'a> {
    pub fn cat(stats: &'a Entity, attack_length: Option<i32>, unitbuy: Option<&'a UnitBuy>, treasure: &'a Bonus) -> Self {
        Self { stats, attack_length, magnification: Magnification::default(), unitbuy, treasure }
    }

    pub fn enemy(stats: &'a Entity, attack_length: Option<i32>, magnification: Magnification, treasure: &'a Bonus) -> Self {
        Self { stats, attack_length, magnification, unitbuy: None, treasure }
    }

    fn scaled(&self, stat: i32, percent: i32) -> i32 {
        self.treasure.scaled(self.stats, stat, percent, self.magnification.crown)
    }

    fn scaled_attack(&self) -> i32 {
        let fires = self.stats.fires(self.attack_length);

        self.strikes().into_iter().zip(fires).filter(|(_, fired)| *fired).map(|(damage, _)| damage).sum()
    }

    pub fn strikes(&self) -> [i32; 3] {
        [self.stats.attack_1_damage, self.stats.attack_2_damage, self.stats.attack_3_damage].map(|damage| self.scaled(damage, self.magnification.attack))
    }
}

pub struct StatsDef {
    pub name: &'static str,
    pub display_name: &'static str,
    pub get_value: fn(&StatContext<'_>) -> i32,
    pub formatter: fn(i32) -> String,
    pub talent_fmt: Option<fn(i32) -> String>,
    pub linked_talents: &'static [u8],
    pub talent_modifier_fmt: Option<fn(i32, i32) -> String>,
}

impl StatsDef {
    pub fn under_talent(&self, value: i32) -> String {
        self.talent_fmt.map_or_else(|| (self.formatter)(value), |format_func| format_func(value))
    }
}

pub const STAT_HITPOINTS: StatsDef = StatsDef {
    name: "Hitpoints",
    display_name: "Hitpoints",
    get_value: |ctx| ctx.scaled(ctx.stats.hitpoints, ctx.magnification.hitpoints),
    formatter: |hitpoints| format!("{}", hitpoints),
    talent_fmt: None,
    linked_talents: &[32, 71],
    talent_modifier_fmt: Some(|percent, _| format!("(+{}%)", percent)),
};

pub const STAT_KNOCKBACKS: StatsDef = StatsDef {
    name: "Knockbacks",
    display_name: "Knockback",
    get_value: |ctx| ctx.stats.knockbacks,
    formatter: |knockbacks| format!("{}", knockbacks),
    talent_fmt: None,
    linked_talents: &[28],
    talent_modifier_fmt: Some(|count, _| format!("(+{})", count)),
};

pub const STAT_SPEED: StatsDef = StatsDef {
    name: "Speed",
    display_name: "Speed",
    get_value: |ctx| ctx.stats.speed,
    formatter: |speed| format!("{}", speed),
    talent_fmt: None,
    linked_talents: &[27],
    talent_modifier_fmt: Some(|speed, _| format!("(+{})", speed)),
};

pub const STAT_RANGE: StatsDef = StatsDef {
    name: "Range",
    display_name: "Range",
    get_value: |ctx| ctx.stats.standing_range,
    formatter: |range| format!("{}", range),
    talent_fmt: None,
    linked_talents: &[],
    talent_modifier_fmt: None,
};

pub const STAT_ATTACK: StatsDef = StatsDef {
    name: "Attack",
    display_name: "Attack",
    get_value: |ctx| ctx.scaled_attack(),
    formatter: |attack| format!("{}", attack),
    talent_fmt: None,
    linked_talents: &[31, 70],
    talent_modifier_fmt: Some(|percent, _| format!("(+{}%)", percent)),
};

pub const STAT_DPS: StatsDef = StatsDef {
    name: "Dps",
    display_name: "DPS",
    get_value: |ctx| {
        let attack_cycle = ctx.stats.attack_cycle(ctx.attack_length);

        if attack_cycle <= 0 { return 0; }

        ((ctx.scaled_attack() as f32 * 30.0) / attack_cycle as f32).round() as i32
    },
    formatter: |dps| format!("{}", dps),
    talent_fmt: None,
    linked_talents: &[],
    talent_modifier_fmt: None,
};

pub const STAT_ATK_CYCLE: StatsDef = StatsDef {
    name: "Atk Cycle",
    display_name: "Atk Cycle",
    get_value: |ctx| ctx.stats.attack_cycle(ctx.attack_length),
    formatter: |frames| format!("{}f", frames),
    talent_fmt: None,
    linked_talents: &[],
    talent_modifier_fmt: None,
};

pub const STAT_RARITY: StatsDef = StatsDef {
    name: "Rarity",
    display_name: "Rarity",
    get_value: |ctx| ctx.unitbuy.map_or(-1, |unitbuy| unitbuy.rarity),
    formatter: |rarity| match rarity {
        0 => "Normal".to_string(),
        1 => "Special".to_string(),
        2 => "Rare".to_string(),
        3 => "Super Rare".to_string(),
        4 => "Uber Rare".to_string(),
        5 => "Legend Rare".to_string(),
        _ => "??".to_string(),
    },
    talent_fmt: None,
    linked_talents: &[],
    talent_modifier_fmt: None,
};

pub const STAT_COST: StatsDef = StatsDef {
    name: "Cost",
    display_name: "Cost",
    get_value: |ctx| ctx.stats.orb_cost(deploy_cost(ctx.stats.eoc1_cost)),
    formatter: |cost| format!("{}¢", cost),
    talent_fmt: None,
    linked_talents: &[25],
    talent_modifier_fmt: Some(|reduction, _| format!("(-{}¢)", deploy_cost(reduction))),
};

pub const STAT_COOLDOWN: StatsDef = StatsDef {
    name: "Cooldown",
    display_name: "Cooldown",
    get_value: |ctx| ctx.stats.orb_recharge(ctx.treasure.recharge(ctx.stats.cooldown)),
    formatter: frames::label,
    talent_fmt: None,
    linked_talents: &[26],
    talent_modifier_fmt: Some(|frames, _| format!("(-{}f)", frames)),
};

const STAT_ATTACK_COOLDOWN: StatsDef = StatsDef {
    name: "Attack Cooldown",
    display_name: "Attack Cooldown",
    get_value: |ctx| ctx.stats.attack_cooldown,
    formatter: |attack_cooldown| format!("{}f", attack_cooldown),
    talent_fmt: None,
    linked_talents: &[61],
    talent_modifier_fmt: Some(|percent, _| format!("(-{}%)", percent)),
};

pub const STAT_CASH_DROP: StatsDef = StatsDef {
    name: "Cash Drop",
    display_name: "Cash Drop",
    get_value: |ctx| ctx.treasure.money(ctx.stats.cash_drop),
    formatter: |cash| format!("{}¢", cash),
    talent_fmt: None,
    linked_talents: &[],
    talent_modifier_fmt: None,
};

pub(crate) const CAT_STATS_REGISTRY: &[StatsDef] = &[
    STAT_HITPOINTS,
    STAT_KNOCKBACKS,
    STAT_SPEED,
    STAT_RANGE,
    STAT_ATTACK,
    STAT_DPS,
    STAT_ATK_CYCLE,
    STAT_RARITY,
    STAT_COST,
    STAT_COOLDOWN,
    STAT_ATTACK_COOLDOWN,
];

pub(crate) const ENEMY_STATS_REGISTRY: &[StatsDef] = &[
    STAT_HITPOINTS,
    STAT_KNOCKBACKS,
    STAT_SPEED,
    STAT_RANGE,
    STAT_ATTACK,
    STAT_DPS,
    STAT_ATK_CYCLE,
    STAT_CASH_DROP,
];

pub fn format_stat(definition: &StatsDef, ctx: &StatContext<'_>) -> String {
    (definition.formatter)((definition.get_value)(ctx))
}

#[cfg(test)]
mod control_tests {
    use codex::chapter::treasure::{TraitBonus, TreasureData, TreasureEffect, TreasureGroup, Treasures, SLOTS, STAGES};
    use codex::combat::{AttrValue, Body, Entity, Faction, Foe, Identity, Mode};
    use codex::files::Param;

    use super::{fmt_effective_range, get_display_def, read_band, Against, FormatContext, Magnification, Rhythm};
    use crate::systems::combat::lens::Lens;
    use crate::systems::combat::{Bodies, NameBook};
    use crate::systems::tech::TechCaps;
    use crate::systems::treasure::{Bonus, Catalog};

    fn said(identity: Identity, stats: &Entity, against: Option<Against>) -> String {
        paced(identity, stats, against, None)
    }

    // A plain hit among long-distance ones reaches back by the other side's narrowest body, never a fixed 320
    // and never the unit's own width.
    #[test]
    fn a_plain_hit_in_a_range_split_reads_the_other_sides_body() {
        let unit = Entity { standing_range: 200, hitbox_width: 999, time_until_attack_1: 5, time_until_attack_2: 9, long_distance_2_flag: 1, long_distance_2_anchor: 300, long_distance_2_span: 100, ..Entity::default() };
        let foe = Entity { faction: Faction::Enemy, ..unit.clone() };

        assert!(fmt_effective_range(&unit, Body { position: 0, width: 320 }).starts_with("Range split -320~200 / 300~400"));
        assert!(fmt_effective_range(&unit, Body { position: 40, width: 100 }).starts_with("Range split -100~190 / 300~400"));
        assert!(fmt_effective_range(&foe, Body { position: 0, width: 100 }).starts_with("Range split -100~200 / 300~400"));
        assert_eq!(read_band(&Entity { long_distance_2_flag: 0, ..unit }, Body { position: 0, width: 64 }), Some("-64~200".to_owned()));
    }

    fn paced(identity: Identity, stats: &Entity, against: Option<Against>, rhythm: Option<Rhythm>) -> String {
        told(identity, stats, against, rhythm, &Bonus::default(), Lens::default())
    }

    fn told(identity: Identity, stats: &Entity, against: Option<Against>, rhythm: Option<Rhythm>, treasure: &Bonus, lens: Lens) -> String {
        let param = Param { sage_type_resist_freeze: Some(50), sage_type_resist_knockback: Some(50), ..Param::default() };
        let names = NameBook::default();
        let duration = stats.freeze_duration;
        let ctx = FormatContext { value: AttrValue::Finite(100), stats, target: "Red", duration, magnification: Magnification::default(), param: &param, treasure, names: &names, against, rhythm, lens, targets: Bodies::default() };

        (get_display_def(identity).formatter)(&ctx)
    }

    fn red_fruit() -> Bonus {
        let red = TreasureGroup { count: 1, stages: vec![0, -1], percent: 100, effect: TreasureEffect::Red.id(), ..TreasureGroup::default() };
        let mut treasures = Treasures::default();
        let mut levels = [[0; STAGES]; SLOTS];

        treasures.slots[0] = Some(TreasureData { groups: vec![red] });
        levels[0][0] = 3;

        Bonus::from_levels(&Catalog::new(treasures, TechCaps::default(), Default::default(), Default::default(), None), &levels)
    }

    // The Info Block spans a status from the trait with no fruit to the one with the most, uptime and
    // knockback included; only Versus narrows it to one end by its mode.
    #[test]
    fn an_info_block_spans_the_fruit() {
        let cat = Entity { freeze_chance: 100, knockback_chance: 100, freeze_duration: 90, trait_red: 1, trait_traitless: 1, standing_range: 300, time_until_attack_1: 10, attack_1_abilities: 1, attack_count_total: -1, ..Entity::default() };
        let rhythm = Some(Rhythm { cycle: 300, ..Rhythm::default() });
        let treasure = red_fruit();
        let versus = |mode: Mode| Lens { mode, versus: true, ..Lens::info() };

        assert!(told(Identity::Freeze, &cat, None, rhythm, &treasure, Lens::info()).ends_with("for 3.00s^90f~3.20s^96f with 29.7%~31.7% uptime"));
        assert!(told(Identity::Knockback, &cat, None, None, &treasure, Lens::info()).ends_with("165~181.5 Range for 0.40s^12f"));
        assert!(told(Identity::Freeze, &cat, None, rhythm, &treasure, versus(Mode::Base)).ends_with("for 3.00s^90f with 29.7% uptime"));
        assert!(told(Identity::Freeze, &cat, None, rhythm, &treasure, versus(Mode::Maximum)).ends_with("for 3.20s^96f with 31.7% uptime"));
        assert!(told(Identity::Knockback, &cat, None, None, &treasure, versus(Mode::Base)).ends_with("165 Range for 0.40s^12f"));
    }

    // Intensity gives each gain its own line and leaves out the one it does not have, so a gain is always on the
    // line after the HP gate. It names the effect it targets, and says all CC only when it targets all of it.
    #[test]
    fn intensity_says_what_it_adds() {
        let slow = Entity { intensity_threshold: 50, intensity_effect: 3, intensity_chance: 25, slow_chance: 25, slow_duration: 50, ..Entity::default() };
        let every = Entity { intensity_effect: -1, intensity_duration: 30, ..slow.clone() };
        let longer = Entity { intensity_chance: 0, intensity_duration: 30, ..slow.clone() };
        let worse = Entity { intensity_chance: -30, intensity_duration: -15, ..every.clone() };
        let mixed = Entity { freeze_chance: 10, ..slow.clone() };
        let push = Entity { intensity_effect: 12, intensity_chance: 0, intensity_duration: 30, ..slow.clone() };
        let after = |stats: &Entity| said(Identity::Intensity, stats, None).lines().skip(1).map(str::to_owned).collect::<Vec<_>>();

        assert_eq!(after(&slow), ["Adds +25% Chance to Slow"]);
        assert_eq!(after(&longer), ["Adds +1.00s^30f Duration to Slow"]);
        assert_eq!(after(&every), ["Adds +25% Chance to all CC", "Adds +1.00s^30f Duration to all CC"]);
        assert_eq!(after(&worse), ["Adds -30% Chance to all CC", "Adds -0.50s^-15f Duration to all CC"]);
        assert_eq!(after(&mixed), ["Adds +25% Chance to Slow"]);
        assert_eq!(after(&push), ["Adds nothing"], "a knockback has no duration to add to");
    }

    // Knockback says how far and how long; a Sage cuts how far unless the cat has Sage Slayer.
    #[test]
    fn knockback_says_how_far_and_how_long() {
        let cat = Entity { knockback_chance: 100, ..Entity::default() };
        let sage = Against { fruit: TraitBonus(0), sage: true, ..Against::default() };

        assert!(said(Identity::Knockback, &cat, None).ends_with("Red\n165 Range for 0.40s^12f"), "laid out like Warp");
        assert!(said(Identity::Knockback, &cat, Some(sage)).ends_with("Red\n82.5 Range for 0.40s^12f"));
        assert!(said(Identity::Knockback, &cat, Some(Against { push: 300, foe: Foe::default().with(Identity::TraitRed), ..sage })).contains("106.5 Range"));
    }

    // Against one enemy a status lasts exactly one time: its fruit, then the Sage's cut.
    #[test]
    fn a_status_against_one_enemy_lasts_one_time() {
        let cat = Entity { freeze_chance: 100, freeze_duration: 90, ..Entity::default() };
        let red = Against { fruit: TraitBonus(300), foe: Foe::default().with(Identity::TraitRed), ..Against::default() };

        assert!(said(Identity::Freeze, &cat, Some(red)).ends_with("Red\nfor 3.60s^108f"), "the time takes the second line, as Weaken's does");
        assert!(said(Identity::Freeze, &cat, Some(Against { sage: true, ..red })).ends_with("for 1.80s^54f"));
    }

    // A Sage with no color of its own leaves its treasure unknown, so the time keeps the treasure range,
    // cut by the Sage, and Versus still picks an end by its mode.
    #[test]
    fn a_lone_sage_keeps_the_treasure_range() {
        let cat = Entity { freeze_chance: 100, knockback_chance: 100, freeze_duration: 90, trait_red: 1, trait_traitless: 1, ..Entity::default() };
        let treasure = red_fruit();
        let sage = Foe::default().with(Identity::TraitSage);
        let alone = Against { sage: true, foe: sage, ..Against::default() };
        let red = Against { fruit: treasure.fruit_against(&cat, sage.with(Identity::TraitRed)), foe: sage.with(Identity::TraitRed), ..alone };
        let versus = |mode: Mode| Lens { mode, versus: true, ..Lens::info() };

        assert!(told(Identity::Freeze, &cat, Some(alone), None, &treasure, versus(Mode::Average)).ends_with("for 1.50s^45f~1.60s^48f"));
        assert!(told(Identity::Freeze, &cat, Some(alone), None, &treasure, versus(Mode::Base)).ends_with("for 1.50s^45f"));
        assert!(told(Identity::Freeze, &cat, Some(alone), None, &treasure, versus(Mode::Maximum)).ends_with("for 1.60s^48f"));
        assert!(told(Identity::Freeze, &cat, Some(red), None, &treasure, versus(Mode::Average)).ends_with("for 1.60s^48f"), "a Red Sage's treasure is known");
        assert!(told(Identity::Knockback, &cat, Some(alone), None, &treasure, versus(Mode::Average)).ends_with("82.5~90 Range for 0.40s^12f"));
    }

    // Uptime follows the time on its line, with or without a picked foe, once there is a cycle to
    // measure it by; a Sage's cut shortens it like the time.
    #[test]
    fn uptime_follows_the_time() {
        let cat = Entity { freeze_chance: 100, freeze_duration: 90, standing_range: 300, time_until_attack_1: 10, attack_1_abilities: 1, attack_count_total: -1, ..Entity::default() };
        let rhythm = |cycle: i32| Some(Rhythm { cycle, ..Rhythm::default() });

        assert!(paced(Identity::Freeze, &cat, None, rhythm(300)).ends_with("Red\nfor 3.00s^90f with 29.7% uptime"));
        assert!(paced(Identity::Freeze, &cat, Some(Against { sage: true, ..Against::default() }), rhythm(300)).ends_with("for 1.50s^45f with 14.7% uptime"));
        assert!(paced(Identity::Freeze, &cat, None, rhythm(60)).ends_with("with 100% uptime"));
        assert!(said(Identity::Freeze, &cat, None).ends_with("for 3.00s^90f"));

        let weakener = Entity { weaken_chance: 100, freeze_duration: 90, weaken_to: 50, ..cat.clone() };
        assert!(paced(Identity::Weaken, &weakener, None, rhythm(300)).ends_with("to 50% Attack Power for 3.00s^90f\nwith 29.7% uptime"), "Weaken's line is long enough already");
        assert_eq!((super::percent(0.9996), super::percent(0.0004), super::percent(0.0)), ("99.9%".to_owned(), "0.1%".to_owned(), "0%".to_owned()));
    }
}

#[cfg(test)]
mod trait_tests {
    use super::{is_trait, DisplayGroup, Identity};

    // The subtraits sit in Headline1 beside abilities that are not traits at all, so the
    // group alone cannot answer this.
    #[test]
    fn the_subtraits_count_as_traits_and_their_neighbors_do_not() {
        for identity in [Identity::TraitStarredAlien, Identity::TraitBehemoth, Identity::TraitColossus, Identity::TraitSage] {
            assert!(is_trait(identity), "{:?} is a subtrait", identity);
            assert!(!matches!(super::get_display_def(identity).group, DisplayGroup::Trait));
        }

        for identity in [Identity::MassiveDamage, Identity::InsaneDamage, Identity::Resist, Identity::AttackOnly] {
            assert!(!is_trait(identity), "{:?} shares Headline1 but is no trait", identity);
        }
    }

    #[test]
    fn the_ordinary_traits_still_count() {
        assert!(is_trait(Identity::TraitRed));
        assert!(is_trait(Identity::TraitAku));
    }
}

#[cfg(test)]
mod tests {
    use codex::combat::REGISTRY;

    use codex::combat::Entity;

    use super::{Magnification, get_display_def};

    // A crown is kept as its own step because the game applies it after rounding; one merged percent loses that.
    #[test]
    fn a_crown_survives_the_text_box() {
        let crowned = Magnification { hitpoints: 75, attack: 100, crown: 150 };

        assert_eq!(crowned.text(), "75/100x150");
        assert_eq!(Magnification::parse(&crowned.text()), crowned);
        assert_eq!(Magnification::parse("200").text(), "200");
        assert_eq!(Magnification::parse("75 x 150"), Magnification { hitpoints: 75, attack: 75, crown: 150 });
        assert_eq!(Magnification::parse(""), Magnification::default());
        assert!(Magnification::typable("75/100x150"));
        assert!(!Magnification::typable("75 percent"));

        // the enemy page's box holds the sign itself, so "300%" has to read as 300
        assert!(Magnification::typable("200%/300%x150"));
        assert_eq!(Magnification::parse("300%"), Magnification::even(300));
        assert_eq!(Magnification::parse("200%/300%"), Magnification::pair(200, 300));
        assert_eq!(Magnification::parse(&crowned.marked()), crowned);
        assert_eq!(Magnification::pair(200, 300).marked(), "200%/300%");
    }

    // A crown folds into one plain percent only where that gives this enemy the very same numbers.
    #[test]
    fn a_crown_folds_only_where_nothing_changes() {
        let crowned = Magnification { hitpoints: 100, attack: 100, crown: 150 };
        let even = Entity { hitpoints: 1000, attack_1_damage: 200, ..Entity::default() };
        let odd = Entity { hitpoints: 1001, attack_1_damage: 200, ..Entity::default() };
        let halved = Magnification { hitpoints: 75, attack: 75, crown: 150 };

        assert_eq!(crowned.folded(&even), Magnification::even(150));
        assert_eq!(crowned.folded(&odd), crowned, "1001 HP is 1501 in the game and 1502 at a plain 150%");
        assert_eq!(halved.folded(&even), halved, "112.5% is not a number the box can hold");
    }

    // 75% at a 150% crown is 112.5%, and the game honors the half.
    #[test]
    fn shown_percents_keep_their_fraction() {
        assert_eq!(Magnification { hitpoints: 75, attack: 100, crown: 150 }.shown(0), ("112.5".to_owned(), "150".to_owned()));
        assert_eq!(Magnification { hitpoints: 1, attack: 1, crown: 130 }.shown(0).0, "1.3");
        assert_eq!(Magnification::even(200).shown(600).0, "1400");
    }

    #[test]
    fn every_registry_ability_has_a_display_def() {
        let unmapped: Vec<_> = REGISTRY
            .iter()
            .map(|ability| ability.identity)
            .filter(|identity| get_display_def(*identity).name == "Unsupported")
            .collect();

        assert!(
            unmapped.is_empty(),
            "these codex REGISTRY abilities have no arm in get_display_def, so they would render \
             as an iconless blank row in statblocks and a bare \"?\" chip in the filters: {:?}",
            unmapped
        );
    }
}
