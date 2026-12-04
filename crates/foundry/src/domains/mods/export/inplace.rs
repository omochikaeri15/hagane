use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use codex::pack::cryptology::{self, Decrypted, Keys, ListKey, PackEntry};
use flate2::Crc;
use tracing::{debug, error, info, warn};
use zip::ZipArchive;

use crate::systems::apk::patch::Edit;
use crate::systems::apk::placement;

use super::lines;
use super::store::{Amend, Built};

const ASSETS: &str = "assets/";
const LIST: &str = ".list";
const PACK: &str = ".pack";
const RECORDS: &str = "assets/hagane/";
const RECORD: &str = "packs";
const RECORD_HEAD: &str = "packs 1";
const ORIGINAL: &str = ".original";
const ALIGN: u64 = 16;
const BLOCK: usize = 1 << 20;

pub(super) enum Source<'a> {
    File(PathBuf),
    Edits(Vec<&'a Edit>),
}

#[derive(Default)]
pub(super) struct Edited {
    pub(super) extra: Vec<(String, PathBuf)>,
    pub(super) unlisted: Vec<PathBuf>,
    pub(super) placed: Vec<String>,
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

struct Original {
    length: u64,
    list: Vec<u8>,
}

type Planned<'a> = Vec<(&'a str, &'a Source<'a>)>;

struct Local<'a> {
    stem: &'a str,
    kept: Option<&'a Original>,
    listing: Option<&'a Listing>,
}

struct Work<'a> {
    stem: &'a str,
    listing: &'a Listing,
    planned: &'a [(&'a str, &'a Source<'a>)],
}

pub(super) fn is_record(entry: &str) -> bool {
    entry.starts_with(RECORDS)
}

pub(super) fn run(
    apk: &Path,
    own: &str,
    wanted: &BTreeMap<String, Source<'_>>,
    keys: &Keys,
    bundled: Option<&Built>,
    into: &Path,
    log: &impl Fn(String),
) -> Result<Edited, String> {
    let mut archive = lines::open(apk)?;
    let kept = recorded(&mut archive)?;

    if wanted.is_empty() && kept.is_empty() {
        return Ok(Edited::default());
    }

    let mut listings: BTreeMap<Home, Listing> = BTreeMap::new();
    let mut edited = Edited::default();

    if !wanted.is_empty() {
        index_local(&mut archive, own, &kept, &mut listings)?;

        if let Some(bundled) = bundled {
            index_payloads(bundled, &mut listings);
        }
    }

    let mut homes: HashMap<&str, BTreeSet<&Home>> = HashMap::new();

    for (home, listing) in &listings {
        for entry in &listing.entries {
            homes.entry(entry.name.as_str()).or_default().insert(home);
        }
    }

    let mut plans: BTreeMap<&Home, Planned<'_>> = BTreeMap::new();

    for (name, source) in wanted {
        match (homes.get(name.as_str()), source) {
            (Some(found), _) => {
                found.iter().for_each(|home| plans.entry(home).or_default().push((name.as_str(), source)));
                edited.placed.push(name.clone());
            }
            (None, Source::File(path)) => edited.unlisted.push(path.clone()),
            (None, Source::Edits(_)) => {
                error!(file = %name, "An edited file is in none of the game's packs");
                return Err(format!("The patch edits {name}, which is not in this game's data"));
            }
        }
    }

    if !edited.unlisted.is_empty() {
        info!(files = edited.unlisted.len(), "Mod files no pack lists go to DownloadLocal");
        log(format!("{} files are in no pack list, they go to {own}", edited.unlisted.len()));
    }

    let stems: BTreeSet<&str> = plans
        .keys()
        .filter_map(|home| match home {
            Home::Local(stem) => Some(stem.as_str()),
            Home::Payload(..) => None,
        })
        .chain(kept.keys().map(String::as_str))
        .collect();

    let mut record = Vec::new();

    for stem in stems {
        let home = Home::Local(stem.to_string());
        let planned = plans.get(&home).map_or(&[][..], Vec::as_slice);
        let local = Local { stem, kept: kept.get(stem), listing: listings.get(&home) };
        let saved = rebuild_local(&mut archive, &local, planned, keys, &into.join("packs"), log)?;

        edited.extra.extend([(format!("{ASSETS}{stem}{PACK}"), saved.pack), (format!("{ASSETS}{stem}{LIST}"), saved.list)]);

        record.extend(saved.original);
    }

    if !record.is_empty() {
        edited.extra.extend(write_record(&record, &into.join("record"))?);
    }

    let mut payloads: BTreeMap<&str, Vec<Work<'_>>> = BTreeMap::new();

    for (home, planned) in &plans {
        if let Home::Payload(zip, stem) = home
            && let Some(listing) = listings.get(*home) {
            payloads.entry(zip.as_str()).or_default().push(Work { stem: stem.as_str(), listing, planned: planned.as_slice() });
        }
    }

    if let Some(bundled) = bundled {
        for (zip, path) in bundled.payloads() {
            if let Some(stems) = payloads.remove(zip) {
                edited.amends.extend(rework_payload(zip, &path, &stems, keys, log)?);
            }
        }
    }

    Ok(edited)
}

