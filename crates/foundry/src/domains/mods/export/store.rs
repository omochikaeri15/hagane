use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use codex::pack::cryptology::{self, PackEntry};
use sha2::{Digest, Sha256};
use tracing::{debug, error, info};
use zip::ZipArchive;

const FOLDER: &str = "assets/habaki/download";
const STORE: &str = "store";
const RECIPE: &str = "recipe";
const STAMP: &str = "stamp";
const BASE: &str = "base";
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
    cache: PathBuf,
    dir: PathBuf,
    names: Vec<String>,
    base: u64,
}

impl Built {
    pub(super) fn payloads(&self) -> impl Iterator<Item = (&str, PathBuf)> {
        self.names.iter().map(|name| (name.as_str(), self.cache.join(name)))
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

pub(super) fn build(cache: &Path, names: &[&str], into: &Path, log: &impl Fn(String)) -> Result<Built, String> {
    let built = |base: u64| Built { cache: cache.to_path_buf(), dir: into.to_path_buf(), names: names.iter().map(|name| (*name).to_string()).collect(), base };
    let stamp = stamp(cache, names)?;
    let kept = fs::read_to_string(into.join(BASE)).ok().and_then(|held| held.trim().parse::<u64>().ok());

    if let Some(base) = kept
        && fs::read_to_string(into.join(STAMP)).is_ok_and(|held| held == stamp) {
        debug!(path = %into.display(), "The download store is current, reusing it");
        log("Reusing the bundled downloads".to_string());
        return Ok(built(base));
    }

    let failed = |reason: String| {
        error!(path = %into.display(), reason = %reason, "Could not build the download store");
        reason
    };

    let _ = fs::remove_dir_all(into);
    fs::create_dir_all(into).map_err(|reason| failed(format!("Could not create {}: {reason}", into.display())))?;

    let file = File::create(into.join(STORE)).map_err(|reason| failed(format!("Could not create the download store: {reason}")))?;
    let mut store = Store { writer: BufWriter::with_capacity(BUFFER, file), seen: HashMap::new(), written: 0, read: 0 };
    let step = (names.len() / STEPS).max(1);

    log(format!("Packing {} downloads without repeats", names.len()));

    for (index, name) in names.iter().enumerate() {
        let recipe = recipe(&cache.join(name), name, &mut store).map_err(failed)?;

        fs::write(into.join(format!("{name}.{RECIPE}")), recipe).map_err(|reason| failed(format!("Could not write the recipe for {name}: {reason}")))?;

        if (index + 1) % step == 0 {
            log(format!("Packed {} of {} downloads", index + 1, names.len()));
        }
    }

    store.writer.flush().map_err(|reason| failed(format!("Could not write the download store: {reason}")))?;
    fs::write(into.join(BASE), store.written.to_string()).map_err(|reason| failed(format!("Could not write the store's size: {reason}")))?;
    fs::write(into.join(STAMP), stamp).map_err(|reason| failed(format!("Could not write the store's stamp: {reason}")))?;

    info!(read = store.read, written = store.written, pieces = store.seen.len(), "Built the download store");
    log(format!("Bundled downloads take {} MB, down from {} MB", store.written / MEGABYTE, store.read / MEGABYTE));

    Ok(built(store.written))
}

fn stamp(cache: &Path, names: &[&str]) -> Result<String, String> {
    let mut stamp = format!("{RECIPE} {FORMAT}\n");

    for name in names {
        let size = fs::metadata(cache.join(name)).map_err(|reason| format!("Could not read {name} in the mod's cache: {reason}"))?.len();
        let _ = writeln!(stamp, "{name} {size}");
    }

    Ok(stamp)
}

fn recipe(path: &Path, name: &str, store: &mut Store) -> Result<String, String> {
    let damaged = |reason: String| format!("{name} in the mod's cache is damaged ({reason}). Delete it so it downloads again");
    let file = File::open(path).map_err(|reason| damaged(reason.to_string()))?;
    let mut archive = ZipArchive::new(file).map_err(|reason| damaged(reason.to_string()))?;
    let mut text = format!("{RECIPE} {FORMAT}\n");

    for index in 0..archive.len() {
        let (entry, crc, bytes) = {
            let mut file = archive.by_index(index).map_err(|reason| damaged(reason.to_string()))?;
            let mut bytes = Vec::with_capacity(usize::try_from(file.size()).unwrap_or_default());

            file.read_to_end(&mut bytes).map_err(|reason| damaged(reason.to_string()))?;
            (file.name().to_string(), file.crc32(), bytes)
        };

        if entry.contains(['\n', '\r']) {
            return Err(damaged(format!("an entry name holds a line break: {entry:?}")));
        }

        let cuts = match entry.strip_suffix(PACK) {
            Some(stem) => listed(&mut archive, stem, bytes.len()),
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

fn listed(archive: &mut ZipArchive<File>, stem: &str, length: usize) -> Option<Vec<(usize, usize)>> {
    let mut list = Vec::new();
    archive.by_name(&format!("{stem}{LIST}")).ok()?.read_to_end(&mut list).ok()?;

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
    use super::*;

    fn item(offset: u64, size: usize) -> PackEntry {
        PackEntry { name: String::new(), offset, size }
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

        let built = Built { cache: root.clone(), dir: root.clone(), names: vec!["z.zip".to_string()], base: 10 };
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
