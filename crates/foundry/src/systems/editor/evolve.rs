use std::path::{Path, PathBuf};

use codex::common;
use tracing::warn;

use crate::common::files::saving::Stamp;
use crate::domains::mods;
use crate::domains::settings::EditorMode;
use crate::common::game::region;
use crate::Vfs;

use super::panel::{Action, Node, Panel, View};
use super::{Mark, Pick, Reader, Sources};

pub const MISSING_LABEL: &str = "This cat has no line in the file";
pub const TRUE_HEADING: &str = "True Form";
pub const ULTRA_HEADING: &str = "Ultra Form";
pub const NOTE: &str = "Up to three lines each, shown when the cat can evolve into that form\nLeave a line empty to hide it";
pub const LINE_LABEL: &str = "Line";
pub const CELL_LABEL: &str = "Cell";
pub const COMMENT: &str = "//";
pub const EMPTY: &str = "\u{ff20}";
pub const ASCII_EMPTY: &str = "@";
pub const TRUE_CELLS: [usize; 3] = [0, 1, 2];
pub const ULTRA_CELLS: [usize; 3] = [4, 5, 6];
pub const WIDTH: usize = 7;

pub(super) const TABLE: &str = "unitevolve.csv";

pub(super) const TITLE: &str = "Evolution Text";

#[derive(Clone, PartialEq)]
pub struct Plan {
    pub label: String,
    pub file: String,
    pub game: PathBuf,
    pub target_mod: String,
    pub values: EditorMode,
    pub line: usize,
}

pub struct Seed {
    pub label: String,
    pub file: String,
    pub game: PathBuf,
    pub target_mod: String,
    pub values: EditorMode,
    pub line: usize,
}

pub fn plan(seed: Seed) -> Plan {
    let Seed { label, file, game, target_mod, values, line } = seed;

    Plan { label, file, game, target_mod, values, line }
}

impl Plan {
    pub fn held(&self, vfs: &Vfs) -> Option<PathBuf> {
        mods::find(vfs, &self.target_mod, Path::new(&self.file))
    }

    pub fn source(&self, vfs: &Vfs) -> PathBuf {
        self.held(vfs).unwrap_or_else(|| self.game.clone())
    }

