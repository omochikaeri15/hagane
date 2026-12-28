use std::cmp::Reverse;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufWriter, ErrorKind, Read};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use codex::downloads::Downloads;
use reqwest::StatusCode;
use reqwest::blocking::{Client, Response};
use reqwest::header::{CONNECTION, CONTENT_LENGTH, COOKIE, HeaderMap, HeaderValue, RANGE};
use rsa::pkcs1::DecodeRsaPrivateKey;
use rsa::pkcs8::DecodePrivateKey;
use rsa::{Pkcs1v15Sign, RsaPrivateKey};
use sha1::{Digest, Sha1};
use tracing::{debug, error, info, warn};

use crate::common::{system::console, net::http, files::io::filename};
use crate::domains::settings::CloudIdentity;

use super::{store, SERVER_LOCAL};

const STAGED: &str = "part";
const KEPT: &str = "downloads";
const BUILT: &str = "bundle";
const WHERE: &str = "Settings > Mods > Manage Cloud";
const AGENT: &str = "Dalvik/2.1.0 (Linux; U; Android 9; Pixel 2 Build/PQ3A.190801.002)";
const LEGACY_KEY: &str = "BEGIN RSA PRIVATE KEY";
const SHA1_INFO: [u8; 15] = [0x30, 0x21, 0x30, 0x09, 0x06, 0x05, 0x2b, 0x0e, 0x03, 0x02, 0x1a, 0x05, 0x00, 0x04, 0x14];
const SHA1_LENGTH: usize = 20;
const WINDOW: u64 = 3600;
const CONNECTIONS: usize = 16;
const TRIES: u32 = 4;
const RESUMES: u32 = 5;
const PAUSE: Duration = Duration::from_secs(2);
const TIMEOUT: Duration = Duration::from_secs(30);
const BUFFER: usize = 1024 * 1024;
const MEGABYTE: u64 = 1024 * 1024;

enum Fetched {
    Kept(u64),
    Absent,
}

enum Offer {
    Absent,
    Present(Option<u64>),
}

struct Feed<'a> {
    client: &'a Client,
    link: &'a str,
    name: &'a str,
    response: Response,
    size: Option<u64>,
    taken: u64,
    landmark: u64,
    stalls: u32,
}

impl Feed<'_> {
    fn resume(&mut self, mut reason: io::Error) -> io::Result<()> {
        loop {
            if self.taken == self.landmark {
                self.stalls += 1;

                if self.stalls > RESUMES {
                    error!(name = self.name, taken = self.taken, size = ?self.size, reason = %reason, "A download stopped moving");
                    return Err(reason);
                }

                warn!(name = self.name, taken = self.taken, size = ?self.size, reason = %reason, "A download stalled, reconnecting");
                thread::sleep(PAUSE * self.stalls);
            } else {
                self.stalls = 0;
                debug!(name = self.name, taken = self.taken, size = ?self.size, reason = %reason, "A download was cut off while moving, reconnecting");
            }

            self.landmark = self.taken;

            match self.client.get(self.link).header(RANGE, format!("bytes={}-", self.taken)).send() {
                Ok(response) if response.status() == StatusCode::PARTIAL_CONTENT => {
                    self.response = response;
                    return Ok(());
                }
                Ok(response) => reason = io::Error::other(format!("the server answered {} to a resume", response.status().as_u16())),
                Err(failure) => reason = io::Error::other(failure.without_url()),
            }
        }
    }
}

impl Read for Feed<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() || self.size.is_some_and(|size| self.taken >= size) {
            return Ok(0);
        }

        loop {
            let outcome = match self.response.read(buffer) {
                Ok(0) if self.size.is_some() => Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the stream ended early")),
                outcome => outcome,
            };

            match outcome {
                Ok(read) => {
                    self.taken += read as u64;
                    return Ok(read);
                }
                Err(reason) => self.resume(reason)?,
            }
        }
    }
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

