pub(crate) mod wiki;

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use codex::chapter::Category;
use codex::combat::{Faction, get_talent};
use codex::files::{Localizable, Param};
use reqwest::blocking::Client;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tracing::{debug, error, info, warn};

use foundry::Vault;
use foundry::common::system::architecture;
use foundry::common::context::GlobalContext;
use foundry::common::files::formats::{self, SpriteSheet};
use foundry::common::game;
use foundry::domains::cat::game::stats::seeded_level;
use foundry::domains::cat::level;
use foundry::domains::cat::scanner::{self as cat_scanner, CatEntry};
use foundry::domains::enemy::scanner::{self as enemy_scanner, EnemyEntry};
use foundry::domains::stage::peaks::Peaks;
use foundry::domains::stage::scanner::{self as stage_scanner, StageBundle};
use foundry::domains::stage::{self as stage_domain, GlobalMapId, GlobalStageId, Map, Stage, StageRegistry, navigate};
use foundry::domains::settings::{Settings, Stamp, lang, source};
use foundry::systems::combat::{Bodies, NameBook};
use foundry::systems::treasure::Bonus;

use crate::people::prefs::{ENGLISH, Prefs};
use crate::request::fuzzy::{self, Query};
use crate::store::update::Versions;

use wiki::Wiki;

const ICONS: &str = "img015";
const COINS: &str = "img022";
const GRAFT_MARK: char = 'i';
const STATUS: &str = "state/status.json";
const AGENT: &str = concat!("Hagane/", env!("CARGO_PKG_VERSION"));
const STATUS_TIMEOUT: Duration = Duration::from_secs(15);
const STATUS_PAUSE: Duration = Duration::from_secs(15);
const STATUS_TRIES: u32 = 4;

pub(crate) struct Catalog {
    pub(crate) stamp: Stamp,
    pub(crate) arrivals: Option<Arrivals>,
    wiki: Arc<Wiki>,
    books: Mutex<HashMap<String, Arc<Library>>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Arrivals {
    pub(crate) cats: usize,
    pub(crate) enemies: usize,
    pub(crate) stages: usize,
}

impl Catalog {
    pub(crate) fn new(stamp: Stamp, wiki: Arc<Wiki>) -> Self {
        Self { stamp, arrivals: None, wiki, books: Mutex::new(HashMap::new()) }
    }

