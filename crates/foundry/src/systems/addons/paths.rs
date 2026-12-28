use std::fs;
use std::path::PathBuf;

use tracing::{debug, error};

use crate::common::system::dirs;

pub use super::{AddonStatus, Presence};

#[cfg(target_os = "windows")]
pub(crate) const ADB_BIN: &str = "adb.exe";
#[cfg(not(target_os = "windows"))]
pub(crate) const ADB_BIN: &str = "adb";

#[cfg(target_os = "windows")]
pub(crate) const FFMPEG_BIN: &str = "ffmpeg.exe";
#[cfg(not(target_os = "windows"))]
pub(crate) const FFMPEG_BIN: &str = "ffmpeg";

pub(crate) fn get_tools_dir() -> PathBuf {
    let base_dir = dirs::data().map_or_else(|| PathBuf::from("tools"), |data_dir| data_dir.join("tools"));

    if !base_dir.exists() {
        debug!("Tools directory missing, creating at {:?}", base_dir);
        if let Err(err) = fs::create_dir_all(&base_dir) {
            error!("Failed to create base tools directory: {}", err);
        }
    }

    base_dir
}

pub fn adb_status() -> Presence {
    if get_tools_dir().join("adb").join(ADB_BIN).exists() { Presence::Installed } else { Presence::Missing }
}

pub fn ffmpeg_status() -> Presence {
    if get_tools_dir().join("ffmpeg").join(FFMPEG_BIN).exists() { Presence::Installed } else { Presence::Missing }
}
