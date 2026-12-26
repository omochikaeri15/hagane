use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use emulator::runtime::{BATTLE_ITEMS, BattleOptions, CatGod, PartLevels, RoguelikePicks, RosterPick, Setup, SetupUnit, StageEntry, StageVariant, TECH_COUNT, TREASURE_CHAPTERS, TREASURE_STAGES, TechLevel, TutorialFlags};

use foundry::domains::sandbox::purpose::Reason;
use foundry::domains::sandbox::snag::Snag;
use foundry::domains::sandbox::replay::{Rack, Save};
use foundry::domains::settings::{CombatLook, ReplaySource, SavedBcvName};

use crate::systems::host::{Action, Diagnostics, Frame, Lag, Phase, Touch};

use super::bulk;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VariantWire {
    Plain,
    Outbreak,
    Invasion,
    ZombieInvasion,
    ExInvasion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageWire {
    pub map_id: i32,
    pub stage: i32,
    pub layout: Option<i32>,
    pub crown: i32,
    pub dungeon_stage: Option<i32>,
    pub variant: VariantWire,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitWire {
    pub unit: i32,
    pub form: i32,
    pub level: u32,
    pub plus: u32,
    pub talents: Vec<(i32, i32)>,
    pub orbs: Vec<(i32, i32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CatGodWire {
    Absent,
    Present,
    Discounted,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupWire {
    pub stage: StageWire,
    pub lineup: Vec<UnitWire>,
    pub tech: Vec<(u32, u32)>,
    pub treasures: Vec<Vec<i32>>,
    pub cannon: i32,
    pub style: i32,
    pub foundation: i32,
    pub parts: Vec<(i32, i32, i32, i32)>,
    pub items: Vec<bool>,
    pub speed_engaged: bool,
    pub altar: Option<i32>,
    pub cat_god: CatGodWire,
    pub tutorial: [bool; 5],
    pub war_funds: i32,
    pub expenses: i32,
    pub roster: Vec<(bool, i32)>,
    pub bonuses: Vec<(i32, i32)>,
    pub run_cannon: i32,
    pub run_registered: Vec<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OptionsWire {
    pub music: i32,
    pub effects: i32,
    pub two_rows: bool,
    pub vibrate: bool,
}

impl From<BattleOptions> for OptionsWire {
    fn from(options: BattleOptions) -> Self {
        Self { music: options.music, effects: options.effects, two_rows: options.two_rows, vibrate: options.vibrate }
    }
}

impl From<OptionsWire> for BattleOptions {
    fn from(wire: OptionsWire) -> Self {
        Self { music: wire.music, effects: wire.effects, two_rows: wire.two_rows, vibrate: wire.vibrate }
    }
}

impl From<StageEntry> for StageWire {
    fn from(entry: StageEntry) -> Self {
        let variant = match entry.variant {
            StageVariant::Plain => VariantWire::Plain,
            StageVariant::Outbreak => VariantWire::Outbreak,
            StageVariant::Invasion => VariantWire::Invasion,
            StageVariant::ZombieInvasion => VariantWire::ZombieInvasion,
            StageVariant::ExInvasion => VariantWire::ExInvasion,
        };

        Self { map_id: entry.map_id, stage: entry.stage, layout: entry.layout, crown: entry.crown, dungeon_stage: entry.dungeon_stage, variant }
    }
}

impl From<StageWire> for StageEntry {
    fn from(wire: StageWire) -> Self {
        let variant = match wire.variant {
            VariantWire::Plain => StageVariant::Plain,
            VariantWire::Outbreak => StageVariant::Outbreak,
            VariantWire::Invasion => StageVariant::Invasion,
            VariantWire::ZombieInvasion => StageVariant::ZombieInvasion,
            VariantWire::ExInvasion => StageVariant::ExInvasion,
        };

        Self { map_id: wire.map_id, stage: wire.stage, layout: wire.layout, crown: wire.crown, dungeon_stage: wire.dungeon_stage, variant }
    }
}

impl From<&Setup> for SetupWire {
    fn from(setup: &Setup) -> Self {
        Self {
            stage: setup.stage.into(),
            lineup: setup
                .lineup
                .iter()
                .map(|unit| UnitWire { unit: unit.unit, form: unit.form, level: unit.level, plus: unit.plus, talents: unit.talents.clone(), orbs: unit.orbs.clone() })
                .collect(),
            tech: setup.tech.iter().map(|tech| (tech.level, tech.plus)).collect(),
            treasures: setup.treasures.iter().map(|chapter| chapter.to_vec()).collect(),
            cannon: setup.cannon,
            style: setup.style,
            foundation: setup.foundation,
            parts: setup.parts.iter().map(|(part, levels)| (*part, levels.cannon, levels.foundation, levels.style)).collect(),
            items: setup.items.to_vec(),
            speed_engaged: setup.speed_engaged,
            altar: setup.altar,
            cat_god: match setup.cat_god {
                CatGod::Absent => CatGodWire::Absent,
                CatGod::Present => CatGodWire::Present,
                CatGod::Discounted => CatGodWire::Discounted,
            },
            tutorial: [setup.tutorial.battle_cleared, setup.tutorial.deck_seen, setup.tutorial.two_rows_seen, setup.tutorial.cat_god_seen, setup.tutorial.shop_seen],
            war_funds: setup.war_funds,
            expenses: setup.expenses,
            roster: setup
                .roguelike
                .roster
                .iter()
                .map(|pick| match pick {
                    RosterPick::Starter(unit) => (true, *unit),
                    RosterPick::Recruit(chara) => (false, *chara),
                })
                .collect(),
            bonuses: setup.roguelike.buffs.clone(),
            run_cannon: setup.roguelike.cannon,
            run_registered: setup.roguelike.registered.clone(),
        }
    }
}

impl From<SetupWire> for Setup {
    fn from(wire: SetupWire) -> Self {
        let mut setup = Setup { stage: wire.stage.into(), ..Setup::default() };

        setup.lineup = wire
            .lineup
            .into_iter()
            .map(|unit| SetupUnit { unit: unit.unit, form: unit.form, level: unit.level, plus: unit.plus, talents: unit.talents, orbs: unit.orbs })
            .collect();

        for (slot, (level, plus)) in wire.tech.into_iter().take(TECH_COUNT).enumerate() {
            setup.tech[slot] = TechLevel { level, plus };
        }

        for (chapter, levels) in wire.treasures.into_iter().take(TREASURE_CHAPTERS).enumerate() {
            for (stage, level) in levels.into_iter().take(TREASURE_STAGES).enumerate() {
                setup.treasures[chapter][stage] = level;
            }
        }

        setup.cannon = wire.cannon;
        setup.style = wire.style;
        setup.foundation = wire.foundation;
        setup.parts = wire.parts.into_iter().map(|(part, cannon, foundation, style)| (part, PartLevels { cannon, foundation, style })).collect::<BTreeMap<_, _>>();

        for (slot, stocked) in wire.items.into_iter().take(BATTLE_ITEMS).enumerate() {
            setup.items[slot] = stocked;
        }

        setup.speed_engaged = wire.speed_engaged;
        setup.altar = wire.altar;
        setup.cat_god = match wire.cat_god {
            CatGodWire::Absent => CatGod::Absent,
            CatGodWire::Present => CatGod::Present,
            CatGodWire::Discounted => CatGod::Discounted,
        };
        setup.tutorial = TutorialFlags {
            battle_cleared: wire.tutorial[0],
            deck_seen: wire.tutorial[1],
            two_rows_seen: wire.tutorial[2],
            cat_god_seen: wire.tutorial[3],
            shop_seen: wire.tutorial[4],
        };
        setup.war_funds = wire.war_funds;
        setup.expenses = wire.expenses;
        setup.roguelike = RoguelikePicks {
            roster: wire.roster.into_iter().map(|(starter, id)| if starter { RosterPick::Starter(id) } else { RosterPick::Recruit(id) }).collect(),
            buffs: wire.bonuses,
            cannon: wire.run_cannon,
            registered: wire.run_registered,
        };

        setup
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ReelWire {
    Latest,
    Held,
    Stored(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Pick {
    Latest,
    Stored(u32),
}

impl Pick {
    pub fn reel(self) -> ReelWire {
        match self {
            Pick::Latest => ReelWire::Latest,
            Pick::Stored(id) => ReelWire::Stored(id),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ShelfCommand {
    List,
    Save { naming: SavedBcvName, folder: String },
    CreateFolder { parent: String, limit: Option<u32> },
    Rename { path: String, name: String },
    Move { item: String, folder: String, limit: Option<u32> },
    Remove(String),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Shelved {
    pub rack: Rack,
    pub landed: Option<String>,
    pub refused: Option<String>,
    pub lasting: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recorded {
    pub save: Save,
    pub frames: usize,
    pub assets: usize,
    pub bytes: u64,
    pub uploaded: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Launch {
    pub setup: SetupWire,
    pub options: OptionsWire,
    pub phone: bool,
    pub width: f32,
    pub height: f32,
    pub prefixes: Vec<Box<str>>,
    pub pools: Vec<Box<str>>,
    pub priority: Vec<String>,
    pub record: bool,
    pub app: String,
    pub map: String,
    pub stage: String,
    pub collision: Option<CombatLook>,
    pub guarded: bool,
    pub auto_save: Option<SavedBcvName>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum BattleCommand {
    Prepare { fonts: Vec<Box<str>> },
    Start(Box<Launch>),
    Watch { reel: ReelWire, checked: bool, source: ReplaySource, phone: bool, width: f32, height: f32, priority: Vec<String>, collision: Option<CombatLook> },
    Latest,
    Inspect(u32),
    Export(Pick),
    Upload {
        name: String,
        folder: String,
        #[serde(with = "bulk::bytes")]
        bytes: Vec<u8>,
    },
    DeleteLatest,
    Shelf(ShelfCommand),
    ExportVideo(Box<Filming>),
    AbortVideo,
    Film { pick: Pick, source: ReplaySource, priority: Vec<String>, collision: Option<CombatLook> },
    Roll(u32),
    Unroll,
    Stop,
    Forget,
    Resume,
    Proceed,
    Abandon,
    Halt,
    Restart,
    Touches(Vec<Touch>),
    Key(Action, bool),
    Resize(f32, f32),
    Phone(bool),
    Volumes(i32, i32),
    Lag(Lag),
    Collision(Option<CombatLook>),
    Presented,
    Resend,
    Turned(bool),
    Diagnose(bool),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum AudioCommand {
    Effect {
        clip: Box<str>,
        channels: u16,
        rate: u32,
        #[serde(with = "bulk::floats")]
        samples: Vec<f32>,
    },
    Track {
        clip: Box<str>,
        #[serde(with = "bulk::shared")]
        bytes: Arc<[u8]>,
    },
    Start { voice: u32, clip: Box<str>, looped: bool, level: f32 },
    Level { voice: u32, level: f32 },
    Stop { voice: u32 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SheetWire {
    pub name: Box<str>,
    pub width: u32,
    pub height: u32,
    #[serde(with = "bulk::shared")]
    pub pixels: Arc<[u8]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Filming {
    pub pick: Pick,
    pub name: String,
    pub source: ReplaySource,
    pub priority: Vec<String>,
    pub quality: u32,
    pub compression: u32,
    pub collision: Option<CombatLook>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rolled {
    pub size: (u32, u32),
    pub frames: Vec<Frame>,
    pub sheets: Vec<SheetWire>,
    pub audio: Vec<(u32, AudioCommand)>,
    pub played: usize,
    pub total: usize,
    pub over: bool,
    pub failure: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Filmed {
    Done,
    Aborted,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Standing {
    pub phase: Phase,
    pub covered: bool,
    pub surfaced: bool,
    pub watching: bool,
    pub purpose: Option<Reason>,
    pub snagged: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum BattleEvent {
    Standing(Standing),
    Frame(Frame),
    Sheets(Vec<SheetWire>, Vec<Box<str>>),
    Audio(Vec<AudioCommand>),
    Options(OptionsWire),
    Diagnostics(Diagnostics),
    Failure(String),
    Snag(Box<Snag>),
    Warming { done: usize, total: usize },
    Latest(Option<Box<Recorded>>),
    Inspected(u32, Option<Box<Recorded>>),
    Shelf(Box<Shelved>),
    Exporting(f32),
    Exported(#[serde(with = "bulk::outcome")] Result<Vec<u8>, String>),
    Uploading(f32),
    Uploaded(Result<(), String>),
    Rolled(Box<Rolled>),
    Rendering(f32),
    Sounding(f32),
    Filmed(Filmed),
    Foreign(String),
    Rejected(String),
    Cut,
}

pub type BattleWatch = Box<dyn Fn(BattleEvent)>;
