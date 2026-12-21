use std::cell::Cell;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, SystemTime};

use chrono::{DateTime, Local};
use rayon::prelude::*;
use tracing::{debug, error, info, warn};

use crate::common::job::Ticker;
use crate::common::{architecture, dirs, solid};
use crate::domains::mods;

pub const EXTENSION: &str = "bcb";

const FOLDER: &str = "backups";
const PART: &str = "part";
const RESTORING: &str = ".restoring";
const RETIRED: &str = ".retired";
const LEGACY: &str = ".backup";
const LEGACY_STAGING: &str = ".backup.part";
const GAME_KEPT: [&str; 2] = [RESTORING, RETIRED];
const MOD_KEPT: [&str; 5] = [RESTORING, RETIRED, LEGACY, LEGACY_STAGING, mods::CACHE];
const DATE_FORMAT: &str = "%Y-%m-%d %H:%M";
const LEVEL: i32 = 9;
const BATCH_BYTES: u64 = 32 << 20;
const BATCH_FILES: usize = 256;
const STREAMED: u64 = 4 << 20;
const STREAM_BUFFER: usize = 1 << 20;
const WRITERS: usize = 8;
const QUEUE: usize = 32;
const UNPACK_SHARE: f32 = 0.9;
const TRIES: u32 = 8;
const PAUSE: Duration = Duration::from_millis(50);
const PAUSE_CEILING: Duration = Duration::from_secs(1);
const STALE: Duration = Duration::from_secs(60 * 60);

static NEXT_PART: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug, Clone)]
pub struct Backup {
    pub name: String,
    pub saved: Option<SystemTime>,
    pub size: u64,
}

struct Item {
    name: String,
    path: PathBuf,
    size: u64,
}

type Placed = (PathBuf, Vec<u8>);

pub fn folder() -> Option<PathBuf> {
    let path = dirs::data()?.join(FOLDER);

    if let Err(err) = fs::create_dir_all(&path) {
        error!(path = %path.display(), "Failed to create the backups folder: {}", err);
        return None;
    }

    Some(path)
}

pub fn is_game(name: &str) -> bool {
    name.eq_ignore_ascii_case(architecture::GAME)
}

pub fn stamp(saved: SystemTime) -> String {
    DateTime::<Local>::from(saved).format(DATE_FORMAT).to_string()
}

pub fn list() -> Vec<Backup> {
    folder().map_or_else(Vec::new, |folder| listed(&folder))
}

pub fn held(name: &str) -> bool {
    folder().is_some_and(|folder| archive(&folder, name).is_file())
}

pub fn create(name: &str, emit: impl Fn(f32)) -> Result<usize, String> {
    let name = checked(name)?;
    let folder = folder().ok_or_else(unavailable)?;
    let root = source(name);

    if !root.is_dir() {
        error!(name, "Asked to back up something that is not on disk");
        return Err(format!("There is no \"{name}\" to back up"));
    }

    let packed = pack(&root, kept(name), &folder, name, &emit).inspect_err(|reason| error!(name, "Failed to back up: {}", reason))?;

    info!(name, files = packed, "Backed up");

    Ok(packed)
}

pub fn restore(name: &str, emit: impl Fn(f32) + Sync) -> Result<(), String> {
    let name = checked(name)?;
    let folder = folder().ok_or_else(unavailable)?;
    let held = archive(&folder, name);

    if !held.is_file() {
        error!(name, "Asked to restore a backup that does not exist");
        return Err(format!("There is no backup of \"{name}\""));
    }

    unpack(&held, &source(name), kept(name), &emit).inspect_err(|reason| error!(name, "Failed to restore the backup: {}", reason))?;

    info!(name, "Restored the backup");

    Ok(())
}

pub fn delete(name: &str) -> Result<(), String> {
    let name = checked(name)?;
    let folder = folder().ok_or_else(unavailable)?;
    let held = archive(&folder, name);

    match patiently(|| fs::remove_file(&held)) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => {
            error!(name, "Failed to delete the backup: {}", err);
            Err(format!("The backup could not be deleted: {err}"))
        }
        _ => {
            info!(name, "Deleted the backup");
            Ok(())
        }
    }
}

