use std::path::{Path, PathBuf};

use codex::combat::Separator;
use codex::common;
use tracing::warn;

use crate::common::files::saving::Stamp;
use crate::domains::mods;
use crate::domains::settings::EditorMode;
use crate::Vfs;

use super::panel::{Action, Node, Paint, Panel, View};
use super::{tables, Mark, Pick, Reader, Sources};

pub const RAW_COLUMNS: usize = 3;
pub const GROWTH_NOTE: &str = "From the level the effect's previous bracket ends at up to this one, the effect goes from From to To";
pub const LOCK_NOTE: &str = "The Super CPU can't run this map\nRemoving the lock lets it\nThe message type picks which notice the game shows";
pub const EX_NOTE: &str = "Clearing the stage may open an EX stage\nEach group is a row of EX_lottery.csv with its own chance";
pub const EX_EMPTY: &str = "None";
pub const EX_GROUP_LABELS: [&str; EX_PAIRS] = ["Group 1", "Group 2", "Group 3"];
pub const EX_CHANCE_LABELS: [&str; EX_PAIRS] = ["Chance 1", "Chance 2", "Chance 3"];
pub const LIMIT_NOTE: &str = "The stage stays locked until the game's unlock condition with this code is met";
pub const CHECKPOINT_NOTE: &str = "Clearing the stage lets later runs of this map start from any stage up to the limit";
pub const DRAW_NOTE: &str = "Each stage in the range plays a layout picked from the layout range\nEqual-sized ranges pair stages with layouts in order";
pub const RARITY: usize = 3;
pub const DEPLOY: usize = 4;
pub const ROWS: usize = 5;
pub const MIN_COST: usize = 6;
pub const MAX_COST: usize = 7;
pub const GROUP: usize = 8;
pub const FORMATION_CROWN: usize = 1;
pub const FORMATION_STAGE: usize = 2;
pub const DRAW_FIRST_STAGE: usize = 1;
pub const DRAW_LAST_STAGE: usize = 2;
pub const DRAW_FIRST_LAYOUT: usize = 3;
pub const DRAW_LAST_LAYOUT: usize = 4;
pub const CHECKPOINT_STAGE: usize = 1;
pub const CHECKPOINT_LIMIT: usize = 2;
pub const LIMIT_STAGE: usize = 1;
pub const LIMIT_CONDITION: usize = 2;
pub const EX_RATE: usize = 0;
pub const EX_STAGE: usize = 2;
pub const EX_PAIRS: usize = 3;
pub const LOCK_MESSAGE: usize = 0;
pub const GROWTH_EFFECT: usize = 1;
pub const GROWTH_LEVEL: usize = 2;
pub const GROWTH_FROM: usize = 3;
pub const GROWTH_TO: usize = 4;
pub const GROWTH_EASING: usize = 5;
pub const RARITIES: [&str; 6] = ["Normal", "Special", "Rare", "Super Rare", "Uber Rare", "Legend Rare"];
pub const CROWN_LABELS: [&str; 4] = ["1 Crown", "2 Crowns", "3 Crowns", "4 Crowns"];

use crate::domains::sandbox::base;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Assembly {
    Cannon,
    Foundation,
    Style,
}

pub(super) const ASSEMBLIES: [Assembly; 3] = [Assembly::Cannon, Assembly::Foundation, Assembly::Style];

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Ledger {
    StageOption,
    FixedFormation,
    StageDraws,
    Checkpoints,
    StageLimits,
    ExDraws,
    CpuLocks,
    Growth(Assembly),
}

