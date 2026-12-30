use std::path::{Path, PathBuf};

use codex::chapter::stage::{Battleground, BattlegroundEntry};
use codex::combat::{Scale, Separator};
use codex::common::{self, Column, FromColumn};
use tracing::warn;

use crate::common::system::architecture;
use crate::common::files::saving::Stamp;
use crate::domains::mods;
use crate::domains::settings::EditorMode;
use crate::domains::stage::{GlobalMapId, GlobalStageId};
use crate::domains::utilities::{background, castle as bases};
use crate::Vfs;

use super::figures::resolved::{Face, Rule, Toggle};
use super::panel::{Action, Guard, Node, Paint, Panel, Scene, Tone, View, SYNC_LABEL};
use super::{Mark, Pick, Reader, Sources};

pub const SETTING_BAND: usize = 6;
pub const TITLE: &str = "Setup & Spawns";

pub const BUFFER_MARK: char = '!';
pub const ENEMY_CEILING: usize = 11;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Crowd {
    Roomy,
    Full,
    Crowded,
}
pub const COMMON_WIDTH: usize = 10;
pub const FIRST_ENEMY: i32 = 0;
pub const SEEDS: [(usize, i32); 7] = [
    (ENEMY_ID, FIRST_ENEMY),
    (AMOUNT, 1),
    (SPAWN_COLUMN, 2),
    (RESPAWN_MIN, 2),
    (RESPAWN_MAX, 2),
    (BASE_COLUMN, 100),
    (LAYER_MAX, 9),
];
pub const DOJO_FLOOR: i32 = 100;
pub const SPAWN_COLUMN: usize = 2;
pub const RESPAWN_MIN: usize = 3;
pub const RESPAWN_MAX: usize = 4;
pub const BASE_COLUMN: usize = 5;
pub const LAYER_MIN: usize = 6;
pub const LAYER_MAX: usize = 7;
pub const BOSS_COLUMN: usize = 8;
pub const SCORE_COLUMN: usize = 10;
pub const TIME_COLUMN: usize = 12;
pub const KILLS_COLUMN: usize = 13;
pub const ADD_LABEL: &str = "Add Enemy";
pub const FULL_LABEL: &str = "Max Enemy IDs Reached!";
pub const FULL_TIP: &str = concat!(
    "The max amount of Enemy IDs are present on the battlefield!\n",
    "The game faults when 11 or more Enemy IDs are defined",
);
pub const CROWDED_LABEL: &str = "Too Many Enemy IDs!";
pub const CROWDED_TIP: &str = concat!(
    "There are too many Enemy IDs present on the battlefield!\n",
    "The game faults when 11 or more Enemy IDs are defined",
);
pub const TIME_HEADER: &str = "Timer";
pub const TIME_START: &str = "Start";
pub const TIME_BASE: &str = "Base%";
pub const ENEMY_MARKS: [&str; 4] = ["_e", "_E", "-e", "-E"];

pub const COMMENT: &str = "//";
pub const TERMINATOR: u32 = 0;
pub const HEADER_MAX: usize = 7;
pub const HEADER_PROBE: usize = 6;

pub const ENEMY_ID: usize = 0;
pub const AMOUNT: usize = 1;
pub const MAGNIFICATION: usize = 9;
pub const ATK_MAGNIFICATION: usize = 11;

pub const WIDTH: usize = 14;
pub const ENEMY_OFFSET: i32 = -2;

pub const LABELS: [&str; WIDTH] = [
    "Enemy",
    "Count",
    "Spawn",
    "Resp Min",
    "Resp Max",
    "Base",
    "Layer Min",
    "Layer Max",
    "Boss",
    "Mag",
    "Score",
    "Atk Mag",
    "Time",
    "Kills",
];

pub const HEAD_LABELS: [&str; 2] = ["Base ID", "No Continues"];

pub const BACKGROUND_COLUMN: usize = 4;
pub const BACKGROUND_TITLE: &str = "Background";
pub const CASTLE_COLUMN: usize = 0;
pub const CASTLE_TITLE: &str = "Enemy Base";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Picture {
    Background,
    Castle,
}

pub const SETUP_LABELS: [&str; 10] = [
    "Width",
    "Base HP",
    "Spawn Min",
    "Spawn Max",
    "Background",
    "Max Enemies",
    "Anim Base ID",
    "Time Limit",
    "Indestructible",
    "Unknown",
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Head,
    Setup,
    Spawn,
}

impl Kind {
    pub fn labels(self) -> &'static [&'static str] {
        match self {
            Kind::Head => &HEAD_LABELS,
            Kind::Setup => &SETUP_LABELS,
            Kind::Spawn => &LABELS,
        }
    }

    pub fn width(self) -> usize {
        self.labels().len()
    }
}

pub fn label(kind: Kind, index: usize) -> String {
    kind.labels()
        .get(index)
        .map_or_else(|| format!("Column {}", index + 1), |held| (*held).to_owned())
}