    pub fn delimiter(&self) -> char {
        region::text_separator(&self.file).char()
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Line {
    pub cells: Vec<String>,
    pub trailing: bool,
    pub tail: String,
}

impl Line {
    pub fn split(raw: &str, delimiter: char) -> Line {
        let (data, comment) = match raw.find(COMMENT) {
            Some(at) => raw.split_at(at),
            None => (raw, ""),
        };

        let kept = data.trim_end();
        let tail = format!("{}{comment}", &data[kept.len()..]);
        let trailing = kept.ends_with(delimiter);
        let body = kept.strip_suffix(delimiter).unwrap_or(kept);
        let cells: Vec<String> = body.split(delimiter).map(str::to_owned).collect();

        Line { cells, trailing, tail }
    }

    pub fn render(&self, delimiter: char) -> String {
        let mut line = self.cells.join(&delimiter.to_string());

        if self.trailing {
            line.push(delimiter);
        }

        line.push_str(&self.tail);

        line
    }

    pub fn shown(&self, at: usize) -> &str {
        let cell = self.cells.get(at).map_or("", String::as_str);

        match cell.trim() {
            EMPTY | ASCII_EMPTY => "",
            _ => cell,
        }
    }
}

pub fn entry(body: &str, line: usize) -> Option<String> {
    body.lines().nth(line).map(str::to_owned)
}

pub struct Draft {
    pub plan: Plan,
    pub read_from: PathBuf,
    pub stamp: Stamp,
    pub lines: Vec<String>,
    pub row: Line,
    pub present: bool,
    pub failed: bool,
}

impl Draft {
    pub fn load(plan: Plan, vfs: &Vfs) -> Option<Draft> {
        let read_from = plan.source(vfs);

        let bytes = vfs.read(&read_from)
            .inspect_err(|err| warn!(path = %read_from.display(), "Evolution text editor could not read the file: {}", err))
            .ok()?;

        let stamp = vfs.stamp(&read_from)?;
        let lines: Vec<String> = common::scrub(&bytes).lines().map(str::to_owned).collect();

        let mut draft = Draft { plan, read_from, stamp, lines, row: Line::default(), present: false, failed: false };

        draft.index();

        Some(draft)
    }

    pub fn index(&mut self) {
        let delimiter = self.plan.delimiter();

        self.present = self.plan.line < self.lines.len();
        self.row = self.lines.get(self.plan.line).map_or_else(Line::default, |raw| Line::split(raw, delimiter));
    }

    pub fn write(&mut self, at: usize, typed: &str, raw: bool) -> bool {
        let delimiter = self.plan.delimiter();

        if !self.present || typed.contains(delimiter) || typed.contains('\n') {
            return false;
        }

        let value = match (raw, typed.trim().is_empty()) {
            (false, true) => EMPTY.to_owned(),
            _ => typed.to_owned(),
        };

        if at >= WIDTH {
            return false;
        }

        while self.row.cells.len() <= at {
            self.row.cells.push(EMPTY.to_owned());
        }

        let Some(cell) = self.row.cells.get_mut(at) else {
            return false;
        };

        *cell = value;

        let rendered = self.row.render(delimiter);

        let Some(slot) = self.lines.get_mut(self.plan.line) else {
            return false;
        };

        if *slot == rendered {
            return false;
        }

        *slot = rendered;

        true
    }

    pub fn restore(&mut self, vfs: &Vfs) -> bool {
        let Ok(bytes) = vfs.read(&self.plan.game) else {
            warn!(path = %self.plan.game.display(), "Evolution text editor could not read the vanilla file");

            return false;
        };

        let Some(original) = entry(&common::scrub(&bytes), self.plan.line) else {
            warn!(path = %self.plan.game.display(), "Evolution text editor found no vanilla copy of this cat");

            return false;
        };

        if let Some(slot) = self.lines.get_mut(self.plan.line) {
            *slot = original;
        }

        self.index();

        self.persist(vfs)
    }

    pub fn destination(&self, vfs: &Vfs) -> Option<(PathBuf, Stamp)> {
        if self.read_from != self.plan.game {
            return Some((self.read_from.clone(), self.stamp));
        }

        let path = mods::ensure_as(vfs, &self.plan.target_mod, &self.plan.game, &self.plan.file)
            .inspect_err(|err| warn!(source = %self.plan.game.display(), "Evolution text editor could not stage the file: {}", err))
            .ok()?;

        if let Err(err) = vfs.publish(&self.plan.target_mod, &path) {
            warn!(path = %path.display(), "Evolution text editor staged a file the index would not take: {}", err);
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
                warn!(path = %path.display(), "Evolution text editor could not write the file: {}", err);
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

    let ours = reader.text(vfs, &held).and_then(|body| entry(&body, plan.line));
    let theirs = reader.text(vfs, &plan.game).and_then(|body| entry(&body, plan.line));

    Mark::of(ours, theirs)
}

pub fn reset(plan: Plan, vfs: &Vfs) -> bool {
    Draft::load(plan, vfs).is_some_and(|mut draft| draft.restore(vfs))
}

pub fn planned(sources: &Sources<'_>, pick: &Pick, target: &str, values: EditorMode) -> Option<Plan> {
    let line = usize::try_from(pick.cat?).ok()?;
    let game = sources.vault.vfs.pristine(pick.file.as_str())?;

    Some(plan(Seed { label: pick.label.clone(), file: pick.file.clone(), game, target_mod: target.to_owned(), values, line }))
}

impl Panel for Draft {
    fn view(&self) -> View {
        let form = |heading: &str, cells: [usize; 3]| {
            let rows = cells.into_iter().enumerate().map(|(number, at)| Node::row(vec![Node::label(format!("{LINE_LABEL} {}", number + 1)), Node::input(at as u32, self.row.shown(at))]));

            Node::card(std::iter::once(Node::heading(heading)).chain(rows).collect())
        };
        let listing = match (self.present, self.plan.values) {
            (false, _) => Node::missing(MISSING_LABEL),
            (true, EditorMode::Raw) => Node::column(
                (0..WIDTH.max(self.row.cells.len()))
                    .map(|at| Node::row(vec![Node::label(format!("{CELL_LABEL} {}", at + 1)).tag("fill"), Node::input(at as u32, self.row.cells.get(at).map_or("", String::as_str)).tag("control")]))
                    .collect(),
            ),
            (true, EditorMode::Resolved) => Node::column(vec![form(TRUE_HEADING, TRUE_CELLS), form(ULTRA_HEADING, ULTRA_CELLS), Node::remark(NOTE)]),
        };

        View::framed(self.plan.label.clone(), "evolve", self.failed, listing)
    }

    fn act(&mut self, vfs: &Vfs, action: Action) {
        let raw = self.plan.values == EditorMode::Raw;

        if let Action::Typed(at, typed) = action
            && self.write(at as usize, &typed, raw)
        {
            self.persist(vfs);
        }
    }

    fn restore(&mut self, vfs: &Vfs) -> bool {
        Draft::restore(self, vfs)
    }
}

#[cfg(test)]
mod tests {
    use super::{Line, EMPTY};

    #[test]
    fn a_cat_line_keeps_its_divider_spacing_and_note() {
        let raw = "A|B|\u{ff20}|\u{ff20}|C|\u{ff20}|\u{ff20}|\t\t\t//note";
        let mut line = Line::split(raw, '|');

        assert_eq!(line.render('|'), raw);
        assert_eq!(line.shown(2), "");
        assert_eq!(line.cells[3], EMPTY, "the divider between the two forms");

        line.cells[2] = "D".to_owned();
        assert_eq!(line.render('|'), "A|B|D|\u{ff20}|C|\u{ff20}|\u{ff20}|\t\t\t//note");
    }
}
