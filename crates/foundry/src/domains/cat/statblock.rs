use std::collections::HashMap;

use codex::cat::unit::Equipment;
use codex::combat::orb::FIRST_FORM;
use codex::combat::{Entity, Faction, Foe, Identity, Worn, get_talent};

use crate::common::context::GlobalContext;
use crate::common::{files::io, game::region};
use crate::domains::cat::combo;
use crate::domains::cat::game::talents as talent_logic;
use crate::systems::combat::graph::{self, RAISES};
use crate::systems::combat::registry::{AbilityIcon, format_stat, Magnification, StatContext, STAT_ATK_CYCLE, STAT_ATTACK, STAT_COOLDOWN, STAT_COST, STAT_DPS, STAT_HITPOINTS, STAT_KNOCKBACKS, STAT_RANGE, STAT_RARITY, STAT_SPEED};
use crate::systems::combat::{AbilityItem, CustomIcon, Mark, NameBook, RenderContext};
use crate::systems::loadout;
use crate::systems::statblock::{ComboCard, ComboSeat, DetailsData, EvolveCost, EvolveData, EvolveItem, GraphData, OrbFace, SheetHead, SpiritData, StatCell, StatblockData, TalentCard, TalentsData};

use super::files;
use super::game::stats::get_final_stats;
use super::grants::Grants;
use super::level;
use super::orbs;
use super::scanner::CatEntry;
use super::versus;
use crate::systems::combat::lens::{self, Lens, Pace};
use super::waiter::{self, unitid};

pub struct Subject<'a> {
    pub cat: &'a CatEntry,
    pub form: usize,
    pub current_level: i32,
    pub level_input: &'a str,
    pub talent_levels: Option<&'a HashMap<u8, u8>>,
    pub is_conjure_expanded: bool,
    pub global: GlobalContext<'a>,
    pub grants: Option<&'a Grants>,
    pub lens: Lens,
    pub orbs: &'a [Worn],
}

const NO_DESCRIPTION: &str = "No description available";
const XP_ITEM: i32 = 6;
const LEVEL_LABEL: &str = "Lv";

fn head(cat: &CatEntry, form: usize, global: GlobalContext<'_>, top: Option<(String, String)>) -> SheetHead {
    SheetHead {
        id_str: cat.id_str(form),
        name: cat.display_name(form),
        icon: files::portrait(&global.vault.vfs, cat.deploy_icon_paths.get(form).and_then(Option::as_ref)),
        top,
    }
}

fn spoken(lines: Option<&Vec<String>>) -> Vec<String> {
    let held: Vec<String> = lines.map_or_else(Vec::new, |lines| lines.iter().map(|line| line.trim_end().to_owned()).collect());
    let last = held.iter().rposition(|line| !line.is_empty());

    last.map_or_else(Vec::new, |last| held.into_iter().take(last + 1).collect())
}

fn evolve(cat: &CatEntry, form: usize, global: GlobalContext<'_>) -> Option<EvolveData> {
    let vfs = &global.vault.vfs;
    let (materials, cost) = match form {
        2 => (cat.unitbuy.true_form_materials().collect::<Vec<_>>(), cat.unitbuy.true_form_xp_cost),
        3 => (cat.unitbuy.ultra_form_materials().collect::<Vec<_>>(), cat.unitbuy.ultra_form_xp_cost),
        _ => return None,
    };
    let lines = spoken(cat.evolve_text.texts.get(form).and_then(Option::as_ref));

    if materials.is_empty() && lines.is_empty() && cost <= 0 {
        return None;
    }

    let icon = |id: i32| io::gatya_item_icon(vfs, id).map(|path| vfs.source(&path));
    let items = materials.iter().map(|material| EvolveItem { icon: icon(material.item_id), fallback: format!("ID {}", material.item_id), amount: material.quantity }).collect();

    Some(EvolveData { lines, items, cost: (cost > 0).then(|| EvolveCost { icon: icon(XP_ITEM), amount: cost }) })
}

