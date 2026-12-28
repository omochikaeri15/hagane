use std::collections::BTreeMap;
use std::io::{self, Cursor, Read, Write};

use serde::{Deserialize, Serialize};
use structured_zstd::decoding::StreamingDecoder;
use structured_zstd::encoding::{CompressionLevel, StreamingEncoder};
use tracing::warn;

use crate::common::files::junk;

use super::{METADATA, ModMetadata, kept_placement};

pub const LEVEL_MIN: i32 = 1;
pub const LEVEL_MAX: i32 = 19;
pub const LEVEL_DEFAULT: i32 = 19;

const ZSTD_MAGIC: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];
const HEAD: [u8; 8] = *b"HGMS\x01\0\0\0";
const FILE: u8 = 1;
const GONE: u8 = 2;
const LEAD: usize = 13;
const PATH_LIMIT: usize = 4096;
const META_LIMIT: u64 = 1 << 20;
const STAGE: usize = 4 << 20;
const COPY: usize = 1 << 20;
const FILE_MODE: u32 = 0o644;
const HOME: &str = "assets";
const SEPARATOR: char = '/';

pub trait Slab {
    fn size(&self) -> io::Result<u64>;
    fn read(&self, at: u64, into: &mut [u8]) -> io::Result<()>;
    fn write(&mut self, at: u64, bytes: &[u8]) -> io::Result<()>;
    fn truncate(&mut self, len: u64) -> io::Result<()>;
    fn flush(&mut self) -> io::Result<()>;
}

fn span(at: u64, len: usize) -> io::Result<(usize, usize)> {
    let from = usize::try_from(at).map_err(io::Error::other)?;
    let to = from.checked_add(len).ok_or_else(|| io::Error::other("the span runs past the address space"))?;

    Ok((from, to))
}

impl Slab for Vec<u8> {
    fn size(&self) -> io::Result<u64> {
        Ok(self.len() as u64)
    }

    fn read(&self, at: u64, into: &mut [u8]) -> io::Result<()> {
        let (from, to) = span(at, into.len())?;
        let held = self.get(from..to).ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;

        into.copy_from_slice(held);

        Ok(())
    }

    fn write(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        let (from, to) = span(at, bytes.len())?;

        if self.len() < to {
            self.resize(to, 0);
        }

        if let Some(held) = self.get_mut(from..to) {
            held.copy_from_slice(bytes);
        }

        Ok(())
    }

    fn truncate(&mut self, len: u64) -> io::Result<()> {
        Vec::truncate(self, usize::try_from(len).map_err(io::Error::other)?);

        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub at: u64,
    pub size: u64,
}

#[derive(Serialize, Deserialize)]
struct Checkpoint {
    covered: u64,
    dead: u64,
    files: Vec<(Box<str>, Entry)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mount {
    pub files: Vec<(Box<str>, Entry)>,
    pub withheld: Vec<Box<str>>,
}

#[derive(Debug, Default)]
pub struct Shelf {
    files: BTreeMap<Box<str>, Entry>,
    end: u64,
    staged: Vec<u8>,
    dead: u64,
}

fn lead(kind: u8, path: &str, size: u64) -> io::Result<[u8; LEAD]> {
    let length = u32::try_from(path.len()).ok().filter(|length| (1..=PATH_LIMIT as u32).contains(length)).ok_or_else(|| io::Error::other("the file's path is too long"))?;
    let mut held = [0u8; LEAD];

    held[0] = kind;
    held[1..5].copy_from_slice(&length.to_le_bytes());
    held[5..].copy_from_slice(&size.to_le_bytes());

    Ok(held)
}

fn listed(path: &str) -> Option<&str> {
    let mut parts = path.split(SEPARATOR);
    let name = parts.next_back()?;

    (!junk::ignored(name) && parts.all(|part| !junk::ignored(part))).then_some(name)
}

impl Shelf {
    pub fn create(slab: &mut impl Slab) -> io::Result<Self> {
        slab.truncate(0)?;

        let mut shelf = Self::default();

        shelf.stage(slab, &HEAD)?;
        shelf.sync(slab)?;

        Ok(shelf)
    }

