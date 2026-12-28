use std::fmt;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::blocking::{Client, RequestBuilder, Response};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tracing::{info, warn};

use crate::common::net::http;
use crate::common::files::io::json as saved;
use crate::common::text::keys::sanitize;
use crate::common::game::region::Region;

use super::{client_code, file_code};

const FILE: &str = "account.json";
const BACKUPS: &str = "https://nyanko-backups.ponosgames.com/?action=createAccount&referenceId=";
const AUTH: &str = "https://nyanko-auth.ponosgames.com";
const EVENTS: &str = "https://nyanko-events.ponosgames.com";
const AGENT: &str = "Dalvik/2.1.0 (Linux; U; Android 9; SM-G955F Build/N2G48B)";
const DEVICE: &str = "SM-G955F";
const PLATFORM: &str = "android";
const PLATFORM_VERSION: &str = "9";
const SIGNATURE_VERSION: &str = "1";
const SIGNATURE_ALGORITHM: &str = "HMACSHA256";
const TIMEOUT: Duration = Duration::from_secs(30);
const NONCE_LENGTH: usize = 32;
const SALT_LENGTH: usize = 64;
const BLOCK: usize = 64;
const INNER_PAD: u8 = 0x36;
const OUTER_PAD: u8 = 0x5c;
const ACCEPTED: i64 = 1;
const FOREIGN: i64 = 109;
const QUOTED: usize = 200;
const LONGEST: usize = 128;

#[derive(Clone, Debug)]
pub enum Failure {
    Network(String),
    Refused(String),
    Foreign,
    Malformed(String),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network(reason) => write!(f, "Could not reach the server: {reason}"),
            Self::Refused(reason) => write!(f, "The server refused: {reason}"),
            Self::Foreign => f.write_str("This account belongs to another region"),
            Self::Malformed(reason) => write!(f, "The server sent something unexpected: {reason}"),
        }
    }
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    pub code: String,
    pub password: String,
}

impl fmt::Debug for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Account").field("code", &self.code).finish_non_exhaustive()
    }
}

fn shaped(text: &str) -> bool {
    (1..=LONGEST).contains(&text.len()) && text.chars().all(|glyph| glyph.is_ascii_alphanumeric())
}

fn file(region: Region) -> String {
    match region {
        Region::En => FILE.to_owned(),
        Region::Ja | Region::Tw | Region::Ko => format!("account_{}.json", file_code(region)),
    }
}

impl Account {
    pub fn load(region: Region) -> Self {
        saved::salvage(saved::config_file(&file(region)))
    }

    pub fn clean_all() -> std::io::Result<()> {
        for region in [Region::En, Region::Ja, Region::Tw, Region::Ko] {
            saved::rewrite::<Self>(saved::config_file(&file(region)))?;
        }

        Ok(())
    }

    pub fn save(&self, region: Region) {
        let name = file(region);

        if let Err(err) = saved::persist(saved::config_file(&name), self) {
            warn!("Failed to save {}: {}", name, err);
        }
    }

    pub fn cleaned(self) -> Self {
        Self { code: sanitize(&self.code), password: sanitize(&self.password) }
    }

    pub fn is_empty(&self) -> bool {
        self.code.is_empty() && self.password.is_empty()
    }

    pub fn shape(&self) -> (bool, bool) {
        (shaped(&self.code), shaped(&self.password))
    }

    pub fn create() -> Result<Self, Failure> {
        let client = client()?;

        let opened: Value = client
            .get(BACKUPS)
            .send()
            .map_err(|err| failed(Failure::Network(err.to_string())))
            .and_then(read)?;

        let Some(code) = opened.get("accountId").and_then(Value::as_str).map(sanitize).filter(|code| shaped(code)) else {
            return Err(failed(Failure::Malformed(quoted(&opened.to_string()))));
        };

        let body = json!({
            "accountCode": code,
            "accountCreatedAt": unix(),
            "nonce": noise(NONCE_LENGTH),
        })
        .to_string();

        let payload = answer(signed(&client, &format!("{AUTH}/v1/users"), &code, body).send())?;

        let Some(password) = payload.get("password").and_then(Value::as_str).map(sanitize).filter(|password| shaped(password)) else {
            return Err(failed(Failure::Malformed("no password came back".to_owned())));
        };

        info!("Created a Seedtrack account");

        Ok(Self { code, password })
    }

