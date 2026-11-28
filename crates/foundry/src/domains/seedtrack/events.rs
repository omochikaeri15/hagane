use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use codex::gacha::EventGatya;
use tracing::{info, warn};

use crate::common::dirs;
use crate::common::region::Region;

use super::account::{self, Account, Failure};
use super::{file_code, versions};

const FOLDER: &str = "seedtrack";

#[derive(Clone, Debug)]
pub struct Refreshed {
    pub region: Region,
    pub fresh: usize,
    pub version: String,
}

fn path(region: Region) -> Option<PathBuf> {
    Some(dirs::data()?.join(FOLDER).join(format!("gatya_{}.tsv", file_code(region))))
}

pub(super) fn load(region: Region) -> Option<EventGatya> {
    fs::read(path(region)?).ok().map(EventGatya::parse)
}

fn token(account: &Account, region: Region, fallback: &str) -> Result<(String, String), Failure> {
    let version = versions::get(region).unwrap_or_else(|| fallback.to_owned());

    let Some(client) = versions::client(&version) else {
        warn!(version, "Seedtrack has no usable game version");
        return Err(Failure::Refused(format!("{version} is not a game version")));
    };

    Ok((account.token(region, &client)?, version))
}

pub fn check(account: &Account, region: Region, fallback: &str) -> Result<String, Failure> {
    token(account, region, fallback).map(|(_, version)| version)
}

pub fn refresh(account: &Account, region: Region, fallback: &str) -> Result<Refreshed, Failure> {
    let (token, version) = token(account, region, fallback)?;
    let fetched = EventGatya::rows(&account::gatya(region, &token)?);

    if fetched.is_empty() {
        warn!(?region, "The banner list came back empty");
        return Err(Failure::Malformed("the banner list was empty".to_owned()));
    }

    let Some(target) = path(region) else {
        return Err(Failure::Malformed("the app data folder is unavailable".to_owned()));
    };

    let mut rows = fs::read(&target).map(|bytes| EventGatya::rows(&bytes)).unwrap_or_default();
    let mut held: HashSet<String> = rows.iter().cloned().collect();
    let before = rows.len();

    for row in fetched {
        if held.insert(row.clone()) {
            rows.push(row);
        }
    }

    let written = target
        .parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(&target, EventGatya::wrap(rows.iter().map(String::as_str))));

    if let Err(err) = written {
        warn!("The banner list could not be saved to {}: {}", target.display(), err);
        return Err(Failure::Malformed(format!("the banner list could not be saved: {err}")));
    }

    let fresh = rows.len() - before;
    info!(?region, fresh, version, "Refreshed the Seedtrack banner list");

    Ok(Refreshed { region, fresh, version })
}
