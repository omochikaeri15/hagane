use std::path::{Path, PathBuf};

use codex::common;
use tracing::warn;

use crate::common::files::saving::Stamp;
use crate::domains::mods;
use crate::domains::settings::EditorMode;
use crate::Vfs;

use super::panel::{Action, Node, Paint, Panel, Tone, View};
use super::{Mark, Pick, Reader, Sources};

pub const MISSING_LABEL: &str = "This item is no longer in the file";
pub const TEXT_HEADING: &str = "Text Keys";
pub const GROWTH_HEADING: &str = "Grows Into";
pub const SEED_LABEL: &str = "Seed";
pub const GROUP_LABEL: &str = "Group";
pub const SORT_LABEL: &str = "Sort Order";
pub const REQUIRE_LABEL: &str = "Seeds Needed";
pub const GUIDE_LABEL: &str = "Guide Text";
pub const GROWTH_LABEL: &str = "Growth Text";
pub const WEIGHT_LABEL: &str = "Weight";
pub const GROWTH_NOTE: &str = "A seed grows into one of these items, picked by weight\nSeeds Needed is how many it takes (-1 means it can't be grown)";
pub const EMPTY_GROWTH: &str = "Grows into nothing";
pub const ADD_LABEL: &str = "Add";
pub const ADD_HINT: &str = "Item ID";
pub const COLUMN_LABEL: &str = "Column";
pub const UNKNOWN_ITEM: &str = "Item";
pub const DEFAULT_WEIGHT: u32 = 1;
pub const KEY: usize = 0;
pub const SEED: usize = 1;
pub const GROUP: usize = 2;
pub const SORT: usize = 3;
pub const REQUIRE: usize = 4;
pub const GUIDE: usize = 5;
pub const GROWTH_TEXT: usize = 6;
pub const GROWTH: usize = 7;

pub(super) const TABLE: &str = "Matatabi.tsv";

pub(super) const TITLE: &str = "Catfruit";

pub(super) const FOLDER: &str = "Catfruit";

pub fn keyed(line: &str) -> Option<u32> {
    line.split(DELIMITER).next()?.trim().parse().ok()
}

pub const DELIMITER: char = '\t';

#[derive(Clone, PartialEq)]
pub struct Plan {
    pub label: String,
    pub file: String,
    pub game: PathBuf,
    pub target_mod: String,
    pub values: EditorMode,
    pub key: u32,
    pub items: Vec<(u32, String)>,
}

pub struct Seed {
    pub label: String,
    pub file: String,
    pub game: PathBuf,
    pub target_mod: String,
    pub values: EditorMode,
    pub key: u32,
    pub items: Vec<(u32, String)>,
}

pub fn plan(seed: Seed) -> Plan {
    let Seed { label, file, game, target_mod, values, key, mut items } = seed;

    items.sort_unstable_by_key(|(id, _)| *id);

    Plan { label, file, game, target_mod, values, key, items }
}

impl Plan {
    pub fn held(&self, vfs: &Vfs) -> Option<PathBuf> {
        mods::find(vfs, &self.target_mod, Path::new(&self.file))
    }

    pub fn source(&self, vfs: &Vfs) -> PathBuf {
        self.held(vfs).unwrap_or_else(|| self.game.clone())
    }

    pub fn known(&self, id: u32) -> Option<&str> {
        self.items.binary_search_by_key(&id, |(held, _)| *held).ok().and_then(|at| self.items.get(at)).map(|(_, name)| name.as_str())
    }

    pub fn name(&self, id: u32) -> String {
        self.known(id).map_or_else(|| format!("{UNKNOWN_ITEM} {id}"), |name| format!("{name} ({id})"))
    }
}

pub fn entry(body: &str, key: u32) -> Option<String> {
    body.lines().find(|line| keyed(line) == Some(key)).map(str::to_owned)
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
    pub header: Vec<String>,
    pub row: Option<usize>,
    pub cells: Vec<String>,
    pub failed: bool,
}

impl Draft {
    pub fn load(plan: Plan, vfs: &Vfs) -> Option<Draft> {
        let read_from = plan.source(vfs);

        let bytes = vfs.read(&read_from)
            .inspect_err(|err| warn!(path = %read_from.display(), "Catfruit editor could not read the file: {}", err))
            .ok()?;

        let stamp = vfs.stamp(&read_from)?;
        let lines: Vec<String> = common::scrub(&bytes).lines().map(str::to_owned).collect();
        let header = lines.first().filter(|line| keyed(line).is_none()).map_or_else(Vec::new, |line| line.split(DELIMITER).map(str::to_owned).collect());

        let mut draft = Draft { plan, read_from, stamp, lines, header, row: None, cells: Vec::new(), failed: false };

        draft.index();

        Some(draft)
    }