pub fn tidy() {
    let Some(folder) = folder() else {
        return;
    };

    let Ok(entries) = fs::read_dir(&folder) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();

        if path.extension() != Some(OsStr::new(PART)) {
            continue;
        }

        let stale = entry.metadata().and_then(|meta| meta.modified()).ok().and_then(|at| at.elapsed().ok()).is_some_and(|age| age >= STALE);

        if !stale {
            continue;
        }

        match fs::remove_file(&path) {
            Ok(()) => info!(path = %path.display(), "Removed a backup that was never finished"),
            Err(err) => warn!(path = %path.display(), "A backup that was never finished could not be removed: {}", err),
        }
    }
}

pub fn migrate() {
    let Ok(entries) = fs::read_dir(architecture::MODS) else {
        return;
    };

    for entry in entries.flatten() {
        let root = entry.path();
        let legacy = root.join(LEGACY);
        let unfinished = root.join(LEGACY_STAGING);

        if let Err(err) = clear(&unfinished) {
            warn!(path = %unfinished.display(), "An unfinished old backup could not be removed: {}", err);
        }

        if !legacy.is_dir() {
            continue;
        }

        let Some(name) = entry.file_name().to_str().map(str::to_owned).filter(|name| plain(name)) else {
            continue;
        };

        let Some(folder) = folder() else {
            return;
        };

        if archive(&folder, &name).is_file() {
            info!(name, "The mod already has a backup, dropping its old .backup folder");
        } else if architecture::has_content(&legacy) {
            match pack(&legacy, &[], &folder, &name, &|_| {}) {
                Ok(files) => info!(name, files, "Moved the old .backup folder of a mod into its backup"),
                Err(reason) => {
                    error!(name, "Failed to move the old .backup folder of a mod into a backup, leaving it in place: {}", reason);
                    continue;
                }
            }
        }

        if let Err(err) = clear(&legacy) {
            warn!(name, "The old .backup folder could not be removed: {}", err);
        }
    }
}

fn unavailable() -> String {
    "The backups folder is unavailable".to_owned()
}

fn plain(name: &str) -> bool {
    let single = matches!(Path::new(name).components().collect::<Vec<_>>().as_slice(), [Component::Normal(part)] if *part == OsStr::new(name));

    single && !name.starts_with('.') && (is_game(name) || !mods::reserved(name))
}

fn checked(name: &str) -> Result<&str, String> {
    if is_game(name) {
        return Ok(architecture::GAME);
    }

    if !plain(name) {
        error!(name, "A backup was asked for under a name no mod can have");
        return Err(format!("\"{name}\" is not a name a backup can have"));
    }

    Ok(name)
}

fn source(name: &str) -> PathBuf {
    if is_game(name) { PathBuf::from(architecture::GAME) } else { Path::new(architecture::MODS).join(name) }
}

fn kept(name: &str) -> &'static [&'static str] {
    if is_game(name) { &GAME_KEPT } else { &MOD_KEPT }
}

fn archive(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("{name}.{EXTENSION}"))
}

fn listed(folder: &Path) -> Vec<Backup> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(err) => {
            warn!(path = %folder.display(), "The backups folder could not be listed: {}", err);
            return Vec::new();
        }
    };

    let mut found: Vec<Backup> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();

            if path.extension() != Some(OsStr::new(EXTENSION)) {
                return None;
            }

            let name = path.file_stem()?.to_str().filter(|name| plain(name))?.to_owned();
            let meta = entry.metadata().ok().filter(fs::Metadata::is_file)?;

            Some(Backup { name, saved: meta.modified().ok(), size: meta.len() })
        })
        .collect();

    found.sort_by_cached_key(|held| (!is_game(&held.name), held.name.to_lowercase()));
    found
}

fn pack(root: &Path, kept: &[&str], folder: &Path, name: &str, emit: &impl Fn(f32)) -> Result<usize, String> {
    let mut items = Vec::new();

    gather(root, "", kept, &mut items).map_err(|err| format!("{} could not be read: {err}", root.display()))?;

    if items.is_empty() {
        return Err(format!("There is nothing in \"{name}\" to back up"));
    }

    items.sort_by(|left, right| left.name.cmp(&right.name));

    let part = folder.join(format!(".{name}.{}-{}.{PART}", std::process::id(), NEXT_PART.fetch_add(1, Ordering::Relaxed)));
    let packed = write_archive(&items, &part, emit)
        .and_then(|()| patiently(|| fs::rename(&part, archive(folder, name))).map_err(|err| format!("The backup could not be put in place: {err}")));

    if packed.is_err()
        && let Err(err) = patiently(|| fs::remove_file(&part))
        && err.kind() != io::ErrorKind::NotFound
    {
        warn!(path = %part.display(), "An unfinished backup could not be removed: {}", err);
    }

    packed.map(|()| items.len())
}