impl Ledger {
    pub fn title(self) -> &'static str {
        match self {
            Ledger::StageOption => "Restrictions",
            Ledger::FixedFormation => "Lineup Assignments",
            Ledger::StageDraws => "Stage Draws",
            Ledger::Checkpoints => "Stage Checkpoints",
            Ledger::StageLimits => "Stage Unlocks",
            Ledger::ExDraws => "EX Stage Draws",
            Ledger::CpuLocks => "Super CPU Lock",
            Ledger::Growth(Assembly::Cannon) => "Cannon Growth",
            Ledger::Growth(Assembly::Foundation) => "Foundation Growth",
            Ledger::Growth(Assembly::Style) => "Style Growth",
        }
    }

    pub fn folder(self) -> &'static str {
        match self {
            Ledger::Growth(Assembly::Cannon) => "Cannons",
            Ledger::Growth(Assembly::Foundation) => "Foundations",
            Ledger::Growth(Assembly::Style) => "Styles",
            Ledger::StageOption
            | Ledger::FixedFormation
            | Ledger::StageDraws
            | Ledger::Checkpoints
            | Ledger::StageLimits
            | Ledger::ExDraws
            | Ledger::CpuLocks => self.title(),
        }
    }

    pub fn base(self) -> &'static str {
        match self {
            Ledger::StageOption => "Stage_option.csv",
            Ledger::FixedFormation => "fixed_formation.csv",
            Ledger::StageDraws => "stage_conditions.csv",
            Ledger::Checkpoints => "Stageskip_setting.csv",
            Ledger::StageLimits => "PlayStageLimit.csv",
            Ledger::ExDraws => "EX_group.csv",
            Ledger::CpuLocks => "LockSkipData.csv",
            Ledger::Growth(Assembly::Cannon) => base::CANNON_GROWTH,
            Ledger::Growth(Assembly::Foundation) => base::FOUNDATION_GROWTH,
            Ledger::Growth(Assembly::Style) => base::STYLE_GROWTH,
        }
    }

    pub fn width(self) -> usize {
        match self {
            Ledger::StageOption => STAGE_OPTION_WIDTH,
            Ledger::FixedFormation => FORMATION_WIDTH,
            Ledger::StageDraws => DRAW_WIDTH,
            Ledger::Checkpoints => CHECKPOINT_WIDTH,
            Ledger::StageLimits => LIMIT_WIDTH,
            Ledger::ExDraws => EX_WIDTH,
            Ledger::CpuLocks => LOCK_WIDTH,
            Ledger::Growth(_) => GROWTH_WIDTH,
        }
    }

    pub fn field(self, column: usize) -> &'static str {
        let fields: &[&'static str] = match self {
            Ledger::StageOption => &STAGE_OPTION_FIELDS,
            Ledger::FixedFormation => &FORMATION_FIELDS,
            Ledger::StageDraws => &DRAW_FIELDS,
            Ledger::Checkpoints => &CHECKPOINT_FIELDS,
            Ledger::StageLimits => &LIMIT_FIELDS,
            Ledger::ExDraws => &EX_FIELDS,
            Ledger::CpuLocks => &LOCK_FIELDS,
            Ledger::Growth(_) => &GROWTH_FIELDS,
        };

        fields.get(column).copied().unwrap_or_default()
    }

    pub fn text(self, column: usize) -> bool {
        matches!(
            (self, column),
            (Ledger::FixedFormation, FORMATION_PRESET | FORMATION_MEMO) | (Ledger::Checkpoints, CHECKPOINT_MESSAGE)
        )
    }

    pub fn blank(self, column: usize) -> String {
        match self.text(column) || (self == Ledger::ExDraws && column >= EX_FIRST_PAIR) {
            true => String::new(),
            false => 0.to_string(),
        }
    }

    pub fn key_column(self) -> usize {
        match self {
            Ledger::ExDraws => EX_MAP,
            Ledger::CpuLocks => LOCK_MAP,
            _ => KEY,
        }
    }

    pub fn trims(self) -> bool {
        self == Ledger::ExDraws
    }

    pub fn noun(self) -> &'static str {
        match self {
            Ledger::StageOption => "Restriction",
            Ledger::FixedFormation => "Assignment",
            Ledger::StageDraws => "Draw",
            Ledger::Checkpoints => "Checkpoint",
            Ledger::StageLimits => "Unlock",
            Ledger::ExDraws => "EX Draw",
            Ledger::CpuLocks => "Lock",
            Ledger::Growth(_) => "Bracket",
        }
    }

    pub fn add_label(self) -> &'static str {
        match self {
            Ledger::StageOption => "Add Restriction",
            Ledger::FixedFormation => "Add Assignment",
            Ledger::StageDraws => "Add Draw",
            Ledger::Checkpoints => "Add Checkpoint",
            Ledger::StageLimits => "Add Unlock",
            Ledger::ExDraws => "Add EX Draw",
            Ledger::CpuLocks => "Add Lock",
            Ledger::Growth(_) => "Add Bracket",
        }
    }

    pub fn empty_label(self) -> &'static str {
        match self {
            Ledger::StageOption => "No restrictions on this map",
            Ledger::FixedFormation => "No stage on this map has a fixed lineup",
            Ledger::StageDraws => "No stage on this map is drawn from a pool",
            Ledger::Checkpoints => "This map has no checkpoints",
            Ledger::StageLimits => "No stage on this map waits on a condition",
            Ledger::ExDraws => "No stage on this map draws an EX stage",
            Ledger::CpuLocks => "The Super CPU may run this map",
            Ledger::Growth(_) => "This part has no growth brackets",
        }
    }

    pub fn seed(self, key: u32, presets: &[String]) -> Vec<String> {
        match self {
            Ledger::StageOption => {
                let mut cells = vec![0.to_string(); STAGE_OPTION_WIDTH];

                cells[KEY] = key.to_string();
                cells[CROWN] = EVERY.to_string();
                cells[STAGE] = EVERY.to_string();
                cells.push(String::new());

                cells
            }
            Ledger::FixedFormation => {
                let mut cells: Vec<String> = (0..FORMATION_WIDTH).map(|column| self.blank(column)).collect();

                cells[KEY] = key.to_string();

                if let Some(first) = presets.first() {
                    first.clone_into(&mut cells[FORMATION_PRESET]);
                }

                cells
            }
            Ledger::StageDraws => {
                let mut cells = vec![0.to_string(); DRAW_WIDTH];

                cells[KEY] = key.to_string();
                cells.push(String::new());

                cells
            }
            Ledger::CpuLocks => vec![0.to_string(), key.to_string()],
            Ledger::ExDraws => vec![
                EX_RATE_DEFAULT.to_owned(),
                key.to_string(),
                0.to_string(),
                0.to_string(),
                EX_RATE_DEFAULT.to_owned(),
            ],
            Ledger::StageLimits => {
                let mut cells = vec![0.to_string(); LIMIT_WIDTH];

                cells[KEY] = key.to_string();

                cells
            }
            Ledger::Checkpoints => {
                let mut cells: Vec<String> = (0..CHECKPOINT_WIDTH).map(|column| self.blank(column)).collect();

                cells[KEY] = key.to_string();

                cells
            }
            Ledger::Growth(_) => {
                let mut cells = vec![0.to_string(); GROWTH_WIDTH];

                cells[KEY] = key.to_string();

                cells
            }
        }
    }
}

