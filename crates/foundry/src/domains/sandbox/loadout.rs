use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use tracing::warn;

use codex::combat::Worn;
use codex::combat::orb::FIRST_FORM;
use codex::files::{Localizable, Param};

use crate::Vault;
use crate::common::context::GlobalContext;
use crate::common::{files::formats, game::region};
use crate::domains::cat::game::stats::seeded_level;
use crate::domains::cat::scanner::{self, CatEntry};
use crate::domains::cat::statblock::{self, Subject};
use crate::domains::cat::{files, level, orbs, waiter};
use crate::domains::settings::{lang, ScannerConfig, Settings};
use crate::systems::combat::{Bodies, NameBook};
use crate::systems::combat::lens::Lens;
use crate::systems::loadout::{self, folded, Format, ENGLISH};
use crate::systems::statblock::{LineupExtra, LineupPart, LineupSeat, LineupSheet, LineupTalent, LineupTreasure, LineupTreasures, OrbFace};
use crate::systems::tech::TECHS;
use crate::systems::treasure;

use super::base::{self, Parts};
use super::config::{self, Config, ITEMS};
use super::lineup::{Lineup, Member, LINEUP_SLOTS, UNNAMED};
use super::replay;

pub const ICON_SHEET: &str = "img015";
pub const ITEM_SHEET: &str = "img019";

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

fn enlisted(unit: &replay::Unit, cats: &[CatEntry]) -> Member {
    let id = u32::try_from(unit.unit).unwrap_or(0);
    let groups = cats.iter().find(|cat| cat.id == id).and_then(|cat| cat.talent_data.as_ref());
    let talents = unit
        .talents
        .iter()
        .filter_map(|(ability, level)| {
            let index = groups?.groups.iter().position(|group| i32::from(group.ability_id) == *ability)?;

            Some((u8::try_from(index).ok()?, u8::try_from(*level).ok()?))
        })
        .collect();
    let mut orbs: Vec<Option<u32>> = Vec::new();

    for (slot, orb) in &unit.orbs {
        if let (Ok(slot), Ok(orb)) = (usize::try_from(*slot), u32::try_from(*orb)) {
            if orbs.len() <= slot {
                orbs.resize(slot + 1, None);
            }

            orbs[slot] = Some(orb);
        }
    }

    Member { id, form: usize::try_from(unit.form).unwrap_or(0), level: loadout::level(unit.level, unit.plus), talents, orbs }
}

