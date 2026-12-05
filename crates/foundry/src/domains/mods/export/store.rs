use std::collections::{BTreeSet, HashMap, HashSet};
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use codex::pack::cryptology::{self, PackEntry};
use flate2::Crc;
use sha2::{Digest, Sha256};
use tracing::{debug, error, info, warn};
use zip::ZipArchive;

const FOLDER: &str = "assets/habaki/download";
const STORE: &str = "store";
const RECIPE: &str = "recipe";
const STAMP: &str = "stamp";
const BASE: &str = "base";
const NEXT: &str = "next";
const FORMAT: u32 = 1;
const PACK: &str = ".pack";
const LIST: &str = ".list";
const MEGABYTE: u64 = 1024 * 1024;
const STEPS: usize = 10;
const BUFFER: usize = 1024 * 1024;

struct Change {
    size: u64,
    crc: u32,
    pieces: Vec<Piece>,
    keep: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Piece {
    offset: u64,
    length: u64,
}

struct Store {
    writer: BufWriter<File>,
    seen: HashMap<[u8; 32], Piece>,
    written: u64,
    read: u64,
}

impl Store {
    fn keep(&mut self, bytes: &[u8]) -> Result<Piece, String> {
        self.read += bytes.len() as u64;

        let digest: [u8; 32] = Sha256::digest(bytes).into();

        if let Some(piece) = self.seen.get(&digest) {
            return Ok(*piece);
        }

        self.writer.write_all(bytes).map_err(|reason| format!("Could not write the download store: {reason}"))?;

        let piece = Piece { offset: self.written, length: bytes.len() as u64 };
        self.written += piece.length;
        self.seen.insert(digest, piece);

        Ok(piece)
    }
}

struct Entry {
    name: String,
    size: u64,
    crc: u32,
    pieces: Vec<Piece>,
}

pub(super) struct Payload {
    store: File,
    entries: Vec<Entry>,
}

impl Payload {
    fn open(dir: &Path, name: &str) -> Result<Self, String> {
        let text = fs::read_to_string(dir.join(format!("{name}.{RECIPE}"))).map_err(|reason| format!("could not read its recipe: {reason}"))?;
        let entries = parse(&text).ok_or_else(|| "its recipe is broken".to_string())?;
        let store = File::open(dir.join(STORE)).map_err(|reason| format!("could not open the download store: {reason}"))?;

        Ok(Self { store, entries })
    }

    pub(super) fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|entry| entry.name.as_str())
    }

    pub(super) fn holds(&self, name: &str) -> bool {
        self.entries.iter().any(|entry| entry.name == name)
    }

    pub(super) fn read(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        self.entries
            .iter()
            .find(|entry| entry.name == name)
            .map(|entry| self.bytes(entry))
            .transpose()
            .map_err(|reason| format!("could not read {name} from the download store: {reason}"))
    }

    fn bytes(&self, entry: &Entry) -> io::Result<Vec<u8>> {
        let mut store = &self.store;
        let mut bytes = Vec::with_capacity(usize::try_from(entry.size).unwrap_or_default());

        for piece in &entry.pieces {
            store.seek(SeekFrom::Start(piece.offset))?;
            store.take(piece.length).read_to_end(&mut bytes)?;
        }

        if bytes.len() as u64 != entry.size {
            return Err(io::Error::new(ErrorKind::UnexpectedEof, "the store is shorter than its recipe"));
        }

        let mut crc = Crc::new();
        crc.update(&bytes);

        if crc.sum() != entry.crc {
            return Err(io::Error::new(ErrorKind::InvalidData, "its bytes do not match the recipe's checksum"));
        }

        Ok(bytes)
    }
}

trait Archive {
    fn entries(&self) -> usize;
    fn entry(&mut self, index: usize) -> Result<(String, u32, Vec<u8>), String>;
    fn named(&mut self, name: &str) -> Option<Vec<u8>>;
}

impl Archive for ZipArchive<File> {
    fn entries(&self) -> usize {
        self.len()
    }

