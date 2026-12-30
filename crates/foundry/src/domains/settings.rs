#[cfg(feature = "disk")]
pub mod desktop;
pub mod lang;
pub mod nightly;
#[cfg(any(feature = "import", feature = "mods"))]
pub mod pem;
#[cfg(feature = "source")]
pub mod source;

#[cfg(feature = "disk")]
use std::fs;
use std::fmt;
#[cfg(feature = "disk")]
use std::path::Path;

use indexmap::IndexMap;
use md5::{Digest, Md5};
use codex::common::Region;
use codex::graphics::tools::crash::Side;
use serde::{Deserialize, Serialize};
#[cfg(feature = "disk")]
use tracing::{info, warn};

#[cfg(feature = "disk")]
use crate::common::files::io::json;
use crate::common::text::keys::sanitize;
use crate::systems::animation::Loop;
use crate::systems::combat::Bodies;
use crate::systems::treasure;

const EXPECTED_HASHES: [(&str, &str); 4] = [
    ("bac299d3cf278544782427ff7c71ef58", "6910fae125547fd957a505c67e1c72bd"),
    ("b9e48b02312e5b3dd60194a03157d70c", "45cad482726268e341f5759230ce8cff"),
    ("264a0ffd5f69d257284b93ae881ce2b6", "213cecb58af008964303ecb2cf0f5373"),
    ("3d22eafdcc4fc2a1379b103970b36217", "4cacdb0839634116caaf0b966638865b"),
];

const CLOUD_HASHES: [&str; 3] = ["4218bc07876ca277d1ad239316415e64", "f65c6598151db27851a55c4d4d3265e5", "363cf017fb0ff10e3c8cf167bb0fb018"];

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum VideoFormat {
    #[default]
    Mp4,
    Mkv,
    Webm,
}

impl VideoFormat {
    pub const ALL: [Self; 3] = [Self::Mp4, Self::Mkv, Self::Webm];

    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mkv => "mkv",
            Self::Webm => "webm",
        }
    }
}

impl fmt::Display for VideoFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Mp4 => "MP4",
            Self::Mkv => "MKV",
            Self::Webm => "WebM",
        })
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Stamp {
    pub id: String,
    pub modified: String,
    pub size: u64,
    pub tag: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum UpdateMode {
    #[default]
    Prompt,
    Ignore,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Default, Debug)]
pub enum SidebarBehavior {
    #[default]
    Cover,
    Push,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct StageDataSettings {
    pub sidebar_behavior: SidebarBehavior,
    pub show_invalid_stages: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum UnitOrder {
    #[default]
    Guide,
    Release,
}

impl UnitOrder {
    pub const ALL: [UnitOrder; 2] = [UnitOrder::Guide, UnitOrder::Release];
}

impl std::fmt::Display for UnitOrder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Guide => "Guide",
            Self::Release => "Release",
        })
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct SeedtrackSettings {
    pub unit_order: UnitOrder,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Default, Debug)]
pub enum ExportBehavior {
    #[default]
    Automatic,
    Create,
    Update,
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Settings {
    pub general: GeneralSettings,
    pub cat_data: CatDataSettings,
    pub enemy_data: EnemyDataSettings,
    pub game_data: GameDataSettings,
    pub animation: AnimSettings,
    pub studio: StudioSettings,
    pub mods: ModsSettings,
    pub stages: StageDataSettings,
    pub files: FilesSettings,
    pub utilities: UtilitiesSettings,
    pub sandbox: SandboxSettings,
    pub seedtrack: SeedtrackSettings,
    pub window: WindowSettings,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum FrameCount {
    #[default]
    Automatic,
    Continuous,
}

impl FrameCount {
    pub const ALL: [FrameCount; 2] = [FrameCount::Automatic, FrameCount::Continuous];

    pub fn label(self) -> &'static str {
        match self {
            Self::Automatic => "Automatic",
            Self::Continuous => "Continuous",
        }
    }

    pub fn looping(self) -> Loop {
        match self {
            Self::Automatic => Loop::Auto,
            Self::Continuous => Loop::Continuous,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct UtilitiesSettings {
    pub frame_count: FrameCount,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct SandboxSettings {
    pub banner_form: usize,
    pub keys: crate::domains::sandbox::keybind::Keybinds,
    pub replay_source: ReplaySource,
    pub disable_replays: bool,
    pub auto_save_bcv: bool,
    pub saved_bcv_name: SavedBcvName,
    pub video_format: VideoFormat,
    pub video_quality: Option<u32>,
    pub video_compression: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum SavedBcvName {
    #[default]
    Replay,
    Location,
}

impl SavedBcvName {
    pub const ALL: [Self; 2] = [Self::Replay, Self::Location];
}

impl std::fmt::Display for SavedBcvName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Replay => "\"Replay\"",
            Self::Location => "Location",
        })
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum ReplaySource {
    #[default]
    Hybrid,
    Bcv,
    Vfs,
}

impl ReplaySource {
    pub const ALL: [Self; 3] = [Self::Hybrid, Self::Bcv, Self::Vfs];
}

impl std::fmt::Display for ReplaySource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Hybrid => "Hybrid",
            Self::Bcv => "BCV",
            Self::Vfs => "VFS",
        })
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(default)]
pub struct WindowSettings {
    pub width: f32,
    pub height: f32,
    pub fullscreen: bool,
}

impl Default for WindowSettings {
    fn default() -> Self {
        Self { width: 800.0, height: 600.0, fullscreen: false }
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct FilesSettings {
    pub unlock_game_mount: bool,
    pub utf8_mode: Utf8Mode,
    pub context_scope: ContextScope,
    pub editor_mode: EditorMode,
    pub source_link: String,
    pub source_mode: UpdateMode,
    pub source_stamp: Option<Stamp>,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum ContextScope {
    #[default]
    Broad,
    Specific,
}

impl ContextScope {
    pub const ALL: [Self; 2] = [Self::Broad, Self::Specific];

    pub fn hint(self) -> &'static str {
        match self {
            Self::Specific => "Only allows the editing of the assets and files related to areas you right click on",
            Self::Broad => "Allows you to edit any file reachable from the current loaded context from right clicking anywhere",
        }
    }
}

impl std::fmt::Display for ContextScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Specific => "Specific",
            Self::Broad => "Broad",
        })
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum EditorMode {
    #[default]
    Resolved,
    Raw,
}

impl EditorMode {
    pub const ALL: [Self; 2] = [Self::Resolved, Self::Raw];

