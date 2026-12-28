use std::path::{Path, PathBuf};

use std::ops::Range;

use codex::cat::AbilityData;
use tracing::warn;

use crate::common::files::saving::Stamp;
use crate::domains::mods;
use crate::domains::settings::EditorMode;
use crate::common::files::formats::json::{self, Record, Value};
use crate::domains::cat::scanner;
use crate::Vfs;

use super::panel::{Action, Entry, Node, Paint, Panel, Tone, View, SEARCH_HINT};
use super::{tables, Mark, Pick, Reader, Sources, UPGRADE_NAMES, UPGRADE_TABLE};

pub const EMPTY_LABEL: &str = "No fields match";
pub const UNREADABLE_LABEL: &str = "This preset could not be read";
pub const ADD_LABEL: &str = "Add Cat";
pub const ADD_HINT: &str = "Cat ID";
pub const SAVED_LABEL: &str = "From Save";
pub const MISSING_LABEL: &str = "Not in this preset yet, editing it adds it";
pub const WIPE_LABEL: &str = "Chapters it leaves out start empty";
pub const LINEUP_HEADING: &str = "Lineup";
pub const UPGRADES_HEADING: &str = "Power Ups";
pub const CANNONS_HEADING: &str = "Cannon Levels";
pub const TREASURES_HEADING: &str = "Treasures";
pub const LEVEL_MARK: &str = "Lv";
pub const PLUS_MARK: &str = "+";
pub const UNKNOWN_CAT: &str = "Unknown Cat";
pub const CANNON_NAME: &str = "Cannon";
pub const LIST_JOINT: &str = ", ";
pub const PATH_JOINT: &str = "/";
pub const LINEUP_SLOTS: usize = 10;
pub const FULL_SET: i64 = 48;
pub const GRADE_CELLS: usize = 3;
pub const NEW_LEVEL: i64 = 30;
pub const NEW_FORM: i64 = 1;
pub const CHARA: [&str; 2] = ["chara", "data"];
pub const SLOT: [&str; 2] = ["slot", "data"];
pub const ABILITY: [&str; 2] = ["ability", "data"];
pub const CANNON: [&str; 2] = ["cannon", "data"];
pub const TREASURE: [&str; 2] = ["treasure", "data"];
pub const DEFAULTS: [&str; 2] = ["treasure", "defaultData"];
pub const TREASURE_ROOT: [&str; 1] = ["treasure"];
pub const DEFAULT_KEY: &str = "defaultData";
pub const EVOLUTION: &str = "evolution";
pub const LEVEL: &str = "level";
pub const PLUS: &str = "plus";
pub const REMOVE: &str = "remove";
pub const LINEUP: &str = "chara";
pub const SLOT_CANNON: &str = "cannon";
pub const COUNT: &str = "count";
pub const NONE: &str = "none";
pub const FORMS: [&str; 4] = ["Normal", "Evolved", "True", "Ultra"];
pub const CHAPTERS: [(&str, &str); 9] = [
    ("0", "EoC Ch. 1"),
    ("1", "EoC Ch. 2"),
    ("2", "EoC Ch. 3"),
    ("4", "ItF Ch. 1"),
    ("5", "ItF Ch. 2"),
    ("6", "ItF Ch. 3"),
    ("7", "CotC Ch. 1"),
    ("8", "CotC Ch. 2"),
    ("9", "CotC Ch. 3"),
];
pub const GRADES: [&str; 4] = ["None", "Inferior", "Normal", "Superior"];

pub(super) const TITLE: &str = "Fixed Lineup";

pub(super) const FOLDER: &str = "Lineup Presets";

#[derive(Clone, PartialEq, Debug)]
pub struct Member {
    pub id: u32,
    pub forms: Vec<String>,
    pub caps: Option<(i64, i64)>,
}

#[derive(Clone, PartialEq)]
pub struct Plan {
    pub label: String,
    pub file: String,
    pub game: PathBuf,
    pub target_mod: String,
    pub values: EditorMode,
    pub roster: Vec<Member>,
    pub width: usize,
    pub cannons: Vec<String>,
}

pub struct Seed {
    pub label: String,
    pub file: String,
    pub game: PathBuf,
    pub target_mod: String,
    pub values: EditorMode,
    pub roster: Vec<Member>,
    pub width: usize,
    pub cannons: Vec<String>,
}

