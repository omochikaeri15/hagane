mod admin;
mod aliases;
mod backgrounds;
#[allow(unreachable_code)]
mod commands;
mod encodes;
mod feed;
mod help;
mod leaks;
mod lineups;
mod lists;
mod notices;
mod panels;
mod plates;
mod popular;
mod prefix;
mod presses;
mod search;
mod servers;
mod settings;
mod sounds;
mod stages;
mod statblocks;
mod talents;
mod units;
mod updates;
mod versus;
mod voice;
mod widgets;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use poise::{FrameworkError, serenity_prelude as serenity};
use tokio::task;
use tokio::sync::{Notify, OwnedRwLockReadGuard, RwLock, Semaphore};
use tracing::{debug, error, info, warn};

use foundry::common::system::architecture;
use foundry::domains::settings::Stamp;

use crate::config::Config;
use crate::feed::board::Board;
use crate::feed::outage;
use crate::library::{self, Catalog, Library, Remote};
use crate::library::wiki::Wiki;
use crate::people::prefs::{self, Book};
use crate::people::usage::Ledger;
use crate::prose::{self, Prose};
use crate::store::idle;
use crate::store::cache::Cache;
use crate::store::demand::{Demand, Topic};
use crate::store::gate::Gate;
use crate::store::queue::Queue;
use crate::store::update::{Journal, Line, Roll};

use encodes::Running;
use lists::Lists;
use panels::Panels;
use prefix::{invocation, unasked};
use search::{Scope, asked};
use servers::{on_event, refusal};
use stages::Jumps;
use voice::{Voice, Waits, say};

const REFRESH: Duration = Duration::from_secs(60);
const WIKI_RETRY: Duration = Duration::from_secs(60 * 60);
pub(crate) const UPLOAD_LIMIT: usize = 20 * 1024 * 1024;
type Error = Box<dyn std::error::Error + Send + Sync>;
type Context<'a> = poise::Context<'a, Data, Error>;
type Shelf = Arc<RwLock<Option<Arc<Catalog>>>>;
type Guard = OwnedRwLockReadGuard<Option<Arc<Catalog>>>;

pub(crate) struct Data {
    shelf: Shelf,
    cache: Arc<Cache>,
    queue: Arc<Queue>,
    encoder: Arc<Semaphore>,
    gate: Arc<Gate>,
    demand: Arc<Demand>,
    running: Mutex<Option<Running>>,
    book: Arc<Book>,
    lists: Mutex<Lists>,
    panels: Mutex<Panels>,
    jumps: Mutex<Jumps>,
    usage: Mutex<Ledger>,
    waits: Waits,
    board: Arc<Board>,
    commands: Vec<String>,
}

