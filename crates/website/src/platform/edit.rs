use serde::{Deserialize, Serialize};

use foundry::domains::cat::scanner::CatEntry;
use foundry::domains::enemy::scanner::EnemyEntry;
use foundry::domains::settings::ScannerConfig;
use foundry::domains::stage::{GlobalMapId, GlobalStageId, StageRegistry};
use foundry::systems::editor::panel::View;

use super::mods::Mounted;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum EditCommand {
    Open { config: ScannerConfig },
    Search(String),
    Activate(u32),
    Window { from: u32, count: u32 },
    Edit,
    Sync,
    Close,
    Changed { id: u32, value: String },
    Toggled(u32),
    Picked { id: u32, at: u32 },
    Pressed(u32),
    Dragged { id: u32, across: i32, down: i32 },
    Rolled { id: u32, by: i32 },
    Moved { id: u32, from: u32, to: u32 },
    Sized { id: u32, across: u32, down: u32 },
    Lapsed,
    Offer { aimed: Vec<Aimed>, sight: Sight },
    Enter(u32, bool),
    Place(u32),
    Remove(u32),
    Rig(Sight),
    PlaceFile(Box<str>),
    RemoveFile(Box<str>),
    Making(Sight),
    Make { sight: Sight, slot: Slot },
    Upload { id: u32, file: u32 },
    Bcu(BcuCommand),
    Stored { name: Box<str>, bytes: Vec<u8> },
    Dropped { name: Box<str> },
    Settled,
    Restore,
    Finish,
    Append { config: ScannerConfig },
    Audit { config: ScannerConfig },
    Settle { added: bool, suggested: bool, removed: bool },
    End,
    Merge { file: u32 },
    Pick { row: u32, column: u32, theirs: bool, reach: Reach },
    Flip(u32),
    Take { theirs: bool },
    Join,
    Part,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Aimed {
    CatAttributes,
    CatLevels,
    CatForms,
    CatTalents,
    CatCombo(u32),
    CatCombos,
    CatComboless,
    CatIcon,
    CatBanners,
    CatExplanation,
    EnemyAttributes,
    EnemyIcon,
    EnemyName,
    EnemyDescription,
    StageGround,
    StageData,
    MapDrops,
    StageDrops,
    MapBanner,
    StageBanner,
    MapName,
    StageName,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sight {
    pub cat: Option<u32>,
    pub form: u32,
    pub enemy: Option<u32>,
    pub map: Option<GlobalMapId>,
    pub stage: Option<GlobalStageId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Slot {
    AddStage,
    AddMap,
    DropStage,
    DropMap,
}

impl Slot {
    pub fn adds(self) -> bool {
        matches!(self, Slot::AddStage | Slot::AddMap)
    }

    pub fn noun(self) -> &'static str {
        match self {
            Slot::AddStage | Slot::DropStage => "stage",
            Slot::AddMap | Slot::DropMap => "map",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Fate {
    Ready,
    Shipped,
    Barred(Box<str>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Made {
    pub slot: Slot,
    pub subject: Box<str>,
    pub fate: Fate,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Offered {
    pub leaf: u32,
    pub title: Box<str>,
    pub label: Option<Box<str>>,
    pub entry: Option<Box<str>>,
    pub file: Box<str>,
    pub maker: Maker,
    pub picture: bool,
    pub owned: bool,
    pub sourced: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reel {
    pub title: Option<Box<str>>,
    pub file: Box<str>,
    pub owned: bool,
    pub sourced: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Maker {
    #[default]
    None,
    Sprite,
    Text,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reach {
    #[default]
    Cell,
    Row,
    Column,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Piece {
    pub text: String,
    pub column: Option<u32>,
    pub picked: bool,
    pub clash: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum MergeBody {
    Gap(String),
    Same(String),
    Only { row: u32, theirs: bool, text: String, kept: bool },
    Pair { row: u32, theirs: bool, pieces: Vec<Piece> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MergeLine {
    pub number: Option<u32>,
    pub body: MergeBody,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MergeView {
    pub title: String,
    pub whole: Option<(u64, u64)>,
    pub lines: Vec<MergeLine>,
    pub mine: bool,
    pub theirs: bool,
    pub pending: bool,
    pub failed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stroke {
    Kept,
    Added,
    Suggested,
    Removed,
    Gap,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AuditLine {
    pub number: Option<u32>,
    pub stroke: Stroke,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AuditView {
    pub title: String,
    pub lines: Vec<AuditLine>,
    pub added: u32,
    pub suggested: u32,
    pub removed: u32,
    pub failed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Verdict {
    pub note: String,
    pub passed: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tint {
    #[default]
    Same,
    Changed,
    Added,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FinderRow {
    pub label: Box<str>,
    pub depth: u16,
    pub folder: bool,
    pub open: bool,
    pub picked: bool,
    pub tint: Tint,
    pub trunks: u64,
    pub last: bool,
    pub first: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FinderView {
    pub title: Box<str>,
    pub note: Box<str>,
    pub hint: Box<str>,
    pub action: Box<str>,
    pub empty: Box<str>,
    pub total: u32,
    pub from: u32,
    pub rows: Vec<FinderRow>,
    pub can_edit: bool,
    pub can_sync: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum BcuCommand {
    Open { file: u32, config: ScannerConfig },
    Unlock(String),
    Aim { row: u32, typed: String },
    Focus(u32),
    Fill,
    Clear,
    Import,
    Leave,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoardLine {
    pub kind: Box<str>,
    pub name: Box<str>,
    pub hint: Box<str>,
    pub typed: String,
    pub status: String,
    pub passed: Option<bool>,
    pub open: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoardNote {
    pub text: String,
    pub grave: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BoardView {
    pub title: String,
    pub locked: bool,
    pub wrong: bool,
    pub lines: Vec<BoardLine>,
    pub current: Option<u32>,
    pub notes: Vec<BoardNote>,
    pub prompt: String,
    pub alert: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Changed {
    pub names: Vec<Box<str>>,
    pub mount: Option<Mounted>,
    pub kept: bool,
    pub cats: bool,
    pub enemies: bool,
    pub stages: bool,
    pub images: bool,
    pub patch: Patch,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Patch {
    pub cats: Vec<(u32, Option<CatEntry>)>,
    pub cat_width: usize,
    pub enemies: Vec<(u32, Option<EnemyEntry>)>,
    pub enemy_width: usize,
    pub maps: Vec<(GlobalMapId, StageRegistry)>,
}

impl PartialEq for Patch {
    fn eq(&self, other: &Self) -> bool {
        self.blank() && other.blank()
    }
}

impl Patch {
    pub fn blank(&self) -> bool {
        self.cats.is_empty() && self.enemies.is_empty() && self.maps.is_empty()
    }

    pub fn cats(&self, list: &mut Vec<CatEntry>) {
        for (id, entry) in &self.cats {
            match (list.iter().position(|held| held.id == *id), entry) {
                (Some(at), Some(entry)) => list[at] = entry.clone(),
                (Some(at), None) => drop(list.remove(at)),
                (None, Some(entry)) => list.insert(list.partition_point(|held| held.id < *id), entry.clone()),
                (None, None) => {}
            }
        }

        if list.first().is_some_and(|held| held.id_width != self.cat_width) {
            list.iter_mut().for_each(|held| held.id_width = self.cat_width);
        }
    }

    pub fn enemies(&self, list: &mut Vec<EnemyEntry>) {
        for (id, entry) in &self.enemies {
            match (list.iter().position(|held| held.id == *id), entry) {
                (Some(at), Some(entry)) => list[at] = entry.clone(),
                (Some(at), None) => drop(list.remove(at)),
                (None, Some(entry)) => list.insert(list.partition_point(|held| held.id < *id), entry.clone()),
                (None, None) => {}
            }
        }

        if list.first().is_some_and(|held| held.id_width != self.enemy_width) {
            list.iter_mut().for_each(|held| held.id_width = self.enemy_width);
        }
    }

    pub fn maps(&self, registry: &mut StageRegistry) {
        for (map, rebuilt) in &self.maps {
            registry.stages.retain(|id, _| id.category != map.category || id.map != map.map);
            registry.grounds.retain(|id, _| id.category != map.category || id.map != map.map);
            registry.maps.remove(map);
            registry.addresses.remove(map);
            registry.maps.extend(rebuilt.maps.iter().map(|(id, held)| (id.clone(), held.clone())));
            registry.stages.extend(rebuilt.stages.iter().map(|(id, held)| (id.clone(), held.clone())));
            registry.grounds.extend(rebuilt.grounds.iter().map(|(id, held)| (id.clone(), held.clone())));
            registry.addresses.extend(rebuilt.addresses.iter().map(|(id, held)| (id.clone(), held.clone())));
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EditState {
    pub finder: Option<FinderView>,
    pub form: Option<View>,
    pub extent: (f32, f32),
    pub offers: Option<Vec<Offered>>,
    pub makes: Option<Vec<Made>>,
    pub rig: Option<Vec<Reel>>,
    pub refused: Option<Box<str>>,
    pub changed: Option<Changed>,
    pub audit: Option<AuditView>,
    pub merge: Option<MergeView>,
    pub verdict: Option<Verdict>,
    pub board: Option<BoardView>,
}

#[cfg(test)]
mod tests {
    use codex::chapter::Category;

    use super::*;

    fn stage(map: u32, stage: u32) -> GlobalStageId {
        GlobalStageId { category: Category::StoriesOfLegend, map, stage }
    }

    #[test]
    fn a_map_patch_replaces_that_map_and_no_other() {
        let mut registry = StageRegistry::default();

        registry.grounds.insert(stage(0, 0), Box::from("old first"));
        registry.grounds.insert(stage(0, 1), Box::from("old second"));
        registry.grounds.insert(stage(1, 0), Box::from("neighbor"));

        // the rebuilt map lost its second stage and changed its first
        let mut rebuilt = StageRegistry::default();
        rebuilt.grounds.insert(stage(0, 0), Box::from("new first"));

        let patch = Patch { maps: vec![(GlobalMapId { category: Category::StoriesOfLegend, map: 0 }, rebuilt)], ..Patch::default() };
        patch.maps(&mut registry);

        assert_eq!(registry.grounds.get(&stage(0, 0)).map(Box::as_ref), Some("new first"));
        assert!(!registry.grounds.contains_key(&stage(0, 1)));
        assert_eq!(registry.grounds.get(&stage(1, 0)).map(Box::as_ref), Some("neighbor"));
    }
}