    fn entry(&mut self, index: usize) -> Result<(String, u32, Vec<u8>), String> {
        let mut file = self.by_index(index).map_err(|reason| reason.to_string())?;
        let mut bytes = Vec::with_capacity(usize::try_from(file.size()).unwrap_or_default());

        file.read_to_end(&mut bytes).map_err(|reason| reason.to_string())?;
        Ok((file.name().to_string(), file.crc32(), bytes))
    }

    fn named(&mut self, name: &str) -> Option<Vec<u8>> {
        let mut bytes = Vec::new();
        self.by_name(name).ok()?.read_to_end(&mut bytes).ok()?;
        Some(bytes)
    }
}

impl Archive for Payload {
    fn entries(&self) -> usize {
        self.entries.len()
    }

    fn entry(&mut self, index: usize) -> Result<(String, u32, Vec<u8>), String> {
        let entry = self.entries.get(index).ok_or_else(|| format!("entry {index} is missing"))?;
        let bytes = self.bytes(entry).map_err(|reason| reason.to_string())?;

        Ok((entry.name.clone(), entry.crc, bytes))
    }

    fn named(&mut self, name: &str) -> Option<Vec<u8>> {
        self.read(name).ok().flatten()
    }
}

pub(super) struct Amend {
    pub(super) zip: String,
    pub(super) pack: String,
    pub(super) tail: Vec<u8>,
    pub(super) pack_size: u64,
    pub(super) pack_crc: u32,
    pub(super) list: String,
    pub(super) listed: Vec<u8>,
    pub(super) list_crc: u32,
}

pub(super) struct Built {
    dir: PathBuf,
    names: Vec<String>,
    base: u64,
}

impl Built {
    pub(super) fn names(&self) -> impl Iterator<Item = &str> {
        self.names.iter().map(String::as_str)
    }

    pub(super) fn payload(&self, name: &str) -> Result<Payload, String> {
        Payload::open(&self.dir, name)
    }

    pub(super) fn finish(self, amends: &[Amend], into: &Path, log: &impl Fn(String)) -> Result<Vec<(String, PathBuf)>, String> {
        let failed = |reason: String| {
            error!(path = %self.dir.display(), reason = %reason, "Could not edit the download store");
            reason
        };

        let store = self.dir.join(STORE);
        let mut file = OpenOptions::new().write(true).open(&store).map_err(|reason| failed(format!("Could not open the download store: {reason}")))?;

        file.set_len(self.base).map_err(|reason| failed(format!("Could not reset the download store: {reason}")))?;
        file.seek(SeekFrom::Start(self.base)).map_err(|reason| failed(format!("Could not reset the download store: {reason}")))?;

        let mut recipes: HashMap<&str, PathBuf> = HashMap::new();
        let mut written = self.base;

        if !amends.is_empty() {
            fs::create_dir_all(into).map_err(|reason| failed(format!("Could not create {}: {reason}", into.display())))?;
            log(format!("Editing {} bundled downloads in place", amends.iter().map(|amend| amend.zip.as_str()).collect::<BTreeSet<_>>().len()));
        }

        let mut grouped: HashMap<&str, Vec<&Amend>> = HashMap::new();

        for amend in amends {
            grouped.entry(amend.zip.as_str()).or_default().push(amend);
        }

        for (zip, edits) in grouped {
            let base = fs::read_to_string(self.dir.join(format!("{zip}.{RECIPE}"))).map_err(|reason| failed(format!("Could not read the recipe for {zip}: {reason}")))?;
            let mut changed: HashMap<&str, Change> = HashMap::new();

            for edit in edits {
                let tail = Piece { offset: written, length: edit.tail.len() as u64 };
                file.write_all(&edit.tail).map_err(|reason| failed(format!("Could not write the download store: {reason}")))?;
                written += tail.length;

                let listed = Piece { offset: written, length: edit.listed.len() as u64 };
                file.write_all(&edit.listed).map_err(|reason| failed(format!("Could not write the download store: {reason}")))?;
                written += listed.length;

                changed.insert(edit.pack.as_str(), Change { size: edit.pack_size, crc: edit.pack_crc, pieces: vec![tail], keep: true });
                changed.insert(edit.list.as_str(), Change { size: listed.length, crc: edit.list_crc, pieces: vec![listed], keep: false });
            }

            let path = into.join(format!("{zip}.{RECIPE}"));
            fs::write(&path, amended(&base, &changed)?).map_err(|reason| failed(format!("Could not write the recipe for {zip}: {reason}")))?;
            recipes.insert(zip, path);
        }

        file.flush().map_err(|reason| failed(format!("Could not write the download store: {reason}")))?;
        debug!(edited = recipes.len(), "The download store is ready");

        Ok(std::iter::once((format!("{FOLDER}/{STORE}"), store))
            .chain(self.names.iter().map(|name| {
                let path = recipes.remove(name.as_str()).unwrap_or_else(|| self.dir.join(format!("{name}.{RECIPE}")));

                (format!("{FOLDER}/{name}.{RECIPE}"), path)
            }))
            .collect())
    }
}

