use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use tracing::{debug, error, info, info_span, trace, warn};

use crate::common::{system::architecture, files::{io, solid}, job::JobEvent};
use crate::domains::mods::METADATA;
use crate::Vfs;

use super::contents;

pub const BCM_COMPRESSION_MIN: i64 = solid::MIN_LEVEL as i64;
pub const BCM_COMPRESSION_MAX: i64 = solid::MAX_LEVEL as i64;
pub const BCM_COMPRESSION_DEFAULT: i64 = solid::DEFAULT_LEVEL as i64;

pub fn run(mod_folder: String, app_title: String, compression: i64, emit: impl Fn(JobEvent) + Sync) -> Result<(), String> {
    let _span = info_span!("bcm_export_worker", mod_id = %mod_folder).entered();

    info!("Initializing BCM Export for mod: {}", mod_folder);

    let export_name = Some(io::filename(&app_title)).filter(|name| !name.is_empty()).unwrap_or_else(|| mod_folder.clone());

    let log_callback = |message: String| emit(JobEvent::Log(message));

    log_callback("Preparing files...".to_string());

    let current_dir_res = std::env::current_dir();
    if let Err(error) = &current_dir_res {
        error!("Failed to determine current directory: {}", error);
        return Err("Filesystem anchor lost".to_string());
    }
    let base_dir = current_dir_res.unwrap_or_else(|_| PathBuf::from("../../../../.."));

    let mod_dir = base_dir.join("mods").join(&mod_folder);
    let export_dir = base_dir.join("exports");

    if !mod_dir.exists() {
        error!("Target mod directory does not exist: {}", mod_dir.display());
        return Err("Mod directory missing".to_string());
    }

    if let Err(error) = fs::create_dir_all(&export_dir) {
        error!("Failed to ensure exports directory exists: {}", error);
        return Err(format!("Export dir error: {}", error));
    }

    let mut bcm_filename = format!("{}.bcm", export_name);
    let mut bcm_path = export_dir.join(&bcm_filename);
    let mut counter = 1;

    while bcm_path.exists() {
        bcm_filename = format!("{}{}.bcm", export_name, counter);
        bcm_path = export_dir.join(&bcm_filename);
        counter += 1;
    }

    debug!("Target BCM package path: {}", bcm_path.display());
    log_callback("Packaging mod...".to_string());

    let mut files = gather(&mod_dir).inspect_err(|error| error!("Indexing the mod for its BCM failed: {}", error))?;
    let work = architecture::Workspace::claim("bcm").map_err(|error| format!("Could not prepare the work folder: {error}"))?;

    files.push((METADATA.to_string(), contents::meta(&mod_dir, work.path())?));

    match build_bcm_archive(&files, &bcm_path, compression, &log_callback) {
        Ok(_) => {
            let success_message = format!("\nSuccessfully Created {}!", bcm_filename);
            info!("{}", success_message);
            log_callback(success_message);
            Ok(())
        },
        Err(error) => {
            error!("BCM Packaging failed: {}", error);
            Err(format!("Packaging Error: {}", error))
        }
    }
}

fn gather(mod_dir: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let Some(mount) = mod_dir.file_name().and_then(OsStr::to_str) else {
        return Err("Mod folder has no usable name".to_string());
    };

    let vfs = Vfs::detached();
    let conflicts = vfs.create(mod_dir).map_err(|error| error.to_string())?;

    let mut files: Vec<(String, PathBuf)> = vfs
        .keys(mount)
        .iter()
        .filter_map(|key| vfs.locate(key))
        .chain(conflicts.into_iter().flat_map(|conflict| conflict.paths))
        .filter_map(|path| {
            let parts: Option<Vec<&str>> = path.strip_prefix(mod_dir).ok()?.components().map(|part| part.as_os_str().to_str()).collect();

            Some((parts?.join("/"), path))
        })
        .collect();

    files.sort();
    Ok(files)
}

fn build_bcm_archive(
    files: &[(String, PathBuf)],
    output_file: &Path,
    compression_level: i64,
    log_callback: &impl Fn(String)
) -> Result<usize, String> {
    let clamped_level = compression_level.clamp(BCM_COMPRESSION_MIN, BCM_COMPRESSION_MAX);
    trace!("Using compression level: {}", clamped_level);

    let total_files = files.iter().filter(|(name, _)| !name.starts_with('.')).count();

    if total_files == 0 {
        return Err("No files found to package.".to_string());
    }

    let mut archive = solid::Writer::create(output_file, clamped_level as i32).map_err(|e| format!("Failed to create BCM file: {}", e))?;
    let log_interval = (total_files / 10).max(1);

    let mut processed_files: usize = 0;

    for (name, path) in files {
        trace!("Packing file into archive: {}", name);

        if let Err(e) = archive.add(name, path) {
            warn!("Packaging '{}' encountered an error: {}", name, e);
            return Err(format!("Failed writing archive data {}: {}", name, e));
        }

        if name.starts_with('.') {
            continue;
        }

        processed_files += 1;

        if processed_files.is_multiple_of(log_interval) || processed_files == total_files {
            let file_name = path.file_name().unwrap_or_default().to_string_lossy();
            log_callback(format!("Packed {} files | Streaming: {}", processed_files, file_name));
        }
    }

    debug!("Finalizing archive stream...");
    if let Err(e) = archive.finish() {
        error!("Archive closure failed: {}", e);
        return Err(format!("Archive finalization failed: {}", e));
    }

    Ok(total_files)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Libraries and patch files can sit anywhere in a mod, so the BCM takes every file from every
    // folder, both copies of a repeated name included. Dot files stay home; the details are written fresh.
    #[test]
    fn every_file_in_every_folder_is_packed() {
        let root = std::env::temp_dir().join(format!("hagane-bcm-gather-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);

        for file in [".meta", "assets/x86.so", "deep/er/patch.bcx", "top.png", "a/twice.csv", "b/twice.csv", ".cache/downloads/big.zip"] {
            let path = root.join(file);
            fs::create_dir_all(path.parent().expect("parent")).expect("folder");
            fs::write(path, file).expect("file");
        }

        let packed: Vec<String> = gather(&root).expect("gathered").into_iter().map(|(name, _)| name).collect();
        let _ = fs::remove_dir_all(&root);

        assert_eq!(packed, ["a/twice.csv", "assets/x86.so", "b/twice.csv", "deep/er/patch.bcx", "top.png"]);
    }
}
