use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rayon::prelude::*;
use tracing::warn;
use zip::read::ZipFile;
use zip::{CompressionMethod, ZipArchive};

use crate::domains::mining::Build;
use crate::systems::apk::merge;
use crate::systems::apk::modify::ApkEditor;

use super::source::{Archive, Handle, Listing, Source};

const MANIFEST: &str = "AndroidManifest.xml";

const BUNDLE_MANIFEST: &str = "manifest.json";

const JUNK_NAMES: [&str; 3] = ["save_data.old", "stamp-cert-sha256", "dsa_page.html"];

const JUNK_EXTENSIONS: [&str; 6] = ["proto", "properties", "txt", "js", "svg", "pb"];

const TELEMETRY: &str = "firebase";

const TELEMETRY_PREFIX: &str = "aqs.";

const SESSION: &str = "session";

const SESSION_SUFFIXES: [&str; 2] = [".data", ".version"];

const JUNK_ENTRIES: [&str; 5] = [".dex", ".arsc", ".xml", ".dat", ".lock"];

const ASSETS: &str = "assets";

const APK: &str = ".apk";

pub(crate) fn find_files(
    search_directory: &Path,
    list_paths: &mut Vec<PathBuf>,
    apk_paths: &mut Vec<PathBuf>,
    loose_paths: &mut Vec<PathBuf>,
) -> std::io::Result<()> {
    if !search_directory.is_dir() {
        return Ok(());
    }

    let directory_entries = fs::read_dir(search_directory)?;

    for entry_result in directory_entries.flatten() {
        let item_path = entry_result.path();

        if item_path.is_dir() {
            find_files(&item_path, list_paths, apk_paths, loose_paths)?;
            continue;
        }

        if junk(&item_path) {
            continue;
        }

        let Some(file_extension) = item_path.extension() else {
            continue;
        };

        let extension_string = file_extension.to_string_lossy().to_lowercase();

        match extension_string.as_str() {
            "list" => {
                list_paths.push(item_path);
            }
            "apk" => {
                apk_paths.push(item_path);
            }
            _ if merge::is_split(&item_path) => {
                apk_paths.push(item_path);
            }
            "pack" | "json" | "dat" | "lock" => {
                continue;
            }
            _ => {
                loose_paths.push(item_path);
            }
        }
    }

    Ok(())
}

fn junk(path: &Path) -> bool {
    let Some(name) = path.file_name().map(|held| held.to_string_lossy().to_lowercase()) else {
        return false;
    };

    if JUNK_NAMES.contains(&name.as_str()) || name.contains(TELEMETRY) || name.starts_with(TELEMETRY_PREFIX) {
        return true;
    }

    let extension = path.extension().map(|held| held.to_string_lossy().to_lowercase());

    if extension.is_some_and(|held| JUNK_EXTENSIONS.contains(&held.as_str())) {
        return true;
    }

    name.starts_with(SESSION) && SESSION_SUFFIXES.iter().any(|end| name.ends_with(end))
}

pub(crate) fn builds(apk_paths: &[PathBuf]) -> Vec<Build> {
    apk_paths.par_iter().filter_map(|path| read_build(path)).collect()
}

fn read_build(apk_path: &Path) -> Option<Build> {
    let archive_file = File::open(apk_path).ok()?;
    let mut archive = ZipArchive::new(archive_file).ok()?;

    if let Some(build) = entry(&mut archive, MANIFEST).and_then(|bytes| binary_build(&bytes, apk_path)) {
        return Some(build);
    }

    entry(&mut archive, BUNDLE_MANIFEST).and_then(|bytes| bundle_build(&bytes, apk_path))
}

fn entry(archive: &mut ZipArchive<File>, name: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    archive.by_name(name).ok()?.read_to_end(&mut bytes).ok()?;

    Some(bytes)
}

fn binary_build(bytes: &[u8], apk_path: &Path) -> Option<Build> {
    let editor = ApkEditor::from_manifest_bytes(bytes).ok()?;
    let (code, name) = editor.get_version_info()?;

    Some(Build { code, name, label: editor.get_package().unwrap_or_else(|| stem(apk_path)) })
}

fn bundle_build(bytes: &[u8], apk_path: &Path) -> Option<Build> {
    let manifest: serde_json::Value = serde_json::from_slice(bytes).ok()?;

    let name = manifest.get("version_name")?.as_str()?.trim().to_string();

    if name.is_empty() {
        return None;
    }

    let code = manifest.get("version_code").and_then(version_code).unwrap_or_default();
    let label = manifest
        .get("package_name")
        .and_then(serde_json::Value::as_str)
        .map_or_else(|| stem(apk_path), str::to_string);

    Some(Build { code, name, label })
}

