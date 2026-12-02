use std::collections::HashMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use codex::downloads::Downloads;
use rayon::ThreadPoolBuilder;
use rayon::prelude::*;
use reqwest::StatusCode;
use reqwest::blocking::{Client, Response};
use reqwest::header::{CONNECTION, COOKIE, HeaderMap, HeaderValue, RANGE};
use rsa::pkcs1::DecodeRsaPrivateKey;
use rsa::pkcs8::DecodePrivateKey;
use rsa::{Pkcs1v15Sign, RsaPrivateKey};
use sha1::{Digest, Sha1};
use tracing::{debug, error, info, warn};

use crate::common::{dirs, http};
use crate::domains::settings::CloudIdentity;

const FOLDER: &str = "assets/habaki/download";
const CACHE: &str = "downloads";
const STAGED: &str = "part";
const WHERE: &str = "Settings > Mods > Manage Cloud";
const AGENT: &str = "Dalvik/2.1.0 (Linux; U; Android 9; Pixel 2 Build/PQ3A.190801.002)";
const LEGACY_KEY: &str = "BEGIN RSA PRIVATE KEY";
const SHA1_INFO: [u8; 15] = [0x30, 0x21, 0x30, 0x09, 0x06, 0x05, 0x2b, 0x0e, 0x03, 0x02, 0x1a, 0x05, 0x00, 0x04, 0x14];
const SHA1_LENGTH: usize = 20;
const WINDOW: u64 = 3600;
const DOWNLOADS: usize = 4;
const TRIES: u32 = 4;
const PAUSE: Duration = Duration::from_secs(2);
const TIMEOUT: Duration = Duration::from_secs(30);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30 * 60);

enum Fetched {
    Kept(PathBuf),
    Absent,
}

pub(super) fn ready(identity: &CloudIdentity) -> Result<(), String> {
    let missing = identity.missing();

    if missing.is_empty() {
        return Ok(());
    }

    let listed = match missing.split_last() {
        Some((last, [])) => (*last).to_string(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    };

    error!(missing = ?missing, "A patch bundles the game's downloads, but the cloud identity is not set");
    Err(format!("The patch bundles the game's downloads, which needs a cloud identity. Add its {listed} at {WHERE}"))
}

pub(super) fn run(library: &[u8], identity: &CloudIdentity, log: &(impl Fn(String) + Sync)) -> Result<Vec<(String, PathBuf)>, String> {
    ready(identity)?;

    let downloads = Downloads::parse(library).map_err(|reason| {
        error!(reason = %reason, "The game's library has no readable table of downloads");
        format!("Could not read the game's list of downloads: {reason}")
    })?;

    let names = downloads.names();
    let cache = dirs::cache().map(|root| root.join(CACHE).join(downloads.project())).ok_or_else(|| {
        error!("No cache folder to keep the game's downloads in");
        "No cache folder to keep the game's downloads in".to_string()
    })?;

    fs::create_dir_all(&cache).map_err(|reason| {
        error!(path = %cache.display(), reason = %reason, "Could not create the downloads cache");
        format!("Could not create {}: {reason}", cache.display())
    })?;

    let (kept, wanted): (Vec<&String>, Vec<&String>) = names.iter().partition(|name| cache.join(name).is_file());
    info!(total = names.len(), cached = kept.len(), "Bundling the game's downloads");
    log(format!("Bundling {} downloads, {} already on this computer", names.len(), kept.len()));

    let mut fetched = HashMap::new();

    if !wanted.is_empty() {
        let base = identity.server_url.trim().trim_end_matches('/');
        let client = client(identity, base)?;
        let link = |name: &str| format!("{base}/iphone/{}/download/{name}", downloads.project());

        if let Some(known) = kept.first() {
            let status = settled(|| client.head(link(known)).send())?.status();

            if !status.is_success() {
                error!(name = %known, status = status.as_u16(), "The server refused a download it served before");
                return Err(format!("The server refused the cloud identity ({}). Check it at {WHERE}", status.as_u16()));
            }
        }

        let done = AtomicUsize::new(0);
        let pool = ThreadPoolBuilder::new().num_threads(DOWNLOADS).build().map_err(|reason| reason.to_string())?;

        fetched = pool.install(|| {
            wanted
                .par_iter()
                .map(|name| {
                    let outcome = fetch(&client, &link(name), name, &cache)?;
                    let count = done.fetch_add(1, Ordering::Relaxed) + 1;

                    if matches!(outcome, Fetched::Kept(_)) {
                        log(format!("Downloaded {name} ({count}/{})", wanted.len()));
                    }

                    Ok((name.as_str(), outcome))
                })
                .collect::<Result<HashMap<_, _>, String>>()
        })?;
    }

    let mut bundled = Vec::new();
    let mut absent = 0;

    for name in &names {
        let path = match fetched.remove(name.as_str()) {
            Some(Fetched::Kept(path)) => path,
            Some(Fetched::Absent) => {
                absent += 1;
                continue;
            }
            None => cache.join(name),
        };

        bundled.push((format!("{FOLDER}/{name}"), path));
    }

    if bundled.is_empty() {
        error!(total = names.len(), "The server served none of the game's downloads");
        return Err(format!("The server served none of this game's {} downloads. Check the cloud identity at {WHERE}", names.len()));
    }

    if absent > 0 {
        warn!(absent, "Some listed downloads are not on the server");
        log(format!("{absent} listed downloads are not on the server, the game ships them itself"));
    }

    info!(bundled = bundled.len(), "The game's downloads are ready to bundle");
    Ok(bundled)
}

fn client(identity: &CloudIdentity, base: &str) -> Result<Client, String> {
    let mut headers = HeaderMap::new();
    let cookie = HeaderValue::from_str(&cookie(identity, base)?).map_err(|reason| {
        error!(reason = %reason, "The signed cookie is not a valid header");
        format!("The cloud identity made an unusable cookie: {reason}")
    })?;

    headers.insert(CONNECTION, HeaderValue::from_static("keep-alive"));
    headers.insert(RANGE, HeaderValue::from_static("bytes=0-"));
    headers.insert(COOKIE, cookie);

    http::builder().user_agent(AGENT).default_headers(headers).connect_timeout(TIMEOUT).timeout(TIMEOUT).build().map_err(|reason| {
        error!(reason = %reason, "Could not build the download client");
        reason.to_string()
    })
}

fn cookie(identity: &CloudIdentity, base: &str) -> Result<String, String> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
    let policy = format!(
        r#"{{"Statement":[{{"Resource":"{base}/*","Condition":{{"DateLessThan":{{"AWS:EpochTime":{}}},"DateGreaterThan":{{"AWS:EpochTime":{}}}}}}}]}}"#,
        now + WINDOW,
        now.saturating_sub(WINDOW)
    );

    Ok(format!(
        "CloudFront-Key-Pair-Id={}; CloudFront-Policy={}; CloudFront-Signature={}",
        identity.key_pair_id.trim(),
        sealed(policy.as_bytes()),
        sealed(&signature(&identity.private_key, &policy)?)
    ))
}