fn amended(recipe: &str, changed: &HashMap<&str, Change>) -> Result<String, String> {
    let mut text = String::with_capacity(recipe.len());
    let mut skipping = false;
    let mut appending: Option<&Vec<Piece>> = None;

    let flush = |text: &mut String, appending: &mut Option<&Vec<Piece>>| {
        for piece in appending.take().into_iter().flatten() {
            let _ = writeln!(text, "piece {} {}", piece.offset, piece.length);
        }
    };

    for line in recipe.lines() {
        if let Some(rest) = line.strip_prefix("entry ") {
            flush(&mut text, &mut appending);
            skipping = false;

            let name = rest.splitn(3, ' ').nth(2).ok_or_else(|| format!("A download recipe has a broken line: {line}"))?;

            if let Some(change) = changed.get(name) {
                let _ = writeln!(text, "entry {} {:08x} {name}", change.size, change.crc);
                skipping = !change.keep;
                appending = Some(&change.pieces);
                continue;
            }
        } else if line.starts_with("piece ") && skipping {
            continue;
        }

        let _ = writeln!(text, "{line}");
    }

    flush(&mut text, &mut appending);
    Ok(text)
}

fn parse(text: &str) -> Option<Vec<Entry>> {
    let mut lines = text.lines();
    let mut entries: Vec<Entry> = Vec::new();

    if lines.next()? != format!("{RECIPE} {FORMAT}") {
        return None;
    }

    for line in lines {
        if let Some(rest) = line.strip_prefix("entry ") {
            let mut parts = rest.splitn(3, ' ');
            let size = parts.next()?.parse().ok()?;
            let crc = u32::from_str_radix(parts.next()?, 16).ok()?;

            entries.push(Entry { name: parts.next()?.to_string(), size, crc, pieces: Vec::new() });
        } else {
            let (offset, length) = line.strip_prefix("piece ")?.split_once(' ')?;
            entries.last_mut()?.pieces.push(Piece { offset: offset.parse().ok()?, length: length.parse().ok()? });
        }
    }

    Some(entries)
}

fn based(dir: &Path) -> Option<u64> {
    fs::read_to_string(dir.join(BASE)).ok().and_then(|held| held.trim().parse::<u64>().ok())
}

fn bundle(path: &Path) -> bool {
    path.is_dir() && path.extension() != Some(OsStr::new(NEXT)) && based(path).is_some()
}

fn bundles(shelf: &Path) -> Vec<PathBuf> {
    fs::read_dir(shelf).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| bundle(path)).collect()
}

fn recipes(dir: &Path) -> HashSet<String> {
    let suffix = format!(".{RECIPE}");

    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.strip_suffix(suffix.as_str()).map(str::to_string))
        .collect()
}

pub(super) fn held(shelf: &Path) -> HashSet<String> {
    bundles(shelf).iter().flat_map(|dir| recipes(dir)).collect()
}

fn sweep(shelf: &Path) {
    for path in fs::read_dir(shelf).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| !bundle(path)) {
        let removed = if path.is_dir() { fs::remove_dir_all(&path) } else { fs::remove_file(&path) };

        match removed {
            Ok(()) => debug!(path = %path.display(), "Cleared something that is not a finished download bundle"),
            Err(reason) => warn!(path = %path.display(), reason = %reason, "Could not clear something that is not a finished download bundle"),
        }
    }
}

