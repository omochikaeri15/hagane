use std::path::{Path, PathBuf};

use tracing::warn;

use crate::common::files::saving::Stamp;
use crate::domains::mods;
use crate::systems::animation::authoring::{Imgcut, CUT_FIELDS, CUT_NAME_FIELD};
use crate::Vfs;

use super::panel::{Action, Node, Paint, Panel, View};
use super::{Mark, Pick, Reader, Sources};

pub const NOTE: &str = "Each cut is a rectangle of the sheet, and models use cuts by their number\nRemoving a cut renumbers every cut after it";
pub const ADD_LABEL: &str = "Add Cut";
pub const INDEX_LABEL: &str = "#";

pub(super) const TITLE: &str = "Sprite Cuts";

#[derive(Clone, PartialEq)]
pub struct Plan {
    pub label: String,
    pub file: String,
    pub game: PathBuf,
    pub target_mod: String,
}

pub fn plan(label: String, file: String, game: PathBuf, target_mod: String) -> Plan {
    Plan { label, file, game, target_mod }
}

impl Plan {
    pub fn held(&self, vfs: &Vfs) -> Option<PathBuf> {
        mods::find(vfs, &self.target_mod, Path::new(&self.file))
    }

    pub fn source(&self, vfs: &Vfs) -> PathBuf {
        self.held(vfs).unwrap_or_else(|| self.game.clone())
    }
}

pub fn numeric(typed: &str) -> bool {
    let digits = typed.strip_prefix('-').unwrap_or(typed);

    !digits.is_empty() && digits.chars().all(|glyph| glyph.is_ascii_digit())
}

pub struct Draft {
    pub plan: Plan,
    pub read_from: PathBuf,
    pub stamp: Stamp,
    pub doc: Imgcut,
    pub failed: bool,
}

impl Draft {
    pub fn load(plan: Plan, vfs: &Vfs) -> Option<Draft> {
        let read_from = plan.source(vfs);

        let bytes = vfs.read(&read_from)
            .inspect_err(|err| warn!(path = %read_from.display(), "Cut editor could not read the file: {}", err))
            .ok()?;

        let stamp = vfs.stamp(&read_from)?;
        let doc = Imgcut::parse(&bytes)
            .inspect_err(|err| warn!(path = %read_from.display(), "Cut editor could not parse the file: {}", err))
            .ok()?;

        Some(Draft { plan, read_from, stamp, doc, failed: false })
    }

    pub fn write(&mut self, at: usize, cell: usize, typed: &str) -> bool {
        if cell == CUT_NAME_FIELD {
            return self.doc.set_name(at, typed);
        }

        typed.parse::<i32>().is_ok_and(|value| self.doc.set_field(at, cell, value))
    }

    pub fn restore(&mut self, vfs: &Vfs) -> bool {
        let parsed = vfs.read(&self.plan.game)
            .inspect_err(|err| warn!(path = %self.plan.game.display(), "Cut editor could not read the vanilla file: {}", err))
            .ok()
            .and_then(|bytes| Imgcut::parse(&bytes).ok());

        let Some(doc) = parsed else {
            return false;
        };

        self.doc = doc;

        self.persist(vfs)
    }

    pub fn destination(&self, vfs: &Vfs) -> Option<(PathBuf, Stamp)> {
        if self.read_from != self.plan.game {
            return Some((self.read_from.clone(), self.stamp));
        }

        let path = mods::ensure_as(vfs, &self.plan.target_mod, &self.plan.game, &self.plan.file)
            .inspect_err(|err| warn!(source = %self.plan.game.display(), "Cut editor could not stage the file: {}", err))
            .ok()?;

        if let Err(err) = vfs.publish(&self.plan.target_mod, &path) {
            warn!(path = %path.display(), "Cut editor staged a file the index would not take: {}", err);
        }

        vfs.stamp(&path).map(|stamp| (path, stamp))
    }

    pub fn persist(&mut self, vfs: &Vfs) -> bool {
        let Some((path, stamp)) = self.destination(vfs) else {
            self.failed = true;

            return false;
        };

        match vfs.save(&path, &self.doc.write(), stamp) {
            Ok(fresh) => {
                self.read_from = path;
                self.stamp = fresh;
                self.failed = false;

                true
            }
            Err(err) => {
                warn!(path = %path.display(), "Cut editor could not write the file: {}", err);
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

pub fn planned(sources: &Sources<'_>, pick: &Pick, target: &str) -> Option<Plan> {
    let game = sources.vault.vfs.pristine(pick.file.as_str())?;

    Some(plan(pick.label.clone(), pick.file.clone(), game, target.to_owned()))
}

const ADD: u32 = u32::MAX;

impl Panel for Draft {
    fn view(&self) -> View {
        let width = CUT_FIELDS.len();
        let count = self.doc.count();
        let seat = |cell: usize| if cell == CUT_NAME_FIELD { "fill" } else { "number" };
        let mut head = vec![Node::label(INDEX_LABEL).tag("index")];

        head.extend(CUT_FIELDS.iter().enumerate().map(|(cell, label)| Node::label(*label).tag(seat(cell))));
        head.push(Node::space().tag("gone"));

        let mut rows = vec![Node::row(head)];

        rows.extend((0..count).map(|at| {
            let mut line = vec![Node::label(at.to_string()).tag("index")];

            line.extend((0..width).map(|cell| {
                let current = match cell == CUT_NAME_FIELD {
                    true => self.doc.name(at).unwrap_or_default().to_owned(),
                    false => self.doc.field(at, cell).map_or_else(String::new, |value| value.to_string()),
                };

                Node::input((at * width + cell) as u32, current).tag(seat(cell))
            }));
            line.push(Node::remove(at as u32).live(count > 1).tag("gone"));

            Node::row(line)
        }));
        rows.push(Node::button(ADD, ADD_LABEL, Paint::Primary));
        rows.push(Node::remark(NOTE));

        View::framed(self.plan.label.clone(), "cuts", self.failed, Node::column(rows).tag("snug"))
    }

    fn act(&mut self, vfs: &Vfs, action: Action) {
        let width = CUT_FIELDS.len();
        let changed = match action {
            Action::Typed(id, typed) => {
                let (at, cell) = (id as usize / width, id as usize % width);

                (cell == CUT_NAME_FIELD || numeric(&typed)) && self.write(at, cell, &typed)
            }
            Action::Pressed(ADD) => {
                self.doc.add_cut();

                true
            }
            Action::Pressed(at) => self.doc.remove_cut(at as usize).is_some(),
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
    use super::numeric;

    #[test]
    fn a_coordinate_takes_whole_numbers_only() {
        assert!(numeric("12") && numeric("-3"));
        assert!(!numeric("") && !numeric("-") && !numeric("1.5") && !numeric("a"));
    }
}
