use std::collections::HashSet;
use std::iter;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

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
use crate::domains::enemy::files;
use crate::domains::settings::ScannerConfig;
use crate::{Vfs, Vault};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EnemyEntry {
    pub id: u32,
    pub name: String,
    pub description: Vec<String>,
    pub stats: Entity,
    pub icon_path: Option<PathBuf>,
    pub atk_anim_frames: Option<i32>,
    pub id_width: usize,
}

impl EnemyEntry {
    pub fn base_id_str(&self) -> String { format!("{:0width$}", self.id, width = self.id_width) }
    pub fn id_str(&self) -> String { format!("{}-E", self.base_id_str()) }
    pub fn matches_id(&self, query: &str) -> bool {
        self.id_str().to_lowercase().contains(query) || query.parse::<u32>().is_ok_and(|number| number == self.id)
    }
    pub fn display_name(&self) -> String {
        if self.name.is_empty() { self.id_str() } else { self.name.clone() }
    }
}

const PNG_HEAD: usize = 25;
const ICONLESS: [u32; 1] = [21];

fn is_placeholder_png(vfs: &Vfs, path: &Path) -> bool {
    let Ok(buffer) = vfs.head(path, PNG_HEAD) else { return true; };
    if buffer.len() < PNG_HEAD { return true; }
    const PNG_SIG: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
    if buffer[0..8] != PNG_SIG { return true; }
    buffer[24] < 4
}

fn resolve_icon(vfs: &Vfs, id: u32, show_invalid: bool, pristine: bool) -> Option<PathBuf> {
    let name = files::icon_file(id);
    let resolved = if pristine { vfs.pristine(&name) } else { vfs.find(&name) }?;

    (show_invalid || !is_placeholder_png(vfs, &resolved)).then_some(resolved)
}

fn valid_icon(id: u32, icon: Option<&PathBuf>, show_invalid: bool) -> bool {
    show_invalid || icon.is_some() || ICONLESS.contains(&id)
}

pub fn icon(vfs: &Vfs, id: u32, config: &ScannerConfig) -> Option<PathBuf> {
    resolve_icon(vfs, id, config.show_invalid_enemies, config.pristine)
}

pub fn listable(vfs: &Vfs, id: u32, config: &ScannerConfig) -> bool {
    let icon = resolve_icon(vfs, id, config.show_invalid_enemies, config.pristine);

    valid_icon(id, icon.as_ref(), config.show_invalid_enemies)
}

pub fn revalidate(vfs: &Vfs, entry: &mut EnemyEntry, show_invalid: bool) -> bool {
    let icon = resolve_icon(vfs, entry.id, show_invalid, false);
    let listable = valid_icon(entry.id, icon.as_ref(), show_invalid);

    entry.icon_path = icon;

    listable
}

struct EnemyCache;

impl cache::CacheSpec for EnemyCache {
    type Data = Vec<EnemyEntry>;
    const FILE: &'static str = "enemies_cache.bin";
}

#[cfg(feature = "disk")]
pub fn purge() {
    cache::purge::<EnemyCache>();
}

#[cfg(feature = "disk")]
pub fn hydrate() -> Option<(u64, Vec<EnemyEntry>)> {
    let (hash, cached_enemies) = cache::read::<EnemyCache>()?;
    debug!(hash, count = cached_enemies.len(), "hydrated enemies from cache");

    Some((hash, cached_enemies))
}

pub fn restore(bytes: &[u8]) -> Option<(u64, Vec<EnemyEntry>)> {
    cache::decode::<EnemyCache>(bytes)
}

#[cfg(feature = "disk")]
pub fn persist(payload: &[u8]) {
    cache::store::<EnemyCache>(payload);
}

pub fn payload(key: u64, enemies: &[EnemyEntry]) -> Option<Vec<u8>> {
    cache::encode::<EnemyCache>(key, enemies)
}

pub fn load(config: ScannerConfig, vault: Arc<Vault>, progress: impl Fn(usize, usize) + Sync) -> Scan<Vec<EnemyEntry>> {
    scan(config, &vault, progress)
}

