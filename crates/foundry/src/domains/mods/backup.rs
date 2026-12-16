use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use tracing::{debug, error};

use crate::common::architecture;

use super::CACHE;

const BACKUP: &str = ".backup";
const STAGING: &str = ".backup.part";

const KEPT: [&str; 3] = [BACKUP, STAGING, CACHE];

fn root(mod_name: &str) -> PathBuf {
    Path::new(architecture::MODS).join(mod_name)
}

fn kept(name: &OsStr) -> bool {
    KEPT.iter().any(|held| name == OsStr::new(held))
}

fn clear(path: &Path) -> io::Result<()> {
    match fs::remove_dir_all(path) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

fn remove(path: &Path) -> io::Result<()> {
    if fs::symlink_metadata(path)?.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) }
}

fn copy(from: &Path, into: &Path) -> io::Result<usize> {
    if !from.is_dir() {
        return fs::copy(from, into).map(|_| 1);
    }

    fs::create_dir_all(into)?;

    let mut copied = 0;

    for entry in fs::read_dir(from)? {
        let entry = entry?;

        copied += copy(&entry.path(), &into.join(entry.file_name()))?;
    }

    Ok(copied)
}

fn stage(root: &Path, staging: &Path) -> io::Result<usize> {
    clear(staging)?;
    fs::create_dir_all(staging)?;

    let mut copied = 0;

    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name();

        if kept(&name) {
            continue;
        }

        copied += copy(&entry.path(), &staging.join(&name))?;
    }

    Ok(copied)
}

fn swap(root: &Path, backup: &Path) -> io::Result<()> {
    for entry in fs::read_dir(root)? {
        let entry = entry?;

        if kept(&entry.file_name()) {
            continue;
        }

        remove(&entry.path())?;
    }

    for entry in fs::read_dir(backup)? {
        let entry = entry?;

        fs::rename(entry.path(), root.join(entry.file_name()))?;
    }

    fs::remove_dir_all(backup)
}

pub fn held(mod_name: &str) -> bool {
    root(mod_name).join(BACKUP).is_dir()
}

pub fn save(mod_name: &str) -> Result<usize, String> {
    let root = root(mod_name);
    let staging = root.join(STAGING);
    let backup = root.join(BACKUP);

    let copied = stage(&root, &staging)
        .and_then(|copied| clear(&backup).map(|()| copied))
        .and_then(|copied| fs::rename(&staging, &backup).map(|()| copied))
        .map_err(|err| {
            error!(mod_name, "Failed to back up the mod: {}", err);

            if let Err(left) = clear(&staging) {
                error!(mod_name, "Failed to remove the unfinished backup: {}", left);
            }

            err.to_string()
        })?;

    debug!(mod_name, files = copied, "Backed up the mod");

    Ok(copied)
}

pub fn restore(mod_name: &str) -> Result<(), String> {
    let root = root(mod_name);
    let backup = root.join(BACKUP);

    if !backup.is_dir() {
        error!(mod_name, "Asked to restore a mod that has no backup");
        return Err("This mod has no backup".to_string());
    }

    swap(&root, &backup).map_err(|err| {
        error!(mod_name, "Failed to restore the mod from its backup: {}", err);
        err.to_string()
    })?;

    debug!(mod_name, "Restored the mod from its backup");

    Ok(())
}

#[cfg(test)]
mod tests {
    use std::env;

    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let root = env::temp_dir().join(format!("hagane-backup-{name}-{}", std::process::id()));

            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).expect("scratch root");

            Self(root)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    // Whatever happened to the mod after the backup is gone once it is restored, the backup
    // folder goes with it, and the export cache is never copied or thrown away.
    #[test]
    fn a_restore_brings_back_exactly_what_was_saved() {
        let scratch = Scratch::new("round-trip");
        let root = &scratch.0;
        let backup = root.join(BACKUP);

        fs::create_dir_all(root.join("deep/er")).expect("folders");
        fs::create_dir_all(root.join(CACHE)).expect("cache");
        fs::write(root.join(".meta"), "{}").expect("meta");
        fs::write(root.join("unitbuy.csv"), "saved").expect("table");
        fs::write(root.join("deep/er/a.png"), "art").expect("art");
        fs::write(root.join(CACHE).join("pack"), "big").expect("pack");

        assert_eq!(stage(root, &root.join(STAGING)).expect("stage"), 3);
        fs::rename(root.join(STAGING), &backup).expect("settle");
        assert!(!backup.join(CACHE).exists());

        fs::write(root.join("unitbuy.csv"), "ruined").expect("edit");
        fs::write(root.join("stray.csv"), "new").expect("stray");
        fs::remove_dir_all(root.join("deep")).expect("lost folder");

        swap(root, &backup).expect("restore");

        assert_eq!(fs::read_to_string(root.join("unitbuy.csv")).expect("table"), "saved");
        assert_eq!(fs::read_to_string(root.join("deep/er/a.png")).expect("art"), "art");
        assert_eq!(fs::read_to_string(root.join(".meta")).expect("meta"), "{}");
        assert_eq!(fs::read_to_string(root.join(CACHE).join("pack")).expect("pack"), "big");
        assert!(!root.join("stray.csv").exists());
        assert!(!backup.exists());
    }
}