    pub fn open(slab: &mut impl Slab, checkpoint: Option<&[u8]>) -> Result<Self, String> {
        let length = slab.size().map_err(|error| format!("the mod's storage could not be measured: {error}"))?;
        let mut head = [0u8; HEAD.len()];

        if length < HEAD.len() as u64 || slab.read(0, &mut head).is_err() || head != HEAD {
            return Err("the mod's storage is not one this version reads".to_owned());
        }

        let kept = checkpoint.and_then(|bytes| postcard::from_bytes::<Checkpoint>(bytes).ok()).filter(|kept| (HEAD.len() as u64..=length).contains(&kept.covered));
        let mut shelf = match kept {
            Some(kept) => Self { files: kept.files.into_iter().collect(), end: kept.covered, staged: Vec::new(), dead: kept.dead },
            None => Self { end: HEAD.len() as u64, ..Self::default() },
        };

        while shelf.end < length {
            let Some((kind, path, size)) = Self::record(slab, shelf.end, length) else {
                warn!(at = shelf.end, length, "A mod's storage ends in a record that was never finished, it is cut off there");
                slab.truncate(shelf.end).map_err(|error| format!("the mod's storage could not be repaired: {error}"))?;

                break;
            };
            let body = shelf.end + (LEAD + path.len()) as u64;

            shelf.note(kind, path, Entry { at: body, size });
            shelf.end = body + size;
        }

        Ok(shelf)
    }

    fn record(slab: &impl Slab, at: u64, length: u64) -> Option<(u8, Box<str>, u64)> {
        let mut held = [0u8; LEAD];

        slab.read(at, &mut held).ok()?;

        let kind = held[0];
        let named = u32::from_le_bytes(held[1..5].try_into().ok()?) as usize;
        let size = u64::from_le_bytes(held[5..].try_into().ok()?);
        let body = at.checked_add((LEAD + named) as u64)?;

        if !matches!(kind, FILE | GONE) || named == 0 || named > PATH_LIMIT || body.checked_add(size)? > length {
            return None;
        }

        let mut path = vec![0u8; named];

        slab.read(at + LEAD as u64, &mut path).ok()?;

        Some((kind, String::from_utf8(path).ok()?.into_boxed_str(), size))
    }

    fn note(&mut self, kind: u8, path: Box<str>, entry: Entry) {
        let replaced = match kind {
            FILE => self.files.insert(path.clone(), entry),
            _ => self.files.remove(&path),
        };
        let own = if kind == FILE { 0 } else { (LEAD + path.len()) as u64 };

        self.dead += own + replaced.map_or(0, |old| old.size + (LEAD + path.len()) as u64);
    }

    fn settled(&self) -> u64 {
        self.end - self.staged.len() as u64
    }

    fn stage(&mut self, slab: &mut impl Slab, bytes: &[u8]) -> io::Result<()> {
        self.staged.extend_from_slice(bytes);
        self.end += bytes.len() as u64;

        if self.staged.len() >= STAGE {
            self.settle(slab)?;
        }

        Ok(())
    }

    fn settle(&mut self, slab: &mut impl Slab) -> io::Result<()> {
        if self.staged.is_empty() {
            return Ok(());
        }

        slab.write(self.settled(), &self.staged)?;
        self.staged.clear();

        Ok(())
    }

    pub fn sync(&mut self, slab: &mut impl Slab) -> io::Result<()> {
        self.settle(slab)?;
        slab.flush()
    }

    pub fn checkpoint(&mut self, slab: &mut impl Slab) -> io::Result<Vec<u8>> {
        self.sync(slab)?;

        let kept = Checkpoint { covered: self.end, dead: self.dead, files: self.files.iter().map(|(path, entry)| (path.clone(), *entry)).collect() };

        postcard::to_allocvec(&kept).map_err(io::Error::other)
    }

