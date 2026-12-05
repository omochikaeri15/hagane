use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, BufWriter, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use codex::pack::cryptology::{self, ListKey, PackEntry};
use flate2::Crc;
use sha2::{Digest, Sha256};
use tracing::{debug, error, info, warn};
use zip::ZipArchive;

use crate::common::io::hidden_temp;

use super::SERVER_LOCAL;

const ASSETS: &str = "assets";
const PACK: &str = ".pack";
const LIST: &str = ".list";
const ZIP: &str = ".zip";
const TAIL: &str = "tail";
const UNLISTABLE: [char; 3] = [',', '\n', '\r'];
const MEGABYTE: u64 = 1024 * 1024;
const STEPS: usize = 10;
const BUFFER: usize = 1024 * 1024;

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

struct Download {
    name: String,
    entries: Vec<Entry>,
}

struct Reader {
    pack: File,
    length: u64,
    tail: Option<File>,
}

impl Reader {
    fn open(pack: &Path, length: u64, tail: Option<&Path>) -> io::Result<Self> {
        Ok(Self { pack: File::open(pack)?, length, tail: tail.map(File::open).transpose()? })
    }

    fn read(&self, entry: &Entry) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::with_capacity(usize::try_from(entry.size).unwrap_or_default());

        for piece in &entry.pieces {
            let (mut file, offset) = match (&self.tail, piece.offset.checked_sub(self.length)) {
                (Some(tail), Some(offset)) => (tail, offset),
                _ => (&self.pack, piece.offset),
            };

            file.seek(SeekFrom::Start(offset))?;
            file.take(piece.length).read_to_end(&mut bytes)?;
        }

        if bytes.len() as u64 != entry.size {
            return Err(io::Error::new(ErrorKind::UnexpectedEof, "the pack is shorter than its list"));
        }

        let mut crc = Crc::new();
        crc.update(&bytes);

        if crc.sum() != entry.crc {
            return Err(io::Error::new(ErrorKind::InvalidData, "its bytes do not match the list's checksum"));
        }

        Ok(bytes)
    }
}

pub(super) struct Payload<'a> {
    reader: Reader,
    entries: &'a [Entry],
}

impl Payload<'_> {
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
            .map(|entry| self.reader.read(entry))
            .transpose()
            .map_err(|reason| format!("could not read {name} from the bundled downloads: {reason}"))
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

