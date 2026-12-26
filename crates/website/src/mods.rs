use std::cell::{Cell, RefCell};
use std::io::{self, BufWriter, Cursor, Read, Write};
use std::rc::Rc;
use std::sync::Arc;

use image::{ImageFormat, imageops};
use js_sys::{Array, Reflect, Uint8Array};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Blob, File, FileReaderSync, FileSystemDirectoryHandle, FileSystemFileHandle, FileSystemGetDirectoryOptions, FileSystemGetFileOptions, FileSystemReadWriteOptions, FileSystemSyncAccessHandle};

use foundry::{Evicted, Lazy};
use foundry::common::gfx;
use foundry::domains::mods::store::{self, Entry, Shelf, Slab};
use foundry::domains::mods::{ICON, ModMetadata};

use crate::platform::mods::{Details, ModCommand, ModInfo, ModState, Mounted};
use crate::protocol::{Answer, Reply};
use crate::worker::{self, Engine, Layer};

pub(crate) const FOLDER: &str = "mods";
pub(crate) const MOD_KEY: &str = "mod";
const SLAB: &str = ".slab";
const INDEX: &str = ".index";
const META: &str = ".meta";
const BACKUP: &str = ".backup";
const BACKUP_META: &str = ".backup-meta";
const EXPORT: &str = "export.bcm";
const GUEST: &str = "merge.slab";
const BUNDLE: &str = ".bcm";
const FRESH: &str = "NewMod";
const BANNED: [char; 9] = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
const SLICE: f64 = 4.0 * 1024.0 * 1024.0;
const SINK: usize = 1 << 20;
const KIB: u64 = 1024;
const MIB: u64 = 1024 * 1024;
const ICON_SIZE: u32 = 64;
const QUOTA: &str = "quota";
const USAGE: &str = "usage";
const LOCKED: &str = "NoModificationAllowedError";
const FULL: &str = "the browser has no room left for this mod";
const BUSY: &str = "this mod is open in another tab of the site";
const UNKNOWN: &str = "that mod is no longer in the list";

struct Disk(FileSystemSyncAccessHandle);

fn refused(err: JsValue) -> io::Error {
    io::Error::other(worker::describe(err))
}

fn placed(at: u64) -> FileSystemReadWriteOptions {
    let options = FileSystemReadWriteOptions::new();

    options.set_at(at as f64);
    options
}

impl Slab for Disk {
    fn size(&self) -> io::Result<u64> {
        self.0.get_size().map(|size| size as u64).map_err(refused)
    }

    fn read(&self, at: u64, into: &mut [u8]) -> io::Result<()> {
        let wanted = into.len();
        let read = self.0.read_with_u8_array_and_options(into, &placed(at)).map_err(refused)? as usize;

        if read == wanted { Ok(()) } else { Err(io::Error::from(io::ErrorKind::UnexpectedEof)) }
    }

    fn write(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        let written = self.0.write_with_u8_array_and_options(bytes, &placed(at)).map_err(|_| io::Error::other(FULL))? as usize;

        if written == bytes.len() { Ok(()) } else { Err(io::Error::other(FULL)) }
    }

    fn truncate(&mut self, len: u64) -> io::Result<()> {
        self.0.truncate_with_f64(len as f64).map_err(refused)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush().map_err(refused)
    }
}

enum Store {
    Disk(Disk),
    Memory(Vec<u8>),
}

impl Slab for Store {
    fn size(&self) -> io::Result<u64> {
        match self {
            Self::Disk(disk) => disk.size(),
            Self::Memory(held) => held.size(),
        }
    }

    fn read(&self, at: u64, into: &mut [u8]) -> io::Result<()> {
        match self {
            Self::Disk(disk) => disk.read(at, into),
            Self::Memory(held) => Slab::read(held, at, into),
        }
    }

    fn write(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        match self {
            Self::Disk(disk) => disk.write(at, bytes),
            Self::Memory(held) => Slab::write(held, at, bytes),
        }
    }

    fn truncate(&mut self, len: u64) -> io::Result<()> {
        match self {
            Self::Disk(disk) => disk.truncate(len),
            Self::Memory(held) => Slab::truncate(held, len),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Disk(disk) => disk.flush(),
            Self::Memory(_) => Ok(()),
        }
    }
}

impl Store {
    fn close(self) -> Option<Vec<u8>> {
        match self {
            Self::Disk(disk) => {
                disk.0.close();

                None
            }
            Self::Memory(held) => Some(held),
        }
    }
}

struct Sink {
    handle: FileSystemSyncAccessHandle,
    at: u64,
}

impl Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.handle.write_with_u8_array_and_options(bytes, &placed(self.at)).map_err(|_| io::Error::other(FULL))? as usize;

        self.at += written as u64;

        if written == 0 && !bytes.is_empty() { Err(io::Error::other(FULL)) } else { Ok(written) }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.handle.flush().map_err(refused)
    }
}

