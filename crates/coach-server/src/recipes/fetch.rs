//! Fetching recipe pages and photos. [`PageFetcher`] lets tests swap in fakes; only
//! [`HttpFetcher`] touches the network. Links must be http(s) to a public host: literal private,
//! loopback and other special-purpose addresses are refused by [`check_url`] before any request,
//! and [`GuardedResolver`] refuses host names that resolve to one, on every redirect hop too.

use std::{
    fmt,
    net::{IpAddr, Ipv4Addr},
    time::Duration,
};

use futures_util::future::BoxFuture;
use ureq::{
    ResponseExt,
    config::Config,
    http::Uri,
    unversioned::{
        resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
        transport::{DefaultConnector, NextTimeout},
    },
};

use crate::foods::upstream::USER_AGENT;

pub const PAGE_MAX_BYTES: u64 = 5 * 1024 * 1024;
pub const IMAGE_MAX_BYTES: u64 = 5 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_URL_LEN: usize = 2048;

/// A fetched response body. `url` is where it finally came from, after redirects.
#[derive(Clone, Debug)]
pub struct Page {
    pub url: String,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum FetchError {
    /// The link (or a redirect) points at a private, local or otherwise non-public address.
    Blocked,
    Status(u16),
    TooLarge,
    Unreachable(String),
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Blocked => f.write_str("blocked non-public address"),
            Self::Status(status) => write!(f, "HTTP {status}"),
            Self::TooLarge => f.write_str("response too large"),
            Self::Unreachable(detail) => write!(f, "unreachable: {detail}"),
        }
    }
}

pub trait PageFetcher: Send + Sync + 'static {
    /// GETs `url` (already accepted by [`check_url`]), reading at most `max_bytes`.
    fn get(&self, url: String, max_bytes: u64) -> BoxFuture<'static, Result<Page, FetchError>>;
}

/// Why a link can't be fetched, before any request is made.
#[derive(Debug, PartialEq, Eq)]
pub enum UrlProblem {
    Invalid,
    Blocked,
}

/// Accepts absolute http(s) links without credentials whose host isn't a literal non-public
/// address or `localhost`. Returns the link as it will be requested.
pub fn check_url(url: &str) -> Result<String, UrlProblem> {
    let url = url.trim();
    if url.is_empty() || url.len() > MAX_URL_LEN || url.chars().any(char::is_whitespace) {
        return Err(UrlProblem::Invalid);
    }
    let uri: Uri = url.parse().map_err(|_| UrlProblem::Invalid)?;
    let scheme = uri.scheme_str().map(str::to_ascii_lowercase);
    if !matches!(scheme.as_deref(), Some("http" | "https")) {
        return Err(UrlProblem::Invalid);
    }
    let authority = uri.authority().ok_or(UrlProblem::Invalid)?;
    if authority.as_str().contains('@') {
        return Err(UrlProblem::Invalid);
    }
    let host = authority
        .host()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if host.is_empty() {
        return Err(UrlProblem::Invalid);
    }
    if host == "localhost" || host.ends_with(".localhost") {
        return Err(UrlProblem::Blocked);
    }
    if let Ok(ip) = host.parse::<IpAddr>()
        && !is_public(ip)
    {
        return Err(UrlProblem::Blocked);
    }
    Ok(url.to_owned())
}

/// Only globally routable unicast addresses are public.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_v4(ip),
        IpAddr::V6(ip) => {
            if let Some(v4) = ip.to_ipv4_mapped() {
                return is_public_v4(v4);
            }
            let segments = ip.segments();
            // NAT64 (64:ff9b::/96) embeds an IPv4 address.
            if segments[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
                let [a, b] = segments[6].to_be_bytes();
                let [c, d] = segments[7].to_be_bytes();
                return is_public_v4(Ipv4Addr::new(a, b, c, d));
            }
            !(ip.is_unspecified()
                || ip.is_loopback()
                || ip.is_multicast()
                // IPv4-compatible (deprecated) ::/96
                || segments[..6] == [0; 6]
                || (segments[0] & 0xfe00) == 0xfc00 // unique local fc00::/7
                || (segments[0] & 0xffc0) == 0xfe80 // link-local fe80::/10
                || (segments[0] & 0xffc0) == 0xfec0 // site-local fec0::/10
                || (segments[0] == 0x2001 && segments[1] == 0x0db8) // documentation
                || segments[0] == 0x2002 // 6to4 can tunnel to private IPv4
                || (segments[0] == 0x2001 && segments[1] == 0)) // Teredo
        }
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_multicast()
        || a == 0
        || (a == 100 && (64..128).contains(&b)) // shared address space 100.64/10
        || (a == 192 && b == 0 && c == 0) // IETF protocol assignments
        || (a == 198 && (18..20).contains(&b)) // benchmarking 198.18/15
        || a >= 240) // reserved
}