fn gather(dir: &Path, prefix: &str, kept: &[&str], items: &mut Vec<Item>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();

        let Some(file) = entry.file_name().to_str().map(str::to_owned) else {
            warn!(path = %path.display(), "A file whose name is not text was left out of the backup");
            continue;
        };

        if prefix.is_empty() && kept.contains(&file.as_str()) {
            continue;
        }

        let meta = match fs::metadata(&path) {
            Ok(meta) => meta,
            Err(err) if entry.file_type().is_ok_and(|kind| kind.is_symlink()) => {
                warn!(path = %path.display(), "A broken link was left out of the backup: {}", err);
                continue;
            }
            Err(err) => return Err(err),
        };

        let named = if prefix.is_empty() { file } else { format!("{prefix}/{file}") };

        if meta.is_dir() {
            gather(&path, &named, kept, items)?;
        } else {
            items.push(Item { name: named, path, size: meta.len() });
        }
    }

    Ok(())
}

fn batches(items: &[Item]) -> Vec<&[Item]> {
    let mut batches = Vec::new();
    let mut start = 0;
    let mut bytes = 0;

    for (at, item) in items.iter().enumerate() {
        if item.size >= STREAMED {
            batches.extend(items.get(start..at).filter(|batch| !batch.is_empty()));
            batches.extend(items.get(at..=at));
            start = at + 1;
            bytes = 0;
            continue;
        }

        bytes += item.size;

        if bytes >= BATCH_BYTES || at + 1 - start >= BATCH_FILES {
            batches.extend(items.get(start..=at));
            start = at + 1;
            bytes = 0;
        }
    }

    batches.extend(items.get(start..).filter(|batch| !batch.is_empty()));
    batches
}

fn write_archive(items: &[Item], out: &Path, emit: &impl Fn(f32)) -> Result<(), String> {
    let mut writer = solid::Writer::create(out, LEVEL).map_err(|err| format!("The backup file could not be created: {err}"))?;
    let total = items.iter().map(|item| item.size).sum::<u64>().max(1);
    let done = Cell::new(0u64);
    let ticker = Ticker::default();
    let report = |bytes: u64| {
        done.set(done.get() + bytes);

        if ticker.ready(done.get() as usize, total as usize) {
            emit(done.get() as f32 / total as f32);
        }
    };

    for batch in batches(items) {
        if let [item] = batch
            && item.size >= STREAMED
        {
            let file = File::open(&item.path).map_err(|err| format!("{} could not be read: {err}", item.name))?;
            let size = file.metadata().map_err(|err| format!("{} could not be read: {err}", item.name))?.len();
            let exact = Exact { inner: BufReader::with_capacity(STREAM_BUFFER, file), left: size, report: &report };

            writer.add_stream(&item.name, size, exact).map_err(|err| format!("{} could not be added: {err}", item.name))?;
            continue;
        }

        let read: Vec<io::Result<Vec<u8>>> = batch.par_iter().map(|item| fs::read(&item.path)).collect();

        for (item, bytes) in batch.iter().zip(read) {
            let bytes = bytes.map_err(|err| format!("{} could not be read: {err}", item.name))?;

            writer.add_stream(&item.name, bytes.len() as u64, bytes.as_slice()).map_err(|err| format!("{} could not be added: {err}", item.name))?;
            report(bytes.len() as u64);
        }
    }

    writer.finish().map_err(|err| format!("The backup file could not be finished: {err}"))
}

struct Exact<'a, R> {
    inner: R,
    left: u64,
    report: &'a dyn Fn(u64),
}

impl<R: Read> Read for Exact<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.left == 0 {
            return Ok(0);
        }

        let room = buffer.len().min(usize::try_from(self.left).unwrap_or(usize::MAX));
        let read = self.inner.read(buffer.get_mut(..room).unwrap_or_default())?;

        if read == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the file got shorter while it was being backed up"));
        }

        self.left -= read as u64;
        (self.report)(read as u64);

        Ok(read)
    }
}

struct Tally<'a, R> {
    inner: R,
    read: &'a Cell<u64>,
}