struct Sliced<F: FnMut(u64)> {
    file: File,
    reader: FileReaderSync,
    at: f64,
    size: f64,
    held: Vec<u8>,
    taken: usize,
    report: F,
}

impl<F: FnMut(u64)> Sliced<F> {
    fn new(file: File, report: F) -> Result<Self, String> {
        let reader = FileReaderSync::new().map_err(worker::describe)?;
        let size = file.size();

        Ok(Self { file, reader, at: 0.0, size, held: Vec::new(), taken: 0, report })
    }
}

impl<F: FnMut(u64)> Read for Sliced<F> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.taken == self.held.len() {
            if self.at >= self.size {
                return Ok(0);
            }

            let until = (self.at + SLICE).min(self.size);
            let slice = self.file.slice_with_f64_and_f64(self.at, until).map_err(refused)?;
            let buffer = self.reader.read_as_array_buffer(&slice).map_err(refused)?;

            self.held = Uint8Array::new(&buffer).to_vec();
            self.taken = 0;
            self.at = until;
            (self.report)(until as u64);
        }

        let rest = self.held.get(self.taken..).unwrap_or_default();
        let taken = rest.len().min(into.len());

        if let (Some(target), Some(source)) = (into.get_mut(..taken), rest.get(..taken)) {
            target.copy_from_slice(source);
        }

        self.taken += taken;

        Ok(taken)
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Record {
    metadata: ModMetadata,
    files: usize,
    bytes: u64,
    icon: Option<Arc<[u8]>>,
}

struct Kept {
    id: Box<str>,
    record: Record,
    memory: Option<Vec<u8>>,
    backed: bool,
    spare: Option<(Vec<u8>, Record)>,
}

struct Open {
    id: Box<str>,
    slab: Store,
    shelf: Shelf,
    moved: bool,
}

#[derive(Default)]
struct Shop {
    listed: Option<Vec<Kept>>,
    dir: Option<FileSystemDirectoryHandle>,
    open: Option<Open>,
    revision: u64,
    remounted: bool,
}

thread_local! {
    static SHOP: RefCell<Shop> = RefCell::default();
    static SERIAL: Cell<u64> = const { Cell::new(0) };
    static TOUCHED: RefCell<Vec<Box<str>>> = const { RefCell::new(Vec::new()) };
    static RESHAPED: Cell<bool> = const { Cell::new(false) };
    static VISITING: RefCell<Option<(Store, Shelf)>> = const { RefCell::new(None) };
}

pub(crate) async fn receive(call: u32) -> Result<Mounted, String> {
    let file: File = worker::attached(call).and_then(|held| held.dyn_into().ok()).ok_or("no file came with the merge")?;
    let size = file.size() as u64;

    dismiss();

    if let Some(room) = room().await.filter(|_| dir().is_some())
        && size > room
    {
        return Err(format!("Not enough browser storage, the mod is {} and {} is left", megabytes(size), megabytes(room)));
    }

    let mut slab = match dir() {
        Some(dir) => {
            drop_file(&dir, GUEST).await;

            Store::Disk(Disk(handle(&dir, GUEST, true).await?))
        }
        None => Store::Memory(Vec::new()),
    };
    let total = (size / KIB).max(1) as usize;
    let source = Sliced::new(file, move |read| worker::post(Answer { id: call, reply: Reply::Progress { done: (read / KIB) as usize, total, scanning: false } }))?;

    match store::unpack(source, &mut slab) {
        Ok(unpacked) => {
            let mount = unpacked.shelf.mount();
            let mounted = Mounted { names: mount.files.into_iter().map(|(name, _)| name).collect(), withheld: mount.withheld };

            VISITING.with(|held| *held.borrow_mut() = Some((slab, unpacked.shelf)));

            Ok(mounted)
        }
        Err(reason) => {
            slab.close();

            Err(reason)
        }
    }
}

pub(crate) fn visitor(name: &str) -> Option<Arc<[u8]>> {
    VISITING.with(|held| {
        let held = held.borrow();
        let (slab, shelf) = held.as_ref()?;
        let entry = shelf.mount().files.into_iter().find(|(listed, _)| **listed == *name).map(|(_, entry)| entry)?;

        shelf.read(slab, entry).inspect_err(|error| warn!("A file could not be read from the mod being merged: {error}")).ok().map(Arc::from)
    })
}

pub(crate) fn dismiss() {
    let Some((slab, _)) = VISITING.with(|held| held.borrow_mut().take()) else {
        return;
    };

    slab.close();

    if let Some(dir) = dir() {
        wasm_bindgen_futures::spawn_local(async move { drop_file(&dir, GUEST).await });
    }
}

fn unmounted(mount: &str) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, format!("{mount} is not the enabled mod"))
}

