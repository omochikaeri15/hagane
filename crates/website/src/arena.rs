mod film;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future;
use tracing::{debug, info, warn};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

use emulator::runtime::CASTLE_PART;
use foundry::Lazy;
use foundry::domains::sandbox::replay::{self as tape, Footage, Opened, Setup, name_of};
use foundry::domains::sandbox::{base, loadout as sheet};
use foundry::domains::settings::{CombatLook, ReplaySource, SavedBcvName, Settings};
use crate::systems::host::{Backend, Clip, Clock, Equipment, Files, Guard, Label, Phase, Playing, Session, VERSION};
use crate::platform::battle::{AudioCommand, BattleCommand, BattleEvent, Launch, Pick, Recorded, ReelWire, SheetWire, ShelfCommand, Shelved, Standing};

use crate::mods;
use crate::replays;
use crate::protocol::{Answer, HELLO, Reply};
use crate::worker::{self, ChunkLoader, Engine};

const TICK_MS: i32 = 16;
const FADE_HOLD: f64 = 0.0;
const UNKNOWN_VERSION: &str = "Unknown";
const REPLAY_POOLS: [&str; 2] = ["caf", "roster:battle"];
const FETCH_SHARE: f32 = 0.1;
const UNPACK_SHARE: f32 = 0.9;
const PERCENT: f32 = 100.0;

type Ticker = Closure<dyn FnMut()>;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Fallback {
    #[default]
    Whole,
    Units,
    Nothing,
}

#[derive(Default)]
struct Overlay {
    files: HashMap<Box<str>, Arc<[u8]>>,
    pinned: HashMap<Box<str>, Box<str>>,
    fallback: Fallback,
}

impl Overlay {
    fn active(&self) -> bool {
        self.fallback != Fallback::Whole || !self.files.is_empty() || !self.pinned.is_empty()
    }

    fn falls_back(&self, name: &str) -> bool {
        match self.fallback {
            Fallback::Whole => true,
            Fallback::Units => tape::unit_file(name).is_some(),
            Fallback::Nothing => false,
        }
    }
}

type Vault = Rc<RefCell<Overlay>>;
type Carried = Rc<HashMap<Box<str>, Arc<[u8]>>>;

struct Reel {
    footage: Footage,
    files: Option<Carried>,
    pinned: bool,
}

#[derive(Clone)]
struct Bundled {
    name: Rc<str>,
    bytes: Rc<[u8]>,
    files: Carried,
}

#[derive(Clone)]
struct Kept {
    footage: Rc<Footage>,
    bundle: Option<Bundled>,
    carried: Option<Carried>,
}

impl Kept {
    fn opened(opened: Opened, name: Rc<str>, bytes: Rc<[u8]>) -> Self {
        let files = Rc::new(opened.by_request());

        Self { footage: Rc::new(opened.footage), bundle: Some(Bundled { name, bytes, files }), carried: None }
    }

    fn recorded(footage: Footage, read: Vec<(Box<str>, Arc<[u8]>)>) -> Self {
        let by_stored: HashMap<Box<str>, Arc<[u8]>> = read.into_iter().collect();
        let mut carried = HashMap::new();

        for (requested, stored) in &footage.manifest {
            if let Some(bytes) = by_stored.get(stored) {
                carried.insert(requested.clone(), Arc::clone(bytes));
                carried.insert(stored.clone(), Arc::clone(bytes));
            }
        }

        Self { footage: Rc::new(footage), bundle: None, carried: (!carried.is_empty()).then(|| Rc::new(carried)) }
    }

    fn reel(&self) -> Reel {
        match &self.bundle {
            Some(bundle) => Reel { footage: self.footage.as_ref().clone(), files: Some(Rc::clone(&bundle.files)), pinned: false },
            None => Reel { footage: self.footage.as_ref().clone(), files: self.carried.clone(), pinned: true },
        }
    }

    fn read(&self, engine: &Engine, name: &str) -> Option<Arc<[u8]>> {
        self.carried.as_ref().and_then(|carried| carried.get(name).cloned()).or_else(|| engine.loader.vanilla(name))
    }
}

fn pins(footage: &Footage, files: Option<&Carried>) -> HashMap<Box<str>, Box<str>> {
    let mut pinned = HashMap::new();

    for (requested, stored) in &footage.manifest {
        for name in [requested, stored] {
            if files.is_none_or(|files| !files.contains_key(name)) {
                pinned.insert(name.clone(), stored.clone());
            }
        }
    }

    pinned
}

struct WorkerFiles {
    loader: Arc<ChunkLoader>,
    overlay: Vault,
}

