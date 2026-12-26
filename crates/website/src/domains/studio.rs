mod atlas;
mod blame;
mod handle;
mod manage;
mod panel;
mod timeline;
mod tree;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use tracing::warn;

use codex::combat::Entity;
use codex::graphics::rig::{Animation, Rig, SpriteSheet};
use codex::graphics::tools::crash::{self, Sited};
use foundry::domains::cat::animation as cat_animation;
use foundry::domains::cat::scanner::CatEntry;
use foundry::domains::enemy::animation as enemy_animation;
use foundry::domains::enemy::scanner::EnemyEntry;
use foundry::domains::settings::{Faults, Settings as GameSettings};
use foundry::domains::studio::{self as sets, Aim, Roster, Slot};
use foundry::systems::animation::authoring::{Imgcut, Maanim, Mamodel};
use foundry::systems::animation::posing::Gizmo;
use foundry::systems::animation::MotionSet;
use foundry::Vfs;

use crate::app::remember_settings;
use crate::domains::mods::{self, Caches};
use crate::platform::edit::EditCommand;
use crate::platform::studio::{StudioCommand, StudioShelf};
use crate::platform::{Fetched, Picked, Platform};
use crate::systems::animation::{self, Motions, Staged, Viewer};
use crate::systems::catalog::{self, Catalogs, Load};
use crate::systems::context::{self, Shared};
use crate::systems::library::Library;
use crate::systems::lock;

use blame::Blame;

const NEEDS_MOUSE: &str = "Studio needs a mouse\nOpen it on a desktop browser";
const LOADING_NOTICE: &str = "Loading animation\u{2026}";
const NO_SET_NOTICE: &str = "No set is loaded";
const NO_SET_HINT: &str = "Open Manage to import, pick or create a set";
const WRITE_FAILED_NOTICE: &str = "The last change could not be saved";
const ENTITY_FAULT: &str = "This entity may cause a game crash\nPlease find the issue and resolve it";
const PINNED_NOTICE: &str = "The offset row is pinned to this part\nMoving it cancels out and the game draws it unmoved";
const UNDO_STEPS: usize = 25;
const COALESCE_MS: f64 = 700.0;
const SAVE_MS: u32 = 400;
const CONFIRM_MS: u32 = 2000;
const NOTICE_MS: f64 = 6000.0;
const RENAME_MS: u32 = 700;
const MOD_MOUNT: &str = "mod";
const SHEET_EXTENSION: &str = "png";
const CUTS_EXTENSION: &str = "imgcut";
const MODEL_EXTENSION: &str = "mamodel";
const ANIM_EXTENSION: &str = "maanim";
const ZIP_MIME: &str = "application/zip";
const ZIP_EXTENSION: &str = "zip";
const SHEET_HEAD: usize = 12;
const X_KIND: i32 = 4;
const Y_KIND: i32 = 5;
const UNDO_KEY: &str = "z";
const SET_KEY: &str = "studio-set";

const CONFIRM_LABEL: &str = "Are You Sure?";
const CONFIRM_SHORT_LABEL: &str = "Confirm?";
const FAILURE_LABEL: &str = "Failed!";
const CLOSE_LABEL: &str = "\u{00d7}";
const CONFIRM_MARK: &str = "?";
const SEPARATOR: &str = " \u{00b7} ";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Mode {
    Atlas,
    #[default]
    Entity,
}