pub(crate) fn write(mount: &str, name: &str, bytes: &[u8]) -> io::Result<()> {
    let entry = SHOP.with(|shop| {
        let mut shop = shop.borrow_mut();
        let open = shop.open.as_mut().filter(|_| mount == MOD_KEY).ok_or_else(|| unmounted(mount))?;
        let path = open.shelf.place(name);

        if open.shelf.get(&path).is_none() {
            RESHAPED.set(true);
        }

        open.shelf.put(&mut open.slab, &path, bytes)?;
        open.shelf.sync(&mut open.slab)?;
        open.moved = true;

        open.shelf.get(&path).ok_or_else(|| io::Error::other("the file did not land in the mod"))
    })?;

    if let Some(engine) = worker::engine() {
        engine.loader.patch(name, Some(entry));
    }

    TOUCHED.with(|touched| touched.borrow_mut().push(Box::from(name)));

    Ok(())
}

pub(crate) fn erase(mount: &str, name: &str) -> io::Result<()> {
    SHOP.with(|shop| {
        let mut shop = shop.borrow_mut();
        let open = shop.open.as_mut().filter(|_| mount == MOD_KEY).ok_or_else(|| unmounted(mount))?;
        let path = open.shelf.place(name);

        open.shelf.remove(&mut open.slab, &path)?;
        open.shelf.sync(&mut open.slab)?;
        open.moved = true;

        Ok::<(), io::Error>(())
    })?;

    if let Some(engine) = worker::engine() {
        engine.loader.patch(name, None);
    }

    RESHAPED.set(true);
    TOUCHED.with(|touched| touched.borrow_mut().push(Box::from(name)));

    Ok(())
}

pub(crate) fn touched() -> Vec<Box<str>> {
    let mut names = TOUCHED.with(|touched| std::mem::take(&mut *touched.borrow_mut()));

    names.sort_unstable();
    names.dedup();
    names
}

pub(crate) fn reshaped() -> bool {
    RESHAPED.replace(false)
}

pub(crate) fn mounted() -> Option<Mounted> {
    SHOP.with(|shop| {
        shop.borrow().open.as_ref().map(|open| {
            let mount = open.shelf.mount();

            Mounted { names: mount.files.into_iter().map(|(name, _)| name).collect(), withheld: mount.withheld }
        })
    })
}

pub(crate) fn kept(path: &str) -> Option<Vec<u8>> {
    SHOP.with(|shop| {
        let shop = shop.borrow();
        let open = shop.open.as_ref()?;
        let entry = open.shelf.get(path)?;

        open.shelf.read(&open.slab, entry).ok()
    })
}

pub(crate) fn keep(path: &str, bytes: &[u8]) -> io::Result<()> {
    SHOP.with(|shop| {
        let mut shop = shop.borrow_mut();
        let open = shop.open.as_mut().ok_or_else(|| unmounted(MOD_KEY))?;

        open.shelf.put(&mut open.slab, path, bytes)?;
        open.shelf.sync(&mut open.slab)?;
        open.moved = true;

        Ok(())
    })
}

pub(crate) fn enabled() -> bool {
    SHOP.with(|shop| shop.borrow().open.is_some())
}

pub(crate) fn read(entry: Entry) -> Option<Arc<[u8]>> {
    SHOP.with(|shop| {
        let shop = shop.borrow();
        let open = shop.open.as_ref()?;

        open.shelf.read(&open.slab, entry).inspect_err(|error| warn!("A file could not be read from the enabled mod: {error}")).ok().map(Arc::from)
    })
}

pub(crate) async fn command(engine: &Rc<Engine>, call: u32, command: ModCommand) -> (Reply, Option<JsValue>) {
    list(engine).await;

    let outcome = match command {
        ModCommand::Held => Ok(None),
        ModCommand::Upload { name, .. } => upload(engine, call, name).await.map(|()| None),
        ModCommand::New { title } => create(engine, &title).await.map(|()| None),
        ModCommand::Enable(id) => enable(engine, &id).await.map(|()| None),
        ModCommand::Disable => {
            disable(engine).await;

            Ok(None)
        }
        ModCommand::Delete(id) => delete(engine, &id).await.map(|()| None),
        ModCommand::Describe { id, details } => describe(engine, &id, details).await.map(|()| None),
        ModCommand::Backup(id) => backup(&id).await.map(|()| None),
        ModCommand::Restore(id) => restore(engine, &id).await.map(|()| None),
        ModCommand::Export { id, title, level } => export(engine, call, &id, &title, level).await.map(Some),
    };

    match outcome {
        Ok(None) => (Reply::Mods(state(None)), None),
        Ok(Some((name, bundle))) => (Reply::Mods(state(Some(name))), Some(bundle)),
        Err(reason) => {
            warn!("A mod command failed: {reason}");

            (Reply::Failed(reason), None)
        }
    }
}