pub const EVERY: i32 = -1;

const KEY: usize = 0;

pub const CROWN: usize = 1;

pub const STAGE: usize = 2;

const STAGE_OPTION_WIDTH: usize = 9;

const FORMATION_WIDTH: usize = 5;

pub const FORMATION_PRESET: usize = 3;

const FORMATION_FIELDS: [&str; FORMATION_WIDTH] = ["MapID", "Level", "StageNo", "PresetFileName", "MEMO"];

const DRAW_WIDTH: usize = 5;

const DRAW_FIELDS: [&str; DRAW_WIDTH] = ["map_id", "first_stage", "last_stage", "first_layout", "last_layout"];

const CHECKPOINT_WIDTH: usize = 4;

const CHECKPOINT_FIELDS: [&str; CHECKPOINT_WIDTH] = ["map_id", "stage", "skip_limit", "message_label"];

const LIMIT_WIDTH: usize = 3;

const LIMIT_FIELDS: [&str; LIMIT_WIDTH] = ["map_id", "stage", "condition"];

const EX_WIDTH: usize = 9;

pub(super) const EX_MAP: usize = 1;

pub const EX_FIRST_PAIR: usize = 3;

const EX_RATE_DEFAULT: &str = "100";

const EX_FIELDS: [&str; EX_WIDTH] = ["rate", "map_id", "stage", "group_1", "chance_1", "group_2", "chance_2", "group_3", "chance_3"];

const LOCK_WIDTH: usize = 2;

const LOCK_MAP: usize = 1;

const LOCK_FIELDS: [&str; LOCK_WIDTH] = ["message_type", "map_id"];

const GROWTH_WIDTH: usize = 6;

const GROWTH_FIELDS: [&str; GROWTH_WIDTH] = ["id", "type", "lv2", "value1", "value2", "easing"];

const STAGE_OPTION_FIELDS: [&str; STAGE_OPTION_WIDTH] = [
    "map_id",
    "target_crowns",
    "target_stage",
    "rarity_mask",
    "deploy_limit",
    "allowed_rows",
    "min_cost",
    "max_cost",
    "charagroup_id",
];

pub const FORMATION_MEMO: usize = 4;

pub const CHECKPOINT_MESSAGE: usize = 3;

#[derive(Clone, PartialEq)]
pub struct Plan {
    pub ledger: Ledger,
    pub label: String,
    pub file: String,
    pub game: PathBuf,
    pub target_mod: String,
    pub key: u32,
    pub stages: Vec<(u32, String)>,
    pub presets: Vec<String>,
    pub effects: Vec<(i32, String)>,
    pub values: EditorMode,
}

pub struct Seed {
    pub ledger: Ledger,
    pub label: String,
    pub file: String,
    pub game: PathBuf,
    pub target_mod: String,
    pub key: u32,
    pub stages: Vec<(u32, String)>,
    pub presets: Vec<String>,
    pub effects: Vec<(i32, String)>,
    pub values: EditorMode,
}

