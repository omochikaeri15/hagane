use std::path::{Path, PathBuf};

use codex::common;
use tracing::warn;

use crate::common::files::saving::Stamp;
use crate::domains::mods;
use crate::domains::settings::EditorMode;
use crate::Vfs;

use super::panel::{Action, Guard, Node, Paint, Panel, View};
use super::{Mark, Pick, Reader, Sources};

pub const MISSING_LABEL: &str = "This event's row could not be read";
pub const EVENT_HEADING: &str = "Event";
pub const HEAD_LABELS: [&str; HEAD] = ["Event ID", "Title Image", "Text Red", "Text Green", "Text Blue", "Background Image", "Restarts Each Time"];
pub const DAY_LABEL: &str = "Stamp";
pub const ICON_LABEL: &str = "Shown Item ID";
pub const REWARD_LABELS: [&str; 3] = ["Category", "ID", "Amount"];
pub const ADD_REWARD: &str = "Add Reward";
pub const ADD_DAY: &str = "Add Stamp";
pub const NOTE: &str = "Each stamp shows one item and gives every reward listed under it\nA background of -1 uses none\nAn event that restarts begins from its first stamp every time it runs";
pub const DELIMITER: char = ',';
pub const HEAD: usize = 7;
pub const EVENT_ID: usize = 0;
pub const REPEATS: usize = 6;
pub const REWARD_CELLS: usize = 3;
pub const FRESH_REWARD: [&str; REWARD_CELLS] = ["0", "0", "1"];

pub(super) const TITLE: &str = "Login Event";

pub(super) const FOLDER: &str = "Login Events";

pub(super) const TABLE: &str = "DailyLoginEventData.csv";

#[derive(Clone, PartialEq)]
pub struct Plan {
    pub label: String,
    pub file: String,
    pub game: PathBuf,
    pub target_mod: String,
    pub values: EditorMode,
    pub line: usize,
}

