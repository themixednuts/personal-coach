//! Money: the budget lives in ynab-rs, and coach-server is its one client (owner, 20:50 and
//! 21:15; tech-design-platform §2.1C–D, G). This module holds:
//! - the OAuth connection, with tokens sealed at rest (`vault`), serialized refresh, and only
//!   the authorize redirect ever reaching the browser;
//! - `/v1/money/budget/*`, a proxy over an allowlist of ynab-rs endpoints with a short
//!   in-memory read cache (`proxy`);
//! - the outbox, where writes made while the budget is unreachable wait in order with their
//!   Idempotency-Key, and replay conflicts go to the owner's review list (`outbox`);
//! - "Log grocery prices" (`groceries`).
//!
//! Every answer states what is known: `connected` with when it was fetched, or why not
//! (`notConnected`, `budgetNotChosen`, `reauthRequired`, `scopeInsufficient`, `maintenance`,
//! `unreachable`). No figure is ever invented, zeroed or served stale as current.

mod chain;
mod client;
mod groceries;
mod oauth;
mod outbox;
mod proxy;
mod vault;

#[cfg(test)]
mod fake;
#[cfg(test)]
mod tests;

use std::{
    collections::HashMap,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    extract::{Query, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{any, delete, get, post, put},
};
use drizzle::core::{
    NonEmpty,
    expr::{and, eq, lt},
};
use jiff::{SignedDuration, Timestamp};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::storage::{
    CoachDb, InsertBudgetAuthRequest, InsertBudgetConnection, InsertBudgetOauthClient,
    SelectBudgetAuthRequest, SelectBudgetConnection, SelectBudgetOauthClient, StorageError,
    UpdateBudgetConnection, now, nullable, set_nullable, time_text,
};
use client::{Body, Http, Method, NoReply, Reply, clean_base_url, encode, valid_redirect_uri};
use oauth::OauthError;
use proxy::{Cache, Cached};
pub(crate) use vault::random_token;
use vault::{KeySource, Purpose, Vault};

/// Refresh this long before the access token runs out.
const REFRESH_MARGIN: SignedDuration = SignedDuration::from_secs(60);
const AUTH_REQUEST_MINUTES: i64 = 10;

pub struct Config {
    /// `COACH_BUDGET_URL`, as the owner wrote it (checked when used).
    pub base_url: Option<String>,
    pub key: KeySource,
    pub plan_ttl: Duration,
    pub other_ttl: Duration,
    pub replay_every: Duration,
    /// How long a request waits for ynab-rs before it answers with what is known. Shorter than
    /// the web's own limit, so the owner always gets that answer. Sending carries on.
    pub answer_within: Duration,
}

impl Config {
    pub fn from_env(db_path: &Path) -> Self {
        Self {
            base_url: std::env::var("COACH_BUDGET_URL")
                .ok()
                .filter(|url| !url.trim().is_empty()),
            key: KeySource::from_env(db_path),
            plan_ttl: Duration::from_secs(30),
            other_ttl: Duration::from_secs(15),
            replay_every: Duration::from_secs(30),
            answer_within: Duration::from_secs(4),
        }
    }
}

#[derive(Clone)]
pub struct Money(Arc<Inner>);

struct Inner {
    db: CoachDb,
    http: Http,
    config: Config,
    cache: Cache,
    /// Serializes token refresh, so a rotated refresh token is used once.
    refresh: tokio::sync::Mutex<()>,
    /// Serializes sending the outbox, so writes reach ynab-rs in order.
    outbox: tokio::sync::Mutex<()>,
    /// The writes (by Idempotency-Key) whose forms are still waiting to hear, and how many. A
    /// refusal is settled under this lock, so it always reaches the form or the review list.
    forms: tokio::sync::Mutex<HashMap<String, usize>>,
}

// ---- States ----

/// Why budget data can't be shown as current.
#[derive(Clone, Debug, PartialEq)]
pub enum Down {
    NotConnected(String),
    BudgetNotChosen,
    ReauthRequired(String),
    /// ynab-rs's 403 error.
    ScopeInsufficient(Value),
    /// ynab-rs takes no changes for now, and says why: it's updating, or its disk is almost full.
    Maintenance {
        message: String,
        retry_after: Option<u64>,
    },
    /// The request never got to ynab-rs.
    Unreachable,
    /// The request may have got to ynab-rs, but no usable answer came back.
    NoAnswer,
}

impl From<NoReply> for Down {
    fn from(reason: NoReply) -> Self {
        match reason {
            NoReply::NotSent => Self::Unreachable,
            NoReply::NoAnswer => Self::NoAnswer,
        }
    }
}

const NO_ADDRESS: &str = "Your coach server doesn't have your budget's address. Add it to the server's settings and restart it, then connect in Settings › Budget.";
const RECONNECT: &str = "Your budget connection expired. Reconnect in Settings › Budget.";

impl Down {
    pub fn status(&self) -> &'static str {
        match self {
            Self::NotConnected(_) => "notConnected",
            Self::BudgetNotChosen => "budgetNotChosen",
            Self::ReauthRequired(_) => "reauthRequired",
            Self::ScopeInsufficient(_) => "scopeInsufficient",
            Self::Maintenance { .. } => "maintenance",
            Self::Unreachable | Self::NoAnswer => "unreachable",
        }
    }

    fn http(&self) -> StatusCode {
        match self {
            Self::NotConnected(_) | Self::BudgetNotChosen => StatusCode::CONFLICT,
            Self::ReauthRequired(_) => StatusCode::UNAUTHORIZED,
            Self::ScopeInsufficient(_) => StatusCode::FORBIDDEN,
            Self::Maintenance { .. } | Self::Unreachable | Self::NoAnswer => {
                StatusCode::SERVICE_UNAVAILABLE
            }
        }
    }

    fn message(&self) -> String {
        match self {
            Self::NotConnected(message)
            | Self::ReauthRequired(message)
            | Self::Maintenance { message, .. } => message.clone(),
            Self::BudgetNotChosen => "Choose which budget to use in Settings › Budget.".into(),
            Self::ScopeInsufficient(error) => error["message"]
                .as_str()
                .unwrap_or(
                    "This connection can't do that. Reconnect and allow changes to your budget.",
                )
                .to_owned(),
            Self::Unreachable | Self::NoAnswer => "Can't reach your budget right now.".into(),
        }
    }

    pub fn body(&self) -> Value {
        let mut body = json!({
            "status": self.status(),
            "message": self.message(),
            "checkedAt": now(),
        });
        if let Self::Maintenance {
            retry_after: Some(seconds),
            ..
        } = self
        {
            body["retryAfterSeconds"] = json!(seconds);
        }
        body
    }

    /// The state behind a ynab-rs reply that isn't the request's own outcome.
    fn from_reply(reply: &Reply) -> Option<Self> {
        match reply.status {
            503 if reply.error_code() == "maintenance" => Some(Self::Maintenance {
                message: reply.error()["message"]
                    .as_str()
                    .unwrap_or("Your budget isn't taking changes right now. Try again shortly.")
                    .to_owned(),
                retry_after: reply.retry_after,
            }),
            // It failed on the way, perhaps after the change was made.
            500..=599 => Some(Self::NoAnswer),
            403 => Some(Self::ScopeInsufficient(reply.error())),
            _ => None,
        }
    }

    /// Whether a queued write should wait and try again later.
    fn is_temporary(&self) -> bool {
        !matches!(self, Self::ScopeInsufficient(_))
    }
}