impl Archive for Payload<'_> {
    fn entries(&self) -> usize {
        self.entries.len()
    }

    fn entry(&mut self, index: usize) -> Result<(String, u32, Vec<u8>), String> {
        let entry = self.entries.get(index).ok_or_else(|| format!("entry {index} is missing"))?;
        let bytes = self.reader.read(entry).map_err(|reason| reason.to_string())?;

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

pub(super) struct Shipped {
    pub(super) extra: Vec<(String, PathBuf)>,
    pub(super) tail: Option<(String, PathBuf)>,
}

pub(super) struct Built {
    pack: PathBuf,
    list: PathBuf,
    length: u64,
    downloads: Vec<Download>,
}

impl Built {
    fn open(dir: &Path) -> Option<Self> {
        let (pack, list) = (dir.join(format!("{SERVER_LOCAL}{PACK}")), dir.join(format!("{SERVER_LOCAL}{LIST}")));
        let length = fs::metadata(&pack).ok()?.len();
        let text = cryptology::decrypt_list(&fs::read(&list).ok()?).ok()?;
        let downloads = parse(&text)?;

        Some(Self { pack, list, length, downloads })
    }

    pub(super) fn names(&self) -> impl Iterator<Item = &str> {
        self.downloads.iter().map(|download| download.name.as_str())
    }

    pub(super) fn payload(&self, name: &str) -> Result<Payload<'_>, String> {
        let download = self.downloads.iter().find(|download| download.name == name).ok_or_else(|| format!("{name} is not bundled"))?;
        let reader = Reader::open(&self.pack, self.length, None).map_err(|reason| format!("could not open the bundled downloads: {reason}"))?;

        Ok(Payload { reader, entries: &download.entries })
    }

    pub(super) fn finish(mut self, amends: &[Amend], into: &Path, log: &impl Fn(String)) -> Result<Shipped, String> {
        let (pack_entry, list_entry) = (format!("{ASSETS}/{SERVER_LOCAL}{PACK}"), format!("{ASSETS}/{SERVER_LOCAL}{LIST}"));

        if amends.is_empty() {
            return Ok(Shipped { extra: vec![(pack_entry, self.pack), (list_entry, self.list)], tail: None });
        }

        let failed = |reason: String| {
            error!(path = %into.display(), reason = %reason, "Could not edit the bundled downloads");
            reason
        };

        fs::create_dir_all(into).map_err(|reason| failed(format!("Could not create {}: {reason}", into.display())))?;
        log(format!("Editing {} bundled downloads in place", amends.iter().map(|amend| amend.zip.as_str()).collect::<BTreeSet<_>>().len()));

        let tail = into.join(TAIL);
        let mut writer = BufWriter::new(File::create(&tail).map_err(|reason| failed(format!("Could not write the edited downloads: {reason}")))?);
        let mut written = self.length;

        for amend in amends {
            let download = self
                .downloads
                .iter_mut()
                .find(|download| download.name == amend.zip)
                .ok_or_else(|| failed(format!("{} is not bundled", amend.zip)))?;

            for bytes in [&amend.tail, &amend.listed] {
                writer.write_all(bytes).map_err(|reason| failed(format!("Could not write the edited downloads: {reason}")))?;
            }

            let tail = Piece { offset: written, length: amend.tail.len() as u64 };
            let listed = Piece { offset: written + tail.length, length: amend.listed.len() as u64 };

            written = listed.offset + listed.length;

            for entry in &mut download.entries {
                if entry.name == amend.pack {
                    entry.size = amend.pack_size;
                    entry.crc = amend.pack_crc;
                    entry.pieces.extend((tail.length > 0).then_some(tail));
                } else if entry.name == amend.list {
                    entry.size = listed.length;
                    entry.crc = amend.list_crc;
                    entry.pieces = vec![listed];
                }
            }
        }

        writer.flush().map_err(|reason| failed(format!("Could not write the edited downloads: {reason}")))?;
        drop(writer);

        let reader = Reader::open(&self.pack, self.length, Some(&tail)).map_err(|reason| failed(format!("Could not open the bundled downloads: {reason}")))?;
        let list = into.join(format!("{SERVER_LOCAL}{LIST}"));

        seal(&self.downloads, &reader, &list).map_err(failed)?;
        debug!(edited = amends.len(), added = written - self.length, "The bundled downloads are ready");

        Ok(Shipped { extra: vec![(pack_entry.clone(), self.pack), (list_entry, list)], tail: Some((pack_entry, tail)) })
    }
}

fn listable(name: &str) -> bool {
    !name.contains(UNLISTABLE) && name.trim() == name
}

fn line(download: &str, entry: &Entry) -> String {
    let mut line = format!("{download}/{},{:08x}", entry.name, entry.crc);

    for piece in &entry.pieces {
        let _ = write!(line, ",{}:{}", piece.offset, piece.length);
    }

    line
}

fn located(pieces: &[Piece], start: u64, size: usize) -> Option<u64> {
    let mut at = 0;

    for piece in pieces {
        if start >= at && start + size as u64 <= at + piece.length {
            return Some(piece.offset + start - at);
        }

        at += piece.length;
    }

    None
}