pub fn plan(seed: Seed) -> Plan {
    let Seed { ledger, label, file, game, target_mod, key, stages, presets, effects, values } = seed;

    Plan { ledger, label, file, game, target_mod, key, stages, presets, effects, values }
}

impl Plan {
    pub fn held(&self, vfs: &Vfs) -> Option<PathBuf> {
        mods::find(vfs, &self.target_mod, Path::new(&self.file))
    }

    pub fn source(&self, vfs: &Vfs) -> PathBuf {
        self.held(vfs).unwrap_or_else(|| self.game.clone())
    }
}

pub fn keyed(line: &str, delimiter: char, column: usize) -> Option<u32> {
    let mut cells = line.split(delimiter).map(str::trim);
    let lead = cells.next()?;

    lead.parse::<i64>().ok()?;

    match column.checked_sub(1) {
        Some(rest) => cells.nth(rest)?.parse().ok(),
        None => lead.parse().ok(),
    }
}

pub fn owned(lines: &[String], key: u32, delimiter: char, column: usize) -> Vec<usize> {
    lines.iter().enumerate().filter(|(_, line)| keyed(line, delimiter, column) == Some(key)).map(|(at, _)| at).collect()
}

pub fn entry(plan: &Plan, body: &str) -> Vec<String> {
    let delimiter = Separator::detect(body).unwrap_or(Separator::Comma).char();

    let column = plan.ledger.key_column();

    body.lines().filter(|line| keyed(line, delimiter, column) == Some(plan.key)).map(str::to_owned).collect()
}

pub struct Draft {
    pub plan: Plan,
    pub read_from: PathBuf,
    pub stamp: Stamp,
    pub delimiter: char,
    pub lines: Vec<String>,
    pub rows: Vec<usize>,
    pub cells: Vec<Vec<String>>,
    pub failed: bool,
}

impl Draft {
    pub fn load(plan: Plan, vfs: &Vfs) -> Option<Draft> {
        let read_from = plan.source(vfs);

        let bytes = vfs.read(&read_from)
            .inspect_err(|err| warn!(path = %read_from.display(), "Table editor could not read the file: {}", err))
            .ok()?;

        let stamp = vfs.stamp(&read_from)?;
        let body = common::scrub(&bytes);
        let delimiter = Separator::detect(&body).unwrap_or(Separator::Comma).char();
        let lines: Vec<String> = body.lines().map(str::to_owned).collect();

        let mut draft = Draft { plan, read_from, stamp, delimiter, lines, rows: Vec::new(), cells: Vec::new(), failed: false };

        draft.index();

        Some(draft)
    }

    pub fn index(&mut self) {
        self.rows = owned(&self.lines, self.plan.key, self.delimiter, self.plan.ledger.key_column());

        let ledger = self.plan.ledger;
        let width = ledger.width();

        self.cells = self
            .rows
            .iter()
            .filter_map(|at| self.lines.get(*at))
            .map(|line| {
                let mut cells: Vec<String> = line.split(self.delimiter).map(str::to_owned).collect();

                while cells.len() < width {
                    cells.push(ledger.blank(cells.len()));
                }

                cells
            })
            .collect();
    }

    pub fn cell(&self, row: usize, column: usize) -> &str {
        self.cells.get(row).and_then(|cells| cells.get(column)).map_or("", String::as_str)
    }

    pub fn read(&self, row: usize, column: usize) -> i32 {
        self.cells
            .get(row)
            .and_then(|cells| cells.get(column))
            .and_then(|cell| cell.trim().parse().ok())
            .unwrap_or(0)
    }

    pub fn write(&mut self, row: usize, column: usize, value: String) -> bool {
        let Some(cell) = self.cells.get_mut(row).and_then(|cells| cells.get_mut(column)) else {
            return false;
        };

        if *cell == value {
            return false;
        }

        *cell = value;

        let trims = self.plan.ledger.trims();
        let delimiter = self.delimiter;

        let joined = self.cells.get(row).map(|cells| {
            let line = cells.join(&delimiter.to_string());

            match trims {
                true => line.trim_end_matches(delimiter).to_owned(),
                false => line,
            }
        });

        let (Some(line), Some(slot)) = (joined, self.rows.get(row).and_then(|at| self.lines.get_mut(*at))) else {
            return false;
        };

        *slot = line;

        true
    }

    pub fn add(&mut self) {
        let at = self.rows.last().map_or(self.lines.len(), |last| last + 1);
        let seeded = self.plan.ledger.seed(self.plan.key, &self.plan.presets).join(&self.delimiter.to_string());

        self.lines.insert(at, seeded);
        self.index();
    }

