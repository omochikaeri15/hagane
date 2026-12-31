use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use image::{ImageFormat, RgbaImage};
use js_sys::{Array, AsyncIterator, Function, Promise, Reflect, Uint8Array};
use structured_zstd::decoding::StreamingDecoder;
use serde::{Deserialize, Serialize};
use tracing::{debug, error, info, warn};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use futures_channel::oneshot;
use futures_util::future::{self, join};
use futures_util::stream::{self, FuturesUnordered, StreamExt};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    DedicatedWorkerGlobalScope, FileSystemDirectoryHandle, FileSystemFileHandle, FileSystemGetDirectoryOptions, FileSystemGetFileOptions,
    FileSystemReadWriteOptions, FileSystemRemoveOptions, FileSystemSyncAccessHandle, MessageEvent, ReadableStreamDefaultReader, Request as WebRequest, RequestCache, RequestInit, Response,
    XmlHttpRequest, XmlHttpRequestResponseType,
};

use codex::cat::unit::Equipment;
use codex::chapter::stage::castle;
use codex::graphics::rig::SpriteSheet as SheetRig;
use foundry::common::files::formats::{self, SpriteSheet};
use foundry::common::gfx;
use foundry::common::files::payload::{MANIFEST, Manifest};
use foundry::domains::cat::orbs;
use foundry::domains::mods::store::Entry;
use foundry::domains::cat::scanner::CatEntry;
use foundry::domains::enemy::scanner::EnemyEntry;
use foundry::domains::settings::ScannerConfig;
use foundry::domains::stage::scanner::StageBundle;
use foundry::domains::utilities::{background, castle as bases};
use foundry::domains::{cat, enemy, stage};
use foundry::{Evicted, Lazy, Loader, Scribe, Vault};

use crate::crash;
use crate::platform::edit::{EditCommand, Patch};
use crate::protocol::{self, Answer, Call, HELLO, PictureKind, Prepared, Reply, Request, RigWire};

pub(crate) const HOST: &str = "https://hagane.cloud";
const GAME: &str = "game";
const DECODED_CAP: usize = 256 * 1024 * 1024;
const PARALLEL: usize = 8;
const BACKGROUND_PARALLEL: usize = 2;
const TABLE_POOLS: [&str; 3] = ["csv", "tsv", "json"];
const HEADS: &str = "heads";
const TABLES: &str = "Loading the tables...";
const CAT_POOLS: [&str; 3] = ["roster:banners", "roster:icons", "roster:stats"];
const ENEMY_POOLS: [&str; 1] = ["roster:enemy-icons"];
const STAGE_POOLS: [&str; 2] = ["roster:items", "roster:enemy-icons"];
const STATS_POOL: &str = "roster:stats";
const STAGE_NEEDS: [&str; 1] = ["preset"];
const MAANIM: &str = ".maanim";
const PNG: &str = ".png";
const ATTACK: &str = "02";
const ENEMY_ATTACK: &str = "e02";
const ENEMY_ICON: &str = "enemy_icon_";
const CAT_FORMS: [char; 5] = ['f', 'c', 's', 'u', 'm'];
const LANGUAGE_CODE: usize = 2;
const CATS: &str = "cats";
const CAT_SCAN: &str = "scan-cats.bin";
const ENEMY_SCAN: &str = "scan-enemies.bin";
const STAGE_SCAN: &str = "scan-stages.bin";
const SCANS: [&str; 3] = [CAT_SCAN, ENEMY_SCAN, STAGE_SCAN];
const ENEMIES: &str = "enemies";
pub(crate) const INDEX_FILE: &str = "index.bin";
const UNENCODABLE: &str = "the reply could not be encoded";
pub(crate) const NAME: &str = "data";
pub(crate) const LOGGED_NAME: &str = "data-logged";
pub(crate) const LATEST_FILE: &str = "latest-battle.bin";
pub(crate) const LATEST_FILES: &str = "latest-battle.files";
const ETAG: &str = "etag";
const RECHECK_SECONDS: u32 = 120;
const RECHECK_FLOOR: u32 = 10;
const SUSPECT_MS: i32 = 5_000;
const DONE: &str = "done";
const VALUE: &str = "value";
const ARRAY: &str = "Array";
const FROM_ASYNC: &str = "fromAsync";
pub(crate) const EARLY: &str = "haganeEarly";
const EARLY_HEAD: &str = "head";
const EARLY_ROOT: &str = "root";
const EARLY_INDEX: &str = "index";
const EARLY_MANIFEST: &str = "manifest";
const FORESEE_MS: i32 = 2_000;
const AHEAD_MS: i32 = 250;
const BACKOFF_MS: [i32; 3] = [500, 1_500, 4_000];
const RETRY_MS: [i32; 6] = [1_000, 2_000, 4_000, 8_000, 15_000, 30_000];
const CONFIRM_MS: [i32; 5] = [2_000, 5_000, 10_000, 20_000, 30_000];
const PATIENCE_MS: f64 = 4_000.0;
const SECOND_MS: i32 = 1_000;
const XHR_ATTEMPTS: usize = 3;
const UNREACHED: &str = "Can't reach the file host";
const OFFLINE: &str = "You're offline, waiting for a connection";
const RETRYING: &str = "Trying the file host again...";
const FORESEEN: [(&str, &str, Option<&str>); 2] = [(CATS, CAT_SCAN, Some(STATS_POOL)), (ENEMIES, ENEMY_SCAN, None)];

type Listener = Closure<dyn FnMut(MessageEvent)>;
type Kept = (&'static str, u64);

#[derive(Default)]
struct Decoded {
    frames: HashMap<usize, (Arc<[u8]>, u64)>,
    tick: u64,
    bytes: usize,
}

pub(crate) struct Engine {
    pub(crate) vault: Arc<Vault>,
    pub(crate) loader: Arc<ChunkLoader>,
    cache: Option<FileSystemDirectoryHandle>,
    pub(crate) root: Option<FileSystemDirectoryHandle>,
}

struct ChunkRef {
    name: Box<str>,
    address: Box<str>,
}

#[derive(Serialize, Deserialize)]
struct SideRef {
    kind: Box<str>,
    address: Box<str>,
    size: u64,
    raw: u64,
    files: Vec<(Box<str>, u32, u32)>,
}

struct Catalog {
    id: Box<str>,
    chunks: Vec<ChunkRef>,
    sidecars: Vec<SideRef>,
}

struct Sidefiles {
    raw: Vec<u8>,
    index: HashMap<Box<str>, (usize, usize)>,
}

#[derive(Default)]
struct Needs {
    frames: Vec<usize>,
    sides: Vec<&'static str>,
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    etag: Box<str>,
    id: Box<str>,
    chunks: Vec<(Box<str>, Box<str>)>,
    frames: Vec<(u32, u64, u64, u64)>,
    pools: Vec<(Box<str>, Vec<u32>)>,
    names: Vec<(Box<str>, u32, u32, u32)>,
    sidecars: Vec<SideRef>,
}

#[derive(Clone, Copy)]
struct Located {
    chunk: usize,
    offset: u64,
    size: u64,
    raw: u64,
}

#[derive(Clone, Copy)]
struct Placement {
    frame: usize,
    offset: usize,
    size: usize,
}

#[derive(Clone, Default)]
pub(crate) struct Scans {
    config: Option<ScannerConfig>,
    cats: Option<Rc<Vec<CatEntry>>>,
    enemies: Option<Rc<Vec<EnemyEntry>>>,
    stages: Option<Rc<StageBundle>>,
}

pub(crate) struct Scanned {
    pub(crate) cats: Rc<Vec<CatEntry>>,
    pub(crate) enemies: Rc<Vec<EnemyEntry>>,
    pub(crate) stages: Rc<StageBundle>,
}

impl Scanned {
    pub(crate) fn same(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.cats, &other.cats) && Rc::ptr_eq(&self.enemies, &other.enemies) && Rc::ptr_eq(&self.stages, &other.stages)
    }
}

struct Quill;

impl Scribe for Quill {
    fn write(&self, mount: &str, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        crate::mods::write(mount, name, bytes)
    }

    fn remove(&self, mount: &str, name: &str) -> std::io::Result<()> {
        crate::mods::erase(mount, name)
    }
}

#[derive(Clone, Default)]
pub(crate) struct Layer {
    pub(crate) files: HashMap<Box<str>, Entry>,
    pub(crate) withheld: HashSet<Box<str>>,
}

pub(crate) struct ChunkLoader {
    catalog: Arc<Catalog>,
    frames: Vec<Located>,
    index: HashMap<Box<str>, Placement>,
    sorted: Vec<Box<str>>,
    pools: HashMap<Box<str>, Vec<usize>>,
    heads: Option<Sidefiles>,
    sides: Mutex<HashMap<Box<str>, Arc<Sidefiles>>>,
    layer: RwLock<Arc<Layer>>,
}

enum Miss {
    Passing(String),
    Final(String),
}

struct Started {
    snapshot: Snapshot,
    fresh: bool,
    verified: bool,
}

#[derive(Default)]
struct Early {
    head: Option<JsFuture>,
    root: Option<JsFuture>,
    index: Option<JsFuture>,
    manifest: Option<JsFuture>,
}

impl Early {
    fn take(scope: &DedicatedWorkerGlobalScope) -> Self {
        let key = JsValue::from_str(EARLY);
        let Some(held) = Reflect::get(scope, &key).ok().filter(JsValue::is_object) else {
            return Self::default();
        };
        let pending = |name: &str| Reflect::get(&held, &JsValue::from_str(name)).ok().and_then(|value| value.dyn_into::<Promise>().ok()).map(JsFuture::from);

        if let Err(err) = Reflect::delete_property(scope, &key) {
            debug!("The early requests stay on the worker: {}", describe(err));
        }

        Self { head: pending(EARLY_HEAD), root: pending(EARLY_ROOT), index: pending(EARLY_INDEX), manifest: pending(EARLY_MANIFEST) }
    }
}

fn cache_key(chunk: &str, offset: u64) -> String {
    format!("{chunk}.{offset}")
}

thread_local! {
    static SCOPE: RefCell<Option<DedicatedWorkerGlobalScope>> = const { RefCell::new(None) };
    static ENGINE: RefCell<Option<Rc<Engine>>> = const { RefCell::new(None) };
    static FAULT: RefCell<Option<String>> = const { RefCell::new(None) };
    static BACKLOG: RefCell<Vec<Call>> = const { RefCell::new(Vec::new()) };
    static FRAME: RefCell<Option<Rc<RgbaImage>>> = const { RefCell::new(None) };
    static SHEETS: RefCell<HashMap<Box<str>, Rc<Vec<SpriteSheet>>>> = RefCell::new(HashMap::new());
    static PRIORITY: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static HANDLES: RefCell<HashMap<usize, FileSystemSyncAccessHandle>> = RefCell::new(HashMap::new());
    static CACHED: RefCell<HashMap<usize, Box<str>>> = RefCell::new(HashMap::new());
    static CACHE_DIR: RefCell<Option<FileSystemDirectoryHandle>> = const { RefCell::new(None) };
    static QUEUE: RefCell<Vec<(usize, Vec<u8>)>> = const { RefCell::new(Vec::new()) };
    static DECODED: RefCell<Decoded> = RefCell::new(Decoded::default());
    static ONMESSAGE: RefCell<Option<Listener>> = const { RefCell::new(None) };
    static PENDING: RefCell<HashMap<usize, Vec<oneshot::Sender<()>>>> = RefCell::new(HashMap::new());
    static SIDE_PENDING: RefCell<HashMap<Box<str>, Vec<oneshot::Sender<()>>>> = RefCell::new(HashMap::new());
    static FOREGROUND: Cell<usize> = const { Cell::new(0) };
    static SUSPECT: Cell<bool> = const { Cell::new(false) };
    static MISSES: Cell<u64> = const { Cell::new(0) };
    static RECHECK: Cell<Option<u32>> = const { Cell::new(Some(RECHECK_SECONDS)) };
    static IDLE: RefCell<Vec<oneshot::Sender<()>>> = const { RefCell::new(Vec::new()) };
    static SERVING: Cell<usize> = const { Cell::new(0) };
    static QUIET: RefCell<Vec<oneshot::Sender<()>>> = const { RefCell::new(Vec::new()) };
    static FORESAW: Cell<bool> = const { Cell::new(false) };
    static ATTACHED: RefCell<HashMap<u32, JsValue>> = RefCell::new(HashMap::new());
    static HELD: RefCell<Scans> = RefCell::default();
}

