use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use codex::pack::cryptology::ListKey;
use resand::res_value::ResValueType;
use tracing::{debug, error, info, info_span, trace, warn};
use zip::ZipArchive;

use crate::common::{architecture, console, io};
use crate::common::job::JobEvent;
use crate::common::region::Region;
use crate::domains::import::engine::keys;
use crate::domains::mods::{CACHE, METADATA, ciphers};
use crate::domains::settings::{CloudIdentity, ExportBehavior};

use crate::systems::apk::{bcx, merge, modify, native, sign, strings};

use super::{bundle, contents::{self, Contents, Kept}, inplace::{self, Order, Source}, lines, pack, DOWNLOAD_LOCAL, PATCH_LOCAL, SERVER_LOCAL};

const ASSETS: &str = "assets";
const RESOURCES: &str = "res/";
const GENERATED: [&str; 3] = [DOWNLOAD_LOCAL, SERVER_LOCAL, PATCH_LOCAL];
const PACK: &str = ".pack";
const LIST: &str = ".list";
const LEGACY: u32 = 1_401_010;
const LIMIT: u64 = 1 << 32;
const RELEASES: [(u32, &str); 16] = [
    (21, "5.0"), (22, "5.1"), (23, "6.0"), (24, "7.0"), (25, "7.1"), (26, "8.0"), (27, "8.1"), (28, "9"),
    (29, "10"), (30, "11"), (31, "12"), (32, "12L"), (33, "13"), (34, "14"), (35, "15"), (36, "16"),
];

fn android(level: u32) -> String {
    RELEASES
        .iter()
        .find(|(api, _)| *api == level)
        .map_or_else(|| format!("Android API {level}+"), |(_, release)| format!("Android {release}+"))
}

fn generated(name: &str) -> bool {
    [PACK, LIST].iter().any(|suffix| name.strip_suffix(suffix).is_some_and(|stem| GENERATED.contains(&stem)))
}

