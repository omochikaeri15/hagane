use std::sync::{Arc, MutexGuard, PoisonError};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use poise::serenity_prelude as serenity;
use tokio::task;
use tracing::{error, info, warn};

use foundry::systems::animation::MotionSet;

use crate::export::encode::Kept;
use crate::export::render::{self, Clip, Options, Planned, Progress};
use crate::library::Library;
use crate::people::whitelist;
use crate::people::usage::{self, Tally};
use crate::prose::{self, Prose, Trouble};
use crate::store::cache::Cache;
use crate::store::demand::{Subject, Wish};

use super::{Data, Error, UPLOAD_LIMIT, blocking};
use super::servers::encodes_for;
use super::voice::{Post, Voice, quiet};

const TICK: Duration = Duration::from_secs(1);
const BAR: usize = 24;
pub(super) const HALT: &str = "halt|";
const HALT_LABEL: &str = "Terminate";
const MEGABYTE: f64 = 1024.0 * 1024.0;

pub(super) struct Running {
    token: u64,
    owner: u64,
    progress: Arc<Progress>,
    stopper: Option<u64>,
}

struct Shift<'a>(&'a Data);

impl Drop for Shift<'_> {
    fn drop(&mut self) {
        running(self.0).take();
    }
}

fn running(data: &Data) -> MutexGuard<'_, Option<Running>> {
    data.running.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn may_stop(owner: u64, presser: u64) -> bool {
    owner == presser || whitelist::admin(presser)
}

fn halt_row(token: u64) -> Vec<serenity::CreateActionRow> {
    vec![serenity::CreateActionRow::Buttons(vec![serenity::CreateButton::new(format!("{HALT}{token:x}")).label(HALT_LABEL).style(serenity::ButtonStyle::Danger)])]
}

fn clock(time: Duration) -> String {
    let seconds = time.as_secs();

    if seconds < 60 { format!("{seconds}s") } else { format!("{}m {:02}s", seconds / 60, seconds % 60) }
}

fn bar(share: f32) -> String {
    let filled = ((BAR as f32 * share.clamp(0.0, 1.0)) as usize).min(BAR);

    format!("`[{}{}]`", "#".repeat(filled), "-".repeat(BAR - filled))
}

fn percent(share: f32) -> String {
    format!("{}%", (share.clamp(0.0, 1.0) * 100.0) as u32)
}

fn progress_bar(title: &str, searching: bool, progress: &Progress, elapsed: Duration) -> String {
    let total = progress.total.load(Ordering::Relaxed);

    if searching && total == 0 {
        let share = elapsed.as_secs_f32() / render::LOOP_LIMIT.as_secs_f32();
        let searched = progress.searched.load(Ordering::Relaxed);
        let window = progress.window.load(Ordering::Relaxed);
        let count = if window > 0 { format!("{}/{window}", searched.min(window)) } else { searched.to_string() };

        return format!("{title}\nSearching • {} • {count}\n{}\nElapsed Time: {} • Estimated Time: under {}", percent(share), bar(share), clock(elapsed), clock(render::LOOP_LIMIT.saturating_sub(elapsed)));
    }

    let drawn = progress.drawn.load(Ordering::Relaxed).min(total);
    let done = progress.done.load(Ordering::Relaxed).min(total);
    let share = if total == 0 { 0.0 } else { (drawn + done) as f32 / (2 * total) as f32 };
    let estimate = if share > 0.0 { clock(Duration::from_secs_f32(elapsed.as_secs_f32() / share * (1.0 - share))) } else { "working it out".to_owned() };

    format!("{title}\nEncoding • {} • {done}/{total}\n{}\nElapsed Time: {} • Estimated Time: {estimate}", percent(share), bar(share), clock(elapsed))
}

