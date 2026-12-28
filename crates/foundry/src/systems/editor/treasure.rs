use std::path::{Path, PathBuf};

use codex::chapter::treasure::{data_file, TreasureEffect, GROUPS, GROUP_STAGES, STAGES};
use codex::common;
use tracing::warn;

use crate::common::files::saving::Stamp;
use crate::domains::mods;
use crate::domains::settings::EditorMode;
use crate::Vfs;

use super::panel::{Action, Node, Panel, View};
use super::{Mark, Pick, Reader, Sources};

pub const MISSING_LABEL: &str = "This set is past the end of the file";
pub const COUNT_LABEL: &str = "Treasures in Set";
pub const STAGES_LABEL: &str = "Stages";
pub const IMAGE_LABEL: &str = "Image";
pub const VALUE_LABEL: &str = "Effect Value";
pub const EFFECT_LABEL: &str = "Effect";
pub const CHAPTER_LABEL: &str = "Only counts in its own chapter";
pub const NOTE_LABEL: &str = "The value's unit depends on the effect, as the file's note for this set says";
pub const LIST_JOINT: &str = ", ";
pub const COMMENT: &str = "//";
pub const DELIMITER: char = ',';
pub const TERMINATOR: i64 = -1;
pub const COUNT_BLOCK: usize = 0;
pub const STAGE_BLOCK: usize = 1;
pub const IMAGE_BLOCK: usize = 2;
pub const EFFECT_BLOCK: usize = 3;
pub const BLOCKS: usize = 4;
pub const VALUE_CELL: usize = 0;
pub const EFFECT_CELL: usize = 1;
pub const CHAPTER_CELL: usize = 2;
pub const RAW_LABELS: [&str; BLOCKS] = ["count", "stages", "image", "effect"];
pub const EFFECTS: [(i32, &str); 25] = [
    (0, "Base Health"),
    (1, "Cannon Recharge"),
    (2, "Cannon Power"),
    (3, "Worker Cat Efficiency"),
    (4, "Wallet Capacity"),
    (5, "Money From Enemies"),
    (6, "Experience"),
    (7, "Energy Recovery"),
    (8, "Max Energy"),
    (9, "Cat Health"),
    (10, "Cat Attack"),
    (11, "Cat Recharge"),
    (12, "Red Fruit"),
    (13, "Black Fruit"),
    (14, "Floating Fruit"),
    (15, "Angel Fruit"),
    (16, "Alien Weakening"),
    (17, "Cannon Range Recharge"),
    (18, "Starred Alien Weakening"),
    (19, "Metal Fruit"),
    (20, "Zombie Fruit"),
    (21, "Alien Fruit"),
    (22, "Starred Alien Type 2"),
    (23, "Starred Alien Type 3"),
    (24, "Starred Alien Type 4"),
];

pub(super) const TITLE: &str = "Treasure Set";

pub(super) const FOLDER: &str = "Treasures";

pub const ARCS: [(usize, &str); 5] = [
    (0, "Empire of Cats"),
    (4, "Into the Future"),
    (7, "Cats of the Cosmos Ch. 1"),
    (8, "Cats of the Cosmos Ch. 2"),
    (9, "Cats of the Cosmos Ch. 3"),
];

#[derive(Clone, PartialEq)]
pub struct Plan {
    pub label: String,
    pub file: String,
    pub game: PathBuf,
    pub target_mod: String,
    pub values: EditorMode,
    pub group: usize,
    pub items: Vec<String>,
}

pub struct Seed {
    pub label: String,
    pub file: String,
    pub game: PathBuf,
    pub target_mod: String,
    pub values: EditorMode,
    pub group: usize,
    pub items: Vec<String>,
}

pub fn plan(seed: Seed) -> Plan {
    let Seed { label, file, game, target_mod, values, group, items } = seed;

    Plan { label, file, game, target_mod, values, group, items }
}

impl Plan {
    pub fn held(&self, vfs: &Vfs) -> Option<PathBuf> {
        mods::find(vfs, &self.target_mod, Path::new(&self.file))
    }

    pub fn source(&self, vfs: &Vfs) -> PathBuf {
        self.held(vfs).unwrap_or_else(|| self.game.clone())
    }

