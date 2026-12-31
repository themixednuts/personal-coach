//! Who is calling. Every request is one of:
//!
//! - **a device**: `Authorization: Bearer <token>`, checked against `device_token` on every
//!   request, so revoking takes effect on the next one. A request that carries `Authorization`
//!   is only ever a device: a bad token is refused even when other credentials are present.
//! - **the owner**: the web app's server, on this machine. With `COACH_INTERNAL_TOKEN` set it
//!   proves itself with `X-Coach-Internal-Token`. Without it, only a direct loopback request
//!   counts: one addressed to this machine by a loopback name, not passed on by a proxy
//!   (`tailscale serve` keeps the tailnet name in `Host` and adds `X-Forwarded-*`) and not sent
//!   by a browser, where any open page can post to a loopback address.
//!
//! Devices reach the whole personal API. A key reaches only its own routes: an Apple Health key adds
//! that data and can't read any (`HEALTH_KEY_ROUTES`), and a widget's key reads what the widget
//! shows and can't change anything (`WIDGET_KEY_ROUTES`). Pairing codes and the device list are the
//! owner's (`owner_only`). `POST /v1/devices/pair` is the one route that needs no credential: the
//! pairing code is the credential.

use axum::{
    Json,
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use coach_core::devices::{Platform, UNAUTHORIZED};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::{devices, storage::CoachDb};

pub const INTERNAL_TOKEN_HEADER: &str = "x-coach-internal-token";
pub const PAIR_PATH: &str = "/v1/devices/pair";
pub const HEALTH_IMPORT_PATH: &str = "/v1/health/import";
pub const GLANCE_PATH: &str = "/v1/glance";

/// Everything an Apple Health key may call. A route that isn't here is refused, whatever it is.
const HEALTH_KEY_ROUTES: [(Method, &str); 3] = [
    (Method::POST, HEALTH_IMPORT_PATH),
    (Method::GET, HEALTH_IMPORT_PATH),
    (Method::GET, "/v1/devices/self"),
];

/// Everything a widget's key may call.
const WIDGET_KEY_ROUTES: [(Method, &str); 1] = [(Method::GET, GLANCE_PATH)];

/// What a key may call, and what it hears about the rest. `None` for a paired device.
fn key_limits(platform: Platform) -> Option<(&'static [(Method, &'static str)], Refusal)> {
    match platform {
        Platform::Iphone | Platform::Watch | Platform::Windows => None,
        Platform::AppleHealth => Some((
            &HEALTH_KEY_ROUTES,
            ("healthOnly", "This key can only add Apple Health data."),
        )),
        Platform::Widget => Some((
            &WIDGET_KEY_ROUTES,
            (
                "glanceOnly",
                "This key can only read what the widget shows.",
            ),
        )),
    }
}

/// A code and what it says.
type Refusal = (&'static str, &'static str);

/// Set by whatever passed the request on, so it didn't come straight from this machine.
const PROXY_HEADERS: [&str; 6] = [
    "forwarded",
    "x-forwarded-for",
    "x-forwarded-host",
    "x-forwarded-proto",
    "x-real-ip",
    "tailscale-user-login",
];

/// Browsers add at least one of these to every request a page makes, and pages can't remove
/// them. The web app's server sends neither.
const BROWSER_HEADERS: [&str; 2] = ["origin", "sec-fetch-site"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Caller {
    Owner,
    /// The device's id.
    Device(String),
    /// The id of a key, which reaches only its own routes.
    Key(String),
}

#[derive(Clone)]
pub struct Access {
    db: CoachDb,
    /// SHA-256 of `COACH_INTERNAL_TOKEN`: comparing digests leaks nothing about the token
    /// through timing.
    internal: Option<[u8; 32]>,
}

impl Access {
    /// A blank token counts as unset.
    pub fn new(db: CoachDb, internal_token: Option<&str>) -> Self {
        Self {
            db,
            internal: internal_token
                .map(str::trim)
                .filter(|token| !token.is_empty())
                .map(digest),
        }
    }

    pub fn has_internal_token(&self) -> bool {
        self.internal.is_some()
    }

    fn is_owner(&self, headers: &HeaderMap) -> bool {
        match &self.internal {
            Some(expected) => sole(headers, INTERNAL_TOKEN_HEADER)
                .is_some_and(|token| digest(token.trim()) == *expected),
            None => is_direct_loopback(headers),
        }
    }
}

fn digest(text: &str) -> [u8; 32] {
    Sha256::digest(text.as_bytes()).into()
}

/// The header's value when it is sent exactly once.
fn sole<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    let value = values.next()?;
    values.next().is_none().then(|| value.to_str().ok())?
}

fn is_direct_loopback(headers: &HeaderMap) -> bool {
    let Some(host) = sole(headers, "host") else {
        return false;
    };
    let name = match host.strip_prefix("[::1]") {
        Some(rest) if rest.is_empty() || rest.starts_with(':') => "::1",
        Some(_) => return false,
        None => host.split(':').next().unwrap_or_default(),
    };
    (name == "127.0.0.1" || name == "::1" || name.eq_ignore_ascii_case("localhost"))
        && !PROXY_HEADERS
            .iter()
            .chain(&BROWSER_HEADERS)
            .any(|header| headers.contains_key(*header))
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    let mut words = sole(headers, "authorization")?.split_ascii_whitespace();
    let scheme = |word: &&str| word.eq_ignore_ascii_case("bearer");
    words.next().filter(scheme)?;
    // An app whose field already says "Bearer" gets the copied "Bearer <key>" pasted after it.
    let token = words.find(|word| !scheme(word))?;
    words.next().is_none().then_some(token)
}