    fn rewind(&mut self, slab: &mut impl Slab, to: u64) {
        let settled = self.settled();

        if to >= settled {
            self.staged.truncate((to - settled) as usize);
        } else {
            self.staged.clear();

            if let Err(error) = slab.truncate(to) {
                warn!("A half-written file could not be cut from a mod's storage: {error}");
            }
        }

        self.end = to;
    }

    pub fn put(&mut self, slab: &mut impl Slab, path: &str, bytes: &[u8]) -> io::Result<()> {
        self.put_from(slab, path, bytes.len() as u64, &mut Cursor::new(bytes))
    }

    pub fn put_from(&mut self, slab: &mut impl Slab, path: &str, size: u64, source: &mut impl Read) -> io::Result<()> {
        let started = self.end;
        let written = self.append(slab, path, size, source);

        if written.is_err() {
            self.rewind(slab, started);
        }

        written
    }

    fn append(&mut self, slab: &mut impl Slab, path: &str, size: u64, source: &mut impl Read) -> io::Result<()> {
        self.stage(slab, &lead(FILE, path, size)?)?;
        self.stage(slab, path.as_bytes())?;

        let body = self.end;
        let mut left = size;
        let mut block = vec![0u8; COPY.min(usize::try_from(size).unwrap_or(COPY)).max(1)];

        while left > 0 {
            let wanted = block.len().min(usize::try_from(left).unwrap_or(block.len()));
            let chunk = block.get_mut(..wanted).unwrap_or_default();

            source.read_exact(chunk)?;
            self.stage(slab, chunk)?;
            left -= wanted as u64;
        }

        self.note(FILE, Box::from(path), Entry { at: body, size });

        Ok(())
    }

    pub fn remove(&mut self, slab: &mut impl Slab, path: &str) -> io::Result<bool> {
        if !self.files.contains_key(path) {
            return Ok(false);
        }

        self.stage(slab, &lead(GONE, path, 0)?)?;
        self.stage(slab, path.as_bytes())?;
        self.note(GONE, Box::from(path), Entry { at: self.end, size: 0 });

        Ok(true)
    }

    pub fn read(&self, slab: &impl Slab, entry: Entry) -> io::Result<Vec<u8>> {
        let mut held = vec![0u8; usize::try_from(entry.size).map_err(io::Error::other)?];

        self.read_into(slab, entry.at, &mut held)?;

        Ok(held)
    }

    fn read_into(&self, slab: &impl Slab, at: u64, into: &mut [u8]) -> io::Result<()> {
        let settled = self.settled();
        let below = usize::try_from(settled.saturating_sub(at)).unwrap_or(usize::MAX).min(into.len());
        let (stored, fresh) = into.split_at_mut(below);

        if !stored.is_empty() {
            slab.read(at, stored)?;
        }

        if !fresh.is_empty() {
            let from = usize::try_from(at + below as u64 - settled).map_err(io::Error::other)?;
            let held = self.staged.get(from..from + fresh.len()).ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;

            fresh.copy_from_slice(held);
        }

        Ok(())
    }

    pub fn get(&self, path: &str) -> Option<Entry> {
        self.files.get(path).copied()
    }

    pub fn entries(&self) -> impl Iterator<Item = (&str, Entry)> {
        self.files.iter().map(|(path, entry)| (path.as_ref(), *entry))
    }

    pub fn count(&self) -> usize {
        self.files.keys().filter(|path| listed(path).is_some()).count()
    }

    pub fn bytes(&self) -> u64 {
        self.files.values().map(|entry| entry.size).sum()
    }

    pub fn wasted(&self) -> u64 {
        self.dead
    }

    pub fn length(&self) -> u64 {
        self.end
    }

