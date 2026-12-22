//! HTTP to ynab-rs on a blocking thread (ureq): 3 s to connect, 10 s in all, no redirects (a
//! bearer token never follows one), and every status comes back as a reply. Transport failures
//! carry no detail: URLs can hold search text and are never logged.

use std::time::Duration;

use serde_json::Value;
use ureq::http::Uri;

const MAX_BODY_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

impl Method {
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "GET" => Self::Get,
            "POST" => Self::Post,
            "PUT" => Self::Put,
            "PATCH" => Self::Patch,
            "DELETE" => Self::Delete,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
        }
    }
}

pub enum Body {
    Json(Value),
    Form(Vec<(&'static str, String)>),
}

#[derive(Clone, Debug)]
pub struct Reply {
    pub status: u16,
    pub etag: Option<String>,
    pub revision: Option<i64>,
    pub retry_after: Option<u64>,
    pub body: Value,
}

impl Reply {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// ynab-rs's error object (`{code, message, retryable, details?}`), when there is one.
    pub fn error(&self) -> Value {
        self.body.get("error").cloned().unwrap_or(Value::Null)
    }

    pub fn error_code(&self) -> &str {
        self.body
            .pointer("/error/code")
            .and_then(Value::as_str)
            .unwrap_or("")
    }
}

/// Why there is no reply from ynab-rs.
#[derive(Debug, PartialEq, Eq)]
pub enum NoReply {
    /// No connection was made, so ynab-rs never got the request.
    NotSent,
    /// It may have arrived: the answer timed out, broke off, or isn't the budget API's.
    NoAnswer,
}

impl From<ureq::Error> for NoReply {
    fn from(error: ureq::Error) -> Self {
        use std::io::ErrorKind;
        let never_connected = match &error {
            ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => true,
            ureq::Error::Timeout(ureq::Timeout::Resolve | ureq::Timeout::Connect) => true,
            ureq::Error::Io(error) => matches!(
                error.kind(),
                ErrorKind::ConnectionRefused
                    | ErrorKind::HostUnreachable
                    | ErrorKind::NetworkUnreachable
                    | ErrorKind::NetworkDown
                    | ErrorKind::AddrNotAvailable
            ),
            _ => false,
        };
        if never_connected {
            Self::NotSent
        } else {
            Self::NoAnswer
        }
    }
}

#[derive(Clone)]
pub struct Http {
    agent: ureq::Agent,
}

impl Http {
    pub fn new() -> Self {
        let agent = ureq::Agent::config_builder()
            .user_agent("personal-coach")
            .timeout_connect(Some(Duration::from_secs(3)))
            .timeout_global(Some(Duration::from_secs(10)))
            .max_redirects(0)
            .http_status_as_error(false)
            .build()
            .into();
        Self { agent }
    }

    pub async fn send(
        &self,
        method: Method,
        url: String,
        headers: Vec<(&'static str, String)>,
        body: Option<Body>,
    ) -> Result<Reply, NoReply> {
        let agent = self.agent.clone();
        tokio::task::spawn_blocking(move || send_blocking(&agent, method, &url, &headers, body))
            .await
            .map_err(|_| NoReply::NoAnswer)?
    }
}

fn send_blocking(
    agent: &ureq::Agent,
    method: Method,
    url: &str,
    headers: &[(&'static str, String)],
    body: Option<Body>,
) -> Result<Reply, NoReply> {
    fn with<B>(
        mut request: ureq::RequestBuilder<B>,
        headers: &[(&'static str, String)],
    ) -> ureq::RequestBuilder<B> {
        request = request.header("accept", "application/json");
        for (name, value) in headers {
            request = request.header(*name, value);
        }
        request
    }
    let result = match method {
        Method::Get => with(agent.get(url), headers).call(),
        Method::Delete => with(agent.delete(url), headers).call(),
        Method::Post | Method::Put | Method::Patch => {
            let request = match method {
                Method::Post => agent.post(url),
                Method::Put => agent.put(url),
                _ => agent.patch(url),
            };
            let request = with(request, headers);
            match body {
                None => request.send_empty(),
                Some(Body::Json(value)) => request
                    .header("content-type", "application/json")
                    .send(serde_json::to_vec(&value).map_err(|_| NoReply::NotSent)?),
                Some(Body::Form(fields)) => {
                    request.send_form(fields.iter().map(|(k, v)| (*k, v.as_str())))
                }
            }
        }
    };
    let mut response = result?;
    let header = |name: &str| {
        response
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    };
    let (etag, revision, retry_after) = (
        header("etag"),
        header("x-budget-revision").and_then(|r| r.trim().parse().ok()),
        header("retry-after").and_then(|r| r.trim().parse().ok()),
    );
    let status = response.status().as_u16();
    let bytes = response
        .body_mut()
        .with_config()
        .limit(MAX_BODY_BYTES)
        .read_to_vec()
        .map_err(|_| NoReply::NoAnswer)?;
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        match serde_json::from_slice(&bytes) {
            Ok(value) => value,
            // ynab-rs always answers JSON; anything else is a proxy or captive page.
            Err(_) if status != 304 => return Err(NoReply::NoAnswer),
            Err(_) => Value::Null,
        }
    };
    Ok(Reply {
        status,
        etag,
        revision,
        retry_after,
        body,
    })
}

/// The owner's ynab-rs address: `https://host[:port]`, or `http://` only on this machine.
/// Returned without a trailing slash.
pub fn clean_base_url(text: &str) -> Option<String> {
    let text = text.trim().trim_end_matches('/');
    let uri: Uri = text.parse().ok()?;
    let host = uri.host()?;
    let local = matches!(host, "localhost" | "127.0.0.1" | "[::1]" | "::1");
    let scheme_ok = match uri.scheme_str()? {
        "https" => true,
        "http" => local,
        _ => false,
    };
    (scheme_ok && uri.path() == "/" && uri.query().is_none() && !text.contains('@'))
        .then(|| text.to_owned())
}

/// An absolute `http(s)` URL without a fragment (redirect URIs).
pub fn valid_redirect_uri(text: &str) -> bool {
    let Ok(uri) = text.parse::<Uri>() else {
        return false;
    };
    text.len() <= 2048
        && !text.contains('#')
        && matches!(uri.scheme_str(), Some("http" | "https"))
        && uri.host().is_some()
}

/// The scheme and authority of an absolute URL.
pub fn origin(text: &str) -> Option<String> {
    let uri: Uri = text.parse().ok()?;
    Some(format!("{}://{}", uri.scheme_str()?, uri.authority()?))
}

/// Percent-encodes everything but RFC 3986 unreserved characters.
pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_refused_connection_was_never_sent_but_a_dropped_one_may_have_arrived() {
        let http = Http::new();
        let post = |url: String| http.send(Method::Post, url, vec![], None);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let (dropped, _) = tokio::join!(post(url.clone()), async {
            drop(listener.accept().await.unwrap());
        });
        assert_eq!(dropped.unwrap_err(), NoReply::NoAnswer);
        drop(listener);
        assert_eq!(post(url).await.unwrap_err(), NoReply::NotSent);
    }

    #[test]
    fn base_urls_are_https_or_local_http_without_paths() {
        assert_eq!(
            clean_base_url("https://budget.example.com/").as_deref(),
            Some("https://budget.example.com")
        );
        assert_eq!(
            clean_base_url("http://127.0.0.1:8787").as_deref(),
            Some("http://127.0.0.1:8787")
        );
        for bad in [
            "http://budget.example.com",
            "https://budget.example.com/app",
            "https://user@budget.example.com",
            "ftp://budget.example.com",
            "budget.example.com",
        ] {
            assert_eq!(clean_base_url(bad), None, "{bad}");
        }
        assert_eq!(
            encode("bank-item:[\"a\"] x"),
            "bank-item%3A%5B%22a%22%5D%20x"
        );
        assert_eq!(
            origin("https://budget.example.com/oauth/token").as_deref(),
            Some("https://budget.example.com")
        );
        assert!(valid_redirect_uri(
            "http://coach.tail:4352/money/connect/callback"
        ));
        assert!(!valid_redirect_uri("/money/connect/callback"));
    }
}
