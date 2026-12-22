mod catalog;
mod config;

use codex::chapter::stage::CertificationPreset;
use tracing::warn;

use codex::chapter::treasure::{enemy_money, unit_recharge, TraitBonus, TreasureEffect, TreasureGroup, TreasureLevels, TreasureProgress, TreasureText, ARC_SLOTS, GROUP_STAGES, SLOTS, STAGES};
use codex::chapter::Category;
use codex::combat::{crowned, Entity, Faction, Foe, Identity};

use super::loadout::folded;
use super::tech::{TechCaps, ACCOUNTING, RESEARCH};

pub use catalog::Catalog;
pub use config::{Config, ARCS, FULL_PERCENT};

pub type Sets = [Option<TreasureText>; SLOTS];

const FRUIT_PERCENT: i32 = 100;
const CHAPTER_COMPLETION: i32 = 100;

const FRUITS: [TreasureEffect; 7] = [
    TreasureEffect::Red,
    TreasureEffect::Floating,
    TreasureEffect::Dark,
    TreasureEffect::Angel,
    TreasureEffect::Metal,
    TreasureEffect::Zombie,
    TreasureEffect::Alien,
];

const FRUIT_LABELS: [Identity; 7] = [
    Identity::TraitRed,
    Identity::TraitFloating,
    Identity::TraitDark,
    Identity::TraitAngel,
    Identity::TraitMetal,
    Identity::TraitZombie,
    Identity::TraitAlien,
];

const WEAKENINGS: [TreasureEffect; 5] = [
    TreasureEffect::AlienWeakening,
    TreasureEffect::StarredAlienWeakening,
    TreasureEffect::StarredAlienType2,
    TreasureEffect::StarredAlienType3,
    TreasureEffect::StarredAlienType4,
];

const OUTSIDE_STORY: usize = SLOTS;

pub(crate) const FRUIT_SCALED: [Identity; 5] = [Identity::Freeze, Identity::Slow, Identity::Weaken, Identity::Curse, Identity::Dodge];

pub struct Shortfall {
    pub name: String,
    pub chapters: Vec<i32>,
}

pub fn shortfalls(catalog: &Catalog, config: &Config) -> [Vec<(String, i32)>; 3] {
    let treasures = &catalog.treasures;
    let held = treasures.progress(&config.levels());
    let full = treasures.progress(&Config::default().levels());

    ARC_SLOTS.map(|slots| {
        let mut sets: Vec<(String, i32, i32)> = Vec::new();

        for (chapter, slot) in slots.iter().enumerate() {
            for (group, set) in catalog.groups(*slot).iter().enumerate() {
                let name = listed(catalog, *slot, group, set, chapter);
                let (have, most) = (completion(&held, *slot, group), completion(&full, *slot, group));

                match sets.iter_mut().find(|(listed, _, _)| *listed == name) {
                    Some((_, total, top)) => {
                        *total += have;
                        *top += most;
                    }
                    None => sets.push((name, have, most)),
                }
            }
        }

        sets.into_iter().filter(|(_, total, top)| total < top).map(|(name, total, _)| (name, total)).collect()
    })
}

struct Tally {
    name: String,
    apart: bool,
    chapters: Vec<(i32, i32)>,
}

pub fn gaps(catalog: &Catalog, config: &Config) -> [Vec<Shortfall>; 3] {
    let treasures = &catalog.treasures;
    let held = treasures.progress(&config.levels());
    let full = treasures.progress(&Config::default().levels());

    ARC_SLOTS.map(|slots| {
        let mut sets: Vec<Tally> = Vec::new();

        for slot in slots {
            for (group, set) in catalog.groups(slot).iter().enumerate() {
                let name = titled(catalog, slot, group);
                let pair = (completion(&held, slot, group), completion(&full, slot, group));

                match sets.iter_mut().find(|held| held.name == name) {
                    Some(held) => held.chapters.push(pair),
                    None => sets.push(Tally { name, apart: set.is_chapter_only(), chapters: vec![pair] }),
                }
            }
        }

        sets.into_iter()
            .filter(|held| held.chapters.iter().any(|(have, most)| have < most))
            .map(|held| Shortfall { chapters: if held.apart { held.chapters.iter().map(|(have, _)| *have).collect() } else { poured(&held.chapters) }, name: held.name })
            .collect()
    })
}