pub fn details(cat: &CatEntry, form: usize, global: GlobalContext<'_>) -> DetailsData {
    let mut description = spoken(cat.description.get(form).and_then(Option::as_ref));

    if description.is_empty() {
        description.push(NO_DESCRIPTION.to_owned());
    }

    let combos = combo::combos(global, cat.id, form)
        .into_iter()
        .map(|held| ComboCard {
            seats: held.members.iter().map(|member| ComboSeat { icon: member.icon.clone(), label: member.label() }).collect(),
            name: held.name,
            effect: held.effect,
            note: held.restriction,
        })
        .collect();

    DetailsData { head: head(cat, form, global, None), description, evolve: evolve(cat, form, global), combos }
}

pub fn talents(subject: Subject<'_>) -> Option<TalentsData> {
    let cat = subject.cat;
    let global = subject.global;
    let vfs = &global.vault.vfs;
    let talent_data = cat.talent_data.as_ref()?;
    let dynamic_stats = unitid(vfs, cat.id as i32);
    let base_stats = dynamic_stats.as_ref().and_then(|forms| forms.get(subject.form))?;
    let none = HashMap::new();
    let levels = subject.talent_levels.unwrap_or(&none);
    let traits = get_final_stats(base_stats, cat.curve.as_ref(), subject.current_level, Some(talent_data), Some(levels), global.treasure);
    let combo_names = global.vault.vds.cats.combo_names(vfs);
    let costs = global.vault.vds.cats.talent_costs(vfs);
    let descriptions = global.vault.vds.cats.descriptions(vfs);
    let scaling = talent_logic::Scaling { curve: cat.curve.as_ref(), level: subject.current_level, treasure: global.treasure };

    let cards = talent_data
        .groups
        .iter()
        .enumerate()
        .map(|(index, group)| {
            let level = levels.get(&(index as u8)).copied().unwrap_or(0);
            let known = get_talent(group.ability_id);
            let name = talent_name(global.names, group.ability_id);
            let (icon_id, custom_icon) = match known.map(|def| global.names.icon(def.identity)) {
                Some(AbilityIcon::Standard(id)) => (Some(id), CustomIcon::None),
                Some(AbilityIcon::Custom(custom)) => (None, custom),
                Some(AbilityIcon::None) | None => (None, CustomIcon::None),
            };
            let reading = talent_logic::calculate_linked_display(talent_data, levels, index, base_stats, scaling, &traits).unwrap_or_default();
            let picture = group.name_image();

            TalentCard {
                item: AbilityItem { identity: known.map_or(Identity::Unknown, |def| def.identity), icon_id, text: name, custom_icon, border_id: None, mark: Mark::None, dimmed: false, switchable: false },
                plate: (picture > 0).then(|| vfs.find(&format!("Skill_name_{picture:03}.png"))).flatten().map(|path| vfs.source(&path)),
                description: talent_logic::describe(group, &descriptions, &combo_names),
                ultra: group.is_ultra(),
                level,
                max_level: group.max_level.max(1),
                cost: talent_logic::get_talent_np_cost(group.cost_id, level, &costs),
                lines: reading.lines().map(str::to_owned).collect(),
            }
        })
        .collect();

    Some(TalentsData {
        head: head(cat, subject.form, global, Some((LEVEL_LABEL.to_owned(), subject.level_input.to_owned()))),
        cost: talent_logic::get_total_np_cost(talent_data, levels, &costs),
        cards,
    })
}

pub(crate) fn talent_name(names: &NameBook, ability_id: u8) -> String {
    names.talent(ability_id).map(str::to_owned).unwrap_or_else(|| {
        get_talent(ability_id).map_or_else(|| format!("Unknown Skill (ID: {ability_id})"), |def| names.ability(def.identity, Faction::Cat).to_owned())
    })
}

fn talented(subject: &Subject<'_>) -> bool {
    subject.grants.is_some() || subject.form >= FIRST_FORM
}

