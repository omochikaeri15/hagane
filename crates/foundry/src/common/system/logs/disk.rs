use std::fs::File;
use std::io::{self, ErrorKind, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::{DateTime, Utc};
use tracing::error;

const LIMIT: u64 = 8 * 1024 * 1024;
const DATE_FORMAT: &str = "%Y-%m-%d %H:%M UTC";

struct Log {
    text: String,
    written: Option<SystemTime>,
    skipped: u64,
}

pub fn gather(platform: &str, files: &[PathBuf]) -> Option<String> {
    let parts: Vec<String> = files.iter().filter_map(|path| part(path)).collect();

    (!parts.is_empty()).then(|| format!("Hagane {} on {platform}\n\n{}", crate::VERSION, parts.join("\n")))
}

fn part(path: &Path) -> Option<String> {
    let log = match read(path) {
        Ok(log) => log,
        Err(err) if err.kind() == ErrorKind::NotFound => return None,
        Err(err) => {
            error!(path = %path.display(), "A log could not be read for the download: {err}");
            return None;
        }
    };
    let name = path.file_name()?.to_string_lossy();
    let written = log.written.map_or_else(String::new, |at| format!(", last written {}", DateTime::<Utc>::from(at).format(DATE_FORMAT)));
    let skipped = if log.skipped > 0 { format!(", first {} bytes left out", log.skipped) } else { String::new() };

    Some(format!("==== {name}{written}{skipped} ====\n{}\n", log.text.trim_end()))
}

fn read(path: &Path) -> io::Result<Log> {
    let mut file = File::open(path)?;
    let meta = file.metadata()?;
    let skipped = meta.len().saturating_sub(LIMIT);
    let mut bytes = Vec::new();

    file.seek(SeekFrom::Start(skipped))?;
    file.take(LIMIT).read_to_end(&mut bytes)?;

    Ok(Log { text: String::from_utf8_lossy(&bytes).into_owned(), written: meta.modified().ok(), skipped })
}

#[cfg(test)]
mod tests {
    use std::{env, fs, process};

    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = env::temp_dir().join(format!("hagane-logs-{name}-{}", process::id()));

        fs::create_dir_all(&folder).unwrap();
        folder
    }

    // most people never crashed, so a missing file is normal and only having none at all means there is nothing to send
    #[test]
    fn a_download_holds_every_log_there_is_in_order() {
        let folder = folder("order");
        let files = ["crash.txt", "log.prev.txt", "log.txt"].map(|name| folder.join(name));

        assert!(gather("linux", &files).is_none());

        fs::write(&files[0], "Hagane crashed!\n").unwrap();
        fs::write(&files[2], "this launch\n").unwrap();

        let text = gather("linux", &files).unwrap();

        fs::remove_dir_all(&folder).unwrap();

        assert!(text.starts_with(&format!("Hagane {} on linux\n\n==== crash.txt, last written ", crate::VERSION)));
        assert!(text.find("Hagane crashed!") < text.find("==== log.txt") && text.ends_with("this launch\n"));
        assert!(!text.contains("log.prev.txt"));
    }

    // GitHub takes 25 MB at most, and the end of a log is the part that shows what broke
    #[test]
    fn a_huge_log_keeps_its_end() {
        let folder = folder("huge");
        let file = folder.join("log.txt");

        fs::write(&file, format!("the start\n{}\nthe end\n", "x".repeat(LIMIT as usize))).unwrap();

        let text = gather("linux", &[file]).unwrap();

        fs::remove_dir_all(&folder).unwrap();

        assert!(text.ends_with("the end\n") && !text.contains("the start"));
        assert!(text.contains("bytes left out") && text.len() < LIMIT as usize + 1024);
    }
}