fn poured(chapters: &[(i32, i32)]) -> Vec<i32> {
    let mut left: i32 = chapters.iter().map(|(have, _)| have).sum();

    chapters
        .iter()
        .map(|(_, most)| {
            let share = left.min(*most);

            left -= share;
            share
        })
        .collect()
}

fn marked<'a>(held: impl Fn(usize) -> Option<&'a str>, count: usize, group: usize) -> String {
    let stated = |group: usize| held(group).map(str::trim).filter(|name| !name.is_empty());
    let Some(named) = stated(group) else {
        return format!("Set {}", group + 1);
    };
    let twins: Vec<usize> = (0..count.max(group + 1)).filter(|other| stated(*other) == Some(named)).collect();

    match twins.iter().position(|twin| *twin == group).filter(|_| twins.len() > 1) {
        Some(place) => format!("{named} ({})", place + 1),
        None => named.to_owned(),
    }
}

fn titled(catalog: &Catalog, slot: usize, group: usize) -> String {
    marked(|group| catalog.set(slot, group), catalog.groups(slot).len(), group)
}

fn chaptered(named: &str, set: &TreasureGroup, chapter: usize) -> String {
    if set.is_chapter_only() { format!("{named} Ch.{}", chapter + 1) } else { named.to_owned() }
}

fn listed(catalog: &Catalog, slot: usize, group: usize, set: &TreasureGroup, chapter: usize) -> String {
    chaptered(&titled(catalog, slot, group), set, chapter)
}

fn sets_of(catalog: &Catalog, arc: usize) -> impl Iterator<Item = (usize, usize, usize, &TreasureGroup)> {
    ARC_SLOTS.get(arc).into_iter().flat_map(|slots| slots.iter().enumerate()).flat_map(move |(chapter, slot)| catalog.groups(*slot).iter().enumerate().map(move |(group, set)| (chapter, *slot, group, set)))
}

pub fn known(catalog: &Catalog, arc: usize, name: &str) -> bool {
    let wanted = folded(name);

    sets_of(catalog, arc).any(|(chapter, slot, group, set)| folded(&listed(catalog, slot, group, set, chapter)) == wanted)
}

pub fn translated(catalog: &Catalog, arc: usize, name: &str, abroad: &Sets) -> Option<String> {
    let wanted = folded(name);

    sets_of(catalog, arc).find_map(|(chapter, slot, group, set)| {
        let held = abroad.get(slot)?.as_ref()?;
        let named = held.name(group).map(|_| marked(|group| held.name(group), catalog.groups(slot).len(), group))?;

        (folded(&chaptered(&named, set, chapter)) == wanted).then(|| listed(catalog, slot, group, set, chapter))
    })
}

fn grade(config: &mut Config, slot: usize, set: &TreasureGroup, share: i32) {
    let stages: Vec<usize> = set.members().take(GROUP_STAGES).filter_map(|stage| usize::try_from(stage).ok()).collect();
    let count = i32::try_from(stages.len()).unwrap_or(0);
    let reach = |sum: i32| (sum * CHAPTER_COMPLETION).checked_div(set.count * config::SUPERIOR).unwrap_or(0);
    let sum = (count..=count * config::SUPERIOR).rev().find(|sum| reach(*sum) <= share).unwrap_or(0);

    for (index, stage) in stages.iter().enumerate() {
        let level = match (sum, i32::try_from(index)) {
            (0, _) | (_, Err(_)) => 0,
            (sum, Ok(index)) => sum / count + i32::from(index < sum % count),
        };

        config.set_level(slot, *stage, level);
    }
}

pub fn restore(catalog: &Catalog, config: &mut Config, short: &[Vec<(String, i32)>; 3]) {
    for (arc, (slots, sets)) in ARC_SLOTS.iter().zip(short).enumerate() {
        config.set_arc(arc, String::new());

        for (name, value) in sets {
            let wanted = folded(name);
            let mut left = (*value).max(0);
            let mut found = false;

            for (chapter, slot) in slots.iter().enumerate() {
                for (group, set) in catalog.groups(*slot).iter().enumerate() {
                    if folded(&listed(catalog, *slot, group, set, chapter)) != wanted {
                        continue;
                    }

                    let share = left.min(CHAPTER_COMPLETION);

                    found = true;
                    left -= share;
                    grade(config, *slot, set, share);
                }
            }

            if !found {
                warn!("No treasure set is called {name}, so it was left complete");
            }
        }
    }
}