fn gather(subject: &Subject<'_>, catalog: &[Equipment], names: &NameBook, titles: impl FnOnce() -> orbs::Titles, name: String) -> loadout::Unit {
    let cat = subject.cat;
    let (base, plus) = level::split(subject.level_input, cat.unitbuy.level_caps());

    let talents = match (talented(subject), cat.talent_data.as_ref(), subject.talent_levels) {
        (true, Some(data), Some(levels)) => data
            .groups
            .iter()
            .enumerate()
            .filter_map(|(index, group)| {
                let level = u8::try_from(index).ok().and_then(|index| levels.get(&index)).copied().filter(|level| *level > 0)?;

                Some(loadout::Talent { name: talent_name(names, group.ability_id), level, max_level: group.max_level.max(1) })
            })
            .collect(),
        _ => Vec::new(),
    };

    let orbs = match subject.orbs {
        [] => Vec::new(),
        worn => {
            let titles = titles();

            worn.iter().filter_map(|worn| Some(titles.title(names, catalog.get(worn.id as usize)?))).collect()
        }
    };

    loadout::Unit { id: cat.id_str(subject.form), name, level: loadout::level(base, plus), talents, orbs }
}

pub fn loadout(subject: &Subject<'_>, catalog: &[Equipment], format: loadout::Format, spoken: &NameBook) -> loadout::Unit {
    let cat = subject.cat;
    let vfs = &subject.global.vault.vfs;

    let Some(code) = format.language() else {
        return gather(subject, catalog, spoken, || orbs::Titles::load(vfs), cat.display_name(subject.form));
    };

    let names = subject.global.vault.vds.names.pinned(vfs, code);
    let named = region::pinned(vfs, &files::explanation_file(cat.id), code)
        .and_then(|path| waiter::explanation_at(vfs, &path))
        .and_then(|held| held.names.get(subject.form).cloned().flatten())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| cat.id_str(subject.form));

    gather(subject, catalog, &names, || orbs::Titles::pinned(vfs, code), named)
}

pub fn build(subject: Subject<'_>) -> Option<StatblockData> {
    build_against(subject, |_| Foe::default())
}

fn resolved(subject: &Subject<'_>, base_stats: &Entity) -> Entity {
    let form_allows_talents = talented(subject);
    let talent_data = if form_allows_talents { subject.cat.talent_data.as_ref() } else { None };
    let talent_levels = if form_allows_talents { subject.talent_levels } else { None };
    let mut final_stats = get_final_stats(base_stats, subject.cat.curve.as_ref(), subject.current_level, talent_data, talent_levels, subject.global.treasure);

    match subject.grants {
        Some(grants) => grants.apply(&mut final_stats),
        None => orbs::dress(&mut final_stats, base_stats, subject.form, subject.lens.shown(), subject.orbs),
    }

    final_stats
}

fn faces(subject: &Subject<'_>, stats: &Entity, foe: Foe) -> Vec<OrbFace> {
    if subject.form < FIRST_FORM || subject.grants.is_some() || subject.orbs.is_empty() {
        return Vec::new();
    }

    let vfs = &subject.global.vault.vfs;
    let list = subject.global.vault.vds.cats.orbs(vfs);
    let drawn = orbs::Faces::load(vfs);

    subject
        .orbs
        .iter()
        .filter_map(|worn| {
            let shine = orbs::shine(stats, subject.lens.shown(), Some(foe), worn);

            Some(OrbFace { id: worn.id, image: drawn.face(list.get(worn.id as usize)?)?, dimmed: !shine.lit, lit: shine.ringed })
        })
        .collect()
}

pub fn final_stats(subject: &Subject<'_>) -> Option<Entity> {
    let dynamic_stats = unitid(&subject.global.vault.vfs, subject.cat.id as i32)?;

    dynamic_stats.get(subject.form).map(|base_stats| resolved(subject, base_stats))
}

pub fn spirit_stats(subject: &Subject<'_>) -> Option<Entity> {
    let conjure_id = unitid(&subject.global.vault.vfs, subject.cat.id as i32)?.get(subject.form)?.conjure_unit_id;

    versus::spirit_of(&subject.global, conjure_id, subject.cat.curve.as_ref(), subject.current_level).map(|(_, stats)| stats)
}

