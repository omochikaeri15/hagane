use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::mem;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use tracing::{debug, warn};

use codex::combat::Separator;
use emulator::engine::{AssetSource, SheetImage};
use emulator::runtime::HostLimits;
use foundry::common::files::io::APP_LANGUAGES;

const UNIT_STEM: &str = "unit";
const TABLE_SUFFIX: &str = ".csv";
const ENEMY_TABLE: &str = "t_unit.csv";
const TALENT_TABLE: &str = "SkillAcquisition.csv";
const TALENT_LEAD: usize = 2;
const TALENT_GROUP: usize = 14;
const EX_MAP_STEM: &str = "MapStageDataRE_";
const ITEM_TABLE: &str = "Gatyaitembuy.csv";
const ITEM_HEADER: usize = 1;
const CUT_SUFFIX: &str = ".imgcut";
const SHEET_SUFFIX: &str = ".png";
const CUT_HEADER: usize = 4;
const TABLE_KINDS: [&str; 2] = ["csv", "tsv"];
const KEYED_TABLES: [&str; 1] = ["localizable"];
const CLOSERS: [&[u8]; 2] = [b"@", "\u{ff20}".as_bytes()];
const NONE_CODE: &str = "--";

pub const WIDE_COMMA: &str = "\u{ff0c}";

pub trait Files {
    fn read(&self, name: &str) -> Option<Vec<u8>>;
    fn contains(&self, name: &str) -> bool;
    fn names(&self) -> Vec<Box<str>>;
    fn modded(&self, name: &str) -> bool;
}

#[derive(Clone)]
pub struct Sheet {
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<[u8]>,
    pub stamp: u64,
}

static NEXT_STAMP: AtomicU64 = AtomicU64::new(1);

impl Sheet {
    pub fn new(width: u32, height: u32, pixels: &[u8]) -> Self {
        Self { width, height, pixels: Arc::from(pixels), stamp: NEXT_STAMP.fetch_add(1, Ordering::Relaxed) }
    }
}

#[derive(Default)]
pub struct SheetCache {
    held: BTreeMap<Box<str>, Sheet>,
    census: Option<BTreeSet<Box<str>>>,
    lately: BTreeSet<Box<str>>,
    released: u64,
}

impl Deref for SheetCache {
    type Target = BTreeMap<Box<str>, Sheet>;

    fn deref(&self) -> &Self::Target {
        &self.held
    }
}

impl DerefMut for SheetCache {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.held
    }
}

impl SheetCache {
    pub fn count(&mut self) {
        self.census = Some(BTreeSet::new());
    }

    fn ask(&mut self, name: &str) {
        let asked = self.census.as_mut().unwrap_or(&mut self.lately);

        if !asked.contains(name) {
            asked.insert(Box::from(name));
        }
    }

    pub fn prune(&mut self, keep: impl Fn(&str) -> bool) {
        let Some(census) = self.census.take() else {
            return;
        };
        let lately = mem::take(&mut self.lately);
        let before = self.held.len();

        self.held.retain(|name, _| census.contains(name) || lately.contains(name) || keep(name));

        if self.held.len() < before {
            debug!(released = before - self.held.len(), held = self.held.len(), "emu: sheets the new battle did not ask for were released");
            self.released = self.released.wrapping_add(1);
        }
    }

    pub fn released(&self) -> u64 {
        self.released
    }
}

fn cut_rects(bytes: &[u8]) -> Vec<[u32; 4]> {
    String::from_utf8_lossy(bytes)
        .lines()
        .skip(CUT_HEADER)
        .filter_map(|line| {
            let mut cells = line.split(',').map(|cell| cell.trim().parse::<u32>().ok());

            Some([cells.next()??, cells.next()??, cells.next()??, cells.next()??])
        })
        .collect()
}

fn table_rows(bytes: &[u8]) -> (Vec<&[u8]>, Option<&[u8]>) {
    let mut rows: Vec<&[u8]> = bytes.split(|&byte| byte == b'\n').map(|row| row.strip_suffix(b"\r").unwrap_or(row)).collect();

    while rows.last().is_some_and(|row| row.is_empty()) {
        rows.pop();
    }

    let closer = rows.pop_if(|row| CLOSERS.contains(row));

    (rows, closer)
}

