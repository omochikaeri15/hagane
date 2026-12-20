use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fs;
use std::hash::Hash;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tracing::{error, info, warn};

use crate::export::{backdrop, render};

const WISHES: &str = "requests.json";
const TOPICS: &str = "popular.json";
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

impl Wish {
    fn topic(&self) -> Topic {
        match self {
            Wish::Motion(subject, options) => Topic::Motion(*subject, options.clip),
            Wish::Backdrop(options) => Topic::Backdrop(options.id),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub(crate) enum Topic {
    Motion(Subject, render::Clip),
    Backdrop(u32),
    Statblock(Subject),
    Stage(String),
    Track(u32),
}

impl Topic {
    fn ranking(&self) -> Ranking {
        match self {
            Topic::Motion(..) | Topic::Backdrop(_) => Ranking::Animation,
            Topic::Statblock(_) => Ranking::Statblock,
            Topic::Stage(_) => Ranking::Stage,
            Topic::Track(_) => Ranking::Audio,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Ranking {
    Animation,
    Statblock,
    Stage,
    Audio,
}

impl Ranking {
    pub(crate) const ALL: [Ranking; 4] = [Ranking::Animation, Ranking::Statblock, Ranking::Stage, Ranking::Audio];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Ranking::Animation => "Animation",
            Ranking::Statblock => "Statblock",
            Ranking::Stage => "Stage",
            Ranking::Audio => "Audio",
        }
    }

    pub(crate) fn title(self) -> &'static str {
        match self {
            Ranking::Animation => "Popular Animations",
            Ranking::Statblock => "Popular Statblocks",
            Ranking::Stage => "Popular Stages",
            Ranking::Audio => "Popular Audio",
        }
    }
}

struct Ask<K> {
    score: f64,
    last: u64,
    key: K,
}

impl<K> Ask<K> {
    fn worth(&self, now: u64) -> f64 {
        self.score * 0.5_f64.powf(now.saturating_sub(self.last) as f64 / HALF_LIFE)
    }
}

#[derive(Serialize, Deserialize)]
struct Saved<T, K> {
    wish: T,
    score: f64,
    last: u64,
    key: K,
}

struct Tally<T, K> {
    path: PathBuf,
    asks: HashMap<T, Ask<K>>,
    counted: HashMap<(u64, T), u64>,
    dirty: bool,
}

impl<T: Clone + Eq + Hash, K: PartialEq> Tally<T, K> {
    fn counts(&mut self, user: u64, wish: &T, now: u64) -> bool {
        self.counted.retain(|_, counted| now.saturating_sub(*counted) < DAY);

        match self.counted.entry((user, wish.clone())) {
            Entry::Occupied(_) => false,
            Entry::Vacant(slot) => {
                slot.insert(now);
                true
            }
        }
    }

    fn note(&mut self, user: u64, wish: T, key: K, now: u64) {
        if !self.counts(user, &wish, now) {
            self.place(&wish, key);
            return;
        }

        let worth = self.asks.get(&wish).map_or(0.0, |ask| ask.worth(now));

        self.asks.insert(wish, Ask { score: worth + 1.0, last: now, key });
        self.dirty = true;

        while self.asks.len() > LIMIT {
            let Some(least) = self.asks.iter().min_by(|(_, one), (_, other)| one.worth(now).total_cmp(&other.worth(now))).map(|(wish, _)| wish.clone()) else {
                break;
            };

            self.asks.remove(&least);
        }
    }

    fn place(&mut self, wish: &T, key: K) {
        if let Some(ask) = self.asks.get_mut(wish).filter(|ask| ask.key != key) {
            ask.key = key;
            self.dirty = true;
        }
    }

    fn ranked(&self, now: u64) -> Vec<T> {
        let mut ranked: Vec<(&T, f64, u64)> = self.asks.iter().map(|(wish, ask)| (wish, ask.worth(now), ask.last)).collect();

        ranked.sort_by(|(_, one, earlier), (_, other, later)| other.total_cmp(one).then(later.cmp(earlier)));
        ranked.into_iter().map(|(wish, ..)| wish.clone()).collect()
    }
}

pub(crate) struct Demand {
    wishes: Mutex<Tally<Wish, String>>,
    topics: Mutex<Tally<Topic, ()>>,
    saved: Mutex<Option<Instant>>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

fn held<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

fn read<T: Eq + Hash + DeserializeOwned, K: DeserializeOwned>(path: &Path) -> io::Result<HashMap<T, Ask<K>>> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(HashMap::new()),
        Err(err) => return Err(err),
    };
    let listed: Vec<serde_json::Value> = serde_json::from_slice(&bytes)?;
    let whole = listed.len();
    let asks: HashMap<T, Ask<K>> = listed
        .into_iter()
        .filter_map(|entry| serde_json::from_value::<Saved<T, K>>(entry).ok())
        .map(|entry| (entry.wish, Ask { score: entry.score, last: entry.last, key: entry.key }))
        .collect();

    if asks.len() < whole {
        warn!(file = %path.display(), dropped = whole - asks.len(), "Some remembered requests could not be read and were dropped");
    }

    Ok(asks)
}

fn opened<T: Eq + Hash + DeserializeOwned, K: DeserializeOwned>(path: PathBuf) -> Mutex<Tally<T, K>> {
    let asks = read(&path).unwrap_or_else(|err| {
        error!(file = %path.display(), "The remembered requests could not be read, starting with none: {}", err);
        HashMap::new()
    });

    info!(file = %path.display(), requests = asks.len(), "Remembered requests opened");

    Mutex::new(Tally { path, asks, counted: HashMap::new(), dirty: false })
}

fn store<T: Clone + Serialize, K: Clone + Serialize>(tally: &Mutex<Tally<T, K>>) -> bool {
    let (path, entries) = {
        let mut tally = held(tally);

        if !std::mem::take(&mut tally.dirty) {
            return false;
        }

        let entries: Vec<Saved<T, K>> = tally.asks.iter().map(|(wish, ask)| Saved { wish: wish.clone(), score: ask.score, last: ask.last, key: ask.key.clone() }).collect();

        (tally.path.clone(), entries)
    };
    let staged = path.with_extension(STAGED);
    let written = serde_json::to_vec(&entries).map_err(io::Error::from).and_then(|bytes| fs::write(&staged, bytes)).and_then(|()| fs::rename(&staged, &path));

    if let Err(err) = written {
        error!(file = %path.display(), "The remembered requests could not be saved: {}", err);
        held(tally).dirty = true;
    }

    true
}

impl Demand {
    pub(crate) fn open() -> Self {
        Self::at(Path::new(""))
    }

    pub(crate) fn at(dir: &Path) -> Self {
        Self { wishes: opened(dir.join(WISHES)), topics: opened(dir.join(TOPICS)), saved: Mutex::new(None) }
    }

    pub(crate) fn note(&self, user: u64, wish: Wish, key: String) {
        self.note_at(user, wish, key, now());
    }

    fn note_at(&self, user: u64, wish: Wish, key: String, now: u64) {
        self.count_at(user, wish.topic(), now);
        held(&self.wishes).note(user, wish, key, now);
    }

    pub(crate) fn count(&self, user: u64, topic: Topic) {
        self.count_at(user, topic, now());
    }

    fn count_at(&self, user: u64, topic: Topic, now: u64) {
        held(&self.topics).note(user, topic, (), now);
    }

    pub(crate) fn place(&self, wish: &Wish, key: String) {
        held(&self.wishes).place(wish, key);
    }

    pub(crate) fn ranked(&self) -> Vec<Wish> {
        self.ranked_at(now())
    }

    fn ranked_at(&self, now: u64) -> Vec<Wish> {
        held(&self.wishes).ranked(now)
    }

    pub(crate) fn popular(&self, ranking: Ranking) -> Vec<Topic> {
        self.popular_at(ranking, now())
    }

    fn popular_at(&self, ranking: Ranking, now: u64) -> Vec<Topic> {
        let mut ranked = held(&self.topics).ranked(now);

        ranked.retain(|topic| topic.ranking() == ranking);
        ranked
    }

    pub(crate) fn worths(&self) -> HashMap<String, f64> {
        let now = now();
        let mut worths = HashMap::new();

        for ask in held(&self.wishes).asks.values() {
            *worths.entry(ask.key.clone()).or_insert(0.0) += ask.worth(now);
        }

        worths
    }

    pub(crate) fn save_when_due(&self) {
        let mut saved = held(&self.saved);

        if saved.is_none_or(|saved| saved.elapsed() >= SAVE_GAP) && self.save() {
            *saved = Some(Instant::now());
        }
    }

    fn save(&self) -> bool {
        let (wishes, topics) = (store(&self.wishes), store(&self.topics));

        wishes || topics
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::request::grammar::Overlays;
    use crate::export::render::{Clip, Format};

    fn asked(id: u32, format: Format) -> Wish {
        let options = render::Options { clip: Clip::Attack, format, range: None, cull: None, overlays: Overlays::default(), looping: None, background: false, quality: None, compression: None };

        Wish::Motion(Subject::Cat(id, 2), options)
    }

    fn wish(id: u32) -> Wish {
        asked(id, Format::Avif)
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hagane-requests-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        dir
    }

    // The most asked for comes first, and between equals the one asked for most recently.
    #[test]
    fn requests_rank_by_how_often_and_how_lately() {
        let dir = scratch("rank");
        let demand = Demand::at(&dir);

        for (user, (id, now)) in [(1, 10), (2, 20), (2, 21), (3, 30)].into_iter().enumerate() {
            demand.note_at(user as u64, wish(id), String::new(), now);
        }

        assert_eq!(demand.ranked_at(40), [wish(2), wish(3), wish(1)]);
        assert_eq!(demand.popular_at(Ranking::Animation, 40), [wish(2).topic(), wish(3).topic(), wish(1).topic()]);
        fs::remove_dir_all(&dir).unwrap();
    }

    // An event unit everyone wanted last spring gives way to what people ask for now, and one late request does not bring all of it back.
    #[test]
    fn old_favorites_fade() {
        let dir = scratch("fade");
        let demand = Demand::at(&dir);
        let today = 180 * DAY;

        for user in 0..100 {
            demand.note_at(user, wish(1), String::new(), 0);
        }

        for user in 0..4 {
            demand.note_at(user, wish(2), String::new(), today);
        }

        assert_eq!(demand.ranked_at(DAY), [wish(1), wish(2)]);
        assert_eq!(demand.ranked_at(today), [wish(2), wish(1)]);

        demand.note_at(0, wish(1), String::new(), today);
        assert_eq!(demand.ranked_at(today), [wish(2), wish(1)]);
        fs::remove_dir_all(&dir).unwrap();
    }

    // One person asking over and over is still one person, until the next day, and who they are never reaches the files.
    #[test]
    fn repeats_by_one_person_count_once_a_day() {
        const FAN: u64 = 777_000_777;

        let dir = scratch("repeats");
        let demand = Demand::at(&dir);

        for now in 0..20 {
            demand.note_at(FAN, wish(1), String::new(), now);
        }

        for user in [1, 2] {
            demand.note_at(user, wish(2), String::new(), 20);
        }

        assert_eq!(demand.ranked_at(20), [wish(2), wish(1)]);

        demand.note_at(FAN, wish(1), String::new(), DAY + 1);
        assert_eq!(demand.ranked_at(DAY + 1), [wish(1), wish(2)]);

        demand.save();

        for file in [WISHES, TOPICS] {
            assert!(!fs::read_to_string(dir.join(file)).unwrap().contains(&FAN.to_string()), "{file}");
        }

        fs::remove_dir_all(&dir).unwrap();
    }

    // Asking for one attack in every format makes three files but is one person liking one thing, and each list only holds its own kind.
    #[test]
    fn the_popular_lists_count_people_not_files() {
        let dir = scratch("popular");
        let demand = Demand::at(&dir);

        for format in [Format::Avif, Format::WebP, Format::Gif] {
            demand.note_at(1, asked(1, format), String::new(), 10);
        }

        for user in [1, 2] {
            demand.note_at(user, wish(2), String::new(), 10);
            demand.count_at(user, Topic::Track(5), 10);
        }

        demand.count_at(1, Topic::Statblock(Subject::Enemy(0)), 10);
        demand.count_at(1, Topic::Stage("N000-00".to_owned()), 10);

        assert_eq!(demand.ranked_at(10).len(), 4);
        assert_eq!(demand.popular_at(Ranking::Animation, 10), [wish(2).topic(), wish(1).topic()]);
        assert_eq!(demand.popular_at(Ranking::Statblock, 10), [Topic::Statblock(Subject::Enemy(0))]);
        assert_eq!(demand.popular_at(Ranking::Stage, 10), [Topic::Stage("N000-00".to_owned())]);
        assert_eq!(demand.popular_at(Ranking::Audio, 10), [Topic::Track(5)]);
        fs::remove_dir_all(&dir).unwrap();
    }

    // A full list lets go of the least wanted request, never of the one that just came in.
    #[test]
    fn a_full_list_drops_the_least_wanted() {
        let mut tally: Tally<u32, ()> = Tally { path: PathBuf::new(), asks: HashMap::new(), counted: HashMap::new(), dirty: false };

        for id in 0..LIMIT as u32 {
            tally.asks.insert(id, Ask { score: 1.0, last: u64::from(id), key: () });
        }

        tally.note(1, LIMIT as u32, (), LIMIT as u64);

        let ranked = tally.ranked(LIMIT as u64);

        assert_eq!(ranked.len(), LIMIT);
        assert_eq!(ranked.first(), Some(&(LIMIT as u32)));
        assert!(!ranked.contains(&0));
    }

    // Once a request is made again under a new key, the old file is worth nothing.
    #[test]
    fn only_the_newest_file_of_a_request_is_worth_keeping() {
        let dir = scratch("place");
        let demand = Demand::at(&dir);

        demand.note(0, wish(1), "old".to_owned());
        assert!(demand.worths().contains_key("old"));

        demand.place(&wish(1), "new".to_owned());
        demand.place(&wish(2), "stray".to_owned());

        assert_eq!(demand.worths().into_keys().collect::<Vec<_>>(), ["new"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    // Counts survive a restart, and one entry this build cannot read costs only itself.
    #[test]
    fn counts_survive_a_restart() {
        let dir = scratch("restart");
        let demand = Demand::at(&dir);

        demand.note(0, wish(1), "one".to_owned());
        demand.note(0, wish(2), "two".to_owned());
        demand.note(1, wish(2), "two".to_owned());
        demand.count(0, Topic::Track(5));
        demand.save();

        let path = dir.join(WISHES);
        let mut saved: Vec<serde_json::Value> = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();

        saved.push(serde_json::json!({"wish": {"Hologram": 5}, "score": 9.0, "last": 9, "key": "x"}));
        fs::write(&path, serde_json::to_vec(&saved).unwrap()).unwrap();

        let again = Demand::at(&dir);

        assert_eq!(again.ranked(), [wish(2), wish(1)]);
        assert_eq!(again.popular(Ranking::Animation), [wish(2).topic(), wish(1).topic()]);
        assert_eq!(again.popular(Ranking::Audio), [Topic::Track(5)]);
        fs::remove_dir_all(&dir).unwrap();
    }
}
