//! Sending through a browser's push service: Web Push (RFC 8030), encrypted for that one browser
//! (RFC 8291) and signed with this server's key (VAPID, RFC 8292). The push service learns when
//! something is sent and to which subscription, not what it says.

use std::{collections::HashMap, path::PathBuf, sync::Mutex, time::Duration};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use jiff::{SignedDuration, Timestamp};
use p256::{
    PublicKey, SecretKey,
    ecdsa::{Signature, SigningKey, signature::Signer},
    elliptic_curve::sec1::ToSec1Point,
};
use serde_json::{Value, json};
use tokio::task::spawn_blocking;
use ureq::http::Uri;

use super::Words;
use crate::{clock, key_file, storage::SelectPushDevice};

/// The push services of the browsers: Apple, Google (Chrome, Edge on Android), Mozilla and
/// Microsoft (Edge on Windows). Nothing is ever sent anywhere else.
const HOSTS: [&str; 1] = ["fcm.googleapis.com"];
const DOMAINS: [&str; 3] = [
    ".push.apple.com",
    ".push.services.mozilla.com",
    ".notify.windows.com",
];
/// Whom a push service can turn to. A public page, not a person's address.
const CONTACT: &str = "https://github.com/themixednuts/personal-coach";
/// Push services take tokens of up to 24 hours. Apple doesn't want a new one each hour.
const TOKEN_LASTS: SignedDuration = SignedDuration::from_hours(12);
const TOKEN_KEPT: SignedDuration = SignedDuration::from_hours(6);
const TIMEOUT: Duration = Duration::from_secs(10);

/// What came of sending one.
#[derive(Debug, PartialEq)]
pub(super) enum Sent {
    /// The push service took it. Whether it was shown, only the phone knows.
    Taken,
    /// The subscription is dead.
    Gone,
    /// Why, without anything secret.
    Failed(String),
}

pub(super) struct Service {
    agent: ureq::Agent,
    key_file: PathBuf,
    stand_in: Option<String>,
    /// By push service.
    tokens: Mutex<HashMap<String, (String, Timestamp)>>,
}

/// The scheme and host of an address, when it has nothing unusual: no port, no name or password.
fn plain_host(uri: &Uri) -> Option<&str> {
    let host = uri.host()?;
    (uri.scheme_str() == Some("https") && uri.authority()?.as_str() == host).then_some(host)
}

/// An address the app can be opened at: https, or this computer itself.
pub(crate) fn is_origin(text: &str) -> bool {
    let Ok(uri) = text.parse::<Uri>() else {
        return false;
    };
    let bare = !text.ends_with('/') && uri.path() == "/" && uri.query().is_none();
    let user = uri.authority().is_none_or(|all| all.as_str().contains('@'));
    let here = matches!(uri.host(), Some("127.0.0.1" | "localhost"));
    let secure = uri.scheme_str() == Some("https");
    bare && !user && text.len() <= 300 && (secure || here && uri.scheme_str() == Some("http"))
}

pub(super) fn browser_key(bytes: &[u8]) -> Option<PublicKey> {
    (bytes.len() == 65)
        .then(|| PublicKey::from_sec1_bytes(bytes).ok())
        .flatten()
}

/// The message, in the form that iOS shows without running anything (Declarative Web Push). Other
/// browsers give it to the app's service worker (`src/service-worker`), which shows the same.
fn message(words: &Words, origin: &str) -> Value {
    json!({
        "web_push": 8030,
        // The service worker may first close the one before: iOS doesn't replace it.
        "mutable": true,
        "notification": {
            "title": words.title,
            "body": words.body,
            "lang": "en",
            "tag": "workout",
            "navigate": format!("{origin}/train/workout"),
            // Where iOS before 26.2 looks for it.
            "mutable": true,
        }
    })
}

