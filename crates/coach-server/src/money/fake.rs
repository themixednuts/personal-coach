//! A fake ynab-rs for the tests, answering with the golden fixtures from
//! `ynab-rs/conformance/api-v1` (copied into `fixtures/`). It covers OAuth (dynamic
//! registration, PKCE `S256`, refresh rotation where the previous refresh token stays valid
//! until its successor is first used), the cross-site form rule, ETags, `If-Match`, field
//! limits, Idempotency-Key replay (per user), 409 reasons, maintenance, slow and lost answers,
//! and being unreachable (every connection is dropped).

use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use axum::{
    Form, Json, Router,
    body::Bytes,
    extract::{Query, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::{any, get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};

use super::vault::pkce_challenge;

pub const BUDGET: &str = "household-budget";
/// The revision of a transaction, transfer or schedule nothing has changed yet.
const RECORD_REVISION: i64 = 7;

pub fn fixture(name: &str) -> Value {
    let text = match name {
        "accounts" => include_str!("fixtures/accounts.json"),
        "assignment" => include_str!("fixtures/assignment.json"),
        "bank-feeds" => include_str!("fixtures/bank-feeds.json"),
        "bank-item-unmatched" => include_str!("fixtures/bank-item-unmatched.json"),
        "bank-items" => include_str!("fixtures/bank-items.json"),
        "budgets" => include_str!("fixtures/budgets.json"),
        "error-command-conflict" => include_str!("fixtures/error-command-conflict.json"),
        "error-idempotency-key-required" => {
            include_str!("fixtures/error-idempotency-key-required.json")
        }
        "error-insufficient-scope" => include_str!("fixtures/error-insufficient-scope.json"),
        "error-maintenance" => include_str!("fixtures/error-maintenance.json"),
        "error-not-found" => include_str!("fixtures/error-not-found.json"),
        "error-reconciled-locked" => include_str!("fixtures/error-reconciled-locked.json"),
        "error-revision-conflict" => include_str!("fixtures/error-revision-conflict.json"),
        "error-unauthenticated" => include_str!("fixtures/error-unauthenticated.json"),
        "error-validation" => include_str!("fixtures/error-validation.json"),
        "month-activity" => include_str!("fixtures/month-activity.json"),
        "month" => include_str!("fixtures/month.json"),
        "move" => include_str!("fixtures/move.json"),
        "reconciliation" => include_str!("fixtures/reconciliation.json"),
        "register" => include_str!("fixtures/register.json"),
        "scheduled-transaction-created" => {
            include_str!("fixtures/scheduled-transaction-created.json")
        }
        "scheduled-transactions" => include_str!("fixtures/scheduled-transactions.json"),
        "spending-report" => include_str!("fixtures/spending-report.json"),
        "transaction-created" => include_str!("fixtures/transaction-created.json"),
        "transactions-by-category" => include_str!("fixtures/transactions-by-category.json"),
        "transfer-created" => include_str!("fixtures/transfer-created.json"),
        other => panic!("no fixture {other}"),
    };
    serde_json::from_str(text).unwrap()
}

pub const FIXTURES: &[&str] = &[
    "accounts",
    "assignment",
    "bank-feeds",
    "bank-item-unmatched",
    "bank-items",
    "budgets",
    "error-command-conflict",
    "error-idempotency-key-required",
    "error-insufficient-scope",
    "error-maintenance",
    "error-not-found",
    "error-reconciled-locked",
    "error-revision-conflict",
    "error-unauthenticated",
    "error-validation",
    "month-activity",
    "month",
    "move",
    "reconciliation",
    "register",
    "scheduled-transaction-created",
    "scheduled-transactions",
    "spending-report",
    "transaction-created",
    "transactions-by-category",
    "transfer-created",
];

/// The recorded response of a fixture: (status, body).
pub fn response(name: &str) -> (u16, Value) {
    let fixture = fixture(name);
    let status = fixture["response"]["status"].as_u64().unwrap() as u16;
    (status, fixture["response"]["body"].clone())
}

/// A 409 for each `details.reason` ynab-rs documents. Three are recorded fixtures; the rest
/// follow the documented code for the reason (docs/budget-api.md, "Errors").
pub fn conflict(reason: &str) -> Value {
    match reason {
        "revision_changed" => response("error-revision-conflict").1,
        "reconciled" => response("error-reconciled-locked").1,
        "idempotency_key_reused" => response("error-command-conflict").1,
        other => {
            let code = match other {
                "bank_import_matched" => "revision_conflict",
                "occurrence_changed" => "occurrence_conflict",
                "lifecycle" => "lifecycle_conflict",
                "balance_mismatch" => "reconciliation_mismatch",
                "bank_feed_changed" => "bank_feed_conflict",
                _ => panic!("unknown reason {other}"),
            };
            json!({"error": {"code": code, "message": format!("Refused: {other}."), "retryable": false, "details": {"reason": other, "scope": "budget", "id": null}}})
        }
    }
}

/// The same error in other words.
fn saying(mut error: Value, message: &str) -> Value {
    error["error"]["message"] = json!(message);
    error
}

pub const REASONS: &[&str] = &[
    "revision_changed",
    "bank_import_matched",
    "reconciled",
    "occurrence_changed",
    "idempotency_key_reused",
    "lifecycle",
    "balance_mismatch",
    "bank_feed_changed",
];

#[derive(Default)]
pub struct FakeState {
    pub base: String,
    pub maintenance: bool,
    /// Refresh tokens are refused (the grant was revoked).
    pub revoked: bool,
    pub refresh_calls: usize,
    pub registrations: usize,
    /// Who signs in on the consent page. Idempotency-Keys belong to this user.
    pub user: String,
    /// How long the next API request, or token request, takes to answer.
    pub api_delay: Option<Duration>,
    pub token_delay: Option<Duration>,
    /// The next write is applied, but its answer never arrives.
    pub lose_answer: bool,
    /// Every request is refused with `403`, before its key is looked at.
    pub access_refused: bool,
    codes: HashMap<String, (String, String, String, String)>,
    /// Each access token: whether it works, and whose it is.
    access: HashMap<String, (bool, String)>,
    /// The refresh tokens that work now, with their grant and user: each grant's last one used
    /// and its successor.
    refresh_valid: Vec<(String, usize, String)>,
    pub refresh_seen: Vec<String>,
    issued: usize,
    pub revision: i64,
    /// The revision each changed record was left at, by kind and id.
    pub records: HashMap<String, i64>,
    /// Bank activity, as `GET bank-items` lists it.
    pub bank_items: Vec<Value>,
    /// Why each of these accounts can't be closed, in ynab-rs's words.
    pub kept_open: HashMap<String, &'static str>,
    /// What is set aside for a card or a loan: no entry can be filed under it.
    pub payment_categories: Vec<&'static str>,
    /// What each category has assigned, by month and category.
    pub assigned: HashMap<(String, String), i64>,
    /// What happens to the next new writes, in order: refused (`409 <reason>`, `403`, `404`,
    /// `422`), turned away (`503`), never applied nor answered (`dropped`), applied but never
    /// answered (`lost`), handled after a bank sync landed (`bank sync`), or `ok`.
    pub next_write: VecDeque<&'static str>,
    /// By user and key: the request, and the answer with the revision it committed.
    receipts: HashMap<(String, String), (String, u16, Value, i64)>,
    /// Every write received, applied or not: (Idempotency-Key, If-Match, body).
    pub writes: Vec<(String, Option<String>, Value)>,
    /// Writes applied, in order: (method, path, Idempotency-Key, If-Match).
    pub applied: Vec<(String, String, String, Option<String>)>,
    /// Every API request: (method, path and query, If-None-Match).
    pub requests: Vec<(String, String, Option<String>)>,
    pub authorization_headers: Vec<String>,
}

impl FakeState {
    /// A bank sync commits a budget revision of its own.
    pub fn bank_sync(&mut self) {
        self.revision += 1;
    }

    /// Answers a question about bank activity as ynab-rs does (docs/budget-api.md, "Bank feeds and
    /// the review queue"): the receipt, or why not.
    fn answer_bank_item(
        &mut self,
        id: &str,
        action: &str,
        sent: &Value,
    ) -> Result<Value, (u16, Value)> {
        let changed = |message: &str| (409, saying(conflict("bank_feed_changed"), message));
        let Some(item) = self.bank_items.iter_mut().find(|i| i["itemId"] == id) else {
            return Err(response("error-not-found"));
        };
        let posted = item["state"] == "posted";
        let matched = !item["transactionId"].is_null();
        let undecided = item["reviewRequired"] == true;
        let (transaction, kind, review) = match action {
            "match" => {
                let target = &sent["transactionId"];
                let kept = matched && item["transactionId"] == *target;
                let candidate = item["matchCandidates"].as_array().and_then(|candidates| {
                    candidates
                        .iter()
                        .find(|one| one["transactionId"] == *target)
                });
                // The amount it was held for is the same purchase, but which amount is right is
                // still to be said.
                let other_amount = match candidate {
                    _ if kept => false,
                    Some(one) => one["amountMilliunits"] != item["amountMilliunits"],
                    None => {
                        let message =
                            "Choose a transaction in the same account for the same amount.";
                        return Err((422, saying(response("error-validation").1, message)));
                    }
                };
                (target.clone(), "manual", posted && other_amount)
            }
            "add" if !posted => return Err(changed("That bank activity hasn't settled.")),
            "add" | "leave-out" if matched => {
                return Err(changed("That bank activity is in your Budget already."));
            }
            "add" => (json!(format!("bank:{id}")), "imported", false),
            "leave-out" if !(posted && undecided) => {
                return Err(changed(
                    "That bank activity isn't waiting for an answer any more.",
                ));
            }
            "leave-out" => (Value::Null, "ignored", false),
            "unmatch" if !matched => return Err(changed("That bank activity is not matched.")),
            "unmatch" => {
                let kind = if item["state"] == "pending" {
                    "none"
                } else {
                    "ignored"
                };
                (Value::Null, kind, posted)
            }
            _ => return Err(response("error-not-found")),
        };
        item["transactionId"] = transaction.clone();
        item["matchKind"] = json!(kind);
        item["reviewRequired"] = json!(review);
        let mut receipt = response("bank-item-unmatched").1;
        receipt["itemId"] = json!(id);
        receipt["operation"] = json!(action);
        receipt["transactionId"] = transaction;
        receipt["matchKind"] = json!(kind);
        receipt["previousBudgetRevision"] = json!(self.revision);
        receipt["budgetRevision"] = json!(self.revision + 1);
        Ok(receipt)
    }

    /// Why ynab-rs refuses this change for what it is, whatever revision it was made for.
    fn forbids(&self, rest: &str, sent: &Value) -> Option<(u16, Value)> {
        let account = rest
            .strip_prefix("accounts/")
            .filter(|_| sent["status"] == "closed");
        if let Some(why) = account.and_then(|account| self.kept_open.get(account)) {
            return Some((409, saying(conflict("lifecycle"), why)));
        }
        let lines = sent["splitLines"].as_array().into_iter().flatten();
        let mut filed = lines.chain([sent]).map(|line| &line["categoryId"]);
        let entry = ["transactions", "scheduled-transactions"]
            .iter()
            .any(|kind| rest.split('/').next() == Some(kind));
        if entry && filed.any(|id| self.payment_categories.iter().any(|one| id == one)) {
            let message = "“Visa” is the money you set aside to pay that card. To pay it, use Move money, from a cash account to the card.";
            return Some((422, saying(response("error-validation").1, message)));
        }
        None
    }

    /// Moves the Assigned figures as ynab-rs does, and says so in the receipt: an assigned
    /// figure is applied as the change from the one before it.
    fn plan(&mut self, rest: &str, sent: &Value, receipt: &mut Value) {
        let Some((month, change)) = rest
            .strip_prefix("months/")
            .and_then(|rest| rest.split_once('/'))
        else {
            return;
        };
        let before = sent["previousAssignedMilliunits"].as_i64().unwrap_or(0);
        let mut assign = |category: &Value, by: i64| {
            let category = category.as_str()?.to_owned();
            let figure = self.assigned.entry((month.to_owned(), category));
            let figure = figure.or_insert(before);
            *figure += by;
            Some(*figure)
        };
        let amount = sent["amountMilliunits"].as_i64();
        receipt["month"] = json!(month);
        match change {
            "assignments" => {
                let figure = |key: &str| sent[key].as_i64().unwrap_or(0);
                let by = amount.unwrap_or_else(|| {
                    figure("assignedMilliunits") - figure("previousAssignedMilliunits")
                });
                receipt["categoryId"] = sent["categoryId"].clone();
                receipt["amountMilliunits"] = json!(by);
                receipt["categoryAssignedMilliunits"] = json!(assign(&sent["categoryId"], by));
            }
            "moves" => {
                let by = amount.unwrap_or(0);
                let (from, to) = (&sent["fromCategoryId"], &sent["toCategoryId"]);
                receipt["fromCategoryId"] = from.clone();
                receipt["toCategoryId"] = to.clone();
                receipt["amountMilliunits"] = json!(by);
                receipt["fromCategoryAssignedMilliunits"] = json!(assign(from, -by));
                receipt["toCategoryAssignedMilliunits"] = json!(assign(to, by));
            }
            // Auto-assign: $25 to groceries.
            _ => {
                let groceries = json!("api-groceries");
                assign(&groceries, 25_000);
                receipt["moves"] = json!([{"categoryId": groceries, "amountMilliunits": 25_000}]);
            }
        }
    }
}

#[derive(Clone)]
pub struct Fake {
    pub base: String,
    pub state: Arc<Mutex<FakeState>>,
    down: Arc<AtomicBool>,
}

struct Dropping {
    inner: TcpListener,
    down: Arc<AtomicBool>,
}

impl axum::serve::Listener for Dropping {
    type Io = TcpStream;
    type Addr = std::net::SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            if let Ok((stream, addr)) = self.inner.accept().await {
                if self.down.load(Ordering::SeqCst) {
                    drop(stream);
                    continue;
                }
                return (stream, addr);
            }
        }
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        self.inner.local_addr()
    }
}