fn blank_row(row: &[u8]) -> bool {
    row.iter().all(|byte| byte.is_ascii_whitespace() || *byte == b'|' || *byte == b',')
}

fn row_key(row: &[u8]) -> &[u8] {
    row.split(|&byte| byte == b'\t').next().unwrap_or(row)
}

fn stripped(name: &str) -> Option<(&str, &str)> {
    let (stem, extension) = name.rsplit_once('.')?;
    let (head, code) = stem.rsplit_once('_')?;

    APP_LANGUAGES.iter().any(|&(language, _)| language == code).then_some((head, extension))
}

#[derive(Default)]
pub struct Ledger {
    armed: bool,
    seen: BTreeSet<Box<str>>,
    fresh: Vec<(Box<str>, Box<str>)>,
    watching: bool,
    touched: bool,
}

impl Ledger {
    pub fn arm(&mut self) {
        self.armed = true;
        self.seen.clear();
        self.fresh.clear();
    }

    pub fn disarm(&mut self) {
        self.armed = false;
        self.seen.clear();
        self.fresh.clear();
    }

    pub fn note(&mut self, name: &str, resolved: &str) {
        if self.armed && !self.seen.contains(name) {
            self.seen.insert(Box::from(name));
            self.fresh.push((Box::from(name), Box::from(resolved)));
        }
    }

    fn wants(&self, name: &str) -> bool {
        self.armed && !self.seen.contains(name)
    }

    pub fn watch(&mut self, watching: bool) {
        self.watching = watching;
        self.touched = false;
    }

    pub fn touched(&self) -> bool {
        self.touched
    }

    pub fn heeds(&self) -> bool {
        self.watching && !self.touched
    }

    pub fn witness(&mut self) {
        self.touched |= self.watching;
    }

    pub fn drain(&mut self) -> Vec<(Box<str>, Box<str>)> {
        std::mem::take(&mut self.fresh)
    }
}

pub type SharedLedger = Rc<RefCell<Ledger>>;

pub type SharedMisses = Rc<RefCell<Vec<Box<str>>>>;

pub struct Assets {
    files: Rc<dyn Files>,
    sheets: Rc<RefCell<SheetCache>>,
    ledger: SharedLedger,
    priority: Vec<String>,
    aliases: RefCell<BTreeMap<Box<str>, Option<Box<str>>>>,
    missing: SharedMisses,
}

impl Assets {
    pub fn new(files: Rc<dyn Files>, sheets: Rc<RefCell<SheetCache>>, ledger: SharedLedger, priority: &[String], missing: SharedMisses) -> Self {
        Self { files, sheets, ledger, priority: priority.to_vec(), aliases: RefCell::new(BTreeMap::new()), missing }
    }

    fn note(&self, name: &str) {
        let (wanted, heeded) = {
            let ledger = self.ledger.borrow();

            (ledger.wants(name), ledger.heeds())
        };

        if !wanted && !heeded {
            return;
        }

        if let Some(resolved) = self.resolve(name) {
            let modded = heeded && self.files.modded(&resolved);
            let mut ledger = self.ledger.borrow_mut();

            if modded {
                ledger.witness();
            }

            ledger.note(name, &resolved);
        }
    }

    pub fn limits(&self) -> HostLimits {
        let names = self.files.names();
        let units = names.iter().filter_map(|name| name.strip_prefix(UNIT_STEM)?.strip_suffix(TABLE_SUFFIX)?.parse::<usize>().ok()).max().unwrap_or(0);
        let enemy_rows = self.table(ENEMY_TABLE).map_or(0, |bytes| bytes.split(|&byte| byte == b'\n').filter(|row| !row.is_empty()).count());
        let talent_groups = self.table(TALENT_TABLE).map_or(0, |bytes| {
            bytes.split(|&byte| byte == b'\n').map(|row| row.split(|&byte| byte == b',').count().saturating_sub(TALENT_LEAD) / TALENT_GROUP).max().unwrap_or(0)
        });
        let ex_maps = names
            .iter()
            .filter_map(|name| name.strip_prefix(EX_MAP_STEM)?.strip_suffix(TABLE_SUFFIX)?.parse::<usize>().ok())
            .max()
            .map_or(0, |last| last + 1);
        let items = self.table(ITEM_TABLE).map_or(0, |bytes| bytes.split(|&byte| byte == b'\n').filter(|row| !row.is_empty()).count().saturating_sub(ITEM_HEADER));

        HostLimits { units, enemy_rows, talent_groups, ex_maps, neg5_maps: 0, items }
    }