#[allow(clippy::too_many_arguments)]
pub fn run(
    mod_folder: String,
    input_apk_path: PathBuf,
    app_title: String,
    suffix: String,
    target_region: Region,
    export_behavior: ExportBehavior,
    enforce_keys: bool,
    emit: impl Fn(JobEvent) + Sync,
) -> Result<(), String> {
    let _span = info_span!("export_worker", apk = %input_apk_path.display()).entered();

    let log_callback = |message: String| {
        info!("Export UI Log: {}", message);
        emit(JobEvent::Log(message));
    };

    debug!("Verifying encryption keys. Enforce: {}", enforce_keys);
    log_callback("Validating keys".to_string());

    let user_keys = keys::load(enforce_keys).map_err(|fault| {
        error!("Key verification failed: {}", fault.explain());
        fault.explain().to_string()
    })?;

    log_callback(console::done(if enforce_keys { "Keys validated" } else { "Keys loaded" }));

    let base_dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("../../../../../../../../.."));
    let mod_dir = base_dir.join("mods").join(&mod_folder);
    let export_dir = base_dir.join("exports");
    let _work = architecture::Scratch::claim();
    let app_dir = base_dir.join(architecture::WORK).join("apk");
    let temp_bin_dir = app_dir.join("binaries");
    let assets_dir = app_dir.join("assets");
    let xapk_dir = app_dir.join("xapk");

    debug!("Preparing file structure in {}", app_dir.display());
    let _ = fs::remove_dir_all(&app_dir);
    let _ = fs::create_dir_all(&export_dir);
    let _ = fs::create_dir_all(&temp_bin_dir);
    let _ = fs::create_dir_all(&assets_dir);

    let mut working_apk = input_apk_path.clone();

    if merge::is_split(&input_apk_path) {
        log_callback("Merging split APKs".to_string());
        let _ = fs::create_dir_all(&xapk_dir);
        let merged_temp_path = xapk_dir.join("merged_xapk.apk");
        let merged = merge::run(&working_apk, &merged_temp_path, &|line: String| debug!("{}", line))
            .inspect_err(|error| error!("XAPK Merge failed: {}", error))?;

        log_callback(console::done(format!("Merged {merged} APKs")));
        working_apk = merged_temp_path;
    }

    log_callback("Analyzing APK identity".to_string());
    let manifest_path = temp_bin_dir.join("AndroidManifest.xml");
    let arsc_path = temp_bin_dir.join("resources.arsc");
    let mut extracted_arsc = false;

    let source_file = match fs::File::open(&working_apk) {
        Ok(file) => file,
        Err(error) => {
            error!("Failed to open APK {:?}: {}", working_apk, error);
            return Err(format!("Failed to open APK: {}", error));
        }
    };

    let mut archive = match ZipArchive::new(source_file) {
        Ok(archive_instance) => archive_instance,
        Err(error) => {
            error!("Failed to read APK archive: {}", error);
            return Err(format!("Failed to read APK archive: {}", error));
        }
    };

    debug!("Extracting Manifest & ARSC for look-ahead check...");
    let mut asset_names = Vec::new();
    let mut stale = Vec::new();
    let mut folders = HashSet::new();
    let mut shelf = native::Shelf::default();

    for index in 0..archive.len() {
        let Ok(mut archive_file) = archive.by_index(index) else { continue; };
        let file_name = archive_file.name().to_string();

        shelf.note(&file_name);

        if file_name.strip_prefix(ASSETS).and_then(|rest| rest.strip_prefix('/')).is_some_and(|name| generated(name) && !name.starts_with(DOWNLOAD_LOCAL)) {
            stale.push(file_name.clone());
        }

        if file_name.starts_with(RESOURCES)
            && let Some(parent) = Path::new(&file_name).parent() {
            folders.insert(parent.to_string_lossy().replace('\\', "/"));
        }

        if !archive_file.is_dir()
            && Path::new(&file_name).parent() == Some(Path::new(ASSETS))
            && let Some(name) = Path::new(&file_name).file_name().and_then(OsStr::to_str)
        {
            asset_names.push(name.to_string());
        }

        if file_name == "AndroidManifest.xml" {
            if let Ok(mut output_file) = fs::File::create(&manifest_path) {
                let _ = std::io::copy(&mut archive_file, &mut output_file);
            }
        } else if file_name == "resources.arsc"
            && let Ok(mut output_file) = fs::File::create(&arsc_path) {
            let _ = std::io::copy(&mut archive_file, &mut output_file);
            extracted_arsc = true;
        }
    }
    drop(archive);

    let mut apk_editor = match modify::ApkEditor::from_paths(&manifest_path, if extracted_arsc { Some(arsc_path.as_path()) } else { None }) {
        Ok(editor) => editor,
        Err(error) => {
            error!("APK Editor initialization failed: {}", error);
            return Err(format!("Failed to parse APK binaries: {}", error));
        }
    };

    let apk_version_info = apk_editor.get_version_info();

    let target_package = format!("jp.co.ponos.battlecats{}", suffix.trim());
    let root_elem = apk_editor.manifest.root.get_element(&["manifest"], &apk_editor.manifest.string_pool);
    let pkg_attr = root_elem.and_then(|root| root.get_attribute("package", &apk_editor.manifest.string_pool));

    let current_pkg = pkg_attr.map_or_else(String::new, |attr| {
        if let ResValueType::String(ref string_value) = attr.typed_value.data {
            string_value.resolve(&apk_editor.manifest.string_pool).unwrap_or_default().to_string()
        } else {
            String::new()
        }
    });

    let is_update_patch = current_pkg == target_package;
    let updating = match export_behavior {
        ExportBehavior::Update => true,
        ExportBehavior::Create => false,
        ExportBehavior::Automatic => is_update_patch,
    };

    let app_name = apk_editor.get_label().unwrap_or_else(|| {
        warn!("The APK's app name cannot be read, showing its file name");
        input_apk_path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
    });

    log_callback(console::info(app_name));
    log_callback(console::info(&current_pkg));

    if let Some(level) = apk_editor.min_sdk() {
        log_callback(console::info(android(level)));
    }

    if let Some((code, name)) = &apk_version_info
        && *code <= LEGACY {
        log_callback(console::warn(format!("Game version {name} is known to crash on load, a newer version is more stable")));
    }

    if !asset_names.iter().any(|name| name.ends_with(PACK) && !generated(name)) {
        error!(apk = %input_apk_path.display(), "The APK holds none of the game's packs");
        return Err("InstallPack.apk missing, this APK holds none of the game's packs".to_string());
    }

    log_callback(console::done(if updating { "Updating APK" } else { "Creating APK" }));

    let final_id = if is_update_patch {
        target_package
    } else {
        match apk_editor.apply_patches(modify::Identity::Suffix(&suffix), &app_title) {
            Ok(new_package_id) => {
                if let Err(error) = apk_editor.save_to_paths(&manifest_path, if extracted_arsc { Some(arsc_path.as_path()) } else { None }) {
                    error!("Failed saving patched binaries: {}", error);
                    return Err(format!("Failed to save binaries: {}", error));
                }
                new_package_id
            },
            Err(error) => {
                error!("ApkEditor failed to apply patches: {}", error);
                return Err(format!("Patch Error: {}", error));
            }
        }
    };

    let region_key = match target_region {
        Region::En => &user_keys.en,
        Region::Ja => &user_keys.ja,
        Region::Ko => &user_keys.ko,
        Region::Tw => &user_keys.tw,
    };

    log_callback("Indexing mod contents".to_string());
    let mut contents = Contents::index(&mod_dir, &log_callback)
        .inspect_err(|error| error!("Mod indexing failed: {}", error))?;

    let Kept { icons, libraries, patch_files } = contents.split();
    let files = contents.files.len() + libraries.len();
    let patched = !patch_files.is_empty();

    let game = native::Game {
        region: Region::from_package(&current_pkg).unwrap_or(target_region),
        version: apk_version_info.as_ref().map(|(_, name)| name.as_str()),
    };

    let held = RefCell::new(Vec::new());
    let hold = |line: String| held.borrow_mut().push(line);
    let natives = bcx::open(patch_files, &app_dir.join("bcx"), &hold)
        .and_then(|patch_file| native::plan(&working_apk, libraries, patch_file, shelf, &game, &hold))
        .inspect_err(|error| error!("Native library planning failed: {}", error));

    log_callback(console::info(format!("{files} files")));

    if patched {
        log_callback(console::info("BCX patch"));
    }

    if !icons.is_empty() {
        log_callback(console::info("Custom icon"));
    }

    held.take().into_iter().for_each(&log_callback);

    let native::Plan { mut extra, renames, mut dropped, lines: patch, library, applied } = natives?;

    for native::Applied { source, patches, abis } in &applied {
        log_callback(format!("'{source}' ABIs"));
        abis.iter().for_each(|abi| log_callback(console::info(abi)));
        log_callback(format!("'{source}' Patches"));
        patches.iter().for_each(|name| log_callback(console::info(name)));
    }

    let identity = (!patch.downloads.is_empty()).then(CloudIdentity::load);

    if let Some(identity) = &identity {
        bundle::ready(identity)?;
    }

    let mut manifest_editor = modify::ApkEditor::from_paths(&manifest_path, None).map_err(|error| {
        error!("Manifest re-read for the patch's changes failed: {}", error);
        format!("Failed to parse APK binaries: {}", error)
    })?;

    let permissions: Vec<_> = patch.permissions.iter().cloned().collect();
    let permissions_changed = manifest_editor
        .permissions(&permissions)
        .inspect_err(|error| error!("Permission change failed: {}", error))?;

    let retitled = strings::apply(extracted_arsc.then_some(arsc_path.as_path()), &patch.strings)
        .inspect_err(|error| error!("Changing the patch's strings failed: {}", error))?;

    let marked = manifest_editor
        .meta(&patch.meta)
        .inspect_err(|error| error!("Setting the patch's meta-data failed: {}", error))?;

    if permissions_changed || marked {
        manifest_editor.save_to_paths(&manifest_path, None).map_err(|error| {
            error!("Failed saving the manifest after the patch's changes: {}", error);
            format!("Failed to save binaries: {}", error)
        })?;
    }

    let manifest_changed = !is_update_patch || permissions_changed || marked;

    if !stale.is_empty() {
        debug!(files = stale.len(), "Taking out the packs an earlier export made");
        dropped.extend(stale);
    }

    let mut elsewhere: Vec<String> = extra.iter().map(|(name, _)| name.clone()).collect();

    let bundled = match (&identity, &library) {
        (Some(identity), Some(library)) => {
            let bytes = native::read_entry(&working_apk, library).map_err(|error| {
                error!(library = %library, "The game's library cannot be read for its downloads: {}", error);
                format!("Could not read the game's library: {}", error)
            })?;

            let order = bundle::Order { version: apk_version_info.as_ref().map(|(_, name)| name.as_str()), languages: &patch.downloads, identity };

            Some(bundle::run(&bytes, &order, &mod_dir.join(CACHE), &app_dir.join("bundle"), &log_callback)?)
        }
        _ => None,
    };

    let languages = bundled.as_ref().map(|bundle| bundle.languages.as_slice());
    let culling = languages.filter(|_| patch.cull);
    let culls = |name: &str| culling.is_some_and(|languages| Path::new(name).file_stem().and_then(OsStr::to_str).is_some_and(|stem| lines::culled(languages, stem)));
    let culled: Vec<String> = asset_names.iter().filter(|name| culls(name)).map(|name| format!("{ASSETS}/{name}")).collect();

    if !culled.is_empty() {
        info!(files = culled.len(), languages = ?languages, "Leaving out the assets of languages the patch does not bundle");
        dropped.extend(culled);
    }

    for name in asset_names {
        if generated(&name) || culls(&name) {
            continue;
        }

        let Some(path) = contents.remove(&name) else { continue; };
        let entry = format!("{ASSETS}/{name}");

        trace!(file = %name, path = %path.display(), "Mod file replaces a loose APK asset");
        elsewhere.push(entry.clone());
        extra.push((entry, path));
    }

    let keys = ciphers(&user_keys)?;
    let cipher = pack::cipher(region_key)?;
    let placement = lines::place(&patch, &mut contents.files, &working_apk, DOWNLOAD_LOCAL, &app_dir.join("placed"), &keys)?;
    let mut unlisted: BTreeSet<String> = BTreeSet::new();
    let mut wanted: BTreeMap<String, Source<'_>> = BTreeMap::new();

    for path in placement.packed {
        let Some(name) = path.file_name().and_then(OsStr::to_str).map(str::to_string) else { continue; };

        unlisted.insert(name.clone());
        wanted.insert(name, Source::File(path));
    }

    unlisted.extend(placement.deferred.keys().map(|name| (*name).to_string()));
    wanted.extend(placement.deferred.into_iter().map(|(name, edits)| (name.to_string(), Source::Edits(edits))));

    if !placement.assets.is_empty() {
        log_callback(format!("Creating {PATCH_LOCAL}{PACK}"));
        log_callback(console::info(format!("{} files total", placement.assets.len())));

        let size = pack::plain(&placement.assets, &assets_dir, PATCH_LOCAL, ListKey::Pack, &log_callback)?;

        log_callback(console::info(format!("{} file size final", console::size(size))));
        log_callback(console::done(format!("{PATCH_LOCAL}{PACK} created")));
        elsewhere.extend(placement.assets.iter().filter(|(name, _)| !unlisted.contains(name)).map(|(name, _)| format!("{ASSETS}/{PATCH_LOCAL}{PACK}/{name}")));
    }

    elsewhere.extend(icons.entries(&folders));

    let meta = contents::meta(&mod_dir, &app_dir)?;

    wanted.extend(contents.files.into_iter().map(|(name, path)| (name, Source::File(path))));
    wanted.insert(METADATA.to_string(), Source::File(meta));

    log_callback("Running asset edits".to_string());

    let assets = wanted.keys().filter(|name| !name.starts_with('.')).count();
    let order = Order { own: DOWNLOAD_LOCAL, editable: patch.editable, cipher: &cipher, unlisted: &unlisted, elsewhere: &elsewhere, languages, cull: patch.cull };
    let edited = inplace::run(&working_apk, &order, &wanted, &keys, bundled.as_ref().map(|bundle| &bundle.built), &app_dir.join("inplace"))?;
    let mut tails = Vec::new();

    extra.extend(edited.extra);

    if let Some(bundle::Bundle { built, .. }) = bundled {
        let shipped = built.finish(&edited.amends, &app_dir.join("server"))?;

        extra.extend(shipped.extra);
        tails.extend(shipped.tail);
    }

    if edited.pruned > 0 {
        log_callback(console::info(format!("{} older file copies left out", edited.pruned)));
    }

    log_callback(console::done(format!("Edited {assets} assets")));
    log_callback("Injecting assets".to_string());

    let unsigned_apk_path = app_dir.join("unsigned_final.apk");
    let steps = OnceCell::new();
    let watch = |event: modify::Injecting| match event {
        modify::Injecting::Planned { files, bytes } => {
            log_callback(console::info(format!("{files} files total")));
            log_callback(console::info(format!("{} size total", console::size(bytes))));
            steps.get_or_init(|| console::Steps::new(files, console::STEPS));
        }
        modify::Injecting::Injected(count) => {
            if let Some(steps) = steps.get() {
                steps.reached(count, || log_callback(console::work(format!("Injected {count} files"))));
            }
        }
    };

    match modify::inject_and_build_apk(
        &working_apk,
        &unsigned_apk_path,
        &assets_dir,
        &icons,
        modify::Entries { extra: &extra, tails: &tails, renames: &renames, dropped: &dropped },
        modify::Binaries {
            manifest: manifest_changed.then_some(manifest_path.as_path()),
            table: (extracted_arsc && (!is_update_patch || retitled)).then_some(arsc_path.as_path()),
        },
        &watch,
    ) {
        Ok(count) => {
            debug!("Injection successful, {} files", count);
            log_callback(console::done("Files injected"));
        },
        Err(error) => {
            error!("Injection build failed: {}", error);
            return Err(format!("Build Error: {}", error));
        }
    }

    log_callback("Finalizing APK".to_string());
    let normalized_apk_path = app_dir.join("normalized_final.apk");
    if let Err(error) = modify::normalize_apk(&unsigned_apk_path, &normalized_apk_path, &working_apk) {
        error!("Normalization failed: {}", error);
        return Err(format!("Normalization Error: {}", error));
    }

    log_callback(console::work("Normalized binaries"));

    let size = fs::metadata(&normalized_apk_path).map(|meta| meta.len()).map_err(|error| {
        error!("The finished APK cannot be measured: {}", error);
        format!("Could not read the finished APK's size: {}", error)
    })?;

    if size >= LIMIT {
        error!(bytes = size, "The finished APK is too large to install");
        return Err(format!("The APK came out at {}, and an APK has to stay under 4 GB", console::size(size)));
    }

    log_callback(console::work("Validated file size"));

    if let Err(error) = sign::sign(&normalized_apk_path, None) {
        error!("APK Signing failed: {}", error);
        return Err(format!("Native Signing Error: {}", error));
    }

    log_callback(console::work("Signed with PEM"));

    let output_name = Some(io::filename(&app_title)).filter(|name| !name.is_empty()).unwrap_or(final_id);

    let get_incremental_path = |dir: &PathBuf, base_name: &str| -> PathBuf {
        let mut counter = 0;
        loop {
            let name = if counter == 0 {
                format!("{}.apk", base_name)
            } else {
                format!("{}{}.apk", base_name, counter)
            };
            let candidate = dir.join(name);
            if !candidate.exists() {
                return candidate;
            }
            counter += 1;
        }
    };

    let final_apk_path = if updating { input_apk_path.clone() } else { get_incremental_path(&export_dir, &output_name) };

    debug!("Moving final APK to {:?}", final_apk_path);
    if let Err(error) = fs::copy(&normalized_apk_path, &final_apk_path) {
        error!("Failed copying final APK to destination: {}", error);
        return Err(format!("Filesystem Error: {}", error));
    }

    let final_filename = final_apk_path.file_name().unwrap_or_default().to_string_lossy();

    log_callback(console::done(if updating { "APK updated" } else { "APK created" }));
    log_callback(if updating { "Success updating APK" } else { "Success creating APK" }.to_string());
    log_callback(console::done(&final_filename));

    Ok(())
}
