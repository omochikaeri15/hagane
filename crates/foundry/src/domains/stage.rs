pub mod authoring;
pub mod continuation;
pub mod cost;
pub mod filter;
pub mod fixedlineup;
mod listing;
pub mod lottery;
pub mod materials;
pub mod names;
pub mod navigate;
pub mod peaks;
pub mod files;
#[cfg(feature = "import")]
pub(crate) mod patterns;
pub mod restrictions;
pub mod scanner;
pub mod sheet;
pub mod treasure;
pub mod waiter;

use std::collections::{HashMap, HashSet};

use codex::cat::unit::UnitBuy;
use codex::chapter::Category;
use codex::chapter::map::LockSkipDataEntry;
use codex::chapter::stage::ScatCpuSetting;
pub use codex::chapter::Map;
pub use codex::chapter::Stage;
use serde::{Deserialize, Serialize};
use tracing::{instrument, trace};

use crate::domains::enemy::scanner::EnemyEntry;

pub use listing::hidden;

#[derive(Debug, Clone, Hash, Eq, PartialEq, Deserialize, Serialize)]
pub struct GlobalMapId {
    pub category: Category,
    pub map: u32,
}

#[derive(Debug, Clone, Hash, Eq, PartialEq, Deserialize, Serialize)]
pub struct GlobalStageId {
    pub category: Category,
    pub map: u32,
    pub stage: u32,
}

impl GlobalStageId {
    pub fn code(&self) -> String {
        format!("{}{:03}-{:02}", self.category.map_prefix(), self.map, self.stage)
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct StageRegistry {
    pub maps: HashMap<GlobalMapId, Map>,
    pub stages: HashMap<GlobalStageId, Stage>,
    pub grounds: HashMap<GlobalStageId, Box<str>>,
    pub addresses: HashMap<GlobalMapId, MapAddress>,
}

impl StageRegistry {
    pub fn conceal(&mut self, hidden: &HashSet<GlobalStageId>) {
        if hidden.is_empty() {
            return;
        }

        self.stages.retain(|id, _| !hidden.contains(id));
        self.grounds.retain(|id, _| !hidden.contains(id));

        for (id, map) in &mut self.maps {
            map.stages.retain(|stage| !hidden.contains(&GlobalStageId { category: id.category.clone(), map: id.map, stage: *stage }));
        }

        let emptied: Vec<GlobalMapId> = self.maps.iter().filter(|(_, map)| map.stages.is_empty()).map(|(id, _)| id.clone()).collect();

        for id in emptied {
            self.maps.remove(&id);
            self.addresses.remove(&id);
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct MapAddress {
    pub global: Option<u32>,
    pub name_file: Option<Box<str>>,
    pub data_file: Option<Box<str>>,
}

#[derive(Default)]
pub struct StageDataState {
    pub registry: StageRegistry,
    pub search_query: String,
    pub selected_category: Option<Category>,
    pub selected_map: Option<GlobalMapId>,
    pub selected_stage: Option<GlobalStageId>,

    pub enemy_registry: HashMap<u32, EnemyEntry>,
    pub enemy_name_registry: Vec<String>,
    pub drop_chara_registry: HashMap<u32, u32>,
    pub unit_buy_registry: HashMap<u32, UnitBuy>,
    pub cat_name_registry: HashMap<u32, Vec<String>>,
    pub lock_skip_registry: HashMap<u32, LockSkipDataEntry>,
    pub scat_cpu_setting: ScatCpuSetting,
}

impl StageDataState {
    #[instrument(level = "trace", skip(self, extracted))]
    pub fn sync_enemies(&mut self, extracted: &[EnemyEntry]) {
        trace!("Syncing {} enemies to stage registry", extracted.len());

        self.enemy_registry = extracted
            .iter()
            .map(|enemy| (enemy.id, enemy.clone()))
            .collect();
    }
}