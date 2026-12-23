//! OAuth 2.1 with ynab-rs, as its client: discovery, dynamic registration, authorization code
//! with PKCE `S256`, and refresh-token rotation (docs/budget-api.md, "Connecting").

use serde_json::{Value, json};

use super::client::{Body, Http, Method, NoReply, Reply, origin};

pub const CLIENT_NAME: &str = "Personal Coach";

#[derive(Debug)]
pub enum OauthError {
    Unreachable,
    /// The address doesn't serve ynab-rs's budget API, or answered something unexpected.
    NotBudget(&'static str),
    /// The grant (code or refresh token) was refused: connect again.
    Refused,
}

impl From<NoReply> for OauthError {
    fn from(_: NoReply) -> Self {
        Self::Unreachable
    }
}

pub struct Endpoints {
    pub authorization: String,
    pub token: String,
    pub registration: String,
}

pub struct Tokens {
    pub access: String,
    pub refresh: String,
    pub expires_in: i64,
    pub scope: String,
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// Reads the authorization server metadata and checks the budget API is advertised. Every
/// endpoint must be on `base`'s own origin.
pub async fn discover(http: &Http, base: &str) -> Result<Endpoints, OauthError> {
    let server = http
        .send(
            Method::Get,
            format!("{base}/.well-known/oauth-authorization-server"),
            vec![],
            None,
        )
        .await?;
    let resource = http
        .send(
            Method::Get,
            format!("{base}/.well-known/oauth-protected-resource/api/v1"),
            vec![],
            None,
        )
        .await?;
    if server.status >= 500 || resource.status >= 500 {
        return Err(OauthError::Unreachable);
    }
    if !server.ok() || !resource.ok() {
        return Err(OauthError::NotBudget(
            "That address doesn't offer the budget API. Check the budget address on your coach server.",
        ));
    }
    let scopes_ok = resource.body["scopes_supported"]
        .as_array()
        .is_some_and(|s| s.iter().any(|s| s == "budget:read"));
    let s256 = server.body["code_challenge_methods_supported"]
        .as_array()
        .is_some_and(|m| m.iter().any(|m| m == "S256"));
    let endpoint = |key| text(&server.body, key).filter(|url| origin(url).as_deref() == Some(base));
    match (
        scopes_ok && s256,
        endpoint("authorization_endpoint"),
        endpoint("token_endpoint"),
        endpoint("registration_endpoint"),
    ) {
        (true, Some(authorization), Some(token), Some(registration)) => Ok(Endpoints {
            authorization,
            token,
            registration,
        }),
        _ => Err(OauthError::NotBudget(
            "That budget server's sign-in settings aren't supported.",
        )),
    }
}

pub async fn register(
    http: &Http,
    registration_endpoint: &str,
    redirect_uri: &str,
) -> Result<String, OauthError> {
    let reply = http
        .send(
            Method::Post,
            registration_endpoint.to_owned(),
            vec![],
            Some(Body::Json(json!({
                "client_name": CLIENT_NAME,
                "redirect_uris": [redirect_uri],
                "token_endpoint_auth_method": "none",
            }))),
        )
        .await?;
    if reply.status >= 500 {
        return Err(OauthError::Unreachable);
    }
    text(&reply.body, "client_id")
        .filter(|id| reply.ok() && (1..=200).contains(&id.len()))
        .ok_or(OauthError::NotBudget(
            "The budget server didn't accept Personal Coach as an app.",
        ))
}

fn tokens(reply: &Reply) -> Result<Tokens, OauthError> {
    if reply.status >= 500 {
        return Err(OauthError::Unreachable);
    }
    if !reply.ok() {
        return Err(OauthError::Refused);
    }
    let body = &reply.body;
    match (
        text(body, "access_token"),
        text(body, "refresh_token"),
        body["expires_in"].as_i64(),
    ) {
        (Some(access), Some(refresh), Some(expires_in)) if expires_in > 0 => Ok(Tokens {
            access,
            refresh,
            expires_in,
            scope: text(body, "scope").unwrap_or_default(),
        }),
        _ => Err(OauthError::NotBudget(
            "The budget server's sign-in answer wasn't understood.",
        )),
    }
}

pub async fn exchange_code(
    http: &Http,
    token_endpoint: &str,
    client_id: &str,
    redirect_uri: &str,
    code: &str,
    verifier: &str,
) -> Result<Tokens, OauthError> {
    let reply = http
        .send(
            Method::Post,
            token_endpoint.to_owned(),
            vec![],
            Some(Body::Form(vec![
                ("grant_type", "authorization_code".into()),
                ("client_id", client_id.into()),
                ("redirect_uri", redirect_uri.into()),
                ("code", code.into()),
                ("code_verifier", verifier.into()),
            ])),
        )
        .await?;
    tokens(&reply)
}

/// Each refresh rotates the refresh token; the previous one stays valid until its successor is
/// first used, so a refresh whose answer was lost can be retried with the same token.
pub async fn refresh(
    http: &Http,
    token_endpoint: &str,
    client_id: &str,
    refresh_token: &str,
) -> Result<Tokens, OauthError> {
    let reply = http
        .send(
            Method::Post,
            token_endpoint.to_owned(),
            vec![],
            Some(Body::Form(vec![
                ("grant_type", "refresh_token".into()),
                ("client_id", client_id.into()),
                ("refresh_token", refresh_token.into()),
            ])),
        )
        .await?;
    tokens(&reply)
}