pub(crate) async fn run(config: Config, cache: Cache, demand: Arc<Demand>) -> Result<(), Error> {
    let shelf: Shelf = Arc::new(RwLock::new(None));
    let born = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
    let stopped = outage::stopped();
    let commands = vec![commands::cat(), commands::enemy(), commands::stage(), commands::map(), commands::background(), commands::audio(), commands::transmute(), commands::popular(), commands::update(), commands::settings(), commands::feed(), commands::website(), commands::help(), commands::invite(), commands::legal(), commands::whitelist(), commands::donothing(), commands::hi(), commands::bye()];
    let (cache, gate) = (Arc::new(cache), Arc::new(Gate::new()));
    let data = Data {
        shelf: Arc::clone(&shelf),
        cache: Arc::clone(&cache),
        queue: Arc::new(Queue::new()),
        encoder: Arc::new(Semaphore::new(1)),
        gate: Arc::clone(&gate),
        demand: Arc::clone(&demand),
        running: Mutex::new(None),
        book: Arc::new(Book::open()),
        lists: Mutex::new(Lists::new(born)),
        panels: Mutex::new(Panels::default()),
        jumps: Mutex::new(Jumps::new(born)),
        usage: Mutex::new(Ledger::default()),
        waits: Arc::new(Mutex::new(HashMap::new())),
        board: Arc::new(Board::open(born)),
        commands: commands.iter().flat_map(|command| std::iter::once(command.name.to_string()).chain(command.aliases.iter().map(|word| word.to_string()))).collect(),
    };

    let wiki = Arc::new(Wiki::open());
    let source: Arc<str> = Arc::from(config.source);
    let (fetch, landed) = (Arc::new(Notify::new()), Arc::new(Notify::new()));

    tokio::spawn(keep_translated(Arc::clone(&wiki)));
    tokio::spawn(idle::keep_warm(Arc::clone(&shelf), cache, demand, gate));
    tokio::spawn(keep_fresh(Arc::clone(&source), shelf, wiki, Arc::clone(&fetch), Arc::clone(&landed)));

    let options = poise::FrameworkOptions {
        commands,
        prefix_options: poise::PrefixFrameworkOptions {
            prefix: None,
            mention_as_prefix: false,
            stripped_dynamic_prefix: Some(invocation),
            case_insensitive_commands: true,
            ..Default::default()
        },
        command_check: Some(|ctx| {
            Box::pin(async move {
                let Some(notice) = refusal(ctx.guild_id(), Voice::Command(ctx).personal()) else {
                    return Ok(true);
                };

                say(ctx, notice.said(prose_of(ctx))).await?;
                Ok(false)
            })
        }),
        event_handler: |framework, event| Box::pin(on_event(framework.serenity_context, event, framework.user_data)),
        on_error: |failure| Box::pin(on_error(failure)),
        ..Default::default()
    };
    let framework = poise::Framework::builder()
        .options(options)
        .setup(move |ctx, ready, framework| {
            Box::pin(async move {
                info!(user = ready.user.name, guilds = ready.guilds.len(), "Connected to Discord");
                if let Err(err) = poise::builtins::register_globally(ctx, &framework.options().commands).await {
                    error!("The slash commands could not be registered, the ones Discord already has stay in place: {}", err);
                }

                tokio::spawn(notices::keep_posted(source, Arc::clone(&ctx.http), Arc::clone(&data.board), Arc::clone(&data.shelf), landed, fetch));
                tokio::spawn(leaks::keep_leaked(Arc::clone(&ctx.http), Arc::clone(&data.board), Arc::clone(&data.shelf)));
                tokio::spawn(admin::keep_named(Arc::clone(&ctx.http)));
                tokio::spawn(notices::keep_watch(Arc::clone(&ctx.http), Arc::clone(&data.board), Arc::clone(framework.shard_manager()), stopped));

                Ok(data)
            })
        })
        .build();
    let intents = serenity::GatewayIntents::non_privileged() | serenity::GatewayIntents::MESSAGE_CONTENT;
    let mut client = serenity::ClientBuilder::new(config.token, intents).framework(framework).await?;

    client.start().await?;

    Ok(())
}

fn prose_of(ctx: Context<'_>) -> Prose {
    ctx.data().book.prose(ctx.author().id.get())
}

async fn on_error(failure: FrameworkError<'_, Data, Error>) {
    match failure {
        FrameworkError::Command { error, ctx, .. } => {
            error!(command = %ctx.command().name, "A command failed: {}", error);

            if let Err(err) = say(ctx, prose::FAILED.said(prose_of(ctx))).await {
                error!("The failure notice could not be sent: {}", err);
            }
        }
        FrameworkError::UnknownCommand { msg, content_start, framework, .. } => {
            let (ctx, data) = (framework.serenity_context, framework.user_data);

            if let Some(notice) = refusal(msg.guild_id, msg.guild_id.is_none()) {
                if let Err(err) = msg.channel_id.say(ctx, notice.said(data.book.prose(msg.author.id.get()))).await {
                    warn!(guild = msg.guild_id.map(|guild| guild.get()), "The whitelist notice could not be sent: {}", err);
                }

                return;
            }

            let Some((prefix, text)) = msg.content.split_at_checked(usize::from(content_start)).filter(|(prefix, _)| !unasked(prefix)) else {
                return;
            };
            let voice = Voice::Message(ctx, msg, data);

            debug!(prefix, "A request came without a command");

            if let Err(err) = asked(voice, Scope::Any, text).await {
                error!("A request without a command failed: {}", err);

                if let Err(err) = voice.say(prose::FAILED.said(voice.prose())).await {
                    error!("The failure notice could not be sent: {}", err);
                }
            }
        }
        FrameworkError::CommandCheckFailed { .. } => {}
        FrameworkError::ArgumentParse { ctx: poise::Context::Prefix(typed), input, .. } if unasked(typed.prefix()) => {
            debug!(command = %typed.command().name, input, "Chat that only looked like a command was left alone");
        }
        other => {
            if let Err(err) = poise::builtins::on_error(other).await {
                error!("An error could not be handled: {}", err);
            }
        }
    }
}

async fn keep_translated(wiki: Arc<Wiki>) {
    loop {
        tokio::time::sleep(wiki.wait()).await;

        let held = Arc::clone(&wiki);
        let whole = task::spawn_blocking(move || held.refresh()).await.unwrap_or_else(|err| {
            error!("The wiki name refresh stopped: {}", err);
            false
        });

        if !whole {
            tokio::time::sleep(WIKI_RETRY).await;
        }
    }
}