fn state(download: Option<String>) -> ModState {
    SHOP.with(|shop| {
        let mut shop = shop.borrow_mut();
        let fresh = std::mem::take(&mut shop.remounted);
        let enabled = shop.open.as_ref().map(|open| open.id.clone());
        let mount = shop.open.as_ref().filter(|_| fresh).map(|open| {
            let mount = open.shelf.mount();

            Mounted { names: mount.files.into_iter().map(|(name, _)| name).collect(), withheld: mount.withheld }
        });
        let mut held: Vec<ModInfo> = shop
            .listed
            .iter()
            .flatten()
            .map(|kept| ModInfo {
                id: kept.id.clone(),
                title: kept.record.metadata.title.clone(),
                author: kept.record.metadata.author.clone(),
                version: kept.record.metadata.version.clone(),
                package: kept.record.metadata.package.clone(),
                description: kept.record.metadata.description.clone(),
                files: kept.record.files,
                bytes: kept.record.bytes,
                backed: kept.backed,
                icon: kept.record.icon.clone(),
            })
            .collect();

        held.sort_by_cached_key(|info| (info.title.to_lowercase(), info.id.clone()));

        ModState { held, enabled, revision: shop.revision, mount, lasting: shop.dir.is_some(), download }
    })
}

async fn folder(engine: &Engine) -> Option<FileSystemDirectoryHandle> {
    let root = engine.root.as_ref()?;
    let options = FileSystemGetDirectoryOptions::new();

    options.set_create(true);

    JsFuture::from(root.get_directory_handle_with_options(FOLDER, &options))
        .await
        .inspect_err(|err| warn!("Browser storage gave no place for mods, they last until the page closes: {}", worker::describe(err.clone())))
        .ok()
        .and_then(|held| held.dyn_into().ok())
}

async fn list(engine: &Engine) {
    if SHOP.with(|shop| shop.borrow().listed.is_some()) {
        return;
    }

    let dir = folder(engine).await;
    let mut listed = Vec::new();

    if let Some(dir) = &dir {
        let found = worker::keys(dir).await.unwrap_or_else(|err| {
            warn!("The stored mods could not be listed: {}", worker::describe(err));

            Vec::new()
        });

        for key in &found {
            let Some(id) = key.strip_suffix(META) else {
                continue;
            };
            let record = worker::read_root(dir, key).await.and_then(|bytes| serde_json::from_slice::<Record>(&bytes).inspect_err(|error| warn!("A stored mod's details could not be read back: {error}")).ok());

            if let Some(record) = record {
                listed.push(Kept { id: Box::from(id), record, memory: None, backed: found.iter().any(|held| held.strip_suffix(BACKUP) == Some(id)), spare: None });
            }
        }

        for key in &found {
            let orphan = [SLAB, INDEX, BACKUP, BACKUP_META].iter().find_map(|suffix| key.strip_suffix(suffix)).is_some_and(|id| !listed.iter().any(|kept| *kept.id == *id));

            if orphan || key == EXPORT || key == GUEST {
                drop_file(dir, key).await;
            }
        }
    }

    info!(mods = listed.len(), lasting = dir.is_some(), "The stored mods were listed");
    SHOP.with(|shop| {
        let mut shop = shop.borrow_mut();

        shop.dir = dir;
        shop.listed = Some(listed);
    });
}

async fn drop_file(dir: &FileSystemDirectoryHandle, name: &str) {
    if JsFuture::from(dir.get_file_handle(name)).await.is_err() {
        return;
    }

    if let Err(err) = JsFuture::from(dir.remove_entry(name)).await {
        warn!("{name} could not be dropped from browser storage: {}", worker::describe(err));
    }
}

async fn handle(dir: &FileSystemDirectoryHandle, name: &str, create: bool) -> Result<FileSystemSyncAccessHandle, String> {
    let options = FileSystemGetFileOptions::new();

    options.set_create(create);

    let file: FileSystemFileHandle = JsFuture::from(dir.get_file_handle_with_options(name, &options)).await.map_err(worker::describe)?.dyn_into().map_err(|_| "browser storage did not answer with a file".to_owned())?;

    JsFuture::from(file.create_sync_access_handle())
        .await
        .map_err(|err| {
            let locked = err.dyn_ref::<js_sys::Error>().is_some_and(|error| error.name() == LOCKED);

            if locked { BUSY.to_owned() } else { worker::describe(err) }
        })?
        .dyn_into()
        .map_err(|_| "browser storage did not answer with a file".to_owned())
}

async fn room() -> Option<u64> {
    let storage = worker::scope()?.navigator().storage();
    let estimate = JsFuture::from(storage.estimate().ok()?).await.ok()?;
    let read = |name: &str| Reflect::get(&estimate, &JsValue::from_str(name)).ok().and_then(|value| value.as_f64());

    Some((read(QUOTA)? - read(USAGE)?).max(0.0) as u64)
}

fn fresh_id() -> Box<str> {
    let stamp = js_sys::Date::now() as u64;
    let next = SERIAL.with(|serial| {
        let next = serial.get().max(stamp) + 1;

        serial.set(next);
        next
    });

    Box::from(next.to_string())
}

fn dir() -> Option<FileSystemDirectoryHandle> {
    SHOP.with(|shop| shop.borrow().dir.clone())
}

fn cleaned(title: &str) -> String {
    title.replace(&BANNED[..], "").trim().to_owned()
}

