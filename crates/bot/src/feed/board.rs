use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use tracing::{error, warn};

const FILE: &str = "notices.json";
const PARTIAL: &str = "notices.json.partial";
const TOPICS: &str = "`website`, `bot`, `status`, `leaks`, `all`, `en`, `jp`, `kr`, or `tw`";
const ID_DIGITS: RangeInclusive<usize> = 17..=20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Region {
    En,
    Ja,
    Ko,
    Tw,
}

impl Region {
    pub(crate) const ALL: [Region; 4] = [Region::En, Region::Ja, Region::Ko, Region::Tw];

    fn code(self) -> &'static str {
        match self {
            Region::En => "en",
            Region::Ja => "ja",
            Region::Ko => "ko",
            Region::Tw => "tw",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Region::En => "EN",
            Region::Ja => "JP",
            Region::Ko => "KR",
            Region::Tw => "TW",
        }
    }

    pub(crate) fn read(code: &str) -> Option<Self> {
        Region::ALL.into_iter().find(|region| region.code() == code)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Topic {
    Web,
    Bot,
    Status,
    Leaks,
    Game,
    Region(Region),
}

impl Topic {
    pub(crate) fn read(word: &str) -> Option<Self> {
        match word.to_lowercase().as_str() {
            "w" | "web" | "website" => Some(Topic::Web),
            "b" | "bot" => Some(Topic::Bot),
            "st" | "status" => Some(Topic::Status),
            "l" | "leak" | "leaks" => Some(Topic::Leaks),
            "a" | "all" => Some(Topic::Game),
            "en" | "e" | "g" | "global" | "english" => Some(Topic::Region(Region::En)),
            "ja" | "jp" | "j" | "japanese" => Some(Topic::Region(Region::Ja)),
            "ko" | "kr" | "k" | "korean" => Some(Topic::Region(Region::Ko)),
            "tw" | "t" | "taiwan" | "taiwanese" => Some(Topic::Region(Region::Tw)),
            _ => None,
        }
    }

    pub(crate) fn slug(self) -> &'static str {
        match self {
            Topic::Web => "w",
            Topic::Bot => "b",
            Topic::Status => "st",
            Topic::Leaks => "l",
            Topic::Game => "a",
            Topic::Region(region) => region.code(),
        }
    }

    pub(crate) fn what(self) -> &'static str {
        match self {
            Topic::Web => "website update",
            Topic::Bot => "bot update",
            Topic::Status => "status",
            Topic::Leaks => "leak",
            Topic::Game => "game update",
            Topic::Region(Region::En) => "EN game update",
            Topic::Region(Region::Ja) => "JP game update",
            Topic::Region(Region::Ko) => "KR game update",
            Topic::Region(Region::Tw) => "TW game update",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Pick,
    Channels(Vec<u64>),
    Query(String),
    Every,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Ask {
    Show,
    Set(Topic, Target),
    Remove(Topic, Target),
}

fn channel_of(word: &str) -> Option<u64> {
    let linked = word.strip_prefix("<#").and_then(|rest| rest.strip_suffix('>'));
    let bare = Some(word).filter(|word| ID_DIGITS.contains(&word.len()));

    linked.or(bare).and_then(|digits| digits.parse().ok())
}

pub(crate) fn ask(text: &str) -> Result<Ask, String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let Some(first) = words.first() else {
        return Ok(Ask::Show);
    };
    let (removing, rest) = match first.to_lowercase().as_str() {
        "set" | "s" => (false, &words[1..]),
        "remove" | "r" => (true, &words[1..]),
        _ => (false, &words[..]),
    };
    let Some(named) = rest.first() else {
        return Err(format!("Say which notice: {TOPICS}"));
    };
    let topic = Topic::read(named).ok_or_else(|| format!("`{named}` isn't a notice I send; it's {TOPICS}"))?;
    let after = &rest[1..];
    let linked: Vec<u64> = after.iter().filter_map(|word| channel_of(word)).collect();
    let typed = after.join(" ");
    let target = if after.is_empty() {
        Target::Pick
    } else if !linked.is_empty() {
        Target::Channels(linked)
    } else if removing && matches!(typed.to_lowercase().as_str(), "all" | "a") {
        Target::Every
    } else {
        Target::Query(typed)
    };

    Ok(if removing { Ask::Remove(topic, target) } else { Ask::Set(topic, target) })
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Wanted {
    pub(crate) server: u64,
    pub(crate) web: bool,
    pub(crate) bot: bool,
    pub(crate) status: bool,
    pub(crate) leaks: bool,
    pub(crate) game: BTreeSet<Region>,
}

impl Wanted {
    pub(crate) fn carries(&self, topic: Topic) -> bool {
        match topic {
            Topic::Web => self.web,
            Topic::Bot => self.bot,
            Topic::Status => self.status,
            Topic::Leaks => self.leaks,
            Topic::Game => !self.game.is_empty(),
            Topic::Region(region) => self.game.contains(&region),
        }
    }

    fn gets(&self, topic: Topic) -> bool {
        match topic {
            Topic::Game => Region::ALL.iter().all(|region| self.game.contains(region)),
            _ => self.carries(topic),
        }
    }

    fn add(&mut self, topic: Topic) -> bool {
        let had = self.gets(topic);

        match topic {
            Topic::Web => self.web = true,
            Topic::Bot => self.bot = true,
            Topic::Status => self.status = true,
            Topic::Leaks => self.leaks = true,
            Topic::Game => self.game.extend(Region::ALL),
            Topic::Region(region) => self.game.extend([region]),
        }

        !had
    }

    fn remove(&mut self, topic: Topic) -> bool {
        let had = self.carries(topic);

        match topic {
            Topic::Web => self.web = false,
            Topic::Bot => self.bot = false,
            Topic::Status => self.status = false,
            Topic::Leaks => self.leaks = false,
            Topic::Game => self.game.clear(),
            Topic::Region(region) => self.game.retain(|held| *held != region),
        }

        had
    }

    fn is_empty(&self) -> bool {
        !self.web && !self.bot && !self.status && !self.leaks && self.game.is_empty()
    }

    pub(crate) fn summary(&self) -> String {
        let regions: Vec<&str> = self.game.iter().map(|region| region.label()).collect();
        let game = (!regions.is_empty()).then(|| format!("Game {}", regions.join(", ")));
        let flags = [(self.web, "Website"), (self.bot, "Bot"), (self.status, "Status"), (self.leaks, "Leaks")].into_iter().filter(|(held, _)| *held).map(|(_, name)| name.to_owned());

        flags.chain(game).collect::<Vec<String>>().join(" • ")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cursor {
    Uploads,
    Discoveries,
    Bot,
}

impl Cursor {
    const ALL: [Cursor; 3] = [Cursor::Uploads, Cursor::Discoveries, Cursor::Bot];
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Held {
    channels: BTreeMap<u64, Wanted>,
    uploads: Option<u64>,
    discoveries: Option<u64>,
    bot: Option<u64>,
    posted: BTreeMap<u64, BTreeSet<Region>>,
    link: String,
}

impl Held {
    fn cursor(&mut self, cursor: Cursor) -> &mut Option<u64> {
        match cursor {
            Cursor::Uploads => &mut self.uploads,
            Cursor::Discoveries => &mut self.discoveries,
            Cursor::Bot => &mut self.bot,
        }
    }

    fn add(&mut self, channel: u64, server: u64, topic: Topic) -> bool {
        let wanted = self.channels.entry(channel).or_default();

        wanted.server = server;
        wanted.add(topic)
    }

    fn remove(&mut self, channel: u64, topic: Topic) -> bool {
        let removed = self.channels.get_mut(&channel).is_some_and(|wanted| wanted.remove(topic));

        self.channels.retain(|_, wanted| !wanted.is_empty());
        removed
    }
}

#[derive(Default)]
pub(crate) struct Board {
    path: PathBuf,
    held: Mutex<Held>,
}

impl Board {
    pub(crate) fn open(now: u64) -> Self {
        let path = PathBuf::from(FILE);
        let mut held: Held = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|err| {
                error!("The notice channels could not be read, starting with none: {}", err);
                Held::default()
            }),
            Err(_) => Held::default(),
        };
        let started = Cursor::ALL.into_iter().filter(|cursor| held.cursor(*cursor).is_none()).count() > 0;

        for cursor in Cursor::ALL {
            held.cursor(cursor).get_or_insert(now);
        }

        let board = Self { path, held: Mutex::new(held) };

        if started {
            board.change(|_| ());
        }

        board
    }

    fn change<T>(&self, change: impl FnOnce(&mut Held) -> T) -> T {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let changed = change(&mut held);

        match serde_json::to_vec(&*held) {
            Ok(bytes) => {
                if let Err(err) = fs::write(PARTIAL, &bytes).and_then(|()| fs::rename(PARTIAL, &self.path)) {
                    error!("The notice channels could not be saved: {}", err);
                }
            }
            Err(err) => warn!("The notice channels could not be encoded: {}", err),
        }

        changed
    }

    pub(crate) fn add(&self, channel: u64, server: u64, topic: Topic) -> bool {
        self.change(|held| held.add(channel, server, topic))
    }

    pub(crate) fn remove(&self, channel: u64, topic: Topic) -> bool {
        self.change(|held| held.remove(channel, topic))
    }

    pub(crate) fn forget(&self, channel: u64) -> bool {
        let known = self.held.lock().unwrap_or_else(PoisonError::into_inner).channels.contains_key(&channel);

        known && self.change(|held| held.channels.remove(&channel).is_some())
    }

    pub(crate) fn leave(&self, server: u64) -> usize {
        let held = self.of(server).len();

        if held > 0 {
            self.change(|held| held.channels.retain(|_, wanted| wanted.server != server));
        }

        held
    }

    pub(crate) fn of(&self, server: u64) -> Vec<(u64, Wanted)> {
        self.everyone().into_iter().filter(|(_, wanted)| wanted.server == server).collect()
    }

    pub(crate) fn everyone(&self) -> Vec<(u64, Wanted)> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner).channels.iter().map(|(channel, wanted)| (*channel, wanted.clone())).collect()
    }

    pub(crate) fn cursor(&self, cursor: Cursor) -> u64 {
        self.held.lock().unwrap_or_else(PoisonError::into_inner).cursor(cursor).unwrap_or(u64::MAX)
    }

    pub(crate) fn advance(&self, cursor: Cursor, at: u64) {
        self.change(|held| *held.cursor(cursor) = Some(at));
    }

    pub(crate) fn link(&self) -> String {
        self.held.lock().unwrap_or_else(PoisonError::into_inner).link.clone()
    }

    pub(crate) fn linked(&self, link: &str) {
        let known = self.held.lock().unwrap_or_else(PoisonError::into_inner).link == link;

        if !known {
            self.change(|held| held.link = link.to_owned());
        }
    }

    pub(crate) fn posted<T>(&self, channel: u64, read: impl FnOnce(&BTreeSet<Region>) -> T) -> T {
        let held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let none = BTreeSet::new();

        read(held.posted.get(&channel).unwrap_or(&none))
    }

    pub(crate) fn mark(&self, channel: u64, regions: &BTreeSet<Region>) {
        self.change(|held| held.posted.entry(channel).or_default().extend(regions));
    }

    pub(crate) fn close(&self, at: u64) {
        self.change(|held| {
            held.discoveries = Some(at);
            held.posted.clear();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Set is assumed, the short words work, and what follows the notice is a link, a search, or nothing.
    #[test]
    fn a_request_reads_its_verb_notice_and_channel() {
        assert_eq!(ask(""), Ok(Ask::Show));
        assert_eq!(ask("w"), Ok(Ask::Set(Topic::Web, Target::Pick)));
        assert_eq!(ask("set WEBSITE <#123456789012345678>"), Ok(Ask::Set(Topic::Web, Target::Channels(vec![123456789012345678]))));
        assert_eq!(ask("s b game updates"), Ok(Ask::Set(Topic::Bot, Target::Query("game updates".to_owned()))));
        assert_eq!(ask("s status"), Ok(Ask::Set(Topic::Status, Target::Pick)));
        assert_eq!(ask("leaks"), Ok(Ask::Set(Topic::Leaks, Target::Pick)));
        assert_eq!(ask("set w all"), Ok(Ask::Set(Topic::Web, Target::Query("all".to_owned()))), "only remove has an all");
        assert_eq!(ask("remove all all"), Ok(Ask::Remove(Topic::Game, Target::Every)));
        assert_eq!(ask("r st <#111111111111111111> 222222222222222222"), Ok(Ask::Remove(Topic::Status, Target::Channels(vec![111111111111111111, 222222222222222222]))));
        assert!(ask("set").is_err() && ask("r").is_err() && ask("set nonsense").is_err() && ask("cats").is_err());

        for topic in [Topic::Web, Topic::Bot, Topic::Status, Topic::Leaks, Topic::Game, Topic::Region(Region::En), Topic::Region(Region::Ja), Topic::Region(Region::Ko), Topic::Region(Region::Tw)] {
            assert_eq!(Topic::read(topic.slug()), Some(topic));
        }
    }

    // A channel keeps what it was given until every part of it is taken away, and all is the four regions.
    #[test]
    fn a_channel_holds_its_notices_until_they_are_all_removed() {
        let mut held = Held::default();

        assert!(held.add(1, 9, Topic::Region(Region::Ja)));
        assert!(!held.add(1, 9, Topic::Region(Region::Ja)), "already there");
        assert!(held.add(1, 9, Topic::Game), "all adds the three it lacked");
        assert!(held.add(1, 9, Topic::Bot) && held.add(1, 9, Topic::Status) && held.add(1, 9, Topic::Leaks));
        assert_eq!(held.channels[&1].summary(), "Bot • Status • Leaks • Game EN, JP, KR, TW");
        assert!(held.remove(1, Topic::Region(Region::Ko)));
        assert!(held.channels[&1].carries(Topic::Game) && !held.channels[&1].gets(Topic::Game));
        assert!(held.remove(1, Topic::Game) && held.remove(1, Topic::Bot) && held.remove(1, Topic::Status));
        assert_eq!(held.channels[&1].summary(), "Leaks");
        assert!(held.remove(1, Topic::Leaks));
        assert!(held.channels.is_empty(), "a channel with nothing left is forgotten");
    }
}
