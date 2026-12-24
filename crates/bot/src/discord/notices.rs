use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use poise::serenity_prelude as serenity;
use reqwest::{Client, StatusCode};
use tokio::sync::Notify;
use tracing::{error, info, warn};

use crate::feed::board::{Board, Cursor, Wanted};
use crate::feed::cards::{self, ACCENT, Card, Feed, Notice};
use crate::feed::outage::{self, Watch};
use crate::people::whitelist;

use super::Shelf;

const POLL: Duration = Duration::from_secs(20);
const TIMEOUT: Duration = Duration::from_secs(15);
const AGENT: &str = concat!("Hagane/", env!("CARGO_PKG_VERSION"));
const UNKNOWN_CHANNEL: isize = 10003;

fn gone(err: &serenity::Error) -> bool {
    matches!(err, serenity::Error::Http(serenity::HttpError::UnsuccessfulRequest(response)) if response.error.code == UNKNOWN_CHANNEL)
}

pub(super) async fn post(http: &serenity::Http, board: &Board, notice: &str, card: impl Fn(u64, &Wanted) -> Option<Card>) {
    let (mut wanted, mut posted) = (0, 0);

    for (channel, held) in board.everyone() {
        if !whitelist::admits(held.server) {
            if whitelist::settled() {
                warn!(server = held.server, "A server with notices is no longer on the whitelist, forgetting its channels");
                board.leave(held.server);
            }

            continue;
        }

        let Some(card) = Some(channel).filter(|channel| *channel != 0).and_then(|channel| card(channel, &held)) else {
            continue;
        };
        let embed = serenity::CreateEmbed::new().description(card.description).color(ACCENT).footer(serenity::CreateEmbedFooter::new(card.footer));

        wanted += 1;

        match serenity::ChannelId::new(channel).send_message(http, serenity::CreateMessage::new().embed(embed)).await {
            Ok(_) => posted += 1,
            Err(err) if gone(&err) => {
                warn!(channel, server = held.server, "A notice channel no longer exists, forgetting it");
                board.forget(channel);
            }
            Err(err) => error!(channel, server = held.server, notice, "A notice could not be posted: {}", err),
        }
    }

    if wanted > 0 {
        info!(notice, wanted, posted, "A notice went out");
    }
}

async fn pull(client: &Client, base: &str, feed: Feed) -> Result<Vec<Notice>, String> {
    let told = |err: reqwest::Error| err.without_url().to_string();
    let response = client.get(format!("{base}/{}", feed.file())).send().await.map_err(told)?;

    if response.status() == StatusCode::NOT_FOUND {
        return Ok(Vec::new());
    }

    let bytes = response.error_for_status().map_err(told)?.bytes().await.map_err(told)?;

    cards::read(&bytes)
}

async fn landing(http: &serenity::Http, board: &Board, shelf: &Shelf, uploads: &[Notice]) {
    let Some(catalog) = shelf.read().await.as_ref().map(Arc::clone) else {
        return;
    };
    let after = board.cursor(Cursor::Bot);
    let Some(notice) = uploads.iter().filter(|notice| notice.at > after && !notice.payload.is_empty() && notice.payload == catalog.stamp.id).max_by_key(|notice| notice.at) else {
        return;
    };
    let now = outage::now();

    post(http, board, "bot", |_, wanted| wanted.bot.then(|| notice.bot_card(catalog.arrivals.as_ref(), now)).flatten()).await;
    board.advance(Cursor::Bot, notice.at);
}

async fn read(client: &Client, base: &str, feed: Feed, failing: &mut bool) -> Option<Vec<Notice>> {
    match pull(client, base, feed).await {
        Ok(held) => {
            if *failing {
                info!(feed = feed.file(), "The notice feed can be read again");
            }

            *failing = false;
            Some(held)
        }
        Err(reason) => {
            if !*failing {
                warn!(feed = feed.file(), "The notice feed could not be read: {}", reason);
            }

            *failing = true;
            None
        }
    }
}