fn taken(title: &str, except: Option<&str>) -> bool {
    SHOP.with(|shop| shop.borrow().listed.iter().flatten().any(|kept| Some(&*kept.id) != except && kept.record.metadata.title.eq_ignore_ascii_case(title)))
}

fn unique(wanted: &str, except: Option<&str>) -> String {
    if !wanted.is_empty() && !taken(wanted, except) {
        return wanted.to_owned();
    }

    let stem = if wanted.is_empty() { FRESH } else { wanted };

    (1u32..).map(|counter| format!("{stem}{counter}")).find(|attempt| !taken(attempt, except)).unwrap_or_else(|| stem.to_owned())
}

fn pictured(shelf: &Shelf, slab: &impl Slab) -> Option<Arc<[u8]>> {
    let entry = shelf.mount().files.into_iter().find(|(name, _)| **name == *ICON).map(|(_, entry)| entry)?;
    let opened = image::load_from_memory(&shelf.read(slab, entry).ok()?).ok()?;
    let cropped = gfx::autocrop(opened.to_rgba8());
    let longest = cropped.width().max(cropped.height());

    if longest == 0 {
        return None;
    }

    let scale = ICON_SIZE as f32 / longest as f32;
    let fitted = |side: u32| ((side as f32 * scale).round() as u32).max(1);
    let resized = imageops::resize(&cropped, fitted(cropped.width()), fitted(cropped.height()), imageops::FilterType::Lanczos3);
    let mut png = Vec::new();

    resized.write_to(&mut Cursor::new(&mut png), ImageFormat::Png).ok()?;

    Some(Arc::from(png))
}

async fn keep_record(id: &str, record: &Record) {
    let Some(dir) = dir() else {
        return;
    };

    match serde_json::to_vec(record) {
        Ok(bytes) => {
            if let Err(err) = worker::write_root(&dir, &format!("{id}{META}"), &bytes).await {
                warn!("A mod's details could not be stored: {}", worker::describe(err));
            }
        }
        Err(error) => warn!("A mod's details could not be encoded: {error}"),
    }
}

async fn keep_index(id: &str, checkpoint: &[u8]) {
    let Some(dir) = dir() else {
        return;
    };

    if let Err(err) = worker::write_root(&dir, &format!("{id}{INDEX}"), checkpoint).await {
        warn!("A mod's file index could not be stored, the next visit reads it from the files: {}", worker::describe(err));
    }
}

async fn shelve(id: Box<str>, mut slab: Store, mut shelf: Shelf, metadata: ModMetadata) -> Result<(), String> {
    let record = Record { metadata, files: shelf.count(), bytes: shelf.bytes(), icon: pictured(&shelf, &slab) };
    let checkpoint = shelf.checkpoint(&mut slab).map_err(|error| format!("the mod could not be stored: {error}"));
    let memory = slab.close();

    match checkpoint {
        Ok(checkpoint) => keep_index(&id, &checkpoint).await,
        Err(reason) => {
            scrap(&id).await;

            return Err(reason);
        }
    }

    keep_record(&id, &record).await;
    SHOP.with(|shop| shop.borrow_mut().listed.get_or_insert_default().push(Kept { id, record, memory, backed: false, spare: None }));

    Ok(())
}

async fn scrap(id: &str) {
    if let Some(dir) = dir() {
        for suffix in [SLAB, INDEX, META, BACKUP, BACKUP_META] {
            drop_file(&dir, &format!("{id}{suffix}")).await;
        }
    }
}

async fn blank(id: &str) -> Result<Store, String> {
    match dir() {
        Some(dir) => handle(&dir, &format!("{id}{SLAB}"), true).await.map(|held| Store::Disk(Disk(held))),
        None => Ok(Store::Memory(Vec::new())),
    }
}

fn megabytes(bytes: u64) -> String {
    format!("{} MB", bytes.div_ceil(MIB))
}

async fn upload(engine: &Rc<Engine>, call: u32, name: String) -> Result<(), String> {
    let file: File = worker::attached(call).and_then(|held| held.dyn_into().ok()).ok_or("no file came with the upload")?;
    let size = file.size() as u64;

    if let Some(room) = room().await.filter(|_| engine.root.is_some())
        && size > room
    {
        return Err(format!("Not enough browser storage, the mod is {} and {} is left", megabytes(size), megabytes(room)));
    }

    let id = fresh_id();
    let mut slab = blank(&id).await?;
    let total = (size / KIB).max(1) as usize;
    let source = Sliced::new(file, move |read| worker::post(Answer { id: call, reply: Reply::Progress { done: (read / KIB) as usize, total, scanning: false } }))?;
    let unpacked = match store::unpack(source, &mut slab) {
        Ok(unpacked) => unpacked,
        Err(reason) => {
            slab.close();
            scrap(&id).await;

            return Err(reason);
        }
    };
    let mut metadata = unpacked.metadata;
    let wanted = cleaned(&metadata.title);

    metadata.title = unique(&wanted, None);
    info!(name, title = metadata.title, files = unpacked.shelf.count(), bytes = unpacked.shelf.bytes(), "A mod was uploaded");

    shelve(id, slab, unpacked.shelf, metadata).await
}