impl Files for WorkerFiles {
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        let pinned = {
            let overlay = self.overlay.borrow();

            if let Some(bytes) = overlay.files.get(name) {
                return Some(bytes.to_vec());
            }

            match overlay.pinned.get(name) {
                Some(stored) => Some(stored.clone()),
                None if overlay.falls_back(name) => None,
                None => return None,
            }
        };

        match pinned {
            Some(stored) => self.loader.vanilla(&stored),
            None => foundry::Loader::load(self.loader.as_ref(), name),
        }
        .map(|bytes| bytes.to_vec())
    }

    fn contains(&self, name: &str) -> bool {
        let overlay = self.overlay.borrow();

        if overlay.files.contains_key(name) {
            return true;
        }

        match overlay.pinned.get(name) {
            Some(stored) => self.loader.has_vanilla(stored),
            None => overlay.falls_back(name) && self.loader.has(name),
        }
    }

    fn names(&self) -> Vec<Box<str>> {
        let overlay = self.overlay.borrow();
        let mut names: BTreeSet<Box<str>> = match overlay.fallback {
            Fallback::Whole => self.loader.names().into_iter().collect(),
            Fallback::Units => self.loader.names().into_iter().filter(|name| overlay.falls_back(name)).collect(),
            Fallback::Nothing => BTreeSet::new(),
        };

        names.extend(overlay.files.keys().cloned());
        names.extend(overlay.pinned.iter().filter(|(_, stored)| self.loader.has_vanilla(stored)).map(|(name, _)| name.clone()));
        names.into_iter().collect()
    }

    fn modded(&self, name: &str) -> bool {
        let overlay = self.overlay.borrow();
        let layered = !overlay.files.contains_key(name) && !overlay.pinned.contains_key(name) && overlay.falls_back(name);

        layered && self.loader.in_layer(name)
    }
}

struct WorkerClock;

impl Clock for WorkerClock {
    fn now_ms(&self) -> f64 {
        worker::now()
    }

    fn epoch_micros(&self) -> i64 {
        (js_sys::Date::now() * 1000.0) as i64
    }
}

#[derive(Default)]
struct WorkerAudio {
    commands: RefCell<Vec<AudioCommand>>,
    loaded: RefCell<HashSet<Box<str>>>,
    next: Cell<u32>,
}

struct WorkerVoice {
    id: u32,
    audio: Rc<WorkerAudio>,
    until: Option<f64>,
    stopped: Cell<bool>,
}

impl Playing for WorkerVoice {
    fn set_level(&self, level: f32) {
        self.audio.commands.borrow_mut().push(AudioCommand::Level { voice: self.id, level });
    }

    fn stop(&self) {
        if !self.stopped.replace(true) {
            self.audio.commands.borrow_mut().push(AudioCommand::Stop { voice: self.id });
        }
    }

    fn busy(&self) -> bool {
        !self.stopped.get() && self.until.is_none_or(|until| worker::now() < until)
    }
}

struct AudioLink(Rc<WorkerAudio>);

impl Backend for AudioLink {
    fn start(&self, clip: &Clip, looped: bool, level: f32) -> Option<Box<dyn Playing>> {
        let (name, until) = match clip {
            Clip::Effect { name, effect } => {
                if self.0.loaded.borrow_mut().insert(Box::from(name.as_str())) {
                    self.0.commands.borrow_mut().push(AudioCommand::Effect {
                        clip: Box::from(name.as_str()),
                        channels: effect.channels,
                        rate: effect.rate,
                        samples: effect.samples.to_vec(),
                    });
                }

                let frames = effect.samples.len() as f64 / f64::from(effect.channels.max(1));
                let seconds = frames / f64::from(effect.rate.max(1));

                (name.as_str(), (!looped).then(|| worker::now() + seconds * 1000.0 + FADE_HOLD))
            }
            Clip::Track { name, bytes } => {
                if self.0.loaded.borrow_mut().insert(Box::from(name.as_str())) {
                    self.0.commands.borrow_mut().push(AudioCommand::Track { clip: Box::from(name.as_str()), bytes: Arc::clone(bytes) });
                }

                (name.as_str(), None)
            }
        };
        let id = self.0.next.get().wrapping_add(1);

        self.0.next.set(id);
        self.0.commands.borrow_mut().push(AudioCommand::Start { voice: id, clip: Box::from(name), looped, level });

        Some(Box::new(WorkerVoice { id, audio: Rc::clone(&self.0), until, stopped: Cell::new(false) }))
    }
}

struct Arena {
    session: Session,
    audio: Rc<WorkerAudio>,
    sent: HashSet<u64>,
    released: u64,
    standing: Option<Standing>,
    diagnosing: bool,
    forgetting: bool,
    warming: Option<Vec<usize>>,
    priority: Vec<String>,
    overlay: Vault,
    ticker: Option<Ticker>,
    interval: Option<i32>,
    auto_save: Option<SavedBcvName>,
}

