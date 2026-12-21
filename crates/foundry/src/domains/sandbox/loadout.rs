use std::collections::BTreeMap;

use codex::combat::Worn;
use codex::combat::orb::FIRST_FORM;

use crate::common::context::GlobalContext;
use crate::domains::cat::scanner::CatEntry;
use crate::domains::cat::statblock::{self, Subject};
use crate::domains::cat::{level, orbs};
use crate::systems::combat::NameBook;
use crate::systems::combat::lens::Lens;
use crate::systems::loadout::{self, Format};
use crate::systems::tech::TECHS;
use crate::systems::treasure;

use super::base::{self, Parts};
use super::config::{self, Config, ITEMS};
use super::lineup::{Lineup, Member, UNNAMED};

const BARE: i32 = 0;

pub struct Sources<'a> {
    pub cats: &'a [CatEntry],
    pub config: &'a Config,
    pub parts: &'a Parts,
    pub treasures: &'a treasure::Catalog,
    pub global: GlobalContext<'a>,
    pub version: &'a str,
}

fn worn(member: &Member, cat: &CatEntry, global: GlobalContext<'_>) -> Vec<Worn> {
    if member.form < FIRST_FORM {
        return Vec::new();
    }

    let vault = global.vault;
    let count = vault.vds.cats.orb_slots(&vault.vfs).get(&cat.id).copied().unwrap_or(0);
    let gates = vault.vds.cats.orb_gates(&vault.vfs);
    let doors = member.open(count, gates.get(&cat.id), cat.unitbuy.level_caps());

    orbs::worn(&vault.vds.cats.orbs(&vault.vfs), &vault.vds.cats.orb_masks(&vault.vfs), orbs::picked(&member.orbs, &doors))
}

fn unit(member: &Member, sources: &Sources<'_>, format: Format, spoken: &NameBook) -> loadout::Unit {
    let Some(cat) = sources.cats.iter().find(|cat| cat.id == member.id) else {
        let id = format!("{:03}-{}", member.id, member.form + 1);

        return loadout::Unit { name: id.clone(), id, level: member.level.clone(), ..loadout::Unit::default() };
    };

    let global = sources.global;
    let worn = worn(member, cat, global);
    let subject = Subject {
        cat,
        form: member.form,
        current_level: level::total(&member.level, cat.unitbuy.level_caps()),
        level_input: &member.level,
        talent_levels: Some(&member.talents),
        is_conjure_expanded: false,
        global,
        grants: None,
        lens: Lens::default(),
        orbs: &worn,
    };

    statblock::loadout(&subject, &global.vault.vds.cats.orbs(&global.vault.vfs), format, spoken)
}

fn part(id: i32, entry: &str, highest: &BTreeMap<i32, i32>, effect: String, names: &NameBook) -> loadout::Part {
    loadout::Part {
        effect,
        name: base::set_name(id, names),
        set: base::name(id),
        level: config::level(entry, highest.get(&id).copied().unwrap_or(1)),
        plain: id == BARE,
    }
}

fn base(sources: &Sources<'_>, names: &NameBook) -> loadout::Base {
    let config = sources.config;
    let parts = sources.parts;
    let cannon = config.cannon.unwrap_or(BARE);
    let fitted = |id: Option<i32>| id.filter(|id| *id != BARE);
    let castle = config.castle(parts.castle);

    loadout::Base {
        cannon: Some(part(cannon, &config.cannon_level, &parts.cannons, base::cannon_effect(cannon, names), names)),
        foundation: fitted(config.foundation).map(|id| part(id, &config.foundation_level, &parts.foundations, parts.foundation_label(id, names), names)),
        style: fitted(config.style).map(|id| part(id, &config.style_level, &parts.styles, parts.style_label(id, names), names)),
        castle: (castle < parts.castle).then_some(castle),
        techs: TECHS
            .iter()
            .enumerate()
            .filter_map(|(index, tech)| {
                let (held, plus) = config.tech(index, &parts.techs);

                ((held, plus) != parts.techs.get(index)).then(|| (tech.name.to_owned(), loadout::level(held, plus)))
            })
            .collect(),
        treasures: treasure::shortfalls(sources.treasures, &config.treasure),
        powerups: ITEMS.iter().zip(config.items_off).filter(|(_, off)| !off).map(|(item, _)| (*item).to_owned()).collect(),
        altar: config.altar(),
    }
}

pub fn lineup(lineup: &Lineup, sources: &Sources<'_>, format: Format) -> loadout::Lineup {
    let global = sources.global;
    let spoken = global.vault.vds.names.book(&global.vault.vfs, global.localizable);

    loadout::Lineup {
        version: sources.version.to_owned(),
        name: lineup.name.clone(),
        title: Some(lineup.name.trim()).filter(|name| !name.is_empty() && *name != UNNAMED).map(str::to_owned),
        base: base(sources, &spoken),
        units: lineup.slots.iter().map(|member| unit(member, sources, format, &spoken)).collect(),
    }
}