pub(crate) fn run(scope: DedicatedWorkerGlobalScope) {
    console_error_panic_hook::set_once();

    if scope.name() == LOGGED_NAME {
        crash::journal_worker();
    }

    let listener = Listener::new(|event: MessageEvent| received(event));

    scope.set_onmessage(Some(listener.as_ref().unchecked_ref()));
    ONMESSAGE.with(|slot| *slot.borrow_mut() = Some(listener));
    SCOPE.with(|slot| *slot.borrow_mut() = Some(scope.clone()));
    post(Answer { id: HELLO, reply: Reply::Ready });
    info!(ms = now() as u32, "The data worker is running");

    spawn_local(boot(scope));
}

fn fail(reason: String) {
    error!("{reason}");
    FAULT.with(|slot| *slot.borrow_mut() = Some(reason));
    drain();
}

fn phase(label: &str, done: usize, total: usize) {
    post(Answer { id: HELLO, reply: Reply::Phase { label: Box::from(label), done, total, note: None } });
}

fn noted(label: &str, note: &str) {
    post(Answer { id: HELLO, reply: Reply::Phase { label: Box::from(label), done: 0, total: 0, note: Some(Box::from(note)) } });
}

fn online(scope: &DedicatedWorkerGlobalScope) -> bool {
    scope.navigator().on_line()
}

fn missed() {
    MISSES.with(|count| count.set(count.get() + 1));
}

fn misses() -> u64 {
    MISSES.with(Cell::get)
}

fn grouped(count: usize) -> String {
    let digits = count.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);

    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }

        out.push(digit);
    }

    out
}

fn snapshot_of(manifest: &Manifest, etag: Box<str>) -> Result<Snapshot, String> {
    if let Some(chunk) = manifest.chunks.iter().find(|chunk| !chunk.framed()) {
        return Err(format!("{} has no frame index; the payload predates ranged fetching", chunk.name));
    }

    let mut frames = Vec::new();
    let mut names: Vec<(Box<str>, u32, u32, u32)> = Vec::new();
    let mut pools: HashMap<Box<str>, Vec<u32>> = HashMap::new();

    for (at, chunk) in manifest.chunks.iter().enumerate() {
        for frame in &chunk.frames {
            let id = frames.len() as u32;

            frames.push((at as u32, frame.offset, frame.size, frame.raw));

            if let Some(pool) = &frame.pool {
                pools.entry(Box::from(pool.as_str())).or_default().push(id);
            }

            names.extend(frame.files.iter().map(|placed| (Box::from(placed.0.as_str()), id, placed.1 as u32, placed.2 as u32)));
        }
    }

    names.sort_unstable_by(|left, right| left.0.cmp(&right.0));

    let sidecars = manifest
        .sidecars
        .iter()
        .map(|sidecar| SideRef {
            kind: Box::from(sidecar.kind.as_str()),
            address: Box::from(sidecar.address.as_str()),
            size: sidecar.size,
            raw: sidecar.raw,
            files: sidecar.files.iter().map(|placed| (Box::from(placed.0.as_str()), placed.1 as u32, placed.2 as u32)).collect(),
        })
        .collect();

    Ok(Snapshot {
        etag,
        id: Box::from(manifest.id.as_str()),
        chunks: manifest.chunks.iter().map(|chunk| (Box::from(chunk.name.as_str()), Box::from(chunk.address.as_str()))).collect(),
        frames,
        pools: pools.into_iter().collect(),
        names,
        sidecars,
    })
}

async fn download_index(scope: &DedicatedWorkerGlobalScope, url: &str, known: Option<Box<str>>, early: Option<JsFuture>) -> Result<Snapshot, String> {
    phase("Downloading the file index...", 0, 0);

    let started = match early {
        Some(pending) => pending.await.ok().and_then(|value| value.dyn_into::<Response>().ok()).filter(|response| response.status() == 200),
        None => None,
    };
    let response = match started {
        Some(response) => response,
        None => fetch_response(scope, "GET", url, None, Some(RequestCache::NoCache)).await?,
    };

    if response.status() != 200 {
        return Err(format!("[{}] {url}", response.status()));
    }

    let etag = response.headers().get(ETAG).ok().flatten().map(|held| strong(&held)).or(known).unwrap_or_default();
    let bytes = body(&response, url).await?;

    phase("Reading the file index...", 0, 0);

    let manifest = Manifest::read(&bytes)?;

    info!(id = %manifest.id, chunks = manifest.chunks.len(), files = manifest.files, "File host manifest loaded");

    snapshot_of(&manifest, etag)
}

async fn fetch_index(scope: &DedicatedWorkerGlobalScope, url: &str, known: Option<Box<str>>, early: Option<JsFuture>) -> Snapshot {
    let mut early = early;
    let mut round = 0;

    loop {
        match download_index(scope, url, known.clone(), early.take()).await {
            Ok(snapshot) => return snapshot,
            Err(reason) => {
                warn!(attempt = round + 1, "The file index could not be downloaded: {reason}");
                linger(scope, round, &reason).await;
                round += 1;
            }
        }
    }
}

async fn linger(scope: &DedicatedWorkerGlobalScope, round: usize, reason: &str) {
    let mut left = RETRY_MS[round.min(RETRY_MS.len() - 1)];
    let offline = !online(scope);

    while left > 0 {
        let label = if online(scope) { format!("{UNREACHED}, trying again in {}s", (left + SECOND_MS - 1) / SECOND_MS) } else { OFFLINE.to_owned() };
        let step = left.min(SECOND_MS);

        noted(&label, reason);
        pause(scope, step).await;
        left -= step;

        if offline && online(scope) {
            break;
        }
    }

    noted(RETRYING, reason);
}

async fn revisit(scope: &DedicatedWorkerGlobalScope, url: &str, snapshot: Snapshot, probe: Option<JsFuture>, early: Option<JsFuture>) -> Started {
    let started = now();
    let mut answer = finish_head(probe).await;
    let mut waits = BACKOFF_MS.iter();

    while answer.is_none()
        && online(scope)
        && now() - started < PATIENCE_MS
        && let Some(&wait) = waits.next()
    {
        pause(scope, wait).await;
        answer = finish_head(begin_head(scope, url)).await;
    }

    let Some(etag) = answer else {
        warn!("The file host did not answer, this visit starts from the stored file index until it does");

        return Started { snapshot, fresh: false, verified: false };
    };

    if *etag == *snapshot.etag {
        info!(ms = (now() - started) as u32, "File index reused from browser storage");

        return Started { snapshot, fresh: false, verified: true };
    }

    let mut early = early;
    let mut waits = BACKOFF_MS.iter();

    loop {
        match download_index(scope, url, Some(etag.clone()), early.take()).await {
            Ok(newer) => return Started { snapshot: newer, fresh: true, verified: true },
            Err(reason) => {
                let Some(&wait) = waits.next() else {
                    warn!("A newer file index could not be downloaded, this visit starts from the stored one: {reason}");
                    post(Answer { id: HELLO, reply: Reply::Outdated });

                    return Started { snapshot, fresh: false, verified: true };
                };

                warn!("A newer file index could not be downloaded, trying again in {wait} ms: {reason}");
                pause(scope, wait).await;
            }
        }
    }
}

async fn boot(scope: DedicatedWorkerGlobalScope) {
    let started = now();
    let url = format!("{HOST}/{MANIFEST}");

    phase("Checking the file index...", 0, 0);

    let early = Early::take(&scope);
    let probe = early.head.or_else(|| begin_head(&scope, &url));
    let opening = early.root.unwrap_or_else(|| JsFuture::from(scope.navigator().storage().get_directory()));
    let root: Option<FileSystemDirectoryHandle> = opening.await.ok().and_then(|value| value.dyn_into().ok());
    let saved = match (early.index, &root) {
        (Some(pending), _) => pending.await.ok().filter(|held| !held.is_null() && !held.is_undefined()).map(|held| Uint8Array::new(&held).to_vec()),
        (None, Some(root)) => read_root(root, INDEX_FILE).await,
        (None, None) => None,
    };
    let kept = saved.and_then(|bytes| protocol::decode::<Snapshot>(&bytes));
    let Started { snapshot, fresh, verified } = match kept {
        Some(snapshot) => revisit(&scope, &url, snapshot, probe, early.manifest).await,
        None => Started { snapshot: fetch_index(&scope, &url, None, early.manifest).await, fresh: true, verified: true },
    };
    let stored = fresh.then(|| protocol::encode(&snapshot)).flatten();
    let held = snapshot.etag.clone();
    let catalog = Arc::new(Catalog {
        id: snapshot.id,
        chunks: snapshot.chunks.into_iter().map(|(name, address)| ChunkRef { name, address }).collect(),
        sidecars: snapshot.sidecars,
    });
    let frames: Vec<Located> = snapshot.frames.iter().map(|&(chunk, offset, size, raw)| Located { chunk: chunk as usize, offset, size, raw }).collect();
    let pools: HashMap<Box<str>, Vec<usize>> = snapshot.pools.into_iter().map(|(pool, held)| (pool, held.into_iter().map(|id| id as usize).collect())).collect();
    let mut index: HashMap<Box<str>, Placement> = HashMap::with_capacity(snapshot.names.len());
    let mut sorted: Vec<Box<str>> = Vec::with_capacity(snapshot.names.len());

    for (name, frame, offset, size) in snapshot.names {
        index.insert(name.clone(), Placement { frame: frame as usize, offset: offset as usize, size: size as usize });
        sorted.push(name);
    }

    if !sorted.is_sorted() {
        sorted.sort_unstable();
    }

    let indexed = now();

    phase("Opening browser storage...", 0, 0);

    let (opened, heads) = join(prepare(root.as_ref(), &catalog, &frames), sidecar(&scope, root.as_ref(), &catalog, HEADS, &|_| {})).await;
    let (cache, stale) = match opened {
        Ok((dir, stale)) => (Some(dir), stale),
        Err(err) => {
            warn!("The browser storage could not be opened, chunks will be fetched every visit: {:?}", err);
            (None, Vec::new())
        }
    };

    phase(&format!("Mounting {} files...", grouped(sorted.len())), 0, 0);

    let vault = Vault::with_priority(&[]);

    if let Err(err) = vault.vfs.create(Lazy { key: GAME, names: sorted.clone(), withheld: Vec::new() }) {
        return fail(format!("The game mount could not be created: {err}"));
    }

    let loader = Arc::new(ChunkLoader { catalog, frames, index, sorted, pools, heads, sides: Mutex::new(HashMap::new()), layer: RwLock::new(Arc::default()) });

    vault.vfs.install(Arc::clone(&loader) as Arc<dyn Loader>);
    vault.vfs.inscribe(Arc::new(Quill));

    let engine = Rc::new(Engine { vault: Arc::new(vault), loader, cache, root: root.clone() });

    ENGINE.with(|slot| *slot.borrow_mut() = Some(Rc::clone(&engine)));
    info!(storage_ms = (now() - indexed) as u32, total_ms = (now() - started) as u32, "Data engine ready");
    drain();
    spawn_local(warm_tables(Rc::clone(&engine)));
    spawn_local(foresight(scope.clone(), Rc::clone(&engine)));
    spawn_local(watch_index(scope.clone(), url, held, verified));

    if let (Some(root), Some(bytes)) = (&root, stored)
        && let Err(err) = write_root(root, INDEX_FILE, &bytes).await
    {
        warn!("The file index could not be stored in browser storage: {:?}", err);
    }

    if let Some(root) = &root {
        sweep(root, &engine.loader.catalog, stale).await;
    }
}