fn files(download: &Download, pack: &Entry, stem: &str, reader: &Reader) -> Result<Vec<String>, String> {
    let wanted = format!("{stem}{LIST}");
    let Some(list) = download.entries.iter().find(|entry| entry.name == wanted) else {
        return Ok(Vec::new());
    };

    let bytes = reader.read(list).map_err(|reason| format!("Could not read {wanted} in {}: {reason}", download.name))?;
    let Ok(text) = cryptology::decrypt_list(&bytes) else {
        debug!(zip = %download.name, list = %wanted, "A download's pack list does not decrypt, its files go unlisted");
        return Ok(Vec::new());
    };

    Ok(PackEntry::parse(&text)
        .into_iter()
        .filter_map(|item| {
            let offset = located(&pack.pieces, item.offset, item.size);

            if offset.is_none() {
                debug!(zip = %download.name, file = %item.name, "A packed file spans pieces of the store, it goes unlisted");
            }

            Some(format!("{},{},{}", item.name, offset?, item.size))
        })
        .collect())
}

fn compose(downloads: &[Download], reader: &Reader) -> Result<String, String> {
    let mut located = Vec::new();
    let mut entries = Vec::new();

    for download in downloads {
        let stem = download.name.strip_suffix(ZIP).ok_or_else(|| format!("{} is not a zip", download.name))?;

        for entry in &download.entries {
            entries.push(line(stem, entry));

            if let Some(pack) = entry.name.strip_suffix(PACK) {
                located.extend(files(download, entry, pack, reader)?);
            }
        }
    }

    let mut text = format!("{}\n", located.len() + entries.len());

    for line in located.iter().chain(&entries) {
        let _ = writeln!(text, "{line}");
    }

    Ok(text)
}

fn seal(downloads: &[Download], reader: &Reader, path: &Path) -> Result<(), String> {
    let text = compose(downloads, reader)?;
    let named = |download: &Download| (download.name.clone(), download.entries.len());

    if parse(&text).map(|parsed| parsed.iter().map(named).collect::<Vec<_>>()) != Some(downloads.iter().map(named).collect()) {
        error!(path = %path.display(), "The list of bundled downloads does not read back as written");
        return Err("The list of bundled downloads did not read back as written".to_string());
    }

    let sealed = cryptology::seal_list(&text, ListKey::Server).map_err(|reason| format!("Could not encrypt the list of bundled downloads: {reason}"))?;

    fs::write(path, sealed).map_err(|reason| format!("Could not write the list of bundled downloads: {reason}"))
}

fn parse(text: &str) -> Option<Vec<Download>> {
    let mut lines = text.lines();
    let count: usize = lines.next()?.parse().ok()?;
    let mut downloads: Vec<Download> = Vec::new();
    let mut read = 0;

    for line in lines {
        read += 1;

        let mut columns = line.split(',');
        let (name, crc) = (columns.next()?, columns.next()?);
        let rest: Vec<&str> = columns.collect();

        if rest.first().is_some_and(|column| !column.contains(':')) {
            continue;
        }

        let (download, entry) = name.split_once('/')?;
        let crc = u32::from_str_radix(crc, 16).ok()?;
        let pieces = rest
            .iter()
            .map(|column| {
                let (offset, length) = column.split_once(':')?;

                Some(Piece { offset: offset.parse().ok()?, length: length.parse().ok()? })
            })
            .collect::<Option<Vec<_>>>()?;

        let zip = format!("{download}{ZIP}");
        let size = pieces.iter().map(|piece| piece.length).sum();

        if downloads.last().is_none_or(|last| last.name != zip) {
            if downloads.iter().any(|held| held.name == zip) {
                return None;
            }

            downloads.push(Download { name: zip, entries: Vec::new() });
        }

        downloads.last_mut()?.entries.push(Entry { name: entry.to_string(), size, crc, pieces });
    }

    (read == count).then_some(downloads)
}

fn shelved(shelf: &Path) -> Vec<(PathBuf, Built)> {
    fs::read_dir(shelf)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .filter_map(|path| Built::open(&path).map(|built| (path, built)))
        .collect()
}

pub(super) fn held(shelf: &Path) -> HashSet<String> {
    shelved(shelf).iter().flat_map(|(_, built)| built.names().map(str::to_string).collect::<Vec<_>>()).collect()
}