fn recorded(archive: &mut ZipArchive<File>) -> Result<BTreeMap<String, Original>, String> {
    let Some(bytes) = lines::entry(archive, &format!("{RECORDS}{RECORD}"))? else {
        return Ok(BTreeMap::new());
    };

    let text = String::from_utf8_lossy(&bytes);
    let mut rows = text.lines();

    if rows.next() != Some(RECORD_HEAD) {
        warn!("The APK's record of edited packs has an unknown format, leaving it");
        return Ok(BTreeMap::new());
    }

    let mut kept = BTreeMap::new();

    for row in rows {
        let Some((stem, length)) = row.rsplit_once(' ') else { continue; };
        let Ok(length) = length.parse() else { continue; };
        let Some(list) = lines::entry(archive, &format!("{RECORDS}{stem}{ORIGINAL}"))? else {
            warn!(pack = stem, "An edited pack's original list is missing from the APK");
            continue;
        };

        kept.insert(stem.to_string(), Original { length, list });
    }

    Ok(kept)
}

fn listing(raw: &[u8]) -> Option<Listing> {
    let (text, key) = cryptology::open_list(raw).ok()?;
    let entries = PackEntry::parse(&text);

    Some(Listing { text, key, entries })
}

fn index_local(archive: &mut ZipArchive<File>, own: &str, kept: &BTreeMap<String, Original>, listings: &mut BTreeMap<Home, Listing>) -> Result<(), String> {
    let stems: Vec<String> = archive
        .file_names()
        .filter_map(|entry| entry.strip_prefix(ASSETS)?.strip_suffix(LIST))
        .filter(|stem| !stem.contains('/') && *stem != own)
        .map(str::to_string)
        .collect();

    for stem in stems {
        if archive.index_for_name(&format!("{ASSETS}{stem}{PACK}")).is_none() {
            continue;
        }

        let found = match kept.get(&stem) {
            Some(held) => listing(&held.list),
            None => lines::entry(archive, &format!("{ASSETS}{stem}{LIST}"))?.and_then(|raw| listing(&raw)),
        };

        match found {
            Some(found) => {
                listings.insert(Home::Local(stem), found);
            }
            None => debug!(pack = %stem, "Skipping a pack list that does not decrypt"),
        }
    }

    Ok(())
}