async fn warm_tables(engine: Rc<Engine>) {
    let tables = engine.loader.pooled(|pool| TABLE_POOLS.contains(&pool));
    let total = tables.len().max(1);

    phase(TABLES, 0, total);
    warm_frames(&engine, tables, false, |_, done, _| phase(TABLES, done.min(total), total)).await;
    phase(TABLES, total, total);
}

async fn foresight(scope: DedicatedWorkerGlobalScope, engine: Rc<Engine>) {
    foresee(scope, engine).await;
    FORESAW.with(|done| done.set(true));
}

async fn foresee(scope: DedicatedWorkerGlobalScope, engine: Rc<Engine>) {
    pause(&scope, FORESEE_MS).await;

    let (Some(root), Some(dir)) = (engine.root.clone(), CACHE_DIR.with(|slot| slot.borrow().clone())) else {
        return;
    };

    for (kind, scan, pool) in FORESEEN {
        let Some(side) = engine.loader.catalog.sidecars.iter().find(|side| *side.kind == *kind) else {
            continue;
        };
        let wanted = engine.loader.sides.lock().unwrap_or_else(PoisonError::into_inner).contains_key(kind) || SIDE_PENDING.with(|pending| pending.borrow().contains_key(kind));

        if wanted || engine.loader.layered_now() || present(&dir, scan).await {
            continue;
        }

        if !present(&root, &side.address).await {
            yield_to_foreground().await;

            match fetch_streamed(&scope, &format!("{HOST}/{}", side.address), side.size, &|_| {}).await {
                Ok(bytes) if bytes.len() as u64 == side.size => match write_root(&root, &side.address, &bytes).await {
                    Ok(()) => info!(kind, kb = bytes.len() / 1024, "A sidecar was fetched ahead of its scan"),
                    Err(err) => warn!("The {kind} sidecar could not be stored ahead of its scan: {:?}", err),
                },
                Ok(bytes) => warn!("The {kind} sidecar arrived as {} bytes instead of {}", bytes.len(), side.size),
                Err(reason) => debug!("The {kind} sidecar could not be fetched ahead of its scan: {}", reason),
            }
        }

        if let Some(pool) = pool {
            warm_frames(&engine, engine.loader.pooled(|held| held == pool), true, |_, _, _| {}).await;
        }
    }
}

async fn present(dir: &FileSystemDirectoryHandle, name: &str) -> bool {
    JsFuture::from(dir.get_file_handle(name)).await.is_ok()
}

fn drain() {
    let backlog = BACKLOG.with(|slot| std::mem::take(&mut *slot.borrow_mut()));

    for call in backlog {
        handle(call);
    }
}

fn received(event: MessageEvent) {
    let data = event.data();
    let (data, attachment) = match data.dyn_into::<Array>() {
        Ok(parts) => (parts.get(0), Some(parts.get(1))),
        Err(plain) => (plain, None),
    };
    let bytes = Uint8Array::new(&data).to_vec();
    let Some(call) = protocol::decode::<Call>(&bytes) else {
        warn!("A message from the page could not be decoded");
        return;
    };

    if let Some(attachment) = attachment {
        ATTACHED.with(|held| held.borrow_mut().insert(call.id, attachment));
    }

    if let Request::Recheck(seconds) = call.request {
        RECHECK.with(|held| held.set(seconds));

        return;
    }

    let ready = ENGINE.with(|slot| slot.borrow().is_some()) || FAULT.with(|slot| slot.borrow().is_some());

    if !ready {
        BACKLOG.with(|slot| slot.borrow_mut().push(call));
        return;
    }

    handle(call);
}

fn handle(call: Call) {
    if matches!(call.request, Request::Ahead(_)) {
        spawn_local(serve(call));

        return;
    }

    SERVING.with(|count| count.set(count.get() + 1));
    spawn_local(async move {
        serve(call).await;

        let remaining = SERVING.with(|count| {
            count.set(count.get().saturating_sub(1));
            count.get()
        });

        if remaining == 0 {
            for sender in QUIET.with(|quiet| std::mem::take(&mut *quiet.borrow_mut())) {
                let _ = sender.send(());
            }
        }
    });
}

async fn quiet() {
    loop {
        if SERVING.with(Cell::get) == 0 {
            return;
        }

        let (sender, receiver) = oneshot::channel();

        QUIET.with(|quiet| quiet.borrow_mut().push(sender));

        let _ = receiver.await;
    }
}

fn holds(request: &Request) -> bool {
    match request {
        Request::Cats(config) => held(config, |held| held.cats.clone()).is_some(),
        Request::Enemies(config) => held(config, |held| held.enemies.clone()).is_some(),
        Request::Stages(config) => held(config, |held| held.stages.clone()).is_some(),
        _ => false,
    }
}

fn occupied(engine: &Engine) -> bool {
    engine.loader.layered_now() || crate::mods::enabled() || crate::arena::engaged()
}

async fn ahead(engine: &Rc<Engine>, id: u32, config: ScannerConfig) {
    let Some(scope) = scope() else {
        return;
    };

    while !FORESAW.with(Cell::get) {
        pause(&scope, AHEAD_MS).await;
    }

    for request in [Request::Cats(config.clone()), Request::Enemies(config.clone()), Request::Stages(config)] {
        quiet().await;

        if occupied(engine) {
            return;
        }

        if holds(&request) || recalled(engine, &request).await.is_some() {
            continue;
        }

        let missing = misses();

        gather(engine, id, needs(engine, &request), false).await;
        quiet().await;

        if occupied(engine) {
            return;
        }

        if holds(&request) {
            continue;
        }

        let started = now();
        let (reply, kept) = answer(engine, id, request);

        info!(ms = (now() - started) as u32, "A list was scanned ahead of its page");

        if let Some((name, key)) = kept
            && misses() == missing
            && let Some(bytes) = payload(&reply, key)
        {
            keep_scan(name, bytes).await;
        }

        breathe().await;
    }
}

async fn serve(call: Call) {
    let engine = ENGINE.with(|slot| slot.borrow().clone());
    let Some(engine) = engine else {
        let reason = FAULT.with(|slot| slot.borrow().clone()).unwrap_or_else(|| "the data engine is not running".to_owned());

        post(Answer { id: call.id, reply: Reply::Failed(reason) });
        return;
    };
    let request = match call.request {
        Request::Battle(command) => {
            crate::arena::command(&engine, command);
            post(Answer { id: call.id, reply: Reply::Warmed });

            return;
        }
        Request::Edit(command) => {
            if let EditCommand::Open { config, .. } = &command
                && crate::mods::enabled()
            {
                ready(&engine, call.id, config).await;
            }

            let reply = crate::editing::command(&engine, call.id, command).await;

            ATTACHED.with(|held| held.borrow_mut().remove(&call.id));
            post(Answer { id: call.id, reply });

            return;
        }
        Request::Studio(command) => {
            post(Answer { id: call.id, reply: crate::sets::command(&engine, command).await });

            return;
        }
        Request::Ahead(config) => {
            ahead(&engine, call.id, config).await;

            return;
        }
        Request::Mods(command) => {
            let (reply, attachment) = crate::mods::command(&engine, call.id, command).await;

            ATTACHED.with(|held| held.borrow_mut().remove(&call.id));
            send(&Answer { id: call.id, reply }, attachment.as_ref());

            return;
        }
        request => request,
    };
    let call = Call { id: call.id, request };

    if let Some(reply) = recalled(&engine, &call.request).await {
        let afterwards = afterwards(&engine.loader, &call.request);

        post(Answer { id: call.id, reply });

        if !afterwards.is_empty() {
            warm_frames(&engine, afterwards, true, |_, _, _| {}).await;
        }

        return;
    }

    let missing = misses();
    let needs = needs(&engine, &call.request);
    let afterwards = afterwards(&engine.loader, &call.request);
    let reported = matches!(call.request, Request::Cats(_) | Request::Enemies(_) | Request::Stages(_) | Request::Fetch(_));

    gather(&engine, call.id, needs, reported).await;

    let (reply, kept) = answer(&engine, call.id, call.request);
    let answered = Answer { id: call.id, reply };

    deliver(&answered);
    spawn_local(persist());

    if let Some((name, key)) = kept
        && let Some(bytes) = payload(&answered.reply, key)
    {
        if misses() == missing {
            spawn_local(keep_scan(name, bytes));
        } else {
            warn!(name, "A scan ran while some files could not be fetched, so it is not kept");
        }
    }

    if !afterwards.is_empty() {
        warm_frames(&engine, afterwards, true, |_, _, _| {}).await;
    }
}

async fn gather(engine: &Rc<Engine>, id: u32, needs: Needs, reported: bool) {
    let total = if reported { outstanding(engine, &needs) } else { 0 };
    let done = Cell::new(0u64);
    let advance = |bytes: u64| {
        if total > 0 {
            done.set((done.get() + bytes).min(total));
            loading(id, done.get(), total);
        }
    };

    if total > 0 {
        loading(id, 0, total);
    }

    let sides = async {
        for kind in &needs.sides {
            let loaded = engine.loader.sides.lock().unwrap_or_else(PoisonError::into_inner).contains_key(*kind);
            let streamed = Cell::new(0u64);

            ensure_side(engine, kind, &|bytes| {
                streamed.set(streamed.get() + bytes);
                advance(bytes);
            })
            .await;

            if !loaded {
                advance(engine.loader.side_size(kind).saturating_sub(streamed.get()));
            }
        }
    };
    let frames = warm_frames(engine, needs.frames, false, |frame, _, _| advance(engine.loader.frame_size(frame)));

    join(sides, frames).await;
}

async fn ready(engine: &Rc<Engine>, id: u32, config: &ScannerConfig) {
    gather(engine, id, opening(engine, config), true).await;

    for request in [Request::Cats(config.clone()), Request::Stages(config.clone()), Request::Enemies(config.clone())] {
        if !crate::mods::enabled() {
            return;
        }

        answer(engine, id, request);
        breathe().await;
    }
}

fn outstanding(engine: &Engine, needs: &Needs) -> u64 {
    let loaded: HashSet<Box<str>> = engine.loader.sides.lock().unwrap_or_else(PoisonError::into_inner).keys().cloned().collect();
    let sides: u64 = needs.sides.iter().filter(|kind| !loaded.contains(**kind)).map(|kind| engine.loader.side_size(kind)).sum();
    let frames: u64 = needs.frames.iter().copied().collect::<HashSet<usize>>().into_iter().filter(|frame| !decoded_now(*frame)).map(|frame| engine.loader.frame_size(frame)).sum();

    sides + frames
}