    pub fn hint(self) -> &'static str {
        match self {
            Self::Resolved => "Presents each attribute the way the game means it, converting the columns the engine stores at a different scale",
            Self::Raw => "Presents every attribute exactly as it is written in the file, which is the only way to edit a value the conversion cannot represent",
        }
    }
}

impl std::fmt::Display for EditorMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Resolved => "Resolved",
            Self::Raw => "Raw",
        })
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Utf8Mode {
    #[default]
    Fill,
    Virtual,
}

impl Utf8Mode {
    pub const ALL: [Self; 2] = [Self::Fill, Self::Virtual];

    pub fn hint(self) -> &'static str {
        match self {
            Self::Fill => "Loads the whole file at once, so you can select and copy all of it, but very long files may stutter",
            Self::Virtual => "Only keeps the visible part of the file loaded, so long files stay smooth, but selecting and copying is limited to what is on screen",
        }
    }
}

impl std::fmt::Display for Utf8Mode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Fill => "Fill",
            Self::Virtual => "Virtual",
        })
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct ModsSettings {
    pub export_behavior: ExportBehavior,
    pub force_name_fallbacks: bool,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct GeneralSettings {
    #[serde(default = "lang::default_priority")]
    pub language_priority: Vec<String>,
    pub update_mode: UpdateMode,
    pub enable_nightly: bool,
    pub enable_logging: bool,
    pub ignore_conflict_errors: bool,
    pub ignore_watcher_failure: bool,
    pub treasures: treasure::Config,
    pub graphics: GraphicsBackend,
    pub graphics_auto: AutoGraphics,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self {
            language_priority: lang::default_priority(),
            update_mode: UpdateMode::default(),
            enable_nightly: false,
            enable_logging: true,
            ignore_conflict_errors: false,
            ignore_watcher_failure: false,
            treasures: treasure::Config::default(),
            graphics: GraphicsBackend::default(),
            graphics_auto: AutoGraphics::default(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum GraphicsBackend {
    #[default]
    Auto,
    DirectX12,
    Vulkan,
    OpenGl,
    Metal,
    Software,
}

impl std::fmt::Display for GraphicsBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Auto => "Auto",
            Self::DirectX12 => "DirectX 12",
            Self::Vulkan => "Vulkan",
            Self::OpenGl => "OpenGL",
            Self::Metal => "Metal",
            Self::Software => "Software",
        })
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum AutoGraphics {
    #[default]
    Unprobed,
    Native,
    Fallback(GraphicsBackend),
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct CatDataSettings {
    pub preferred_banner_form: usize,
    pub show_invalid_cats: bool,
    pub expand_spirit_details: bool,
    pub default_level: i32,
    pub auto_level_calculations: bool,
    pub bump_ultra_60: bool,
}

impl Default for CatDataSettings {
    fn default() -> Self {
        Self {
            preferred_banner_form: 3,
            show_invalid_cats: false,
            expand_spirit_details: false,
            default_level: 50,
            auto_level_calculations: true,
            bump_ultra_60: true,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct EnemyDataSettings {
    pub show_invalid_enemies: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum ImportStructure {
    #[default]
    Bcc,
    Flat,
}

impl ImportStructure {
    pub const ALL: [Self; 2] = [Self::Bcc, Self::Flat];

    pub fn hint(self) -> &'static str {
        match self {
            Self::Bcc => "Import into an understandable file structure where assets are easy to discover",
            Self::Flat => "Import all files into the root of the \"game\" folder for faster routing speeds",
        }
    }
}

impl std::fmt::Display for ImportStructure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let label = match self {
            Self::Bcc => "Hagane",
            Self::Flat => "Flat",
        };
        write!(f, "{}", label)
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct GameDataSettings {
    pub enforce_key_validation: bool,
    pub ignore_modified_app: bool,
    pub import_structure: ImportStructure,
}

impl Default for GameDataSettings {
    fn default() -> Self {
        Self {
            enforce_key_validation: true,
            ignore_modified_app: false,
            import_structure: ImportStructure::default(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum Tier {
    #[default]
    None,
    Line,
    Bold,
}

impl Tier {
    pub const ALL: [Tier; 3] = [Tier::Bold, Tier::Line, Tier::None];

    pub fn label(self) -> &'static str {
        match self {
            Tier::None => "None",
            Tier::Line => "Line",
            Tier::Bold => "Bold",
        }
    }

    pub fn rank(self) -> u8 {
        match self {
            Tier::None => 0,
            Tier::Line => 1,
            Tier::Bold => 2,
        }
    }

    pub fn of(on: bool) -> Tier {
        match on {
            true => Tier::Line,
            false => Tier::None,
        }
    }

    pub fn on(self) -> bool {
        self != Tier::None
    }
}

impl std::fmt::Display for Tier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Scope {
    #[default]
    Rig,
    Hierarchy,
    Selected,
    None,
}

impl Scope {
    pub const ALL: [Scope; 4] = [Scope::Rig, Scope::Hierarchy, Scope::Selected, Scope::None];

    pub fn label(self) -> &'static str {
        match self {
            Scope::Rig => "Rig",
            Scope::Hierarchy => "Hierarchy",
            Scope::Selected => "Selected",
            Scope::None => "None",
        }
    }
}

impl std::fmt::Display for Scope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Shown {
    Visible,
    #[default]
    Invisible,
}

impl Shown {
    pub const ALL: [Shown; 2] = [Shown::Visible, Shown::Invisible];

    pub fn label(self) -> &'static str {
        match self {
            Shown::Visible => "Visible",
            Shown::Invisible => "Invisible",
        }
    }

    pub fn of(on: bool) -> Shown {
        match on {
            true => Shown::Visible,
            false => Shown::Invisible,
        }
    }

    pub fn on(self) -> bool {
        self == Shown::Visible
    }
}

impl std::fmt::Display for Shown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Faults {
    None,
    Attack,
    #[default]
    Either,
    Cat,
    Enemy,
}

impl Faults {
    pub const ALL: [Faults; 5] =
        [Faults::None, Faults::Attack, Faults::Either, Faults::Cat, Faults::Enemy];

    pub fn label(self) -> &'static str {
        match self {
            Faults::None => "None",
            Faults::Attack => "Attack",
            Faults::Either => "Both",
            Faults::Cat => "Cat",
            Faults::Enemy => "Enemy",
        }
    }

    pub fn side(self) -> Option<Side> {
        match self {
            Faults::None => None,
            Faults::Attack | Faults::Either => Some(Side::Either),
            Faults::Cat => Some(Side::Cat),
            Faults::Enemy => Some(Side::Enemy),
        }
    }

    pub fn attacking(self) -> bool {
        self == Faults::Attack
    }

    pub fn of(side: Side) -> Faults {
        match side {
            Side::Either => Faults::Either,
            Side::Cat => Faults::Cat,
            Side::Enemy => Faults::Enemy,
        }
    }
}

impl std::fmt::Display for Faults {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

pub const ONION_LIFE: i32 = 15;
pub const ONION_ALPHA: i32 = 100;

const TINT_GAIN: f32 = 2.0;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Switch {
    Enabled,
    #[default]
    Disabled,
}

impl Switch {
    pub const ALL: [Switch; 2] = [Switch::Enabled, Switch::Disabled];

    pub fn label(self) -> &'static str {
        match self {
            Switch::Enabled => "Enabled",
            Switch::Disabled => "Disabled",
        }
    }

    pub fn on(self) -> bool {
        self == Switch::Enabled
    }
}

impl std::fmt::Display for Switch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

pub fn washed(color: &str) -> [f32; 4] {
    inked(color).map_or([0.0, 0.0, 0.0, 0.0], |[red, green, blue]| {
        [red * TINT_GAIN, green * TINT_GAIN, blue * TINT_GAIN, 1.0]
    })
}

pub fn inked(color: &str) -> Option<[f32; 3]> {
    let held = color.trim().trim_start_matches('#');

    if held.is_empty() || held.len() > 6 || !held.chars().all(|glyph| glyph.is_ascii_hexdigit()) {
        return None;
    }

    let widened = format!("{:0<6}", held);

    let channel = |at: usize| u8::from_str_radix(widened.get(at..at + 2)?, 16).ok();

    Some([
        f32::from(channel(0)?) / 255.0,
        f32::from(channel(2)?) / 255.0,
        f32::from(channel(4)?) / 255.0,
    ])
}
pub const ONION_GAP: i32 = 5;
pub const ONION_MOST: i32 = 8;

#[derive(Clone, Copy, Default)]
pub struct Overlays {
    pub rig: Tier,
    pub selected: Tier,
    pub hierarchy: Tier,
    pub origin: Shown,
    pub world: Shown,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ScrubBehavior {
    #[default]
    Pause,
    Retain,
}

impl ScrubBehavior {
    pub const ALL: [ScrubBehavior; 2] = [ScrubBehavior::Pause, ScrubBehavior::Retain];

    pub fn label(self) -> &'static str {
        match self {
            ScrubBehavior::Pause => "Pause",
            ScrubBehavior::Retain => "Retain",
        }
    }
}

impl std::fmt::Display for FrameCount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

impl std::fmt::Display for ScrubBehavior {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct StudioSettings {
    pub gizmo: crate::systems::animation::posing::Gizmo,
    pub entity: Scope,
    pub origin: Shown,
    pub rig: Tier,
    pub selected: Tier,
    pub hierarchy: Tier,
    pub world: Shown,
    pub onion: Switch,
    pub onion_before_life: String,
    pub onion_after_life: String,
    pub onion_before_color: String,
    pub onion_after_color: String,
    pub onion_gap: String,
    pub onion_alpha: String,
    pub faults: Faults,
    pub auto_faults: bool,
    pub scrub: ScrubBehavior,
    pub frame_count: FrameCount,
}

impl Default for StudioSettings {
    fn default() -> Self {
        Self {
            gizmo: crate::systems::animation::posing::Gizmo::default(),
            entity: Scope::default(),
            origin: Shown::default(),
            rig: Tier::default(),
            selected: Tier::default(),
            hierarchy: Tier::default(),
            world: Shown::default(),
            onion: Switch::default(),
            onion_before_life: String::new(),
            onion_after_life: String::new(),
            onion_before_color: String::new(),
            onion_after_color: String::new(),
            onion_gap: String::new(),
            onion_alpha: String::new(),
            faults: Faults::default(),
            auto_faults: true,
            scrub: ScrubBehavior::default(),
            frame_count: FrameCount::default(),
        }
    }
}

impl StudioSettings {
    pub fn overlays(&self) -> Overlays {
        Overlays {
            rig: self.rig,
            selected: self.selected,
            hierarchy: self.hierarchy,
            origin: self.origin,
            world: self.world,
        }
    }

    pub fn onion_behind(&self) -> Option<i32> {
        counted(&self.onion_before_life)
    }

    pub fn onion_ahead(&self) -> Option<i32> {
        counted(&self.onion_after_life)
    }

    pub fn onion_step(&self) -> Option<i32> {
        counted(&self.onion_gap)
    }

    pub fn onion_skins(&self, life: i32) -> i32 {
        self.onion_step().map_or(0, |gap| ((life.max(0) + gap - 1) / gap).min(ONION_MOST))
    }

    pub fn onion_alpha(&self) -> f32 {
        counted(&self.onion_alpha).unwrap_or(ONION_ALPHA).min(ONION_ALPHA) as f32 / ONION_ALPHA as f32
    }

    pub fn onion_fade(&self, aged: f32, life: i32) -> f32 {
        if life <= 0 {
            return 0.0;
        }

        let left = 1.0 - aged / life as f32;

        (left * self.onion_alpha()).max(0.0)
    }

    pub fn onion_before_wash(&self) -> [f32; 4] {
        washed(&self.onion_before_color)
    }

    pub fn onion_after_wash(&self) -> [f32; 4] {
        washed(&self.onion_after_color)
    }

    pub fn onion_on(&self) -> bool {
        let skinned = self.onion_behind().is_some() || self.onion_ahead().is_some();

        self.onion.on() && skinned && self.onion_step().is_some()
    }

    pub fn onion_arm(&mut self, live: bool) {
        self.onion = match live {
            true => Switch::Enabled,
            false => Switch::Disabled,
        };

        if !live {
            return;
        }

        if counted(&self.onion_before_life).is_none() && counted(&self.onion_after_life).is_none() {
            self.onion_before_life = ONION_LIFE.to_string();
        }

        for (slot, fallback) in [(&mut self.onion_gap, ONION_GAP), (&mut self.onion_alpha, ONION_ALPHA)]
        {
            if counted(slot).is_none() {
                *slot = fallback.to_string();
            }
        }
    }
}

fn counted(text: &str) -> Option<i32> {
    text.trim().parse::<i32>().ok().filter(|held| *held >= 1)
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct AnimSettings {
    pub auto_set_camera_region: bool,
    pub bounds_cull: i32,
    pub default_showcase_walk: i32,
    pub default_showcase_idle: i32,
    pub default_showcase_kb: i32,
    pub show_rig: bool,
    pub show_origin: bool,
    pub show_world: bool,
    pub show_combat: bool,
    pub combat_hit_fade: i32,
    pub combat_height: i32,
    pub combat_offset: i32,
    pub combat_opacity: i32,
    pub combat_hit_positions: HitPositions,
    pub combat_system: bool,
    pub combat_origin: bool,
    pub combat_bound: bool,
    pub combat_range: bool,
    pub combat_width: bool,
    pub combat_hit_1: bool,
    pub combat_hit_2: bool,
    pub combat_hit_3: bool,
    pub combat_surge: bool,
    pub combat_wave: bool,
    pub combat_explosion: bool,
    pub combat_cannon: bool,
}

impl Default for AnimSettings {
    fn default() -> Self {
        Self {
            auto_set_camera_region: false,
            bounds_cull: 100,
            default_showcase_walk: 115,
            default_showcase_idle: 115,
            default_showcase_kb: 60,
            show_rig: false,
            show_origin: false,
            show_world: false,
            show_combat: false,
            combat_hit_fade: 30,
            combat_height: COMBAT_HEIGHT,
            combat_offset: 0,
            combat_opacity: COMBAT_OPACITY,
            combat_hit_positions: HitPositions::default(),
            combat_system: true,
            combat_origin: true,
            combat_bound: true,
            combat_range: true,
            combat_width: true,
            combat_hit_1: true,
            combat_hit_2: true,
            combat_hit_3: true,
            combat_surge: true,
            combat_wave: true,
            combat_explosion: true,
            combat_cannon: true,
        }
    }
}

pub const COMBAT_HEIGHT: i32 = 160;
pub const COMBAT_HEIGHT_FLOOR: i32 = 3;
pub const COMBAT_OPACITY: i32 = 75;
pub const COMBAT_OPACITY_CEILING: i32 = 100;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum HitPositions {
    #[default]
    Fill,
    Layered,
    Stacked,
}

impl HitPositions {
    pub const ALL: [HitPositions; 3] = [HitPositions::Fill, HitPositions::Layered, HitPositions::Stacked];

    pub fn label(self) -> &'static str {
        match self {
            HitPositions::Fill => "Fill",
            HitPositions::Layered => "Layered",
            HitPositions::Stacked => "Stacked",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            HitPositions::Fill => "A hit takes the full height unless it overlaps another, and hits that overlap split it between them",
            HitPositions::Layered => "Every hit gets its own row, whether or not it overlaps another",
            HitPositions::Stacked => "Every hit takes the full height, drawn over one another",
        }
    }
}

impl std::fmt::Display for HitPositions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CombatLayer {
    System,
    Origin,
    Bound,
    Range,
    Width,
    Hit1,
    Hit2,
    Hit3,
    Surge,
    Wave,
    Explosion,
    Cannon,
}

impl CombatLayer {
    pub const ALL: [CombatLayer; 12] = [
        CombatLayer::System,
        CombatLayer::Origin,
        CombatLayer::Bound,
        CombatLayer::Range,
        CombatLayer::Width,
        CombatLayer::Hit1,
        CombatLayer::Hit2,
        CombatLayer::Hit3,
        CombatLayer::Surge,
        CombatLayer::Wave,
        CombatLayer::Explosion,
        CombatLayer::Cannon,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CombatLayer::System => "System",
            CombatLayer::Origin => "Origin",
            CombatLayer::Bound => "Back-bound",
            CombatLayer::Range => "Standing Range",
            CombatLayer::Width => "Width",
            CombatLayer::Hit1 => "Hit 1",
            CombatLayer::Hit2 => "Hit 2",
            CombatLayer::Hit3 => "Hit 3",
            CombatLayer::Surge => "Surge",
            CombatLayer::Wave => "Wave",
            CombatLayer::Explosion => "Explosion",
            CombatLayer::Cannon => "Cannon",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct CombatLook {
    pub fade: i32,
    pub height: f32,
    pub offset: f32,
    pub opacity: f32,
    pub positions: HitPositions,
    pub system: bool,
    pub origin: bool,
    pub bound: bool,
    pub range: bool,
    pub width: bool,
    pub hits: [bool; 3],
    pub surge: bool,
    pub wave: bool,
    pub explosion: bool,
    pub cannon: bool,
    pub targets: Bodies,
}

impl AnimSettings {
    pub fn combat_layer(&self, layer: CombatLayer) -> bool {
        match layer {
            CombatLayer::System => self.combat_system,
            CombatLayer::Origin => self.combat_origin,
            CombatLayer::Bound => self.combat_bound,
            CombatLayer::Range => self.combat_range,
            CombatLayer::Width => self.combat_width,
            CombatLayer::Hit1 => self.combat_hit_1,
            CombatLayer::Hit2 => self.combat_hit_2,
            CombatLayer::Hit3 => self.combat_hit_3,
            CombatLayer::Surge => self.combat_surge,
            CombatLayer::Wave => self.combat_wave,
            CombatLayer::Explosion => self.combat_explosion,
            CombatLayer::Cannon => self.combat_cannon,
        }
    }

    pub fn set_combat_layer(&mut self, layer: CombatLayer, shown: bool) {
        let slot = match layer {
            CombatLayer::System => &mut self.combat_system,
            CombatLayer::Origin => &mut self.combat_origin,
            CombatLayer::Bound => &mut self.combat_bound,
            CombatLayer::Range => &mut self.combat_range,
            CombatLayer::Width => &mut self.combat_width,
            CombatLayer::Hit1 => &mut self.combat_hit_1,
            CombatLayer::Hit2 => &mut self.combat_hit_2,
            CombatLayer::Hit3 => &mut self.combat_hit_3,
            CombatLayer::Surge => &mut self.combat_surge,
            CombatLayer::Wave => &mut self.combat_wave,
            CombatLayer::Explosion => &mut self.combat_explosion,
            CombatLayer::Cannon => &mut self.combat_cannon,
        };

        *slot = shown;
    }

    pub fn combat_look(&self, targets: Bodies) -> CombatLook {
        CombatLook {
            targets,
            fade: self.combat_hit_fade.max(0),
            height: self.combat_height.max(COMBAT_HEIGHT_FLOOR) as f32,
            offset: self.combat_offset as f32,
            opacity: self.combat_opacity.clamp(0, COMBAT_OPACITY_CEILING) as f32 / COMBAT_OPACITY_CEILING as f32,
            positions: self.combat_hit_positions,
            system: self.combat_system,
            origin: self.combat_origin,
            bound: self.combat_bound,
            range: self.combat_range,
            width: self.combat_width,
            hits: [self.combat_hit_1, self.combat_hit_2, self.combat_hit_3],
            surge: self.combat_surge,
            wave: self.combat_wave,
            explosion: self.combat_explosion,
            cannon: self.combat_cannon,
        }
    }

    pub fn overlays(&self) -> Overlays {
        Overlays {
            rig: Tier::of(self.show_rig),
            selected: Tier::None,
            hierarchy: Tier::None,
            origin: Shown::of(self.show_origin),
            world: Shown::of(self.show_world),
        }
    }
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScannerConfig {
    pub language_priority: Vec<String>,
    pub active_mod: Option<String>,
    pub preferred_form: usize,
    pub show_invalid_cats: bool,
    pub show_invalid_enemies: bool,
    pub show_invalid_stages: bool,
    pub pristine: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct ImportConfig {
    pub structure: ImportStructure,
    pub enforce_validation: bool,
    pub ignore_modified_app: bool,
}

impl Settings {
    pub fn scanner_config(&self, active_mod: Option<String>) -> ScannerConfig {
        ScannerConfig {
            language_priority: self.general.language_priority.clone(),
            active_mod,
            preferred_form: self.cat_data.preferred_banner_form,
            show_invalid_cats: self.cat_data.show_invalid_cats,
            show_invalid_enemies: self.enemy_data.show_invalid_enemies,
            show_invalid_stages: self.stages.show_invalid_stages,
            pristine: false,
        }
    }

    pub fn show_invalid_enemies(&self) -> bool {
        self.enemy_data.show_invalid_enemies
    }

    pub fn import_config(&self) -> ImportConfig {
        ImportConfig {
            structure: self.game_data.import_structure,
            enforce_validation: self.game_data.enforce_key_validation,
            ignore_modified_app: self.game_data.ignore_modified_app,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Debug)]
pub enum RuleHandling {
    Include,
    Only,
    Ignore,
}

impl RuleHandling {
    pub fn all() -> [Self; 3] {
        [Self::Include, Self::Only, Self::Ignore]
    }

}

impl std::fmt::Display for RuleHandling {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let label = match self {
            Self::Include => "Include",
            Self::Only => "Only",
            Self::Ignore => "Ignore",
        };
        write!(f, "{}", label)
    }
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum RuleSource {
    #[default]
    Default,
    Custom,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct ExceptionRule {
    pub pattern: String,
    pub extension: String,
    pub handling: RuleHandling,
    pub languages: IndexMap<String, bool>,
}

impl Default for ExceptionRule {
    fn default() -> Self {
        let mut languages = IndexMap::new();
        for lang in ["en", "ja", "tw", "ko", "es", "de", "fr", "it", "th"] {
            languages.insert(lang.to_string(), false);
        }
        Self {
            pattern: String::new(),
            extension: String::new(),
            handling: RuleHandling::Include,
            languages,
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct ExceptionList {
    #[serde(default)]
    pub source: RuleSource,
    pub rules: Vec<ExceptionRule>,
}

impl Default for ExceptionList {
    fn default() -> Self {
        let default_json = include_str!("settings/exceptions.json");
        serde_json::from_str(default_json).unwrap_or_else(|_| ExceptionList {
            source: RuleSource::Default,
            rules: vec![ExceptionRule::default()],
        })
    }
}

#[cfg(feature = "disk")]
impl ExceptionList {
    pub fn save(&mut self) {
        self.source = RuleSource::Custom;
        if let Err(err) = json::persist(json::config_file("exceptions.json"), self) {
            warn!("Failed to save exceptions.json: {}", err);
        }
    }

    pub fn load_or_default() -> Self {
        json::salvage(json::config_file("exceptions.json"))
    }

    pub fn save_to_file(&mut self, path: &Path) -> Result<(), std::io::Error> {
        self.source = RuleSource::Custom;
        let json_string = serde_json::to_string_pretty(self)?;
        fs::write(path, json_string)
    }

    pub fn load_from_file(path: &Path) -> Result<Self, String> {
        let data = fs::read_to_string(path).map_err(|e| e.to_string())?;
        serde_json::from_str(&data).map_err(|e| e.to_string())
    }

    pub fn sync_on_boot() {
        let needs_overwrite = Self::load_or_default().source == RuleSource::Default;

        if needs_overwrite {
            info!("Syncing default exceptions.json to disk...");
            let default_list = Self::default();
            if let Err(err) = json::persist(json::config_file("exceptions.json"), &default_list) {
                warn!("Failed to save exceptions.json: {}", err);
            }
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Default, PartialEq, Debug)]
pub struct RegionKey {
    pub key: String,
    pub iv: String,
}

#[cfg(feature = "disk")]
pub fn clean_saved() -> std::io::Result<()> {
    json::rewrite::<ExceptionList>(json::config_file("exceptions.json"))?;
    json::rewrite::<UserKeys>(json::config_file("keys.json"))?;
    json::rewrite::<CloudIdentity>(json::config_file(CLOUD_FILE))
}

#[cfg(feature = "disk")]
const CLOUD_FILE: &str = "cloud.json";

#[derive(Clone, Serialize, Deserialize, Default, PartialEq, Debug)]
#[serde(default)]
pub struct CloudIdentity {
    pub key_pair_id: String,
    #[serde(alias = "rsa_private_key")]
    pub private_key: String,
    #[serde(alias = "ponos_server_url")]
    pub server_url: String,
}

#[cfg(feature = "disk")]
impl CloudIdentity {
    pub fn load() -> Self {
        json::salvage(json::config_file(CLOUD_FILE))
    }

    pub fn save(&self) {
        if let Err(err) = json::persist(json::config_file(CLOUD_FILE), self) {
            warn!("Failed to save cloud.json: {}", err);
        }
    }
}

impl CloudIdentity {
    pub fn missing(&self) -> Vec<&'static str> {
        [("Key Pair ID", &self.key_pair_id), ("Private Key", &self.private_key), ("Server URL", &self.server_url)]
            .into_iter()
            .filter(|(_, value)| value.trim().is_empty())
            .map(|(label, _)| label)
            .collect()
    }

    pub fn validate(&self) -> [bool; 3] {
        let key: String = self.private_key.split_whitespace().collect();
        let held = [self.key_pair_id.trim(), key.as_str(), self.server_url.trim().trim_end_matches('/')];

        std::array::from_fn(|index| format!("{:x}", Md5::digest(held[index].as_bytes())) == CLOUD_HASHES[index])
    }
}

#[derive(Clone, Serialize, Deserialize, Default, PartialEq, Debug)]
pub struct UserKeys {
    pub ja: RegionKey,
    pub en: RegionKey,
    pub tw: RegionKey,
    pub ko: RegionKey,
}

#[cfg(feature = "disk")]
impl UserKeys {
    pub fn load() -> Self {
        json::salvage(json::config_file("keys.json"))
    }

    pub fn save(&self) {
        if let Err(err) = json::persist(json::config_file("keys.json"), self) {
            warn!("Failed to save keys.json: {}", err);
        }
    }
}

impl UserKeys {
    pub fn is_empty(&self) -> bool {
        ![Region::Ja, Region::En, Region::Tw, Region::Ko]
            .iter()
            .any(|&region| self.has_key_for(region))
    }

    fn has_key_for(&self, region: Region) -> bool {
        match region {
            Region::Ja => !self.ja.key.is_empty() && !self.ja.iv.is_empty(),
            Region::En => !self.en.key.is_empty() && !self.en.iv.is_empty(),
            Region::Tw => !self.tw.key.is_empty() && !self.tw.iv.is_empty(),
            Region::Ko => !self.ko.key.is_empty() && !self.ko.iv.is_empty(),
        }
    }

    #[cfg(any(feature = "import", feature = "mods"))]
    pub(crate) fn as_tuples(&self) -> Vec<(String, String, Region)> {
        let mut key_tuples = Vec::new();
        if self.has_key_for(Region::Ja) { key_tuples.push((sanitize(&self.ja.key), sanitize(&self.ja.iv), Region::Ja)); }
        if self.has_key_for(Region::En) { key_tuples.push((sanitize(&self.en.key), sanitize(&self.en.iv), Region::En)); }
        if self.has_key_for(Region::Tw) { key_tuples.push((sanitize(&self.tw.key), sanitize(&self.tw.iv), Region::Tw)); }
        if self.has_key_for(Region::Ko) { key_tuples.push((sanitize(&self.ko.key), sanitize(&self.ko.iv), Region::Ko)); }
        key_tuples
    }

    pub fn validate(&self) -> [(bool, bool); 4] {
        let check_hash = |input_value: &str, expected_hash: &str| -> bool {
            if expected_hash.is_empty() { return true; }
            let clean_value = sanitize(input_value);
            if clean_value.is_empty() { return false; }

            let hash_result = format!("{:x}", Md5::digest(clean_value.as_bytes()));
            hash_result == expected_hash
        };

        [
            (check_hash(&self.ja.key, EXPECTED_HASHES[0].0), check_hash(&self.ja.iv, EXPECTED_HASHES[0].1)),
            (check_hash(&self.en.key, EXPECTED_HASHES[1].0), check_hash(&self.en.iv, EXPECTED_HASHES[1].1)),
            (check_hash(&self.tw.key, EXPECTED_HASHES[2].0), check_hash(&self.tw.iv, EXPECTED_HASHES[2].1)),
            (check_hash(&self.ko.key, EXPECTED_HASHES[3].0), check_hash(&self.ko.iv, EXPECTED_HASHES[3].1)),
        ]
    }

    pub fn proven(&self) -> bool {
        [Region::Ja, Region::En, Region::Tw, Region::Ko]
            .iter()
            .zip(self.validate())
            .any(|(&region, (key, iv))| self.has_key_for(region) && key && iv)
    }
}

#[cfg(test)]
mod key_tests {
    use super::*;

    // Mods open on a region whose Key and IV both match their hash. Nothing typed, or anything
    // typed that is not the real pair, has to stay locked whatever else is filled in.
    #[test]
    fn only_a_real_pair_proves_the_keys() {
        assert!(!UserKeys::default().proven());

        let junk = RegionKey { key: "0123456789abcdef0123456789abcdef".to_owned(), iv: "fedcba9876543210fedcba9876543210".to_owned() };
        let filled = UserKeys { ja: junk.clone(), en: junk.clone(), tw: junk.clone(), ko: junk };

        assert!(!filled.proven());
    }
}
#[cfg(test)]
mod onion_tests {
    use super::*;

    fn seeded(before: &str, after: &str) -> StudioSettings {
        StudioSettings {
            onion: Switch::Enabled,
            onion_before_life: before.to_owned(),
            onion_after_life: after.to_owned(),
            onion_gap: ONION_GAP.to_string(),
            onion_alpha: ONION_ALPHA.to_string(),
            ..StudioSettings::default()
        }
    }

    #[test]
    fn the_switch_gates_everything_even_with_valid_numbers() {
        let mut held = seeded("3", "");

        assert!(held.onion_on());

        held.onion = Switch::Disabled;

        assert!(!held.onion_on(), "the combo is the on/off, not the fields");
    }

    #[test]
    fn arming_seeds_only_what_is_missing_and_disarming_keeps_it() {
        let mut held = StudioSettings::default();

        held.onion_arm(true);

        assert!(held.onion_on());
        assert_eq!(held.onion_behind(), Some(ONION_LIFE));
        assert_eq!(held.onion_ahead(), None, "the trailing direction is the default");
        assert_eq!(held.onion_step(), Some(ONION_GAP));

        held.onion_before_life = "7".to_owned();
        held.onion_arm(false);

        assert!(!held.onion_on());
        assert_eq!(held.onion_before_life, "7", "disarming never clears what was typed");

        held.onion_arm(true);

        assert_eq!(held.onion_before_life, "7", "and arming does not overwrite it");
    }

    #[test]
    fn a_skin_fades_over_its_duration_and_is_gone_at_the_end_of_it() {
        // Duration is a lifetime in frames, and the age handed in is how far the playhead
        // has walked since the skin was laid down — not a fixed multiple of the delay.
        let held = seeded("20", "");

        assert_eq!(held.onion_fade(0.0, 20), 1.0, "a skin is born at full opacity");
        assert_eq!(held.onion_fade(5.0, 20), 0.75);
        assert_eq!(held.onion_fade(10.0, 20), 0.5);
        assert_eq!(held.onion_fade(20.0, 20), 0.0, "exactly at the end of its life");
        assert_eq!(held.onion_fade(40.0, 20), 0.0, "and it never goes negative");
    }

    #[test]
    fn how_many_skins_fit_is_derived_from_the_duration_and_the_delay() {
        // Count is not a knob any more: a direction shows however many delays fit inside
        // its own duration, and the cap is a cost limit rather than a setting.
        let held = seeded("20", "3");

        assert_eq!(held.onion_step(), Some(ONION_GAP), "delay is 5");
        assert_eq!(held.onion_skins(20), 4);
        assert_eq!(held.onion_skins(3), 1, "a duration under one delay still lays one skin");
        assert_eq!(held.onion_skins(0), 0);
        assert_eq!(held.onion_skins(10_000), ONION_MOST, "and the cost cap holds");
    }

    #[test]
    fn the_two_directions_carry_their_own_duration() {
        let held = seeded("30", "5");

        assert_eq!(held.onion_behind(), Some(30));
        assert_eq!(held.onion_ahead(), Some(5));
        assert_eq!(held.onion_skins(30), 6, "a long tail behind");
        assert_eq!(held.onion_skins(5), 1, "and a hint ahead");
    }

    #[test]
    fn either_direction_alone_is_enough_to_draw() {
        assert!(seeded("3", "").onion_on());
        assert!(seeded("", "3").onion_on());
        assert!(!seeded("", "").onion_on());
        assert!(!seeded("0", "0").onion_on());
    }

    #[test]
    fn opacity_reads_as_a_share() {
        assert_eq!(seeded("3", "").onion_alpha(), 1.0);

        let half = StudioSettings { onion_alpha: "50".to_owned(), ..StudioSettings::default() };

        assert_eq!(half.onion_alpha(), 0.5);
    }

    #[test]
    fn a_half_typed_color_pads_with_zeros_so_it_shows_at_once() {
        assert_eq!(inked("#ff0000"), Some([1.0, 0.0, 0.0]));
        assert_eq!(inked("ff0000"), Some([1.0, 0.0, 0.0]));
        assert_eq!(inked("  0000ff "), Some([0.0, 0.0, 1.0]));

        // Every prefix of a red is already some color, so typing recolors as you go.
        assert_eq!(inked("f"), Some([240.0 / 255.0, 0.0, 0.0]), "one digit already reads bright");
        assert_eq!(inked("ff"), Some([1.0, 0.0, 0.0]));
        assert_eq!(inked("ff00"), Some([1.0, 0.0, 0.0]));

        assert_eq!(inked(""), None);
        assert_eq!(inked("nope"), None);
        assert_eq!(inked("#gggggg"), None);
        assert_eq!(inked("ff00000"), None, "seven digits is not a color");
    }

    #[test]
    fn a_color_becomes_a_tint_at_double_gain() {
        assert_eq!(washed("#ff0000"), [2.0, 0.0, 0.0, 1.0]);
        let gray = 128.0 / 255.0 * 2.0;

        assert_eq!(washed("#808080"), [gray, gray, gray, 1.0]);

        // Alpha is a presence flag, so only a missing color reads as untinted.
        assert_eq!(washed(""), [0.0, 0.0, 0.0, 0.0]);
        assert_eq!(washed("nope"), [0.0, 0.0, 0.0, 0.0]);
    }
}
