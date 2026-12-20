use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use sha2::{Digest, Sha256};
use tracing::{error, info, warn};

use super::demand::Demand;

const PARTIAL: &str = "partial";
const IDLE: &str = "idle-";

pub(crate) struct Cache {
    dir: PathBuf,
    cap: u64,
    demand: Arc<Demand>,
    held: Mutex<Held>,
}

#[derive(Default)]
struct Held {
    entries: HashMap<String, Entry>,
    total: u64,
}

struct Entry {
    size: u64,
    used: SystemTime,
}

struct Group {
    worth: f64,
    used: SystemTime,
    names: Vec<String>,
}

pub(crate) struct Key(String);

impl Key {
    pub(crate) fn text(&self) -> &str {
        &self.0
    }
}

pub(crate) struct Recipe(Sha256);

impl Recipe {
    pub(crate) fn add(&mut self, part: &[u8]) {
        self.0.update((part.len() as u64).to_le_bytes());
        self.0.update(part);
    }

    pub(crate) fn finish(self) -> Key {
        let digest = self.0.finalize();
        let mut hex = String::with_capacity(digest.len() * 2);

        for byte in digest {
            let _ = write!(hex, "{byte:02x}");
        }

        Key(hex)
    }
}

impl Cache {
    pub(crate) fn open(dir: PathBuf, cap: u64, demand: Arc<Demand>) -> io::Result<Self> {
        let partial = dir.join(PARTIAL);

        if partial.exists() {
            fs::remove_dir_all(&partial)?;
        }

        fs::create_dir_all(&partial)?;

        let mut held = Held::default();

        for entry in fs::read_dir(&dir)?.flatten() {
            let Ok(meta) = entry.metadata() else { continue };

            if !meta.is_file() {
                continue;
            }

            let name = entry.file_name().to_string_lossy().into_owned();
            let used = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);

            held.total += meta.len();
            held.entries.insert(name, Entry { size: meta.len(), used });
        }

        info!(files = held.entries.len(), megabytes = held.total / (1024 * 1024), cap_megabytes = cap / (1024 * 1024), "Cache opened");

        let cache = Self { dir, cap, demand, held: Mutex::new(held) };

        cache.evict(None);