impl Mode {
    fn other(self) -> Mode {
        match self {
            Mode::Atlas => Mode::Entity,
            Mode::Entity => Mode::Atlas,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Mode::Atlas => "Atlas",
            Mode::Entity => "Entity",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Focus {
    #[default]
    Curve,
    Part,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Readout {
    Facts,
    #[default]
    Timeline,
}

impl Readout {
    const ALL: [Readout; 2] = [Readout::Timeline, Readout::Facts];

    fn label(self) -> &'static str {
        match self {
            Readout::Facts => "Table",
            Readout::Timeline => "Timeline",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
enum Seat {
    #[default]
    Vacant,
    Library(String),
    Mount(String),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Unit {
    Cat(u32, usize),
    Enemy(u32),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tag {
    Key(usize, usize),
    Loop,
    Ease(usize),
    Keys,
    Field(usize),
    Axis(usize),
    Parts,
    Cut(usize, usize),
    Cuts,
    Gizmo(usize, Gizmo),
    Bulk,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Shipping {
    Idle,
    Running,
    Placed,
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Armed {
    Key(usize),
    Cut(usize),
    Import,
    Slot(Slot),
    Wipe,
    DropAnim,
    Ship,
    Item(usize),
}

#[derive(Clone)]
struct Docs {
    sheet_name: Box<str>,
    cuts_name: Box<str>,
    model_name: Box<str>,
    png: Arc<[u8]>,
    sheet: SpriteSheet,
    imgcut: Imgcut,
    model: Mamodel,
    anims: Vec<(Box<str>, Maanim)>,
}

fn named(path: &Path) -> Option<Box<str>> {
    path.file_name()?.to_str().map(Box::from)
}

fn extension(name: &str) -> String {
    name.rsplit_once('.').map_or_else(String::new, |(_, held)| held.to_lowercase())
}

fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(held, _)| held)
}

fn slotted(files: &Fetched, wanted: &str) -> Option<usize> {
    files.iter().position(|(name, _)| extension(name) == wanted)
}

impl Docs {
    fn read(vfs: &Vfs, set: &MotionSet) -> Option<Docs> {
        let rigging = &set.motions.first()?.rig;
        let (sheet_name, cuts_name, model_name) = (named(&rigging.png.path)?, named(&rigging.cut.path)?, named(&rigging.model.path)?);
        let png = vfs.load(&sheet_name)?;
        let imgcut = Imgcut::parse(&vfs.load(&cuts_name)?).ok()?;
        let model = Mamodel::parse(&vfs.load(&model_name)?).ok()?;
        let sheet = SpriteSheet::parse(&png, imgcut.write()).ok()?;
        let anims = set
            .motions
            .iter()
            .filter_map(|motion| {
                let name = named(&motion.file.as_ref()?.path)?;
                let doc = Maanim::parse(&vfs.load(&name)?).ok()?;

                Some((name, doc))
            })
            .collect();

        Some(Docs { sheet_name, cuts_name, model_name, png, sheet, imgcut, model, anims })
    }

    fn parse(files: &Fetched) -> Option<Docs> {
        let (sheet, cuts, model) = (files.get(slotted(files, SHEET_EXTENSION)?)?, files.get(slotted(files, CUTS_EXTENSION)?)?, files.get(slotted(files, MODEL_EXTENSION)?)?);
        let imgcut = Imgcut::parse(&cuts.1).inspect_err(|err| warn!("{} could not be parsed: {err}", cuts.0)).ok()?;
        let held = Mamodel::parse(&model.1).inspect_err(|err| warn!("{} could not be parsed: {err}", model.0)).ok()?;
        let cut = SpriteSheet::parse(&sheet.1, imgcut.write()).inspect_err(|err| warn!("{} could not be cut: {err}", sheet.0)).ok()?;
        let anims = files
            .iter()
            .filter(|(name, _)| extension(name) == ANIM_EXTENSION)
            .filter_map(|(name, bytes)| Maanim::parse(bytes).inspect_err(|err| warn!("{name} could not be parsed: {err}")).ok().map(|doc| (name.clone(), doc)))
            .collect();

        Some(Docs { sheet_name: sheet.0.clone(), cuts_name: cuts.0.clone(), model_name: model.0.clone(), png: Arc::clone(&sheet.1), sheet: cut, imgcut, model: held, anims })
    }

    fn recut(&mut self) -> bool {
        match SpriteSheet::parse(&self.png, self.imgcut.write()) {
            Ok(sheet) => {
                self.sheet = sheet;

                true
            }
            Err(err) => {
                warn!("The sheet could not be cut again: {err}");

                false
            }
        }
    }

    fn rig(&self) -> Arc<Rig> {
        Arc::new(Rig { model: self.model.model().clone(), sheet: self.sheet.clone() })
    }

    fn staged(&self) -> HashMap<Box<str>, Arc<Animation>> {
        self.anims.iter().map(|(name, doc)| (name.clone(), doc.shared())).collect()
    }

    fn names(&self) -> Vec<Box<str>> {
        [self.sheet_name.clone(), self.cuts_name.clone(), self.model_name.clone()].into_iter().chain(self.anims.iter().map(|(name, _)| name.clone())).collect()
    }

    fn bytes(&self, name: &str) -> Option<Arc<[u8]>> {
        if name == &*self.sheet_name {
            return Some(Arc::clone(&self.png));
        }

        if name == &*self.cuts_name {
            return Some(Arc::from(self.imgcut.write()));
        }

        if name == &*self.model_name {
            return Some(Arc::from(self.model.write()));
        }

        self.anims.iter().find(|(held, _)| &**held == name).map(|(_, doc)| Arc::from(doc.write()))
    }

    fn anim(&self, name: Option<&str>) -> Option<usize> {
        self.anims.iter().position(|(held, _)| Some(&**held) == name)
    }

    fn files(&self) -> Fetched {
        self.names().into_iter().filter_map(|name| self.bytes(&name).map(|bytes| (name, bytes))).collect()
    }
}

struct Mark {
    tag: Tag,
    anchor: Option<Box<str>>,
    at: f64,
}

struct Muster<'a> {
    cats: &'a [CatEntry],
    enemies: &'a [EnemyEntry],
}

impl Roster for Muster<'_> {
    fn cat(&self, id: u32, form: usize) -> Option<String> {
        let held = self.cats.iter().find(|cat| cat.id == id)?;

        held.forms.get(form)?.then(|| held.names.get(form).and_then(Clone::clone).unwrap_or_default())
    }

    fn cat_named(&self, name: &str) -> Option<(u32, usize)> {
        if name.trim().is_empty() {
            return None;
        }

        self.cats.iter().find_map(|cat| cat.names.iter().position(|held| held.as_deref() == Some(name)).map(|form| (cat.id, form)))
    }

    fn enemy(&self, id: u32) -> Option<String> {
        self.enemies.iter().find(|enemy| enemy.id == id).map(|enemy| enemy.name.clone())
    }

    fn enemy_named(&self, name: &str) -> Option<u32> {
        if name.trim().is_empty() {
            return None;
        }

        self.enemies.iter().find(|enemy| enemy.name == name).map(|enemy| enemy.id)
    }
}

fn rosters(catalogs: Catalogs) -> (Rc<Vec<CatEntry>>, Rc<Vec<EnemyEntry>>) {
    let cats = match catalogs.cats() {
        Load::Ready(cats) => cats,
        _ => Rc::default(),
    };
    let enemies = match catalogs.enemies() {
        Load::Ready(enemies) => enemies,
        _ => Rc::default(),
    };

    (cats, enemies)
}

#[derive(Clone, Copy)]
pub(crate) struct StudioState {
    known: Signal<Vec<String>>,
    seat: Signal<Seat>,
    typed: Signal<String>,
    loose: Signal<Fetched>,
    docs: Signal<Option<Docs>>,
    unit: Signal<Option<Unit>>,
    stats: Signal<Option<Rc<Entity>>>,
    lifting: Signal<bool>,
    loaded: Signal<Option<String>>,
    mode: Signal<Mode>,
    readout: Signal<Readout>,
    dials: Signal<usize>,
    focus: Signal<Focus>,
    part: Signal<Option<usize>>,
    track: Signal<Option<usize>>,
    expanded: Signal<HashSet<usize>>,
    loose_open: Signal<bool>,
    cut: Signal<Option<usize>>,
    framing: Signal<Option<usize>>,
    anim: Signal<Option<Box<str>>>,
    armed: Signal<Option<Armed>>,
    armed_round: Signal<u32>,
    dirty: Signal<HashSet<Box<str>>>,
    gone: Signal<Vec<Box<str>>>,
    history: Signal<Vec<Docs>>,
    last: Signal<Option<Rc<Mark>>>,
    holding: Signal<bool>,
    opened: Signal<bool>,
    round: Signal<u32>,
    failed: Signal<bool>,
    flash: Signal<Option<(String, f64)>>,
    aimed: Signal<String>,
    shipping: Signal<Shipping>,
    managing: Signal<bool>,
    onioning: Signal<bool>,
    shipping_to: Signal<bool>,
    tracked: Signal<Option<String>>,
    renaming: Signal<u32>,
    seeded: Signal<bool>,
    drift: Signal<Vec<(usize, f32)>>,
    winding: Signal<f32>,
    sliding: Signal<Option<handle::Slide>>,
    sight: Signal<(f32, f32, f32)>,
    menu: Signal<Option<tree::Summon>>,
    reveal: Signal<Option<usize>>,
    staged: Staged,
}

pub(crate) fn provide() -> StudioState {
    use_context_provider(|| StudioState {
        known: Signal::new(Vec::new()),
        seat: Signal::new(Seat::Vacant),
        typed: Signal::new(String::new()),
        loose: Signal::new(Vec::new()),
        docs: Signal::new(None),
        unit: Signal::new(None),
        stats: Signal::new(None),
        lifting: Signal::new(false),
        loaded: Signal::new(None),
        mode: Signal::new(Mode::default()),
        readout: Signal::new(Readout::default()),
        dials: Signal::new(0),
        focus: Signal::new(Focus::default()),
        part: Signal::new(None),
        track: Signal::new(None),
        expanded: Signal::new(HashSet::new()),
        loose_open: Signal::new(false),
        cut: Signal::new(None),
        framing: Signal::new(None),
        anim: Signal::new(None),
        armed: Signal::new(None),
        armed_round: Signal::new(0),
        dirty: Signal::new(HashSet::new()),
        gone: Signal::new(Vec::new()),
        history: Signal::new(Vec::new()),
        last: Signal::new(None),
        holding: Signal::new(false),
        opened: Signal::new(false),
        round: Signal::new(0),
        failed: Signal::new(false),
        flash: Signal::new(None),
        aimed: Signal::new(String::new()),
        shipping: Signal::new(Shipping::Idle),
        managing: Signal::new(false),
        onioning: Signal::new(false),
        shipping_to: Signal::new(false),
        tracked: Signal::new(None),
        renaming: Signal::new(0),
        seeded: Signal::new(false),
        drift: Signal::new(Vec::new()),
        winding: Signal::new(1.0),
        sliding: Signal::new(None),
        sight: Signal::new((0.0, 0.0, 1.0)),
        menu: Signal::new(None),
        reveal: Signal::new(None),
        staged: Staged::new(),
    })
}

pub(crate) fn state() -> StudioState {
    use_context::<StudioState>()
}

fn vacant(wanted: &str, known: &[String]) -> String {
    let base = sets::sanitize(wanted);
    let taken = |name: &str| known.iter().any(|held| held.eq_ignore_ascii_case(name));

    if !taken(&base) {
        return base;
    }

    (1..).map(|at| format!("{base}{at}")).find(|name| !taken(name)).unwrap_or(base)
}

impl StudioState {
    fn root(self) -> PathBuf {
        match &*self.seat.read() {
            Seat::Library(name) => PathBuf::from("studio").join(name),
            Seat::Mount(title) => PathBuf::from("mods").join(title),
            Seat::Vacant => PathBuf::new(),
        }
    }

    fn held(self) -> sets::Set {
        let root = self.root();
        let seated = |name: &str| root.join(name);
        let name = match &*self.seat.read() {
            Seat::Library(name) => name.clone(),
            Seat::Mount(_) => self.docs.read().as_ref().map_or_else(String::new, |docs| stem(&docs.model_name).to_owned()),
            Seat::Vacant => String::new(),
        };

        if let Some(docs) = self.docs.read().as_ref() {
            return sets::Set {
                name,
                sheet: Some(seated(&docs.sheet_name)),
                cuts: Some(seated(&docs.cuts_name)),
                model: Some(seated(&docs.model_name)),
                anims: docs.anims.iter().map(|(name, _)| seated(name)).collect(),
            };
        }

        let files = self.loose.read();
        let slot = |wanted: &str| slotted(&files, wanted).and_then(|at| files.get(at)).map(|(name, _)| seated(name));

        sets::Set {
            name,
            sheet: slot(SHEET_EXTENSION),
            cuts: slot(CUTS_EXTENSION),
            model: slot(MODEL_EXTENSION),
            anims: files.iter().filter(|(name, _)| extension(name) == ANIM_EXTENSION).map(|(name, _)| seated(name)).collect(),
        }
    }

    fn sealed(self) -> bool {
        matches!(&*self.seat.read(), Seat::Mount(_))
    }

    fn chosen(self) -> Option<usize> {
        match ((self.mode)(), (self.focus)()) {
            (Mode::Atlas, _) => None,
            (_, Focus::Part) => (self.part)(),
            (_, Focus::Curve) => {
                let held = self.docs.read();
                let doc = held.as_ref().and_then(|docs| docs.anim((self.anim)().as_deref()).and_then(|at| docs.anims.get(at)))?;

                usize::try_from(doc.1.track((self.track)()?)?.part).ok()
            }
        }
    }

    fn channeled(self) -> bool {
        (self.focus)() == Focus::Curve && (self.track)().is_some() && self.docs.read().as_ref().is_some_and(|docs| docs.anim((self.anim)().as_deref()).is_some())
    }

    fn restage(self) {
        let (mut rig, mut anims) = (self.staged.rig, self.staged.anims);
        let held = self.docs.peek();

        rig.set(held.as_ref().map(Docs::rig));
        anims.set(held.as_ref().map(Docs::staged).unwrap_or_default());
    }

    fn reset(self) {
        let (mut history, mut part, mut track, mut cut, mut framing, mut expanded, mut loose_open, mut last, mut seeded, mut dirty, mut gone, mut focus, mut tracked) =
            (self.history, self.part, self.track, self.cut, self.framing, self.expanded, self.loose_open, self.last, self.seeded, self.dirty, self.gone, self.focus, self.tracked);
        let (mut shown, mut grip, mut sight) = (self.staged.shown, self.staged.grip, self.sight);

        history.set(Vec::new());
        part.set(None);
        track.set(None);
        cut.set(None);
        framing.set(None);
        expanded.set(HashSet::new());
        loose_open.set(false);
        last.set(None);
        seeded.set(false);
        dirty.set(HashSet::new());
        gone.set(Vec::new());
        focus.set(Focus::Curve);
        tracked.set(None);
        shown.set(false);
        grip.set(None);
        sight.set((0.0, 0.0, 1.0));
    }

    fn sided(self, platform: &Platform, settings: Signal<GameSettings>) {
        let mut settings = settings;
        let side = self.docs.peek().as_ref().and_then(|docs| sets::stem_side(stem(&docs.model_name))).filter(|_| self.sealed());

        if let Some(side) = side.filter(|_| settings.peek().studio.auto_faults) {
            settings.write().studio.faults = Faults::of(side);
            remember_settings(platform, &settings.peek());
        }
    }

    fn seed(self) {
        let (mut seeded, mut expanded) = (self.seeded, self.expanded);

        if *seeded.peek() {
            return;
        }

        let held = self.docs.peek();
        let Some(docs) = held.as_ref() else {
            return;
        };

        seeded.set(true);

        if let [only] = tree::roots(docs.model.model()).as_slice() {
            expanded.write().insert(*only);
        }
    }

    fn vacate(self) {
        let (mut seat, mut typed, mut loose, mut docs, mut unit, mut loaded, mut stats) = (self.seat, self.typed, self.loose, self.docs, self.unit, self.loaded, self.stats);

        seat.set(Seat::Vacant);
        typed.set(String::new());
        loose.set(Vec::new());
        docs.set(None);
        unit.set(None);
        loaded.set(None);
        stats.set(None);
        self.reset();
        self.restage();
    }

    fn adopt(self, name: String, files: Fetched) {
        let (mut seat, mut typed, mut loose, mut docs, mut unit, mut loaded, mut stats) = (self.seat, self.typed, self.loose, self.docs, self.unit, self.loaded, self.stats);
        let mut files = files;

        files.sort_by(|(left, _), (right, _)| left.cmp(right));
        self.reset();
        unit.set(None);
        loaded.set(None);
        stats.set(None);
        docs.set(Docs::parse(&files));
        loose.set(files);
        typed.set(name.clone());
        seat.set(Seat::Library(name));
        self.seed();
        self.restage();
    }

    fn mounted(self, key: String, fresh: Option<Docs>) {
        let (mut docs, mut loaded) = (self.docs, self.loaded);

        docs.set(fresh);
        loaded.set(Some(key));
        self.seed();
        self.restage();
    }

    fn wanted(self, tag: Tag, anchor: Option<&str>, now: f64) -> bool {
        let held = self.last.peek();
        let Some(last) = held.as_ref() else {
            return true;
        };
        let same = last.tag == tag && last.anchor.as_deref() == anchor;

        if *self.holding.peek() {
            return !*self.opened.peek() || !same;
        }

        !same || now - last.at >= COALESCE_MS
    }

    fn hold(self) {
        let (mut holding, mut opened) = (self.holding, self.opened);

        holding.set(true);
        opened.set(false);
    }

    fn release(self) {
        let (mut holding, mut opened) = (self.holding, self.opened);

        holding.set(false);
        opened.set(false);
    }

    fn anchor(self, tag: Tag) -> Option<Box<str>> {
        let held = self.docs.peek();
        let docs = held.as_ref()?;

        match tag {
            Tag::Key(..) | Tag::Loop | Tag::Ease(_) | Tag::Keys | Tag::Gizmo(_, Gizmo::Channel) => self.anim.peek().clone(),
            Tag::Field(_) | Tag::Axis(_) | Tag::Parts | Tag::Gizmo(_, Gizmo::Model) => Some(docs.model_name.clone()),
            Tag::Cut(..) | Tag::Cuts => Some(docs.cuts_name.clone()),
            Tag::Bulk => None,
        }
    }

    fn edit(self, platform: &Platform, tag: Tag, change: impl FnOnce(&mut Docs) -> Vec<Box<str>>) -> bool {
        let (mut docs, mut history, mut last, mut opened, mut dirty) = (self.docs, self.history, self.last, self.opened, self.dirty);
        let Some(before) = docs.peek().clone() else {
            return false;
        };
        let touched = docs.write().as_mut().map(change).unwrap_or_default();

        if touched.is_empty() {
            return false;
        }

        let now = platform.host().now();
        let anchor = self.anchor(tag);

        if self.wanted(tag, anchor.as_deref(), now) {
            let mut held = history.write();

            held.push(before);

            if held.len() > UNDO_STEPS {
                held.remove(0);
            }

            last.set(Some(Rc::new(Mark { tag, anchor, at: now })));
            opened.set(*self.holding.peek());
        }

        dirty.write().extend(touched);
        self.restage();
        self.schedule(platform);

        true
    }

    fn undo(self, platform: &Platform) {
        let (mut docs, mut history, mut dirty, mut last, mut gone) = (self.docs, self.history, self.dirty, self.last, self.gone);
        let Some(earlier) = history.write().pop() else {
            return;
        };
        let lost: Vec<Box<str>> = docs.peek().as_ref().map(|held| held.names().into_iter().filter(|name| !earlier.names().contains(name)).collect()).unwrap_or_default();

        last.set(None);
        dirty.write().extend(earlier.names());
        gone.write().extend(lost);
        docs.set(Some(earlier));
        self.clamp();
        self.restage();
        self.schedule(platform);
    }

    fn clamp(self) {
        let (mut part, mut track, mut cut) = (self.part, self.track, self.cut);
        let held = self.docs.peek();
        let Some(docs) = held.as_ref() else {
            return;
        };
        let tracks = docs.anim(self.anim.peek().as_deref()).and_then(|at| docs.anims.get(at)).map_or(0, |(_, doc)| doc.tracks().len());

        if part.peek().is_some_and(|at| at >= docs.model.count()) {
            part.set(None);
        }

        if track.peek().is_some_and(|at| at >= tracks) {
            track.set(None);
        }

        if cut.peek().is_some_and(|at| at >= docs.imgcut.count()) {
            cut.set(None);
        }
    }

    fn schedule(self, platform: &Platform) {
        let mut round = self.round;
        let next = round.peek().wrapping_add(1);
        let platform = platform.clone();

        round.set(next);

        spawn_forever(async move {
            platform.host().sleep(SAVE_MS).await;

            if *self.round.peek() == next {
                self.flush(&platform).await;
            }
        });
    }

    async fn shelf(self, platform: &Platform, command: StudioCommand) -> Option<StudioShelf> {
        let mut known = self.known;

        match platform.host().studio(command).await {
            Ok(shelf) => {
                known.set(shelf.sets.clone());

                if let Some(reason) = &shelf.refused {
                    warn!("The Studio sets store refused a request: {reason}");

                    return None;
                }

                Some(shelf)
            }
            Err(fault) => {
                warn!("The Studio sets store could not be reached: {fault}");

                None
            }
        }
    }

    async fn flush(self, platform: &Platform) {
        let (mut dirty, mut gone, mut failed, mut loose) = (self.dirty, self.gone, self.failed, self.loose);
        let names: Vec<Box<str>> = dirty.write().drain().collect();
        let dropped: Vec<Box<str>> = gone.write().drain(..).collect();
        let files: Fetched = {
            let held = self.docs.peek();

            names.into_iter().filter_map(|name| held.as_ref().and_then(|docs| docs.bytes(&name)).map(|bytes| (name, bytes))).collect()
        };
        let dropped: Vec<Box<str>> = dropped.into_iter().filter(|name| !files.iter().any(|(held, _)| held == name)).collect();

        if files.is_empty() && dropped.is_empty() {
            return;
        }

        let seat = self.seat.peek().clone();

        match seat {
            Seat::Library(set) => {
                {
                    let mut held = loose.write();

                    held.retain(|(name, _)| !dropped.contains(name) && !files.iter().any(|(fresh, _)| fresh == name));
                    held.extend(files.iter().cloned());
                    held.sort_by(|(left, _), (right, _)| left.cmp(right));
                }

                let kept = self.shelf(platform, StudioCommand::Keep { set, files, gone: dropped }).await.is_some();

                failed.set(!kept);
            }
            Seat::Mount(_) => {
                for (name, bytes) in files {
                    let outcome = platform.host().edit(EditCommand::Stored { name: name.clone(), bytes: bytes.to_vec() }, Box::new(|_| {})).await;
                    let kept = outcome.as_ref().is_ok_and(|state| state.refused.is_none());

                    if let Err(fault) = &outcome {
                        warn!("{name} could not be sent to the mod: {fault}");
                    }

                    failed.set(!kept);
                }

                for name in dropped {
                    if let Err(fault) = platform.host().edit(EditCommand::Dropped { name: name.clone() }, Box::new(|_| {})).await {
                        warn!("{name} could not be removed from the mod: {fault}");
                    }
                }
            }
            Seat::Vacant => {}
        }
    }

    async fn settle(self, platform: &Platform, caches: &Caches, settings: Signal<GameSettings>) {
        self.flush(platform).await;

        if !self.sealed() {
            return;
        }

        match platform.host().edit(EditCommand::Settled, Box::new(|_| {})).await {
            Ok(state) => {
                if let Some(changed) = state.changed {
                    caches.absorb(platform, settings, changed);
                }
            }
            Err(fault) => warn!("The mod could not be settled after Studio wrote to it: {fault}"),
        }
    }

    fn raise(self, platform: &Platform, text: String) {
        let mut flash = self.flash;

        flash.set(Some((text, platform.host().now())));

        let platform = platform.clone();

        spawn_forever(async move {
            platform.host().sleep(NOTICE_MS as u32).await;

            let mut flash = self.flash;
            let spent = flash.peek().as_ref().is_some_and(|(_, at)| platform.host().now() - at >= NOTICE_MS - 1.0);

            if spent {
                flash.set(None);
            }
        });
    }

    fn confirmed(self, platform: &Platform, wanted: Armed) -> bool {
        let (mut armed, mut round) = (self.armed, self.armed_round);

        if *armed.peek() == Some(wanted) {
            armed.set(None);

            return true;
        }

        let next = round.peek().wrapping_add(1);
        let platform = platform.clone();

        round.set(next);
        armed.set(Some(wanted));

        spawn_forever(async move {
            platform.host().sleep(CONFIRM_MS).await;

            let mut armed = self.armed;

            if *self.armed_round.peek() == next {
                armed.set(None);
            }
        });

        false
    }

    fn armed_for(self, wanted: Armed) -> bool {
        (self.armed)() == Some(wanted)
    }

    fn select_part(self, part: Option<usize>) {
        let (mut held, mut focus) = (self.part, self.focus);

        focus.set(Focus::Part);
        held.set(part);
    }

    fn select_track(self, track: usize) {
        let (mut held, mut focus) = (self.track, self.focus);

        focus.set(Focus::Curve);
        held.set(Some(track));
    }

    fn unfold(self, part: usize) {
        let mut expanded = self.expanded;
        let held = self.docs.peek();
        let Some(docs) = held.as_ref() else {
            return;
        };
        let mut at = part;

        for _ in 0..docs.model.count() {
            expanded.write().insert(at);

            let Some(parent) = docs.model.field(at, 0).and_then(|parent| usize::try_from(parent).ok()) else {
                return;
            };

            if parent == at || parent >= docs.model.count() {
                return;
            }

            at = parent;
        }
    }

    fn spotlight(self, part: usize) {
        let mut reveal = self.reveal;

        self.unfold(part);
        self.select_part(Some(part));
        reveal.set(Some(part));
    }

    fn blame(self, settings: &GameSettings) -> Blame {
        let held = self.docs.read();
        let Some(docs) = held.as_ref() else {
            return Blame::default();
        };
        let faulting = settings.studio.faults;
        let Some(side) = faulting.side() else {
            return Blame::default();
        };
        let name = (self.anim)();
        let anim = match (self.mode)() {
            Mode::Entity => docs.anim(name.as_deref()).and_then(|at| docs.anims.get(at)).map(|(_, doc)| doc.shared()),
            Mode::Atlas => None,
        };
        let slotted = self.sealed() && name.as_deref().is_some_and(|name| sets::attack_slot(&self.root().join(name)));
        let forced = faulting.attacking() && !slotted;
        let unit = self.sealed().then(|| sets::stem_id(stem(&docs.model_name))).flatten();
        let sheet: Vec<Sited> = crash::image_faults(&docs.png[..docs.png.len().min(SHEET_HEAD)]);

        Blame::of(docs.model.model(), anim.as_deref(), unit, side, slotted || forced, forced, &sheet)
    }

    fn pinned(self, part: usize, row: Option<usize>) -> bool {
        let held = self.docs.read();

        row.zip(held.as_ref()).and_then(|(row, docs)| docs.model.anchor(row)).is_some_and(|anchor| usize::try_from(anchor).is_ok_and(|named| named == part))
    }

    fn zip(self, platform: &Platform, named: Option<&str>) {
        let mut shipping = self.shipping;
        let held = self.docs.peek();
        let Some(docs) = held.as_ref() else {
            shipping.set(Shipping::Failed);

            return;
        };
        let set = self.held();
        let title = match named.map(str::trim).filter(|held| !held.is_empty()) {
            Some(held) => sets::sanitize(held),
            None => match set.name.trim() {
                "" => stem(&docs.model_name).to_owned(),
                held => sets::sanitize(held),
            },
        };
        let files: Vec<(Box<str>, Vec<u8>)> = docs.files().into_iter().map(|(name, bytes)| (name, bytes.to_vec())).collect();

        platform.host().download(&format!("{title}.{ZIP_EXTENSION}"), ZIP_MIME, zipped(&files).into());
        shipping.set(Shipping::Placed);
    }

    fn rest(self, platform: &Platform) {
        let platform = platform.clone();

        spawn_forever(async move {
            platform.host().sleep(CONFIRM_MS).await;

            let mut shipping = self.shipping;

            if *shipping.peek() != Shipping::Running {
                shipping.set(Shipping::Idle);
            }
        });
    }

    fn aim(self, catalogs: Catalogs) -> Aim {
        let (cats, enemies) = rosters(catalogs);

        sets::resolve(&self.aimed.read(), &Muster { cats: &cats, enemies: &enemies })
    }

    async fn ship(self, platform: &Platform, caches: &Caches, settings: Signal<GameSettings>, aim: Aim, occupied: bool) {
        let (mut shipping, mut shipping_to) = (self.shipping, self.shipping_to);

        if *shipping.peek() == Shipping::Running {
            return;
        }

        if aim.stem().is_none() {
            let named = match &aim {
                Aim::Zip(name) => Some(name.clone()),
                _ => None,
            };

            shipping_to.set(false);
            self.zip(platform, named.as_deref());
            self.rest(platform);

            return;
        }

        if occupied && !self.confirmed(platform, Armed::Ship) {
            return;
        }

        shipping.set(Shipping::Running);
        shipping_to.set(false);

        let set = self.held();
        let shipped = {
            let held = self.docs.peek();

            held.as_ref().and_then(|docs| sets::shipment(&set, &aim, |path| named(path).and_then(|name| docs.bytes(&name)).map(|bytes| bytes.to_vec())))
        };
        let Some(shipped) = shipped else {
            shipping.set(Shipping::Failed);
            self.rest(platform);

            return;
        };
        let mut landed = true;

        for (name, bytes) in shipped.files {
            let outcome = platform.host().edit(EditCommand::Stored { name: name.clone().into(), bytes }, Box::new(|_| {})).await;

            if let Err(fault) = &outcome {
                warn!("{name} could not be shipped into the mod: {fault}");
            }

            landed &= outcome.is_ok_and(|state| state.refused.is_none());
        }

        match platform.host().edit(EditCommand::Settled, Box::new(|_| {})).await {
            Ok(state) => {
                if let Some(changed) = state.changed {
                    caches.absorb(platform, settings, changed);
                }
            }
            Err(fault) => warn!("The mod could not be settled after Studio shipped into it: {fault}"),
        }

        if landed && shipped.stray > 0 {
            self.raise(platform, format!("Failed to map {} files to Entity\nManual clean-up may be needed", shipped.stray));
        }

        shipping.set(if landed { Shipping::Placed } else { Shipping::Failed });
        self.rest(platform);
    }

    async fn restock(self, platform: &Platform) {
        self.shelf(platform, StudioCommand::Held).await;
    }

    async fn recall(self, platform: &Platform, caches: &Caches, settings: Signal<GameSettings>, name: String) {
        self.settle(platform, caches, settings).await;

        if name.is_empty() {
            self.vacate();

            return;
        }

        match self.shelf(platform, StudioCommand::Open(name.clone())).await {
            Some(shelf) => self.adopt(name, shelf.files),
            None => self.vacate(),
        }
    }

    async fn found(self, platform: &Platform, caches: &Caches, settings: Signal<GameSettings>, wanted: &str, files: Fetched) {
        self.settle(platform, caches, settings).await;

        let name = vacant(wanted, &self.known.peek());

        if self.shelf(platform, StudioCommand::Keep { set: name.clone(), files: files.clone(), gone: Vec::new() }).await.is_some() {
            self.adopt(name, files);
        }
    }

    async fn seeded(self, platform: &Platform, caches: &Caches, settings: Signal<GameSettings>) {
        let name = vacant(sets::SEED_NAME, &self.known.peek());
        let files: Fetched = sets::seeded(&name).into_iter().map(|(file, bytes)| (Box::from(file), Arc::from(bytes))).collect();

        self.settle(platform, caches, settings).await;

        if self.shelf(platform, StudioCommand::Keep { set: name.clone(), files: files.clone(), gone: Vec::new() }).await.is_some() {
            self.adopt(name, files);
        }
    }

    async fn imported(self, platform: &Platform, caches: &Caches, settings: Signal<GameSettings>, picked: Vec<Picked>) {
        let rigged = |name: &str| matches!(extension(name).as_str(), SHEET_EXTENSION | CUTS_EXTENSION | MODEL_EXTENSION);
        let Some(base) = picked.iter().find(|file| rigged(&file.name)).map(|file| stem(&file.name).to_owned()) else {
            return;
        };
        let held = |wanted: &str| {
            picked
                .iter()
                .find(|file| extension(&file.name) == wanted && stem(&file.name) == base)
                .or_else(|| picked.iter().find(|file| extension(&file.name) == wanted))
                .and_then(|file| file.bytes.clone().map(|bytes| (Box::from(file.name.as_str()), bytes)))
        };
        let kin = picked.iter().any(|file| extension(&file.name) == ANIM_EXTENSION && file.name.starts_with(&base));
        let anims = picked
            .iter()
            .filter(|file| extension(&file.name) == ANIM_EXTENSION && (!kin || file.name.starts_with(&base)))
            .filter_map(|file| file.bytes.clone().map(|bytes| (Box::from(file.name.as_str()), bytes)));
        let files: Fetched = [held(SHEET_EXTENSION), held(CUTS_EXTENSION), held(MODEL_EXTENSION)].into_iter().flatten().chain(anims).collect();

        self.found(platform, caches, settings, &base, files).await;
    }

    async fn placed(self, platform: &Platform, caches: &Caches, settings: Signal<GameSettings>, slot: Slot, picked: Picked) {
        let Some(bytes) = picked.bytes.clone() else {
            return;
        };
        let wanted = slot.extension();
        let seat = self.seat.peek().clone();

        if self.docs.peek().is_some() {
            let swapped = self.edit(platform, Tag::Bulk, |docs| {
                let (earlier, name) = match slot {
                    Slot::Sheet => (Some(std::mem::replace(&mut docs.png, Arc::clone(&bytes))), docs.sheet_name.clone()),
                    Slot::Cuts => (None, docs.cuts_name.clone()),
                    Slot::Model => (None, docs.model_name.clone()),
                };
                let fitted = match slot {
                    Slot::Sheet => docs.recut(),
                    Slot::Cuts => Imgcut::parse(&bytes).is_ok_and(|parsed| {
                        docs.imgcut = parsed;

                        docs.recut()
                    }),
                    Slot::Model => Mamodel::parse(&bytes).is_ok_and(|parsed| {
                        docs.model = parsed;

                        true
                    }),
                };

                match (fitted, earlier) {
                    (true, _) => vec![name],
                    (false, Some(earlier)) => {
                        docs.png = earlier;

                        Vec::new()
                    }
                    (false, None) => Vec::new(),
                }
            });

            if swapped {
                self.clamp();
            }

            return;
        }

        let file: (Box<str>, Arc<[u8]>) = (Box::from(picked.name.as_str()), bytes);

        match seat {
            Seat::Library(set) => {
                let seated = slotted(&self.loose.peek(), wanted).and_then(|at| self.loose.peek().get(at).map(|(name, _)| name.clone()));
                let kept: (Box<str>, Arc<[u8]>) = (seated.unwrap_or(file.0), file.1);
                let mut files = self.loose.peek().clone();

                files.retain(|(name, _)| *name != kept.0);
                files.push(kept.clone());

                if self.shelf(platform, StudioCommand::Keep { set: set.clone(), files: vec![kept], gone: Vec::new() }).await.is_some() {
                    self.adopt(set, files);
                }
            }
            Seat::Vacant => {
                let typed = self.typed.peek().clone();
                let wanted = if typed.trim().is_empty() { sets::DEFAULT_NAME.to_owned() } else { typed };

                self.found(platform, caches, settings, &wanted, vec![file]).await;
            }
            Seat::Mount(_) => {}
        }
    }

    fn rename(self, platform: &Platform, typed: String) {
        let (mut held, mut renaming) = (self.typed, self.renaming);

        if self.sealed() {
            return;
        }

        let next = renaming.peek().wrapping_add(1);
        let platform = platform.clone();

        held.set(typed);
        renaming.set(next);

        spawn_forever(async move {
            platform.host().sleep(RENAME_MS).await;

            if *self.renaming.peek() != next {
                return;
            }

            let Seat::Library(from) = self.seat.peek().clone() else {
                return;
            };
            let wanted = sets::sanitize(&self.typed.peek());

            if wanted == from {
                return;
            }

            self.flush(&platform).await;

            let others: Vec<String> = self.known.peek().iter().filter(|held| **held != from).cloned().collect();
            let to = vacant(&wanted, &others);

            if self.shelf(&platform, StudioCommand::Rename { from, to: to.clone() }).await.is_some() {
                let (mut seat, mut typed) = (self.seat, self.typed);

                typed.set(to.clone());
                seat.set(Seat::Library(to));
            }
        });
    }

    async fn wiped(self, platform: &Platform) {
        let Seat::Library(name) = self.seat.peek().clone() else {
            return;
        };

        self.vacate();
        self.shelf(platform, StudioCommand::Drop(name)).await;
    }

    fn add_anims(self, platform: &Platform, picked: Vec<Picked>) {
        let fresh: Vec<(Box<str>, Maanim)> = picked
            .iter()
            .filter(|file| extension(&file.name) == ANIM_EXTENSION)
            .filter_map(|file| {
                let parsed = Maanim::parse(file.bytes.as_deref()?).inspect_err(|err| warn!("{} could not be parsed: {err}", file.name)).ok()?;

                Some((Box::from(file.name.as_str()), parsed))
            })
            .collect();

        self.edit(platform, Tag::Bulk, |docs| {
            let mut touched = Vec::new();

            for (name, doc) in fresh {
                if docs.anims.iter().all(|(held, _)| *held != name) {
                    touched.push(name.clone());
                    docs.anims.push((name, doc));
                }
            }

            touched
        });
    }

    fn new_anim(self, platform: &Platform, vfs: &Vfs) -> Option<String> {
        let sealed = self.sealed();
        let name: Box<str> = {
            let held = self.docs.peek();
            let docs = held.as_ref()?;
            let base = stem(&docs.model_name);
            let taken = |name: &str| docs.anims.iter().any(|(held, _)| &**held == name) || (sealed && vfs.rooted(MOD_MOUNT, name).is_some());

            (0..1000).map(|at| sets::track_file(base, at)).find(|name| !taken(name))?.into()
        };
        let doc = Maanim::parse(&sets::seeded_track()).ok()?;
        let added = name.clone();

        self.edit(platform, Tag::Bulk, |docs| {
            docs.anims.push((added.clone(), doc));

            vec![added]
        });

        self.held().slot_label(&self.root().join(&*name))
    }

    fn drop_anim(self, platform: &Platform) {
        let mut gone = self.gone;
        let Some(name) = self.anim.peek().clone() else {
            return;
        };
        let library = !self.sealed();
        let model = self.docs.peek().as_ref().map(|docs| docs.model_name.clone());
        let dropped = self.edit(platform, Tag::Bulk, |docs| {
            let before = docs.anims.len();

            docs.anims.retain(|(held, _)| *held != name);

            match (docs.anims.len() != before, model) {
                (true, Some(model)) => vec![model],
                _ => Vec::new(),
            }
        });

        if dropped && library {
            gone.write().push(name);
        }
    }

    fn rename_track(self, platform: &Platform, typed: String) -> Option<String> {
        let mut gone = self.gone;
        let held = self.anim.peek().clone()?;
        let renamed: Box<str> = sets::renamed_track(&typed).into();

        if renamed == held || self.docs.peek().as_ref().is_some_and(|docs| docs.anims.iter().any(|(name, _)| *name == renamed)) {
            return None;
        }

        let (from, to) = (held.clone(), renamed.clone());
        let moved = self.edit(platform, Tag::Bulk, |docs| match docs.anims.iter_mut().find(|(name, _)| *name == from) {
            Some(seat) => {
                seat.0 = to.clone();

                vec![to]
            }
            None => Vec::new(),
        });

        if !moved {
            return None;
        }

        gone.write().push(held);

        self.held().slot_label(&self.root().join(&*renamed)).or_else(|| Some(stem(&renamed).to_owned()))
    }

    fn occupied(self, vfs: &Vfs, aim: &Aim) -> bool {
        sets::seats(&self.held(), aim).iter().any(|seat| vfs.rooted(MOD_MOUNT, seat).is_some())
    }
}

fn checksum(bytes: &[u8]) -> u32 {
    let mut sum = u32::MAX;

    for byte in bytes {
        sum ^= u32::from(*byte);

        for _ in 0..8 {
            sum = if sum & 1 == 1 { (sum >> 1) ^ 0xedb8_8320 } else { sum >> 1 };
        }
    }

    !sum
}

pub(crate) fn zipped(files: &[(Box<str>, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut directory = Vec::new();
    let short = |value: usize| (value as u16).to_le_bytes();
    let long = |value: usize| (value as u32).to_le_bytes();

    for (name, bytes) in files {
        let at = out.len();
        let sum = checksum(bytes).to_le_bytes();
        let mut entry = Vec::new();

        entry.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0x21, 0]);
        entry.extend_from_slice(&sum);
        entry.extend_from_slice(&long(bytes.len()));
        entry.extend_from_slice(&long(bytes.len()));
        entry.extend_from_slice(&short(name.len()));
        entry.extend_from_slice(&[0, 0]);

        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&entry);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(bytes);

        directory.extend_from_slice(b"PK\x01\x02");
        directory.extend_from_slice(&[20, 0]);
        directory.extend_from_slice(&entry);
        directory.extend_from_slice(&[0; 10]);
        directory.extend_from_slice(&long(at));
        directory.extend_from_slice(name.as_bytes());
    }

    let start = out.len();

    out.extend_from_slice(&directory);
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&short(files.len()));
    out.extend_from_slice(&short(files.len()));
    out.extend_from_slice(&long(directory.len()));
    out.extend_from_slice(&long(start));
    out.extend_from_slice(&[0, 0]);
    out
}

#[derive(Clone)]
enum Subject {
    Cat(Rc<CatEntry>, usize),
    Enemy(Rc<EnemyEntry>),
}

impl Subject {
    fn set_id(&self) -> String {
        match self {
            Subject::Cat(cat, form) => cat_animation::set_id(cat, *form),
            Subject::Enemy(enemy) => enemy_animation::set_id(enemy),
        }
    }

    fn motions(&self, vfs: &Vfs) -> MotionSet {
        match self {
            Subject::Cat(cat, form) => cat_animation::motions(cat, *form, vfs),
            Subject::Enemy(enemy) => enemy_animation::motions(enemy, vfs),
        }
    }

    fn stats(&self) -> Option<Entity> {
        match self {
            Subject::Cat(cat, form) => cat.stats.get(*form).and_then(Clone::clone),
            Subject::Enemy(enemy) => Some(enemy.stats.clone()),
        }
    }
}

fn subject(catalogs: Catalogs, unit: Unit) -> Option<Subject> {
    match unit {
        Unit::Cat(id, form) => match catalogs.cats() {
            Load::Ready(cats) => cats.iter().find(|cat| cat.id == id).map(|cat| Subject::Cat(Rc::new(cat.clone()), form)),
            _ => None,
        },
        Unit::Enemy(id) => match catalogs.enemies() {
            Load::Ready(enemies) => enemies.iter().find(|enemy| enemy.id == id).map(|enemy| Subject::Enemy(Rc::new(enemy.clone()))),
            _ => None,
        },
    }
}

impl StudioState {
    async fn open(self, platform: &Platform, caches: &Caches, settings: Signal<GameSettings>, title: String, wanted: Unit) {
        let (mut seat, mut typed, mut unit) = (self.seat, self.typed, self.unit);

        self.settle(platform, caches, settings).await;
        self.vacate();
        typed.set(String::new());
        seat.set(Seat::Mount(title));
        unit.set(Some(wanted));
    }

    pub(crate) async fn adopt_unit(self, platform: &Platform, caches: &Caches, settings: Signal<GameSettings>, mounted: Option<String>, wanted: Unit) {
        let Some(title) = mounted else {
            let (mut unit, mut lifting) = (self.unit, self.lifting);

            self.settle(platform, caches, settings).await;
            self.vacate();
            lifting.set(true);
            unit.set(Some(wanted));

            return;
        };

        self.open(platform, caches, settings, title, wanted).await;
    }

    fn unlatch(self) {
        if self.sealed() {
            self.vacate();
        }
    }
}

#[component]
fn Reader(globals: Shared) -> Element {
    let platform = use_context::<Platform>();
    let caches = mods::caches();
    let settings = context::settings();
    let library = use_context::<Library>();
    let catalogs = catalog::catalogs();
    let state = state();

    use_effect(move || {
        let generation = library.generation();
        let Some(wanted) = (state.unit)() else {
            return;
        };
        let Some(subject) = subject(catalogs, wanted) else {
            return;
        };
        let key = subject.set_id();
        let _ = generation;

        if !state.dirty.peek().is_empty() || state.loaded.peek().as_deref() == Some(key.as_str()) {
            return;
        }

        let vfs = &globals.0.vault().vfs;
        let (found, reads) = Vfs::witnessed(|| {
            let motions = subject.motions(vfs);

            Docs::read(vfs, &motions)
        });
        let reads: Vec<Box<str>> = reads.into_iter().collect();

        if found.is_none() && library.awaits(&reads) {
            return;
        }

        let mut stats = state.stats;

        stats.set(subject.stats().map(Rc::new));
        state.mounted(key.clone(), found);

        if *state.lifting.peek() {
            let mut lifting = state.lifting;
            let files = state.docs.peek().as_ref().map(Docs::files);

            lifting.set(false);

            if let Some(files) = files {
                let (platform, caches) = (platform.clone(), caches.clone());

                spawn_forever(async move { state.found(&platform, &caches, settings, &key, files).await });
            }

            return;
        }

        state.sided(&platform, settings);
    });

    rsx! {}
}

#[component]
fn Stage(globals: Shared) -> Element {
    let settings = context::settings();
    let library = use_context::<Library>();
    let state = state();
    let mut viewer = animation::viewer();
    let generation = library.generation();
    let motions = use_memo(use_reactive!(|(generation, globals)| {
        let set = state.held();
        let frames = settings.read().studio.frame_count;
        let stats = (state.stats)();
        let key = format!("{}:{generation}", set.key(frames, stats.as_deref()));

        Motions::of(key, || set.motions(frames, &globals.0.vault().vfs, stats.as_deref()))
    }));
    let chosen = viewer.chosen();
    let mut anim_signal = state.anim;

    use_context_provider(|| state.staged);

    use_effect(use_reactive!(|chosen| {
        let motions = motions.read();
        let named = motions
            .chosen(chosen.as_deref())
            .and_then(|index| motions.set().motions.get(index))
            .and_then(|motion| motion.file.as_ref())
            .and_then(|file| file.path.file_name()?.to_str().map(Box::<str>::from));

        if *anim_signal.peek() != named {
            let mut track = state.track;
            let wanted = {
                let held = state.docs.peek();
                let earlier = anim_signal.peek().clone();

                held.as_ref().and_then(|docs| docs.anim(earlier.as_deref()).and_then(|at| docs.anims.get(at))).and_then(|(_, doc)| tree::held_curve(doc, (*track.peek())?))
            };
            let found = wanted.and_then(|wanted| {
                let held = state.docs.peek();

                held.as_ref().and_then(|docs| docs.anim(named.as_deref()).and_then(|at| docs.anims.get(at))).and_then(|(_, doc)| tree::locate_curve(doc, &wanted))
            });
            let count = state.docs.peek().as_ref().map_or(0, |docs| docs.model.count());

            anim_signal.set(named);
            track.set(None);

            match (found, wanted.and_then(|wanted| usize::try_from(wanted.part).ok()).filter(|part| *part < count)) {
                (Some(at), _) => state.select_track(at),
                (None, Some(part)) => state.select_part(Some(part)),
                (None, None) => {}
            }
        }
    }));

    use_effect(move || {
        let (part, held) = (state.chosen(), (state.part)());
        let (mut picked, mut handled) = (state.staged.picked, state.staged.handled);

        if *picked.peek() != part {
            picked.set(part);
        }

        if *handled.peek() != held {
            handled.set(held);
        }
    });

    use_effect(move || {
        let alarms: Vec<usize> = {
            let motions = motions.read();
            let held = state.docs.read();
            let studio = settings.read().studio.clone();

            match (held.as_ref(), studio.faults.side()) {
                (Some(docs), Some(side)) => {
                    let rigged = !crash::model_faults(docs.model.model()).is_empty();

                    motions
                        .set()
                        .motions
                        .iter()
                        .enumerate()
                        .filter(|(_, motion)| {
                            let Some(path) = motion.file.as_ref().map(|file| &file.path) else {
                                return rigged;
                            };
                            let Some((_, doc)) = named(path).and_then(|name| docs.anims.iter().find(|(held, _)| *held == name)) else {
                                return false;
                            };
                            let anim = doc.shared();
                            let attacking = (state.sealed() && sets::attack_slot(path)) || studio.faults.attacking();

                            !crash::anim_faults(&anim, docs.model.model()).is_empty() || (attacking && !crash::attack_faults(&anim, side).is_empty())
                        })
                        .map(|(index, _)| index)
                        .collect()
                }
                _ => Vec::new(),
            }
        };
        let mut slot = state.staged.alarms;

        if *slot.peek() != alarms {
            slot.set(alarms);
        }
    });

    let turner = use_context::<Platform>();
    let turn = use_callback(move |turn| handle::turned(state, &turner, settings, &mut viewer, turn));

    use_effect(move || {
        let mut slot = state.staged.turn;

        if slot.peek().is_none() {
            slot.set(Some(turn));
        }
    });

    use_drop(move || {
        let mut slot = state.staged.turn;

        slot.set(None);
    });

    rsx! {
        div { class: "studio-viewer", Viewer { motions } }
    }
}

#[component]
pub(crate) fn Studio() -> Element {
    let platform = use_context::<Platform>();
    let settings = context::settings();
    let globals = context::globals();
    let catalogs = catalog::catalogs();
    let mods_state = mods::state();
    let lock = lock::lock();
    let caches = mods::caches();
    let state = state();
    let viewer = animation::viewer();
    let moused = platform.host().fine_pointer();
    let enabled = mods_state.enabled();
    let loader = platform.clone();

    use_effect(move || {
        let config = settings.peek().scanner_config(None);

        if matches!(catalogs.cats(), Load::Idle) {
            catalogs.load_cats(&loader, config.clone());
        }

        if matches!(catalogs.enemies(), Load::Idle) {
            catalogs.load_enemies(&loader, config);
        }
    });

    let stocker = platform.clone();
    let recalling = caches.clone();

    use_hook(move || {
        let mut loaded = state.loaded;
        let remembered = stocker.host().recall(SET_KEY).filter(|name| !name.is_empty() && *state.seat.peek() == Seat::Vacant);

        if state.sealed() && state.dirty.peek().is_empty() {
            loaded.set(None);
        }

        spawn_forever(async move {
            state.restock(&stocker).await;

            if let Some(name) = remembered.filter(|name| state.known.peek().contains(name)) {
                state.recall(&stocker, &recalling, settings, name).await;
            }
        });
    });

    let keeper = platform.clone();

    use_effect(move || {
        let seat = (state.seat)();

        match seat {
            Seat::Library(name) => keeper.host().remember(SET_KEY, &name),
            Seat::Vacant => keeper.host().remember(SET_KEY, ""),
            Seat::Mount(_) => {}
        }
    });

    let leaver = platform.clone();
    let leaving = caches.clone();

    use_drop(move || {
        spawn_forever(async move { state.settle(&leaver, &leaving, settings).await });
    });

    let mounted = enabled.clone();

    use_effect(use_reactive!(|mounted| {
        let stale = match &*state.seat.peek() {
            Seat::Mount(title) => mounted.as_deref() != Some(title.as_str()),
            _ => false,
        };

        if stale {
            state.unlatch();
        }
    }));

    let blame = use_memo(move || state.blame(&settings.read()));
    let live = state.docs.read().is_some();
    let mode = (state.mode)();
    let other = mode.other();
    let mut mode_signal = state.mode;
    let shipping = (state.shipping)();
    let failed = (state.failed)();
    let row = {
        let held = state.staged.rig.read();

        viewer.placed().offset(held.as_ref().map_or(0, |rig| rig.model.alignment.len()))
    };
    let notice: Option<(String, Option<&'static str>)> = match (state.flash)() {
        Some((text, _)) => Some((text, None)),
        None if mode == Mode::Entity => {
            let held = blame.read();
            let alarmed = match (held.quiet(), (state.focus)()) {
                (true, _) => None,
                (false, Focus::Part) => held.notice((state.part)(), None),
                (false, Focus::Curve) => held.notice(None, (state.track)()),
            };
            let pinned = || {
                let docs = state.docs.read();
                let doc = docs.as_ref().and_then(|docs| docs.anim((state.anim)().as_deref()).and_then(|at| docs.anims.get(at)))?;
                let track = doc.1.track((state.track)().filter(|_| (state.focus)() == Focus::Curve)?)?;
                let part = usize::try_from(track.part).ok()?;

                (matches!(track.kind, X_KIND | Y_KIND) && state.pinned(part, row)).then(|| (PINNED_NOTICE.to_owned(), None))
            };

            alarmed.or_else(pinned).or_else(|| (!held.quiet()).then(|| (ENTITY_FAULT.to_owned(), None)))
        }
        None => None,
    };
    let (export_label, export_class, exportable) = match shipping {
        Shipping::Running => ("Exporting\u{2026}", "btn btn-warning", false),
        Shipping::Placed => ("Exported!", "btn btn-success", false),
        Shipping::Failed => (FAILURE_LABEL, "btn btn-danger", false),
        Shipping::Idle => ("Export", "btn btn-primary", live),
    };
    let exporter = platform.clone();
    let manager = platform.clone();
    let undoer = platform.clone();
    let authoring = enabled.is_some() && !lock.barred();
    let mut managing = state.managing;
    let mut shipping_to = state.shipping_to;

    if !moused {
        return rsx! {
            div { class: "studio-page",
                div { class: "studio-vacant console", "{NEEDS_MOUSE}" }
            }
        };
    }

    rsx! {
        div {
            class: "studio-page",
            tabindex: "-1",
            oncontextmenu: move |event| event.prevent_default(),
            onkeydown: move |event| {
                let held = event.modifiers();

                if (held.ctrl() || held.meta()) && event.key().to_string().eq_ignore_ascii_case(UNDO_KEY) {
                    event.prevent_default();
                    state.undo(&undoer);
                }
            },
            div { class: "studio-panel",
                div { class: "studio-head",
                    button { class: "btn btn-primary studio-head-button", onclick: move |_| {
                        let (mut focus, mut framing) = (state.focus, state.framing);

                        mode_signal.set(other);
                        focus.set(Focus::Curve);
                        framing.set(None);
                    }, "{other.label()}" }
                    button { class: "btn btn-primary studio-head-button", onclick: move |_| {
                        let platform = manager.clone();

                        managing.set(true);
                        spawn_forever(async move { state.restock(&platform).await });
                    }, "Manage" }
                    button {
                        class: "{export_class} studio-head-button",
                        disabled: !exportable && shipping == Shipping::Idle,
                        onclick: move |_| {
                            if !exportable {
                                return;
                            }

                            if authoring {
                                let mut armed = state.armed;

                                armed.set(None);
                                shipping_to.set(true);

                                return;
                            }

                            state.zip(&exporter, None);
                            state.rest(&exporter);
                        },
                        "{export_label}"
                    }
                }
                hr { class: "studio-rule" }
                match (mode, live) {
                    (Mode::Entity, true) => rsx! { panel::Entity { blame } },
                    (Mode::Atlas, true) => rsx! { atlas::Side { failed } },
                    (Mode::Entity, false) => rsx! { panel::VacantEntity {} },
                    (Mode::Atlas, false) => rsx! { atlas::Vacant {} },
                }
            }
            match (mode, live, globals.clone()) {
                (Mode::Atlas, true, _) => rsx! { atlas::Canvas {} },
                (Mode::Atlas, false, _) => rsx! { div { class: "studio-stage", div { class: "studio-vacant console", "{NO_SET_HINT}" } } },
                (Mode::Entity, true, Some(globals)) => rsx! {
                    div { class: "studio-stage",
                        Stage { globals }
                        panel::Strip {}
                    }
                },
                (Mode::Entity, true, None) => rsx! { div { class: "studio-stage", div { class: "studio-vacant console", "{LOADING_NOTICE}" } } },
                (Mode::Entity, false, _) => rsx! {
                    div { class: "studio-stage",
                        div { class: "studio-viewer studio-idle" }
                        panel::VacantStrip {}
                    }
                },
            }
            div { class: "toast-slot studio-toast",
                div { class: if notice.is_some() { "toast notice-banner" } else { "toast notice-banner hidden" },
                    if let Some((text, hint)) = notice.as_ref() {
                        div { class: "studio-toast-text", "{text}" }
                        if let Some(hint) = hint {
                            div { class: "detail", "{hint}" }
                        }
                    }
                }
            }
            if let Some(globals) = globals {
                Reader { globals: globals.clone() }
                manage::Manage { globals: globals.clone() }
                manage::Shipout { globals }
            }
            manage::Onion {}
            tree::Menu {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{checksum, vacant, zipped};

    #[test]
    fn the_checksum_is_the_one_zip_readers_expect() {
        assert_eq!(checksum(b"123456789"), 0xcbf4_3926);
    }

    #[test]
    fn a_stored_zip_lists_every_file_once() {
        let files = vec![(Box::from("a.txt"), b"one".to_vec()), (Box::from("b.txt"), b"three".to_vec())];
        let made = zipped(&files);

        assert_eq!(&made[..4], b"PK\x03\x04");
        assert_eq!(made.windows(4).filter(|held| *held == b"PK\x01\x02").count(), 2);
        assert_eq!(made[made.len() - 12..made.len() - 10], [2, 0]);
    }

    // a second New Set must not land on the first one's name, whatever its case
    #[test]
    fn a_taken_name_takes_the_next_number() {
        let known = vec!["New".to_owned(), "new1".to_owned()];

        assert_eq!(vacant("New", &known), "New2");
        assert_eq!(vacant("Other", &known), "Other");
        assert_eq!(vacant("  ", &known), "New Set");
    }
}
