use std::path::{Path, PathBuf};

use codex::common;
use tracing::warn;

use crate::common::files::saving::Stamp;
use crate::domains::mods;
use crate::domains::settings::EditorMode;
use crate::domains::cat::scanner;
use crate::Vfs;

use super::panel::{Action, Node, Paint, Panel, View};
use super::{Mark, Pick, Reader, Sources};

pub const DELIMITER: char = ',';
pub const MISSING_LABEL: &str = "This set is no longer in the file";
pub const RAW_LABEL: &str = "Entries";
pub const RAW_NOTE: &str = "Comma-separated, in the order the file holds them\nThe closing -1 is kept for you";
pub const EMPTY_UNITS: &str = "Nothing in this list";
pub const ADD_LABEL: &str = "Add";
pub const ADD_HINT: &str = "ID";
pub const UNKNOWN_CAT: &str = "Unknown Cat";
pub const ENTRY_LABEL: &str = "Entry";
pub const LIST_JOINT: &str = ", ";
pub const END: &str = "-1";

pub(super) const FOLDER: &str = "Gacha";

pub(super) const SET_NAME: &str = "Set";

pub(super) const CAPSULES: [(&str, &str); 3] = [("R", "Rare Capsules"), ("N", "Normal Capsules"), ("E", "Event Capsules")];

pub(super) const TIERS: [Tier; 3] = [Tier::Units, Tier::Second, Tier::Third];

pub(super) const PREFIX: &str = "GatyaDataSet";

pub(super) const CHANCE_TABLE: &str = "GatyaData_Option_ChanceAnimation.tsv";

pub(super) const CHANCE_NAME: &str = "Rule";

pub(super) const CHANCE_FOLDER: &str = "Chance Animations";

pub(super) fn chance_name(capsule: Option<i64>, series: Option<i64>) -> Option<String> {
    let heading = CAPSULES.get(usize::try_from(capsule?).ok()?).map(|(_, heading)| *heading)?;

    let series = match series? {
        -1 => ANY_SERIES.to_owned(),
        held => format!("{SERIES_LABEL} {held}"),
    };

    Some(format!("{heading}, {series}"))
}

pub(super) fn options_file(capsule: &str) -> String {
    format!("{OPTIONS}{capsule}.{OPTIONS_EXTENSION}")
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Tier {
    Units,
    Second,
    Third,
}

impl Tier {
    pub fn title(self) -> &'static str {
        match self {
            Tier::Units => "Unit Roster",
            Tier::Second => "Second Roster",
            Tier::Third => "Third Roster",
        }
    }

    pub fn number(self) -> usize {
        match self {
            Tier::Units => 1,
            Tier::Second => 2,
            Tier::Third => 3,
        }
    }

    pub fn file(self, capsule: &str) -> String {
        format!("{PREFIX}{capsule}{}.{EXTENSION}", self.number())
    }

    pub fn unique(self) -> bool {
        self == Tier::Units
    }

    pub fn note(self) -> &'static str {
        match self {
            Tier::Units => UNITS_NOTE,
            Tier::Second | Tier::Third => ENTRIES_NOTE,
        }
    }
}

const EXTENSION: &str = "csv";

const OPTIONS: &str = "GatyaData_Option_Set";

const OPTIONS_EXTENSION: &str = "tsv";

const ANY_SERIES: &str = "Any Series";

const SERIES_LABEL: &str = "Series";

const UNITS_NOTE: &str = "The cats this capsule set can roll";

const ENTRIES_NOTE: &str = "The game reads this list for the set, but nothing it rolls is known to come from it";

#[derive(Clone, PartialEq)]
pub struct Plan {
    pub label: String,
    pub file: String,
    pub game: PathBuf,
    pub target_mod: String,
    pub values: EditorMode,
    pub tier: Tier,
    pub line: usize,
    pub roster: Vec<(u32, String)>,
    pub width: usize,
}

pub struct Seed {
    pub label: String,
    pub file: String,
    pub game: PathBuf,
    pub target_mod: String,
    pub values: EditorMode,
    pub tier: Tier,
    pub line: usize,
    pub roster: Vec<(u32, String)>,
    pub width: usize,
}

pub fn plan(seed: Seed) -> Plan {
    let Seed { label, file, game, target_mod, values, tier, line, mut roster, width } = seed;

    if !tier.unique() {
        roster.clear();
    }

    roster.sort_unstable_by_key(|(id, _)| *id);

    Plan { label, file, game, target_mod, values, tier, line, roster, width }
}

impl Plan {
    pub fn held(&self, vfs: &Vfs) -> Option<PathBuf> {
        mods::find(vfs, &self.target_mod, Path::new(&self.file))
    }

    pub fn source(&self, vfs: &Vfs) -> PathBuf {
        self.held(vfs).unwrap_or_else(|| self.game.clone())
    }

    pub fn known(&self, id: u32) -> Option<&str> {
        self.roster.binary_search_by_key(&id, |(held, _)| *held).ok().and_then(|at| self.roster.get(at)).map(|(_, name)| name.as_str())
    }

