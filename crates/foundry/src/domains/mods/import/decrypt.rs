use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use codex::pack::cryptology;
use rayon::prelude::*;
use tracing::{error, info, trace};

use crate::domains::mods;
use crate::domains::settings::UserKeys;

use super::dump::{self, Dump};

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

pub fn run(pack_file: &Path, workspace_dir: &Path, emit_log: &(dyn Fn(String) + Sync), user_keys: &UserKeys) -> Result<(), String> {
    info!("Starting decryption for pack file: {:?}", pack_file);
    let list_path = pack_file.with_extension("list");

    if !list_path.exists() || !pack_file.exists() {
        error!("Missing required .pack or .list files");
        return Err("Missing required .pack or .list files.".to_string());
    }

    let list_data = fs::read(&list_path).map_err(|error| error.to_string())?;
    let content = cryptology::decrypt_list(&list_data).map_err(|error| error.to_string())?;

    let entries = cryptology::PackEntry::parse(&content);

    let total_entries = entries.iter().filter(|entry| dump::shown(&entry.name)).count();
    let log_interval = (total_entries / 10).max(1);

    let pack_data = fs::read(pack_file).map_err(|error| error.to_string())?;
    let keys = mods::ciphers(user_keys)?;
    let dump = Mutex::new(Dump::new(workspace_dir));

    let extracted_count = AtomicUsize::new(0);

    entries.into_par_iter().for_each(|entry| {
        let Some((final_data, _)) = entry.extract(&pack_data, &keys) else {
            return;
        };

        if !dump.lock().unwrap_or_else(PoisonError::into_inner).place(&entry.name, &final_data) {
            return;
        }

        let current = extracted_count.fetch_add(1, Ordering::Relaxed) + 1;

        if current.is_multiple_of(log_interval) || current == total_entries {
            let path = Path::new(&entry.name);
            let file_name = path.file_name().unwrap_or_default().to_string_lossy();
            let display_name = format_log_name(&file_name, path);
            trace!("Decrypted chunk stream: {}", display_name);
            emit_log(format!("Extracted {} Files | Streaming: {}", current, display_name));
        }
    });

    Ok(())
}
