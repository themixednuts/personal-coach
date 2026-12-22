//! Hex's authenticated local API (API version 2), over loopback only: `/health`, `/models`,
//! `/models/{id}/prepare` (SSE) and `/transcriptions`. The bearer token is a [`Secret`]: it is
//! never formatted, logged, returned or sent anywhere but `127.0.0.1`.

use std::{fmt, io::BufRead, time::Duration};

use serde::Deserialize;
use serde_json::Value;

/// The Hex bearer token. Formatting it prints `<redacted>`.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn new(token: String) -> Self {
        Self(token)
    }

    fn bearer(&self) -> String {
        format!("Bearer {}", self.0)
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// Where Hex answers. Only `http://127.0.0.1:<port>` is ever accepted.
#[derive(Clone, Debug)]
pub struct Endpoint {
    pub url: String,
    pub token: Secret,
}

pub fn loopback_url(url: &str) -> bool {
    url.strip_prefix("http://127.0.0.1:").is_some_and(|port| {
        !port.is_empty() && port.len() <= 5 && port.bytes().all(|b| b.is_ascii_digit())
    })
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    pub version: String,
    pub api_version: String,
}

#[derive(Clone, Debug, Deserialize, serde::Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub installed: bool,
    pub verified: bool,
    #[serde(default)]
    pub download_bytes: Option<u64>,
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(default)]
    pub supports_language_detection: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transcript {
    pub transcript: String,
    #[serde(default)]
    pub duration_ms: Option<u64>,
}

/// How a call to Hex failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HexError {
    /// Nothing answered (refused, reset, stale port).
    Unreachable,
    /// 401: the token was refused.
    Unauthorized,
    /// The route doesn't exist in this Hex (404) or answered something unreadable.
    Unsupported,
    /// A typed refusal: `model-not-ready`, `queue-full`, `invalid-request`, … with its status.
    Refused {
        status: u16,
        code: String,
    },
    Timeout,
}

#[derive(Clone)]
pub struct HexClient {
    agent: ureq::Agent,
}

fn agent(timeout: Duration) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .proxy(None)
        .max_redirects(0)
        .build();
    ureq::Agent::new_with_config(config)
}

fn transport(error: &ureq::Error) -> HexError {
    match error {
        ureq::Error::Timeout(_) => HexError::Timeout,
        _ => HexError::Unreachable,
    }
}

fn refusal(status: u16, body: &str) -> HexError {
    match status {
        401 => HexError::Unauthorized,
        404 => HexError::Unsupported,
        _ => HexError::Refused {
            status,
            code: serde_json::from_str::<Value>(body)
                .ok()
                .and_then(|v| v["code"].as_str().map(str::to_owned))
                .unwrap_or_default(),
        },
    }
}

impl HexClient {
    pub fn new(timeout: Duration) -> Self {
        Self {
            agent: agent(timeout),
        }
    }

    fn get_json<T: serde::de::DeserializeOwned>(
        &self,
        endpoint: &Endpoint,
        path: &str,
    ) -> Result<T, HexError> {
        let mut response = self
            .agent
            .get(format!("{}{path}", endpoint.url))
            .header("Authorization", endpoint.token.bearer())
            .call()
            .map_err(|e| transport(&e))?;
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .with_config()
            .limit(1 << 20)
            .read_to_string()
            .map_err(|e| transport(&e))?;
        if status != 200 {
            return Err(refusal(status, &body));
        }
        serde_json::from_str(&body).map_err(|_| HexError::Unsupported)
    }

    pub fn health(&self, endpoint: &Endpoint) -> Result<Health, HexError> {
        self.get_json(endpoint, "/health")
    }

    pub fn models(&self, endpoint: &Endpoint, language: &str) -> Result<Vec<ModelInfo>, HexError> {
        self.get_json(endpoint, &format!("/models?language={language}"))
    }

    /// `POST /transcriptions?model=&language=` with the WAV (sent with a `Content-Length`).
    /// Never prepares a model: Hex answers `model-not-ready` instead.
    pub fn transcribe(
        &self,
        endpoint: &Endpoint,
        model: &str,
        language: &str,
        wav: &[u8],
    ) -> Result<Transcript, HexError> {
        let mut response = self
            .agent
            .post(format!(
                "{}/transcriptions?model={model}&language={language}",
                endpoint.url
            ))
            .header("Authorization", endpoint.token.bearer())
            .header("Content-Type", "audio/wav")
            .send(wav)
            .map_err(|e| transport(&e))?;
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .with_config()
            .limit(1 << 20)
            .read_to_string()
            .map_err(|e| transport(&e))?;
        if status != 200 {
            return Err(refusal(status, &body));
        }
        serde_json::from_str(&body).map_err(|_| HexError::Unsupported)
    }

    /// `POST /models/{id}/prepare?language=`: Hex's SSE progress, each event passed to
    /// `on_event` as (event name, data) until the stream ends or `on_event` returns false.
    pub fn prepare(
        &self,
        endpoint: &Endpoint,
        model: &str,
        language: &str,
        mut on_event: impl FnMut(Option<&str>, &str) -> bool,
    ) -> Result<(), HexError> {
        let response = self
            .agent
            .post(format!(
                "{}/models/{model}/prepare?language={language}",
                endpoint.url
            ))
            .header("Authorization", endpoint.token.bearer())
            .header("Accept", "text/event-stream")
            .send_empty()
            .map_err(|e| transport(&e))?;
        let status = response.status().as_u16();
        if status != 200 {
            let body = response.into_body().read_to_string().unwrap_or_default();
            return Err(refusal(status, &body));
        }
        let reader = std::io::BufReader::new(response.into_body().into_reader());
        let mut event: Option<String> = None;
        let mut data = String::new();
        for line in reader.lines() {
            let line = line.map_err(|_| HexError::Unreachable)?;
            if line.is_empty() {
                if !data.is_empty() && !on_event(event.as_deref(), &data) {
                    return Ok(());
                }
                event = None;
                data.clear();
            } else if let Some(name) = line.strip_prefix("event:") {
                event = Some(name.trim().to_owned());
            } else if let Some(value) = line.strip_prefix("data:") {
                if !data.is_empty() {
                    data.push('\n');
                }
                data.push_str(value.trim_start());
            }
        }
        if !data.is_empty() {
            on_event(event.as_deref(), &data);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_never_format_and_only_loopback_urls_pass() {
        let token = Secret::new("hex_supersecret".into());
        assert_eq!(format!("{token} {token:?}"), "<redacted> <redacted>");
        let endpoint = Endpoint {
            url: "http://127.0.0.1:1".into(),
            token,
        };
        assert!(!format!("{endpoint:?}").contains("supersecret"));
        assert!(loopback_url("http://127.0.0.1:50178"));
        for bad in [
            "http://localhost:5",
            "https://127.0.0.1:5",
            "http://127.0.0.1:",
            "http://127.0.0.1:5/x",
            "http://10.0.0.1:5",
        ] {
            assert!(!loopback_url(bad), "{bad}");
        }
    }
}