pub fn found<T>(table: &'static [Column<T>], index: usize) -> Option<&'static Column<T>> {
    table.iter().find(|column| column.index == index)
}

pub fn fallback(kind: Kind, index: usize) -> i32 {
    let declared = match kind {
        Kind::Head => found(Battleground::HEADER_COLUMNS, index).map(|held| held.default),
        Kind::Setup => found(Battleground::CONFIG_COLUMNS, index).map(|held| held.default),
        Kind::Spawn => found(BattlegroundEntry::COLUMNS, index).map(|held| held.default),
    };

    declared.and_then(i32::from_column).unwrap_or_default()
}

pub fn head_rule(index: usize) -> Rule {
    match index {
        0 => Rule::Floor(-1),
        1 => Rule::Flag,
        _ => Rule::Plain,
    }
}

pub fn setup_rule(index: usize) -> Rule {
    match index {
        6 => Rule::Offset(ENEMY_OFFSET),
        0..=7 => Rule::Floor(0),
        8 => Rule::Flag,
        _ => Rule::Plain,
    }
}

pub fn seed(index: usize, shown: i32) -> i32 {
    let rule = rule(Kind::Spawn, index);

    to_raw(Kind::Spawn, index, rule.to_raw(shown, EditorMode::Resolved), EditorMode::Resolved)
}

pub fn hint(kind: Kind, index: usize, values: EditorMode) -> String {
    let held = fallback(kind, index);
    let shown = rule(kind, index).to_display(to_display(kind, index, held, values), values);

    if shown < 0 {
        return String::new();
    }

    shown.to_string()
}

pub fn scale(kind: Kind, index: usize) -> Scale {
    match kind {
        Kind::Head => found(Battleground::HEADER_COLUMNS, index).map_or(Scale::Raw, |held| held.scale),
        Kind::Setup => found(Battleground::CONFIG_COLUMNS, index).map_or(Scale::Raw, |held| held.scale),
        Kind::Spawn => found(BattlegroundEntry::COLUMNS, index).map_or(Scale::Raw, |held| held.scale),
    }
}

pub fn to_display(kind: Kind, index: usize, raw: i32, values: EditorMode) -> i32 {
    if values == EditorMode::Raw {
        return raw;
    }

    scale(kind, index).apply(raw)
}

pub fn to_raw(kind: Kind, index: usize, display: i32, values: EditorMode) -> i32 {
    if values == EditorMode::Raw {
        return display;
    }

    match scale(kind, index) {
        Scale::Double => display / 2,
        Scale::Quarter => display * 4,
        _ => display,
    }
}

pub fn rule(kind: Kind, index: usize) -> Rule {
    match kind {
        Kind::Head => return head_rule(index),
        Kind::Setup => return setup_rule(index),
        Kind::Spawn => {}
    }

    match index {
        ENEMY_ID => Rule::Offset(ENEMY_OFFSET),
        AMOUNT | 5 | 6 | 7 | 8 => Rule::Plain,
        TIME_COLUMN => Rule::Flag,
        2 | 3 | 4 | MAGNIFICATION | 10 | ATK_MAGNIFICATION | 13 => Rule::Floor(0),
        _ => Rule::Opaque,
    }
}

pub struct Row {
    pub cells: Vec<i32>,
    pub written: Vec<String>,
    pub stored: usize,
    pub suffix: String,
}

impl Row {
    pub fn rebuild(&self, touched: usize, delimiter: char) -> String {
        let width = self.stored.max(touched);
        let mut line = self.written[..width.min(self.written.len())].join(&delimiter.to_string());

        line.push_str(&self.suffix);

        line
    }
}

pub fn split(line: &str, delimiter: char) -> Row {
    let (head, suffix) = line.split_once(COMMENT).map_or((line, ""), |(before, _)| {
        (before, &line[before.len()..])
    });

    let written: Vec<String> = head.split(delimiter).map(str::to_owned).collect();
    let cells = written.iter().map(|cell| cell.trim().parse::<i32>().unwrap_or_default()).collect();

    Row { cells, stored: written.len(), written, suffix: suffix.to_owned() }
}

pub struct Sheet {
    pub head: Option<usize>,
    pub config: usize,
    pub spawns: Vec<usize>,
}

pub fn cells(line: &str, delimiter: char) -> Vec<&str> {
    line.split(delimiter).collect()
}

pub fn body(line: &str) -> &str {
    line.split_once(COMMENT).map_or(line, |(before, _)| before).trim()
}

pub fn leading(line: &str, delimiter: char) -> u32 {
    cells(body(line), delimiter).first().and_then(|cell| cell.trim().parse().ok()).unwrap_or(TERMINATOR)
}

pub fn heads(parts: &[&str]) -> bool {
    parts.len() <= HEADER_MAX || parts.get(HEADER_PROBE).is_some_and(|cell| cell.trim().is_empty())
}

pub fn scan(lines: &[String], delimiter: char) -> Option<Sheet> {
    let mut live = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| !body(line).is_empty())
        .map(|(index, line)| (index, body(line)));

    let (first, opening) = live.next()?;

    let (head, config) = match heads(&cells(opening, delimiter)) {
        true => (Some(first), live.next()?.0),
        false => (None, first),
    };

    let spawns = live
        .map(|(index, _)| index)
        .take_while(|index| {
            lines.get(*index).is_some_and(|line| leading(line, delimiter) != TERMINATOR)
        })
        .collect();

    Some(Sheet { head, config, spawns })
}

#[derive(Clone)]
pub struct Plan {
    pub label: String,
    pub file: String,
    pub game: Option<PathBuf>,
    pub target_mod: Option<String>,
    pub values: EditorMode,
    pub castle: Option<u32>,
}

impl Plan {
    pub fn matches(&self, other: &Plan) -> bool {
        self.file == other.file
            && self.game == other.game
            && self.target_mod == other.target_mod
            && self.values == other.values
            && self.castle == other.castle
    }

    pub fn held(&self, vfs: &Vfs) -> Option<PathBuf> {
        self.target_mod.as_deref().and_then(|name| vfs.rooted(name, &self.file))
    }

    pub fn source(&self, vfs: &Vfs) -> Option<PathBuf> {
        self.held(vfs).or_else(|| self.game.clone())
    }
}

pub struct Draft {
    pub plan: Plan,
    pub read_from: PathBuf,
    pub stamp: Stamp,
    pub delimiter: char,
    pub lines: Vec<String>,
    pub seats: Vec<usize>,
    pub kinds: Vec<Kind>,
    pub chrome: usize,
    pub rows: Vec<Row>,
    pub inputs: Vec<Vec<String>>,
    pub touched: Vec<usize>,
    pub buffer: Option<(usize, usize)>,
    pub failed: bool,
    pub dirty: bool,
    pub writing: bool,
    pub token: u64,
}