pub fn recorded(setup: &replay::Setup, cats: &[CatEntry], name: &str, castle_part: i32) -> (Lineup, Config) {
    let held = |id: i32| setup.parts.get(&id).copied().unwrap_or_default();
    let fitted = |id: i32| (id != BARE).then_some(id);
    let leveled = |id: i32, level: i32| if id == BARE { String::new() } else { level.to_string() };
    let mut config = Config { treasure: treasure::Config::recorded(&treasure::recorded_levels(&setup.treasures)), ..Config::default() };

    for (index, tech) in TECHS.iter().enumerate() {
        if let (Some(entry), Some(level)) = (config.techs.get_mut(index), setup.tech.get(tech.slot)) {
            *entry = loadout::level(level.level, level.plus);
        }
    }

    for (off, stocked) in config.items_off.iter_mut().zip(&setup.items) {
        *off = !stocked;
    }

    config.cannon = fitted(setup.cannon);
    config.style = fitted(setup.style);
    config.foundation = fitted(setup.foundation);
    config.cannon_level = leveled(setup.cannon, held(setup.cannon).cannon);
    config.style_level = leveled(setup.style, held(setup.style).style);
    config.foundation_level = leveled(setup.foundation, held(setup.foundation).foundation);
    config.castle_level = setup.parts.get(&castle_part).map_or_else(String::new, |parts| parts.cannon.to_string());
    config.altar_level = setup.altar.map_or_else(String::new, |level| level.to_string());

    let lineup = Lineup { name: name.to_owned(), slots: setup.lineup.iter().map(|unit| enlisted(unit, cats)).collect(), ..Lineup::default() };

    (lineup, config)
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

pub fn rehearse(staged: &replay::Staged, castle_part: i32) {
    let Some(save) = staged.summary.save.as_ref() else {
        return;
    };
    let vault = &staged.vault;
    let (param, localizable, treasure, names) = (Param::default(), Localizable::default(), treasure::Bonus::default(), NameBook::default());
    let (held, config) = recorded(&save.setup, &staged.cats, UNNAMED, castle_part);
    let parts = Parts::load(&vault.vfs);
    let treasures = vault.vds.treasures.catalog(&vault.vfs);
    let global = GlobalContext { param: &param, localizable: &localizable, vault, treasure: &treasure, names: &names, bodies: Bodies::default() };
    let sources = Sources { cats: &staged.cats, config: &config, parts: &parts, treasures: &treasures, global, version: &save.version };

    drop(lineup(&held, &sources, Format::WikiText));
    drop(picture(&held, &sources));

    for sheet in [ICON_SHEET, ITEM_SHEET] {
        drop(formats::sheets(&vault.vfs, sheet));
    }
}

pub fn keepsakes(vault: &Vault, save: replay::Save, config: &ScannerConfig, castle_part: i32) -> Vec<(Box<str>, PathBuf)> {
    let staged = replay::staged(replay::Summary { save: Some(save), ..replay::Summary::default() }, vault.fork(), config);

    rehearse(&staged, castle_part);
    replay::kept(&staged.vault)
}

const CASTLE_NAME: &str = "Cat Base";
const ALTAR_NAME: &str = "Aku Altar Seal";
const ALTAR_NONE: &str = "None";

fn seated(member: &Member, unit: &loadout::Unit, sources: &Sources<'_>, faces: &orbs::Faces) -> LineupSeat {
    let global = sources.global;
    let vfs = &global.vault.vfs;
    let bare = |icon| LineupSeat { icon, name: unit.name.clone(), id: unit.id.clone(), level: unit.level.clone(), talents: Vec::new(), orbs: Vec::new() };

    let Some(cat) = sources.cats.iter().find(|cat| cat.id == member.id) else {
        return bare(scanner::orphan_icon(vfs, member.id, member.form).map(|path| vfs.source(&path)));
    };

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
    let talents = match member.form >= FIRST_FORM {
        true => statblock::talents(subject).map_or_else(Vec::new, |held| {
            held.cards.into_iter().filter(|card| card.level > 0).map(|card| LineupTalent { item: card.item, level: card.level, max_level: card.max_level }).collect()
        }),
        false => Vec::new(),
    };
    let catalog = global.vault.vds.cats.orbs(vfs);
    let orbs = worn.iter().filter_map(|held| Some(OrbFace { id: held.id, image: faces.face(catalog.get(held.id as usize)?)?, dimmed: false, lit: false })).collect();

    LineupSeat { talents, orbs, ..bare(scanner::deploy_icon(vfs, cat, member.form).map(|path| vfs.source(&path))) }
}

pub fn picture(lineup: &Lineup, sources: &Sources<'_>) -> LineupSheet {
    let vfs = &sources.global.vault.vfs;
    let config = sources.config;
    let written = self::lineup(lineup, sources, Format::Yaml);
    let faces = if lineup.slots.iter().any(|member| member.equipped().next().is_some()) { orbs::Faces::load(vfs) } else { orbs::Faces::default() };
    let part = |label: &'static str, art: String, held: Option<&loadout::Part>| {
        held.map(|held| LineupPart { label, art: vfs.find(&art).map(|path| vfs.source(&path)), name: held.name.clone(), effect: held.effect.clone(), level: held.level })
    };
    let base = &written.base;
    let parts = [
        part("Cannon", base::cannon_art(config.cannon.unwrap_or(BARE)), base.cannon.as_ref()),
        part("Foundation", base::foundation_art(config.foundation.unwrap_or(BARE)), base.foundation.as_ref()),
        part("Style", base::style_art(config.style.unwrap_or(BARE)), base.style.as_ref()),
    ];
    let extra = |name: &str, value: String| LineupExtra { name: name.to_owned(), value };
    let extras = vec![
        extra(CASTLE_NAME, format!("Lv{}", config.castle(sources.parts.castle))),
        extra(ALTAR_NAME, base.altar.map_or_else(|| ALTAR_NONE.to_owned(), |level| level.to_string())),
    ];

    LineupSheet {
        seats: lineup.slots.iter().zip(&written.units).map(|(member, unit)| seated(member, unit, sources, &faces)).collect(),
        parts: parts.into_iter().flatten().collect(),
        powerups: config.items_off.iter().map(|off| !off).collect(),
        extras,
        techs: base.techs.iter().map(|(name, level)| extra(name, level.to_owned())).collect(),
        treasures: treasure::ARCS
            .iter()
            .zip(treasure::gaps(sources.treasures, &config.treasure))
            .filter(|(_, sets)| !sets.is_empty())
            .map(|(arc, sets)| LineupTreasures { head: format!("{arc} Treasures"), sets: sets.into_iter().map(|set| LineupTreasure { name: set.name, pips: set.chapters }).collect() })
            .collect(),
        text: loadout::lineup_yaml(&written),
        name: written.name,
        version: written.version,
    }
}

