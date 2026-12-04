#[cfg(feature = "mods")]
mod disk;
#[cfg(feature = "mods")]
pub mod export;
#[cfg(feature = "mods")]
pub mod import;
#[cfg(feature = "bcm")]
mod package;

use std::path::{Component, Path};

use serde::{Deserialize, Serialize};

#[cfg(feature = "mods")]
pub use disk::{ModData, ModDataState, adopt, adopt_as, create, disable, enable, ensure, ensure_as, find, find_all, locate, patch_root, place, reserved, taken};
#[cfg(feature = "bcm")]
pub use package::Package;

pub const METADATA: &str = "metadata.json";

pub const ICON: &str = "icon.png";

pub const PATCH: &str = "patch";

#[cfg(feature = "mods")]
pub(crate) const LIBRARIES: &str = "libraries";
#[cfg(feature = "mods")]
pub(crate) const CACHE: &str = ".cache";

const LOOSE: &str = "loose";
const NESTED: [&str; 3] = ["patch/", "loose/", "icons/"];
const PACK_PARTS: [&str; 2] = ["assets/DownloadLocal.list", "assets/DownloadLocal.pack"];
const ASSETS: &str = "assets";
const JUNK: [&str; 5] = [".dat", ".lock", ".pack", ".list", ".dex"];

pub fn placement(name: &str) -> Option<(String, bool)> {
    let path = Path::new(name);
    let file = path.file_name()?.to_string_lossy().into_owned();

    if NESTED.iter().any(|nested| name.starts_with(nested)) {
        let nested = path.components().all(|part| matches!(part, Component::Normal(_)));

        return nested.then(|| (name.to_owned(), false));
    }

    if PACK_PARTS.contains(&name) {
        return Some((file, true));
    }

    if file == METADATA {
        return Some((format!("{PATCH}/{file}"), false));
    }

    if path.parent() != Some(Path::new(ASSETS)) {
        return None;
    }

    let is_download_tsv = file.starts_with("download") && file.ends_with(".tsv");
    let is_junk = JUNK.iter().any(|junk| file.ends_with(junk));

    (!is_download_tsv && !is_junk).then(|| (format!("{LOOSE}/{file}"), false))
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

    if name == METADATA {
        return Some((format!("{PATCH}/{METADATA}"), false));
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
        assert_eq!(kept_placement("patch/udi038_f.png"), Some(("patch/udi038_f.png".to_owned(), false)));
        assert_eq!(kept_placement("other/deep/udi038_f.png"), Some(("other/deep/udi038_f.png".to_owned(), false)));
        assert_eq!(kept_placement("libraries/x86.so"), Some(("libraries/x86.so".to_owned(), false)));
        assert_eq!(kept_placement("metadata.json"), Some(("patch/metadata.json".to_owned(), false)));
        assert_eq!(kept_placement("assets/DownloadLocal.pack"), Some(("DownloadLocal.pack".to_owned(), true)));
        assert_eq!(kept_placement("../escape.png"), None);
        assert_eq!(kept_placement("other/../../escape.png"), None);
        assert_eq!(kept_placement("/rooted.png"), None);
    }

    // An APK is a zip with its own files at the top, and none of those are mod files.
    #[test]
    fn the_top_of_an_apk_is_not_mod_content() {
        assert_eq!(placement("classes.dex"), None);
        assert_eq!(placement("AndroidManifest.xml"), None);
        assert_eq!(placement("assets/udi038_f.png"), Some(("loose/udi038_f.png".to_owned(), false)));
    }
}
