pub mod aim;
pub mod ids;
pub mod region;

use codex::files::Localizable;
use codex::files::Param;
use tracing::debug;
use tracing::error;
use tracing::info;
use tracing::warn;

use crate::Vfs;

const LOCALIZABLE: &str = "localizable.tsv";

pub fn localizable(vfs: &Vfs) -> Localizable {
    info!("Initializing localizable dictionary load");

    let Some(file_path) = vfs.find(LOCALIZABLE) else {
        warn!("Could not find any localizable.tsv file in the given path");
        return Localizable::default();
    };

    debug!(path = %file_path.display(), "Located localizable file, reading raw bytes");

    let Ok(data) = vfs.read(&file_path) else {
        error!(path = %file_path.display(), "Found localizable.tsv, but failed to read byte data");
        return Localizable::default();
    };

    debug!("Parsing localizable TSV bytes via codex API");

    let Ok(parsed_data) = Localizable::parse(&data) else {
        error!("Failed to parse localizable data");
        return Localizable::default();
    };

    info!(path = %file_path.display(), "Successfully loaded and indexed localization data");

    parsed_data
}

pub fn localizable_in(vfs: &Vfs, code: &str) -> Localizable {
    region::pinned(vfs, LOCALIZABLE, code)
        .and_then(|path| vfs.read(&path).ok())
        .and_then(|bytes| Localizable::parse(&bytes).ok())
        .unwrap_or_default()
}

pub fn param(vfs: &Vfs) -> Option<Param> {
    info!("Initializing global parameters load");

    let Some(file_path) = vfs.find("param.tsv") else {
        warn!("Could not find param.tsv in the given path");
        return None;
    };

    debug!(path = %file_path.display(), "Located param file, reading raw bytes");

    let Ok(bytes) = vfs.read(&file_path) else {
        error!(path = %file_path.display(), "Found param.tsv, but failed to read byte data");
        return None;
    };

    debug!("Parsing parameter TSV bytes via codex API");

    let Ok(parsed_data) = Param::parse(&bytes) else {
        error!(path = %file_path.display(), "Failed to parse param data");
        return None;
    };

    info!(path = %file_path.display(), "Successfully loaded global parameters");

    Some(parsed_data)
}