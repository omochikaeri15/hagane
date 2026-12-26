mod apng;
mod avif;
pub mod encoding;
pub mod find_bounds;
#[cfg(feature = "export")]
pub mod find_loop;
mod frames;
mod gif;
mod jxl;
#[cfg(feature = "export")]
pub mod leader;
pub mod process;
pub mod shoot;
mod webp;

pub use frames::Feed;

use std::path::PathBuf;

use codex::graphics::rig::BoundingBox;
use serde::{Deserialize, Serialize};

use super::Role;

pub const BACKGROUND: [u8; 4] = [80, 80, 80, 255];

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum ExportMode {
    Manual,
    Loop,
    Showcase,
}

#[derive(Clone, Debug)]
pub enum LoopStatus {
    Searching(usize),
    Found(i32, i32),
    Error(String),
}

#[derive(Clone, Debug)]
pub enum BoundsOutcome {
    Found(BoundingBox),
    Empty,
    Aborted,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct ShowcaseLengths {
    pub walk: i32,
    pub idle: i32,
    pub attack: i32,
    pub kb: i32,
}

impl ShowcaseLengths {
    pub fn segment(self, progress: i32) -> (Role, f32) {
        let (walk, idle, attack) = (self.walk, self.idle, self.attack);

        if progress < walk {
            (Role::Walk, (progress % walk.max(1)) as f32)
        } else if progress < walk + idle {
            (Role::Idle, ((progress - walk) % idle.max(1)) as f32)
        } else if progress < walk + idle + attack {
            (Role::Attack, (progress - (walk + idle)) as f32)
        } else {
            (Role::Knockback, ((progress - (walk + idle + attack)) % self.kb.max(1)) as f32)
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FrameTiming {
    pub mode: ExportMode,
    pub frame_start: i32,
    pub frame_end: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExportRequest {
    pub timing: FrameTiming,
    pub showcase: ShowcaseLengths,
    pub file_name: Option<String>,
    pub name_prefix: String,
    pub format: ExportFormat,
    pub quality_percent: u32,
    pub compression_percent: u32,
    pub fps: u32,
    pub width: u32,
    pub height: u32,
    pub background: bool,
}

#[derive(Clone, Debug)]
pub struct ExportConfig {
    pub width: u32,
    pub height: u32,
    pub format: ExportFormat,
    pub quality_percent: u32,
    pub compression_percent: u32,
    pub fps: u32,
    pub start_frame: i32,
    pub end_frame: i32,
    pub output_path: PathBuf,
    pub base_name: String,
    pub background: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ExportFormat {
    Gif,
    WebP,
    Avif,
    Jxl,
    Png,
    Mp4,
    Mkv,
    Webm,
    Zip,
}

pub enum EncoderMessage {
    Frame(Vec<u8>, u32, u32, u32),
    Finish,
}

#[derive(Debug, Clone)]
pub enum EncoderStatus {
    Progress(u32),
    Size(u64),
    Finished,
}