pub fn build_against(subject: Subject<'_>, versus: impl FnOnce(&Entity) -> Foe) -> Option<StatblockData> {
    let cat = subject.cat;
    let dynamic_stats = unitid(&subject.global.vault.vfs, cat.id as i32);
    let base_stats = dynamic_stats.as_ref().and_then(|forms| forms.get(subject.form))?;
    let form_allows_talents = talented(&subject);
    let talent_data = if form_allows_talents { cat.talent_data.as_ref() } else { None };
    let talent_levels = if form_allows_talents { subject.talent_levels } else { None };
    let final_stats = resolved(&subject, base_stats);

    let lens = lens::fitted(&final_stats, subject.lens);
    let foe = if lens.versus { versus(&final_stats) } else { Foe::default() };
    let ctx = RenderContext {
        global: subject.global,
        base_stats,
        final_stats: &final_stats,
        magnification: Magnification::default(),
        current_level: subject.current_level,
        level_curve: cat.curve.as_ref(),
        talent_data,
        talent_levels,
        is_conjure_unit: false,
    };

    let worn = faces(&subject, &final_stats, foe);

    Some(StatblockData { orbs: worn, ..assemble(&ctx, cat, subject.form, subject.level_input.to_string(), subject.is_conjure_expanded, foe, lens) })
}

fn unraised(subject: &Subject<'_>) -> Vec<AbilityItem> {
    let Some(data) = subject.cat.talent_data.as_ref().filter(|_| talented(subject)) else {
        return Vec::new();
    };
    let level = |index: usize| u8::try_from(index).ok().and_then(|index| subject.talent_levels?.get(&index)).copied().unwrap_or(0);

    data.groups
        .iter()
        .enumerate()
        .filter(|(index, _)| level(*index) == 0)
        .filter_map(|(_, group)| get_talent(group.ability_id).map(|known| known.identity))
        .filter(|identity| RAISES.contains(identity))
        .map(|identity| {
            let (icon_id, custom_icon) = match subject.global.names.icon(identity) {
                AbilityIcon::Standard(id) => (Some(id), CustomIcon::None),
                AbilityIcon::Custom(custom) => (None, custom),
                AbilityIcon::None => (None, CustomIcon::None),
            };

            AbilityItem { identity, icon_id, text: subject.global.names.ability(identity, Faction::Cat).to_owned(), custom_icon, border_id: None, mark: Mark::None, dimmed: true, switchable: false }
        })
        .collect()
}

pub fn graph(subject: Subject<'_>, versus: impl FnOnce(&Entity) -> Foe) -> Option<GraphData> {
    let matched = subject.lens.versus;
    let subject = Subject { lens: graph::dialed(subject.lens), ..subject };
    let cat = subject.cat;
    let dynamic_stats = unitid(&subject.global.vault.vfs, cat.id as i32);
    let base_stats = dynamic_stats.as_ref().and_then(|forms| forms.get(subject.form))?;
    let form_allows_talents = talented(&subject);
    let final_stats = resolved(&subject, base_stats);
    let foe = if matched { versus(&final_stats) } else { Foe::default() };
    let ctx = RenderContext {
        global: subject.global,
        base_stats,
        final_stats: &final_stats,
        magnification: Magnification::default(),
        current_level: subject.current_level,
        level_curve: cat.curve.as_ref(),
        talent_data: if form_allows_talents { cat.talent_data.as_ref() } else { None },
        talent_levels: if form_allows_talents { subject.talent_levels } else { None },
        is_conjure_unit: false,
    };
    let stat_ctx = StatContext::cat(&final_stats, cat.atk_anim_frames[subject.form], Some(&cat.unitbuy), subject.global.treasure);
    let target = graph::typical(subject.global.vault.vds.enemies.stats(&subject.global.vault.vfs).iter());
    let mut rows = graph::rows(&final_stats, foe, versus::abilities(&ctx, foe, false, Pace::of(&stat_ctx), subject.lens));

    rows.raises.extend(unraised(&subject));

    Some(GraphData {
        is_cat: true,
        head: head(cat, subject.form, subject.global, Some((LEVEL_LABEL.to_owned(), subject.level_input.to_owned()))),
        tag: lens::mode_label(subject.lens.mode).to_owned(),
        orbs: faces(&subject, &final_stats, foe),
        curve: graph::curve(&stat_ctx, &lens::rules(&subject.global), target, foe, versus::terms(&ctx, foe), subject.lens),
        rows,
    })
}

