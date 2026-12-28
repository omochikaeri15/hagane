use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use codex::downloads;
use codex::pack::cryptology::{self, Decrypted, Keys, ListKey, PackEntry, PackType};
use flate2::Crc;
use tracing::{debug, error, info, warn};
use zip::ZipArchive;
use zip::result::ZipError;

use crate::common::system::console;
use crate::domains::mods::FILES;
use crate::systems::apk::patch::Edit;
use crate::systems::apk::placement;

use super::lines;
use super::store::{Amend, Built};
use super::{PATCH_LOCAL, SERVER_LOCAL};

const ASSETS: &str = "assets/";
const LIST: &str = ".list";
const PACK: &str = ".pack";
const ZIP: &str = ".zip";
const EMPTY_LIST: &str = "0\n";
const ALIGN: u64 = 16;
const BLOCK: usize = 1 << 20;

pub(super) enum Source<'a> {
    File(PathBuf),
    Edits(Vec<&'a Edit>),
}

pub(super) struct Order<'a> {
    pub(super) own: &'a str,
    pub(super) editable: bool,
    pub(super) cipher: &'a ([u8; 16], [u8; 16]),
    pub(super) unlisted: &'a BTreeSet<String>,
    pub(super) elsewhere: &'a [String],
    pub(super) languages: Option<&'a [&'a str]>,
    pub(super) cull: bool,
}

#[derive(Default)]
pub(super) struct Edited {
    pub(super) extra: Vec<(String, PathBuf)>,
    pub(super) amends: Vec<Amend>,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Home {
    Local(String),
    Payload(String, String),
}

struct Listing {
    text: String,
    key: ListKey,
    entries: Vec<PackEntry>,
}

type Planned<'a> = Vec<(&'a str, &'a Source<'a>)>;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    Download(usize),
    Local,
    Own,
}

type Dropped<'a> = BTreeMap<&'a Home, BTreeSet<&'a str>>;
type Copies<'a> = HashMap<(Option<&'a str>, &'a str), Vec<(&'a Home, Rank)>>;

struct Work<'a> {
    stem: &'a str,
    listing: &'a Listing,
    planned: &'a [(&'a str, &'a Source<'a>)],
    dropped: Option<&'a BTreeSet<&'a str>>,
}

struct Local<'a> {
    stem: &'a str,
    listing: Option<&'a Listing>,
    planned: &'a [(&'a str, &'a Source<'a>)],
    appended: &'a [(&'a str, &'a Path)],
    dropped: Option<&'a BTreeSet<&'a str>>,
}

fn shown(names: impl Iterator<Item = impl AsRef<str>>) -> usize {
    names.filter(|name| !name.as_ref().starts_with('.')).count()
}

