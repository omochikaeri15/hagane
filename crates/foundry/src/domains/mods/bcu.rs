mod assets;
mod cells;
mod rigs;
mod stages;
mod stats;

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::Path;

use codex::bcu::cryptology;
use codex::bcu::layout::{Base, Layout, Numbered, Rig};
use codex::bcu::manifest::{Identifier, Location, Manifest};
use codex::chapter::Category;
use codex::files::sound;
use codex::graphics::tools::crash::{Encoding, Fault, Sited};
use tracing::{debug, error, info, warn};

use crate::common::architecture;
use crate::domains::cat::files as cat_files;
use crate::domains::enemy::files as enemy_files;
use crate::domains::stage::{GlobalMapId, GlobalStageId, StageRegistry};
use crate::domains::studio::{self, Aim, Roster};
use crate::Vfs;

use super::{create, locate};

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
const CASTLE_PACKS: [&str; 4] = ["000000", "000001", "000002", "000003"];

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
            Self::Stage => "Type the code of a stage the game has, like N000-00",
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
    stage: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seat {
    None,
    Unit(Aim),
    Slot(Slot),
    Stage(Ground),
}

type Key = (String, i32);

#[derive(Debug, Clone, Default)]
pub struct Ledger {
    enemies: HashMap<Key, u32>,
    backgrounds: HashMap<Key, u32>,
    castles: HashMap<Key, u32>,
    musics: HashMap<Key, u32>,
}

impl Ledger {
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

