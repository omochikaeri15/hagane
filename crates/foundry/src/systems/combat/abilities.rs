use codex::cat::unit::TalentGroup;
use codex::combat::orb::RESISTS;
use codex::combat::{get_talent, targets_traits, AttrUnit, AttrValue, Entity, Faction, Foe, Identity, Switch, REGISTRY};
use codex::files::img015;
use tracing::trace;

use crate::systems::combat::{AbilityGroups, AbilityItem, CustomIcon, Mark};
use crate::domains::cat::game::talents;
use crate::systems::combat::lens::{self, Lens};
use crate::systems::combat::registry::{self, AbilityIcon, Against, DisplayGroup, FormatContext, Rhythm, StatContext};
use crate::systems::combat::RenderContext;

const TRAIT: usize = 0;
const HEADLINE_1: usize = 1;
const HEADLINE_2: usize = 2;
const BODY_1: usize = 3;
const BODY_2: usize = 4;
const FOOTER: usize = 5;

pub fn collect_ability_data(ctx: &RenderContext<'_>) -> AbilityGroups {
    collect_ability_data_against(ctx, None, None, Lens::default())
}

pub fn collect_ability_data_against(ctx: &RenderContext<'_>, against: Option<Against>, rhythm: Option<Rhythm>, lens: Lens) -> AbilityGroups {
    trace!("collecting ability rendering data");

    let faction = ctx.final_stats.faction;
    let foe = against.map_or(Foe::default(), |against| against.foe);
    let raised = (lens.versus && lens.switches.lit(Switch::Intensity, lens.mode) && ctx.final_stats.intensity_threshold > 0).then(|| ctx.final_stats.intensified());
    let shown = raised.as_ref().unwrap_or(ctx.final_stats);
    let mut groups: [Vec<AbilityItem>; 6] = Default::default();

    let target_label = match (faction, ctx.is_conjure_unit) {
        (Faction::Enemy, _) => "Cats",
        (Faction::Cat, true) => "Enemies",
        (Faction::Cat, false) => "Target Traits",
    };

    for pure_def in REGISTRY {
        let display_def = registry::get_display_def(pure_def.identity);
        let slot = slot(display_def.group);

        if ctx.is_conjure_unit {
            if slot == TRAIT || slot == HEADLINE_1 { continue; }
            if matches!(pure_def.identity, Identity::Dodge | Identity::ImmuneBossWave | Identity::Conjure | Identity::Kamikaze | Identity::SingleAttack | Identity::AreaAttack) {
                continue;
            }
        }

        let attrs = (pure_def.attributes)(shown);

        if attrs.is_empty() || !leveled(pure_def.identity, ctx.final_stats) { continue; }
        if pure_def.identity.effect_base().is_some() { continue; }

        let boost = pure_def.identity.effect_up().map(|(_, up)| up).filter(|_| ctx.final_stats.effect_up(pure_def.identity) > 0);
        let icon = ctx.global.names.icon(boost.unwrap_or(pure_def.identity));

        let switched = lens::switch_against(ctx.final_stats, pure_def.identity, foe);
        let idle = pure_def.identity == Identity::Weaken && !ctx.final_stats.weakens(foe);
        let format_ctx = FormatContext {
            value: attrs.first().map_or(AttrValue::Finite(0), |(_, value, _)| *value),
            stats: shown,
            target: target_label,
            duration: attrs.iter().find(|(_, _, unit)| *unit == AttrUnit::Frames).map_or(0, |(_, value, _)| frames(*value)),
            magnification: ctx.magnification,
            param: ctx.global.param,
            treasure: ctx.global.treasure,
            names: ctx.global.names,
            against,
            rhythm,
            lens,
        };

        groups[slot].push(AbilityItem {
            identity: pure_def.identity,
            icon_id: standard_icon(icon),
            text: (display_def.formatter)(&format_ctx),
            custom_icon: custom_icon(icon),
            border_id: boost
                .and_then(|up| run_border(ctx, up))
                .or_else(|| pure_def.talent_id.and_then(|talent_id| talent_border(ctx, talent_id)))
                .or_else(|| run_border(ctx, pure_def.identity)),
            mark: Mark::None,
            dimmed: lens.versus && (idle || switched.is_some_and(|switch| !lens.switches.lit(switch, lens.mode))),
            switchable: lens.versus && switched.is_some() && !ctx.is_conjure_unit,
        });
    }

    let resists: Vec<(Identity, i32)> = RESISTS.iter().map(|(content, identity)| (*identity, ctx.final_stats.orb_sum(*content, 0))).filter(|(_, value)| *value > 0).collect();

    if let (Some(talent_data), Some(levels)) = (ctx.talent_data, ctx.talent_levels) {
        let mut talent_headline = Vec::new();

        for (index, group) in talent_data.groups.iter().enumerate() {
            let level = *levels.get(&(index as u8)).unwrap_or(&0);
            if level == 0 { continue; }

            let Some(pure_def) = get_talent(group.ability_id) else { continue; };

            let identity = pure_def.identity;
            let display_def = registry::get_display_def(identity);
            let border_id = pure_def.talent_id.and_then(|talent_id| talent_border(ctx, talent_id));
            let icon = ctx.global.names.icon(identity);
            let icon_id = standard_icon(icon);
            let custom = custom_icon(icon);

            match group.ability_id {
                25 | 26 | 27 | 31 | 32 | 61 | 70 | 71 | 82 => {
                    if let Some(text) = talents::calculate_linked_display(talent_data, levels, index, ctx.base_stats, talents::Scaling { curve: ctx.level_curve, level: ctx.current_level, treasure: ctx.global.treasure }, ctx.final_stats) {
                        talent_headline.push(AbilityItem { identity, icon_id, text, custom_icon: custom, border_id, mark: Mark::None, dimmed: false, switchable: false });
                    }
                },
                18 | 19 | 20 | 21 | 22 | 24 | 30 | 52 | 54 => {
                    let orbed = resists.iter().find(|(held, _)| *held == identity).map_or(0, |(_, value)| *value);
                    let format_ctx = FormatContext {
                        value: AttrValue::Finite(talents::calculate_talent_value(group.min_1, group.max_1, level, group.max_level).wrapping_add(orbed)),
                        stats: ctx.final_stats,
                        target: target_label,
                        duration: 0,
                        magnification: ctx.magnification,
                        param: ctx.global.param,
                        treasure: ctx.global.treasure,
                        names: ctx.global.names,
                        against,
                        rhythm: None,
                        lens,
                    };

                    let text = (display_def.formatter)(&format_ctx);
                    groups[FOOTER].push(AbilityItem { identity, icon_id, text, custom_icon: custom, border_id, mark: Mark::None, dimmed: false, switchable: false });
                },
                _ => {}
            }
        }

        groups[HEADLINE_2].append(&mut talent_headline);
    }

    for (identity, stat, cut) in [(Identity::CostDown, &registry::STAT_COST, ctx.final_stats.run_cost_cut), (Identity::RecoverSpeedUp, &registry::STAT_COOLDOWN, ctx.final_stats.run_recharge_cut)] {
        let Some(border_id) = run_border(ctx, identity) else {
            continue;
        };
        let icon = ctx.global.names.icon(identity);
        let value = (stat.get_value)(&StatContext::cat(ctx.final_stats, None, None, ctx.global.treasure));
        let text = format!("{}: {} (-{cut}%)", stat.display_name, stat.under_talent(value));

        groups[HEADLINE_2].push(AbilityItem { identity, icon_id: standard_icon(icon), text, custom_icon: custom_icon(icon), border_id: Some(border_id), mark: Mark::None, dimmed: false, switchable: false });
    }

    let [group_trait, headline_1, headline_2, body_1, body_2, footer] = groups;

    (group_trait, headline_1, headline_2, body_1, body_2, footer)
}