pub enum Fail {
    Down(Down),
    /// ynab-rs's own answer to this request (404, 409, 422…), passed on.
    Upstream(Reply),
    Storage(StorageError),
    Invalid(StatusCode, &'static str, String),
}

impl From<Down> for Fail {
    fn from(down: Down) -> Self {
        Self::Down(down)
    }
}

impl From<StorageError> for Fail {
    fn from(error: StorageError) -> Self {
        Self::Storage(error)
    }
}

fn invalid(code: &'static str, message: impl Into<String>) -> Fail {
    Fail::Invalid(StatusCode::UNPROCESSABLE_ENTITY, code, message.into())
}

/// JSON, never cached by anything between the server and the owner.
pub fn reply(status: StatusCode, body: Value) -> Response {
    let mut response = (status, Json(body)).into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    response
}

impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        match self {
            Self::Down(down) => reply(down.http(), down.body()),
            Self::Upstream(upstream) => reply(
                StatusCode::from_u16(upstream.status).unwrap_or(StatusCode::BAD_GATEWAY),
                json!({"status": "connected", "error": upstream.error()}),
            ),
            Self::Storage(error) => {
                eprintln!("money: storage unavailable: {error}");
                reply(
                    StatusCode::SERVICE_UNAVAILABLE,
                    json!({"code": "storageUnavailable", "message": "Couldn't reach Personal Coach's storage. Try again."}),
                )
            }
            Self::Invalid(status, code, message) => {
                reply(status, json!({"code": code, "message": message}))
            }
        }
    }
}

/// A budget read as served: when it was fetched and from where.
pub struct Fetched {
    pub body: Value,
    pub revision: Option<i64>,
    pub fetched_at: String,
    /// `live`, `revalidated` (ynab-rs said unchanged) or `cache` (within its few seconds).
    pub source: &'static str,
}

impl Fetched {
    fn envelope(self, budget_id: &str) -> Value {
        json!({
            "status": "connected",
            "budgetId": budget_id,
            "revision": self.revision,
            "fetchedAt": self.fetched_at,
            "source": self.source,
            "data": self.body,
        })
    }
}

struct Live {
    conn: SelectBudgetConnection,
    vault: Vault,
}

/// One connection's tokens at one moment. Reconnecting starts another connection, so work begun
/// on the old one can tell, and never touches the new one's tokens.
#[derive(Clone)]
struct Grant {
    connected_at: String,
    generation: i64,
}

impl Live {
    fn grant(&self) -> Grant {
        Grant {
            connected_at: self.conn.connected_at.clone(),
            generation: self.conn.token_generation,
        }
    }
}

fn expires_at(expires_in: i64) -> String {
    let lifetime = SignedDuration::from_secs(expires_in.clamp(1, 30 * 24 * 3600));
    time_text(
        Timestamp::now()
            .saturating_add(lifetime)
            .unwrap_or(Timestamp::MAX),
    )
}