fn signature(pem: &str, policy: &str) -> Result<Vec<u8>, String> {
    let pem = pem.trim();
    let key = if pem.contains(LEGACY_KEY) {
        RsaPrivateKey::from_pkcs1_pem(pem).map_err(|reason| reason.to_string())
    } else {
        RsaPrivateKey::from_pkcs8_pem(pem).map_err(|reason| reason.to_string())
    }
    .map_err(|reason| {
        error!(reason = %reason, "The cloud identity's private key cannot be read");
        format!("The cloud identity's private key cannot be read: {reason}. Check it at {WHERE}")
    })?;

    let padding = Pkcs1v15Sign { hash_len: Some(SHA1_LENGTH), prefix: SHA1_INFO.into() };

    key.sign(padding, &Sha1::digest(policy.as_bytes())).map_err(|reason| {
        error!(reason = %reason, "Signing the download policy failed");
        format!("Could not sign the download policy: {reason}")
    })
}

fn sealed(bytes: &[u8]) -> String {
    BASE64_STANDARD.encode(bytes).replace('+', "-").replace('=', "_").replace('/', "~")
}

fn fetch(client: &Client, link: &str, name: &str, cache: &Path) -> Result<Fetched, String> {
    let mut response = settled(|| client.get(link).timeout(DOWNLOAD_TIMEOUT).send())?;
    let status = response.status();

    if matches!(status, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND) {
        debug!(name, status = status.as_u16(), "A listed download is not on the server");
        return Ok(Fetched::Absent);
    }

    if !status.is_success() {
        error!(name, status = status.as_u16(), "The server failed a download");
        return Err(format!("The server answered {} for {name}", status.as_u16()));
    }

    let path = cache.join(name);
    let staged = path.with_extension(STAGED);
    let failed = |reason: String| {
        error!(name, reason = %reason, "Could not keep a download");
        format!("Could not download {name}: {reason}")
    };

    let mut file = File::create(&staged).map_err(|reason| failed(reason.to_string()))?;
    io::copy(&mut response, &mut file).map_err(|reason| failed(reason.to_string()))?;
    drop(file);
    fs::rename(&staged, &path).map_err(|reason| failed(reason.to_string()))?;

    Ok(Fetched::Kept(path))
}

fn settled(send: impl Fn() -> reqwest::Result<Response>) -> Result<Response, String> {
    let mut tries = 1;

    loop {
        match send() {
            Ok(response) if response.status().is_server_error() && tries < TRIES => {}
            Ok(response) => return Ok(response),
            Err(_) if tries < TRIES => {}
            Err(reason) => {
                error!(reason = %reason, "A download request failed");
                return Err(format!("Could not reach the download server: {reason}"));
            }
        }

        thread::sleep(PAUSE * tries);
        tries += 1;
    }
}