fn refused(status: StatusCode, code: &str, message: &str) -> Response {
    let mut response = (status, Json(json!({ "code": code, "message": message }))).into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    response
}

/// The answer to a caller that isn't let in. On the import path it is plain text, because the
/// phone shows an answer as it is.
fn turned_away(path: &str, status: StatusCode, code: &str, message: &str) -> Response {
    if path != HEALTH_IMPORT_PATH {
        return refused(status, code, message);
    }
    let words = if status == StatusCode::UNAUTHORIZED {
        "Personal Coach doesn't know this key. Create a new one in Settings > Apple Health and paste it in."
    } else {
        message
    };
    let mut response = (status, words.to_owned()).into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    response
}

fn unauthorized(path: &str) -> Response {
    let mut response = turned_away(
        path,
        StatusCode::UNAUTHORIZED,
        UNAUTHORIZED,
        "Pair this device in Settings > Devices.",
    );
    response
        .headers_mut()
        .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    response
}

/// Identifies the caller, or answers 401 before any route runs. Later code reads the `Caller`
/// extension.
pub async fn authenticate(
    State(access): State<Access>,
    mut request: Request,
    next: Next,
) -> Response {
    if request.method() == Method::POST && request.uri().path() == PAIR_PATH {
        return next.run(request).await;
    }
    let caller = if request.headers().contains_key(header::AUTHORIZATION) {
        let path = request.uri().path();
        let Some(token) = bearer(request.headers()) else {
            return unauthorized(path);
        };
        match devices::authenticate(&access.db, token).await {
            Ok(Some((id, platform))) => match key_limits(platform) {
                None => Caller::Device(id),
                Some((routes, (code, message))) => {
                    if !routes
                        .iter()
                        .any(|(method, route)| request.method() == method && path == *route)
                    {
                        return refused(StatusCode::FORBIDDEN, code, message);
                    }
                    Caller::Key(id)
                }
            },
            Ok(None) => return unauthorized(path),
            Err(_) => {
                eprintln!("Device sign-in unavailable: the database didn't answer.");
                return turned_away(
                    path,
                    StatusCode::SERVICE_UNAVAILABLE,
                    "unavailable",
                    "Couldn't check this device. Try again.",
                );
            }
        }
    } else if access.is_owner(request.headers()) {
        Caller::Owner
    } else {
        return unauthorized(request.uri().path());
    };
    request.extensions_mut().insert(caller);
    next.run(request).await
}

/// Refuses everyone but the owner. A missing `Caller` is refused too.
pub async fn owner_only(request: Request, next: Next) -> Response {
    if request.extensions().get::<Caller>() == Some(&Caller::Owner) {
        return next.run(request).await;
    }
    refused(
        StatusCode::FORBIDDEN,
        "ownerOnly",
        "Manage devices in Settings on the web app.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            headers.append(*name, HeaderValue::from_static(value));
        }
        headers
    }

    #[test]
    fn only_direct_loopback_requests_are_local() {
        for host in [
            "127.0.0.1",
            "127.0.0.1:4330",
            "localhost:4330",
            "[::1]:4330",
        ] {
            assert!(is_direct_loopback(&headers(&[("host", host)])), "{host}");
        }
        for host in [
            "coach.tail1234.ts.net",
            "127.0.0.1.evil.example",
            "localhost.evil.example:4330",
            "[::1].evil.example",
            "",
        ] {
            assert!(!is_direct_loopback(&headers(&[("host", host)])), "{host}");
        }
        assert!(!is_direct_loopback(&headers(&[])));
        assert!(!is_direct_loopback(&headers(&[
            ("host", "localhost"),
            ("host", "coach.tail1234.ts.net"),
        ])));
        for header in PROXY_HEADERS.into_iter().chain(BROWSER_HEADERS) {
            assert!(
                !is_direct_loopback(&headers(&[("host", "127.0.0.1"), (header, "x")])),
                "{header}"
            );
        }
    }

    #[test]
    fn a_bearer_token_needs_its_scheme_and_a_single_header() {
        assert_eq!(
            bearer(&headers(&[("authorization", "Bearer abc")])),
            Some("abc")
        );
        assert_eq!(
            bearer(&headers(&[("authorization", "bearer abc")])),
            Some("abc")
        );
        assert_eq!(
            bearer(&headers(&[("authorization", "Bearer Bearer abc")])),
            Some("abc")
        );
        for bad in [
            "abc",
            "Basic abc",
            "Bearer ",
            "Bearer",
            "Bearer Bearer",
            "Bearer abc def",
        ] {
            assert_eq!(bearer(&headers(&[("authorization", bad)])), None, "{bad}");
        }
        assert_eq!(
            bearer(&headers(&[
                ("authorization", "Bearer a"),
                ("authorization", "Bearer b")
            ])),
            None
        );
    }
}
