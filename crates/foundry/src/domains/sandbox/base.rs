use std::collections::BTreeMap;

use tracing::trace;

use codex::combat::{Faction, Identity};

use crate::systems::combat::NameBook;
use crate::systems::tech::TechCaps;
use crate::Vfs;

pub const CANNON_GROWTH: &str = "CC_AllParts_growth.csv";
pub const STYLE_GROWTH: &str = "CC_DecoParts_growth.csv";
pub const FOUNDATION_GROWTH: &str = "CC_BaseParts_growth.csv";
const CASTLE_GROWTH: &str = "CC_Castle_growth.csv";
const ID_CELL: usize = 0;
const KIND_CELL: usize = 1;
const LEVEL_CELL: usize = 2;
const CASTLE_LEVEL_CELL: usize = 0;
const BARE: i32 = 0;
const CANNON_ART: u32 = 0;
const STYLE_ART: u32 = 2;
const FOUNDATION_ART: u32 = 3;

pub const CANNONS: [&str; 8] = [
    "Cat Cannon",
    "Slow Beam",
    "Iron Wall",
    "Thunderbolt",
    "Waterblast",
    "Holy Blast",
    "Breakerblast",
    "Curseblast",
];

pub const CANNON_EFFECTS: [&str; 13] = [
    "Damage %",
    "Slow Duration",
    "Freeze Duration",
    "Wall Health %",
    "Wall Duration",
    "Strike Width",
    "Wall Position",
    "Metal Damage \u{2030}",
    "Non-Metal Damage \u{2030}",
    "Zombie Damage \u{2030}",
    "Burrowed Damage \u{2030}",
    "Non-Zombie Damage \u{2030}",
    "Curse Duration",
];

const STYLE_RESISTS: [Identity; 7] = [
    Identity::Slow,
    Identity::WaveAttack,
    Identity::Freeze,
    Identity::SurgeAttack,
    Identity::Weaken,
    Identity::Toxic,
    Identity::Curse,
];

#[derive(Clone, Copy)]
enum Mark {
    Plain(&'static str),
    Effect(Identity),
    Target(Identity),
}

const CANNON_MARKS: [Mark; 8] = [
    Mark::Plain("Basic"),
    Mark::Effect(Identity::Slow),
    Mark::Plain("Wall"),
    Mark::Effect(Identity::Freeze),
    Mark::Target(Identity::TraitMetal),
    Mark::Target(Identity::TraitZombie),
    Mark::Effect(Identity::BarrierBreaker),
    Mark::Effect(Identity::Curse),
];

const FOUNDATION_RESISTS: [Identity; 12] = [
    Identity::TraitRed,
    Identity::TraitFloating,
    Identity::TraitDark,
    Identity::TraitMetal,
    Identity::TraitAngel,
    Identity::TraitAlien,
    Identity::TraitZombie,
    Identity::TraitRelic,
    Identity::TraitTraitless,
    Identity::TraitWitch,
    Identity::TraitEva,
    Identity::TraitAku,
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    pub cannons: BTreeMap<i32, i32>,
    pub styles: BTreeMap<i32, i32>,
    pub foundations: BTreeMap<i32, i32>,
    pub castle: i32,
    pub techs: TechCaps,
    style_kinds: BTreeMap<i32, i32>,
    foundation_kinds: BTreeMap<i32, i32>,
}

impl Parts {
    pub fn load(vfs: &Vfs) -> Self {
        trace!("reading the cat base part growth tables");

        let (cannons, _) = growth(vfs, CANNON_GROWTH);
        let (mut styles, style_kinds) = growth(vfs, STYLE_GROWTH);
        let (mut foundations, foundation_kinds) = growth(vfs, FOUNDATION_GROWTH);

        styles.entry(BARE).or_insert(1);
        foundations.entry(BARE).or_insert(1);

        Self { cannons, styles, foundations, castle: castle(vfs), techs: TechCaps::load(vfs), style_kinds, foundation_kinds }
    }