    pub fn item(&self, stage: i64) -> Option<&str> {
        usize::try_from(stage).ok().and_then(|at| self.items.get(at)).map(String::as_str).filter(|name| !name.is_empty())
    }
}

pub fn effect_name(effect: TreasureEffect) -> Option<&'static str> {
    EFFECTS.iter().find(|(id, _)| *id == effect.id()).map(|(_, name)| *name)
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Line {
    pub cells: Vec<String>,
    pub trailing: bool,
    pub tail: String,
}

impl Line {
    pub fn split(raw: &str) -> Line {
        let (data, comment) = match raw.find(COMMENT) {
            Some(at) => raw.split_at(at),
            None => (raw, ""),
        };

        let kept = data.trim_end();
        let tail = format!("{}{comment}", &data[kept.len()..]);
        let trailing = kept.ends_with(DELIMITER);
        let body = kept.strip_suffix(DELIMITER).unwrap_or(kept);

        let cells = match body.is_empty() {
            true => Vec::new(),
            false => body.split(DELIMITER).map(str::to_owned).collect(),
        };

        Line { cells, trailing, tail }
    }

    pub fn render(&self) -> String {
        let mut line = self.cells.join(&DELIMITER.to_string());

        if self.trailing {
            line.push(DELIMITER);
        }

        line.push_str(&self.tail);

        line
    }

    pub fn number(&self, at: usize) -> i64 {
        self.cells.get(at).and_then(|cell| cell.trim().parse().ok()).unwrap_or(0)
    }

    pub fn note(&self) -> &str {
        self.tail.trim_start().strip_prefix(COMMENT).map_or("", str::trim)
    }

    pub fn set(&mut self, at: usize, value: String) {
        while self.cells.len() <= at {
            self.cells.push(0.to_string());
        }

        if let Some(cell) = self.cells.get_mut(at) {
            *cell = value;
        }
    }
}

pub fn line_of(block: usize, group: usize) -> usize {
    block * GROUPS + group
}

pub fn entry(body: &str, group: usize) -> Option<String> {
    let lines: Vec<&str> = body.lines().collect();
    let held: Option<Vec<&str>> = (0..BLOCKS).map(|block| lines.get(line_of(block, group)).copied()).collect();

    held.map(|held| held.join("\n"))
}

pub struct Draft {
    pub plan: Plan,
    pub read_from: PathBuf,
    pub stamp: Stamp,
    pub lines: Vec<String>,
    pub rows: [Line; BLOCKS],
    pub present: bool,
    pub failed: bool,
}

impl Draft {
    pub fn load(plan: Plan, vfs: &Vfs) -> Option<Draft> {
        let read_from = plan.source(vfs);

        let bytes = vfs.read(&read_from)
            .inspect_err(|err| warn!(path = %read_from.display(), "Treasure editor could not read the file: {}", err))
            .ok()?;

        let stamp = vfs.stamp(&read_from)?;
        let lines: Vec<String> = common::scrub(&bytes).lines().map(str::to_owned).collect();

        let mut draft = Draft { plan, read_from, stamp, lines, rows: Default::default(), present: false, failed: false };

        draft.index();

        Some(draft)
    }

    pub fn index(&mut self) {
        let group = self.plan.group;

        self.present = (0..BLOCKS).all(|block| line_of(block, group) < self.lines.len());
        self.rows = std::array::from_fn(|block| self.lines.get(line_of(block, group)).map_or_else(Line::default, |raw| Line::split(raw)));
    }

    pub fn stages(&self) -> Vec<i64> {
        self.rows[STAGE_BLOCK]
            .cells
            .iter()
            .filter_map(|cell| cell.trim().parse::<i64>().ok())
            .take(GROUP_STAGES)
            .take_while(|stage| *stage != TERMINATOR)
            .collect()
    }

    pub fn stage(&mut self, block: usize) -> bool {
        if !self.present {
            return false;
        }

        let at = line_of(block, self.plan.group);
        let rendered = self.rows[block].render();

        let Some(slot) = self.lines.get_mut(at) else {
            return false;
        };

        if *slot == rendered {
            return false;
        }

        *slot = rendered;

        true
    }

    pub fn write(&mut self, block: usize, cell: usize, value: String) -> bool {
        self.rows[block].set(cell, value);

        self.stage(block)
    }

