use std::collections::{HashMap, HashSet};
use std::iter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use codex::cat::unitid;
use codex::common::padded_id;
use codex::cat::unit::{LevelCurve, Talent, TalentCost, UnitBuy, UnitEvolve};
use codex::combat::{Entity, Faction};
use codex::graphics::rig::Animation;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
#[cfg(feature = "disk")]
use tracing::debug;
use tracing::{trace, warn};

use crate::common::game::ids::id_width;
use crate::common::job::Ticker;
use crate::common::files::io::cache::{self, Scan};
use crate::domains::cat::files;
use crate::domains::settings::ScannerConfig;
use crate::{Vfs, Vault};


const MISSING_ROW_EGGS: (i32, i32) = (0, 0);
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CatEntry {
    pub id: u32,
    pub image_path: Option<PathBuf>,
    pub banner_paths: [Option<PathBuf>; 4],
    pub deploy_icon_paths: [Option<PathBuf>; 4],
    pub names: [Option<String>; 4],
    pub description: [Option<Vec<String>>; 4],
    pub forms: [bool; 4],
    pub stats: [Option<Entity>; 4],
    pub curve: Option<LevelCurve>,
    pub atk_anim_frames: [Option<i32>; 4],
    pub egg_ids: Option<(i32, i32)>,
    pub talent_data: Option<Talent>,
    pub unitbuy: UnitBuy,
    pub evolve_text: UnitEvolve,
    pub id_width: usize,
    #[serde(skip)] pub talent_costs: Arc<HashMap<u8, TalentCost>>,
    #[serde(skip)] pub skill_descriptions: Arc<Vec<String>>,
}

impl CatEntry {
    pub fn id_str(&self, form_index: usize) -> String { format!("{:0width$}-{}", self.id, form_index + 1, width = self.id_width) }

    pub fn display_name(&self, form_index: usize) -> String {
        self.names.get(form_index)
            .and_then(Option::as_deref)
            .filter(|name| !name.is_empty())
            .map_or_else(|| self.id_str(form_index), str::to_string)
    }

    pub fn base_id_str(&self) -> String { format!("{:0width$}", self.id, width = self.id_width) }

    pub fn matches_id(&self, query: &str) -> bool {
        self.base_id_str().contains(query) || query.parse::<u32>().is_ok_and(|number| number == self.id)
    }
}

const PLACEHOLDER_EDGE: u32 = 1;
const FULL_DEPTH: u8 = 8;
const PNG_HEAD: usize = 25;

fn drawn_depth(vfs: &Vfs, path: &Path) -> Option<u8> {
    const PNG_SIG: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

    let buffer = vfs.head(path, PNG_HEAD).ok()?;

    if buffer.len() < PNG_HEAD || buffer[0..8] != PNG_SIG {
        return None;
    }

    let width = u32::from_be_bytes([buffer[16], buffer[17], buffer[18], buffer[19]]);
    let height = u32::from_be_bytes([buffer[20], buffer[21], buffer[22], buffer[23]]);

    (width > PLACEHOLDER_EDGE && height > PLACEHOLDER_EDGE).then_some(buffer[24])
}

struct Images {
    forms: [bool; 4],
    deploy_icons: [Option<PathBuf>; 4],
    banner: Option<PathBuf>,
    banners: [Option<PathBuf>; 4],
    art: bool,
}

const EVOLVED_FORM: usize = 1;

fn look(vfs: &Vfs, name: &str, config: &ScannerConfig) -> Option<PathBuf> {
    if config.pristine {
        return vfs.pristine(name);
    }

    vfs.find(name)
}

fn egg_fallback(
    vfs: &Vfs,
    asset: files::AssetType,
    form: usize,
    egg_ids: (i32, i32),
    config: &ScannerConfig,
) -> Option<PathBuf> {
    if form != EVOLVED_FORM || egg_ids.1 == -1 {
        return None;
    }

    look(vfs, &format!("{}{}_m00.png", asset.prefix(), padded_id(egg_ids.1)), config)
}

