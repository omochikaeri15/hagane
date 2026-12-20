use std::sync::{Arc, Weak};
use std::time::Duration;

use tokio::sync::RwLock;
use tokio::task;
use tracing::{error, info, warn};

use foundry::domains::cat::animation as cat_animation;
use foundry::domains::enemy::animation as enemy_animation;

use crate::discord;
use crate::export::{backdrop, encode};
use crate::export::render::{self, Format, Progress};
use crate::library::{Catalog, Library};
use crate::people::prefs::ENGLISH;
use crate::prose::Trouble;

use super::cache::{Cache, Key};
use super::demand::{Demand, Subject, Wish};
use super::gate::Gate;

const BEAT: Duration = Duration::from_secs(10);
const QUIET: Duration = Duration::from_secs(10);
const SLACK: u64 = 10;
const MEGABYTE: u64 = 1024 * 1024;

type Shelf = Arc<RwLock<Option<Arc<Catalog>>>>;

enum Work {
    Motion(Box<render::Job>),
    Backdrop(Box<backdrop::Job>),
}

enum Draft {
    Held(u64, String),
    Missing(Work),
}

impl Work {
    fn key(&self) -> &str {
        match self {
            Work::Motion(job) => job.key(),
            Work::Backdrop(job) => job.key(),
        }
    }

    fn run(self, cache: &Cache, progress: &Progress) -> Result<(Vec<u8>, String), Trouble> {
        match self {
            Work::Motion(job) => job.run(cache, progress, discord::UPLOAD_LIMIT as u64),
            Work::Backdrop(job) => job.run(cache, progress, discord::UPLOAD_LIMIT as u64),
        }
    }
}

fn weighed(cache: &Cache, key: &Key, format: Format) -> Option<(u64, String)> {
    encode::weight(cache, key, format.extension()).map(|size| (size, key.text().to_owned()))
}

fn draft(library: &Library, cache: &Cache, wish: &Wish) -> Result<Option<Draft>, Trouble> {
    let vfs = &library.vault.vfs;

    match wish {
        Wish::Motion(subject, options) => {
            let set = match *subject {
                Subject::Cat(id, form) => library.cat(id).filter(|cat| cat.forms.get(form) == Some(&true)).map(|cat| cat_animation::motions(cat, form, vfs)),
                Subject::Enemy(id) => library.enemy(id).map(|enemy| enemy_animation::motions(enemy, vfs)),
            };
            let Some(set) = set else {
                return Ok(None);
            };
            let planned = render::draft(library, cache, &set, options, |key| Ok(weighed(cache, key, options.format)))?;

            Ok(planned.map(|planned| match planned {
                render::Planned::Ready((size, key)) => Draft::Held(size, key),
                render::Planned::Encode(job) => Draft::Missing(Work::Motion(job)),
            }))
        }
        Wish::Backdrop(options) => {
            let planned = backdrop::draft(library, cache, options, |key| Ok(weighed(cache, key, options.format)))?;

            Ok(Some(match planned {
                backdrop::Planned::Ready((size, key)) => Draft::Held(size, key),
                backdrop::Planned::Encode(job) => Draft::Missing(Work::Backdrop(job)),
            }))
        }
    }
}

async fn persist(demand: &Arc<Demand>) {
    let demand = Arc::clone(demand);

    if let Err(err) = task::spawn_blocking(move || demand.save_when_due()).await {
        error!("Saving the remembered requests stopped: {}", err);
    }
}

async fn rest(gate: &Gate) {
    while let Some(left) = QUIET.checked_sub(gate.quiet()).filter(|left| !left.is_zero()) {
        tokio::time::sleep(left).await;
    }
}

async fn warm(shelf: &Shelf, catalog: &Arc<Catalog>, cache: &Arc<Cache>, demand: &Arc<Demand>, gate: &Arc<Gate>) -> bool {
    let wishes = demand.ranked();
    let (requests, budget) = (wishes.len(), cache.cap() - cache.cap() / SLACK);
    let (mut filled, mut made) = (0, 0);

    for wish in wishes {
        persist(demand).await;
        rest(gate).await;

        let guard = Arc::clone(shelf).read_owned().await;

        if !guard.as_ref().is_some_and(|held| Arc::ptr_eq(held, catalog)) {
            info!(made, "Game data changed during the idle work, starting over");
            return false;
        }

        let drafted = {
            let (catalog, cache, wish) = (Arc::clone(catalog), Arc::clone(cache), wish.clone());

            task::spawn_blocking(move || {
                let _guard = guard;

                draft(&catalog.book(ENGLISH), &cache, &wish)
            })
            .await
        };
        let work = match drafted {
            Ok(Ok(Some(Draft::Held(size, key)))) => {
                demand.place(&wish, key);
                filled += size;
                None
            }
            Ok(Ok(Some(Draft::Missing(work)))) => Some(work),
            Ok(Ok(None)) => None,
            Ok(Err(trouble)) => {
                if let Some(reason) = trouble.unexpected() {
                    warn!(?wish, "A remembered request could not be prepared: {}", reason);
                }

                None
            }
            Err(err) => {
                error!(?wish, "Preparing a remembered request stopped: {}", err);
                None
            }
        };

        if let Some(work) = work {
            let progress = Progress { gate: Some(Arc::clone(gate)), ..Progress::default() };
            let (cache, key) = (Arc::clone(cache), work.key().to_owned());

            match task::spawn_blocking(move || work.run(&cache, &progress)).await {
                Ok(Ok((bytes, _))) => {
                    demand.place(&wish, key);
                    filled += bytes.len() as u64;
                    made += 1;
                }
                Ok(Err(trouble)) => {
                    if let Some(reason) = trouble.unexpected() {
                        warn!(?wish, "A remembered request could not be made: {}", reason);
                    }
                }
                Err(err) => error!(?wish, "Making a remembered request stopped: {}", err),
            }
        }

        if filled >= budget {
            info!(made, "The idle work filled the cache");
            break;
        }
    }

    info!(requests, made, megabytes = filled / MEGABYTE, "Idle work finished");

    true
}

pub(crate) async fn keep_warm(shelf: Shelf, cache: Arc<Cache>, demand: Arc<Demand>, gate: Arc<Gate>) {
    let mut warmed: Weak<Catalog> = Weak::new();

    loop {
        tokio::time::sleep(BEAT).await;
        persist(&demand).await;

        let Some(catalog) = shelf.read().await.as_ref().map(Arc::clone) else {
            continue;
        };

        if !Weak::ptr_eq(&warmed, &Arc::downgrade(&catalog)) && warm(&shelf, &catalog, &cache, &demand, &gate).await {
            warmed = Arc::downgrade(&catalog);
        }
    }
}