thread_local! {
    static ARENA: RefCell<Option<Arena>> = const { RefCell::new(None) };
    static FONTS: RefCell<Vec<Arc<[u8]>>> = const { RefCell::new(Vec::new()) };
    static LATEST: RefCell<Option<Option<Kept>>> = const { RefCell::new(None) };
    static STORED: RefCell<Option<(u32, Kept)>> = const { RefCell::new(None) };
    static SHELVING: Cell<bool> = const { Cell::new(false) };
    static HELD: RefCell<Option<Reel>> = const { RefCell::new(None) };
}

fn post(event: BattleEvent) {
    worker::post(Answer { id: HELLO, reply: Reply::Battle(event) });
}

pub(crate) fn fonts_ready() -> bool {
    FONTS.with(|fonts| !fonts.borrow().is_empty())
}

pub(crate) async fn prepare(urls: Vec<Box<str>>) {
    if fonts_ready() {
        return;
    }

    let Some(scope) = worker::scope() else {
        return;
    };
    let mut fonts = Vec::with_capacity(urls.len());
    let fetched = future::join_all(urls.iter().map(|url| worker::fetch_bytes(&scope, url, None, false))).await;

    for (url, outcome) in urls.iter().zip(fetched) {
        match outcome {
            Ok(bytes) => fonts.push(Arc::from(bytes)),
            Err(reason) => warn!("A battle font could not be fetched from {url}: {reason}"),
        }
    }

    info!(faces = fonts.len(), "Battle fonts loaded");
    FONTS.with(|held| *held.borrow_mut() = fonts);
}

pub(crate) fn command(engine: &Rc<Engine>, command: BattleCommand) {
    match command {
        BattleCommand::Prepare { fonts } => spawn_local(prepare(fonts)),
        BattleCommand::Start(launch) => start(engine, *launch),
        BattleCommand::Watch { reel, checked, source, phone, width, height, priority, collision } => {
            let engine = Rc::clone(engine);

            spawn_local(async move { watch(&engine, reel, checked, Showing { source, phone, size: (width, height), priority, collision }).await });
        }
        BattleCommand::Latest => {
            let engine = Rc::clone(engine);

            spawn_local(async move {
                let latest = latest(&engine).await;

                post(BattleEvent::Latest(latest.map(|kept| Box::new(recorded(&engine, &kept)))));
            });
        }
        BattleCommand::Inspect(id) => {
            let engine = Rc::clone(engine);

            spawn_local(async move {
                let found = picked(&engine, Pick::Stored(id)).await.inspect_err(|reason| warn!("A saved replay could not be read: {reason}")).ok();

                post(BattleEvent::Inspected(id, found.map(|kept| Box::new(recorded(&engine, &kept)))));
            });
        }
        BattleCommand::Shelf(command) => {
            let engine = Rc::clone(engine);

            spawn_local(async move {
                let _turn = shelving().await;

                post(BattleEvent::Shelf(Box::new(shelf(&engine, command).await)));
            });
        }
        BattleCommand::Export(pick) => {
            let engine = Rc::clone(engine);

            spawn_local(async move { post(BattleEvent::Exported(export(&engine, pick).await)) });
        }
        BattleCommand::Upload { name, folder, bytes } => {
            let engine = Rc::clone(engine);

            spawn_local(async move {
                let uploaded = upload(&engine, name, folder, bytes).await;

                if let Err(reason) = &uploaded {
                    warn!("A replay could not be uploaded: {reason}");
                }

                post(BattleEvent::Uploaded(uploaded));
            });
        }
        BattleCommand::Film { pick, source, priority, collision } => film::start(engine, pick, source, priority, collision),
        BattleCommand::Roll(count) => film::roll(count),
        BattleCommand::Unroll => film::unroll(),
        BattleCommand::ExportVideo(_) | BattleCommand::AbortVideo => warn!("A page-side video command reached the data worker"),
        BattleCommand::DeleteLatest => {
            let engine = Rc::clone(engine);

            spawn_local(async move { delete(&engine).await });
        }
        BattleCommand::Stop => with(|arena| arena.session.terminate()),
        BattleCommand::Forget => with(|arena| {
            if arena.session.phase() == Phase::Idle {
                arena.session.forget_assets();
                arena.sent.clear();
            } else {
                arena.forgetting = true;
            }
        }),
        BattleCommand::Resume => with(|arena| arena.session.resume()),
        BattleCommand::Proceed => with(|arena| {
            arena.session.proceed();
            announce(arena);
        }),
        BattleCommand::Abandon => with(|arena| arena.session.abandon()),
        BattleCommand::Halt => with(|arena| arena.session.halt()),
        BattleCommand::Restart => with(|arena| arena.session.restart()),
        BattleCommand::Touches(touches) => with(|arena| arena.session.touches().borrow_mut().extend(touches)),
        BattleCommand::Key(action, pressed) => with(|arena| arena.session.key(action, pressed)),
        BattleCommand::Resize(width, height) => with(|arena| arena.session.resize(width, height)),
        BattleCommand::Phone(phone) => with(|arena| arena.session.set_phone(phone)),
        BattleCommand::Volumes(music, effects) => with(|arena| arena.session.retune(music, effects)),
        BattleCommand::Lag(lag) => with(|arena| arena.session.set_lag(lag)),
        BattleCommand::Collision(look) => with(|arena| arena.session.set_collision(look)),
        BattleCommand::Presented => with(|arena| arena.session.presented()),
        BattleCommand::Resend => with(|arena| arena.sent.clear()),
        BattleCommand::Turned(rotated) => with(|arena| arena.session.turned(rotated)),
        BattleCommand::Diagnose(on) => with(|arena| arena.diagnosing = on),
    }
}

