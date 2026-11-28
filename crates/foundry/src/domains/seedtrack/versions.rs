use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::common::io::json;
use crate::common::region::Region;

use super::file_code;

const FILE: &str = "game_versions.json";
const GAME: &str = "battlecats";
const PLACES: usize = 3;
const PLACE_SCALE: u32 = 100;

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
struct Versions {
    held: BTreeMap<String, String>,
}

fn parts(version: &str) -> Option<[u32; PLACES]> {
    let mut split = version.trim().split('.');
    let parts = [split.next()?.parse().ok()?, split.next()?.parse().ok()?, split.next()?.parse().ok()?];

    (split.next().is_none() && parts[1] < PLACE_SCALE && parts[2] < PLACE_SCALE).then_some(parts)
}

pub fn valid(version: &str) -> bool {
    parts(version).is_some()
}

pub(super) fn client(version: &str) -> Option<String> {
    let [major, minor, patch] = parts(version)?;

    Some((major * PLACE_SCALE * PLACE_SCALE + minor * PLACE_SCALE + patch).to_string())
}

fn package_region(package: &str) -> Option<Region> {
    let tail = package.rsplit('.').next()?.strip_prefix(GAME)?;

    if tail.is_empty() {
        return Some(Region::Ja);
    }

    tail.parse().ok()
}

fn load() -> Versions {
    json::load_state(FILE).unwrap_or_default()
}

fn save(versions: &Versions) {
    if let Err(err) = json::save_state(FILE, versions) {
        warn!("The game versions for Seedtrack could not be saved: {}", err);
    }
}

pub fn note<'a>(builds: impl IntoIterator<Item = (&'a str, &'a str)>) {
    let mut versions = load();
    let before = versions.clone();

    for (package, name) in builds {
        let (Some(region), true) = (package_region(package), valid(name)) else {
            continue;
        };

        versions.held.insert(file_code(region).to_owned(), name.trim().to_owned());
    }

    if versions != before {
        info!(versions = ?versions.held, "Recorded the imported game versions");
        save(&versions);
    }
}

pub fn set(region: Region, version: &str) -> bool {
    if !valid(version) {
        return false;
    }

    let mut versions = load();
    versions.held.insert(file_code(region).to_owned(), version.trim().to_owned());
    save(&versions);

    true
}

pub fn get(region: Region) -> Option<String> {
    load().held.remove(file_code(region))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_become_the_clients_number() {
        assert_eq!(client("16.0.0").as_deref(), Some("160000"));
        assert_eq!(client("15.7.1").as_deref(), Some("150701"));
        assert_eq!(client("15.10.2").as_deref(), Some("151002"));
        assert_eq!(client("15.7"), None);
        assert_eq!(client("15.7.1.2"), None);
        assert_eq!(client("v15.7.1"), None);
    }

    #[test]
    fn packages_name_their_region() {
        assert_eq!(package_region("jp.co.ponos.battlecats"), Some(Region::Ja));
        assert_eq!(package_region("jp.co.ponos.battlecatsen"), Some(Region::En));
        assert_eq!(package_region("jp.co.ponos.battlecatskr"), Some(Region::Ko));
        assert_eq!(package_region("base"), None);
    }
}
