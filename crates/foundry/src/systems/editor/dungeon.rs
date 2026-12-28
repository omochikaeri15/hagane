use std::path::{Path, PathBuf};

use codex::common;
use tracing::warn;

use crate::common::files::saving::Stamp;
use crate::domains::mods;
use crate::domains::settings::EditorMode;
use crate::Vfs;

use super::panel::{Action, Node, Paint, Panel, View};
use super::{Mark, Pick, Reader, Sources};

pub const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ";
pub const EMPTY_LABEL: &str = "This file has no layout rows";
pub const KINDS_HEADING: &str = "Stages Per Piece Kind";
pub const KIND_LABEL: &str = "Kind";
pub const TEMPLATE_HEADING: &str = "Template Order";
pub const MAP_HEADING: &str = "Map Layout";
pub const ID_LABEL: &str = "Map Layout ID";
pub const SECTION_LABEL: &str = "Section";
pub const STAGES_LABEL: &str = "Stages";
pub const SCATTER_LABELS: [&str; 3] = ["Scatter From Point", "Scatter To Point", "Extra Height"];
pub const ADD_KIND_LABEL: &str = "Add Kind";
pub const ADD_PIECE_LABEL: &str = "Add Piece";
pub const REMOVE_LABEL: &str = "Remove Last";
pub const RAW_FIRST_HEADING: &str = "Row 1";
pub const RAW_SECOND_HEADING: &str = "Row 2";
pub const RAW_ID_LABEL: &str = "ID";
pub const RAW_ENTRY_LABEL: &str = "Entry";
pub const RAW_VALUE_LABEL: &str = "Value";
pub const RAW_ADD_LABEL: &str = "Add Cell";
pub const KINDS_NOTE: &str = "A map is stacked from pieces\nEach kind of piece holds this many stages";
pub const TEMPLATE_NOTE: &str = "The kinds in the order the map's own layout file draws them\nThe game uses this to measure where each kind's stages sit, and the gap between two kinds next to each other\nEvery kind (and every pair of neighbors) a section uses must show up here";
pub const NOTE: &str = "A section is the stack of pieces that one stage set of the map is built from\nIts stage count is the total of what its pieces hold\nThe tower map scatters its drifting background objects between the two scatter points (counted from 0), plus the extra height\nOther maps ignore those three values";
pub const RAW_NOTE: &str = "After the first two rows, a row with a single cell starts a map\nEvery entry under it is a row of pieces followed by a row of three values";
pub const DELIMITER: char = ',';
pub const DEFAULT_CELL: &str = "0";
pub const KINDS_LINE: usize = 0;
pub const TEMPLATE_LINE: usize = 1;
pub const FIRST_MAP: usize = 2;
pub const SCATTER_CELLS: usize = 3;
pub const EXTRA_CELL: usize = 2;

pub(super) const TITLE: &str = "Floor Layout";

pub(super) const TABLES: [(&str, &str); 2] = [("tower_layout.csv", "Tower Floor Layout"), ("labyrinth_layout.csv", "Labyrinth Floor Layout")];

#[derive(Clone, PartialEq)]
pub struct Plan {
    pub label: String,
    pub file: String,
    pub game: PathBuf,
    pub target_mod: String,
    pub values: EditorMode,
}

pub fn plan(label: String, file: String, game: PathBuf, target_mod: String, values: EditorMode) -> Plan {
    Plan { label, file, game, target_mod, values }
}

impl Plan {
    pub fn held(&self, vfs: &Vfs) -> Option<PathBuf> {
        mods::find(vfs, &self.target_mod, Path::new(&self.file))
    }