pub(crate) fn engaged() -> bool {
    ARENA.with(|slot| slot.try_borrow().map_or(true, |arena| arena.as_ref().is_some_and(|arena| arena.session.phase() != Phase::Idle)))
}

pub(crate) fn remount() {
    with(|arena| {
        arena.session.refit();
        arena.sent.clear();
    });
}

fn with(apply: impl FnOnce(&mut Arena)) {
    ARENA.with(|slot| {
        if let Some(arena) = slot.borrow_mut().as_mut() {
            apply(arena);
        }
    });
}

fn ensure(engine: &Rc<Engine>, priority: Vec<String>) {
    let fresh = ARENA.with(|slot| slot.borrow().is_none());

    if fresh {
        let fonts = FONTS.with(|fonts| fonts.borrow().clone());

        if fonts.is_empty() {
            warn!("The battle is starting without its fonts; labels will be blank");
        }

        let audio = Rc::new(WorkerAudio::default());
        let overlay: Vault = Rc::default();
        let equipment = Equipment {
            files: Rc::new(WorkerFiles { loader: Arc::clone(&engine.loader), overlay: Rc::clone(&overlay) }),
            backend: Rc::new(AudioLink(Rc::clone(&audio))),
            clock: Rc::new(WorkerClock),
            fonts,
            priority: priority.clone(),
        };
        let session = Session::new(equipment);

        ARENA.with(|slot| {
            *slot.borrow_mut() =
                Some(Arena { session, audio, sent: HashSet::new(), released: 0, standing: None, diagnosing: false, forgetting: false, warming: None, priority, overlay, auto_save: None, ticker: None, interval: None })
        });

        return;
    }

    with(|arena| {
        if arena.priority != priority {
            arena.session.relocalize(priority.clone());
            arena.sent.clear();
            arena.priority = priority;
        }
    });
}

fn start(engine: &Rc<Engine>, launch: Launch) {
    let Launch { setup, options, phone, width, height, prefixes, pools, priority, record, app, map, stage, collision, guarded, auto_save } = launch;
    let guard = guarded.then(|| if mods::enabled() { Guard::Modded } else { Guard::Unmodded });
    let frames = engine.loader.warmable(&prefixes, &pools);

    ensure(engine, priority);
    with(|arena| {
        arena.session.equip(setup.into());
        arena.session.set_collision(collision);
        arena.session.set_phone(phone);
        arena.session.resize(width, height);
        arena.session.configure(options.into());
        arena.session.set_recording(record);
        arena.auto_save = auto_save;
        arena.session.guard(guard);
        arena.session.label(Label { app, map, stage });
        arena.session.expect_warmth();
        arena.session.begin();
        arena.warming = Some(frames);
    });

    schedule(engine);
}

async fn latest(engine: &Rc<Engine>) -> Option<Kept> {
    if let Some(known) = LATEST.with(|latest| latest.borrow().clone()) {
        return known;
    }

    let footage = worker::recall(engine, worker::LATEST_FILE).await.and_then(|bytes| {
        postcard::from_bytes::<Footage>(&bytes).inspect_err(|err| warn!("The latest battle could not be read back: {err}")).ok()
    });
    let read = match footage {
        Some(_) => worker::recall(engine, worker::LATEST_FILES).await.map_or_else(Vec::new, |bytes| {
            postcard::from_bytes::<Vec<(Box<str>, Vec<u8>)>>(&bytes)
                .inspect_err(|err| warn!("The mod files the latest battle read could not be read back: {err}"))
                .unwrap_or_default()
        }),
        None => Vec::new(),
    };
    let held = footage.map(|footage| Kept::recorded(footage, read.into_iter().map(|(name, bytes)| (name, Arc::from(bytes))).collect()));

    LATEST.with(|latest| *latest.borrow_mut() = Some(held.clone()));

    held
}