    pub fn name(&self, id: u32) -> String {
        match self.tier.unique() {
            true => {
                let width = self.width;

                self.known(id).map_or_else(|| format!("{UNKNOWN_CAT} {id:0width$}"), |name| format!("{name} ({id:0width$})"))
            }
            false => format!("{ENTRY_LABEL} {id}"),
        }
    }
}

pub fn split(line: &str) -> (Vec<String>, String) {
    let cells: Vec<&str> = line.split(DELIMITER).collect();
    let end = cells.iter().position(|cell| cell.trim() == END).unwrap_or(cells.len());
    let head = cells.get(..end).unwrap_or_default().iter().filter(|cell| !cell.trim().is_empty()).map(|cell| (*cell).to_owned()).collect();
    let tail = cells.get(end..).map_or_else(String::new, |rest| rest.join(&DELIMITER.to_string()));

    (head, tail)
}

pub fn joined(entries: &[String], tail: &str) -> String {
    let tail = match tail.is_empty() {
        true => END,
        false => tail,
    };

    entries.iter().map(String::as_str).chain([tail]).collect::<Vec<&str>>().join(&DELIMITER.to_string())
}

pub struct Draft {
    pub plan: Plan,
    pub read_from: PathBuf,
    pub stamp: Stamp,
    pub lines: Vec<String>,
    pub cells: Vec<String>,
    pub tail: String,
    pub failed: bool,
}

impl Draft {
    pub fn load(plan: Plan, vfs: &Vfs) -> Option<Draft> {
        let read_from = plan.source(vfs);

        let bytes = vfs.read(&read_from)
            .inspect_err(|err| warn!(path = %read_from.display(), "Roster editor could not read the file: {}", err))
            .ok()?;

        let stamp = vfs.stamp(&read_from)?;
        let lines: Vec<String> = common::scrub(&bytes).lines().map(str::to_owned).collect();

        let mut draft = Draft { plan, read_from, stamp, lines, cells: Vec::new(), tail: String::new(), failed: false };

        draft.index();

        Some(draft)
    }

    pub fn index(&mut self) {
        let (cells, tail) = self.lines.get(self.plan.line).map_or_else(|| (Vec::new(), String::new()), |line| split(line));

        self.cells = cells;
        self.tail = tail;
    }

    pub fn present(&self) -> bool {
        self.plan.line < self.lines.len()
    }

    pub fn entries(&self) -> Vec<u32> {
        self.cells.iter().filter_map(|cell| cell.trim().parse().ok()).collect()
    }

    pub fn set_entries(&mut self, entries: &[u32]) -> bool {
        let cells: Vec<String> = entries.iter().map(u32::to_string).collect();

        self.stage(cells)
    }

    pub fn stage(&mut self, cells: Vec<String>) -> bool {
        let line = joined(&cells, &self.tail);

        let Some(slot) = self.lines.get_mut(self.plan.line) else {
            return false;
        };

        if *slot == line {
            return false;
        }

        *slot = line;
        self.cells = cells;

        if self.tail.is_empty() {
            END.clone_into(&mut self.tail);
        }

        true
    }

    pub fn set_listed(&mut self, typed: &str) -> bool {
        let parsed: Option<Vec<u32>> = typed.split(DELIMITER).map(str::trim).filter(|cell| !cell.is_empty()).map(|cell| cell.parse().ok()).collect();

        parsed.is_some_and(|entries| self.set_entries(&entries))
    }

    pub fn restore(&mut self, vfs: &Vfs) -> bool {
        let Ok(bytes) = vfs.read(&self.plan.game) else {
            warn!(path = %self.plan.game.display(), "Roster editor could not read the vanilla file");

            return false;
        };

        let Some(original) = common::scrub(&bytes).lines().nth(self.plan.line).map(str::to_owned) else {
            warn!(path = %self.plan.game.display(), "Roster editor found no vanilla copy of this set");

            return false;
        };

        let Some(slot) = self.lines.get_mut(self.plan.line) else {
            return false;
        };

        *slot = original;
        self.index();

        self.persist(vfs)
    }

    pub fn destination(&self, vfs: &Vfs) -> Option<(PathBuf, Stamp)> {
        if self.read_from != self.plan.game {
            return Some((self.read_from.clone(), self.stamp));
        }

        let path = mods::ensure_as(vfs, &self.plan.target_mod, &self.plan.game, &self.plan.file)
            .inspect_err(|err| warn!(source = %self.plan.game.display(), "Roster editor could not stage the file: {}", err))
            .ok()?;

        if let Err(err) = vfs.publish(&self.plan.target_mod, &path) {
            warn!(path = %path.display(), "Roster editor staged a file the index would not take: {}", err);
        }

        vfs.stamp(&path).map(|stamp| (path, stamp))
    }