    pub fn mount(&self) -> Mount {
        let mut named: BTreeMap<&str, Vec<Entry>> = BTreeMap::new();

        for (path, entry) in &self.files {
            if let Some(name) = listed(path) {
                named.entry(name).or_default().push(*entry);
            }
        }

        let mut mount = Mount::default();

        for (name, copies) in named {
            match copies.as_slice() {
                [only] => mount.files.push((Box::from(name), *only)),
                _ => mount.withheld.push(Box::from(name)),
            }
        }

        mount
    }

    pub fn place(&self, name: &str) -> String {
        let held = self.files.keys().filter(|path| listed(path) == Some(name)).min();

        if let Some(path) = held {
            return path.to_string();
        }

        let nested = self.files.is_empty() || self.files.keys().any(|path| path.strip_prefix(HOME).is_some_and(|rest| rest.starts_with(SEPARATOR)));

        if nested { format!("{HOME}{SEPARATOR}{name}") } else { name.to_owned() }
    }

    pub fn compact(&self, from: &impl Slab, into: &mut impl Slab) -> io::Result<Self> {
        let mut fresh = Self::create(into)?;

        for (path, entry) in &self.files {
            let mut source = Pull { shelf: self, slab: from, at: entry.at, left: entry.size };

            fresh.put_from(into, path, entry.size, &mut source)?;
        }

        fresh.sync(into)?;

        Ok(fresh)
    }
}

struct Pull<'a, S: Slab> {
    shelf: &'a Shelf,
    slab: &'a S,
    at: u64,
    left: u64,
}

impl<S: Slab> Read for Pull<'_, S> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let taken = into.len().min(usize::try_from(self.left).unwrap_or(usize::MAX));
        let Some(chunk) = into.get_mut(..taken) else {
            return Ok(0);
        };

        self.shelf.read_into(self.slab, self.at, chunk)?;
        self.at += taken as u64;
        self.left -= taken as u64;

        Ok(taken)
    }
}

pub struct Unpacked {
    pub shelf: Shelf,
    pub metadata: ModMetadata,
}

pub fn unpack(mut source: impl Read, slab: &mut impl Slab) -> Result<Unpacked, String> {
    let mut magic = [0u8; ZSTD_MAGIC.len()];

    if source.read_exact(&mut magic).is_err() || magic != ZSTD_MAGIC {
        return Err("this is not a BCM the current apps export".to_owned());
    }

    let mut archive = tar::Archive::new(StreamingDecoder::new(Cursor::new(magic).chain(source)));
    let mut shelf = Shelf::create(slab).map_err(|error| format!("the mod's storage could not be started: {error}"))?;
    let mut metadata = None;

    for entry in archive.entries().map_err(|error| format!("the file is not a mod: {error}"))? {
        let mut entry = entry.map_err(|error| format!("the mod is damaged: {error}"))?;

        if !entry.header().entry_type().is_file() {
            continue;
        }

        let name = entry.path().map_err(|error| format!("the mod is damaged: {error}"))?.to_string_lossy().replace('\\', "/");
        let Some((relative, pack)) = kept_placement(&name) else {
            continue;
        };

        if pack {
            return Err("this mod carries encrypted game packs, which only the apps can import".to_owned());
        }

        if relative == METADATA {
            let mut held = Vec::new();

            entry.by_ref().take(META_LIMIT).read_to_end(&mut held).map_err(|error| format!("{name} could not be read from the mod: {error}"))?;
            metadata = Some(serde_json::from_slice(&held).unwrap_or_else(|error| {
                warn!("{METADATA} could not be read, the mod shows no details: {error}");
                ModMetadata::default()
            }));

            continue;
        }

        if listed(&relative).is_none() {
            continue;
        }

        let size = entry.size();

        shelf.put_from(slab, &relative, size, &mut entry).map_err(|error| format!("{name} could not be stored: {error}"))?;
    }

    if shelf.count() == 0 {
        return Err("the mod holds no files".to_owned());
    }

    shelf.sync(slab).map_err(|error| format!("the mod could not be stored: {error}"))?;

    Ok(Unpacked { shelf, metadata: metadata.unwrap_or_default() })
}

