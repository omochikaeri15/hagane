use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use tracing::warn;

use codex::chapter::Category;
use codex::common;

use crate::common::system::architecture;
use crate::domains::mods;
use crate::domains::stage::{authoring, files as stage_files, names, GlobalMapId, MapAddress};
use crate::Vfs;

use super::figures::mapdata::MAP_HEADER_LINES;
use super::{prose, visible_name, Focus, Sources};

#[derive(Clone)]
pub struct Making {
    pub target_mod: Option<String>,
    pub unlocked: bool,
    map: u32,
    stage: u32,
    global: u32,
    whole_map: bool,
    ground: String,
    data_file: String,
    source_data: String,
    source_global: u32,
    tallied: bool,
    name_file: String,
    plate: String,
    map_plate: String,
    name_key: u32,
    name_cell: usize,
    story: bool,
    pub vanilla: bool,
    label: String,
}

impl Making {
    fn mount(&self) -> &str {
        self.target_mod.as_deref().unwrap_or(architecture::GAME)
    }

    pub fn subject(&self) -> String {
        match self.whole_map {
            true => format!("Map {:03}", self.map),
            false => format!("Stage {:02}", self.stage),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bar {
    Chapter,
    Full,
    Scheduled,
    Inner,
    Alone,
    Tangled,
    Drawn,
}

pub const VANILLA_NOTICE: &str = "The game ships this one, and a Mod can't hide a file the game ships\nUnlock the game mount to remove it for real";

impl Bar {
    pub fn notice(self) -> &'static str {
        match self {
            Bar::Chapter => "The story chapters declare their stages in stageNormal files the engine names itself, so no stage or map can be added to one",
            Bar::Full => "Every slot the save can hold is taken\nThe save keeps a fixed number of maps, and of stages per map",
            Bar::Scheduled => "The game only lists these maps from its event schedule or the stage that leads to them\nA new one would never show up on its own",
            Bar::Inner => "Only the last one can go\nThe game counts them by position, so removing one shifts the rest",
            Bar::Alone => "A map needs at least one stage\nRemove the map instead",
            Bar::Tangled => "The game and the files disagree on how many stages this map has\nLine them up before adding one\nShow Invalid Stages in Settings lists the ones the game skips",
            Bar::Drawn => "The game draws this map's art with code tied to its layout\nA copy of the layout would show a blank map",
        }
    }
}

pub enum Offer {
    Ready(Box<Making>),
    Barred(Bar),
    Hidden,
}

pub struct Offers {
    pub add_stage: Offer,
    pub drop_stage: Offer,
    pub add_map: Offer,
    pub drop_map: Offer,
}

pub fn offers(sources: &Sources<'_>, focus: &Focus) -> Option<Offers> {
    let map = focus.map.clone()?;
    let registry = sources.registry;
    let held = registry.addresses.get(&map)?;
    let prefix = map.category.map_prefix();

    if names::named_by_stage(&prefix) {
        return Some(Offers { add_stage: Offer::Barred(Bar::Chapter), drop_stage: Offer::Hidden, add_map: Offer::Barred(Bar::Chapter), drop_map: Offer::Hidden });
    }

    let taken: Vec<u32> = registry.stages.keys().filter(|key| key.category == map.category && key.map == map.map).map(|key| key.stage).collect();
    let maps: Vec<u32> = registry.maps.keys().filter(|key| key.category == map.category).map(|key| key.map).collect();
    let seed = |stage: u32, whole_map: bool, at: u32| making(sources, focus, &map, held, stage, whole_map, at).map_or(Offer::Hidden, |made| Offer::Ready(Box::new(made)));
    let seen = held.data_file.as_deref().and_then(|name| read_named(&sources.vault.vfs, name)).map(|table| survey(&sources.vault.vfs, &prefix, &table));
    let drawn = seen.as_ref().and_then(|seen| seen.layout).is_some_and(authoring::drawn_by_layout);
    let next_stage = authoring::next_after(&taken);

    let add_stage = match seen.as_ref().map(|seen| stage_bar(seen, next_stage, taken.len(), drawn)) {
        None => Offer::Hidden,
        Some(Some(bar)) => Offer::Barred(bar),
        Some(None) => seed(next_stage, false, map.map),
    };

    let chosen = focus.stage.as_ref().filter(|chosen| chosen.map == map.map && chosen.category == map.category);

    let drop_stage = match chosen {
        None => Offer::Hidden,
        Some(chosen) if Some(chosen.stage) != taken.iter().max().copied() => Offer::Barred(Bar::Inner),
        Some(chosen) if chosen.stage == 0 => Offer::Barred(Bar::Alone),
        Some(chosen) => seed(chosen.stage, false, map.map),
    };

    let next_map = authoring::next_after(&maps);

    let add_map = match authoring::map_room(&prefix) {
        None => Offer::Barred(Bar::Scheduled),
        Some(room) if next_map >= room => Offer::Barred(Bar::Full),
        Some(_) if drawn => Offer::Barred(Bar::Drawn),
        Some(_) => seed(0, true, next_map),
    };

    let drop_map = if maps.iter().max() == Some(&map.map) { seed(0, true, map.map) } else { Offer::Barred(Bar::Inner) };

    Some(Offers { add_stage, drop_stage, add_map, drop_map })
}

pub struct Survey {
    pub layout: Option<u32>,
    counted: Option<usize>,
    rows: usize,
    room: u32,
}

pub fn stage_bar(seen: &Survey, next_stage: u32, held: usize, drawn: bool) -> Option<Bar> {
    let lined = usize::try_from(next_stage).is_ok_and(|count| count == held);

    if next_stage >= seen.room {
        return Some(Bar::Full);
    }

    if !lined || seen.counted.is_none_or(|counted| counted > held) || seen.rows != held {
        return Some(Bar::Tangled);
    }

    drawn.then_some(Bar::Drawn)
}

pub fn survey(vfs: &Vfs, prefix: &str, table: &str) -> Survey {
    let tallied = authoring::tallied(prefix);
    let seat = authoring::layout_of(table).filter(|_| !tallied);

    let counted = match tallied {
        true => authoring::tally(table),
        false => seat.and_then(|(layout, section)| {
            read_named(vfs, &stage_files::layout_file(layout)).and_then(|body| authoring::section_len(&body, section))
        }),
    };

    Survey {
        layout: seat.map(|(layout, _)| layout),
        counted,
        rows: authoring::stage_rows(table),
        room: authoring::stage_room(prefix, table),
    }
}

pub fn making(
    sources: &Sources<'_>,
    focus: &Focus,
    map: &GlobalMapId,
    held: &MapAddress,
    stage: u32,
    whole_map: bool,
    at: u32,
) -> Option<Making> {
    let registry = sources.registry;
    let prefix = map.category.map_prefix();
    let image = map.category.image_prefix();

    let sibling = registry
        .grounds
        .iter()
        .find(|(key, _)| key.category == map.category)
        .map(|(_, name)| name.to_string())?;

    let ground = authoring::renumbered(&sibling, at, Some(stage))?;
    let data_file = authoring::renumbered(held.data_file.as_deref()?, at, None)?;

    let plate = visible_name(sources, &stage_files::stage_banner_file(&map.category, map.map, 0, &image));
    let plate = authoring::renumbered(&plate, at, Some(stage))?;

    let map_plate = visible_name(sources, &stage_files::map_banner_file(map.map, &image));
    let map_plate = authoring::renumbered(&map_plate, at, None)?;

    let (name_key, name_cell) = names::stage_name_address(&prefix, at, stage);

    let defining = match whole_map { true => &data_file, false => &ground };
    let vanilla = sources.vault.vfs.rooted(architecture::GAME, defining).is_some();

    Some(Making {
        target_mod: focus.active_mod.clone(),
        unlocked: focus.unlocked,
        vanilla,
        map: at,
        stage,
        global: map.category.global_map_id(at)?,
        whole_map,
        ground,
        data_file,
        source_data: held.data_file.as_deref()?.to_owned(),
        source_global: map.category.global_map_id(map.map)?,
        tallied: authoring::tallied(&prefix),
        name_file: held.name_file.as_deref()?.to_owned(),
        plate,
        map_plate,
        name_key,
        name_cell,
        story: names::named_by_stage(&prefix),
        label: match whole_map {
            true => format!("Map {at:03}"),
            false => format!("Stage {stage:02}"),
        },
    })
}

fn authored(making: &Making, seat: (u32, usize)) -> Vec<(String, Vec<u8>)> {
    let mut written = Vec::new();

    if making.whole_map {
        let held = authoring::blank_map_plate(&making.map_plate);

        written.push((held.name, held.bytes));
        written.push((making.data_file.clone(), authoring::blank_map_data(seat.0, seat.1)));
    }

    for held in authoring::blank_stage_plate(&making.plate) {
        written.push((held.name, held.bytes));
    }

    written.push((making.ground.clone(), authoring::blank_battleground()));

    written
}

pub fn make(making: &Making, vfs: &Vfs) -> bool {
    let Some(mod_name) = making.target_mod.as_deref() else {
        warn!("Creating a stage needs an active mod; the game mount has no place to put one");

        return false;
    };

    if making.tallied {
        return written(making, vfs, mod_name, None);
    }

    seat_layout(making, vfs, mod_name).is_some_and(|seat| written(making, vfs, mod_name, Some(seat)))
}

const AUTHOR_INACTIVE: &str = "Enable this mod to add stages to it";
const AUTHOR_CHAPTER: &str = "Story chapters keep a fixed set of stages";
const AUTHOR_FULL: &str = "No room left for another one there";
const AUTHOR_SCHEDULED: &str = "The game lists this chapter's maps itself";
const AUTHOR_TANGLED: &str = "The map's files disagree, or the stage list is still loading";
const AUTHOR_DRAWN: &str = "The game draws this map's layout itself";
const AUTHOR_MISSING: &str = "The game has no such map";
const AUTHOR_FAILED: &str = "The new stage couldn't be written, check the log";

#[derive(Clone, Debug)]
pub struct Fresh {
    pub category: Category,
    pub map: u32,
    pub stage: u32,
    pub global: u32,
    pub ground: String,
    pub table: String,
    pub titles: String,
}

pub enum Wanted {
    Stage(GlobalMapId),
    Map { category: Category, group: usize },
}

pub struct Draft {
    fresh: Fresh,
    making: Making,
}

struct Charted {
    address: MapAddress,
    plate: String,
    map_plate: String,
}

struct Tract {
    next: u32,
    room: u32,
    charted: Option<Charted>,
}

#[derive(Default)]
struct Authoring {
    tracts: HashMap<GlobalMapId, Tract>,
    upcoming: HashMap<Category, u32>,
    groups: HashMap<(Category, usize), GlobalMapId>,
}

fn barred(bar: Bar) -> String {
    match bar {
        Bar::Chapter => AUTHOR_CHAPTER,
        Bar::Full => AUTHOR_FULL,
        Bar::Scheduled => AUTHOR_SCHEDULED,
        Bar::Drawn => AUTHOR_DRAWN,
        Bar::Tangled | Bar::Inner | Bar::Alone => AUTHOR_TANGLED,
    }
    .to_owned()
}

fn fresh(category: &Category, making: &Making) -> Fresh {
    Fresh {
        category: category.clone(),
        map: making.map,
        stage: making.stage,
        global: making.global,
        ground: making.ground.clone(),
        table: making.data_file.clone(),
        titles: making.name_file.clone(),
    }
}

fn tract(sources: &Sources<'_>, map: &GlobalMapId) -> Result<Tract, String> {
    let registry = sources.registry;
    let vfs = &sources.vault.vfs;
    let prefix = map.category.map_prefix();
    let held = registry.addresses.get(map).ok_or_else(|| AUTHOR_MISSING.to_owned())?;
    let taken: Vec<u32> = registry.stages.keys().filter(|key| key.category == map.category && key.map == map.map).map(|key| key.stage).collect();
    let next = authoring::next_after(&taken);

    let seen = held
        .data_file
        .as_deref()
        .and_then(|name| read_named(vfs, name))
        .map(|table| survey(vfs, &prefix, &table))
        .ok_or_else(|| AUTHOR_MISSING.to_owned())?;

    let drawn = seen.layout.is_some_and(authoring::drawn_by_layout);

    stage_bar(&seen, next, taken.len(), drawn).map_or(Ok(Tract { next, room: seen.room, charted: None }), |bar| Err(barred(bar)))
}

impl Authoring {
    fn stage(&mut self, sources: &Sources<'_>, focus: &Focus, map: &GlobalMapId) -> Result<Draft, String> {
        if names::named_by_stage(&map.category.map_prefix()) {
            return Err(AUTHOR_CHAPTER.to_owned());
        }

        if !self.tracts.contains_key(map) {
            self.tracts.insert(map.clone(), tract(sources, map)?);
        }

        let held = self.tracts.get_mut(map).ok_or_else(|| AUTHOR_MISSING.to_owned())?;

        if held.next >= held.room {
            return Err(AUTHOR_FULL.to_owned());
        }

        let address = held
            .charted
            .as_ref()
            .map(|charted| &charted.address)
            .or_else(|| sources.registry.addresses.get(map))
            .ok_or_else(|| AUTHOR_MISSING.to_owned())?;

        let mut making = making(sources, focus, map, address, held.next, false, map.map).ok_or_else(|| AUTHOR_MISSING.to_owned())?;

        if let Some(charted) = held.charted.as_ref() {
            making.plate = authoring::renumbered(&charted.plate, map.map, Some(held.next)).ok_or_else(|| AUTHOR_MISSING.to_owned())?;
            making.map_plate.clone_from(&charted.map_plate);
        }

        held.next += 1;

        Ok(Draft { fresh: fresh(&map.category, &making), making })
    }

    fn map(&mut self, sources: &Sources<'_>, focus: &Focus, category: &Category, group: usize) -> Result<Draft, String> {
        let registry = sources.registry;
        let vfs = &sources.vault.vfs;
        let prefix = category.map_prefix();
        let room = authoring::map_room(&prefix).ok_or_else(|| AUTHOR_SCHEDULED.to_owned())?;
        let listed: Vec<u32> = registry.maps.keys().filter(|key| key.category == *category).map(|key| key.map).collect();
        let source = listed.iter().min().map(|map| GlobalMapId { category: category.clone(), map: *map }).ok_or_else(|| AUTHOR_MISSING.to_owned())?;
        let held = registry.addresses.get(&source).ok_or_else(|| AUTHOR_MISSING.to_owned())?;
        let next = self.upcoming.get(category).copied().unwrap_or_else(|| authoring::next_after(&listed));

        if next >= room {
            return Err(AUTHOR_FULL.to_owned());
        }

        let drawn = held
            .data_file
            .as_deref()
            .and_then(|name| read_named(vfs, name))
            .and_then(|table| survey(vfs, &prefix, &table).layout)
            .is_some_and(authoring::drawn_by_layout);

        if drawn {
            return Err(AUTHOR_DRAWN.to_owned());
        }

        let making = making(sources, focus, &source, held, 0, true, next).ok_or_else(|| AUTHOR_MISSING.to_owned())?;

        if vfs.find(making.data_file.as_str()).is_some() {
            return Err(AUTHOR_TANGLED.to_owned());
        }

        let made = GlobalMapId { category: category.clone(), map: next };
        let address = MapAddress {
            global: Some(making.global),
            name_file: Some(Box::from(making.name_file.as_str())),
            data_file: Some(Box::from(making.data_file.as_str())),
        };
        let blank = authoring::blank_map_data(0, 0);
        let charted = Charted { address, plate: making.plate.clone(), map_plate: making.map_plate.clone() };

        self.tracts.insert(
            made.clone(),
            Tract { next: 1, room: authoring::stage_room(&prefix, &String::from_utf8_lossy(&blank)), charted: Some(charted) },
        );
        self.upcoming.insert(category.clone(), next + 1);
        self.groups.insert((category.clone(), group), made);

        Ok(Draft { fresh: fresh(category, &making), making })
    }
}

pub fn plan(sources: &Sources<'_>, focus: &Focus, target_mod: &str, wanted: &[Wanted]) -> Vec<Result<Draft, String>> {
    if focus.active_mod.as_deref() != Some(target_mod) {
        return wanted.iter().map(|_| Err(AUTHOR_INACTIVE.to_owned())).collect();
    }

    let mut desk = Authoring::default();

    wanted
        .iter()
        .map(|want| match want {
            Wanted::Stage(map) => desk.stage(sources, focus, map),
            Wanted::Map { category, group } => match desk.groups.get(&(category.clone(), *group)).cloned() {
                Some(map) => desk.stage(sources, focus, &map),
                None => desk.map(sources, focus, category, *group),
            },
        })
        .collect()
}

pub fn build(drafts: Vec<Result<Draft, String>>, vfs: &Vfs) -> Vec<Result<Fresh, String>> {
    let mut failed: HashSet<String> = HashSet::new();

    drafts
        .into_iter()
        .map(|draft| {
            let Draft { fresh, making } = draft?;

            if failed.contains(&making.data_file) {
                warn!(file = making.ground, "Skipped a new stage, an earlier one in its map was not written");

                return Err(AUTHOR_FAILED.to_owned());
            }

            if !make(&making, vfs) {
                warn!(file = making.ground, "A new stage for an import was not written");
                failed.insert(making.data_file);

                return Err(AUTHOR_FAILED.to_owned());
            }

            Ok(fresh)
        })
        .collect()
}

fn written(making: &Making, vfs: &Vfs, mod_name: &str, seat: Option<(u32, usize)>) -> bool {
    for (name, bytes) in authored(making, seat.unwrap_or_default()) {
        let Ok(path) = mods::lodge(vfs, mod_name, &name, &bytes) else {
            warn!(name, "Could not write a new stage file into the mod");

            return false;
        };

        publish(vfs, mod_name, &path);
    }

    if making.whole_map {
        return option_row(making, vfs, true) && name_seated(making, vfs, true);
    }

    data_row(making, vfs, true, seat) && name_seated(making, vfs, true)
}

pub fn unmake(making: &Making, vfs: &Vfs) -> bool {
    let mount = making.mount();
    let seat = read_named(vfs, &making.data_file).and_then(|table| authoring::layout_of(&table));

    if !making.whole_map && !making.tallied && !shrunk(making, vfs, mount, seat) {
        return false;
    }

    let held = match making.whole_map {
        true => vec![making.map_plate.clone(), making.data_file.clone()],
        false => vec![
            making.plate.clone(),
            authoring::cut_name(&making.plate),
            making.ground.clone(),
        ],
    };

    for name in held {
        let Some(path) = vfs.rooted(mount, &name) else { continue };

        if let Err(err) = vfs.remove(&path) {
            warn!(path = %path.display(), "Could not remove a file: {}", err);

            continue;
        }

        vfs.retract(mount, &path);
    }

    if making.whole_map {
        if let Some((layout, _)) = seat {
            retire(vfs, mount, layout);
        }

        return option_row(making, vfs, false) && name_seated(making, vfs, false);
    }

    data_row(making, vfs, false, None) && name_seated(making, vfs, false)
}

fn seat_layout(making: &Making, vfs: &Vfs, mod_name: &str) -> Option<(u32, usize)> {
    let Some((layout, section)) = read_named(vfs, &making.source_data).and_then(|table| authoring::layout_of(&table))
    else {
        warn!(file = making.source_data, "The map table names no layout to count its stages from");

        return None;
    };

    let name = stage_files::layout_file(layout);

    let Some(path) = vfs.find(name.as_str()) else {
        warn!(file = name, "The layout a map counts its stages from is missing");

        return None;
    };

    let source = read_text(vfs, &path)?;

    let Some(counted) = authoring::section_len(&source, section) else {
        warn!(file = name, section, "The layout has no section for this map");

        return None;
    };

    if making.whole_map {
        return fork(vfs, mod_name, layout, &source, section, 1);
    }

    let wanted = counted.max(making.stage as usize + 1);

    if !owned(vfs, mod_name, &name) {
        return fork(vfs, mod_name, layout, &source, section, wanted);
    }

    if counted < wanted {
        let grown = authoring::resized_layout(&source, section, wanted)?;

        if !rewrite(vfs, &path, &grown) {
            return None;
        }
    }

    Some((layout, section))
}

fn fork(vfs: &Vfs, mod_name: &str, layout: u32, source: &str, section: usize, stages: usize) -> Option<(u32, usize)> {
    let body = authoring::forked_layout(source, section, stages)?;

    let Some(fresh) = next_layout(vfs) else {
        warn!("Every map layout number is taken");

        return None;
    };

    let (images, art) = staged(vfs, Some(mod_name), stage_files::MAP_IMAGES)?;
    let row = authoring::borrowed_art(&art, layout, fresh);

    let path = mods::lodge(vfs, mod_name, &stage_files::layout_file(fresh), body.as_bytes())
        .inspect_err(|err| warn!(layout = fresh, "Could not write a map layout into the mod: {}", err))
        .ok()?;

    publish(vfs, mod_name, &path);

    rewrite(vfs, &images, &authoring::with_art(&art, fresh, &row)).then_some((fresh, 0))
}

fn shrunk(making: &Making, vfs: &Vfs, mount: &str, seat: Option<(u32, usize)>) -> bool {
    let Some((layout, section)) = seat else {
        return true;
    };

    let name = stage_files::layout_file(layout);

    let Some(path) = vfs.find(name.as_str()) else {
        return true;
    };

    let Some(source) = read_text(vfs, &path) else {
        return false;
    };

    let Some(counted) = authoring::section_len(&source, section) else {
        return true;
    };

    let stage = making.stage as usize;

    if stage >= counted {
        return true;
    }

    if !owned(vfs, mount, &name) || stage + 1 != counted {
        warn!(file = name, stage, "The game counts this stage from a layout this mount cannot shorten");

        return false;
    }

    authoring::resized_layout(&source, section, stage).is_some_and(|body| rewrite(vfs, &path, &body))
}

fn retire(vfs: &Vfs, mount: &str, layout: u32) {
    let name = stage_files::layout_file(layout);

    if !owned(vfs, mount, &name) || next_layout(vfs) != Some(layout + 1) {
        return;
    }

    let Some(path) = vfs.rooted(mount, &name) else {
        return;
    };

    if let Err(err) = vfs.remove(&path) {
        warn!(path = %path.display(), "Could not remove a map layout: {}", err);

        return;
    }

    vfs.retract(mount, &path);

    if let Some((images, art)) = staged(vfs, Some(mount), stage_files::MAP_IMAGES) {
        rewrite(vfs, &images, &authoring::without_art(&art, layout));
    }
}

fn owned(vfs: &Vfs, mount: &str, name: &str) -> bool {
    vfs.rooted(mount, name).is_some() && vfs.rooted(architecture::GAME, name).is_none()
}

fn next_layout(vfs: &Vfs) -> Option<u32> {
    (0..authoring::LAYOUT_CEILING).find(|layout| vfs.find(stage_files::layout_file(*layout).as_str()).is_none())
}

fn publish(vfs: &Vfs, mount: &str, path: &Path) {
    if let Err(err) = vfs.publish(mount, path) {
        warn!(path = %path.display(), "Wrote a file the index would not take: {}", err);
    }
}

fn read_text(vfs: &Vfs, path: &Path) -> Option<String> {
    vfs.read(path)
        .inspect_err(|err| warn!(path = %path.display(), "Could not read a table: {}", err))
        .ok()
        .map(|bytes| common::scrub(&bytes))
}

pub fn read_named(vfs: &Vfs, name: &str) -> Option<String> {
    vfs.find(name).and_then(|path| read_text(vfs, &path))
}

fn staged(vfs: &Vfs, target_mod: Option<&str>, name: &str) -> Option<(PathBuf, String)> {
    let path = match target_mod {
        Some(mod_name) => {
            let source = vfs.find(name)?;

            let path = mods::ensure_as(vfs, mod_name, &source, name)
                .inspect_err(|err| warn!(name, "Could not stage a table into the mod: {}", err))
                .ok()?;

            publish(vfs, mod_name, &path);

            path
        }
        None => vfs.rooted(architecture::GAME, name)?,
    };

    let body = read_text(vfs, &path)?;

    Some((path, body))
}

fn rewrite(vfs: &Vfs, path: &Path, body: &str) -> bool {
    vfs.write(path, body.as_bytes())
        .inspect_err(|err| warn!(path = %path.display(), "Could not write a table: {}", err))
        .is_ok()
}

fn data_row(making: &Making, vfs: &Vfs, adding: bool, seat: Option<(u32, usize)>) -> bool {
    let Some((path, body)) = staged(vfs, making.target_mod.as_deref(), &making.data_file) else {
        return false;
    };

    let at = MAP_HEADER_LINES + making.stage as usize;

    let body = match adding {
        true => authoring::with_line(&body, at, &authoring::blank_stage_row()),
        false => authoring::without_line(&body, at),
    };

    let body = match (making.tallied, seat) {
        (true, _) => {
            let count = making.stage + u32::from(adding);

            authoring::with_cell(&body, ',', 1, 0, &count.to_string())
        }
        (false, Some((layout, section))) => authoring::with_layout(&body, layout, section),
        (false, None) => body,
    };

    rewrite(vfs, &path, &body)
}

fn name_seat(making: &Making, body: &str, delimiter: char) -> usize {
    names::stage_name_rows(body, delimiter)
        .get(&making.name_key)
        .copied()
        .unwrap_or(making.name_key as usize)
}

fn name_seated(making: &Making, vfs: &Vfs, adding: bool) -> bool {
    let copies = vfs.copies(&making.name_file);

    if copies.is_empty() {
        return name_seated_in(making, vfs, adding, &making.name_file);
    }

    let seated: Vec<bool> = copies.iter().map(|file| name_seated_in(making, vfs, adding, file)).collect();

    seated.into_iter().all(|done| done)
}

fn name_seated_in(making: &Making, vfs: &Vfs, adding: bool, file: &str) -> bool {
    let Some((path, body)) = staged(vfs, making.target_mod.as_deref(), file) else {
        return false;
    };

    let delimiter = prose::separator(file);
    let at = name_seat(making, &body, delimiter);

    let body = match (adding, making.story) {
        (true, true) => authoring::with_line(&body, at, &making.label),
        (false, true) => authoring::blanked_line(&body, at),
        (true, false) => {
            authoring::with_cell(&body, delimiter, at, making.name_cell, &making.label)
        }
        (false, false) if making.whole_map => authoring::without_line(&body, at),
        (false, false) => authoring::without_cell(&body, delimiter, at, making.name_cell),
    };

    rewrite(vfs, &path, &body)
}

fn option_row(making: &Making, vfs: &Vfs, adding: bool) -> bool {
    let Some((path, body)) = staged(vfs, making.target_mod.as_deref(), stage_files::MAP_OPTION) else {
        return false;
    };

    let found = authoring::line_of(&body, ',', 0, making.global);

    let body = match (adding, found) {
        (true, Some(_)) => return true,
        (true, None) => {
            let crowns = authoring::crowns_of(&body, making.source_global);

            authoring::appended(&body, ',', &authoring::blank_map_option(making.global, crowns))
        }
        (false, Some(at)) => authoring::without_line(&body, at),
        (false, None) => return true,
    };

    rewrite(vfs, &path, &body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed(whole_map: bool) -> Making {
        Making {
            target_mod: Some("MyMod".to_owned()),
            unlocked: false,
            map: 3,
            stage: 0,
            global: 3003,
            whole_map,
            ground: "stageRV003_00.csv".to_owned(),
            data_file: "MapStageDataV_003.csv".to_owned(),
            source_data: "MapStageDataV_002.csv".to_owned(),
            source_global: 3002,
            tallied: false,
            name_file: "StageName_RV.csv".to_owned(),
            plate: "mapsn003_00_v_en.png".to_owned(),
            map_plate: "mapname003_v_en.png".to_owned(),
            name_key: 3,
            name_cell: 0,
            story: false,
            vanilla: false,
            label: "Stage 00".to_owned(),
        }
    }

    fn names(made: &[(String, Vec<u8>)]) -> Vec<&str> {
        made.iter().map(|(name, _)| name.as_str()).collect()
    }

    // The engine faults on a missing asset, so a new stage has to reach disk with its plate,
    // its cut and its battleground -- never a row in one table and nothing else.
    #[test]
    fn a_new_stage_writes_every_file_it_needs() {
        let made = authored(&seed(false), (56, 0));

        assert_eq!(
            names(&made),
            vec!["mapsn003_00_v_en.png", "mapsn003_00_v_en.imgcut", "stageRV003_00.csv"],
        );

        assert!(made.iter().all(|(_, bytes)| !bytes.is_empty()), "no placeholder may be empty");
    }

    // A map is born holding its first stage: a table with no stage rows is an EmptyFile to
    // codex, and a map with no battleground never reaches the list at all.
    #[test]
    fn a_new_map_writes_its_own_files_and_its_first_stage() {
        let made = authored(&seed(true), (56, 0));

        assert_eq!(
            names(&made),
            vec![
                "mapname003_v_en.png",
                "MapStageDataV_003.csv",
                "mapsn003_00_v_en.png",
                "mapsn003_00_v_en.imgcut",
                "stageRV003_00.csv",
            ],
        );

        let table = made.iter().find(|(name, _)| name == "MapStageDataV_003.csv").map(|(_, bytes)| String::from_utf8_lossy(bytes));

        assert_eq!(table.and_then(|body| authoring::layout_of(&body)), Some((56, 0)), "the table counts its stages from the fresh layout");
    }
}
