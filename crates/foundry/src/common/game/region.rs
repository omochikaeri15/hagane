use std::path::{Path, PathBuf};

use codex::combat::Separator;
use serde::Deserialize;
use serde::Serialize;

use crate::Vfs;

#[cfg(any(feature = "mods", feature = "seedtrack"))]
const GAME: &str = "battlecats";

#[derive(PartialEq, Eq, PartialOrd, Ord, Hash, Clone, Copy, Debug, Deserialize, Serialize)]
pub enum Region {
    Ja,
    En,
    Tw,
    Ko,
}

#[derive(Clone, Copy, Debug)]
pub struct RegionMetadata {
    pub package_suffix: &'static str,
    pub display_name: &'static str,
}

impl Region {
    pub const fn metadata(&self) -> RegionMetadata {
        match self {
            Region::Ja => RegionMetadata {
                package_suffix: "",
                display_name: "Japan",
            },
            Region::En => RegionMetadata {
                package_suffix: "en",
                display_name: "Global",
            },
            Region::Tw => RegionMetadata {
                package_suffix: "tw",
                display_name: "Taiwan",
            },
            Region::Ko => RegionMetadata {
                package_suffix: "kr",
                display_name: "Korea",
            },
        }
    }

    #[cfg(any(feature = "mods", feature = "seedtrack"))]
    pub(crate) fn from_package(package: &str) -> Option<Self> {
        let tail = package.rsplit('.').next()?.strip_prefix(GAME)?;

        if tail.is_empty() {
            return Some(Region::Ja);
        }

        tail.parse().ok()
    }
}

impl std::str::FromStr for Region {
    type Err = ();

    fn from_str(input_string: &str) -> Result<Self, Self::Err> {
        match input_string.to_lowercase().as_str() {
            "ja" | "jp" | "battlecats" => Ok(Region::Ja),
            "en" => Ok(Region::En),
            "tw" => Ok(Region::Tw),
            "ko" | "kr" => Ok(Region::Ko),
            _ => Err(()),
        }
    }
}

pub fn text_separator(name: &str) -> Separator {
    Separator::localized(name)
}

#[cfg(all(test, any(feature = "mods", feature = "seedtrack")))]
mod tests {
    use super::*;

    #[test]
    fn packages_name_their_region() {
        assert_eq!(Region::from_package("jp.co.ponos.battlecats"), Some(Region::Ja));
        assert_eq!(Region::from_package("jp.co.ponos.battlecatsen"), Some(Region::En));
        assert_eq!(Region::from_package("jp.co.ponos.battlecatskr"), Some(Region::Ko));
        assert_eq!(Region::from_package("jp.co.ponos.battlecatsenmod"), None);
        assert_eq!(Region::from_package("base"), None);
    }
}

pub fn pinned(vfs: &Vfs, base: &str, code: &str) -> Option<PathBuf> {
    let path = Path::new(base);
    let stem = path.file_stem()?.to_str()?;
    let extension = path.extension()?.to_str()?;

    vfs.locate(base).or_else(|| vfs.locate(&format!("{stem}_{code}.{extension}")))
}