pub(super) fn run(
    apk: &Path,
    order: &Order<'_>,
    wanted: &BTreeMap<String, Source<'_>>,
    keys: &Keys,
    bundled: Option<&Built>,
    into: &Path,
    log: &impl Fn(String),
) -> Result<Edited, String> {
    let mut archive = lines::open(apk)?;
    let mut listings: BTreeMap<Home, Listing> = BTreeMap::new();
    let prune = order.cull && order.languages.is_some() && bundled.is_some();

    index_local(&mut archive, order, order.editable || prune, &mut listings)?;

    if (order.editable || prune)
        && let Some(bundled) = bundled
    {
        index_payloads(bundled, &mut listings);
    }

    let dropped = if prune { older(&listings, order.own) } else { Dropped::new() };
    let pruned: usize = dropped.values().map(BTreeSet::len).sum();

    if pruned > 0 {
        info!(copies = pruned, packs = dropped.len(), "Leaving the game's older copies of a file out of its pack lists");
        log(console::info(format!("{pruned} older file copies left out")));
    }

    let mut homes: HashMap<&str, BTreeSet<&Home>> = HashMap::new();

    for (home, listing) in listings.iter().filter(|(home, _)| reaches(order, home)) {
        let gone = dropped.get(home);

        for entry in listing.entries.iter().filter(|entry| gone.is_none_or(|gone| !gone.contains(entry.name.as_str()))) {
            homes.entry(entry.name.as_str()).or_default().insert(home);
        }
    }

    let mut plans: BTreeMap<&Home, Planned<'_>> = BTreeMap::new();
    let mut appended: Vec<(&str, &Path)> = Vec::new();
    let mut located: BTreeSet<String> = order.elsewhere.iter().cloned().collect();

    for (name, source) in wanted {
        let listed = !order.unlisted.contains(name);

        let held = homes.get(name.as_str());
        let found: Vec<&Home> = held
            .into_iter()
            .flatten()
            .copied()
            .filter(|home| matches!(source, Source::File(_)) || covers(order.languages, home))
            .collect();

        match (found.is_empty(), source) {
            (false, _) => {
                for home in found {
                    plans.entry(home).or_default().push((name.as_str(), source));

                    if listed {
                        located.insert(location(home, name));
                    }
                }
            }
            (true, Source::File(path)) => {
                appended.push((name.as_str(), path.as_path()));

                if listed {
                    located.insert(format!("{ASSETS}{}{PACK}/{name}", order.own));
                }
            }
            (true, Source::Edits(_)) if held.is_some() => {
                error!(file = %name, languages = ?order.languages, "An edited file is in none of the bundled languages' packs");
                return Err(format!("The patch edits {name}, which no pack of its bundled languages holds"));
            }
            (true, Source::Edits(_)) => {
                error!(file = %name, "An edited file is in none of the game's packs");
                return Err(format!("The patch edits {name}, which is not in this game's data"));
            }
        }
    }

    let added = shown(appended.iter().map(|(name, _)| *name));

    if added > 0 {
        info!(files = added, pack = order.own, "Mod files no pack lists are added to the APK's own pack");
        log(console::info(format!("{added} files added to {}{PACK}", order.own)));
    }

    fs::create_dir_all(into).map_err(|reason| format!("Could not create {}: {reason}", into.display()))?;

    let manifest = into.join(FILES);
    let text: String = located.iter().map(|path| format!("{path}\n")).collect();

    fs::write(&manifest, text).map_err(|reason| {
        error!(path = %manifest.display(), reason = %reason, "Could not write the list of changed files");
        format!("Could not write the list of changed files: {reason}")
    })?;
    appended.push((FILES, manifest.as_path()));

    let touched: BTreeSet<&Home> = plans.keys().chain(dropped.keys()).copied().collect();
    let mut stems: BTreeSet<&str> = touched
        .iter()
        .filter_map(|home| match home {
            Home::Local(stem) => Some(stem.as_str()),
            Home::Payload(..) => None,
        })
        .collect();

    stems.insert(order.own);

    let mut edited = Edited::default();
    let steps = console::Steps::new(stems.len(), console::STEPS);

    for (index, stem) in stems.into_iter().enumerate() {
        let home = Home::Local(stem.to_string());
        let local = Local {
            stem,
            listing: listings.get(&home),
            planned: plans.get(&home).map_or(&[][..], Vec::as_slice),
            appended: if stem == order.own { appended.as_slice() } else { &[] },
            dropped: dropped.get(&home),
        };
        let (pack, list) = rebuild_local(&mut archive, &local, order.cipher, keys, &into.join("packs"))?;

        edited.extra.extend([(format!("{ASSETS}{stem}{PACK}"), pack), (format!("{ASSETS}{stem}{LIST}"), list)]);
        steps.reached(index + 1, || log(console::work(format!("Edited {} packs", index + 1))));
    }

    let mut payloads: BTreeMap<&str, Vec<Work<'_>>> = BTreeMap::new();

    for home in touched {
        if let Home::Payload(zip, stem) = home
            && let Some(listing) = listings.get(home) {
            let planned = plans.get(home).map_or(&[][..], Vec::as_slice);

            payloads.entry(zip.as_str()).or_default().push(Work { stem: stem.as_str(), listing, planned, dropped: dropped.get(home) });
        }
    }

    if let Some(bundled) = bundled {
        let mut downloads = 0;

        for zip in bundled.names() {
            if let Some(stems) = payloads.remove(zip) {
                edited.amends.extend(rework_payload(zip, bundled, &stems, keys)?);
                downloads += 1;
            }
        }

        if downloads > 0 {
            log(console::info(format!("{downloads} downloads edited")));
        }
    }

    Ok(edited)
}

fn stem(home: &Home) -> &str {
    match home {
        Home::Local(stem) => stem.as_str(),
        Home::Payload(zip, _) => zip.strip_suffix(ZIP).unwrap_or(zip),
    }
}

fn covers(languages: Option<&[&str]>, home: &Home) -> bool {
    languages.is_none_or(|languages| !lines::culled(languages, stem(home)))
}

fn reaches(order: &Order<'_>, home: &Home) -> bool {
    order.editable || matches!(home, Home::Local(stem) if stem == order.own)
}