pub(super) async fn animate(voice: Voice<'_>, library: Arc<Library>, subject: Subject, set: MotionSet, options: Options, title: String) -> Result<(), Error> {
    let (clip, format, options_looping) = (options.clip, options.format, options.looping.is_some());
    let prose = voice.prose();
    let wish = Wish::Motion(subject, options.clone());
    let cache = Arc::clone(&voice.data().cache);
    let planned = {
        let (library, cache) = (Arc::clone(&library), Arc::clone(&cache));

        task::spawn_blocking(move || render::plan(&library, &cache, &set, &options)).await?
    };
    let job = match planned {
        Ok(None) if clip == Clip::Soul => {
            voice.say(prose::NO_SOUL.filled(prose, &[("unit", &title)])).await?;
            return Ok(());
        }
        Ok(None) => {
            voice.say(prose::NO_CLIP.filled(prose, &[("unit", &title), ("clip", clip.motion())])).await?;
            return Ok(());
        }
        Ok(Some(Planned::Ready(Kept { bytes, .. }))) if bytes.len() > UPLOAD_LIMIT => {
            voice.say(oversized(bytes.len(), prose)).await?;
            return Ok(());
        }
        Ok(Some(Planned::Ready(Kept { bytes, name, key }))) => {
            info!(title, clip = clip.slug(), format = format.extension(), name, "An animation came from the cache");
            voice.post(Post::file(bytes, name)).await?;
            voice.data().demand.note(voice.user().get(), wish, key);
            return Ok(());
        }
        Ok(Some(Planned::Encode(job))) => job,
        Err(trouble) => {
            if let Some(reason) = trouble.unexpected() {
                error!(title, clip = clip.slug(), "An animation could not be prepared: {}", reason);
            }

            voice.say(trouble.told(prose)).await?;
            return Ok(());
        }
    };
    let label = format!("{title} • {} • {}", clip.motion(), format.label());
    let (key, still) = (job.key().to_owned(), job.still());
    let work = move |cache: &Cache, progress: &Progress| job.run(cache, progress, UPLOAD_LIMIT as u64);
    let served = if still { quick(voice, &label, work).await? } else { encoded(voice, label, options_looping, work).await? };

    if served {
        voice.data().demand.note(voice.user().get(), wish, key);
    }

    Ok(())
}

pub(super) async fn quick(voice: Voice<'_>, label: &str, work: impl FnOnce(&Cache, &Progress) -> Result<(Vec<u8>, String), Trouble> + Send + 'static) -> Result<bool, Error> {
    let prose = voice.prose();
    let cache = Arc::clone(&voice.data().cache);

    match blocking(voice.data(), move || work(&cache, &Progress::default())).await? {
        Ok((bytes, _)) if bytes.len() > UPLOAD_LIMIT => voice.say(oversized(bytes.len(), prose)).await?,
        Ok((bytes, name)) => {
            voice.post(Post::file(bytes, name)).await?;
            return Ok(true);
        }
        Err(trouble) => {
            if let Some(reason) = trouble.unexpected() {
                error!(label, "A picture could not be finished: {}", reason);
            }

            voice.say(trouble.told(prose)).await?;
        }
    }

    Ok(false)
}

