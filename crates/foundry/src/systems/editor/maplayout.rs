use std::path::{Path, PathBuf};

use codex::common;
use tracing::warn;

use crate::common::files::saving::Stamp;
use crate::domains::mods;
use crate::domains::settings::EditorMode;
use crate::domains::stage::authoring::{self, sections};
use crate::Vfs;

use super::panel::{Action, Node, Paint, Panel, Tone, View};
use super::{Mark, Pick, Reader, Sources};

pub const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ";
pub const EMPTY_LABEL: &str = "This file has no layout rows";
pub const COLOR_HEADING: &str = "Ground Color";
pub const COLOR_LABELS: [&str; 3] = ["Red", "Green", "Blue"];
pub const SECTION_LABEL: &str = "Section";
pub const STAGES_LABEL: &str = "Stages";
pub const STAGE_LABEL: &str = "Stage";
pub const COUNT_LABEL: &str = "Stage Count";
pub const X_LABEL: &str = "X";
pub const Y_LABEL: &str = "Y";
pub const ADD_LABEL: &str = "Add Stage Point";
pub const NOTE: &str = "Each section is one map's path of stage points\nThe game counts a map's stages from its section, so adding or removing a point changes that count";
pub const RAW_NOTE: &str = "A section's first cell is how many point rows follow it";
pub const DELIMITER: char = ',';
pub const POINT_TAIL: &str = ",";
pub const COLOR_CELLS: usize = 3;
pub const COUNT_CELL: usize = 0;
pub const X_CELL: usize = 0;
pub const Y_CELL: usize = 1;

pub(super) const TITLE: &str = "Map Layout";

pub(super) const FOLDER: &str = "Map Layouts";

pub(super) const PREFIX: &str = "MapData_";

#[derive(Clone, PartialEq)]
pub struct Plan {
    pub label: String,
    pub file: String,
    pub game: Option<PathBuf>,
    pub target_mod: String,
    pub values: EditorMode,
}

pub fn plan(label: String, file: String, game: Option<PathBuf>, target_mod: String, values: EditorMode) -> Plan {
    Plan { label, file, game, target_mod, values }
}

impl Plan {
    pub fn held(&self, vfs: &Vfs) -> Option<PathBuf> {
        mods::find(vfs, &self.target_mod, Path::new(&self.file))
    }

    pub fn source(&self, vfs: &Vfs) -> Option<PathBuf> {
        self.held(vfs).or_else(|| self.game.clone())
    }

    pub fn shipped(&self, path: &Path) -> bool {
        self.game.as_deref() == Some(path)
    }
}

pub fn cell(line: &str, at: usize) -> &str {
    line.split(DELIMITER).nth(at).map_or("", str::trim)
}

pub fn number(line: &str, at: usize) -> Option<i64> {
    cell(line, at).parse().ok()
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
    pub sections: Vec<authoring::Section>,
    pub failed: bool,
}

impl Draft {
    pub fn load(plan: Plan, vfs: &Vfs) -> Option<Draft> {
        let Some(read_from) = plan.source(vfs) else {
            warn!(file = plan.file, "Map layout editor found no copy of the file");

            return None;
        };

        let bytes = vfs.read(&read_from)
            .inspect_err(|err| warn!(path = %read_from.display(), "Map layout editor could not read the file: {}", err))
            .ok()?;

        let stamp = vfs.stamp(&read_from)?;
        let lines: Vec<String> = common::scrub(&bytes).lines().map(str::to_owned).collect();
        let sections = sections(&lines);

        Some(Draft { plan, read_from, stamp, lines, sections, failed: false })
    }

    pub fn line(&self, at: usize) -> &str {
        self.lines.get(at).map_or("", String::as_str)
    }

    pub fn write(&mut self, line: usize, at: usize, value: &str) -> bool {
        let Some(slot) = self.lines.get_mut(line) else {
            return false;
        };

        let fresh = replaced(slot, at, value);

        if *slot == fresh {
            return false;
        }

        *slot = fresh;
        self.sections = sections(&self.lines);

        true
    }

    pub fn add(&mut self, section: usize) -> bool {
        let Some(held) = self.sections.get(section).cloned() else {
            return false;
        };

        let source = held.points.last().map_or(held.head, |point| *point);
        let x = number(self.line(source), X_CELL).filter(|_| source != held.head).unwrap_or_default();
        let y = number(self.line(source), Y_CELL).filter(|_| source != held.head).unwrap_or_default();
        let count = held.points.len() + 1;

        let head = replaced(self.line(held.head), COUNT_CELL, &count.to_string());

        if let Some(slot) = self.lines.get_mut(held.head) {
            *slot = head;
        }

        self.lines.insert(source + 1, format!("{x}{DELIMITER}{y}{POINT_TAIL}"));
        self.sections = sections(&self.lines);

        true
    }