fn older<'a>(listings: &'a BTreeMap<Home, Listing>, own: &str) -> Dropped<'a> {
    let mut copies = Copies::new();

    for (home, listing) in listings {
        let rank = match home {
            Home::Local(stem) if stem == own => Some(Rank::Own),
            Home::Local(_) => Some(Rank::Local),
            Home::Payload(zip, _) => downloads::position(zip).map(Rank::Download),
        };

        let Some(rank) = rank else {
            warn!(home = %stem(home), "A bundled download's name gives no place in the download table, so its files are kept as they are");
            continue;
        };

        let language = lines::language(stem(home));

        for entry in &listing.entries {
            copies.entry((language, entry.name.as_str())).or_default().push((home, rank));
        }
    }

    let mut dropped = Dropped::new();

    for ((_, name), held) in copies {
        let Some(newest) = held.iter().map(|(_, rank)| *rank).max() else { continue; };

        for (home, _) in held.into_iter().filter(|(_, rank)| *rank < newest) {
            dropped.entry(home).or_default().insert(name);
        }
    }

    dropped
}

fn location(home: &Home, name: &str) -> String {
    match home {
        Home::Local(stem) => format!("{ASSETS}{stem}{PACK}/{name}"),
        Home::Payload(..) => format!("{ASSETS}{SERVER_LOCAL}{PACK}/{name}"),
    }
}

fn listing(raw: &[u8]) -> Option<Listing> {
    let (text, key) = cryptology::open_list(raw).ok()?;
    let entries = PackEntry::parse(&text);

    Some(Listing { text, key, entries })
}

fn index_local(archive: &mut ZipArchive<File>, order: &Order<'_>, every: bool, listings: &mut BTreeMap<Home, Listing>) -> Result<(), String> {
    let stems: Vec<String> = archive
        .file_names()
        .filter_map(|entry| entry.strip_prefix(ASSETS)?.strip_suffix(LIST))
        .filter(|stem| !stem.contains('/') && ![SERVER_LOCAL, PATCH_LOCAL].contains(stem) && (every || *stem == order.own))
        .filter(|stem| !(order.cull && order.languages.is_some_and(|languages| lines::culled(languages, stem))))
        .map(str::to_string)
        .collect();

    for stem in stems {
        if archive.index_for_name(&format!("{ASSETS}{stem}{PACK}")).is_none() {
            continue;
        }

        match lines::entry(archive, &format!("{ASSETS}{stem}{LIST}"))?.and_then(|raw| listing(&raw)) {
            Some(found) => {
                listings.insert(Home::Local(stem), found);
            }
            None => debug!(pack = %stem, "Skipping a pack list that does not decrypt"),
        }
    }

    Ok(())
}

fn index_payloads(bundled: &Built, listings: &mut BTreeMap<Home, Listing>) {
    for zip in bundled.names() {
        let Ok(payload) = bundled.payload(zip).inspect_err(|reason| debug!(zip, reason = %reason, "A bundled download cannot be opened to read its lists")) else {
            continue;
        };

        for stem in payload.names().filter_map(|entry| entry.strip_suffix(LIST)) {
            if !payload.holds(&format!("{stem}{PACK}")) {
                continue;
            }

            let Some(found) = payload.read(&format!("{stem}{LIST}")).ok().flatten().and_then(|raw| listing(&raw)) else {
                debug!(zip, pack = %stem, "Skipping a download's pack list that does not decrypt");
                continue;
            };

            listings.insert(Home::Payload(zip.to_string(), stem.to_string()), found);
        }
    }
}