/// Marker error returned by [`GuardedResolver`].
#[derive(Debug)]
pub struct BlockedAddress;

impl fmt::Display for BlockedAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("host resolves to a non-public address")
    }
}

impl std::error::Error for BlockedAddress {}

/// Resolves like ureq's default resolver, then refuses the host if any address isn't public.
/// ureq connects only to the addresses a resolver returns, so a name can't be re-pointed at a
/// private address between the check and the connection.
#[derive(Debug, Default)]
pub struct GuardedResolver(DefaultResolver);

impl Resolver for GuardedResolver {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let addrs = self.0.resolve(uri, config, timeout)?;
        if addrs.iter().any(|addr| !is_public(addr.ip())) {
            return Err(ureq::Error::Other(Box::new(BlockedAddress)));
        }
        Ok(addrs)
    }
}

pub struct HttpFetcher {
    agent: ureq::Agent,
}

impl HttpFetcher {
    pub fn with_timeout(timeout: Duration) -> Self {
        let config = ureq::Agent::config_builder()
            .user_agent(USER_AGENT)
            .timeout_global(Some(timeout))
            .http_status_as_error(false)
            .max_redirects(5)
            // A proxy would make the resolver check the proxy, not the page's host.
            .proxy(None)
            .build();
        Self {
            agent: ureq::Agent::with_parts(
                config,
                DefaultConnector::default(),
                GuardedResolver::default(),
            ),
        }
    }
}

impl Default for HttpFetcher {
    fn default() -> Self {
        Self::with_timeout(TIMEOUT)
    }
}

fn blocked(error: &ureq::Error) -> bool {
    matches!(error, ureq::Error::Other(inner) if inner.is::<BlockedAddress>())
}

impl PageFetcher for HttpFetcher {
    fn get(&self, url: String, max_bytes: u64) -> BoxFuture<'static, Result<Page, FetchError>> {
        let agent = self.agent.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                let mut response = agent
                    .get(&url)
                    .header(
                        "Accept",
                        "text/html,application/xhtml+xml,image/avif,image/webp,image/*;q=0.8,*/*;q=0.5",
                    )
                    .call()
                    .map_err(|error| {
                        if blocked(&error) {
                            FetchError::Blocked
                        } else {
                            FetchError::Unreachable(error.to_string())
                        }
                    })?;
                let status = response.status().as_u16();
                if !(200..300).contains(&status) {
                    return Err(FetchError::Status(status));
                }
                let final_url = response.get_uri().to_string();
                let content_type = response
                    .headers()
                    .get("content-type")
                    .and_then(|value| value.to_str().ok())
                    .map(str::to_owned);
                let body = response
                    .body_mut()
                    .with_config()
                    .limit(max_bytes)
                    .read_to_vec()
                    .map_err(|error| match error {
                        ureq::Error::BodyExceedsLimit(_) => FetchError::TooLarge,
                        error => FetchError::Unreachable(error.to_string()),
                    })?;
                Ok(Page {
                    url: final_url,
                    content_type,
                    body,
                })
            })
            .await
            .map_err(|error| FetchError::Unreachable(error.to_string()))?
        })
    }
}

/// Resolves a link found on a page against the page's own URL.
pub fn join_url(base: &str, link: &str) -> Option<String> {
    let link = link.trim();
    if link.is_empty() {
        return None;
    }
    let lower = link.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(link.to_owned());
    }
    let base: Uri = base.parse().ok()?;
    let scheme = base.scheme_str()?;
    let authority = base.authority()?.as_str();
    if let Some(rest) = link.strip_prefix("//") {
        return Some(format!("{scheme}://{rest}"));
    }
    if link.starts_with('/') {
        return Some(format!("{scheme}://{authority}{link}"));
    }
    if lower.contains(':') && !lower.starts_with("./") && !lower.starts_with("../") {
        // Another scheme (data:, javascript:, …).
        return None;
    }
    let path = base.path();
    let dir = &path[..path.rfind('/').map_or(0, |slash| slash + 1)];
    let dir = if dir.is_empty() { "/" } else { dir };
    Some(format!(
        "{scheme}://{authority}{dir}{}",
        link.trim_start_matches("./")
    ))
}