pub fn pack(shelf: &Shelf, slab: &impl Slab, metadata: &ModMetadata, sink: impl Write, level: i32, mut report: impl FnMut(usize, usize)) -> Result<(), String> {
    let total = shelf.count();

    if total == 0 {
        return Err("No files found to package.".to_owned());
    }

    let encoder = StreamingEncoder::new(sink, CompressionLevel::from_level(level.clamp(LEVEL_MIN, LEVEL_MAX)));
    let mut builder = tar::Builder::new(encoder);
    let mut packed = 0;

    builder.mode(tar::HeaderMode::Deterministic);

    for (path, entry) in shelf.files.iter().filter(|(path, _)| listed(path).is_some()) {
        let mut source = Pull { shelf, slab, at: entry.at, left: entry.size };

        append(&mut builder, path, entry.size, &mut source)?;
        packed += 1;
        report(packed, total);
    }

    let details = serde_json::to_string_pretty(metadata).map_err(|error| format!("Could not write the mod's details: {error}"))?;

    append(&mut builder, METADATA, details.len() as u64, &mut details.as_bytes())?;

    let encoder = builder.into_inner().map_err(|error| format!("Archive finalization failed: {error}"))?;
    let mut sink = encoder.finish().map_err(|error| format!("Archive finalization failed: {error}"))?;

    sink.flush().map_err(|error| format!("Archive finalization failed: {error}"))
}