fn rebuild_local(archive: &mut ZipArchive<File>, local: &Local<'_>, cipher: &([u8; 16], [u8; 16]), keys: &Keys, into: &Path) -> Result<(PathBuf, PathBuf), String> {
    let Local { stem, listing, planned, appended, dropped } = *local;

    let failed = |reason: String| {
        error!(pack = stem, reason = %reason, "Could not edit a pack in place");
        format!("Could not edit the game's {stem} pack: {reason}")
    };

    fs::create_dir_all(into).map_err(|reason| failed(reason.to_string()))?;

    let pack = into.join(format!("{stem}{PACK}"));
    let mut out = BufWriter::new(File::create(&pack).map_err(|reason| failed(reason.to_string()))?);

    let (length, ranges, grabbed) = match archive.by_name(&format!("{ASSETS}{stem}{PACK}")) {
        Ok(mut entry) => {
            let length = entry.size();
            let ranges = grabs(listing, planned, length);
            let grabbed = copy_prefix(&mut entry, &mut out, length, &ranges).map_err(|reason| failed(reason.to_string()))?;

            (length, ranges, grabbed)
        }
        Err(ZipError::FileNotFound) => (0, Vec::new(), Vec::new()),
        Err(reason) => return Err(failed(reason.to_string())),
    };

    let empty = Listing { text: EMPTY_LIST.to_string(), key: ListKey::Pack, entries: Vec::new() };
    let listing = listing.unwrap_or(&empty);
    let originals: HashMap<&str, &[u8]> = ranges.iter().zip(&grabbed).map(|((name, _, _), bytes)| (*name, bytes.as_slice())).collect();
    let reworked = Rework { label: stem, raw: lines::raw(stem), base: length, listing, planned, appended, dropped, cipher: Some(cipher) };
    let (tail, sealed) = rework(&reworked, &originals, keys).map_err(failed)?;
    let list = into.join(format!("{stem}{LIST}"));

    out.write_all(&tail).map_err(|reason| failed(reason.to_string()))?;
    out.flush().map_err(|reason| failed(reason.to_string()))?;
    fs::write(&list, sealed).map_err(|reason| failed(reason.to_string()))?;

    debug!(pack = stem, edited = planned.len(), added = appended.len(), "Edited a pack in place");

    Ok((pack, list))
}

fn grabs<'a>(listing: Option<&Listing>, planned: &[(&'a str, &Source<'_>)], length: u64) -> Vec<(&'a str, u64, usize)> {
    let Some(listing) = listing else {
        return Vec::new();
    };

    planned
        .iter()
        .filter_map(|(name, _)| {
            let entry = listing.entries.iter().find(|entry| entry.name == *name)?;
            let size = (entry.aligned_size() as u64).min(length.saturating_sub(entry.offset));

            Some((*name, entry.offset, usize::try_from(size).ok()?))
        })
        .collect()
}

fn copy_prefix(reader: &mut impl Read, out: &mut impl Write, length: u64, ranges: &[(&str, u64, usize)]) -> io::Result<Vec<Vec<u8>>> {
    let mut grabbed: Vec<Vec<u8>> = ranges.iter().map(|(_, _, size)| Vec::with_capacity(*size)).collect();
    let mut buffer = vec![0u8; BLOCK];
    let mut at = 0u64;

    while at < length {
        let want = usize::try_from((length - at).min(BLOCK as u64)).unwrap_or(BLOCK);
        let read = reader.read(&mut buffer[..want])?;

        if read == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the pack is shorter than its entry says"));
        }

        let block = &buffer[..read];
        let end = at + read as u64;

        out.write_all(block)?;

        for ((_, start, size), held) in ranges.iter().zip(&mut grabbed) {
            let (from, to) = ((*start).max(at), (start + *size as u64).min(end));

            if from < to {
                held.extend_from_slice(&block[usize::try_from(from - at).unwrap_or(0)..usize::try_from(to - at).unwrap_or(0)]);
            }
        }

        at = end;
    }

    Ok(grabbed)
}

struct Rework<'a> {
    label: &'a str,
    raw: bool,
    base: u64,
    listing: &'a Listing,
    planned: &'a [(&'a str, &'a Source<'a>)],
    appended: &'a [(&'a str, &'a Path)],
    dropped: Option<&'a BTreeSet<&'a str>>,
    cipher: Option<&'a ([u8; 16], [u8; 16])>,
}

fn place(tail: &mut Vec<u8>, base: u64, sealed: Vec<u8>) -> u64 {
    tail.resize(usize::try_from((base + tail.len() as u64).next_multiple_of(ALIGN) - base).unwrap_or(tail.len()), 0);

    let at = base + tail.len() as u64;

    tail.extend(sealed);
    at
}