    pub fn remove(&mut self, row: usize) -> bool {
        let Some(at) = self.rows.get(row).copied() else {
            return false;
        };

        self.lines.remove(at);
        self.index();

        true
    }

    pub fn restore(&mut self, vfs: &Vfs) -> bool {
        let Ok(bytes) = vfs.read(&self.plan.game) else {
            warn!(path = %self.plan.game.display(), "Table editor could not read the vanilla file");

            return false;
        };

        let vanilla = entry(&self.plan, &common::scrub(&bytes));
        let at = self.rows.first().copied().unwrap_or(self.lines.len());

        for line in self.rows.iter().rev() {
            self.lines.remove(*line);
        }

        let at = at.min(self.lines.len());

        for (offset, line) in vanilla.into_iter().enumerate() {
            self.lines.insert(at + offset, line);
        }

        self.index();

        self.persist(vfs)
    }

    pub fn destination(&self, vfs: &Vfs) -> Option<(PathBuf, Stamp)> {
        if self.read_from != self.plan.game {
            return Some((self.read_from.clone(), self.stamp));
        }

        let path = mods::ensure_as(vfs, &self.plan.target_mod, &self.plan.game, &self.plan.file)
            .inspect_err(|err| warn!(source = %self.plan.game.display(), "Table editor could not stage the file: {}", err))
            .ok()?;

        if let Err(err) = vfs.publish(&self.plan.target_mod, &path) {
            warn!(path = %path.display(), "Table editor staged a file the index would not take: {}", err);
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
                warn!(path = %path.display(), "Table editor could not write the file: {}", err);
                self.failed = true;

                false
            }
        }
    }
}

pub fn typable(typed: &str) -> bool {
    let digits = typed.strip_prefix('-').unwrap_or(typed);

    digits.chars().all(|glyph| glyph.is_ascii_digit())
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Choice {
    pub raw: i32,
    pub label: String,
}

impl std::fmt::Display for Choice {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.label)
    }
}

pub fn fixed_crowns() -> Vec<Choice> {
    CROWN_LABELS.iter().enumerate().map(|(at, label)| Choice { raw: at as i32, label: (*label).to_owned() }).collect()
}

pub fn fixed_stages(plan: &Plan) -> Vec<Choice> {
    plan.stages.iter().map(|(stage, name)| Choice { raw: *stage as i32, label: name.clone() }).collect()
}

pub fn crowns() -> Vec<Choice> {
    let mut held = vec![Choice { raw: EVERY, label: "Every Crown".to_owned() }];

    held.extend(CROWN_LABELS.iter().enumerate().map(|(at, label)| Choice { raw: at as i32, label: (*label).to_owned() }));

    held
}

pub fn stages(plan: &Plan) -> Vec<Choice> {
    let mut held = vec![Choice { raw: EVERY, label: "Every Stage".to_owned() }];

    held.extend(plan.stages.iter().map(|(stage, name)| Choice { raw: *stage as i32, label: name.clone() }));

    held
}

pub fn mark(plan: &Plan, vfs: &Vfs, reader: &mut Reader) -> Mark {
    let Some(held) = plan.held(vfs) else {
        return Mark::Same;
    };

    let rows = |path: &Path, reader: &mut Reader| reader.text(vfs, path).map(|body| entry(plan, &body)).filter(|rows| !rows.is_empty());

    let ours = rows(&held, reader);
    let theirs = rows(&plan.game, reader);

    Mark::of(ours, theirs)
}

pub fn reset(plan: Plan, vfs: &Vfs) -> bool {
    Draft::load(plan, vfs).is_some_and(|mut draft| draft.restore(vfs))
}

fn map_stages(sources: &Sources<'_>, pick: &Pick) -> Option<(u32, Vec<(u32, String)>)> {
    let map = pick.map.as_ref()?;
    let registry = sources.registry;
    let key = registry.addresses.get(map)?.global?;

    let mut stages: Vec<(u32, String)> = registry
        .stages
        .iter()
        .filter(|(id, _)| id.category == map.category && id.map == map.map)
        .map(|(id, stage)| {
            let named = stage.name.trim();
            let label = if named.is_empty() { format!("Stage {:02}", id.stage) } else { format!("{:02} {named}", id.stage) };

            (id.stage, label)
        })
        .collect();

    stages.sort_unstable_by_key(|(stage, _)| *stage);

    Some((key, stages))
}