fn resolve_banner(vfs: &Vfs, id: u32, form: usize, egg_ids: (i32, i32), config: &ScannerConfig) -> Option<PathBuf> {
    look(vfs, &files::banner_file(id, form, egg_ids), config)
        .or_else(|| egg_fallback(vfs, files::AssetType::Banner, form, egg_ids, config))
}

fn resolve_icon(vfs: &Vfs, id: u32, form: usize, egg_ids: (i32, i32), config: &ScannerConfig) -> Option<PathBuf> {
    look(vfs, &files::icon_file(id, form, egg_ids), config)
        .or_else(|| egg_fallback(vfs, files::AssetType::Icon, form, egg_ids, config))
}

fn resolve_images(vfs: &Vfs, id: u32, egg_ids: (i32, i32), ub_row: &UnitBuy, config: &ScannerConfig) -> Images {
    let mut forms = [false; 4];
    let mut deploy_icons: [Option<PathBuf>; 4] = Default::default();
    let mut banners: [Option<PathBuf>; 4] = Default::default();
    let mut depths: [Option<u8>; 4] = [None; 4];
    let mut real = [false; 4];

    for form in 0..forms.len() {
        banners[form] = resolve_banner(vfs, id, form, egg_ids, config);

        if !config.show_invalid_cats {
            depths[form] = banners[form].as_deref().and_then(|banner| drawn_depth(vfs, banner));
        }
    }

    let painted = depths.iter().flatten().any(|depth| *depth >= FULL_DEPTH);

    for form in 0..forms.len() {
        let icon = resolve_icon(vfs, id, form, egg_ids, config);

        real[form] = painted && depths[form].is_some();

        forms[form] = match form {
            0 | 1 => base_form_present(form, banners[form].is_some(), icon.is_some(), real[form], config.show_invalid_cats),
            2 => ub_row.true_form_id > 0,
            _ => ub_row.ultra_form_id > 0,
        };

        if forms[form] {
            deploy_icons[form] = icon;
        }
    }

    let picked = (0..=config.preferred_form.min(forms.len() - 1))
        .rev()
        .find(|form| forms[*form] && banners[*form].is_some());

    let banner = picked.and_then(|form| banners[form].clone());

    for form in 0..forms.len() {
        if !forms[form] {
            banners[form] = None;
        }
    }

    let art = config.show_invalid_cats || real.iter().any(|found| *found);

    Images { forms, deploy_icons, banner, banners, art }
}

fn base_form_present(form: usize, banner: bool, icon: bool, real: bool, show_invalid: bool) -> bool {
    if banner {
        return show_invalid || real;
    }

    show_invalid && (form == 0 || icon)
}

fn valid_forms(images: &Images, config: &ScannerConfig) -> bool {
    config.show_invalid_cats || (images.art && images.forms.iter().any(|valid| *valid))
}

fn valid_stats(found: bool, config: &ScannerConfig) -> bool {
    config.show_invalid_cats || found
}

fn verdict(vfs: &Vfs, id: u32, images: &Images, config: &ScannerConfig) -> bool {
    valid_stats(look(vfs, &files::stats_file(id), config).is_some(), config) && valid_forms(images, config)
}

pub fn icon(vfs: &Vfs, entry: &CatEntry, form: usize, config: &ScannerConfig) -> Option<PathBuf> {
    resolve_icon(vfs, entry.id, form, entry.egg_ids.unwrap_or((-1, -1)), config)
}

pub fn deploy_icon(vfs: &Vfs, entry: &CatEntry, form: usize) -> Option<PathBuf> {
    entry
        .deploy_icon_paths
        .get(form)
        .cloned()
        .flatten()
        .or_else(|| vfs.find(files::icon_file(entry.id, form, entry.egg_ids.unwrap_or((-1, -1))).as_str()))
}

pub fn orphan_stats(vfs: &Vfs, id: u32) -> [Option<Entity>; 4] {
    let mut stats: [Option<Entity>; 4] = [const { None }; 4];
    let parsed = vfs.find(&files::stats_file(id)).and_then(|path| vfs.read(&path).ok()).and_then(|bytes| unitid::parse(&bytes, None).ok());

    for (form, profile) in parsed.into_iter().flatten().enumerate().take(stats.len()) {
        stats[form] = Some(profile);
    }

    stats
}

