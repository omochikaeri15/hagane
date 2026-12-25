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
const FAVORITES: &str = "popular.json";
const TOTALS: &str = "totals.json";
const NAMES: &str = "names.json";
const STAGED: &str = "json.partial";
const LIMIT: usize = 20_000;
const HOUR: u64 = 60 * 60;
const DAY: u64 = 24 * HOUR;
const COOLDOWN: u64 = 12 * HOUR;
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
    fn topic(&self) -> Option<Topic> {
        match self {
            Wish::Motion(subject, _) => Some(Topic::Motion(*subject)),
            Wish::Backdrop(_) => None,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub(crate) enum Topic {
    Motion(Subject),
    Statblock(Subject),
    Stage(String),
    Track(u32),
}

impl Topic {
    fn favorite(&self) -> Favorite {
        match self {
            Topic::Motion(Subject::Cat(id, _)) | Topic::Statblock(Subject::Cat(id, _)) => Favorite::Cat(*id),
            Topic::Motion(Subject::Enemy(id)) | Topic::Statblock(Subject::Enemy(id)) => Favorite::Enemy(*id),
            Topic::Stage(code) => Favorite::Stage(code.clone()),
            Topic::Track(id) => Favorite::Track(*id),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
struct Said {
    track: u32,
    name: String,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub(crate) enum Favorite {
    Cat(u32),
    Enemy(u32),
    Stage(String),
    Track(u32),
}

impl Favorite {
    pub(super) fn ranking(&self) -> Ranking {
        match self {
            Favorite::Cat(_) => Ranking::Cats,
            Favorite::Enemy(_) => Ranking::Enemies,
            Favorite::Stage(_) => Ranking::Stages,
            Favorite::Track(_) => Ranking::Audio,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Ranking {
    Cats,
    Enemies,
    Stages,
    Audio,
}

impl Ranking {
    pub(crate) const ALL: [Ranking; 4] = [Ranking::Cats, Ranking::Enemies, Ranking::Stages, Ranking::Audio];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Ranking::Cats => "Cats",
            Ranking::Enemies => "Enemies",
            Ranking::Stages => "Stages",
            Ranking::Audio => "Audio",
        }
    }

    pub(crate) fn title(self) -> &'static str {
        match self {
            Ranking::Cats => "Popular Cats",
            Ranking::Enemies => "Popular Enemies",
            Ranking::Stages => "Popular Stages",
            Ranking::Audio => "Popular Audio",
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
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

#[derive(Clone, Default, Serialize, Deserialize)]
struct Total {
    count: u64,
}

#[derive(Serialize, Deserialize)]
struct Saved<T, V> {
    wish: T,
    #[serde(flatten)]
    value: V,
}

struct Kept<T, V> {
    path: PathBuf,
    values: HashMap<T, V>,
    dirty: bool,
}

struct Tally<T, K> {
    asks: Kept<T, Ask<K>>,
    counted: HashMap<(u64, T), u64>,
}

impl<T: Clone + Eq + Hash, K: PartialEq> Tally<T, K> {
    fn counts(&mut self, user: u64, wish: &T, now: u64) -> bool {
        self.counted.retain(|_, counted| now.saturating_sub(*counted) < COOLDOWN);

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

        let worth = self.asks.values.get(&wish).map_or(0.0, |ask| ask.worth(now));

        self.asks.values.insert(wish, Ask { score: worth + 1.0, last: now, key });
        self.asks.dirty = true;

        while self.asks.values.len() > LIMIT {
            let Some(least) = self.asks.values.iter().min_by(|(_, one), (_, other)| one.worth(now).total_cmp(&other.worth(now))).map(|(wish, _)| wish.clone()) else {
                break;
            };

            self.asks.values.remove(&least);
        }
    }

    fn place(&mut self, wish: &T, key: K) {
        if let Some(ask) = self.asks.values.get_mut(wish).filter(|ask| ask.key != key) {
            ask.key = key;
            self.asks.dirty = true;
        }
    }

    fn ranked(&self, now: u64) -> Vec<T> {
        let mut ranked: Vec<(&T, f64, u64)> = self.asks.values.iter().map(|(wish, ask)| (wish, ask.worth(now), ask.last)).collect();

        ranked.sort_by(|(_, one, earlier), (_, other, later)| other.total_cmp(one).then(later.cmp(earlier)));
        ranked.into_iter().map(|(wish, ..)| wish.clone()).collect()
    }
}

pub(crate) struct Demand {
    wishes: Mutex<Tally<Wish, String>>,
    favorites: Mutex<Tally<Favorite, ()>>,
    totals: Mutex<Kept<Topic, Total>>,
    spoken: Mutex<Kept<Said, Total>>,
    saved: Mutex<Option<Instant>>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

fn held<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

fn read<T: Eq + Hash + DeserializeOwned, V: DeserializeOwned>(path: &Path) -> io::Result<HashMap<T, V>> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(HashMap::new()),
        Err(err) => return Err(err),
    };
    let listed: Vec<serde_json::Value> = serde_json::from_slice(&bytes)?;
    let whole = listed.len();
    let values: HashMap<T, V> = listed.into_iter().filter_map(|entry| serde_json::from_value::<Saved<T, V>>(entry).ok()).map(|entry| (entry.wish, entry.value)).collect();

    if values.len() < whole {
        warn!(file = %path.display(), dropped = whole - values.len(), "Some remembered requests could not be read and were dropped");
    }

    Ok(values)
}

fn opened<T: Eq + Hash + DeserializeOwned, V: DeserializeOwned>(path: PathBuf) -> Kept<T, V> {
    let values = read(&path).unwrap_or_else(|err| {
        error!(file = %path.display(), "The remembered requests could not be read, starting with none: {}", err);
        HashMap::new()
    });

    info!(file = %path.display(), requests = values.len(), "Remembered requests opened");

    Kept { path, values, dirty: false }
}

fn store<S, T: Clone + Serialize, V: Clone + Serialize>(shared: &Mutex<S>, kept: impl Fn(&mut S) -> &mut Kept<T, V>) -> bool {
    let (path, entries) = {
        let mut guard = held(shared);
        let kept = kept(&mut guard);

        if !std::mem::take(&mut kept.dirty) {
            return false;
        }

        let entries: Vec<Saved<T, V>> = kept.values.iter().map(|(wish, value)| Saved { wish: wish.clone(), value: value.clone() }).collect();

        (kept.path.clone(), entries)
    };
    let staged = path.with_extension(STAGED);
    let written = serde_json::to_vec(&entries).map_err(io::Error::from).and_then(|bytes| fs::write(&staged, bytes)).and_then(|()| fs::rename(&staged, &path));

    if let Err(err) = written {
        error!(file = %path.display(), "The remembered requests could not be saved: {}", err);
        kept(&mut held(shared)).dirty = true;
    }

    true
}

impl Demand {
    pub(crate) fn open() -> Self {
        Self::at(Path::new(""))
    }

    pub(crate) fn at(dir: &Path) -> Self {
        Self {
            wishes: Mutex::new(Tally { asks: opened(dir.join(WISHES)), counted: HashMap::new() }),
            favorites: Mutex::new(Tally { asks: opened(dir.join(FAVORITES)), counted: HashMap::new() }),
            totals: Mutex::new(opened(dir.join(TOTALS))),
            spoken: Mutex::new(opened(dir.join(NAMES))),
            saved: Mutex::new(None),
        }
    }

    pub(crate) fn note(&self, user: u64, wish: Wish, key: String) {
        self.note_at(user, wish, key, now());
    }

    fn note_at(&self, user: u64, wish: Wish, key: String, now: u64) {
        if let Some(topic) = wish.topic() {
            self.count_at(user, topic, now);
        }

        held(&self.wishes).note(user, wish, key, now);
    }

    pub(crate) fn count(&self, user: u64, topic: Topic) {
        self.count_at(user, topic, now());
    }

    fn count_at(&self, user: u64, topic: Topic, now: u64) {
        held(&self.favorites).note(user, topic.favorite(), (), now);

        let mut totals = held(&self.totals);

        totals.values.entry(topic).or_default().count += 1;
        totals.dirty = true;
    }

    pub(crate) fn said(&self, track: u32, name: &str) {
        let mut spoken = held(&self.spoken);

        spoken.values.entry(Said { track, name: name.to_owned() }).or_default().count += 1;
        spoken.dirty = true;
    }

    pub(crate) fn spoken<'a>(&self, track: u32, names: &'a [String]) -> Option<&'a str> {
        let spoken = held(&self.spoken);
        let asked = |name: &'a String| Some((spoken.values.get(&Said { track, name: name.clone() })?.count, name.as_str()));

        names.iter().rev().filter_map(asked).max_by_key(|(count, _)| *count).map(|(_, name)| name)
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

    pub(crate) fn popular(&self, ranking: Ranking) -> Vec<(Favorite, Vec<(Topic, u64)>)> {
        self.popular_at(ranking, now())
    }

    fn popular_at(&self, ranking: Ranking, now: u64) -> Vec<(Favorite, Vec<(Topic, u64)>)> {
        let ranked = held(&self.favorites).ranked(now);
        let mut counts: HashMap<Favorite, Vec<(Topic, u64)>> = HashMap::new();

        for (topic, total) in &held(&self.totals).values {
            counts.entry(topic.favorite()).or_default().push((topic.clone(), total.count));
        }

        ranked.into_iter().filter(|favorite| favorite.ranking() == ranking).filter_map(|favorite| counts.remove(&favorite).map(|counts| (favorite, counts))).collect()
    }

    pub(crate) fn worths(&self) -> HashMap<String, f64> {
        let now = now();
        let mut worths = HashMap::new();

        for ask in held(&self.wishes).asks.values.values() {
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
        let saved = [store(&self.wishes, |tally| &mut tally.asks), store(&self.favorites, |tally| &mut tally.asks), store(&self.totals, |totals| totals), store(&self.spoken, |spoken| spoken)];

        saved.contains(&true)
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

    fn popular(demand: &Demand, ranking: Ranking, now: u64) -> Vec<Favorite> {
        demand.popular_at(ranking, now).into_iter().map(|(favorite, _)| favorite).collect()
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
        assert_eq!(popular(&demand, Ranking::Cats, 40), [2, 3, 1].map(Favorite::Cat));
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

    // One person asking over and over is still one person until the cooldown is over, and who they are never reaches the files.
    #[test]
    fn repeats_by_one_person_wait_out_the_cooldown() {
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

        demand.note_at(FAN, wish(1), String::new(), COOLDOWN - 1);
        assert_eq!(demand.ranked_at(COOLDOWN - 1), [wish(2), wish(1)]);

        demand.note_at(FAN, wish(1), String::new(), COOLDOWN);
        assert_eq!(demand.ranked_at(COOLDOWN), [wish(1), wish(2)]);

        demand.save();

        for file in [WISHES, FAVORITES, TOTALS] {
            assert!(!fs::read_to_string(dir.join(file)).unwrap().contains(&FAN.to_string()), "{file}");
        }

        fs::remove_dir_all(&dir).unwrap();
    }

    // The rank asks how many people want a unit lately, the counts only ever add up, so one fan can run up the numbers and still not take the top.
    #[test]
    fn the_rank_and_the_counts_are_kept_apart() {
        const FAN: u64 = 1;

        let dir = scratch("popular");
        let demand = Demand::at(&dir);

        for format in [Format::Avif, Format::WebP, Format::Gif] {
            demand.note_at(FAN, asked(1, format), String::new(), 10);
        }

        for form in [0, 2, 2] {
            demand.count_at(FAN, Topic::Statblock(Subject::Cat(1, form)), 10);
        }

        for user in [2, 3] {
            demand.note_at(user, wish(2), String::new(), 10);
        }

        let mut listed = demand.popular_at(Ranking::Cats, 10);

        listed[1].1.sort_by_key(|(_, count)| *count);
        assert_eq!(listed, [(Favorite::Cat(2), vec![(Topic::Motion(Subject::Cat(2, 2)), 2)]), (Favorite::Cat(1), vec![(Topic::Statblock(Subject::Cat(1, 0)), 1), (Topic::Statblock(Subject::Cat(1, 2)), 2), (Topic::Motion(Subject::Cat(1, 2)), 3)])]);

        for user in 4..8 {
            demand.note_at(user, wish(3), String::new(), 180 * DAY);
        }

        assert_eq!(popular(&demand, Ranking::Cats, 180 * DAY).first(), Some(&Favorite::Cat(3)));
        assert_eq!(demand.popular_at(Ranking::Cats, 180 * DAY)[1].1.iter().map(|(_, count)| count).sum::<u64>(), 2, "old requests leave the rank and stay in the counts");
        fs::remove_dir_all(&dir).unwrap();
    }

    // Each list only holds its own kind, and a background is remembered for the idle work but is on none of them.
    #[test]
    fn every_list_holds_its_own_kind() {
        let dir = scratch("kinds");
        let demand = Demand::at(&dir);
        let scenery = backdrop::Options { id: 2, seed: None, range: None, offset: None, size: None, format: Format::Avif, quality: None, compression: None };

        demand.note_at(1, wish(1), String::new(), 10);
        demand.note_at(1, Wish::Backdrop(scenery), String::new(), 10);
        demand.count_at(1, Topic::Statblock(Subject::Enemy(0)), 10);
        demand.count_at(1, Topic::Stage("N000-00".to_owned()), 10);
        demand.count_at(1, Topic::Track(5), 10);

        assert_eq!(demand.ranked_at(10).len(), 2);
        assert_eq!(Ranking::ALL.map(|ranking| popular(&demand, ranking, 10)), [vec![Favorite::Cat(1)], vec![Favorite::Enemy(0)], vec![Favorite::Stage("N000-00".to_owned())], vec![Favorite::Track(5)]]);
        fs::remove_dir_all(&dir).unwrap();
    }

    // A full list lets go of the least wanted request, never of the one that just came in.
    #[test]
    fn a_full_list_drops_the_least_wanted() {
        let mut tally: Tally<u32, ()> = Tally { asks: Kept { path: PathBuf::new(), values: HashMap::new(), dirty: false }, counted: HashMap::new() };

        for id in 0..LIMIT as u32 {
            tally.asks.values.insert(id, Ask { score: 1.0, last: u64::from(id), key: () });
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

    // A track goes by the name people ask for it with the most, and by none of them until somebody has.
    #[test]
    fn a_track_goes_by_its_most_used_name() {
        let dir = scratch("names");
        let demand = Demand::at(&dir);
        let names = ["Apollo Showdown".to_owned(), "Apollo Kessen".to_owned()];

        assert_eq!(demand.spoken(49, &names), None);

        demand.said(49, "Apollo Kessen");
        demand.said(49, "Apollo Kessen");
        demand.said(49, "Apollo Showdown");
        demand.said(48, "Apollo Showdown");
        demand.said(49, "A Name The Wiki Dropped");
        demand.save();

        assert_eq!(Demand::at(&dir).spoken(49, &names), Some("Apollo Kessen"));
        assert_eq!(demand.spoken(48, &names), Some("Apollo Showdown"));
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
        assert_eq!(again.popular(Ranking::Cats), [(Favorite::Cat(2), vec![(Topic::Motion(Subject::Cat(2, 2)), 2)]), (Favorite::Cat(1), vec![(Topic::Motion(Subject::Cat(1, 2)), 1)])]);
        assert_eq!(again.popular(Ranking::Audio), [(Favorite::Track(5), vec![(Topic::Track(5), 1)])]);
        fs::remove_dir_all(&dir).unwrap();
    }
}
