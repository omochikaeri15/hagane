use std::path::{Path, PathBuf};

use codex::combat::Separator;
use codex::common;
use tracing::warn;

use crate::common::files::saving::Stamp;
use crate::domains::mods;
use crate::domains::settings::EditorMode;
use crate::domains::cat::scanner;
use crate::Vfs;

use super::panel::{Action, Node, Paint, Panel, View};
use super::{Mark, Pick, Reader, Sources};

pub const MISSING_LABEL: &str = "This group is no longer in the file";
pub const KIND_LABEL: &str = "Group Type";
pub const TEXT_LABEL: &str = "Description Text Key";
pub const UNITS_HEADING: &str = "Cats";
pub const EMPTY_UNITS: &str = "No cats in this group";
pub const ADD_LABEL: &str = "Add Cat";
pub const ADD_HINT: &str = "Cat ID";
pub const UNKNOWN_CAT: &str = "Unknown Cat";
pub const UNKNOWN_KIND: &str = "Unknown Type";
pub const COLUMN_LABEL: &str = "Column";
pub const LIST_JOINT: &str = ", ";
pub const HEADER_MARK: &str = "//";
pub const KEY: usize = 0;
pub const TEXT: usize = 1;
pub const KIND: usize = 2;
pub const UNITS: usize = 3;
pub const KINDS: [(i64, &str); 3] = [(0, "Only These Cats"), (2, "Every Cat But These"), (3, "Cat Combo Members")];

pub(super) const TABLE: &str = "Charagroup.csv";

pub(super) const TITLE: &str = "Unit Group";

pub(super) const FOLDER: &str = "Unit Groups";

#[derive(Clone, PartialEq)]
pub struct Plan {
    pub label: String,
    pub file: String,
    pub game: PathBuf,
    pub target_mod: String,
    pub values: EditorMode,
    pub key: u32,
    pub roster: Vec<(u32, String)>,
    pub width: usize,
    pub described: Option<(String, String)>,
}

pub struct Seed {
    pub label: String,
    pub file: String,
    pub game: PathBuf,
    pub target_mod: String,
    pub values: EditorMode,
    pub key: u32,
    pub roster: Vec<(u32, String)>,
    pub width: usize,
    pub described: Option<(String, String)>,
}

pub fn plan(seed: Seed) -> Plan {
    let Seed { label, file, game, target_mod, values, key, mut roster, width, described } = seed;

    roster.sort_unstable_by_key(|(id, _)| *id);

    Plan { label, file, game, target_mod, values, key, roster, width, described }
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
        let width = self.width;

        self.known(id).map_or_else(|| format!("{UNKNOWN_CAT} {id:0width$}"), |name| format!("{name} ({id:0width$})"))
    }
}

pub fn delimiter(body: &str) -> char {
    Separator::detect(body).unwrap_or(Separator::Comma).char()
}

pub fn keyed(line: &str, delimiter: char) -> Option<u32> {
    if line.trim_start().starts_with(HEADER_MARK) {
        return None;
    }

    line.split(delimiter).next()?.trim().parse().ok()
}

pub fn located(lines: &[String], key: u32, delimiter: char) -> Option<usize> {
    lines.iter().position(|line| keyed(line, delimiter) == Some(key))
}

pub fn entry(body: &str, key: u32) -> Option<String> {
    let delimiter = delimiter(body);

    body.lines().find(|line| keyed(line, delimiter) == Some(key)).map(str::to_owned)
}

pub struct Draft {
    pub plan: Plan,
    pub read_from: PathBuf,
    pub stamp: Stamp,
    pub delimiter: char,
    pub lines: Vec<String>,
    pub header: Vec<String>,
    pub row: Option<usize>,
    pub cells: Vec<String>,
    pub tail: String,
    pub trailing: bool,
    pub failed: bool,
}

impl Draft {
    pub fn load(plan: Plan, vfs: &Vfs) -> Option<Draft> {
        let read_from = plan.source(vfs);

        let bytes = vfs.read(&read_from)
            .inspect_err(|err| warn!(path = %read_from.display(), "Group editor could not read the file: {}", err))
            .ok()?;

        let stamp = vfs.stamp(&read_from)?;
        let body = common::scrub(&bytes);
        let delimiter = delimiter(&body);
        let lines: Vec<String> = body.lines().map(str::to_owned).collect();

        let header = lines
            .first()
            .and_then(|line| line.trim_start().strip_prefix(HEADER_MARK))
            .map(|names| names.split(delimiter).map(|name| name.trim().to_owned()).collect())
            .unwrap_or_default();

        let mut draft = Draft {
            plan,
            read_from,
            stamp,
            delimiter,
            lines,
            header,
            row: None,
            cells: Vec::new(),
            tail: String::new(),
            trailing: false,
            failed: false,
        };

        draft.index();

        Some(draft)
    }

