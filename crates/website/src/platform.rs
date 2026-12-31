pub mod battle;
pub mod bulk;
pub mod edit;
pub mod export;
pub mod mods;
pub mod studio;

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;

use codex::graphics::animate::FrameData;
use codex::graphics::rig::SpriteSheet;
use foundry::domains::cat::scanner::CatEntry;
use foundry::domains::enemy::scanner::EnemyEntry;
use foundry::domains::settings::ScannerConfig;
use foundry::domains::stage::scanner::StageBundle;

pub const LOGGING_KEY: &str = "logging";
pub const LOGGING_ON: &str = "on";
pub const URL_TYPE_KEY: &str = "url-type";
pub const URL_DOMAIN: &str = "domain";
pub const URL_FOLLOWING: &str = "following";
pub const FILE_CHECK_KEY: &str = "file-check";
pub const FILE_CHECK_DEFAULT: &str = "120";

pub type Pending<T> = Pin<Box<dyn Future<Output = T>>>;
pub type Bytes = Arc<[u8]>;
pub type Report = Box<dyn Fn(Progress)>;
pub type Watch = Box<dyn Fn(Phase)>;
pub type Fetched = Vec<(Box<str>, Bytes)>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Picture {
    CatBanner,
    EnemyBanner,
    Trimmed,
    Boxed(u32),
    Cut { sheet: Box<str>, icon: u32 },
    Orb { attribute: i32, effect: i32, grade: i32 },
    Backdrop(u32),
    Castle { variant: i32, height: u32 },
}

