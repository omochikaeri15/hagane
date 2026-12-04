use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use codex::common::Region;
use codex::pack::cryptology::{self, Decrypted, Keys, PackEntry};
use tracing::{debug, error, info};
use zip::ZipArchive;
use zip::result::ZipError;

use crate::common::io::APP_LANGUAGES;
use crate::domains::settings::UserKeys;
use crate::systems::apk::patch::{Edit, Lines};
use crate::systems::apk::placement;

const ASSETS: &str = "assets/";
const LIST: &str = ".list";
const PACK: &str = ".pack";
const HABAKI: &str = "assets/habaki/";
const IMAGE_DATA: &str = "imagedata";

#[derive(Default)]
pub(super) struct Placement<'a> {
    pub(super) packed: Vec<PathBuf>,
    pub(super) assets: Vec<(String, PathBuf)>,
    pub(super) deferred: BTreeMap<&'a str, Vec<&'a Edit>>,
}

pub(super) fn is_placed(entry: &str) -> bool {
    entry.starts_with(HABAKI)
}

pub(super) fn keys(user_keys: &UserKeys) -> Result<Keys, String> {
    let owned = user_keys.as_tuples();
    let tuples: Vec<(Region, &str, &str)> = owned.iter().map(|(key, iv, region)| (*region, key.as_str(), iv.as_str())).collect();

    Keys::parse(&tuples).map_err(|reason| {
        error!(reason = %reason, "The decryption keys cannot be read");
        reason.to_string()
    })
}

pub(super) fn place<'a>(
    lines: &'a Lines,
    contents: &mut BTreeMap<String, PathBuf>,
    apk: &Path,
    own: &str,
    into: &Path,
    keys: &Keys,
    log: &impl Fn(String),
) -> Result<Placement<'a>, String> {
    if lines.files.is_empty() && lines.edits.is_empty() && lines.assets.is_empty() {
        return Ok(Placement::default());
    }

    let shipped: Vec<&String> = lines.assets.iter().filter(|name| contents.contains_key(*name)).collect();
    let mut held: BTreeMap<&str, Cow<'_, [u8]>> = BTreeMap::new();

    for (name, content) in &lines.files {
        if let Some(path) = contents.get(name) {
            error!(file = %name, path = %path.display(), "The patch and the mod both place one file");
            return Err(format!("The patch places {name}, and so does the mod ({}). Remove one of them", path.display()));
        }

        debug!(file = %name, "The patch places a file");
        log(format!("The patch places {name}"));
        held.insert(name, Cow::Borrowed(content.as_slice()));
    }

    let mut tables: BTreeMap<&str, Vec<&Edit>> = BTreeMap::new();
    let mut placement = Placement::default();

    for edit in &lines.edits {
        tables.entry(edit.file.as_str()).or_default().push(edit);
    }

    for (file, edits) in tables {
        if lines.editable && !held.contains_key(file) && !contents.contains_key(file) {
            debug!(file, "The patch edits every pack copy of a file in place");
            log(format!("The patch edits {file} in every pack that holds it"));
            placement.deferred.insert(file, edits);
            continue;
        }

        let source = if let Some(placed) = held.remove(file) {
            placed.into_owned()
        } else if let Some(path) = contents.remove(file) {
            debug!(file, path = %path.display(), "The patch edits the mod's own copy");
            fs::read(&path).map_err(|reason| {
                error!(file, path = %path.display(), reason = %reason, "The mod's copy of an edited file cannot be read");
                format!("Could not read the mod's {file}: {reason}")
            })?
        } else {
            game_file(apk, file, own, keys)?
        };

        let edited = edits.into_iter().try_fold(source, |bytes, edit| placement::edit(&bytes, edit)).map_err(|reason| {
            error!(file, reason = %reason, "A patch edit cannot be applied");
            format!("The patch cannot edit {file}: {reason}")
        })?;

        log(format!("The patch edits {file}"));
        held.insert(file, Cow::Owned(edited));
    }

    fs::create_dir_all(into).map_err(|reason| format!("Could not create {}: {reason}", into.display()))?;

    for (name, bytes) in &held {
        let path = into.join(name);

        fs::write(&path, bytes).map_err(|reason| {
            error!(file = name, reason = %reason, "Could not write a placed file");
            format!("Could not write {name}: {reason}")
        })?;

        placement.packed.push(path);
    }

    for name in shipped {
        let path = match contents.get(name) {
            Some(path) => path.clone(),
            None => into.join(name),
        };

        debug!(file = %name, "Copying a mod file into the patch's assets");
        log(format!("Copying {name} into the patch's assets"));
        placement.assets.push((format!("{HABAKI}{name}"), path));
    }

    info!(packed = placement.packed.len(), assets = placement.assets.len(), "The patch's files are placed");
    Ok(placement)
}