fn opening(engine: &Engine, config: &ScannerConfig) -> Needs {
    let loader = &engine.loader;

    localize(engine, &config.language_priority);

    let held = HELD.with(|held| Some(held.borrow().clone()).filter(|held| held.config.as_ref() == Some(config))).unwrap_or_default();
    let mut frames = Vec::new();
    let mut sides = Vec::new();

    if held.cats.is_none() {
        frames.extend(loader.pooled(|pool| TABLE_POOLS.contains(&pool) || pool == STATS_POOL));
        frames.extend(foreseen(engine, cat_attack, CATS));
        sides.push(CATS);
    }

    if held.enemies.is_none() {
        frames.extend(loader.pooled(|pool| TABLE_POOLS.contains(&pool)));
        frames.extend(foreseen(engine, enemy_attack, ENEMIES));
        frames.extend(foreseen(engine, enemy_icon, HEADS));
        sides.push(ENEMIES);
    }

    if held.stages.is_none() {
        frames.extend(loader.pooled(|pool| TABLE_POOLS.contains(&pool) || STAGE_NEEDS.contains(&pool)));
    }

    frames.sort_unstable();
    frames.dedup();

    Needs { frames, sides }
}

fn needs(engine: &Engine, request: &Request) -> Needs {
    let loader = &engine.loader;

    match request {
        Request::Battle(_) | Request::Mods(_) | Request::Edit(_) | Request::Studio(_) | Request::Recheck(_) | Request::Ahead(_) | Request::Names => Needs::default(),
        Request::Fetch(names) | Request::Warm(names) => Needs { frames: loader.frames_of(names.iter().map(Box::as_ref)), sides: Vec::new() },
        Request::Picture { kind, name } => Needs {
            frames: match kind {
                PictureKind::Cut { sheet, .. } => loader.frames_of([name.as_ref(), sheet.as_ref()]),
                PictureKind::Orb { .. } => {
                    let wanted: Vec<String> = orbs::LAYERS.iter().flat_map(|sheet| [format!("{sheet}.png"), format!("{sheet}.imgcut")]).collect();

                    loader.frames_of(wanted.iter().map(String::as_str))
                }
                PictureKind::Backdrop(_) => name.parse().map_or_else(|_| Vec::new(), |id| loader.frames_of(background::wanted(&engine.vault.vfs, id).iter().map(String::as_str))),
                PictureKind::Castle { variant, .. } => name.parse().map_or_else(
                    |_| Vec::new(),
                    |id| loader.frames_of([castle::sheet_name(id).as_str(), castle::cuts_name(*variant).as_str(), castle::TABLE]),
                ),
                _ => loader.frames_of([name.as_ref()]),
            },
            sides: Vec::new(),
        },
        Request::Rig { png, cut, model } => Needs { frames: loader.frames_of([png.as_ref(), cut.as_ref(), model.as_ref()]), sides: Vec::new() },
        Request::Cats(config) => {
            localize(engine, &config.language_priority);

            let mut frames = loader.pooled(|pool| TABLE_POOLS.contains(&pool) || pool == STATS_POOL);

            frames.extend(foreseen(engine, cat_attack, CATS));
            Needs { frames, sides: vec![CATS] }
        }
        Request::Enemies(config) => {
            localize(engine, &config.language_priority);

            let mut frames = loader.pooled(|pool| TABLE_POOLS.contains(&pool));

            frames.extend(foreseen(engine, enemy_attack, ENEMIES));
            frames.extend(foreseen(engine, enemy_icon, HEADS));
            Needs { frames, sides: vec![ENEMIES] }
        }
        Request::Stages(config) => {
            localize(engine, &config.language_priority);

            Needs { frames: loader.pooled(|pool| TABLE_POOLS.contains(&pool) || STAGE_NEEDS.contains(&pool)), sides: Vec::new() }
        }
    }
}

fn foreseen(engine: &Engine, shape: fn(&str) -> Option<String>, kind: &str) -> Vec<usize> {
    let covered: HashSet<&str> = engine.loader.catalog.sidecars.iter().filter(|side| *side.kind == *kind).flat_map(|side| side.files.iter().map(|(name, _, _)| name.as_ref())).collect();
    let bases: HashSet<String> = engine.loader.sorted.iter().filter_map(|name| shape(name)).collect();

    bases
        .iter()
        .filter_map(|base| engine.vault.vfs.find(base))
        .filter_map(|path| path.file_name().and_then(|name| name.to_str()).map(str::to_owned))
        .filter(|name| !covered.contains(name.as_str()))
        .filter_map(|name| engine.loader.index.get(name.as_str()).map(|place| place.frame))
        .collect()
}

fn unlocalized(stem: &str) -> &str {
    match stem.rsplit_once('_') {
        Some((head, tail)) if !tail.is_empty() && tail.len() <= LANGUAGE_CODE && tail.bytes().all(|byte| byte.is_ascii_lowercase()) => head,
        _ => stem,
    }
}

fn numbered(id: &str) -> bool {
    codex::common::parse_id(id).is_some()
}

fn cat_attack(name: &str) -> Option<String> {
    let base = unlocalized(name.strip_suffix(MAANIM)?);
    let (id, form) = base.split_once('_')?;
    let shaped = numbered(id) && form.len() == 3 && form.starts_with(CAT_FORMS) && form.ends_with(ATTACK);

    shaped.then(|| format!("{base}{MAANIM}"))
}

fn enemy_attack(name: &str) -> Option<String> {
    let base = unlocalized(name.strip_suffix(MAANIM)?);
    let (id, form) = base.split_once('_')?;

    (numbered(id) && form == ENEMY_ATTACK).then(|| format!("{base}{MAANIM}"))
}

fn enemy_icon(name: &str) -> Option<String> {
    let base = unlocalized(name.strip_suffix(PNG)?);

    numbered(base.strip_prefix(ENEMY_ICON)?).then(|| format!("{base}{PNG}"))
}

fn loading(id: u32, done: u64, total: u64) {
    post(Answer { id, reply: Reply::Progress { done: done as usize, total: total as usize, scanning: false } });
}

fn afterwards(loader: &ChunkLoader, request: &Request) -> Vec<usize> {
    match request {
        Request::Cats(_) => loader.pooled(|pool| CAT_POOLS.contains(&pool)),
        Request::Enemies(_) => loader.pooled(|pool| ENEMY_POOLS.contains(&pool)),
        Request::Stages(_) => loader.pooled(|pool| STAGE_POOLS.contains(&pool)),
        _ => Vec::new(),
    }
}

async fn ensure_side(engine: &Rc<Engine>, kind: &'static str, advance: &dyn Fn(u64)) {
    if engine.loader.sides.lock().unwrap_or_else(PoisonError::into_inner).contains_key(kind) {
        return;
    }

    let waiting = SIDE_PENDING.with(|pending| match pending.borrow_mut().entry(Box::from(kind)) {
        std::collections::hash_map::Entry::Occupied(mut held) => {
            let (sender, receiver) = oneshot::channel();

            held.get_mut().push(sender);
            Some(receiver)
        }
        std::collections::hash_map::Entry::Vacant(slot) => {
            slot.insert(Vec::new());
            None
        }
    });

    if let Some(receiver) = waiting {
        let _ = receiver.await;
        return;
    }

    let scope = SCOPE.with(|slot| slot.borrow().clone());

    if let Some(scope) = scope
        && let Some(loaded) = sidecar(&scope, engine.root.as_ref(), &engine.loader.catalog, kind, advance).await
    {
        engine.loader.sides.lock().unwrap_or_else(PoisonError::into_inner).insert(Box::from(kind), Arc::new(loaded));
    }

    let waiters = SIDE_PENDING.with(|pending| pending.borrow_mut().remove(kind)).unwrap_or_default();

    for sender in waiters {
        let _ = sender.send(());
    }
}

async fn sidecar(scope: &DedicatedWorkerGlobalScope, root: Option<&FileSystemDirectoryHandle>, catalog: &Catalog, kind: &str, advance: &dyn Fn(u64)) -> Option<Sidefiles> {
    let side = catalog.sidecars.iter().find(|side| *side.kind == *kind)?;
    let started = now();
    let cached = match root {
        Some(root) => read_root(root, &side.address).await,
        None => None,
    };
    let (bytes, fresh) = match cached {
        Some(bytes) => (bytes, false),
        None => match fetch_streamed(scope, &format!("{HOST}/{}", side.address), side.size, advance).await {
            Ok(bytes) => (bytes, true),
            Err(reason) => {
                warn!("The {kind} sidecar could not be fetched, scans will read whole files: {}", reason);
                return None;
            }
        },
    };
    let raw = match inflate(&bytes, side.raw) {
        Ok(raw) if raw.len() as u64 == side.raw => raw,
        Ok(raw) => {
            warn!("The {kind} sidecar inflated to {} bytes instead of {}", raw.len(), side.raw);
            return None;
        }
        Err(reason) => {
            warn!("The {kind} sidecar could not be inflated: {}", reason);
            return None;
        }
    };
    let index = side.files.iter().map(|(name, offset, size)| (name.clone(), (*offset as usize, *size as usize))).collect();

    info!(kind, files = side.files.len(), kb = bytes.len() / 1024, fresh, ms = (now() - started) as u32, "A sidecar was loaded");

    if fresh && let Some(root) = root && let Err(err) = write_root(root, &side.address, &bytes).await {
        warn!("The {kind} sidecar could not be stored in browser storage: {:?}", err);
    }

    Some(Sidefiles { raw, index })
}

pub(crate) async fn warm_frames(engine: &Rc<Engine>, frames: Vec<usize>, background: bool, report: impl Fn(usize, usize, usize)) {
    let mut waits = Vec::new();
    let mut fresh = Vec::new();
    let mut seen = HashSet::new();

    for frame in frames {
        if !seen.insert(frame) || decoded_now(frame) || (background && on_disk(frame)) {
            continue;
        }

        PENDING.with(|pending| match pending.borrow_mut().entry(frame) {
            std::collections::hash_map::Entry::Occupied(mut waiting) => {
                let (sender, receiver) = oneshot::channel();

                waiting.get_mut().push(sender);
                waits.push((frame, receiver));
            }
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(Vec::new());
                fresh.push(frame);
            }
        });
    }

    if fresh.is_empty() && waits.is_empty() {
        return;
    }

    let started = now();
    let count = fresh.len();
    let total = count + waits.len();
    let done = Cell::new(0usize);
    let fetching = stream::iter(fresh)
        .map(|frame| async move {
            engine.loader.acquire(frame, background).await;
            notify(frame);
            frame
        })
        .buffer_unordered(if background { BACKGROUND_PARALLEL } else { PARALLEL });
    let waiting: FuturesUnordered<_> = waits
        .into_iter()
        .map(|(frame, receiver)| async move {
            let _ = receiver.await;
            frame
        })
        .collect();

    stream::select(fetching, waiting)
        .for_each(|frame| {
            done.set(done.get() + 1);
            report(frame, done.get(), total);
            future::ready(())
        })
        .await;

    if count > 0 {
        debug!(frames = count, ms = (now() - started) as u32, "Frames were warmed in parallel");
    }

    spawn_local(persist());
}

fn decoded_now(frame: usize) -> bool {
    DECODED.with(|cache| cache.borrow().frames.contains_key(&frame))
}

fn on_disk(frame: usize) -> bool {
    CACHED.with(|cached| cached.borrow().contains_key(&frame)) || HANDLES.with(|handles| handles.borrow().contains_key(&frame))
}

async fn pause(scope: &DedicatedWorkerGlobalScope, millis: i32) {
    let promise = Promise::new(&mut |resolve: Function, _reject: Function| {
        if scope.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, millis).is_err() {
            let _ = resolve.call0(&JsValue::NULL);
        }
    });

    let _ = JsFuture::from(promise).await;
}