fn assemble(
    ctx: &RenderContext<'_>,
    cat_entry: &CatEntry,
    current_form: usize,
    level_input: String,
    is_conjure_expanded: bool,
    foe: Foe,
    lens: Lens,
) -> StatblockData {
    let anim_frames = cat_entry.atk_anim_frames[current_form];
    let stat_ctx = StatContext::cat(ctx.final_stats, anim_frames, Some(&cat_entry.unitbuy), ctx.global.treasure);
    let cycle = (STAT_ATK_CYCLE.get_value)(&stat_ctx);

    let spirit = if is_conjure_expanded { build_spirit_data(ctx, lens.versus.then_some(foe), lens) } else { None };
    let (traits, h1, h2, b1, b2, footer) = versus::abilities(ctx, foe, spirit.as_ref().is_some_and(|(_, controls)| *controls), Pace::of(&stat_ctx), lens);
    let spirit_data = spirit.map(|(data, _)| data);

    let headers_1 = vec![
        STAT_ATTACK.display_name.to_string(),
        STAT_DPS.display_name.to_string(),
        STAT_RANGE.display_name.to_string(),
        STAT_ATK_CYCLE.display_name.to_string(),
        STAT_RARITY.display_name.to_string(),
    ];

    let felt = versus::felt(ctx, &stat_ctx, foe, lens, is_conjure_expanded);
    let shown = |held: &Option<(String, Mark)>, plain: String| held.as_ref().map_or(plain, |(text, _)| text.clone());
    let marked = |held: &Option<(String, Mark)>| held.as_ref().map_or(Mark::None, |(_, mark)| *mark);

    let data_1 = vec![
        StatCell::Text(shown(&felt.attack, format_stat(&STAT_ATTACK, &stat_ctx))),
        StatCell::Text(shown(&felt.dps, format_stat(&STAT_DPS, &stat_ctx))),
        StatCell::Text(ctx.final_stats.standing_range.to_string()),
        StatCell::Frames(cycle),
        StatCell::Text(format_stat(&STAT_RARITY, &stat_ctx)),
    ];
    let marks_1 = vec![marked(&felt.attack), marked(&felt.dps), Mark::None, Mark::None, Mark::None];

    let headers_2 = vec![
        STAT_HITPOINTS.display_name.to_string(),
        STAT_KNOCKBACKS.display_name.to_string(),
        STAT_SPEED.display_name.to_string(),
        STAT_COOLDOWN.display_name.to_string(),
        STAT_COST.display_name.to_string(),
    ];

    let cd_frames = (STAT_COOLDOWN.get_value)(&stat_ctx);

    let marks_2 = vec![marked(&felt.hitpoints), Mark::None, Mark::None, Mark::None, Mark::None];
    let data_2 = vec![
        StatCell::Text(shown(&felt.hitpoints, ctx.final_stats.hitpoints.to_string())),
        StatCell::Text(ctx.final_stats.knockbacks.to_string()),
        StatCell::Text(ctx.final_stats.speed.to_string()),
        StatCell::Frames(cd_frames),
        StatCell::Text(format_stat(&STAT_COST, &stat_ctx)),
    ];

    StatblockData {
        is_cat: true,
        id_str: cat_entry.id_str(current_form),
        name: cat_entry.display_name(current_form),
        icon: files::portrait(&ctx.global.vault.vfs, cat_entry.deploy_icon_paths[current_form].as_ref()),
        top_label: LEVEL_LABEL.to_string(),
        top_value: level_input,
        headers_1,
        data_1,
        headers_2,
        data_2,
        marks_1,
        marks_2,
        traits, h1, h2, b1, b2, footer, spirit_data,
        tag: lens::tag(ctx.final_stats, lens),
        orbs: Vec::new(),
    }
}