pub enum Tune {
    Load(Bytes, String),
    Play,
    Pause,
    Seek(f64),
    Loop(bool),
    Volume(f32),
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Playhead {
    pub at: f64,
    pub length: f64,
    pub ended: bool,
}

pub struct Prepared {
    pub width: u32,
    pub height: u32,
    pub png: Bytes,
}

pub struct Picked {
    pub name: String,
    pub size: u64,
    pub bytes: Option<Bytes>,
}

pub struct Chosen {
    pub name: String,
    pub token: u32,
}

pub struct RigParts {
    pub sheet: SpriteSheet,
    pub model: Bytes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    Latin,
    LatinBold,
    Japanese,
    Korean,
    TraditionalChinese,
    Thai,
    Bold,
    Symbols,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault(pub String);

pub struct Kept {
    pub url: String,
    pub width: u32,
    pub height: u32,
}

pub struct Listing {
    pub id: Box<str>,
    pub names: Vec<Box<str>>,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    pub scanning: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Phase {
    pub label: Box<str>,
    pub done: usize,
    pub total: usize,
    pub note: Option<Box<str>>,
}

#[derive(Clone)]
pub struct Painted {
    pub frame: FrameData,
    pub tint: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Line { from: (f32, f32), to: (f32, f32), color: [f32; 4], width: f32 },
    Circle { center: (f32, f32), radius: f32, color: [f32; 4] },
    Rect { min: (f32, f32), max: (f32, f32), fill: [f32; 4], stroke: Option<([f32; 4], f32)> },
}

pub struct Atlas<'a> {
    pub key: usize,
    pub width: u32,
    pub height: u32,
    pub pixels: &'a [u8],
}

pub struct Scene<'a> {
    pub atlas: Option<Atlas<'a>>,
    pub parts: &'a [Painted],
    pub shapes: &'a [Shape],
    pub pan: (f32, f32),
    pub zoom: f32,
    pub clear: [f32; 4],
}

pub struct Captured {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub trait Surface {
    fn resize(&self, width: u32, height: u32, scale: f32);
    fn draw(&self, scene: &Scene<'_>);
    fn capture(&self, scene: &Scene<'_>) -> Pending<Result<Captured, Fault>>;
}

pub trait Host {
    fn recall(&self, key: &str) -> Option<String>;
    fn remember(&self, key: &str, value: &str);
    fn pixel_ratio(&self) -> f32;
    fn fine_pointer(&self) -> bool;
    fn frame(&self) -> Pending<f64>;
    fn now(&self) -> f64;
    fn today(&self) -> (i32, u32, u32);
    fn surface(&self, canvas: &str, overlay: &str) -> Pending<Result<Rc<dyn Surface>, Fault>>;
    fn names(&self, watch: Watch) -> Pending<Result<Listing, Fault>>;
    fn fetch(&self, names: Vec<Box<str>>, report: Report) -> Pending<Result<Fetched, Fault>>;
    fn picture(&self, kind: Picture, name: Box<str>) -> Pending<Result<Option<Prepared>, Fault>>;
    fn warm(&self, names: Vec<Box<str>>) -> Pending<()>;
    fn rig(&self, png: Box<str>, cut: Box<str>, model: Box<str>) -> Pending<Result<Option<RigParts>, Fault>>;
    fn font(&self, script: Script) -> Pending<Result<Bytes, Fault>>;
    fn download(&self, name: &str, mime: &str, bytes: Bytes);
    fn loop_track(&self, bytes: Bytes, mime: &str) -> Pending<bool>;
    fn hush_track(&self);
    fn tune(&self, command: Tune) -> Pending<bool>;
    fn heard(&self) -> Option<Playhead>;
    fn export(&self, job: export::Job, watch: Rc<dyn Fn(export::Event)>) -> Result<u32, Fault>;
    fn abort_export(&self, id: u32);
    fn spare_export(&self, kept: bool);
    fn films(&self) -> bool;
    fn logged(&self) -> bool;
    fn log(&self) -> Option<String>;
    fn can_copy(&self) -> bool;
    fn has_address_bar(&self) -> bool;
    fn copy_image(&self, png: Bytes) -> Pending<Result<(), Fault>>;
    fn copy_text(&self, text: String) -> Pending<Result<(), Fault>>;
    fn capture_pointer(&self, element: &str, pointer: i32);
    fn scroll_by(&self, element: &str, down: f64);
    fn pick_file(&self, accept: &str, limit: u64) -> Pending<Result<Option<Picked>, Fault>>;
    fn pick_files(&self, accept: &str, limit: u64) -> Pending<Result<Vec<Picked>, Fault>>;
    fn choose_file(&self, accept: &str) -> Pending<Result<Option<Chosen>, Fault>>;
    fn persist_storage(&self);
    fn can_film(&self) -> bool;
    fn fullscreen(&self) -> bool;
    fn screen_angle(&self) -> u16;
    fn screen_angle_watch(&self, watch: Box<dyn Fn(u16)>);
    fn set_fullscreen(&self, on: bool) -> Result<(), Fault>;
    fn fullscreen_watch(&self, watch: Box<dyn Fn(bool)>);
    fn outdated_watch(&self, watch: Box<dyn Fn()>);
    fn reload(&self);
    fn file_check(&self, seconds: Option<u32>);
    fn scan_ahead(&self, config: ScannerConfig);
    fn mods(&self, command: mods::ModCommand, report: Report) -> Pending<Result<mods::ModState, Fault>>;
    fn edit(&self, command: edit::EditCommand, report: Report) -> Pending<Result<edit::EditState, Fault>>;
    fn studio(&self, command: studio::StudioCommand) -> Pending<Result<studio::StudioShelf, Fault>>;
    fn sleep(&self, millis: u32) -> Pending<()>;
    fn can_publish(&self) -> bool;
    fn publish_image(&self, folder: &str, name: &str, png: Bytes, size: (u32, u32)) -> Pending<Result<Option<String>, Fault>>;
    fn kept_image(&self, folder: &str, name: &str) -> Pending<Option<Kept>>;
    fn prune_images(&self, keep: &str) -> Pending<()>;
    fn cats(&self, config: ScannerConfig, report: Report) -> Pending<Result<Vec<CatEntry>, Fault>>;
    fn enemies(&self, config: ScannerConfig, report: Report) -> Pending<Result<Vec<EnemyEntry>, Fault>>;
    fn stages(&self, config: ScannerConfig, report: Report) -> Pending<Result<StageBundle, Fault>>;
    fn battle(&self, command: battle::BattleCommand);
    fn battle_watch(&self, watch: battle::BattleWatch);
    fn battle_canvas(&self, canvas: &str);
    fn battle_display(&self, scale: f32, padded: bool);
}

#[derive(Clone)]
pub struct Platform {
    host: Rc<dyn Host>,
}

impl PartialEq for Platform {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.host, &other.host)
    }
}

impl Platform {
    pub fn new(host: impl Host + 'static) -> Self {
        Self { host: Rc::new(host) }
    }

    pub fn host(&self) -> &dyn Host {
        self.host.as_ref()
    }
}
