use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use codex::gacha::{EventEntry, EventGatya};
use tracing::{info, warn};

use crate::common::game::region::Region;
use crate::common::{system::dirs, files::io};

use super::account::{self, Account, Failure};
use super::{catalog, file_code, versions};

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

fn live(row: &str, now: i64) -> bool {
    EventEntry::read(row).is_some_and(|entry| entry.ends() > now)
}

fn merge<'a>(saved: &'a [String], fetched: &'a [String], now: i64) -> (Vec<&'a str>, usize) {
    let served: HashSet<&str> = fetched.iter().map(String::as_str).collect();
    let mut held: HashSet<&str> = saved.iter().map(String::as_str).collect();
    let mut rows: Vec<&str> = saved.iter().map(String::as_str).filter(|row| served.contains(row) || !live(row, now)).collect();
    let kept = rows.len();

    rows.extend(fetched.iter().map(String::as_str).filter(|row| held.insert(row)));

    let fresh = rows.len() - kept;

    (rows, fresh)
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

    let saved = fs::read(&target).map(|bytes| EventGatya::rows(&bytes)).unwrap_or_default();
    let (rows, fresh) = merge(&saved, &fetched, catalog::now());
    let stale = saved.len() + fresh - rows.len();
    let draft = io::hidden_temp(&target);

    let written = target
        .parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(&draft, EventGatya::wrap(rows)))
        .and_then(|()| fs::rename(&draft, &target));

    if let Err(err) = written {
        warn!("The banner list could not be saved to {}: {}", target.display(), err);
        return Err(Failure::Malformed(format!("the banner list could not be saved: {err}")));
    }

    info!(?region, fresh, stale, version, "Refreshed the Seedtrack banner list");

    Ok(Refreshed { region, fresh, version })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 202_612_151_200;

    fn row(starts: &str, ends: &str, set: u32) -> String {
        format!("{starts}\t1100\t{ends}\t1100\t150000\t999999\t0\t1\t0\t0\t0\t0\t1\t1\t{set}\t150\t0\t0\t0\t0\t7000\t0\t2500\t0\t500\t0\t0\t0\tCapsules")
    }

    // The server's list is the truth for a banner that has not ended; an ended one is history.
    #[test]
    fn a_sync_keeps_history_and_drops_what_the_server_took_back() {
        let ended = row("20261201", "20261205", 900);
        let running = row("20261214", "20261218", 901);
        let moved = row("20261220", "20261224", 902);
        let unreadable = "20261220\t1100".to_owned();
        let saved = [ended.clone(), running.clone(), moved, unreadable.clone()];

        let rescheduled = row("20261221", "20261225", 902);
        let fetched = [running.clone(), rescheduled.clone(), rescheduled.clone()];

        let (rows, fresh) = merge(&saved, &fetched, NOW);

        assert_eq!(rows, [ended.as_str(), running.as_str(), unreadable.as_str(), rescheduled.as_str()]);
        assert_eq!(fresh, 1);
    }
}
