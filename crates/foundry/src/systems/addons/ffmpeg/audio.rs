use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::process::Stdio;

use tracing::{error, info};

use crate::common::system::process;

use super::get_ffmpeg_path;

const MP3_QUALITY: &str = "2";

pub fn mp3(source: &Path, out: &Path) -> Result<(), String> {
    let ffmpeg = get_ffmpeg_path().ok_or("the ffmpeg add-on is not installed")?;

    if let Some(folder) = out.parent() {
        fs::create_dir_all(folder)
            .map_err(|failure| format!("the exports folder could not be created: {failure}"))
            .inspect_err(|message| error!("{message}"))?;
    }

    let output = process::command(ffmpeg)
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(source)
        .args(["-vn", "-c:a", "libmp3lame", "-q:a", MP3_QUALITY, "-f", "mp3", "-y"])
        .arg(out)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|failure| format!("ffmpeg could not be started: {failure}"))
        .inspect_err(|message| error!("{message}"))?;

    if output.status.success() {
        info!(source = %source.display(), out = %out.display(), "Exported a sound as MP3");

        return Ok(());
    }

    let said = String::from_utf8_lossy(&output.stderr);
    let reason = said.lines().map(str::trim).rfind(|line| !line.is_empty()).map_or_else(|| format!("ffmpeg finished with {}", output.status), str::to_owned);

    error!(source = %source.display(), "ffmpeg could not make the MP3: {reason}");

    if let Err(failure) = fs::remove_file(out)
        && failure.kind() != ErrorKind::NotFound
    {
        error!("Partial MP3 {} could not be removed: {failure}", out.display());
    }

    Err(reason)
}