    pub(crate) fn book(&self, language: &str) -> Arc<Library> {
        let language = if lang::choices().any(|(code, _)| code == language) { language } else { ENGLISH };
        let mut books = self.books.lock().unwrap_or_else(PoisonError::into_inner);

        Arc::clone(books.entry(language.to_owned()).or_insert_with(|| Arc::new(load(language, Arc::clone(&self.wiki)))))
    }
}

pub(crate) struct Library {
    pub(crate) language: String,
    pub(crate) vault: Arc<Vault>,
    pub(crate) settings: Settings,
    pub(crate) cats: Vec<CatEntry>,
    pub(crate) enemies: Vec<EnemyEntry>,
    pub(crate) foes: HashMap<u32, EnemyEntry>,
    pub(crate) stages: StageBundle,
    hosts: HashMap<GlobalStageId, GlobalStageId>,
    filibusters: HashMap<GlobalMapId, GlobalStageId>,
    hidden: HashSet<GlobalStageId>,
    concealed: HashSet<GlobalMapId>,
    pub(crate) sheets: Vec<SpriteSheet>,
    pub(crate) icons: [u8; 32],
    pub(crate) coins: Vec<SpriteSheet>,
    pub(crate) coin_mark: [u8; 32],
    param: Param,
    localizable: Localizable,
    names: NameBook,
    treasure: Bonus,
    pub(crate) bodies: Bodies,
    pub(crate) peaks: Peaks,
    wiki: Arc<Wiki>,
}

fn best<const HELD: usize>(query: &Query, closeness: u32, held: [Option<&str>; HELD]) -> Option<u32> {
    held.into_iter().flatten().filter_map(|name| query.score_within(name, closeness)).max()
}

fn named<const HELD: usize>(wanted: &str, held: [Option<&str>; HELD]) -> bool {
    held.into_iter().flatten().any(|name| fuzzy::normalized(name) == wanted)
}

impl Library {
    pub(crate) fn context(&self) -> GlobalContext<'_> {
        GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.treasure, names: &self.names, bodies: self.bodies }
    }

    pub(crate) fn level_for(&self, cat: &CatEntry, form: usize, talents: Option<&HashMap<u8, u8>>) -> String {
        let (total, input) = seeded_level(cat, &self.settings);
        let groups = cat.talent_data.iter().flat_map(|data| data.groups.iter().enumerate());
        let learned = groups.filter(|(index, _)| talents.is_some_and(|levels| u8::try_from(*index).ok().and_then(|index| levels.get(&index)).is_some_and(|level| *level > 0)));
        let needed = learned.map(|(_, group)| group.unlock_level()).fold(cat.unitbuy.form_level(form), u32::max);

        if i64::from(needed) > i64::from(total) { level::capped(&needed.to_string(), cat.unitbuy.level_caps()) } else { input }
    }

    pub(crate) fn cat(&self, id: u32) -> Option<&CatEntry> {
        self.cats.iter().find(|cat| cat.id == id)
    }

    fn listed(&self) -> impl Iterator<Item = &GlobalStageId> {
        self.stages.registry.stages.keys().filter(|id| !self.hidden.contains(*id) && !navigate::is_invasion(&self.stages.registry, id))
    }

    pub(crate) fn arrivals(&self, older: &Library) -> Arrivals {
        let cats: HashSet<u32> = older.cats.iter().map(|cat| cat.id).collect();
        let enemies: HashSet<u32> = older.enemies.iter().map(|enemy| enemy.id).collect();
        let stages: HashSet<&GlobalStageId> = older.listed().collect();

        Arrivals {
            cats: self.cats.iter().filter(|cat| !cats.contains(&cat.id)).count(),
            enemies: self.enemies.iter().filter(|enemy| !enemies.contains(&enemy.id)).count(),
            stages: self.listed().filter(|id| !stages.contains(id)).count(),
        }
    }

    pub(crate) fn enemy(&self, id: u32) -> Option<&EnemyEntry> {
        self.enemies.iter().find(|enemy| enemy.id == id)
    }

    fn scored_cats(&self, query: &Query, closeness: u32) -> Vec<(&CatEntry, usize, u32)> {
        let wiki = self.wiki.names();

        self.cats
            .iter()
            .flat_map(|cat| cat.names.iter().enumerate().filter(|(form, _)| cat.forms[*form]).map(move |(form, held)| (cat, form, held.as_deref())))
            .filter_map(|(cat, form, held)| Some((cat, form, best(query, closeness, [held, wiki.cat(cat.id, form)])?)))
            .collect()
    }

    pub(crate) fn search_cats(&self, name: &str, closeness: u32) -> Vec<(&CatEntry, usize, u32)> {
        let mut scored = self.scored_cats(&Query::new(name), closeness);

        scored.sort_by_key(|(cat, form, score)| (Reverse(*score), cat.id, *form));
        scored
    }

    pub(crate) fn search_enemies(&self, name: &str, closeness: u32) -> Vec<(&EnemyEntry, u32)> {
        let query = Query::new(name);
        let wiki = self.wiki.names();
        let mut scored: Vec<(&EnemyEntry, u32)> = self.enemies.iter().filter_map(|enemy| Some((enemy, best(&query, closeness, [Some(enemy.name.as_str()), wiki.enemy(enemy.id)])?))).collect();

        scored.sort_by_key(|(enemy, score)| (Reverse(*score), enemy.id));
        scored
    }

    pub(crate) fn search_tracks(&self, name: &str, closeness: u32) -> Vec<(u32, String, u32)> {
        let query = Query::new(name);
        let wiki = self.wiki.names();
        let closest = |held: &[String]| held.iter().rev().filter_map(|known| Some((query.score_within(known, closeness)?, known.clone()))).max_by_key(|(score, _)| *score);
        let mut scored: Vec<(u32, String, u32)> = wiki.tracks().filter_map(|(id, held)| closest(held).map(|(score, known)| (id, known, score))).collect();

        scored.sort_by_key(|(id, _, score)| (Reverse(*score), *id));
        scored
    }

    pub(crate) fn track_names(&self, id: u32) -> Vec<String> {
        self.wiki.names().track(id).to_vec()
    }

    pub(crate) fn find_cat(&self, name: &str, prefs: &Prefs) -> Option<(&CatEntry, usize)> {
        let query = Query::new(name);

        if query.is_empty() {
            return None;
        }

        let scored = self.scored_cats(&query, fuzzy::CLOSENESS);
        let best = scored.iter().map(|(_, _, score)| *score).max()?;
        let (cat, _, _) = scored.iter().filter(|(_, _, score)| *score == best).min_by_key(|(cat, form, _)| (cat.id, *form))?;

        let wanted = fuzzy::normalized(name);
        let wiki = self.wiki.names();
        let exact: Vec<usize> = cat.names.iter().enumerate().filter(|(form, held)| cat.forms[*form] && named(&wanted, [held.as_deref(), wiki.cat(cat.id, *form)])).map(|(form, _)| form).collect();

        if let Some(only) = exact.first().filter(|_| exact.len() == 1) {
            return Some((cat, prefs.form_for(*only, &cat.forms)));
        }

        let counts = |score: u32| fuzzy::strong(score) || !fuzzy::strong(best);
        let mut forms = [false; 4];

        for (held, form, score) in &scored {
            if held.id == cat.id && counts(*score) {
                forms[*form] = true;
            }
        }

        Some((cat, prefs.form_for(prefs.form_from(&forms), &cat.forms)))
    }

    pub(crate) fn names_cat(&self, name: &str) -> bool {
        let wanted = fuzzy::normalized(name);
        let wiki = self.wiki.names();

        self.cats.iter().any(|cat| cat.names.iter().enumerate().any(|(form, held)| named(&wanted, [held.as_deref(), wiki.cat(cat.id, form)])))
    }

    pub(crate) fn names_enemy(&self, name: &str) -> bool {
        self.enemy_named(name).is_some()
    }

    pub(crate) fn enemy_named(&self, name: &str) -> Option<&EnemyEntry> {
        let wanted = fuzzy::normalized(name);
        let wiki = self.wiki.names();

        self.enemies.iter().find(|enemy| named(&wanted, [Some(enemy.name.as_str()), wiki.enemy(enemy.id)]))
    }

    pub(crate) fn find_enemy(&self, name: &str) -> Option<&EnemyEntry> {
        let query = Query::new(name);
        let wiki = self.wiki.names();

        self.enemies.iter().filter_map(|enemy| Some((enemy, best(&query, fuzzy::CLOSENESS, [Some(enemy.name.as_str()), wiki.enemy(enemy.id)])?))).max_by_key(|(enemy, score)| (*score, Reverse(enemy.id))).map(|(enemy, _)| enemy)
    }

    fn staged<'a>(&'a self, id: &'a GlobalStageId, stage: &'a Stage) -> Staged<'a> {
        let host = self.hosts.get(id).and_then(|host| self.stages.registry.stages.get_key_value(host));

        Staged { id, stage, host, grafted: false }
    }

    fn grafts<'a>(&'a self, id: &'a GlobalStageId, stage: &'a Stage) -> Option<Staged<'a>> {
        let (graft, held) = self.stages.registry.stages.get_key_value(self.filibusters.get(&GlobalMapId { category: id.category.clone(), map: id.map })?)?;

        Some(Staged { id: graft, stage: held, host: Some((id, stage)), grafted: true })
    }

    pub(crate) fn search_stages(&self, name: &str, closeness: u32) -> Vec<(Staged<'_>, u32)> {
        let query = Query::new(name);
        let mut scored: Vec<(Staged<'_>, u32, String)> = Vec::new();

        for (id, stage) in self.stages.registry.stages.iter().filter(|(id, _)| !self.hidden.contains(*id) && !navigate::is_invasion(&self.stages.registry, id)) {
            let Some(score) = query.score_within(&stage.name, closeness) else { continue };

            for found in std::iter::once(self.staged(id, stage)).chain(self.grafts(id, stage)) {
                let code = found.code();

                scored.push((found, score, code));
            }
        }

        scored.sort_by(|one, other| other.1.cmp(&one.1).then_with(|| one.2.cmp(&other.2)));
        scored.into_iter().map(|(found, score, _)| (found, score)).collect()
    }

    pub(crate) fn stage(&self, code: &str) -> Option<Staged<'_>> {
        let grafted = code.strip_suffix(['i', 'I']);
        let (id, stage) = self.stages.registry.stages.iter().find(|(id, _)| stage_code(id).eq_ignore_ascii_case(grafted.unwrap_or(code)))?;

        match grafted {
            Some(_) => self.grafts(id, stage),
            None => (!navigate::is_invasion(&self.stages.registry, id)).then(|| self.staged(id, stage)),
        }
    }

    pub(crate) fn stage_map(&self, stage: &Stage) -> Option<&Map> {
        self.stages.registry.maps.get(&GlobalMapId { category: stage.category.clone(), map: stage.map_id })
    }

    fn area<'a>(&'a self, id: &'a GlobalMapId, map: &'a Map) -> Area<'a> {
        let registry = &self.stages.registry;
        let host = registry.stages.keys().filter(|stage| stage.category == id.category && stage.map == id.map).find_map(|stage| self.hosts.get(stage)).and_then(|host| registry.maps.get_key_value(&GlobalMapId { category: host.category.clone(), map: host.map }));

        Area { id, map, host, grafted: false }
    }

    pub(crate) fn stage_area(&self, found: &Staged<'_>) -> Option<Area<'_>> {
        let (id, map) = self.stages.registry.maps.get_key_value(&GlobalMapId { category: found.id.category.clone(), map: found.id.map })?;

        Some(if found.grafted { Area { id, map, host: None, grafted: true } } else { self.area(id, map) })
    }

    pub(crate) fn areas(&self) -> impl Iterator<Item = Area<'_>> {
        let registry = &self.stages.registry;
        let grafted = self.filibusters.keys().filter_map(|id| registry.maps.get_key_value(id)).map(|(id, map)| Area { id, map, host: None, grafted: true });

        registry.maps.iter().map(|(id, map)| self.area(id, map)).chain(grafted)
    }

    pub(crate) fn search_maps(&self, name: &str, closeness: u32) -> Vec<(Area<'_>, u32)> {
        let query = Query::new(name);
        let mut scored: Vec<(Area<'_>, u32, String)> = self
            .areas()
            .filter(|area| !self.concealed.contains(area.id))
            .filter_map(|area| {
                let score = [Some(area.name()), area.host.map(|_| area.map.name.as_str())].into_iter().flatten().filter_map(|held| query.score_within(held, closeness)).max()?;
                let code = area.code();

                Some((area, score, code))
            })
            .collect();

        scored.sort_by(|one, other| other.1.cmp(&one.1).then_with(|| one.2.cmp(&other.2)));
        scored.into_iter().map(|(area, score, _)| (area, score)).collect()
    }

    pub(crate) fn map(&self, code: &str) -> Option<Area<'_>> {
        let grafted = code.strip_suffix(['i', 'I']);
        let (id, map) = self.stages.registry.maps.iter().find(|(id, _)| map_code(id).eq_ignore_ascii_case(grafted.unwrap_or(code)))?;

        match grafted {
            Some(_) => self.filibusters.contains_key(id).then_some(Area { id, map, host: None, grafted: true }),
            None => Some(self.area(id, map)),
        }
    }

    pub(crate) fn map_stages(&self, area: &Area<'_>) -> Vec<Staged<'_>> {
        let registry = &self.stages.registry;
        let mut held: Vec<(&GlobalStageId, &Stage)> = registry.stages.iter().filter(|(id, _)| id.category == area.id.category && id.map == area.id.map && !self.hidden.contains(*id) && !navigate::is_invasion(registry, id)).collect();

        held.sort_by_key(|(id, _)| id.stage);

        match area.grafted {
            true => held.into_iter().filter_map(|(id, stage)| self.grafts(id, stage)).collect(),
            false => held.into_iter().map(|(id, stage)| self.staged(id, stage)).collect(),
        }
    }

    pub(crate) fn names_map(&self, name: &str) -> bool {
        let wanted = fuzzy::normalized(name);

        self.areas().filter(|area| !self.concealed.contains(area.id)).any(|area| fuzzy::normalized(area.name()) == wanted)
    }

    pub(crate) fn names_stage(&self, name: &str) -> bool {
        let wanted = fuzzy::normalized(name);

        self.stages.registry.stages.iter().filter(|(id, _)| !self.hidden.contains(*id)).any(|(_, stage)| fuzzy::normalized(&stage.name) == wanted)
    }

    pub(crate) fn talent_name(&self, ability: u8) -> String {
        self.names.talent(ability).map(str::to_owned).unwrap_or_else(|| get_talent(ability).map_or_else(|| format!("Talent {ability}"), |def| self.names.ability(def.identity, Faction::Cat).to_owned()))
    }
}

