use std::path::{Path, PathBuf};

use codex::common;
use tracing::warn;

use crate::common::files::saving::Stamp;
use crate::domains::mods;
use crate::domains::settings::EditorMode;
use crate::Vfs;

use super::panel::{Action, Node, Paint, Panel, View};
use super::{item_label, Mark, Pick, Reader, Sources};

pub const MISSING_LABEL: &str = "This rank is no longer in the file";
pub const RAW_LABEL: &str = "Cells";
pub const RAW_NOTE: &str = "The rank, then item and quantity pairs, ended by -1";
pub const EMPTY_LABEL: &str = "This rank gives nothing";
pub const ADD_LABEL: &str = "Add Reward";
pub const QUANTITY_LABEL: &str = "Qty";
pub const FULL_NOTE: &str = "A rank can hold up to 10 rewards";
pub const LIST_JOINT: &str = ", ";
pub const MAX_REWARDS: usize = 10;
pub const NEW_ITEM: i64 = 0;
pub const NEW_QUANTITY: i64 = 1;
const ADD: u32 = u32::MAX;

pub(super) const TABLE: &str = "rankGift.csv";

pub(super) const TITLE: &str = "Rank Reward";

pub(super) const FOLDER: &str = "Rank Rewards";

pub(super) const NOUN: &str = "Rank";

pub fn rewards(line: &str) -> Vec<(i64, i64)> {
    let cells: Vec<i64> = line
        .split(DELIMITER)
        .skip(1)
        .map(|cell| cell.trim().parse::<i64>().unwrap_or(0))
        .take_while(|cell| *cell != TERMINATOR)
        .collect();

    cells.as_chunks::<2>().0.iter().map(|[item, quantity]| (*item, *quantity)).collect()
}

pub const DELIMITER: char = ',';

pub const TERMINATOR: i64 = -1;

#[derive(Clone, PartialEq)]
pub struct Plan {
    pub label: String,
    pub file: String,
    pub game: PathBuf,
    pub target_mod: String,
    pub values: EditorMode,
    pub rank: u32,
    pub items: Vec<(i64, String)>,
}

pub struct Seed {
    pub label: String,
    pub file: String,
    pub game: PathBuf,
    pub target_mod: String,
    pub values: EditorMode,
    pub rank: u32,
    pub items: Vec<(i64, String)>,
}

pub fn plan(seed: Seed) -> Plan {
    let Seed { label, file, game, target_mod, values, rank, items } = seed;

    Plan { label, file, game, target_mod, values, rank, items }
}

impl Plan {
    pub fn held(&self, vfs: &Vfs) -> Option<PathBuf> {
        mods::find(vfs, &self.target_mod, Path::new(&self.file))
    }

    pub fn source(&self, vfs: &Vfs) -> PathBuf {
        self.held(vfs).unwrap_or_else(|| self.game.clone())
    }
}

pub fn keyed(line: &str) -> Option<u32> {
    line.split(DELIMITER).next()?.trim().parse().ok()
}

pub fn entry(body: &str, rank: u32) -> Option<String> {
    body.lines().find(|line| keyed(line) == Some(rank)).map(str::to_owned)
}

pub fn render(rank: u32, rewards: &[(i64, i64)]) -> String {
    let mut cells = vec![rank.to_string()];

    for (item, quantity) in rewards.iter().take(MAX_REWARDS) {
        cells.push(item.to_string());
        cells.push(quantity.to_string());
    }

    cells.push(TERMINATOR.to_string());

    cells.join(&DELIMITER.to_string())
}

pub struct Draft {
    pub plan: Plan,
    pub read_from: PathBuf,
    pub stamp: Stamp,
    pub lines: Vec<String>,
    pub row: Option<usize>,
    pub failed: bool,
}

impl Draft {
    pub fn load(plan: Plan, vfs: &Vfs) -> Option<Draft> {
        let read_from = plan.source(vfs);

        let bytes = vfs.read(&read_from)
            .inspect_err(|err| warn!(path = %read_from.display(), "Rank reward editor could not read the file: {}", err))
            .ok()?;

        let stamp = vfs.stamp(&read_from)?;
        let lines: Vec<String> = common::scrub(&bytes).lines().map(str::to_owned).collect();
        let row = lines.iter().position(|line| keyed(line) == Some(plan.rank));

        Some(Draft { plan, read_from, stamp, lines, row, failed: false })
    }