async fn confirm(scope: &DedicatedWorkerGlobalScope, url: &str, held: &str) -> bool {
    let mut round = 0;

    loop {
        pause(scope, CONFIRM_MS[round.min(CONFIRM_MS.len() - 1)]).await;
        round += 1;

        let Some(etag) = finish_head(begin_head(scope, url)).await else {
            continue;
        };

        if *etag != *held {
            info!("The file host answered again and holds a newer payload than this visit started from");
            post(Answer { id: HELLO, reply: Reply::Outdated });

            return false;
        }

        info!("The file host answered again and holds the payload this visit started from");

        return true;
    }
}

async fn watch_index(scope: DedicatedWorkerGlobalScope, url: String, held: Box<str>, verified: bool) {
    if held.is_empty() || (!verified && !confirm(&scope, &url, &held).await) {
        return;
    }

    let mut waited = 0;

    loop {
        pause(&scope, SUSPECT_MS).await;

        let suspected = SUSPECT.with(|flag| flag.replace(false));
        let Some(seconds) = RECHECK.with(Cell::get) else {
            waited = 0;

            continue;
        };

        waited += SUSPECT_MS;

        if !suspected && i64::from(waited) < i64::from(seconds.max(RECHECK_FLOOR)) * 1000 {
            continue;
        }

        waited = 0;

        if finish_head(begin_head(&scope, &url)).await.is_some_and(|etag| *etag != *held) {
            info!("The file host holds a newer payload than this session loaded");
            post(Answer { id: HELLO, reply: Reply::Outdated });

            return;
        }
    }
}

pub(crate) async fn breathe() {
    let Some(scope) = SCOPE.with(|slot| slot.borrow().clone()) else {
        return;
    };
    let promise = Promise::new(&mut |resolve: Function, _reject: Function| {
        if scope.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 0).is_err() {
            let _ = resolve.call0(&JsValue::NULL);
        }
    });

    let _ = JsFuture::from(promise).await;
}

async fn yield_to_foreground() {
    loop {
        if FOREGROUND.with(|count| count.get()) == 0 {
            return;
        }

        let (sender, receiver) = oneshot::channel();

        IDLE.with(|idle| idle.borrow_mut().push(sender));

        let _ = receiver.await;
    }
}

fn foreground_done() {
    let remaining = FOREGROUND.with(|count| {
        count.set(count.get().saturating_sub(1));
        count.get()
    });

    if remaining == 0 {
        for sender in IDLE.with(|idle| std::mem::take(&mut *idle.borrow_mut())) {
            let _ = sender.send(());
        }
    }
}

fn notify(frame: usize) {
    let waiting = PENDING.with(|pending| pending.borrow_mut().remove(&frame)).unwrap_or_default();

    for sender in waiting {
        let _ = sender.send(());
    }
}

fn answer(engine: &Engine, id: u32, request: Request) -> (Reply, Option<Kept>) {
    let keep = !engine.loader.layered_now();
    let kept = |name: &'static str, key: Option<u64>| key.filter(|_| keep).map(|key| (name, key));

    match request {
        Request::Battle(_) | Request::Mods(_) | Request::Edit(_) | Request::Studio(_) | Request::Recheck(_) | Request::Ahead(_) | Request::Names => (Reply::Names { id: engine.loader.catalog.id.clone(), names: engine.loader.sorted.clone() }, None),
        Request::Fetch(names) => {
            (Reply::Files(names.into_iter().filter_map(|name| engine.loader.load(&name).map(|bytes| (name, bytes))).collect()), None)
        }
        Request::Picture { kind, name } => {
            let started = now();
            let prepared = picture(engine, kind, &name);

            debug!(%name, ms = (now() - started) as u32, "A picture was prepared");

            (Reply::Picture(prepared), None)
        }
        Request::Warm(names) => {
            for name in &names {
                engine.loader.load(name);
            }

            (Reply::Warmed, None)
        }
        Request::Rig { png, cut, model } => (Reply::Rig(rig(engine, &png, &cut, &model)), None),
        Request::Cats(config) => {
            localize(engine, &config.language_priority);

            if let Some(data) = held(&config, |held| held.cats.clone()) {
                return (Reply::Cats(data), None);
            }

            let scan = cat::scanner::load(config.clone(), Arc::clone(&engine.vault), move |done, total| progress(id, done, total));
            let data = Rc::new(scan.data);

            retain(&config, |held| held.cats = Some(Rc::clone(&data)));

            (Reply::Cats(data), kept(CAT_SCAN, scan.key))
        }
        Request::Enemies(config) => {
            localize(engine, &config.language_priority);

            if let Some(data) = held(&config, |held| held.enemies.clone()) {
                return (Reply::Enemies(data), None);
            }

            let scan = enemy::scanner::load(config.clone(), Arc::clone(&engine.vault), move |done, total| progress(id, done, total));
            let data = Rc::new(scan.data);

            retain(&config, |held| held.enemies = Some(Rc::clone(&data)));

            (Reply::Enemies(data), kept(ENEMY_SCAN, scan.key))
        }
        Request::Stages(config) => {
            localize(engine, &config.language_priority);

            if let Some(data) = held(&config, |held| held.stages.clone()) {
                return (Reply::Stages(data), None);
            }

            let scan = stage::scanner::load(config.clone(), Arc::clone(&engine.vault), move |done, total| progress(id, done, total));
            let data = Rc::new(scan.data);

            retain(&config, |held| held.stages = Some(Rc::clone(&data)));

            (Reply::Stages(data), kept(STAGE_SCAN, scan.key))
        }
    }
}

fn payload(reply: &Reply, key: u64) -> Option<Vec<u8>> {
    match reply {
        Reply::Cats(cats) => cat::scanner::payload(key, cats),
        Reply::Enemies(enemies) => enemy::scanner::payload(key, enemies),
        Reply::Stages(bundle) => stage::scanner::payload(key, bundle),
        _ => None,
    }
}

async fn recalled(engine: &Rc<Engine>, request: &Request) -> Option<Reply> {
    let (config, name) = match request {
        Request::Cats(config) => (config, CAT_SCAN),
        Request::Enemies(config) => (config, ENEMY_SCAN),
        Request::Stages(config) => (config, STAGE_SCAN),
        _ => return None,
    };

    if engine.loader.layered_now() {
        return None;
    }

    localize(engine, &config.language_priority);

    let dir = CACHE_DIR.with(|slot| slot.borrow().clone())?;
    let bytes = read_root(&dir, name).await?;
    let started = now();
    let key = engine.vault.key(config);
    let reply = match request {
        Request::Cats(_) => {
            warm_frames(engine, engine.loader.pooled(|pool| TABLE_POOLS.contains(&pool)), false, |_, _, _| {}).await;
            cat::scanner::restore(&bytes, &engine.vault).filter(|(hash, _)| *hash == key).map(|(_, cats)| {
                let data = Rc::new(cats);

                retain(config, |held| held.cats = Some(Rc::clone(&data)));
                Reply::Cats(data)
            })
        }
        Request::Enemies(_) => enemy::scanner::restore(&bytes).filter(|(hash, _)| *hash == key).map(|(_, enemies)| {
            let data = Rc::new(enemies);

            retain(config, |held| held.enemies = Some(Rc::clone(&data)));
            Reply::Enemies(data)
        }),
        _ => stage::scanner::restore(&bytes).filter(|(hash, _)| *hash == key).map(|(_, bundle)| {
            let data = Rc::new(bundle);

            retain(config, |held| held.stages = Some(Rc::clone(&data)));
            Reply::Stages(data)
        }),
    };

    match &reply {
        Some(_) => info!(name, ms = (now() - started) as u32, "A scan was recalled from browser storage"),
        None => debug!(name, "A kept scan no longer matches; scanning again"),
    }

    reply
}

async fn keep_scan(name: &'static str, bytes: Vec<u8>) {
    let Some(dir) = CACHE_DIR.with(|slot| slot.borrow().clone()) else {
        return;
    };

    if let Err(err) = write_root(&dir, name, &bytes).await {
        warn!("A scan could not be kept in browser storage: {:?}", err);
    }
}

fn held<T>(config: &ScannerConfig, pick: impl FnOnce(&Scans) -> Option<Rc<T>>) -> Option<Rc<T>> {
    HELD.with(|held| {
        let held = held.borrow();

        (held.config.as_ref() == Some(config)).then(|| pick(&held)).flatten()
    })
}

fn retain(config: &ScannerConfig, keep: impl FnOnce(&mut Scans)) {
    HELD.with(|held| {
        let mut held = held.borrow_mut();

        if held.config.as_ref() != Some(config) {
            *held = Scans { config: Some(config.clone()), ..Scans::default() };
        }

        keep(&mut held);
    });
}

fn mended<T: Clone>(slot: &mut Option<Rc<T>>, mine: &mut Rc<T>, wanted: bool, mend: impl FnOnce(&mut T)) -> bool {
    if !wanted {
        return true;
    }

    if !slot.as_ref().is_some_and(|held| Rc::ptr_eq(held, mine)) {
        return false;
    }

    *slot = None;
    mend(Rc::make_mut(mine));
    *slot = Some(Rc::clone(mine));

    true
}

pub(crate) fn amend(scans: &mut Scanned, patch: &Patch) -> Evicted {
    HELD.with(|held| {
        let mut held = held.borrow_mut();

        Evicted {
            cats: !mended(&mut held.cats, &mut scans.cats, !patch.cats.is_empty(), |list| patch.cats(list)),
            enemies: !mended(&mut held.enemies, &mut scans.enemies, !patch.enemies.is_empty(), |list| patch.enemies(list)),
            stages: !mended(&mut held.stages, &mut scans.stages, !patch.maps.is_empty(), |bundle| patch.maps(&mut bundle.registry)),
            other: false,
        }
    })
}

pub(crate) fn forget_scans(evicted: Evicted) {
    HELD.with(|held| {
        let mut held = held.borrow_mut();

        if evicted.cats {
            held.cats = None;
        }

        if evicted.enemies {
            held.enemies = None;
        }

        if evicted.stages {
            held.stages = None;
        }
    });
}

pub(crate) fn scanned(engine: &Engine, config: &ScannerConfig, id: u32) -> Scanned {
    localize(engine, &config.language_priority);

    let held = HELD.with(|held| Some(held.borrow().clone()).filter(|held| held.config.as_ref() == Some(config))).unwrap_or_default();
    let cats = held.cats.unwrap_or_else(|| Rc::new(cat::scanner::load(config.clone(), Arc::clone(&engine.vault), move |done, total| progress(id, done, total)).data));
    let enemies = held.enemies.unwrap_or_else(|| Rc::new(enemy::scanner::load(config.clone(), Arc::clone(&engine.vault), move |done, total| progress(id, done, total)).data));
    let stages = held.stages.unwrap_or_else(|| Rc::new(stage::scanner::load(config.clone(), Arc::clone(&engine.vault), move |done, total| progress(id, done, total)).data));

    retain(config, |held| {
        held.cats = Some(Rc::clone(&cats));
        held.enemies = Some(Rc::clone(&enemies));
        held.stages = Some(Rc::clone(&stages));
    });

    Scanned { cats, enemies, stages }
}

pub(crate) fn engine() -> Option<Rc<Engine>> {
    ENGINE.with(|slot| slot.borrow().clone())
}

