use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, ErrorKind};

use codex::cat::unit::UnitExplanation;
use codex::chapter::Category;
use codex::chapter::map::MapName;
use codex::enemy::EnemyName;
use serde::{Deserialize, Serialize};
use tracing::error;

use foundry::Vfs;
use foundry::common::game::region;

use crate::library::{Library, map_code};

const FILE: &str = "update.json";
const PARTIAL: &str = "update.json.partial";
const TONGUES: [&str; 4] = ["en", "ja", "ko", "tw"];
const ORIGINAL: &str = "ja";
const GLOBAL: &str = "en";
const FORMS: usize = 4;
pub(crate) const SAGAS: [Category; 3] = [Category::StoriesOfLegend, Category::UncannyLegends, Category::ZeroLegends];
pub(crate) const LATE_FORMS: [usize; 2] = [2, 3];

pub(crate) type Versions = BTreeMap<String, String>;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    forms: [bool; FORMS],
    talents: BTreeSet<(u8, bool)>,
    named: BTreeMap<String, [bool; FORMS]>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Chart {
    crowns: u8,
    named: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Roll {
    cats: BTreeMap<u32, Kept>,
    enemies: BTreeMap<u32, BTreeSet<String>>,
    maps: BTreeMap<String, Chart>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Record {
    pub(crate) label: String,
    pub(crate) began: u64,
    pub(crate) cats: BTreeSet<u32>,
    pub(crate) forms: BTreeSet<(u32, usize)>,
    pub(crate) talents: BTreeSet<u32>,
    pub(crate) enemies: BTreeSet<u32>,
    pub(crate) maps: BTreeSet<String>,
    pub(crate) crowned: BTreeMap<String, (u8, u8)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Line {
    Japan,
    Global,
}

impl Line {
    pub(crate) const ALL: [Line; 2] = [Line::Japan, Line::Global];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Line::Japan => "Japan",
            Line::Global => "Global",
        }
    }

    fn tongues(self) -> &'static [&'static str] {
        match self {
            Line::Japan => &[ORIGINAL],
            Line::Global => &[GLOBAL, "ko", "tw"],
        }
    }

    fn of(code: &str) -> Self {
        if code == ORIGINAL { Line::Japan } else { Line::Global }
    }

    fn tells(self, kept: &Kept, form: Option<usize>) -> bool {
        self.tongues().iter().filter_map(|code| kept.named.get(*code)).any(|named| form.map_or_else(|| named.contains(&true), |form| named[form]))
    }

    fn names(self, named: &BTreeSet<String>) -> bool {
        self.tongues().iter().any(|code| named.contains(*code))
    }

    fn gained(self, named: &BTreeSet<String>, before: Option<&BTreeSet<String>>) -> bool {
        let orphan = self == Line::Japan && !Line::ALL.iter().any(|line| line.names(named));

        before.map_or_else(|| self.names(named) || orphan, |before| self.names(named) && !self.names(before))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Slot {
    label: String,
    record: Record,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Journal {
    held: Option<Roll>,
    versions: Versions,
    japan: Slot,
    global: Slot,
}

fn spoken(vfs: &Vfs, name: &str) -> Option<Vec<u8>> {
    vfs.locate(name).and_then(|path| vfs.read(&path).ok()).map(|bytes| bytes.to_vec())
}

fn own(code: &str, name: Option<&str>, lent: &[Option<&str>]) -> bool {
    name.is_some_and(|name| !name.trim().is_empty() && (code == ORIGINAL || !lent.contains(&Some(name))))
}

fn lenders(code: &str) -> &'static [&'static str] {
    match code {
        ORIGINAL => &[],
        GLOBAL => &[ORIGINAL],
        _ => &[ORIGINAL, GLOBAL],
    }
}

fn told(vfs: &Vfs, id: u32) -> BTreeMap<String, [bool; FORMS]> {
    let read: Vec<(&str, UnitExplanation)> = TONGUES.iter().filter_map(|code| Some((*code, UnitExplanation::parse(spoken(vfs, &format!("Unit_Explanation{}_{code}.csv", id + 1))?, None).ok()?))).collect();
    let name = |code: &str, form: usize| read.iter().find(|(held, _)| *held == code).and_then(|(_, explanation)| explanation.names[form].as_deref());

    read.iter()
        .map(|(code, _)| {
            let lent = |form: usize| lenders(code).iter().map(|lender| name(lender, form)).collect::<Vec<_>>();

            ((*code).to_owned(), std::array::from_fn(|form| own(code, name(code, form), &lent(form))))
        })
        .filter(|(_, named)| named.contains(&true))
        .collect()
}

fn tongues<T>(read: &[(&str, T)], name: impl Fn(&T) -> Option<&str>) -> BTreeSet<String> {
    let held = |code: &str| read.iter().find(|(held, _)| *held == code).and_then(|(_, table)| name(table));

    read.iter().filter(|(code, table)| own(code, name(table), &lenders(code).iter().map(|lender| held(lender)).collect::<Vec<_>>())).map(|(code, _)| (*code).to_owned()).collect()
}

impl Roll {
    pub(crate) fn take(library: &Library) -> Self {
        let vfs = &library.vault.vfs;
        let registry = &library.stages.registry;
        let cats = library
            .cats
            .iter()
            .map(|cat| {
                let talents = cat.talent_data.iter().flat_map(|data| data.groups.iter()).map(|group| (group.ability_id, group.is_ultra())).collect();

                (cat.id, Kept { forms: cat.forms, talents, named: told(vfs, cat.id) })
            })
            .collect();
        let foes: Vec<(&str, Vec<EnemyName>)> = TONGUES.iter().filter_map(|code| Some((*code, EnemyName::parse(spoken(vfs, &format!("Enemyname_{code}.tsv"))?).ok()?))).collect();
        let enemies = library.enemies.iter().map(|enemy| (enemy.id, tongues(&foes, |names| names.get(enemy.id as usize).and_then(|row| row.name.as_deref())))).collect();
        let atlases: Vec<(&str, MapName)> = TONGUES
            .iter()
            .filter_map(|code| {
                let file = format!("Map_Name_{code}.csv");

                Some((*code, MapName::parse(spoken(vfs, &file)?, Some(region::text_separator(&file))).ok()?))
            })
            .collect();
        let maps = library
            .areas()
            .filter(|area| !area.invasion() && SAGAS.contains(&area.id.category) && !library.map_stages(area).is_empty())
            .map(|area| {
                let global = registry.addresses.get(area.id).and_then(|address| address.global);
                let named = tongues(&atlases, |atlas| global.and_then(|global| atlas.names.get(&global)).map(String::as_str));

                (map_code(area.id), Chart { crowns: area.map.max_crowns, named })
            })
            .collect();

        Self { cats, enemies, maps }
    }
}

impl Record {
    fn between(before: &Roll, now: &Roll, line: Line) -> Self {
        let mut record = Self::default();
        let shared = line == Line::Japan;

        for (id, kept) in &now.cats {
            let held = before.cats.get(id);
            let nameless = |form: Option<usize>| !Line::ALL.iter().any(|other| other.tells(kept, form));
            let told = line.tells(kept, None);
            let arrived = held.map_or_else(|| told || (shared && nameless(None)), |held| told && !line.tells(held, None));

            if arrived {
                record.cats.insert(*id);
            }

            if shared && !kept.talents.is_empty() && held.is_none_or(|held| kept.talents.iter().any(|talent| !held.talents.contains(talent))) {
                record.talents.insert(*id);
            }

            let Some(held) = held.filter(|_| !arrived) else { continue };

            for form in LATE_FORMS.into_iter().filter(|form| kept.forms[*form]) {
                let named = line.tells(kept, Some(form));
                let listed = !held.forms[form] && (named || (shared && nameless(Some(form))));
                let translated = named && !line.tells(held, Some(form)) && line.tells(held, None);

                if listed || translated {
                    record.forms.insert((*id, form));
                }
            }
        }

        record.enemies = now.enemies.iter().filter(|(id, named)| line.gained(named, before.enemies.get(id))).map(|(id, _)| *id).collect();

        for (code, chart) in &now.maps {
            let held = before.maps.get(code);

            if line.gained(&chart.named, held.map(|held| &held.named)) {
                record.maps.insert(code.clone());
            }

            if let Some(held) = held.filter(|held| shared && chart.crowns > held.crowns) {
                record.crowned.insert(code.clone(), (held.crowns, chart.crowns));
            }
        }

        record
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.cats.is_empty() && self.forms.is_empty() && self.talents.is_empty() && self.enemies.is_empty() && self.maps.is_empty() && self.crowned.is_empty()
    }

    fn absorb(&mut self, brought: Self) {
        self.cats.extend(brought.cats);
        self.forms.extend(brought.forms);
        self.talents.extend(brought.talents);
        self.enemies.extend(brought.enemies);
        self.maps.extend(brought.maps);

        for (code, (before, after)) in brought.crowned {
            self.crowned.entry(code).and_modify(|held| *held = (held.0.min(before), held.1.max(after))).or_insert((before, after));
        }
    }
}

fn minor(version: &str) -> Option<(u32, u32)> {
    let mut parts = version.split('.').map(|part| part.parse::<u32>().ok());

    Some((parts.next()??, parts.next()??))
}

fn lines(versions: &Versions) -> BTreeMap<Line, (u32, u32)> {
    let mut held = BTreeMap::new();

    for (code, version) in versions {
        if let Some(minor) = minor(version) {
            held.entry(Line::of(code)).and_modify(|most: &mut (u32, u32)| *most = (*most).max(minor)).or_insert(minor);
        }
    }

    held
}

fn risen(before: &Versions, now: &Versions) -> BTreeMap<Line, String> {
    let held = lines(before);

    lines(now).into_iter().filter(|(line, minor)| held.get(line).is_some_and(|before| minor > before)).map(|(line, (major, minor))| (line, format!("{major}.{minor}"))).collect()
}

impl Journal {
    pub(crate) fn open() -> Self {
        match fs::read(FILE) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|err| {
                error!("{FILE} could not be read, so the update record starts over: {}", err);
                Self::default()
            }),
            Err(err) if err.kind() == ErrorKind::NotFound => Self::default(),
            Err(err) => {
                error!("{FILE} could not be opened, so the update record starts over: {}", err);
                Self::default()
            }
        }
    }

    fn slot(&mut self, line: Line) -> &mut Slot {
        match line {
            Line::Japan => &mut self.japan,
            Line::Global => &mut self.global,
        }
    }

    pub(crate) fn record(&self, line: Line) -> &Record {
        match line {
            Line::Japan => &self.japan.record,
            Line::Global => &self.global.record,
        }
    }

    pub(crate) fn newest(&self) -> Option<Line> {
        Line::ALL.into_iter().filter(|line| !self.record(*line).is_empty()).rev().max_by_key(|line| self.record(*line).began)
    }

    pub(crate) fn land(&mut self, now: Roll, versions: Option<Versions>, at: u64) {
        let rose = versions.as_ref().map(|versions| risen(&self.versions, versions)).unwrap_or_default();

        if let Some(versions) = versions {
            self.versions = versions;
        }

        for line in Line::ALL {
            let brought = self.held.as_ref().map(|held| Record::between(held, &now, line)).filter(|brought| !brought.is_empty());
            let slot = self.slot(line);

            if let Some(label) = rose.get(&line) {
                slot.label.clone_from(label);
            }

            if let Some(brought) = brought {
                if slot.record.label == slot.label && !slot.record.is_empty() {
                    slot.record.absorb(brought);
                } else {
                    slot.record = Record { label: slot.label.clone(), began: at, ..brought };
                }
            }
        }

        self.held = Some(now);
    }

    pub(crate) fn save(&self) -> io::Result<()> {
        fs::write(PARTIAL, serde_json::to_vec(self)?)?;
        fs::rename(PARTIAL, FILE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(forms: [bool; FORMS], talents: &[(u8, bool)], named: &[(&str, [bool; FORMS])]) -> Kept {
        Kept { forms, talents: talents.iter().copied().collect(), named: named.iter().map(|(code, forms)| ((*code).to_owned(), *forms)).collect() }
    }

    fn roll(cats: &[(u32, Kept)], enemies: &[(u32, &[&str])], maps: &[(&str, u8)]) -> Roll {
        Roll {
            cats: cats.iter().cloned().collect(),
            enemies: enemies.iter().map(|(id, named)| (*id, named.iter().map(|code| (*code).to_owned()).collect())).collect(),
            maps: maps.iter().map(|(code, crowns)| ((*code).to_owned(), Chart { crowns: *crowns, named: BTreeSet::from(["ja".to_owned()]) })).collect(),
        }
    }

    fn versions(held: &[(&str, &str)]) -> Option<Versions> {
        Some(held.iter().map(|(code, version)| ((*code).to_owned(), (*version).to_owned())).collect())
    }

    const TWO: [bool; FORMS] = [true, true, false, false];
    const THREE: [bool; FORMS] = [true, true, true, false];

    fn base() -> Roll {
        roll(&[(1, kept(TWO, &[], &[("ja", TWO), ("en", TWO)])), (2, kept(THREE, &[(3, false)], &[("ja", THREE)]))], &[(5, &["ja", "en"])], &[("N000", 1)])
    }

    // What an update brings: a new unit, a form an old unit gained, talents, a new enemy, a new chapter and a new crown.
    #[test]
    fn a_landing_records_what_it_brought() {
        let mut journal = Journal::default();

        journal.land(base(), versions(&[("ja", "16.0.4"), ("en", "16.0.0")]), 10);
        assert!(journal.newest().is_none(), "the first sight of the data is a baseline, not an update");

        let grown = roll(
            &[(1, kept(THREE, &[], &[("ja", THREE), ("en", TWO)])), (2, kept(THREE, &[(3, false), (9, true)], &[("ja", THREE)])), (7, kept(TWO, &[], &[("ja", TWO)])), (8, kept(TWO, &[], &[]))],
            &[(5, &["ja", "en"]), (6, &["ja"]), (9, &[])],
            &[("N000", 4), ("ND003", 1)],
        );

        journal.land(grown, versions(&[("ja", "16.1.0"), ("en", "16.0.0")]), 20);

        let record = journal.record(Line::Japan);

        assert_eq!((record.label.as_str(), record.began), ("16.1", 20));
        assert_eq!(record.cats, BTreeSet::from([7, 8]), "a unit nobody has named yet is Japan's");
        assert_eq!(record.forms, BTreeSet::from([(1, 2)]));
        assert_eq!(record.talents, BTreeSet::from([2]));
        assert_eq!(record.enemies, BTreeSet::from([6, 9]));
        assert_eq!(record.maps, BTreeSet::from(["ND003".to_owned()]));
        assert_eq!(record.crowned, BTreeMap::from([("N000".to_owned(), (1, 4))]));
        assert!(journal.record(Line::Global).is_empty(), "none of it has reached the global version");
        assert_eq!(journal.newest(), Some(Line::Japan));
    }

    // A hotfix hours later must not wipe the update it fixes, but whatever it brings is added.
    #[test]
    fn a_patch_keeps_the_record_and_adds_to_it() {
        let mut journal = Journal::default();
        let first = roll(&[(1, kept(TWO, &[], &[("ja", TWO)])), (7, kept(TWO, &[], &[("ja", TWO)]))], &[], &[]);
        let patched = roll(&[(1, kept(TWO, &[], &[("ja", TWO)])), (7, kept(TWO, &[], &[("ja", TWO)])), (8, kept(TWO, &[], &[("ja", TWO)]))], &[], &[]);
        let seen = |journal: &Journal| (journal.record(Line::Japan).cats.clone(), journal.record(Line::Japan).began);

        journal.land(roll(&[(1, kept(TWO, &[], &[("ja", TWO)]))], &[], &[]), versions(&[("ja", "16.0.4")]), 10);
        journal.land(first.clone(), versions(&[("ja", "16.1.0")]), 20);
        journal.land(first, versions(&[("ja", "16.1.1")]), 30);
        assert_eq!(seen(&journal), (BTreeSet::from([7]), 20), "an empty patch changes nothing");

        journal.land(patched.clone(), versions(&[("ja", "16.1.2")]), 40);
        assert_eq!(seen(&journal), (BTreeSet::from([7, 8]), 20), "a patch with content joins the update");

        journal.land(patched, None, 50);
        assert_eq!(seen(&journal), (BTreeSet::from([7, 8]), 20), "not knowing the versions never wipes it either");
    }

    // The next minor version starts over, even when its first landing held nothing new.
    #[test]
    fn a_new_minor_version_starts_a_new_record() {
        let mut journal = Journal::default();
        let one = roll(&[(1, kept(TWO, &[], &[("ja", TWO)]))], &[], &[]);
        let two = roll(&[(1, kept(TWO, &[], &[("ja", TWO)])), (7, kept(TWO, &[], &[("ja", TWO)]))], &[], &[]);
        let three = roll(&[(1, kept(TWO, &[], &[("ja", TWO)])), (7, kept(TWO, &[], &[("ja", TWO)])), (8, kept(TWO, &[], &[("ja", TWO)]))], &[], &[]);

        journal.land(one, versions(&[("ja", "16.0.4"), ("en", "16.0.0"), ("tw", "16.0.0")]), 10);
        journal.land(two.clone(), versions(&[("ja", "16.1.0"), ("en", "16.0.0"), ("tw", "16.0.0")]), 20);
        journal.land(two, versions(&[("ja", "16.2.0"), ("en", "16.0.0"), ("tw", "16.0.0")]), 30);
        assert_eq!(journal.record(Line::Japan).cats, BTreeSet::from([7]), "nothing new yet, so the old record still stands");

        journal.land(three, versions(&[("ja", "16.2.0"), ("en", "16.0.0"), ("tw", "16.0.0")]), 40);

        let record = journal.record(Line::Japan);

        assert_eq!((record.cats.clone(), record.label.as_str(), record.began), (BTreeSet::from([8]), "16.2", 40));
    }

    // Each version line keeps its own record: a unit Japan already had is the global version's news only once
    // that version names it, and a Japanese hotfix landing meanwhile never ends up in the global record.
    #[test]
    fn japan_and_the_global_version_keep_separate_records() {
        let mut journal = Journal::default();
        let native = roll(&[(1, kept(THREE, &[], &[("ja", THREE), ("en", TWO)])), (7, kept(TWO, &[], &[("ja", TWO)]))], &[(6, &["ja"])], &[]);
        let english = roll(&[(1, kept(THREE, &[], &[("ja", THREE), ("en", THREE)])), (7, kept(TWO, &[], &[("ja", TWO), ("en", TWO)]))], &[(6, &["ja", "en"])], &[]);
        let taiwanese = roll(&[(1, kept(THREE, &[], &[("ja", THREE), ("en", THREE)])), (7, kept(TWO, &[], &[("ja", TWO), ("en", TWO), ("tw", TWO)]))], &[(6, &["ja", "en"])], &[]);
        let hotfixed = roll(&[(1, kept(THREE, &[], &[("ja", THREE), ("en", THREE)])), (7, kept(TWO, &[], &[("ja", TWO), ("en", TWO), ("tw", TWO)])), (9, kept(TWO, &[(4, false)], &[("ja", TWO)]))], &[(6, &["ja", "en"])], &[]);

        journal.land(native, versions(&[("ja", "16.1.0"), ("en", "16.0.0"), ("tw", "16.0.0")]), 10);
        journal.land(english, versions(&[("ja", "16.1.0"), ("en", "16.1.0"), ("tw", "16.0.0")]), 20);

        let global = journal.record(Line::Global).clone();

        assert_eq!((global.cats.clone(), global.forms.clone(), global.enemies.clone(), global.label.as_str()), (BTreeSet::from([7]), BTreeSet::from([(1, 2)]), BTreeSet::from([6]), "16.1"));
        assert!(journal.record(Line::Japan).is_empty(), "a translation is no news to Japan");

        journal.land(taiwanese, versions(&[("ja", "16.1.0"), ("en", "16.1.0"), ("tw", "16.1.0")]), 30);
        assert_eq!(journal.record(Line::Global), &global, "the third region names what the global version already had");

        journal.land(hotfixed, versions(&[("ja", "16.1.1"), ("en", "16.1.0"), ("tw", "16.1.0")]), 40);
        assert_eq!(journal.record(Line::Global), &global, "Japan's hotfix stays out of the global record");
        assert_eq!((journal.record(Line::Japan).cats.clone(), journal.record(Line::Japan).talents.clone()), (BTreeSet::from([9]), BTreeSet::from([9])));
        assert_eq!(journal.newest(), Some(Line::Japan), "with no region asked for, the one that began last");
    }

    // A placeholder that repeats the Japanese or English text is not a translation.
    #[test]
    fn a_borrowed_name_is_not_a_translation() {
        assert!(own("ja", Some("ネコ"), &[]));
        assert!(own("en", Some("Cat"), &[Some("ネコ")]));
        assert!(!own("en", Some("ネコ"), &[Some("ネコ")]));
        assert!(!own("ko", Some("Cat"), &[Some("ネコ"), Some("Cat")]));
        assert!(!own("tw", Some(" "), &[None, None]));
        assert!(!own("tw", None, &[None, None]));
    }

    #[test]
    fn a_journal_survives_its_file() {
        let mut journal = Journal::default();

        journal.land(base(), versions(&[("ja", "16.0.4")]), 10);
        journal.land(roll(&[(1, kept(THREE, &[], &[("ja", THREE), ("en", TWO)]))], &[(5, &["ja", "en"])], &[("N000", 2)]), versions(&[("ja", "16.1.0")]), 20);

        let read: Journal = serde_json::from_slice(&serde_json::to_vec(&journal).unwrap()).unwrap();

        assert_eq!(read, journal);
        assert_eq!(serde_json::from_str::<Journal>("{}").unwrap(), Journal::default(), "a file from before a field existed still opens");
    }
}