    pub fn resolved(&self) -> usize {
        self.files.names().len()
    }

    fn localized(&self, head: &str, extension: &str) -> Option<Box<str>> {
        let key: Box<str> = Box::from(format!("{head}.{extension}").as_str());

        if let Some(held) = self.aliases.borrow().get(&key) {
            return held.clone();
        }

        let found = self
            .priority
            .iter()
            .filter(|code| code.as_str() != NONE_CODE)
            .map(|code| format!("{head}_{code}.{extension}"))
            .chain(APP_LANGUAGES.iter().map(|&(code, _)| format!("{head}_{code}.{extension}")))
            .find(|variant| self.files.contains(variant))
            .map(|variant| Box::from(variant.as_str()));

        self.aliases.borrow_mut().insert(key, found.clone());

        found
    }

    fn resolve(&self, name: &str) -> Option<Box<str>> {
        if self.files.contains(name) {
            return Some(Box::from(name));
        }

        if let Some((head, extension)) = stripped(name) {
            let bare = format!("{head}.{extension}");

            if self.files.contains(&bare) {
                return Some(Box::from(bare.as_str()));
            }

            return self.localized(head, extension);
        }

        let (stem, extension) = name.rsplit_once('.')?;

        self.localized(stem, extension)
    }

    fn read(&self, name: &str) -> Option<Vec<u8>> {
        self.files.read(&self.resolve(name)?)
    }

    fn fuller(&self, name: &str) -> Option<(Box<str>, Vec<[u32; 4]>)> {
        let stem = name.strip_suffix(CUT_SUFFIX)?;
        let head = stripped(name).map_or(stem, |(head, _)| head);
        let own = cut_rects(&self.read(name)?);

        APP_LANGUAGES
            .iter()
            .filter_map(|&(code, _)| {
                let variant = format!("{head}_{code}");
                let file = format!("{variant}{CUT_SUFFIX}");

                if !self.files.contains(&file) {
                    return None;
                }

                let rects = cut_rects(&self.files.read(&file)?);

                (rects.len() > own.len() && rects.starts_with(&own)).then(|| (Box::from(variant.as_str()), rects.split_at(own.len()).1.to_vec()))
            })
            .max_by_key(|(_, extra)| extra.len())
    }

    fn plain(&self, name: &str) -> Option<Vec<u8>> {
        let resolved = self.resolve(name)?;
        let bytes = self.files.read(&resolved)?;
        let piped = Separator::localized(&resolved) == Separator::Pipe;
        let tabular = resolved.rsplit_once('.').is_some_and(|(_, extension)| extension == "csv");

        if !piped || !tabular || !bytes.contains(&b'|') {
            return Some(bytes);
        }

        let mut rewritten = Vec::with_capacity(bytes.len());

        for byte in bytes {
            match byte {
                b',' => rewritten.extend_from_slice(WIDE_COMMA.as_bytes()),
                b'|' => rewritten.push(b','),
                other => rewritten.push(other),
            }
        }

        Some(rewritten)
    }