pub(super) fn strip(apk: &Path, own: &str, placed: &[&str], into: &Path, keys: &Keys, log: &impl Fn(String)) -> Result<Option<Vec<PathBuf>>, String> {
    let mut archive = open(apk)?;
    let Some(list) = entry(&mut archive, &format!("{ASSETS}{own}{LIST}"))? else {
        return Ok(None);
    };
    let Some(pack) = entry(&mut archive, &format!("{ASSETS}{own}{PACK}"))? else {
        return Ok(None);
    };

    let text = cryptology::decrypt_list(&list).map_err(|reason| {
        error!(reason = %reason, "The APK's own pack list cannot be read");
        format!("Could not read the APK's {own} list: {reason}")
    })?;

    let items = PackEntry::parse(&text);

    if !items.iter().any(|item| placed.contains(&item.name.as_str())) {
        return Ok(None);
    }

    log(format!("Taking files placed elsewhere out of {own}"));
    fs::create_dir_all(into).map_err(|reason| format!("Could not create {}: {reason}", into.display()))?;

    let mut kept = Vec::new();

    for item in items {
        if placed.contains(&item.name.as_str()) {
            debug!(file = %item.name, "Leaving out a file placed elsewhere");
            continue;
        }

        let bytes = decrypted(&item, &pack, own, keys)?;
        let path = into.join(&item.name);

        fs::write(&path, bytes).map_err(|reason| format!("Could not write {}: {reason}", item.name))?;
        kept.push(path);
    }

    Ok(Some(kept))
}

fn game_file(apk: &Path, name: &str, own: &str, keys: &Keys) -> Result<Vec<u8>, String> {
    let mut archive = open(apk)?;
    let lists: Vec<String> = archive
        .file_names()
        .filter_map(|entry| entry.strip_prefix(ASSETS)?.strip_suffix(LIST))
        .filter(|stem| !stem.contains('/') && *stem != own)
        .map(str::to_string)
        .collect();

    let mut found = Vec::new();

    for stem in lists {
        let Some(list) = entry(&mut archive, &format!("{ASSETS}{stem}{LIST}"))? else { continue; };
        let Ok(text) = cryptology::decrypt_list(&list) else {
            debug!(pack = %stem, "Skipping a pack list that does not decrypt");
            continue;
        };

        if let Some(item) = PackEntry::parse(&text).into_iter().find(|item| item.name == name) {
            found.push((stem, item));
        }
    }

    if found.len() > 1 {
        found.retain(|(stem, _)| !regional(stem));
    }

    let (stem, item) = match found.len() {
        1 => found.remove(0),
        0 => {
            error!(file = name, "An edited file is in none of the game's packs");
            return Err(format!("The patch edits {name}, which is not in this APK's game data"));
        }
        _ => {
            let packs: Vec<&str> = found.iter().map(|(stem, _)| stem.as_str()).collect();
            error!(file = name, packs = ?packs, "An edited file is in several of the game's packs");
            return Err(format!("The patch edits {name}, which is in several packs ({}), so which one the game reads is unclear", packs.join(", ")));
        }
    };

    let mut pack = archive.by_name(&format!("{ASSETS}{stem}{PACK}")).map_err(|reason| {
        error!(pack = %stem, reason = %reason, "A pack named by its list is missing");
        format!("Could not open the game's {stem} pack: {reason}")
    })?;

    io::copy(&mut pack.by_ref().take(item.offset), &mut io::sink()).map_err(|reason| reason.to_string())?;

    let mut chunk = Vec::with_capacity(item.aligned_size());
    pack.take(item.aligned_size() as u64).read_to_end(&mut chunk).map_err(|reason| reason.to_string())?;

    debug!(file = name, pack = %stem, "Read the game's copy of an edited file");
    decrypted(&PackEntry { name: item.name, offset: 0, size: item.size }, &chunk, &stem, keys)
}