pub(super) struct Order<'a> {
    pub(super) version: Option<&'a str>,
    pub(super) languages: &'a [&'a str],
    pub(super) identity: &'a CloudIdentity,
}

pub(super) struct Bundle {
    pub(super) built: store::Built,
    pub(super) languages: Vec<&'static str>,
}

pub(super) fn run(library: &[u8], order: &Order<'_>, mod_cache: &Path, work: &Path, log: &(impl Fn(String) + Sync)) -> Result<Bundle, String> {
    let Order { version, languages, identity } = *order;

    ready(identity)?;

    let downloads = Downloads::parse(library).map_err(|reason| {
        error!(reason = %reason, "The game's library has no readable table of downloads");
        format!("Could not read the game's list of downloads: {reason}")
    })?;

    let version = version.ok_or_else(|| {
        error!("The game's version cannot be read, and its bundled downloads are kept by version");
        "Could not read the game's version, which its bundled downloads are kept by".to_string()
    })?;

    let names = downloads.names(languages);
    let covered = downloads.covered(languages);
    let key = filename(&format!("{version}-{}", covered.join("+")));
    let shelf = &mod_cache.join(BUILT);

    if let Some(built) = store::cached(shelf, &key) {
        info!(key, "The bundled downloads are already in the mod's cache");
        log(format!("Reusing {SERVER_LOCAL}.pack"));
        log(console::info(format!("{} file size", console::size(built.size()))));
        log(console::done(format!("{SERVER_LOCAL}.pack reused")));
        return Ok(Bundle { built, languages: covered });
    }

    log(format!("Creating {SERVER_LOCAL}.pack"));

    let cache = &work.join(KEPT);
    let held = store::held(shelf);

    let (kept, wanted): (Vec<&String>, Vec<&String>) = names.iter().partition(|name| held.contains(name.as_str()));
    info!(total = names.len(), cached = kept.len(), "Bundling the game's downloads");

    if !kept.is_empty() {
        log(console::info(format!("{} files already held", kept.len())));
    }

    let mut fetched = HashMap::new();

    if !wanted.is_empty() {
        fs::create_dir_all(cache).map_err(|reason| {
            error!(path = %cache.display(), reason = %reason, "Could not create the downloads cache");
            format!("Could not create {}: {reason}", cache.display())
        })?;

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

        let (absent, queue) = survey_all(&client, &wanted, &link)?;

        fetched.extend(absent.into_iter().map(|name| (name, Fetched::Absent)));

        if !queue.is_empty() {
            log(console::info(format!("{} files requested", queue.len())));
            log(console::info(format!("{} work space reserve", console::size(queue.iter().filter_map(|(_, size)| *size).sum()))));
            fetched.extend(download(&client, &queue, &link, cache, log)?);
        }
    }

    let mut bundled = Vec::new();
    let mut absent = 0;

    for name in &names {
        match fetched.remove(name.as_str()) {
            Some(Fetched::Absent) => absent += 1,
            Some(Fetched::Kept(_)) | None => bundled.push(name.as_str()),
        }
    }

    if bundled.is_empty() {
        error!(total = names.len(), "The server served none of the game's downloads");
        return Err(format!("The server served none of this game's {} downloads. Check the cloud identity at {WHERE}", names.len()));
    }

    if absent > 0 {
        info!(absent, "Some listed downloads are not on the server, the game ships them itself");
        log(console::info(format!("{absent} files not on server")));
    }

    info!(bundled = bundled.len(), "The game's downloads are ready to bundle");

    let built = store::build(cache, &bundled, shelf, &key, &work.join(BUILT), log)?;
    discard(cache);

    log(console::info(format!("{} file size final", console::size(built.size()))));
    log(console::done(format!("{SERVER_LOCAL}.pack created")));

    Ok(Bundle { built, languages: covered })
}