async fn create(engine: &Rc<Engine>, title: &str) -> Result<(), String> {
    let wanted = cleaned(title);

    if wanted.is_empty() {
        return Err("Mod name cannot be empty".to_owned());
    }

    if engine.root.is_some() && room().await.is_some_and(|room| room < MIB) {
        return Err("Not enough browser storage for a new mod".to_owned());
    }

    let id = fresh_id();
    let mut slab = blank(&id).await?;
    let shelf = match Shelf::create(&mut slab) {
        Ok(shelf) => shelf,
        Err(error) => {
            slab.close();
            scrap(&id).await;

            return Err(format!("the mod's storage could not be started: {error}"));
        }
    };
    let metadata = ModMetadata { title: unique(&wanted, None), ..ModMetadata::default() };

    info!(title = metadata.title, "A new mod was created");

    shelve(id, slab, shelf, metadata).await
}

async fn stocked(id: &str) -> Result<(Store, Shelf), String> {
    let memory = SHOP.with(|shop| shop.borrow_mut().listed.iter_mut().flatten().find(|kept| *kept.id == *id).map(|kept| kept.memory.take())).ok_or(UNKNOWN)?;
    let (mut slab, checkpoint) = match (memory, dir()) {
        (Some(held), _) => (Store::Memory(held), None),
        (None, Some(dir)) => {
            let held = handle(&dir, &format!("{id}{SLAB}"), false).await?;

            (Store::Disk(Disk(held)), worker::read_root(&dir, &format!("{id}{INDEX}")).await)
        }
        (None, None) => return Err(UNKNOWN.to_owned()),
    };

    match Shelf::open(&mut slab, checkpoint.as_deref()) {
        Ok(shelf) => Ok((slab, shelf)),
        Err(reason) => {
            restock(id, slab);

            Err(reason)
        }
    }
}

fn restock(id: &str, slab: Store) {
    if let Some(held) = slab.close() {
        SHOP.with(|shop| {
            if let Some(kept) = shop.borrow_mut().listed.iter_mut().flatten().find(|kept| *kept.id == *id) {
                kept.memory = Some(held);
            }
        });
    }
}

async fn enable(engine: &Rc<Engine>, id: &str) -> Result<(), String> {
    if SHOP.with(|shop| shop.borrow().open.as_ref().is_some_and(|open| *open.id == *id)) {
        return Ok(());
    }

    disable(engine).await;

    let (slab, shelf) = stocked(id).await?;
    let mount = shelf.mount();
    let names: Vec<Box<str>> = mount.files.iter().map(|(name, _)| name.clone()).collect();

    for conflict in &mount.withheld {
        warn!(key = %conflict, "duplicate filename in mod, all copies excluded");
    }

    SHOP.with(|shop| {
        let mut shop = shop.borrow_mut();

        shop.open = Some(Open { id: Box::from(id), slab, shelf, moved: false });
        shop.revision += 1;
        shop.remounted = true;
    });
    engine.loader.relayer(Layer { files: mount.files.into_iter().collect(), withheld: mount.withheld.iter().cloned().collect() });
    engine.vault.vfs.destroy(Lazy { key: MOD_KEY, names: Vec::new(), withheld: Vec::new() });

    if let Err(err) = engine.vault.vfs.create(Lazy { key: MOD_KEY, names: names.clone(), withheld: mount.withheld.clone() }) {
        disable(engine).await;

        return Err(format!("the mod could not be mounted: {err}"));
    }

    info!(files = names.len(), withheld = mount.withheld.len(), "A mod was enabled");
    settle(engine, names, mount.withheld);

    Ok(())
}

async fn disable(engine: &Rc<Engine>) {
    let Some(mut open) = SHOP.with(|shop| {
        let mut shop = shop.borrow_mut();
        let open = shop.open.take();

        if open.is_some() {
            shop.revision += 1;
            shop.remounted = true;
        }

        open
    }) else {
        return;
    };
    let mount = open.shelf.mount();

    engine.loader.relayer(Layer::default());
    engine.vault.vfs.destroy(Lazy { key: MOD_KEY, names: Vec::new(), withheld: Vec::new() });
    settle(engine, mount.files.into_iter().map(|(name, _)| name).collect(), mount.withheld);

    if open.moved {
        match open.shelf.checkpoint(&mut open.slab) {
            Ok(checkpoint) => keep_index(&open.id, &checkpoint).await,
            Err(error) => warn!("A mod's file index could not be written: {error}"),
        }

        let icon = pictured(&open.shelf, &open.slab);
        let record = SHOP.with(|shop| {
            shop.borrow_mut().listed.iter_mut().flatten().find(|kept| kept.id == open.id).map(|kept| {
                kept.record.files = open.shelf.count();
                kept.record.bytes = open.shelf.bytes();
                kept.record.icon = icon;
                kept.record.clone()
            })
        });

        if let Some(record) = record {
            keep_record(&open.id, &record).await;
        }
    }

    restock(&open.id, open.slab);
    info!("The enabled mod was disabled");
}