async fn keep_fresh(source: Arc<str>, shelf: Shelf, wiki: Arc<Wiki>, fetch: Arc<Notify>, landed: Arc<Notify>) {
    loop {
        let held = shelf.read().await.as_ref().map(|catalog| catalog.stamp.clone());
        let link = Arc::clone(&source);
        let checked = task::spawn_blocking(move || library::check(&link, held.as_ref())).await;

        match checked {
            Ok(Ok(Remote::Current)) => {}
            Ok(Ok(Remote::Changed(payload))) => {
                info!(payload, "Game data changed, updating");
                let mut slot = shelf.write().await;
                let link = Arc::clone(&source);
                let names = Arc::clone(&wiki);
                let older = slot.as_ref().filter(|older| !older.stamp.id.is_empty()).map(Arc::clone);
                let loaded = task::spawn_blocking(move || {
                    library::download(&link).map(|stamp| {
                        let mut catalog = Catalog::new(stamp, names);
                        let fresh = catalog.book(prefs::ENGLISH);

                        catalog.arrivals = older.map(|older| fresh.arrivals(&older.book(prefs::ENGLISH)));
                        catalog
                    })
                })
                .await;

                match loaded {
                    Ok(Ok(catalog)) => {
                        let catalog = Arc::new(catalog);

                        *slot = Some(Arc::clone(&catalog));
                        drop(slot);
                        landed.notify_one();
                        recorded(&source, catalog).await;
                    }
                    Ok(Err(reason)) => error!("The game data could not be updated: {}", reason),
                    Err(err) => error!("The game data update stopped: {}", err),
                }
            }
            Ok(Err(reason)) => {
                warn!("The game data source could not be checked: {}", reason);

                if shelf.read().await.is_none() && architecture::game_present() {
                    *shelf.write().await = Some(Arc::new(Catalog::new(Stamp::default(), Arc::clone(&wiki))));
                }
            }
            Err(err) => error!("The game data check stopped: {}", err),
        }

        tokio::select! {
            () = tokio::time::sleep(REFRESH) => {}
            () = fetch.notified() => info!("The website has new game data, checking for it now"),
        }
    }
}

async fn recorded(source: &Arc<str>, catalog: Arc<Catalog>) {
    let link = Arc::clone(source);
    let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
    let settled = task::spawn_blocking(move || {
        let roll = Roll::take(&catalog.book(prefs::ENGLISH));
        let versions = library::versions(&link, &catalog.stamp.id);
        let mut journal = Journal::open();
        let before = Line::ALL.map(|line| journal.record(line).clone());

        journal.land(roll, versions, at);

        for (line, before) in Line::ALL.into_iter().zip(before) {
            let held = journal.record(line);

            if *held != before {
                info!(region = line.label(), version = held.label, cats = held.cats.len(), forms = held.forms.len(), talents = held.talents.len(), enemies = held.enemies.len(), maps = held.maps.len(), crowned = held.crowned.len(), "The update record changed");
            }
        }

        journal.save()
    })
    .await;

    match settled {
        Ok(Ok(())) => {}
        Ok(Err(err)) => error!("The update record could not be saved, so the next game data will be compared with older data: {}", err),
        Err(err) => error!("The update record stopped: {}", err),
    }
}

async fn open(data: &Data, language: &str) -> Result<Option<(Guard, Arc<Library>)>, Error> {
    let guard = Arc::clone(&data.shelf).read_owned().await;
    let Some(catalog) = guard.as_ref().map(Arc::clone) else {
        return Ok(None);
    };
    let language = language.to_owned();
    let library = task::spawn_blocking(move || catalog.book(&language)).await?;

    Ok(Some((guard, library)))
}

async fn blocking<T: Send + 'static>(data: &Data, job: impl FnOnce() -> T + Send + 'static) -> Result<T, Error> {
    let _hold = data.gate.hold();
    let _turn = data.queue.turn(false).await?;

    Ok(task::spawn_blocking(job).await?)
}

async fn rushed<T: Send + 'static>(data: &Data, job: impl FnOnce() -> T + Send + 'static) -> Result<T, Error> {
    let _hold = data.gate.hold();
    let _turn = data.queue.turn(true).await?;

    Ok(task::spawn_blocking(job).await?)
}

fn counted(voice: Voice<'_>, served: Option<Topic>) {
    if let Some(topic) = served {
        voice.data().demand.count(voice.user().get(), topic);
    }
}