    pub fn token(&self, region: Region, version: &str) -> Result<String, Failure> {
        let client = client()?;

        let body = json!({
            "accountCode": self.code,
            "clientInfo": {
                "client": { "countryCode": client_code(region), "version": version },
                "device": { "model": DEVICE },
                "os": { "type": PLATFORM, "version": PLATFORM_VERSION },
            },
            "nonce": noise(NONCE_LENGTH),
            "password": self.password,
        })
        .to_string();

        let payload = answer(signed(&client, &format!("{AUTH}/v1/tokens"), &self.code, body).send())?;

        payload
            .get("token")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| failed(Failure::Malformed("no token came back".to_owned())))
    }
}

pub(super) fn gatya(region: Region, token: &str) -> Result<Vec<u8>, Failure> {
    let suffix = region.metadata().package_suffix;
    let url = format!("{EVENTS}/battlecats{suffix}_production/gatya.tsv?jwt={token}");

    let response = client()?.get(url).send().map_err(|err| failed(Failure::Network(err.to_string())))?;
    let status = response.status();

    if !status.is_success() {
        return Err(failed(Failure::Refused(format!("the banner list answered {status}"))));
    }

    response.bytes().map(|bytes| bytes.to_vec()).map_err(|err| failed(Failure::Network(err.to_string())))
}

fn client() -> Result<Client, Failure> {
    http::builder()
        .user_agent(AGENT)
        .timeout(TIMEOUT)
        .build()
        .map_err(|err| failed(Failure::Network(err.to_string())))
}

fn signed(client: &Client, url: &str, code: &str, body: String) -> RequestBuilder {
    client
        .post(url)
        .header("Content-Type", "application/json")
        .header("Nyanko-Signature", signature(code, &body))
        .header("Nyanko-Timestamp", unix().to_string())
        .header("Nyanko-Signature-Version", SIGNATURE_VERSION)
        .header("Nyanko-Signature-Algorithm", SIGNATURE_ALGORITHM)
        .body(body)
}

fn read(response: Response) -> Result<Value, Failure> {
    let status = response.status();
    let text = response.text().map_err(|err| failed(Failure::Network(err.to_string())))?;

    serde_json::from_str(&text).map_err(|_| failed(Failure::Malformed(format!("{status} {}", quoted(&text)))))
}

fn answer(sent: reqwest::Result<Response>) -> Result<Value, Failure> {
    let reply = sent.map_err(|err| failed(Failure::Network(err.to_string()))).and_then(read)?;

    match reply.get("statusCode").and_then(Value::as_i64) {
        Some(ACCEPTED) => (),
        Some(FOREIGN) => return Err(failed(Failure::Foreign)),
        _ => return Err(failed(Failure::Refused(quoted(&reply.to_string())))),
    }

    Ok(reply.get("payload").cloned().unwrap_or(Value::Null))
}

fn failed(failure: Failure) -> Failure {
    warn!("Seedtrack request failed: {}", failure);
    failure
}

fn quoted(text: &str) -> String {
    text.chars().take(QUOTED).collect()
}

fn unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

fn noise(length: usize) -> String {
    let state = RandomState::new();
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_nanos());
    let mut text = String::with_capacity(length + 16);
    let mut round = 0u64;

    while text.len() < length {
        let mut hasher = state.build_hasher();
        hasher.write_u128(stamp);
        hasher.write_u64(round);
        text.push_str(&format!("{:016x}", hasher.finish()));
        round += 1;
    }

    text.truncate(length);
    text
}

fn hmac(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut block = [0u8; BLOCK];

    if key.len() > BLOCK {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }

    let mut inner = Sha256::new();
    inner.update(block.map(|byte| byte ^ INNER_PAD));
    inner.update(data);

    let mut outer = Sha256::new();
    outer.update(block.map(|byte| byte ^ OUTER_PAD));
    outer.update(inner.finalize());

    outer.finalize().into()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn signature(code: &str, body: &str) -> String {
    let salt = noise(SALT_LENGTH);
    let key = format!("{code}{salt}");

    format!("{salt}{}", hex(&hmac(key.as_bytes(), body.as_bytes())))
}

#[cfg(test)]
mod tests {
    use super::*;

    // RFC 4231, test cases 1 and 6 (a key longer than one block).
    #[test]
    fn hmac_matches_the_published_vectors() {
        assert_eq!(hex(&hmac(&[0x0b; 20], b"Hi There")), "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7");
        assert_eq!(
            hex(&hmac(&[0xaa; 131], b"Test Using Larger Than Block-Size Key - Hash Key First")),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    #[test]
    fn a_signature_carries_its_salt() {
        let signed = signature("abc123", "{}");
        let (salt, mac) = signed.split_at(SALT_LENGTH);

        assert_eq!(mac, hex(&hmac(format!("abc123{salt}").as_bytes(), b"{}")));
    }
}