    pub fn index(&mut self) {
        self.row = self.lines.iter().position(|line| keyed(line) == Some(self.plan.key));
        self.cells = self.row.and_then(|at| self.lines.get(at)).map_or_else(Vec::new, |line| line.split(DELIMITER).map(str::to_owned).collect());
    }

    pub fn cell(&self, at: usize) -> &str {
        self.cells.get(at).map_or("", String::as_str)
    }

    pub fn growth(&self) -> Vec<(u32, u32)> {
        self.cells.get(GROWTH..).unwrap_or_default().chunks(2).filter_map(|pair| Some((pair.first()?.trim().parse().ok()?, pair.get(1)?.trim().parse().ok()?))).collect()
    }

    pub fn stage(&mut self) -> bool {
        let Some(at) = self.row else {
            return false;
        };

        let line = self.cells.join(&DELIMITER.to_string());

        let Some(slot) = self.lines.get_mut(at) else {
            return false;
        };

        if *slot == line {
            return false;
        }

        *slot = line;

        true
    }

    pub fn write(&mut self, at: usize, value: &str) -> bool {
        if self.row.is_none() || at == KEY || value.contains(DELIMITER) {
            return false;
        }

        while self.cells.len() <= at {
            self.cells.push(String::new());
        }

        if let Some(cell) = self.cells.get_mut(at) {
            value.clone_into(cell);
        }

        self.stage()
    }

    pub fn set_growth(&mut self, growth: &[(u32, u32)]) -> bool {
        if self.row.is_none() {
            return false;
        }

        while self.cells.len() < GROWTH {
            self.cells.push(String::new());
        }

        self.cells.truncate(GROWTH);
        self.cells.extend(growth.iter().flat_map(|(weight, item)| [weight.to_string(), item.to_string()]));

        self.stage()
    }