        Ok(cache)
    }

    pub(crate) fn recipe(&self, stamp: &str) -> Recipe {
        let mut recipe = Recipe(Sha256::new());

        recipe.add(stamp.as_bytes());
        recipe
    }

    pub(crate) fn get(&self, key: &Key, extension: &str) -> Option<Vec<u8>> {
        let name = file_name(key, extension);
        let path = self.dir.join(&name);
        let now = SystemTime::now();

        {
            let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
            let entry = held.entries.get_mut(&name)?;

            entry.used = now;
        }

        match fs::read(&path) {
            Ok(bytes) => {
                if let Err(err) = File::options().write(true).open(&path).and_then(|file| file.set_modified(now)) {
                    warn!(file = name, "A cache hit could not be marked as used: {}", err);
                }

                Some(bytes)
            }
            Err(err) => {
                warn!(file = name, "A cached file could not be read, it is made again: {}", err);
                self.forget(&name);
                None
            }
        }
    }

    pub(crate) fn cap(&self) -> u64 {
        self.cap
    }

    pub(crate) fn size(&self, key: &Key, extension: &str) -> Option<u64> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner).entries.get(&file_name(key, extension)).map(|entry| entry.size)
    }

    pub(crate) fn scratch(&self, key: &Key, extension: &str) -> PathBuf {
        self.dir.join(PARTIAL).join(file_name(key, extension))
    }

    pub(crate) fn idle_scratch(&self, key: &Key, extension: &str) -> PathBuf {
        self.dir.join(PARTIAL).join(format!("{IDLE}{}", file_name(key, extension)))
    }

    pub(crate) fn admit(&self, key: &Key, extension: &str, from: &Path) -> io::Result<Vec<u8>> {
        let name = file_name(key, extension);
        let path = self.dir.join(&name);

        fs::rename(from, &path)?;

        let bytes = fs::read(&path)?;

        {
            let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);

            if let Some(old) = held.entries.insert(name, Entry { size: bytes.len() as u64, used: SystemTime::now() }) {
                held.total = held.total.saturating_sub(old.size);
            }

            held.total += bytes.len() as u64;
        }

        self.evict(Some(key));

        Ok(bytes)
    }

    pub(crate) fn keep(&self, key: &Key, extension: &str, bytes: &[u8]) -> io::Result<()> {
        let staged = self.scratch(key, extension);

        fs::write(&staged, bytes)?;
        self.admit(key, extension, &staged).map(|_| ())
    }

    fn forget(&self, name: &str) {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);

        if let Some(old) = held.entries.remove(name) {
            held.total = held.total.saturating_sub(old.size);
        }
    }

    fn evict(&self, fresh: Option<&Key>) {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);

        if held.total <= self.cap {
            return;
        }

        let worths = self.demand.worths();
        let mut groups: HashMap<&str, Group> = HashMap::new();

        for (name, entry) in &held.entries {
            let stem = name.split('.').next().unwrap_or(name);

            if fresh.is_some_and(|fresh| fresh.text() == stem) {
                continue;
            }

            let group = groups.entry(stem).or_insert_with(|| Group { worth: worths.get(stem).copied().unwrap_or_default(), used: entry.used, names: Vec::new() });

            group.used = group.used.max(entry.used);
            group.names.push(name.clone());
        }

        let mut groups: Vec<Group> = groups.into_values().collect();

        groups.sort_by(|one, other| one.worth.total_cmp(&other.worth).then(one.used.cmp(&other.used)));

        for group in groups {
            if held.total <= self.cap {
                break;
            }

            for name in group.names {
                if let Some(entry) = held.entries.remove(&name) {
                    held.total = held.total.saturating_sub(entry.size);
                }

                if let Err(err) = fs::remove_file(self.dir.join(&name)) {
                    error!(file = name, "An evicted cache file could not be deleted: {}", err);
                }
            }
        }
    }
}

fn file_name(key: &Key, extension: &str) -> String {
    format!("{}.{}", key.0, extension)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::demand::{Subject, Wish};
    use crate::request::grammar::Overlays;
    use crate::export::render::{Clip, Format, Options};

    const SIZE: usize = 10;

    fn key(text: &str) -> Key {
        Key(text.to_owned())
    }

    fn wish(id: u32) -> Wish {
        Wish::Motion(Subject::Enemy(id), Options { clip: Clip::Attack, format: Format::Avif, range: None, cull: None, overlays: Overlays::default(), looping: None, background: false, quality: None, compression: None })
    }

    // What nobody's request points at goes first, then the least wanted, and a favorite outlives both however long it sat unused.
    #[test]
    fn the_least_wanted_files_go_first() {
        let root = std::env::temp_dir().join(format!("hagane-cache-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();

        let demand = Arc::new(Demand::at(&root));
        let cache = Cache::open(root.join("files"), 3 * 2 * SIZE as u64, Arc::clone(&demand)).unwrap();
        let keep = |name: &str| {
            cache.keep(&key(name), "name", &[0; SIZE]).unwrap();
            cache.keep(&key(name), "avif", &[0; SIZE]).unwrap();
        };
        let held = |name: &str| (cache.size(&key(name), "avif").is_some(), cache.size(&key(name), "name").is_some());

        for user in 0..3 {
            demand.note(user, wish(1), "favorite".to_owned());
        }

        demand.note(0, wish(2), "rare".to_owned());
        keep("favorite");
        keep("rare");
        keep("leftover");
        keep("new");

        assert_eq!(held("leftover"), (false, false), "a file and its name leave together");
        assert_eq!([held("favorite"), held("rare"), held("new")], [(true, true); 3]);

        demand.note(0, wish(3), "new".to_owned());
        demand.note(1, wish(3), "new".to_owned());
        keep("next");

        assert_eq!(held("rare"), (false, false));
        assert_eq!([held("favorite"), held("new"), held("next")], [(true, true); 3]);
        fs::remove_dir_all(&root).unwrap();
    }
}