    pub fn remove(&mut self, section: usize, point: usize) -> bool {
        let Some(held) = self.sections.get(section).cloned() else {
            return false;
        };

        let Some(&line) = held.points.get(point) else {
            return false;
        };

        if held.points.len() <= 1 {
            return false;
        }

        let head = replaced(self.line(held.head), COUNT_CELL, &(held.points.len() - 1).to_string());

        if let Some(slot) = self.lines.get_mut(held.head) {
            *slot = head;
        }

        self.lines.remove(line);
        self.sections = sections(&self.lines);

        true
    }

    pub fn restore(&mut self, vfs: &Vfs) -> bool {
        let Some(game) = self.plan.game.as_deref() else {
            warn!(file = self.plan.file, "Map layout editor has no game copy to sync from");

            return false;
        };

        let Ok(bytes) = vfs.read(game) else {
            warn!(path = %game.display(), "Map layout editor could not read the vanilla file");

            return false;
        };

        self.lines = common::scrub(&bytes).lines().map(str::to_owned).collect();
        self.sections = sections(&self.lines);

        self.persist(vfs)
    }

    pub fn destination(&self, vfs: &Vfs) -> Option<(PathBuf, Stamp)> {
        if !self.plan.shipped(&self.read_from) {
            return Some((self.read_from.clone(), self.stamp));
        }

        let path = mods::ensure_as(vfs, &self.plan.target_mod, &self.read_from, &self.plan.file)
            .inspect_err(|err| warn!(source = %self.read_from.display(), "Map layout editor could not stage the file: {}", err))
            .ok()?;

        if let Err(err) = vfs.publish(&self.plan.target_mod, &path) {
            warn!(path = %path.display(), "Map layout editor staged a file the index would not take: {}", err);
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
                warn!(path = %path.display(), "Map layout editor could not write the file: {}", err);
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
    let theirs = plan.game.as_deref().and_then(|game| reader.text(vfs, game));

    Mark::of(ours, theirs)
}

pub fn reset(plan: Plan, vfs: &Vfs) -> bool {
    Draft::load(plan, vfs).is_some_and(|mut draft| draft.restore(vfs))
}

pub fn planned(sources: &Sources<'_>, pick: &Pick, target: &str, values: EditorMode) -> Plan {
    let game = sources.vault.vfs.pristine(pick.file.as_str());

    plan(pick.label.clone(), pick.file.clone(), game, target.to_owned(), values)
}

const CELLS: usize = 4;
const KIND: u32 = 28;
const ADDING: u32 = 1;
const REMOVING: u32 = 2;
const POINT: u32 = 12;

impl Panel for Draft {
    fn view(&self) -> View {
        if self.lines.is_empty() {
            return View::framed(self.plan.label.clone(), "maplayout", self.failed, Node::missing(EMPTY_LABEL));
        }

        let raw = self.plan.values == EditorMode::Raw;
        let number = |line: usize, at: usize| Node::input((line * CELLS + at) as u32, cell(self.line(line), at)).tag("number");
        let color = COLOR_LABELS.iter().enumerate().take(COLOR_CELLS).flat_map(|(at, label)| [Node::label(*label), number(0, at)]).collect();
        let mut cards = vec![Node::card(vec![Node::heading(COLOR_HEADING), Node::row(color)])];

        for (index, section) in self.sections.iter().enumerate() {
            let mut rows = Vec::with_capacity(section.points.len() + 1);

            if raw {
                rows.push(Node::row(vec![Node::label(COUNT_LABEL).tag("fill"), number(section.head, COUNT_CELL)]));
            }

            rows.extend(section.points.iter().enumerate().map(|(position, line)| {
                Node::row(vec![
                    Node::label(format!("{STAGE_LABEL} {}", position + 1)).tag("fill"),
                    Node::toned(X_LABEL, Tone::Hint),
                    number(*line, X_CELL),
                    Node::toned(Y_LABEL, Tone::Hint),
                    number(*line, Y_CELL),
                    Node::remove((REMOVING << KIND) | ((index as u32) << POINT) | position as u32).live(section.points.len() > 1),
                ])
            }));

            cards.push(Node::card(vec![
                Node::heading(format!("{SECTION_LABEL} {}: {} {STAGES_LABEL}", letter(index), section.points.len())),
                Node::column(rows).tag("snug"),
                Node::button((ADDING << KIND) | index as u32, ADD_LABEL, Paint::Primary),
            ]));
        }

        cards.push(Node::remark(if raw { RAW_NOTE } else { NOTE }));

        View::framed(self.plan.label.clone(), "maplayout", self.failed, Node::column(cards))
    }

    fn act(&mut self, vfs: &Vfs, action: Action) {
        let changed = match action {
            Action::Typed(id, typed) => numeric(&typed) && self.write(id as usize / CELLS, id as usize % CELLS, &typed),
            Action::Pressed(id) => {
                let low = id & ((1 << KIND) - 1);

                match id >> KIND {
                    ADDING => self.add(low as usize),
                    REMOVING => self.remove((low >> POINT) as usize, (low & ((1 << POINT) - 1)) as usize),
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
    use super::replaced;

    #[test]
    fn a_typed_cell_keeps_its_note() {
        assert_eq!(replaced("874,914,\t\t//1", 1, "900"), "874,900,\t\t//1");
    }
}
