use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use codex::pack::cryptology::{self, Keys, PackEntry};
use rayon::prelude::*;
use tracing::{debug, error, info, trace, warn};
use zip::ZipArchive;
use zip::result::ZipError;

use crate::common::files::solid;
use crate::domains::import::engine::keys;
use crate::domains::mods::{self, FILES};
use crate::domains::settings::UserKeys;
use crate::systems::apk::native;

use super::{decrypt, dump::{self, Dump}};

const SOLID_LOG_INTERVAL: usize = 50;
const OWN: &str = "DownloadLocal";
const ASSETS: &str = "assets/";
const PACK: &str = ".pack";
const LIST: &str = ".list";
const LIBRARIES: &str = "lib/";
const LIBRARY: &str = ".so";
const ICONS: [&str; 3] = ["icon.png", "icon_foreground.png", "push_icon.png"];
const DENSITIES: [&str; 3] = ["xxxhdpi", "xxhdpi", "xhdpi"];
const JUNK: [&str; 5] = [".dat", ".lock", ".pack", ".list", ".dex"];
const STEPS: usize = 10;

fn format_log_name(name: &str, path: &Path) -> String {
    let cleaned = name.trim_start_matches("...\\").trim_start_matches(".../");
    if cleaned.len() > 35 {
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let ext = path.extension().unwrap_or_default().to_string_lossy();
        let trunc_stem: String = stem.chars().take(20).collect();
        if !ext.is_empty() && ext.len() <= 5 {
            format!("{}....{}", trunc_stem, ext)
        } else {
            format!("{}...", trunc_stem)
        }
    } else {
        cleaned.to_string()
    }
}

pub(crate) fn run_archive(archive_path: &Path, workspace_dir: &Path, emit_log: &(dyn Fn(String) + Sync), user_keys: &UserKeys) -> Result<(), String> {
    emit_log("Opening archive...".to_string());
    info!("Opening archive for extraction: {:?}", archive_path);

    let mut archive = File::open(archive_path)
        .map_err(|error| error.to_string())
        .and_then(|file| ZipArchive::new(file).map_err(|error| error.to_string()))
        .map_err(|error| {
            error!("Failed to open the archive: {}", error);
            error
        })?;
    let keys = mods::ciphers(user_keys)?;
    let dump = Mutex::new(Dump::new(workspace_dir));

    let placed = match listing(&mut archive, OWN)?.and_then(|entries| entries.into_iter().find(|entry| entry.name == FILES)) {
        Some(entry) => {
            let text = files_text(&mut archive, &entry, &keys)?;

            emit_log("Found the mod's list of changed files".to_string());
            info!("The APK's DownloadLocal lists what the mod changed, importing exactly those files");
            listed_files(&mut archive, &text, &keys, &dump, emit_log)?
        }
        None => {
            info!("The APK lists no changed files, importing DownloadLocal, its icons and loose assets");
            everything(&mut archive, &keys, &dump, emit_log)?
        }
    };

    emit_log(format!("Extracted {placed} Files"));
    Ok(())
}

fn files_text(archive: &mut ZipArchive<File>, entry: &PackEntry, keys: &Keys) -> Result<String, String> {
    let chunks = grab(archive, OWN, std::slice::from_ref(entry))?;
    let (mut bytes, _) = cryptology::decrypt_chunk(chunks.chunk(0), &entry.name, keys);

    bytes.truncate(entry.size);

    String::from_utf8(bytes).map_err(|_| {
        error!("The mod's list of changed files is not text");
        "The mod's list of changed files cannot be read. Check the keys".to_string()
    })
}

fn listed_files(archive: &mut ZipArchive<File>, text: &str, keys: &Keys, dump: &Mutex<Dump>, log: &(dyn Fn(String) + Sync)) -> Result<usize, String> {
    let mut packs: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut loose: Vec<&str> = Vec::new();

    for path in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        match path.strip_prefix(ASSETS).and_then(|rest| rest.split_once(".pack/")) {
            Some((stem, name)) if !stem.contains('/') => {
                packs.entry(stem).or_default().insert(name);
            }
            _ => loose.push(path),
        }
    }

    let mut placed = 0;

    for (stem, names) in &packs {
        placed += unpack(archive, stem, Some(names), keys, dump, log)?;
    }

    for path in loose {
        let Some(bytes) = entry(archive, path)? else {
            warn!(path, "The mod lists a file the APK does not hold");
            log(format!("{path} is listed by the mod but missing from the APK"));
            continue;
        };

        if lock(dump).place(&placed_name(path), &bytes) {
            placed += 1;
        }
    }

    Ok(placed)
}

fn placed_name(path: &str) -> String {
    let file = Path::new(path).file_name().map_or_else(|| path.to_string(), |name| name.to_string_lossy().into_owned());

    match path.strip_prefix(LIBRARIES).and_then(|rest| rest.split_once('/')) {
        Some((abi, _)) if file.ends_with(LIBRARY) => format!("{abi}{LIBRARY}"),
        _ => file,
    }
}