fn slot(group: DisplayGroup) -> usize {
    match group {
        DisplayGroup::Trait => TRAIT,
        DisplayGroup::Headline1 => HEADLINE_1,
        DisplayGroup::Headline2 => HEADLINE_2,
        DisplayGroup::Body1 => BODY_1,
        DisplayGroup::Body2 => BODY_2,
        DisplayGroup::Footer => FOOTER,
    }
}

fn frames(value: AttrValue) -> i32 {
    match value {
        AttrValue::Finite(amount) => amount,
        AttrValue::Infinite => 0,
    }
}

fn leveled(identity: Identity, stats: &Entity) -> bool {
    match identity {
        Identity::WaveAttack | Identity::MiniWave => stats.wave_level != 0,
        Identity::SurgeAttack | Identity::MiniSurge => stats.surge_level != 0,
        Identity::DeathSurge => stats.death_surge_level != 0,
        _ => true,
    }
}

fn standard_icon(icon: AbilityIcon) -> Option<usize> {
    match icon {
        AbilityIcon::Standard(id) => Some(id),
        AbilityIcon::Custom(_) | AbilityIcon::None => None,
    }
}

fn custom_icon(icon: AbilityIcon) -> CustomIcon {
    match icon {
        AbilityIcon::Custom(custom) => custom,
        AbilityIcon::Standard(_) | AbilityIcon::None => CustomIcon::None,
    }
}

fn run_border(ctx: &RenderContext<'_>, identity: Identity) -> Option<usize> {
    let (_, maxed) = ctx.final_stats.run_marks.iter().find(|(held, _)| *held == identity)?;

    Some(if *maxed { img015::BORDER_GOLD } else { img015::BORDER_RED })
}

fn talent_border(ctx: &RenderContext<'_>, ability_id: u8) -> Option<usize> {
    let (data, levels) = (ctx.talent_data?, ctx.talent_levels?);

    let border_for = |target_id: u8| -> Option<usize> {
        let (index, group) = data.groups.iter().enumerate().find(|(_, group)| group.ability_id == target_id)?;
        let level = *levels.get(&(index as u8)).unwrap_or(&0);

        if level == 0 { return None; }

        let effective_max = if group.max_level == 0 { 1 } else { group.max_level };
        Some(if level >= effective_max { img015::BORDER_GOLD } else { img015::BORDER_RED })
    };

    if let Some(border) = border_for(ability_id) { return Some(border); }
    if ability_id == 23 && let Some(border) = border_for(48) { return Some(border); }

    if !is_trait_id(ability_id) { return None; }

    data.groups.iter().enumerate().any(|(index, group)| {
        *levels.get(&(index as u8)).unwrap_or(&0) > 0 && enables_trait(group, data.type_id, ability_id)
    }).then_some(img015::BORDER_GOLD)
}

fn is_trait_id(id: u8) -> bool {
    (33..=43).contains(&id) || id == 57
}

pub(crate) fn talent_grants(group: &TalentGroup, type_id: u16, talent_id: u8) -> bool {
    group.ability_id == talent_id || enables_trait(group, type_id, talent_id)
}

fn enables_trait(group: &TalentGroup, type_id: u16, target_id: u8) -> bool {
    let bit_idx = match target_id {
        33 => 0, 34 => 1, 35 => 2, 36 => 3, 37 => 4, 38 => 5, 39 => 6, 40 => 7, 41 => 8, 42 => 9, 43 => 10, 57 => 11,
        _ => return false,
    };

    targets_traits(group.ability_id) && (type_id & (1 << bit_idx)) != 0
}
