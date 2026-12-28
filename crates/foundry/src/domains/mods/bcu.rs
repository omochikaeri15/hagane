mod assets;
mod cells;
mod icons;
mod names;
mod rigs;
mod stages;
mod stats;
mod talents;

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use codex::bcu::cryptology;
use codex::bcu::layout::{Base, Layout, Numbered, Rig};
use codex::bcu::manifest::{Form, Identifier, Location, Manifest, Names, Unit};
use codex::chapter::Category;
use codex::files::sound;
use codex::graphics::tools::crash::{Encoding, Fault, Sited};
use serde::{Deserialize, Serialize};
use tracing::{debug, error, info, warn};

use crate::common::game::aim::{self, Aim, Roster};
#[cfg(feature = "mods")]
use crate::common::files::io::recase;
use crate::common::{system::architecture, game::ids::IdWidths};
use crate::domains::cat::files as cat_files;
use crate::domains::enemy::files as enemy_files;
use crate::domains::stage::files as stage_files;
use crate::domains::stage::{GlobalMapId, GlobalStageId, StageRegistry};
use crate::Vfs;

use super::lodge;
#[cfg(feature = "mods")]
use super::{assets_root, create, locate, CACHE};

const ANIMATIONS: &str = "animations";
const MAPPED: &str = "_mapped_";

const SOUL_STEM: &str = "battle_soul_";
const SOUL_PREFIXES: [&str; 2] = ["battle_soul_", "soul"];
const SOUL_PROBE: &str = "mamodel";
const BACKGROUND_STEM: &str = "bg";
const CASTLE_FAMILIES: [&str; 4] = ["rc", "ec", "wc", "sc"];
const MUSIC_PREFIXES: [&str; 1] = ["snd"];
const IMAGE_EXT: &str = "png";
const DIGITS: usize = 4;
pub const LEDGER: &str = "bcu.json";
const FRESH: char = '+';
const TALENTED_FORM: usize = 2;
const CASTLE_PACKS: [&str; 4] = ["000000", "000001", "000002", "000003"];
const STORY: [Category; 4] = [Category::EmpireOfCats, Category::IntoTheFuture, Category::CatsOfTheCosmos, Category::ZombieOutbreaks];

pub const WRONG_PASSWORD: &str = "Incorrect password";

pub struct Probe {
    bytes: Vec<u8>,
    checksum: [u8; 16],
}