    pub fn restore(&mut self, vfs: &Vfs) -> bool {
        let Ok(bytes) = vfs.read(&self.plan.game) else {
            warn!(path = %self.plan.game.display(), "Catfruit editor could not read the vanilla file");

            return false;
        };

        let Some(original) = entry(&common::scrub(&bytes), self.plan.key) else {
            warn!(path = %self.plan.game.display(), "Catfruit editor found no vanilla copy of this item");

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
            .inspect_err(|err| warn!(source = %self.plan.game.display(), "Catfruit editor could not stage the file: {}", err))
            .ok()?;

        if let Err(err) = vfs.publish(&self.plan.target_mod, &path) {
            warn!(path = %path.display(), "Catfruit editor staged a file the index would not take: {}", err);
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
                warn!(path = %path.display(), "Catfruit editor could not write the file: {}", err);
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
    let mut ids: Vec<u32> = vault.vds.items.catalog(&vault.vfs).iter().filter_map(|row| u32::try_from(row.stage_drop_item_id).ok()).collect();

    ids.sort_unstable();
    ids.dedup();

    let items = ids.into_iter().filter_map(|id| Some((id, vault.vds.items.name(&vault.vfs, id)?))).collect();

    Some(plan(Seed { label: pick.label.clone(), file: pick.file.clone(), game, target_mod: target.to_owned(), values, key, items }))
}

pub struct Bench {
    draft: Draft,
    adding: String,
}

pub fn panel(plan: Plan, vfs: &Vfs) -> Option<Box<dyn Panel>> {
    Draft::load(plan, vfs).map(|draft| Box::new(Bench { draft, adding: String::new() }) as Box<dyn Panel>)
}

const WEIGHT: u32 = 1 << 16;
const ADDING: u32 = u32::MAX - 1;
const ADD: u32 = u32::MAX;

impl Bench {
    fn adding(&self) -> Option<u32> {
        let id = self.adding.parse::<u32>().ok()?;

        (self.draft.plan.known(id).is_some() && !self.draft.growth().iter().any(|(_, item)| *item == id)).then_some(id)
    }

    fn seeded(&self) -> bool {
        self.draft.cell(SEED).trim() != "0" && !self.draft.cell(SEED).trim().is_empty()
    }
}

impl Panel for Bench {
    fn view(&self) -> View {
        let draft = &self.draft;
        let plan = &draft.plan;
        let line = |label: String, control: Node| Node::row(vec![Node::label(label).tag("fill"), control]);
        let listing = match (draft.row.is_some(), plan.values) {
            (false, _) => Node::missing(MISSING_LABEL),
            (true, EditorMode::Raw) => Node::column(
                (0..draft.cells.len().max(GROWTH))
                    .map(|at| {
                        let label = draft.header.get(at).filter(|name| !name.is_empty()).cloned().unwrap_or_else(|| format!("{COLUMN_LABEL} {}", at + 1));
                        let control = match at {
                            KEY => Node::text(draft.cell(KEY)),
                            _ => Node::input(at as u32, draft.cell(at)),
                        };

                        line(label, control.tag("wide"))
                    })
                    .collect(),
            ),
            (true, EditorMode::Resolved) => {
                let number = |at: usize| Node::input(at as u32, draft.cell(at)).tag("number");
                let item = Node::card(vec![
                    Node::heading(plan.name(plan.key)),
                    line(SEED_LABEL.to_owned(), Node::switch(SEED as u32, self.seeded(), "")),
                    line(GROUP_LABEL.to_owned(), number(GROUP)),
                    line(SORT_LABEL.to_owned(), number(SORT)),
                    line(REQUIRE_LABEL.to_owned(), number(REQUIRE)),
                ]);
                let texts = Node::card(vec![
                    Node::heading(TEXT_HEADING),
                    line(GUIDE_LABEL.to_owned(), Node::input(GUIDE as u32, draft.cell(GUIDE)).tag("wide")),
                    line(GROWTH_LABEL.to_owned(), Node::input(GROWTH_TEXT as u32, draft.cell(GROWTH_TEXT)).tag("wide")),
                ]);
                let growth = draft.growth();
                let mut outcomes: Vec<Node> = growth
                    .iter()
                    .enumerate()
                    .map(|(at, (weight, target))| {
                        Node::row(vec![
                            Node::label(plan.name(*target)).tag("fill"),
                            Node::toned(WEIGHT_LABEL, Tone::Hint),
                            Node::input(WEIGHT | at as u32, weight.to_string()).tag("number"),
                            Node::remove(at as u32),
                        ])
                    })
                    .collect();

                if growth.is_empty() {
                    outcomes.push(Node::remark(EMPTY_GROWTH));
                }

                let grows = Node::card(vec![
                    Node::heading(GROWTH_HEADING),
                    Node::column(outcomes).tag("snug"),
                    Node::row(vec![Node::input(ADDING, self.adding.clone()).hinted(ADD_HINT).submits(ADD), Node::button(ADD, ADD_LABEL, Paint::Primary).live(self.adding().is_some())]),
                    Node::remark(self.adding().map_or_else(String::new, |id| plan.name(id))),
                    Node::remark(GROWTH_NOTE),
                ]);

                Node::column(vec![item, texts, grows])
            }
        };

        View::framed(plan.label.clone(), "catfruit", draft.failed, listing)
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
            Action::Typed(id, typed) if id & WEIGHT != 0 => {
                let mut growth = self.draft.growth();

                match (typed.parse::<u32>(), growth.get_mut((id & !WEIGHT) as usize)) {
                    (Ok(weight), Some(pair)) => {
                        pair.0 = weight;

                        self.draft.set_growth(&growth)
                    }
                    _ => false,
                }
            }
            Action::Typed(id, typed) => {
                let at = id as usize;

                (raw || matches!(at, GUIDE | GROWTH_TEXT) || numeric(&typed)) && self.draft.write(at, &typed)
            }
            Action::Toggled(id) if id as usize == SEED => {
                let next = if self.seeded() { "0" } else { "1" };

                self.draft.write(SEED, next)
            }
            Action::Pressed(ADD) => self.adding().is_some_and(|item| {
                let mut growth = self.draft.growth();

                growth.push((DEFAULT_WEIGHT, item));
                self.adding.clear();
                self.draft.set_growth(&growth)
            }),
            Action::Pressed(at) => {
                let mut growth = self.draft.growth();

                if (at as usize) < growth.len() {
                    growth.remove(at as usize);
                }

                self.draft.set_growth(&growth)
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
    fn a_catfruit_row_is_found_by_its_item_and_never_by_the_header() {
        let body = "gatyaID\tseed\tgroup\n30\t1\t0\t0\t5\tguide\ttext\t97\t35\t3\t40\n35\t0\t0\t100\t-1\tguide\n";

        assert_eq!(keyed("gatyaID\tseed"), None);
        assert_eq!(entry(body, 35).as_deref(), Some("35\t0\t0\t100\t-1\tguide"));
    }
}
