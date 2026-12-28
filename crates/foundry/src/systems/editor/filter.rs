use std::path::{Path, PathBuf};

use codex::common;
use tracing::warn;

use crate::common::files::saving::Stamp;
use crate::domains::mods;
use crate::domains::settings::EditorMode;
use crate::Vfs;

use super::panel::{Action, Node, Panel, View};
use super::{Mark, Pick, Reader, Sources};

pub const MISSING_LABEL: &str = "This tab is past the end of the file";
pub const RAW_LABEL: &str = "Combo Effect IDs";
pub const EMPTY_LABEL: &str = "This tab lists no combo effects";
pub const ADD_HINT: &str = "Add a combo effect";
pub const NOTE: &str = "The combo effects this tab of the combo list shows\nTab 0 is the tab that shows all of them";
pub const LIST_JOINT: &str = ", ";
pub const UNKNOWN_EFFECT: &str = "Effect";

pub(super) const TABLE: &str = "NyancomboFilter.tsv";

pub(super) const TITLE: &str = "Combo Filter Tab";

pub(super) const FOLDER: &str = "Combo Filter Tabs";

pub(super) const NOUN: &str = "Tab";

pub fn listed(line: &str) -> Vec<i64> {
    line.split(DELIMITER).filter_map(|cell| cell.trim().parse().ok()).collect()
}

pub const DELIMITER: char = '\t';

#[derive(Clone, PartialEq)]
pub struct Plan {
    pub label: String,
    pub file: String,
    pub game: PathBuf,
    pub target_mod: String,
    pub values: EditorMode,
    pub line: usize,
    pub effects: Vec<(i64, String)>,
}

pub struct Seed {
    pub label: String,
    pub file: String,
    pub game: PathBuf,
    pub target_mod: String,
    pub values: EditorMode,
    pub line: usize,
    pub effects: Vec<(i64, String)>,
}

pub fn plan(seed: Seed) -> Plan {
    let Seed { label, file, game, target_mod, values, line, effects } = seed;

    Plan { label, file, game, target_mod, values, line, effects }
}

impl Plan {
    pub fn held(&self, vfs: &Vfs) -> Option<PathBuf> {
        mods::find(vfs, &self.target_mod, Path::new(&self.file))
    }

    pub fn source(&self, vfs: &Vfs) -> PathBuf {
        self.held(vfs).unwrap_or_else(|| self.game.clone())
    }

    pub fn name(&self, effect: i64) -> String {
        self.effects.iter().find(|(id, _)| *id == effect).map_or_else(|| format!("{UNKNOWN_EFFECT} {effect}"), |(_, name)| name.clone())
    }
}

pub fn render(effects: &[i64]) -> String {
    let cells: Vec<String> = effects.iter().map(i64::to_string).collect();

    cells.join(&DELIMITER.to_string())
}

pub fn entry(body: &str, line: usize) -> Option<String> {
    body.lines().nth(line).map(str::to_owned)
}

pub struct Draft {
    pub plan: Plan,
    pub read_from: PathBuf,
    pub stamp: Stamp,
    pub lines: Vec<String>,
    pub failed: bool,
}

impl Draft {
    pub fn load(plan: Plan, vfs: &Vfs) -> Option<Draft> {
        let read_from = plan.source(vfs);

        let bytes = vfs.read(&read_from)
            .inspect_err(|err| warn!(path = %read_from.display(), "Combo filter editor could not read the file: {}", err))
            .ok()?;

        let stamp = vfs.stamp(&read_from)?;
        let lines: Vec<String> = common::scrub(&bytes).lines().map(str::to_owned).collect();

        Some(Draft { plan, read_from, stamp, lines, failed: false })
    }

    pub fn present(&self) -> bool {
        self.plan.line < self.lines.len()
    }

    pub fn effects(&self) -> Vec<i64> {
        self.lines.get(self.plan.line).map_or_else(Vec::new, |line| listed(line))
    }

    pub fn put(&mut self, effects: &[i64]) -> bool {
        let rendered = render(effects);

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
            warn!(path = %self.plan.game.display(), "Combo filter editor could not read the vanilla file");

            return false;
        };

