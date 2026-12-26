mod bcu;
mod extent;
mod figures;

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use js_sys::Uint8Array;
use tracing::{info, warn};
use wasm_bindgen::JsCast;
use web_sys::{File, FileReaderSync};

use codex::files::Localizable;
use emulator::runtime::VERSION;
use foundry::common::game;
use foundry::domains::mods::update::merge::{self, Conflict, Side};
use foundry::domains::mods::update::{self, Audit, Mark as Change, Picks, Shown, Summary};
use foundry::domains::settings::{EditorMode, ScannerConfig};
use foundry::systems::combat::NameBook;
use foundry::systems::editor::finder::{Catalog, Entry, Filter, Lead, Line, Shift, words};
use foundry::systems::editor::panel::{self, Action, Node, Panel, View};
use foundry::domains::cat::{animation as cat_animation, files as cat_files, scanner as cat_scanner};
use foundry::domains::enemy::{animation as enemy_animation, scanner as enemy_scanner};
use foundry::domains::stage::scanner::{self as stage_scanner, Touch};
use foundry::domains::stage::{GlobalMapId, GlobalStageId};
use foundry::systems::editor::figures::Subject;
use foundry::systems::editor::maker::{self, Offer, Offers};
use foundry::systems::editor::{Art, Focus, Mark, Pane, artwork, Pick, Reader, Realm, Sources, file_mark, file_reset, plans, prose, registry, tables, unused};
use foundry::systems::editor::figures as shared;
use foundry::{Evicted, Lazy, Loader, Vfs};

use crate::domains::stage::category;
use crate::mods::{self, MOD_KEY};
use crate::platform::edit::{Aimed, AuditLine, AuditView, Changed, EditCommand, EditState, Fate, FinderRow, FinderView, Made, MergeBody, MergeLine, MergeView, Maker, Offered, Patch, Piece, Reach, Reel, Sight, Slot, Stroke, Tint, Verdict};
use crate::platform::mods::Mounted;
use crate::protocol::Reply;
use crate::worker::{self, Engine, Scanned};

use figures::Figured;

const UNMOUNTED: &str = "Enable this mod to edit it";
const UNOPENED: &str = "This entry could not be opened";
const UNWRITTEN: &str = "The change could not be saved";
const UNSYNCED: &str = "This entry could not be synced";
const UNMADE: &str = "That could not be done, check the log";
const BANNERS_TITLE: &str = "Banners";
const VALUES: EditorMode = EditorMode::Resolved;
const UNREMOVED: &str = "This file could not be deleted";
const GAME_KEY: &str = "game";
const PROSE_AIM: u32 = u32::MAX;
const FIRST_WINDOW: usize = 96;
const AUDIT_CONTEXT: usize = 3;
const GUEST_KEY: &str = "guest";
const IMAGE_SUFFIXES: [&str; 4] = [".png", ".imgcut", ".mamodel", ".maanim"];

const GUIDE_LEVELS: u16 = 64;

#[derive(Clone, Copy, Default)]
struct Guide {
    trunks: u64,
    last: bool,
    first: bool,
}

