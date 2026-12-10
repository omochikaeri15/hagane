use std::fs::{self, File};
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use zip::ZipArchive;

use super::{manifest, UniversalTask};

#[derive(Clone)]
pub(super) enum Archive {
    File(Arc<Path>),
    Window { path: Arc<Path>, start: u64, length: u64 },
    Held(Arc<[u8]>),
}

#[derive(Clone)]
pub(super) enum Source {
    Disk,
    Stored { archive: Archive, start: u64, length: u64 },
    Compressed { archive: Archive, index: usize, length: u64 },
}

pub(super) struct Listing {
    pub(super) path: PathBuf,
    pub(super) list: Source,
    pub(super) pack: Option<Source>,
}

impl Listing {
    pub(super) fn disk(path: PathBuf) -> Self {
        let pack = path.with_extension("pack").exists().then_some(Source::Disk);

        Self { path, list: Source::Disk, pack }
    }
}

pub(super) enum Handle<'a> {
    File(File),
    Window(Window),
    Held(Cursor<&'a [u8]>),
}

pub(super) struct Window {
    file: File,
    start: u64,
    length: u64,
    at: u64,
}

impl Archive {
    pub(super) fn open(&self) -> io::Result<Handle<'_>> {
        match self {
            Archive::File(path) => File::open(path).map(Handle::File),
            Archive::Window { path, start, length } => {
                let mut file = File::open(path)?;

                file.seek(SeekFrom::Start(*start))?;

                Ok(Handle::Window(Window { file, start: *start, length: *length, at: 0 }))
            }
            Archive::Held(bytes) => Ok(Handle::Held(Cursor::new(bytes.as_ref()))),
        }
    }

    fn span(&self, start: u64, length: u64) -> io::Result<io::Take<Handle<'_>>> {
        let mut handle = self.open()?;

        handle.seek(SeekFrom::Start(start))?;

        Ok(handle.take(length))
    }
}

impl Read for Handle<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Handle::File(file) => file.read(buffer),
            Handle::Window(window) => window.read(buffer),
            Handle::Held(cursor) => cursor.read(buffer),
        }
    }
}

impl Seek for Handle<'_> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        match self {
            Handle::File(file) => file.seek(position),
            Handle::Window(window) => window.seek(position),
            Handle::Held(cursor) => cursor.seek(position),
        }
    }
}

impl Read for Window {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let left = usize::try_from(self.length.saturating_sub(self.at)).unwrap_or(usize::MAX);
        let wanted = buffer.len().min(left);
        let read = self.file.read(&mut buffer[..wanted])?;

        self.at += read as u64;

        Ok(read)
    }
}

impl Seek for Window {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        let target = match position {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::End(offset) => self.length.checked_add_signed(offset),
            SeekFrom::Current(offset) => self.at.checked_add_signed(offset),
        };

        let target = target.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "seek before the start of the window"))?;

        self.file.seek(SeekFrom::Start(self.start + target))?;
        self.at = target;

        Ok(target)
    }
}

impl Source {
    pub(super) fn size(&self, path: &Path) -> u64 {
        match self {
            Source::Disk => fs::metadata(path).map_or(0, |data| data.len()),
            Source::Stored { length, .. } | Source::Compressed { length, .. } => *length,
        }
    }

    pub(super) fn load(&self, path: &Path) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();

        match self {
            Source::Disk => return fs::read(path),
            Source::Stored { archive, start, length } => archive.span(*start, *length)?.read_to_end(&mut bytes)?,
            Source::Compressed { archive, index, .. } => {
                let mut zip = ZipArchive::new(archive.open()?).map_err(io::Error::other)?;

                zip.by_index(*index).map_err(io::Error::other)?.read_to_end(&mut bytes)?
            }
        };

        Ok(bytes)
    }

    pub(super) fn hash(&self, path: &Path) -> io::Result<u64> {
        match self {
            Source::Disk => manifest::hash_file(path),
            Source::Stored { archive, start, length } => manifest::hash_reader(archive.span(*start, *length)?),
            Source::Compressed { .. } => self.load(path).map(|bytes| manifest::hash(&bytes)),
        }
    }
}

pub(super) fn window(task: &UniversalTask, wanted: usize) -> Result<Vec<u8>, String> {
    let pack = task.pack_path.display();
    let opened = |_| format!("Could not open {} while extracting {}", pack, task.final_name);

    let (mut handle, start, length) = match &task.source {
        Source::Disk => {
            let file = File::open(&task.pack_path).map_err(opened)?;
            let length = file.metadata().ok().map(|data| data.len());

            (Handle::File(file), 0, length)
        }
        Source::Stored { archive, start, length } => (archive.open().map_err(opened)?, *start, Some(*length)),
        Source::Compressed { .. } => return cut(&task.source.load(&task.pack_path).map_err(opened)?, task, wanted),
    };

    let remaining = length.map_or(wanted, |length| length.saturating_sub(task.byte_offset) as usize);

    if remaining == 0 && wanted > 0 {
        return Err(format!("{} starts past the end of {}", task.final_name, pack));
    }

    let mut encrypted = vec![0u8; wanted.min(remaining)];

    handle.seek(SeekFrom::Start(start + task.byte_offset))
        .map_err(|_| format!("Could not seek to {} in {}", task.byte_offset, pack))?;

    handle.read_exact(&mut encrypted)
        .map_err(|error| format!("Could not read {} from {}: {}", task.final_name, pack, error))?;

    Ok(encrypted)
}

fn cut(bytes: &[u8], task: &UniversalTask, wanted: usize) -> Result<Vec<u8>, String> {
    let tail = usize::try_from(task.byte_offset).ok().and_then(|offset| bytes.get(offset..)).unwrap_or_default();

    if tail.is_empty() && wanted > 0 {
        return Err(format!("{} starts past the end of {}", task.final_name, task.pack_path.display()));
    }

    Ok(tail[..wanted.min(tail.len())].to_vec())
}