type Carrying = Vec<(Box<str>, Vec<u8>)>;

struct Shelving;

impl Drop for Shelving {
    fn drop(&mut self) {
        SHELVING.with(|busy| busy.set(false));
    }
}

async fn shelving() -> Shelving {
    while SHELVING.with(Cell::get) {
        worker::breathe().await;
    }

    SHELVING.with(|busy| busy.set(true));

    Shelving
}

fn packed(kept: &Kept) -> Result<Vec<u8>, String> {
    let footage = kept.footage.as_ref();
    let names: BTreeSet<&str> = footage.stored();
    let files: Carrying = kept.carried.as_ref().map_or_else(Vec::new, |carried| names.into_iter().filter_map(|name| carried.get(name).map(|bytes| (Box::from(name), bytes.to_vec()))).collect());

    postcard::to_allocvec(&(footage, files)).map_err(|err| format!("the replay could not be encoded: {err}"))
}

fn unpacked(racked: &tape::Racked, bytes: Vec<u8>) -> Result<Kept, String> {
    if racked.bundle {
        let opened = Footage::open(&bytes)?;

        return Ok(Kept::opened(opened, Rc::from(name_of(&racked.path)), Rc::from(bytes)));
    }

    let (footage, files) = postcard::from_bytes::<(Footage, Carrying)>(&bytes).map_err(|err| format!("the replay could not be read back: {err}"))?;

    Ok(Kept::recorded(footage, files.into_iter().map(|(name, bytes)| (name, Arc::from(bytes))).collect()))
}

async fn picked(engine: &Rc<Engine>, pick: Pick) -> Result<Kept, String> {
    let id = match pick {
        Pick::Latest => return latest(engine).await.ok_or_else(|| "there is no latest battle".to_owned()),
        Pick::Stored(id) => id,
    };

    if let Some(kept) = STORED.with(|stored| stored.borrow().as_ref().filter(|(held, _)| *held == id).map(|(_, kept)| kept.clone())) {
        return Ok(kept);
    }

    let (racked, bytes) = replays::load(engine, id).await?;
    let kept = unpacked(&racked, bytes)?;

    STORED.with(|stored| *stored.borrow_mut() = Some((id, kept.clone())));

    Ok(kept)
}

async fn save(engine: &Rc<Engine>, naming: SavedBcvName, folder: &str) -> Shelved {
    let saved = match latest(engine).await {
        Some(kept) => match packed(&kept) {
            Ok(bytes) => {
                let name = replays::rack(engine).await.saved_name(naming, &kept.footage.save);

                replays::shelve(engine, folder, &name, false, &bytes).await.map(|racked| (racked, kept))
            }
            Err(reason) => Err(reason),
        },
        None => Err("there is no latest battle".to_owned()),
    };

    match saved {
        Ok((racked, kept)) => {
            STORED.with(|stored| *stored.borrow_mut() = Some((racked.id, kept)));

            replays::listed(engine, Some(racked.path), None).await
        }
        Err(reason) => {
            warn!("The latest battle could not be saved to the library: {reason}");

            replays::listed(engine, None, Some(reason)).await
        }
    }
}

async fn shelf(engine: &Rc<Engine>, command: ShelfCommand) -> Shelved {
    match command {
        ShelfCommand::List => replays::listed(engine, None, None).await,
        ShelfCommand::Save { naming, folder } => save(engine, naming, &folder).await,
        ShelfCommand::Remove(path) => {
            STORED.with(|stored| *stored.borrow_mut() = None);

            replays::change(engine, ShelfCommand::Remove(path)).await
        }
        other => replays::change(engine, other).await,
    }
}

fn remember(engine: &Rc<Engine>, footage: Footage, auto_save: Option<SavedBcvName>) {
    let read = engine.loader.modded(footage.stored());
    let stored: Vec<(Box<str>, Vec<u8>)> = read.iter().map(|(name, bytes)| (name.clone(), bytes.to_vec())).collect();
    let kept = Kept::recorded(footage, read);

    LATEST.with(|latest| *latest.borrow_mut() = Some(Some(kept.clone())));
    post(BattleEvent::Latest(Some(Box::new(recorded(engine, &kept)))));

    let engine = Rc::clone(engine);

    spawn_local(async move {
        match postcard::to_allocvec(kept.footage.as_ref()) {
            Ok(bytes) => {
                if let Err(reason) = worker::keep(&engine, worker::LATEST_FILE, &bytes).await {
                    warn!("The latest battle could not be kept in browser storage: {reason}");
                }
            }
            Err(err) => warn!("The latest battle could not be encoded: {err}"),
        }

        let files = match stored.is_empty() {
            true => worker::discard(&engine, worker::LATEST_FILES).await,
            false => match postcard::to_allocvec(&stored) {
                Ok(bytes) => worker::keep(&engine, worker::LATEST_FILES, &bytes).await,
                Err(err) => Err(format!("the files could not be encoded: {err}")),
            },
        };

        if let Err(reason) = files {
            warn!("The mod files the latest battle read could not be kept in browser storage: {reason}");
        }

        if let Some(naming) = auto_save {
            let _turn = shelving().await;

            post(BattleEvent::Shelf(Box::new(save(&engine, naming, "").await)));
        }
    });
}