async fn discoveries(http: &serenity::Http, board: &Board, held: &[Notice], flush: bool) {
    let after = board.cursor(Cursor::Discoveries);
    let found: Vec<&Notice> = held.iter().filter(|notice| notice.at > after).collect();
    let Some(last) = found.iter().map(|notice| notice.at).max() else {
        return;
    };
    let now = outage::now();

    post(http, board, "game", |channel, wanted| {
        let regions = board.posted(channel, |posted| cards::due(&found, &wanted.game, posted, now, flush));

        if regions.is_empty() {
            return None;
        }

        board.mark(channel, &regions);
        cards::found(&found, &regions)
    })
    .await;

    let waiting = board.everyone().iter().any(|(channel, wanted)| board.posted(*channel, |posted| !cards::due(&found, &wanted.game, posted, now, true).is_empty()));

    if !waiting {
        board.close(last);
    }
}

pub(super) async fn keep_posted(source: Arc<str>, http: Arc<serenity::Http>, board: Arc<Board>, shelf: Shelf, landed: Arc<Notify>, fetch: Arc<Notify>) {
    let client = match Client::builder().user_agent(AGENT).timeout(TIMEOUT).build() {
        Ok(client) => client,
        Err(err) => {
            error!("The notice feeds cannot be read, so no update notices will be posted: {}", err);
            return;
        }
    };
    let base = source.trim_end_matches('/');
    let (mut unread_found, mut unread_uploads) = (false, false);
    let mut uploads: Vec<Notice> = Vec::new();

    loop {
        if !whitelist::settled() {
            tokio::time::sleep(POLL).await;
            continue;
        }

        let found = read(&client, base, Feed::Discoveries, &mut unread_found).await;
        let held = read(&client, base, Feed::Uploads, &mut unread_uploads).await;
        let after = board.cursor(Cursor::Uploads);
        let fresh: Vec<&Notice> = held.as_deref().map_or_else(Vec::new, |held| held.iter().filter(|notice| notice.at > after).collect());

        if let Some(found) = &found {
            if let Some(link) = cards::link(found) {
                board.linked(link);
            }

            discoveries(&http, &board, found, !fresh.is_empty()).await;
        }

        for notice in &fresh {
            post(&http, &board, "website", |_, wanted| notice.website(wanted)).await;
            board.advance(Cursor::Uploads, notice.at);
        }

        if !fresh.is_empty() {
            fetch.notify_one();
        }

        if let Some(held) = held {
            uploads = held;
        }

        landing(&http, &board, &shelf, &uploads).await;

        tokio::select! {
            () = tokio::time::sleep(POLL) => {}
            () = landed.notified() => {}
        }
    }
}

fn connected(runners: &HashMap<serenity::ShardId, serenity::ShardRunnerInfo>) -> bool {
    !runners.is_empty() && runners.values().all(|runner| runner.stage == serenity::ConnectionStage::Connected)
}

pub(super) async fn keep_watch(http: Arc<serenity::Http>, board: Arc<Board>, manager: Arc<serenity::ShardManager>, stopped: Option<u64>) {
    let mut watch = Watch::new(outage::now(), stopped);
    let mut failing = false;

    loop {
        let online = connected(&*manager.runners.lock().await);

        whitelist::retry();

        if let Some(outage) = watch.tick(outage::now(), online, whitelist::settled()) {
            info!(start = outage.start, end = outage.end, cause = ?outage.cause, "Back online after an outage");
            post(&http, &board, "status", |_, wanted| wanted.status.then(|| outage.card())).await;
        }

        match outage::remember(watch.fine()) {
            Ok(()) => failing = false,
            Err(reason) if !failing => {
                failing = true;
                error!("The last moment I was online could not be saved, so a restart will not be noticed: {}", reason);
            }
            Err(_) => {}
        }

        tokio::time::sleep(outage::TICK).await;
    }
}