    pub fn index(&mut self) {
        self.row = located(&self.lines, self.plan.key, self.delimiter);

        let line = self.row.and_then(|at| self.lines.get(at)).map_or("", String::as_str);

        let (data, tail) = match line.find(HEADER_MARK) {
            Some(at) => line.split_at(at),
            None => (line, ""),
        };

        self.tail = tail.to_owned();
        self.cells = data.split(self.delimiter).map(str::to_owned).collect();
        self.trailing = self.cells.len() > UNITS && self.cells.last().is_some_and(|cell| cell.trim().is_empty());

        if self.trailing {
            self.cells.pop();
        }

        while self.cells.len() < UNITS {
            self.cells.push(String::new());
        }
    }

    pub fn cell(&self, column: usize) -> &str {
        self.cells.get(column).map_or("", |cell| cell.trim())
    }

    pub fn kind(&self) -> Option<i64> {
        self.cell(KIND).parse().ok()
    }

    pub fn units(&self) -> Vec<u32> {
        self.cells.iter().skip(UNITS).filter_map(|cell| cell.trim().parse().ok()).collect()
    }

    pub fn stage(&mut self) -> bool {
        let Some(at) = self.row else {
            return false;
        };

        let mut line = self.cells.join(&self.delimiter.to_string());

        if self.trailing {
            line.push(self.delimiter);
        }

        line.push_str(&self.tail);

        let Some(slot) = self.lines.get_mut(at) else {
            return false;
        };

        if *slot == line {
            return false;
        }

        *slot = line;

        true
    }

    pub fn write(&mut self, column: usize, value: &str) -> bool {
        if self.row.is_none() || column >= UNITS {
            return false;
        }

        if let Some(cell) = self.cells.get_mut(column) {
            value.clone_into(cell);
        }

        self.stage()
    }

    pub fn set_units(&mut self, units: &[u32]) -> bool {
        if self.row.is_none() {
            return false;
        }

        self.cells.truncate(UNITS);
        self.cells.extend(units.iter().map(u32::to_string));

        self.stage()
    }

    pub fn set_listed(&mut self, typed: &str) -> bool {
        let parsed: Option<Vec<u32>> = typed.split(',').map(str::trim).filter(|cell| !cell.is_empty()).map(|cell| cell.parse().ok()).collect();

        parsed.is_some_and(|units| self.set_units(&units))
    }