pub struct Imported {
    pub lineup: Lineup,
    pub config: Option<Config>,
}

struct Reader<'a> {
    sources: &'a Sources<'a>,
    settings: &'a Settings,
    spoken: NameBook,
    english: NameBook,
    shown: HashMap<String, (u32, usize)>,
    pinned: Option<HashMap<String, (u32, usize)>>,
    titled: Option<HashMap<String, u32>>,
    abroad: Option<HashMap<String, u32>>,
    tongues: OnceCell<Vec<Tongue>>,
}

struct Tongue {
    names: NameBook,
    titles: orbs::Titles,
    sets: treasure::Sets,
}

impl Reader<'_> {
    fn tongues(&self) -> &[Tongue] {
        self.tongues.get_or_init(|| {
            let vault = self.sources.global.vault;

            lang::choices().map(|(code, _)| Tongue { names: vault.vds.names.native(&vault.vfs, code), titles: orbs::Titles::pinned(&vault.vfs, code), sets: vault.vds.treasures.sets(&vault.vfs, code) }).collect()
        })
    }

    fn books(&self) -> impl Iterator<Item = &NameBook> {
        [&self.spoken, &self.english].into_iter().chain(std::iter::once_with(|| self.tongues()).flatten().map(|tongue| &tongue.names))
    }

    fn titled_by(&self, books: &[(&orbs::Titles, &NameBook)]) -> HashMap<String, u32> {
        let vault = self.sources.global.vault;
        let mut held = HashMap::new();

        for (index, orb) in vault.vds.cats.orbs(&vault.vfs).iter().enumerate() {
            for (titles, names) in books {
                if let Ok(index) = u32::try_from(index) {
                    held.entry(folded(&titles.title(names, orb))).or_insert(index);
                }
            }
        }

        held
    }

    fn treasure(&self, arc: usize, name: &str) -> String {
        let catalog = self.sources.treasures;

        if treasure::known(catalog, arc, name) {
            return name.to_owned();
        }

        self.tongues().iter().find_map(|tongue| treasure::translated(catalog, arc, name, &tongue.sets)).unwrap_or_else(|| name.to_owned())
    }

    fn named(&mut self, name: &str) -> Option<(u32, usize)> {
        let wanted = folded(name);

        if let Some(found) = self.shown.get(&wanted) {
            return Some(*found);
        }

        let sources = self.sources;
        let pinned = self.pinned.get_or_insert_with(|| {
            let vfs = &sources.global.vault.vfs;
            let mut held = HashMap::new();

            for cat in sources.cats {
                let explained = region::pinned(vfs, &files::explanation_file(cat.id), ENGLISH).and_then(|path| waiter::explanation_at(vfs, &path));

                for (form, name) in explained.iter().flat_map(|explained| explained.names.iter().enumerate()) {
                    if let Some(name) = name.as_deref().filter(|name| !name.trim().is_empty()) {
                        held.entry(folded(name)).or_insert((cat.id, form));
                    }
                }
            }

            held
        });

        pinned.get(&wanted).copied()
    }

    fn orb(&mut self, title: &str) -> Option<u32> {
        let wanted = folded(title);

        if self.titled.is_none() {
            let vfs = &self.sources.global.vault.vfs;
            let held = self.titled_by(&[(&orbs::Titles::load(vfs), &self.spoken), (&orbs::Titles::pinned(vfs, ENGLISH), &self.english)]);

            self.titled = Some(held);
        }

        if let Some(found) = self.titled.as_ref().and_then(|held| held.get(&wanted)) {
            return Some(*found);
        }

        if self.abroad.is_none() {
            let books: Vec<(&orbs::Titles, &NameBook)> = self.tongues().iter().map(|tongue| (&tongue.titles, &tongue.names)).collect();
            let held = self.titled_by(&books);

            self.abroad = Some(held);
        }

        self.abroad.as_ref().and_then(|held| held.get(&wanted)).copied()
    }

    fn seat(&mut self, unit: &loadout::Unit) -> Option<Member> {
        let stated = loadout::address(&unit.id).or_else(|| loadout::address(&unit.name));
        let (id, form) = stated.or_else(|| self.named(&unit.name))?;
        let sources = self.sources;

        let Some(cat) = sources.cats.iter().find(|cat| cat.id == id) else {
            return Some(Member { id, form, level: unit.level.clone(), ..Member::default() });
        };

        let vault = sources.global.vault;
        let caps = cat.unitbuy.level_caps();
        let form = if cat.forms.get(form).copied().unwrap_or(false) { form } else { cat.forms.iter().rposition(|exists| *exists).unwrap_or(0) };
        let level = match !unit.level.is_empty() && level::typable(&unit.level) {
            true => level::capped(&unit.level, caps),
            false => seeded_level(cat, self.settings).1,
        };
        let mut talents: HashMap<u8, u8> = HashMap::new();

        for talent in &unit.talents {
            let wanted = folded(&talent.name);
            let found = self.books().find_map(|names| {
                cat.talent_data.iter().flat_map(|data| data.groups.iter().enumerate()).find_map(|(index, group)| {
                    let index = u8::try_from(index).ok().filter(|index| !talents.contains_key(index))?;

                    (folded(&statblock::talent_name(names, group.ability_id)) == wanted).then_some((index, group.max_level.max(1)))
                })
            });

            match found {
                Some((index, most)) => {
                    talents.insert(index, talent.level.clamp(1, most));
                }
                None => warn!("{} has no talent called {}, so it was left out", unit.name, talent.name),
            }
        }

        let mut worn: Vec<Option<u32>> = vec![None; vault.vds.cats.orb_slots(&vault.vfs).get(&id).copied().unwrap_or(0)];

        if !unit.orbs.is_empty() {
            let catalog = vault.vds.cats.orbs(&vault.vfs);
            let allowance = orbs::Allowance::of(cat, vault.vds.cats.orb_masks(&vault.vfs));

            for title in &unit.orbs {
                let fits = self.orb(title).filter(|orb| orbs::kind(&catalog, *orb).is_some_and(|kind| allowance.permits(kind)));

                match (fits, worn.iter_mut().find(|held| held.is_none())) {
                    (Some(orb), Some(open)) => *open = Some(orb),
                    _ => warn!("{} cannot hold an orb called {title}, so it was left out", unit.name),
                }
            }
        }

        Some(Member { id, form, level, talents, orbs: worn }.ultra_floor())
    }

    fn fit(&self, part: Option<&loadout::Part>, table: &BTreeMap<i32, i32>, label: impl Fn(i32, &NameBook) -> String) -> (Option<i32>, String) {
        let Some(part) = part else {
            return (None, String::new());
        };

        let (name, effect) = (folded(&part.name), folded(&part.effect));
        let ids = || std::iter::once(BARE).chain(table.keys().copied());
        let called = |id: &i32| [base::set_name(*id, &self.spoken), base::set_name(*id, &self.english), base::name(*id)].iter().any(|held| folded(held) == name);
        let found = match part.plain {
            true => Some(BARE),
            false => ids()
                .find(called)
                .or_else(|| ids().find(|id| !effect.is_empty() && folded(&label(*id, &self.spoken)) == effect))
                .or_else(|| self.tongues().iter().find_map(|tongue| ids().find(|id| folded(&base::set_name(*id, &tongue.names)) == name)))
                .or_else(|| self.tongues().iter().filter(|_| !effect.is_empty()).find_map(|tongue| ids().find(|id| folded(&label(*id, &tongue.names)) == effect))),
        };

        let Some(id) = found else {
            warn!("No base part is called {}, so the default was kept", part.name);

            return (None, String::new());
        };

        let highest = table.get(&id).copied().unwrap_or(1);

        (Some(id), if part.level > 0 && part.level < highest { part.level.to_string() } else { String::new() })
    }

    fn settle(&self, held: &loadout::Base, format: Format) -> Config {
        let sources = self.sources;
        let parts = sources.parts;
        let mut config = sources.config.clone();

        (config.cannon, config.cannon_level) = self.fit(held.cannon.as_ref(), &parts.cannons, base::cannon_effect);
        (config.foundation, config.foundation_level) = self.fit(held.foundation.as_ref(), &parts.foundations, |id, names| parts.foundation_label(id, names));
        (config.style, config.style_level) = self.fit(held.style.as_ref(), &parts.styles, |id, names| parts.style_label(id, names));

        for (item, off) in ITEMS.iter().zip(&mut config.items_off) {
            *off = !held.powerups.iter().any(|named| folded(named) == folded(item));
        }

        if format != Format::Yaml {
            return config;
        }

        config.castle_level = held.castle.filter(|level| *level < parts.castle).map_or_else(String::new, |level| level.to_string());
        config.altar_level = held.altar.map_or_else(String::new, |level| level.to_string());
        config.techs = Default::default();

        for (name, level) in &held.techs {
            let slot = TECHS.iter().position(|tech| folded(tech.name) == folded(name)).and_then(|index| config.techs.get_mut(index));

            match slot.filter(|_| level::typable(level)) {
                Some(slot) => slot.clone_from(level),
                None => warn!("No tech is called {name} with a level of {level}, so it was left at its highest"),
            }
        }

        let short: [Vec<(String, i32)>; 3] = std::array::from_fn(|arc| held.treasures.get(arc).into_iter().flatten().map(|(name, value)| (self.treasure(arc, name), *value)).collect());

        treasure::restore(sources.treasures, &mut config.treasure, &short);

        config
    }
}