    pub fn source(&self, vfs: &Vfs) -> PathBuf {
        self.held(vfs).unwrap_or_else(|| self.game.clone())
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Stack {
    pub pieces: usize,
    pub scatter: usize,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Map {
    pub head: usize,
    pub stacks: Vec<Stack>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Role {
    Count,
    Kind,
    Id,
    Scatter,
}

pub fn cell(line: &str, at: usize) -> &str {
    line.split(DELIMITER).nth(at).map_or("", str::trim)
}

pub fn number(line: &str, at: usize) -> Option<i64> {
    cell(line, at).parse().ok()
}

pub fn width(line: &str) -> usize {
    line.split(DELIMITER).count()
}

pub fn replaced(line: &str, at: usize, value: &str) -> String {
    let mut cells: Vec<&str> = line.split(DELIMITER).collect();

    while cells.len() <= at {
        cells.push("");
    }

    if let Some(slot) = cells.get_mut(at) {
        *slot = value;
    }

    cells.join(&DELIMITER.to_string())
}

pub fn continues(line: &str) -> bool {
    number(line, 0).is_some() && width(line) != 1 && number(line, 1).is_some()
}

pub fn maps(lines: &[String]) -> Vec<Map> {
    let mut found = Vec::new();
    let mut at = FIRST_MAP;

    while lines.get(at).is_some_and(|line| number(line, 0).is_some()) {
        let head = at;
        let mut stacks = Vec::new();

        at += 1;

        loop {
            stacks.push(Stack { pieces: at, scatter: at + 1 });
            at += 2;

            if !lines.get(at).is_some_and(|line| continues(line)) {
                break;
            }
        }

        found.push(Map { head, stacks });
    }

    found
}

pub fn letter(at: usize) -> String {
    LETTERS.get(at).map_or_else(|| (at + 1).to_string(), |glyph| char::from(*glyph).to_string())
}

pub fn numeric(typed: &str) -> bool {
    let digits = typed.strip_prefix('-').unwrap_or(typed);

    !digits.is_empty() && digits.chars().all(|glyph| glyph.is_ascii_digit())
}

pub struct Draft {
    pub plan: Plan,
    pub read_from: PathBuf,
    pub stamp: Stamp,
    pub lines: Vec<String>,
    pub maps: Vec<Map>,
    pub failed: bool,
}

impl Draft {
    pub fn load(plan: Plan, vfs: &Vfs) -> Option<Draft> {
        let read_from = plan.source(vfs);

        let bytes = vfs.read(&read_from)
            .inspect_err(|err| warn!(path = %read_from.display(), "Floor layout editor could not read the file: {}", err))
            .ok()?;

        let stamp = vfs.stamp(&read_from)?;
        let lines: Vec<String> = common::scrub(&bytes).lines().map(str::to_owned).collect();
        let maps = maps(&lines);

        Some(Draft { plan, read_from, stamp, lines, maps, failed: false })
    }

    pub fn line(&self, at: usize) -> &str {
        self.lines.get(at).map_or("", String::as_str)
    }

    pub fn kinds(&self) -> usize {
        self.lines.get(KINDS_LINE).map_or(0, |line| width(line))
    }

    pub fn stages(&self, stack: &Stack) -> i64 {
        let counts = self.line(KINDS_LINE);

        self.line(stack.pieces)
            .split(DELIMITER)
            .filter_map(|kind| kind.trim().parse::<usize>().ok())
            .filter_map(|kind| number(counts, kind))
            .sum()
    }

    pub fn role(&self, line: usize) -> Role {
        if line == KINDS_LINE {
            return Role::Count;
        }

        if line == TEMPLATE_LINE {
            return Role::Kind;
        }

        if self.maps.iter().any(|map| map.head == line) {
            return Role::Id;
        }

        match self.maps.iter().flat_map(|map| map.stacks.iter()).any(|stack| stack.scatter == line) {
            true => Role::Scatter,
            false => Role::Kind,
        }
    }

    pub fn removable(&self, line: usize) -> bool {
        let follower = self.maps.iter().any(|map| map.stacks.iter().skip(1).any(|stack| stack.pieces == line));

        width(self.line(line)) > 1 + usize::from(follower)
    }

    pub fn fits(&self, line: usize, at: usize, typed: &str) -> bool {
        let Ok(value) = typed.parse::<i64>() else {
            return false;
        };

        if self.plan.values == EditorMode::Raw {
            return true;
        }

        match self.role(line) {
            Role::Count | Role::Id => value >= 0,
            Role::Kind => usize::try_from(value).is_ok_and(|kind| kind < self.kinds()),
            Role::Scatter => at == EXTRA_CELL || value >= 0,
        }
    }

    pub fn write(&mut self, line: usize, at: usize, value: &str) -> bool {
        while self.lines.len() <= line {
            self.lines.push(String::new());
        }

        let Some(slot) = self.lines.get_mut(line) else {
            return false;
        };

        let fresh = match slot.is_empty() {
            true => (0..SCATTER_CELLS).map(|held| if held == at { value } else { DEFAULT_CELL }).collect::<Vec<&str>>().join(&DELIMITER.to_string()),
            false => replaced(slot, at, value),
        };

        if *slot == fresh {
            return false;
        }

        *slot = fresh;
        self.maps = maps(&self.lines);

        true
    }

    pub fn add(&mut self, line: usize) -> bool {
        let Some(slot) = self.lines.get_mut(line) else {
            return false;
        };

        let last = slot.rsplit(DELIMITER).next().map_or(DEFAULT_CELL, str::trim).to_owned();
        let last = if numeric(&last) { last } else { DEFAULT_CELL.to_owned() };

        slot.push(DELIMITER);
        slot.push_str(&last);
        self.maps = maps(&self.lines);

        true
    }

    pub fn remove(&mut self, line: usize) -> bool {
        if !self.removable(line) {
            return false;
        }

        let Some(slot) = self.lines.get_mut(line) else {
            return false;
        };

        let Some((kept, _)) = slot.rsplit_once(DELIMITER) else {
            return false;
        };

        *slot = kept.to_owned();
        self.maps = maps(&self.lines);

        true
    }

    pub fn restore(&mut self, vfs: &Vfs) -> bool {
        let Ok(bytes) = vfs.read(&self.plan.game) else {
            warn!(path = %self.plan.game.display(), "Floor layout editor could not read the vanilla file");

            return false;
        };

        self.lines = common::scrub(&bytes).lines().map(str::to_owned).collect();
        self.maps = maps(&self.lines);

        self.persist(vfs)
    }

    pub fn destination(&self, vfs: &Vfs) -> Option<(PathBuf, Stamp)> {
        if self.read_from != self.plan.game {
            return Some((self.read_from.clone(), self.stamp));
        }

        let path = mods::ensure_as(vfs, &self.plan.target_mod, &self.plan.game, &self.plan.file)
            .inspect_err(|err| warn!(source = %self.plan.game.display(), "Floor layout editor could not stage the file: {}", err))
            .ok()?;

        if let Err(err) = vfs.publish(&self.plan.target_mod, &path) {
            warn!(path = %path.display(), "Floor layout editor staged a file the index would not take: {}", err);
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
                warn!(path = %path.display(), "Floor layout editor could not write the file: {}", err);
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

    let ours = reader.text(vfs, &held);
    let theirs = reader.text(vfs, &plan.game);

    Mark::of(ours, theirs)
}

pub fn reset(plan: Plan, vfs: &Vfs) -> bool {
    Draft::load(plan, vfs).is_some_and(|mut draft| draft.restore(vfs))
}

pub fn planned(sources: &Sources<'_>, pick: &Pick, target: &str, values: EditorMode) -> Option<Plan> {
    let game = sources.vault.vfs.pristine(pick.file.as_str())?;

    Some(plan(pick.label.clone(), pick.file.clone(), game, target.to_owned(), values))
}

const LINE: u32 = 10;
const ACT: u32 = 28;
const ADDING: u32 = 1;
const REMOVING: u32 = 2;

impl Draft {
    fn number(&self, line: usize, at: usize, tag: &str) -> Node {
        Node::input(((line as u32) << LINE) | at as u32, cell(self.line(line), at)).tag(tag)
    }

    fn lined(&self, line: usize, at: usize, label: String) -> Node {
        Node::row(vec![Node::label(label).tag("fill"), self.number(line, at, "number")])
    }

    fn strip(&self, line: usize) -> Node {
        Node::wrap((0..width(self.line(line))).map(|at| self.number(line, at, "piece")).collect()).tag("snug")
    }

    fn resize(&self, line: usize, add: &str) -> Node {
        Node::row(vec![Node::button((ADDING << ACT) | line as u32, add, Paint::Primary), Node::remove((REMOVING << ACT) | line as u32).live(self.removable(line))])
    }
}

impl Panel for Draft {
    fn view(&self) -> View {
        if self.lines.is_empty() {
            return View::framed(self.plan.label.clone(), "dungeon", self.failed, Node::missing(EMPTY_LABEL));
        }

        let raw = self.plan.values == EditorMode::Raw;
        let (kinds_heading, template_heading, add_kind, add_piece) = match raw {
            true => (RAW_FIRST_HEADING, RAW_SECOND_HEADING, RAW_ADD_LABEL, RAW_ADD_LABEL),
            false => (KINDS_HEADING, TEMPLATE_HEADING, ADD_KIND_LABEL, ADD_PIECE_LABEL),
        };
        let kinds = match raw {
            true => self.strip(KINDS_LINE),
            false => Node::column((0..self.kinds()).map(|at| self.lined(KINDS_LINE, at, format!("{KIND_LABEL} {at}"))).chain([Node::remark(KINDS_NOTE)]).collect()).tag("snug"),
        };
        let mut cards = vec![Node::card(vec![Node::heading(kinds_heading), kinds, self.resize(KINDS_LINE, add_kind)])];

        if self.lines.len() > TEMPLATE_LINE {
            let mut template = vec![Node::heading(template_heading), self.strip(TEMPLATE_LINE), self.resize(TEMPLATE_LINE, add_piece)];

            if !raw {
                template.push(Node::remark(TEMPLATE_NOTE));
            }

            cards.push(Node::card(template));
        }

        for map in &self.maps {
            let (heading, id_label) = match raw {
                true => (RAW_ID_LABEL.to_owned(), RAW_ID_LABEL),
                false => (format!("{MAP_HEADING} {}", cell(self.line(map.head), 0)), ID_LABEL),
            };
            let mut body = vec![Node::heading(heading), self.lined(map.head, 0, id_label.to_owned())];

            body.extend(map.stacks.iter().enumerate().map(|(index, stack)| {
                let title = match raw {
                    true => format!("{RAW_ENTRY_LABEL} {}", index + 1),
                    false => format!("{SECTION_LABEL} {}: {} {STAGES_LABEL}", letter(index), self.stages(stack)),
                };
                let values = SCATTER_LABELS
                    .iter()
                    .enumerate()
                    .map(|(at, label)| self.lined(stack.scatter, at, if raw { format!("{RAW_VALUE_LABEL} {}", at + 1) } else { (*label).to_owned() }))
                    .collect();

                Node::card(vec![Node::label(title), self.strip(stack.pieces), self.resize(stack.pieces, add_piece), Node::column(values).tag("snug")])
            }));
            cards.push(Node::card(body));
        }

        cards.push(Node::remark(if raw { RAW_NOTE } else { NOTE }));

        View::framed(self.plan.label.clone(), "dungeon", self.failed, Node::column(cards))
    }

    fn act(&mut self, vfs: &Vfs, action: Action) {
        let changed = match action {
            Action::Typed(id, typed) => {
                let (line, at) = ((id >> LINE) as usize, (id & ((1 << LINE) - 1)) as usize);

                numeric(&typed) && self.fits(line, at, &typed) && self.write(line, at, &typed)
            }
            Action::Pressed(id) => {
                let line = (id & ((1 << ACT) - 1)) as usize;

                match id >> ACT {
                    ADDING => self.add(line),
                    REMOVING => self.remove(line),
                    _ => false,
                }
            }
            _ => false,
        };

        if changed {
            self.persist(vfs);
        }
    }

    fn restore(&mut self, vfs: &Vfs) -> bool {
        Draft::restore(self, vfs)
    }
}

#[cfg(test)]
mod tests {
    use super::{maps, Stack};

    #[test]
    fn a_single_cell_row_starts_a_map_and_other_rows_pair_up_under_it() {
        let lines: Vec<String> = ["1,2", "0,1", "7", "0,1,1", "3,5,100", "0,1", "3,3,200", "8", "0,1,1", "3,5,100", "9", "0,1"]
            .into_iter()
            .map(str::to_owned)
            .collect();

        let found = maps(&lines);

        assert_eq!(found.len(), 3);
        assert_eq!(found[0].stacks, [Stack { pieces: 3, scatter: 4 }, Stack { pieces: 5, scatter: 6 }]);
        assert_eq!(found[1].head, 7);
        // A file may end before the last entry's three values.
        assert_eq!(found[2].stacks, [Stack { pieces: 11, scatter: 12 }]);
    }
}