        let Some(original) = entry(&common::scrub(&bytes), self.plan.line) else {
            warn!(path = %self.plan.game.display(), "Combo filter editor found no vanilla copy of this tab");

            return false;
        };

        if let Some(slot) = self.lines.get_mut(self.plan.line) {
            *slot = original;
        }

        self.persist(vfs)
    }

    pub fn destination(&self, vfs: &Vfs) -> Option<(PathBuf, Stamp)> {
        if self.read_from != self.plan.game {
            return Some((self.read_from.clone(), self.stamp));
        }

        let path = mods::ensure_as(vfs, &self.plan.target_mod, &self.plan.game, &self.plan.file)
            .inspect_err(|err| warn!(source = %self.plan.game.display(), "Combo filter editor could not stage the file: {}", err))
            .ok()?;

        if let Err(err) = vfs.publish(&self.plan.target_mod, &path) {
            warn!(path = %path.display(), "Combo filter editor staged a file the index would not take: {}", err);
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
                warn!(path = %path.display(), "Combo filter editor could not write the file: {}", err);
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
    let line = pick.line?;
    let vault = sources.vault;
    let game = vault.vfs.pristine(pick.file.as_str())?;

    let effects = vault
        .vds
        .cats
        .combo_effects(&vault.vfs)
        .iter()
        .enumerate()
        .filter_map(|(at, name)| {
            let name = name.as_deref()?.trim();

            (!name.is_empty()).then(|| (i64::try_from(at).unwrap_or(i64::MAX), name.to_owned()))
        })
        .collect();

    Some(plan(Seed { label: pick.label.clone(), file: pick.file.clone(), game, target_mod: target.to_owned(), values, line, effects }))
}

const ADDER: u32 = u32::MAX;

impl Draft {
    fn spare(&self) -> Vec<&(i64, String)> {
        let held = self.effects();

        self.plan.effects.iter().filter(|(id, _)| !held.contains(id)).collect()
    }
}

impl Panel for Draft {
    fn view(&self) -> View {
        let plan = &self.plan;
        let held = self.effects();
        let listing = match (self.present(), plan.values) {
            (false, _) => Node::missing(MISSING_LABEL),
            (true, EditorMode::Raw) => {
                let current: Vec<String> = held.iter().map(i64::to_string).collect();

                Node::column(vec![Node::label(RAW_LABEL), Node::input(0, current.join(LIST_JOINT))]).tag("snug")
            }
            (true, EditorMode::Resolved) => {
                let mut rows: Vec<Node> = held.iter().enumerate().map(|(at, effect)| Node::row(vec![Node::label(plan.name(*effect)).tag("fill"), Node::remove(at as u32)])).collect();

                if held.is_empty() {
                    rows.push(Node::remark(EMPTY_LABEL));
                }

                Node::card(vec![
                    Node::column(rows),
                    Node::pick(ADDER, self.spare().into_iter().map(|(_, label)| label.clone()).collect(), None).blanked(ADD_HINT).tag("fill"),
                    Node::remark(NOTE),
                ])
            }
        };

        View::framed(plan.label.clone(), "filter", self.failed, listing)
    }

    fn act(&mut self, vfs: &Vfs, action: Action) {
        let raw = self.plan.values == EditorMode::Raw;
        let changed = match action {
            Action::Typed(_, typed) if raw => {
                let parsed: Option<Vec<i64>> = typed.split(',').map(str::trim).filter(|cell| !cell.is_empty()).map(|cell| cell.parse().ok()).collect();

                parsed.is_some_and(|effects| self.put(&effects))
            }
            Action::Picked(ADDER, at) => self.spare().get(at).map(|(effect, _)| *effect).is_some_and(|effect| {
                let mut held = self.effects();

                held.push(effect);
                self.put(&held)
            }),
            Action::Pressed(at) => {
                let mut held = self.effects();

                if (at as usize) < held.len() {
                    held.remove(at as usize);
                }

                self.put(&held)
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
    use super::{listed, render};

    #[test]
    fn a_tab_round_trips_its_effect_ids() {
        assert_eq!(listed("3\t6\t7\t10"), vec![3, 6, 7, 10]);
        assert_eq!(render(&[3, 6, 7, 10]), "3\t6\t7\t10");
    }
}