fn index_payloads(bundled: &Built, listings: &mut BTreeMap<Home, Listing>) {
    for (zip, path) in bundled.payloads() {
        let Ok(mut archive) = File::open(&path).map_err(|reason| reason.to_string()).and_then(|file| ZipArchive::new(file).map_err(|reason| reason.to_string())) else {
            warn!(zip, "A bundled download cannot be opened to read its lists");
            continue;
        };

        let stems: Vec<String> = archive.file_names().filter_map(|entry| entry.strip_suffix(LIST)).map(str::to_string).collect();

        for stem in stems {
            if archive.index_for_name(&format!("{stem}{PACK}")).is_none() {
                continue;
            }

            let Some(found) = lines::entry(&mut archive, &format!("{stem}{LIST}")).ok().flatten().and_then(|raw| listing(&raw)) else {
                debug!(zip, pack = %stem, "Skipping a download's pack list that does not decrypt");
                continue;
            };

            listings.insert(Home::Payload(zip.to_string(), stem), found);
        }
    }
}

struct Recorded<'a> {
    stem: &'a str,
    length: u64,
    list: Cow<'a, [u8]>,
}

struct Saved<'a> {
    pack: PathBuf,
    list: PathBuf,
    original: Option<Recorded<'a>>,
}

fn rebuild_local<'a>(
    archive: &mut ZipArchive<File>,
    local: &Local<'a>,
    planned: &[(&str, &Source<'_>)],
    keys: &Keys,
    into: &Path,
    log: &impl Fn(String),
) -> Result<Saved<'a>, String> {
    let Local { stem, kept, listing } = *local;

    let failed = |reason: String| {
        error!(pack = stem, reason = %reason, "Could not edit a pack in place");
        format!("Could not edit the game's {stem} pack: {reason}")
    };

    fs::create_dir_all(into).map_err(|reason| failed(reason.to_string()))?;

    let original_list: Cow<'a, [u8]> = match kept {
        Some(held) => Cow::Borrowed(held.list.as_slice()),
        None => Cow::Owned(lines::entry(archive, &format!("{ASSETS}{stem}{LIST}")).map_err(failed)?.unwrap_or_default()),
    };

    let mut entry = archive.by_name(&format!("{ASSETS}{stem}{PACK}")).map_err(|reason| failed(reason.to_string()))?;
    let length = kept.map_or(entry.size(), |held| held.length);
    let ranges = grabs(listing, planned, length);
    let pack = into.join(format!("{stem}{PACK}"));
    let mut out = BufWriter::new(File::create(&pack).map_err(|reason| failed(reason.to_string()))?);
    let grabbed = copy_prefix(&mut entry, &mut out, length, &ranges).map_err(|reason| failed(reason.to_string()))?;

    drop(entry);

    let list = into.join(format!("{stem}{LIST}"));

    let original = match (listing, planned.is_empty()) {
        (Some(found), false) => {
            let originals: HashMap<&str, &[u8]> = ranges.iter().zip(&grabbed).map(|((name, _, _), bytes)| (*name, bytes.as_slice())).collect();
            let (tail, sealed) = rework(stem, lines::raw(stem), length, found, planned, &originals, keys).map_err(failed)?;

            out.write_all(&tail).map_err(|reason| failed(reason.to_string()))?;
            fs::write(&list, sealed).map_err(|reason| failed(reason.to_string()))?;

            debug!(pack = stem, files = planned.len(), "Edited a pack in place");
            log(format!("Editing {} files in place in {stem}", planned.len()));
            Some(Recorded { stem, length, list: original_list })
        }
        _ => {
            fs::write(&list, &original_list).map_err(|reason| failed(reason.to_string()))?;

            debug!(pack = stem, "Restoring a pack an old patch edited");
            log(format!("Restoring {stem}, an old patch edited it"));
            None
        }
    };

    out.flush().map_err(|reason| failed(reason.to_string()))?;

    Ok(Saved { pack, list, original })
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
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the pack is shorter than its record says"));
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

