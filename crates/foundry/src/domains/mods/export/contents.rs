use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use tracing::{debug, error, warn};

use crate::common::system::console;
use crate::domains::mods::{METADATA, ModMetadata};
use crate::systems::apk::{bcx, modify::ModIcons, native};
use crate::Vfs;

pub(super) fn meta(mod_dir: &Path, into: &Path) -> Result<PathBuf, String> {
    let path = into.join(METADATA);

    ModMetadata::load(mod_dir).write(&path).map_err(|reason| {
        error!(path = %path.display(), reason = %reason, "Could not write the mod's details");
        format!("Could not write the mod's details: {reason}")
    })?;

    Ok(path)
}

pub(super) struct Contents {
    pub(super) files: BTreeMap<String, PathBuf>,
}

pub(super) struct Kept {
    pub(super) icons: ModIcons,
    pub(super) libraries: Vec<(String, PathBuf)>,
    pub(super) patch_files: Vec<(String, PathBuf)>,
}

impl Contents {
    pub(super) fn index(mod_dir: &Path, log: &impl Fn(String)) -> Result<Self, String> {
        let Some(mount) = mod_dir.file_name().and_then(OsStr::to_str) else {
            return Err("Mod folder has no usable name".to_string());
        };

        let vfs = Vfs::detached();
        vfs.create(mod_dir).map_err(|error| error.to_string())?;

        let mut files = BTreeMap::new();

        for key in vfs.keys(mount) {
            if let Some(path) = vfs.locate(&key) {
                files.insert(String::from(key), path);
            }
        }

        for conflict in vfs.conflicts() {
            let places = conflict.paths.len();

            if native::is_library(&conflict.key) {
                error!(file = %conflict.key, places, "Two libraries in the mod share one name");
                return Err(format!("'{}' is in {places} places in the mod. Give each library its own name, like arm64-v8a.so", conflict.key));
            }

            if bcx::is_bcx(&conflict.key) {
                error!(file = %conflict.key, places, "Two patch files in the mod share one name");
                return Err(format!("'{}' is in {places} places in the mod, a mod can hold one patch file", conflict.key));
            }

            let Some(first) = conflict.paths.into_iter().min() else { continue; };

            warn!(file = %conflict.key, path = %first.display(), "Duplicate mod file, keeping the shallowest match");
            log(console::warn(format!("'{}' is in {} places in the mod, keeping one", conflict.key, places)));

            files.insert(String::from(conflict.key), first);
        }

        debug!(mount = mount, files = files.len(), "Mod indexed for export");
        Ok(Self { files })
    }

    pub(super) fn split(&mut self) -> Kept {
        let icons = ModIcons::resolve(|name| self.files.remove(name));

        Kept { icons, libraries: self.take(native::is_library), patch_files: self.take(bcx::is_bcx) }
    }

    pub(super) fn remove(&mut self, name: &str) -> Option<PathBuf> {
        self.files.remove(name)
    }

    fn take(&mut self, matches: impl Fn(&str) -> bool) -> Vec<(String, PathBuf)> {
        self.files.extract_if(.., |name, _| matches(name)).collect()
    }

    pub(super) fn into_values(self) -> Vec<PathBuf> {
        self.files.into_values().collect()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    // Keeping one of two same-named libraries would quietly drop an architecture.
    #[test]
    fn two_libraries_with_one_name_refuse_the_export() {
        let root = std::env::temp_dir().join(format!("hagane-twin-libs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);

        for folder in ["arm64-v8a", "x86_64"] {
            fs::create_dir_all(root.join(folder)).expect("folder");
            fs::write(root.join(folder).join("libnative-lib.so"), folder).expect("library");
        }

        let refused = Contents::index(&root, &|_| {});
        let _ = fs::remove_dir_all(&root);

        assert!(refused.is_err_and(|error| error.contains("libnative-lib.so")));
    }

    // Wherever they sit, the mod's own details, icons, libraries and patch file never count as game data.
    #[test]
    fn only_game_data_is_left_after_the_split() {
        let root = std::env::temp_dir().join(format!("hagane-split-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);

        for file in [".meta", "icons/icon.png", "deep/x86.so", "offline.bcx", "assets/unit001.csv", "anywhere/else/img015.png"] {
            let path = root.join(file);
            fs::create_dir_all(path.parent().expect("parent")).expect("folder");
            fs::write(path, file).expect("file");
        }

        let mut contents = Contents::index(&root, &|_| {}).expect("indexed");
        let kept = contents.split();
        let left: Vec<&str> = contents.files.keys().map(String::as_str).collect();
        let _ = fs::remove_dir_all(&root);

        assert_eq!(left, ["img015.png", "unit001.csv"]);
        assert!(!kept.icons.is_empty());
        assert_eq!(kept.libraries.len(), 1);
        assert_eq!(kept.patch_files.len(), 1);
    }
}
