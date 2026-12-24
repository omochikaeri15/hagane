use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use serde::{Deserialize, Serialize};
use tracing::{error, warn};

const FILE: &str = "leaks.json";
const PARTIAL: &str = "leaks.json.partial";
const BASE: &str = "https://ponosgames.com/information/appli/battlecats/stage";
pub(crate) const ICONS: &str = "enemy_icon_";
pub(crate) const MAPS: &str = "MapStageData";
const ICON_END: &str = ".png";
const MAP_END: &str = ".csv";
const ENEMY_REACH: u32 = 5;
const MAP_REACH: u32 = 3;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Spot {
    Enemy(u32),
    Map(String, u32),
}

impl Spot {
    pub(crate) fn link(&self) -> String {
        match self {
            Spot::Enemy(id) => format!("{BASE}/img/enemy/{ICONS}{id:03}{ICON_END}"),
            Spot::Map(letter, id) => format!("{BASE}/{letter}{id:03}.html"),
        }
    }

    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Spot::Enemy(_) => "image/",
            Spot::Map(..) => "text/html",
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Stock {
    enemies: Option<u32>,
    maps: BTreeMap<String, u32>,
}

fn numbered(digits: &str) -> Option<u32> {
    digits.bytes().all(|byte| byte.is_ascii_digit()).then(|| digits.parse().ok()).flatten()
}

fn lettered(name: &str) -> Option<(&str, u32)> {
    let (letter, digits) = name.strip_prefix(MAPS)?.strip_suffix(MAP_END)?.split_once('_')?;

    (!letter.is_empty() && letter.bytes().all(|byte| byte.is_ascii_uppercase())).then(|| numbered(digits).map(|id| (letter, id))).flatten()
}

impl Stock {
    pub(crate) fn read<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        let mut stock = Stock::default();

        for name in names {
            if let Some(id) = name.strip_prefix(ICONS).and_then(|rest| rest.strip_suffix(ICON_END)).and_then(numbered) {
                stock.enemies = stock.enemies.max(Some(id));
            }

            if let Some((letter, id)) = lettered(name) {
                let top = stock.maps.entry(letter.to_owned()).or_insert(id);

                *top = (*top).max(id);
            }
        }

        stock
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Sightings {
    enemies: BTreeSet<u32>,
    maps: BTreeMap<String, BTreeSet<u32>>,
}

impl Sightings {
    fn add(&mut self, spot: &Spot) -> bool {
        match spot {
            Spot::Enemy(id) => self.enemies.insert(*id),
            Spot::Map(letter, id) => self.maps.entry(letter.clone()).or_default().insert(*id),
        }
    }

    fn count(&self) -> (usize, usize) {
        (self.enemies.len(), self.maps.values().map(BTreeSet::len).sum())
    }

    fn settle(&mut self, stock: &Stock) {
        self.enemies.retain(|id| stock.enemies.is_some_and(|top| *id > top));

        for (letter, ids) in &mut self.maps {
            ids.retain(|id| stock.maps.get(letter).is_some_and(|top| id > top));
        }

        self.maps.retain(|_, ids| !ids.is_empty());
    }
}

fn beyond(top: u32, seen: Option<&BTreeSet<u32>>, reach: u32) -> impl Iterator<Item = u32> + '_ {
    let last = seen.and_then(|seen| seen.last().copied()).map_or(top, |last| last.max(top));

    (top.saturating_add(1)..=last.saturating_add(reach)).filter(move |id| !seen.is_some_and(|seen| seen.contains(id)))
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Log {
    seen: Sightings,
    unsaid: Sightings,
}

impl Log {
    pub(crate) fn open() -> Self {
        fs::read(FILE).ok().map_or_else(Log::default, |bytes| {
            serde_json::from_slice(&bytes).unwrap_or_else(|err| {
                error!("The leaks already seen could not be read, starting with none: {}", err);
                Log::default()
            })
        })
    }

    pub(crate) fn keep(&self) {
        match serde_json::to_vec(self) {
            Ok(bytes) => {
                if let Err(err) = fs::write(PARTIAL, &bytes).and_then(|()| fs::rename(PARTIAL, FILE)) {
                    error!("The leaks already seen could not be saved, so a restart may post them again: {}", err);
                }
            }
            Err(err) => warn!("The leaks already seen could not be encoded: {}", err),
        }
    }

    pub(crate) fn settle(&mut self, stock: &Stock) {
        self.seen.settle(stock);
        self.unsaid.settle(stock);
    }