fn decrypted(item: &PackEntry, pack: &[u8], stem: &str, keys: &Keys) -> Result<Vec<u8>, String> {
    let failed = || {
        error!(file = %item.name, pack = stem, "A pack entry cannot be decrypted");
        format!("Could not decrypt {} from {stem}. Check the keys", item.name)
    };

    match item.extract(pack, keys) {
        Some((bytes, origin)) if origin != Decrypted::Passthrough || raw(stem) => Ok(bytes),
        _ => Err(failed()),
    }
}

pub(super) fn raw(stem: &str) -> bool {
    stem.to_ascii_lowercase().contains(IMAGE_DATA)
}

fn regional(stem: &str) -> bool {
    stem.rsplit_once('_').is_some_and(|(_, code)| APP_LANGUAGES.iter().any(|(language, _)| *language == code))
}

pub(super) fn open(apk: &Path) -> Result<ZipArchive<File>, String> {
    File::open(apk)
        .map_err(|reason| reason.to_string())
        .and_then(|file| ZipArchive::new(file).map_err(|reason| reason.to_string()))
        .map_err(|reason| {
            error!(apk = %apk.display(), reason = %reason, "The APK cannot be opened to read its packs");
            format!("Could not open the APK: {reason}")
        })
}

pub(super) fn entry(archive: &mut ZipArchive<File>, name: &str) -> Result<Option<Vec<u8>>, String> {
    let mut file = match archive.by_name(name) {
        Ok(file) => file,
        Err(ZipError::FileNotFound) => return Ok(None),
        Err(reason) => return Err(format!("Could not read {name} from the APK: {reason}")),
    };

    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|reason| format!("Could not read {name} from the APK: {reason}"))?;

    Ok(Some(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::systems::apk::patch::Edit;

    // A modder's own table is the one the patch changes, and the file in the mod stays as it was.
    #[test]
    fn an_edit_lands_on_the_mods_own_copy() {
        let root = std::env::temp_dir().join(format!("hagane-mod-edit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("folder");

        let own = root.join("table.tsv");
        fs::write(&own, "row\tmodded\r\n").expect("mod file");

        let lines = Lines {
            edits: vec![Edit { file: "table.tsv".to_string(), key: b"row".to_vec(), column: 1, value: b"patched".to_vec(), separator: b'\t' }],
            ..Lines::default()
        };
        let mut contents = BTreeMap::from([("table.tsv".to_string(), own.clone())]);

        let placed = place(&lines, &mut contents, &root.join("no.apk"), "DownloadLocal", &root.join("placed"), &Keys::default(), &|_| {}).expect("placed");
        let packed = fs::read(&placed.packed[0]).expect("result");
        let kept = fs::read(&own).expect("mod file");
        let _ = fs::remove_dir_all(&root);

        assert_eq!(packed, b"row\tpatched\r\n");
        assert_eq!(kept, b"row\tmodded\r\n");
        assert!(contents.is_empty(), "the mod's copy is not packed a second time");
    }
}