fn version_code(value: &serde_json::Value) -> Option<u32> {
    value
        .as_u64()
        .and_then(|code| u32::try_from(code).ok())
        .or_else(|| value.as_str()?.trim().parse().ok())
}

fn stem(apk_path: &Path) -> String {
    apk_path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

#[derive(Default)]
pub(super) struct Opened {
    pub(super) listings: Vec<Listing>,
    pub(super) folders: Vec<PathBuf>,
    pub(super) loose: Vec<(PathBuf, Source)>,
}

pub(super) fn open_all(apk_paths: &[PathBuf]) -> Opened {
    let opened: Vec<Opened> = apk_paths.par_iter().map(|apk_path| open(apk_path)).collect();

    opened.into_iter().fold(Opened::default(), |mut all, mut one| {
        all.listings.append(&mut one.listings);
        all.folders.append(&mut one.folders);
        all.loose.append(&mut one.loose);
        all
    })
}

fn open(apk_path: &Path) -> Opened {
    let parent = apk_path.parent().unwrap_or(Path::new(""));
    let folder = parent.join(apk_path.file_stem().unwrap_or_default());

    if merge::is_split(apk_path) {
        return unbundle(apk_path, &folder);
    }

    scan(Archive::File(Arc::from(apk_path)), folder)
}

fn unbundle(bundle: &Path, folder: &Path) -> Opened {
    let mut all = Opened::default();

    let Some(mut zip) = File::open(bundle).ok().and_then(|file| ZipArchive::new(file).ok()) else {
        return all;
    };

    let shared: Arc<Path> = Arc::from(bundle);

    for index in 0..zip.len() {
        let Ok(mut entry) = zip.by_index(index) else {
            continue;
        };

        if entry.is_dir() || !entry.name().to_ascii_lowercase().ends_with(APK) {
            continue;
        }

        let Some(stem) = Path::new(entry.name()).file_stem().map(OsStr::to_os_string) else {
            continue;
        };

        let archive = if entry.compression() == CompressionMethod::Stored
            && let Some(start) = entry.data_start()
        {
            Archive::Window { path: Arc::clone(&shared), start, length: entry.size() }
        } else {
            let mut bytes = Vec::new();

            if let Err(error) = entry.read_to_end(&mut bytes) {
                warn!("Could not read {} from {}: {}", entry.name(), bundle.display(), error);
                continue;
            }

            Archive::Held(bytes.into())
        };

        let mut one = scan(archive, folder.join(stem));

        all.listings.append(&mut one.listings);
        all.folders.append(&mut one.folders);
        all.loose.append(&mut one.loose);
    }

    all
}

fn scan(archive: Archive, folder: PathBuf) -> Opened {
    let zip = archive.open().ok().and_then(|handle| ZipArchive::new(handle).ok());

    let Some(mut zip) = zip else {
        return Opened { folders: vec![folder], ..Opened::default() };
    };

    let mut latest: HashMap<OsString, Source> = HashMap::new();
    let mut lists: Vec<OsString> = Vec::new();
    let mut loose: Vec<OsString> = Vec::new();

    for index in 0..zip.len() {
        let Ok(mut entry) = zip.by_index(index) else {
            continue;
        };

        if entry.is_dir() {
            continue;
        }

        let name = entry.name().to_string();
        let path = Path::new(&name);

        let is_list = name.ends_with(".list");
        let is_pack = name.ends_with(".pack");
        let is_asset = path.parent() == Some(Path::new(ASSETS));

        if !is_list && !is_pack && !is_asset {
            continue;
        }

        if name.starts_with("META-INF") || JUNK_ENTRIES.iter().any(|suffix| name.ends_with(suffix)) || junk(path) {
            continue;
        }

        let Some(file_name) = path.file_name() else {
            continue;
        };

        let Some(source) = locate(&mut entry, &archive, index, is_pack) else {
            continue;
        };

        latest.insert(file_name.to_os_string(), source);

        if is_list {
            lists.push(file_name.to_os_string());
        } else if !is_pack {
            loose.push(file_name.to_os_string());
        }
    }

    let listings = lists
        .into_iter()
        .filter_map(|name| {
            let path = folder.join(&name);
            let list = latest.get(&name)?.clone();
            let pack = path.with_extension("pack").file_name().and_then(|pack| latest.get(pack)).cloned();

            Some(Listing { path, list, pack })
        })
        .collect();

    let loose = loose.into_iter().filter_map(|name| Some((folder.join(&name), latest.get(&name)?.clone()))).collect();

    Opened { listings, folders: vec![folder], loose }
}

fn locate(entry: &mut ZipFile<'_, Handle<'_>>, archive: &Archive, index: usize, pack: bool) -> Option<Source> {
    let length = entry.size();

    if entry.compression() == CompressionMethod::Stored
        && let Some(start) = entry.data_start()
    {
        return Some(Source::Stored { archive: archive.clone(), start, length });
    }

    if !pack {
        return Some(Source::Compressed { archive: archive.clone(), index, length });
    }

    let mut bytes = Vec::new();

    if let Err(error) = entry.read_to_end(&mut bytes) {
        warn!("Could not read {}: {}", entry.name(), error);
        return None;
    }

    Some(Source::Stored { archive: Archive::Held(bytes.into()), start: 0, length })
}
#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    use super::*;
    use crate::domains::import::engine::manifest;

    // Save state and build leftovers the game ships alongside its data; importing
    // them caused bogus one-file imports. PONOS uses csv/tsv, never txt.
    #[test]
    fn junk_never_reaches_the_import() {
        assert!(junk(Path::new("/pull/SAVE_DATA.OLD")));
        assert!(junk(Path::new("/pull/session_1.data")));
        assert!(junk(Path::new("/pull/session.version")));
        assert!(junk(Path::new("/pull/stamp-cert-sha256")));
        assert!(junk(Path::new("/pull/layout.txt")));
        assert!(junk(Path::new("/pull/aapt2.proto")));
        assert!(junk(Path::new("/pull/build.PROPERTIES")));
        assert!(junk(Path::new("/pull/aqs.675772a8433d40caa51bbd6efa6a4d01")));
        assert!(junk(Path::new("/pull/FirebaseHeartBeatW0RFRkFVTFRd+MTo0NTMw.preferences_pb")));
        assert!(junk(Path::new("assets/omsdk-v1.js")));
        assert!(junk(Path::new("assets/pob_info_button.svg")));
        assert!(junk(Path::new("assets/dsa_page.html")));
        assert!(junk(Path::new("/pull/storage-info.pb")));
        assert!(junk(Path::new("assets/google_mobile_ads_flags.PB")));

        assert!(!junk(Path::new("/pull/SAVE_DATA")), "only the .OLD backup is dropped");
        assert!(!junk(Path::new("/pull/unit001.csv")));
        assert!(!junk(Path::new("/pull/sessionless.png")), "the suffixes still have to match");
        assert!(!junk(Path::new("/pull/aqs_banner.png")), "only the dotted telemetry prefix is dropped");
        assert!(!junk(Path::new("assets/charaname_en.html")), "the game's own pages stay");
    }

    // An .xapk is a wrapper: no binary AndroidManifest.xml at its root, just the
    // split APKs and a plain-JSON manifest carrying the version.
    #[test]
    fn a_bundle_manifest_yields_the_build_its_json_declares() {
        let raw = br#"{"xapk_version":2,"package_name":"jp.co.ponos.battlecatsen","version_name":"15.5.0","version_code":"1505000"}"#;
        let build = bundle_build(raw, Path::new("BCEN-15.5.xapk")).expect("a build");

        assert_eq!(build.label, "jp.co.ponos.battlecatsen");
        assert_eq!(build.name, "15.5.0");
        assert_eq!(build.code, 1_505_000);
    }

    #[test]
    fn a_numeric_version_code_reads_the_same_as_a_quoted_one() {
        let raw = br#"{"package_name":"jp.co.ponos.battlecats","version_name":"15.6.0","version_code":1506000}"#;

        assert_eq!(bundle_build(raw, Path::new("x.xapk")).map(|build| build.code), Some(1_506_000));
    }

    // Without a version there is nothing to report, and the file stem is not a version.
    #[test]
    fn a_bundle_without_a_version_name_reports_nothing() {
        assert!(bundle_build(br#"{"package_name":"jp.co.ponos.battlecats"}"#, Path::new("x.xapk")).is_none());
        assert!(bundle_build(b"not json", Path::new("x.xapk")).is_none());
    }

    fn zipped(entries: &[(&str, CompressionMethod, &[u8])]) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));

        for (name, method, bytes) in entries {
            writer.start_file(*name, SimpleFileOptions::default().compression_method(*method)).expect("entry");
            writer.write_all(bytes).expect("bytes");
        }

        writer.finish().expect("finish").into_inner()
    }

    fn fresh(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("root");
        root
    }

    fn loaded(opened: &Opened) -> Vec<(PathBuf, Vec<u8>)> {
        opened.loose.iter().map(|(path, source)| (path.clone(), source.load(path).expect("loose"))).collect()
    }

    // APKs used to be unpacked into a folder right beside them, which is often the user's own
    // Documents or Downloads. Every entry has to come straight out of the archive now, and only
    // the game's assets come along, never the SDK and build leftovers around them.
    #[test]
    fn an_apk_is_read_in_place_and_nothing_lands_beside_it() {
        let root = fresh("hagane-apk-in-place");
        let apk = root.join("sample.apk");

        let bytes = zipped(&[
            ("assets/Sample.list", CompressionMethod::Stored, b"listed"),
            ("assets/Sample.pack", CompressionMethod::Deflated, &[7; 300]),
            ("assets/art.png", CompressionMethod::Stored, b"stored art"),
            ("assets/notes.tsv", CompressionMethod::Deflated, &[b'a'; 500]),
            ("assets/omsdk-v1.js", CompressionMethod::Deflated, b"script"),
            ("assets/remote_config_defaults.json", CompressionMethod::Deflated, b"{}"),
            ("classes.dex", CompressionMethod::Stored, b"code"),
            ("billing.properties", CompressionMethod::Deflated, b"version=1"),
            ("DebugProbesKt.bin", CompressionMethod::Deflated, b"probe"),
        ]);

        fs::write(&apk, bytes).expect("apk");

        let opened = open_all(std::slice::from_ref(&apk));
        let folder = root.join("sample");

        assert_eq!(opened.folders, std::slice::from_ref(&folder));

        let [listing] = opened.listings.as_slice() else {
            panic!("one list");
        };

        assert_eq!(listing.list.load(&listing.path).expect("list"), b"listed");
        assert_eq!(listing.pack.as_ref().expect("pack").hash(Path::new("")).expect("hash"), manifest::hash(&[7; 300]));
        assert_eq!(loaded(&opened), [
            (folder.join("art.png"), b"stored art".to_vec()),
            (folder.join("notes.tsv"), vec![b'a'; 500]),
            (folder.join("remote_config_defaults.json"), b"{}".to_vec()),
        ]);

        assert_eq!(fs::read_dir(&root).expect("root").count(), 1, "only the apk itself");

        let _ = fs::remove_dir_all(&root);
    }

    // Bundles used to have their APKs copied into game/raw as if they were game files, and the
    // game data inside them was never read. Stored and compressed APKs both have to open.
    #[test]
    fn a_bundle_imports_the_apks_inside_it_and_none_of_its_own_files() {
        let root = fresh("hagane-apk-bundle");
        let bundle = root.join("sample.xapk");

        let update = zipped(&[
            ("assets/Sample.list", CompressionMethod::Stored, b"listed"),
            ("assets/Sample.pack", CompressionMethod::Stored, &[7; 300]),
            ("assets/notes.tsv", CompressionMethod::Deflated, &[b'a'; 500]),
        ]);

        let base = zipped(&[
            ("assets/art.png", CompressionMethod::Stored, b"stored art"),
            ("assets/words.tsv", CompressionMethod::Deflated, &[b'w'; 400]),
        ]);

        let bytes = zipped(&[
            ("manifest.json", CompressionMethod::Deflated, b"{}"),
            ("icon.png", CompressionMethod::Stored, b"icon"),
            ("InstallPack.apk", CompressionMethod::Deflated, &update),
            ("base.apk", CompressionMethod::Stored, &base),
        ]);

        fs::write(&bundle, bytes).expect("bundle");

        let opened = open_all(std::slice::from_ref(&bundle));
        let (update, base) = (root.join("sample").join("InstallPack"), root.join("sample").join("base"));

        assert_eq!(opened.folders, [update.clone(), base.clone()]);

        let [listing] = opened.listings.as_slice() else {
            panic!("one list");
        };

        assert_eq!(listing.path, update.join("Sample.list"));
        assert_eq!(listing.list.load(&listing.path).expect("list"), b"listed");
        assert_eq!(listing.pack.as_ref().expect("pack").hash(Path::new("")).expect("hash"), manifest::hash(&[7; 300]));

        assert_eq!(loaded(&opened), [
            (update.join("notes.tsv"), vec![b'a'; 500]),
            (base.join("art.png"), b"stored art".to_vec()),
            (base.join("words.tsv"), vec![b'w'; 400]),
        ]);

        assert_eq!(fs::read_dir(&root).expect("root").count(), 1, "only the bundle itself");

        let _ = fs::remove_dir_all(&root);
    }
}