impl Draft {
    pub fn load(plan: Plan, vfs: &Vfs) -> Option<Draft> {
        let Some(read_from) = plan.source(vfs) else {
            warn!(file = plan.file, "Stage editor found no copy of the file");

            return None;
        };

        let bytes = vfs.read(&read_from)
            .inspect_err(|err| warn!(path = %read_from.display(), "Stage editor could not read the file: {}", err))
            .ok()?;

        let stamp = vfs.stamp(&read_from)?;
        let body = common::scrub(&bytes);
        let delimiter = Separator::detect(&body).unwrap_or(Separator::Comma).char();
        let lines: Vec<String> = body.lines().map(str::to_owned).collect();

        let sheet = scan(&lines, delimiter)?;
        let (seats, kinds, chrome) = seating(&sheet);

        let rows: Vec<Row> = seats
            .iter()
            .filter_map(|index| lines.get(*index).map(|line| split(line, delimiter)))
            .collect();

        let inputs = rows
            .iter()
            .zip(&kinds)
            .map(|(row, kind)| shown_row(*kind, row, plan.values))
            .collect();
        let touched = vec![0; rows.len()];

        Some(Draft {
            plan,
            read_from,
            stamp,
            delimiter,
            lines,
            seats,
            kinds,
            chrome,
            rows,
            inputs,
            touched,
            buffer: None,
            failed: false,
            dirty: false,
            writing: false,
            token: next_token(),
        })
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn values(&self) -> EditorMode {
        self.plan.values
    }

    pub fn width(&self, row: usize) -> usize {
        self.rows.get(row).map_or(0, |held| held.cells.len())
    }

    pub fn kind(&self, row: usize) -> Kind {
        self.kinds.get(row).copied().unwrap_or(Kind::Spawn)
    }

    pub fn chrome(&self) -> usize {
        self.chrome
    }

    pub fn reads(&self, row: usize, column: usize) -> i32 {
        self.rows.get(row).and_then(|held| held.cells.get(column)).copied().unwrap_or_default()
    }

    pub fn input(&self, row: usize, column: usize) -> &str {
        self.inputs.get(row).and_then(|held| held.get(column)).map_or("", String::as_str)
    }

    pub fn pictured(&self, row: usize, column: usize) -> Option<Picture> {
        if self.plan.values != EditorMode::Resolved {
            return None;
        }

        match (self.kind(row), column) {
            (Kind::Setup, BACKGROUND_COLUMN) => Some(Picture::Background),
            (Kind::Head, CASTLE_COLUMN) => self.plan.castle.map(|_| Picture::Castle),
            _ => None,
        }
    }

    pub fn shown(&self, row: usize, column: usize) -> String {
        let kind = self.kind(row);

        rule(kind, column).to_display(to_display(kind, column, self.reads(row, column), self.plan.values), self.plan.values).to_string()
    }

    pub fn edit(&mut self, row: usize, column: usize, typed: &str) {
        let values = self.plan.values;

        if typed.starts_with(BUFFER_MARK) {
            if !typable(typed, true) {
                return;
            }

            self.hold(row, column, typed);
            self.buffer = Some((row, column));

            return;
        }

        if self.buffer == Some((row, column)) {
            self.buffer = None;
        }

        if column == MAGNIFICATION && self.kind(row) == Kind::Spawn && values == EditorMode::Resolved {
            self.spread(row, typed);

            return;
        }

        let kind = self.kind(row);
        let rule = rule(kind, column);

        if !typable(typed, rule.signed(values)) {
            return;
        }

        let raw = match typed.is_empty() {
            true => fallback(kind, column),
            false => match typed.parse::<i32>() {
                Ok(display) => {
                    to_raw(kind, column, rule.to_raw(rule.clamp(display, values), values), values)
                }
                Err(_) => {
                    self.hold(row, column, typed);

                    return;
                }
            },
        };

        self.write(row, column, raw);
        self.stage(row);
    }

    pub fn spread(&mut self, row: usize, typed: &str) {
        let values = self.plan.values;
        let (health, attack) = magnifications(typed);

        for (column, part) in [(MAGNIFICATION, health), (ATK_MAGNIFICATION, attack)] {
            let Some(part) = part else { continue };

            if !typable(part, false) {
                return;
            }

            let raw = part.parse::<i32>().map_or_else(
                |_| fallback(Kind::Spawn, column),
                |shown| to_raw(Kind::Spawn, column, shown.max(0), values),
            );

            self.write(row, column, raw);
        }

        if let Some(held) = self.inputs.get_mut(row).and_then(|held| held.get_mut(MAGNIFICATION)) {
            *held = typed.to_owned();
        }

        self.stage(row);
    }

    pub fn buffering(&self, row: usize, column: usize) -> bool {
        self.buffer == Some((row, column))
    }

    pub fn resolve_buffer(&mut self) {
        let Some((row, column)) = self.buffer.take() else {
            return;
        };

        let Some(typed) = self
            .inputs
            .get(row)
            .and_then(|held| held.get(column))
            .and_then(|held| held.strip_prefix(BUFFER_MARK))
        else {
            return;
        };

        let typed = typed.to_owned();

        self.edit(row, column, &typed);
    }

    pub fn hold(&mut self, row: usize, column: usize, typed: &str) {
        if let Some(held) = self.inputs.get_mut(row).and_then(|held| held.get_mut(column)) {
            *held = typed.to_owned();
        }
    }

    pub fn write(&mut self, row: usize, column: usize, raw: i32) {
        let values = self.plan.values;

        let Some(held) = self.rows.get_mut(row) else {
            return;
        };

        while held.cells.len() <= column {
            held.cells.push(0);
            held.written.push("0".to_owned());
        }

        held.cells[column] = raw;
        held.written[column] = raw.to_string();

        if let Some(mark) = self.touched.get_mut(row) {
            *mark = (*mark).max(column + 1);
        }

        let kind = self.kind(row);
        let shown = shown_cell(kind, self.rows[row].cells[column], column, values);

        if let Some(field) = self.inputs.get_mut(row).and_then(|held| held.get_mut(column)) {
            *field = shown;
        }
    }

    pub fn set(&mut self, row: usize, column: usize, raw: i32) {
        if self.reads(row, column) == raw {
            return;
        }

        self.write(row, column, raw);
        self.stage(row);
    }

    pub fn stage(&mut self, row: usize) {
        let (Some(held), Some(line), Some(touched)) =
            (self.rows.get(row), self.seats.get(row).copied(), self.touched.get(row).copied())
        else {
            return;
        };

        let rebuilt = held.rebuild(touched, self.delimiter);

        let Some(slot) = self.lines.get_mut(line) else {
            self.failed = true;

            return;
        };

        *slot = rebuilt;
        self.dirty = true;
    }

    pub fn restock(&mut self) {
        let Some(sheet) = scan(&self.lines, self.delimiter) else {
            self.failed = true;

            return;
        };

        let (seats, kinds, chrome) = seating(&sheet);

        self.seats = seats;
        self.kinds = kinds;
        self.chrome = chrome;
        self.rows = self
            .seats
            .iter()
            .filter_map(|index| self.lines.get(*index).map(|line| split(line, self.delimiter)))
            .collect();
        self.touched = vec![0; self.rows.len()];
        self.refresh();
        self.dirty = true;
    }

    pub fn crowd(&self) -> Crowd {
        if self.plan.values == EditorMode::Raw {
            return Crowd::Roomy;
        }

        let held = (self.chrome..self.rows.len())
            .map(|row| self.reads(row, ENEMY_ID))
            .collect::<std::collections::BTreeSet<i32>>()
            .len();

        match held {
            held if held >= ENEMY_CEILING => Crowd::Crowded,
            held if held + 1 == ENEMY_CEILING => Crowd::Full,
            _ => Crowd::Roomy,
        }
    }

    pub fn crowded(&self) -> bool {
        self.crowd() == Crowd::Crowded
    }

    pub fn admits(&self, row: usize, raw: i32) -> bool {
        if self.plan.values == EditorMode::Raw {
            return true;
        }

        let mut held: std::collections::BTreeSet<i32> = (self.chrome..self.rows.len()).filter(|at| *at != row).map(|at| self.reads(at, ENEMY_ID)).collect();

        held.insert(raw);
        held.len() < ENEMY_CEILING
    }

    fn fielded(&self) -> std::collections::BTreeSet<i32> {
        (self.chrome..self.rows.len()).map(|row| self.reads(row, ENEMY_ID)).collect()
    }

    pub fn spare(&self, pictured: impl Fn(u32) -> bool) -> Option<i32> {
        if self.crowd() == Crowd::Roomy {
            return None;
        }

        let held = self.fielded();
        let shown = |raw: &i32| u32::try_from(raw.saturating_add(ENEMY_OFFSET)).is_ok_and(&pictured);

        held.iter().copied().find(shown).or_else(|| held.first().copied())
    }

    pub fn shift(&mut self, row: usize, onto: usize) {
        if row == onto || row < self.chrome || onto < self.chrome {
            return;
        }

        let (Some(from), Some(to)) = (self.seats.get(row).copied(), self.seats.get(onto).copied())
        else {
            return;
        };

        if from >= self.lines.len() || to >= self.lines.len() {
            return;
        }

        self.lines.swap(from, to);
        self.restock();
    }

    pub fn add(&mut self, spare: Option<i32>) {
        let reused = match (self.crowd(), spare) {
            (Crowd::Roomy, _) => None,
            (Crowd::Full | Crowd::Crowded, Some(raw)) if self.fielded().contains(&raw) => Some(raw),
            (Crowd::Full | Crowd::Crowded, _) => return,
        };

        let width = self
            .rows
            .iter()
            .skip(self.chrome)
            .map(|held| held.stored)
            .max()
            .unwrap_or(COMMON_WIDTH)
            .max(COMMON_WIDTH);

        let seeded = |column: usize| {
            SEEDS
                .iter()
                .find(|(held, _)| *held == column)
                .map_or_else(|| fallback(Kind::Spawn, column), |(_, shown)| seed(column, *shown))
        };

        let fields: Vec<String> =
            (0..width).map(|column| seeded(column).to_string()).collect();

        let at = self.seats.last().copied().unwrap_or_default() + 1;
        self.lines.insert(at.min(self.lines.len()), fields.join(&self.delimiter.to_string()));

        self.restock();

        if let Some(raw) = reused {
            self.set(self.rows.len().saturating_sub(1), ENEMY_ID, raw);
        }
    }

    pub fn drop(&mut self, row: usize) {
        if row < self.chrome {
            return;
        }

        let Some(line) = self.seats.get(row).copied() else {
            return;
        };

        if line >= self.lines.len() {
            return;
        }

        self.lines.remove(line);
        self.restock();
    }

    pub fn refresh(&mut self) {
        self.inputs = self
            .rows
            .iter()
            .zip(&self.kinds)
            .map(|(row, kind)| shown_row(*kind, row, self.plan.values))
            .collect();
    }

    pub fn sync(&mut self, vfs: &Vfs) {
        let Some(game) = self.plan.game.as_deref() else {
            warn!(file = self.plan.file, "Stage editor has no game copy to sync from");
            self.failed = true;

            return;
        };

        let Ok(bytes) = vfs.read(game) else {
            self.failed = true;

            return;
        };

        let body = common::scrub(&bytes);
        let delimiter = Separator::detect(&body).unwrap_or(Separator::Comma).char();
        let vanilla: Vec<String> = body.lines().map(str::to_owned).collect();

        let Some(sheet) = scan(&vanilla, delimiter) else {
            self.failed = true;

            return;
        };

        self.lines = vanilla;
        self.delimiter = delimiter;

        let (seats, kinds, chrome) = seating(&sheet);
        self.seats = seats;
        self.kinds = kinds;
        self.chrome = chrome;
        self.rows = self
            .seats
            .iter()
            .filter_map(|index| self.lines.get(*index).map(|line| split(line, delimiter)))
            .collect();
        self.touched = vec![0; self.rows.len()];
        self.refresh();
        self.dirty = true;
    }

    pub fn destination(&self, vfs: &Vfs) -> Option<(PathBuf, Stamp)> {
        let Some(name) = self.plan.target_mod.as_deref() else {
            return Some((self.read_from.clone(), self.stamp));
        };

        if self.plan.game.as_ref() != Some(&self.read_from) {
            return Some((self.read_from.clone(), self.stamp));
        }

        let path = mods::ensure(vfs, name, &self.read_from)
            .inspect_err(|err| warn!(source = %self.read_from.display(), "Stage editor could not stage the file: {}", err))
            .ok()?;

        let stamp = vfs.stamp(&path)?;

        Some((path, stamp))
    }

    pub fn prepare(&mut self, vfs: &Vfs) -> Option<(PathBuf, Vec<u8>, Stamp, u64)> {
        let Some((path, stamp)) = self.destination(vfs) else {
            self.failed = true;

            return None;
        };

        let mut body = self.lines.join("\n");
        body.push('\n');

        self.dirty = false;
        self.writing = true;

        Some((path, body.into_bytes(), stamp, self.token))
    }

    pub fn persist_now(&mut self, vfs: &Vfs) {
        if !self.dirty && !self.writing {
            return;
        }

        let Some((path, body, stamp, _)) = self.prepare(vfs) else {
            return;
        };

        match vfs.save(&path, &body, stamp) {
            Ok(fresh) => {
                self.read_from = path;
                self.stamp = fresh;
                self.failed = false;
            }
            Err(err) => {
                warn!(path = %path.display(), "Stage editor could not write the file: {}", err);
                self.failed = true;
            }
        }

        self.writing = false;
    }
}

pub fn seating(sheet: &Sheet) -> (Vec<usize>, Vec<Kind>, usize) {
    let mut seats = Vec::new();
    let mut kinds = Vec::new();

    if let Some(head) = sheet.head {
        seats.push(head);
        kinds.push(Kind::Head);
    }

    seats.push(sheet.config);
    kinds.push(Kind::Setup);

    let chrome = seats.len();

    seats.extend(sheet.spawns.iter().copied());
    kinds.extend(std::iter::repeat_n(Kind::Spawn, sheet.spawns.len()));

    (seats, kinds, chrome)
}

pub fn magnifications(typed: &str) -> (Option<&str>, Option<&str>) {
    let mut parts = typed.split(['/', '\\', '|']).map(str::trim);
    let health = parts.next();
    let attack = parts.next();

    (health, attack.or(health))
}

pub fn shown_row(kind: Kind, row: &Row, values: EditorMode) -> Vec<String> {
    let held = |column: usize| row.cells.get(column).copied().unwrap_or_default();

    let mut shown: Vec<String> = (0..kind.width().max(row.cells.len()))
        .map(|column| shown_cell(kind, held(column), column, values))
        .collect();

    let (health, attack) = (held(MAGNIFICATION), held(ATK_MAGNIFICATION));

    if kind == Kind::Spawn && values == EditorMode::Resolved && attack != 0 && attack != health
        && let Some(cell) = shown.get_mut(MAGNIFICATION)
    {
        let read = |column: usize, raw: i32| rule(kind, column).to_display(to_display(kind, column, raw, values), values);

        *cell = format!("{}/{}", read(MAGNIFICATION, health), read(ATK_MAGNIFICATION, attack));
    }

    shown
}

pub fn shown_cell(kind: Kind, raw: i32, column: usize, values: EditorMode) -> String {
    if raw == fallback(kind, column) {
        return String::new();
    }

    rule(kind, column).to_display(to_display(kind, column, raw, values), values).to_string()
}

pub fn typable(value: &str, signed: bool) -> bool {
    typable_digits(value.strip_prefix(BUFFER_MARK).unwrap_or(value), signed)
}

pub fn typable_digits(value: &str, signed: bool) -> bool {
    let mut chars = value.chars();

    match chars.next() {
        None => true,
        Some('-') => signed && chars.all(|digit| digit.is_ascii_digit()),
        Some(first) if first.is_ascii_digit() => chars.all(|digit| digit.is_ascii_digit()),
        Some(_) => false,
    }
}

pub static NEXT_TOKEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn next_token() -> u64 {
    NEXT_TOKEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

pub fn plan(
    label: String,
    file: String,
    game: Option<PathBuf>,
    target_mod: Option<String>,
    values: EditorMode,
    castle: Option<u32>,
) -> Plan {
    Plan { label, file, game, target_mod, values, castle }
}

pub fn castle(chosen: &GlobalStageId) -> Option<u32> {
    chosen.category.lists_castle().then_some(chosen.stage)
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
    let Some(mut draft) = Draft::load(plan, vfs) else {
        return false;
    };

    draft.sync(vfs);

    if draft.failed {
        return false;
    }

    draft.persist_now(vfs);

    !draft.failed
}

pub fn planned(sources: &Sources<'_>, pick: &Pick, target: &str, values: EditorMode) -> Option<Plan> {
    let chosen = pick.stage.as_ref()?;
    let registry = sources.registry;
    let vfs = &sources.vault.vfs;
    let file = registry.grounds.get(chosen)?.to_string();
    let game = vfs.rooted(architecture::GAME, &file);

    if game.is_none() && vfs.rooted(target, &file).is_none() {
        return None;
    }

    let chapter = registry.maps.get(&GlobalMapId { category: chosen.category.clone(), map: chosen.map }).map(|map| map.name.trim()).filter(|name| !name.is_empty());
    let named = registry.stages.get(chosen).map(|stage| stage.name.trim()).filter(|name| !name.is_empty());
    let held = match values {
        EditorMode::Raw => file.as_str(),
        EditorMode::Resolved => TITLE,
    };
    let label = chapter.into_iter().chain(named).chain(std::iter::once(held)).collect::<Vec<&str>>().join(super::SEPARATOR);

    Some(plan(label, file, game, Some(target.to_owned()), values, castle(chosen)))
}

pub struct Bench {
    draft: Draft,
    enemies: Vec<Foe>,
    digits: usize,
    picking: Option<usize>,
    hunt: String,
    gallery: Option<(usize, usize, Picture)>,
    shelf: Vec<u32>,
    variant: i32,
}

struct Foe {
    id: u32,
    name: String,
    icon: Option<String>,
}

pub fn panel(sources: &Sources<'_>, plan: Plan, vfs: &Vfs) -> Option<Box<dyn Panel>> {
    let icon = |path: &Path| path.file_name().and_then(|name| name.to_str()).map(str::to_owned);
    let enemies = sources.enemies.iter().map(|enemy| Foe { id: enemy.id, name: enemy.name.clone(), icon: enemy.icon_path.as_deref().and_then(icon) }).collect();
    let digits = sources.enemies.first().map_or(0, |enemy| enemy.id_width);

    Draft::load(plan, vfs).map(|draft| Box::new(Bench { draft, enemies, digits, picking: None, hunt: String::new(), gallery: None, shelf: Vec::new(), variant: 0 }) as Box<dyn Panel>)
}

const ROW: u32 = 8;
const ACT: u32 = 28;
const DROP: u32 = 1;
const PICK: u32 = 2;
const SHOW: u32 = 3;
const ADD: u32 = u32::MAX;
const HUNT: u32 = u32::MAX - 1;
const CONFIRM: u32 = u32::MAX - 2;
const SHUT: u32 = u32::MAX - 3;
const HAUL: u32 = u32::MAX - 4;
const IDLE: u32 = u32::MAX - 5;
const CHOOSE: u32 = u32::MAX - 6;
const RANGE_MARK: &str = "~";
const CLOSE_MARK: &str = "\u{00d7}";
const GRIP_MARK: &str = "\u{2630}";
const DROP_HEADING: &str = "X";
const PICK_TITLE: &str = "Enemy";
const PICK_HINT: &str = "Enter Name or ID...";
const PICK_MISSING: &str = "No enemy by that name or id";
const PICK_CONFIRM: &str = "Confirm";
const PICK_JOINT: &str = "::";
const FLAGS: [&str; 2] = ["No", "Yes"];
const TREATMENTS: [&str; 3] = ["No", "Boss", "Shake"];

enum Seat {
    Enemy,
    One(usize),
    Boss(usize),
    Clock(usize),
    Range(usize, usize),
}

impl Bench {
    fn id(row: usize, column: usize) -> u32 {
        ((row as u32) << ROW) | column as u32
    }

    fn field(&self, row: usize, column: usize) -> Node {
        Node::input(Self::id(row, column), self.draft.input(row, column)).hinted(hint(self.draft.kind(row), column, self.draft.values())).tag("cell")
    }

    fn chosen(&self, row: usize, column: usize, offered: &[&str]) -> Node {
        match usize::try_from(self.draft.reads(row, column)).ok().filter(|held| *held < offered.len()) {
            Some(held) => Node::pick(Self::id(row, column), offered.iter().map(|word| (*word).to_owned()).collect(), Some(held)).tag("cell fill"),
            None => self.field(row, column),
        }
    }

    fn admitted(&self, held: &Foe) -> bool {
        self.picking.is_none_or(|row| self.draft.admits(row, i32::from(u16::try_from(held.id).unwrap_or_default()) - ENEMY_OFFSET))
    }

    fn marked(&self, id: u32) -> String {
        format!("{id:0width$}-E", width = self.digits)
    }

    fn resolve(&self, typed: &str) -> Option<&Foe> {
        let typed = typed.trim();

        if typed.is_empty() {
            return None;
        }

        let head = ENEMY_MARKS.iter().find_map(|mark| typed.strip_suffix(mark)).map_or(typed, str::trim_end);

        match head.parse::<u32>() {
            Ok(id) => self.enemies.iter().find(|held| held.id == id),
            Err(_) => self.enemies.iter().find(|held| held.name.trim().eq_ignore_ascii_case(typed)),
        }
    }

    fn enemy(&self, row: usize) -> Node {
        let draft = &self.draft;
        let shown = draft.reads(row, ENEMY_ID).saturating_add(ENEMY_OFFSET).max(0);
        let held = u32::try_from(shown).ok().and_then(|id| self.enemies.iter().find(|held| held.id == id));

        match (draft.values() == EditorMode::Raw, held.and_then(|held| held.icon.as_ref().map(|icon| (held, icon)))) {
            (false, Some((held, icon))) => {
                let spoken = match held.name.trim().is_empty() {
                    true => self.marked(held.id),
                    false => format!("{} {PICK_JOINT} {}", held.name, self.marked(held.id)),
                };

                Node::icon((PICK << ACT) | row as u32, icon.clone()).noted(spoken)
            }
            _ => self.field(row, ENEMY_ID),
        }
    }

    fn seats(&self) -> Vec<(String, &'static str, Seat)> {
        let draft = &self.draft;

        if draft.values() == EditorMode::Raw {
            let widest = (0..draft.len()).map(|row| draft.width(row)).max().unwrap_or(WIDTH).max(WIDTH);

            return (0..widest).map(|column| (label(Kind::Spawn, column), "raw", Seat::One(column))).collect();
        }

        let any = |test: &dyn Fn(usize) -> bool| (0..draft.len()).any(test);
        let dojo = any(&|row| draft.reads(row, BASE_COLUMN) > DOJO_FLOOR);
        let scored = any(&|row| draft.reads(row, SCORE_COLUMN) > 0);
        let split = any(&|row| {
            let attack = draft.reads(row, ATK_MAGNIFICATION);

            attack != 0 && attack != draft.reads(row, MAGNIFICATION)
        });

        let mut held = vec![
            ("Enemy".to_owned(), "enemy", Seat::Enemy),
            ("Count".to_owned(), "count", Seat::One(AMOUNT)),
            (if split { "Magnification %\n(HP% / ATK%)" } else { "Magnification %" }.to_owned(), "mag", Seat::One(MAGNIFICATION)),
            (if dojo { "Dmg #" } else { "Base %" }.to_owned(), "base", Seat::One(BASE_COLUMN)),
            ("Spawn".to_owned(), "spawn", Seat::One(SPAWN_COLUMN)),
            ("Respawn".to_owned(), "respawn", Seat::Range(RESPAWN_MIN, RESPAWN_MAX)),
            ("Layer".to_owned(), "layer", Seat::Range(LAYER_MIN, LAYER_MAX)),
            ("Boss".to_owned(), "boss", Seat::Boss(BOSS_COLUMN)),
        ];

        if scored {
            held.push(("Score".to_owned(), "score", Seat::One(SCORE_COLUMN)));
        }

        held.push((TIME_HEADER.to_owned(), "time", Seat::Clock(TIME_COLUMN)));
        held.push(("Kills".to_owned(), "kills", Seat::One(KILLS_COLUMN)));
        held
    }

    fn spawn(&self, seats: &[(String, &'static str, Seat)], row: usize) -> Node {
        let draft = &self.draft;
        let mut line: Vec<Node> = seats
            .iter()
            .map(|(_, span, seat)| {
                let held = match seat {
                    Seat::Enemy => self.enemy(row),
                    Seat::One(column) => self.field(row, *column),
                    Seat::Boss(column) => self.chosen(row, *column, &TREATMENTS),
                    Seat::Clock(column) => match Rule::Flag.face(draft.reads(row, *column), draft.values()) {
                        Face::Toggle(Toggle::Yes) => Node::button(Self::id(row, *column), TIME_START, Paint::Success).tag("cell fill"),
                        Face::Toggle(Toggle::No) => Node::button(Self::id(row, *column), TIME_BASE, Paint::Neutral).tag("cell fill"),
                        _ => self.field(row, *column),
                    },
                    Seat::Range(least, most) => Node::row(vec![self.field(row, *least), Node::label(RANGE_MARK), self.field(row, *most)]).tag("range"),
                };

                Node::row(vec![held]).tag("seat").tag(span)
            })
            .collect();

        line.push(Node::button((DROP << ACT) | row as u32, CLOSE_MARK, Paint::Danger).guarded(Guard::Mark).tag("drop"));

        Node::row(line).tag(if row.is_multiple_of(2) { "zeven" } else { "zodd" })
    }

    fn settings(&self, row: usize) -> Node {
        let draft = &self.draft;
        let kind = draft.kind(row);
        let width = draft.width(row).max(kind.width());
        let mut table = Vec::new();

        for (band, first) in (0..width).step_by(SETTING_BAND).enumerate() {
            let seats = || (first..first + SETTING_BAND).map(|column| (column < width).then_some(column));
            let labels = seats().map(|seat| seat.map_or_else(Node::space, |column| Node::label(label(kind, column)).tag("fill"))).collect();
            let fields = seats()
                .map(|seat| {
                    let held = seat.map(|column| match rule(kind, column) {
                        Rule::Flag if draft.values() != EditorMode::Raw => self.chosen(row, column, &FLAGS),
                        _ if draft.pictured(row, column).is_some() => Node::button((SHOW << ACT) | Self::id(row, column), draft.shown(row, column), Paint::Neutral).tag("cell fill"),
                        _ => self.field(row, column),
                    });

                    Node::row(held.into_iter().collect()).tag("fill")
                })
                .collect();

            table.push(Node::row(labels).tag("zhead"));
            table.push(Node::row(fields).tag(if band.is_multiple_of(2) { "zeven" } else { "zodd" }));
        }

        Node::column(table).tag("flush")
    }

    fn picker(&self) -> View {
        let found = self.resolve(&self.hunt);
        let landing = match found {
            Some(held) => Node::row(vec![Node::toned(held.name.clone(), Tone::Faint), Node::text(PICK_JOINT).tag("bold"), Node::toned(self.marked(held.id), Tone::Faint)]).tag("joint"),
            None => Node::toned(PICK_MISSING, Tone::Faint),
        };
        let body = Node::column(vec![
            Node::input(HUNT, self.hunt.clone()).hinted(PICK_HINT).submits(CONFIRM).tag("seat"),
            landing,
            match (found.is_none_or(|held| self.admitted(held)), self.draft.crowd()) {
                (true, _) => Node::button(CONFIRM, PICK_CONFIRM, Paint::Primary).live(found.is_some()).tag("seat"),
                (false, Crowd::Crowded) => Node::button(IDLE, CROWDED_LABEL, Paint::Danger).live(false).noted(CROWDED_TIP).tag("seat barred"),
                (false, _) => Node::button(IDLE, FULL_LABEL, Paint::Inert).live(false).noted(FULL_TIP).tag("seat"),
            },
        ]);

        View { title: PICK_TITLE.to_owned(), family: "enemy-pick".to_owned(), body: Some(body.tag("hunt")), ..View::default() }
    }

    fn shelved(&self, (row, column, picture): (usize, usize, Picture)) -> View {
        let (title, family, scene) = match picture {
            Picture::Background => (BACKGROUND_TITLE, "backdrops", Scene::Backdrop),
            Picture::Castle => (CASTLE_TITLE, "castles", Scene::Castle(self.variant)),
        };
        let held = self.draft.shown(row, column).parse().ok();

        View { title: title.to_owned(), family: family.to_owned(), body: Some(Node::gallery(CHOOSE, scene, self.shelf.clone(), held)), ..View::default() }
    }

    fn shelve(&mut self, vfs: &Vfs, row: usize, column: usize) {
        let Some(picture) = self.draft.pictured(row, column) else {
            return;
        };

        self.shelf = match picture {
            Picture::Background => background::Catalog::scan(vfs).ids,
            Picture::Castle => bases::ids(vfs),
        };
        self.variant = self.draft.plan.castle.map_or(0, |place| bases::variant(vfs, place));
        self.gallery = Some((row, column, picture));
        self.picking = None;
        self.hunt.clear();
    }
}

impl Panel for Bench {
    fn view(&self) -> View {
        let draft = &self.draft;
        let fixed = draft.values() == EditorMode::Raw;
        let seats = self.seats();
        let mut heading = vec![Node::label("").tag("gap")];

        heading.extend(seats.iter().map(|(title, span, _)| Node::label(title.clone()).tag("seat").tag(span)));
        heading.push(Node::label(DROP_HEADING).tag("drop"));

        let adding = Node::button(ADD, ADD_LABEL, Paint::Primary).tag("add");
        let grid = Node::column(vec![
            Node::row(heading).tag("zhead"),
            Node::haul(HAUL, GRIP_MARK, (draft.chrome()..draft.len()).map(|row| self.spawn(&seats, row)).collect()),
            adding,
        ])
        .tag(if fixed { "grid wide" } else { "grid" });
        let footer = match draft.plan.game.is_some() {
            true => Node::sync().tag("narrow"),
            false => Node::button(IDLE, SYNC_LABEL, Paint::Danger).live(false).tag("narrow"),
        };
        let mut stack = Vec::new();

        if draft.chrome() > 0 {
            stack.push(Node::column((0..draft.chrome()).map(|row| self.settings(row)).collect()).tag("chrome"));
            stack.push(Node::space().tag("rule"));
        }

        stack.push(Node::scroll(vec![grid]).tag("area"));
        stack.push(Node::row(vec![footer]).tag("footer"));

        View {
            title: draft.plan.label.clone(),
            family: "ground".to_owned(),
            failed: draft.failed,
            body: Some(Node::column(stack).tag("stack")),
            over: self.picking.map(|_| Box::new(self.picker())).or_else(|| self.gallery.map(|held| Box::new(self.shelved(held)))),
            shut: Some(SHUT),
            lapse: None,
        }
    }

    fn act(&mut self, vfs: &Vfs, action: Action) {
        let located = |id: u32| ((id >> ROW) as usize, (id & ((1 << ROW) - 1)) as usize);

        match &action {
            Action::Typed(HUNT, typed) => {
                self.hunt = typed.clone();

                return;
            }
            Action::Pressed(SHUT) => {
                self.picking = None;
                self.gallery = None;
                self.hunt.clear();

                return;
            }
            Action::Pressed(id) if id >> ACT == PICK && *id < IDLE => {
                self.picking = Some((id & ((1 << ACT) - 1)) as usize);
                self.gallery = None;
                self.hunt.clear();

                return;
            }
            Action::Pressed(id) if id >> ACT == SHOW && *id < IDLE => {
                let (row, column) = located(id & ((1 << ACT) - 1));

                self.shelve(vfs, row, column);

                return;
            }
            Action::Picked(CHOOSE, at) => {
                if let (Some((row, column, _)), Some(id)) = (self.gallery, self.shelf.get(*at)) {
                    self.draft.resolve_buffer();
                    self.draft.edit(row, column, &id.to_string());
                    self.draft.persist_now(vfs);
                }

                return;
            }
            _ => {}
        }

        let typing = matches!(&action, Action::Typed(id, _) if self.draft.buffering(located(*id).0, located(*id).1));

        if !typing {
            self.draft.resolve_buffer();
        }

        match action {
            Action::Typed(id, typed) => {
                let (row, column) = located(id);

                self.draft.edit(row, column, &typed);
            }
            Action::Picked(id, at) => {
                let (row, column) = located(id);

                self.draft.set(row, column, i32::try_from(at).unwrap_or_default());
            }
            Action::Pressed(ADD) => {
                let spare = self.draft.spare(|id| self.enemies.iter().any(|held| held.id == id && held.icon.is_some()));

                self.draft.add(spare);
            }
            Action::Pressed(CONFIRM) => {
                let found = self.resolve(&self.hunt).filter(|held| self.admitted(held)).map(|held| held.id);

                if found.is_none() && self.resolve(&self.hunt).is_some() {
                    return;
                }

                let aimed = self.picking.take();

                self.hunt.clear();

                if let (Some(row), Some(id)) = (aimed, found) {
                    self.draft.set(row, ENEMY_ID, i32::from(u16::try_from(id).unwrap_or_default()) - ENEMY_OFFSET);
                }
            }
            Action::Pressed(id) if id >> ACT == DROP && id < IDLE => self.draft.drop((id & ((1 << ACT) - 1)) as usize),
            Action::Pressed(id) => {
                let (row, column) = located(id);

                if let Face::Toggle(current) = Rule::Flag.face(self.draft.reads(row, column), self.draft.values()) {
                    self.draft.set(row, column, current.flip().raw());
                }
            }
            Action::Moved(HAUL, from, to) => {
                let (top, last) = (self.draft.chrome(), self.draft.len().saturating_sub(1));
                let (mut held, landed) = ((top + from).min(last), (top + to).min(last));

                while held < landed {
                    self.draft.shift(held, held + 1);
                    held += 1;
                }

                while held > landed {
                    self.draft.shift(held, held - 1);
                    held -= 1;
                }
            }
            Action::Toggled(_) | Action::Given(..) | Action::Dragged(..) | Action::Rolled(..) | Action::Moved(..) | Action::Sized(..) | Action::Lapsed => {}
        }

        if self.draft.dirty {
            self.draft.persist_now(vfs);
        }
    }

    fn restore(&mut self, vfs: &Vfs) -> bool {
        self.draft.sync(vfs);

        if self.draft.failed {
            return false;
        }

        self.draft.persist_now(vfs);

        !self.draft.failed
    }
}