impl Money {
    pub fn new(db: CoachDb, config: Config) -> Self {
        let cache = Cache::new(config.plan_ttl, config.other_ttl);
        Self(Arc::new(Inner {
            db,
            http: Http::new(),
            config,
            cache,
            refresh: tokio::sync::Mutex::new(()),
            outbox: tokio::sync::Mutex::new(()),
            forms: tokio::sync::Mutex::default(),
        }))
    }

    pub fn from_env(db: CoachDb, db_path: &Path) -> Self {
        Self::new(db, Config::from_env(db_path))
    }

    /// No budget configured: every figure is unknown.
    #[cfg(test)]
    pub fn offline(db: CoachDb) -> Self {
        Self::new(
            db,
            Config {
                base_url: None,
                key: KeySource::file(
                    std::env::temp_dir()
                        .join("coach-no-budget")
                        .join("budget.key"),
                ),
                plan_ttl: Duration::from_secs(30),
                other_ttl: Duration::from_secs(15),
                replay_every: Duration::from_secs(3600),
                answer_within: Duration::from_secs(4),
            },
        )
    }

    fn db(&self) -> &CoachDb {
        &self.0.db
    }

    /// The configured ynab-rs address, when it is a usable one.
    fn base_url(&self) -> Option<String> {
        self.0.config.base_url.as_deref().and_then(clean_base_url)
    }

    async fn connection(&self) -> Result<Option<SelectBudgetConnection>, StorageError> {
        self.db()
            .read(|tx, s| {
                tx.select(())
                    .from(s.budget_connection)
                    .r#where(eq(s.budget_connection.id, 1))
                    .get()
            })
            .await
    }

    /// Changes the connection made at `connected_at`; false when that isn't the one any more.
    async fn update_connection(
        &self,
        connected_at: String,
        update: UpdateBudgetConnection<'static, NonEmpty>,
    ) -> Result<bool, StorageError> {
        self.db()
            .write(move |tx, s| {
                let changed = tx
                    .update(s.budget_connection)
                    .set(update.with_updated_at(now()))
                    .r#where(eq(s.budget_connection.connected_at, connected_at))
                    .execute()?;
                Ok(changed == 1)
            })
            .await
    }