fn rework(
    label: &str,
    raw: bool,
    base: u64,
    listing: &Listing,
    planned: &[(&str, &Source<'_>)],
    originals: &HashMap<&str, &[u8]>,
    keys: &Keys,
) -> Result<(Vec<u8>, Vec<u8>), String> {
    let mut tail = Vec::new();
    let mut moved: HashMap<&str, (u64, usize)> = HashMap::new();

    for (name, source) in planned {
        let (Some(entry), Some(chunk)) = (listing.entries.iter().find(|entry| entry.name == *name), originals.get(name)) else {
            continue;
        };

        let (mut plain, origin) = cryptology::decrypt_chunk(chunk, name, keys);
        plain.truncate(entry.size);

        if origin == Decrypted::Passthrough && !raw {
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

        tail.resize(usize::try_from((base + tail.len() as u64).next_multiple_of(ALIGN) - base).unwrap_or(tail.len()), 0);
        moved.insert(name, (base + tail.len() as u64, sealed.len()));
        tail.extend(sealed);
    }

    let text = PackEntry::relist(&listing.text, |name| moved.get(name).copied());
    let sealed = cryptology::seal_list(&text, listing.key).map_err(|reason| format!("could not encrypt the list of {label}: {reason}"))?;

    Ok((tail, sealed))
}

fn rework_payload(zip: &str, path: &Path, stems: &[Work<'_>], keys: &Keys, log: &impl Fn(String)) -> Result<Vec<Amend>, String> {
    let failed = |reason: String| {
        error!(zip, reason = %reason, "Could not edit a bundled download in place");
        format!("Could not edit the bundled download {zip}: {reason}")
    };

    let mut archive = File::open(path)
        .map_err(|reason| reason.to_string())
        .and_then(|file| ZipArchive::new(file).map_err(|reason| reason.to_string()))
        .map_err(failed)?;
    let mut amends = Vec::new();

    for Work { stem, listing, planned } in stems {
        let pack_name = format!("{stem}{PACK}");
        let pack = lines::entry(&mut archive, &pack_name).map_err(failed)?.ok_or_else(|| failed(format!("{pack_name} is missing")))?;
        let originals: HashMap<&str, &[u8]> = planned
            .iter()
            .filter_map(|(name, _)| {
                let entry = listing.entries.iter().find(|entry| entry.name == *name)?;
                let start = usize::try_from(entry.offset).ok()?;

                Some((*name, pack.get(start..(start + entry.aligned_size()).min(pack.len()))?))
            })
            .collect();

        let (tail, listed) = rework(stem, lines::raw(stem), pack.len() as u64, listing, planned, &originals, keys).map_err(failed)?;

        let mut pack_crc = Crc::new();
        pack_crc.update(&pack);
        pack_crc.update(&tail);

        let mut list_crc = Crc::new();
        list_crc.update(&listed);

        debug!(zip, pack = stem, files = planned.len(), "Edited a bundled download's pack in place");
        log(format!("Editing {} files in place in {stem} ({zip})", planned.len()));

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

fn write_record(record: &[Recorded<'_>], into: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let failed = |reason: io::Error| {
        error!(path = %into.display(), reason = %reason, "Could not write the record of edited packs");
        format!("Could not write the record of edited packs: {reason}")
    };

    fs::create_dir_all(into).map_err(failed)?;

    let mut text = format!("{RECORD_HEAD}\n");
    let mut entries = Vec::new();

    for Recorded { stem, length, list } in record {
        let _ = writeln!(text, "{stem} {length}");
        let path = into.join(format!("{stem}{ORIGINAL}"));

        fs::write(&path, list).map_err(failed)?;
        entries.push((format!("{RECORDS}{stem}{ORIGINAL}"), path));
    }

    let path = into.join(RECORD);
    fs::write(&path, text).map_err(failed)?;
    entries.push((format!("{RECORDS}{RECORD}"), path));

    Ok(entries)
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

        for name in names.iter().filter(|name| !is_record(name)) {
            entries.insert(name.clone(), lines::entry(&mut archive, name).expect("entry").expect("entry"));
        }

        for (name, path) in &edited.extra {
            entries.insert(name.clone(), fs::read(path).expect("extra"));
        }

        apk(to, &entries.into_iter().collect::<Vec<_>>());
    }

    #[test]
    fn a_mod_lands_in_every_copy_and_comes_back_out_exactly() {
        let root = std::env::temp_dir().join(format!("hagane-inplace-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("root");

        let (data, data_list) = pack(&[("unit001.csv", b"1,2,3\n"), ("text.tsv", b"row\tEnglish\n")], Decrypted::Regional(Region::En));
        let (french, french_list) = pack(&[("text.tsv", b"row\tFrancais\n")], Decrypted::Regional(Region::En));
        let (images, images_list) = pack(&[("img.png", b"\x89PNGold")], Decrypted::Passthrough);
        let (own, own_list) = pack(&[("unit001.csv", b"stale\n")], Decrypted::Regional(Region::En));
        let original = root.join("original.apk");

        apk(&original, &[
            ("assets/DataLocal.pack".into(), data.clone()),
            ("assets/DataLocal.list".into(), data_list.clone()),
            ("assets/resLocal_fr.pack".into(), french),
            ("assets/resLocal_fr.list".into(), french_list),
            ("assets/ImageDataLocal.pack".into(), images),
            ("assets/ImageDataLocal.list".into(), images_list),
            ("assets/DownloadLocal.pack".into(), own),
            ("assets/DownloadLocal.list".into(), own_list),
        ]);

        let modded = root.join("unit001.csv");
        let picture = root.join("img.png");
        let loose = root.join("event.tsv");
        fs::write(&modded, "9,9,9\n").expect("mod file");
        fs::write(&picture, b"\x89PNGnew picture").expect("mod file");
        fs::write(&loose, "schedule\n").expect("mod file");

        let edit = Edit { file: "text.tsv".to_string(), key: b"row".to_vec(), column: 1, value: b"Patched".to_vec(), separator: b'\t' };
        let wanted = BTreeMap::from([
            ("unit001.csv".to_string(), Source::File(modded)),
            ("img.png".to_string(), Source::File(picture)),
            ("event.tsv".to_string(), Source::File(loose.clone())),
            ("text.tsv".to_string(), Source::Edits(vec![&edit])),
        ]);

        let edited = run(&original, "DownloadLocal", &wanted, &keys(), None, &root.join("work"), &|_| {}).expect("edited");
        let patched = root.join("patched.apk");
        rebuilt(&original, &patched, &edited);

        // A name no list holds is handed back for DownloadLocal, and the APK's own pack is never a target.
        assert_eq!(edited.unlisted, [loose]);
        assert_eq!(read(&patched, "DataLocal")["unit001.csv"], b"9,9,9\n");
        assert_eq!(read(&patched, "DownloadLocal")["unit001.csv"], b"stale\n");
        assert_eq!(read(&patched, "ImageDataLocal")["img.png"], b"\x89PNGnew picture");

        // Each language's copy is edited from its own text.
        assert_eq!(read(&patched, "DataLocal")["text.tsv"], b"row\tPatched\n");
        assert_eq!(read(&patched, "resLocal_fr")["text.tsv"], b"row\tPatched\n");

        // The original bytes stay in front, so the new content only ever adds to a pack.
        let grown = lines::entry(&mut lines::open(&patched).expect("open"), "assets/DataLocal.pack").expect("pack").expect("pack");
        assert!(grown.starts_with(&data));

        // An export without the patch puts every pack and list back byte for byte.
        let restored_edit = run(&patched, "DownloadLocal", &BTreeMap::new(), &keys(), None, &root.join("again"), &|_| {}).expect("restored");
        let restored = root.join("restored.apk");
        rebuilt(&patched, &restored, &restored_edit);

        let mut before = lines::open(&original).expect("open");
        let mut after = lines::open(&restored).expect("open");

        for name in ["assets/DataLocal.pack", "assets/DataLocal.list", "assets/resLocal_fr.pack", "assets/ImageDataLocal.list"] {
            assert_eq!(lines::entry(&mut after, name).expect("after"), lines::entry(&mut before, name).expect("before"), "{name}");
        }

        assert!(lines::entry(&mut after, "assets/hagane/packs").expect("record").is_none());

        let _ = fs::remove_dir_all(&root);
    }
}
