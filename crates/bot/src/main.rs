mod config;
mod discord;
mod export;
mod feed;
mod library;
mod people;
mod prose;
mod request;
mod store;

use std::io::{self, IsTerminal};
use std::process::ExitCode;
use std::sync::Arc;

use tracing::error;
use tracing_subscriber::EnvFilter;

use config::Config;
use store::cache::Cache;
use store::demand::Demand;

const DEFAULT_LOG: &str = "info";

fn main() -> ExitCode {
    tracing_subscriber::fmt().with_ansi(io::stdout().is_terminal()).with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(DEFAULT_LOG))).init();

    let config = match Config::from_env() {
        Ok(config) => config,
        Err(reason) => {
            error!("The bot is not configured: {}", reason);
            return ExitCode::FAILURE;
        }
    };
    let demand = Arc::new(Demand::open());
    let cache = match Cache::open(config.cache_dir.clone(), config.cache_bytes, Arc::clone(&demand)) {
        Ok(cache) => cache,
        Err(err) => {
            error!("The cache folder could not be opened: {}", err);
            return ExitCode::FAILURE;
        }
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(err) => {
            error!("The async runtime could not start: {}", err);
            return ExitCode::FAILURE;
        }
    };

    match runtime.block_on(discord::run(config, cache, demand)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            error!("The Discord connection ended: {}", err);
            ExitCode::FAILURE
        }
    }
}