    pub fn line(&self) -> &str {
        self.row.and_then(|at| self.lines.get(at)).map_or("", String::as_str)
    }

    pub fn rewards(&self) -> Vec<(i64, i64)> {
        rewards(self.line())
    }

    pub fn put(&mut self, line: String) -> bool {
        let Some(slot) = self.row.and_then(|at| self.lines.get_mut(at)) else {
            return false;
        };

        if *slot == line {
            return false;
        }

        *slot = line;

        true
    }

    pub fn set_rewards(&mut self, rewards: &[(i64, i64)]) -> bool {
        let line = render(self.plan.rank, rewards);

        self.put(line)
    }

    pub fn set_raw(&mut self, typed: &str) -> bool {
        let parsed: Option<Vec<i64>> = typed.split(DELIMITER).map(str::trim).filter(|cell| !cell.is_empty()).map(|cell| cell.parse().ok()).collect();

        let Some(cells) = parsed.filter(|cells| cells.first() == Some(&i64::from(self.plan.rank))) else {
            return false;
        };

        let line: Vec<String> = cells.iter().map(i64::to_string).collect();

        self.put(line.join(&DELIMITER.to_string()))
    }

    pub fn restore(&mut self, vfs: &Vfs) -> bool {
        let Ok(bytes) = vfs.read(&self.plan.game) else {
            warn!(path = %self.plan.game.display(), "Rank reward editor could not read the vanilla file");

            return false;
        };

        let Some(original) = entry(&common::scrub(&bytes), self.plan.rank) else {
            warn!(path = %self.plan.game.display(), "Rank reward editor found no vanilla copy of this rank");

            return false;
        };

        self.put(original);

        self.persist(vfs)
    }

