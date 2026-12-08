use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use codex::library::Library;
use tracing::{debug, error, info, warn};
use zip::ZipArchive;

use super::merge::{self, Dense, Table};
use super::native;

const SIGNED: u32 = 24;
const LIBRARIES: &str = "lib/";
const DEX_MAGIC: &[u8] = b"dex\n";
const DEX: [(&[u8], u32); 5] = [(b"035", 1), (b"037", 24), (b"038", 26), (b"039", 28), (b"040", 29)];
const UNKNOWN_DEX: &str = "its code is in a dex format Hagane does not know";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Floor {
    Stays,
    Held(&'static str),
    Lowered { level: u32, dense: bool },
}

pub(crate) fn settle(wanted: Option<u32>, stamped: Option<u32>, apk: &Path, extra: &[(String, PathBuf)], dropped: &[String], table: Option<&Path>) -> Result<Floor, String> {
    let (Some(wanted), Some(stamped)) = (wanted, stamped) else {
        return Ok(Floor::Stays);
    };
    let asked = wanted.max(SIGNED);

    if stamped <= asked {
        debug!(stamped, asked, "The APK already installs as far down as the patch runs");
        return Ok(Floor::Stays);
    }

    let Some(needed) = bound(apk, extra, dropped)? else {
        warn!(stamped, "Keeping the APK's minimum Android version: {UNKNOWN_DEX}");
        return Ok(Floor::Held(UNKNOWN_DEX));
    };
    let level = asked.max(needed);

    if stamped <= level {
        debug!(stamped, asked, needed, "The APK's own code holds its minimum Android version where it is");
        return Ok(Floor::Stays);
    }

    let dense = match table.map(densify).transpose()? {
        Some(Dense::Held(reason)) => {
            warn!(stamped, "Keeping the APK's minimum Android version: {reason}");
            return Ok(Floor::Held(reason));
        }
        Some(Dense::Rewritten(chunks)) => chunks > 0,
        None => false,
    };

    info!(stamped, level, asked, needed, dense, "Lowering the APK's minimum Android version");
    Ok(Floor::Lowered { level, dense })
}

fn densify(path: &Path) -> Result<Dense, String> {
    let failed = |reason: String| {
        error!(path = %path.display(), reason = %reason, "The resource table cannot be rewritten for older Android versions");
        format!("Could not rewrite the APK's resources for older Android versions: {reason}")
    };

    let bytes = fs::read(path).map_err(|reason| failed(reason.to_string()))?;
    let mut parsed = Table::parse(&bytes).map_err(failed)?;
    let outcome = parsed.densify().map_err(failed)?;

    if let Dense::Rewritten(chunks) = outcome
        && chunks > 0
    {
        debug!(chunks, "Rewrote resource chunks dense at their type's entry count");
        fs::write(path, parsed.write().map_err(failed)?).map_err(|reason| failed(reason.to_string()))?;
    }

    Ok(outcome)
}

fn dex(magic: &[u8]) -> Option<u32> {
    let version = magic.strip_prefix(DEX_MAGIC)?.strip_suffix(&[0])?;

    DEX.iter().find(|(held, _)| *held == version).map(|(_, level)| *level)
}

fn library(bytes: &[u8]) -> Option<u32> {
    Library::parse(bytes).ok()?.api_level()
}

fn shipped(name: &str) -> bool {
    name.starts_with(LIBRARIES) && native::is_library(name)
}

fn bound(apk: &Path, extra: &[(String, PathBuf)], dropped: &[String]) -> Result<Option<u32>, String> {
    let failed = |reason: String| {
        error!(apk = %apk.display(), reason = %reason, "The APK's code cannot be read for its minimum Android version");
        format!("Could not read the APK's code: {reason}")
    };

    let file = File::open(apk).map_err(|reason| failed(reason.to_string()))?;
    let mut archive = ZipArchive::new(file).map_err(|reason| failed(reason.to_string()))?;
    let mut needed = 0;

    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|reason| failed(reason.to_string()))?;
        let name = entry.name().to_string();

        if merge::code(&name) {
            let mut magic = [0u8; 8];
            let Some(level) = entry.read_exact(&mut magic).ok().and_then(|()| dex(&magic)) else {
                warn!(file = %name, magic = ?magic, "A dex file is in a format with no known Android version");
                return Ok(None);
            };

            debug!(file = %name, level, "A dex file sets the lowest Android version");
            needed = needed.max(level);
        } else if shipped(&name) && !dropped.contains(&name) && !extra.iter().any(|(held, _)| *held == name) {
            let mut bytes = Vec::new();

            entry.read_to_end(&mut bytes).map_err(|reason| failed(reason.to_string()))?;

            if let Some(level) = library(&bytes) {
                debug!(file = %name, level, "A library states the Android version it was built for");
                needed = needed.max(level);
            }
        }
    }

    for (name, path) in extra.iter().filter(|(name, _)| shipped(name)) {
        let bytes = fs::read(path).map_err(|reason| failed(format!("{}: {reason}", path.display())))?;

        if let Some(level) = library(&bytes) {
            debug!(file = %name, level, "An added library states the Android version it was built for");
            needed = needed.max(level);
        }
    }

    Ok(Some(needed))
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    use super::*;

    fn apk(name: &str, entries: &[(&str, &[u8])]) -> PathBuf {
        let path = std::env::temp_dir().join(format!("hagane-floor-{}-{name}.apk", std::process::id()));
        let mut writer = ZipWriter::new(File::create(&path).unwrap());

        for (entry, bytes) in entries {
            writer.start_file(*entry, SimpleFileOptions::default()).unwrap();
            writer.write_all(bytes).unwrap();
        }

        writer.finish().unwrap();
        path
    }

    #[test]
    fn a_dex_version_names_the_android_that_first_ran_it() {
        assert_eq!(dex(b"dex\n035\0"), Some(1));
        assert_eq!(dex(b"dex\n037\0"), Some(24));
        assert_eq!(dex(b"dex\n040\0"), Some(29));
        assert_eq!(dex(b"dex\n041\0"), None);
        assert_eq!(dex(b"cdex001\0"), None);
    }

    // The patch only speaks for itself: the game's own code can hold the floor above what the line asks.
    #[test]
    fn the_floor_is_the_highest_of_the_line_the_code_and_the_signature() {
        let old = apk("old", &[("classes.dex", b"dex\n035\0"), ("classes2.dex", b"dex\n037\0"), ("assets/classes.dex", b"dex\n041\0")]);
        let new = apk("new", &[("classes.dex", b"dex\n039\0")]);
        let odd = apk("odd", &[("classes.dex", b"dex\n041\0")]);
        let settled = |wanted, stamped, path: &Path| settle(wanted, stamped, path, &[], &[], None).unwrap();

        assert_eq!(settled(Some(24), Some(32), &old), Floor::Lowered { level: 24, dense: false });
        assert_eq!(settled(Some(21), Some(32), &old), Floor::Lowered { level: 24, dense: false });
        assert_eq!(settled(Some(26), Some(32), &old), Floor::Lowered { level: 26, dense: false });
        assert_eq!(settled(Some(24), Some(32), &new), Floor::Lowered { level: 28, dense: false });
        assert_eq!(settled(Some(24), Some(28), &new), Floor::Stays);
        assert_eq!(settled(Some(24), Some(24), &old), Floor::Stays);
        assert_eq!(settled(Some(30), Some(29), &old), Floor::Stays, "a floor is never raised");
        assert_eq!(settled(None, Some(32), &old), Floor::Stays);
        assert_eq!(settled(Some(24), None, &old), Floor::Stays);
        assert_eq!(settled(Some(24), Some(32), &odd), Floor::Held(UNKNOWN_DEX));

        for path in [old, new, odd] {
            let _ = fs::remove_file(path);
        }
    }
}