fn recorded(engine: &Rc<Engine>, kept: &Kept) -> Recorded {
    let footage = &kept.footage;
    let (bytes, uploaded) = match &kept.bundle {
        Some(bundle) => (bundle.bytes.len() as u64, Some(bundle.name.as_ref().to_owned())),
        None => {
            let carried = |name: &str| kept.carried.as_ref().and_then(|carried| carried.get(name)).map(|bytes| bytes.len());
            let files: usize = footage.stored().into_iter().filter_map(|name| carried(name).or_else(|| engine.loader.vanilla_size(name))).sum();

            ((footage.text_size() + files) as u64, None)
        }
    };

    Recorded { save: footage.save.clone(), frames: footage.frames, assets: footage.stored().len(), bytes, uploaded }
}

async fn upload(engine: &Rc<Engine>, name: String, folder: String, bytes: Vec<u8>) -> Result<(), String> {
    let shown = Cell::new(0u32);

    post(BattleEvent::Uploading(0.0));

    let opened = Footage::open_with(&bytes, |share| {
        let percent = ((UNPACK_SHARE * share).clamp(0.0, 1.0) * PERCENT) as u32;

        for passed in shown.get() + 1..=percent {
            post(BattleEvent::Uploading(passed as f32 / PERCENT));
        }

        shown.set(shown.get().max(percent));
    })?;
    post(BattleEvent::Uploading(UNPACK_SHARE));

    let turn = shelving().await;
    let racked = replays::shelve(engine, &folder, &name, true, &bytes).await?;

    drop(turn);

    let kept = Kept::opened(opened, Rc::from(name_of(&racked.path)), Rc::from(bytes));

    info!(id = racked.id, frames = kept.footage.frames, "A replay was uploaded to the library");
    STORED.with(|stored| *stored.borrow_mut() = Some((racked.id, kept)));
    post(BattleEvent::Uploading(1.0));
    post(BattleEvent::Shelf(Box::new(replays::listed(engine, Some(racked.path), None).await)));

    Ok(())
}

async fn delete(engine: &Rc<Engine>) {
    LATEST.with(|latest| *latest.borrow_mut() = Some(None));
    post(BattleEvent::Latest(None));

    for name in [worker::LATEST_FILE, worker::LATEST_FILES] {
        if let Err(reason) = worker::discard(engine, name).await {
            warn!("{name} could not be dropped from browser storage: {reason}");
        }
    }

    info!("The latest battle was deleted");
}

fn foreseen(engine: &Engine, setup: &Setup) -> Vec<usize> {
    let sheets = [Box::from(sheet::ICON_SHEET), Box::from(sheet::ITEM_SHEET)];
    let art = [base::cannon_art(setup.cannon), base::foundation_art(setup.foundation), base::style_art(setup.style)];
    let mut frames = engine.loader.warmable(&sheets, &[]);

    frames.extend(engine.loader.frames_of(art.iter().map(String::as_str)));
    frames
}

fn completed(engine: &Engine, footage: &Footage) -> Footage {
    let mut footage = footage.clone();
    let vault = engine.vault.fork();

    vault.vfs.destroy(Lazy { key: mods::MOD_KEY, names: Vec::new(), withheld: Vec::new() });

    let named: Vec<Box<str>> = sheet::keepsakes(&vault, footage.save.clone(), &Settings::default().scanner_config(None), CASTLE_PART).into_iter().map(|(name, _)| name).collect();
    let held: HashSet<Box<str>> = footage.stored().into_iter().map(Box::from).collect();

    for name in named.iter().filter(|name| !held.contains(*name)) {
        footage.keep(name, name);
    }

    footage
}

