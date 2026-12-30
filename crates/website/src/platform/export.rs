use serde::{Deserialize, Serialize};

use foundry::domains::cat::scanner::CatEntry;
use foundry::domains::enemy::scanner::EnemyEntry;
use foundry::domains::settings::AnimSettings;
use foundry::systems::animation::export::{ExportRequest, ShowcaseLengths};
use foundry::systems::combat::Bodies;

use super::{Bytes, bulk};

#[derive(Clone, Serialize, Deserialize)]
pub enum Subject {
    Cat(Box<CatEntry>, u32),
    Enemy(Box<EnemyEntry>),
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Reel {
    pub subject: Subject,
    pub priority: Vec<String>,
    #[serde(with = "bulk::files")]
    pub files: Vec<(Box<str>, Bytes)>,
    pub motion: Option<u32>,
    pub offset: Option<u32>,
    pub targets: Bodies,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Take {
    pub reel: Reel,
    pub request: ExportRequest,
    pub region: (f32, f32),
    pub zoom: f32,
    pub marks: Option<AnimSettings>,
}

#[derive(Clone, Serialize, Deserialize)]
pub enum Job {
    Export(Box<Take>),
    Loop { reel: Reel, tolerance: f32, least: i32, most: Option<i32> },
    Bounds { reel: Reel, cull: f32, lengths: Option<ShowcaseLengths>, range: (i32, i32) },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Event {
    Ready,
    Rendered(u32),
    Encoded(u32),
    Searching(u32),
    Looped(i32, i32),
    Lost(String),
    Bounded(Option<[f32; 4]>),
    Done {
        name: String,
        mime: String,
        #[serde(skip)]
        bytes: Bytes,
    },
    Failed(String),
}

impl Event {
    pub fn ends(&self) -> bool {
        !matches!(self, Event::Ready | Event::Rendered(_) | Event::Encoded(_) | Event::Searching(_))
    }
}
