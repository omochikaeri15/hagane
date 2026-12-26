use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};

use crate::Vfs;

pub fn ensure(vfs: &Vfs, mod_name: &str, source: &Path) -> io::Result<PathBuf> {
    let name = source.file_name().and_then(OsStr::to_str).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "the source path has no file name"))?;

    ensure_as(vfs, mod_name, source, name)
}

pub fn ensure_as(vfs: &Vfs, mod_name: &str, source: &Path, name: &str) -> io::Result<PathBuf> {
    if let Some(held) = vfs.rooted(mod_name, name) {
        return Ok(held);
    }

    super::lodge(vfs, mod_name, name, &vfs.read(source)?)
}