    pub fn write_stages(&mut self, stages: &[i64]) -> bool {
        let mut cells: Vec<String> = stages.iter().take(GROUP_STAGES).map(i64::to_string).collect();

        cells.push(TERMINATOR.to_string());

        self.rows[STAGE_BLOCK].cells = cells;

        self.stage(STAGE_BLOCK)
    }

    pub fn write_raw(&mut self, block: usize, typed: &str) -> bool {
        let parsed: Option<Vec<String>> = typed
            .split(DELIMITER)
            .map(str::trim)
            .filter(|cell| !cell.is_empty())
            .map(|cell| cell.parse::<i64>().ok().map(|number| number.to_string()))
            .collect();

        let Some(cells) = parsed else {
            return false;
        };

        self.rows[block].cells = cells;

        self.stage(block)
    }

    pub fn restore(&mut self, vfs: &Vfs) -> bool {
        let Ok(bytes) = vfs.read(&self.plan.game) else {
            warn!(path = %self.plan.game.display(), "Treasure editor could not read the vanilla file");

            return false;
        };

        let vanilla: Vec<String> = common::scrub(&bytes).lines().map(str::to_owned).collect();

        for block in 0..BLOCKS {
            let at = line_of(block, self.plan.group);

            if let (Some(original), Some(slot)) = (vanilla.get(at), self.lines.get_mut(at)) {
                original.clone_into(slot);
            }
        }

        self.index();

        self.persist(vfs)
    }

