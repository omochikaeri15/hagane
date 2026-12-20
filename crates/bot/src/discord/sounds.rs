use std::sync::Arc;

use poise::serenity_prelude as serenity;
use tracing::{error, info};

use foundry::domains::stage::sheet;

use crate::export::audio;
use crate::library::Library;
use crate::prose::{self, Line};
use crate::request::lookup;
use crate::request::grammar::{self, Kind, Request};
use crate::store::demand::Topic;

use super::{Data, Error, UPLOAD_LIMIT, blocking, counted, open};
use super::encodes::oversized;
use super::presses::refuse;
use super::search::{Scope, sought};
use super::stages::listed;
use super::voice::{Post, Voice};

pub(super) const THEME: &str = "t";
pub(super) const THEME_PRESS: &str = "theme|";
pub(super) const BOSS: &str = "boss";
pub(super) const STANDARD: &str = "standard";

fn theme_rows(owner: u64, code: &str, boss: bool) -> Vec<serenity::CreateActionRow> {
    let button = |label: &str, slug: &str, shown: bool| serenity::CreateButton::new(format!("{THEME_PRESS}{owner}|{code}|{slug}")).label(label).style(if shown { serenity::ButtonStyle::Success } else { serenity::ButtonStyle::Secondary });

    vec![serenity::CreateActionRow::Buttons(vec![button("Standard", STANDARD, !boss), button("Boss", BOSS, boss)])]
}

async fn send_theme(voice: Voice<'_>, library: Arc<Library>, code: String, boss: bool) -> Result<Option<Topic>, Error> {
    let prose = voice.prose();
    let Some(found) = library.stage(&code) else {
        return voice.say(prose::NO_STAGE.said(prose)).await.map(|()| None);
    };
    let other = sheet::boss_track(found.stage);
    let id = match (boss, other) {
        (false, _) => found.stage.init_track,
        (true, Some(track)) => track,
        (true, None) => return voice.say(prose::NO_BOSS_THEME.filled(prose, &[("stage", found.name())])).await.map(|()| None),
    };
    let text = format!("**{}**", lookup::stage_title(&library, &found));
    let rows = if other.is_some() { theme_rows(voice.user().get(), &code, boss) } else { Vec::new() };
    let played = {
        let (library, cache) = (Arc::clone(&library), Arc::clone(&voice.data().cache));

        blocking(voice.data(), move || audio::track(&library, &cache, id)).await?
    };

    match played {
        Ok(None) => voice.say(prose::NO_AUDIO.said(prose)).await.map(|()| None),
        Ok(Some(track)) if track.bytes.len() > UPLOAD_LIMIT => voice.say(oversized(track.bytes.len(), prose)).await.map(|()| None),
        Ok(Some(track)) => voice.post(Post { text, files: vec![(track.bytes, track.name)], rows, ..Post::default() }).await.map(|_| Some(Topic::Track(id))),
        Err(trouble) => {
            if let Some(reason) = trouble.unexpected() {
                error!(code, id, "A stage's theme could not be sent: {}", reason);
            }

            voice.say(trouble.told(prose)).await.map(|()| None)
        }
    }
}

pub(super) async fn themed(voice: Voice<'_>, data: &Data, owner: u64, code: &str, boss: bool) -> Result<Option<Topic>, Error> {
    let Some((_guard, library)) = open(data, &data.book.get(owner).language).await? else {
        return voice.say(prose::WARMING.said(voice.prose())).await.map(|()| None);
    };

    send_theme(voice, library, code.to_owned(), boss).await
}

pub(super) async fn serve_theme(voice: Voice<'_>, request: Request, boss: bool, missing: &Line) -> Result<(), Error> {
    let prefs = voice.data().book.get(voice.user().get());

    voice.working().await?;

    let Some((_guard, library)) = open(voice.data(), &prefs.language).await? else {
        return voice.say(prose::WARMING.said(prefs.prose)).await;
    };
    let request = Request { tail: if boss { BOSS } else { STANDARD }.to_owned(), ..request };
    let Some((kind, code)) = sought(voice, &library, &prefs, Scope::Theme, &request, missing).await? else { return Ok(()) };

    match kind {
        Kind::Map => listed(voice, &library, &code, THEME, &request.tail).await,
        _ => send_theme(voice, Arc::clone(&library), code, boss).await.map(|served| counted(voice, served)),
    }
}

pub(super) async fn on_theme(ctx: &serenity::Context, press: &serenity::ComponentInteraction, data: &Data, rest: &str) -> Result<(), Error> {
    let mut parts = rest.splitn(3, '|');
    let owner = parts.next().and_then(|owner| owner.parse::<u64>().ok());
    let (Some(owner), Some(code), Some(slug)) = (owner, parts.next(), parts.next()) else { return Ok(()) };

    if press.user.id.get() != owner {
        return refuse(ctx, press, data).await;
    }

    press.create_response(ctx, serenity::CreateInteractionResponse::Acknowledge).await?;
    themed(Voice::Press(ctx, press, data), data, owner, code, slug == BOSS).await.map(|_| ())
}

pub(super) async fn serve_audio(voice: Voice<'_>, id: u32, typed: String) -> Result<(), Error> {
    let prefs = voice.data().book.get(voice.user().get());

    voice.working().await?;

    let found = {
        let Some((_guard, library)) = open(voice.data(), &prefs.language).await? else {
            return voice.say(prose::WARMING.said(prefs.prose)).await;
        };
        let cache = Arc::clone(&voice.data().cache);

        blocking(voice.data(), move || audio::track(&library, &cache, id)).await?
    };

    match (found, grammar::place(&typed)) {
        (Ok(None), Ok(request)) => serve_theme(voice, request, false, &prose::NO_AUDIO).await,
        (Ok(None), Err(_)) => voice.say(prose::NO_AUDIO.said(prefs.prose)).await,
        (Ok(Some(track)), _) if track.bytes.len() > UPLOAD_LIMIT => voice.say(oversized(track.bytes.len(), prefs.prose)).await,
        (Ok(Some(track)), _) => {
            if !track.cached {
                info!(id, bytes = track.bytes.len(), "A sound effect was converted");
            }

            voice.post(Post::file(track.bytes, track.name)).await?;
            counted(voice, Some(Topic::Track(id)));

            Ok(())
        }
        (Err(trouble), _) => {
            if let Some(reason) = trouble.unexpected() {
                error!(id, "A track could not be sent: {}", reason);
            }

            voice.say(trouble.told(prefs.prose)).await
        }
    }
}