async fn export(engine: &Rc<Engine>, pick: Pick) -> Result<Vec<u8>, String> {
    let kept = picked(engine, pick).await?;

    if let Some(bundle) = &kept.bundle {
        post(BattleEvent::Exporting(1.0));

        return Ok(bundle.bytes.to_vec());
    }

    let mut frames = engine.loader.frames_of(kept.footage.stored());
    let shown = Cell::new(0u32);
    let show = |share: f32| {
        let percent = (share.clamp(0.0, 1.0) * PERCENT) as u32;

        for passed in shown.get() + 1..=percent {
            post(BattleEvent::Exporting(passed as f32 / PERCENT));
        }

        shown.set(shown.get().max(percent));
    };

    frames.extend(foreseen(engine, &kept.footage.save.setup));
    post(BattleEvent::Exporting(0.0));
    worker::warm_frames(engine, frames, false, |_, done, total| show(FETCH_SHARE * done as f32 / total.max(1) as f32)).await;

    let footage = completed(engine, &kept.footage);

    worker::warm_frames(engine, engine.loader.frames_of(footage.stored()), false, |_, _, _| {}).await;

    let (mut packer, missing) = footage.packer(|name| kept.read(engine, name))?;

    if !missing.is_empty() {
        warn!(count = missing.len(), "Files the latest battle read are no longer published and were left out of the replay: {missing:?}");
    }

    while packer.step()? {
        show(FETCH_SHARE + (1.0 - FETCH_SHARE) * packer.progress());
        worker::breathe().await;
    }

    let packed = packer.finish()?;

    post(BattleEvent::Exporting(1.0));
    info!(bytes = packed.len(), "The latest battle was packed");

    Ok(packed)
}

struct Showing {
    source: ReplaySource,
    phone: bool,
    size: (f32, f32),
    priority: Vec<String>,
    collision: Option<CombatLook>,
}

async fn watch(engine: &Rc<Engine>, reel: ReelWire, checked: bool, showing: Showing) {
    let Showing { source, phone, size, priority, collision } = showing;
    let opened = match reel {
        ReelWire::Latest => picked(engine, Pick::Latest).await.map(|kept| kept.reel()),
        ReelWire::Stored(id) => picked(engine, Pick::Stored(id)).await.map(|kept| kept.reel()),
        ReelWire::Held => HELD.with(|held| held.borrow_mut().take()).ok_or_else(|| "the replay is no longer held".to_owned()),
    };
    let reel = match opened {
        Ok(reel) => reel,
        Err(reason) => {
            warn!("A replay could not be watched: {reason}");
            post(BattleEvent::Rejected(format!("The replay could not be watched: {reason}")));

            return;
        }
    };

    if !checked && reel.footage.save.version != VERSION {
        let recorded = if reel.footage.save.version.is_empty() { UNKNOWN_VERSION.to_owned() } else { reel.footage.save.version.clone() };

        HELD.with(|held| *held.borrow_mut() = Some(reel));
        post(BattleEvent::Foreign(recorded));

        return;
    }

    let Reel { footage, files, pinned } = reel;
    let (fresh, frames) = layering(engine, &footage, files, pinned, source);

    ensure(engine, priority);
    with(|arena| {
        let changed = arena.overlay.borrow().active() || fresh.active();

        *arena.overlay.borrow_mut() = fresh;

        if changed {
            arena.session.refit();
            arena.sent.clear();
        }

        arena.session.set_collision(collision);
        arena.session.set_phone(phone);
        arena.session.resize(size.0, size.1);
        arena.session.expect_warmth();
        arena.session.watch(footage);
        arena.warming = Some(frames);
    });

    schedule(engine);
}

fn layering(engine: &Engine, footage: &Footage, files: Option<Carried>, pinned: bool, source: ReplaySource) -> (Overlay, Vec<usize>) {
    let own = source != ReplaySource::Vfs && (files.is_some() || pinned);
    let carried = files.filter(|_| own);
    let pinned = if own && pinned { pins(footage, carried.as_ref()) } else { HashMap::new() };
    let fallback = match (source, own) {
        (_, false) => Fallback::Whole,
        (ReplaySource::Bcv, true) => Fallback::Nothing,
        (_, true) => Fallback::Units,
    };
    let mut frames = match fallback {
        Fallback::Whole => {
            let pools: Vec<Box<str>> = REPLAY_POOLS.iter().map(|pool| Box::from(*pool)).collect();
            let mut frames = engine.loader.warmable(&[], &pools);

            frames.extend(engine.loader.frames_of(footage.requested().chain(footage.stored())));
            frames
        }
        Fallback::Units => {
            let names = engine.loader.names();

            engine.loader.frames_of(names.iter().map(|name| &**name).filter(|name| tape::unit_file(name).is_some() && carried.as_ref().is_none_or(|carried| !carried.contains_key(*name))))
        }
        Fallback::Nothing => Vec::new(),
    };

    frames.extend(engine.loader.frames_of(pinned.values().map(|stored| &**stored)));

    frames.sort_unstable();
    frames.dedup();

    (Overlay { files: carried.map(|carried| carried.as_ref().clone()).unwrap_or_default(), pinned, fallback }, frames)
}