fn localize(engine: &Engine, priority: &[String]) {
    let changed = PRIORITY.with(|held| {
        if *held.borrow() == priority {
            return false;
        }

        *held.borrow_mut() = priority.to_vec();
        true
    });

    if changed {
        engine.vault.priority(priority);
        SHEETS.with(|slot| slot.borrow_mut().clear());
    }
}

fn progress(id: u32, done: usize, total: usize) {
    post(Answer { id, reply: Reply::Progress { done, total, scanning: true } });
}

pub(crate) fn forget_sheets() {
    SHEETS.with(|slot| slot.borrow_mut().clear());
}

pub(crate) fn scope() -> Option<DedicatedWorkerGlobalScope> {
    SCOPE.with(|slot| slot.borrow().clone())
}

pub(crate) fn now() -> f64 {
    SCOPE.with(|slot| slot.borrow().as_ref().and_then(|scope| scope.performance()).map_or(0.0, |performance| performance.now()))
}

fn rig(engine: &Engine, png: &str, cut: &str, model: &str) -> Option<RigWire> {
    let started = now();
    let (png_bytes, cut_bytes, model_bytes) = (engine.loader.load(png)?, engine.loader.load(cut)?, engine.loader.load(model)?);
    let sheet = SheetRig::parse(&png_bytes, &cut_bytes).inspect_err(|err| warn!("The sprite sheet {png} could not be parsed: {err}")).ok()?;
    let image = Arc::unwrap_or_clone(sheet.image_data?);

    debug!(sheet = png, ms = (now() - started) as u32, "A rig was assembled");

    Some(RigWire {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
        version: sheet.version,
        image_name: sheet.image_name,
        cuts: sheet.cuts.into_iter().map(|cut| (cut.x, cut.y, cut.width, cut.height, cut.name)).collect(),
        opaque: sheet.opaque.into_iter().map(|held| held.map(|opaque| (opaque.x, opaque.y, opaque.width, opaque.height))).collect(),
        hull: sheet.hull,
        model: model_bytes,
    })
}

fn frame() -> Option<Rc<RgbaImage>> {
    FRAME.with(|slot| {
        if slot.borrow().is_none() {
            *slot.borrow_mut() = gfx::banner_frame().map(Rc::new);
        }

        slot.borrow().clone()
    })
}

fn sheets(engine: &Engine, name: &str) -> Rc<Vec<SpriteSheet>> {
    if let Some(held) = SHEETS.with(|slot| slot.borrow().get(name).cloned()) {
        return held;
    }

    let layers = Rc::new(formats::sheets(&engine.vault.vfs, name));

    if !layers.is_empty() && layers.iter().all(|layer| layer.image_data.is_some()) {
        SHEETS.with(|slot| slot.borrow_mut().insert(Box::from(name), Rc::clone(&layers)));
    }

    layers
}

fn drawn(still: Result<background::Still, String>) -> Option<RgbaImage> {
    let still = still.inspect_err(|err| warn!("A still could not be drawn: {}", err)).ok()?;

    RgbaImage::from_raw(still.width, still.height, still.pixels)
}

fn picture(engine: &Engine, kind: PictureKind, name: &str) -> Option<Prepared> {
    let decode = |name: &str| -> Option<RgbaImage> {
        let bytes = engine.loader.load(name)?;

        image::load_from_memory(&bytes).ok().map(|image| image.to_rgba8())
    };
    let composed = match kind {
        PictureKind::CatBanner => {
            let frame = frame()?;

            gfx::cat_banner(&frame, decode(name)?)
        }
        PictureKind::EnemyBanner => {
            let frame = frame()?;

            gfx::enemy_banner(&frame, decode(name)?)
        }
        PictureKind::Trimmed => gfx::trimmed(decode(name)?)?,
        PictureKind::Boxed(canvas) => gfx::boxed(decode(name)?, canvas)?,
        PictureKind::Cut { sheet, icon } => sheets(engine, &sheet).iter().find_map(|layer| layer.crop(icon as usize))?,
        PictureKind::Orb { attribute, effect, grade } => {
            let layers = orbs::LAYERS.map(|sheet| sheets(engine, sheet));
            let held = Equipment { grade_id: Some(grade), content: Some(effect), value: Vec::new(), attribute: Some(attribute) };

            orbs::composed(&held, |layer, index| {
                let index = usize::try_from(index).ok()?;

                layers.get(layer)?.iter().find_map(|sheet| sheet.crop(index))
            })?
        }
        PictureKind::Backdrop(width) => drawn(background::still(&engine.vault.vfs, name.parse().ok()?, width))?,
        PictureKind::Castle { variant, height } => drawn(bases::still(&engine.vault.vfs, name.parse().ok()?, variant, height))?,
    };
    let mut png = Vec::new();

    composed.write_to(&mut Cursor::new(&mut png), ImageFormat::Png).inspect_err(|err| warn!("A picture could not be encoded: {}", err)).ok()?;

    Some(Prepared { width: composed.width(), height: composed.height(), png })
}

pub(crate) fn post(answer: Answer) {
    deliver(&answer);
}

pub(crate) fn attached(call: u32) -> Option<JsValue> {
    ATTACHED.with(|held| held.borrow_mut().remove(&call))
}

fn deliver(answer: &Answer) {
    send(answer, None);
}

fn send(answer: &Answer, attachment: Option<&JsValue>) {
    let id = answer.id;
    let Some(bytes) = protocol::encode(answer).or_else(|| {
        error!("A reply to the page could not be encoded");

        (id != HELLO).then(|| protocol::encode(&Answer { id, reply: Reply::Failed(UNENCODABLE.to_owned()) })).flatten()
    }) else {
        return;
    };
    let array = Uint8Array::from(&bytes[..]);
    let buffer = array.buffer();
    let message: JsValue = attachment.map_or_else(|| buffer.clone().into(), |attachment| Array::of2(&buffer, attachment).into());

    SCOPE.with(|slot| {
        if let Some(scope) = slot.borrow().as_ref()
            && let Err(err) = scope.post_message_with_transfer(&message, &Array::of1(&buffer))
        {
            error!("A reply to the page could not be posted: {:?}", err);
        }
    });
}

impl Loader for ChunkLoader {
    fn load(&self, name: &str) -> Option<Arc<[u8]>> {
        self.layered(name).unwrap_or_else(|| self.vanilla(name))
    }

    fn head(&self, name: &str, len: usize) -> Option<Vec<u8>> {
        let layer = self.layer();

        if layer.withheld.contains(name) {
            return None;
        }

        if let Some(entry) = layer.files.get(name) {
            return crate::mods::read(Entry { at: entry.at, size: entry.size.min(len as u64) }).map(|bytes| bytes.to_vec());
        }

        self.plain_head(name, len)
    }

    fn load_in(&self, mount: &str, name: &str) -> Option<Arc<[u8]>> {
        if mount == GAME { self.vanilla(name) } else { self.layered(name).flatten() }
    }

    fn head_in(&self, mount: &str, name: &str, len: usize) -> Option<Vec<u8>> {
        if mount == GAME {
            return self.plain_head(name, len);
        }

        let entry = self.layer().files.get(name).copied()?;

        crate::mods::read(Entry { at: entry.at, size: entry.size.min(len as u64) }).map(|bytes| bytes.to_vec())
    }
}

impl ChunkLoader {
    fn plain_head(&self, name: &str, len: usize) -> Option<Vec<u8>> {
        if let Some(heads) = &self.heads
            && let Some(&(offset, size)) = heads.index.get(name)
            && let Some(head) = heads.raw.get(offset..offset + size)
        {
            return Some(head.get(..len).unwrap_or(head).to_vec());
        }

        self.vanilla(name).map(|bytes| bytes.get(..len).unwrap_or(&bytes).to_vec())
    }

    pub(crate) fn patch(&self, name: &str, entry: Option<Entry>) {
        let mut held = self.layer.write().unwrap_or_else(PoisonError::into_inner);
        let layer = Arc::make_mut(&mut held);

        match entry {
            Some(entry) => {
                layer.files.insert(Box::from(name), entry);
            }
            None => {
                layer.files.remove(name);
            }
        }
    }

    fn layer(&self) -> Arc<Layer> {
        self.layer.read().map_or_else(|poisoned| Arc::clone(&poisoned.into_inner()), |held| Arc::clone(&held))
    }

    fn layered(&self, name: &str) -> Option<Option<Arc<[u8]>>> {
        let layer = self.layer();

        if layer.withheld.contains(name) {
            return Some(None);
        }

        layer.files.get(name).map(|entry| crate::mods::read(*entry))
    }

    pub(crate) fn vanilla(&self, name: &str) -> Option<Arc<[u8]>> {
        if let Some(bytes) = self.sided(name) {
            return Some(bytes);
        }

        let place = *self.index.get(name)?;
        let raw = decoded(place.frame).or_else(|| self.pull(place.frame))?;

        raw.get(place.offset..place.offset + place.size).map(Arc::from)
    }

    pub(crate) fn has_vanilla(&self, name: &str) -> bool {
        self.index.contains_key(name) || self.sides.lock().unwrap_or_else(PoisonError::into_inner).values().any(|side| side.index.contains_key(name))
    }

    pub(crate) fn vanilla_size(&self, name: &str) -> Option<usize> {
        self.index.get(name).map(|place| place.size)
    }

    pub(crate) fn in_layer(&self, name: &str) -> bool {
        self.layer().files.contains_key(name)
    }