impl<R: Read> Read for Tally<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buffer)?;

        self.read.set(self.read.get() + read as u64);

        Ok(read)
    }
}

fn unpack(held: &Path, root: &Path, kept: &[&str], emit: &(impl Fn(f32) + Sync)) -> Result<(), String> {
    fs::create_dir_all(root).map_err(|err| format!("{} could not be created: {err}", root.display()))?;

    let staging = root.join(RESTORING);
    let retired = root.join(RETIRED);

    for leftover in [&staging, &retired] {
        clear(leftover).map_err(|err| format!("{} could not be cleared: {err}", leftover.display()))?;
    }

    let placed = extract(held, &staging, kept, emit).and_then(|()| swap(root, &staging, &retired, kept));

    if let Err(reason) = placed {
        if let Err(err) = clear(&staging) {
            warn!(path = %staging.display(), "The unpacked backup could not be removed: {}", err);
        }

        if let Err(err) = fs::remove_dir(&retired)
            && err.kind() != io::ErrorKind::NotFound
        {
            debug!(path = %retired.display(), "The emptied holding folder could not be removed: {}", err);
        }

        return Err(reason);
    }

    emit(UNPACK_SHARE);
    sweep(&[&staging, &retired], &|share| emit(UNPACK_SHARE + share * (1.0 - UNPACK_SHARE)));

    Ok(())
}

fn extract(held: &Path, staging: &Path, kept: &[&str], emit: &impl Fn(f32)) -> Result<(), String> {
    let file = File::open(held).map_err(|err| format!("The backup could not be opened: {err}"))?;
    let total = file.metadata().map_or(0, |meta| meta.len()).max(1);
    let read = Cell::new(0u64);
    let decoder = zstd::Decoder::new(Tally { inner: file, read: &read }).map_err(|err| format!("The backup could not be opened: {err}"))?;
    let mut tar = tar::Archive::new(decoder);
    let ticker = Ticker::default();
    let report = || {
        if ticker.ready(read.get() as usize, total as usize) {
            emit(UNPACK_SHARE * read.get() as f32 / total as f32);
        }
    };

    fs::create_dir_all(staging).map_err(|err| format!("{} could not be created: {err}", staging.display()))?;

    let failure: Mutex<Option<String>> = Mutex::new(None);
    let failed = AtomicBool::new(false);
    let fail = |reason: String| {
        failed.store(true, Ordering::Relaxed);
        failure.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert(reason);
    };
    let (sender, receiver) = mpsc::sync_channel::<Placed>(QUEUE);
    let receiver = Mutex::new(receiver);
    let workers = thread::available_parallelism().map_or(1, |count| count.get()).clamp(1, WRITERS);

    thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let next = receiver.lock().unwrap_or_else(PoisonError::into_inner).recv();

                    let Ok((path, bytes)) = next else {
                        return;
                    };

                    if failed.load(Ordering::Relaxed) {
                        continue;
                    }

                    if let Err(err) = place(&path, &bytes) {
                        fail(format!("{} could not be written: {err}", path.display()));
                    }
                }
            });
        }

        let fed = feed(&mut tar, staging, kept, &sender, &failed, &report);

        drop(sender);

        if let Err(reason) = fed {
            fail(reason);
        }
    });

    failure.into_inner().unwrap_or_else(PoisonError::into_inner).map_or(Ok(()), Err)
}

fn feed(tar: &mut tar::Archive<impl Read>, staging: &Path, kept: &[&str], sender: &SyncSender<Placed>, failed: &AtomicBool, report: &dyn Fn()) -> Result<(), String> {
    for entry in tar.entries().map_err(|err| format!("The backup could not be read: {err}"))? {
        if failed.load(Ordering::Relaxed) {
            return Ok(());
        }

        let mut entry = entry.map_err(|err| format!("The backup is damaged: {err}"))?;

        report();

        if !entry.header().entry_type().is_file() {
            continue;
        }

        let named = entry.path().map_err(|err| format!("The backup is damaged: {err}"))?.into_owned();

        let Some(relative) = relative(&named, kept) else {
            warn!(path = %named.display(), "A file the backup cannot place was left out");
            continue;
        };

        let path = staging.join(relative);
        let size = entry.size();

        if size >= STREAMED {
            stream(&mut entry, &path).map_err(|err| format!("{} could not be written: {err}", named.display()))?;
            continue;
        }

        let mut bytes = Vec::with_capacity(usize::try_from(size).unwrap_or(0));

        entry.read_to_end(&mut bytes).map_err(|err| format!("The backup is damaged: {err}"))?;

        if sender.send((path, bytes)).is_err() {
            return Ok(());
        }
    }

    Ok(())
}