fn scan(config: ScannerConfig, vault: &Vault, progress: impl Fn(usize, usize) + Sync) -> Scan<Vec<EnemyEntry>> {
    trace!("starting enemy repository scan");
    let vfs = &vault.vfs;

    let raw_enemies = vault.vds.enemies.stats(vfs);

    if raw_enemies.is_empty() {
        warn!("enemy scan aborted: t_unit table unavailable");
        return Scan { data: Vec::new(), key: None };
    }

    let names = vault.vds.enemies.names(vfs);
    let descriptions = vault.vds.enemies.descriptions(vfs);

    let total_enemies = raw_enemies.len();
    let width = highest_width(raw_enemies.len());
    let processed_count = AtomicUsize::new(0);
    let ticker = Ticker::default();

    let mut parsed_enemies: Vec<EnemyEntry> = raw_enemies.par_iter().enumerate().filter_map(|(id, stats)| {
        let id_u32 = id as u32;
        let name = names.get(id).cloned().unwrap_or_default();
        let description = descriptions.get(id).cloned().unwrap_or_default();

        let enemy = process_enemy_entry(id_u32, vfs, stats.clone(), name, description, config.show_invalid_enemies, width);

        let done = processed_count.fetch_add(1, Ordering::Relaxed) + 1;

        if ticker.ready(done, total_enemies) {
            progress(done, total_enemies);
        }

        enemy
    }).collect();

    parsed_enemies.sort_by_key(|e| e.id);

    let key = Some(cache::content_hash(vfs.fingerprint(), &config));

    Scan { data: parsed_enemies, key }
}

pub fn touched(enemies: &[EnemyEntry], vault: &Vault, changed: &[&str]) -> HashSet<u32> {
    let vfs = &vault.vfs;
    let store = &vault.vds.enemies;
    let mut rows = HashSet::new();

    for name in changed.iter().flat_map(|name| iter::once((*name).to_owned()).chain(vfs.stripped(name))) {
        match name.as_str() {
            files::STATS => {
                let stats = store.stats(vfs);

                rows.extend(differing(enemies, |enemy| stats.get(enemy.id as usize) != Some(&enemy.stats)));
            }
            files::NAMES => {
                let names = store.names(vfs);

                rows.extend(differing(enemies, |enemy| names.get(enemy.id as usize).map_or(!enemy.name.is_empty(), |name| *name != enemy.name)));
            }
            files::PICTURE_BOOK => {
                let descriptions = store.descriptions(vfs);

                rows.extend(differing(enemies, |enemy| {
                    descriptions.get(enemy.id as usize).map_or(!enemy.description.is_empty(), |text| *text != enemy.description)
                }));
            }
            _ => (),
        }
    }

    rows
}

fn differing<'a>(enemies: &'a [EnemyEntry], changed: impl Fn(&EnemyEntry) -> bool + 'a) -> impl Iterator<Item = u32> + 'a {
    enemies.iter().filter(move |enemy| changed(enemy)).map(|enemy| enemy.id)
}

pub fn scan_single(id: u32, vault: &Vault, show_invalid: bool) -> Option<EnemyEntry> {
    let vfs = &vault.vfs;

    let table = vault.vds.enemies.stats(vfs);
    let stats = table.get(id as usize)?.clone();

    let name = vault.vds.enemies.names(vfs).get(id as usize).cloned().unwrap_or_default();
    let description = vault.vds.enemies.descriptions(vfs).get(id as usize).cloned().unwrap_or_default();

    process_enemy_entry(id, vfs, stats, name, description, show_invalid, highest_width(table.len()))
}

pub fn vault_width(vault: &Vault) -> usize {
    highest_width(vault.vds.enemies.stats(&vault.vfs).len())
}

pub fn roster_width(enemies: &[EnemyEntry]) -> usize {
    enemies.first().map_or(0, |enemy| enemy.id_width)
}

pub fn fit_ids(enemies: &mut [EnemyEntry], vault: &Vault) {
    let width = vault_width(vault);

    for enemy in enemies {
        enemy.id_width = width;
    }
}

fn highest_width(rows: usize) -> usize {
    id_width(rows.checked_sub(1).and_then(|last| u32::try_from(last).ok()))
}

fn process_enemy_entry(id: u32, vfs: &Vfs, stats: Entity, name: String, description: Vec<String>, show_invalid: bool, id_width: usize) -> Option<EnemyEntry> {
    let resolved_icon = resolve_icon(vfs, id, show_invalid, false);

    if !valid_icon(id, resolved_icon.as_ref(), show_invalid) {
        return None;
    }

    let mut atk_anim_frames = None;
    if let Some(resolved_atk) = vfs.find(&files::maanim_file(id, 2))
        && let Ok(bytes) = vfs.read(&resolved_atk) {
        atk_anim_frames = Animation::scan_attack(&bytes, Faction::Enemy);
    }

    Some(EnemyEntry { id, name, description, stats, icon_path: resolved_icon, atk_anim_frames, id_width })
}