pub fn plan(label: String, file: String, game: PathBuf, target_mod: String, values: EditorMode, line: usize) -> Plan {
    Plan { label, file, game, target_mod, values, line }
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

#[derive(Clone, PartialEq, Debug)]
pub struct Day {
    pub icon: String,
    pub rewards: Vec<[String; REWARD_CELLS]>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Event {
    pub head: Vec<String>,
    pub days: Vec<Day>,
    pub tail: Vec<String>,
}

impl Event {
    pub fn parse(line: &str) -> Option<Event> {
        let cells: Vec<&str> = line.split(DELIMITER).collect();

        if cells.len() < HEAD || cells.first().is_none_or(|cell| !numeric(cell.trim())) {
            return None;
        }

        let head = cells[..HEAD].iter().map(|cell| (*cell).to_owned()).collect();
        let mut days = Vec::new();
        let mut column = HEAD;

        while column + 1 < cells.len() {
            let Some(count) = cells[column].trim().parse::<usize>().ok().filter(|count| column + 2 + count * REWARD_CELLS <= cells.len()) else {
                break;
            };
            let rewards = (0..count)
                .map(|at| {
                    let base = column + 2 + at * REWARD_CELLS;

                    [cells[base].to_owned(), cells[base + 1].to_owned(), cells[base + 2].to_owned()]
                })
                .collect();

            days.push(Day { icon: cells[column + 1].to_owned(), rewards });
            column += 2 + count * REWARD_CELLS;
        }

        Some(Event { head, days, tail: cells[column..].iter().map(|cell| (*cell).to_owned()).collect() })
    }

    pub fn render(&self) -> String {
        let mut cells: Vec<String> = self.head.clone();

        for day in &self.days {
            cells.push(day.rewards.len().to_string());
            cells.push(day.icon.clone());
            cells.extend(day.rewards.iter().flatten().cloned());
        }

        cells.extend(self.tail.iter().cloned());
        cells.join(&DELIMITER.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    Head(usize),
    Icon(usize),
    Reward(usize, usize, usize),
}

pub struct Draft {
    pub plan: Plan,
    pub read_from: PathBuf,
    pub stamp: Stamp,
    pub lines: Vec<String>,
    pub event: Option<Event>,
    pub failed: bool,
}

impl Draft {
    pub fn load(plan: Plan, vfs: &Vfs) -> Option<Draft> {
        let read_from = plan.source(vfs);

        let bytes = vfs.read(&read_from)
            .inspect_err(|err| warn!(path = %read_from.display(), "Login event editor could not read the file: {}", err))
            .ok()?;

        let stamp = vfs.stamp(&read_from)?;
        let lines: Vec<String> = common::scrub(&bytes).lines().map(str::to_owned).collect();
        let event = lines.get(plan.line).and_then(|line| Event::parse(line));

        Some(Draft { plan, read_from, stamp, lines, event, failed: false })
    }

    pub fn slot(&mut self, cell: Spot) -> Option<&mut String> {
        let event = self.event.as_mut()?;

        match cell {
            Spot::Head(at) => event.head.get_mut(at).filter(|_| at != EVENT_ID),
            Spot::Icon(day) => event.days.get_mut(day).map(|held| &mut held.icon),
            Spot::Reward(day, reward, at) => event.days.get_mut(day)?.rewards.get_mut(reward)?.get_mut(at),
        }
    }

    pub fn write(&mut self, cell: Spot, typed: &str) -> bool {
        let Some(slot) = self.slot(cell) else {
            return false;
        };

        if slot.trim() == typed {
            return false;
        }

        *slot = typed.to_owned();

        true
    }

    pub fn restore(&mut self, vfs: &Vfs) -> bool {
        let Ok(bytes) = vfs.read(&self.plan.game) else {
            warn!(path = %self.plan.game.display(), "Login event editor could not read the vanilla file");

            return false;
        };

        self.lines = common::scrub(&bytes).lines().map(str::to_owned).collect();
        self.event = self.lines.get(self.plan.line).and_then(|line| Event::parse(line));

        self.persist(vfs)
    }

    pub fn destination(&self, vfs: &Vfs) -> Option<(PathBuf, Stamp)> {
        if self.read_from != self.plan.game {
            return Some((self.read_from.clone(), self.stamp));
        }

        let path = mods::ensure_as(vfs, &self.plan.target_mod, &self.plan.game, &self.plan.file)
            .inspect_err(|err| warn!(source = %self.plan.game.display(), "Login event editor could not stage the file: {}", err))
            .ok()?;

        if let Err(err) = vfs.publish(&self.plan.target_mod, &path) {
            warn!(path = %path.display(), "Login event editor staged a file the index would not take: {}", err);
        }

        vfs.stamp(&path).map(|stamp| (path, stamp))
    }

    pub fn persist(&mut self, vfs: &Vfs) -> bool {
        if let Some((event, slot)) = self.event.as_ref().zip(self.lines.get_mut(self.plan.line)) {
            *slot = event.render();
        }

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
                warn!(path = %path.display(), "Login event editor could not write the file: {}", err);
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

    let line = |text: Option<std::rc::Rc<str>>| text.and_then(|text| text.lines().nth(plan.line).map(str::to_owned));
    let ours = line(reader.text(vfs, &held));
    let theirs = line(reader.text(vfs, &plan.game));

    Mark::of(ours, theirs)
}

pub fn reset(plan: Plan, vfs: &Vfs) -> bool {
    Draft::load(plan, vfs).is_some_and(|mut draft| draft.restore(vfs))
}

pub fn planned(sources: &Sources<'_>, pick: &Pick, target: &str, values: EditorMode) -> Option<Plan> {
    let game = sources.vault.vfs.pristine(pick.file.as_str())?;

    Some(plan(pick.label.clone(), pick.file.clone(), game, target.to_owned(), values, pick.line?))
}

const KIND: u32 = 28;
const DAY: u32 = 10;
const REWARD: u32 = 2;
const ICON: u32 = 1 << 20;
const REWARDED: u32 = 1;
const ADD_REWARDED: u32 = 2;
const REMOVE_DAY: u32 = 3;
const ADD: u32 = u32::MAX;
const REMOVE_STAMP: &str = "Remove Stamp";

fn spot(id: u32) -> Spot {
    let low = id & ((1 << KIND) - 1);

    match (id >> KIND, low & ICON != 0) {
        (REWARDED, _) => Spot::Reward((low >> DAY) as usize, ((low >> REWARD) & 0xff) as usize, (low & 3) as usize),
        (_, true) => Spot::Icon((low & !ICON) as usize),
        (_, false) => Spot::Head(low as usize),
    }
}

impl Draft {
    fn reshape(&mut self, vfs: &Vfs, change: impl FnOnce(&mut Event) -> bool) {
        if self.event.as_mut().is_some_and(change) {
            self.persist(vfs);
        }
    }
}

impl Panel for Draft {
    fn view(&self) -> View {
        let Some(event) = &self.event else {
            return View::framed(self.plan.label.clone(), "logins", self.failed, Node::missing(MISSING_LABEL));
        };

        let raw = self.plan.values == EditorMode::Raw;
        let number = |id: u32, current: &str| Node::input(id, current.trim()).tag("number");
        let mut head = vec![Node::heading(EVENT_HEADING)];

        head.extend(HEAD_LABELS.iter().zip(&event.head).enumerate().map(|(at, (label, held))| {
            let field = match (at, raw) {
                (EVENT_ID, _) => Node::text(held.trim()),
                (REPEATS, false) => Node::switch(at as u32, held.trim() != "0", ""),
                _ => number(at as u32, held),
            };

            Node::row(vec![Node::label(*label).tag("name"), field])
        }));

        let mut cards = vec![Node::card(head).tag("snug")];

        for (day, held) in event.days.iter().enumerate() {
            let at = day as u32;
            let mut rows = vec![Node::heading(format!("{DAY_LABEL} {}", day + 1)), Node::row(vec![Node::label(ICON_LABEL).tag("name"), number(ICON | at, &held.icon)])];

            rows.extend(held.rewards.iter().enumerate().map(|(reward, cells)| {
                let base = (REWARDED << KIND) | (at << DAY) | ((reward as u32) << REWARD);
                let mut line: Vec<Node> = REWARD_LABELS.iter().zip(cells).enumerate().flat_map(|(cell, (label, value))| [Node::label(*label), number(base | cell as u32, value)]).collect();

                line.push(Node::remove(base));
                Node::row(line)
            }));
            rows.push(Node::row(vec![
                Node::button((ADD_REWARDED << KIND) | at, ADD_REWARD, Paint::Primary),
                Node::button((REMOVE_DAY << KIND) | at, REMOVE_STAMP, Paint::Danger).guarded(Guard::Short),
            ]));
            cards.push(Node::card(rows).tag("snug"));
        }

        cards.push(Node::button(ADD, ADD_DAY, Paint::Primary));
        cards.push(Node::remark(NOTE));

        View::framed(self.plan.label.clone(), "logins", self.failed, Node::column(cards))
    }

    fn act(&mut self, vfs: &Vfs, action: Action) {
        match action {
            Action::Typed(id, typed) => {
                if numeric(&typed) && self.write(spot(id), &typed) {
                    self.persist(vfs);
                }
            }
            Action::Toggled(id) if id as usize == REPEATS => {
                let on = self.event.as_ref().and_then(|event| event.head.get(REPEATS)).is_some_and(|held| held.trim() != "0");

                if self.write(Spot::Head(REPEATS), if on { "0" } else { "1" }) {
                    self.persist(vfs);
                }
            }
            Action::Pressed(ADD) => self.reshape(vfs, |event| {
                let icon = event.days.last().map_or_else(|| FRESH_REWARD[1].to_owned(), |day| day.icon.clone());

                event.days.push(Day { icon, rewards: vec![FRESH_REWARD.map(str::to_owned)] });

                true
            }),
            Action::Pressed(id) => {
                let low = id & ((1 << KIND) - 1);
                let (day, reward) = ((low >> DAY) as usize, ((low >> REWARD) & 0xff) as usize);

                match id >> KIND {
                    ADD_REWARDED => self.reshape(vfs, |event| {
                        event.days.get_mut(low as usize).is_some_and(|held| {
                            held.rewards.push(FRESH_REWARD.map(str::to_owned));

                            true
                        })
                    }),
                    REMOVE_DAY => self.reshape(vfs, |event| {
                        let found = (low as usize) < event.days.len();

                        if found {
                            event.days.remove(low as usize);
                        }

                        found
                    }),
                    REWARDED => self.reshape(vfs, |event| {
                        event.days.get_mut(day).filter(|held| reward < held.rewards.len()).is_some_and(|held| {
                            held.rewards.remove(reward);

                            true
                        })
                    }),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn restore(&mut self, vfs: &Vfs) -> bool {
        Draft::restore(self, vfs)
    }
}

#[cfg(test)]
mod tests {
    use super::Event;

    const ROW: &str = "35059,903,255,0,0,10,0,1,6,0,6,5000,2,967,3,20,1,1,753,1,1,2,0,2,1,";

    #[test]
    fn an_event_row_reads_its_stamps_and_writes_back_unchanged() {
        let event = Event::parse(ROW).unwrap();

        assert_eq!(event.days.len(), 3);
        assert_eq!(event.days[1].icon, "967");
        assert_eq!(event.days[1].rewards.len(), 2);
        assert_eq!(event.tail, [""]);
        assert_eq!(event.render(), ROW);
    }

    #[test]
    fn adding_a_reward_updates_the_count_the_game_reads() {
        let mut event = Event::parse("900,900,90,130,120,-1,0,1,6,0,6,5000").unwrap();

        event.days[0].rewards.push(["1".to_owned(), "278".to_owned(), "1".to_owned()]);
        assert_eq!(event.render(), "900,900,90,130,120,-1,0,2,6,0,6,5000,1,278,1");
    }

    #[test]
    fn a_broken_tail_is_kept_as_it_was() {
        let event = Event::parse("1,2,3,4,5,6,7,9,6,0,6").unwrap();

        assert!(event.days.is_empty());
        assert_eq!(event.render(), "1,2,3,4,5,6,7,9,6,0,6");
        assert!(Event::parse("//note").is_none());
    }
}
