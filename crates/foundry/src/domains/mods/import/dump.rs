use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

use tracing::{debug, warn};

use crate::domains::mods::{ASSETS, FILES};

pub(super) struct Dump {
    root: PathBuf,
    sizes: HashMap<String, usize>,
}

pub(super) fn shown(name: &str) -> bool {
    !Path::new(name).file_name().is_some_and(|file| file.to_string_lossy().starts_with('.'))
}

impl Dump {
    pub(super) fn new(root: &Path) -> Self {
        Self { root: root.to_path_buf(), sizes: HashMap::new() }
    }

    pub(super) fn place(&mut self, name: &str, bytes: &[u8]) -> bool {
        let relative = Path::new(name);

        if name == FILES || !relative.components().all(|part| matches!(part, Component::Normal(_))) {
            return false;
        }

        let path = if name.starts_with('.') { self.root.join(relative) } else { self.root.join(ASSETS).join(relative) };
        let key = path.to_string_lossy().to_lowercase();

        if self.sizes.get(&key).is_some_and(|held| *held >= bytes.len()) {
            debug!(file = name, "A bigger copy of this file is already in the mod");
            return false;
        }

        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }

        match fs::write(&path, bytes) {
            Ok(()) => {
                self.sizes.insert(key, bytes.len());
                shown(name)
            }
            Err(reason) => {
                warn!(path = %path.display(), reason = %reason, "Could not write an imported file");
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // An APK carries one icon per screen density under one name; the sharpest one is the one to keep.
    // Dot files are the mod's own, so they land in its root without counting as imported files.
    #[test]
    fn a_name_clash_keeps_the_biggest_file_and_dot_files_go_to_the_root_unseen() {
        let root = std::env::temp_dir().join(format!("hagane-dump-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let mut dump = Dump::new(&root);

        assert!(dump.place("icon.png", b"small"));
        assert!(dump.place("icon.png", b"much bigger"));
        assert!(!dump.place("icon.png", b"mid size"));
        assert!(!dump.place(".meta", b"{}"));
        assert!(!dump.place(".files", b"assets/x"));
        assert!(!dump.place("../escape.png", b"x"));

        let kept = fs::read(root.join(ASSETS).join("icon.png")).expect("icon");
        let meta = root.join(".meta").exists();
        let listed = root.join(".files").exists();
        let _ = fs::remove_dir_all(&root);

        assert_eq!(kept, b"much bigger");
        assert!(meta);
        assert!(!listed);
    }
}
