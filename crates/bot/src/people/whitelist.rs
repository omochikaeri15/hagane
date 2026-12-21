use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use tracing::{error, info};

const FILE: &str = "whitelist.json";
const PARTIAL: &str = "whitelist.json.partial";
const ADMINS: &[u64] = &[1360862647578394704];

static ROSTER: LazyLock<Mutex<Roster>> = LazyLock::new(|| Mutex::new(Roster::open()));

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Listed {
    Server,
    User,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Listing {
    servers: BTreeSet<u64>,
    users: BTreeSet<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Missing,
    Broken,
    Read,
}

#[derive(Debug, Default)]
struct Roster {
    listing: Listing,
    names: BTreeMap<(Listed, u64), String>,
    state: State,
    reason: String,
}

fn load() -> Result<Listing, (State, String)> {
    let bytes = fs::read(FILE).map_err(|err| (if err.kind() == ErrorKind::NotFound { State::Missing } else { State::Broken }, err.to_string()))?;

    serde_json::from_slice::<Listing>(&bytes).map_err(|err| (State::Broken, err.to_string()))
}

impl Roster {
    fn open() -> Self {
        let mut roster = Self::default();

        roster.reload();

        if roster.state != State::Read {
            error!("{FILE} could not be read, so I answer in no server and leave none until it can be: {}", roster.reason);
        }

        roster
    }

    fn reload(&mut self) {
        match load() {
            Ok(listing) => {
                self.listing = listing;
                self.state = State::Read;
                self.reason.clear();
            }
            Err((state, reason)) => {
                self.state = state;
                self.reason = reason;
            }
        }
    }

    fn writable(&mut self) -> Result<(), String> {
        if self.state == State::Broken {
            self.reload();
        }

        self.kept()
    }

    fn kept(&self) -> Result<(), String> {
        if self.state == State::Broken { Err(self.reason.clone()) } else { Ok(()) }
    }

    fn held(&self, listed: Listed) -> &BTreeSet<u64> {
        match listed {
            Listed::Server => &self.listing.servers,
            Listed::User => &self.listing.users,
        }
    }

    fn held_mut(&mut self, listed: Listed) -> &mut BTreeSet<u64> {
        match listed {
            Listed::Server => &mut self.listing.servers,
            Listed::User => &mut self.listing.users,
        }
    }

    fn add(&mut self, listed: Listed, id: u64, name: &str) -> bool {
        let added = self.held_mut(listed).insert(id);

        self.rename(listed, id, name);
        added
    }

    fn remove(&mut self, listed: Listed, id: u64) -> bool {
        self.names.remove(&(listed, id));
        self.held_mut(listed).remove(&id)
    }

    fn rename(&mut self, listed: Listed, id: u64, name: &str) {
        if !name.is_empty() && self.held(listed).contains(&id) {
            self.names.insert((listed, id), name.to_owned());
        }
    }

    fn name(&self, listed: Listed, id: u64) -> Option<&str> {
        self.names.get(&(listed, id)).map(String::as_str)
    }

    fn save(&mut self) {
        let written = serde_json::to_vec_pretty(&self.listing).map_err(|err| err.to_string()).and_then(|bytes| fs::write(PARTIAL, bytes).and_then(|()| fs::rename(PARTIAL, FILE)).map_err(|err| err.to_string()));

        match written {
            Ok(()) => self.state = State::Read,
            Err(reason) => error!("{FILE} could not be saved, so the change only lasts until a restart: {}", reason),
        }
    }
}

fn roster() -> MutexGuard<'static, Roster> {
    ROSTER.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn admin(user: u64) -> bool {
    ADMINS.contains(&user)
}

pub(crate) fn admits(server: u64) -> bool {
    roster().listing.servers.contains(&server)
}

pub(crate) fn trusts(user: u64) -> bool {
    admin(user) || roster().listing.users.contains(&user)
}

pub(crate) fn settled() -> bool {
    roster().state == State::Read
}

pub(crate) fn retry() {
    let mut roster = roster();

    if roster.state != State::Read {
        roster.reload();

        if roster.state == State::Read {
            info!("{FILE} can be read again");
        }
    }
}

pub(crate) fn holds(listed: Listed, id: u64) -> bool {
    roster().held(listed).contains(&id)
}

pub(crate) fn name(listed: Listed, id: u64) -> Option<String> {
    roster().name(listed, id).map(str::to_owned)
}

pub(crate) fn listed(listed: Listed) -> Vec<(u64, String)> {
    let roster = roster();

    roster.held(listed).iter().map(|id| (*id, roster.name(listed, *id).unwrap_or_default().to_owned())).collect()
}

pub(crate) fn add(listed: Listed, id: u64, name: &str) -> Result<bool, String> {
    let mut roster = roster();

    roster.writable()?;

    let added = roster.add(listed, id, name);

    if added {
        roster.save();
    }

    Ok(added)
}

pub(crate) fn remove(listed: Listed, id: u64) -> Result<bool, String> {
    let mut roster = roster();

    roster.writable()?;

    let removed = roster.remove(listed, id);

    if removed {
        roster.save();
    }

    Ok(removed)
}

pub(crate) fn rename(listed: Listed, id: u64, name: &str) {
    roster().rename(listed, id, name);
}

#[cfg(test)]
mod tests {
    use super::*;

    // The file only holds IDs; names come from Discord while she runs and are never written down.
    #[test]
    fn the_file_holds_ids_and_names_come_from_discord() {
        let listing: Listing = serde_json::from_str(r#"{"servers":[1456204440951455786],"users":[1360862647578394704]}"#).unwrap();
        let mut roster = Roster { listing, state: State::Read, ..Roster::default() };

        assert_eq!(roster.name(Listed::Server, 1456204440951455786), None);
        roster.rename(Listed::Server, 1456204440951455786, "Hagane");
        roster.rename(Listed::User, 7, "nobody");
        assert_eq!((roster.name(Listed::Server, 1456204440951455786), roster.name(Listed::User, 7)), (Some("Hagane"), None), "only listed ones get a name");
        assert!(!roster.add(Listed::Server, 1456204440951455786, "Hagane"), "already there");
        assert!(roster.add(Listed::User, 7, "someone") && roster.remove(Listed::User, 7) && !roster.remove(Listed::User, 7));
        assert_eq!(roster.name(Listed::User, 7), None);
        assert_eq!(serde_json::to_string(&roster.listing).unwrap(), r#"{"servers":[1456204440951455786],"users":[1360862647578394704]}"#);
        assert!(admin(1360862647578394704) && !admin(7));
    }

    // A file that is there but can't be read is never written over; a missing one may be started fresh.
    #[test]
    fn a_broken_file_is_never_written_over() {
        let broken = Roster { state: State::Broken, reason: "expected value at line 1".to_owned(), ..Roster::default() };

        assert_eq!(broken.kept(), Err("expected value at line 1".to_owned()));
        assert!(Roster::default().kept().is_ok());
    }
}