fn variety(category: &Category, invasion: bool) -> Option<&'static str> {
    match (category, invasion) {
        (Category::ZombieOutbreaks, true) => Some("Outbreak Invasion"),
        (Category::ZombieOutbreaks, false) => Some("Outbreak"),
        (Category::CataminStages, true) => Some("Catamin Invasion"),
        (Category::CataminStages, false) => Some("Catamin"),
        (_, true) => Some("Invasion"),
        (_, false) => None,
    }
}

pub(crate) struct Area<'a> {
    pub(crate) id: &'a GlobalMapId,
    pub(crate) map: &'a Map,
    pub(crate) host: Option<(&'a GlobalMapId, &'a Map)>,
    pub(crate) grafted: bool,
}

impl Area<'_> {
    pub(crate) fn code(&self) -> String {
        if self.grafted { format!("{}{GRAFT_MARK}", map_code(self.id)) } else { map_code(self.id) }
    }

    pub(crate) fn name(&self) -> &str {
        self.host.map_or(self.map.name.as_str(), |(_, host)| host.name.as_str())
    }

    pub(crate) fn category(&self) -> &Category {
        self.host.map_or(&self.id.category, |(host, _)| &host.category)
    }

    pub(crate) fn invasion(&self) -> bool {
        self.grafted || self.host.is_some()
    }

    pub(crate) fn kind(&self) -> Option<&'static str> {
        variety(&self.id.category, self.invasion())
    }
}