fn built(dir: PathBuf, names: &[&str], base: u64) -> Built {
    Built { dir, names: names.iter().map(|name| (*name).to_string()).collect(), base }
}

pub(super) fn build(cache: &Path, names: &[&str], shelf: &Path, key: &str, log: &impl Fn(String)) -> Result<Built, String> {
    let into = shelf.join(key);
    let next = shelf.join(format!("{key}.{NEXT}"));
    let stamp = stamp(names);

    sweep(shelf);

    if let Some(base) = based(&into)
        && fs::read_to_string(into.join(STAMP)).is_ok_and(|held| held == stamp) {
        debug!(path = %into.display(), "The download store is current, reusing it");
        log(format!("Reusing the bundled downloads for {key}"));
        return Ok(built(into, names, base));
    }

    let failed = |reason: String| {
        error!(path = %into.display(), reason = %reason, "Could not build the download store");
        reason
    };

    let mut sources: Vec<(PathBuf, HashSet<String>)> = bundles(shelf).into_iter().map(|dir| { let held = recipes(&dir); (dir, held) }).collect();
    sources.sort_by_key(|(dir, _)| *dir != into);

    let source = |name: &str| sources.iter().find(|(_, held)| held.contains(name)).map(|(dir, _)| dir.as_path());
    let reused = names.iter().filter(|name| source(name).is_some()).count();

    fs::create_dir_all(&next).map_err(|reason| failed(format!("Could not create {}: {reason}", next.display())))?;

    let file = File::create(next.join(STORE)).map_err(|reason| failed(format!("Could not create the download store: {reason}")))?;
    let mut store = Store { writer: BufWriter::with_capacity(BUFFER, file), seen: HashMap::new(), written: 0, read: 0 };
    let step = (names.len() / STEPS).max(1);

    info!(key, downloads = names.len(), reused, "Building the download store");
    log(format!("Packing {} downloads for {key} without repeats, {reused} from bundles already kept", names.len()));

    for (index, name) in names.iter().enumerate() {
        let recipe = match source(name) {
            Some(dir) => {
                let damaged = |reason: String| format!("The bundled {name} is damaged ({reason}). Delete {} so it downloads again", dir.display());

                Payload::open(dir, name).map_err(damaged).and_then(|mut payload| recipe(&mut payload, &damaged, &mut store))
            }
            None => {
                let damaged = |reason: String| format!("{name} in the mod's cache is damaged ({reason}). Delete it so it downloads again");

                File::open(cache.join(name))
                    .map_err(|reason| reason.to_string())
                    .and_then(|file| ZipArchive::new(file).map_err(|reason| reason.to_string()))
                    .map_err(damaged)
                    .and_then(|mut archive| recipe(&mut archive, &damaged, &mut store))
            }
        }
        .map_err(failed)?;

        fs::write(next.join(format!("{name}.{RECIPE}")), recipe).map_err(|reason| failed(format!("Could not write the recipe for {name}: {reason}")))?;

        if (index + 1) % step == 0 {
            log(format!("Packed {} of {} downloads", index + 1, names.len()));
        }
    }

    let Store { writer, seen, written, read } = store;

    writer.into_inner().map_err(|reason| failed(format!("Could not write the download store: {}", reason.error())))?;
    fs::write(next.join(BASE), written.to_string()).map_err(|reason| failed(format!("Could not write the store's size: {reason}")))?;
    fs::write(next.join(STAMP), stamp).map_err(|reason| failed(format!("Could not write the store's stamp: {reason}")))?;

    match fs::remove_dir_all(&into) {
        Err(reason) if reason.kind() != ErrorKind::NotFound => return Err(failed(format!("Could not replace the old download store: {reason}"))),
        _ => {}
    }

    fs::rename(&next, &into).map_err(|reason| failed(format!("Could not put the download store in place: {reason}")))?;

    info!(read, written, pieces = seen.len(), "Built the download store");
    log(format!("Bundled downloads take {} MB, down from {} MB", written / MEGABYTE, read / MEGABYTE));

    Ok(built(into, names, written))
}

