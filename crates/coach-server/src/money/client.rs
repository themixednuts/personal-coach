//! HTTP to ynab-rs on a blocking thread (ureq): 3 s to connect, 10 s in all, no redirects (a
//! bearer token never follows one), and every status comes back as a reply. A read that gets no
//! reply is asked once more within those 10 s; a write never is, because it may have arrived.
//! Transport failures carry no detail: URLs can hold search text and are never logged.

use std::time::{Duration, Instant};

use serde_json::Value;
use ureq::http::Uri;

const MAX_BODY_BYTES: u64 = 8 * 1024 * 1024;
const CONNECT_WITHIN: Duration = Duration::from_secs(3);
/// For one call in all, a read's second try included.
const ANSWER_WITHIN: Duration = Duration::from_secs(10);
/// Long enough for a dropped connection to be replaced.
const BEFORE_RETRY: Duration = Duration::from_millis(100);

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
    within: Duration,
}

impl Http {
    pub fn new() -> Self {
        Self::answering(ANSWER_WITHIN)
    }

    fn answering(within: Duration) -> Self {
        let agent = ureq::Agent::config_builder()
            .user_agent("personal-coach")
            .timeout_connect(Some(CONNECT_WITHIN))
            .max_redirects(0)
            .http_status_as_error(false)
            .build()
            .into();
        Self { agent, within }
    }

    pub async fn send(
        &self,
        method: Method,
        url: String,
        headers: Vec<(&'static str, String)>,
        body: Option<Body>,
    ) -> Result<Reply, NoReply> {
        let (agent, within) = (self.agent.clone(), self.within);
        tokio::task::spawn_blocking(move || {
            let until = Instant::now() + within;
            let first = send_blocking(&agent, method, &url, &headers, body, within);
            if method != Method::Get || first.is_ok() {
                return first;
            }
            std::thread::sleep(BEFORE_RETRY);
            match until.saturating_duration_since(Instant::now()) {
                Duration::ZERO => first,
                left => send_blocking(&agent, method, &url, &headers, None, left),
            }
        })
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
    within: Duration,
) -> Result<Reply, NoReply> {
    fn with<B>(
        request: ureq::RequestBuilder<B>,
        headers: &[(&'static str, String)],
        within: Duration,
    ) -> ureq::RequestBuilder<B> {
        let limited = request.config().timeout_global(Some(within)).build();
        let mut request = limited.header("accept", "application/json");
        for (name, value) in headers {
            request = request.header(*name, value);
        }
        request
    }
    let result = match method {
        Method::Get => with(agent.get(url), headers, within).call(),
        Method::Delete => with(agent.delete(url), headers, within).call(),
        Method::Post | Method::Put | Method::Patch => {
            let request = match method {
                Method::Post => agent.post(url),
                Method::Put => agent.put(url),
                _ => agent.patch(url),
            };
            let request = with(request, headers, within);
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
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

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

    /// Drops the first `dropped` connections unanswered, answers the rest, and counts them all.
    async fn unsteady(dropped: usize) -> (String, Arc<AtomicUsize>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let seen = Arc::new(AtomicUsize::new(0));
        let count = seen.clone();
        tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                if count.fetch_add(1, Ordering::SeqCst) < dropped {
                    continue;
                }
                let _ = stream.read(&mut [0; 1024]).await;
                let answer = b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}";
                stream.write_all(answer).await.unwrap();
            }
        });
        (url, seen)
    }

    #[tokio::test]
    async fn a_read_without_a_reply_is_asked_once_more_and_a_write_never_is() {
        let http = Http::new();
        let send = |method, url| http.send(method, url, vec![], None);
        let (url, seen) = unsteady(1).await;
        assert_eq!(send(Method::Get, url).await.unwrap().status, 200);
        assert_eq!(seen.load(Ordering::SeqCst), 2);

        let (url, seen) = unsteady(9).await;
        let lost = send(Method::Get, url).await.unwrap_err();
        assert_eq!(lost, NoReply::NoAnswer);
        assert_eq!(seen.load(Ordering::SeqCst), 2, "once more, not for ever");

        for method in [Method::Post, Method::Put, Method::Patch, Method::Delete] {
            let (url, seen) = unsteady(1).await;
            assert_eq!(
                send(method, url).await.unwrap_err(),
                NoReply::NoAnswer,
                "{method:?}"
            );
            assert_eq!(seen.load(Ordering::SeqCst), 1, "{method:?}");
        }
    }

    #[tokio::test]
    async fn a_read_that_used_up_its_time_is_not_asked_again() {
        // Connections wait in the listener's queue: made, and never answered.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let http = Http::answering(Duration::from_millis(300));
        let late = http.send(Method::Get, url, vec![], None).await.unwrap_err();
        assert_eq!(late, NoReply::NoAnswer);
        listener.accept().await.unwrap();
        let second = tokio::time::timeout(Duration::from_millis(100), listener.accept());
        assert!(second.await.is_err(), "there was no time left for another");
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