fn build_spirit_data(ctx: &RenderContext<'_>, foe: Option<Foe>, lens: Lens) -> Option<(SpiritData, bool)> {
    let (base, stats) = versus::spirit(ctx)?;
    let spirit_ctx = versus::spirit_context(ctx, &base, &stats);
    let (traits, h1, h2, b1, b2, footer) = versus::spirit_abilities(&spirit_ctx, foe, lens);
    let area_icon = match ctx.global.names.icon(Identity::AreaAttack) {
        AbilityIcon::Standard(cut) => Some(cut),
        AbilityIcon::Custom(_) | AbilityIcon::None => None,
    };
    let data = SpiritData {
        dmg_text: versus::spirit_damage(&spirit_ctx, foe, lens),
        area_icon,
        traits,
        h1,
        h2,
        b1,
        b2,
        footer,
    };

    Some((data, stats.controls()))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use codex::cat::unit::{Talent, TalentGroup, UnitBuy, UnitEvolve};
    use codex::files::{Localizable, Param};

    use crate::systems::combat::NameBook;
    use crate::systems::treasure::Bonus;
    use crate::{Memory, Vault};

    use super::*;

    // The website's entries come from its worker, and the shared talent tables do not survive the trip.
    #[test]
    fn talents_are_priced_without_the_entrys_shared_tables() {
        let held = |body: &str| -> Arc<[u8]> { body.as_bytes().into() };
        let row = vec!["1"; 60].join(",");
        let files = vec![
            (files::stats_file(0).into(), held(&[row.as_str(); 4].join("\n"))),
            (files::SKILL_LEVEL.into(), held("lvID,lv1,lv2,lv3\n1,25,5,5\n2,50\n")),
            (files::SKILL_DESCRIPTIONS.into(), held("textID|text\n1|Hits harder\n")),
        ];
        let vault = Vault::with_priority(&[]);

        vault.vfs.create(Memory { key: "game", files }).unwrap();

        let group = |cost_id, max_level| TalentGroup { ability_id: 1, text_id: 1, cost_id, max_level, ..Default::default() };
        let cat = CatEntry {
            id: 0,
            image_path: None,
            banner_paths: Default::default(),
            deploy_icon_paths: Default::default(),
            names: Default::default(),
            description: Default::default(),
            forms: [true; 4],
            stats: Default::default(),
            curve: None,
            atk_anim_frames: Default::default(),
            egg_ids: None,
            talent_data: Some(Talent { id: 0, type_id: 0, groups: vec![group(1, 3), group(2, 1)] }),
            unitbuy: UnitBuy::default(),
            evolve_text: UnitEvolve::default(),
            id_width: 3,
            talent_costs: Arc::default(),
            skill_descriptions: Arc::default(),
        };
        let levels = HashMap::from([(0, 3), (1, 1)]);
        let (param, localizable, treasure, names) = (Param::default(), Localizable::default(), Bonus::default(), NameBook::default());
        let data = talents(Subject {
            cat: &cat,
            form: 2,
            current_level: 50,
            level_input: "50",
            talent_levels: Some(&levels),
            is_conjure_expanded: false,
            global: GlobalContext { param: &param, localizable: &localizable, vault: &vault, treasure: &treasure, names: &names },
            grants: None,
            lens: Lens::default(),
            orbs: &[],
        })
        .unwrap();

        assert_eq!(data.cost, 85);
        assert_eq!(data.cards.iter().map(|card| card.cost).collect::<Vec<_>>(), [35, 50]);
        assert_eq!(data.cards.iter().map(|card| card.description.as_str()).collect::<Vec<_>>(), ["Hits harder", "Hits harder"]);
    }
}
