#[cfg(feature = "bcu")]
pub mod bcu;
#[cfg(feature = "mods")]
mod disk;
#[cfg(feature = "mods")]
pub mod export;
#[cfg(not(feature = "mods"))]
mod flat;
#[cfg(feature = "mods")]
pub mod import;
#[cfg(feature = "bcm")]
mod package;
#[cfg(feature = "bcm")]
pub mod store;
#[cfg(any(feature = "mods", feature = "editing"))]
pub mod update;

use std::ffi::OsStr;
use std::io;
use std::path::{Component, Path, PathBuf};

#[cfg(feature = "mods")]
use codex::common::Region;
#[cfg(feature = "mods")]
use codex::pack::cryptology::Keys;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
#[cfg(feature = "mods")]
use tracing::error;

use crate::Vfs;

#[cfg(feature = "mods")]
use crate::domains::settings::UserKeys;

#[cfg(feature = "mods")]
pub use disk::{ModData, ModDataState, adopt, adopt_as, assets_root, create, disable, enable, ensure, ensure_as, locate, place, reserved, taken};
#[cfg(not(feature = "mods"))]
pub use flat::{ensure, ensure_as};
#[cfg(feature = "bcm")]
pub use package::Package;

pub const METADATA: &str = ".meta";

pub const ICON: &str = "icon.png";

#[cfg(feature = "mods")]
pub(crate) const ASSETS: &str = "assets";

#[cfg(feature = "mods")]
pub(crate) const FILES: &str = ".files";
#[cfg(feature = "mods")]
pub(crate) const CACHE: &str = ".cache";

pub const NOTICE_TITLE: &str = "Proprietary Information Required";

pub const NOTICE: &str = "Hagane requires proprietary information before it can be used to create or edit mods. Return when you provide this information to Hagane and you will gain access to mod creation and editing.";

const PACK_PARTS: [&str; 2] = ["assets/DownloadLocal.list", "assets/DownloadLocal.pack"];

#[cfg(feature = "mods")]
pub(crate) fn ciphers(user_keys: &UserKeys) -> Result<Keys, String> {
    let owned = user_keys.as_tuples();
    let tuples: Vec<(Region, &str, &str)> = owned.iter().map(|(key, iv, region)| (*region, key.as_str(), iv.as_str())).collect();

    Keys::parse(&tuples).map_err(|reason| {
        error!(reason = %reason, "The decryption keys cannot be read");
        reason.to_string()
    })
}

#[cfg(feature = "mods")]
pub fn barred() -> Option<&'static str> {
    (!UserKeys::load().proven()).then_some(NOTICE)
}

#[cfg(feature = "mods")]
pub(crate) fn permit(emit_log: &(dyn Fn(String) + Sync)) -> Result<(), String> {
    emit_log("Validating permissions...".to_string());

    if barred().is_some() {
        emit_log("ERROR: Permission denied, proprietary information required".to_string());
        return Err("Permission denied".to_string());
    }

    emit_log("Permission granted.".to_string());
    Ok(())
}

pub fn find(vfs: &Vfs, mod_name: &str, source: &Path) -> Option<PathBuf> {
    let name = source.file_name().and_then(OsStr::to_str)?;

    vfs.rooted(mod_name, name)
}

pub fn find_all<'a>(vfs: &Vfs, mod_name: &str, names: impl IntoIterator<Item = &'a str>) -> FxHashMap<&'a str, PathBuf> {
    names
        .into_iter()
        .filter_map(|name| Some((name, vfs.rooted(mod_name, name)?)))
        .collect()
}

pub fn lodge(vfs: &Vfs, mod_name: &str, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    let Some(path) = vfs.berth(mod_name, name) else {
        return shelved(mod_name, name, bytes);
    };

    vfs.write(&path, bytes)?;

    Ok(path)
}

#[cfg(feature = "mods")]
fn shelved(mod_name: &str, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    create(mod_name, name, bytes)
}

#[cfg(not(feature = "mods"))]
fn shelved(mod_name: &str, name: &str, _bytes: &[u8]) -> io::Result<PathBuf> {
    Err(io::Error::new(io::ErrorKind::NotFound, format!("{mod_name} is not mounted, so {name} has nowhere to go")))
}

pub fn kept_placement(name: &str) -> Option<(String, bool)> {
    let path = Path::new(name);
    let file = path.file_name()?.to_string_lossy();

    if PACK_PARTS.contains(&name) {
        return Some((file.into_owned(), true));
    }

    if !path.components().all(|part| matches!(part, Component::Normal(_))) {
        return None;
    }

    Some((name.to_owned(), false))
}

fn default_source() -> String {
    "Hagane".to_string()
}

fn default_package() -> String {
    "".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModMetadata {
    #[serde(default)] pub title: String,
    #[serde(default)] pub author: String,
    #[serde(default)] pub version: String,
    #[serde(default)] pub description: String,
    #[serde(default = "default_package")] pub package: String,
    #[serde(default = "default_source")] pub source: String,
}

impl Default for ModMetadata {
    fn default() -> Self {
        Self {
            title: String::new(),
            author: String::new(),
            version: String::new(),
            description: String::new(),
            package: default_package(),
            source: default_source(),
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    // A modder keeps files in whatever folders they like, and a BCM gives every one of them back
    // where it was. Only a path that would climb out of the mod is refused.
    #[test]
    fn a_file_anywhere_in_a_bcm_survives_the_round_trip() {
        assert_eq!(kept_placement("269_c.maanim"), Some(("269_c.maanim".to_owned(), false)));
        assert_eq!(kept_placement("assets/udi038_f.png"), Some(("assets/udi038_f.png".to_owned(), false)));
        assert_eq!(kept_placement("other/deep/udi038_f.png"), Some(("other/deep/udi038_f.png".to_owned(), false)));
        assert_eq!(kept_placement(".meta"), Some((".meta".to_owned(), false)));
        assert_eq!(kept_placement("assets/DownloadLocal.pack"), Some(("DownloadLocal.pack".to_owned(), true)));
        assert_eq!(kept_placement("../escape.png"), None);
        assert_eq!(kept_placement("other/../../escape.png"), None);
        assert_eq!(kept_placement("/rooted.png"), None);
    }
}