pub(crate) struct Staged<'a> {
    pub(crate) id: &'a GlobalStageId,
    pub(crate) stage: &'a Stage,
    pub(crate) host: Option<(&'a GlobalStageId, &'a Stage)>,
    pub(crate) grafted: bool,
}

impl Staged<'_> {
    pub(crate) fn code(&self) -> String {
        match (self.grafted, self.host) {
            (true, Some((host, _))) => format!("{}{GRAFT_MARK}", stage_code(host)),
            _ => stage_code(self.id),
        }
    }

    pub(crate) fn name(&self) -> &str {
        match (self.grafted, self.host) {
            (true, Some((_, host))) => &host.name,
            _ => &self.stage.name,
        }
    }

    pub(crate) fn kind(&self) -> Option<&'static str> {
        variety(&self.id.category, self.host.is_some())
    }
}

fn invasions(registry: &StageRegistry) -> (HashMap<GlobalStageId, GlobalStageId>, HashMap<GlobalMapId, GlobalStageId>) {
    let mut hosts = HashMap::new();
    let mut filibusters = HashMap::new();

    for id in registry.stages.keys() {
        if navigate::is_invasion(registry, id) {
            filibusters.insert(GlobalMapId { category: id.category.clone(), map: id.map }, id.clone());
            continue;
        }

        let Some(target) = navigate::invaded_stage(registry, id) else { continue };
        let host = registry.addresses.iter().find(|(_, address)| address.global == Some(target.map_id)).map(|(map, _)| GlobalStageId { category: map.category.clone(), map: map.map, stage: target.stage });

        if let Some(host) = host.filter(|host| registry.stages.contains_key(host)) {
            hosts.insert(id.clone(), host);
        }
    }

    (hosts, filibusters)
}