pub fn orphan_icon(vfs: &Vfs, id: u32, form: usize) -> Option<PathBuf> {
    vfs.find(files::icon_file(id, form, MISSING_ROW_EGGS).as_str())
}

pub fn listable(vfs: &Vfs, entry: &CatEntry, config: &ScannerConfig) -> bool {
    let egg_ids = entry.egg_ids.unwrap_or((-1, -1));
    let images = resolve_images(vfs, entry.id, egg_ids, &entry.unitbuy, config);

    verdict(vfs, entry.id, &images, config)
}

pub fn revalidate(vfs: &Vfs, entry: &mut CatEntry, config: &ScannerConfig) -> bool {
    let egg_ids = entry.egg_ids.unwrap_or((-1, -1));
    let images = resolve_images(vfs, entry.id, egg_ids, &entry.unitbuy, config);
    let listable = verdict(vfs, entry.id, &images, config);

    entry.forms = images.forms;
    entry.deploy_icon_paths = images.deploy_icons;
    entry.image_path = images.banner;
    entry.banner_paths = images.banners;

    listable
}

struct CatCache;

impl cache::CacheSpec for CatCache {
    type Data = Vec<CatEntry>;
    const FILE: &'static str = "cats_cache.bin";
}

#[cfg(feature = "disk")]
pub fn purge() {
    cache::purge::<CatCache>();
}

#[cfg(feature = "disk")]
pub fn hydrate(vault: &Vault) -> Option<(u64, Vec<CatEntry>)> {
    let (hash, cached_cats) = cache::read::<CatCache>()?;
    debug!(hash, count = cached_cats.len(), "hydrated cats from cache");

    let talent_costs_arc = vault.vds.cats.talent_costs(&vault.vfs);
    let skill_descriptions_arc = vault.vds.cats.descriptions(&vault.vfs);

    let cats = cached_cats.into_iter().map(|mut cat| {
        cat.talent_costs = Arc::clone(&talent_costs_arc);
        cat.skill_descriptions = Arc::clone(&skill_descriptions_arc);
        cat
    }).collect();

    Some((hash, cats))
}

pub fn restore(bytes: &[u8], vault: &Vault) -> Option<(u64, Vec<CatEntry>)> {
    let (hash, mut cats) = cache::decode::<CatCache>(bytes)?;

    reshare(&mut cats, vault);
    Some((hash, cats))
}

#[cfg(feature = "disk")]
pub fn persist(payload: &[u8]) {
    cache::store::<CatCache>(payload);
}

pub fn payload(key: u64, cats: &[CatEntry]) -> Option<Vec<u8>> {
    cache::encode::<CatCache>(key, cats)
}

pub fn load(config: ScannerConfig, vault: Arc<Vault>, progress: impl Fn(usize, usize) + Sync) -> Scan<Vec<CatEntry>> {
    scan(config, &vault, progress)
}

#[derive(Default)]
pub struct Touched {
    pub rows: HashSet<u32>,
    pub shared: bool,
}

pub fn touched(cats: &[CatEntry], vault: &Vault, changed: &[&str]) -> Touched {
    let vfs = &vault.vfs;
    let store = &vault.vds.cats;
    let mut touched = Touched::default();
    let blank = UnitEvolve::default();

    for name in changed.iter().flat_map(|name| iter::once((*name).to_owned()).chain(vfs.stripped(name))) {
        match name.as_str() {
            files::UNIT_BUY => {
                let table = store.unitbuy(vfs);

                touched.rows.extend(differing(cats, &table, |cat, row| row == Some(&cat.unitbuy)));
                touched.rows.extend(table.keys().copied().filter(|id| cats.binary_search_by_key(id, |cat| cat.id).is_err()));
            }
            files::UNIT_LEVEL => touched.rows.extend(differing(cats, &store.curves(vfs), |cat, row| row == cat.curve.as_ref())),
            files::UNIT_EVOLVE => touched.rows.extend(differing(cats, &store.evolve(vfs), |cat, row| *row.unwrap_or(&blank) == cat.evolve_text)),
            files::SKILL_ACQUISITION => touched.rows.extend(differing(cats, &store.talents(vfs), |cat, row| row == cat.talent_data.as_ref())),
            files::SKILL_LEVEL | files::SKILL_DESCRIPTIONS => touched.shared = true,
            _ => (),
        }
    }

    touched
}

