use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tracing::{error, info, warn};

use super::{backdrop, render};

const FILE: &str = "requests.json";
const STAGED: &str = "json.partial";
const LIMIT: usize = 20_000;
const DAY: u64 = 24 * 60 * 60;
const SAVE_GAP: Duration = Duration::from_secs(60);
const HALF_LIFE: f64 = 14.0 * DAY as f64;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub(crate) enum Subject {
    Cat(u32, usize),
    Enemy(u32),
}

#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub(crate) enum Wish {
    Motion(Subject, render::Options),
    Backdrop(backdrop::Options),
}

#[derive(Clone)]
struct Ask {
    score: f64,
    last: u64,
    key: String,
}

impl Ask {
    fn worth(&self, now: u64) -> f64 {
        self.score * 0.5_f64.powf(now.saturating_sub(self.last) as f64 / HALF_LIFE)
    }
}

#[derive(Serialize, Deserialize)]
struct Saved {
    wish: Wish,
    score: f64,
    last: u64,
    key: String,
}

#[derive(Default)]
struct Held {
    asks: HashMap<Wish, Ask>,
    counted: HashMap<(u64, Wish), u64>,
    dirty: bool,
    saved: Option<Instant>,
}

pub(crate) struct Demand {
    path: PathBuf,
    held: Mutex<Held>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

fn read(path: &PathBuf) -> io::Result<HashMap<Wish, Ask>> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(HashMap::new()),
        Err(err) => return Err(err),
    };
    let listed: Vec<serde_json::Value> = serde_json::from_slice(&bytes)?;
    let whole = listed.len();
    let asks: HashMap<Wish, Ask> =
        listed.into_iter().filter_map(|entry| serde_json::from_value::<Saved>(entry).ok()).map(|entry| (entry.wish, Ask { score: entry.score, last: entry.last, key: entry.key })).collect();

    if asks.len() < whole {
        warn!(dropped = whole - asks.len(), "Some remembered requests could not be read and were dropped");
    }

    Ok(asks)
}

impl Demand {
    pub(crate) fn open() -> Self {
        Self::at(PathBuf::from(FILE))
    }