async fn delete(engine: &Rc<Engine>, id: &str) -> Result<(), String> {
    if SHOP.with(|shop| shop.borrow().open.as_ref().is_some_and(|open| *open.id == *id)) {
        disable(engine).await;
    }

    SHOP.with(|shop| {
        if let Some(listed) = shop.borrow_mut().listed.as_mut() {
            listed.retain(|kept| *kept.id != *id);
        }
    });
    scrap(id).await;
    info!("A mod was deleted");

    Ok(())
}

async fn describe(_engine: &Rc<Engine>, id: &str, details: Details) -> Result<(), String> {
    let wanted = cleaned(&details.title);
    let title = (!wanted.is_empty()).then(|| unique(&wanted, Some(id)));
    let record = SHOP.with(|shop| {
        shop.borrow_mut().listed.iter_mut().flatten().find(|kept| *kept.id == *id).map(|kept| {
            let metadata = &mut kept.record.metadata;

            if let Some(title) = title {
                metadata.title = title;
            }

            metadata.author = details.author;
            metadata.version = details.version;
            metadata.package = details.package;
            metadata.description = details.description;
            kept.record.clone()
        })
    });
    let record = record.ok_or(UNKNOWN)?;

    keep_record(id, &record).await;

    Ok(())
}

fn recorded(id: &str) -> Option<Record> {
    SHOP.with(|shop| shop.borrow().listed.iter().flatten().find(|kept| *kept.id == *id).map(|kept| kept.record.clone()))
}

async fn backup(id: &str) -> Result<(), String> {
    let record = recorded(id).ok_or(UNKNOWN)?;
    let enabled = SHOP.with(|shop| shop.borrow().open.as_ref().is_some_and(|open| *open.id == *id));
    let spare = if enabled { None } else { Some(stocked(id).await?) };
    let mut target = match dir() {
        Some(dir) => handle(&dir, &format!("{id}{BACKUP}"), true).await.map(|held| Store::Disk(Disk(held))),
        None => Ok(Store::Memory(Vec::new())),
    };
    let copied = target.as_mut().map_err(|reason| reason.clone()).and_then(|target| {
        let compacted = match &spare {
            Some((slab, shelf)) => shelf.compact(slab, target),
            None => SHOP.with(|shop| {
                let shop = shop.borrow();

                shop.open.as_ref().map_or_else(|| Err(io::Error::other(UNKNOWN)), |open| open.shelf.compact(&open.slab, target))
            }),
        };

        compacted.map(|_| ()).map_err(|error| format!("The backup could not be written: {error}"))
    });

    if let Some((slab, _)) = spare {
        restock(id, slab);
    }

    let held = target.ok().and_then(Store::close);

    if let Err(reason) = copied {
        if let Some(dir) = dir() {
            drop_file(&dir, &format!("{id}{BACKUP}")).await;
        }

        return Err(reason);
    }

    if let (Some(dir), Ok(bytes)) = (dir(), serde_json::to_vec(&record))
        && let Err(err) = worker::write_root(&dir, &format!("{id}{BACKUP_META}"), &bytes).await
    {
        warn!("A backup's details could not be stored: {}", worker::describe(err));
    }

    SHOP.with(|shop| {
        if let Some(kept) = shop.borrow_mut().listed.iter_mut().flatten().find(|kept| *kept.id == *id) {
            kept.backed = true;
            kept.spare = held.map(|bytes| (bytes, record));
        }
    });
    info!("A mod was backed up");

    Ok(())
}

async fn restore(engine: &Rc<Engine>, id: &str) -> Result<(), String> {
    let enabled = SHOP.with(|shop| shop.borrow().open.as_ref().is_some_and(|open| *open.id == *id));

    if enabled {
        disable(engine).await;
    }

    let outcome = restored(id).await;

    if enabled {
        enable(engine, id).await?;
    }

    outcome
}