pub fn import(text: &str, sources: &Sources<'_>, settings: &Settings) -> Option<Imported> {
    let sheet = loadout::read(text)?;
    let global = sources.global;
    let vfs = &global.vault.vfs;
    let mut shown = HashMap::new();

    for cat in sources.cats {
        for (form, name) in cat.names.iter().enumerate().filter(|(form, _)| cat.forms.get(*form).copied().unwrap_or(false)) {
            if let Some(name) = name.as_deref().filter(|name| !name.trim().is_empty()) {
                shown.entry(folded(name)).or_insert((cat.id, form));
            }
        }
    }

    let mut reader = Reader {
        sources,
        settings,
        spoken: global.vault.vds.names.book(vfs, global.localizable),
        english: global.vault.vds.names.pinned(vfs, ENGLISH),
        shown,
        pinned: None,
        titled: None,
        abroad: None,
        tongues: OnceCell::new(),
    };
    let name = sheet.name.as_deref().map(str::trim).filter(|name| !name.is_empty()).unwrap_or(UNNAMED);
    let mut lineup = Lineup { name: name.to_owned(), ..Lineup::default() };

    for unit in &sheet.units {
        if lineup.slots.len() >= LINEUP_SLOTS {
            break;
        }

        match reader.seat(unit) {
            Some(member) if lineup.find(member.id).is_none() => lineup.slots.push(member),
            Some(_) => {}
            None => warn!("No cat is called {}, so it was left out of the lineup", unit.name),
        }
    }

    let config = sheet.base.as_ref().map(|base| reader.settle(base, sheet.format));

    Some(Imported { lineup, config })
}

