use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::common::files::saving::{SaveError, Stamp};

use super::{Entry, MountKey, Vfs, VfsError, admit};

pub trait Scribe: Send + Sync {
    fn write(&self, mount: &str, name: &str, bytes: &[u8]) -> io::Result<()>;
    fn remove(&self, mount: &str, name: &str) -> io::Result<()>;
}

#[cfg(feature = "disk")]
mod plain {
    use std::fs;
    use std::io;
    use std::path::Path;

    use crate::common::files::preview;
    use crate::common::files::saving::{SaveError, Stamp};

    use super::super::{Vfs, VfsError};

    pub(super) fn stamp(path: &Path) -> Option<Stamp> {
        preview::stamp(path)
    }

    pub(super) fn save(path: &Path, body: &[u8], expected: Stamp) -> Result<Stamp, SaveError> {
        preview::save(path, body, expected)
    }

    pub(super) fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
        fs::write(path, bytes)
    }

    pub(super) fn remove(path: &Path) -> io::Result<()> {
        fs::remove_file(path)
    }

    pub(super) fn publish(vfs: &Vfs, mount: &str, path: &Path) -> Result<(), VfsError> {
        vfs.create((mount, path)).map(|_| ())
    }

    pub(super) fn retract(vfs: &Vfs, mount: &str, path: &Path) {
        vfs.destroy((mount, path));
    }
}

#[cfg(not(feature = "disk"))]
mod plain {
    use std::io;
    use std::path::Path;

    use crate::common::files::saving::{SaveError, Stamp};

    use super::super::{Vfs, VfsError};

    fn unwritable(path: &Path) -> io::Error {
        io::Error::new(io::ErrorKind::Unsupported, format!("{} is not held by a mount that can be written", path.display()))
    }

    pub(super) fn stamp(_path: &Path) -> Option<Stamp> {
        None
    }

    pub(super) fn save(path: &Path, _body: &[u8], _expected: Stamp) -> Result<Stamp, SaveError> {
        Err(SaveError::Replace { path: path.to_path_buf(), source: unwritable(path) })
    }

    pub(super) fn write(path: &Path, _bytes: &[u8]) -> io::Result<()> {
        Err(unwritable(path))
    }

    pub(super) fn remove(path: &Path) -> io::Result<()> {
        Err(unwritable(path))
    }

    pub(super) fn publish(_vfs: &Vfs, _mount: &str, path: &Path) -> Result<(), VfsError> {
        Err(VfsError::InvalidPath(path.to_path_buf()))
    }

    pub(super) fn retract(_vfs: &Vfs, _mount: &str, _path: &Path) {}
}

impl Vfs {
    pub fn inscribe(&self, scribe: Arc<dyn Scribe>) {
        if let Ok(mut held) = self.scribe.write() {
            *held = Some(scribe);
        }
    }

    fn seat(&self, path: &Path) -> Option<(MountKey, Box<str>)> {
        let mounts = self.mounts.read().ok()?;

        mounts.iter().filter(|(_, mount)| mount.lazy).find_map(|(key, mount)| {
            let name = path.strip_prefix(&mount.root).ok()?.to_str()?;

            (!name.is_empty() && !name.contains(['/', '\\'])).then(|| (key.clone(), Box::from(name)))
        })
    }

    pub fn lazy(&self, mount: &str) -> bool {
        self.mounts.read().is_ok_and(|mounts| mounts.get(mount).is_some_and(|held| held.lazy))
    }

    pub fn berth(&self, mount: &str, name: &str) -> Option<PathBuf> {
        let mounts = self.mounts.read().ok()?;

        mounts.get(mount).filter(|held| held.lazy).map(|held| held.root.join(name))
    }

    pub fn stamp(&self, path: &Path) -> Option<Stamp> {
        match self.seat(path) {
            Some(_) => self.held(path).0.map(|bytes| Stamp { mtime: 0, len: bytes.len() as u64 }),
            None => plain::stamp(path),
        }
    }

    pub fn save(&self, path: &Path, body: &[u8], expected: Stamp) -> Result<Stamp, SaveError> {
        let Some((mount, name)) = self.seat(path) else {
            return plain::save(path, body, expected);
        };

        if self.stamp(path) != Some(expected) {
            return Err(SaveError::Conflict(path.to_path_buf()));
        }

        self.lodge(&mount, &name, body).map_err(|source| SaveError::Replace { path: path.to_path_buf(), source })?;

        Ok(Stamp { mtime: 0, len: body.len() as u64 })
    }

    pub fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        match self.seat(path) {
            Some((mount, name)) => self.lodge(&mount, &name, bytes),
            None => plain::write(path, bytes),
        }
    }

    pub fn remove(&self, path: &Path) -> io::Result<()> {
        let Some((mount, name)) = self.seat(path) else {
            return plain::remove(path);
        };

        self.scribe()?.remove(&mount, &name)?;

        if let Some(mut mounts) = self.mutate()
            && let Some(held) = mounts.get_mut(&*mount)
        {
            held.files.remove(&*name);
            held.blobs.remove(&*name);

            if let Some(listing) = held.dirs.get_mut("") {
                listing.retain(|listed| **listed != *name);
            }
        }

        self.evict(&name);

        Ok(())
    }

    pub fn publish(&self, mount: &str, path: &Path) -> Result<(), VfsError> {
        match self.seat(path) {
            Some(_) => Ok(()),
            None => plain::publish(self, mount, path),
        }
    }

    pub fn retract(&self, mount: &str, path: &Path) {
        if self.seat(path).is_none() {
            plain::retract(self, mount, path);
        }
    }

    fn scribe(&self) -> io::Result<Arc<dyn Scribe>> {
        self.scribe.read().ok().and_then(|held| held.clone()).ok_or_else(|| io::Error::new(io::ErrorKind::Unsupported, "nothing is set up to write this mount"))
    }

    fn lodge(&self, mount: &str, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.scribe()?.write(mount, name, bytes)?;

        let settled = self.mounts.read().is_ok_and(|mounts| mounts.get(mount).is_some_and(|held| held.files.contains_key(name) && !held.blobs.contains_key(name)));

        if !settled
            && let Some(mut mounts) = self.mutate()
            && let Some(held) = mounts.get_mut(mount)
        {
            held.blobs.remove(name);

            if !held.files.contains_key(name) {
                held.files.insert(name.into(), Entry { path: PathBuf::from(name), mtime: 0, len: 0 });
                admit(held.dirs.entry(Box::from("")).or_default(), name);
            }
        }

        self.evict(name);

        Ok(())
    }
}