fn relative(named: &Path, kept: &[&str]) -> Option<PathBuf> {
    let parts: Option<Vec<&OsStr>> = named
        .components()
        .map(|part| match part {
            Component::Normal(part) => Some(part),
            _ => None,
        })
        .collect();
    let parts = parts?;
    let top = parts.first()?.to_str()?;

    (!kept.contains(&top)).then(|| parts.iter().collect())
}

fn place(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    patiently(|| fs::write(path, bytes))
}

fn stream(entry: &mut impl Read, path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let mut out = BufWriter::with_capacity(STREAM_BUFFER, File::create(path)?);

    io::copy(entry, &mut out)?;
    out.flush()
}

fn children(dir: &Path, kept: &[&str]) -> io::Result<Vec<OsString>> {
    let mut names = Vec::new();

    for entry in fs::read_dir(dir)? {
        let name = entry?.file_name();

        if !name.to_str().is_some_and(|name| kept.contains(&name)) {
            names.push(name);
        }
    }

    Ok(names)
}

fn swap(root: &Path, staging: &Path, retired: &Path, kept: &[&str]) -> Result<(), String> {
    let old = children(root, kept).map_err(|err| format!("{} could not be listed: {err}", root.display()))?;
    let fresh = children(staging, &[]).map_err(|err| format!("The unpacked backup could not be listed: {err}"))?;

    fs::create_dir_all(retired).map_err(|err| format!("{} could not be created: {err}", retired.display()))?;

    let moved = relocate(root, retired, &old).map_err(|(moved, reason)| {
        relocate_back(retired, root, moved);
        format!("The old files could not be moved out of the way: {reason}")
    })?;

    relocate(staging, root, &fresh).map(|_| ()).map_err(|(placed, reason)| {
        relocate_back(root, staging, placed);
        relocate_back(retired, root, moved);
        format!("The backup could not be moved into place: {reason}")
    })
}

fn relocate<'a>(from: &Path, into: &Path, names: &'a [OsString]) -> Result<&'a [OsString], (&'a [OsString], io::Error)> {
    for (at, name) in names.iter().enumerate() {
        if let Err(err) = patiently(|| fs::rename(from.join(name), into.join(name))) {
            return Err((names.get(..at).unwrap_or_default(), err));
        }
    }

    Ok(names)
}

fn relocate_back(from: &Path, into: &Path, names: &[OsString]) {
    for name in names {
        if let Err(err) = patiently(|| fs::rename(from.join(name), into.join(name))) {
            error!(name = %name.to_string_lossy(), from = %from.display(), "A file could not be put back after a failed restore: {}", err);
        }
    }
}

fn tree(dir: &Path, files: &mut Vec<PathBuf>, folders: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();

        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            folders.push(path.clone());
            tree(&path, files, folders);
        } else {
            files.push(path);
        }
    }
}

fn sweep(roots: &[&Path], emit: &(impl Fn(f32) + Sync)) {
    let mut files = Vec::new();
    let mut folders = Vec::new();

    for root in roots {
        tree(root, &mut files, &mut folders);
    }

    let total = files.len().max(1);
    let gone = AtomicUsize::new(0);
    let ticker = Ticker::default();

    files.par_iter().for_each(|path| {
        if let Err(err) = patiently(|| fs::remove_file(path))
            && err.kind() != io::ErrorKind::NotFound
        {
            debug!(path = %path.display(), "A file could not be removed one by one, leaving it to the folder sweep: {}", err);
        }

        let done = gone.fetch_add(1, Ordering::Relaxed) + 1;

        if ticker.ready(done, total) {
            emit(done as f32 / total as f32);
        }
    });

    for folder in folders.iter().rev() {
        if let Err(err) = fs::remove_dir(folder) {
            debug!(path = %folder.display(), "A folder could not be removed one by one, leaving it to the folder sweep: {}", err);
        }
    }

    for root in roots {
        if let Err(err) = clear(root) {
            warn!(path = %root.display(), "Could not clear out a holding folder, the next restore tries again: {}", err);
        }
    }
}