fn sweep(shelf: &Path) {
    for path in fs::read_dir(shelf).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| !path.is_dir() || Built::open(path).is_none()) {
        let removed = if path.is_dir() { fs::remove_dir_all(&path) } else { fs::remove_file(&path) };

        match removed {
            Ok(()) => debug!(path = %path.display(), "Cleared something that is not a finished download bundle"),
            Err(reason) => warn!(path = %path.display(), reason = %reason, "Could not clear something that is not a finished download bundle"),
        }
    }
}

fn relocate(from: &Path, to: &Path) -> io::Result<()> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }

    let staged = hidden_temp(to);

    fs::copy(from, &staged)?;
    fs::rename(&staged, to)?;
    fs::remove_file(from)
}

pub(super) fn build(fetched: &Path, names: &[&str], shelf: &Path, key: &str, work: &Path, log: &impl Fn(String)) -> Result<Built, String> {
    let into = shelf.join(key);

    sweep(shelf);

    let mut kept = shelved(shelf);

    if let Some(index) = kept.iter().position(|(dir, built)| *dir == into && built.names().eq(names.iter().copied())) {
        debug!(path = %into.display(), "The bundled downloads are current, reusing them");
        log(format!("Reusing the bundled downloads for {key}"));
        return Ok(kept.swap_remove(index).1);
    }

    let failed = |reason: String| {
        error!(path = %into.display(), reason = %reason, "Could not bundle the downloads");
        reason
    };

    if let Some(name) = names.iter().find(|name| !name.strip_suffix(ZIP).is_some_and(|stem| listable(stem) && !stem.contains('/'))) {
        return Err(failed(format!("The download {name:?} cannot be named in the bundle's list")));
    }

    kept.sort_by_key(|(dir, _)| *dir != into);

    let source = |name: &str| kept.iter().find(|(_, built)| built.names().any(|held| held == name)).map(|(_, built)| built);
    let reused = names.iter().filter(|name| source(name).is_some()).count();
    let (pack, list) = (work.join(format!("{SERVER_LOCAL}{PACK}")), work.join(format!("{SERVER_LOCAL}{LIST}")));

    fs::create_dir_all(work).map_err(|reason| failed(format!("Could not create {}: {reason}", work.display())))?;

    let file = File::create(&pack).map_err(|reason| failed(format!("Could not create the download store: {reason}")))?;
    let mut store = Store { writer: BufWriter::with_capacity(BUFFER, file), seen: HashMap::new(), written: 0, read: 0 };
    let mut downloads = Vec::with_capacity(names.len());
    let step = (names.len() / STEPS).max(1);

    info!(key, downloads = names.len(), reused, "Bundling the downloads");
    log(format!("Packing {} downloads for {key} without repeats, {reused} from bundles already kept", names.len()));

    for (index, name) in names.iter().enumerate() {
        let entries = match source(name) {
            Some(built) => {
                let damaged = |reason: String| format!("The bundled {name} is damaged ({reason}). Delete {} so it downloads again", into.display());

                built.payload(name).map_err(damaged).and_then(|mut payload| recipe(&mut payload, &damaged, &mut store))
            }
            None => {
                let damaged = |reason: String| format!("The downloaded {name} is damaged ({reason})");

                File::open(fetched.join(name))
                    .map_err(|reason| reason.to_string())
                    .and_then(|file| ZipArchive::new(file).map_err(|reason| reason.to_string()))
                    .map_err(damaged)
                    .and_then(|mut archive| recipe(&mut archive, &damaged, &mut store))
            }
        }
        .map_err(failed)?;

        if entries.is_empty() {
            return Err(failed(format!("The download {name} holds no files, which the bundle's list cannot name")));
        }

        downloads.push(Download { name: (*name).to_string(), entries });

        if (index + 1) % step == 0 {
            log(format!("Packed {} of {} downloads", index + 1, names.len()));
        }
    }

    let Store { writer, seen, written, read } = store;

    writer.into_inner().map_err(|reason| failed(format!("Could not write the download store: {}", reason.error())))?;
    drop(kept);

    let reader = Reader::open(&pack, written, None).map_err(|reason| failed(format!("Could not read the download store back: {reason}")))?;

    seal(&downloads, &reader, &list).map_err(failed)?;
    drop(reader);

    match fs::remove_dir_all(&into) {
        Err(reason) if reason.kind() != ErrorKind::NotFound => return Err(failed(format!("Could not replace the old bundle: {reason}"))),
        _ => {}
    }

    fs::create_dir_all(&into).map_err(|reason| failed(format!("Could not create {}: {reason}", into.display())))?;

    for path in [&pack, &list] {
        let Some(name) = path.file_name() else { continue; };

        relocate(path, &into.join(name)).map_err(|reason| failed(format!("Could not put the bundle in the mod's cache: {reason}")))?;
    }

    info!(read, written, pieces = seen.len(), "Bundled the downloads");
    log(format!("Bundled downloads take {} MB, down from {} MB", written / MEGABYTE, read / MEGABYTE));

    Built::open(&into).ok_or_else(|| failed("The bundle in the mod's cache does not read back".to_string()))
}