fn completion(progress: &TreasureProgress, slot: usize, group: usize) -> i32 {
    progress.get(slot).and_then(|row| row.get(group)).copied().unwrap_or(0)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bonus {
    pub(crate) cat_health: i32,
    pub(crate) cat_attack: i32,
    pub(crate) enemy_money: i32,
    pub(crate) cat_recharge: i32,
    techs: TechCaps,
    fruits: [i32; FRUITS.len()],
    pushes: [i32; FRUITS.len()],
    weakenings: [[i32; WEAKENINGS.len()]; SLOTS + 1],
}

impl Bonus {
    pub fn resolve(catalog: &Catalog, config: &Config) -> Self {
        Self::from_levels(catalog, &config.levels())
    }

    pub fn from_levels(catalog: &Catalog, levels: &TreasureLevels) -> Self {
        Self::from_progress(catalog, &catalog.treasures.progress(levels))
    }

    pub fn preset(catalog: &Catalog, levels: &TreasureLevels, preset: &CertificationPreset) -> Self {
        let treasures = &catalog.treasures;

        Self::from_progress(catalog, &preset.treasure_progress(treasures, &treasures.progress(levels)))
    }

    fn from_progress(catalog: &Catalog, progress: &TreasureProgress) -> Self {
        let treasures = &catalog.treasures;
        let value = |effect| treasures.value_at(progress, effect, None);

        let mut weakenings = [[0; WEAKENINGS.len()]; SLOTS + 1];

        for (index, row) in weakenings.iter_mut().enumerate() {
            let chapter = (index != OUTSIDE_STORY).then_some(index);

            for (gap, effect) in row.iter_mut().zip(WEAKENINGS) {
                *gap = treasures.uncapped(effect, chapter) - treasures.value_at(progress, effect, chapter);
            }
        }

        Self {
            cat_health: value(TreasureEffect::CatHealth),
            cat_attack: value(TreasureEffect::CatAttack),
            enemy_money: value(TreasureEffect::EnemyMoney),
            cat_recharge: value(TreasureEffect::CatRecharge),
            techs: catalog.techs,
            fruits: FRUITS.map(|effect| treasures.capped_at(progress, effect, FRUIT_PERCENT, None)),
            pushes: FRUITS.map(|effect| treasures.value_at(progress, effect, None)),
            weakenings,
        }
    }

    pub fn fruit(&self, effect: TreasureEffect) -> TraitBonus {
        TraitBonus(FRUITS.iter().position(|fruit| *fruit == effect).map_or(0, |index| self.fruits[index]))
    }

    pub fn weakening(&self, stats: &Entity, chapter: Option<usize>) -> i32 {
        let Some(effect) = TreasureEffect::for_enemy(stats.trait_alien != 0, stats.trait_starred_alien) else {
            return 0;
        };

        let row = chapter.filter(|chapter| *chapter < SLOTS).unwrap_or(OUTSIDE_STORY);

        WEAKENINGS.iter().position(|weakening| *weakening == effect).map_or(0, |index| self.weakenings[row][index])
    }

    pub fn fruit_traits(&self, stats: &Entity) -> Vec<(Identity, TraitBonus)> {
        let bare = [Identity::TraitTraitless, Identity::TraitWitch, Identity::TraitEva, Identity::TraitRelic, Identity::TraitAku];

        FRUIT_LABELS
            .iter()
            .zip(self.fruits)
            .map(|(label, value)| (*label, value))
            .chain(bare.into_iter().map(|label| (label, 0)))
            .filter(|(label, _)| stats.aims_at(*label))
            .map(|(label, value)| (label, TraitBonus(value)))
            .collect()
    }

    pub fn fruit_span(&self, stats: &Entity) -> (TraitBonus, TraitBonus) {
        let (low, high) = spread(stats, &self.fruits);

        (TraitBonus(low), TraitBonus(high))
    }

    pub fn push_span(&self, stats: &Entity) -> (i32, i32) {
        match stats.faction {
            Faction::Cat => spread(stats, &self.pushes),
            Faction::Enemy => (0, 0),
        }
    }

    pub fn push_fruit(&self, foe: Foe) -> i32 {
        self.pushes.iter().zip(FRUIT_LABELS).filter(|(_, label)| foe.has(*label)).map(|(value, _)| *value).max().unwrap_or(0).max(0)
    }

    pub fn fruit_against(&self, stats: &Entity, foe: Foe) -> TraitBonus {
        let shared = FRUITS.iter().zip(FRUIT_LABELS).filter(|(_, label)| foe.has(*label) && stats.aims_at(*label));

        TraitBonus(shared.map(|(effect, _)| self.fruit(*effect).0).max().unwrap_or(0).max(0))
    }

    pub fn fruit_frames(&self, stats: &Entity, frames: i32, raise: i32) -> (i32, i32) {
        if stats.faction != Faction::Cat {
            return (frames, frames);
        }

        let (low, high) = self.fruit_span(stats);

        (low.scale_duration(frames, raise), high.scale_duration(frames, raise))
    }

    pub(crate) fn lasting(&self, stats: &Entity, identity: Identity, frames: i32) -> (i32, i32) {
        if !FRUIT_SCALED.contains(&identity) {
            return (frames, frames);
        }

        self.fruit_frames(stats, frames, stats.effect_up(identity))
    }

    pub(crate) fn scaled(&self, stats: &Entity, stat: i32, percent: i32, crown: i32) -> i32 {
        match stats.faction {
            Faction::Enemy => crowned(stat, percent, crown, self.weakening(stats, None)),
            Faction::Cat => stat,
        }
    }

    pub fn money(&self, drop: i32) -> i32 {
        enemy_money(drop, self.techs.peak(ACCOUNTING), self.enemy_money)
    }

    pub fn recharge(&self, cooldown: i32) -> i32 {
        unit_recharge(cooldown, self.techs.peak(RESEARCH), self.cat_recharge)
    }
}

fn spread(stats: &Entity, values: &[i32; FRUITS.len()]) -> (i32, i32) {
    let fruit_flags = [stats.trait_red, stats.trait_floating, stats.trait_dark, stats.trait_angel, stats.trait_metal, stats.trait_zombie, stats.trait_alien];
    let bare_flags = [stats.trait_traitless, stats.trait_witch, stats.trait_eva, stats.trait_relic, stats.trait_aku];
    let held: Vec<i32> = values.iter().zip(fruit_flags).filter(|(_, flag)| *flag != 0).map(|(value, _)| *value).chain(bare_flags.into_iter().filter(|flag| *flag != 0).map(|_| 0)).collect();

    (held.iter().copied().min().unwrap_or(0), held.iter().copied().max().unwrap_or(0))
}

pub fn recorded_levels(rows: &[Vec<i32>]) -> TreasureLevels {
    let mut levels = [[0; STAGES]; SLOTS];

    for (row, recorded) in levels.iter_mut().zip(rows) {
        for (level, held) in row.iter_mut().zip(recorded) {
            *level = *held;
        }
    }

    levels
}

pub fn chapter(category: &Category, map_id: u32) -> Option<usize> {
    let arc = match category {
        Category::EmpireOfCats => 0,
        Category::IntoTheFuture => 1,
        Category::CatsOfTheCosmos => 2,
        _ => return None,
    };
    let map = usize::try_from(map_id).ok()?;

    ARC_SLOTS[arc].contains(&map).then_some(map)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Two sets that share a name in one language are numbered in list order, and no other name is touched.
    #[test]
    fn only_shared_names_are_numbered() {
        let spanish = ["Fruta del vacío", "Fruta de sangre", " Fruta del vacío ", "", "? ? ?", "? ? ?"];
        let named = |group: usize| marked(|group| spanish.get(group).copied(), 4, group);

        assert_eq!([named(0), named(1), named(2), named(3)], ["Fruta del vacío (1)", "Fruta de sangre", "Fruta del vacío (2)", "Set 4"]);
        assert_eq!(marked(|group| ["Void Fruit", "Sky Fruit"].get(group).copied(), 2, 1), "Sky Fruit");
    }
}