pub fn plan(seed: Seed) -> Plan {
    let Seed { label, file, game, target_mod, values, mut roster, width, cannons } = seed;

    roster.sort_unstable_by_key(|member| member.id);

    Plan { label, file, game, target_mod, values, roster, width, cannons }
}

impl Plan {
    pub fn held(&self, vfs: &Vfs) -> Option<PathBuf> {
        mods::find(vfs, &self.target_mod, Path::new(&self.file))
    }

    pub fn source(&self, vfs: &Vfs) -> PathBuf {
        self.held(vfs).unwrap_or_else(|| self.game.clone())
    }

    pub fn member(&self, id: u32) -> Option<&Member> {
        self.roster.binary_search_by_key(&id, |member| member.id).ok().and_then(|at| self.roster.get(at))
    }

    pub fn name(&self, id: u32) -> String {
        self.member(id)
            .and_then(|member| member.forms.first())
            .map_or_else(|| format!("{UNKNOWN_CAT} {id:0width$}", width = self.width), |name| format!("{name} ({id:0width$})", width = self.width))
    }

    pub fn cannon(&self, part: i64) -> String {
        usize::try_from(part)
            .ok()
            .and_then(|at| self.cannons.get(at))
            .map_or_else(|| format!("{CANNON_NAME} {part}"), String::clone)
    }
}

pub fn same(path: &[String], wanted: &[&str]) -> bool {
    path.len() == wanted.len() && path.iter().zip(wanted).all(|(held, want)| held == want)
}

pub fn child<'a>(path: &'a [String], parent: &[&str]) -> Option<&'a str> {
    let (last, head) = path.split_last()?;

    same(head, parent).then_some(last.as_str())
}

pub fn number(value: &Value) -> Option<i64> {
    match value {
        Value::Number(held) | Value::Text(held) => held.trim().parse::<i64>().ok(),
        _ => None,
    }
}

pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Flag(held) => *held,
        Value::Number(held) => held.parse::<f64>().is_ok_and(|parsed| parsed != 0.0),
        Value::Text(held) => !held.is_empty(),
        Value::Numbers(_) | Value::Texts(_) | Value::Tokens(_) | Value::Other => false,
    }
}

pub fn owned(record: &Record) -> bool {
    !record.field(REMOVE).is_some_and(|field| truthy(&field.value))
}

pub fn grade(value: &Value) -> usize {
    let cells: Vec<i64> = match value {
        Value::Numbers(items) | Value::Texts(items) => items.iter().map(|item| item.trim().parse::<i64>().unwrap_or(0)).collect(),
        _ => Vec::new(),
    };

    if cells.len() < GRADE_CELLS {
        return 0;
    }

    (0..GRADE_CELLS).rev().find(|at| cells.get(*at) == Some(&FULL_SET)).map_or(0, |at| at + 1)
}

pub fn render(value: &Value, number: i64) -> String {
    match value {
        Value::Number(_) => number.to_string(),
        _ => json::quote(&number.to_string()),
    }
}

pub fn shown(value: &Value) -> String {
    match value {
        Value::Number(held) | Value::Text(held) => held.clone(),
        Value::Numbers(items) | Value::Texts(items) | Value::Tokens(items) => items.join(LIST_JOINT),
        Value::Flag(held) => held.to_string(),
        Value::Other => String::new(),
    }
}

pub fn digits(typed: &str) -> bool {
    typed.chars().all(|glyph| glyph.is_ascii_digit())
}

pub fn integer(typed: &str) -> Option<i64> {
    let body = typed.strip_prefix('-').unwrap_or(typed);

    (!body.is_empty() && digits(body)).then(|| typed.parse::<i64>().ok()).flatten()
}

pub fn compact(words: &[String]) -> String {
    let quoted: Vec<String> = words.iter().map(|word| json::quote(word)).collect();

    format!("[{}]", quoted.join(","))
}