pub(super) async fn encoded(voice: Voice<'_>, label: String, searching: bool, work: impl FnOnce(&Cache, &Progress) -> Result<(Vec<u8>, String), Trouble> + Send + 'static) -> Result<bool, Error> {
    let prose = voice.prose();

    if !encodes_for(voice.personal(), voice.user()) {
        voice.say(prose::DM_ENCODE.said(prose)).await?;
        return Ok(false);
    }

    let Ok(_encoding) = Arc::clone(&voice.data().encoder).try_acquire_owned() else {
        voice.say(prose::BUSY.said(prose)).await?;
        return Ok(false);
    };
    let _hold = voice.data().gate.hold();
    let started = Instant::now();
    let progress = Arc::new(Progress::default());
    let token = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_nanos() as u64);

    running(voice.data()).replace(Running { token, owner: voice.user().get(), progress: Arc::clone(&progress), stopper: None });

    let _shift = Shift(voice.data());
    let posted = voice.post(Post::text(progress_bar(&label, searching, &progress, Duration::ZERO)).rows(halt_row(token))).await?;
    let mut work = {
        let (cache, progress) = (Arc::clone(&voice.data().cache), Arc::clone(&progress));

        task::spawn_blocking(move || work(&cache, &progress))
    };
    let finished = loop {
        tokio::select! {
            done = &mut work => break done,
            () = tokio::time::sleep(TICK) => {
                if let Err(err) = voice.amend(&posted, Post::text(progress_bar(&label, searching, &progress, started.elapsed())).rows(halt_row(token))).await {
                    warn!("The progress bar could not be updated: {}", err);
                }
            }
        }
    };

    tally(voice, started).await;

    let stopper = running(voice.data()).as_ref().and_then(|held| held.stopper);

    let finished = finished?;
    let served = finished.as_ref().is_ok_and(|(bytes, _)| bytes.len() <= UPLOAD_LIMIT);

    match finished {
        Ok((bytes, _)) if bytes.len() > UPLOAD_LIMIT => voice.amend(&posted, Post::text(oversized(bytes.len(), prose))).await?,
        Ok((bytes, name)) => voice.amend(&posted, Post::file(bytes, name)).await?,
        Err(Trouble::Stopped) => {
            let told = stopper.map_or_else(|| Trouble::Stopped.told(prose), |user| prose::STOPPED_BY.filled(prose, &[("user", &format!("<@{user}>"))]));

            voice.amend(&posted, Post::text(told)).await?;
        }
        Err(trouble) => {
            if let Some(reason) = trouble.unexpected() {
                error!(label, "An export could not be finished: {}", reason);
            }

            voice.amend(&posted, Post::text(trouble.told(prose))).await?;
        }
    }

    Ok(served)
}

async fn tally(voice: Voice<'_>, started: Instant) {
    let (asker, ended) = (voice.asker(), Instant::now());
    let Tally { sessions, busy, alert } = voice.data().usage.lock().unwrap_or_else(PoisonError::into_inner).note(asker, started, ended);

    info!(asker = asker.name(), id = asker.id(), ms = ended.saturating_duration_since(started).as_millis(), sessions, busy_seconds = busy.as_secs(), "An encoding session ended");

    let Some(alert) = alert else {
        return;
    };

    warn!(asker = asker.name(), id = asker.id(), "{}", alert);

    if let Err(err) = serenity::ChannelId::new(usage::ALERT_CHANNEL).send_message(voice.discord(), serenity::CreateMessage::new().content(alert).allowed_mentions(quiet())).await {
        error!(asker = asker.name(), id = asker.id(), "The abuse alert could not be sent: {}", err);
    }
}

pub(super) fn oversized(length: usize, prose: Prose) -> String {
    prose::OVERSIZED.filled(prose, &[("size", &format!("{:.1}", length as f64 / MEGABYTE))])
}

pub(super) async fn on_halt(ctx: &serenity::Context, press: &serenity::ComponentInteraction, data: &Data, rest: &str) -> Result<(), Error> {
    let token = u64::from_str_radix(rest, 16).ok();
    let presser = press.user.id.get();
    let verdict = running(data).as_mut().filter(|held| Some(held.token) == token).map(|held| {
        let allowed = may_stop(held.owner, presser);

        if allowed {
            held.stopper.get_or_insert(presser);
            held.progress.halt.store(true, Ordering::Relaxed);
        }

        (allowed, held.owner)
    });

    match verdict {
        Some((false, owner)) => {
            info!(presser, owner, "A Terminate press was refused");

            let notice = serenity::CreateInteractionResponseMessage::new().content(prose::NOT_YOURS_TO_STOP.said(data.book.prose(presser))).ephemeral(true);

            press.create_response(ctx, serenity::CreateInteractionResponse::Message(notice)).await?;
        }
        Some((true, owner)) => {
            info!(presser, owner, "An encode was terminated by a button press");
            press.create_response(ctx, serenity::CreateInteractionResponse::Acknowledge).await?;
        }
        None => press.create_response(ctx, serenity::CreateInteractionResponse::Acknowledge).await?,
    }

    Ok(())
}