fn append(builder: &mut tar::Builder<impl Write>, name: &str, size: u64, source: &mut impl Read) -> Result<(), String> {
    let mut header = tar::Header::new_gnu();

    header.set_size(size);
    header.set_mode(FILE_MODE);
    header.set_mtime(0);
    header.set_cksum();

    builder.append_data(&mut header, name, source).map_err(|error| format!("Failed writing archive data {name}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stocked(files: &[(&str, &[u8])]) -> (Vec<u8>, Shelf) {
        let mut slab = Vec::new();
        let mut shelf = Shelf::create(&mut slab).expect("created");

        for (path, bytes) in files {
            shelf.put(&mut slab, path, bytes).expect("stored");
        }

        shelf.sync(&mut slab).expect("synced");

        (slab, shelf)
    }

    fn contents(shelf: &Shelf, slab: &Vec<u8>) -> Vec<(String, Vec<u8>)> {
        shelf.entries().map(|(path, entry)| (path.to_owned(), shelf.read(slab, entry).expect("read"))).collect()
    }

    // The round trip the web export has to survive: what goes into a BCM comes back out of it
    // the same, folders and both copies of a repeated name included, with the details on top.
    #[test]
    fn a_packed_mod_unpacks_to_the_same_files() {
        let big = vec![7u8; 3 * COPY + 123];
        let long = format!("deep/{}/unit.csv", "folder".repeat(30));
        let (slab, shelf) = stocked(&[("assets/unit001.csv", b"1,2,3"), ("a/twice.csv", b"a"), ("b/twice.csv", b"b"), ("assets/big.png", &big), (&long, b"far down"), ("empty.csv", b"")]);
        let metadata = ModMetadata { title: "Neko".to_owned(), author: "Someone".to_owned(), ..ModMetadata::default() };
        let mut packed = Vec::new();
        let mut steps = Vec::new();

        pack(&shelf, &slab, &metadata, &mut packed, 3, |done, total| steps.push((done, total))).expect("packed");

        let mut restored = Vec::new();
        let opened = unpack(&packed[..], &mut restored).expect("unpacked");

        assert_eq!(contents(&opened.shelf, &restored), contents(&shelf, &slab));
        assert_eq!(opened.metadata.title, "Neko");
        assert_eq!(opened.metadata.author, "Someone");
        assert_eq!(steps.last().copied(), Some((6, 6)));
    }

    // A BCM from the apps is plain tar plus zstd, so the reader the site had before must agree
    // with the streamed one on every file.
    #[test]
    fn the_streamed_reader_agrees_with_the_in_memory_one() {
        let (slab, shelf) = stocked(&[("assets/unit001.csv", b"1,2,3"), ("a/twice.csv", b"a"), ("b/twice.csv", b"b"), ("other/img015.png", b"png")]);
        let mut packed = Vec::new();

        pack(&shelf, &slab, &ModMetadata::default(), &mut packed, 1, |_, _| {}).expect("packed");

        let package = super::super::Package::open(&packed, |_| {}).expect("opened");
        let mut restored = Vec::new();
        let mount = unpack(&packed[..], &mut restored).expect("unpacked").shelf.mount();
        let names: Vec<&str> = mount.files.iter().map(|(name, _)| name.as_ref()).collect();
        let flat: Vec<&str> = package.files.iter().map(|(name, _)| name.as_ref()).collect();

        assert_eq!(names, flat);
        assert_eq!(mount.withheld, package.conflicts);
    }

    // The apps import a BCM through their own reader, the C zstd library over files on disk. A mod
    // the site packs has to come out of that reader file for file, and one the apps pack has to open here.
    #[cfg(feature = "mods")]
    #[test]
    fn the_apps_and_the_site_read_each_other() {
        use std::fs;

        use crate::common::files::solid;
        use crate::domains::mods::import::extract;

        let files: [(&str, &[u8]); 4] = [("assets/unit001.csv", b"1,2,3"), ("a/twice.csv", b"a"), ("b/twice.csv", b"b"), ("assets/img015.png", &[9u8; 70_000])];
        let root = std::env::temp_dir().join(format!("hagane-web-bcm-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);

        fs::create_dir_all(&root).expect("folder");

        let (slab, shelf) = stocked(&files);
        let metadata = ModMetadata { title: "Neko".to_owned(), ..ModMetadata::default() };
        let mut packed = Vec::new();

        pack(&shelf, &slab, &metadata, &mut packed, LEVEL_DEFAULT, |_, _| {}).expect("packed");

        let from_site = root.join("site.bcm");
        let workspace = root.join("imported");

        fs::write(&from_site, &packed).expect("written");
        assert!(solid::sniff(&from_site));
        extract::run_solid(&from_site, &workspace, &|_| {}, false).expect("imported by the apps");

        for (path, bytes) in files {
            assert_eq!(fs::read(workspace.join(path)).expect("imported file"), bytes, "{path}");
        }

        assert_eq!(ModMetadata::load(&workspace).title, "Neko");

        let from_apps = root.join("apps.bcm");
        let mut writer = solid::Writer::create(&from_apps, 19).expect("created");

        for (path, bytes) in files {
            writer.add_stream(path, bytes.len() as u64, bytes).expect("added");
        }

        writer.add(METADATA, &workspace.join(METADATA)).expect("details");
        writer.finish().expect("finished");

        let mut restored = Vec::new();
        let opened = unpack(&fs::read(&from_apps).expect("read")[..], &mut restored).expect("opened by the site");
        let _ = fs::remove_dir_all(&root);

        assert_eq!(contents(&opened.shelf, &restored), contents(&shelf, &slab));
        assert_eq!(opened.metadata.title, "Neko");
    }

    // An edit is one appended record, so a tab that dies right after it loses nothing: the next
    // visit reads the old checkpoint and walks the records written since.
    #[test]
    fn records_written_after_a_checkpoint_are_found_again() {
        let (mut slab, mut shelf) = stocked(&[("assets/a.csv", b"old"), ("assets/b.csv", b"stays")]);
        let checkpoint = shelf.checkpoint(&mut slab).expect("checkpoint");

        shelf.put(&mut slab, "assets/a.csv", b"new and longer").expect("edited");
        shelf.put(&mut slab, "assets/c.csv", b"added").expect("added");
        shelf.remove(&mut slab, "assets/b.csv").expect("removed");
        shelf.sync(&mut slab).expect("synced");

        let reopened = Shelf::open(&mut slab, Some(&checkpoint)).expect("reopened");
        let scanned = Shelf::open(&mut slab, None).expect("scanned");

        assert_eq!(contents(&reopened, &slab), [("assets/a.csv".to_owned(), b"new and longer".to_vec()), ("assets/c.csv".to_owned(), b"added".to_vec())]);
        assert_eq!(contents(&scanned, &slab), contents(&reopened, &slab));
        assert_eq!(reopened.wasted(), shelf.wasted());
    }

    // A write the browser cut short leaves half a record at the end. It is dropped, and
    // everything before it still opens.
    #[test]
    fn a_torn_last_record_is_cut_off() {
        let (mut slab, mut shelf) = stocked(&[("assets/a.csv", b"whole")]);

        shelf.put(&mut slab, "assets/b.csv", b"this one never finished").expect("stored");
        shelf.sync(&mut slab).expect("synced");
        let torn = slab.len() - 5;

        Vec::truncate(&mut slab, torn);

        let reopened = Shelf::open(&mut slab, None).expect("reopened");

        assert_eq!(contents(&reopened, &slab), [("assets/a.csv".to_owned(), b"whole".to_vec())]);
        assert_eq!(slab.len() as u64, reopened.length());
    }

    // Edits leave the old bytes behind in the file; compacting writes only what is still live.
    #[test]
    fn compacting_drops_what_edits_left_behind() {
        let (mut slab, mut shelf) = stocked(&[("assets/a.csv", &[1u8; 5000]), ("assets/b.csv", b"keep")]);

        shelf.put(&mut slab, "assets/a.csv", b"short").expect("edited");
        shelf.sync(&mut slab).expect("synced");

        let mut tidy = Vec::new();
        let fresh = shelf.compact(&slab, &mut tidy).expect("compacted");

        assert_eq!(contents(&fresh, &tidy), contents(&shelf, &slab));
        assert_eq!(fresh.wasted(), 0);
        assert!(tidy.len() < slab.len() - 4000);
    }

    // A new file lands where the mod already keeps that name, else beside the others.
    #[test]
    fn a_new_file_goes_where_the_mod_keeps_its_files() {
        let (_, nested) = stocked(&[("assets/unit001.csv", b"x")]);
        let (_, flat) = stocked(&[("unit001.csv", b"x")]);
        let (_, empty) = stocked(&[]);

        assert_eq!(nested.place("unit001.csv"), "assets/unit001.csv");
        assert_eq!(nested.place("unit002.csv"), "assets/unit002.csv");
        assert_eq!(flat.place("unit002.csv"), "unit002.csv");
        assert_eq!(empty.place("unit002.csv"), "assets/unit002.csv");
    }

    // Packs need the game's keys, which the web never holds, and a zip from an older desktop is not a BCM it reads.
    #[test]
    fn encrypted_packs_and_zips_are_refused() {
        let mut builder = tar::Builder::new(Vec::new());
        let mut header = tar::Header::new_gnu();

        header.set_size(6);
        header.set_mode(FILE_MODE);
        header.set_cksum();
        builder.append_data(&mut header, "assets/DownloadLocal.pack", &b"secret"[..]).expect("appended");

        let packed = structured_zstd::encoding::compress_slice_to_vec(&builder.into_inner().expect("archived"), CompressionLevel::from_level(3));

        assert!(unpack(&packed[..], &mut Vec::new()).is_err());
        assert!(unpack(&b"PK\x03\x04rest"[..], &mut Vec::new()).is_err());
    }
}