fn stamp(names: &[&str]) -> String {
    let mut stamp = format!("{STAMP} {FORMAT}\n");

    for name in names {
        let _ = writeln!(stamp, "{name}");
    }

    stamp
}

fn recipe(archive: &mut impl Archive, damaged: &impl Fn(String) -> String, store: &mut Store) -> Result<String, String> {
    let mut text = format!("{RECIPE} {FORMAT}\n");

    for index in 0..archive.entries() {
        let (entry, crc, bytes) = archive.entry(index).map_err(damaged)?;

        if entry.contains(['\n', '\r']) {
            return Err(damaged(format!("an entry name holds a line break: {entry:?}")));
        }

        let cuts = match entry.strip_suffix(PACK) {
            Some(stem) => listed(archive, stem, bytes.len()),
            None => None,
        };

        let mut runs: Vec<Piece> = Vec::new();

        for (start, end) in cuts.unwrap_or_else(|| vec![(0, bytes.len())]) {
            if start == end {
                continue;
            }

            let piece = store.keep(&bytes[start..end])?;

            match runs.last_mut() {
                Some(last) if last.offset + last.length == piece.offset => last.length += piece.length,
                _ => runs.push(piece),
            }
        }

        let _ = writeln!(text, "entry {} {crc:08x} {entry}", bytes.len());

        for run in runs {
            let _ = writeln!(text, "piece {} {}", run.offset, run.length);
        }
    }

    Ok(text)
}

fn listed(archive: &mut impl Archive, stem: &str, length: usize) -> Option<Vec<(usize, usize)>> {
    let list = archive.named(&format!("{stem}{LIST}"))?;

    let text = cryptology::decrypt_list(&list).ok()?;
    let cuts = tiles(&PackEntry::parse(&text), length);

    if cuts.is_none() {
        debug!(pack = stem, "A pack's list does not tile it, keeping the pack whole");
    }

    cuts
}

fn tiles(items: &[PackEntry], length: usize) -> Option<Vec<(usize, usize)>> {
    let mut cuts: Vec<(usize, usize)> = items
        .iter()
        .map(|item| usize::try_from(item.offset).ok().map(|start| (start, start + item.size)))
        .collect::<Option<_>>()?;

    cuts.sort_unstable();

    let mut end = 0;

    for (start, stop) in &cuts {
        if *start != end {
            return None;
        }

        end = *stop;
    }

    (end == length).then_some(cuts)
}

#[cfg(test)]
mod tests {
    use std::{env, process};

    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    use super::*;

    fn item(offset: u64, size: usize) -> PackEntry {
        PackEntry { name: String::new(), offset, size }
    }

    fn zip(path: &Path, entries: &[(&str, &[u8])]) {
        let mut writer = ZipWriter::new(File::create(path).expect("zip"));

        for (name, bytes) in entries {
            writer.start_file(*name, SimpleFileOptions::default()).expect("entry");
            writer.write_all(bytes).expect("bytes");
        }

        writer.finish().expect("finished");
    }

    fn downloads(cache: &Path) {
        zip(&cache.join("a.zip"), &[("one", b"shared bytes"), ("two", b"only in a")]);
        zip(&cache.join("b.zip"), &[("one", b"shared bytes")]);
        zip(&cache.join("c.zip"), &[("three", b"new in c"), ("one", b"shared bytes")]);
    }

    fn snapshot(dir: &Path) -> Vec<(String, Vec<u8>)> {
        let mut files: Vec<(String, Vec<u8>)> = fs::read_dir(dir)
            .expect("bundle")
            .flatten()
            .map(|entry| (entry.file_name().to_string_lossy().into_owned(), fs::read(entry.path()).expect("file")))
            .collect();

        files.sort();
        files
    }