    pub fn caption(&self) -> Option<String> {
        match self {
            Self::None => None,
            Self::Unit(aim) => Some(aim.caption("")),
            Self::Slot(slot) => Some(format!("Replaces {}", slot.file)),
            Self::Stage(ground) => Some(match ground.name.trim() {
                "" => format!("Replaces {}", ground.code),
                name => format!("{name} ({})", ground.code),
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

fn held(vfs: &Vfs, stem: String, file: String, id: u32) -> Seat {
    match vfs.locate(&file) {
        Some(_) => Seat::Slot(Slot { stem, file, id }),
        None => Seat::None,
    }
}

fn table(vfs: &Vfs, mod_name: &str, name: &str) -> Option<Vec<u8>> {
    let own = locate(&Path::new(architecture::MODS).join(mod_name), name);
    let path = own.or_else(|| vfs.rooted(architecture::GAME, name))?;

    fs::read(&path)
        .inspect_err(|err| error!(path = %path.display(), "Failed to read a table to write BCU stats into: {}", err))
        .ok()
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
            Kind::Enemy | Kind::Form | Kind::Rig => match (item.kind, studio::resolve(typed, roster)) {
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
            Kind::Stage => coded(typed).map_or(Seat::None, |id| match stages.grounds.get(&id) {
                Some(file) => {
                    let map = GlobalMapId { category: id.category.clone(), map: id.map };

                    Seat::Stage(Ground {
                        code: id.code(),
                        name: stages.stages.get(&id).map_or_else(String::new, |held| held.name.clone()),
                        file: file.to_string(),
                        table: stages.addresses.get(&map).and_then(|held| held.data_file.as_deref()).map(str::to_owned),
                        stage: id.stage,
                    })
                }
                None => Seat::None,
            }),
        }
    }

    pub fn record(&self, ledger: &mut Ledger, index: usize, seat: &Seat) {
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

    fn rigged(&self, vfs: &Vfs, anim: Option<&Location>, aim: &Aim) -> Result<Converted, String> {
        match self.link(anim) {
            Some(rig) => rigs::unit(vfs, &self.rigs[rig], aim),
            None => Ok(Converted {
                files: Vec::new(),
                notes: vec![Note { text: "Rig: the pack holds no animation for it, the unit keeps its own".to_owned(), grave: false }],
            }),
        }
    }

    pub fn convert(&self, vfs: &Vfs, mod_name: &str, index: usize, seat: &Seat, ledger: &Ledger) -> Result<Converted, String> {
        let misfit = || "The target does not fit this item".to_string();
        let item = self.items.get(index).ok_or_else(misfit)?;

        match (item.source, seat) {
            (Source::Enemy(at), Seat::Unit(aim @ Aim::Enemy { id, .. })) => {
                let enemy = self.manifest.enemies.get(at).ok_or_else(misfit)?;
                let mut converted = self.rigged(vfs, enemy.anim.as_ref(), aim)?;
                let held = table(vfs, mod_name, enemy_files::STATS).ok_or_else(|| format!("The game has no {}", enemy_files::STATS))?;
                let (body, notes) = stats::enemy(&held, *id, &enemy.de)?;

                converted.files.push((enemy_files::STATS.to_owned(), body));
                converted.notes.extend(notes);

                Ok(converted)
            }
            (Source::Form(at, slot), Seat::Unit(aim @ Aim::Cat { id, form, .. })) => {
                let held = self.manifest.units.get(at).and_then(|unit| unit.forms.get(slot)).ok_or_else(misfit)?;
                let mut converted = self.rigged(vfs, held.anim.as_ref(), aim)?;
                let name = cat_files::stats_file(*id);
                let sheet = table(vfs, mod_name, &name).ok_or_else(|| format!("The game has no {name}"))?;
                let (body, notes) = stats::form(&sheet, *form, &held.du)?;

                converted.files.push((name, body));
                converted.notes.extend(notes);

                Ok(converted)
            }
            (Source::Rig(at), Seat::Unit(aim)) => rigs::unit(vfs, self.rigs.get(at).ok_or_else(misfit)?, aim),
            (Source::Soul(at), Seat::Slot(slot)) => rigs::soul(self.souls.get(at).ok_or_else(misfit)?, &slot.stem),
            (Source::Background(at), Seat::Slot(slot)) => {
                let image = self.backgrounds.get(at).ok_or_else(misfit)?;
                let listed = image.id.and_then(|id| self.manifest.backgrounds.iter().find(|held| held.id.id == id));
                let held = table(vfs, mod_name, assets::TABLE);

                Ok(assets::background(held.as_deref(), slot, &image.data, listed))
            }
            (Source::Castle(at), Seat::Slot(slot)) => {
                let image = self.castles.get(at).ok_or_else(misfit)?;
                let listed = image.id.and_then(|id| self.manifest.castles.iter().find(|held| held.id.id == id));

                Ok(assets::castle(slot, &image.data, listed))
            }
            (Source::Music(at), Seat::Slot(slot)) => {
                let track = self.musics.get(at).ok_or_else(misfit)?;
                let listed = track.id.and_then(|id| self.manifest.musics.iter().find(|held| held.id.id == id));

                Ok(assets::music(slot, &track.data, listed))
            }
            (Source::Stage(at, slot), Seat::Stage(ground)) => {
                let map = self.manifest.maps.get(at).ok_or_else(misfit)?;
                let stage = map.stages.get(slot).ok_or_else(misfit)?;
                let held = table(vfs, mod_name, &ground.file).ok_or_else(|| format!("The game has no {}", ground.file))?;
                let (body, mut notes) = stages::ground(&held, stage, &map.lim, ledger)?;
                let mut files = vec![(ground.file.clone(), body)];

                match ground.table.as_deref().and_then(|name| table(vfs, mod_name, name).map(|held| (name, held))) {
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

    pub fn install(&self, vfs: &Vfs, mod_name: &str, index: usize, seat: &Seat, ledger: &Ledger) -> Result<Landed, String> {
        let converted = self.convert(vfs, mod_name, index, seat, ledger)?;

        for (name, body) in &converted.files {
            create(mod_name, name, body).map_err(|err| {
                error!(mod_name, file = %name, "Failed to write a converted BCU file: {}", err);
                format!("{name} could not be written: {err}")
            })?;
        }

        debug!(mod_name, index, files = converted.files.len(), notes = converted.notes.len(), "Installed a BCU item");

        Ok(Landed { files: converted.files.len(), notes: converted.notes })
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

    // BCU saves a pack's own animations under a prefixed folder name, which is not part of the name.
    #[test]
    fn a_rig_is_shown_without_the_prefix_bcu_files_it_under() {
        assert_eq!(shown("_mapped_Bass Zombie"), "Bass Zombie");
        assert_eq!(shown("plain"), "plain");
    }
}