impl Service {
    pub fn new(key_file: PathBuf, stand_in: Option<String>) -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            .proxy(None)
            .max_redirects(0)
            .build();
        Self {
            agent: ureq::Agent::new_with_config(config),
            key_file,
            stand_in: stand_in.filter(|url| url.starts_with("http://127.0.0.1:")),
            tokens: Mutex::default(),
        }
    }

    /// Whether this is an address at a push service.
    pub fn knows(&self, endpoint: &str) -> bool {
        self.origin_of(endpoint).is_some()
    }

    /// The push service's own address, when it is a known one.
    fn origin_of(&self, endpoint: &str) -> Option<String> {
        if let Some(stand_in) = &self.stand_in
            && endpoint
                .strip_prefix(stand_in.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
        {
            return Some(stand_in.clone());
        }
        if endpoint.len() > 2000 {
            return None;
        }
        let uri: Uri = endpoint.parse().ok()?;
        let host = plain_host(&uri)?;
        let known = HOSTS.contains(&host) || DOMAINS.iter().any(|domain| host.ends_with(domain));
        known.then(|| format!("https://{host}"))
    }

    fn key(&self, create: bool) -> Result<SecretKey, String> {
        let bytes = key_file::read(&self.key_file, create)?
            .ok_or_else(|| "the key file is gone".to_owned())?;
        SecretKey::from_slice(&bytes).map_err(|_| "the key file holds no usable key".to_owned())
    }

    /// What a browser subscribes with, made on first use.
    pub fn public_key(&self) -> Result<String, String> {
        let key = self.key(true)?.public_key();
        Ok(URL_SAFE_NO_PAD.encode(key.to_sec1_point(false).as_bytes()))
    }

    /// Proves to one push service that this server is the one the browser subscribed with.
    fn authorization(&self, audience: &str) -> Result<String, String> {
        let now = clock::received();
        let mut tokens = self.tokens.lock().expect("no panic while it is held");
        if let Some((token, made)) = tokens.get(audience)
            && now.duration_since(*made).abs() < TOKEN_KEPT
        {
            return Ok(token.clone());
        }
        let key = self.key(false)?;
        let part = |value: Value| URL_SAFE_NO_PAD.encode(value.to_string());
        let signed = format!(
            "{}.{}",
            part(json!({ "typ": "JWT", "alg": "ES256" })),
            part(json!({
                "aud": audience,
                "exp": (now + TOKEN_LASTS).as_second(),
                "sub": CONTACT,
            }))
        );
        let signature: Signature = SigningKey::from(&key).sign(signed.as_bytes());
        let token = format!(
            "vapid t={signed}.{}, k={}",
            URL_SAFE_NO_PAD.encode(signature.to_bytes()),
            URL_SAFE_NO_PAD.encode(key.public_key().to_sec1_point(false).as_bytes())
        );
        tokens.insert(audience.to_owned(), (token.clone(), now));
        Ok(token)
    }

    /// Sends once. The push service keeps it until `until` for a phone that is offline.
    pub async fn send(&self, device: SelectPushDevice, words: &Words, until: Timestamp) -> Sent {
        let Some(audience) = self.origin_of(&device.endpoint) else {
            return Sent::Failed("its push service isn't a known one".to_owned());
        };
        let left = until.duration_since(clock::received()).as_secs();
        if left < 1 {
            return Sent::Failed("it was too late".to_owned());
        }
        let authorization = match self.authorization(&audience) {
            Ok(authorization) => authorization,
            Err(why) => return Sent::Failed(why),
        };
        let (Some(key), Ok(auth)) = (
            browser_key(&device.public_key),
            <[u8; 16]>::try_from(device.auth),
        ) else {
            return Sent::Failed("the subscription's keys can't be read".to_owned());
        };
        let text = message(words, &device.origin).to_string();
        let Ok(body) = web_push_native::encrypt(text.into_bytes(), &key, &auth) else {
            return Sent::Failed("it couldn't be encrypted".to_owned());
        };
        let request = self
            .agent
            .post(&device.endpoint)
            .header("Authorization", authorization)
            .header("Content-Encoding", "aes128gcm")
            .header("Content-Type", "application/octet-stream")
            .header("TTL", left.to_string())
            // One that waits for the phone is replaced by a newer one.
            .header("Topic", "workout")
            .header("Urgency", "high");
        let answer = spawn_blocking(move || -> Result<(u16, String), &str> {
            let mut answer = request.send(&body[..]).map_err(|error| match error {
                ureq::Error::Timeout(_) => "the push service didn't answer in time",
                _ => "the push service couldn't be reached",
            })?;
            let text = answer.body_mut().with_config().limit(4096).read_to_string();
            Ok((answer.status().as_u16(), text.unwrap_or_default()))
        });
        match answer.await {
            Ok(Ok((200..=299, _))) => Sent::Taken,
            Ok(Ok((404 | 410, _))) => Sent::Gone,
            Ok(Ok((status, text))) => Sent::Failed(refusal(status, &text)),
            Ok(Err(why)) => Sent::Failed(why.to_owned()),
            Err(_) => Sent::Failed("sending it stopped".to_owned()),
        }
    }
}

/// Apple says why in one word, such as `BadJwtToken`. Anything else isn't repeated.
fn refusal(status: u16, text: &str) -> String {
    let reason = serde_json::from_str::<Value>(text).ok();
    let reason = reason.as_ref().and_then(|body| body["reason"].as_str());
    let word = reason.filter(|one| one.len() <= 40 && one.bytes().all(|b| b.is_ascii_alphabetic()));
    let word = word.map(|word| format!(" {word}")).unwrap_or_default();
    format!("the push service answered {status}{word}")
}