impl Fake {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let state = Arc::new(Mutex::new(FakeState {
            base: base.clone(),
            revision: 7,
            user: "owner-user".into(),
            bank_items: response("bank-items").1["items"]
                .as_array()
                .unwrap()
                .clone(),
            ..FakeState::default()
        }));
        let down = Arc::new(AtomicBool::new(false));
        let app = Router::new()
            .route(
                "/.well-known/oauth-authorization-server",
                get(server_metadata),
            )
            .route(
                "/.well-known/oauth-protected-resource/api/v1",
                get(resource_metadata),
            )
            .route("/oauth/register", post(register))
            .route("/oauth/token", post(token))
            .route("/api/v1/{*rest}", any(api))
            .layer(axum::middleware::from_fn_with_state(
                state.clone(),
                cross_site,
            ))
            .layer(axum::middleware::map_response(
                |mut response: Response| async move {
                    // No pooled connections: "down" must reach every request.
                    response
                        .headers_mut()
                        .insert(header::CONNECTION, HeaderValue::from_static("close"));
                    response
                },
            ))
            .with_state(state.clone());
        let listener = Dropping {
            inner: listener,
            down: down.clone(),
        };
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self { base, state, down }
    }

    pub fn set_down(&self, down: bool) {
        self.down.store(down, Ordering::SeqCst);
    }

    pub fn state(&self) -> std::sync::MutexGuard<'_, FakeState> {
        self.state.lock().unwrap()
    }

    /// What `/authorize` does once the owner approves: checks the request and returns the code
    /// sent back to the redirect URI.
    pub fn approve(&self, authorize_url: &str) -> (String, String) {
        let (path, query) = authorize_url.split_once('?').unwrap();
        assert_eq!(path, format!("{}/authorize", self.base));
        let params: HashMap<String, String> = query
            .split('&')
            .map(|pair| {
                let (k, v) = pair.split_once('=').unwrap();
                (k.to_owned(), percent_decode(v))
            })
            .collect();
        assert_eq!(params["response_type"], "code");
        assert_eq!(params["code_challenge_method"], "S256");
        let mut state = self.state();
        state.issued += 1;
        let code = format!("code-{}", state.issued);
        state.codes.insert(
            code.clone(),
            (
                params["client_id"].clone(),
                params["redirect_uri"].clone(),
                params["code_challenge"].clone(),
                params["scope"].clone(),
            ),
        );
        (code, params["state"].clone())
    }

    /// Whose access token an `Authorization` header carried.
    pub fn user_of(&self, authorization: &str) -> String {
        let token = authorization.strip_prefix("Bearer ").unwrap();
        self.state().access[token].1.clone()
    }

    /// Every access token stops working (as after an hour).
    pub fn expire_access_tokens(&self) {
        for (valid, _) in self.state().access.values_mut() {
            *valid = false;
        }
    }
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            out.push(u8::from_str_radix(&text[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

type Shared = State<Arc<Mutex<FakeState>>>;

async fn server_metadata(State(state): Shared) -> Json<Value> {
    let base = state.lock().unwrap().base.clone();
    Json(json!({
        "issuer": base,
        "authorization_endpoint": format!("{base}/authorize"),
        "token_endpoint": format!("{base}/oauth/token"),
        "registration_endpoint": format!("{base}/oauth/register"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "scopes_supported": ["budget:read", "budget:write"],
    }))
}

async fn resource_metadata(State(state): Shared) -> Json<Value> {
    let base = state.lock().unwrap().base.clone();
    Json(json!({
        "resource": format!("{base}/api/v1"),
        "authorization_servers": [base],
        "scopes_supported": ["budget:read", "budget:write"],
        "bearer_methods_supported": ["header"],
        "resource_name": "Budget API",
    }))
}

async fn register(State(state): Shared, Json(body): Json<Value>) -> Response {
    assert_eq!(body["token_endpoint_auth_method"], "none");
    assert_eq!(body["client_name"], "Personal Coach");
    let mut state = state.lock().unwrap();
    state.registrations += 1;
    (
        StatusCode::CREATED,
        Json(json!({"client_id": format!("client-{}", state.registrations), "redirect_uris": body["redirect_uris"]})),
    )
        .into_response()
}

#[derive(Deserialize)]
struct TokenForm {
    grant_type: String,
    client_id: String,
    redirect_uri: Option<String>,
    code: Option<String>,
    code_verifier: Option<String>,
    refresh_token: Option<String>,
}

fn invalid_grant() -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({"error": "invalid_grant"})),
    )
        .into_response()
}

fn issue(state: &mut FakeState, scope: &str, grant: usize, user: String) -> Response {
    state.issued += 1;
    let access = format!("access-{}", state.issued);
    let refresh = format!("refresh-{}", state.issued);
    state.access.insert(access.clone(), (true, user.clone()));
    state.refresh_valid.push((refresh.clone(), grant, user));
    Json(json!({
        "token_type": "Bearer",
        "access_token": access,
        "refresh_token": refresh,
        "expires_in": 3600,
        "scope": scope,
    }))
    .into_response()
}

async fn token(State(state): Shared, Form(form): Form<TokenForm>) -> Response {
    let delay = state.lock().unwrap().token_delay.take();
    if let Some(delay) = delay {
        tokio::time::sleep(delay).await;
    }
    let mut state = state.lock().unwrap();
    match form.grant_type.as_str() {
        "authorization_code" => {
            let Some((client, redirect, challenge, scope)) =
                form.code.as_ref().and_then(|code| state.codes.remove(code))
            else {
                return invalid_grant();
            };
            let verifier = form.code_verifier.unwrap_or_default();
            if client != form.client_id
                || Some(redirect) != form.redirect_uri
                || pkce_challenge(&verifier) != challenge
            {
                return invalid_grant();
            }
            let (grant, user) = (state.issued, state.user.clone());
            issue(&mut state, &scope, grant, user)
        }
        "refresh_token" => {
            state.refresh_calls += 1;
            let used = form.refresh_token.unwrap_or_default();
            state.refresh_seen.push(used.clone());
            let found = state
                .refresh_valid
                .iter()
                .find(|(token, _, _)| *token == used);
            let Some((_, grant, user)) = found.filter(|_| !state.revoked).cloned() else {
                return invalid_grant();
            };
            // Using a token retires the one before it; it and its successor stay valid.
            state
                .refresh_valid
                .retain(|(token, of, _)| *of != grant || *token == used);
            issue(&mut state, "budget:read budget:write", grant, user)
        }
        _ => invalid_grant(),
    }
}

fn api_reply(status: u16, body: Value, revision: Option<i64>) -> Response {
    let mut response = (StatusCode::from_u16(status).unwrap(), Json(body)).into_response();
    if let Some(revision) = revision {
        let headers = response.headers_mut();
        headers.insert(
            "x-budget-revision",
            HeaderValue::from_str(&revision.to_string()).unwrap(),
        );
        headers.insert(
            header::ETAG,
            HeaderValue::from_str(&format!("\"rev-{revision}\"")).unwrap(),
        );
    }
    response
}

async fn api(
    State(state): Shared,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    let delay = state.lock().unwrap().api_delay.take();
    let attention = query.get("attention").map_or("review", String::as_str);
    let answer = answer(
        &mut state.lock().unwrap(),
        (&method, &uri, attention),
        &headers,
        &body,
    );
    if let Some(delay) = delay {
        tokio::time::sleep(delay).await;
    }
    answer
}

/// An answer that breaks off before its body: the change is in, and nobody hears about it.
fn unanswered() -> Response {
    let broken = futures_util::stream::once(async {
        Err::<Bytes, _>(std::io::Error::other("the connection broke"))
    });
    Response::new(axum::body::Body::from_stream(broken))
}

/// ynab-rs's cross-site form rule (`src/lib/server/http/cross-site.ts`).
async fn cross_site(
    State(state): Shared,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let text = |headers: &HeaderMap, name: &str| {
        let value = headers.get(name).and_then(|v| v.to_str().ok());
        value.unwrap_or("").to_owned()
    };
    let media = text(request.headers(), "content-type");
    let media = media.split(';').next().unwrap_or("").trim().to_lowercase();
    let form = [
        "",
        "application/x-www-form-urlencoded",
        "multipart/form-data",
        "text/plain",
    ]
    .contains(&media.as_str());
    let path = request.uri().path().to_owned();
    let sessionless = matches!(path.as_str(), "/oauth/token" | "/oauth/register" | "/mcp")
        || path.starts_with("/api/v1/");
    let ours = text(request.headers(), "origin") == state.lock().unwrap().base;
    if request.method() != Method::GET && form && !ours && !sessionless {
        return StatusCode::FORBIDDEN.into_response();
    }
    next.run(request).await
}

/// Which revision a write's `If-Match` is checked against.
#[derive(PartialEq)]
enum Checked {
    /// Only a new transaction or transfer: it can't overwrite anything.
    Nothing,
    Budget,
    /// The transaction, transfer or schedule it changes.
    Record,
}

fn checked(method: &Method, rest: &str) -> Checked {
    let one_record = ["transactions/", "transfers/", "scheduled-transactions/"]
        .iter()
        .any(|kind| rest.starts_with(kind));
    match rest {
        "transactions" | "transfers" if method == Method::POST => Checked::Nothing,
        _ if one_record => Checked::Record,
        _ => Checked::Budget,
    }
}

/// `"rev-<n>"`, with anything after a dot (a read's own tag) ignored.
fn revision_of(tag: &str) -> Option<i64> {
    let tag = tag.strip_prefix("W/").unwrap_or(tag);
    let tag = tag.strip_prefix("\"rev-")?.strip_suffix('"')?;
    tag.split('.').next()?.parse().ok().filter(|n| *n > 0)
}

/// ynab-rs's field limits, and the fields a `PATCH` must not leave out.
fn valid(method: &Method, rest: &str, body: &Value) -> bool {
    let within = |key: &str, max: usize| match body.get(key) {
        None | Some(Value::Null) => true,
        Some(value) => value
            .as_str()
            .is_some_and(|text| text.chars().count() <= max),
    };
    let present = |keys: &[&str]| keys.iter().all(|key| body.get(*key).is_some());
    let filled = |key: &str| body[key].as_str().is_some_and(|text| !text.is_empty());
    let kept = match rest.split('/').collect::<Vec<_>>()[..] {
        ["transactions", _] => present(&["date", "payee", "memo", "clearedStatus"]),
        ["transfers", _] => present(&["date", "memo", "fromClearedStatus", "toClearedStatus"]),
        ["scheduled-transactions", _] => present(&["memo", "clearedStatus", "interval"]),
        _ => true,
    };
    within("payee", 100)
        && within("memo", 500)
        && within("name", 80)
        && (rest != "transactions" || (filled("accountId") && filled("payee")))
        && (method != Method::PATCH || kept)
}

fn answer(
    state: &mut FakeState,
    (method, uri, attention): (&Method, &Uri, &str),
    headers: &HeaderMap,
    body: &Bytes,
) -> Response {
    let path = uri.path().trim_start_matches("/api/v1/").to_owned();
    let path_and_query = uri
        .path_and_query()
        .map(|p| p.to_string())
        .unwrap_or_default();
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    state.requests.push((
        method.to_string(),
        path_and_query.clone(),
        header("if-none-match"),
    ));
    let auth = header("authorization").unwrap_or_default();
    state.authorization_headers.push(auth.clone());
    let token = auth.strip_prefix("Bearer ").unwrap_or("");
    let Some((true, user)) = state.access.get(token).cloned() else {
        let (status, body) = response("error-unauthenticated");
        return api_reply(status, body, None);
    };
    if state.maintenance {
        let (status, body) = response("error-maintenance");
        let mut response = api_reply(status, body, None);
        response
            .headers_mut()
            .insert(header::RETRY_AFTER, HeaderValue::from_static("60"));
        return response;
    }
    if state.access_refused {
        let (status, body) = response("error-insufficient-scope");
        return api_reply(status, body, None);
    }
    let revision = state.revision;
    let scoped = path.strip_prefix(&format!("budgets/{BUDGET}/"));
    if method == Method::GET {
        let name = match (path.as_str(), scoped) {
            ("budgets", _) => "budgets",
            (_, Some(rest)) if rest.starts_with("months/") && rest.ends_with("/activity") => {
                "month-activity"
            }
            (_, Some(rest)) if rest.starts_with("months/") => "month",
            (_, Some("accounts")) => "accounts",
            (_, Some("transactions")) => "transactions-by-category",
            (_, Some("scheduled-transactions")) => "scheduled-transactions",
            (_, Some("bank-feeds")) => "bank-feeds",
            (_, Some("bank-items")) => "bank-items",
            (_, Some("reports/spending")) => "spending-report",
            (_, Some(rest)) if rest.ends_with("/register") => "register",
            _ => "error-not-found",
        };
        if name != "budgets" && name != "error-not-found" {
            if header("if-none-match").as_deref() == Some(format!("\"rev-{revision}\"").as_str()) {
                return api_reply(304, Value::Null, Some(revision));
            }
            let (status, mut body) = response(name);
            if name == "bank-items" {
                let items = state.bank_items.iter().filter(|item| match attention {
                    "review" => item["reviewRequired"] == true,
                    "pending" => item["state"] == "pending",
                    _ => true,
                });
                body["items"] = items.cloned().collect();
            }
            if let Some(object) = body.as_object_mut().filter(|o| o.contains_key("revision")) {
                object.insert("revision".into(), json!(revision));
            }
            return api_reply(status, body, Some(revision));
        }
        let (status, mut body) = response(name);
        if name == "budgets" {
            body["userId"] = json!(user);
        }
        return api_reply(status, body, None);
    }
    // Writes.
    let Some(key) = header("idempotency-key") else {
        let (status, body) = response("error-idempotency-key-required");
        return api_reply(status, body, None);
    };
    let rest = scoped.unwrap_or("");
    let sent: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    if !valid(method, rest, &sent) {
        let (status, body) = response("error-validation");
        return api_reply(status, body, None);
    }
    let prepared = header("if-match").map(|tag| revision_of(&tag));
    if prepared == Some(None) {
        let (status, body) = response("error-validation");
        return api_reply(status, body, None);
    }
    if prepared.is_none() && checked(method, rest) != Checked::Nothing {
        return api_reply(
            428,
            json!({"error": {"code": "revision_required", "message": "Send If-Match.", "retryable": false}}),
            None,
        );
    }
    state
        .writes
        .push((key.clone(), header("if-match"), sent.clone()));
    let key = (user, key);
    let request = format!("{method} {path} {}", String::from_utf8_lossy(body));
    if let Some((earlier, status, body, committed)) = state.receipts.get(&key).cloned() {
        return if earlier == request {
            // The revision it committed, whatever has happened since.
            api_reply(status, body, Some(committed))
        } else {
            api_reply(409, conflict("idempotency_key_reused"), None)
        };
    }
    let mut next = state.next_write.pop_front();
    if next == Some("503") {
        let (status, body) = response("error-maintenance");
        return api_reply(status, body, None);
    }
    if next == Some("bank sync") {
        state.bank_sync();
    }
    if next == Some("dropped") {
        return unanswered();
    }
    let lost = next == Some("lost");
    next = next.filter(|next| !matches!(*next, "ok" | "lost" | "bank sync"));
    let revision = state.revision;
    let record = rest.split('/').take(2).collect::<Vec<_>>().join("/");
    let current = match checked(method, rest) {
        Checked::Nothing => None,
        Checked::Budget => Some(revision),
        Checked::Record => Some(*state.records.get(&record).unwrap_or(&RECORD_REVISION)),
    };
    let stale = current.is_some() && prepared != Some(current);
    let (status, body) = match next {
        Some("403") => response("error-insufficient-scope"),
        Some("404") => response("error-not-found"),
        Some("422") => response("error-validation"),
        Some(reason) => (409, conflict(reason.trim_start_matches("409 "))),
        None if stale => (409, conflict("revision_changed")),
        None if sent["assignedMilliunits"] != Value::Null
            && sent["assignedMilliunits"] == sent["previousAssignedMilliunits"] =>
        {
            response("error-validation")
        }
        None => {
            let bank_item = rest
                .strip_prefix("bank-items/")
                .and_then(|rest| rest.split_once('/'));
            let outcome = match (state.forbids(rest, &sent), bank_item) {
                (Some(refusal), _) => Err(refusal),
                (None, Some((id, action))) => state
                    .answer_bank_item(&percent_decode(id), action, &sent)
                    .map(Some),
                (None, None) => Ok(None),
            };
            let bank_receipt = match outcome {
                Ok(receipt) => receipt,
                Err((status, body)) => return api_reply(status, body, Some(revision)),
            };
            state.revision += 1;
            state.records.insert(record, state.revision);
            state.applied.push((
                method.to_string(),
                path.clone(),
                key.1.clone(),
                header("if-match"),
            ));
            let name = match rest {
                "transactions" => "transaction-created",
                "transfers" => "transfer-created",
                rest if rest.ends_with("/assignments") => "assignment",
                rest if rest.ends_with("/moves") => "move",
                _ => "assignment",
            };
            let (status, mut body) = match bank_receipt {
                Some(receipt) => (200, receipt),
                None => response(name),
            };
            body["revision"] = json!(state.revision);
            match checked(method, rest) {
                Checked::Record if rest.starts_with("scheduled-transactions/") => {
                    body["previousScheduleRevision"] = json!(current);
                }
                // The record's own revision, not the budget's.
                Checked::Record => body["previousRevision"] = json!(current),
                Checked::Budget | Checked::Nothing => state.plan(rest, &sent, &mut body),
            }
            // Only applied changes are remembered: a refused key may be sent again, corrected.
            let committed = state.revision;
            state
                .receipts
                .insert(key, (request, status, body.clone(), committed));
            if lost || std::mem::take(&mut state.lose_answer) {
                return unanswered();
            }
            (status, body)
        }
    };
    let revision = state.revision;
    api_reply(status, body, Some(revision))
}