fn rework(work: &Rework<'_>, originals: &HashMap<&str, &[u8]>, keys: &Keys) -> Result<(Vec<u8>, Vec<u8>), String> {
    let mut tail = Vec::new();
    let mut moved: HashMap<&str, (u64, usize)> = HashMap::new();

    for (name, source) in work.planned {
        let (Some(entry), Some(chunk)) = (work.listing.entries.iter().find(|entry| entry.name == *name), originals.get(name)) else {
            continue;
        };

        let (mut plain, origin) = cryptology::decrypt_chunk(chunk, name, keys);
        plain.truncate(entry.size);

        if origin == Decrypted::Passthrough && !work.raw {
            return Err(format!("{name} does not decrypt. Check the keys"));
        }

        let content = match source {
            Source::File(path) => fs::read(path).map_err(|reason| format!("could not read the mod's {name}: {reason}"))?,
            Source::Edits(edits) => edits
                .iter()
                .try_fold(plain, |bytes, edit| placement::edit(&bytes, edit))
                .map_err(|reason| format!("the patch cannot edit {name}: {reason}"))?,
        };

        let sealed = cryptology::seal_chunk(&content, origin, keys).map_err(|reason| format!("could not encrypt {name}: {reason}"))?;
        let size = sealed.len();

        moved.insert(name, (place(&mut tail, work.base, sealed), size));
    }

    let mut added = Vec::new();

    for (name, path) in work.appended {
        let content = fs::read(path).map_err(|reason| format!("could not read the mod's {name}: {reason}"))?;
        let (key, iv) = work.cipher.ok_or_else(|| format!("{name} has no pack to go to"))?;
        let sealed = cryptology::encrypt_chunk(&content, PackType::Standard, Some(key), Some(iv)).map_err(|reason| format!("could not encrypt {name}: {reason}"))?;
        let size = sealed.len();
        let at = place(&mut tail, work.base, sealed);

        if work.listing.entries.iter().any(|entry| entry.name == *name) {
            moved.insert(name, (at, size));
        } else {
            added.push((*name, at, size));
        }
    }

    let mut text = PackEntry::relist(&work.listing.text, |name| moved.get(name).copied());

    if !added.is_empty() {
        text = recount(&text, |count| count + added.len());

        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }

        for (name, at, size) in added {
            let _ = writeln!(text, "{name},{at},{size}");
        }
    }

    if let Some(dropped) = work.dropped {
        text = without(&text, dropped);
    }

    let sealed = cryptology::seal_list(&text, work.listing.key).map_err(|reason| format!("could not encrypt the list of {}: {reason}", work.label))?;

    Ok((tail, sealed))
}

fn recount(text: &str, change: impl FnOnce(usize) -> usize) -> String {
    let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
    let body = first.trim_end_matches('\r');

    match body.trim().parse::<usize>() {
        Ok(count) => format!("{}{}\n{rest}", change(count), &first[body.len()..]),
        Err(_) => text.to_string(),
    }
}

fn without(text: &str, dropped: &BTreeSet<&str>) -> String {
    let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
    let mut kept = String::with_capacity(rest.len());
    let mut removed = 0;

    for line in rest.split_inclusive('\n') {
        if line.split(',').next().is_some_and(|name| dropped.contains(name)) {
            removed += 1;
        } else {
            kept.push_str(line);
        }
    }

    recount(&format!("{first}\n{kept}"), |count| count.saturating_sub(removed))
}