fn traced(lines: &[Line]) -> Vec<Guide> {
    let mut open = 0u64;
    let mut guides = vec![Guide::default(); lines.len()];

    for index in (0..lines.len()).rev() {
        let depth = lines[index].depth;
        let above = index.checked_sub(1).map(|prev| lines[prev].depth);
        let bit = 1u64 << depth.min(GUIDE_LEVELS - 1);

        guides[index] = Guide { trunks: open >> 1 & (bit - 1), last: open & bit == 0, first: above.is_some_and(|above| above + 1 == depth) };
        open = open & (bit - 1) | bit;
    }

    guides
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Anchor {
    Cat(u32),
    Enemy(u32),
    Stage(GlobalStageId),
    Map(GlobalMapId),
}

enum Plan {
    Figures(shared::Plan),
    Prose(prose::Plan),
}

enum Draft {
    Figures(Box<Figured>),
    Prose(Box<prose::Draft>),
    Panel(Box<dyn Panel>),
}

impl Draft {
    fn load(plan: Plan, cat: Option<u32>, vfs: &Vfs) -> Option<Self> {
        match plan {
            Plan::Figures(plan) => shared::Draft::load(plan, vfs).filter(|draft| !draft.is_empty()).map(|draft| Self::Figures(Box::new(Figured::new(draft, cat)))),
            Plan::Prose(plan) => prose::Draft::load(plan, vfs).map(|draft| Self::Prose(Box::new(draft))),
        }
    }

    fn settle(&mut self, vfs: &Vfs) {
        if let Self::Figures(held) = self {
            held.finish(vfs);
        }
    }

    fn act(&mut self, vfs: &Vfs, action: Action) {
        match (self, action) {
            (Self::Panel(panel), action) => panel.act(vfs, action),
            (Self::Figures(held), action) => held.act(vfs, action),
            (Self::Prose(draft), Action::Typed(id, value)) => {
                draft.edit(id as usize, value);
                draft.persist_now(vfs);
            }
            (Self::Prose(draft), Action::Picked(PROSE_AIM, at)) => {
                if let Some(row) = draft.plan.rows.get(at).copied().filter(|row| *row != draft.plan.row) {
                    draft.persist_now(vfs);

                    if let Some(aimed) = prose::Draft::load(prose::Plan { row, ..draft.plan.clone() }, vfs) {
                        **draft = aimed;
                    }
                }
            }
            (Self::Prose(_), _) => {}
        }
    }

    fn restore(&mut self, vfs: &Vfs) {
        match self {
            Self::Figures(held) => held.restore(vfs),
            Self::Prose(draft) => draft.restore(vfs),
            Self::Panel(panel) => {
                panel.restore(vfs);
            }
        }
    }

    fn persist(&mut self, vfs: &Vfs) {
        match self {
            Self::Figures(held) => held.draft.persist_now(vfs),
            Self::Prose(draft) => draft.persist_now(vfs),
            Self::Panel(_) => {}
        }
    }

    fn view(&self, sources: &Sources<'_>) -> View {
        match self {
            Self::Figures(held) => held.view(sources),
            Self::Prose(draft) => worded(draft),
            Self::Panel(panel) => panel.view(),
        }
    }
}

fn worded(draft: &prose::Draft) -> View {
    let subject = draft.plan.subject;
    let mut rows: Vec<Node> = subject.notice().map(|words| Node::remark(words).tag("mid")).into_iter().collect();

    if draft.plan.rows.len() > 1 {
        let held: Vec<String> = draft.plan.rows.iter().map(|row| draft.aim(*row).to_string()).collect();

        rows.push(Node::pick(PROSE_AIM, held, draft.plan.rows.iter().position(|row| *row == draft.row)).tag("fill word"));
    }

    rows.extend(subject.labels().iter().enumerate().map(|(index, label)| Node::input(index as u32, draft.fields.get(index).cloned().unwrap_or_default()).hinted(*label).tag("word")));

    let body = Node::column(vec![Node::scroll(vec![Node::column(rows).tag("loose")]).tag("words"), Node::row(vec![Node::sync().tag("narrow")]).tag("wfoot")]).tag("flush fshell");

    View { title: draft.plan.label.clone(), family: "prose".to_owned(), failed: draft.failed, body: Some(body), ..View::default() }
}

struct Held {
    expanded: Vec<String>,
    collapsed: Vec<String>,
    picked: Option<Lead>,
}

struct Desk {
    config: ScannerConfig,
    scans: Scanned,
    names: Arc<NameBook>,
    localizable: Localizable,
    catalog: Catalog,
    filter: Filter,
    lines: Vec<Line>,
    guides: Vec<Guide>,
    query: String,
    expanded: HashSet<u32>,
    collapsed: HashSet<u32>,
    picked: Option<u32>,
    marks: HashMap<u32, Mark>,
    window: (usize, usize),
    form: Option<Draft>,
    extent: (f32, f32),
    anchors: Option<HashMap<Anchor, Vec<u32>>>,
    owed: Option<(Vec<Box<str>>, Evicted)>,
    formed: Option<Pick>,
}

thread_local! {
    static DESK: RefCell<Option<Desk>> = const { RefCell::new(None) };
    static AUDITING: RefCell<Option<Session>> = const { RefCell::new(None) };
    static MERGING: RefCell<Option<Joining>> = const { RefCell::new(None) };
}

fn offered(pane: Pane) -> bool {
    matches!(pane, Pane::Figures(_) | Pane::Prose(_) | Pane::Unused) || panel::offered(pane)
}

fn spoken(engine: &Engine) -> (Arc<NameBook>, Localizable) {
    let vault = &engine.vault;
    let localizable = game::localizable(&vault.vfs);
    let names = if vault.vds.names.english(&vault.vfs) { vault.vds.names.plain(&vault.vfs) } else { vault.vds.names.book(&vault.vfs, &localizable) };

    (Arc::new(names), localizable)
}

impl Desk {
    fn sources<'a>(&'a self, engine: &'a Engine) -> Sources<'a> {
        Sources {
            vault: &engine.vault,
            cats: &self.scans.cats,
            enemies: &self.scans.enemies,
            registry: &self.scans.stages.registry,
            drops: &self.scans.stages.dictionaries.drop_chara_registry,
            cat_names: &self.scans.stages.dictionaries.cat_name_registry,
            names: &self.names,
            localizable: &self.localizable,
            category: category::display_name,
            order: category::sort_order,
        }
    }

    fn fresh(engine: &Engine, config: ScannerConfig, call: u32) -> Self {
        let scans = worker::scanned(engine, &config, call);
        let (names, localizable) = spoken(engine);
        let mut desk = Self {
            config,
            scans,
            names,
            localizable,
            catalog: Catalog::default(),
            filter: Filter::default(),
            lines: Vec::new(),
            guides: Vec::new(),
            query: String::new(),
            expanded: HashSet::new(),
            collapsed: HashSet::new(),
            picked: None,
            marks: HashMap::new(),
            window: (0, FIRST_WINDOW),
            form: None,
            extent: (0.0, 0.0),
            anchors: None,
            owed: None,
            formed: None,
        };

        desk.catalog = Catalog::build(&desk.sources(engine));
        desk.refilter();
        desk
    }

    fn refilter(&mut self) {
        self.filter = self.catalog.sift(&self.query, offered);
        self.picked = self.picked.filter(|leaf| self.filter.keeps(*leaf));
        self.relayout();
    }

    fn relayout(&mut self) {
        let searching = self.filter.searching();
        let (expanded, collapsed) = (&self.expanded, &self.collapsed);

        self.lines = self.catalog.lines(&self.filter, |id| if searching { !collapsed.contains(&id) } else { expanded.contains(&id) });
        self.guides = traced(&self.lines);
    }

    fn held(&self) -> Held {
        let keyed = |ids: &HashSet<u32>| -> Vec<String> { ids.iter().filter_map(|id| self.catalog.folder_key(*id)).collect() };

        Held { expanded: keyed(&self.expanded), collapsed: keyed(&self.collapsed), picked: self.picked.and_then(|leaf| self.catalog.lead(leaf)) }
    }

    fn adopt(&mut self, catalog: Catalog, held: Held) {
        self.catalog = catalog;
        self.anchors = None;

        let folders = self.catalog.folder_ids();
        let found = |keys: Vec<String>| -> HashSet<u32> { keys.iter().filter_map(|key| folders.get(key).copied()).collect() };

        self.expanded = found(held.expanded);
        self.collapsed = found(held.collapsed);
        self.picked = held.picked.and_then(|lead| self.catalog.follow(&lead, &folders));
        self.marks.clear();
        self.refilter();
    }

    fn anchored(&mut self) -> &HashMap<Anchor, Vec<u32>> {
        let catalog = &self.catalog;

        self.anchors.get_or_insert_with(|| {
            let mut held: HashMap<Anchor, Vec<u32>> = HashMap::new();

            for line in catalog.lines(&catalog.sift("", offered), |_| true) {
                let Entry::Leaf(leaf) = line.entry else {
                    continue;
                };
                let Some(pick) = catalog.pick(leaf) else {
                    continue;
                };
                let anchor = match (pick.cat, pick.enemy, pick.stage, pick.map) {
                    (Some(cat), ..) => Anchor::Cat(cat),
                    (None, Some(enemy), ..) => Anchor::Enemy(enemy),
                    (None, None, Some(stage), _) => Anchor::Stage(stage),
                    (None, None, None, Some(map)) => Anchor::Map(map),
                    (None, None, None, None) => continue,
                };

                held.entry(anchor).or_default().push(leaf);
            }

            held
        })
    }

    fn making(&self, engine: &Engine, sight: &Sight) -> Option<Offers> {
        let map = sight.map.clone()?;
        let focus = Focus {
            realm: Realm::Stages,
            cat: None,
            form: 0,
            enemy: None,
            category: Some(map.category.clone()),
            map: Some(map),
            stage: sight.stage.clone(),
            active_mod: Some(MOD_KEY.to_owned()),
            unlocked: false,
        };

        maker::offers(&self.sources(engine), &focus)
    }

    fn makes(&self, engine: &Engine, sight: &Sight) -> Vec<Made> {
        let Some(held) = self.making(engine, sight) else {
            return Vec::new();
        };
        let Offers { add_stage, drop_stage, add_map, drop_map } = held;

        [(Slot::AddStage, add_stage), (Slot::AddMap, add_map), (Slot::DropStage, drop_stage), (Slot::DropMap, drop_map)]
            .into_iter()
            .filter_map(|(slot, offer)| match offer {
                Offer::Hidden => None,
                Offer::Barred(bar) => Some(Made { slot, subject: Box::from(""), fate: Fate::Barred(Box::from(bar.notice())) }),
                Offer::Ready(made) if made.vanilla && !slot.adds() => Some(Made { slot, subject: made.subject().into_boxed_str(), fate: Fate::Shipped }),
                Offer::Ready(made) => Some(Made { slot, subject: made.subject().into_boxed_str(), fate: Fate::Ready }),
            })
            .collect()
    }

    fn rig(&self, engine: &Engine, sight: &Sight) -> Vec<Reel> {
        type Naming = fn(&str) -> Option<&'static str>;

        let vfs = &engine.vault.vfs;
        let found = match (sight.cat, sight.enemy) {
            (Some(id), _) => self.scans.cats.iter().find(|cat| cat.id == id).and_then(|cat| cat_animation::rig_files(cat, sight.form as usize, vfs)).map(|files| (files, cat_animation::motion_name as Naming)),
            (None, Some(id)) => self.scans.enemies.iter().find(|enemy| enemy.id == id).and_then(|enemy| enemy_animation::rig_files(enemy, vfs)).map(|files| (files, enemy_animation::motion_name as Naming)),
            (None, None) => None,
        };

        found.map_or_else(Vec::new, |(files, naming)| {
            tables::rig_titles(&files.anims, naming)
                .into_iter()
                .zip(files.names())
                .map(|(title, file)| Reel { title: title.map(String::into_boxed_str), owned: vfs.stored(MOD_KEY, &file).is_some(), sourced: vfs.stored(GAME_KEY, &file).is_some(), file: file.into_boxed_str() })
                .collect()
        })
    }

    fn offers(&mut self, engine: &Engine, aimed: &[Aimed], sight: &Sight) -> Vec<Offered> {
        let anchors: Vec<Anchor> = [sight.cat.map(Anchor::Cat), sight.enemy.map(Anchor::Enemy), sight.stage.clone().map(Anchor::Stage), sight.map.clone().map(Anchor::Map)].into_iter().flatten().collect();
        let held = self.anchored();
        let leaves: Vec<u32> = anchors.iter().filter_map(|anchor| held.get(anchor)).flatten().copied().collect();
        let form = sight.form as usize;
        let joined = sight.cat.and_then(|id| plans::combo_line(&self.sources(engine), id, form));
        let roll = match (sight.cat, aimed.iter().any(|aimed| matches!(aimed, Aimed::CatCombos | Aimed::CatComboless))) {
            (Some(id), true) => {
                let focus = Focus { realm: Realm::Cats, cat: Some(id), form, enemy: None, category: None, map: None, stage: None, active_mod: Some(MOD_KEY.to_owned()), unlocked: false };

                Some(plans::combo_roll(&self.sources(engine), &focus))
            }
            _ => None,
        };
        let carded = aimed.iter().any(|aimed| matches!(aimed, Aimed::CatCombo(_)));

        let mut listed: Vec<(Offered, bool, Option<usize>)> = Vec::new();

        for leaf in leaves {
            let offered = (|| {
                let pick = self.catalog.pick(leaf)?;
                let formed = pick.form == form;
                let kept = aimed.iter().any(|aimed| match (*aimed, pick.pane) {
                    (Aimed::CatAttributes, Pane::Figures(Subject::Cat)) => formed,
                    (Aimed::CatLevels, Pane::Figures(Subject::Curve)) => true,
                    (Aimed::CatForms, Pane::Figures(Subject::Buy)) => true,
                    (Aimed::CatTalents, Pane::Figures(Subject::Talents | Subject::Costs) | Pane::Prose(prose::Subject::TalentText)) => true,
                    (Aimed::CatCombo(line), Pane::Figures(Subject::Combo) | Pane::Prose(prose::Subject::ComboName)) => pick.line == Some(line as usize),
                    (Aimed::CatCombos, Pane::Figures(Subject::Combo) | Pane::Prose(prose::Subject::ComboName)) => formed && !carded,
                    (Aimed::CatComboless, Pane::Figures(Subject::Combo)) => formed && !carded && pick.line.is_none() && joined.is_none(),
                    (Aimed::CatIcon, Pane::Artwork(Art::DeployIcon)) => formed,
                    (Aimed::CatBanners, Pane::Artwork(Art::Banner)) => true,
                    (Aimed::CatExplanation, Pane::Prose(prose::Subject::Explanation)) => formed,
                    (Aimed::EnemyAttributes, Pane::Figures(Subject::Enemy)) => true,
                    (Aimed::EnemyIcon, Pane::Artwork(Art::EnemyIcon)) => true,
                    (Aimed::EnemyName, Pane::Prose(prose::Subject::EnemyName)) => true,
                    (Aimed::EnemyDescription, Pane::Prose(prose::Subject::EnemyDescription)) => true,
                    (Aimed::StageGround, Pane::Ground) => true,
                    (Aimed::StageData, Pane::Figures(Subject::MapStage | Subject::MapOption) | Pane::Artwork(Art::StageBanner | Art::MapBanner) | Pane::Prose(prose::Subject::StageName | prose::Subject::MapName)) => true,
                    (Aimed::MapDrops, Pane::Figures(Subject::MapDrops)) => true,
                    (Aimed::StageDrops, Pane::Figures(Subject::DropChara | Subject::MapStage)) => true,
                    (Aimed::MapBanner, Pane::Artwork(Art::MapBanner) | Pane::Prose(prose::Subject::MapName)) => pick.stage.is_none(),
                    (Aimed::StageBanner, Pane::Artwork(Art::StageBanner) | Pane::Prose(prose::Subject::StageName)) => pick.stage.is_some(),
                    (Aimed::MapName, Pane::Prose(prose::Subject::MapName)) => pick.stage.is_none(),
                    (Aimed::StageName, Pane::Prose(prose::Subject::StageName)) => pick.stage.is_some(),
                    _ => false,
                });

                let maker = match pick.pane {
                    Pane::Artwork(Art::DeployIcon | Art::Banner | Art::EnemyIcon) => Maker::Sprite,
                    Pane::Artwork(Art::MapBanner | Art::StageBanner) => Maker::Text,
                    _ => Maker::None,
                };

                let title = match pick.pane {
                    Pane::Artwork(Art::Banner) => BANNERS_TITLE,
                    Pane::Artwork(Art::EnemyIcon) => tables::ENEMY_ICON_TITLE,
                    Pane::Artwork(Art::MapBanner) => tables::MAP_BANNER_TITLE,
                    Pane::Artwork(Art::StageBanner) => tables::STAGE_BANNER_TITLE,
                    pane => pane.title(),
                };
                let title: Box<str> = Box::from(title);
                let picture = matches!(pick.pane, Pane::Artwork(_));
                let owned = engine.vault.vfs.stored(MOD_KEY, &pick.file).is_some();
                let sourced = engine.vault.vfs.stored(GAME_KEY, &pick.file).is_some();

                let label = match (pick.pane, registry::language(&pick.file)) {
                    (Pane::Artwork(Art::Banner), None) => tables::BANNER_TITLES.get(pick.form).copied().map(Box::from),
                    (Pane::Artwork(Art::Banner), Some(language)) => tables::BANNER_TITLES.get(pick.form).map(|title| format!("{title} ({language})").into_boxed_str()),
                    _ => None,
                };

                let entry = match (pick.pane, roll.as_ref(), pick.line) {
                    (Pane::Figures(Subject::Combo) | Pane::Prose(prose::Subject::ComboName), Some(roll), Some(line)) => roll.iter().find(|(held, _)| *held == line).map(|(_, title)| Box::from(title.as_str())),
                    (Pane::Figures(Subject::Combo), Some(_), None) => Some(Box::from(plans::CREATE_COMBO)),
                    _ => None,
                };

                kept.then(|| (Offered { leaf, title, label, entry, file: pick.file.into_boxed_str(), maker, picture, owned, sourced }, formed, pick.line))
            })();
            let Some((offered, formed, line)) = offered else {
                continue;
            };
            let listing = offered.entry.is_some();

            match listed.iter_mut().find(|(known, _, held)| known.title == offered.title && known.file == offered.file && (!listing || *held == line)) {
                Some(known) if formed && !known.1 => *known = (offered, formed, line),
                Some(_) => {}
                None => listed.push((offered, formed, line)),
            }
        }

        let vfs = &engine.vault.vfs;
        let spoken: Vec<Box<str>> = listed.iter().filter(|(offered, _, line)| offered.entry.is_some() && line.is_some() && offered.title.as_ref() == prose::Subject::ComboName.title()).map(|(offered, _, _)| offered.file.clone()).collect();

        for file in spoken.iter().collect::<BTreeSet<_>>() {
            let Some(path) = vfs.stored(MOD_KEY, file).or_else(|| vfs.stored(GAME_KEY, file)) else {
                continue;
            };
            let rows: Vec<&mut (Offered, bool, Option<usize>)> = listed.iter_mut().filter(|(offered, _, line)| offered.file == *file && offered.entry.is_some() && line.is_some()).collect();
            let roll: Vec<(usize, String)> = rows.iter().filter_map(|(offered, _, line)| Some(((*line)?, offered.entry.as_deref()?.to_owned()))).collect();

            for (row, label) in rows.into_iter().zip(plans::combo_roll_in(vfs, &roll, &path)) {
                row.0.entry = Some(label.into_boxed_str());
            }
        }

        listed.sort_by_key(|(offered, _, line)| offered.entry.is_some() && line.is_some() && offered.title.as_ref() == Subject::Combo.title());
        listed.into_iter().map(|(offered, _, _)| offered).collect()
    }

    fn activate(&mut self, index: usize) {
        let Some(entry) = self.lines.get(index).map(|line| line.entry) else {
            return;
        };

        match entry {
            Entry::Folder(id) => {
                let held = if self.filter.searching() { &mut self.collapsed } else { &mut self.expanded };

                if !held.remove(&id) {
                    held.insert(id);
                }

                self.relayout();
            }
            Entry::Leaf(leaf) => self.picked = (self.picked != Some(leaf)).then_some(leaf),
        }
    }

    fn planned(&self, engine: &Engine, pick: &Pick) -> Option<Plan> {
        let sources = self.sources(engine);
        let target = Some(MOD_KEY.to_owned());

        plans::figures_plan(&sources, pick, target.clone(), VALUES).map(Plan::Figures).or_else(|| plans::prose_plan(&sources, pick, target, VALUES).map(Plan::Prose))
    }

    fn marked(&self, engine: &Engine, leaf: u32, reader: &mut Reader) -> Mark {
        let vfs = &engine.vault.vfs;
        let Some(pick) = self.catalog.pick(leaf) else {
            return Mark::Same;
        };

        match self.planned(engine, &pick) {
            Some(Plan::Figures(plan)) => shared::mark(&plan, vfs, reader),
            Some(Plan::Prose(plan)) => prose::mark(&plan, vfs, reader),
            None if pick.pane == Pane::Unused => Mark::Same,
            None => panel::mark(&self.sources(engine), &pick, MOD_KEY, VALUES, reader).unwrap_or_else(|| file_mark(vfs, MOD_KEY, &pick.file)),
        }
    }

    fn mark(&mut self, engine: &Engine) {
        let (from, count) = self.window;
        let wanted: Vec<u32> = self
            .lines
            .iter()
            .skip(from)
            .take(count)
            .filter_map(|line| match line.entry {
                Entry::Leaf(leaf) => Some(leaf),
                Entry::Folder(_) => None,
            })
            .chain(self.picked)
            .filter(|leaf| !self.marks.contains_key(leaf))
            .collect();
        let mut reader = Reader::default();
        let found: Vec<(u32, Mark)> = wanted.into_iter().map(|leaf| (leaf, self.marked(engine, leaf, &mut reader))).collect();

        self.marks.extend(found);
    }

    fn view(&mut self, engine: &Engine) -> FinderView {
        self.mark(engine);

        let words = words(VALUES);
        let (from, count) = self.window;
        let tint = |leaf: u32| match self.marks.get(&leaf) {
            Some(Mark::Changed) => Tint::Changed,
            Some(Mark::Added) => Tint::Added,
            _ => Tint::Same,
        };
        let rows = self
            .lines
            .iter()
            .enumerate()
            .skip(from)
            .take(count)
            .map(|(at, line)| FinderRow {
                trunks: self.guides.get(at).map_or(0, |guide| guide.trunks),
                last: self.guides.get(at).is_some_and(|guide| guide.last),
                first: self.guides.get(at).is_some_and(|guide| guide.first),
                label: Box::from(self.catalog.label(line.entry, VALUES)),
                depth: line.depth,
                folder: matches!(line.entry, Entry::Folder(_)),
                open: line.open,
                picked: matches!(line.entry, Entry::Leaf(leaf) if self.picked == Some(leaf)),
                tint: match line.entry {
                    Entry::Leaf(leaf) => tint(leaf),
                    Entry::Folder(_) => Tint::Same,
                },
            })
            .collect();

        FinderView {
            title: Box::from(words.title),
            note: Box::from(words.note),
            hint: Box::from(words.hint),
            action: Box::from(words.action),
            empty: Box::from(words.empty),
            total: self.lines.len() as u32,
            from: from as u32,
            rows,
            can_edit: self.picked.is_some(),
            can_sync: self.picked.is_some_and(|leaf| self.marks.get(&leaf).is_some_and(|mark| *mark != Mark::Same)),
        }
    }

    fn open(&mut self, engine: &Engine) -> bool {
        self.picked.and_then(|leaf| self.catalog.headed(leaf, VALUES)).is_some_and(|pick| self.load(engine, pick))
    }

    fn load(&mut self, engine: &Engine, pick: Pick) -> bool {
        self.extent = extent::extent(pick.pane);
        self.form = match self.planned(engine, &pick) {
            Some(plan) => Draft::load(plan, pick.cat, &engine.vault.vfs),
            None if pick.pane == Pane::Unused => Some(Draft::Panel(unused::panel(unused::plan(pick.label.clone(), &pick.file), VERSION))),
            None => panel::open(&self.sources(engine), &pick, MOD_KEY, VALUES).map(Draft::Panel),
        };
        self.formed = self.form.is_some().then_some(pick);

        self.form.is_some()
    }

    fn reset(&mut self, engine: &Engine) -> bool {
        let Some(pick) = self.picked.and_then(|leaf| self.catalog.pick(leaf)) else {
            return false;
        };
        let vfs = &engine.vault.vfs;

        match self.planned(engine, &pick) {
            Some(Plan::Figures(plan)) => shared::reset(plan, vfs),
            Some(Plan::Prose(plan)) => prose::reset(plan, vfs),
            None if pick.pane == Pane::Unused => false,
            None => panel::reset(&self.sources(engine), &pick, MOD_KEY, VALUES).unwrap_or_else(|| file_reset(vfs, MOD_KEY, &pick.file)),
        }
    }

    fn owe(&mut self, names: &[Box<str>], shift: Evicted) {
        let (held, total) = self.owed.get_or_insert_with(Default::default);

        held.extend(names.iter().cloned());
        *total |= shift;
        self.marks.clear();
    }

    fn catch_up(&mut self, engine: &Engine, call: u32) {
        if self.owed.is_some() {
            self.renew(engine, call, &[], Evicted::default());
        }
    }

    fn renew(&mut self, engine: &Engine, call: u32, names: &[Box<str>], evicted: Evicted) {
        let (mut written, mut evicted) = (names.to_vec(), evicted);

        if let Some((owed, shift)) = self.owed.take() {
            written.extend(owed);
            evicted |= shift;
        }

        self.scans = worker::scanned(engine, &self.config, call);
        (self.names, self.localizable) = spoken(engine);

        let written: Vec<&str> = written.iter().map(Box::as_ref).collect();
        let shift = Shift { cats: evicted.cats, enemies: evicted.enemies, stages: evicted.stages, other: evicted.other };
        let held = self.held();
        let mut catalog = std::mem::take(&mut self.catalog);
        let touched = catalog.touch(&self.sources(engine), &written, shift);

        if touched.stale {
            catalog = Catalog::build(&self.sources(engine));
        }

        self.adopt(catalog, held);
    }
}

fn settle(engine: &Engine, call: u32, desk: Option<&mut Desk>) -> Option<Changed> {
    let names = mods::touched();

    if names.is_empty() {
        return None;
    }

    let mut evicted = Evicted::default();

    for name in &names {
        evicted |= engine.vault.evict(name);
    }

    worker::forget_scans(evicted);
    worker::forget_sheets();
    crate::arena::remount();

    if let Some(desk) = desk {
        desk.renew(engine, call, &names, evicted);
    }

    info!(files = names.len(), cats = evicted.cats, enemies = evicted.enemies, stages = evicted.stages, "The mod's edits were settled");

    mods::reshaped();

    Some(Changed {
        images: names.iter().any(|name| IMAGE_SUFFIXES.iter().any(|suffix| name.ends_with(suffix))),
        names,
        mount: mods::mounted(),
        kept: false,
        cats: evicted.cats,
        enemies: evicted.enemies,
        stages: evicted.stages,
        patch: Patch::default(),
    })
}

fn mended(engine: &Engine, call: u32, desk: &mut Desk, pick: Option<Pick>, renew: bool) -> Option<Changed> {
    let names = mods::touched();

    if names.is_empty() {
        if renew {
            desk.catch_up(engine, call);
        }

        return None;
    }

    let vault = &engine.vault;
    let before = vault.vds.stages.clone();
    let mut evicted = Evicted::default();
    let mut tables: Vec<&str> = Vec::new();

    for name in &names {
        let hit = vault.evict(name);

        if hit.scanned() {
            tables.push(name);
        }

        evicted |= hit;
    }

    worker::forget_sheets();
    crate::arena::remount();

    if evicted.other {
        (desk.names, desk.localizable) = spoken(engine);
    }

    let mut whole = Evicted::default();
    let mut cats: BTreeSet<u32> = names.iter().filter_map(|name| cat_files::stats_id(name).or_else(|| cat_files::explanation_id(name))).collect();
    let mut enemies: BTreeSet<u32> = pick.as_ref().and_then(|pick| pick.enemy).into_iter().collect();
    let mut maps: Vec<GlobalMapId> = pick.as_ref().and_then(|pick| pick.map.clone()).into_iter().collect();

    cats.extend(pick.as_ref().and_then(|pick| pick.cat));

    if evicted.cats {
        let touched = cat_scanner::touched(&desk.scans.cats, vault, &tables);

        whole.cats = touched.shared;
        cats.extend(touched.rows);
    }

    if evicted.enemies {
        enemies.extend(enemy_scanner::touched(&desk.scans.enemies, vault, &tables));
    }

    if evicted.stages {
        match stage_scanner::touched(&desk.scans.stages.registry, &before, vault, &tables) {
            Touch::Maps(found) => found.into_iter().for_each(|map| {
                if !maps.contains(&map) {
                    maps.push(map);
                }
            }),
            Touch::Everything => whole.stages = true,
        }
    }

    let config = &desk.config;
    let mut patch = Patch { cat_width: cat_scanner::vault_width(vault), enemy_width: enemy_scanner::vault_width(vault), ..Patch::default() };

    if !whole.cats {
        patch.cats = cats.iter().map(|id| (*id, cat_scanner::scan_single(*id, vault, config))).collect();
    }

    patch.enemies = enemies.iter().map(|id| (*id, enemy_scanner::scan_single(*id, vault, config.show_invalid_enemies))).collect();

    if !whole.stages {
        patch.maps = maps.iter().filter_map(|map| Some((map.clone(), stage_scanner::scan_single(vault, &map.category, map.map, config.show_invalid_stages)?))).collect();
    }

    whole |= worker::amend(&mut desk.scans, &patch);

    if whole.cats {
        patch.cats.clear();
    }

    if whole.enemies {
        patch.enemies.clear();
    }

    if whole.stages {
        patch.maps.clear();
    }

    worker::forget_scans(whole);
    desk.owe(&names, Evicted { cats: evicted.cats || !cats.is_empty(), enemies: evicted.enemies || !enemies.is_empty(), stages: evicted.stages || !maps.is_empty(), other: evicted.other });

    if renew || whole.scanned() {
        desk.catch_up(engine, call);
    }

    let kept = !mods::reshaped();

    Some(Changed {
        images: names.iter().any(|name| IMAGE_SUFFIXES.iter().any(|suffix| name.ends_with(suffix))),
        names,
        mount: if kept { None } else { mods::mounted() },
        kept,
        cats: whole.cats,
        enemies: whole.enemies,
        stages: whole.stages,
        patch,
    })
}

struct Session {
    entries: Vec<update::Entry>,
    cursor: usize,
    current: Option<Audit>,
    changed: usize,
    spared: usize,
    failed: bool,
}

fn plural(count: usize, noun: &str) -> String {
    match count {
        1 => format!("1 {noun}"),
        _ if noun.ends_with('h') => format!("{count} {noun}es"),
        _ if noun.ends_with('y') => format!("{count} {}ies", noun.trim_end_matches('y')),
        _ => format!("{count} {noun}s"),
    }
}

fn left_alone(count: usize) -> Option<String> {
    (count > 0).then(|| format!("Left {} alone", plural(count, "changed stage")))
}

fn appended(summary: Summary) -> String {
    let mut lines = match summary.files {
        0 => vec!["Nothing to append".to_owned()],
        files => vec![format!("Updated {}", plural(files, "file")), format!("Added {}, widened {}", plural(summary.added, "row"), plural(summary.suggested, "row"))],
    };

    lines.extend(left_alone(summary.spared));

    if summary.failed > 0 {
        lines.push(format!("{} couldn't be written, check the log", plural(summary.failed, "file")));
    }

    lines.join("\n")
}

fn spared(engine: &Engine, config: &ScannerConfig, call: u32) -> HashSet<Box<str>> {
    worker::scanned(engine, config, call).stages.registry.grounds.values().cloned().collect()
}

impl Session {
    fn advance(&mut self, vfs: &Vfs) {
        self.current = None;

        while let Some(entry) = self.entries.get(self.cursor) {
            match update::audit_in(vfs, entry) {
                Ok(Some(audit)) => {
                    self.current = Some(audit);

                    return;
                }
                Ok(None) => {}
                Err(reason) => warn!("A table could not be compared: {reason}"),
            }

            self.cursor += 1;
        }
    }

    fn view(&self) -> Option<AuditView> {
        let audit = self.current.as_ref()?;
        let lines = audit
            .shown(AUDIT_CONTEXT)
            .into_iter()
            .map(|line| match line {
                Shown::Line { number, mark, text } => AuditLine {
                    number: Some(number as u32),
                    stroke: match mark {
                        Change::Kept => Stroke::Kept,
                        Change::Added => Stroke::Added,
                        Change::Suggested => Stroke::Suggested,
                        Change::Removed => Stroke::Removed,
                    },
                    text: text.to_owned(),
                },
                Shown::Gap { hidden } => AuditLine { number: None, stroke: Stroke::Gap, text: format!("... {}", plural(hidden, "line")) },
            })
            .collect();

        Some(AuditView {
            title: format!("Audit | {} | {} of {}", audit.name, self.cursor + 1, self.entries.len()),
            lines,
            added: audit.tally.added as u32,
            suggested: audit.tally.suggested as u32,
            removed: audit.tally.removed as u32,
            failed: self.failed,
        })
    }

    fn closing(&self, headline: &str) -> Verdict {
        let note: Vec<String> = [format!("{headline}\nChanged {} of {}", plural(self.changed, "file"), self.entries.len())].into_iter().chain(left_alone(self.spared)).collect();

        Verdict { note: note.join("\n"), passed: true }
    }
}

fn managed(engine: &Engine, call: u32, command: EditCommand, desk: Option<&mut Desk>, state: &mut EditState) {
    let vfs = &engine.vault.vfs;
    let mut session = AUDITING.with(|held| held.borrow_mut().take());

    match command {
        EditCommand::Append { config } => {
            let outcome = update::append(vfs, MOD_KEY, &spared(engine, &config, call));

            state.verdict = Some(match outcome {
                Ok(summary) => Verdict { note: appended(summary), passed: summary.failed == 0 },
                Err(reason) => Verdict { note: reason, passed: false },
            });
            state.changed = settle(engine, call, desk);
        }
        EditCommand::Audit { config } => match update::survey(vfs, MOD_KEY, &spared(engine, &config, call)) {
            Ok(survey) if survey.entries.is_empty() => {
                let note: Vec<String> = ["Nothing to audit".to_owned()].into_iter().chain(left_alone(survey.spared)).collect();

                state.verdict = Some(Verdict { note: note.join("\n"), passed: true });
                session = None;
            }
            Ok(survey) => {
                let mut fresh = Session { entries: survey.entries, cursor: 0, current: None, changed: 0, spared: survey.spared, failed: false };

                fresh.advance(vfs);

                if fresh.current.is_none() {
                    state.verdict = Some(fresh.closing("Audit done"));
                }

                session = fresh.current.is_some().then_some(fresh);
            }
            Err(reason) => {
                state.verdict = Some(Verdict { note: reason, passed: false });
                session = None;
            }
        },
        EditCommand::Settle { added, suggested, removed } => {
            if let Some(held) = session.as_mut() {
                let picks = Picks { added, suggested, removed };
                let applied = match held.current.as_ref().filter(|_| picks.any()) {
                    Some(audit) => audit.apply_in(vfs, picks).map(|()| true),
                    None => Ok(false),
                };

                held.failed = applied.is_err();

                if let Ok(wrote) = applied {
                    held.changed += usize::from(wrote);
                    held.cursor += 1;
                }

                held.advance(vfs);

                if held.current.is_none() {
                    state.verdict = Some(held.closing("Audit done"));
                    state.changed = settle(engine, call, desk);
                    session = None;
                }
            }
        }
        EditCommand::End => {
            if let Some(held) = session.take() {
                state.verdict = Some(held.closing("Audit stopped"));
                state.changed = settle(engine, call, desk);
            }
        }
        _ => {}
    }

    state.audit = session.as_ref().and_then(Session::view);
    AUDITING.with(|held| *held.borrow_mut() = session);
}

pub(crate) fn shut() {
    bcu::shut();
    DESK.with(|desk| *desk.borrow_mut() = None);
    AUDITING.with(|held| *held.borrow_mut() = None);

    if MERGING.with(|held| held.borrow_mut().take()).is_some() {
        mods::dismiss();
    }
}

struct Visitor;

impl Loader for Visitor {
    fn load(&self, name: &str) -> Option<Arc<[u8]>> {
        mods::visitor(name)
    }
}

struct Joining {
    staged: Vfs,
    session: merge::Session,
    cursor: usize,
    conflict: Option<Conflict>,
    taken: Side,
    changed: usize,
    failed: bool,
}

impl Joining {
    fn advance(&mut self, vfs: &Vfs) {
        self.conflict = None;
        self.taken = Side::Mine;

        while let Some(entry) = self.session.entries.get(self.cursor) {
            match merge::compare_in(vfs, &self.staged, entry) {
                Ok(Some(conflict)) => {
                    self.conflict = Some(conflict);

                    return;
                }
                Ok(None) => {}
                Err(reason) => warn!("A file could not be compared for the merge: {reason}"),
            }

            self.cursor += 1;
        }
    }

    fn pending(&self) -> bool {
        match self.conflict.as_ref() {
            Some(Conflict::Table(held)) => !held.whole(Side::Mine),
            Some(Conflict::Whole(_)) => self.taken == Side::Theirs,
            None => false,
        }
    }

    fn settle(&mut self, vfs: &Vfs) {
        let applied = match self.conflict.as_ref().filter(|_| self.pending()) {
            Some(Conflict::Table(held)) => held.apply_in(vfs, &self.staged),
            Some(Conflict::Whole(held)) => held.take_in(vfs, &self.staged).map(|()| true),
            None => Ok(false),
        };

        self.failed = applied.is_err();

        if let Ok(wrote) = applied {
            self.changed += usize::from(wrote);
            self.cursor += 1;
        }

        self.advance(vfs);
    }

    fn view(&self) -> Option<MergeView> {
        let conflict = self.conflict.as_ref()?;
        let clashes = match conflict {
            Conflict::Table(held) => held.clashes,
            Conflict::Whole(_) => 0,
        };
        let title: Vec<String> = ["Merge".to_owned(), conflict.name().to_owned(), format!("{} of {}", self.cursor + 1, self.session.entries.len())]
            .into_iter()
            .chain((clashes > 0).then(|| plural(clashes, "clash")))
            .collect();
        let numbered = |number: Option<usize>| number.map(|number| number as u32);
        let sided = |side: Side| side == Side::Theirs;
        let (whole, lines, mine, theirs) = match conflict {
            Conflict::Whole(held) => (Some((held.mine, held.theirs)), Vec::new(), self.taken == Side::Mine, self.taken == Side::Theirs),
            Conflict::Table(held) => {
                let lines = held
                    .shown(AUDIT_CONTEXT)
                    .into_iter()
                    .map(|line| match line {
                        merge::Shown::Gap { hidden } => MergeLine { number: None, body: MergeBody::Gap(format!("... {}", plural(hidden, "line"))) },
                        merge::Shown::Same { number, text } => MergeLine { number: numbered(Some(number)), body: MergeBody::Same(text) },
                        merge::Shown::Only { row, number, side, text, kept } => MergeLine { number: numbered(number), body: MergeBody::Only { row: row as u32, theirs: sided(side), text, kept } },
                        merge::Shown::Pair { row, number, side, pieces } => MergeLine {
                            number: numbered(number),
                            body: MergeBody::Pair {
                                row: row as u32,
                                theirs: sided(side),
                                pieces: pieces.into_iter().map(|piece| Piece { text: piece.text, column: piece.column.map(|column| column as u32), picked: piece.picked, clash: piece.clash }).collect(),
                            },
                        },
                    })
                    .collect();

                (None, lines, held.whole(Side::Mine), held.whole(Side::Theirs))
            }
        };

        Some(MergeView { title: title.join(" | "), whole, lines, mine, theirs, pending: self.pending(), failed: self.failed })
    }

    fn closing(&self, headline: &str) -> Verdict {
        let (total, added, failed) = (self.session.entries.len(), self.session.added, self.session.failed);
        let mut lines = vec![headline.to_owned()];

        if added > 0 {
            lines.push(format!("Added {}", plural(added, "new file")));
        }

        if total > 0 {
            lines.push(format!("Changed {} of {total} shared", plural(self.changed, "file")));
        }

        if failed > 0 {
            lines.push(format!("{} couldn't be read or written, check the log", plural(failed, "file")));
        }

        Verdict { note: lines.join("\n"), passed: failed == 0 }
    }
}

fn joined(engine: &Engine, call: u32, command: EditCommand, staged: Option<Result<Mounted, String>>, desk: Option<&mut Desk>, state: &mut EditState) {
    let vfs = &engine.vault.vfs;
    let mut joining = MERGING.with(|held| held.borrow_mut().take());
    let mut ended = None;

    match command {
        EditCommand::Merge { .. } => {
            let opened = staged.unwrap_or_else(|| Err("no file came with the merge".to_owned())).and_then(|mounted| {
                let guest = Vfs::with_priority(&[]);

                guest.create(Lazy { key: GUEST_KEY, names: mounted.names, withheld: mounted.withheld }).map_err(|err| err.to_string())?;
                guest.install(Arc::new(Visitor));

                merge::open_in(vfs, MOD_KEY, &guest, GUEST_KEY).map(|session| Joining { staged: guest, session, cursor: 0, conflict: None, taken: Side::Mine, changed: 0, failed: false })
            });

            match opened {
                Ok(mut fresh) => {
                    fresh.advance(vfs);

                    if fresh.conflict.is_none() {
                        ended = Some(fresh.closing("Merge done"));
                    } else {
                        joining = Some(fresh);
                    }
                }
                Err(reason) => {
                    state.verdict = Some(Verdict { note: reason, passed: false });
                    mods::dismiss();
                }
            }
        }
        EditCommand::Pick { row, column, theirs, reach } => {
            if let Some(Conflict::Table(held)) = joining.as_mut().and_then(|held| held.conflict.as_mut()) {
                let reach = match reach {
                    Reach::Cell => merge::Reach::Cell,
                    Reach::Row => merge::Reach::Row,
                    Reach::Column => merge::Reach::Column,
                };

                held.pick(row as usize, column as usize, if theirs { Side::Theirs } else { Side::Mine }, reach);
            }
        }
        EditCommand::Flip(row) => {
            if let Some(Conflict::Table(held)) = joining.as_mut().and_then(|held| held.conflict.as_mut()) {
                held.flip(row as usize);
            }
        }
        EditCommand::Take { theirs } => {
            let side = if theirs { Side::Theirs } else { Side::Mine };

            if let Some(held) = joining.as_mut() {
                match held.conflict.as_mut() {
                    Some(Conflict::Table(table)) => table.take(side),
                    Some(Conflict::Whole(_)) => held.taken = side,
                    None => {}
                }
            }
        }
        EditCommand::Join => {
            if let Some(held) = joining.as_mut() {
                held.settle(vfs);

                if held.conflict.is_none() {
                    ended = joining.take().map(|held| held.closing("Merge done"));
                }
            }
        }
        EditCommand::Part => ended = joining.take().map(|held| held.closing("Merge ended")),
        _ => {}
    }

    if let Some(verdict) = ended {
        state.verdict = Some(verdict);
        state.changed = settle(engine, call, desk);
        mods::dismiss();
    }

    state.merge = joining.as_ref().and_then(Joining::view);
    MERGING.with(|held| *held.borrow_mut() = joining);
}

pub(crate) async fn command(engine: &Rc<Engine>, call: u32, command: EditCommand) -> Reply {
    if !mods::enabled() {
        shut();

        return Reply::Edit(Box::new(EditState { refused: Some(Box::from(UNMOUNTED)), ..EditState::default() }));
    }

    let staged = match command {
        EditCommand::Merge { .. } => Some(mods::receive(call).await),
        _ => None,
    };

    let mut held = DESK.with(|desk| desk.borrow_mut().take());
    let mut state = EditState::default();

    match command {
        EditCommand::Open { config } => {
            let stale = held.as_ref().is_none_or(|desk| desk.config != config || !desk.scans.same(&worker::scanned(engine, &config, call)));

            if stale {
                held = Some(Desk::fresh(engine, config, call));
            }

            if let Some(desk) = held.as_mut() {
                desk.catch_up(engine, call);
            }
        }
        EditCommand::Stored { name, bytes } => {
            let vfs = &engine.vault.vfs;
            let placed = foundry::domains::mods::lodge(vfs, MOD_KEY, &name, &bytes).map_err(|err| err.to_string()).and_then(|path| vfs.publish(MOD_KEY, &path).map_err(|err| err.to_string()));

            if let Err(err) = placed {
                warn!("{name} could not be written into the mod: {err}");
                state.refused = Some(Box::from(UNWRITTEN));
            }

            DESK.with(|desk| *desk.borrow_mut() = held);

            return Reply::Edit(Box::new(state));
        }
        EditCommand::Dropped { name } => {
            file_reset(&engine.vault.vfs, MOD_KEY, &name);
            DESK.with(|desk| *desk.borrow_mut() = held);

            return Reply::Edit(Box::new(state));
        }
        EditCommand::Bcu(asked) => {
            if bcu::command(engine, call, asked) {
                state.changed = settle(engine, call, held.as_mut());
            }

            state.board = bcu::view();
            DESK.with(|desk| *desk.borrow_mut() = held);

            return Reply::Edit(Box::new(state));
        }
        EditCommand::Settled => {
            state.changed = settle(engine, call, held.as_mut());
            DESK.with(|desk| *desk.borrow_mut() = held);

            return Reply::Edit(Box::new(state));
        }
        EditCommand::Close => {
            if let Some(desk) = held.as_mut() {
                finish(desk, engine);
                state.changed = mended(engine, call, desk, desk.formed.clone(), true);
                desk.formed = None;
                desk.query.clear();
                desk.expanded.clear();
                desk.collapsed.clear();
                desk.picked = None;
                desk.window = (0, FIRST_WINDOW);
                desk.refilter();
            }

            DESK.with(|desk| *desk.borrow_mut() = held);

            return Reply::Edit(Box::new(state));
        }
        manage @ (EditCommand::Append { .. } | EditCommand::Audit { .. } | EditCommand::Settle { .. } | EditCommand::End) => managed(engine, call, manage, held.as_mut(), &mut state),
        merging @ (EditCommand::Merge { .. } | EditCommand::Pick { .. } | EditCommand::Flip(_) | EditCommand::Take { .. } | EditCommand::Join | EditCommand::Part) => joined(engine, call, merging, staged, held.as_mut(), &mut state),
        other => {
            if let Some(desk) = held.as_mut() {
                let acting = matches!(
                    other,
                    EditCommand::Changed { .. }
                        | EditCommand::Toggled(_)
                        | EditCommand::Picked { .. }
                        | EditCommand::Pressed(_)
                        | EditCommand::Dragged { .. }
                        | EditCommand::Rolled { .. }
                        | EditCommand::Moved { .. }
                        | EditCommand::Sized { .. }
                        | EditCommand::Upload { .. }
                        | EditCommand::Restore
                        | EditCommand::Lapsed
                );

                if !acting {
                    desk.catch_up(engine, call);
                }

                apply(desk, engine, call, other, &mut state);

                if acting {
                    state.changed = mended(engine, call, desk, desk.formed.clone(), false);
                }
            }
        }
    }

    if let Some(desk) = held.as_mut() {
        state.form = desk.form.as_ref().map(|draft| draft.view(&desk.sources(engine)));
        state.extent = desk.extent;
        state.finder = Some(desk.view(engine));
    }

    if state.audit.is_none() {
        state.audit = AUDITING.with(|session| session.borrow().as_ref().and_then(Session::view));
    }

    if state.merge.is_none() {
        state.merge = MERGING.with(|joining| joining.borrow().as_ref().and_then(Joining::view));
    }

    DESK.with(|desk| *desk.borrow_mut() = held);

    Reply::Edit(Box::new(state))
}

fn finish(desk: &mut Desk, engine: &Engine) {
    if let Some(mut draft) = desk.form.take() {
        draft.settle(&engine.vault.vfs);
        draft.persist(&engine.vault.vfs);
    }
}

fn shifted(desk: &mut Desk, engine: &Engine, call: u32, leaf: u32, placing: bool, state: &mut EditState) {
    let vfs = &engine.vault.vfs;
    let pick = desk.catalog.pick(leaf);
    let done = pick.as_ref().is_some_and(|pick| match placing {
        true => engine.loader.vanilla(&pick.file).is_some_and(|bytes| {
            let placed = foundry::domains::mods::lodge(vfs, MOD_KEY, &pick.file, &bytes).map_err(|err| err.to_string()).and_then(|path| vfs.publish(MOD_KEY, &path).map_err(|err| err.to_string()));

            placed.inspect_err(|err| warn!("{} could not be synced from the game: {err}", pick.file)).is_ok()
        }),
        false => file_reset(vfs, MOD_KEY, &pick.file),
    });

    match (done, pick) {
        (true, Some(pick)) => {
            if let Some(held) = desk.formed.clone().filter(|held| held.file == pick.file) {
                desk.load(engine, held);
            }

            state.changed = mended(engine, call, desk, Some(pick), true);
        }
        _ => state.refused = Some(Box::from(if placing { UNSYNCED } else { UNREMOVED })),
    }
}

fn apply(desk: &mut Desk, engine: &Engine, call: u32, command: EditCommand, state: &mut EditState) {
    let vfs = &engine.vault.vfs;

    match command {
        EditCommand::Search(query) => {
            desk.query = query;
            desk.collapsed.clear();
            desk.refilter();
        }
        EditCommand::Activate(index) => desk.activate(index as usize),
        EditCommand::Window { from, count } => desk.window = (from as usize, count as usize),
        EditCommand::Offer { aimed, sight } => state.offers = Some(desk.offers(engine, &aimed, &sight)),
        EditCommand::Making(sight) => state.makes = Some(desk.makes(engine, &sight)),
        EditCommand::Make { sight, slot } => {
            let done = desk.making(engine, &sight).is_some_and(|held| match (slot, held) {
                (Slot::AddStage, Offers { add_stage: Offer::Ready(made), .. }) | (Slot::AddMap, Offers { add_map: Offer::Ready(made), .. }) => maker::make(&made, vfs),
                (Slot::DropStage, Offers { drop_stage: Offer::Ready(made), .. }) | (Slot::DropMap, Offers { drop_map: Offer::Ready(made), .. }) => !made.vanilla && maker::unmake(&made, vfs),
                _ => false,
            });

            match done {
                true => state.changed = settle(engine, call, Some(desk)),
                false => state.refused = Some(Box::from(UNMADE)),
            }
        }
        EditCommand::Enter(leaf, making) => {
            desk.picked = Some(leaf);

            if !desk.open(engine) {
                warn!("A context menu entry could not be opened for editing");
                state.refused = Some(Box::from(UNOPENED));
            }

            if let Some(draft) = desk.form.as_mut().filter(|_| making) {
                draft.act(vfs, Action::Pressed(artwork::OPEN));
            }
        }
        EditCommand::Place(leaf) => shifted(desk, engine, call, leaf, true, state),
        EditCommand::Remove(leaf) => shifted(desk, engine, call, leaf, false, state),
        EditCommand::Rig(sight) => state.rig = Some(desk.rig(engine, &sight)),
        EditCommand::PlaceFile(name) => {
            let placed = engine.loader.vanilla(&name).is_some_and(|bytes| {
                let placed = foundry::domains::mods::lodge(vfs, MOD_KEY, &name, &bytes).map_err(|err| err.to_string()).and_then(|path| vfs.publish(MOD_KEY, &path).map_err(|err| err.to_string()));

                placed.inspect_err(|err| warn!("{name} could not be synced from the game: {err}")).is_ok()
            });

            match placed {
                true => state.changed = settle(engine, call, Some(desk)),
                false => state.refused = Some(Box::from(UNSYNCED)),
            }
        }
        EditCommand::RemoveFile(name) => match file_reset(vfs, MOD_KEY, &name) {
            true => state.changed = settle(engine, call, Some(desk)),
            false => state.refused = Some(Box::from(UNREMOVED)),
        },
        EditCommand::Edit => {
            if !desk.open(engine) {
                warn!("A finder entry could not be opened for editing");
                state.refused = Some(Box::from(UNOPENED));
            }
        }
        EditCommand::Sync => {
            let pick = desk.picked.and_then(|leaf| desk.catalog.pick(leaf));

            if desk.reset(engine) {
                state.changed = mended(engine, call, desk, pick, true);
            } else {
                state.refused = Some(Box::from(UNSYNCED));
            }
        }
        EditCommand::Changed { id, value } => {
            if let Some(draft) = desk.form.as_mut() {
                draft.act(vfs, Action::Typed(id, value));
            }
        }
        EditCommand::Toggled(id) => {
            if let Some(draft) = desk.form.as_mut() {
                draft.act(vfs, Action::Toggled(id));
            }
        }
        EditCommand::Picked { id, at } => {
            if let Some(draft) = desk.form.as_mut() {
                draft.act(vfs, Action::Picked(id, at as usize));
            }
        }
        EditCommand::Pressed(id) => {
            if let Some(draft) = desk.form.as_mut() {
                draft.act(vfs, Action::Pressed(id));
            }
        }
        EditCommand::Dragged { id, across, down } => {
            if let Some(draft) = desk.form.as_mut() {
                draft.act(vfs, Action::Dragged(id, across, down));
            }
        }
        EditCommand::Rolled { id, by } => {
            if let Some(draft) = desk.form.as_mut() {
                draft.act(vfs, Action::Rolled(id, by));
            }
        }
        EditCommand::Moved { id, from, to } => {
            if let Some(draft) = desk.form.as_mut() {
                draft.act(vfs, Action::Moved(id, from as usize, to as usize));
            }
        }
        EditCommand::Sized { id, across, down } => {
            if let Some(draft) = desk.form.as_mut() {
                draft.act(vfs, Action::Sized(id, across, down));
            }
        }
        EditCommand::Lapsed => {
            if let Some(draft) = desk.form.as_mut() {
                draft.act(vfs, Action::Lapsed);
            }
        }
        EditCommand::Upload { id, .. } => {
            let given = worker::attached(call).and_then(|held| held.dyn_into::<File>().ok()).and_then(|file| {
                let read = FileReaderSync::new().and_then(|reader| reader.read_as_array_buffer(&file));

                read.inspect_err(|err| warn!("An uploaded file could not be read: {}", worker::describe(err.clone()))).ok()
            });

            if let (Some(buffer), Some(draft)) = (given, desk.form.as_mut()) {
                draft.act(vfs, Action::Given(id, Uint8Array::new(&buffer).to_vec()));
            }
        }
        EditCommand::Restore => {
            if let Some(draft) = desk.form.as_mut() {
                draft.restore(vfs);
                draft.persist(vfs);
            }
        }
        EditCommand::Finish => {
            finish(desk, engine);
            state.changed = mended(engine, call, desk, desk.formed.clone(), true);
            desk.formed = None;
        }
        _ => {}
    }
}