async fn restored(id: &str) -> Result<(), String> {
    let spare = SHOP.with(|shop| shop.borrow().listed.iter().flatten().find(|kept| *kept.id == *id).and_then(|kept| kept.spare.clone()));
    let (mut saved, kept_record) = match (spare, dir()) {
        (Some((bytes, record)), _) => (Store::Memory(bytes), Some(record)),
        (None, Some(dir)) => {
            let held = handle(&dir, &format!("{id}{BACKUP}"), false).await.map_err(|_| "This mod has no backup yet".to_owned())?;
            let record = worker::read_root(&dir, &format!("{id}{BACKUP_META}")).await.and_then(|bytes| serde_json::from_slice::<Record>(&bytes).ok());

            (Store::Disk(Disk(held)), record)
        }
        (None, None) => return Err("This mod has no backup yet".to_owned()),
    };
    let shelf = match Shelf::open(&mut saved, None) {
        Ok(shelf) => shelf,
        Err(reason) => {
            saved.close();

            return Err(reason);
        }
    };
    let taken = SHOP.with(|shop| shop.borrow_mut().listed.iter_mut().flatten().find(|kept| *kept.id == *id).map(|kept| kept.memory.take()));
    let mut slab = match (taken.flatten(), dir()) {
        (Some(_), _) | (None, None) => Ok(Store::Memory(Vec::new())),
        (None, Some(dir)) => handle(&dir, &format!("{id}{SLAB}"), true).await.map(|held| Store::Disk(Disk(held))),
    };
    let brought = slab.as_mut().map_err(|reason| reason.clone()).and_then(|slab| {
        let mut fresh = shelf.compact(&saved, slab).map_err(|error| format!("The backup could not be brought back: {error}"))?;
        let checkpoint = fresh.checkpoint(slab).map_err(|error| format!("The backup could not be brought back: {error}"))?;

        Ok((checkpoint, fresh.count(), fresh.bytes(), pictured(&fresh, slab)))
    });

    saved.close();

    let memory = slab.ok().and_then(Store::close);
    let (checkpoint, files, bytes, icon) = brought?;

    keep_index(id, &checkpoint).await;

    let record = SHOP.with(|shop| {
        shop.borrow_mut().listed.iter_mut().flatten().find(|kept| *kept.id == *id).map(|kept| {
            if let Some(saved) = kept_record {
                kept.record.metadata = saved.metadata;
            }

            kept.record.files = files;
            kept.record.bytes = bytes;
            kept.record.icon = icon;
            kept.memory = memory;
            kept.record.clone()
        })
    });

    if let Some(record) = record {
        keep_record(id, &record).await;
    }

    info!("A mod was restored from its backup");

    Ok(())
}

fn bundle_name(title: &str) -> String {
    let stem = cleaned(title);

    format!("{}{BUNDLE}", if stem.is_empty() { FRESH } else { &stem })
}

async fn export(_engine: &Rc<Engine>, call: u32, id: &str, title: &str, level: i32) -> Result<(String, JsValue), String> {
    let metadata = SHOP.with(|shop| shop.borrow().listed.iter().flatten().find(|kept| *kept.id == *id).map(|kept| kept.record.metadata.clone())).ok_or(UNKNOWN)?;
    let name = bundle_name(if cleaned(title).is_empty() { &metadata.title } else { title });
    let report = move |done: usize, total: usize| worker::post(Answer { id: call, reply: Reply::Progress { done, total, scanning: false } });
    let enabled = SHOP.with(|shop| shop.borrow().open.as_ref().is_some_and(|open| *open.id == *id));
    let spare = if enabled { None } else { Some(stocked(id).await?) };
    let packing = |sink: &mut dyn Write| match &spare {
        Some((slab, shelf)) => store::pack(shelf, slab, &metadata, sink, level, report),
        None => SHOP.with(|shop| {
            let shop = shop.borrow();
            let open = shop.open.as_ref().ok_or(UNKNOWN)?;

            store::pack(&open.shelf, &open.slab, &metadata, sink, level, report)
        }),
    };
    let bundle = match dir() {
        Some(dir) => {
            drop_file(&dir, EXPORT).await;

            let held = handle(&dir, EXPORT, true).await;
            let packed = held.and_then(|held| {
                let mut sink = BufWriter::with_capacity(SINK, Sink { handle: held.clone(), at: 0 });
                let packed = packing(&mut sink).and_then(|()| sink.flush().map_err(|error| format!("Archive finalization failed: {error}")));

                drop(sink);
                held.close();
                packed
            });

            match packed {
                Ok(()) => saved(&dir).await,
                Err(reason) => {
                    drop_file(&dir, EXPORT).await;

                    Err(reason)
                }
            }
        }
        None => {
            let mut held = Vec::new();

            packing(&mut held).and_then(|()| Blob::new_with_u8_array_sequence(&Array::of1(&Uint8Array::from(&held[..]))).map(JsValue::from).map_err(worker::describe))
        }
    };

    if let Some((slab, _)) = spare {
        restock(id, slab);
    }

    info!(name, "A mod was exported");

    bundle.map(|bundle| (name, bundle))
}

async fn saved(dir: &FileSystemDirectoryHandle) -> Result<JsValue, String> {
    let file: FileSystemFileHandle = JsFuture::from(dir.get_file_handle(EXPORT)).await.map_err(worker::describe)?.dyn_into().map_err(|_| "browser storage did not answer with a file".to_owned())?;

    JsFuture::from(file.get_file()).await.map_err(worker::describe)
}

fn settle(engine: &Rc<Engine>, names: Vec<Box<str>>, withheld: Vec<Box<str>>) {
    let mut touched = names;

    touched.extend(withheld);
    engine.vault.purge(&touched);
    worker::forget_scans(Evicted { cats: true, enemies: true, stages: true, other: true });
    worker::forget_sheets();
    crate::editing::shut();
    crate::arena::remount();
    RESHAPED.set(false);
    TOUCHED.with(|touched| touched.borrow_mut().clear());
}
