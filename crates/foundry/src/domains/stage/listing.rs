use std::collections::{HashMap, HashSet};

use codex::chapter::Category;
use codex::chapter::map::{named_maps, MapCount, MapLayout, StageCount};
use codex::chapter::stage::MapStageDataHeader;
use tracing::debug;

use crate::Vfs;

use super::files;
use super::{GlobalMapId, GlobalStageId, StageRegistry};

#[derive(Default)]
struct Held {
    named: HashMap<Category, usize>,
    layouts: HashMap<u32, Option<MapLayout>>,
}

pub fn hidden(vfs: &Vfs, registry: &StageRegistry) -> HashSet<GlobalStageId> {
    let mut held = Held::default();
    let mut hidden = HashSet::new();

    for (id, map) in &registry.maps {
        let Some(limit) = limit(vfs, id, &mut held) else { continue };

        for stage in map.stages.iter().filter(|stage| usize::try_from(**stage).is_ok_and(|stage| stage >= limit)) {
            hidden.insert(GlobalStageId { category: id.category.clone(), map: id.map, stage: *stage });
        }
    }

    debug!(stages = hidden.len(), "Stages the game would not list");

    hidden
}

fn limit(vfs: &Vfs, id: &GlobalMapId, held: &mut Held) -> Option<usize> {
    let category = &id.category;

    if category.map_count() == MapCount::Named {
        let listed = *held.named.entry(category.clone()).or_insert_with(|| named(vfs, category));

        if usize::try_from(id.map).is_ok_and(|map| map >= listed) {
            debug!(map = %category.map_prefix(), id = id.map, listed, "The game's map list ends before this map");
            return Some(0);
        }
    }

    match category.stage_count() {
        StageCount::Chapter | StageCount::Pool | StageCount::Unread => None,
        StageCount::Tally => Some(header(vfs, id).map_or(0, |table| usize::try_from(table.map_pattern).unwrap_or(0))),
        StageCount::Layout => Some(header(vfs, id).and_then(|table| laid_out(vfs, &table, held)).unwrap_or_else(|| {
            debug!(map = %category.map_prefix(), id = id.map, "The map's layout or its section is missing, which the game throws on");
            0
        })),
    }
}

fn named(vfs: &Vfs, category: &Category) -> usize {
    vfs.copies(&category.map_names()).iter().filter_map(|name| vfs.load(name)).map(named_maps).max().unwrap_or(0)
}

fn header(vfs: &Vfs, id: &GlobalMapId) -> Option<MapStageDataHeader> {
    let table = id.category.stage_table(id.map);
    let bytes = vfs.load(&table);

    if bytes.is_none() {
        debug!(table, "The game reads no stage table for this map");
    }

    bytes.map(|bytes| MapStageDataHeader::parse(&bytes, None))
}

fn laid_out(vfs: &Vfs, table: &MapStageDataHeader, held: &mut Held) -> Option<usize> {
    let layout = u32::try_from(table.map_number).ok()?;
    let parsed = held.layouts.entry(layout).or_insert_with(|| vfs.load(&files::layout_file(layout)).map(MapLayout::parse));

    parsed.as_ref()?.stage_count(table.map_pattern)
}