fn clear(path: &Path) -> io::Result<()> {
    match patiently(|| fs::remove_dir_all(path)) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

fn patiently<T>(mut step: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut pause = PAUSE;
    let mut tries = 1;

    loop {
        match step() {
            Err(err) if tries < TRIES && transient(&err) => {
                debug!(tries, "A file was busy, trying again: {}", err);
                thread::sleep(pause);
                pause = (pause * 2).min(PAUSE_CEILING);
                tries += 1;
            }
            outcome => return outcome,
        }
    }
}

fn transient(err: &io::Error) -> bool {
    let busy = matches!(err.kind(), io::ErrorKind::PermissionDenied | io::ErrorKind::ResourceBusy | io::ErrorKind::DirectoryNotEmpty);

    cfg!(windows) && (busy || matches!(err.raw_os_error(), Some(5 | 32 | 33 | 145)))
}

#[cfg(test)]
mod tests {
    use std::env;

    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let root = env::temp_dir().join(format!("hagane-bcb-{name}-{}", std::process::id()));

            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).expect("scratch root");

            Self(root)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn seed(root: &Path, files: &[(&str, &str)]) {
        for (name, body) in files {
            let path = root.join(name);

            fs::create_dir_all(path.parent().expect("parent")).expect("folders");
            fs::write(path, body).expect("file");
        }
    }

    // Whatever happened to the mod since, a restore puts back exactly what was saved. The export
    // cache never goes into a backup and is never thrown away, and the backup itself stays.
    #[test]
    fn a_restore_brings_back_exactly_what_was_saved() {
        let scratch = Scratch::new("round-trip");
        let root = scratch.0.join("mod");
        let folder = scratch.0.join("backups");

        fs::create_dir_all(&folder).expect("backups");
        seed(&root, &[(".meta", "{}"), ("unitbuy.csv", "saved"), ("deep/er/a.png", "art"), (".cache/pack", "big")]);

        assert_eq!(pack(&root, &MOD_KEPT, &folder, "Neko", &|_| {}).expect("packed"), 3);

        fs::write(root.join("unitbuy.csv"), "ruined").expect("edit");
        fs::write(root.join("stray.csv"), "new").expect("stray");
        fs::remove_dir_all(root.join("deep")).expect("lost folder");

        unpack(&archive(&folder, "Neko"), &root, &MOD_KEPT, &|_| {}).expect("restored");

        assert_eq!(fs::read_to_string(root.join("unitbuy.csv")).expect("table"), "saved");
        assert_eq!(fs::read_to_string(root.join("deep/er/a.png")).expect("art"), "art");
        assert_eq!(fs::read_to_string(root.join(".meta")).expect("meta"), "{}");
        assert_eq!(fs::read_to_string(root.join(".cache/pack")).expect("pack"), "big");
        assert!(!root.join("stray.csv").exists());
        assert!(!root.join(RESTORING).exists() && !root.join(RETIRED).exists());
        assert!(archive(&folder, "Neko").is_file());

        let gone = scratch.0.join("gone");

        unpack(&archive(&folder, "Neko"), &gone, &MOD_KEPT, &|_| {}).expect("recreated");
        assert_eq!(fs::read_to_string(gone.join("unitbuy.csv")).expect("table"), "saved");
    }

    // Restoring is lossy, so a backup that can't be read all the way through must not touch
    // anything that's already there.
    #[test]
    fn a_damaged_backup_leaves_the_original_alone() {
        let scratch = Scratch::new("damaged");
        let root = scratch.0.join("mod");
        let folder = scratch.0.join("backups");

        fs::create_dir_all(&folder).expect("backups");
        seed(&root, &[("unitbuy.csv", "saved"), ("deep/a.png", "art")]);
        pack(&root, &MOD_KEPT, &folder, "Neko", &|_| {}).expect("packed");

        let held = archive(&folder, "Neko");
        let bytes = fs::read(&held).expect("archive");

        fs::write(&held, bytes.get(..bytes.len() / 2).expect("half")).expect("truncated");
        fs::write(root.join("unitbuy.csv"), "current").expect("edit");

        assert!(unpack(&held, &root, &MOD_KEPT, &|_| {}).is_err());
        assert_eq!(fs::read_to_string(root.join("unitbuy.csv")).expect("table"), "current");
        assert_eq!(fs::read_to_string(root.join("deep/a.png")).expect("art"), "art");
        assert!(!root.join(RESTORING).exists() && !root.join(RETIRED).exists());
    }
}