    pub fn style_label(&self, part: i32, names: &NameBook) -> String {
        resist_label(part, self.style_kinds.get(&part), &STYLE_RESISTS, |identity| names.ability(identity, Faction::Enemy))
    }

    pub fn foundation_label(&self, part: i32, names: &NameBook) -> String {
        resist_label(part, self.foundation_kinds.get(&part), &FOUNDATION_RESISTS, |identity| names.trait_label(identity))
    }
}

fn resist_label<'a>(part: i32, kind: Option<&i32>, resists: &[Identity], label: impl Fn(Identity) -> &'a str) -> String {
    if part == BARE {
        return "None".to_owned();
    }

    kind.and_then(|kind| usize::try_from(*kind).ok())
        .and_then(|kind| resists.get(kind))
        .map_or_else(|| name(part), |resist| label(*resist).to_owned())
}

fn art(group: u32, part: i32) -> String {
    format!("nyankoCastle_{group:03}_{part:02}.png")
}

pub fn cannon_art(part: i32) -> String {
    art(CANNON_ART, part)
}

pub fn style_art(part: i32) -> String {
    art(STYLE_ART, part)
}

pub fn foundation_art(part: i32) -> String {
    art(FOUNDATION_ART, part)
}

pub fn cannon_effect(part: i32, names: &NameBook) -> String {
    match usize::try_from(part).ok().and_then(|index| CANNON_MARKS.get(index)) {
        Some(Mark::Plain(label)) => (*label).to_owned(),
        Some(Mark::Effect(identity)) => names.ability(*identity, Faction::Cat).to_owned(),
        Some(Mark::Target(identity)) => names.trait_label(*identity).to_owned(),
        None => name(part),
    }
}

pub fn set_name(part: i32, names: &NameBook) -> String {
    names.cannon(part).map_or_else(|| name(part), str::to_owned)
}

pub fn style_effect(kind: usize, names: &NameBook) -> Option<&str> {
    STYLE_RESISTS.get(kind).map(|resist| names.ability(*resist, Faction::Enemy))
}

pub fn foundation_effect(kind: usize, names: &NameBook) -> Option<&str> {
    FOUNDATION_RESISTS.get(kind).map(|resist| names.trait_label(*resist))
}

pub fn name(part: i32) -> String {
    usize::try_from(part)
        .ok()
        .and_then(|index| CANNONS.get(index))
        .map_or_else(|| format!("Part {part}"), |name| (*name).to_owned())
}

fn rows(vfs: &Vfs, file: &str) -> Option<String> {
    vfs.find(file).and_then(|path| vfs.read(&path).ok()).and_then(|bytes| String::from_utf8(bytes.to_vec()).ok())
}

fn castle(vfs: &Vfs) -> i32 {
    rows(vfs, CASTLE_GROWTH).map_or(1, |content| {
        content
            .lines()
            .skip(1)
            .filter_map(|line| line.split(',').nth(CASTLE_LEVEL_CELL).and_then(|cell| cell.trim().parse::<i32>().ok()))
            .fold(1, i32::max)
    })
}

fn growth(vfs: &Vfs, file: &str) -> (BTreeMap<i32, i32>, BTreeMap<i32, i32>) {
    let mut highest: BTreeMap<i32, i32> = BTreeMap::new();
    let mut kinds: BTreeMap<i32, i32> = BTreeMap::new();

    let Some(content) = rows(vfs, file) else {
        return (highest, kinds);
    };

    for line in content.lines().skip(1) {
        let cells: Vec<&str> = line.split(',').collect();
        let id = cells.get(ID_CELL).and_then(|cell| cell.trim().parse::<i32>().ok());
        let level = cells.get(LEVEL_CELL).and_then(|cell| cell.trim().parse::<i32>().ok());
        let kind = cells.get(KIND_CELL).and_then(|cell| cell.trim().parse::<i32>().ok());

        if let (Some(id), Some(level)) = (id, level) {
            let held = highest.entry(id).or_insert(level);

            *held = (*held).max(level);
        }

        if let (Some(id), Some(kind)) = (id, kind) {
            kinds.entry(id).or_insert(kind);
        }
    }

    (highest, kinds)
}
