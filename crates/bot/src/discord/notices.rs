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

async fn post(http: &serenity::Http, board: &Board, notice: &str, card: impl Fn(&Wanted) -> Option<Card>) {
    let (mut wanted, mut posted) = (0, 0);

    for (channel, held) in board.everyone() {
        if !whitelist::admits(held.server) {
            warn!(server = held.server, "A server with notices is no longer on the whitelist, forgetting its channels");
            board.leave(held.server);
            continue;
        }

        let Some(card) = card(&held).filter(|_| channel != 0) else {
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

    info!(notice, wanted, posted, "A notice went out");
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

    post(http, board, "bot", |wanted| wanted.bot.then(|| notice.bot_card(catalog.arrivals.as_ref(), now)).flatten()).await;
    board.advance(Cursor::Bot, notice.at);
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
    let mut failing = [false; Feed::ALL.len()];
    let mut uploads: Vec<Notice> = Vec::new();

    loop {
        for (slot, feed) in Feed::ALL.into_iter().enumerate() {
            match pull(&client, base, feed).await {
                Ok(held) => {
                    if failing[slot] {
                        info!(feed = feed.file(), "The notice feed can be read again");
                    }

                    failing[slot] = false;

                    let after = board.cursor(feed.cursor());
                    let fresh: Vec<&Notice> = held.iter().filter(|notice| notice.at > after).collect();

                    for notice in &fresh {
                        post(&http, &board, feed.what(), |wanted| notice.card(feed, wanted)).await;
                        board.advance(feed.cursor(), notice.at);
                    }

                    if feed == Feed::Uploads {
                        if !fresh.is_empty() {
                            fetch.notify_one();
                        }

                        uploads = held;
                    }
                }
                Err(reason) => {
                    if !failing[slot] {
                        warn!(feed = feed.file(), "The notice feed could not be read: {}", reason);
                    }

                    failing[slot] = true;
                }
            }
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

        if let Some(outage) = watch.tick(outage::now(), online) {
            info!(start = outage.start, end = outage.end, cause = ?outage.cause, "Back online after an outage");
            post(&http, &board, "status", |wanted| wanted.status.then(|| outage.card())).await;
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