    pub(crate) fn wanted(&self, stock: &Stock) -> Vec<Spot> {
        let enemies = stock.enemies.into_iter().flat_map(|top| beyond(top, Some(&self.seen.enemies), ENEMY_REACH)).map(Spot::Enemy);
        let maps = stock.maps.iter().flat_map(|(letter, top)| beyond(*top, self.seen.maps.get(letter), MAP_REACH).map(move |id| Spot::Map(letter.clone(), id)));

        enemies.chain(maps).collect()
    }

    pub(crate) fn found(&mut self, spot: &Spot) {
        if self.seen.add(spot) {
            self.unsaid.add(spot);
        }
    }

    pub(crate) fn unsaid(&self) -> (usize, usize) {
        self.unsaid.count()
    }

    pub(crate) fn said(&mut self) {
        self.unsaid = Sightings::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stock() -> Stock {
        Stock::read(["enemy_icon_802.png", "enemy_icon_803.png", "enemy_icon_116_en.png", "enemy_icon_.png", "MapStageDataS_442.csv", "MapStageDataS_443.csv", "MapStageDataNA_048.csv", "MapStageData_Option.csv", "MapStageDatas_900.csv", "Map_option.csv"])
    }

    // The newest enemy and the newest map of each kind the game data holds are where the looking starts.
    #[test]
    fn the_game_data_says_where_to_start_looking() {
        assert_eq!(stock(), Stock { enemies: Some(803), maps: BTreeMap::from([("S".to_owned(), 443), ("NA".to_owned(), 48)]) });
        assert_eq!(Stock::read(["Map_option.csv"]), Stock::default());
        assert!(Log::default().wanted(&Stock::default()).is_empty(), "with no game data there is nothing to compare with");
    }

    // The addresses are the ones the Japanese game opens: no language folder, three digits.
    #[test]
    fn a_spot_is_a_page_or_a_picture() {
        assert_eq!(Spot::Enemy(804).link(), "https://ponosgames.com/information/appli/battlecats/stage/img/enemy/enemy_icon_804.png");
        assert_eq!(Spot::Map("S".to_owned(), 7).link(), "https://ponosgames.com/information/appli/battlecats/stage/S007.html");
        assert_eq!(Spot::Enemy(1000).link(), "https://ponosgames.com/information/appli/battlecats/stage/img/enemy/enemy_icon_1000.png");
    }

    // Only what is past the game data is asked for, a find moves the reach on, and a gap is asked about until it fills.
    #[test]
    fn looking_reaches_past_what_was_found() {
        let (stock, mut log) = (stock(), Log::default());
        let enemies = |log: &Log| log.wanted(&stock).into_iter().filter_map(|spot| if let Spot::Enemy(id) = spot { Some(id) } else { None }).collect::<Vec<u32>>();

        assert_eq!(enemies(&log), [804, 805, 806, 807, 808]);
        assert_eq!(log.wanted(&stock).len(), 5 + 3 + 3);
        assert!(log.wanted(&stock).contains(&Spot::Map("NA".to_owned(), 51)) && !log.wanted(&stock).contains(&Spot::Map("NA".to_owned(), 52)));

        log.found(&Spot::Enemy(804));
        log.found(&Spot::Enemy(806));
        log.found(&Spot::Enemy(806));
        log.found(&Spot::Map("S".to_owned(), 444));

        assert_eq!(enemies(&log), [805, 807, 808, 809, 810, 811]);
        assert_eq!(log.unsaid(), (2, 1));

        log.said();
        assert_eq!(log.unsaid(), (0, 0));
        assert_eq!(enemies(&log), [805, 807, 808, 809, 810, 811], "what was posted is still not asked for again");

        log.found(&Spot::Enemy(805));
        assert_eq!(log.unsaid(), (1, 0), "the gap filling later is news of its own");
    }

    // Once the update itself is loaded, what was a leak is game data, and the looking starts from the new end.
    #[test]
    fn a_loaded_update_takes_its_leaks_off_the_list() {
        let mut log = Log::default();

        log.found(&Spot::Enemy(804));
        log.found(&Spot::Enemy(809));
        log.found(&Spot::Map("S".to_owned(), 444));

        let newer = Stock::read(["enemy_icon_806.png", "MapStageDataS_444.csv"]);

        log.settle(&newer);
        assert_eq!(log.unsaid(), (1, 0), "809 is still ahead of the game");
        assert_eq!(log.wanted(&newer).first(), Some(&Spot::Enemy(807)));
        assert_eq!(serde_json::from_str::<Log>(&serde_json::to_string(&log).unwrap()).unwrap(), log);
    }
}