    fn backfill(&self, name: &str, own: Vec<u8>) -> Vec<u8> {
        let keyed = name.rsplit_once('.').filter(|(head, _)| KEYED_TABLES.contains(head));
        let Some((head, extension)) = stripped(name).or(keyed).filter(|(_, extension)| TABLE_KINDS.contains(extension)) else {
            return own;
        };

        if KEYED_TABLES.contains(&head) {
            return self.keyed(name, head, extension, own);
        }

        let (rows, closer) = table_rows(&own);
        let donors: Vec<(String, Vec<u8>)> = APP_LANGUAGES
            .iter()
            .filter_map(|&(code, _)| {
                let variant = format!("{head}_{code}.{extension}");

                if variant == name || !self.files.contains(&variant) {
                    return None;
                }

                self.plain(&variant).map(|bytes| (variant, bytes))
            })
            .collect();
        let donor_rows: Vec<(&str, Vec<&[u8]>)> = donors.iter().map(|(variant, bytes)| (variant.as_str(), table_rows(bytes).0)).collect();
        let longest = donor_rows.iter().map(|(_, held)| held.len()).max().unwrap_or(0).max(rows.len());
        let mut borrowed: Vec<&str> = Vec::new();
        let mut filled: Vec<u8> = Vec::with_capacity(own.len());

        for at in 0..longest {
            let held = rows.get(at).copied();
            let row = if held.is_some_and(|row| !blank_row(row)) {
                held
            } else {
                donor_rows
                    .iter()
                    .find_map(|(variant, held)| {
                        let row = held.get(at).copied().filter(|row| !blank_row(row))?;

                        if !borrowed.contains(variant) {
                            borrowed.push(variant);
                        }

                        Some(row)
                    })
                    .or(held)
                    .or_else(|| donor_rows.iter().find_map(|(_, held)| held.get(at).copied()))
            };
            let Some(row) = row else {
                continue;
            };

            if at > 0 {
                filled.push(b'\n');
            }

            filled.extend_from_slice(row);
        }

        if borrowed.is_empty() && longest == rows.len() {
            return own;
        }

        for variant in borrowed {
            self.note(variant);
        }

        if let Some(closer) = closer {
            filled.push(b'\n');
            filled.extend_from_slice(closer);
        }

        filled.push(b'\n');
        filled
    }

    fn keyed(&self, name: &str, head: &str, extension: &str, own: Vec<u8>) -> Vec<u8> {
        let (rows, closer) = table_rows(&own);
        let mut held: BTreeSet<Vec<u8>> = rows.iter().map(|row| row_key(row).to_vec()).collect();
        let mut surplus: Vec<u8> = Vec::new();

        for &(code, _) in APP_LANGUAGES {
            let variant = format!("{head}_{code}.{extension}");

            if variant == name || !self.files.contains(&variant) {
                continue;
            }

            let Some(bytes) = self.plain(&variant) else {
                continue;
            };
            let before = surplus.len();

            for row in table_rows(&bytes).0 {
                if !row.is_empty() && held.insert(row_key(row).to_vec()) {
                    surplus.push(b'\n');
                    surplus.extend_from_slice(row);
                }
            }

            if surplus.len() > before {
                self.note(&variant);
            }
        }

        if surplus.is_empty() {
            return own;
        }

        let mut filled: Vec<u8> = rows.join(&b'\n');

        filled.append(&mut surplus);

        if let Some(closer) = closer {
            filled.push(b'\n');
            filled.extend_from_slice(closer);
        }

        filled.push(b'\n');
        filled
    }

    fn table(&self, name: &str) -> Option<Vec<u8>> {
        if let Some((variant, _)) = self.fuller(name) {
            let fuller = format!("{variant}{CUT_SUFFIX}");

            self.note(&fuller);

            return self.files.read(&fuller);
        }

        self.plain(name).map(|own| self.backfill(name, own))
    }

    fn premultiply(pixel: &mut [u8; 4]) {
        let alpha = u32::from(pixel[3]);

        for channel in &mut pixel[..3] {
            *channel = (u32::from(*channel) * alpha / 0xff) as u8;
        }
    }

    fn decode(&mut self, name: &str) -> Option<Sheet> {
        {
            let mut sheets = self.sheets.borrow_mut();

            sheets.ask(name);

            if let Some(sheet) = sheets.get(name) {
                return Some(sheet.clone());
            }
        }

        let image = self.read(name).and_then(|bytes| {
            image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).inspect_err(|error| warn!("emu: {name} failed to decode: {error}")).ok()
        })?;
        let mut decoded = image.to_rgba8();

