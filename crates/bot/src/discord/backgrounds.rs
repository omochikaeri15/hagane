use std::sync::Arc;

use tokio::task;
use tracing::{error, info};

use crate::prose;
use crate::export::backdrop;
use crate::export::encode::Kept;
use crate::export::render::Progress;
use crate::library::Library;
use crate::people::prefs::Prefs;
use crate::request::grammar::{self, Backing, Kind, Scenery};
use crate::store::cache::Cache;
use crate::store::demand::Wish;

use super::{Data, Error, UPLOAD_LIMIT, open};
use super::encodes::{encoded, oversized, quick};
use super::prefix::prefix_of;
use super::search::{Scope, sought};
use super::stages::listed;
use super::voice::{Post, Voice};

pub(super) const BACKDROP: &str = "g";

async fn send_background(voice: Voice<'_>, library: Arc<Library>, id: u32, scenery: &Scenery, prefs: &Prefs) -> Result<(), Error> {
    let options = backdrop::Options { id, seed: scenery.seed, range: scenery.range, offset: scenery.offset, size: scenery.size, format: scenery.format.unwrap_or(prefs.format), quality: scenery.quality, compression: scenery.compression };
    let format = options.format;
    let wish = Wish::Backdrop(options.clone());
    let planned = {
        let (library, cache) = (Arc::clone(&library), Arc::clone(&voice.data().cache));

        task::spawn_blocking(move || backdrop::plan(&library, &cache, &options)).await?
    };

    match planned {
        Ok(backdrop::Planned::Ready(Kept { bytes, .. })) if bytes.len() > UPLOAD_LIMIT => voice.say(oversized(bytes.len(), prefs.prose)).await,
        Ok(backdrop::Planned::Ready(Kept { bytes, name, key })) => {
            info!(id, format = format.extension(), name, "A background came from the cache");
            voice.post(Post::file(bytes, name)).await?;
            voice.data().demand.note(voice.user().get(), wish, key);

            Ok(())
        }
        Ok(backdrop::Planned::Encode(job)) => {
            let label = format!("Background {id} • {}", format.label());
            let (key, still) = (job.key().to_owned(), job.still());
            let work = move |cache: &Cache, progress: &Progress| job.run(cache, progress, UPLOAD_LIMIT as u64);
            let served = if still { quick(voice, &label, work).await? } else { encoded(voice, label, false, work).await? };

            if served {
                voice.data().demand.note(voice.user().get(), wish, key);
            }

            Ok(())
        }
        Err(trouble) => {
            if let Some(reason) = trouble.unexpected() {
                error!(id, "A background could not be prepared: {}", reason);
            }

            voice.say(trouble.told(prefs.prose)).await
        }
    }
}

pub(super) async fn serve_background(voice: Voice<'_>, scenery: Scenery) -> Result<(), Error> {
    let prefs = voice.data().book.get(voice.user().get());

    voice.working().await?;

    let Some((_guard, library)) = open(voice.data(), &prefs.language).await? else {
        return voice.say(prose::WARMING.said(prefs.prose)).await;
    };
    let numbered = match &scenery.subject {
        Backing::Id(id, typed) if !backdrop::ids(&library).ids.contains(id) => grammar::place(typed).ok().map(|request| (request, &prose::NO_BACKGROUND)),
        _ => None,
    };
    let target = match &scenery.subject {
        Backing::Place(request) => Ok(request.as_ref()),
        Backing::Id(id, _) => numbered.as_ref().map(|(request, _)| request).ok_or(*id),
    };
    let id = match target {
        Err(id) => id,
        Ok(request) => {
            let missing = numbered.as_ref().map_or(&prose::NO_PLACE, |(_, missing)| missing);
            let Some((kind, code)) = sought(voice, &library, &prefs, Scope::Backdrop, request, missing).await? else { return Ok(()) };

            if kind == Kind::Map {
                return listed(voice, &library, &code, BACKDROP, &request.tail).await;
            }

            let Some(found) = library.stage(&code) else {
                return voice.say(prose::NO_STAGE.said(prefs.prose)).await;
            };

            found.stage.background_id
        }
    };

    send_background(voice, Arc::clone(&library), id, &scenery, &prefs).await
}

pub(super) async fn backed(voice: Voice<'_>, data: &Data, owner: u64, code: &str, tail: &str) -> Result<(), Error> {
    let prefs = data.book.get(owner);
    let Some((_guard, library)) = open(data, &prefs.language).await? else {
        return voice.say(prose::WARMING.said(prefs.prose)).await;
    };
    let Some(id) = library.stage(code).map(|found| found.stage.background_id) else {
        return voice.say(prose::NO_STAGE.said(prefs.prose)).await;
    };

    match grammar::scenery(&format!("{id} {tail}")) {
        Ok(scenery) => send_background(voice, Arc::clone(&library), id, &scenery, &prefs).await,
        Err(reason) => voice.say(prose::SEE_HELP.filled(prefs.prose, &[("reason", &reason), ("prefix", &prefix_of(data, owner))])).await,
    }
}
