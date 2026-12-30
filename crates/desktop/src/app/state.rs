use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use codex::chapter::Category;

use foundry::common::files::io::json;
use foundry::common::game::region::Region;
use foundry::systems::animation::export::ExportFormat;
use foundry::systems::loadout::{Action, Export, Format};
use foundry::systems::animation::Placement;
use foundry::domains::import::ImportSubTab;
use foundry::domains::seedtrack::{Aim, Priority, Pull, Reserve, Resource, Shortfall};
use foundry::domains::stage::{GlobalMapId, GlobalStageId};

use crate::domains::files::Mode;
use crate::systems::host::Lag;
use crate::widget::popup::StoredSize;

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AppState {
    pub(crate) cat: CatListState,
    pub(crate) enemy: EnemyListState,
    pub(crate) stage: StageListState,
    pub(crate) mods: ModsListState,
    pub(crate) files: FilesState,
    pub(crate) data: GameDataState,
    pub(crate) animation: AnimState,
    pub(crate) background: BackgroundState,
    pub(crate) studio: StudioState,
    pub(crate) notice: NoticeState,
    pub(crate) help: HelpState,
    pub(crate) sandbox: SandboxState,
    pub(crate) seedtrack: SeedtrackState,
    pub(crate) source: SourceState,
    pub(crate) popups: BTreeMap<String, StoredSize>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub(crate) struct StudioState {
    pub name: String,
    pub sheet: Option<PathBuf>,
    pub cuts: Option<PathBuf>,
    pub model: Option<PathBuf>,
    pub anims: Vec<PathBuf>,
    pub sealed: bool,
    pub target_mod: Option<String>,
    pub atlas: bool,
    #[serde(alias = "clip")]
    pub motion: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub(crate) struct SourceState {
    pub agreement: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub(crate) struct NoticeState {
    pub acknowledged: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SandboxVolume {
    Off,
    Low,
    #[default]
    Medium,
    High,
}

impl SandboxVolume {
    pub const ALL: [Self; 4] = [Self::Off, Self::Low, Self::Medium, Self::High];

    pub fn percent(self) -> i32 {
        match self {
            Self::Off => 0,
            Self::Low => 20,
            Self::Medium => 50,
            Self::High => 100,
        }
    }

    pub fn nearest(percent: i32) -> Self {
        Self::ALL
            .into_iter()
            .min_by_key(|step| (step.percent() - percent).abs())
            .unwrap_or_default()
    }
}

impl std::fmt::Display for SandboxVolume {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Off => "Off",
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
        })
    }
}

pub(crate) const QUALITY_RANGE: std::ops::RangeInclusive<u8> = 15..=100;
pub(crate) const QUALITY_STEP: u8 = 5;
const QUALITY_PRESETS: [u8; 6] = [15, 25, 35, 50, 70, 100];
const CPU_QUALITY: u8 = 35;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SandboxDevice {
    #[default]
    Tablet,
    Phone,
}

impl SandboxDevice {
    pub const ALL: [Self; 2] = [Self::Tablet, Self::Phone];
}

impl std::fmt::Display for SandboxDevice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Tablet => "Tablet",
            Self::Phone => "Phone",
        })
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SandboxScaling {
    #[default]
    Stretch,
    Pad,
}

impl SandboxScaling {
    pub const ALL: [Self; 2] = [Self::Stretch, Self::Pad];
}