fn discard(cache: &Path) {
    let size: u64 = fs::read_dir(cache).into_iter().flatten().flatten().filter_map(|entry| entry.metadata().ok()).map(|meta| meta.len()).sum();

    match fs::remove_dir_all(cache) {
        Ok(()) => info!(bytes = size, "Removed the downloaded files, the bundle holds them"),
        Err(reason) if reason.kind() == ErrorKind::NotFound => {}
        Err(reason) => warn!(path = %cache.display(), reason = %reason, "Could not remove the downloaded files"),
    }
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

    http::builder()
        .user_agent(AGENT)
        .default_headers(headers)
        .http1_only()
        .no_gzip()
        .connect_timeout(TIMEOUT)
        .timeout(TIMEOUT)
        .build()
        .map_err(|reason| {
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

type Queue<'a> = Vec<(&'a str, Option<u64>)>;

fn survey_all<'a>(client: &Client, wanted: &[&'a String], link: &(impl Fn(&str) -> String + Sync)) -> Result<(Vec<&'a str>, Queue<'a>), String> {
    debug!(downloads = wanted.len(), "Asking the server about the downloads");

    let offers = spread(wanted, |name| survey(client, &link(name), name))?;
    let mut absent = Vec::new();
    let mut queue: Queue<'a> = Vec::new();

    for (name, offer) in wanted.iter().zip(offers) {
        match offer {
            Offer::Absent => absent.push(name.as_str()),
            Offer::Present(size) => queue.push((name.as_str(), size)),
        }
    }

    queue.sort_by_key(|(_, size)| Reverse(*size));

    Ok((absent, queue))
}

fn download<'a>(
    client: &Client,
    queue: &[(&'a str, Option<u64>)],
    link: &(impl Fn(&str) -> String + Sync),
    cache: &Path,
    log: &(impl Fn(String) + Sync),
) -> Result<HashMap<&'a str, Fetched>, String> {
    let announced: u64 = queue.iter().filter_map(|(_, size)| *size).sum();
    let connections = CONNECTIONS.min(queue.len());
    let started = Instant::now();
    let done = AtomicUsize::new(0);
    let steps = console::Steps::new(queue.len(), console::SERVER_STEPS);

    info!(files = queue.len(), bytes = announced, connections, "Downloading the game's downloads");

    let outcomes = spread(queue, |(name, _)| {
        let outcome = fetch(client, &link(name), name, cache)?;
        let count = done.fetch_add(1, Ordering::Relaxed) + 1;

        steps.reached(count, || log(console::work(format!("Downloaded {count} files"))));
        Ok(outcome)
    })?;

    let taken: u64 = outcomes.iter().map(|outcome| if let Fetched::Kept(bytes) = outcome { *bytes } else { 0 }).sum();
    let seconds = started.elapsed().as_secs_f64();

    info!(bytes = taken, seconds, mbps = taken as f64 / MEGABYTE as f64 / seconds.max(0.001), "Downloaded the game's downloads");

    Ok(queue.iter().map(|(name, _)| *name).zip(outcomes).collect())
}

fn spread<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> Result<R, String> + Sync) -> Result<Vec<R>, String> {
    let next = AtomicUsize::new(0);
    let finished: Mutex<Vec<(usize, R)>> = Mutex::new(Vec::with_capacity(items.len()));
    let failure: Mutex<Option<String>> = Mutex::new(None);

    let worker = || {
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let halted = failure.lock().unwrap_or_else(PoisonError::into_inner).is_some();
            let Some(item) = items.get(index).filter(|_| !halted) else {
                break;
            };

            match work(item) {
                Ok(result) => finished.lock().unwrap_or_else(PoisonError::into_inner).push((index, result)),
                Err(reason) => {
                    failure.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert(reason);
                    break;
                }
            }
        }
    };

    thread::scope(|scope| {
        for index in 1..CONNECTIONS.min(items.len()) {
            if let Err(reason) = thread::Builder::new().name(format!("bundle_download_{index}")).spawn_scoped(scope, worker) {
                warn!(reason = %reason, "A download connection could not be started, carrying on with fewer");
            }
        }

        worker();
    });

    if let Some(reason) = failure.into_inner().unwrap_or_else(PoisonError::into_inner) {
        return Err(reason);
    }

    let mut finished = finished.into_inner().unwrap_or_else(PoisonError::into_inner);
    finished.sort_unstable_by_key(|(index, _)| *index);

    Ok(finished.into_iter().map(|(_, result)| result).collect())
}