pub(crate) fn map_code(id: &GlobalMapId) -> String {
    format!("{}{:03}", id.category.map_prefix(), id.map)
}

pub(crate) fn stage_code(id: &GlobalStageId) -> String {
    format!("{}{:03}-{:02}", id.category.map_prefix(), id.map, id.stage)
}

pub(crate) enum Remote {
    Current,
    Changed(String),
}

pub(crate) fn check(link: &str, held: Option<&Stamp>) -> Result<Remote, String> {
    let remote = source::probe(link, held).map_err(|err| err.to_string())?;
    let present = architecture::game_present();

    if remote.size == 0 && present && held.is_some_and(|held| held.id == remote.id) {
        return Ok(Remote::Current);
    }

    Ok(Remote::Changed(remote.id))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Held {
    version: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Status {
    manifest: String,
    regions: BTreeMap<String, Held>,
}

fn status(client: &Client, link: &str) -> Result<Status, String> {
    let told = |err: reqwest::Error| err.without_url().to_string();
    let bytes = client.get(format!("{}/{STATUS}", link.trim_end_matches('/'))).send().and_then(|response| response.error_for_status()).and_then(|response| response.bytes()).map_err(told)?;

    serde_json::from_slice(&bytes).map_err(|err| err.to_string())
}

pub(crate) fn versions(link: &str, payload: &str) -> Option<Versions> {
    let client = Client::builder().user_agent(AGENT).timeout(STATUS_TIMEOUT).build().inspect_err(|err| warn!("The game versions cannot be asked for: {}", err)).ok()?;

    for attempt in 0..STATUS_TRIES {
        if attempt > 0 {
            thread::sleep(STATUS_PAUSE);
        }

        match status(&client, link) {
            Ok(held) if held.manifest == payload => return Some(held.regions.into_iter().map(|(code, held)| (code, held.version)).collect()),
            Ok(held) => debug!(payload, stated = held.manifest, "The game versions on the source are for another payload"),
            Err(reason) => debug!("The game versions could not be read: {}", reason),
        }
    }

    warn!(payload, "The source never stated the game versions of this payload, so the update record treats it as a patch");
    None
}

pub(crate) fn download(link: &str) -> Result<Stamp, String> {
    let started = Instant::now();
    let abort = AtomicBool::new(false);
    let stamp = source::install(link, None, |_| {}, &abort).map_err(|failure| failure.error.to_string())?;

    info!(payload = stamp.id, seconds = started.elapsed().as_secs(), "Game data is up to date");

    Ok(stamp)
}

fn load(language: &str, wiki: Arc<Wiki>) -> Library {
    let started = Instant::now();
    let mut settings = Settings::default();

    settings.general.language_priority = lang::led_by(language);
    settings.stages.show_invalid_stages = true;

    let config = settings.scanner_config(None);
    let vault = Vault::with_priority(&config.language_priority);

    match vault.vfs.create(Path::new(architecture::GAME)) {
        Ok(conflicts) => {
            for conflict in &conflicts {
                warn!(key = %conflict.key, "Duplicate file name in the game data, every copy left out: {:?}", conflict.paths);
            }
        }
        Err(err) => error!("The game data could not be indexed: {}", err),
    }

    let vault = Arc::new(vault);
    let cats = cat_scanner::load(config.clone(), Arc::clone(&vault), |_, _| {}).data;
    let enemies = enemy_scanner::load(config.clone(), Arc::clone(&vault), |_, _| {}).data;
    let stages = stage_scanner::load(config, Arc::clone(&vault), |_, _| {}).data;
    let foes = enemies.iter().map(|enemy| (enemy.id, enemy.clone())).collect();
    let (hosts, filibusters) = invasions(&stages.registry);
    let hidden = stage_domain::hidden(&vault.vfs, &stages.registry);
    let concealed = stages.registry.maps.iter().filter(|(id, map)| map.stages.iter().all(|stage| hidden.contains(&GlobalStageId { category: id.category.clone(), map: id.map, stage: *stage }))).map(|(id, _)| id.clone()).collect();
    let param = game::param(&vault.vfs).unwrap_or_default();
    let localizable = game::localizable(&vault.vfs);
    let names = if vault.vds.names.english(&vault.vfs) { vault.vds.names.plain(&vault.vfs) } else { vault.vds.names.book(&vault.vfs, &localizable) };
    let catalog = vault.vds.treasures.catalog(&vault.vfs);
    let treasure = Bonus::resolve(&catalog, &settings.general.treasures);
    let sheets = formats::sheets(&vault.vfs, ICONS);
    let icons = drawn_from(&sheets);
    let coins = formats::sheets(&vault.vfs, COINS);
    let coin_mark = drawn_from(&coins);
    let peaks = Peaks::survey(&stages.registry);
    let bodies = Bodies::over(cats.iter().flat_map(|cat| cat.stats.iter().flatten()), enemies.iter().map(|enemy| &enemy.stats));

    info!(language, cats = cats.len(), enemies = enemies.len(), stages = stages.registry.stages.len(), hidden = hidden.len(), ms = started.elapsed().as_millis(), "Game data loaded");

    Library { language: language.to_owned(), vault, settings, cats, enemies, foes, stages, hosts, filibusters, hidden, concealed, sheets, icons, coins, coin_mark, param, localizable, names, treasure, bodies, peaks, wiki }
}

fn drawn_from(sheets: &[SpriteSheet]) -> [u8; 32] {
    let mut hasher = Sha256::new();

    for sheet in sheets {
        let mut cuts: Vec<_> = sheet.cuts_map.iter().collect();

        cuts.sort_by_key(|(id, _)| **id);
        hasher.update(sheet.sheet_name.as_bytes());
        hasher.update(format!("{cuts:?}").as_bytes());

        if let Some(image) = sheet.image_data.as_deref() {
            hasher.update(image.width().to_le_bytes());
            hasher.update(image.height().to_le_bytes());
            hasher.update(image.as_raw());
        }
    }

    hasher.finalize().into()
}