fn ex_groups(sources: &Sources<'_>) -> Vec<(i32, String)> {
    let Some(bytes) = sources.vault.vfs.load(tables::EX_LOTTERY_TABLE) else {
        return Vec::new();
    };

    let mut groups = Vec::new();

    for line in common::scrub(&bytes).lines() {
        let mut cells = line.split(',').map(str::trim);

        let (Some(map), Some(stage)) = (cells.next().and_then(|cell| cell.parse::<i32>().ok()), cells.next().and_then(|cell| cell.parse::<i32>().ok())) else {
            break;
        };

        let group = i32::try_from(groups.len()).unwrap_or(i32::MAX);

        groups.push((group, format!("{} {group}: {} {map}, {} {stage:02}", tables::EX_GROUP, tables::EX_MAP, tables::EX_STAGE)));
    }

    groups
}

fn growth_effects(sources: &Sources<'_>, assembly: Assembly) -> Vec<(i32, String)> {
    let names = sources.names;
    let numbered = |at: usize| i32::try_from(at).unwrap_or(i32::MAX);

    let named = |kind: usize| match assembly {
        Assembly::Cannon => base::CANNON_EFFECTS.get(kind).map(|name| (*name).to_owned()),
        Assembly::Foundation => base::foundation_effect(kind, names).map(str::to_owned),
        Assembly::Style => base::style_effect(kind, names).map(str::to_owned),
    };

    (0..).map_while(|kind| named(kind).map(|name| (numbered(kind), name))).collect()
}

pub fn planned(sources: &Sources<'_>, pick: &Pick, target: &str, kind: Ledger, values: EditorMode) -> Option<Plan> {
    let game = sources.vault.vfs.pristine(pick.file.as_str())?;

    let (key, stages) = match kind {
        Ledger::Growth(_) => (pick.key?, Vec::new()),
        Ledger::StageOption | Ledger::FixedFormation | Ledger::StageDraws | Ledger::Checkpoints | Ledger::StageLimits | Ledger::ExDraws | Ledger::CpuLocks => {
            map_stages(sources, pick)?
        }
    };

    let presets = match kind {
        Ledger::FixedFormation => {
            sources.vault.vfs.glob(tables::PRESET_PREFIX).into_iter().filter(|name| name.ends_with(tables::PRESET_EXTENSION)).map(String::from).collect()
        }
        Ledger::StageOption | Ledger::StageDraws | Ledger::Checkpoints | Ledger::StageLimits | Ledger::ExDraws | Ledger::CpuLocks | Ledger::Growth(_) => Vec::new(),
    };

    let effects = match kind {
        Ledger::Growth(assembly) => growth_effects(sources, assembly),
        Ledger::ExDraws => ex_groups(sources),
        Ledger::StageOption | Ledger::FixedFormation | Ledger::StageDraws | Ledger::Checkpoints | Ledger::StageLimits | Ledger::CpuLocks => Vec::new(),
    };

    Some(plan(Seed { ledger: kind, label: pick.label.clone(), file: pick.file.clone(), game, target_mod: target.to_owned(), key, stages, presets, effects, values }))
}

const SPAN: usize = 64;
const BITS: usize = 32;
const ADD: u32 = u32::MAX;
const REMOVE: u32 = 1 << 30;