#[cfg(test)]
mod tests {
    use crate::systems::tech::TechCaps;

    use super::*;

    const CASTLE: i32 = 0;

    // a replay only holds what the engine was handed, so the lineup and base read back from it have to hand the engine the same again
    #[test]
    fn a_recorded_setup_reads_back_as_the_lineup_and_base_it_was() {
        let mut setup = replay::Setup {
            lineup: vec![replay::Unit { unit: 43, form: 2, level: 50, plus: 70, talents: vec![(99, 5)], orbs: vec![(1, 7)] }, replay::Unit { unit: 1, form: 0, level: 20, plus: 0, ..replay::Unit::default() }],
            tech: vec![replay::Level::default(); 11],
            treasures: vec![vec![3, 2, 0], vec![1]],
            cannon: 4,
            style: 0,
            foundation: 2,
            items: vec![true, false, false, true, false, false],
            altar: Some(12),
            ..replay::Setup::default()
        };

        setup.tech[TECHS[0].slot] = replay::Level { level: 12, plus: 3 };
        setup.tech[TECHS[1].slot] = replay::Level { level: 7, plus: 0 };
        setup.parts.insert(4, replay::Parts { cannon: 9, ..replay::Parts::default() });
        setup.parts.insert(2, replay::Parts { foundation: 5, ..replay::Parts::default() });
        setup.parts.insert(CASTLE, replay::Parts { cannon: 17, ..replay::Parts::default() });

        let (lineup, config) = recorded(&setup, &[], "Great Escape", CASTLE);
        let caps = TechCaps::default();

        assert_eq!(lineup.name, "Great Escape");
        assert_eq!(lineup.slots.iter().map(|member| (member.id, member.form, member.level.as_str())).collect::<Vec<_>>(), [(43, 2, "50+70"), (1, 0, "20")]);
        assert_eq!(lineup.slots[0].orbs, [None, Some(7)]);
        assert!(lineup.slots[0].talents.is_empty(), "a talent of a cat that is not known cannot be placed");
        assert_eq!(config.tech(0, &caps), (12, 3));
        assert_eq!(config.tech(1, &caps), (7, 0));
        assert_eq!(config.treasure.levels(), treasure::recorded_levels(&setup.treasures));
        assert_eq!((config.cannon, config.style, config.foundation), (Some(4), None, Some(2)));
        assert_eq!((config::level(&config.cannon_level, 30), config::level(&config.foundation_level, 30), config.castle(30)), (9, 5, 17));
        assert_eq!(config.style_level, "");
        assert_eq!(config.items_off, [false, true, true, false, true, true]);
        assert_eq!(config.altar(), Some(12));
    }
}