fn everything(archive: &mut ZipArchive<File>, keys: &Keys, dump: &Mutex<Dump>, log: &(dyn Fn(String) + Sync)) -> Result<usize, String> {
    let mut placed = unpack(archive, OWN, None, keys, dump, log)?;

    for icon in ICONS {
        for density in DENSITIES {
            let Some(bytes) = entry(archive, &format!("res/drawable-{density}/{icon}"))? else { continue };

            if lock(dump).place(icon, &bytes) {
                trace!("Extracted APK icon: {}", icon);
                placed += 1;
            }

            break;
        }
    }

    let loose: Vec<String> = archive.file_names().filter(|name| loose_asset(name)).map(str::to_string).collect();

    for name in loose {
        let Some(bytes) = entry(archive, &name)? else { continue };

        if lock(dump).place(&placed_name(&name), &bytes) {
            placed += 1;
        }
    }

    let patched = native::patched(archive.file_names());

    for (folder, library) in patched {
        let Some(bytes) = entry(archive, &library)? else {
            error!(entry = %library, "A patched folder has no patch library");
            continue;
        };

        if lock(dump).place(&format!("{folder}{LIBRARY}"), &bytes) {
            info!(folder, "Copied a patch library out of the APK");
            log(format!("Copied the {folder} patch library"));
            placed += 1;
        }
    }

    Ok(placed)
}

fn loose_asset(name: &str) -> bool {
    let path = Path::new(name);

    if path.parent() != Some(Path::new("assets")) {
        return false;
    }

    let file = path.file_name().map(|file| file.to_string_lossy()).unwrap_or_default();
    let download_table = file.starts_with("download") && file.ends_with(".tsv");

    !download_table && !JUNK.iter().any(|junk| file.ends_with(junk))
}

fn unpack(archive: &mut ZipArchive<File>, stem: &str, wanted: Option<&BTreeSet<&str>>, keys: &Keys, dump: &Mutex<Dump>, log: &(dyn Fn(String) + Sync)) -> Result<usize, String> {
    let Some(mut entries) = listing(archive, stem)? else {
        if wanted.is_some() {
            warn!(pack = stem, "The mod lists files in a pack the APK does not hold");
            log(format!("The mod lists files in {stem}, which this APK does not hold"));
        }

        return Ok(0);
    };

    let mut seen = BTreeSet::new();

    entries.retain(|entry| wanted.is_none_or(|wanted| wanted.contains(entry.name.as_str())) && seen.insert(entry.name.clone()));

    if let Some(wanted) = wanted {
        for name in wanted.iter().filter(|name| !seen.contains(**name)) {
            warn!(pack = stem, file = name, "The mod lists a file its pack does not hold");
            log(format!("{name} is listed by the mod but missing from {stem}"));
        }
    }

    let chunks = grab(archive, stem, &entries)?;
    let total = entries.iter().filter(|entry| dump::shown(&entry.name)).count();
    let step = (total / STEPS).max(1);
    let placed = AtomicUsize::new(0);

    entries.par_iter().enumerate().for_each(|(index, entry)| {
        let (mut bytes, _) = cryptology::decrypt_chunk(chunks.chunk(index), &entry.name, keys);

        bytes.truncate(entry.size);

        if !lock(dump).place(&entry.name, &bytes) {
            return;
        }

        let current = placed.fetch_add(1, Ordering::Relaxed) + 1;

        if current.is_multiple_of(step) || current == total {
            let path = Path::new(&entry.name);
            let shown = format_log_name(&path.file_name().unwrap_or_default().to_string_lossy(), path);

            trace!("Extracted {} from {}", entry.name, stem);
            log(format!("Extracted {current} Files | Streaming: {shown}"));
        }
    });

    debug!(pack = stem, files = total, "Unpacked a pack into the mod");
    Ok(placed.into_inner())
}

fn lock(dump: &Mutex<Dump>) -> MutexGuard<'_, Dump> {
    dump.lock().unwrap_or_else(PoisonError::into_inner)
}

fn listing(archive: &mut ZipArchive<File>, stem: &str) -> Result<Option<Vec<PackEntry>>, String> {
    let Some(list) = entry(archive, &format!("{ASSETS}{stem}{LIST}"))? else {
        return Ok(None);
    };

    cryptology::decrypt_list(&list).map(|text| Some(PackEntry::parse(text))).map_err(|reason| {
        error!(pack = stem, reason = %reason, "A pack list cannot be read");
        format!("Could not read the {stem} list: {reason}")
    })
}

struct Chunks {
    unique: Vec<Vec<u8>>,
    index: Vec<usize>,
}

impl Chunks {
    fn chunk(&self, entry: usize) -> &[u8] {
        self.index.get(entry).and_then(|at| self.unique.get(*at)).map_or(&[], Vec::as_slice)
    }
}