fn differing<'a, V>(cats: &'a [CatEntry], table: &'a HashMap<u32, V>, same: impl Fn(&CatEntry, Option<&V>) -> bool + 'a) -> impl Iterator<Item = u32> + 'a {
    cats.iter().filter(move |cat| !same(cat, table.get(&cat.id))).map(|cat| cat.id)
}

pub fn vault_width(vault: &Vault) -> usize {
    id_width(vault.vds.cats.unitbuy(&vault.vfs).keys().max().copied())
}

pub fn roster_width(cats: &[CatEntry]) -> usize {
    cats.first().map_or(0, |cat| cat.id_width)
}

pub fn fit_ids(cats: &mut [CatEntry], vault: &Vault) {
    let width = vault_width(vault);

    for cat in cats {
        cat.id_width = width;
    }
}

pub fn reshare(cats: &mut [CatEntry], vault: &Vault) {
    let vfs = &vault.vfs;
    let talent_costs = vault.vds.cats.talent_costs(vfs);
    let skill_descriptions = vault.vds.cats.descriptions(vfs);

    for cat in cats {
        cat.talent_costs = Arc::clone(&talent_costs);
        cat.skill_descriptions = Arc::clone(&skill_descriptions);
    }
}

pub fn scan_single(id: u32, vault: &Vault, config: &ScannerConfig) -> Option<CatEntry> {
    let vfs = &vault.vfs;

    let unit_buys = vault.vds.cats.unitbuy(vfs);
    let tables = ScanTables {
        id_width: id_width(unit_buys.keys().max().copied()),
        level_curves: vault.vds.cats.curves(vfs),
        unit_buys,
        talents: vault.vds.cats.talents(vfs),
        evolve_texts: vault.vds.cats.evolve(vfs),
        talent_costs: vault.vds.cats.talent_costs(vfs),
        skill_descriptions: vault.vds.cats.descriptions(vfs),
    };

    process_cat_entry(id, vault, &tables, config)
}

fn scan(config: ScannerConfig, vault: &Vault, progress: impl Fn(usize, usize) + Sync) -> Scan<Vec<CatEntry>> {
    trace!("starting cat repository scan");
    let vfs = &vault.vfs;

    if vfs.find(files::UNIT_BUY).is_none() || vfs.find(files::UNIT_LEVEL).is_none() {
        warn!("cat scan aborted: unitbuy/unitlevel tables unavailable");
        return Scan { data: Vec::new(), key: None };
    }

    let unit_buys = vault.vds.cats.unitbuy(vfs);
    let tables = ScanTables {
        id_width: id_width(unit_buys.keys().max().copied()),
        level_curves: vault.vds.cats.curves(vfs),
        unit_buys,
        talents: vault.vds.cats.talents(vfs),
        evolve_texts: vault.vds.cats.evolve(vfs),
        talent_costs: vault.vds.cats.talent_costs(vfs),
        skill_descriptions: vault.vds.cats.descriptions(vfs),
    };

    let unit_ids: Vec<u32> = tables.unit_buys.keys().copied().collect();

    let total_units = unit_ids.len();
    let processed_count = AtomicUsize::new(0);
    let ticker = Ticker::default();

    let mut parsed_cats: Vec<CatEntry> = unit_ids.par_iter().filter_map(|&cat_id| {
        let cat = process_cat_entry(cat_id, vault, &tables, &config);

        let done = processed_count.fetch_add(1, Ordering::Relaxed) + 1;

        if ticker.ready(done, total_units) {
            progress(done, total_units);
        }

        cat
    }).collect();

    parsed_cats.sort_by_key(|cat| cat.id);

    let key = Some(cache::content_hash(vfs.fingerprint(), &config));

    Scan { data: parsed_cats, key }
}
struct ScanTables {
    id_width: usize,
    level_curves: Arc<HashMap<u32, LevelCurve>>,
    unit_buys: Arc<HashMap<u32, UnitBuy>>,
    talents: Arc<HashMap<u32, Talent>>,
    evolve_texts: Arc<HashMap<u32, UnitEvolve>>,
    talent_costs: Arc<HashMap<u8, TalentCost>>,
    skill_descriptions: Arc<Vec<String>>,
}

