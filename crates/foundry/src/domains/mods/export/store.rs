use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use codex::pack::cryptology::{self, PackEntry};
use sha2::{Digest, Sha256};
use tracing::{debug, error, info};
use zip::ZipArchive;

const FOLDER: &str = "assets/habaki/download";
const STORE: &str = "store";
const RECIPE: &str = "recipe";
const STAMP: &str = "stamp";
const FORMAT: u32 = 1;
const PACK: &str = ".pack";
const LIST: &str = ".list";
const MEGABYTE: u64 = 1024 * 1024;
const STEPS: usize = 10;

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

pub(super) fn build(cache: &Path, names: &[&str], into: &Path, log: &impl Fn(String)) -> Result<Vec<(String, PathBuf)>, String> {
    let entries: Vec<(String, PathBuf)> = std::iter::once((format!("{FOLDER}/{STORE}"), into.join(STORE)))
        .chain(names.iter().map(|name| (format!("{FOLDER}/{name}.{RECIPE}"), into.join(format!("{name}.{RECIPE}")))))
        .collect();

    let stamp = stamp(cache, names)?;

    if fs::read_to_string(into.join(STAMP)).is_ok_and(|held| held == stamp) {
        debug!(path = %into.display(), "The download store is current, reusing it");
        log("Reusing the bundled downloads".to_string());
        return Ok(entries);
    }

    let failed = |reason: String| {
        error!(path = %into.display(), reason = %reason, "Could not build the download store");
        reason
    };

    let _ = fs::remove_dir_all(into);
    fs::create_dir_all(into).map_err(|reason| failed(format!("Could not create {}: {reason}", into.display())))?;

    let file = File::create(into.join(STORE)).map_err(|reason| failed(format!("Could not create the download store: {reason}")))?;
    let mut store = Store { writer: BufWriter::new(file), seen: HashMap::new(), written: 0, read: 0 };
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
    fs::write(into.join(STAMP), stamp).map_err(|reason| failed(format!("Could not write the store's stamp: {reason}")))?;

    info!(read = store.read, written = store.written, pieces = store.seen.len(), "Built the download store");
    log(format!("Bundled downloads take {} MB, down from {} MB", store.written / MEGABYTE, store.read / MEGABYTE));

    Ok(entries)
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