/// The detected image format, from the file's first bytes. Only JPEG, PNG and WebP are kept.
pub fn image_format(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(("jpg", "image/jpeg"))
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(("png", "image/png"))
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(("webp", "image/webp"))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_private_and_loopback_addresses_are_refused() {
        for blocked in [
            "http://127.0.0.1/recipe",
            "http://127.1.2.3:8080/",
            "https://10.0.0.5/r",
            "http://172.16.0.1/",
            "http://172.31.255.255/",
            "http://192.168.1.10/",
            "http://169.254.169.254/latest/meta-data/",
            "http://100.64.0.1/",
            "http://0.0.0.0/",
            "http://[::1]/",
            "http://[::ffff:127.0.0.1]/",
            "http://[::ffff:10.0.0.1]/",
            "http://[fd00::1]/",
            "http://[fe80::1]/",
            "http://[64:ff9b::7f00:1]/",
            "http://localhost/",
            "http://LOCALHOST:4330/v1/recipes",
            "http://api.localhost/",
            "http://localhost./",
        ] {
            assert_eq!(check_url(blocked), Err(UrlProblem::Blocked), "{blocked}");
        }
        for invalid in [
            "",
            "file:///etc/passwd",
            "ftp://example.com/x",
            "javascript:alert(1)",
            "example.com/recipe",
            "/relative",
            "http://user:pass@example.com/",
            "http://exa mple.com/",
        ] {
            assert_eq!(check_url(invalid), Err(UrlProblem::Invalid), "{invalid}");
        }
        assert_eq!(
            check_url("  https://example.com/pasta?x=1  ").as_deref(),
            Ok("https://example.com/pasta?x=1")
        );
        assert!(check_url("http://93.184.215.14/").is_ok());
        assert!(check_url("http://[2606:4700::1111]/").is_ok());
    }

    #[test]
    fn host_names_resolving_to_private_addresses_are_refused() {
        // `localhost` resolves without the network; the guard must still refuse it, as it
        // would a public-looking name that points at a private address or a redirect to one.
        let resolver = GuardedResolver::default();
        for uri in [
            "http://localhost:9/",
            "http://127.0.0.1:9/",
            "http://[::1]:9/",
        ] {
            let error = resolver
                .resolve(
                    &uri.parse().unwrap(),
                    &Config::default(),
                    NextTimeout::default(),
                )
                .unwrap_err();
            assert!(blocked(&error), "{uri}: {error}");
        }
    }

    #[tokio::test]
    async fn the_http_fetcher_never_connects_to_loopback() {
        // A listener that would answer if the fetcher reached it.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let fetcher = HttpFetcher::default();
        let result = fetcher
            .get(format!("http://localhost:{port}/"), PAGE_MAX_BYTES)
            .await;
        assert_eq!(result.unwrap_err(), FetchError::Blocked);
        listener.set_nonblocking(true).unwrap();
        assert!(listener.accept().is_err(), "no connection was made");
    }

    #[test]
    fn page_links_resolve_against_the_page() {
        let base = "https://cook.example/recipes/stew/index.html?x=1";
        assert_eq!(
            join_url(base, "https://cdn.example/a.jpg").as_deref(),
            Some("https://cdn.example/a.jpg")
        );
        assert_eq!(
            join_url(base, "//cdn.example/a.jpg").as_deref(),
            Some("https://cdn.example/a.jpg")
        );
        assert_eq!(
            join_url(base, "/img/a.jpg").as_deref(),
            Some("https://cook.example/img/a.jpg")
        );
        assert_eq!(
            join_url(base, "photo.webp").as_deref(),
            Some("https://cook.example/recipes/stew/photo.webp")
        );
        assert_eq!(join_url(base, "data:image/png;base64,AAAA"), None);
        assert_eq!(join_url(base, "  "), None);
    }

    #[test]
    fn only_jpeg_png_and_webp_images_are_recognised() {
        assert_eq!(image_format(b"\xFF\xD8\xFF\xE0rest").unwrap().0, "jpg");
        assert_eq!(image_format(b"\x89PNG\r\n\x1a\nrest").unwrap().0, "png");
        assert_eq!(image_format(b"RIFF\x10\0\0\0WEBPVP8 ").unwrap().0, "webp");
        assert_eq!(image_format(b"GIF89a"), None);
        assert_eq!(image_format(b"<svg xmlns="), None);
        assert_eq!(image_format(b"<html>"), None);
    }
}
