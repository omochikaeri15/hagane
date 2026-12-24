use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use poise::serenity_prelude as serenity;
use reqwest::{Client, StatusCode, header};
use tokio::task;
use tokio::time::Instant;
use tracing::{error, info, warn};

use crate::feed::board::Board;
use crate::feed::cards;
use crate::feed::leaks::{ICONS, Log, MAPS, Spot, Stock};
use crate::feed::outage;
use crate::people::{prefs, whitelist};

use super::Shelf;
use super::notices::post;

const POLL: Duration = Duration::from_secs(60);
const RETRY: Duration = Duration::from_secs(5 * 60);
const GAP: Duration = Duration::from_millis(250);
const TIMEOUT: Duration = Duration::from_secs(15);
const MOST: usize = 64;

async fn there(client: &Client, spot: &Spot) -> Result<bool, String> {
    let response = client.head(spot.link()).send().await.map_err(|err| err.without_url().to_string())?;
    let kind = response.headers().get(header::CONTENT_TYPE).and_then(|kind| kind.to_str().ok()).unwrap_or_default();

    match response.status() {
        StatusCode::OK if kind.starts_with(spot.kind()) => Ok(true),
        StatusCode::OK => Err(format!("the game server answered with {kind} where {} belongs", spot.kind())),
        StatusCode::FORBIDDEN | StatusCode::NOT_FOUND => Ok(false),
        other => Err(format!("the game server answered {other}")),
    }
}

async fn stocked(shelf: &Shelf) -> Result<Option<Stock>, String> {
    let Some(catalog) = shelf.read().await.as_ref().map(Arc::clone) else {
        return Ok(None);
    };
    let read = task::spawn_blocking(move || {
        let library = catalog.book(prefs::ENGLISH);
        let (icons, maps) = (library.vault.vfs.glob(ICONS), library.vault.vfs.glob(MAPS));

        Stock::read(icons.iter().chain(&maps).map(|name| name.as_ref()))
    });

    read.await.map(Some).map_err(|err| err.to_string())
}

async fn sweep(client: &Client, stock: &Stock, held: &Log) -> Result<(Log, usize), String> {
    let mut log = held.clone();
    let mut tried: BTreeSet<Spot> = BTreeSet::new();
    let mut fresh = 0;

    log.settle(stock);

    loop {
        let wave: Vec<Spot> = log.wanted(stock).into_iter().filter(|spot| !tried.contains(spot)).collect();
        let before = fresh;

        for spot in wave {
            if there(client, &spot).await? {
                log.found(&spot);
                fresh += 1;
            }

            tried.insert(spot);
            tokio::time::sleep(GAP).await;
        }

        if fresh > MOST {
            return Err(format!("the game server suddenly has {fresh} new things, which is more than a leak is"));
        }

        if fresh == before {
            return Ok((log, fresh));
        }
    }
}

pub(super) async fn keep_leaked(http: Arc<serenity::Http>, board: Arc<Board>, shelf: Shelf) {
    let client = match Client::builder().timeout(TIMEOUT).build() {
        Ok(client) => client,
        Err(err) => {
            error!("The game server cannot be watched, so no leak notices will be posted: {}", err);
            return;
        }
    };
    let mut log = Log::open();
    let mut failing = false;

    loop {
        let started = Instant::now();
        let swept = match stocked(&shelf).await {
            Ok(Some(stock)) => sweep(&client, &stock, &log).await.map(Some),
            Ok(None) => Ok(None),
            Err(reason) => Err(reason),
        };
        let fresh = match swept {
            Ok(swept) => {
                if failing {
                    info!("The game server can be watched for leaks again");
                }

                failing = false;
                swept.map_or(0, |(swept, fresh)| {
                    if swept != log {
                        swept.keep();
                    }

                    log = swept;
                    fresh
                })
            }
            Err(reason) => {
                if !failing {
                    warn!("The game server could not be watched for leaks: {}", reason);
                }

                failing = true;
                0
            }
        };
        let (enemies, maps) = log.unsaid();
        let waiting = enemies + maps > 0;

        if fresh > 0 {
            info!(fresh, enemies, maps, "The game server has something new, waiting for the rest of it");
        } else if waiting && !failing && whitelist::settled() {
            let (link, now) = (board.link(), outage::now());

            info!(enemies, maps, "A leak has settled, posting it");
            post(&http, &board, "leaks", |_, wanted| wanted.leaks.then(|| cards::leaked(enemies, maps, &link, now)).flatten()).await;
            log.said();
            log.keep();
        }

        tokio::time::sleep_until(if failing { Instant::now() + RETRY } else { started + POLL }).await;
    }
}