    pub(crate) fn modded<'a>(&self, names: impl IntoIterator<Item = &'a str>) -> Vec<(Box<str>, Arc<[u8]>)> {
        let layer = self.layer();

        names.into_iter().filter_map(|name| layer.files.get(name).and_then(|entry| crate::mods::read(*entry)).map(|bytes| (Box::from(name), bytes))).collect()
    }

    pub(crate) fn relayer(&self, layer: Layer) {
        match self.layer.write() {
            Ok(mut held) => *held = Arc::new(layer),
            Err(poisoned) => *poisoned.into_inner() = Arc::new(layer),
        }
    }

    fn sided(&self, name: &str) -> Option<Arc<[u8]>> {
        let sides = self.sides.lock().unwrap_or_else(PoisonError::into_inner);

        sides.values().find_map(|side| {
            let &(offset, size) = side.index.get(name)?;

            side.raw.get(offset..offset + size).map(Arc::from)
        })
    }

    fn layered_now(&self) -> bool {
        let layer = self.layer();

        !layer.files.is_empty() || !layer.withheld.is_empty()
    }

    pub(crate) fn has(&self, name: &str) -> bool {
        self.layered(name).map_or_else(|| self.has_vanilla(name), |layered| layered.is_some())
    }

    pub(crate) fn names(&self) -> Vec<Box<str>> {
        let layer = self.layer();
        let mut names: Vec<Box<str>> = self.index.keys().filter(|name| !layer.withheld.contains(*name)).cloned().collect();

        names.extend(layer.files.keys().filter(|name| !self.index.contains_key(*name)).cloned());
        names
    }

    fn frame_size(&self, frame: usize) -> u64 {
        self.frames.get(frame).map_or(0, |located| located.size)
    }

    fn side_size(&self, kind: &str) -> u64 {
        self.catalog.sidecars.iter().find(|side| *side.kind == *kind).map_or(0, |side| side.size)
    }

    pub(crate) fn frames_of<'a>(&self, names: impl IntoIterator<Item = &'a str>) -> Vec<usize> {
        names.into_iter().filter_map(|name| self.index.get(name).map(|place| place.frame)).collect()
    }

    pub(crate) fn warmable(&self, prefixes: &[Box<str>], pools: &[Box<str>]) -> Vec<usize> {
        let mut frames: Vec<usize> = Vec::new();

        for prefix in prefixes {
            let from = self.sorted.partition_point(|name| name.as_ref() < prefix.as_ref());

            frames.extend(self.sorted[from..].iter().take_while(|name| name.starts_with(prefix.as_ref())).filter_map(|name| self.index.get(name).map(|place| place.frame)));
        }

        frames.extend(self.pooled(|pool| pools.iter().any(|wanted| wanted.as_ref() == pool)));
        frames.sort_unstable();
        frames.dedup();
        frames
    }

    fn pooled(&self, chosen: impl Fn(&str) -> bool) -> Vec<usize> {
        self.pools.iter().filter(|(pool, _)| chosen(pool)).flat_map(|(_, frames)| frames.iter().copied()).collect()
    }

    fn pull(&self, frame: usize) -> Option<Arc<[u8]>> {
        let located = *self.frames.get(frame)?;
        let chunk = self.catalog.chunks.get(located.chunk)?;
        let started = now();

        if let Some(bytes) = stored(frame) {
            if let Some(raw) = self.unpack(frame, bytes, false, started) {
                return Some(raw);
            }

            unstore(frame);
        }

        let raw = match xhr_range(&format!("{HOST}/{}", chunk.address), located.offset, located.size) {
            Ok(bytes) => self.unpack(frame, bytes, true, started),
            Err(reason) => {
                error!("{} could not be fetched at {}: {}", chunk.name, located.offset, reason);
                None
            }
        };

        if raw.is_none() {
            missed();
        }

        raw
    }

    async fn acquire(&self, frame: usize, background: bool) -> Option<Arc<[u8]>> {
        if let Some(raw) = decoded(frame) {
            return Some(raw);
        }

        let located = *self.frames.get(frame)?;
        let chunk = self.catalog.chunks.get(located.chunk)?;
        let started = now();

        reopen(frame, located.size).await;

        if let Some(bytes) = stored(frame) {
            breathe().await;

            if let Some(raw) = self.unpack(frame, bytes, false, started) {
                return Some(raw);
            }

            unstore(frame);
        }

        let scope = SCOPE.with(|slot| slot.borrow().clone())?;

        if background {
            yield_to_foreground().await;
        } else {
            FOREGROUND.with(|count| count.set(count.get() + 1));
        }

        let fetched = fetch_bytes(&scope, &format!("{HOST}/{}", chunk.address), Some((located.offset, located.size)), false).await;

        if !background {
            foreground_done();
        }

        let raw = match fetched {
            Ok(bytes) => {
                breathe().await;
                self.unpack(frame, bytes, true, started)
            }
            Err(reason) => {
                error!("{} could not be fetched at {}: {}", chunk.name, located.offset, reason);
                None
            }
        };

        if raw.is_none() {
            missed();
        }

        raw
    }

    fn unpack(&self, frame: usize, bytes: Vec<u8>, fresh: bool, started: f64) -> Option<Arc<[u8]>> {
        let located = *self.frames.get(frame)?;
        let chunk = self.catalog.chunks.get(located.chunk)?;

        if bytes.len() as u64 != located.size {
            error!("{} frame at {} arrived as {} bytes instead of {}", chunk.name, located.offset, bytes.len(), located.size);
            return None;
        }

        let fetched = now();
        let raw = match inflate(&bytes, located.raw) {
            Ok(raw) if raw.len() as u64 == located.raw => raw,
            Ok(raw) => {
                error!("{} frame at {} inflated to {} bytes instead of {}", chunk.name, located.offset, raw.len(), located.raw);
                return None;
            }
            Err(reason) => {
                error!("{} frame at {} could not be inflated: {}", chunk.name, located.offset, reason);
                return None;
            }
        };

        debug!(
            chunk = %chunk.name,
            offset = located.offset,
            fresh,
            packed_kb = bytes.len() / 1024,
            raw_kb = raw.len() / 1024,
            fetch_ms = (fetched - started) as u32,
            unpack_ms = (now() - fetched) as u32,
            "A frame was unpacked"
        );

        if fresh {
            QUEUE.with(|queue| queue.borrow_mut().push((frame, bytes)));
        }

        Some(remember(frame, raw))
    }
}

fn inflate(bytes: &[u8], expected: u64) -> Result<Vec<u8>, String> {
    let mut raw = Vec::with_capacity(usize::try_from(expected).unwrap_or(0));

    StreamingDecoder::new(bytes).read_to_end(&mut raw).map_err(|err| err.to_string())?;

    Ok(raw)
}

fn decoded(frame: usize) -> Option<Arc<[u8]>> {
    DECODED.with(|cache| {
        let mut cache = cache.borrow_mut();
        let tick = cache.tick + 1;
        let (raw, used) = cache.frames.get_mut(&frame)?;

        *used = tick;

        let raw = Arc::clone(raw);

        cache.tick = tick;

        Some(raw)
    })
}

fn remember(frame: usize, raw: Vec<u8>) -> Arc<[u8]> {
    let size = raw.len();
    let raw: Arc<[u8]> = Arc::from(raw);

    DECODED.with(|cache| {
        let mut cache = cache.borrow_mut();

        if let Some((dropped, _)) = cache.frames.remove(&frame) {
            cache.bytes -= dropped.len();
        }

        while cache.bytes + size > DECODED_CAP
            && let Some(oldest) = cache.frames.iter().min_by_key(|(_, (_, used))| *used).map(|(held, _)| *held)
        {
            if let Some((dropped, _)) = cache.frames.remove(&oldest) {
                cache.bytes -= dropped.len();
            }
        }

        cache.tick += 1;

        let tick = cache.tick;

        cache.frames.insert(frame, (Arc::clone(&raw), tick));
        cache.bytes += size;
    });

    raw
}

async fn reopen(frame: usize, size: u64) {
    let Some(key) = CACHED.with(|cached| cached.borrow_mut().remove(&frame)) else {
        return;
    };
    let Some(dir) = CACHE_DIR.with(|slot| slot.borrow().clone()) else {
        return;
    };

    match open(&dir, key.into_string(), frame, size).await {
        Ok(Some((id, handle))) => {
            HANDLES.with(|handles| handles.borrow_mut().insert(id, handle));
        }
        Ok(None) => {}
        Err(err) => warn!("A cached frame could not be opened, it will be fetched again: {:?}", err),
    }
}

fn unstore(frame: usize) {
    warn!(frame, "A cached frame could not be read back, it will be fetched again");

    if let Some(handle) = HANDLES.with(|handles| handles.borrow_mut().remove(&frame)) {
        handle.close();
    }

    CACHED.with(|cached| cached.borrow_mut().remove(&frame));
}

fn stored(at: usize) -> Option<Vec<u8>> {
    HANDLES.with(|handles| {
        let handles = handles.borrow();
        let handle = handles.get(&at)?;
        let size = handle.get_size().ok()? as usize;
        let mut bytes = vec![0u8; size];
        let options = FileSystemReadWriteOptions::new();

        options.set_at(0.0);

        let read = handle.read_with_u8_array_and_options(&mut bytes, &options).ok()? as usize;

        (read == size).then_some(bytes)
    })
}

async fn fetch_response(scope: &DedicatedWorkerGlobalScope, method: &str, url: &str, range: Option<(u64, u64)>, cache: Option<RequestCache>) -> Result<Response, String> {
    let init = RequestInit::new();

    init.set_method(method);

    if let Some(cache) = cache {
        init.set_cache(cache);
    }

    let request = WebRequest::new_with_str_and_init(url, &init).map_err(describe)?;

    if let Some((offset, size)) = range {
        request.headers().set("Range", &format!("bytes={}-{}", offset, offset + size.max(1) - 1)).map_err(describe)?;
    }

    JsFuture::from(scope.fetch_with_request(&request)).await.map_err(describe)?.dyn_into().map_err(|_| format!("{url} did not answer with a response"))
}

async fn body(response: &Response, url: &str) -> Result<Vec<u8>, String> {
    let buffer = JsFuture::from(response.array_buffer().map_err(describe)?).await.map_err(|err| format!("{url} body could not be read: {}", describe(err)))?;

    Ok(Uint8Array::new(&buffer).to_vec())
}

fn begin_head(scope: &DedicatedWorkerGlobalScope, url: &str) -> Option<JsFuture> {
    let init = RequestInit::new();

    init.set_method("HEAD");
    init.set_cache(RequestCache::NoStore);

    let request = WebRequest::new_with_str_and_init(url, &init).inspect_err(|err| debug!("The file index could not be probed: {}", describe(err.clone()))).ok()?;

    Some(JsFuture::from(scope.fetch_with_request(&request)))
}

async fn finish_head(probe: Option<JsFuture>) -> Option<Box<str>> {
    let response: Response = probe?.await.inspect_err(|err| debug!("The file index could not be probed: {}", describe(err.clone()))).ok()?.dyn_into().ok()?;

    (response.status() == 200).then(|| response.headers().get(ETAG).ok().flatten().map(|held| strong(&held))).flatten()
}

fn strong(etag: &str) -> Box<str> {
    Box::from(etag.strip_prefix("W/").unwrap_or(etag))
}

fn passing(status: u16) -> bool {
    matches!(status, 0 | 408 | 425 | 429) || status >= 500
}

fn refused(status: u16, url: &str) -> Miss {
    let reason = format!("[{status}] {url}");

    if passing(status) {
        return Miss::Passing(reason);
    }

    SUSPECT.with(|flag| flag.set(true));
    Miss::Final(reason)
}

async fn insist<T, Fut>(scope: &DedicatedWorkerGlobalScope, url: &str, mut attempt: impl FnMut() -> Fut) -> Result<T, String>
where
    Fut: Future<Output = Result<T, Miss>>,
{
    let mut waits = BACKOFF_MS.iter();

    loop {
        match attempt().await {
            Ok(value) => return Ok(value),
            Err(Miss::Final(reason)) => return Err(reason),
            Err(Miss::Passing(reason)) => {
                let Some(&wait) = waits.next() else {
                    return Err(reason);
                };

                warn!("{url} did not arrive, trying again in {wait} ms: {reason}");
                pause(scope, wait).await;
            }
        }
    }
}

fn exact(bytes: Vec<u8>, size: u64, url: &str) -> Result<Vec<u8>, Miss> {
    if bytes.len() as u64 == size {
        return Ok(bytes);
    }

    Err(Miss::Passing(format!("{url} arrived as {} bytes instead of {size}", bytes.len())))
}

async fn fetch_streamed(scope: &DedicatedWorkerGlobalScope, url: &str, expected: u64, advance: &dyn Fn(u64)) -> Result<Vec<u8>, String> {
    let credited = &Cell::new(0u64);

    insist(scope, url, || async move {
        let response = fetch_response(scope, "GET", url, None, None).await.map_err(Miss::Passing)?;

        if response.status() != 200 {
            return Err(refused(response.status(), url));
        }

        let Some(stream) = response.body() else {
            return exact(body(&response, url).await.map_err(Miss::Passing)?, expected, url);
        };
        let reader: ReadableStreamDefaultReader = stream.get_reader().dyn_into().map_err(|_| Miss::Final(format!("{url} could not be read as a stream")))?;
        let mut bytes = Vec::with_capacity(usize::try_from(expected).unwrap_or(0));

        loop {
            let chunk = JsFuture::from(reader.read()).await.map_err(|err| Miss::Passing(format!("{url} body could not be read: {}", describe(err))))?;

            if Reflect::get(&chunk, &JsValue::from_str(DONE)).map_err(|err| Miss::Final(describe(err)))?.is_truthy() {
                return exact(bytes, expected, url);
            }

            let value = Uint8Array::new(&Reflect::get(&chunk, &JsValue::from_str(VALUE)).map_err(|err| Miss::Final(describe(err)))?);
            let start = bytes.len();

            bytes.resize(start + value.length() as usize, 0);
            value.copy_to(&mut bytes[start..]);

            let reached = bytes.len() as u64;

            if reached > credited.get() {
                advance(reached - credited.get());
                credited.set(reached);
            }
        }
    })
    .await
}