        for pixel in decoded.pixels_mut() {
            Self::premultiply(&mut pixel.0);
        }

        let (width, height) = (decoded.width(), decoded.height());
        let patch = name.strip_suffix(SHEET_SUFFIX).and_then(|stem| self.fuller(&format!("{stem}{CUT_SUFFIX}"))).and_then(|(variant, extra)| {
            let fuller = format!("{variant}{SHEET_SUFFIX}");

            self.note(&fuller);

            let bytes = self.files.read(&fuller)?;
            let donor = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).ok()?.to_rgba8();

            Some((donor, extra))
        });

        if let Some((donor, extra)) = patch {
            let (across, down) = (width.max(donor.width()), height.max(donor.height()));

            if (across, down) != (width, height) {
                let mut grown = image::RgbaImage::new(across, down);

                image::imageops::replace(&mut grown, &decoded, 0, 0);
                decoded = grown;
            }

            for [left, top, wide, tall] in extra {
                for y in top..top.saturating_add(tall).min(donor.height()) {
                    for x in left..left.saturating_add(wide).min(donor.width()) {
                        let mut pixel = *donor.get_pixel(x, y);

                        Self::premultiply(&mut pixel.0);
                        decoded.put_pixel(x, y, pixel);
                    }
                }
            }
        }

        let sheet = Sheet::new(decoded.width(), decoded.height(), decoded.into_raw().as_slice());

        self.sheets.borrow_mut().insert(Box::from(name), sheet.clone());

        Some(sheet)
    }
}

impl AssetSource for Assets {
    fn open(&mut self, name: &[u8], _packed: u8, _encrypted: u8) -> Option<Vec<u8>> {
        let name = std::str::from_utf8(name).ok()?;

        self.note(name);

        let found = self.table(name);

        if found.is_none() && !self.missing.borrow().iter().any(|seen| seen.as_ref() == name) {
            debug!("emu: no file named {name}");
            self.missing.borrow_mut().push(Box::from(name));
        }

        found
    }

    fn load_png(&mut self, name: &[u8]) -> Option<SheetImage> {
        let name = std::str::from_utf8(name).ok()?;

        self.note(name);

        let sheet = self.decode(name)?;

        Some(SheetImage { width: sheet.width as i32, height: sheet.height as i32, whole: 0 })
    }

    fn upload(&mut self, name: &[u8]) {
        if let Ok(name) = std::str::from_utf8(name) {
            self.note(name);
            self.decode(name);
        }
    }

    fn pack_entry(&mut self, _name: &[u8]) -> Vec<u8> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Shelf(BTreeMap<&'static str, &'static str>);

    impl Files for Shelf {
        fn read(&self, name: &str) -> Option<Vec<u8>> {
            self.0.get(name).map(|text| text.as_bytes().to_vec())
        }

        fn contains(&self, name: &str) -> bool {
            self.0.contains_key(name)
        }

        fn names(&self) -> Vec<Box<str>> {
            self.0.keys().map(|name| Box::from(*name)).collect()
        }

        fn modded(&self, _name: &str) -> bool {
            false
        }
    }

    // An English install has no text for a Japan-only event, so the key itself reached the screen.
    #[test]
    fn the_bare_text_table_borrows_the_keys_another_language_has() {
        let files = Shelf(BTreeMap::from([("localizable_en.tsv", "greeting\tHello\n"), ("localizable_ja.tsv", "greeting\tOhayo\nrun_text\tDatsugoku\n")]));
        let ledger = SharedLedger::default();

        ledger.borrow_mut().arm();

        let mut assets = Assets::new(Rc::new(files), Rc::default(), Rc::clone(&ledger), &["en".to_owned()], Rc::default());
        let served = assets.open(b"localizable.tsv", 0, 0).map(|bytes| String::from_utf8_lossy(&bytes).into_owned());

        assert_eq!(served.as_deref(), Some("greeting\tHello\nrun_text\tDatsugoku\n"), "its own wording wins, the missing key is borrowed");
        assert!(ledger.borrow_mut().drain().iter().any(|(name, _)| name.as_ref() == "localizable_ja.tsv"), "a replay has to carry the donor too");
    }
}
