use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{Map, Value};

use super::cryptology::Error;

const DATA: &str = "data";
const VALUE: &str = "val";
const DESCRIPTION: &str = "desc";
const PACK_ID: &str = "id";
const RELEASE: &str = "BCU_VERSION";
const EFFECTS_RENUMBERED: &str = "0.7.17.1";
const CAMPAIGN: &str = "mc";
const MAPS: &str = "maps";
const STAGES: &str = "list";

pub const GAME_PACK: &str = "000000";
pub const BUILT_IN_EFFECTS: i32 = 10;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Identifier {
    pub cls: String,
    pub pack: String,
    pub id: i32,
}

impl Identifier {
    pub fn vanilla(&self) -> bool {
        self.pack == GAME_PACK
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Location {
    pub pack: String,
    pub id: String,
    pub base: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Named {
    pub key: Option<String>,
    pub val: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Names {
    pub dat: Vec<Named>,
}

impl Names {
    pub fn first(&self) -> Option<&str> {
        self.dat.iter().filter_map(|named| named.val.as_deref()).find(|name| !name.trim().is_empty())
    }

    pub fn localized(&self) -> impl Iterator<Item = (&str, &str)> {
        self.dat.iter().filter_map(|named| named.key.as_deref().zip(named.val.as_deref())).filter(|(_, text)| !text.trim().is_empty())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(transparent)]
pub struct Proc(pub Map<String, Value>);

impl Proc {
    pub fn value(&self, item: &str, field: &str) -> i64 {
        self.0.get(item).and_then(|held| held.get(field)).and_then(Value::as_i64).unwrap_or(0)
    }

    pub fn holds(&self, item: &str) -> bool {
        self.0.contains_key(item)
    }

    pub fn items(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Attack {
    pub str: String,
    pub atk: i32,
    pub pre: i32,
    pub ld0: i32,
    pub ld1: i32,
    pub targ: i32,
    pub count: i32,
    pub dire: i32,
    pub alt: i32,
    #[serde(rename = "move")]
    pub movement: i32,
    pub range: bool,
    #[serde(rename = "specialTrait")]
    pub special_trait: bool,
    pub proc: Proc,
}

impl Default for Attack {
    fn default() -> Self {
        Self {
            str: String::new(),
            atk: 0,
            pre: 1,
            ld0: 0,
            ld1: 0,
            targ: 1,
            count: -1,
            dire: 1,
            alt: 0,
            movement: 0,
            range: true,
            special_trait: false,
            proc: Proc::default(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Pooled {
    pub pool: Vec<Attack>,
    pub data: Vec<i32>,
}

impl Pooled {
    pub fn listed(&self) -> Vec<&Attack> {
        self.data.iter().filter_map(|at| usize::try_from(*at).ok().and_then(|at| self.pool.get(at))).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Entity {
    pub hp: i32,
    pub hb: i32,
    pub speed: i32,
    pub range: i32,
    pub abi: i32,
    pub width: i32,
    #[serde(rename = "loop")]
    pub loops: i32,
    pub will: i32,
    pub death: Option<Identifier>,
    pub traits: Vec<Identifier>,
    pub rev: Option<Attack>,
    pub res: Option<Attack>,
    pub bur: Option<Attack>,
    pub resu: Option<Attack>,
    pub revi: Option<Attack>,
    pub glas: Option<Attack>,
    pub cntr: Option<Attack>,
    pub rep: Option<Attack>,
    pub atks: Pooled,
    pub tba: i32,
    pub base: i32,
    pub touch: i32,
    pub common: bool,
    #[serde(rename = "kbBounce")]
    pub kb_bounce: bool,
    #[serde(rename = "bossBounce")]
    pub boss_bounce: bool,
}

impl Default for Entity {
    fn default() -> Self {
        Self {
            hp: 0,
            hb: 0,
            speed: 0,
            range: 0,
            abi: 0,
            width: 0,
            loops: -1,
            will: 0,
            death: None,
            traits: Vec::new(),
            rev: None,
            res: None,
            bur: None,
            resu: None,
            revi: None,
            glas: None,
            cntr: None,
            rep: None,
            atks: Pooled::default(),
            tba: 0,
            base: 0,
            touch: 1,
            common: true,
            kb_bounce: true,
            boss_bounce: true,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct EnemyData {
    #[serde(flatten)]
    pub entity: Entity,
    pub star: i32,
    pub drop: i32,
    pub limit: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct UnitData {
    #[serde(flatten)]
    pub entity: Entity,
    pub price: i32,
    pub resp: i32,
    pub back: i32,
    pub front: i32,
    pub limit: i32,
    pub pcoin: Option<Talents>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Talents {
    #[serde(rename = "trait")]
    pub traits: Vec<Identifier>,
    #[serde(rename = "traitActivator")]
    pub trait_activator: Vec<i32>,
    pub info: Vec<Vec<i32>>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Enemy {
    pub id: Identifier,
    pub anim: Option<Location>,
    pub de: EnemyData,
    pub names: Names,
    pub description: Names,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Form {
    pub fid: i32,
    pub anim: Option<Location>,
    pub du: UnitData,
    pub names: Names,
    pub description: Names,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Unit {
    pub id: Identifier,
    pub rarity: i32,
    pub max: i32,
    pub maxp: i32,
    pub forms: Vec<Form>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Background {
    pub id: Identifier,
    pub cs: Vec<Vec<i32>>,
    pub effect: i32,
    #[serde(rename = "overlayAlpha")]
    pub overlay_alpha: i32,
    pub overlay: Option<Vec<Vec<i32>>>,
    pub top: bool,
}

impl Default for Background {
    fn default() -> Self {
        Self { id: Identifier::default(), cs: Vec::new(), effect: -1, overlay_alpha: 0, overlay: None, top: true }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Music {
    pub id: Identifier,
    #[serde(rename = "loop")]
    pub loop_point: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Castle {
    pub id: Identifier,
    pub boss_spawn: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Soul {
    pub id: Identifier,
    pub anim: Option<Location>,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Line {
    pub enemy: Option<Identifier>,
    pub number: i32,
    pub boss: i32,
    pub multiple: i32,
    pub group: i32,
    pub spawn_0: i32,
    pub spawn_1: i32,
    pub respawn_0: i32,
    pub respawn_1: i32,
    pub castle_0: i32,
    pub castle_1: i32,
    pub layer_0: i32,
    pub layer_1: i32,
    pub mult_atk: i32,
    pub kill_count: i32,
    pub score: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Spawns {
    pub datas: Vec<Line>,
    pub sub: Value,
    pub smap: Value,
    pub sdef: i32,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Stage {
    pub id: Identifier,
    pub names: Names,
    pub non_con: bool,
    pub trail: bool,
    #[serde(rename = "bossGuard")]
    pub boss_guard: bool,
    pub len: i32,
    pub health: i32,
    pub max: i32,
    pub mush: i32,
    pub bgh: i32,
    #[serde(rename = "timeLimit")]
    pub time_limit: i32,
    #[serde(rename = "minSpawn")]
    pub min_spawn: i32,
    #[serde(rename = "maxSpawn")]
    pub max_spawn: i32,
    pub castle: Option<Identifier>,
    pub bg: Option<Identifier>,
    pub bg1: Option<Identifier>,
    pub mus0: Option<Identifier>,
    pub mus1: Option<Identifier>,
    pub data: Spawns,
    pub lim: Option<Value>,
}

impl Default for Stage {
    fn default() -> Self {
        Self {
            id: Identifier::default(),
            names: Names::default(),
            non_con: false,
            trail: false,
            boss_guard: false,
            len: 0,
            health: 0,
            max: 0,
            mush: 0,
            bgh: 0,
            time_limit: 0,
            min_spawn: 1,
            max_spawn: 1,
            castle: None,
            bg: None,
            bg1: None,
            mus0: None,
            mus1: None,
            data: Spawns::default(),
            lim: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct StageMap {
    pub id: Identifier,
    pub names: Names,
    pub price: i32,
    pub cast: i32,
    pub stars: Vec<i32>,
    pub lim: Vec<Value>,
    #[serde(skip)]
    pub stages: Vec<Stage>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Manifest {
    pub id: Option<String>,
    pub version: Option<String>,
    pub enemies: Vec<Enemy>,
    pub units: Vec<Unit>,
    pub souls: Vec<Soul>,
    pub backgrounds: Vec<Background>,
    pub musics: Vec<Music>,
    pub castles: Vec<Castle>,
    pub maps: Vec<StageMap>,
    pub unread: usize,
}

fn release(version: &str) -> u64 {
    version
        .split(|glyph: char| !glyph.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .fold(0, |held, part| held.saturating_mul(100).saturating_add(part.parse().unwrap_or(0)))
}

fn slots(holder: Option<&Value>) -> &[Value] {
    holder.and_then(|held| held.get(DATA)).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn read<T: DeserializeOwned>(slot: &Value, unread: &mut usize) -> Option<T> {
    let read = slot.get(VALUE).and_then(|value| T::deserialize(value).ok());

    if read.is_none() {
        *unread += 1;
    }

    read
}

fn listed<T: DeserializeOwned>(root: &Value, section: &str, unread: &mut usize) -> Vec<T> {
    slots(root.get(section)).iter().filter_map(|slot| read(slot, unread)).collect()
}

fn maps(root: &Value, unread: &mut usize) -> Vec<StageMap> {
    slots(root.get(CAMPAIGN).and_then(|held| held.get(MAPS)))
        .iter()
        .filter_map(|slot| {
            let mut map: StageMap = read(slot, unread)?;

            map.stages = slots(slot.get(VALUE).and_then(|held| held.get(STAGES))).iter().filter_map(|stage| read(stage, unread)).collect();

            Some(map)
        })
        .collect()
}

impl Manifest {
    pub fn renumbers_effects(&self) -> bool {
        self.version.as_deref().is_some_and(|version| release(version) < release(EFFECTS_RENUMBERED))
    }

    pub fn parse(bytes: impl AsRef<[u8]>) -> Result<Self, Error> {
        Self::parse_inner(bytes.as_ref())
    }

    fn parse_inner(bytes: &[u8]) -> Result<Self, Error> {
        let root: Value = serde_json::from_slice(bytes).map_err(|_| Error::InvalidJson)?;
        let mut unread = 0;

        Ok(Self {
            id: root.get(DESCRIPTION).and_then(|held| held.get(PACK_ID)).and_then(Value::as_str).map(str::to_owned),
            version: root.get(DESCRIPTION).and_then(|held| held.get(RELEASE)).and_then(Value::as_str).map(str::to_owned),
            enemies: listed(&root, "enemies", &mut unread),
            units: listed(&root, "units", &mut unread),
            souls: listed(&root, "souls", &mut unread),
            backgrounds: listed(&root, "bgs", &mut unread),
            musics: listed(&root, "musics", &mut unread),
            castles: listed(&root, "castles", &mut unread),
            maps: maps(&root, &mut unread),
            unread,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACK: &str = r#"{
        "desc": {"id": "abc", "author": "someone", "BCU_VERSION": "0.7.12.2"},
        "enemies": {"data": [
            {"ind": 0, "val": {
                "anim": {"pack": "abc", "id": "dog", "base": "animations"},
                "id": {"cls": "common.util.unit.Enemy", "pack": "abc", "id": 0},
                "names": {"dat": [{"key": "EN", "val": ""}, {"key": "JP", "val": "Dog"}]},
                "de": {
                    "hp": 900, "hb": 3, "speed": 10, "range": 140, "abi": 32, "width": 320, "loop": -1, "will": 0,
                    "death": {"cls": "common.util.pack.Soul", "pack": "000000", "id": 2},
                    "traits": [{"cls": "common.util.unit.Trait", "pack": "000000", "id": 0}],
                    "rev": null, "rep": {"proc": {"KB": {"prob": 30, "time": 0, "dis": 0}}},
                    "atks": {"pool": [{"str": "a", "atk": 50, "pre": 8, "range": false, "proc": {}}, {"atk": 70, "pre": 4}], "data": [0, 1, 0]},
                    "tba": 20, "base": 0, "touch": 1, "common": true, "kbBounce": true, "bossBounce": true,
                    "star": 1, "drop": 25, "limit": 0.0,
                    "_class": "common.battle.data.CustomEnemy"
                }
            }},
            {"ind": 1, "val": "not an enemy"}
        ]},
        "units": {"data": [{"ind": 0, "val": {"id": {"pack": "abc", "id": 0}, "rarity": 2, "max": 50, "maxp": 0,
            "forms": [{"fid": 0, "anim": {"pack": "abc", "id": "cat", "base": "animations"}, "du": {"hp": 100, "price": 75, "resp": 60, "back": 0, "front": 9,
                "pcoin": {"trait": [{"cls": "common.util.unit.Trait", "pack": "000000", "id": 6}], "traitActivator": [0], "info": [[8, 10, 3, 30, 0, 0, 0, 0, 0, 0, 73, 13, 304, 0]]}}}]}}]},
        "bgs": {"data": [{"ind": 0, "val": {"id": {"id": 0}, "cs": [[1,2,3],[4,5,6],[7,8,9],[10,11,12]], "effect": -1, "overlayAlpha": 0, "overlay": null, "top": true}}]},
        "musics": {"data": [{"ind": 3, "val": {"id": {"id": 3}, "loop": 1500}}]},
        "mc": {"si": [], "maps": {"order": [0], "data": [{"ind": 0, "val": {
            "id": {"pack": "abc", "id": 0}, "names": {"dat": [{"key": "en", "val": "World"}]}, "price": 1, "cast": -1, "stars": [100, 150],
            "list": {"data": [
                {"ind": 0, "val": {
                    "id": {"pack": "abc/0", "id": 0}, "names": {"dat": [{"key": "en", "val": "Day 1"}]},
                    "len": 4200, "health": 60000, "max": 8, "minSpawn": 1, "maxSpawn": 60, "bossGuard": true,
                    "castle": null, "bg": {"pack": "000000", "id": 39}, "mus0": {"pack": "abc", "id": 3}, "mus1": null,
                    "data": {"datas": [{"enemy": {"cls": "common.util.unit.Enemy", "pack": "abc", "id": 0}, "number": 5, "multiple": 200, "spawn_0": -60, "respawn_0": 50, "respawn_1": 100, "castle_0": 100, "layer_0": 5, "layer_1": 6, "mult_atk": 200}], "sdef": 0}
                }},
                {"ind": 1, "val": 7}
            ]}
        }}]}}
    }"#;

    // Every list in pack.json is a run of numbered slots, and a slot this reader cannot take
    // is counted instead of costing the whole file.
    #[test]
    fn a_pack_is_read_list_by_list() {
        let found = Manifest::parse(PACK).expect("json");

        assert_eq!(found.unread, 2);
        assert_eq!(found.id.as_deref(), Some("abc"));
        assert!(found.renumbers_effects());

        let map = &found.maps[0];
        let stage = &map.stages[0];

        assert_eq!((map.names.first(), map.stars.as_slice(), map.stages.len()), (Some("World"), [100, 150].as_slice(), 1));
        assert_eq!((stage.names.first(), stage.len, stage.health, stage.max_spawn, stage.boss_guard), (Some("Day 1"), 4200, 60000, 60, true));
        assert_eq!(stage.bg.as_ref().map(|bg| (bg.vanilla(), bg.id)), Some((true, 39)));
        assert_eq!(stage.data.datas[0].spawn_0, -60);
        assert_eq!(stage.data.datas[0].enemy.as_ref().map(|enemy| enemy.pack.as_str()), Some("abc"));
        assert_eq!(found.enemies.len(), 1);

        let enemy = &found.enemies[0];

        assert_eq!(enemy.names.first(), Some("Dog"));
        assert_eq!(enemy.names.localized().collect::<Vec<(&str, &str)>>(), [("JP", "Dog")]);
        assert_eq!(enemy.anim.as_ref().map(|anim| anim.id.as_str()), Some("dog"));
        assert_eq!((enemy.de.entity.hp, enemy.de.star, enemy.de.drop), (900, 1, 25));
        assert_eq!(enemy.de.entity.death.as_ref().map(|death| (death.vanilla(), death.id)), Some((true, 2)));
        assert_eq!(enemy.de.entity.rep.as_ref().map(|rep| rep.proc.value("KB", "prob")), Some(30));

        let hits: Vec<(i32, i32, bool)> = enemy.de.entity.atks.listed().iter().map(|hit| (hit.atk, hit.pre, hit.range)).collect();

        assert_eq!(hits, [(50, 8, false), (70, 4, true), (50, 8, false)]);

        assert_eq!(found.units[0].forms[0].du.price, 75);

        let talents = found.units[0].forms[0].du.pcoin.as_ref().expect("talents");

        assert_eq!((talents.traits[0].id, talents.info[0][0], talents.info[0][12]), (6, 8, 304));
        assert_eq!(found.backgrounds[0].cs[3], [10, 11, 12]);
        assert_eq!(found.musics[0].loop_point, 1500);
        assert!(found.castles.is_empty() && found.souls.is_empty());
    }

    // BCU 0.7.17.1 started saving a background's effect as the effect file's own number.
    #[test]
    fn only_packs_older_than_the_renumbering_count_effects_by_position() {
        let made = |version: &str| Manifest { version: Some(version.to_owned()), ..Manifest::default() };

        assert!(made("0.7.17.0").renumbers_effects());
        assert!(!made("0.7.17.1").renumbers_effects());
        assert!(!made("0.7.19.1").renumbers_effects());
        assert!(!made("0.8.0.0").renumbers_effects());
        assert!(!Manifest::default().renumbers_effects());
    }

    #[test]
    fn a_file_that_is_not_json_is_refused() {
        assert_eq!(Manifest::parse("pack"), Err(Error::InvalidJson));
    }
}