pub(crate) async fn fetch_bytes(scope: &DedicatedWorkerGlobalScope, url: &str, range: Option<(u64, u64)>, revalidate: bool) -> Result<Vec<u8>, String> {
    insist(scope, url, || async move {
        let response = fetch_response(scope, "GET", url, range, revalidate.then_some(RequestCache::NoCache)).await.map_err(Miss::Passing)?;
        let status = response.status();

        if !matches!((range, status), (None, 200) | (Some(_), 200 | 206)) {
            return Err(refused(status, url));
        }

        let bytes = body(&response, url).await.map_err(Miss::Passing)?;

        match (range, status) {
            (Some((_, size)), 206) => exact(bytes, size, url),
            (Some((offset, size)), _) => bytes.get(offset as usize..(offset + size) as usize).map(<[u8]>::to_vec).ok_or_else(|| Miss::Final(format!("{url} ignored the range and is too short"))),
            (None, _) => Ok(bytes),
        }
    })
    .await
}

fn xhr_once(url: &str, offset: u64, size: u64) -> Result<Vec<u8>, Miss> {
    let request = XmlHttpRequest::new().map_err(|err| Miss::Final(describe(err)))?;

    request.open_with_async("GET", url, false).map_err(|err| Miss::Final(describe(err)))?;
    request.set_request_header("Range", &format!("bytes={}-{}", offset, offset + size.max(1) - 1)).map_err(|err| Miss::Final(describe(err)))?;
    request.set_response_type(XmlHttpRequestResponseType::Arraybuffer);
    request.send().map_err(|err| Miss::Passing(describe(err)))?;

    let status = request.status().map_err(|err| Miss::Passing(describe(err)))?;
    let response = request.response().map_err(|err| Miss::Passing(describe(err)))?;
    let bytes = Uint8Array::new(&response).to_vec();

    match status {
        206 => exact(bytes, size, url),
        200 => bytes.get(offset as usize..(offset + size) as usize).map(<[u8]>::to_vec).ok_or_else(|| Miss::Final(format!("{url} ignored the range and is too short"))),
        other => Err(refused(other, url)),
    }
}

fn xhr_range(url: &str, offset: u64, size: u64) -> Result<Vec<u8>, String> {
    let mut reason = String::new();

    for _ in 0..XHR_ATTEMPTS {
        match xhr_once(url, offset, size) {
            Ok(bytes) => return Ok(bytes),
            Err(Miss::Final(failed)) => return Err(failed),
            Err(Miss::Passing(failed)) => {
                warn!("{url} did not arrive, trying again at once: {failed}");
                reason = failed;
            }
        }
    }

    Err(reason)
}

pub(crate) fn describe(err: JsValue) -> String {
    match err.dyn_ref::<js_sys::Error>() {
        Some(error) => format!("{}: {}", String::from(error.name()), String::from(error.message())),
        None => err.as_string().unwrap_or_else(|| format!("{err:?}")),
    }
}

async fn prepare(root: Option<&FileSystemDirectoryHandle>, catalog: &Catalog, frames: &[Located]) -> Result<(FileSystemDirectoryHandle, Vec<String>), JsValue> {
    let root = root.ok_or_else(|| JsValue::from_str("the origin private file system is not available"))?;
    let options = FileSystemGetDirectoryOptions::new();

    options.set_create(true);

    let dir: FileSystemDirectoryHandle = JsFuture::from(root.get_directory_handle_with_options(&catalog.id, &options)).await?.dyn_into()?;
    let known: HashMap<String, usize> = frames.iter().enumerate().map(|(id, located)| (cache_key(&catalog.chunks[located.chunk].name, located.offset), id)).collect();
    let mut cached = HashMap::new();
    let mut stale = Vec::new();

    for key in keys(&dir).await? {
        match known.get(&key) {
            Some(&id) => {
                cached.insert(id, Box::from(key.as_str()));
            }
            None if SCANS.contains(&key.as_str()) => {}
            None => stale.push(key),
        }
    }

    info!(cached = cached.len(), "Browser storage opened");
    CACHED.with(|slot| *slot.borrow_mut() = cached);
    CACHE_DIR.with(|slot| *slot.borrow_mut() = Some(dir.clone()));

    Ok((dir, stale))
}

fn kept(key: &str, catalog: &Catalog) -> bool {
    key == &*catalog.id
        || key == INDEX_FILE
        || [LATEST_FILE, LATEST_FILES].contains(&key)
        || key == crate::replays::FOLDER
        || key == crate::mods::FOLDER
        || key == crate::sets::FOLDER
        || catalog.sidecars.iter().any(|side| *side.address == *key)
}

async fn sweep(root: &FileSystemDirectoryHandle, catalog: &Catalog, stale: Vec<String>) {
    if let Some(dir) = CACHE_DIR.with(|slot| slot.borrow().clone()) {
        for key in stale {
            if let Err(err) = JsFuture::from(dir.remove_entry(&key)).await {
                warn!("A stale cached frame could not be removed: {:?}", err);
            }
        }
    }

    let found = match keys(root).await {
        Ok(found) => found,
        Err(err) => {
            warn!("Browser storage could not be listed for cleanup: {:?}", err);
            return;
        }
    };

    for key in found.into_iter().filter(|key| !kept(key, catalog)) {
        let options = FileSystemRemoveOptions::new();

        options.set_recursive(true);

        match JsFuture::from(root.remove_entry_with_options(&key, &options)).await {
            Ok(_) => info!(payload = key, "Dropped the cache of a payload that is no longer published"),
            Err(err) => warn!("An outdated cache could not be removed: {:?}", err),
        }
    }
}

pub(crate) async fn recall(engine: &Engine, name: &str) -> Option<Vec<u8>> {
    read_root(engine.root.as_ref()?, name).await
}

pub(crate) async fn keep(engine: &Engine, name: &str, bytes: &[u8]) -> Result<(), String> {
    let root = engine.root.as_ref().ok_or("the origin private file system is not available")?;

    write_root(root, name, bytes).await.map_err(|err| format!("{err:?}"))
}

pub(crate) async fn discard(engine: &Engine, name: &str) -> Result<(), String> {
    let root = engine.root.as_ref().ok_or("the origin private file system is not available")?;

    if JsFuture::from(root.get_file_handle(name)).await.is_err() {
        return Ok(());
    }

    JsFuture::from(root.remove_entry(name)).await.map(|_| ()).map_err(describe)
}

pub(crate) async fn read_root(dir: &FileSystemDirectoryHandle, name: &str) -> Option<Vec<u8>> {
    let file: FileSystemFileHandle = JsFuture::from(dir.get_file_handle(name)).await.ok()?.dyn_into().ok()?;
    let snapshot: web_sys::File = JsFuture::from(file.get_file()).await.ok()?.dyn_into().ok()?;
    let buffer = JsFuture::from(snapshot.array_buffer()).await.ok()?;

    Some(Uint8Array::new(&buffer).to_vec())
}

pub(crate) async fn write_root(dir: &FileSystemDirectoryHandle, name: &str, bytes: &[u8]) -> Result<(), JsValue> {
    let options = FileSystemGetFileOptions::new();

    options.set_create(true);

    let file: FileSystemFileHandle = JsFuture::from(dir.get_file_handle_with_options(name, &options)).await?.dyn_into()?;
    let handle: FileSystemSyncAccessHandle = JsFuture::from(file.create_sync_access_handle()).await?.dyn_into()?;
    let written = handle.truncate_with_u32(0).and_then(|_| handle.write_with_u8_array(bytes)).and_then(|_| handle.flush());

    handle.close();
    written
}

async fn open(dir: &FileSystemDirectoryHandle, key: String, id: usize, size: u64) -> Result<Option<(usize, FileSystemSyncAccessHandle)>, JsValue> {
    let file: FileSystemFileHandle = JsFuture::from(dir.get_file_handle(&key)).await?.dyn_into()?;
    let handle: FileSystemSyncAccessHandle = JsFuture::from(file.create_sync_access_handle()).await?.dyn_into()?;

    if handle.get_size()? as u64 == size {
        return Ok(Some((id, handle)));
    }

    handle.close();
    JsFuture::from(dir.remove_entry(&key)).await?;

    Ok(None)
}

async fn gathered(dir: &FileSystemDirectoryHandle) -> Option<Vec<String>> {
    let lists = Reflect::get(&js_sys::global(), &JsValue::from_str(ARRAY)).ok()?;
    let gather: Function = Reflect::get(&lists, &JsValue::from_str(FROM_ASYNC)).ok()?.dyn_into().ok()?;
    let pending: Promise = gather.call1(&lists, &dir.keys()).ok()?.dyn_into().ok()?;
    let listed: Array = JsFuture::from(pending).await.ok()?.dyn_into().ok()?;

    Some(listed.iter().filter_map(|key| key.as_string()).collect())
}

pub(crate) async fn keys(dir: &FileSystemDirectoryHandle) -> Result<Vec<String>, JsValue> {
    if let Some(found) = gathered(dir).await {
        return Ok(found);
    }

    let iterator: AsyncIterator = dir.keys();
    let mut found = Vec::new();

    loop {
        let next = JsFuture::from(iterator.next()?).await?;

        if Reflect::get(&next, &JsValue::from_str("done"))?.is_truthy() {
            return Ok(found);
        }

        if let Some(key) = Reflect::get(&next, &JsValue::from_str("value"))?.as_string() {
            found.push(key);
        }
    }
}

async fn persist() {
    let engine = ENGINE.with(|slot| slot.borrow().clone());
    let Some(dir) = engine.as_ref().and_then(|engine| engine.cache.clone()) else {
        QUEUE.with(|queue| queue.borrow_mut().clear());
        return;
    };
    let Some(engine) = engine else {
        return;
    };

    loop {
        let Some((frame, bytes)) = QUEUE.with(|queue| queue.borrow_mut().pop()) else {
            return;
        };
        let Some(located) = engine.loader.frames.get(frame) else {
            continue;
        };
        let Some(chunk) = engine.loader.catalog.chunks.get(located.chunk) else {
            continue;
        };

        if HANDLES.with(|handles| handles.borrow().contains_key(&frame)) || CACHED.with(|cached| cached.borrow().contains_key(&frame)) {
            continue;
        }

        if let Err(err) = store(&dir, frame, &cache_key(&chunk.name, located.offset), &bytes).await {
            warn!("{} could not be cached in browser storage: {:?}", chunk.name, err);
        }
    }
}

async fn store(dir: &FileSystemDirectoryHandle, at: usize, name: &str, bytes: &[u8]) -> Result<(), JsValue> {
    let options = FileSystemGetFileOptions::new();

    options.set_create(true);

    let file: FileSystemFileHandle = JsFuture::from(dir.get_file_handle_with_options(name, &options)).await?.dyn_into()?;
    let handle: FileSystemSyncAccessHandle = JsFuture::from(file.create_sync_access_handle()).await?.dyn_into()?;

    let written = handle.truncate_with_u32(0).and_then(|_| handle.write_with_u8_array(bytes)).and_then(|_| handle.flush());

    if let Err(err) = written {
        handle.close();

        return Err(err);
    }

    HANDLES.with(|handles| handles.borrow_mut().insert(at, handle));

    Ok(())
}