    /// Changes the tokens of `grant`; false when they have been replaced since.
    async fn update_tokens(
        &self,
        grant: &Grant,
        update: UpdateBudgetConnection<'static, NonEmpty>,
    ) -> Result<bool, StorageError> {
        let grant = grant.clone();
        self.db()
            .write(move |tx, s| {
                let connection = s.budget_connection;
                let changed = tx
                    .update(connection)
                    .set(update.with_updated_at(now()))
                    .r#where(and(
                        eq(connection.connected_at, grant.connected_at),
                        eq(connection.token_generation, grant.generation),
                    ))
                    .execute()?;
                Ok(changed == 1)
            })
            .await
    }

    async fn require_reauth(&self, grant: &Grant) -> Fail {
        self.0.cache.clear();
        let update = UpdateBudgetConnection::default().with_reauth_required(true);
        match self.update_tokens(grant, update).await {
            Ok(true) => Down::ReauthRequired(RECONNECT.into()).into(),
            // Reconnected or refreshed meanwhile: those tokens are for the next request.
            Ok(false) => Down::Unreachable.into(),
            Err(error) => error.into(),
        }
    }

    /// The connection and the key that opens its tokens.
    async fn live(&self) -> Result<Live, Fail> {
        let Some(conn) = self.connection().await? else {
            return Err(
                Down::NotConnected("Connect your budget in Settings › Budget.".into()).into(),
            );
        };
        if self.base_url().is_none() {
            return Err(Down::ReauthRequired(NO_ADDRESS.into()).into());
        }
        if self.base_url().as_deref() != Some(conn.base_url.as_str()) {
            return Err(Down::ReauthRequired(
                "Your budget's address changed on the coach server. Reconnect in Settings › Budget."
                    .into(),
            )
            .into());
        }
        if conn.reauth_required {
            return Err(Down::ReauthRequired(RECONNECT.into()).into());
        }
        let vault = match self.0.config.key.vault(false) {
            Ok(Some(vault)) => Some(vault),
            Ok(None) => None,
            Err(message) => {
                eprintln!("money: {message}");
                None
            }
        };
        // The key must still open the tokens (it may have been replaced).
        match vault.filter(|v| v.open(Purpose::RefreshToken, &conn.refresh_token_sealed).is_some()) {
            Some(vault) => Ok(Live { conn, vault }),
            None => Err(Down::ReauthRequired(
                "The key protecting your budget connection is missing or changed. Reconnect in Settings › Budget.".into(),
            )
            .into()),
        }
    }

    async fn budget_id(&self) -> Result<String, Fail> {
        self.live()
            .await?
            .conn
            .budget_id
            .ok_or(Fail::Down(Down::BudgetNotChosen))
    }

    /// The chosen budget for a write to wait for, even while ynab-rs or the connection is down.
    async fn queue_budget_id(&self) -> Result<String, Fail> {
        match self.connection().await? {
            None => {
                Err(Down::NotConnected("Connect your budget in Settings › Budget.".into()).into())
            }
            Some(conn) => conn.budget_id.ok_or(Fail::Down(Down::BudgetNotChosen)),
        }
    }

    /// Who the connection is signed in as. ynab-rs keeps Idempotency-Keys per user, so a change
    /// is only ever resent as the user it was first sent as.
    async fn user_id(&self, live: &Live) -> Result<String, Fail> {
        if let Some(user) = &live.conn.user_id {
            return Ok(user.clone());
        }
        let reply = self
            .send(live, Method::Get, "budgets", vec![], None)
            .await?;
        if !reply.ok() {
            return Err(Down::from_reply(&reply).map_or(Fail::Upstream(reply), Fail::Down));
        }
        let user = reply.body["userId"]
            .as_str()
            .ok_or(Down::Unreachable)?
            .to_owned();
        let update =
            UpdateBudgetConnection::default().with_user_id(set_nullable(Some(user.clone())));
        self.update_connection(live.conn.connected_at.clone(), update)
            .await?;
        Ok(user)
    }

    /// A current access token and the grant it belongs to.
    async fn token(&self, live: &Live) -> Result<(String, Grant), Fail> {
        let grant = live.grant();
        let fresh = live
            .conn
            .access_expires_at
            .parse::<Timestamp>()
            .ok()
            .and_then(|expires| expires.checked_sub(REFRESH_MARGIN).ok())
            .is_some_and(|refresh_at| Timestamp::now() < refresh_at);
        if !fresh {
            return self.refresh_after(grant).await;
        }
        match live
            .vault
            .open(Purpose::AccessToken, &live.conn.access_token_sealed)
        {
            Some(token) => Ok((token, grant)),
            None => Err(self.require_reauth(&grant).await),
        }
    }

    /// Refreshes unless another request already did since `grant`; one at a time. It runs on its
    /// own, so a caller that stops waiting can't lose the rotated token.
    async fn refresh_after(&self, grant: Grant) -> Result<(String, Grant), Fail> {
        let money = self.clone();
        tokio::spawn(async move { money.refresh_now(grant).await })
            .await
            .unwrap_or_else(|_| Err(Down::Unreachable.into()))
    }

    async fn refresh_now(&self, grant: Grant) -> Result<(String, Grant), Fail> {
        let _one_at_a_time = self.0.refresh.lock().await;
        let live = self.live().await?;
        let now_at = live.grant();
        if now_at.connected_at != grant.connected_at {
            // Reconnected meanwhile, perhaps as someone else: the caller starts over.
            return Err(Down::Unreachable.into());
        }
        if now_at.generation != grant.generation {
            let token = live
                .vault
                .open(Purpose::AccessToken, &live.conn.access_token_sealed)
                .ok_or(Fail::Down(Down::ReauthRequired(RECONNECT.into())))?;
            return Ok((token, now_at));
        }
        let Some(refresh_token) = live
            .vault
            .open(Purpose::RefreshToken, &live.conn.refresh_token_sealed)
        else {
            return Err(self.require_reauth(&grant).await);
        };
        match oauth::refresh(
            &self.0.http,
            &live.conn.token_endpoint,
            &live.conn.client_id,
            &refresh_token,
        )
        .await
        {
            Ok(tokens) => {
                let next = Grant {
                    generation: grant.generation + 1,
                    ..grant.clone()
                };
                let update = UpdateBudgetConnection::default()
                    .with_access_token_sealed(live.vault.seal(Purpose::AccessToken, &tokens.access))
                    .with_refresh_token_sealed(
                        live.vault.seal(Purpose::RefreshToken, &tokens.refresh),
                    )
                    .with_access_expires_at(expires_at(tokens.expires_in))
                    .with_token_generation(next.generation);
                let update = if tokens.scope.is_empty() {
                    update
                } else {
                    update.with_scope(tokens.scope)
                };
                if self.update_tokens(&grant, update).await? {
                    Ok((tokens.access, next))
                } else {
                    Err(Down::Unreachable.into())
                }
            }
            Err(OauthError::Refused) => Err(self.require_reauth(&grant).await),
            Err(OauthError::Unreachable | OauthError::NotBudget(_)) => {
                Err(Down::Unreachable.into())
            }
        }
    }

    /// Calls `/api/v1/{rel}` as `live`. A 401 refreshes once and retries; a second 401 means the
    /// grant is gone. Every other status comes back as the reply.
    async fn send(
        &self,
        live: &Live,
        method: Method,
        rel: &str,
        headers: Vec<(&'static str, String)>,
        body: Option<Value>,
    ) -> Result<Reply, Fail> {
        // Boxed: these futures are large, and handlers nest several.
        Box::pin(self.send_now(live, method, rel, headers, body)).await
    }

    async fn send_now(
        &self,
        live: &Live,
        method: Method,
        rel: &str,
        headers: Vec<(&'static str, String)>,
        body: Option<Value>,
    ) -> Result<Reply, Fail> {
        let (token, grant) = self.token(live).await?;
        let url = format!("{}/api/v1/{rel}", live.conn.base_url);
        let attempt = |token: String| {
            let mut headers = headers.clone();
            headers.push(("authorization", format!("Bearer {token}")));
            self.0
                .http
                .send(method, url.clone(), headers, body.clone().map(Body::Json))
        };
        let reply = attempt(token).await.map_err(Down::from)?;
        if reply.status != 401 {
            return Ok(reply);
        }
        let (token, grant) = self.refresh_after(grant).await?;
        let reply = attempt(token).await.map_err(Down::from)?;
        if reply.status == 401 {
            return Err(self.require_reauth(&grant).await);
        }
        Ok(reply)
    }

    /// A read that gives up in time to say the budget can't be reached.
    async fn in_time<T>(&self, read: impl Future<Output = Result<T, Fail>>) -> Result<T, Fail> {
        tokio::time::timeout(self.0.config.answer_within, read)
            .await
            .unwrap_or_else(|_| Err(Down::Unreachable.into()))
    }

    /// A GET through the cache. `key` names the cached entry; `rel` is below `/api/v1/`.
    async fn fetch(&self, key: String, rel: String, refresh: bool) -> Result<Fetched, Fail> {
        self.in_time(Box::pin(self.fetch_now(key, rel, refresh)))
            .await
    }

    async fn fetch_now(&self, key: String, rel: String, refresh: bool) -> Result<Fetched, Fail> {
        // Even a fresh cached answer needs a connection that still works.
        let live = self.live().await?;
        let cache = &self.0.cache;
        if refresh {
            cache.clear();
        }
        let generation = cache.generation();
        let cached = cache.get(&key);
        if let Some(entry) = cached.as_ref().filter(|entry| cache.is_fresh(&key, entry)) {
            return Ok(Fetched {
                body: entry.body.clone(),
                revision: entry.revision,
                fetched_at: entry.fetched_at.clone(),
                source: "cache",
            });
        }
        let headers = cached
            .as_ref()
            .and_then(|entry| entry.etag.clone())
            .map(|etag| vec![("if-none-match", etag)])
            .unwrap_or_default();
        let reply = self.send(&live, Method::Get, &rel, headers, None).await?;
        let (body, revision, source) = match (reply.status, cached) {
            (304, Some(entry)) => (entry.body, reply.revision.or(entry.revision), "revalidated"),
            (200..=299, _) => (reply.body.clone(), reply.revision, "live"),
            _ => {
                return Err(match Down::from_reply(&reply) {
                    Some(down) => down.into(),
                    None => Fail::Upstream(reply),
                });
            }
        };
        let fetched_at = now();
        cache.put(
            key,
            Cached {
                etag: reply.etag,
                revision,
                body: body.clone(),
                fetched: Instant::now(),
                fetched_at: fetched_at.clone(),
            },
            generation,
        );
        Ok(Fetched {
            body,
            revision,
            fetched_at,
            source,
        })
    }

    /// A budget-scoped read: `path` below `/budgets/{budgetId}/`, still encoded.
    pub async fn read(
        &self,
        path: &str,
        query: Option<&str>,
        refresh: bool,
    ) -> Result<(String, Fetched), Fail> {
        let budget = self.budget_id().await?;
        let tail = match query.filter(|q| !q.is_empty()) {
            Some(query) => format!("{path}?{query}"),
            None => path.to_owned(),
        };
        let fetched = self
            .fetch(
                format!("{budget}/{tail}"),
                format!("budgets/{}/{tail}", encode(&budget)),
                refresh,
            )
            .await?;
        Ok((budget, fetched))
    }

    /// Every budget the owner can reach (`GET /api/v1/budgets`).
    async fn budgets(&self, refresh: bool) -> Result<Fetched, Fail> {
        self.fetch("budgets".into(), "budgets".into(), refresh)
            .await
    }

    /// What's left in the grocery categories this month, or `None` when it isn't known (not
    /// connected, unreachable, or no grocery categories chosen).
    pub async fn groceries_left(&self) -> Option<i64> {
        let categories = self.connection().await.ok()??.grocery_category_ids;
        if categories.is_empty() {
            return None;
        }
        let (_, month) = self.read("months/current", None, false).await.ok()?;
        let mut left = None;
        for group in month.body["groups"].as_array()? {
            for category in group["categories"].as_array()? {
                if categories.iter().any(|id| category["id"] == id.as_str()) {
                    left = Some(left.unwrap_or(0) + category["availableMilliunits"].as_i64()?);
                }
            }
        }
        left
    }

    /// Sends what's waiting every `replay_every` while the server runs.
    pub fn spawn_replay(&self) {
        let money = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(money.0.config.replay_every).await;
                if let Err(error) = outbox::drain(&money).await {
                    eprintln!("money: outbox replay storage error: {error}");
                }
            }
        });
    }
}