    // A newer version's bundle takes what the older one already holds, so the old zips can be gone,
    // and it still comes out byte for byte what a build from every zip would make.
    #[test]
    fn a_new_version_builds_from_the_kept_bundle_without_the_old_downloads() {
        let root = env::temp_dir().join(format!("hagane-shelf-{}", process::id()));
        let _ = fs::remove_dir_all(&root);
        let cache = root.join("downloads");
        fs::create_dir_all(&cache).expect("cache");
        downloads(&cache);

        let quiet = |_: String| {};
        let shelf = root.join("kept");

        build(&cache, &["a.zip", "b.zip"], &shelf, "en-1", &quiet).expect("first version");
        fs::remove_file(cache.join("a.zip")).expect("drop a");
        fs::remove_file(cache.join("b.zip")).expect("drop b");

        let second = build(&cache, &["a.zip", "b.zip", "c.zip"], &shelf, "en-2", &quiet).expect("second version");
        let added = second.payload("c.zip").expect("payload").read("three").expect("read");

        downloads(&cache);
        build(&cache, &["a.zip", "b.zip", "c.zip"], &root.join("fresh"), "en-2", &quiet).expect("fresh");

        let kept = snapshot(&shelf.join("en-2"));
        let fresh = snapshot(&root.join("fresh").join("en-2"));
        let versions = fs::read_dir(&shelf).expect("shelf").count();
        let _ = fs::remove_dir_all(&root);

        assert_eq!(kept, fresh);
        assert_eq!(versions, 2);
        assert_eq!(added.as_deref(), Some(&b"new in c"[..]));
    }

    #[test]
    fn only_a_list_that_covers_the_whole_pack_splits_it() {
        assert_eq!(tiles(&[item(16, 8), item(0, 16)], 24), Some(vec![(0, 16), (16, 24)]));
        assert_eq!(tiles(&[item(0, 16), item(20, 4)], 24), None);
        assert_eq!(tiles(&[item(0, 16)], 24), None);
    }

    // The edited pack keeps its pieces and gains the new tail, its list is replaced outright, and an
    // earlier export's leftovers are cut off the store before anything is added.
    #[test]
    fn an_edit_appends_to_the_store_and_rewrites_only_its_recipe_lines() {
        let root = std::env::temp_dir().join(format!("hagane-amend-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("root");

        fs::write(root.join(STORE), b"0123456789stale").expect("store");
        fs::write(root.join(format!("z.zip.{RECIPE}")), "recipe 1\nentry 6 0000aaaa a.pack\npiece 0 6\nentry 4 0000bbbb a.list\npiece 6 4\nentry 1 0000cccc note\npiece 2 1\n").expect("recipe");

        let built = Built { dir: root.clone(), names: vec!["z.zip".to_string()], base: 10 };
        let amend = Amend {
            zip: "z.zip".to_string(),
            pack: "a.pack".to_string(),
            tail: b"TAIL".to_vec(),
            pack_size: 10,
            pack_crc: 0x1234,
            list: "a.list".to_string(),
            listed: b"LIST".to_vec(),
            list_crc: 0x5678,
        };

        let entries = built.finish(&[amend], &root.join("out"), &|_| {}).expect("finished");
        let store = fs::read(root.join(STORE)).expect("store");
        let recipe = fs::read_to_string(&entries[1].1).expect("recipe");
        let _ = fs::remove_dir_all(&root);

        assert_eq!(store, b"0123456789TAILLIST");
        assert_eq!(recipe, "recipe 1\nentry 10 00001234 a.pack\npiece 0 6\npiece 10 4\nentry 4 00005678 a.list\npiece 14 4\nentry 1 0000cccc note\npiece 2 1\n");
    }

    // A repeated piece is written once and both recipes point at it.
    #[test]
    fn a_repeated_piece_is_kept_once() {
        let root = std::env::temp_dir().join(format!("hagane-store-{}", std::process::id()));
        let _ = fs::create_dir_all(&root);

        let mut store = Store { writer: BufWriter::new(File::create(root.join("store")).expect("store")), seen: HashMap::new(), written: 0, read: 0 };
        let first = store.keep(b"same bytes").expect("first");
        let other = store.keep(b"other").expect("other");
        let again = store.keep(b"same bytes").expect("again");

        drop(store);
        let _ = fs::remove_dir_all(&root);

        assert_eq!(first, again);
        assert_eq!(other, Piece { offset: 10, length: 5 });
    }
}