impl fmt::Debug for Probe {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Probe").field("bytes", &self.bytes.len()).finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Enemy,
    Form,
    Rig,
    Soul,
    Background,
    Castle,
    Music,
    Stage,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Enemy => "Enemy",
            Self::Form => "Cat",
            Self::Rig => "Rig",
            Self::Soul => "Soul",
            Self::Background => "Background",
            Self::Castle => "Castle",
            Self::Music => "Music",
            Self::Stage => "Stage",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Enemy => "Enemy...",
            Self::Form => "Cat...",
            Self::Rig => "Unit...",
            Self::Soul => "Soul...",
            Self::Background => "Background...",
            Self::Castle => "Castle...",
            Self::Music => "Track...",
            Self::Stage => "Stage...",
        }
    }

    pub fn prompt(self) -> &'static str {
        match self {
            Self::Enemy => "Type an enemy like 002_e, 002-E or its name",
            Self::Form => "Type a cat like 000_f, 000-1 or its name",
            Self::Rig => "Type a unit like 000_f, 002-E or its name",
            Self::Soul => "Type the number of a soul the game has",
            Self::Background => "Type the number of a background the game has",
            Self::Castle => "Type a castle the game has, like rc005 or ec012",
            Self::Music => "Type the number of a track the game has",
            Self::Stage => "Type a stage like N000-00, N000+ for a new stage in that map, or N+ for a new map",
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Source {
    Enemy(usize),
    Form(usize, usize),
    Rig(usize),
    Soul(usize),
    Background(usize),
    Castle(usize),
    Music(usize),
    Stage(usize, usize),
}

#[derive(Debug, Clone)]
pub struct Item {
    pub kind: Kind,
    pub name: String,
    source: Source,
}

pub struct Pack {
    pub items: Vec<Item>,
    pub replays: usize,
    pub unread: usize,
    rigs: Vec<Rig>,
    souls: Vec<Rig>,
    backgrounds: Vec<Numbered>,
    castles: Vec<Numbered>,
    musics: Vec<Numbered>,
    manifest: Manifest,
}

impl fmt::Debug for Pack {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Pack").field("items", &self.items.len()).field("replays", &self.replays).finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    stem: String,
    file: String,
    id: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ground {
    code: String,
    name: String,
    file: String,
    table: Option<String>,
    titles: Option<String>,
    global: Option<u32>,
    map: u32,
    stage: u32,
}

impl Ground {
    pub fn fresh(id: &GlobalStageId, file: String, table: String, titles: String, global: u32) -> Self {
        let story = STORY.contains(&id.category);

        Self {
            code: id.code(),
            name: String::new(),
            file,
            table: Some(table),
            titles: (!story).then_some(titles),
            global: Some(global),
            map: id.map,
            stage: id.stage,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wish {
    pub category: Category,
    pub map: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seat {
    None,
    Unit(Aim),
    Slot(Slot),
    Stage(Ground),
    Fresh(Wish),
}

type Key = (String, i32);
type Placed = (String, i32, u32);

#[derive(Debug, Clone, Default)]
pub struct Ledger {
    enemies: HashMap<Key, u32>,
    backgrounds: HashMap<Key, u32>,
    castles: HashMap<Key, u32>,
    musics: HashMap<Key, u32>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    enemies: Vec<Placed>,
    backgrounds: Vec<Placed>,
    castles: Vec<Placed>,
    musics: Vec<Placed>,
}

fn flat(held: &HashMap<Key, u32>) -> Vec<Placed> {
    let mut placed: Vec<Placed> = held.iter().map(|((pack, id), seat)| (pack.clone(), *id, *seat)).collect();

    placed.sort();
    placed
}

fn keyed(placed: Vec<Placed>) -> HashMap<Key, u32> {
    placed.into_iter().map(|(pack, id, seat)| ((pack, id), seat)).collect()
}

impl Ledger {
    #[cfg(feature = "mods")]
    fn path(mod_name: &str) -> PathBuf {
        Path::new(architecture::MODS).join(mod_name).join(CACHE).join(LEDGER)
    }

    #[cfg(feature = "mods")]
    pub fn load(mod_name: &str) -> Self {
        Self::parsed(fs::read(Self::path(mod_name)).ok().as_deref())
    }

    pub fn body(&self) -> Option<Vec<u8>> {
        let saved = Saved { enemies: flat(&self.enemies), backgrounds: flat(&self.backgrounds), castles: flat(&self.castles), musics: flat(&self.musics) };

        serde_json::to_vec_pretty(&saved).inspect_err(|err| warn!("Failed to write down what a BCU import placed: {}", err)).ok()
    }

    pub fn parsed(bytes: Option<&[u8]>) -> Self {
        let saved: Saved = bytes.and_then(|bytes| serde_json::from_slice(bytes).ok()).unwrap_or_default();

        Self {
            enemies: keyed(saved.enemies),
            backgrounds: keyed(saved.backgrounds),
            castles: keyed(saved.castles),
            musics: keyed(saved.musics),
        }
    }

    #[cfg(feature = "mods")]
    fn save(&self, mod_name: &str) {
        let path = Self::path(mod_name);
        let saved = Saved {
            enemies: flat(&self.enemies),
            backgrounds: flat(&self.backgrounds),
            castles: flat(&self.castles),
            musics: flat(&self.musics),
        };

        let written = path
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| serde_json::to_vec_pretty(&saved).map_err(io::Error::other))
            .and_then(|body| fs::write(&path, body));

        if let Err(err) = written {
            warn!(path = %path.display(), "Failed to save what a BCU import placed, a later import will not find it: {}", err);
        }
    }

    fn placed(held: &HashMap<Key, u32>, named: &Identifier) -> Option<u32> {
        match named.vanilla() {
            true => u32::try_from(named.id).ok(),
            false => held.get(&(named.pack.clone(), named.id)).copied(),
        }
    }

    fn enemy(&self, named: &Identifier) -> Option<u32> {
        Self::placed(&self.enemies, named)
    }

    fn background(&self, named: &Identifier) -> Option<u32> {
        Self::placed(&self.backgrounds, named)
    }

    fn castle(&self, named: &Identifier) -> Option<u32> {
        match CASTLE_PACKS.contains(&named.pack.as_str()) {
            true => u32::try_from(named.id).ok(),
            false => self.castles.get(&(named.pack.clone(), named.id)).copied(),
        }
    }

    fn music(&self, named: &Identifier) -> Option<u32> {
        Self::placed(&self.musics, named)
    }

    pub fn count(&self) -> usize {
        self.enemies.len() + self.backgrounds.len() + self.castles.len() + self.musics.len()
    }
}

impl Seat {
    pub fn ready(&self) -> bool {
        !matches!(self, Self::None)
    }

    pub fn wish(&self) -> Option<&Wish> {
        match self {
            Self::Fresh(wish) => Some(wish),
            _ => None,
        }
    }

    pub fn caption(&self, widths: IdWidths) -> Option<String> {
        match self {
            Self::None => None,
            Self::Unit(aim) => Some(aim.caption("", widths)),
            Self::Slot(slot) => Some(format!("Replaces {}", slot.file)),
            Self::Stage(ground) => Some(match ground.name.trim() {
                "" => format!("Replaces {}", ground.code),
                name => format!("{name} ({})", ground.code),
            }),
            Self::Fresh(wish) => Some(match wish.map {
                Some(map) => format!("New stage in {}{map:03}", wish.category.map_prefix()),
                None => format!("New map in {}", wish.category.map_prefix()),
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub text: String,
    pub grave: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Converted {
    pub files: Vec<(String, Vec<u8>)>,
    pub notes: Vec<Note>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Landed {
    pub files: usize,
    pub notes: Vec<Note>,
}

fn encoding(found: Encoding) -> &'static str {
    match found {
        Encoding::Webp => "a WebP image",
        Encoding::Jpeg => "a JPEG image",
        Encoding::Gif => "a GIF image",
        Encoding::Bmp => "a bitmap image",
        _ => "not a PNG image",
    }
}

fn detail(sited: &Sited) -> String {
    match sited.fault {
        Fault::ScaleUnit => "Scale unit is 0 and the game divides by it".to_owned(),
        Fault::OpacityUnit => "Opacity unit is 0 and the game divides by it".to_owned(),
        Fault::PolynomialTie { first, second, frame } => {
            format!("Keyframes {first} and {second} share frame {frame} in a curved run and the game divides by the gap")
        }
        Fault::ForeignSheet { id } => format!("A part draws from sheet {id} which the unit doesnt load"),
        Fault::AttackLength => "The attack has no length and the game divides by it".to_owned(),
        Fault::EndlessAttack => "The attack loops forever on frame 0 and the game divides by its length".to_owned(),
        Fault::MissingAlignment { row } => format!("Offset row {row} is missing and the game reads a null pointer"),
        Fault::StrayAlignment { row, part } => format!("Offset row {row} names part {part} which the model doesnt hold"),
        Fault::ForeignImage { found } => format!("It is {} and the game only decodes PNG", encoding(found)),
        _ => "The game faults on this file".to_owned(),
    }
}

fn grave(notes: &mut Vec<Note>, heading: &str, faults: &[Sited]) {
    notes.extend(faults.iter().map(|sited| Note { text: format!("{heading}: {}", detail(sited)), grave: true }));
}

fn counted(count: usize, noun: &str) -> String {
    match count {
        1 => format!("1 {noun}"),
        _ => format!("{count} {noun}s"),
    }
}

fn shown(name: &str) -> String {
    name.strip_prefix(MAPPED).unwrap_or(name).to_owned()
}

fn plain(notes: &mut Vec<Note>, text: String) {
    notes.push(Note { text, grave: false });
}

fn numbered(typed: &str, prefixes: &[&str]) -> Option<(Option<usize>, u32)> {
    let lowered = typed.trim().to_ascii_lowercase();
    let prefixed = prefixes.iter().enumerate().find_map(|(at, prefix)| lowered.strip_prefix(prefix).map(|rest| (Some(at), rest)));
    let (prefix, rest) = prefixed.unwrap_or((None, lowered.as_str()));
    let digits = rest.trim_start_matches(['_', ' ']);

    if digits.is_empty() || digits.len() > DIGITS || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }

    digits.parse().ok().map(|id| (prefix, id))
}

fn coded(typed: &str) -> Option<GlobalStageId> {
    let typed = typed.trim();
    let split = typed.find(|held: char| held.is_ascii_digit())?;
    let (prefix, rest) = typed.split_at(split);
    let (map, stage) = rest.split_once('-')?;
    let numeric = |text: &str| !text.is_empty() && text.len() <= DIGITS && text.bytes().all(|byte| byte.is_ascii_digit());

    if !numeric(map) || !numeric(stage) {
        return None;
    }

    Some(GlobalStageId { category: Category::from_prefix(prefix.trim()), map: map.parse().ok()?, stage: stage.parse().ok()? })
}

fn wished(typed: &str) -> Option<Wish> {
    let body = typed.trim().strip_suffix(FRESH)?.trim_end();
    let split = body.find(|held: char| held.is_ascii_digit()).unwrap_or(body.len());
    let (prefix, map) = body.split_at(split);
    let category = Category::from_prefix(prefix.trim());

    if prefix.trim().is_empty() || matches!(category, Category::Unknown(_)) {
        return None;
    }

    match map.is_empty() {
        true => Some(Wish { category, map: None }),
        false => (map.len() <= DIGITS && map.bytes().all(|byte| byte.is_ascii_digit())).then(|| map.parse().ok()).flatten().map(|map| Wish { category, map: Some(map) }),
    }
}

fn held(vfs: &Vfs, stem: String, file: String, id: u32) -> Seat {
    match vfs.locate(&file) {
        Some(_) => Seat::Slot(Slot { stem, file, id }),
        None => Seat::None,
    }
}

pub struct Desk<'a> {
    vfs: &'a Vfs,
    mod_name: &'a str,
    own: Option<Vfs>,
    fresh: RefCell<HashMap<String, PathBuf>>,
    lazy: bool,
}

impl<'a> Desk<'a> {
    pub fn light(vfs: &'a Vfs, mod_name: &'a str) -> Self {
        Self { vfs, mod_name, own: None, fresh: RefCell::new(HashMap::new()), lazy: vfs.lazy(mod_name) }
    }

    fn seated(vfs: &'a Vfs, mod_name: &'a str) -> Result<Self, String> {
        match vfs.lazy(mod_name) {
            true => Ok(Self::light(vfs, mod_name)),
            false => Self::indexed(vfs, mod_name),
        }
    }

    #[cfg(not(feature = "mods"))]
    fn indexed(_vfs: &'a Vfs, mod_name: &'a str) -> Result<Self, String> {
        Err(format!("{mod_name} is not mounted"))
    }

    #[cfg(not(feature = "mods"))]
    fn loose(&self, _name: &str) -> Option<PathBuf> {
        None
    }

    #[cfg(feature = "mods")]
    fn loose(&self, name: &str) -> Option<PathBuf> {
        locate(&Path::new(architecture::MODS).join(self.mod_name), name)
    }

    fn filled(&self, path: &Path) -> bool {
        match self.lazy {
            true => self.vfs.read(path).is_ok_and(|held| !held.is_empty()),
            false => fs::metadata(path).is_ok_and(|held| held.len() > 0),
        }
    }

    #[cfg(feature = "mods")]
    fn indexed(vfs: &'a Vfs, mod_name: &'a str) -> Result<Self, String> {
        let own = Vfs::detached();

        own.create(Path::new(architecture::MODS).join(mod_name).as_path()).map_err(|err| {
            error!(mod_name, "Failed to index the mod before a BCU import: {}", err);
            err.to_string()
        })?;

        Ok(Self { vfs, mod_name, own: Some(own), fresh: RefCell::new(HashMap::new()), lazy: false })
    }

    fn held(&self, name: &str) -> Option<PathBuf> {
        if self.lazy {
            return self.vfs.rooted(self.mod_name, name);
        }

        if let Some(path) = self.fresh.borrow().get(name) {
            return Some(path.clone());
        }

        match &self.own {
            Some(own) => own.rooted(self.mod_name, name),
            None => self.loose(name),
        }
    }

    fn effects(&self) -> Vec<u32> {
        let mut found: BTreeSet<u32> = self.vfs.glob(assets::EFFECT_PREFIX).iter().filter_map(|name| assets::effect_id(name)).collect();

        if let Some(own) = &self.own {
            found.extend(own.glob(assets::EFFECT_PREFIX).iter().filter_map(|name| assets::effect_id(name)));
        }

        found.extend(self.fresh.borrow().keys().filter_map(|name| assets::effect_id(name)));
        found.into_iter().collect()
    }

    fn game_effects(&self) -> Vec<u32> {
        let mut found: Vec<u32> = self
            .vfs
            .glob(assets::EFFECT_PREFIX)
            .iter()
            .filter_map(|name| {
                let id = assets::effect_id(name)?;
                let path = self.vfs.rooted(architecture::GAME, name)?;

                self.filled(&path).then_some(id)
            })
            .collect();

        found.sort_unstable();
        found.dedup();
        found
    }

    fn table(&self, name: &str) -> Option<Vec<u8>> {
        let path = self.held(name).or_else(|| self.vfs.rooted(architecture::GAME, name))?;

        let read = match self.lazy {
            true => self.vfs.read(&path).map(|held| held.to_vec()),
            false => fs::read(&path),
        };

        read.inspect_err(|err| error!(path = %path.display(), "Failed to read a table to write BCU data into: {}", err)).ok()
    }

    fn write(&self, name: &str, body: &[u8]) -> io::Result<()> {
        if self.lazy {
            let placed = lodge(self.vfs, self.mod_name, name, body)?;

            return self.vfs.publish(self.mod_name, &placed).map_err(io::Error::other);
        }

        self.shelve(name, body)
    }

    #[cfg(not(feature = "mods"))]
    fn shelve(&self, name: &str, _body: &[u8]) -> io::Result<()> {
        Err(io::Error::new(io::ErrorKind::NotFound, format!("{} is not mounted, so {name} has nowhere to go", self.mod_name)))
    }

    #[cfg(feature = "mods")]
    fn shelve(&self, name: &str, body: &[u8]) -> io::Result<()> {
        if self.own.is_none() {
            return create(self.mod_name, name, body).map(|_| ());
        }

        let path = self.held(name).unwrap_or_else(|| {
            let path = assets_root(self.mod_name).join(name);

            recase(&path);
            path
        });

        fs::write(&path, body)?;
        self.fresh.borrow_mut().insert(name.to_owned(), path);

        Ok(())
    }
}

fn bumped(typed: &str, leading: bool) -> Option<String> {
    let digit = |held: &char| held.is_ascii_digit();
    let chars: Vec<char> = typed.chars().collect();

    let start = match leading {
        true => chars.iter().position(digit)?,
        false => {
            let last = chars.iter().rposition(digit)?;

            chars[..last].iter().rposition(|held| !held.is_ascii_digit()).map_or(0, |at| at + 1)
        }
    };

    let end = chars[start..].iter().position(|held| !held.is_ascii_digit()).map_or(chars.len(), |at| start + at);
    let run: String = chars[start..end].iter().collect();
    let next = run.parse::<u32>().ok()?.checked_add(1)?;
    let head: String = chars[..start].iter().collect();
    let tail: String = chars[end..].iter().collect();

    Some(format!("{head}{next:0width$}{tail}", width = run.len()))
}

pub fn advance(kind: Kind, typed: &str) -> Option<String> {
    let typed = typed.trim();

    if kind == Kind::Stage && wished(typed).is_some() {
        return Some(typed.to_owned());
    }

    bumped(typed, matches!(kind, Kind::Enemy | Kind::Form | Kind::Rig))
}

impl Probe {
    pub fn read(path: &Path) -> Result<Self, String> {
        let bytes = fs::read(path).map_err(|err| {
            error!(path = %path.display(), "Failed to read a BCU pack: {}", err);
            err.to_string()
        })?;

        let checksum = cryptology::extract_password_checksum(&bytes, false).map_err(|err| {
            warn!(path = %path.display(), "The file is not a BCU pack: {}", err);
            "This is not a BCU pack".to_string()
        })?;

        Ok(Self { bytes, checksum })
    }

    pub fn parse(bytes: Vec<u8>) -> Result<Self, String> {
        let checksum = cryptology::extract_password_checksum(&bytes, false).map_err(|err| {
            warn!("The uploaded file is not a BCU pack: {}", err);

            "This is not a BCU pack".to_string()
        })?;

        Ok(Self { bytes, checksum })
    }

    pub fn protected(&self) -> bool {
        cryptology::protected(&self.checksum)
    }

    pub fn unlocks(&self, password: &str) -> bool {
        cryptology::unlocks(password, &self.checksum)
    }

    pub fn open(&self, password: &str) -> Result<Pack, String> {
        if !self.unlocks(password) {
            return Err(WRONG_PASSWORD.to_string());
        }

        self.unsealed(&cryptology::derive_decryption_key(password))
    }

    fn unsealed(&self, key: &[u8; 16]) -> Result<Pack, String> {
        let opened = cryptology::decrypt(&self.bytes, key).map_err(|err| {
            error!("Failed to open a BCU pack: {}", err);
            err.to_string()
        })?;

        let layout = Layout::sort(opened);

        let manifest = layout.manifest.as_deref().map_or_else(Manifest::default, |bytes| {
            Manifest::parse(bytes).unwrap_or_else(|err| {
                warn!("The pack's pack.json cannot be read, only its files are offered: {}", err);
                Manifest::default()
            })
        });

        let (rigs, souls): (Vec<Rig>, Vec<Rig>) = layout.rigs.into_iter().partition(|rig| rig.base == Base::Animation);

        let mut pack = Pack {
            items: Vec::new(),
            replays: layout.replays,
            unread: manifest.unread,
            rigs,
            souls,
            backgrounds: layout.backgrounds,
            castles: layout.castles,
            musics: layout.musics,
            manifest,
        };

        pack.items = pack.listed();

        info!(items = pack.items.len(), rigs = pack.rigs.len(), enemies = pack.manifest.enemies.len(), units = pack.manifest.units.len(), unread = pack.unread, "Opened a BCU pack");

        Ok(pack)
    }
}

impl Pack {
    fn link(&self, anim: Option<&Location>) -> Option<usize> {
        let anim = anim.filter(|anim| anim.base == ANIMATIONS)?;
        let own = self.manifest.id.as_deref().is_none_or(|id| id == anim.pack);

        own.then(|| self.rigs.iter().position(|rig| rig.name == anim.id)).flatten()
    }

    fn listed(&self) -> Vec<Item> {
        let mut items = Vec::new();
        let mut used = vec![false; self.rigs.len()];

        for (at, enemy) in self.manifest.enemies.iter().enumerate() {
            let rig = self.link(enemy.anim.as_ref());

            if let Some(rig) = rig {
                used[rig] = true;
            }

            let name = enemy
                .names
                .first()
                .map(str::to_owned)
                .or_else(|| rig.map(|rig| shown(&self.rigs[rig].name)))
                .unwrap_or_else(|| format!("Enemy {}", enemy.id.id));

            items.push(Item { kind: Kind::Enemy, name, source: Source::Enemy(at) });
        }

        for (at, unit) in self.manifest.units.iter().enumerate() {
            for (slot, form) in unit.forms.iter().enumerate() {
                if let Some(rig) = self.link(form.anim.as_ref()) {
                    used[rig] = true;
                }

                let name = form.names.first().map_or_else(|| format!("Unit {} form {}", unit.id.id, form.fid + 1), str::to_owned);

                items.push(Item { kind: Kind::Form, name, source: Source::Form(at, slot) });
            }
        }

        let named = |kind: Kind, held: &[Numbered], source: fn(usize) -> Source| -> Vec<Item> {
            held.iter().enumerate().map(|(at, held)| Item { kind, name: held.name.clone(), source: source(at) }).collect()
        };

        items.extend(self.rigs.iter().enumerate().filter(|(at, _)| !used[*at]).map(|(at, rig)| Item { kind: Kind::Rig, name: shown(&rig.name), source: Source::Rig(at) }));
        items.extend(self.souls.iter().enumerate().map(|(at, rig)| Item { kind: Kind::Soul, name: shown(&rig.name), source: Source::Soul(at) }));
        items.extend(named(Kind::Background, &self.backgrounds, Source::Background));
        items.extend(named(Kind::Castle, &self.castles, Source::Castle));
        items.extend(named(Kind::Music, &self.musics, Source::Music));

        for (at, map) in self.manifest.maps.iter().enumerate() {
            let world = map.names.first().map_or_else(|| format!("Map {}", map.id.id), str::to_owned);

            for (slot, stage) in map.stages.iter().enumerate() {
                let name = stage.names.first().map_or_else(|| format!("Stage {}", stage.id.id), str::to_owned);

                items.push(Item { kind: Kind::Stage, name: format!("{world} / {name}"), source: Source::Stage(at, slot) });
            }
        }

        items
    }

    pub fn resolve(&self, vfs: &Vfs, index: usize, typed: &str, roster: &impl Roster, stages: &StageRegistry) -> Seat {
        let Some(item) = self.items.get(index) else {
            return Seat::None;
        };

        match item.kind {
            Kind::Enemy | Kind::Form | Kind::Rig => match (item.kind, aim::resolve(typed, roster)) {
                (Kind::Enemy | Kind::Rig, aim @ Aim::Enemy { .. }) => Seat::Unit(aim),
                (Kind::Form | Kind::Rig, aim @ Aim::Cat { .. }) => Seat::Unit(aim),
                _ => Seat::None,
            },
            Kind::Soul => numbered(typed, &SOUL_PREFIXES).map_or(Seat::None, |(_, id)| {
                let stem = format!("{SOUL_STEM}{id:03}");

                held(vfs, stem.clone(), format!("{stem}.{SOUL_PROBE}"), id)
            }),
            Kind::Background => numbered(typed, &[BACKGROUND_STEM]).map_or(Seat::None, |(_, id)| {
                let stem = format!("{BACKGROUND_STEM}{id:03}");

                held(vfs, stem.clone(), format!("{stem}.{IMAGE_EXT}"), id)
            }),
            Kind::Castle => match numbered(typed, &CASTLE_FAMILIES) {
                Some((Some(family), id)) => {
                    let stem = format!("{}{id:03}", CASTLE_FAMILIES[family]);

                    held(vfs, stem.clone(), format!("{stem}.{IMAGE_EXT}"), id)
                }
                _ => Seat::None,
            },
            Kind::Music => numbered(typed, &MUSIC_PREFIXES).map_or(Seat::None, |(_, id)| {
                sound::names(id, sound::MUSIC)
                    .into_iter()
                    .map(|file| {
                        let stem = file.split_once('.').map_or(file.as_str(), |(stem, _)| stem).to_owned();

                        held(vfs, stem, file, id)
                    })
                    .find(Seat::ready)
                    .unwrap_or(Seat::None)
            }),
            Kind::Stage if wished(typed).is_some() => wished(typed).map_or(Seat::None, Seat::Fresh),
            Kind::Stage => coded(typed).map_or(Seat::None, |id| match stages.grounds.get(&id) {
                Some(file) => {
                    let map = GlobalMapId { category: id.category.clone(), map: id.map };
                    let address = stages.addresses.get(&map);
                    let story = STORY.contains(&id.category);

                    Seat::Stage(Ground {
                        code: id.code(),
                        name: stages.stages.get(&id).map_or_else(String::new, |held| held.name.clone()),
                        file: file.to_string(),
                        table: address.and_then(|held| held.data_file.as_deref()).map(str::to_owned),
                        titles: address.filter(|_| !story).and_then(|held| held.name_file.as_deref()).map(str::to_owned),
                        global: address.and_then(|held| held.global),
                        map: id.map,
                        stage: id.stage,
                    })
                }
                None => Seat::None,
            }),
        }
    }

    pub fn group(&self, index: usize) -> Option<usize> {
        match self.items.get(index).map(|item| item.source) {
            Some(Source::Stage(map, _)) => Some(map),
            _ => None,
        }
    }

    fn record(&self, ledger: &mut Ledger, index: usize, seat: &Seat) {
        let Some(item) = self.items.get(index) else {
            return;
        };

        let own = |id: i32| (self.manifest.id.clone().unwrap_or_default(), id);

        match (item.source, seat) {
            (Source::Enemy(at), Seat::Unit(Aim::Enemy { id, .. })) => {
                if let Some(enemy) = self.manifest.enemies.get(at) {
                    ledger.enemies.insert((enemy.id.pack.clone(), enemy.id.id), *id);
                }
            }
            (Source::Background(at), Seat::Slot(slot)) => {
                if let Some(id) = self.backgrounds.get(at).and_then(|held| held.id) {
                    ledger.backgrounds.insert(own(id), slot.id);
                }
            }
            (Source::Castle(at), Seat::Slot(slot)) => {
                if let Some(id) = self.castles.get(at).and_then(|held| held.id) {
                    ledger.castles.insert(own(id), slot.id);
                }
            }
            (Source::Music(at), Seat::Slot(slot)) => {
                if let Some(id) = self.musics.get(at).and_then(|held| held.id) {
                    ledger.musics.insert(own(id), slot.id);
                }
            }
            _ => {}
        }
    }

    fn worded(desk: &Desk<'_>, converted: &mut Converted, base: &str, write: impl Fn(&[u8], &str) -> Option<Vec<u8>>, told: &Names) {
        for (key, text) in told.localized() {
            let Some(code) = names::language(key) else {
                continue;
            };

            let file = names::localized(base, code);
            let staged = converted.files.iter().position(|(name, _)| *name == file);
            let held = staged.map_or_else(|| desk.table(&file), |at| Some(std::mem::take(&mut converted.files[at].1)));

            match (held.as_deref().and_then(|held| write(held, text)), staged, held) {
                (Some(body), Some(at), _) => converted.files[at].1 = body,
                (Some(body), None, _) => converted.files.push((file, body)),
                (None, Some(at), Some(held)) => converted.files[at].1 = held,
                (None, _, _) => plain(&mut converted.notes, format!("Text: {file} has no line for it, left out")),
            }
        }
    }

    fn rigged(&self, vfs: &Vfs, anim: Option<&Location>, aim: &Aim) -> Result<Converted, String> {
        match self.link(anim) {
            Some(rig) => rigs::unit(vfs, &self.rigs[rig], aim),
            None => Ok(Converted {
                files: Vec::new(),
                notes: vec![Note { text: "Rig: the pack holds no animation for it, the unit keeps its own".to_owned(), grave: false }],
            }),
        }
    }

    pub fn convert(&self, desk: &Desk<'_>, index: usize, seat: &Seat, ledger: &Ledger) -> Result<Converted, String> {
        let vfs = desk.vfs;
        let misfit = || "The target does not fit this item".to_string();
        let item = self.items.get(index).ok_or_else(misfit)?;

        match (item.source, seat) {
            (Source::Enemy(at), Seat::Unit(aim @ Aim::Enemy { id, .. })) => {
                let enemy = self.manifest.enemies.get(at).ok_or_else(misfit)?;
                let mut converted = self.rigged(vfs, enemy.anim.as_ref(), aim)?;
                let held = desk.table(enemy_files::STATS).ok_or_else(|| format!("The game has no {}", enemy_files::STATS))?;
                let (body, notes) = stats::enemy(&held, *id, &enemy.de)?;

                converted.files.push((enemy_files::STATS.to_owned(), body));
                converted.notes.extend(notes);

                Self::worded(desk, &mut converted, enemy_files::NAMES, |held, text| names::title(held, *id, text), &enemy.names);
                Self::worded(desk, &mut converted, enemy_files::PICTURE_BOOK, |held, text| names::entry(held, *id as usize, None, Some(text)), &enemy.description);

                match icons::placeholder(enemy.id.id) {
                    Ok(body) => {
                        converted.files.push((enemy_files::icon_file(*id), body));
                        plain(&mut converted.notes, "Icon: BCU has none, a numbered placeholder stands in".to_owned());
                    }
                    Err(reason) => plain(&mut converted.notes, format!("Icon: {reason}, left out")),
                }

                Ok(converted)
            }
            (Source::Form(at, slot), Seat::Unit(aim @ Aim::Cat { id, form, .. })) => {
                let unit = self.manifest.units.get(at).ok_or_else(misfit)?;
                let held = unit.forms.get(slot).ok_or_else(misfit)?;
                let mut converted = self.rigged(vfs, held.anim.as_ref(), aim)?;
                let name = cat_files::stats_file(*id);
                let sheet = desk.table(&name).ok_or_else(|| format!("The game has no {name}"))?;
                let (body, notes) = stats::form(&sheet, *form, &held.du)?;

                converted.files.push((name, body));
                converted.notes.extend(notes);

                let told = cat_files::explanation_file(*id);

                Self::worded(desk, &mut converted, &told, |held, text| names::entry(held, *form, Some(text), None), &held.names);
                Self::worded(desk, &mut converted, &told, |held, text| names::entry(held, *form, None, Some(text)), &held.description);

                Self::talented(desk, &mut converted, *id, *form, held, unit);

                match desk.table(cat_files::UNIT_BUY).and_then(|bought| stats::caps(&bought, *id, unit)) {
                    Some(body) => converted.files.push((cat_files::UNIT_BUY.to_owned(), body)),
                    None => plain(&mut converted.notes, format!("Rarity and level caps: {} has no row for this unit, left out", cat_files::UNIT_BUY)),
                }

                Ok(converted)
            }
            (Source::Rig(at), Seat::Unit(aim)) => rigs::unit(vfs, self.rigs.get(at).ok_or_else(misfit)?, aim),
            (Source::Soul(at), Seat::Slot(slot)) => rigs::soul(self.souls.get(at).ok_or_else(misfit)?, &slot.stem),
            (Source::Background(at), Seat::Slot(slot)) => {
                let image = self.backgrounds.get(at).ok_or_else(misfit)?;
                let listed = image.id.and_then(|id| self.manifest.backgrounds.iter().find(|held| held.id.id == id));
                let held = desk.table(assets::TABLE);
                let mut converted = assets::background(held.as_deref(), slot, &image.data, listed);

                if let Some(listed) = listed {
                    let renumbered = self.manifest.renumbers_effects();
                    let want = assets::wanted(listed.effect, renumbered, &if renumbered { desk.game_effects() } else { Vec::new() });

                    if let Some(id) = want.filter(|_| renumbered) {
                        plain(&mut converted.notes, format!("Effect: an older BCU pack, its effect {} is read as bg{id:03}.json", listed.effect));
                    }

                    let (files, notes) = assets::effect(slot.id, want, &desk.effects(), |name| desk.table(name));

                    converted.files.extend(files);
                    converted.notes.extend(notes);
                }

                Ok(converted)
            }
            (Source::Castle(at), Seat::Slot(slot)) => {
                let image = self.castles.get(at).ok_or_else(misfit)?;
                Ok(assets::castle(slot, &image.data))
            }
            (Source::Music(at), Seat::Slot(slot)) => {
                let track = self.musics.get(at).ok_or_else(misfit)?;
                Ok(assets::music(slot, &track.data))
            }
            (Source::Stage(at, slot), Seat::Stage(ground)) => {
                let map = self.manifest.maps.get(at).ok_or_else(misfit)?;
                let stage = map.stages.get(slot).ok_or_else(misfit)?;
                let held = desk.table(&ground.file).ok_or_else(|| format!("The game has no {}", ground.file))?;
                let (body, mut notes) = stages::ground(&held, stage, ledger)?;
                let mut files = vec![(ground.file.clone(), body)];
                let rules = ground.global.zip(desk.table(stage_files::STAGE_OPTION));

                if let Some(body) = rules.as_ref().and_then(|(global, held)| stages::limits(held, *global, ground.stage, stage, &map.lim, slot)) {
                    files.push((stage_files::STAGE_OPTION.to_owned(), body));
                }

                notes.extend(stages::limit_notes(stage, &map.lim, slot, rules.is_some()));

                for (key, text) in stage.names.localized() {
                    let Some((code, base)) = names::language(key).zip(ground.titles.as_deref()) else {
                        continue;
                    };

                    let file = names::relocalized(base, code);

                    if let Some(body) = desk.table(&file).and_then(|held| stages::titled(&held, &ground.code, ground.map, ground.stage, text)) {
                        files.push((file, body));
                    }
                }

                match ground.table.as_deref().and_then(|name| desk.table(name).map(|held| (name, held))) {
                    Some((name, held)) => match stages::tracks(&held, ground.stage, stage, ledger) {
                        Some((body, more)) => {
                            files.push((name.to_owned(), body));
                            notes.extend(more);
                        }
                        None => plain(&mut notes, format!("Music: {name} has no row for this stage, left out")),
                    },
                    None => plain(&mut notes, "Music: the map has no table to hold it, left out".to_owned()),
                }

                Ok(Converted { files, notes })
            }
            _ => Err(misfit()),
        }
    }

    fn talented(desk: &Desk<'_>, converted: &mut Converted, id: u32, form: usize, held: &Form, unit: &Unit) {
        if form < TALENTED_FORM {
            if held.du.pcoin.is_some() {
                plain(&mut converted.notes, "Talents: the game gives them to true and ultra forms only, left out".to_owned());
            }

            return;
        }

        let Some(table) = desk.table(cat_files::SKILL_ACQUISITION) else {
            plain(&mut converted.notes, format!("Talents: the game has no {}, left out", cat_files::SKILL_ACQUISITION));
            return;
        };

        let talents = held.du.pcoin.as_ref().or_else(|| unit.forms.iter().find_map(|other| other.du.pcoin.as_ref()));

        let (cells, notes) = match talents {
            Some(talents) => {
                let (cells, notes) = talents::row(id, talents, &stats::base(&held.du));

                (Some(cells), notes)
            }
            None => (None, vec![Note { text: "Talents: the pack's unit has none, the game's are taken off".to_owned(), grave: false }]),
        };

        if let Some(body) = talents::written(&table, id, cells.as_deref()) {
            converted.files.push((cat_files::SKILL_ACQUISITION.to_owned(), body));
            converted.notes.extend(notes);
        }
    }

    fn install(&self, desk: &Desk<'_>, index: usize, seat: &Seat, ledger: &Ledger) -> Result<Landed, String> {
        let converted = self.convert(desk, index, seat, ledger)?;

        for (name, body) in &converted.files {
            desk.write(name, body).map_err(|err| {
                error!(mod_name = desk.mod_name, file = %name, "Failed to write a converted BCU file: {}", err);
                format!("{name} could not be written: {err}")
            })?;
        }

        debug!(mod_name = desk.mod_name, index, files = converted.files.len(), notes = converted.notes.len(), "Installed a BCU item");

        Ok(Landed { files: converted.files.len(), notes: converted.notes })
    }

    pub fn planned<'a>(&self, ledger: &Ledger, plan: impl Iterator<Item = (usize, &'a Seat)>) -> Ledger {
        let mut planned = ledger.clone();

        for (index, seat) in plan {
            self.record(&mut planned, index, seat);
        }

        planned
    }

    pub fn install_many(&self, vfs: &Vfs, mod_name: &str, plan: &[(usize, Seat)], ledger: &mut Ledger) -> Vec<(usize, Result<Landed, String>)> {
        let desk = match Desk::seated(vfs, mod_name) {
            Ok(desk) => desk,
            Err(reason) => return plan.iter().map(|(index, _)| (*index, Err(reason.clone()))).collect(),
        };

        let landed: Vec<(usize, Result<Landed, String>)> = plan
            .iter()
            .map(|(index, seat)| {
                let result = self.install(&desk, *index, seat, ledger);

                if result.is_ok() {
                    self.record(ledger, *index, seat);
                }

                (*index, result)
            })
            .collect();

        #[cfg(feature = "mods")]
        if !desk.lazy {
            ledger.save(mod_name);
        }

        info!(mod_name, asked = plan.len(), landed = landed.iter().filter(|(_, result)| result.is_ok()).count(), "Imported BCU items into a mod");

        landed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_slot_takes_a_number_with_or_without_its_prefix() {
        assert_eq!(numbered("5", &[BACKGROUND_STEM]), Some((None, 5)));
        assert_eq!(numbered(" BG012 ", &[BACKGROUND_STEM]), Some((Some(0), 12)));
        assert_eq!(numbered("battle_soul_003", &SOUL_PREFIXES), Some((Some(0), 3)));
        assert_eq!(numbered("soul 3", &SOUL_PREFIXES), Some((Some(1), 3)));
        assert_eq!(numbered("ec012", &CASTLE_FAMILIES), Some((Some(1), 12)));
        assert_eq!(numbered("", &[BACKGROUND_STEM]), None);
        assert_eq!(numbered("bg", &[BACKGROUND_STEM]), None);
        assert_eq!(numbered("12345", &[BACKGROUND_STEM]), None);
        assert_eq!(numbered("1a", &[BACKGROUND_STEM]), None);
    }

    #[test]
    fn a_stage_is_typed_as_the_code_the_app_shows_for_it() {
        let found = coded(" N000-07 ").expect("a stage");

        assert_eq!((found.category.clone(), found.map, found.stage), (Category::StoriesOfLegend, 0, 7));
        assert_eq!(found.code(), "N000-07");
        assert_eq!(coded("na012-3").map(|held| held.code()).as_deref(), Some("NA012-03"));
        assert_eq!(coded("N000"), None);
        assert_eq!(coded("000-00").map(|held| held.category), Some(Category::EmpireOfCats));
        assert_eq!(coded("N-00"), None);
    }

    // Filling a run of targets counts the unit or the slot up and keeps the way it was typed.
    #[test]
    fn the_next_target_counts_up_in_the_shape_that_was_typed() {
        assert_eq!(advance(Kind::Enemy, "297_e").as_deref(), Some("298_e"));
        assert_eq!(advance(Kind::Enemy, "297-E").as_deref(), Some("298-E"));
        assert_eq!(advance(Kind::Form, "009-2").as_deref(), Some("010-2"));
        assert_eq!(advance(Kind::Form, "044_s").as_deref(), Some("045_s"));
        assert_eq!(advance(Kind::Stage, "N000-09").as_deref(), Some("N000-10"));
        assert_eq!(advance(Kind::Castle, "rc005").as_deref(), Some("rc006"));
        assert_eq!(advance(Kind::Music, " 7 ").as_deref(), Some("8"));
        assert_eq!(advance(Kind::Background, "bg099").as_deref(), Some("bg100"));
        assert_eq!(advance(Kind::Enemy, "Snache"), None);
        assert_eq!(advance(Kind::Stage, "N000+").as_deref(), Some("N000+"), "every row asks for its own new stage");
        assert_eq!(advance(Kind::Stage, "NA+").as_deref(), Some("NA+"));
    }

    #[test]
    fn what_was_placed_is_written_in_a_stable_order() {
        let mut ledger = Ledger::default();

        ledger.enemies.insert(("b".to_owned(), 1), 5);
        ledger.enemies.insert(("a".to_owned(), 9), 7);

        assert_eq!(flat(&ledger.enemies), [("a".to_owned(), 9, 7), ("b".to_owned(), 1, 5)]);
        assert_eq!(keyed(flat(&ledger.enemies)), ledger.enemies);
    }

    // A plus asks for something new: after a map it is a stage at that map's end, after a chapter a whole map.
    #[test]
    fn a_plus_asks_for_a_new_stage_or_a_new_map() {
        assert_eq!(wished("N000+"), Some(Wish { category: Category::StoriesOfLegend, map: Some(0) }));
        assert_eq!(wished(" na12 + "), Some(Wish { category: Category::UncannyLegends, map: Some(12) }));
        assert_eq!(wished("N+"), Some(Wish { category: Category::StoriesOfLegend, map: None }));
        assert_eq!(wished("N000-00"), None);
        assert_eq!(wished("+"), None);
        assert_eq!(wished("Nope+"), None);
        assert_eq!(Seat::Fresh(Wish { category: Category::StoriesOfLegend, map: Some(7) }).caption(IdWidths::default()).as_deref(), Some("New stage in N007"));
        assert_eq!(Seat::Fresh(Wish { category: Category::ZeroLegends, map: None }).caption(IdWidths::default()).as_deref(), Some("New map in ND"));
    }

    // What an enemy was placed on is remembered by the pack it came from, so a later pack's stages find it.
    #[test]
    fn the_ledger_answers_for_the_games_own_ids_and_for_what_was_placed() {
        let mut ledger = Ledger::default();
        let named = |pack: &str, id: i32| Identifier { cls: String::new(), pack: pack.to_owned(), id };

        ledger.enemies.insert(("abc".to_owned(), 4), 297);

        assert_eq!(ledger.enemy(&named("000000", 12)), Some(12));
        assert_eq!(ledger.enemy(&named("abc", 4)), Some(297));
        assert_eq!(ledger.enemy(&named("abc", 5)), None);
        assert_eq!(ledger.enemy(&named("other", 4)), None);
        assert_eq!(ledger.castle(&named("000002", 7)), Some(7));
        assert_eq!(ledger.count(), 1);
    }

    struct Shelves(std::sync::Mutex<HashMap<(String, String), Vec<u8>>>);

    impl crate::Loader for Shelves {
        fn load(&self, name: &str) -> Option<std::sync::Arc<[u8]>> {
            self.load_in("mod", name).or_else(|| self.load_in("game", name))
        }

        fn load_in(&self, mount: &str, name: &str) -> Option<std::sync::Arc<[u8]>> {
            self.0.lock().expect("shelves").get(&(mount.to_owned(), name.to_owned())).map(|bytes| std::sync::Arc::from(bytes.as_slice()))
        }
    }

    impl crate::Scribe for Shelves {
        fn write(&self, mount: &str, name: &str, bytes: &[u8]) -> io::Result<()> {
            self.0.lock().expect("shelves").insert((mount.to_owned(), name.to_owned()), bytes.to_vec());

            Ok(())
        }

        fn remove(&self, mount: &str, name: &str) -> io::Result<()> {
            self.0.lock().expect("shelves").remove(&(mount.to_owned(), name.to_owned()));

            Ok(())
        }
    }

    // The site has no mod folder. The desk an import works on has to find, read and write the
    // mod's tables through the mounts alone, and fall back to the game's copy until it has its own.
    #[test]
    fn the_desk_reads_and_writes_a_mounted_mod_with_no_disk() {
        use crate::Lazy;

        let shelves = std::sync::Arc::new(Shelves(std::sync::Mutex::new(HashMap::from([
            (("game".to_owned(), "table.csv".to_owned()), b"game".to_vec()),
            (("game".to_owned(), "empty.csv".to_owned()), Vec::new()),
        ]))));
        let vfs = Vfs::with_priority(&[]);

        vfs.create(Lazy { key: "game", names: vec![Box::from("table.csv"), Box::from("empty.csv")], withheld: Vec::new() }).expect("game");
        vfs.create(Lazy { key: "mod", names: Vec::new(), withheld: Vec::new() }).expect("mod");
        vfs.install(std::sync::Arc::clone(&shelves) as std::sync::Arc<dyn crate::Loader>);
        vfs.inscribe(std::sync::Arc::clone(&shelves) as std::sync::Arc<dyn crate::Scribe>);

        let desk = Desk::seated(&vfs, "mod").expect("a mounted mod needs no folder");

        assert!(desk.lazy);
        assert_eq!(desk.held("table.csv"), None);
        assert_eq!(desk.table("table.csv").as_deref(), Some(b"game".as_slice()));
        assert!(desk.filled(&vfs.rooted("game", "table.csv").expect("game copy")));
        assert!(!desk.filled(&vfs.rooted("game", "empty.csv").expect("empty copy")));

        desk.write("table.csv", b"ours").expect("written");
        desk.write("fresh.csv", b"new").expect("written");

        assert!(desk.held("table.csv").is_some());
        assert_eq!(desk.table("table.csv").as_deref(), Some(b"ours".as_slice()));
        assert_eq!(desk.table("fresh.csv").as_deref(), Some(b"new".as_slice()));
        assert_eq!(shelves.0.lock().expect("shelves").get(&("game".to_owned(), "table.csv".to_owned())).map(Vec::as_slice), Some(b"game".as_slice()));
    }

    // What an import placed has to come back from its own bytes, wherever a front end keeps them.
    #[test]
    fn the_ledger_survives_being_written_down() {
        let mut ledger = Ledger::default();

        ledger.enemies.insert(("abc".to_owned(), 4), 297);
        ledger.musics.insert(("abc".to_owned(), 1), 12);

        let body = ledger.body().expect("a body");
        let read = Ledger::parsed(Some(&body));

        assert_eq!(read.enemies, ledger.enemies);
        assert_eq!(read.musics, ledger.musics);
        assert_eq!(Ledger::parsed(None).count(), 0);
    }

    // BCU saves a pack's own animations under a prefixed folder name, which is not part of the name.
    #[test]
    fn a_rig_is_shown_without_the_prefix_bcu_files_it_under() {
        assert_eq!(shown("_mapped_Bass Zombie"), "Bass Zombie");
        assert_eq!(shown("plain"), "plain");
    }
}
