use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use tracing::{error, warn};

use foundry::systems::animation::export::{EncoderMessage, EncoderStatus, ExportConfig, ExportFormat, leader};

use crate::prose::Trouble;
use crate::store::cache::{Cache, Key};

use super::render::{Format, Progress};

pub(crate) const JOB_LIMIT: Duration = Duration::from_secs(180);
pub(crate) const FILE_NAME: &str = "name";
pub(crate) const TOO_BIG: &str = "big";
const IN_FLIGHT: usize = 2;
const WATCH: Duration = Duration::from_millis(100);

pub(crate) enum Ended {
    Finished,
    Oversized,
    Late,
    Stopped,
}

pub(crate) struct Feed<'a> {
    pub(crate) config: ExportConfig,
    pub(crate) frames: i32,
    pub(crate) delay: u32,
    pub(crate) limit: u64,
    pub(crate) time: Duration,
    pub(crate) progress: &'a Progress,
}

pub(crate) struct Kept {
    pub(crate) bytes: Vec<u8>,
    pub(crate) name: String,
    pub(crate) key: String,
}

pub(crate) fn recall(cache: &Cache, key: &Key, extension: &str) -> Result<Option<Kept>, Trouble> {
    if cache.get(key, TOO_BIG).is_some() {
        return Err(Trouble::TooBig);
    }

    let Some(bytes) = cache.get(key, extension) else {
        return Ok(None);
    };
    let name = cache.get(key, FILE_NAME).and_then(|name| String::from_utf8(name).ok());

    Ok(name.map(|name| Kept { bytes, name, key: key.text().to_owned() }))
}

pub(crate) fn weight(cache: &Cache, key: &Key, extension: &str) -> Option<u64> {
    cache.size(key, TOO_BIG).map(|_| 0).or_else(|| cache.size(key, FILE_NAME).and(cache.size(key, extension)))
}

pub(crate) fn container(format: Format) -> ExportFormat {
    match format {
        Format::Avif => ExportFormat::Avif,
        Format::WebP => ExportFormat::WebP,
        Format::Gif => ExportFormat::Gif,
    }
}

pub(crate) fn run(feed: Feed<'_>, mut draw: impl FnMut(i32) -> Vec<u8>) -> Ended {
    let Feed { config, frames, delay, limit, time, progress } = feed;
    let (width, height) = (config.width, config.height);
    let (sender, receiver) = mpsc::sync_channel(IN_FLIGHT);
    let (finished, watch) = mpsc::channel::<()>();
    let abort = AtomicBool::new(false);
    let oversized = AtomicBool::new(false);

    progress.total.store(u32::try_from(frames).unwrap_or(0), Ordering::Relaxed);

    thread::scope(|scope| {
        let stop = &abort;

        scope.spawn(move || {
            let (mut worked, mut seen) = (Duration::ZERO, Instant::now());

            while watch.recv_timeout(WATCH).is_err_and(|reason| reason == mpsc::RecvTimeoutError::Timeout) {
                let now = Instant::now();

                if !progress.paused() {
                    worked += now.saturating_duration_since(seen);
                }

                seen = now;

                if progress.halt.load(Ordering::Relaxed) || worked >= time {
                    stop.store(true, Ordering::Relaxed);
                    break;
                }
            }
        });

        let encoder = scope.spawn(|| {
            leader::run(
                config,
                receiver,
                |status| match status {
                    EncoderStatus::Progress(done) => {
                        progress.done.fetch_max(done, Ordering::Relaxed);
                    }
                    EncoderStatus::Size(bytes) if bytes > limit => {
                        oversized.store(true, Ordering::Relaxed);
                        abort.store(true, Ordering::Relaxed);
                    }
                    EncoderStatus::Size(_) | EncoderStatus::Finished => {}
                },
                &abort,
            )
        });

        for at in 0..frames {
            progress.wait();

            if abort.load(Ordering::Relaxed) {
                break;
            }

            if sender.send(EncoderMessage::Frame(draw(at), width, height, delay)).is_err() {
                warn!("The encoder closed before every frame was drawn");
                break;
            }

            progress.drawn.fetch_add(1, Ordering::Relaxed);
        }

        if sender.send(EncoderMessage::Finish).is_err() {
            warn!("The encoder closed before the export could finish");
        }

        drop(sender);

        if encoder.join().is_err() {
            error!("The encoder thread panicked");
        }

        drop(finished);
    });

    if oversized.load(Ordering::Relaxed) {
        return Ended::Oversized;
    }

    if abort.load(Ordering::Relaxed) {
        return if progress.halt.load(Ordering::Relaxed) { Ended::Stopped } else { Ended::Late };
    }

    Ended::Finished
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::Arc;

    use super::*;
    use crate::store::gate::Gate;

    // Someone's request stops the idle work where it stands. The wait costs it no frames and none of its time limit.
    #[test]
    fn paused_work_picks_up_where_it_stopped() {
        const FRAMES: i32 = 8;

        let path = std::env::temp_dir().join(format!("hagane-paused-{}.webp", std::process::id()));
        let config = ExportConfig { width: 16, height: 16, format: ExportFormat::WebP, quality_percent: 80, compression_percent: 0, fps: 30, start_frame: 0, end_frame: FRAMES - 1, output_path: path.clone(), base_name: "paused".to_owned(), background: false };
        let gate = Arc::new(Gate::new());
        let progress = Progress { gate: Some(Arc::clone(&gate)), ..Progress::default() };
        let time = Duration::from_secs(2);
        let hold = gate.hold();

        let ended = thread::scope(|scope| {
            let work = scope.spawn(|| run(Feed { config, frames: FRAMES, delay: 33, limit: u64::MAX, time, progress: &progress }, |at| [at as u8 * 20, 0, 0, 255].repeat(16 * 16)));

            thread::sleep(time + Duration::from_millis(400));
            assert_eq!(progress.drawn.load(Ordering::Relaxed), 0, "the idle work kept drawing through a request");
            drop(hold);

            work.join().unwrap()
        });

        assert!(matches!(ended, Ended::Finished), "the wait counted against the time limit");
        assert_eq!(progress.drawn.load(Ordering::Relaxed), FRAMES as u32);
        assert!(path.exists());
        fs::remove_file(&path).unwrap();
    }
}