fn grab(archive: &mut ZipArchive<File>, stem: &str, entries: &[PackEntry]) -> Result<Chunks, String> {
    let failed = |reason: String| {
        error!(pack = stem, reason = %reason, "A pack cannot be read");
        format!("Could not read the {stem} pack: {reason}")
    };

    let mut order: Vec<usize> = (0..entries.len()).collect();

    order.sort_by_key(|at| entries.get(*at).map(|entry| entry.offset));

    let mut reader = archive.by_name(&format!("{ASSETS}{stem}{PACK}")).map_err(|reason| failed(reason.to_string()))?;
    let mut chunks = Chunks { unique: Vec::new(), index: vec![usize::MAX; entries.len()] };
    let mut at = 0u64;
    let mut last: Option<(u64, usize)> = None;

    for slot in order {
        let Some(entry) = entries.get(slot) else { continue };
        let size = entry.aligned_size();

        if let Some((offset, held)) = last
            && offset == entry.offset
        {
            chunks.index[slot] = held;
            continue;
        }

        if entry.offset < at {
            warn!(pack = stem, file = %entry.name, "A pack entry overlaps another, skipping it");
            continue;
        }

        io::copy(&mut (&mut reader).take(entry.offset - at), &mut io::sink()).map_err(|reason| failed(reason.to_string()))?;

        let mut chunk = Vec::with_capacity(size);

        (&mut reader).take(size as u64).read_to_end(&mut chunk).map_err(|reason| failed(reason.to_string()))?;
        at = entry.offset + chunk.len() as u64;
        chunks.index[slot] = chunks.unique.len();
        last = Some((entry.offset, chunks.unique.len()));
        chunks.unique.push(chunk);
    }

    Ok(chunks)
}

fn entry(archive: &mut ZipArchive<File>, name: &str) -> Result<Option<Vec<u8>>, String> {
    let mut file = match archive.by_name(name) {
        Ok(file) => file,
        Err(ZipError::FileNotFound) => return Ok(None),
        Err(reason) => return Err(format!("Could not read {name} from the APK: {reason}")),
    };

    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|reason| format!("Could not read {name} from the APK: {reason}"))?;

    Ok(Some(bytes))
}

pub(crate) fn run_solid(archive_path: &Path, workspace_dir: &Path, emit_log: &(dyn Fn(String) + Sync), enforce_validation: bool) -> Result<(), String> {
    emit_log("Opening archive...".to_string());
    info!("Opening solid archive for extraction: {:?}", archive_path);

    let mut archive = solid::open(archive_path).map_err(|e| {
        error!("Failed to open archive: {}", e);
        e.to_string()
    })?;
    let entries = archive.entries().map_err(|e| {
        error!("Failed to read solid archive: {}", e);
        e.to_string()
    })?;

    let mut has_pack_data = false;
    let mut extracted_count = 0usize;

    for entry in entries {
        let mut entry = entry.map_err(|e| {
            error!("Solid archive entry is damaged: {}", e);
            e.to_string()
        })?;

        if !entry.header().entry_type().is_file() { continue; }

        let Some(name) = entry.path().ok().map(|path| path.to_string_lossy().replace('\\', "/")) else { continue };
        let Some((out_path, pack_part)) = mods::kept_placement(&name).map(|(relative, pack)| (workspace_dir.join(relative), pack)) else { continue };

        has_pack_data |= pack_part;

        if write_out(&out_path, &mut entry) && dump::shown(&name) {
            extracted_count += 1;

            if extracted_count.is_multiple_of(SOLID_LOG_INTERVAL) {
                let path = Path::new(&name);
                let shown = format_log_name(&path.file_name().unwrap_or_default().to_string_lossy(), path);

                trace!("Extracted file: {}", shown);
                emit_log(format!("Extracted {} Files | Streaming: {}", extracted_count, shown));
            }
        }
    }

    emit_log(format!("Extracted {} Files", extracted_count));

    let pack_file = workspace_dir.join("DownloadLocal.pack");

    if has_pack_data && workspace_dir.join("DownloadLocal.list").exists() && pack_file.exists() {
        emit_log("Decrypting embedded pack data...".to_string());
        info!("Found embedded pack data, delegating to decrypt module.");

        let user_keys = keys::verify(enforce_validation, emit_log)?;

        decrypt::run(&pack_file, workspace_dir, emit_log, &user_keys)?;

        let _ = fs::remove_file(workspace_dir.join("DownloadLocal.list"));
        let _ = fs::remove_file(pack_file);
    }

    Ok(())
}

fn write_out(out_path: &Path, source: &mut impl Read) -> bool {
    if let Some(parent) = out_path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    let Ok(mut out_file) = File::create(out_path) else { return false };

    io::copy(source, &mut out_file).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Every ABI ships its library under one name, so each comes back named after its folder.
    #[test]
    fn a_library_is_named_after_its_abi_and_other_files_keep_their_name() {
        assert_eq!(placed_name("lib/arm64-v8a/libnative-lib.so"), "arm64-v8a.so");
        assert_eq!(placed_name("res/drawable-xxxhdpi/icon.png"), "icon.png");
        assert_eq!(placed_name("assets/event.tsv"), "event.tsv");
    }
}