// ---- Routes ----

pub fn routes(money: Money) -> Router {
    Router::new()
        .route("/status", get(status))
        .route("/budgets", get(list_budgets))
        .route("/connection", put(settings).delete(disconnect))
        .route("/connection/start", post(start))
        .route("/connection/callback", post(callback))
        .route("/budget/{*path}", any(outbox::proxy))
        .route("/outbox", get(outbox::list))
        .route("/outbox/sync", post(outbox::sync))
        .route("/outbox/{id}", delete(outbox::discard))
        .route("/outbox/{id}/restore", post(outbox::restore))
        .route("/outbox/{id}/details", put(outbox::complete))
        .route("/cash", post(outbox::add_cash))
        .route("/groceries", get(groceries::list))
        .route(
            "/groceries/{transaction_id}/prices",
            post(groceries::log_prices),
        )
        .route(
            "/groceries/{transaction_id}/skip",
            put(groceries::skip).delete(groceries::unskip),
        )
        .with_state(money)
}

fn scopes(conn: &SelectBudgetConnection) -> Vec<&str> {
    conn.scope.split_whitespace().collect()
}

/// The connection as the owner sees it, checked live against ynab-rs (or its 30 s cache).
async fn status_body(money: &Money, refresh: bool) -> Result<Value, Fail> {
    let counts = outbox::counts(money).await?;
    let configured = money.base_url();
    let conn = money.connection().await?;
    let mut body = json!({
        "configured": configured.is_some(),
        "baseUrl": configured,
        "budget": null,
        "budgets": [],
        "scopes": [],
        "canWrite": false,
        "groceryCategoryIds": [],
        "connectedAt": null,
        "outbox": counts,
    });
    // Without an address an old connection is no use, so it isn't "expired": there is none.
    let Some(conn) = conn.filter(|_| configured.is_some()) else {
        let message = if configured.is_some() {
            "Connect your budget in Settings › Budget."
        } else {
            NO_ADDRESS
        };
        body["status"] = json!("notConnected");
        body["message"] = json!(message);
        return Ok(body);
    };
    body["scopes"] = json!(scopes(&conn));
    body["groceryCategoryIds"] = json!(conn.grocery_category_ids);
    body["connectedAt"] = json!(conn.connected_at);
    match money.budgets(refresh).await {
        Ok(fetched) => {
            let budgets = fetched.body["budgets"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            let chosen = conn.budget_id.as_ref().and_then(|id| {
                budgets
                    .iter()
                    .find(|budget| budget["budgetId"] == id.as_str())
                    .cloned()
            });
            body["status"] = json!(if chosen.is_some() {
                "connected"
            } else {
                "budgetNotChosen"
            });
            body["message"] = if chosen.is_some() {
                Value::Null
            } else {
                json!(Down::BudgetNotChosen.message())
            };
            body["canWrite"] = json!(
                scopes(&conn).contains(&"budget:write")
                    && chosen.as_ref().is_some_and(|b| b["role"] != "viewer")
            );
            body["budget"] = chosen.unwrap_or(Value::Null);
            body["budgets"] = json!(budgets);
            body["fetchedAt"] = json!(fetched.fetched_at);
            body["source"] = json!(fetched.source);
        }
        Err(Fail::Down(down)) => {
            body["status"] = json!(down.status());
            body["message"] = json!(down.message());
            body["checkedAt"] = json!(now());
        }
        Err(Fail::Upstream(reply)) => {
            body["status"] = json!("unreachable");
            body["message"] = json!(Down::Unreachable.message());
            body["error"] = reply.error();
        }
        Err(other) => return Err(other),
    }
    Ok(body)
}

#[derive(Deserialize)]
struct RefreshQuery {
    #[serde(default)]
    refresh: Option<String>,
}

impl RefreshQuery {
    fn wanted(&self) -> bool {
        matches!(self.refresh.as_deref(), Some("1" | "true"))
    }
}

async fn status(State(money): State<Money>, Query(query): Query<RefreshQuery>) -> Response {
    match status_body(&money, query.wanted()).await {
        Ok(body) => reply(StatusCode::OK, body),
        Err(fail) => fail.into_response(),
    }
}

async fn list_budgets(State(money): State<Money>, Query(query): Query<RefreshQuery>) -> Response {
    if let Err(fail) = money.live().await {
        return fail.into_response();
    }
    match money.budgets(query.wanted()).await {
        Ok(fetched) => {
            let revision = fetched.revision;
            let mut body = fetched.envelope("");
            body["budgetId"] = Value::Null;
            body["revision"] = json!(revision);
            reply(StatusCode::OK, body)
        }
        Err(fail) => fail.into_response(),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StartInput {
    /// Where ynab-rs sends the owner back: the web's `/money/connect/callback`.
    redirect_uri: String,
    /// Ask for `budget:write` as well as `budget:read`.
    #[serde(default = "yes")]
    allow_changes: bool,
}

fn yes() -> bool {
    true
}

async fn start(State(money): State<Money>, Json(input): Json<StartInput>) -> Response {
    match start_connect(&money, input).await {
        Ok(url) => reply(StatusCode::OK, json!({"authorizeUrl": url})),
        Err(fail) => fail.into_response(),
    }
}

fn not_budget(error: OauthError) -> Fail {
    match error {
        OauthError::Unreachable => Down::Unreachable.into(),
        OauthError::NotBudget(message) => {
            Fail::Invalid(StatusCode::BAD_GATEWAY, "notBudgetServer", message.into())
        }
        OauthError::Refused => Fail::Invalid(
            StatusCode::CONFLICT,
            "authorizationRefused",
            "Your budget didn't accept that sign-in. Start connecting again.".into(),
        ),
    }
}

fn key_unavailable(message: String) -> Fail {
    eprintln!("money: {message}");
    Fail::Invalid(StatusCode::CONFLICT, "keyUnavailable", message)
}

async fn start_connect(money: &Money, input: StartInput) -> Result<String, Fail> {
    let Some(base) = money.base_url() else {
        return Err(Fail::Invalid(
            StatusCode::CONFLICT,
            "notConfigured",
            "The budget address on your coach server is missing or isn't https. Correct it in the server's settings and restart it."
                .into(),
        ));
    };
    if !valid_redirect_uri(&input.redirect_uri) {
        return Err(invalid(
            "invalidRedirectUri",
            "redirectUri must be an absolute http(s) URL.",
        ));
    }
    let endpoints = oauth::discover(&money.0.http, &base)
        .await
        .map_err(not_budget)?;
    // The key file is made only once there is a budget to connect to.
    let vault = money
        .0
        .config
        .key
        .vault(true)
        .map_err(key_unavailable)?
        .ok_or_else(|| key_unavailable("No key to protect the budget connection.".into()))?;
    let (lookup_base, lookup_redirect) = (base.clone(), input.redirect_uri.clone());
    let known: Option<SelectBudgetOauthClient> = money
        .db()
        .read(move |tx, s| {
            let clients = s.budget_oauth_client;
            tx.select(())
                .from(clients)
                .r#where((
                    eq(clients.base_url, lookup_base),
                    eq(clients.redirect_uri, lookup_redirect),
                ))
                .get()
        })
        .await?;
    let client_id = match known {
        Some(client) => client.client_id,
        None => {
            let id = oauth::register(&money.0.http, &endpoints.registration, &input.redirect_uri)
                .await
                .map_err(not_budget)?;
            let (base, redirect, id_copy) = (base.clone(), input.redirect_uri.clone(), id.clone());
            money
                .db()
                .write(move |tx, s| {
                    tx.insert(s.budget_oauth_client)
                        .values([InsertBudgetOauthClient::new(base, redirect, id_copy)])
                        .on_conflict_do_nothing()
                        .execute()?;
                    Ok(())
                })
                .await?;
            id
        }
    };
    let scope = if input.allow_changes {
        "budget:read budget:write"
    } else {
        "budget:read"
    };
    let verifier = vault::random_token(32);
    let state = vault::random_token(32);
    let url = format!(
        "{}?response_type=code&client_id={}&redirect_uri={}&scope={}&state={}&code_challenge={}&code_challenge_method=S256",
        endpoints.authorization,
        encode(&client_id),
        encode(&input.redirect_uri),
        encode(scope),
        encode(&state),
        encode(&vault::pkce_challenge(&verifier)),
    );
    let expires = time_text(
        Timestamp::now()
            .saturating_add(SignedDuration::from_mins(AUTH_REQUEST_MINUTES))
            .unwrap_or(Timestamp::MAX),
    );
    let row = InsertBudgetAuthRequest::new(
        state,
        vault.seal(Purpose::PkceVerifier, &verifier),
        base,
        endpoints.token,
        client_id,
        input.redirect_uri,
        scope,
        expires,
    );
    money
        .db()
        .write(move |tx, s| {
            let requests = s.budget_auth_request;
            tx.delete(requests)
                .r#where(lt(requests.expires_at, now()))
                .execute()?;
            tx.insert(requests).values([row]).execute()?;
            Ok(())
        })
        .await?;
    Ok(url)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CallbackInput {
    code: String,
    state: String,
}

async fn callback(State(money): State<Money>, Json(input): Json<CallbackInput>) -> Response {
    match finish_connect(&money, input).await {
        Ok(()) => {
            let drain = money.clone();
            tokio::spawn(async move {
                let _ = outbox::drain(&drain).await;
            });
            status(State(money), Query(RefreshQuery { refresh: None })).await
        }
        Err(fail) => fail.into_response(),
    }
}

async fn finish_connect(money: &Money, input: CallbackInput) -> Result<(), Fail> {
    let expired = || {
        Fail::Invalid(
            StatusCode::CONFLICT,
            "authorizationExpired",
            "That sign-in expired or was already used. Start connecting again.".into(),
        )
    };
    if input.code.is_empty() || input.code.len() > 2000 {
        return Err(invalid(
            "invalidCode",
            "The sign-in answer is missing its code.",
        ));
    }
    let state = input.state.clone();
    // Single use: the pending request is gone whatever happens next.
    let request: Option<SelectBudgetAuthRequest> = money
        .db()
        .write(move |tx, s| {
            let requests = s.budget_auth_request;
            let row = tx
                .select(())
                .from(requests)
                .r#where(eq(requests.state, &state))
                .get()?;
            tx.delete(requests)
                .r#where(eq(requests.state, &state))
                .execute()?;
            Ok(row)
        })
        .await?;
    let Some(request) = request.filter(|r| r.expires_at > now()) else {
        return Err(expired());
    };
    if money.base_url().as_deref() != Some(request.base_url.as_str()) {
        return Err(expired());
    }
    let vault = money
        .0
        .config
        .key
        .vault(false)
        .map_err(key_unavailable)?
        .ok_or_else(|| {
            key_unavailable("The key protecting the budget connection is missing.".into())
        })?;
    let verifier = vault
        .open(Purpose::PkceVerifier, &request.verifier_sealed)
        .ok_or_else(expired)?;
    let tokens = oauth::exchange_code(
        &money.0.http,
        &request.token_endpoint,
        &request.client_id,
        &request.redirect_uri,
        &input.code,
        &verifier,
    )
    .await
    .map_err(not_budget)?;
    let connected_at = now();
    let stamp = connected_at.clone();
    let access = vault.seal(Purpose::AccessToken, &tokens.access);
    let refresh = vault.seal(Purpose::RefreshToken, &tokens.refresh);
    money
        .db()
        .write(move |tx, s| {
            let previous: Option<SelectBudgetConnection> =
                tx.select(()).from(s.budget_connection).get()?;
            // The choices stay when it is the same budget server.
            let (budget_id, grocery_category_ids) = previous
                .filter(|p| p.base_url == request.base_url)
                .map(|p| (p.budget_id, p.grocery_category_ids))
                .unwrap_or_default();
            let row = InsertBudgetConnection::new(
                request.base_url,
                request.token_endpoint,
                request.client_id,
                if tokens.scope.is_empty() {
                    request.scope
                } else {
                    tokens.scope
                },
                access,
                refresh,
                expires_at(tokens.expires_in),
                grocery_category_ids,
                stamp.clone(),
                stamp,
            )
            .with_id(1i64)
            .with_budget_id(nullable(budget_id));
            tx.delete(s.budget_connection).r#where(true).execute()?;
            tx.insert(s.budget_connection).values([row]).execute()?;
            Ok(())
        })
        .await?;
    money.0.cache.clear();
    if let Ok(fetched) = money.budgets(true).await {
        let text = |value: &Value| value.as_str().map(str::to_owned);
        if let Some(user) = text(&fetched.body["userId"]) {
            let update = UpdateBudgetConnection::default().with_user_id(set_nullable(Some(user)));
            money
                .update_connection(connected_at.clone(), update)
                .await?;
        }
        // With one budget, that's the one.
        if let Some([only]) = fetched.body["budgets"].as_array().map(Vec::as_slice)
            && let Some(id) = text(&only["budgetId"])
            && money
                .connection()
                .await?
                .is_some_and(|c| c.budget_id.is_none())
        {
            let update = UpdateBudgetConnection::default().with_budget_id(id);
            money.update_connection(connected_at, update).await?;
        }
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SettingsInput {
    #[serde(default)]
    budget_id: Option<String>,
    #[serde(default)]
    grocery_category_ids: Option<Vec<String>>,
}

async fn settings(State(money): State<Money>, Json(input): Json<SettingsInput>) -> Response {
    match save_settings(&money, input).await {
        Ok(()) => status(State(money), Query(RefreshQuery { refresh: None })).await,
        Err(fail) => fail.into_response(),
    }
}

async fn save_settings(money: &Money, input: SettingsInput) -> Result<(), Fail> {
    if input.budget_id.is_none() && input.grocery_category_ids.is_none() {
        return Err(invalid(
            "nothingToChange",
            "Send budgetId, groceryCategoryIds or both.",
        ));
    }
    let not_connected = || {
        Fail::Down(Down::NotConnected(
            "Connect your budget in Settings › Budget.".into(),
        ))
    };
    let connected_at = money
        .connection()
        .await?
        .ok_or_else(not_connected)?
        .connected_at;
    let mut update = UpdateBudgetConnection::default().with_updated_at(now());
    if let Some(budget) = input.budget_id {
        // Only a budget ynab-rs lists for this owner, checked live.
        money.live().await?;
        let budgets = money.budgets(true).await?;
        let listed = budgets.body["budgets"]
            .as_array()
            .is_some_and(|all| all.iter().any(|b| b["budgetId"] == budget.as_str()));
        if !listed {
            return Err(invalid("unknownBudget", "Choose one of your budgets."));
        }
        update = update.with_budget_id(set_nullable(Some(budget)));
    }
    if let Some(mut ids) = input.grocery_category_ids {
        ids.sort();
        ids.dedup();
        if ids.len() > 20
            || ids
                .iter()
                .any(|id| !(1..=200).contains(&id.len()) || id.chars().any(char::is_control))
        {
            return Err(invalid(
                "invalidCategories",
                "Choose up to 20 grocery categories.",
            ));
        }
        update = update.with_grocery_category_ids(ids);
    }
    if !money.update_connection(connected_at, update).await? {
        return Err(not_connected());
    }
    money.0.cache.clear();
    Ok(())
}

/// Forgets the tokens here. The grant itself is revoked in ynab-rs (Sign-in & recovery).
/// Writes waiting to sync stay and replay after reconnecting.
async fn disconnect(State(money): State<Money>) -> Response {
    let result = money
        .db()
        .write(|tx, s| {
            tx.delete(s.budget_connection).r#where(true).execute()?;
            tx.delete(s.budget_auth_request).r#where(true).execute()?;
            Ok(())
        })
        .await;
    money.0.cache.clear();
    match result {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => Fail::Storage(error).into_response(),
    }
}