    pub(crate) fn at(path: PathBuf) -> Self {
        let asks = read(&path).unwrap_or_else(|err| {
            error!("The remembered requests could not be read, starting with none: {}", err);
            HashMap::new()
        });

        info!(requests = asks.len(), "Remembered requests opened");

        Self { path, held: Mutex::new(Held { asks, ..Held::default() }) }
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn note(&self, user: u64, wish: Wish, key: String) {
        self.note_by(user, wish, key, now());
    }

    fn note_by(&self, user: u64, wish: Wish, key: String, now: u64) {
        if self.counts(user, &wish, now) {
            self.note_at(wish, key, now);
        } else {
            self.place(&wish, key);
        }
    }

    fn counts(&self, user: u64, wish: &Wish, now: u64) -> bool {
        let mut held = self.held();

        held.counted.retain(|_, counted| now.saturating_sub(*counted) < DAY);

        match held.counted.entry((user, wish.clone())) {
            Entry::Occupied(_) => false,
            Entry::Vacant(slot) => {
                slot.insert(now);
                true
            }
        }
    }

    fn note_at(&self, wish: Wish, key: String, now: u64) {
        let mut held = self.held();
        let ask = held.asks.entry(wish).or_insert(Ask { score: 0.0, last: now, key: String::new() });

        *ask = Ask { score: ask.worth(now) + 1.0, last: now, key };
        held.dirty = true;

        while held.asks.len() > LIMIT {
            let Some(least) = held.asks.iter().min_by(|(_, one), (_, other)| one.worth(now).total_cmp(&other.worth(now))).map(|(wish, _)| wish.clone()) else {
                break;
            };

            held.asks.remove(&least);
        }
    }

    pub(crate) fn place(&self, wish: &Wish, key: String) {
        let mut held = self.held();

        if let Some(ask) = held.asks.get_mut(wish).filter(|ask| ask.key != key) {
            ask.key = key;
            held.dirty = true;
        }
    }

    pub(crate) fn ranked(&self) -> Vec<Wish> {
        self.ranked_at(now())
    }

    fn ranked_at(&self, now: u64) -> Vec<Wish> {
        let mut ranked: Vec<(Wish, f64)> = self.held().asks.iter().map(|(wish, ask)| (wish.clone(), ask.worth(now))).collect();

        ranked.sort_by(|(_, one), (_, other)| other.total_cmp(one));
        ranked.into_iter().map(|(wish, _)| wish).collect()
    }

    pub(crate) fn worths(&self) -> HashMap<String, f64> {
        let now = now();
        let mut worths = HashMap::new();

        for ask in self.held().asks.values() {
            *worths.entry(ask.key.clone()).or_insert(0.0) += ask.worth(now);
        }

        worths
    }

    pub(crate) fn save_when_due(&self) {
        let due = {
            let mut held = self.held();
            let due = held.dirty && held.saved.is_none_or(|saved| saved.elapsed() >= SAVE_GAP);

            if due {
                held.saved = Some(Instant::now());
            }

            due
        };

        if due {
            self.save();
        }
    }

    fn save(&self) {
        let entries: Vec<Saved> = {
            let mut held = self.held();

            if !std::mem::take(&mut held.dirty) {
                return;
            }

            held.asks.iter().map(|(wish, ask)| Saved { wish: wish.clone(), score: ask.score, last: ask.last, key: ask.key.clone() }).collect()
        };
        let staged = self.path.with_extension(STAGED);
        let written = serde_json::to_vec(&entries).map_err(io::Error::from).and_then(|bytes| fs::write(&staged, bytes)).and_then(|()| fs::rename(&staged, &self.path));

        if let Err(err) = written {
            error!("The remembered requests could not be saved: {}", err);
            self.held().dirty = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grammar::Overlays;
    use crate::render::{Clip, Format};

    fn wish(id: u32) -> Wish {
        let options = render::Options { clip: Clip::Attack, format: Format::Avif, range: None, cull: None, overlays: Overlays::default(), looping: None, background: false, quality: None, compression: None };

        Wish::Motion(Subject::Cat(id, 2), options)
    }

    fn scratch(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("hagane-requests-{name}-{}.json", std::process::id()));
        let _ = fs::remove_file(&path);

        path
    }

    // The most asked for comes first, and between equals the one asked for most recently.
    #[test]
    fn requests_rank_by_how_often_and_how_lately() {
        let demand = Demand::at(scratch("rank"));

        for (id, now) in [(1, 10), (2, 20), (2, 21), (3, 30)] {
            demand.note_at(wish(id), String::new(), now);
        }

        assert_eq!(demand.ranked_at(40), [wish(2), wish(3), wish(1)]);
    }

    // An event unit everyone wanted last spring gives way to what people ask for now, and one late request does not bring all of it back.
    #[test]
    fn old_favorites_fade() {
        let demand = Demand::at(scratch("fade"));
        let today = 180 * DAY;

        for _ in 0..100 {
            demand.note_at(wish(1), String::new(), 0);
        }

        for _ in 0..4 {
            demand.note_at(wish(2), String::new(), today);
        }

        assert_eq!(demand.ranked_at(DAY), [wish(1), wish(2)]);
        assert_eq!(demand.ranked_at(today), [wish(2), wish(1)]);

        demand.note_at(wish(1), String::new(), today);
        assert_eq!(demand.ranked_at(today), [wish(2), wish(1)]);
    }

    // One person asking over and over is still one person, until the next day, and who they are never reaches the file.
    #[test]
    fn repeats_by_one_person_count_once_a_day() {
        const FAN: u64 = 777_000_777;

        let path = scratch("repeats");
        let demand = Demand::at(path.clone());

        for now in 0..20 {
            demand.note_by(FAN, wish(1), String::new(), now);
        }

        for user in [1, 2] {
            demand.note_by(user, wish(2), String::new(), 20);
        }

        assert_eq!(demand.ranked_at(20), [wish(2), wish(1)]);

        demand.note_by(FAN, wish(1), String::new(), DAY + 1);
        assert_eq!(demand.ranked_at(DAY + 1), [wish(1), wish(2)]);

        demand.save();
        assert!(!fs::read_to_string(&path).unwrap().contains(&FAN.to_string()));
        fs::remove_file(&path).unwrap();
    }

    // A full list lets go of the least wanted request, never of the one that just came in.
    #[test]
    fn a_full_list_drops_the_least_wanted() {
        let demand = Demand::at(scratch("full"));

        for id in 0..=LIMIT as u32 {
            demand.note_at(wish(id), String::new(), u64::from(id));
        }

        let ranked = demand.ranked_at(LIMIT as u64);

        assert_eq!(ranked.len(), LIMIT);
        assert_eq!(ranked.first(), Some(&wish(LIMIT as u32)));
        assert!(!ranked.contains(&wish(0)));
    }

    // Once a request is made again under a new key, the old file is worth nothing.
    #[test]
    fn only_the_newest_file_of_a_request_is_worth_keeping() {
        let demand = Demand::at(scratch("place"));

        demand.note(0, wish(1), "old".to_owned());
        assert!(demand.worths().contains_key("old"));

        demand.place(&wish(1), "new".to_owned());
        demand.place(&wish(2), "stray".to_owned());

        assert_eq!(demand.worths().into_keys().collect::<Vec<_>>(), ["new"]);
    }

    // Counts survive a restart, and one entry this build cannot read costs only itself.
    #[test]
    fn counts_survive_a_restart() {
        let path = scratch("restart");
        let demand = Demand::at(path.clone());

        demand.note(0, wish(1), "one".to_owned());
        demand.note(0, wish(2), "two".to_owned());
        demand.note(1, wish(2), "two".to_owned());
        demand.save();

        let mut saved: Vec<serde_json::Value> = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();

        saved.push(serde_json::json!({"wish": {"Hologram": 5}, "score": 9.0, "last": 9, "key": "x"}));
        fs::write(&path, serde_json::to_vec(&saved).unwrap()).unwrap();

        assert_eq!(Demand::at(path.clone()).ranked(), [wish(2), wish(1)]);
        fs::remove_file(&path).unwrap();
    }
}