    pub fn destination(&self, vfs: &Vfs) -> Option<(PathBuf, Stamp)> {
        if self.read_from != self.plan.game {
            return Some((self.read_from.clone(), self.stamp));
        }

        let path = mods::ensure_as(vfs, &self.plan.target_mod, &self.plan.game, &self.plan.file)
            .inspect_err(|err| warn!(source = %self.plan.game.display(), "Rank reward editor could not stage the file: {}", err))
            .ok()?;

        if let Err(err) = vfs.publish(&self.plan.target_mod, &path) {
            warn!(path = %path.display(), "Rank reward editor staged a file the index would not take: {}", err);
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
                warn!(path = %path.display(), "Rank reward editor could not write the file: {}", err);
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

    let ours = reader.text(vfs, &held).and_then(|body| entry(&body, plan.rank));
    let theirs = reader.text(vfs, &plan.game).and_then(|body| entry(&body, plan.rank));

    Mark::of(ours, theirs)
}

pub fn reset(plan: Plan, vfs: &Vfs) -> bool {
    Draft::load(plan, vfs).is_some_and(|mut draft| draft.restore(vfs))
}

pub fn planned(sources: &Sources<'_>, pick: &Pick, target: &str, values: EditorMode) -> Option<Plan> {
    let rank = pick.key?;
    let game = sources.vault.vfs.pristine(pick.file.as_str())?;
    let catalog = sources.vault.vds.items.catalog(&sources.vault.vfs);
    let mut ids: Vec<u32> = catalog.iter().filter_map(|row| u32::try_from(row.stage_drop_item_id).ok()).collect();

    ids.sort_unstable();
    ids.dedup();

    let items = ids.into_iter().map(|id| (i64::from(id), item_label(sources, id))).collect();

    Some(plan(Seed { label: pick.label.clone(), file: pick.file.clone(), game, target_mod: target.to_owned(), values, rank, items }))
}

impl Draft {
    fn choices(&self, item: i64) -> (Vec<i64>, Vec<String>) {
        let mut raws: Vec<i64> = self.plan.items.iter().map(|(raw, _)| *raw).collect();
        let mut labels: Vec<String> = self.plan.items.iter().map(|(_, label)| label.clone()).collect();

        if !raws.contains(&item) {
            raws.push(item);
            labels.push(item.to_string());
        }

        (raws, labels)
    }

    fn revised(&mut self, vfs: &Vfs, change: impl FnOnce(&mut Vec<(i64, i64)>) -> bool) {
        let mut held = self.rewards();

        if change(&mut held) && self.set_rewards(&held) {
            self.persist(vfs);
        }
    }
}

impl Panel for Draft {
    fn view(&self) -> View {
        let listing = match (self.row.is_some(), self.plan.values) {
            (false, _) => Node::missing(MISSING_LABEL),
            (true, EditorMode::Raw) => {
                let current: Vec<&str> = self.line().split(DELIMITER).map(str::trim).collect();

                Node::column(vec![Node::label(RAW_LABEL), Node::input(0, current.join(LIST_JOINT)), Node::remark(RAW_NOTE)]).tag("snug")
            }
            (true, EditorMode::Resolved) => {
                let held = self.rewards();
                let mut rows: Vec<Node> = held
                    .iter()
                    .enumerate()
                    .map(|(at, (item, quantity))| {
                        let (raws, labels) = self.choices(*item);
                        let slot = at as u32;

                        Node::row(vec![
                            Node::pick(slot * 2, labels, raws.iter().position(|raw| raw == item)).tag("fill"),
                            Node::label(QUANTITY_LABEL),
                            Node::input(slot * 2 + 1, quantity.to_string()).tag("quantity"),
                            Node::remove(slot),
                        ])
                    })
                    .collect();

                if held.is_empty() {
                    rows.push(Node::remark(EMPTY_LABEL));
                }

                let mut body = vec![Node::column(rows), Node::button(ADD, ADD_LABEL, Paint::Primary).live(held.len() < MAX_REWARDS).tag("fill")];

                if held.len() >= MAX_REWARDS {
                    body.push(Node::remark(FULL_NOTE));
                }

                Node::card(body)
            }
        };

        View::framed(self.plan.label.clone(), "gift", self.failed, listing)
    }

    fn act(&mut self, vfs: &Vfs, action: Action) {
        let raw = self.plan.values == EditorMode::Raw;

        match action {
            Action::Typed(_, typed) if raw => {
                if self.set_raw(&typed) {
                    self.persist(vfs);
                }
            }
            Action::Typed(id, typed) if id % 2 == 1 => {
                let Some(quantity) = typed.parse::<i64>().ok().filter(|quantity| *quantity >= 1 && typed.chars().all(|glyph| glyph.is_ascii_digit())) else {
                    return;
                };

                self.revised(vfs, |held| held.get_mut((id / 2) as usize).is_some_and(|reward| {
                    reward.1 = quantity;

                    true
                }));
            }
            Action::Picked(id, at) if id % 2 == 0 => {
                let slot = (id / 2) as usize;
                let Some(item) = self.rewards().get(slot).and_then(|(item, _)| self.choices(*item).0.get(at).copied()) else {
                    return;
                };

                self.revised(vfs, |held| held.get_mut(slot).is_some_and(|reward| {
                    reward.0 = item;

                    true
                }));
            }
            Action::Pressed(ADD) => self.revised(vfs, |held| {
                let room = held.len() < MAX_REWARDS;

                if room {
                    held.push((NEW_ITEM, NEW_QUANTITY));
                }

                room
            }),
            Action::Pressed(slot) => self.revised(vfs, |held| {
                let found = (slot as usize) < held.len();

                if found {
                    held.remove(slot as usize);
                }

                found
            }),
            _ => {}
        }
    }

    fn restore(&mut self, vfs: &Vfs) -> bool {
        Draft::restore(self, vfs)
    }
}

#[cfg(test)]
mod tests {
    use super::{render, rewards};

    #[test]
    fn a_rank_reads_its_pairs_up_to_the_terminator_and_writes_them_back() {
        assert_eq!(rewards("900,1200,5,-1"), vec![(1200, 5)]);
        assert_eq!(rewards("1000,21,1,22,3,-1,9"), vec![(21, 1), (22, 3)]);
        assert_eq!(render(900, &[(1200, 5)]), "900,1200,5,-1");
    }
}
