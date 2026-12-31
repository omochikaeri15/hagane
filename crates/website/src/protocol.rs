use std::rc::Rc;
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use foundry::domains::cat::scanner::CatEntry;
use foundry::domains::enemy::scanner::EnemyEntry;
use foundry::domains::settings::ScannerConfig;
use foundry::domains::stage::scanner::StageBundle;
use crate::platform::battle::{BattleCommand, BattleEvent};
use crate::platform::bulk;
use crate::platform::edit::{EditCommand, EditState};
use crate::platform::mods::{ModCommand, ModState};
use crate::platform::studio::{StudioCommand, StudioShelf};

pub(crate) const HELLO: u32 = 0;

#[derive(Serialize, Deserialize)]
pub(crate) struct Call {
    pub(crate) id: u32,
    pub(crate) request: Request,
}

#[derive(Serialize, Deserialize, Clone)]
pub(crate) enum PictureKind {
    CatBanner,
    EnemyBanner,
    Trimmed,
    Boxed(u32),
    Cut { sheet: Box<str>, icon: u32 },
    Orb { attribute: i32, effect: i32, grade: i32 },
    Backdrop(u32),
    Castle { variant: i32, height: u32 },
}

#[derive(Serialize, Deserialize)]
pub(crate) struct RigWire {
    pub(crate) width: u32,
    pub(crate) height: u32,
    #[serde(with = "bulk::bytes")]
    pub(crate) rgba: Vec<u8>,
    pub(crate) version: i32,
    pub(crate) image_name: String,
    pub(crate) cuts: Vec<(i32, i32, i32, i32, String)>,
    pub(crate) opaque: Vec<Option<(i32, i32, i32, i32)>>,
    pub(crate) hull: Vec<Vec<(i32, i32)>>,
    #[serde(with = "bulk::shared")]
    pub(crate) model: Arc<[u8]>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Prepared {
    pub(crate) width: u32,
    pub(crate) height: u32,
    #[serde(with = "bulk::bytes")]
    pub(crate) png: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
pub(crate) enum Request {
    Battle(BattleCommand),
    Names,
    Fetch(Vec<Box<str>>),
    Picture { kind: PictureKind, name: Box<str> },
    Warm(Vec<Box<str>>),
    Rig { png: Box<str>, cut: Box<str>, model: Box<str> },
    Cats(ScannerConfig),
    Enemies(ScannerConfig),
    Stages(ScannerConfig),
    Mods(ModCommand),
    Edit(EditCommand),
    Studio(StudioCommand),
    Recheck(Option<u32>),
    Ahead(ScannerConfig),
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Answer {
    pub(crate) id: u32,
    pub(crate) reply: Reply,
}

#[derive(Serialize, Deserialize)]
pub(crate) enum Reply {
    Ready,
    Names { id: Box<str>, names: Vec<Box<str>> },
    Files(#[serde(with = "bulk::files")] Vec<(Box<str>, Arc<[u8]>)>),
    Picture(Option<Prepared>),
    Warmed,
    Rig(Option<RigWire>),
    Cats(Rc<Vec<CatEntry>>),
    Enemies(Rc<Vec<EnemyEntry>>),
    Stages(Rc<StageBundle>),
    Mods(ModState),
    Edit(Box<EditState>),
    Studio(StudioShelf),
    Progress { done: usize, total: usize, scanning: bool },
    Phase { label: Box<str>, done: usize, total: usize, note: Option<Box<str>> },
    Battle(BattleEvent),
    Outdated,
    Failed(String),
}

pub(crate) fn encode<T: Serialize>(value: &T) -> Option<Vec<u8>> {
    postcard::to_allocvec(value).ok()
}

pub(crate) fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Option<T> {
    postcard::from_bytes(bytes).ok()
}