fn rework_payload(zip: &str, bundled: &Built, stems: &[Work<'_>], keys: &Keys) -> Result<Vec<Amend>, String> {
    let failed = |reason: String| {
        error!(zip, reason = %reason, "Could not edit a bundled download in place");
        format!("Could not edit the bundled download {zip}: {reason}")
    };

    let payload = bundled.payload(zip).map_err(failed)?;
    let mut amends = Vec::new();

    for Work { stem, listing, planned, dropped } in stems {
        let pack_name = format!("{stem}{PACK}");
        let pack = payload.read(&pack_name).map_err(failed)?.ok_or_else(|| failed(format!("{pack_name} is missing")))?;
        let originals: HashMap<&str, &[u8]> = planned
            .iter()
            .filter_map(|(name, _)| {
                let entry = listing.entries.iter().find(|entry| entry.name == *name)?;
                let start = usize::try_from(entry.offset).ok()?;

                Some((*name, pack.get(start..(start + entry.aligned_size()).min(pack.len()))?))
            })
            .collect();

        let work = Rework { label: stem, raw: lines::raw(stem), base: pack.len() as u64, listing, planned, appended: &[], dropped: *dropped, cipher: None };
        let (tail, listed) = rework(&work, &originals, keys).map_err(failed)?;

        let mut pack_crc = Crc::new();
        pack_crc.update(&pack);
        pack_crc.update(&tail);

        let mut list_crc = Crc::new();
        list_crc.update(&listed);

        debug!(zip, pack = stem, files = planned.len(), "Edited a bundled download's pack in place");

        amends.push(Amend {
            zip: zip.to_string(),
            pack: pack_name,
            pack_size: (pack.len() + tail.len()) as u64,
            pack_crc: pack_crc.sum(),
            tail,
            list: format!("{stem}{LIST}"),
            listed,
            list_crc: list_crc.sum(),
        });
    }

    Ok(amends)
}

#[cfg(test)]
mod tests {
    use codex::common::Region;
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    use super::*;

    const KEY_HEX: &str = "0123456789abcdef0123456789abcdef";
    const IV_HEX: &str = "fedcba9876543210fedcba9876543210";

    fn keys() -> Keys {
        Keys::parse(&[(Region::En, KEY_HEX, IV_HEX)]).expect("keys")
    }

    fn cipher() -> ([u8; 16], [u8; 16]) {
        let key: [u8; 16] = hex::decode(KEY_HEX).expect("key").try_into().expect("key");
        let iv: [u8; 16] = hex::decode(IV_HEX).expect("iv").try_into().expect("iv");

        (key, iv)
    }

    fn pack(files: &[(&str, &[u8])], origin: Decrypted) -> (Vec<u8>, Vec<u8>) {
        let mut bytes = Vec::new();
        let mut text = format!("{}\n", files.len());

        for (name, content) in files {
            let sealed = cryptology::seal_chunk(content, origin, &keys()).expect("sealed");
            let _ = writeln!(text, "{name},{},{}", bytes.len(), sealed.len());
            bytes.extend(sealed);
        }

        (bytes, cryptology::seal_list(&text, ListKey::Pack).expect("list"))
    }

    fn apk(path: &Path, entries: &[(String, Vec<u8>)]) {
        let mut writer = ZipWriter::new(File::create(path).expect("apk"));
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);

        for (name, bytes) in entries {
            writer.start_file(name.as_str(), stored).expect("entry");
            writer.write_all(bytes).expect("bytes");
        }

        writer.finish().expect("finished");
    }

    fn read(apk: &Path, stem: &str) -> BTreeMap<String, Vec<u8>> {
        let mut archive = lines::open(apk).expect("open");
        let list = lines::entry(&mut archive, &format!("{ASSETS}{stem}{LIST}")).expect("list").expect("list");
        let pack = lines::entry(&mut archive, &format!("{ASSETS}{stem}{PACK}")).expect("pack").expect("pack");

        PackEntry::parse(cryptology::decrypt_list(&list).expect("text"))
            .into_iter()
            .map(|entry| {
                let start = entry.offset as usize;
                let chunk = &pack[start..(start + entry.aligned_size()).min(pack.len())];
                let (mut bytes, _) = cryptology::decrypt_chunk(chunk, &entry.name, &keys());

                bytes.truncate(entry.size);
                (entry.name, bytes)
            })
            .collect()
    }

    // Writes the result of an export over the APK it came from, the way the APK builder would.
    fn rebuilt(from: &Path, to: &Path, edited: &Edited) {
        let mut archive = lines::open(from).expect("open");
        let names: Vec<String> = archive.file_names().map(str::to_string).collect();
        let mut entries: BTreeMap<String, Vec<u8>> = BTreeMap::new();

        for name in &names {
            entries.insert(name.clone(), lines::entry(&mut archive, name).expect("entry").expect("entry"));
        }

        for (name, path) in &edited.extra {
            entries.insert(name.clone(), fs::read(path).expect("extra"));
        }

        apk(to, &entries.into_iter().collect::<Vec<_>>());
    }

    #[test]
    fn a_mod_lands_in_every_copy_and_downloadlocal_keeps_what_it_had() {
        let root = std::env::temp_dir().join(format!("hagane-inplace-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("root");

        let (data, data_list) = pack(&[("unit001.csv", b"1,2,3\n"), ("text.tsv", b"row\tEnglish\n")], Decrypted::Regional(Region::En));
        let (french, french_list) = pack(&[("text.tsv", b"row\tFrancais\n")], Decrypted::Regional(Region::En));
        let (own, own_list) = pack(&[("unit001.csv", b"stale\n"), ("kept.csv", b"shipped\n")], Decrypted::Regional(Region::En));
        let original = root.join("original.apk");

        apk(&original, &[
            ("assets/DataLocal.pack".into(), data.clone()),
            ("assets/DataLocal.list".into(), data_list),
            ("assets/resLocal_fr.pack".into(), french),
            ("assets/resLocal_fr.list".into(), french_list),
            ("assets/DownloadLocal.pack".into(), own),
            ("assets/DownloadLocal.list".into(), own_list),
        ]);

        let modded = root.join("unit001.csv");
        let loose = root.join("event.tsv");
        fs::write(&modded, "9,9,9\n").expect("mod file");
        fs::write(&loose, "schedule\n").expect("mod file");

        let edit = Edit { file: "text.tsv".to_string(), key: b"row".to_vec(), column: 1, value: b"Patched".to_vec(), separator: b'\t' };
        let wanted = BTreeMap::from([
            ("unit001.csv".to_string(), Source::File(modded)),
            ("event.tsv".to_string(), Source::File(loose)),
            ("text.tsv".to_string(), Source::Edits(vec![&edit])),
        ]);
        let unlisted = BTreeSet::from(["text.tsv".to_string()]);
        let elsewhere = ["res/drawable-xxxhdpi/icon.png".to_string()];
        let cipher = cipher();
        let order = Order { own: "DownloadLocal", editable: true, cipher: &cipher, unlisted: &unlisted, elsewhere: &elsewhere, languages: None, cull: false };

        let edited = run(&original, &order, &wanted, &keys(), None, &root.join("work"), &|_| {}).expect("edited");
        let patched = root.join("patched.apk");
        rebuilt(&original, &patched, &edited);

        let data_after = read(&patched, "DataLocal");
        let own_after = read(&patched, "DownloadLocal");

        // Every pack holding a file gets the mod's copy, the APK's own pack included, and the rest of it stays.
        assert_eq!(data_after["unit001.csv"], b"9,9,9\n");
        assert_eq!(own_after["unit001.csv"], b"9,9,9\n");
        assert_eq!(own_after["kept.csv"], b"shipped\n");
        assert_eq!(own_after["event.tsv"], b"schedule\n");
        assert_eq!(read(&patched, "resLocal_fr")["text.tsv"], b"row\tPatched\n");

        // The list of changed files names where the mod's own files went, never what the patch made.
        let listed = String::from_utf8(own_after[FILES].clone()).expect("text");
        let paths: Vec<&str> = listed.lines().collect();

        assert_eq!(paths, [
            "assets/DataLocal.pack/unit001.csv",
            "assets/DownloadLocal.pack/event.tsv",
            "assets/DownloadLocal.pack/unit001.csv",
            "res/drawable-xxxhdpi/icon.png",
        ]);

        // The original bytes stay in front, so the new content only ever adds to a pack.
        let grown = lines::entry(&mut lines::open(&patched).expect("open"), "assets/DataLocal.pack").expect("pack").expect("pack");
        assert!(grown.starts_with(&data));

        let _ = fs::remove_dir_all(&root);
    }

    // The game keeps the first copy it loads: its own DownloadLocal, then its other packs, then the downloads from the
    // last in the table back. Every later copy leaves its list; a tie and another language's copy are left alone.
    #[test]
    fn only_the_copy_the_game_loads_first_stays_listed() {
        let listing = |names: &[&str]| Listing {
            text: String::new(),
            key: ListKey::Pack,
            entries: names.iter().map(|name| PackEntry { name: name.to_string(), offset: 0, size: 1 }).collect(),
        };
        let payload = |zip: &str| Home::Payload(zip.to_string(), "Pack".to_string());
        let listings = BTreeMap::from([
            (Home::Local("ImageDataLocal".to_string()), listing(&["logo.imgcut", "shared.png", "tied.png"])),
            (Home::Local("ImageLocal".to_string()), listing(&["tied.png"])),
            (Home::Local("DownloadLocal".to_string()), listing(&["shared.png"])),
            (payload("battlecatsen_100600_19_00.zip"), listing(&["logo.imgcut", "icon.png"])),
            (payload("battlecatsen_120100_43_00.zip"), listing(&["icon.png"])),
            (payload("battlecatsen_2_2.zip"), listing(&["old.png"])),
            (payload("battlecatsen_1_5.zip"), listing(&["old.png"])),
            (payload("battlecatsen_100600_19_00_fr.zip"), listing(&["logo.imgcut"])),
        ]);

        let dropped: BTreeMap<String, BTreeSet<&str>> = older(&listings, "DownloadLocal").into_iter().map(|(home, names)| (stem(home).to_string(), names)).collect();

        assert_eq!(
            dropped,
            BTreeMap::from([
                ("ImageDataLocal".to_string(), BTreeSet::from(["shared.png"])),
                ("battlecatsen_100600_19_00".to_string(), BTreeSet::from(["icon.png", "logo.imgcut"])),
                ("battlecatsen_2_2".to_string(), BTreeSet::from(["old.png"])),
            ])
        );
        assert_eq!(without("3\na,0,1\nb,16,2\nc,32,3\n", &BTreeSet::from(["b"])), "2\na,0,1\nc,32,3\n");
    }

    // A patch that bundles English only edits the English copy; French keeps its text, and an edit that
    // only a French pack could take refuses rather than landing nowhere.
    #[test]
    fn a_bundle_keeps_edits_in_its_own_languages() {
        let root = std::env::temp_dir().join(format!("hagane-languages-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("root");

        let (english, english_list) = pack(&[("text.tsv", b"row\tEnglish\n")], Decrypted::Regional(Region::En));
        let (french, french_list) = pack(&[("text.tsv", b"row\tFrancais\n"), ("only.tsv", b"row\tSeul\n")], Decrypted::Regional(Region::En));
        let original = root.join("original.apk");

        apk(&original, &[
            ("assets/DataLocal.pack".into(), english),
            ("assets/DataLocal.list".into(), english_list),
            ("assets/DataLocal_fr.pack".into(), french),
            ("assets/DataLocal_fr.list".into(), french_list),
        ]);

        let edit = Edit { file: "text.tsv".to_string(), key: b"row".to_vec(), column: 1, value: b"Patched".to_vec(), separator: b'\t' };
        let unlisted = BTreeSet::from(["text.tsv".to_string(), "only.tsv".to_string()]);
        let cipher = cipher();
        let order = Order { own: "DownloadLocal", editable: true, cipher: &cipher, unlisted: &unlisted, elsewhere: &[], languages: Some(&["en"]), cull: false };

        let wanted = BTreeMap::from([("text.tsv".to_string(), Source::Edits(vec![&edit]))]);
        let edited = run(&original, &order, &wanted, &keys(), None, &root.join("work"), &|_| {}).expect("edited");
        let patched = root.join("patched.apk");
        rebuilt(&original, &patched, &edited);

        let lone = Edit { file: "only.tsv".to_string(), ..edit.clone() };
        let refused = run(&original, &order, &BTreeMap::from([("only.tsv".to_string(), Source::Edits(vec![&lone]))]), &keys(), None, &root.join("refused"), &|_| {});

        // A culled pack leaves the APK, so not even the mod's own copy of a file may be written back into it.
        let modded = root.join("text.tsv");
        fs::write(&modded, "row\tMod\n").expect("mod file");

        let culling = Order { cull: true, ..order };
        let culled = run(&original, &culling, &BTreeMap::from([("text.tsv".to_string(), Source::File(modded))]), &keys(), None, &root.join("culled"), &|_| {}).expect("culled");
        let rewritten: Vec<&str> = culled.extra.iter().map(|(name, _)| name.as_str()).collect();

        assert_eq!(read(&patched, "DataLocal")["text.tsv"], b"row\tPatched\n");
        assert_eq!(read(&patched, "DataLocal_fr")["text.tsv"], b"row\tFrancais\n");
        assert!(refused.is_err_and(|reason| reason.contains("bundled languages")));
        assert!(rewritten.contains(&"assets/DataLocal.pack") && !rewritten.iter().any(|name| name.contains("DataLocal_fr")));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn without_an_editable_patch_only_downloadlocal_changes() {
        let root = std::env::temp_dir().join(format!("hagane-sealed-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("root");

        let (data, data_list) = pack(&[("unit001.csv", b"1,2,3\n")], Decrypted::Regional(Region::En));
        let original = root.join("original.apk");

        apk(&original, &[("assets/DataLocal.pack".into(), data), ("assets/DataLocal.list".into(), data_list)]);

        let modded = root.join("unit001.csv");
        fs::write(&modded, "9,9,9\n").expect("mod file");

        let wanted = BTreeMap::from([("unit001.csv".to_string(), Source::File(modded))]);
        let unlisted = BTreeSet::new();
        let cipher = cipher();
        let order = Order { own: "DownloadLocal", editable: false, cipher: &cipher, unlisted: &unlisted, elsewhere: &[], languages: None, cull: false };

        let edited = run(&original, &order, &wanted, &keys(), None, &root.join("work"), &|_| {}).expect("edited");
        let patched = root.join("patched.apk");
        rebuilt(&original, &patched, &edited);

        assert_eq!(read(&patched, "DataLocal")["unit001.csv"], b"1,2,3\n");
        assert_eq!(read(&patched, "DownloadLocal")["unit001.csv"], b"9,9,9\n");

        let _ = fs::remove_dir_all(&root);
    }
}