    pub fn persist(&mut self, vfs: &Vfs) -> bool {
        let Some((path, stamp)) = self.destination(vfs) else {
            self.failed = true;

            return false;
        };

        let mut body = self.lines.join("\n");
        body.push('\n');

        match vfs.save(&path, body.as_bytes(), stamp) {
            Ok(fresh) => {
                self.read_from = path;
                self.stamp = fresh;
                self.failed = false;

                true
            }
            Err(err) => {
                warn!(path = %path.display(), "Roster editor could not write the file: {}", err);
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

    let ours = reader.text(vfs, &held).and_then(|body| body.lines().nth(plan.line).map(str::to_owned));
    let theirs = reader.text(vfs, &plan.game).and_then(|body| body.lines().nth(plan.line).map(str::to_owned));

    Mark::of(ours, theirs)
}

pub fn reset(plan: Plan, vfs: &Vfs) -> bool {
    Draft::load(plan, vfs).is_some_and(|mut draft| draft.restore(vfs))
}

pub fn planned(sources: &Sources<'_>, pick: &Pick, target: &str, tier: Tier, values: EditorMode) -> Option<Plan> {
    let line = pick.line?;
    let game = sources.vault.vfs.pristine(pick.file.as_str())?;
    let roster = sources.cats.iter().map(|cat| (cat.id, cat.display_name(0))).collect();

    Some(plan(Seed { label: pick.label.clone(), file: pick.file.clone(), game, target_mod: target.to_owned(), values, tier, line, roster, width: scanner::roster_width(sources.cats) }))
}

pub struct Bench {
    draft: Draft,
    adding: String,
}

pub fn panel(plan: Plan, vfs: &Vfs) -> Option<Box<dyn Panel>> {
    Draft::load(plan, vfs).map(|draft| Box::new(Bench { draft, adding: String::new() }) as Box<dyn Panel>)
}

const ADDING: u32 = u32::MAX - 1;
const ADD: u32 = u32::MAX;

impl Bench {
    fn adding(&self) -> Option<u32> {
        let id = self.adding.parse::<u32>().ok()?;
        let plan = &self.draft.plan;

        match plan.tier.unique() {
            true => (!self.draft.entries().contains(&id) && plan.known(id).is_some()).then_some(id),
            false => Some(id),
        }
    }
}

impl Panel for Bench {
    fn view(&self) -> View {
        let draft = &self.draft;
        let plan = &draft.plan;
        let listing = match (draft.present(), plan.values) {
            (false, _) => Node::missing(MISSING_LABEL),
            (true, EditorMode::Raw) => {
                let listed: Vec<String> = draft.entries().iter().map(u32::to_string).collect();

                Node::column(vec![Node::label(RAW_LABEL), Node::input(0, listed.join(LIST_JOINT)), Node::remark(RAW_NOTE)])
            }
            (true, EditorMode::Resolved) => {
                let held = draft.entries();
                let mut entries: Vec<Node> = held.iter().enumerate().map(|(at, id)| Node::row(vec![Node::label(plan.name(*id)).tag("fill"), Node::remove(at as u32)])).collect();

                if held.is_empty() {
                    entries.push(Node::remark(EMPTY_UNITS));
                }

                Node::card(vec![
                    Node::heading(plan.tier.title()),
                    Node::remark(plan.tier.note()),
                    Node::column(entries).tag("snug"),
                    Node::row(vec![Node::input(ADDING, self.adding.clone()).hinted(ADD_HINT).submits(ADD), Node::button(ADD, ADD_LABEL, Paint::Primary).live(self.adding().is_some())]),
                    Node::remark(self.adding().map_or_else(String::new, |id| plan.name(id))),
                ])
            }
        };

        View::framed(plan.label.clone(), "roster", draft.failed, listing)
    }

    fn act(&mut self, vfs: &Vfs, action: Action) {
        let raw = self.draft.plan.values == EditorMode::Raw;
        let changed = match action {
            Action::Typed(_, typed) if raw => self.draft.set_listed(&typed),
            Action::Typed(ADDING, typed) => {
                if typed.chars().all(|glyph| glyph.is_ascii_digit()) {
                    self.adding = typed;
                }

                false
            }
            Action::Pressed(ADD) => self.adding().is_some_and(|id| {
                let mut entries = self.draft.entries();

                entries.push(id);
                self.adding.clear();
                self.draft.set_entries(&entries)
            }),
            Action::Pressed(at) => {
                let mut entries = self.draft.entries();

                if (at as usize) < entries.len() {
                    entries.remove(at as usize);
                }

                self.draft.set_entries(&entries)
            }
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
    use super::{joined, split};

    #[test]
    fn a_roster_keeps_its_closing_mark_through_an_edit() {
        let (cells, tail) = split("153,152,30,-1");

        assert_eq!(cells, ["153", "152", "30"]);
        assert_eq!(joined(&["7".to_owned()], &tail), "7,-1");
        assert_eq!(joined(&[], &tail), "-1");
    }

    #[test]
    fn an_empty_roster_reads_as_nothing_and_never_loses_its_end() {
        assert!(split("-1").0.is_empty());
        assert_eq!(split("0,0,3,-1").0, ["0", "0", "3"]);
        assert_eq!(joined(&["4".to_owned()], ""), "4,-1");
    }
}