enum Spec {
    Input(usize, &'static str),
    Pick(usize, &'static str, Vec<Choice>, Option<String>),
    Named(usize, &'static str, Vec<String>),
    Bit(u32, &'static str),
    Single(&'static str),
}

impl Draft {
    fn effects(&self) -> Vec<Choice> {
        self.plan.effects.iter().map(|(raw, label)| Choice { raw: *raw, label: label.clone() }).collect()
    }

    fn specs(&self, row: usize) -> (Vec<(&'static str, Vec<Spec>)>, &'static str) {
        let plan = &self.plan;
        let ledger = plan.ledger;

        if plan.values == EditorMode::Raw {
            let lines = (0..ledger.width())
                .step_by(RAW_COLUMNS)
                .map(|start| ("", (start..(start + RAW_COLUMNS).min(ledger.width())).map(|column| Spec::Input(column, ledger.field(column))).collect()))
                .collect();

            return (lines, "");
        }

        let staged = |column: usize, label: &'static str| Spec::Pick(column, label, fixed_stages(plan), None);

        match ledger {
            Ledger::StageOption => {
                let rarity = if self.read(row, RARITY) == 0 { "Rarities (any)" } else { "Rarities" };

                (
                    vec![
                        ("", vec![Spec::Pick(CROWN, "Crown", crowns(), None), Spec::Pick(STAGE, "Stage", stages(plan), None)]),
                        (rarity, RARITIES.iter().enumerate().map(|(bit, name)| Spec::Bit(bit as u32, name)).collect()),
                        ("", vec![Spec::Input(DEPLOY, "Deploy Limit (0 = none)"), Spec::Single("Front row only")]),
                        ("", vec![Spec::Input(MIN_COST, "Min Cost"), Spec::Input(MAX_COST, "Max Cost"), Spec::Input(GROUP, "Group ID")]),
                    ],
                    "",
                )
            }
            Ledger::FixedFormation => {
                let current = self.cell(row, FORMATION_PRESET).trim().to_owned();
                let mut presets = plan.presets.clone();

                if !current.is_empty() && !presets.contains(&current) {
                    presets.push(current);
                }

                (
                    vec![
                        ("", vec![Spec::Pick(FORMATION_CROWN, "Crown", fixed_crowns(), None), staged(FORMATION_STAGE, "Stage")]),
                        ("", vec![Spec::Named(FORMATION_PRESET, "Lineup Preset", presets)]),
                        ("", vec![Spec::Input(FORMATION_MEMO, "Memo")]),
                    ],
                    "",
                )
            }
            Ledger::StageDraws => (
                vec![
                    ("", vec![staged(DRAW_FIRST_STAGE, "From Stage"), staged(DRAW_LAST_STAGE, "To Stage")]),
                    ("", vec![Spec::Input(DRAW_FIRST_LAYOUT, "First Layout ID"), Spec::Input(DRAW_LAST_LAYOUT, "Last Layout ID")]),
                ],
                DRAW_NOTE,
            ),
            Ledger::Checkpoints => (
                vec![
                    ("", vec![staged(CHECKPOINT_STAGE, "Cleared Stage"), staged(CHECKPOINT_LIMIT, "Skip Up To")]),
                    ("", vec![Spec::Input(CHECKPOINT_MESSAGE, "Message Text Key")]),
                ],
                CHECKPOINT_NOTE,
            ),
            Ledger::StageLimits => (vec![("", vec![staged(LIMIT_STAGE, "Stage"), Spec::Input(LIMIT_CONDITION, "Unlock Condition Code")])], LIMIT_NOTE),
            Ledger::ExDraws => {
                let mut lines = vec![("", vec![Spec::Input(EX_RATE, "Chance %"), staged(EX_STAGE, "After Stage")])];

                lines.extend((0..EX_PAIRS).map(|pair| {
                    let group = EX_FIRST_PAIR + pair * 2;

                    ("", vec![Spec::Pick(group, EX_GROUP_LABELS[pair], self.effects(), Some(EX_EMPTY.to_owned())), Spec::Input(group + 1, EX_CHANCE_LABELS[pair])])
                }));

                (lines, EX_NOTE)
            }
            Ledger::CpuLocks => (vec![("", vec![Spec::Input(LOCK_MESSAGE, "Message Type")])], LOCK_NOTE),
            Ledger::Growth(_) => {
                let options = self.effects();
                let effect = match options.is_empty() {
                    true => Spec::Input(GROWTH_EFFECT, "Effect"),
                    false => Spec::Pick(GROWTH_EFFECT, "Effect", options, Some(self.read(row, GROWTH_EFFECT).to_string())),
                };

                (
                    vec![
                        ("", vec![effect, Spec::Input(GROWTH_LEVEL, "Up To Level")]),
                        ("", vec![Spec::Input(GROWTH_FROM, "From"), Spec::Input(GROWTH_TO, "To"), Spec::Input(GROWTH_EASING, "Easing")]),
                    ],
                    GROWTH_NOTE,
                )
            }
        }
    }

    fn shown(&self, row: usize, column: usize) -> String {
        match (self.plan.ledger.text(column), self.cell(row, column).trim().is_empty()) {
            (true, _) => self.cell(row, column).to_owned(),
            (false, true) => String::new(),
            (false, false) => self.read(row, column).to_string(),
        }
    }

    fn drawn(&self, row: usize, spec: &Spec) -> Node {
        let base = (row * SPAN) as u32;
        let labeled = |label: &str, control: Node| Node::column(vec![Node::label(label), control]).tag("tight fill");

        match spec {
            Spec::Input(column, label) => labeled(label, Node::input(base + *column as u32, self.shown(row, *column))),
            Spec::Pick(column, label, options, blank) => {
                let held = self.cell(row, *column).trim().parse::<i32>().ok();
                let current = options.iter().position(|choice| Some(choice.raw) == held);

                labeled(label, Node::pick(base + *column as u32, options.iter().map(|choice| choice.label.clone()).collect(), current).blanked(blank.clone().unwrap_or_default()).tag("fill"))
            }
            Spec::Named(column, label, names) => {
                let current = self.cell(row, *column).trim();

                labeled(label, Node::pick(base + *column as u32, names.clone(), names.iter().position(|name| name == current)).tag("fill"))
            }
            Spec::Bit(bit, name) => {
                let paint = if self.read(row, RARITY) & (1 << bit) != 0 { Paint::Success } else { Paint::Neutral };

                Node::button(base + BITS as u32 + bit, *name, paint).tag("fill bit")
            }
            Spec::Single(word) => Node::switch(base + ROWS as u32, self.read(row, ROWS) == 1, *word).tag("fill single"),
        }
    }
}

impl Panel for Draft {
    fn view(&self) -> View {
        let ledger = self.plan.ledger;
        let cards: Vec<Node> = (0..self.cells.len())
            .map(|row| {
                let (lines, note) = self.specs(row);
                let mut body = vec![Node::row(vec![Node::label(format!("{} {}", ledger.noun(), row + 1)).tag("fill"), Node::remove(REMOVE + row as u32)])];

                body.extend(lines.iter().map(|(title, specs)| {
                    let line = Node::row(specs.iter().map(|spec| self.drawn(row, spec)).collect());

                    match title.is_empty() {
                        true => line.tag("top"),
                        false => Node::column(vec![Node::label(*title), line.tag("bits")]).tag("tight"),
                    }
                }));

                if !note.is_empty() {
                    body.push(Node::remark(note));
                }

                Node::card(body)
            })
            .collect();
        let listing = match cards.is_empty() {
            true => Node::vacant(ledger.empty_label()),
            false => Node::column(cards),
        };

        View {
            title: self.plan.label.clone(),
            family: "ledger".to_owned(),
            failed: self.failed,
            body: Some(Node::framed(listing, vec![Node::button(ADD, ledger.add_label(), Paint::Primary)])),
            ..View::default()
        }
    }

    fn act(&mut self, vfs: &Vfs, action: Action) {
        let located = |id: u32| ((id as usize) / SPAN, (id as usize) % SPAN);
        let changed = match action {
            Action::Pressed(ADD) => {
                self.add();

                true
            }
            Action::Pressed(id) if id >= REMOVE => self.remove((id - REMOVE) as usize),
            Action::Typed(id, typed) => {
                let (row, column) = located(id);

                match self.plan.ledger.text(column) {
                    true => self.write(row, column, typed),
                    false => typable(&typed) && typed.parse::<i32>().is_ok_and(|value| self.write(row, column, value.to_string())),
                }
            }
            Action::Toggled(id) | Action::Pressed(id) => {
                let (row, column) = located(id);

                match column {
                    ROWS => self.write(row, ROWS, i32::from(self.read(row, ROWS) != 1).to_string()),
                    bit if bit >= BITS => self.write(row, RARITY, (self.read(row, RARITY) ^ (1 << (bit - BITS))).to_string()),
                    _ => false,
                }
            }
            Action::Picked(id, at) => {
                let (row, column) = located(id);
                let (lines, _) = self.specs(row);
                let value = lines.iter().flat_map(|(_, specs)| specs).find_map(|spec| match spec {
                    Spec::Pick(held, _, options, _) if *held == column => options.get(at).map(|choice| choice.raw.to_string()),
                    Spec::Named(held, _, names) if *held == column => names.get(at).cloned(),
                    _ => None,
                });

                value.is_some_and(|value| self.write(row, column, value))
            }
            Action::Given(..) | Action::Dragged(..) | Action::Rolled(..) | Action::Moved(..) | Action::Sized(..) | Action::Lapsed => false,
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
    use super::{owned, Ledger};

    #[test]
    fn a_map_owns_only_the_rows_keyed_to_it() {
        let lines: Vec<String> =
            ["//mapID,crown", "3006,0,1,61", "3007,0,1,0", "3006,-1,-1,0", "x,1"].iter().map(|line| (*line).to_owned()).collect();

        assert_eq!(owned(&lines, 3006, ',', 0), vec![1, 3]);

        // EX_group keys a row by its second cell, and its comment lines never count
        let grouped: Vec<String> = ["100,24020,0,0,1", "100,24021,0,0,1", "//24020"].iter().map(|line| (*line).to_owned()).collect();
        assert_eq!(owned(&grouped, 24020, ',', 1), vec![0]);
    }

    #[test]
    fn a_new_restriction_covers_every_crown_and_stage_and_keeps_the_trailing_cell() {
        assert_eq!(Ledger::StageOption.seed(3006, &[]).join(","), "3006,-1,-1,0,0,0,0,0,0,");
    }
}