    pub fn destination(&self, vfs: &Vfs) -> Option<(PathBuf, Stamp)> {
        if self.read_from != self.plan.game {
            return Some((self.read_from.clone(), self.stamp));
        }

        let path = mods::ensure_as(vfs, &self.plan.target_mod, &self.plan.game, &self.plan.file)
            .inspect_err(|err| warn!(source = %self.plan.game.display(), "Treasure editor could not stage the file: {}", err))
            .ok()?;

        if let Err(err) = vfs.publish(&self.plan.target_mod, &path) {
            warn!(path = %path.display(), "Treasure editor staged a file the index would not take: {}", err);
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
                warn!(path = %path.display(), "Treasure editor could not write the file: {}", err);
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

    let ours = reader.text(vfs, &held).and_then(|body| entry(&body, plan.group));
    let theirs = reader.text(vfs, &plan.game).and_then(|body| entry(&body, plan.group));

    Mark::of(ours, theirs)
}

pub fn reset(plan: Plan, vfs: &Vfs) -> bool {
    Draft::load(plan, vfs).is_some_and(|mut draft| draft.restore(vfs))
}

pub fn planned(sources: &Sources<'_>, pick: &Pick, target: &str, values: EditorMode) -> Option<Plan> {
    let group = pick.line?;
    let game = sources.vault.vfs.pristine(pick.file.as_str())?;
    let slot = ARCS.iter().map(|(slot, _)| *slot).find(|slot| data_file(*slot).as_deref() == Some(pick.file.as_str()))?;
    let catalog = sources.vault.vds.treasures.catalog(&sources.vault.vfs);
    let items = (0..STAGES).map(|stage| i32::try_from(stage).ok().and_then(|stage| catalog.item(slot, stage)).unwrap_or_default().to_owned()).collect();

    Some(plan(Seed { label: pick.label.clone(), file: pick.file.clone(), game, target_mod: target.to_owned(), values, group, items }))
}

const COUNT: u32 = 0;
const LISTED: u32 = 1;
const IMAGE: u32 = 2;
const VALUE: u32 = 3;
const EFFECT: u32 = 4;
const CHAPTER: u32 = 5;
const RAW: u32 = 16;

impl Panel for Draft {
    fn view(&self) -> View {
        let plan = &self.plan;
        let line = |label: &str, control: Node| Node::row(vec![Node::label(label).tag("fill"), control.tag("control")]);
        let listing = match (self.present, plan.values) {
            (false, _) => Node::missing(MISSING_LABEL),
            (true, EditorMode::Raw) => Node::column(
                RAW_LABELS
                    .iter()
                    .enumerate()
                    .map(|(block, label)| line(label, Node::input(RAW + block as u32, self.rows[block].cells.iter().map(|cell| cell.trim()).collect::<Vec<_>>().join(LIST_JOINT))))
                    .collect(),
            ),
            (true, EditorMode::Resolved) => {
                let stages = self.stages();
                let listed: Vec<String> = stages.iter().map(i64::to_string).collect();
                let named: Vec<&str> = stages.iter().filter_map(|stage| plan.item(*stage)).collect();
                let current = i32::try_from(self.rows[EFFECT_BLOCK].number(EFFECT_CELL)).unwrap_or(i32::MIN);
                let blank = effect_name(TreasureEffect::from(current)).map_or_else(|| current.to_string(), str::to_owned);
                let only = self.rows[EFFECT_BLOCK].number(CHAPTER_CELL) != 0;
                let note = self.rows[EFFECT_BLOCK].note();
                let effect = Node::pick(EFFECT, EFFECTS.iter().map(|(_, label)| (*label).to_owned()).collect(), EFFECTS.iter().position(|(raw, _)| *raw == current)).blanked(blank);

                Node::column(vec![
                    Node::card(vec![
                        line(COUNT_LABEL, Node::input(COUNT, self.rows[COUNT_BLOCK].number(0).to_string())),
                        Node::column(vec![Node::label(STAGES_LABEL), Node::input(LISTED, listed.join(LIST_JOINT)), Node::remark(named.join(LIST_JOINT))]).tag("tight"),
                        line(IMAGE_LABEL, Node::input(IMAGE, self.rows[IMAGE_BLOCK].number(0).to_string())),
                    ]),
                    Node::card(vec![
                        line(EFFECT_LABEL, effect),
                        line(VALUE_LABEL, Node::input(VALUE, self.rows[EFFECT_BLOCK].number(VALUE_CELL).to_string())),
                        Node::switch(CHAPTER, only, CHAPTER_LABEL),
                        Node::remark(if note.is_empty() { NOTE_LABEL.to_owned() } else { format!("{NOTE_LABEL}: {note}") }),
                    ]),
                ])
            }
        };

        View::framed(plan.label.clone(), "treasure", self.failed, listing)
    }

    fn act(&mut self, vfs: &Vfs, action: Action) {
        let number = |typed: &str| {
            let body = typed.strip_prefix('-').unwrap_or(typed);

            (!typed.is_empty() && body.chars().all(|glyph| glyph.is_ascii_digit())).then(|| typed.parse::<i64>().ok()).flatten()
        };
        let changed = match action {
            Action::Typed(COUNT, typed) => number(&typed).is_some_and(|value| self.write(COUNT_BLOCK, 0, value.max(0).to_string())),
            Action::Typed(IMAGE, typed) => number(&typed).is_some_and(|value| self.write(IMAGE_BLOCK, 0, value.to_string())),
            Action::Typed(VALUE, typed) => number(&typed).is_some_and(|value| self.write(EFFECT_BLOCK, VALUE_CELL, value.to_string())),
            Action::Typed(LISTED, typed) => {
                let parsed: Option<Vec<i64>> =
                    typed.split(DELIMITER).map(str::trim).filter(|cell| !cell.is_empty()).map(|cell| cell.parse::<i64>().ok().filter(|stage| *stage >= 0)).collect();

                parsed.is_some_and(|stages| self.write_stages(&stages))
            }
            Action::Typed(id, typed) if id >= RAW => self.write_raw((id - RAW) as usize, &typed),
            Action::Picked(EFFECT, at) => EFFECTS.get(at).is_some_and(|(raw, _)| self.write(EFFECT_BLOCK, EFFECT_CELL, raw.to_string())),
            Action::Toggled(CHAPTER) => {
                let only = self.rows[EFFECT_BLOCK].number(CHAPTER_CELL) != 0;

                self.write(EFFECT_BLOCK, CHAPTER_CELL, i32::from(!only).to_string())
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
    use super::Line;

    #[test]
    fn a_line_keeps_its_spacing_and_note_when_a_cell_changes() {
        let mut line = Line::split("100,3,0,        //0: a note");

        assert_eq!(line.render(), "100,3,0,        //0: a note");
        assert_eq!(line.note(), "0: a note");

        line.set(0, "250".to_owned());
        assert_eq!(line.render(), "250,3,0,        //0: a note");
    }
}