fn warm(engine: Rc<Engine>, frames: Vec<usize>) {
    spawn_local(async move {
        let total = frames.len();

        post(BattleEvent::Warming { done: 0, total });
        worker::warm_frames(&engine, frames, false, |_, done, total| post(BattleEvent::Warming { done, total })).await;
        post(BattleEvent::Warming { done: total, total });
        with(|arena| arena.session.warmed());
    });
}

fn schedule(engine: &Rc<Engine>) {
    let Some(scope) = worker::scope() else {
        return;
    };
    let already = ARENA.with(|slot| slot.borrow().as_ref().is_some_and(|arena| arena.interval.is_some()));

    if already {
        return;
    }

    let engine = Rc::clone(engine);
    let ticker: Ticker = Closure::new(move || tick(&engine));
    let interval = scope.set_interval_with_callback_and_timeout_and_arguments_0(ticker.as_ref().unchecked_ref(), TICK_MS);

    with(|arena| {
        arena.ticker = Some(ticker);
        arena.interval = interval.ok();
    });
}

fn announce(arena: &mut Arena) -> Phase {
    let standing = Standing {
        phase: arena.session.phase(),
        covered: arena.session.covered(),
        surfaced: arena.session.surfaced(),
        watching: arena.session.watching(),
        purpose: arena.session.purpose(),
        snagged: arena.session.snag().is_some(),
    };
    let phase = standing.phase;

    if arena.standing.as_ref() == Some(&standing) {
        return phase;
    }

    if let Some(snag) = arena.session.snag().filter(|_| !arena.standing.as_ref().is_some_and(|held| held.snagged)) {
        post(BattleEvent::Snag(Box::new(snag.clone())));
    }

    if let Some(failure) = arena.session.failure().filter(|_| phase != Phase::Running) {
        post(BattleEvent::Failure(failure.to_owned()));
    }

    post(BattleEvent::Standing(standing.clone()));
    arena.standing = Some(standing);

    phase
}

fn tick(engine: &Rc<Engine>) {
    let mut idle = false;
    let mut pending: Option<Vec<usize>> = None;
    let mut filmed: Option<Footage> = None;
    let mut naming: Option<SavedBcvName> = None;

    ARENA.with(|slot| {
        let mut held = slot.borrow_mut();
        let Some(arena) = held.as_mut() else {
            return;
        };
        let drawn = arena.session.tick();

        if arena.session.phase() == Phase::Loading {
            pending = arena.warming.take();
        }

        filmed = arena.session.take_footage();
        naming = arena.auto_save;

        if arena.session.take_cut() {
            post(BattleEvent::Cut);
        }

        let phase = announce(arena);

        if drawn {
            let held = arena.session.sheets().borrow();
            let sheets: Vec<SheetWire> = held
                .iter()
                .filter(|(_, sheet)| !arena.sent.contains(&sheet.stamp))
                .map(|(name, sheet)| SheetWire { name: name.clone(), width: sheet.width, height: sheet.height, pixels: Arc::clone(&sheet.pixels) })
                .collect();
            let released = held.released();

            drop(held);

            if !sheets.is_empty() || released != arena.released {
                arena.released = released;
                arena.sent = arena.session.sheets().borrow().values().map(|sheet| sheet.stamp).collect();

                let live: Vec<Box<str>> = arena.session.sheets().borrow().keys().cloned().collect();

                debug!(count = sheets.len(), held = live.len(), "Battle sheets handed to the page");
                post(BattleEvent::Sheets(sheets, live));
            }

            post(BattleEvent::Frame(arena.session.frame().borrow().clone()));
        }

        let commands: Vec<AudioCommand> = std::mem::take(&mut *arena.audio.commands.borrow_mut());

        if !commands.is_empty() {
            post(BattleEvent::Audio(commands));
        }

        if let Some(options) = arena.session.take_options() {
            post(BattleEvent::Options(options.into()));
        }

        if arena.diagnosing && let Some(diagnostics) = arena.session.diagnose() {
            post(BattleEvent::Diagnostics(diagnostics));
        }

        idle = phase == Phase::Idle;

        if idle {
            if let (Some(scope), Some(interval)) = (worker::scope(), arena.interval.take()) {
                scope.clear_interval_with_handle(interval);
            }

            arena.ticker = None;
        }
    });

    if let Some(frames) = pending {
        warm(Rc::clone(engine), frames);
    }

    if let Some(footage) = filmed {
        remember(engine, footage, naming);
    }

    if idle {
        with(|arena| {
            if arena.overlay.borrow().active() {
                *arena.overlay.borrow_mut() = Overlay::default();
                arena.session.refit();
                arena.sent.clear();
                info!("The replay's own files were dropped");
            }

            if std::mem::take(&mut arena.forgetting) {
                arena.session.forget_assets();
                arena.sent.clear();
            }
        });
    }
}