pub fn fresh(level: i64) -> String {
    format!("{{{}:{},{}:{},{}:{}}}", json::quote(EVOLUTION), json::quote(&NEW_FORM.to_string()), json::quote(LEVEL), json::quote(&level.to_string()), json::quote(PLUS), json::quote("0"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Spot {
    Level(u32),
    Plus(u32),
    Upgrade(String),
    Boost(String),
    Cannon(String),
    Adding,
}

pub struct Draft {
    pub plan: Plan,
    pub read_from: PathBuf,
    pub stamp: Stamp,
    pub text: String,
    pub records: Vec<Record>,
    pub lines: Vec<(usize, usize)>,
    pub labels: Vec<String>,
    pub inputs: Vec<String>,
    pub caps: Option<AbilityData>,
    pub failed: bool,
}

impl Draft {
    pub fn load(plan: Plan, vfs: &Vfs) -> Option<Draft> {
        let read_from = plan.source(vfs);

        let text = vfs.read_string(&read_from)
            .inspect_err(|err| warn!(path = %read_from.display(), "Preset editor could not read the file: {}", err))
            .ok()?;

        let stamp = vfs.stamp(&read_from)?;

        let caps = vfs.load(UPGRADE_TABLE).and_then(|bytes| {
            AbilityData::parse(bytes.as_ref(), None)
                .inspect_err(|err| warn!("Preset editor could not read the upgrade caps: {}", err))
                .ok()
        });

        let mut draft = Draft {
            plan,
            read_from,
            stamp,
            text,
            records: Vec::new(),
            lines: Vec::new(),
            labels: Vec::new(),
            inputs: Vec::new(),
            caps,
            failed: false,
        };

        draft.index();

        Some(draft)
    }

    pub fn index(&mut self) {
        self.records = json::records(&self.text);
        self.lines.clear();
        self.labels.clear();
        self.inputs.clear();

        for (at, record) in self.records.iter().enumerate() {
            for (slot, field) in record.fields.iter().enumerate() {
                self.lines.push((at, slot));
                self.labels.push(format!("{}{PATH_JOINT}{}", record.path.join(PATH_JOINT), field.key));
                self.inputs.push(shown(&field.value));
            }
        }
    }

    pub fn find(&self, path: &[&str]) -> Option<usize> {
        self.records.iter().position(|record| same(&record.path, path))
    }

    pub fn record(&self, path: &[&str]) -> Option<&Record> {
        self.find(path).and_then(|at| self.records.get(at))
    }

    pub fn read(&self, path: &[&str], key: &str) -> Option<i64> {
        self.record(path)?.field(key).and_then(|field| number(&field.value))
    }

    pub fn object(&self, path: &[&str]) -> Option<Range<usize>> {
        json::objects(&self.text).into_iter().find(|node| same(&node.path, path)).map(|node| node.span)
    }

    pub fn slot(&self) -> Option<usize> {
        self.records
            .iter()
            .enumerate()
            .filter_map(|(at, record)| child(&record.path, &SLOT).map(|key| (key, at)))
            .min_by(|(left, _), (right, _)| left.cmp(right))
            .map(|(_, at)| at)
    }

    pub fn lineup(&self) -> Vec<u32> {
        let field = self.slot().and_then(|at| self.records.get(at)).and_then(|record| record.field(LINEUP));

        match field.map(|held| &held.value) {
            Some(Value::Texts(items) | Value::Numbers(items)) => items.iter().filter_map(|item| item.trim().parse::<u32>().ok()).collect(),
            _ => Vec::new(),
        }
    }

    pub fn slot_cannon(&self) -> Option<i64> {
        self.records.get(self.slot()?)?.field(SLOT_CANNON).and_then(|field| number(&field.value))
    }

    pub fn unit(&self, id: u32) -> Option<&Record> {
        let key = id.to_string();

        self.record(&[CHARA[0], CHARA[1], key.as_str()]).filter(|record| owned(record))
    }

    pub fn wiped(&self) -> bool {
        self.record(&DEFAULTS).and_then(|record| record.field(NONE)).is_some_and(|field| truthy(&field.value))
    }

    pub fn grade_of(&self, chapter: &str) -> Option<usize> {
        self.record(&[TREASURE[0], TREASURE[1], chapter])?.field(COUNT).map(|field| grade(&field.value))
    }

    pub fn keyed(&self, parent: &[&str]) -> Vec<(i64, String)> {
        let mut held: Vec<(i64, String)> = self
            .records
            .iter()
            .filter_map(|record| child(&record.path, parent))
            .filter_map(|key| key.parse::<i64>().ok().map(|number| (number, key.to_owned())))
            .collect();

        held.sort_unstable_by_key(|(number, _)| *number);
        held
    }

    pub fn rewrite(&mut self, text: Option<String>) -> bool {
        match text {
            Some(text) if text != self.text => {
                self.text = text;
                self.index();

                true
            }
            _ => false,
        }
    }

    pub fn put_at(&mut self, at: usize, key: &str, value: i64) -> bool {
        let Some(record) = self.records.get(at) else {
            return false;
        };

        let text = match record.field(key) {
            Some(field) => json::replace(&self.text, &field.span, &render(&field.value, value)),
            None => json::insert(&self.text, &record.span, key, &json::quote(&value.to_string())),
        };

        self.rewrite(text)
    }

    pub fn put(&mut self, path: &[&str], key: &str, value: i64) -> bool {
        self.find(path).is_some_and(|at| self.put_at(at, key, value))
    }

    pub fn own(&mut self, id: u32) -> bool {
        if self.unit(id).is_some() {
            return false;
        }

        let key = id.to_string();
        let level = self.plan.member(id).and_then(|member| member.caps).map_or(NEW_LEVEL, |(base, _)| base.min(NEW_LEVEL));
        let entry = fresh(level);

        let text = match self.object(&[CHARA[0], CHARA[1], key.as_str()]) {
            Some(span) => json::replace(&self.text, &span, &entry),
            None => self.object(&CHARA).and_then(|span| json::insert(&self.text, &span, &key, &entry)),
        };

        self.rewrite(text)
    }

    pub fn put_unit(&mut self, id: u32, key: &str, value: i64) -> bool {
        let added = self.own(id);
        let index = id.to_string();

        self.put(&[CHARA[0], CHARA[1], index.as_str()], key, value) || added
    }

    pub fn put_lineup(&mut self, ids: &[u32]) -> bool {
        let Some(field) = self.slot().and_then(|at| self.records.get(at)).and_then(|record| record.field(LINEUP)) else {
            return false;
        };

        let rendered = match &field.value {
            Value::Numbers(items) if !items.is_empty() => {
                let numbers: Vec<i64> = ids.iter().map(|id| i64::from(*id)).collect();

                json::numbers(&self.text, &field.span, &numbers)
            }
            _ => {
                let words: Vec<String> = ids.iter().map(u32::to_string).collect();

                json::texts(&self.text, &field.span, &words)
            }
        };

        let text = json::replace(&self.text, &field.span, &rendered);

        self.rewrite(text)
    }

    pub fn set_cannon(&mut self, cannon: i64) -> bool {
        self.slot().is_some_and(|at| self.put_at(at, SLOT_CANNON, cannon))
    }

    pub fn grade(&mut self, chapter: &str, grade: usize) -> bool {
        let mut cells = [0i64; GRADE_CELLS];

        if let Some(cell) = grade.checked_sub(1).and_then(|at| cells.get_mut(at)) {
            *cell = FULL_SET;
        }

        let words: Vec<String> = cells.iter().map(i64::to_string).collect();
        let path = [TREASURE[0], TREASURE[1], chapter];

        let text = match self.record(&path) {
            Some(record) => match record.field(COUNT) {
                Some(field) => {
                    let rendered = match &field.value {
                        Value::Numbers(items) if !items.is_empty() => json::numbers(&self.text, &field.span, &cells),
                        _ => json::texts(&self.text, &field.span, &words),
                    };

                    json::replace(&self.text, &field.span, &rendered)
                }
                None => json::insert(&self.text, &record.span, COUNT, &compact(&words)),
            },
            None => {
                let entry = format!("{{{}:{}}}", json::quote(COUNT), compact(&words));

                match self.object(&path) {
                    Some(span) => json::replace(&self.text, &span, &entry),
                    None => self.object(&TREASURE).and_then(|span| json::insert(&self.text, &span, chapter, &entry)),
                }
            }
        };

        self.rewrite(text)
    }

    pub fn wipe(&mut self, on: bool) -> bool {
        let flag = on.to_string();

        let text = match self.record(&DEFAULTS) {
            Some(record) => match record.field(NONE) {
                Some(field) => json::replace(&self.text, &field.span, &flag),
                None => json::insert(&self.text, &record.span, NONE, &flag),
            },
            None => match (self.object(&DEFAULTS), self.object(&TREASURE_ROOT)) {
                (Some(span), _) => json::insert(&self.text, &span, NONE, &flag),
                (None, Some(span)) => json::insert(&self.text, &span, DEFAULT_KEY, &format!("{{{}:{flag}}}", json::quote(NONE))),
                (None, None) => None,
            },
        };

        self.rewrite(text)
    }

    pub fn bounds(&self, spot: &Spot) -> (i64, Option<i64>) {
        let upgrade = |kind: &str| kind.parse::<usize>().ok().and_then(|kind| self.caps.as_ref()?.caps(kind));

        match spot {
            Spot::Level(id) => (1, self.plan.member(*id).and_then(|member| member.caps).map(|(base, _)| base)),
            Spot::Plus(id) => (0, self.plan.member(*id).and_then(|member| member.caps).map(|(_, plus)| plus)),
            Spot::Upgrade(kind) => (1, upgrade(kind).map(|(level, _)| i64::from(level))),
            Spot::Boost(kind) => (0, upgrade(kind).map(|(_, plus)| i64::from(plus))),
            Spot::Cannon(_) => (1, None),
            Spot::Adding => (0, None),
        }
    }

    pub fn current(&self, spot: &Spot) -> Option<i64> {
        match spot {
            Spot::Level(id) => self.unit(*id)?.field(LEVEL).and_then(|field| number(&field.value)),
            Spot::Plus(id) => self.unit(*id)?.field(PLUS).and_then(|field| number(&field.value)),
            Spot::Upgrade(kind) => self.read(&[ABILITY[0], ABILITY[1], kind.as_str()], LEVEL),
            Spot::Boost(kind) => self.read(&[ABILITY[0], ABILITY[1], kind.as_str()], PLUS),
            Spot::Cannon(part) => self.read(&[CANNON[0], CANNON[1], part.as_str()], LEVEL),
            Spot::Adding => None,
        }
    }

    pub fn set(&mut self, spot: &Spot, value: i64) -> bool {
        match spot {
            Spot::Level(id) => self.put_unit(*id, LEVEL, value),
            Spot::Plus(id) => self.put_unit(*id, PLUS, value),
            Spot::Upgrade(kind) => self.put(&[ABILITY[0], ABILITY[1], kind.as_str()], LEVEL, value),
            Spot::Boost(kind) => self.put(&[ABILITY[0], ABILITY[1], kind.as_str()], PLUS, value),
            Spot::Cannon(part) => self.put(&[CANNON[0], CANNON[1], part.as_str()], LEVEL, value),
            Spot::Adding => false,
        }
    }

    pub fn add(&mut self, id: u32) -> bool {
        let mut lineup = self.lineup();

        if lineup.len() >= LINEUP_SLOTS || lineup.contains(&id) || self.plan.member(id).is_none() {
            return false;
        }

        lineup.push(id);

        let added = self.own(id);

        self.put_lineup(&lineup) || added
    }

    pub fn drop_unit(&mut self, id: u32) -> bool {
        let lineup: Vec<u32> = self.lineup().into_iter().filter(|held| *held != id).collect();

        self.put_lineup(&lineup)
    }

    pub fn edit(&mut self, index: usize, typed: &str) -> bool {
        let Some(&(at, slot)) = self.lines.get(index) else {
            return false;
        };

        let Some(field) = self.records.get(at).and_then(|record| record.fields.get(slot)) else {
            return false;
        };

        if let Some(held) = self.inputs.get_mut(index) {
            typed.clone_into(held);
        }

        let rendered = match &field.value {
            Value::Number(_) => match integer(typed) {
                Some(number) => number.to_string(),
                None => return false,
            },
            Value::Text(_) => json::quote(typed),
            Value::Numbers(_) => {
                let parsed: Option<Vec<i64>> =
                    typed.split(',').map(str::trim).filter(|item| !item.is_empty()).map(integer).collect();

                match parsed {
                    Some(items) => json::numbers(&self.text, &field.span, &items),
                    None => return false,
                }
            }
            Value::Texts(_) => {
                let items: Vec<String> = typed.split(',').map(str::trim).filter(|item| !item.is_empty()).map(str::to_owned).collect();

                json::texts(&self.text, &field.span, &items)
            }
            Value::Tokens(_) => match json::tokenize(typed) {
                Some(items) => json::tokens(&self.text, &field.span, &items),
                None => return false,
            },
            Value::Flag(_) => match typed.trim() {
                "true" => "true".to_owned(),
                "false" => "false".to_owned(),
                _ => return false,
            },
            Value::Other => return false,
        };

        let kept = !matches!(field.value, Value::Number(_));
        let text = json::replace(&self.text, &field.span, &rendered);

        if !self.rewrite(text) {
            return false;
        }

        if kept && let Some(held) = self.inputs.get_mut(index) {
            typed.clone_into(held);
        }

        true
    }

    pub fn restore(&mut self, vfs: &Vfs) -> bool {
        let Ok(vanilla) = vfs.read_string(&self.plan.game) else {
            warn!(path = %self.plan.game.display(), "Preset editor could not read the vanilla file");

            return false;
        };

        self.text = vanilla;
        self.index();

        self.persist(vfs)
    }

    pub fn destination(&self, vfs: &Vfs) -> Option<(PathBuf, Stamp)> {
        if self.read_from != self.plan.game {
            return Some((self.read_from.clone(), self.stamp));
        }

        let path = mods::ensure_as(vfs, &self.plan.target_mod, &self.plan.game, &self.plan.file)
            .inspect_err(|err| warn!(source = %self.plan.game.display(), "Preset editor could not stage the file: {}", err))
            .ok()?;

        if let Err(err) = vfs.publish(&self.plan.target_mod, &path) {
            warn!(path = %path.display(), "Preset editor staged a file the index would not take: {}", err);
        }

        vfs.stamp(&path).map(|stamp| (path, stamp))
    }

    pub fn persist(&mut self, vfs: &Vfs) -> bool {
        let Some((path, stamp)) = self.destination(vfs) else {
            self.failed = true;

            return false;
        };

        match vfs.save(&path, self.text.as_bytes(), stamp) {
            Ok(fresh) => {
                self.read_from = path;
                self.stamp = fresh;
                self.failed = false;

                true
            }
            Err(err) => {
                warn!(path = %path.display(), "Preset editor could not write the file: {}", err);
                self.failed = true;

                false
            }
        }
    }
}

pub fn mark(plan: &Plan, vfs: &Vfs, reader: &mut Reader) -> Mark {
    let Some(held) = plan.held(vfs) else {
        return Mark::Same;
    };

    Mark::of(reader.text(vfs, &held), reader.text(vfs, &plan.game))
}

pub fn reset(plan: Plan, vfs: &Vfs) -> bool {
    Draft::load(plan, vfs).is_some_and(|mut draft| draft.restore(vfs))
}

pub fn planned(sources: &Sources<'_>, pick: &Pick, target: &str, values: EditorMode) -> Option<Plan> {
    let game = sources.vault.vfs.pristine(pick.file.as_str())?;

    let roster = sources
        .cats
        .iter()
        .map(|cat| Member {
            id: cat.id,
            forms: (0..cat.forms.len()).filter(|form| cat.forms[*form]).map(|form| cat.display_name(form)).collect(),
            caps: cat.unitbuy.level_caps().map(|(base, plus)| (i64::from(base), i64::from(plus))),
        })
        .collect();

    let cannons = (0..).zip(tables::PRESET_CANNONS).map(|(part, fallback)| sources.names.cannon(part).unwrap_or(fallback).to_owned()).collect();

    Some(plan(Seed { label: pick.label.clone(), file: pick.file.clone(), game, target_mod: target.to_owned(), values, roster, width: scanner::roster_width(sources.cats), cannons }))
}

pub struct Bench {
    draft: Draft,
    adding: String,
}

pub fn panel(plan: Plan, vfs: &Vfs) -> Option<Box<dyn Panel>> {
    Draft::load(plan, vfs).map(|draft| Box::new(Bench { draft, adding: String::new() }) as Box<dyn Panel>)
}

const PART: u32 = 20;
const SPOT: u32 = 1;
const FORM: u32 = 2;
const CANNON_PICK: u32 = 3;
const GRADE: u32 = 4;
const WIPE: u32 = 5;
const DROP: u32 = 6;
const ADDING: u32 = u32::MAX - 1;
const ADD: u32 = u32::MAX;

impl Bench {
    fn adding(&self) -> Option<u32> {
        let id = self.adding.parse::<u32>().ok()?;
        let lineup = self.draft.lineup();

        (lineup.len() < LINEUP_SLOTS && !lineup.contains(&id) && self.draft.plan.member(id).is_some()).then_some(id)
    }

    fn spots(&self) -> Vec<Spot> {
        let draft = &self.draft;
        let mut spots: Vec<Spot> = draft.lineup().into_iter().flat_map(|id| [Spot::Level(id), Spot::Plus(id)]).collect();

        spots.extend(draft.keyed(&ABILITY).into_iter().flat_map(|(_, key)| [Spot::Upgrade(key.clone()), Spot::Boost(key)]));
        spots.extend(draft.keyed(&CANNON).into_iter().map(|(_, key)| Spot::Cannon(key)));
        spots
    }

    fn forms(&self, id: u32) -> Vec<String> {
        self.draft.plan.member(id).map_or_else(|| FORMS.iter().map(|label| (*label).to_owned()).collect(), |member| member.forms.clone())
    }

    fn numeric(&self, spots: &[Spot], spot: &Spot) -> Node {
        let at = spots.iter().position(|held| held == spot).unwrap_or(usize::MAX);

        Node::input((SPOT << PART) | at as u32, self.draft.current(spot).map_or_else(String::new, |value| value.to_string())).tag("number")
    }

    fn member(&self, spots: &[Spot], at: usize, id: u32) -> Node {
        let draft = &self.draft;
        let unit = draft.unit(id);
        let form = unit.and_then(|record| record.field(EVOLUTION)).and_then(|field| number(&field.value));
        let forms = self.forms(id);
        let chosen = (1..).zip(&forms).position(|(raw, _): (i64, _)| Some(raw) == form);
        let mut held = vec![
            Node::row(vec![Node::label(draft.plan.name(id)).tag("fill"), Node::remove((DROP << PART) | at as u32)]),
            Node::row(vec![
                Node::pick((FORM << PART) | at as u32, forms, chosen).tag("fill"),
                Node::label(LEVEL_MARK),
                self.numeric(spots, &Spot::Level(id)),
                Node::label(PLUS_MARK),
                self.numeric(spots, &Spot::Plus(id)),
            ]),
        ];

        if unit.is_none() {
            held.push(Node::toned(MISSING_LABEL, Tone::Danger).tag("fine"));
        }

        Node::column(held).tag("snug")
    }

    fn resolved(&self) -> Node {
        let draft = &self.draft;
        let plan = &draft.plan;
        let spots = self.spots();
        let lineup = draft.lineup();
        let current = draft.slot_cannon();
        let cannon = Node::pick(CANNON_PICK << PART, plan.cannons.clone(), (0..).zip(&plan.cannons).position(|(raw, _): (i64, _)| Some(raw) == current)).tag("slot");
        let mut body = vec![
            Node::row(vec![Node::heading(LINEUP_HEADING).tag("fill"), cannon]),
            Node::column(lineup.iter().enumerate().map(|(at, id)| self.member(&spots, at, *id)).collect()).tag("units"),
        ];

        if lineup.len() < LINEUP_SLOTS {
            body.push(
                Node::column(vec![
                    Node::row(vec![Node::input(ADDING, self.adding.clone()).hinted(ADD_HINT).submits(ADD), Node::button(ADD, ADD_LABEL, Paint::Primary).live(self.adding().is_some())]),
                    Node::remark(self.adding().map_or_else(String::new, |id| plan.name(id))),
                ])
                .tag("tight"),
            );
        }

        let mut upgrades = vec![Node::heading(UPGRADES_HEADING)];

        upgrades.extend(draft.keyed(&ABILITY).into_iter().map(|(kind, key)| {
            let label = usize::try_from(kind).ok().and_then(|at| UPGRADE_NAMES.get(at)).map_or_else(|| key.clone(), |name| (*name).to_owned());

            Node::row(vec![
                Node::label(label).tag("fill"),
                Node::label(LEVEL_MARK),
                self.numeric(&spots, &Spot::Upgrade(key.clone())),
                Node::label(PLUS_MARK),
                self.numeric(&spots, &Spot::Boost(key)),
            ])
        }));

        let mut cannons = vec![Node::heading(CANNONS_HEADING)];

        cannons.extend(draft.keyed(&CANNON).into_iter().map(|(part, key)| Node::row(vec![Node::label(plan.cannon(part)).tag("fill"), Node::label(LEVEL_MARK), self.numeric(&spots, &Spot::Cannon(key))])));

        let wiped = draft.wiped();
        let mut treasures = vec![Node::heading(TREASURES_HEADING), Node::switch(WIPE << PART, wiped, WIPE_LABEL)];

        treasures.extend(CHAPTERS.iter().enumerate().map(|(at, (chapter, label))| {
            let pick = Node::pick((GRADE << PART) | at as u32, GRADES.iter().map(|grade| (*grade).to_owned()).collect(), draft.grade_of(chapter).filter(|grade| *grade < GRADES.len()))
                .blanked(if wiped { GRADES[0] } else { SAVED_LABEL })
                .tag("slot");

            Node::row(vec![Node::label(*label).tag("fill"), pick])
        }));

        Node::column(vec![Node::card(body), Node::card(upgrades), Node::card(cannons), Node::card(treasures)])
    }
}

impl Panel for Bench {
    fn view(&self) -> View {
        let draft = &self.draft;
        let plan = &draft.plan;

        match (draft.records.is_empty(), plan.values) {
            (true, _) => View::framed(plan.label.clone(), "preset", draft.failed, Node::missing(UNREADABLE_LABEL)),
            (false, EditorMode::Resolved) => View::framed(plan.label.clone(), "preset", draft.failed, self.resolved()),
            (false, EditorMode::Raw) => {
                let entries = (0..draft.lines.len())
                    .map(|index| {
                        let label = draft.labels.get(index).map_or("", String::as_str);
                        let input = draft.inputs.get(index).map_or("", String::as_str);
                        let editable = draft.lines.get(index).and_then(|(at, slot)| draft.records.get(*at)?.fields.get(*slot)).is_some_and(|field| !matches!(field.value, Value::Other));
                        let control = match editable {
                            true => Node::input(index as u32, input),
                            false => Node::text(input),
                        };

                        Entry::of(label, Node::row(vec![Node::label(label).tag("fill"), control.tag("wide")]))
                    })
                    .collect();
                let frame = Node::card(vec![Node::list(entries, EMPTY_LABEL)]).tag("frame");

                View {
                    title: plan.label.clone(),
                    family: "preset".to_owned(),
                    failed: draft.failed,
                    body: Some(Node::column(vec![Node::search(SEARCH_HINT), frame, Node::sync()]).tag("body")),
                    ..View::default()
                }
            }
        }
    }

    fn act(&mut self, vfs: &Vfs, action: Action) {
        let raw = self.draft.plan.values == EditorMode::Raw;
        let low = |id: u32| (id & ((1 << PART) - 1)) as usize;
        let changed = match action {
            Action::Typed(id, typed) if raw => self.draft.edit(id as usize, &typed),
            Action::Typed(ADDING, typed) => {
                if digits(&typed) {
                    self.adding = typed;
                }

                false
            }
            Action::Typed(id, typed) if id >> PART == SPOT => {
                let spot = self.spots().into_iter().nth(low(id));
                let value = typed.parse::<i64>().ok().filter(|_| digits(&typed));

                match (spot, value) {
                    (Some(spot), Some(value)) => {
                        let (least, most) = self.draft.bounds(&spot);

                        value >= least && self.draft.set(&spot, most.map_or(value, |most| value.min(most)))
                    }
                    _ => false,
                }
            }
            Action::Picked(id, at) => match id >> PART {
                FORM => self.draft.lineup().get(low(id)).copied().is_some_and(|unit| self.draft.put_unit(unit, EVOLUTION, at as i64 + 1)),
                CANNON_PICK => self.draft.set_cannon(at as i64),
                GRADE => CHAPTERS.get(low(id)).is_some_and(|(chapter, _)| self.draft.grade(chapter, at)),
                _ => false,
            },
            Action::Toggled(id) if id >> PART == WIPE => {
                let wiped = self.draft.wiped();

                self.draft.wipe(!wiped)
            }
            Action::Pressed(ADD) => self.adding().is_some_and(|id| {
                self.adding.clear();
                self.draft.add(id)
            }),
            Action::Pressed(id) if id >> PART == DROP => self.draft.lineup().get(low(id)).copied().is_some_and(|unit| self.draft.drop_unit(unit)),
            _ => false,
        };

        if changed {
            self.draft.persist(vfs);
        }
    }

    fn restore(&mut self, vfs: &Vfs) -> bool {
        self.adding.clear();
        self.draft.restore(vfs)
    }
}

#[cfg(test)]
mod tests {
    use super::{grade, Value};

    #[test]
    fn a_treasure_grade_is_its_highest_full_set() {
        let texts = |cells: [&str; 3]| Value::Texts(cells.iter().map(|cell| (*cell).to_owned()).collect());

        assert_eq!(grade(&texts(["0", "0", "48"])), 3);
        assert_eq!(grade(&texts(["48", "48", "0"])), 2, "the better grade wins, as the engine scans from the top");
        assert_eq!(grade(&texts(["0", "12", "0"])), 0, "a partial set counts for nothing");
        assert_eq!(grade(&Value::Numbers(vec!["48".into(), "0".into()])), 0, "two cells are too short to read");
    }
}