fn recipe(archive: &mut impl Archive, damaged: &impl Fn(String) -> String, store: &mut Store) -> Result<Vec<Entry>, String> {
    let mut entries = Vec::with_capacity(archive.entries());

    for index in 0..archive.entries() {
        let (name, crc, bytes) = archive.entry(index).map_err(damaged)?;

        if !listable(&name) {
            return Err(damaged(format!("a file name cannot be named in the bundle's list: {name:?}")));
        }

        let cuts = match name.strip_suffix(PACK) {
            Some(stem) => listed(archive, stem, bytes.len()),
            None => None,
        };

        let mut pieces: Vec<Piece> = Vec::new();

        for (start, end) in cuts.unwrap_or_else(|| vec![(0, bytes.len())]) {
            if start == end {
                continue;
            }

            let piece = store.keep(&bytes[start..end])?;

            match pieces.last_mut() {
                Some(last) if last.offset + last.length == piece.offset => last.length += piece.length,
                _ => pieces.push(piece),
            }
        }

        entries.push(Entry { name, size: bytes.len() as u64, crc, pieces });
    }

    Ok(entries)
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

    fn text(list: &Path) -> String {
        cryptology::decrypt_list(&fs::read(list).expect("list")).expect("text")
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

        build(&cache, &["a.zip", "b.zip"], &shelf, "en-1", &root.join("work-1"), &quiet).expect("first version");
        fs::remove_file(cache.join("a.zip")).expect("drop a");
        fs::remove_file(cache.join("b.zip")).expect("drop b");

        let second = build(&cache, &["a.zip", "b.zip", "c.zip"], &shelf, "en-2", &root.join("work-2"), &quiet).expect("second version");
        let added = second.payload("c.zip").expect("payload").read("three").expect("read");

        downloads(&cache);
        build(&cache, &["a.zip", "b.zip", "c.zip"], &root.join("fresh"), "en-2", &root.join("work-3"), &quiet).expect("fresh");

        let kept = snapshot(&shelf.join("en-2"));
        let fresh = snapshot(&root.join("fresh").join("en-2"));
        let versions = fs::read_dir(&shelf).expect("shelf").count();
        let listed = text(&shelf.join("en-2").join(format!("{SERVER_LOCAL}{LIST}")));
        let _ = fs::remove_dir_all(&root);

        assert_eq!(kept, fresh);
        assert_eq!(versions, 2);
        assert_eq!(added.as_deref(), Some(&b"new in c"[..]));
        let crc = |bytes: &[u8]| {
            let mut crc = Crc::new();
            crc.update(bytes);
            crc.sum()
        };
        let (one, two, three) = (crc(b"shared bytes"), crc(b"only in a"), crc(b"new in c"));

        assert_eq!(listed, format!("5\na/one,{one:08x},0:12\na/two,{two:08x},12:9\nb/one,{one:08x},0:12\nc/three,{three:08x},21:8\nc/one,{one:08x},0:12\n"));
    }

    // The list's plain lines are what lets the game-data importer read server files out of an APK,
    // so each one has to land on its file's bytes in the store.
    #[test]
    fn every_packed_file_gets_a_plain_line_pointing_into_the_store() {
        let root = env::temp_dir().join(format!("hagane-files-{}", process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("root");

        let pack = [[1u8; 16], [2u8; 16]].concat();
        let list = cryptology::seal_list("2\nx.csv,0,16\ny.csv,16,16\n", ListKey::Server).expect("list");

        zip(&root.join("d.zip"), &[("note", b"spare"), ("p.pack", &pack), ("p.list", &list)]);

        let built = build(&root, &["d.zip"], &root.join("kept"), "en-1", &root.join("work"), &|_| {}).expect("built");
        let store = fs::read(&built.pack).expect("store");
        let listed = text(&built.list);
        let _ = fs::remove_dir_all(&root);

        let plain: Vec<PackEntry> = PackEntry::parse(&listed);
        let names: Vec<&str> = plain.iter().map(|entry| entry.name.as_str()).collect();

        assert_eq!(names, ["x.csv", "y.csv"]);

        for (entry, fill) in plain.iter().zip([1u8, 2]) {
            let start = entry.offset as usize;
            assert_eq!(store[start..start + entry.size], [fill; 16]);
        }
    }

    #[test]
    fn only_a_list_that_covers_the_whole_pack_splits_it() {
        assert_eq!(tiles(&[item(16, 8), item(0, 16)], 24), Some(vec![(0, 16), (16, 24)]));
        assert_eq!(tiles(&[item(0, 16), item(20, 4)], 24), None);
        assert_eq!(tiles(&[item(0, 16)], 24), None);
    }

    // The cached pack is never touched: an edit goes to a tail the APK writer adds on, and the new list
    // points the edited pack at it while every other line stays as it was.
    #[test]
    fn an_edit_goes_to_a_tail_and_relists_only_its_pack() {
        let root = env::temp_dir().join(format!("hagane-amend-{}", process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("root");

        let pack = root.join(format!("{SERVER_LOCAL}{PACK}"));
        fs::write(&pack, b"0123456789").expect("store");

        let entry = |name: &str, size: u64, crc: u32, pieces: Vec<Piece>| Entry { name: name.to_string(), size, crc, pieces };
        let built = Built {
            pack: pack.clone(),
            list: root.join(format!("{SERVER_LOCAL}{LIST}")),
            length: 10,
            downloads: vec![Download {
                name: "z.zip".to_string(),
                entries: vec![
                    entry("a.pack", 6, 0xaaaa, vec![Piece { offset: 0, length: 6 }]),
                    entry("a.list", 4, 0xbbbb, vec![Piece { offset: 6, length: 4 }]),
                    entry("note", 1, 0xcccc, vec![Piece { offset: 2, length: 1 }]),
                ],
            }],
        };

        let mut crc = Crc::new();
        crc.update(b"LIST");

        let amend = Amend {
            zip: "z.zip".to_string(),
            pack: "a.pack".to_string(),
            tail: b"TAIL".to_vec(),
            pack_size: 10,
            pack_crc: 0x1234,
            list: "a.list".to_string(),
            listed: b"LIST".to_vec(),
            list_crc: crc.sum(),
        };

        let shipped = built.finish(&[amend], &root.join("out"), &|_| {}).expect("finished");
        let store = fs::read(&pack).expect("store");
        let (_, tail) = shipped.tail.expect("tail");
        let added = fs::read(&tail).expect("tail");
        let listed = text(&shipped.extra[1].1);
        let _ = fs::remove_dir_all(&root);

        assert_eq!(store, b"0123456789");
        assert_eq!(added, b"TAILLIST");
        assert_eq!(listed, format!("3\nz/a.pack,00001234,0:6,10:4\nz/a.list,{:08x},14:4\nz/note,0000cccc,2:1\n", crc.sum()));
    }

    // A repeated piece is written once and both entries point at it.
    #[test]
    fn a_repeated_piece_is_kept_once() {
        let root = env::temp_dir().join(format!("hagane-store-{}", process::id()));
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