    pub fn restore(&mut self, vfs: &Vfs) -> bool {
        let Ok(bytes) = vfs.read(&self.plan.game) else {
            warn!(path = %self.plan.game.display(), "Group editor could not read the vanilla file");

            return false;
        };

        let Some(original) = entry(&common::scrub(&bytes), self.plan.key) else {
            warn!(path = %self.plan.game.display(), "Group editor found no vanilla copy of this group");

            return false;
        };

        let Some(slot) = self.row.and_then(|at| self.lines.get_mut(at)) else {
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
            .inspect_err(|err| warn!(source = %self.plan.game.display(), "Group editor could not stage the file: {}", err))
            .ok()?;

        if let Err(err) = vfs.publish(&self.plan.target_mod, &path) {
            warn!(path = %path.display(), "Group editor staged a file the index would not take: {}", err);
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
                warn!(path = %path.display(), "Group editor could not write the file: {}", err);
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

    let ours = reader.text(vfs, &held).and_then(|body| entry(&body, plan.key));
    let theirs = reader.text(vfs, &plan.game).and_then(|body| entry(&body, plan.key));

    Mark::of(ours, theirs)
}

pub fn reset(plan: Plan, vfs: &Vfs) -> bool {
    Draft::load(plan, vfs).is_some_and(|mut draft| draft.restore(vfs))
}

pub fn planned(sources: &Sources<'_>, pick: &Pick, target: &str, values: EditorMode) -> Option<Plan> {
    let key = pick.key?;
    let vault = sources.vault;
    let game = vault.vfs.pristine(pick.file.as_str())?;
    let roster = sources.cats.iter().map(|cat| (cat.id, cat.display_name(0))).collect();

    let described = vault.vds.stages.charagroups(&vault.vfs).get(&key).and_then(|group| {
        let text_key = group.text_id.clone()?;
        let words = sources.localizable.lookup(&text_key)?.trim().to_owned();

        Some((text_key, words))
    });

    Some(plan(Seed { label: pick.label.clone(), file: pick.file.clone(), game, target_mod: target.to_owned(), values, key, roster, width: scanner::roster_width(sources.cats), described }))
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
const REMOVE: u32 = 1 << 16;

impl Bench {
    fn adding(&self) -> Option<u32> {
        let id = self.adding.parse::<u32>().ok()?;

        (!self.draft.units().contains(&id) && self.draft.plan.known(id).is_some()).then_some(id)
    }
}

impl Panel for Bench {
    fn view(&self) -> View {
        let draft = &self.draft;
        let plan = &draft.plan;
        let listing = match (draft.row.is_some(), plan.values) {
            (false, _) => Node::missing(MISSING_LABEL),
            (true, EditorMode::Raw) => {
                let heading = |column: usize| draft.header.get(column).filter(|name| !name.is_empty()).cloned().unwrap_or_else(|| format!("{COLUMN_LABEL} {}", column + 1));
                let line = |column: usize, control: Node| Node::row(vec![Node::label(heading(column)).tag("fill"), control.tag("wide")]);
                let listed: Vec<String> = draft.units().iter().map(u32::to_string).collect();

                Node::column(vec![
                    line(KEY, Node::text(draft.cell(KEY))),
                    line(TEXT, Node::input(TEXT as u32, draft.cell(TEXT))),
                    line(KIND, Node::input(KIND as u32, draft.cell(KIND))),
                    line(UNITS, Node::input(UNITS as u32, listed.join(LIST_JOINT))),
                ])
            }
            (true, EditorMode::Resolved) => {
                let current = draft.kind();
                let key = draft.cell(TEXT);
                let described = plan.described.as_ref().filter(|(held, _)| held == key).map_or_else(String::new, |(_, words)| words.clone());
                let kind = Node::pick(KIND as u32, KINDS.iter().map(|(_, label)| (*label).to_owned()).collect(), KINDS.iter().position(|(raw, _)| Some(*raw) == current)).blanked(UNKNOWN_KIND).tag("fill");
                let settings = Node::card(vec![
                    Node::column(vec![Node::label(KIND_LABEL), kind]).tag("tight"),
                    Node::column(vec![Node::label(TEXT_LABEL), Node::input(TEXT as u32, key), Node::remark(described)]).tag("tight"),
                ]);
                let held = draft.units();
                let mut units: Vec<Node> = held.iter().enumerate().map(|(at, id)| Node::row(vec![Node::label(plan.name(*id)).tag("fill"), Node::remove(REMOVE | at as u32)])).collect();

                if held.is_empty() {
                    units.push(Node::remark(EMPTY_UNITS));
                }

                let members = Node::card(vec![
                    Node::heading(UNITS_HEADING),
                    Node::column(units).tag("snug"),
                    Node::row(vec![Node::input(ADDING, self.adding.clone()).hinted(ADD_HINT).submits(ADD), Node::button(ADD, ADD_LABEL, Paint::Primary).live(self.adding().is_some())]),
                    Node::remark(self.adding().map_or_else(String::new, |id| plan.name(id))),
                ]);

                Node::column(vec![settings, members])
            }
        };

        View::framed(plan.label.clone(), "group", draft.failed, listing)
    }

    fn act(&mut self, vfs: &Vfs, action: Action) {
        let raw = self.draft.plan.values == EditorMode::Raw;
        let changed = match action {
            Action::Typed(ADDING, typed) => {
                if typed.chars().all(|glyph| glyph.is_ascii_digit()) {
                    self.adding = typed;
                }

                false
            }
            Action::Typed(id, typed) => match id as usize {
                TEXT => self.draft.write(TEXT, &typed),
                KIND => {
                    let body = typed.strip_prefix('-').unwrap_or(&typed);

                    !body.is_empty() && body.chars().all(|glyph| glyph.is_ascii_digit()) && self.draft.write(KIND, &typed)
                }
                UNITS if raw => self.draft.set_listed(&typed),
                _ => false,
            },
            Action::Picked(id, at) if id as usize == KIND => KINDS.get(at).is_some_and(|(kind, _)| self.draft.write(KIND, &kind.to_string())),
            Action::Pressed(ADD) => self.adding().is_some_and(|id| {
                let mut units = self.draft.units();

                units.push(id);
                self.adding.clear();
                self.draft.set_units(&units)
            }),
            Action::Pressed(id) if id & REMOVE != 0 => {
                let at = (id & !REMOVE) as usize;
                let mut units = self.draft.units();

                if at < units.len() {
                    units.remove(at);
                }

                self.draft.set_units(&units)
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
    use super::{entry, keyed};

    #[test]
    fn a_group_is_found_by_its_leading_id_and_never_by_the_header() {
        let body = "//group_id,text_id,group_type,chara_id\n1,key_1,0,249,250\n10,key_10,3,831\n";

        assert_eq!(keyed("//1,a", ','), None);
        assert_eq!(entry(body, 10).as_deref(), Some("10,key_10,3,831"));
        assert_eq!(entry(body, 2), None);
    }
}