fn survey(client: &Client, link: &str, name: &str) -> Result<Offer, String> {
    let response = settled(|| client.head(link).send())?;
    let status = response.status();

    if matches!(status, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND) {
        debug!(name, status = status.as_u16(), "A listed download is not on the server");
        return Ok(Offer::Absent);
    }

    if !status.is_success() {
        error!(name, status = status.as_u16(), "The server would not describe a download");
        return Err(format!("The server answered {} for {name}", status.as_u16()));
    }

    Ok(Offer::Present(response.headers().get(CONTENT_LENGTH).and_then(|value| value.to_str().ok()?.parse().ok())))
}

fn fetch(client: &Client, link: &str, name: &str, cache: &Path) -> Result<Fetched, String> {
    let started = Instant::now();
    let response = settled(|| client.get(link).send())?;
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

    let size = response.content_length();
    let file = File::create(&staged).map_err(|reason| failed(reason.to_string()))?;

    if let Some(size) = size {
        file.set_len(size).map_err(|reason| failed(reason.to_string()))?;
    }

    let mut feed = Feed { client, link, name, response, size, taken: 0, landmark: 0, stalls: 0 };
    let mut writer = BufWriter::with_capacity(BUFFER, file);

    io::copy(&mut feed, &mut writer).map_err(|reason| failed(reason.to_string()))?;
    writer.into_inner().map_err(|reason| failed(reason.error().to_string()))?;
    fs::rename(&staged, &path).map_err(|reason| failed(reason.to_string()))?;

    let seconds = started.elapsed().as_secs_f64();
    debug!(name, bytes = feed.taken, ms = started.elapsed().as_millis(), mbps = feed.taken as f64 / MEGABYTE as f64 / seconds.max(0.001), "A download landed");

    Ok(Fetched::Kept(feed.taken))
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

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::net::{TcpListener, TcpStream};
    use std::{env, process};

    use super::*;

    fn request(stream: &mut TcpStream) -> String {
        let mut seen = Vec::new();
        let mut byte = [0u8; 1];

        while !seen.ends_with(b"\r\n\r\n") && stream.read(&mut byte).expect("request") == 1 {
            seen.push(byte[0]);
        }

        String::from_utf8_lossy(&seen).to_lowercase()
    }

    // The server drops the line halfway through; the rest is asked for by range and lands
    // right after what already arrived.
    #[test]
    fn a_cut_off_download_resumes_where_it_stopped() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let link = format!("http://{}/download/a.zip", listener.local_addr().expect("address"));
        let root = env::temp_dir().join(format!("hagane-bundle-{}", process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("root");

        let server = thread::spawn(move || {
            let (mut first, _) = listener.accept().expect("first");
            request(&mut first);
            first.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n01234").expect("first reply");
            drop(first);

            let (mut second, _) = listener.accept().expect("second");
            let asked = request(&mut second);
            second.write_all(b"HTTP/1.1 206 Partial Content\r\nContent-Length: 5\r\nContent-Range: bytes 5-9/10\r\n\r\n56789").expect("second reply");
            asked
        });

        let client = Client::builder().http1_only().no_gzip().timeout(TIMEOUT).build().expect("client");
        let fetched = fetch(&client, &link, "a.zip", &root).expect("fetched");
        let asked = server.join().expect("server");
        let kept = fs::read(root.join("a.zip")).expect("kept");
        let _ = fs::remove_dir_all(&root);

        assert!(matches!(fetched, Fetched::Kept(10)));
        assert!(asked.contains("range: bytes=5-"));
        assert_eq!(kept, b"0123456789");
    }
}