impl std::fmt::Display for SandboxScaling {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Stretch => "Stretch",
            Self::Pad => "Pad",
        })
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SandboxTab {
    #[default]
    Lineup,
    Stage,
    Config,
    Replay,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SandboxPanel {
    #[default]
    Settings,
    Treasure,
    Tech,
    Base,
    Items,
    Gimmick,
    Invasions,
    Tutorial,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub(crate) struct SandboxState {
    pub agreement: String,
    pub purpose: String,
    pub tab: SandboxTab,
    pub panel: SandboxPanel,
    pub roster: foundry::domains::sandbox::Roster,
    pub config: foundry::domains::sandbox::Config,
    pub list_scroll_offset: f32,
    pub search_query: String,
    pub music_volume: i32,
    pub effects_volume: i32,
    pub two_rows: bool,
    pub vibrate: bool,
    pub device: SandboxDevice,
    pub usable_items: [bool; 6],
    pub image_quality: Option<u8>,
    pub scaling: Option<SandboxScaling>,
    pub lag: Option<Lag>,
    pub show_collision: bool,
    pub lineup_action: Action,
    pub replay_action: Action,
    pub replay_format: Format,
}

impl Default for SandboxState {
    fn default() -> Self {
        Self {
            agreement: String::new(),
            purpose: String::new(),
            tab: SandboxTab::default(),
            panel: SandboxPanel::default(),
            roster: foundry::domains::sandbox::Roster::default(),
            config: foundry::domains::sandbox::Config::default(),
            list_scroll_offset: 0.0,
            search_query: String::new(),
            music_volume: SandboxVolume::Medium.percent(),
            effects_volume: SandboxVolume::Medium.percent(),
            two_rows: false,
            vibrate: false,
            device: SandboxDevice::default(),
            usable_items: [true; 6],
            image_quality: None,
            scaling: None,
            lag: None,
            show_collision: false,
            lineup_action: Action::default(),
            replay_action: Action::default(),
            replay_format: Format::default(),
        }
    }
}

impl SandboxState {
    pub fn quality(&self) -> u8 {
        self.image_quality.unwrap_or(*QUALITY_RANGE.end()).clamp(*QUALITY_RANGE.start(), *QUALITY_RANGE.end())
    }

    pub fn scaling(&self) -> SandboxScaling {
        self.scaling.unwrap_or_default()
    }

    pub fn lag(&self) -> Lag {
        self.lag.unwrap_or_default()
    }

    pub fn settle_display(&mut self, cpu: bool) {
        let (quality, scaling, lag) = if cpu {
            (CPU_QUALITY, SandboxScaling::Pad, Lag::CatchUp)
        } else {
            (*QUALITY_RANGE.end(), SandboxScaling::Stretch, Lag::Slowdown)
        };

        self.image_quality.get_or_insert(quality);
        self.scaling.get_or_insert(scaling);
        self.lag.get_or_insert(lag);
    }

    pub fn render_scale(&self) -> f32 {
        f32::from(self.quality()) / f32::from(*QUALITY_RANGE.end())
    }

    pub fn native(&self) -> bool {
        self.quality() >= *QUALITY_RANGE.end()
    }

    pub fn padded(&self) -> bool {
        !self.native() && self.scaling() == SandboxScaling::Pad
    }

    pub fn cycle_quality(&mut self) {
        let current = self.quality();

        self.image_quality = Some(QUALITY_PRESETS.into_iter().find(|preset| *preset > current).unwrap_or(*QUALITY_RANGE.start()));
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub(crate) struct SeedtrackState {
    pub region: Option<Region>,
    pub others: BTreeMap<Region, SeedtrackSpace>,
    #[serde(flatten)]
    pub space: SeedtrackSpace,
}

fn each<'de, D: Deserializer<'de>, T: Serialize + DeserializeOwned + Default>(deserializer: D) -> Result<Vec<T>, D::Error> {
    let held = Vec::<Value>::deserialize(deserializer)?;

    Ok(held.into_iter().filter_map(json::mended).collect())
}

#[derive(Serialize, Deserialize, Clone, Default, PartialEq)]
#[serde(default)]
pub(crate) struct SeedtrackSpace {
    pub seed: String,
    pub banner: Option<(u32, i64)>,
    pub owned: BTreeSet<u32>,
    #[serde(deserialize_with = "each")]
    pub starts: Vec<SeedStart>,
    pub current: Option<usize>,
    pub length: Option<usize>,
    pub forced: BTreeSet<(u32, i64)>,
    #[serde(deserialize_with = "each")]
    pub plans: Vec<SeedPlan>,
    pub plan: Option<usize>,
    pub future: u32,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NewUnits {
    #[default]
    Ignore,
    Pursue,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlanMode {
    Manual,
    #[default]
    Automatic,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub(crate) struct SeedPlan {
    pub id: u32,
    pub name: String,
    pub cat_food: String,
    pub tickets: String,
    pub half_elevens: u32,
    pub half_singles: u32,
    pub platinum: String,
    pub legend: String,
    pub platinum_dodges: String,
    pub legend_dodges: String,
    pub mode: PlanMode,
    pub priority: Priority,
    pub reserve: Reserve,
    pub aim: Aim,
    pub new_units: NewUnits,
    pub limit: String,
    pub from: String,
    pub until: String,
    pub range: String,
    pub targets: BTreeMap<u32, u32>,
    pub result: Option<PlanResult>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct PlanResult {
    pub seed: u32,
    pub last: Option<u32>,
    pub steps: Vec<PlanStep>,
    pub shortfall: Option<Shortfall>,
    pub rows: usize,
    pub limit: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct PlanStep {
    pub banner: (u32, i64),
    pub pull: Pull,
    pub at: i64,
    pub rolls: Vec<(usize, u32)>,
    pub next: usize,
    #[serde(default)]
    pub paid: Option<Resource>,
}

#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Eq)]
#[serde(default)]
pub(crate) struct SeedStart {
    pub name: String,
    pub seed: u32,
    pub steps: Vec<SeedStep>,
    pub at: usize,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SeedStep {
    pub unit: u32,
    pub seed: u32,
    #[serde(default)]
    pub cells: u32,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub(crate) struct HelpState {
    pub active_page: usize,
    pub scroll_offset: f32,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub(crate) struct ModsListState {
    pub selected_mod: Option<String>,
    pub search_query: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub(crate) struct FilesState {
    pub mount: Option<String>,
    pub mode: Mode,
    pub search_query: String,
    pub selected_file: Option<PathBuf>,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub(crate) struct CatListState {
    pub list_scroll_offset: f32,
    pub selected_cat: Option<u32>,
    pub selected_form: usize,
    pub search_query: String,
    pub talent_levels: HashMap<u32, HashMap<u8, u8>>,
    pub talent_history: VecDeque<u32>,
    pub current_level: i32,
    pub level_input: String,
    pub versus: bool,
    pub export_action: Action,
    pub export_format: Export,
}

impl Default for CatListState {
    fn default() -> Self {
        Self {
            list_scroll_offset: 0.0,
            selected_cat: None,
            selected_form: 0,
            search_query: String::new(),
            talent_levels: HashMap::new(),
            talent_history: VecDeque::new(),
            current_level: 1,
            level_input: String::from("1"),
            versus: false,
            export_action: Action::default(),
            export_format: Export::default(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub(crate) struct EnemyListState {
    pub list_scroll_offset: f32,
    pub selected_enemy: Option<u32>,
    pub search_query: String,
    pub versus: bool,
    pub export_action: Action,
    pub export_format: Export,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub(crate) struct StageListState {
    pub selected_category: Option<Category>,
    pub selected_map: Option<GlobalMapId>,
    pub selected_stage: Option<GlobalStageId>,
    pub selected_crown: u8,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub(crate) struct GameDataState {
    pub adb_import_type_idx: usize,
    pub adb_region_idx: usize,
    pub selected_import: Option<ImportSubTab>,
}

impl Default for GameDataState {
    fn default() -> Self {
        Self {
            adb_import_type_idx: 0,
            adb_region_idx: 4,
            selected_import: None,
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub(crate) struct AnimState {
    pub last_export_format: ExportFormat,
    pub last_export_quality: Option<i32>,
    pub last_export_compression: Option<i32>,
    pub controls_expanded: bool,
    pub export_background: bool,
    pub include_debug: bool,
    pub placement: Placement,
    pub pan: (f32, f32),
    pub zoom: f32,
}

impl Default for AnimState {
    fn default() -> Self {
        Self {
            last_export_format: ExportFormat::Gif,
            last_export_quality: None,
            last_export_compression: None,
            controls_expanded: true,
            export_background: false,
            include_debug: false,
            placement: Placement::default(),
            pan: (0.0, 0.0),
            zoom: 1.0,
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub(crate) struct BackgroundState {
    pub last_export_format: ExportFormat,
    pub last_export_quality: Option<i32>,
    pub last_export_compression: Option<i32>,
    pub controls_expanded: bool,
}

impl Default for BackgroundState {
    fn default() -> Self {
        Self {
            last_export_format: ExportFormat::Gif,
            last_export_quality: None,
            last_export_compression: None,
            controls_expanded: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_file_from_before_the_shared_camera_still_opens_at_a_usable_zoom() {
        // A zoom of zero would deserialize as a blank viewport rather than a default one.
        let held: AnimState = serde_json::from_str(r#"{"controls_expanded":true}"#).expect("it loads");

        assert_eq!(held.zoom, 1.0);
        assert_eq!(held.pan, (0.0, 0.0));
    }

    #[test]
    fn a_state_file_from_before_the_debug_export_leaves_it_switched_off() {
        // It opts a render into drawing overlays, so it has to default to off for
        // everyone who never asked for it, however old their state file is.
        let held: AnimState = serde_json::from_str(r#"{"controls_expanded":true}"#).expect("it loads");

        assert!(!held.include_debug);

        let held: AnimState = serde_json::from_str(r#"{"include_debug":true}"#).expect("it loads");

        assert!(held.include_debug, "and a deliberate choice round-trips");
    }

    #[test]
    fn the_background_preference_survives_a_restart_transparent_by_default() {
        let held: AnimState = serde_json::from_str(r#"{"controls_expanded":true}"#).expect("it loads");

        assert!(!held.export_background, "a format that can hold alpha still exports with it");

        let held: AnimState = serde_json::from_str(r#"{"export_background":true}"#).expect("it loads");

        assert!(held.export_background);
    }

    #[test]
    fn a_saved_offset_row_is_dropped_so_the_placement_default_wins() {
        // Older builds persisted the bare view as `offset_row: null`, and a null that
        // survives means the viewer keeps showing a placement the engine never draws.
        let held: AnimState = serde_json::from_str(r#"{"offset_row":null}"#).expect("it loads");

        assert_eq!(held.placement, Placement::Row(0));

        let held: AnimState = serde_json::from_str(r#"{"placement":"Bare"}"#).expect("it loads");

        assert_eq!(held.placement, Placement::Bare, "a deliberate choice still round-trips");
    }

    #[test]
    fn hardware_defaults_fill_in_once_and_never_override_a_choice() {
        // A fresh install drawn on the CPU starts low and padded.
        let mut fresh = SandboxState::default();
        fresh.settle_display(true);
        assert_eq!((fresh.quality(), fresh.scaling(), fresh.lag()), (35, SandboxScaling::Pad, Lag::CatchUp));

        // Settling again on better hardware later must not undo the first pick.
        fresh.settle_display(false);
        assert_eq!((fresh.quality(), fresh.scaling(), fresh.lag()), (35, SandboxScaling::Pad, Lag::CatchUp));

        // A GPU install keeps the game's own slowdown.
        let mut gpu = SandboxState::default();
        gpu.settle_display(false);
        assert_eq!(gpu.lag(), Lag::Slowdown);

        // A save from before this existed already holds a choice, so it is left alone.
        let mut saved: SandboxState = serde_json::from_str(r#"{"image_quality":100,"scaling":"Stretch"}"#).expect("it loads");
        saved.settle_display(true);
        assert_eq!((saved.quality(), saved.scaling()), (100, SandboxScaling::Stretch));

        // Lag came later than that save, so it still gets the CPU default.
        assert_eq!(saved.lag(), Lag::CatchUp);
    }

    // Seedtrack data saved before regions existed reads back as the active workspace.
    #[test]
    fn an_old_seedtrack_save_becomes_the_active_workspace() {
        let held: SeedtrackState = serde_json::from_str(r#"{"seed":"123","owned":[5,9]}"#).expect("it loads");

        assert_eq!(held.space.seed, "123");
        assert!(held.space.owned.contains(&9));
        assert!(held.region.is_none() && held.others.is_empty());
    }

    #[test]
    fn each_region_keeps_its_own_workspace() {
        let mut held = SeedtrackState { region: Some(Region::Ja), ..SeedtrackState::default() };

        held.space.seed = "1".to_owned();
        held.others.insert(Region::En, SeedtrackSpace { seed: "2".to_owned(), ..SeedtrackSpace::default() });

        let back: SeedtrackState = serde_json::from_str(&serde_json::to_string(&held).expect("it saves")).expect("it loads");

        assert_eq!(back.region, Some(Region::Ja));
        assert_eq!(back.space.seed, "1");
        assert_eq!(back.others.get(&Region::En).map(|space| space.seed.as_str()), Some("2"));
    }

    // One plan the current build cannot fully read keeps what it can, and never takes the others with it.
    #[test]
    fn an_unreadable_plan_does_not_take_the_others_with_it() {
        let saved = r#"{"plans":[
            {"id":1,"name":"Old","mode":"Assisted","targets":{"44":1}},
            {"id":2,"name":"Broken steps","result":{"seed":5,"steps":[{"pull":"Sideways"}]}},
            {"id":3,"name":"Fine","mode":"Manual"}
        ]}"#;
        let held: SeedtrackState = serde_json::from_str(saved).expect("it loads");
        let names: Vec<&str> = held.space.plans.iter().map(|plan| plan.name.as_str()).collect();

        assert_eq!(names, ["Old", "Broken steps", "Fine"]);
        assert_eq!(held.space.plans[0].targets.get(&44), Some(&1));
        assert!(held.space.plans[1].result.is_none());
        assert_eq!(held.space.plans[2].mode, PlanMode::Manual);
    }
}