fn process_cat_entry(
    cat_id: u32,
    vault: &Vault,
    tables: &ScanTables,
    config: &ScannerConfig
) -> Option<CatEntry> {
    trace!(cat_id = cat_id, "processing cat entry data");

    let vfs = &vault.vfs;

    let resolved_stats = vfs.find(&files::stats_file(cat_id));

    if !valid_stats(resolved_stats.is_some(), config) {
        return None;
    }

    let ub_row = tables.unit_buys.get(&cat_id)?;
    let egg_ids = (ub_row.egg_id_normal, ub_row.egg_id_evolved);

    let images = resolve_images(vfs, cat_id, egg_ids, ub_row, config);

    if !valid_forms(&images, config) {
        return None;
    }

    let mut attack_anim_frames = [None; 4];
    for (i, frames) in attack_anim_frames.iter_mut().enumerate() {
        if !images.forms[i] { continue; }
        let anim_name = files::maanim_file(cat_id, i, egg_ids, 2);

        if let Some(resolved) = vfs.find(&anim_name)
            && let Ok(bytes) = vfs.read(&resolved) {
            *frames = Animation::scan_attack(&bytes, Faction::Cat);
        }
    }

    let mut cat_stats: [Option<Entity>; 4] = [const { None }; 4];
    if let Some(resolved) = resolved_stats
        && let Ok(bytes) = vfs.read(&resolved) {

        if let Ok(parsed_profiles) = unitid::parse(&bytes, None) {
            for (line_index, profile) in parsed_profiles.into_iter().enumerate().take(4) {
                cat_stats[line_index] = Some(profile);
            }
        } else if config.show_invalid_cats {
        }
    }

    let explanation = vault.vds.cats.explanation(vfs, cat_id);

    let egg_ids_opt = if egg_ids.0 != -1 || egg_ids.1 != -1 {
        Some(egg_ids)
    } else {
        None
    };

    Some(CatEntry {
        id: cat_id,
        image_path: images.banner,
        banner_paths: images.banners,
        deploy_icon_paths: images.deploy_icons,
        names: explanation.names.clone(),
        description: explanation.descriptions.clone(),
        forms: images.forms,
        stats: cat_stats,
        curve: tables.level_curves.get(&cat_id).cloned(),
        atk_anim_frames: attack_anim_frames,
        egg_ids: egg_ids_opt,
        talent_data: tables.talents.get(&cat_id).cloned(),
        unitbuy: ub_row.clone(),
        evolve_text: tables.evolve_texts.get(&{ cat_id }).cloned().unwrap_or_default(),
        id_width: tables.id_width,
        talent_costs: Arc::clone(&tables.talent_costs),
        skill_descriptions: Arc::clone(&tables.skill_descriptions),
    })
}

#[cfg(test)]
mod tests {
    use super::base_form_present;

    // A conjured spirit carries neither a banner nor a deploy icon. It used to leave every
    // form false, and the list filter drops a form-less entry outright, so "show invalid
    // cats" listed nothing for it no matter how the setting was set.
    #[test]
    fn an_artless_unit_still_claims_its_first_form_when_invalid_cats_are_shown() {
        assert!(base_form_present(0, false, false, false, true));
        assert!(!base_form_present(1, false, false, false, true), "only the first form is assumed");
    }

    #[test]
    fn hiding_invalid_cats_leaves_every_artless_form_absent() {
        for form in 0..2 {
            assert!(!base_form_present(form, false, false, false, false));
            assert!(!base_form_present(form, false, true, false, false));
        }
    }

    #[test]
    fn a_banner_still_decides_a_form_the_way_it_always_did() {
        assert!(base_form_present(0, true, false, true, false), "a valid banner lists the form");
        assert!(!base_form_present(0, true, false, false, false), "a junk banner stays hidden");
        assert!(base_form_present(0, true, false, false, true), "unless invalid cats are shown");
    }
}
