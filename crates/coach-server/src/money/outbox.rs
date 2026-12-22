//! Budget writes and the outbox (owner, 21:15: queue and replay; docs/budget-api.md, "Replaying
//! queued writes").
//!
//! Every write through `/v1/money/budget/*` is kept with its `Idempotency-Key` and `If-Match`,
//! then sent in order. While ynab-rs can't be reached (or is in maintenance, or the connection
//! needs reconnecting), the write waits: it is shown as "Waiting to sync", is never part of any
//! balance (balances come from ynab-rs only), and is replayed later with the same key and
//! revision, never a fresher one. A replay that ynab-rs refuses (409 and its `details.reason`,
//! 403, 422…) moves to the owner's review list; it is never dropped or forced. A refusal
//! while the owner is submitting goes straight back to the form instead.
//!
//! Cash expenses ("$6.40 coffee") are outbox items too: kept as `needsDetails` until the owner
//! picks the account, payee and category (never guessed), then sent like any write.

use axum::{
    Json,
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, Method as HttpMethod, StatusCode, Uri},
    response::{IntoResponse, Response},
};
use drizzle::core::{
    NonEmpty, asc,
    expr::{and, eq, is_null},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{
    Down, Fail, Money,
    client::{Method, encode},
    invalid, proxy, reply,
};
use crate::foods::{today, valid_request_id};
use crate::storage::{
    InsertBudgetOutbox, SelectBudgetOutbox, StorageError, UpdateBudgetOutbox, now, nullable,
    set_nullable,
};

const SHOWN: [&str; 3] = ["needsDetails", "waiting", "review"];

fn request_hash(method: &str, path: &str, if_match: Option<&str>, body: Option<&Value>) -> String {
    let mut hash = Sha256::new();
    for part in [
        method,
        path,
        if_match.unwrap_or(""),
        &body.map(Value::to_string).unwrap_or_default(),
    ] {
        hash.update(part.as_bytes());
        hash.update([0]);
    }
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn operation(row: &SelectBudgetOutbox) -> &'static str {
    Method::parse(&row.method)
        .and_then(|method| proxy::write_operation(method, &row.path))
        .unwrap_or("write")
}

pub(super) fn view(row: &SelectBudgetOutbox) -> Value {
    let problem = row.problem.clone().unwrap_or(Value::Null);
    json!({
        "id": row.id,
        "operation": operation(row),
        "state": row.state,
        "method": row.method,
        "path": row.path,
        "body": row.body,
        "ifMatch": row.if_match,
        "attempts": row.attempts,
        "lastAttemptAt": row.last_attempt_at,
        "lastError": row.last_error,
        "reason": problem.pointer("/details/reason").cloned().unwrap_or(Value::Null),
        "problem": problem,
        "createdAt": row.created_at,
        "appliedAt": row.applied_at,
        "discardedAt": row.deleted_at,
    })
}

async fn find(
    money: &Money,
    column: &'static str,
    value: String,
) -> Result<Option<SelectBudgetOutbox>, StorageError> {
    money
        .db()
        .read(move |tx, s| {
            let outbox = s.budget_outbox;
            let query = tx.select(()).from(outbox);
            if column == "id" {
                query.r#where(eq(outbox.id, value)).get()
            } else {
                query.r#where(eq(outbox.idempotency_key, value)).get()
            }
        })
        .await
}

async fn update(
    money: &Money,
    seq: i64,
    update: UpdateBudgetOutbox<'static, NonEmpty>,
) -> Result<(), StorageError> {
    money
        .db()
        .write(move |tx, s| {
            tx.update(s.budget_outbox)
                .set(update)
                .r#where(eq(s.budget_outbox.seq, seq))
                .execute()?;
            Ok(())
        })
        .await
}

pub(super) async fn counts(money: &Money) -> Result<Value, StorageError> {
    let rows: Vec<SelectBudgetOutbox> = money
        .db()
        .read(|tx, s| {
            tx.select(())
                .from(s.budget_outbox)
                .r#where(is_null(s.budget_outbox.deleted_at))
                .all()
        })
        .await?;
    let count = |state: &str| rows.iter().filter(|r| r.state == state).count();
    Ok(json!({
        "needsDetails": count("needsDetails"),
        "waiting": count("waiting"),
        "review": count("review"),
    }))
}

/// Sends waiting writes oldest first until one has to wait. `live_key` is the write the owner
/// is submitting right now: if ynab-rs refuses it, it is `rejected` (the form shows why)
/// rather than put on the review list.
pub(super) async fn drain(money: &Money, live_key: Option<&str>) -> Result<(), StorageError> {
    Box::pin(drain_now(money, live_key)).await
}

async fn drain_now(money: &Money, live_key: Option<&str>) -> Result<(), StorageError> {
    let _in_order = money.0.outbox.lock().await;
    loop {
        let next: Option<SelectBudgetOutbox> = money
            .db()
            .read(|tx, s| {
                let outbox = s.budget_outbox;
                tx.select(())
                    .from(outbox)
                    .r#where(and(eq(outbox.state, "waiting"), is_null(outbox.deleted_at)))
                    .order_by(asc(outbox.seq))
                    .get()
            })
            .await?;
        let Some(row) = next else {
            return Ok(());
        };
        let waits = |down: Down| {
            UpdateBudgetOutbox::default()
                .with_attempts(row.attempts + 1)
                .with_last_attempt_at(set_nullable(Some(now())))
                .with_last_error(set_nullable(Some(down.status().to_owned())))
        };
        let budget = match &row.budget_id {
            Some(budget) => budget.clone(),
            None => match money.budget_id().await {
                Ok(budget) => {
                    let pinned = UpdateBudgetOutbox::default()
                        .with_budget_id(set_nullable(Some(budget.clone())));
                    update(money, row.seq, pinned).await?;
                    budget
                }
                Err(Fail::Down(down)) => return update(money, row.seq, waits(down)).await,
                Err(Fail::Storage(error)) => return Err(error),
                Err(_) => return update(money, row.seq, waits(Down::Unreachable)).await,
            },
        };
        let mut headers = vec![("idempotency-key", row.idempotency_key.clone())];
        if let Some(revision) = &row.if_match {
            headers.push(("if-match", revision.clone()));
        }
        let method = Method::parse(&row.method).unwrap_or(Method::Post);
        let rel = format!("budgets/{}/{}", encode(&budget), row.path);
        let body = Some(row.body.clone()).filter(|body| !body.is_null());
        let sent = match money.live().await {
            Ok(live) => money.send(&live, method, &rel, headers, body).await,
            Err(fail) => Err(fail),
        };
        // Applied, refused or unanswered, the budget may have changed.
        money.0.cache.clear();
        let reply = match sent {
            Ok(reply) => reply,
            Err(Fail::Down(down)) => return update(money, row.seq, waits(down)).await,
            Err(Fail::Storage(error)) => return Err(error),
            Err(_) => return update(money, row.seq, waits(Down::Unreachable)).await,
        };
        if let Some(down) = Down::from_reply(&reply).filter(Down::is_temporary) {
            return update(money, row.seq, waits(down)).await;
        }
        let done = UpdateBudgetOutbox::default()
            .with_attempts(row.attempts + 1)
            .with_last_attempt_at(set_nullable(Some(now())))
            .with_last_error(set_nullable(None::<String>))
            .with_status_code(set_nullable(Some(i64::from(reply.status))));
        let done = if reply.ok() {
            done.with_state("applied")
                .with_receipt(set_nullable(Some(reply.body.clone())))
                .with_applied_at(set_nullable(Some(now())))
        } else {
            let problem = match reply.error() {
                Value::Null => {
                    json!({"code": format!("http{}", reply.status), "message": "Your budget refused this change."})
                }
                error => error,
            };
            let state = if live_key == Some(row.idempotency_key.as_str()) {
                "rejected"
            } else {
                "review"
            };
            done.with_state(state)
                .with_problem(set_nullable(Some(problem)))
        };
        update(money, row.seq, done).await?;
    }
}

/// The answer to a write, from its row after sending.
fn answer(row: &SelectBudgetOutbox) -> Response {
    let status = row
        .status_code
        .and_then(|code| u16::try_from(code).ok())
        .and_then(|code| StatusCode::from_u16(code).ok());
    match row.state.as_str() {
        "applied" => reply(
            status.unwrap_or(StatusCode::OK),
            json!({"status": "connected", "outcome": "applied", "change": view(row), "data": row.receipt}),
        ),
        "rejected" => reply(
            status.unwrap_or(StatusCode::CONFLICT),
            json!({
                "status": if status == Some(StatusCode::FORBIDDEN) { "scopeInsufficient" } else { "connected" },
                "outcome": "rejected",
                "error": row.problem,
                "change": view(row),
            }),
        ),
        "review" => reply(
            StatusCode::CONFLICT,
            json!({"status": "connected", "outcome": "review", "error": row.problem, "change": view(row)}),
        ),
        "needsDetails" => reply(
            StatusCode::OK,
            json!({"outcome": "needsDetails", "change": view(row)}),
        ),
        _ => reply(
            StatusCode::ACCEPTED,
            json!({
                "status": row.last_error.as_deref().unwrap_or("unreachable"),
                "outcome": "waitingToSync",
                "message": "Saved here, waiting to sync. It isn't in your budget or balances yet.",
                "change": view(row),
            }),
        ),
    }
}

fn valid_key(key: &str) -> bool {
    (8..=200).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_graphic())
}

fn header(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.trim().to_owned())
}

/// `/v1/money/budget/{path}`: reads go through the cache; writes through the outbox.
pub(super) async fn proxy(
    State(money): State<Money>,
    method: HttpMethod,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let path = uri.path().strip_prefix("/budget/").unwrap_or("").to_owned();
    let query = uri.query().map(str::to_owned);
    let result = match Method::parse(method.as_str()) {
        Some(method) if proxy::is_read(method, &path) => {
            read(&money, method, &path, query, &body).await
        }
        Some(method) if method != Method::Get => {
            write(&money, method, &path, query, &headers, &body).await
        }
        _ => Err(Fail::Invalid(
            StatusCode::NOT_FOUND,
            "unknownEndpoint",
            "That budget endpoint isn't available here.".into(),
        )),
    };
    result.unwrap_or_else(IntoResponse::into_response)
}

async fn read(
    money: &Money,
    method: Method,
    path: &str,
    query: Option<String>,
    body: &Bytes,
) -> Result<Response, Fail> {
    let mut query = query.unwrap_or_default();
    if !proxy::valid_query(&query) {
        return Err(invalid(
            "invalidQuery",
            "That query can't be sent to your budget.",
        ));
    }
    if method == Method::Post {
        // The auto-assign preview reads with a body; it is never cached or queued.
        let body = json_body(body)?;
        let live = money.live().await?;
        let budget = money.budget_id().await?;
        let reply = money
            .send(
                &live,
                Method::Post,
                &format!("budgets/{}/{path}", encode(&budget)),
                vec![],
                body,
            )
            .await?;
        if !reply.ok() {
            return Err(Down::from_reply(&reply).map_or(Fail::Upstream(reply), Fail::Down));
        }
        return Ok(super::reply(
            StatusCode::OK,
            json!({"status": "connected", "budgetId": budget, "revision": reply.revision, "fetchedAt": now(), "source": "live", "data": reply.body}),
        ));
    }
    // `refresh=1` is ours: it skips the cache and isn't sent on.
    let mut refresh = false;
    query = query
        .split('&')
        .filter(|pair| {
            let ours = matches!(*pair, "refresh=1" | "refresh=true");
            refresh |= ours;
            !ours && !pair.is_empty()
        })
        .collect::<Vec<_>>()
        .join("&");
    let (budget, fetched) = money.read(path, Some(&query), refresh).await?;
    Ok(super::reply(StatusCode::OK, fetched.envelope(&budget)))
}

fn json_body(body: &Bytes) -> Result<Option<Value>, Fail> {
    if body.is_empty() {
        return Ok(None);
    }
    match serde_json::from_slice::<Value>(body) {
        Ok(value @ (Value::Object(_) | Value::Array(_))) => Ok(Some(value)),
        _ => Err(invalid("invalidBody", "Send a JSON object.")),
    }
}

async fn write(
    money: &Money,
    method: Method,
    path: &str,
    query: Option<String>,
    headers: &HeaderMap,
    body: &Bytes,
) -> Result<Response, Fail> {
    let Some(operation) = proxy::write_operation(method, path) else {
        return Err(if proxy::names_current_month(path) {
            invalid(
                "concreteMonthRequired",
                "Name the month (YYYY-MM): a change queued tonight must not land in next month.",
            )
        } else {
            Fail::Invalid(
                StatusCode::NOT_FOUND,
                "unknownEndpoint",
                "That budget change isn't available here.".into(),
            )
        });
    };
    if query.is_some_and(|q| !q.is_empty()) {
        return Err(invalid("invalidQuery", "Budget changes take no query."));
    }
    let Some(key) = header(headers, "idempotency-key").filter(|key| valid_key(key)) else {
        return Err(Fail::Invalid(
            StatusCode::PRECONDITION_REQUIRED,
            "idempotencyKeyRequired",
            "Send an Idempotency-Key (8–200 visible characters) so a retry never applies twice."
                .into(),
        ));
    };
    let if_match = header(headers, "if-match");
    if if_match
        .as_ref()
        .is_some_and(|tag| tag.len() > 200 || !tag.bytes().all(|b| b.is_ascii_graphic()))
    {
        return Err(invalid(
            "invalidIfMatch",
            "If-Match must be an ETag such as \"rev-12\".",
        ));
    }
    if proxy::needs_revision(operation) && if_match.is_none() {
        return Err(Fail::Invalid(
            StatusCode::PRECONDITION_REQUIRED,
            "revisionRequired",
            "Send If-Match with the revision this change was prepared against.".into(),
        ));
    }
    let body = json_body(body)?;
    if operation == "assignMoney"
        && let Some(body) = &body
        && body.get("assignedMilliunits").is_some()
        && body.get("previousAssignedMilliunits").is_none()
    {
        return Err(invalid(
            "previousAssignedRequired",
            "Send previousAssignedMilliunits with assignedMilliunits, so a replay can't overwrite a later change.",
        ));
    }
    let budget = money.queue_budget_id().await?;
    let hash = request_hash(method.as_str(), path, if_match.as_deref(), body.as_ref());
    if let Some(earlier) = find(money, "key", key.clone()).await? {
        return Ok(if earlier.request_hash == hash {
            answer(&earlier)
        } else {
            idempotency_conflict()
        });
    }
    let row = InsertBudgetOutbox::new(
        uuid::Uuid::new_v4().to_string(),
        key.clone(),
        hash,
        method.as_str(),
        path.to_owned(),
        body.unwrap_or(Value::Null),
        "waiting",
    )
    .with_budget_id(nullable(Some(budget)))
    .with_if_match(nullable(if_match));
    let inserted = money
        .db()
        .write(move |tx, s| {
            tx.insert(s.budget_outbox)
                .values([row])
                .on_conflict_do_nothing()
                .execute()
        })
        .await?;
    if inserted == 0 {
        // The same key arrived twice at once; answer from the first.
        return Ok(find(money, "key", key)
            .await?
            .map_or_else(idempotency_conflict, |row| answer(&row)));
    }
    drain(money, Some(&key)).await?;
    let row = find(money, "key", key)
        .await?
        .ok_or_else(|| Fail::Storage("the new outbox row vanished".into()))?;
    Ok(answer(&row))
}

fn idempotency_conflict() -> Response {
    reply(
        StatusCode::CONFLICT,
        json!({"code": "idempotencyKeyReused", "message": "This Idempotency-Key was already used for a different change."}),
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ListQuery {
    #[serde(default)]
    include_discarded: bool,
}

async fn listed(money: &Money, include_discarded: bool) -> Result<Value, Fail> {
    let rows: Vec<SelectBudgetOutbox> = money
        .db()
        .read(|tx, s| {
            tx.select(())
                .from(s.budget_outbox)
                .order_by(asc(s.budget_outbox.seq))
                .all()
        })
        .await?;
    let items: Vec<Value> = rows
        .iter()
        .filter(|row| SHOWN.contains(&row.state.as_str()))
        .filter(|row| include_discarded || row.deleted_at.is_none())
        .map(view)
        .collect();
    Ok(json!({"items": items, "counts": counts(money).await?}))
}

/// "Waiting to sync" and the review list, oldest first.
pub(super) async fn list(State(money): State<Money>, Query(query): Query<ListQuery>) -> Response {
    match listed(&money, query.include_discarded).await {
        Ok(body) => reply(StatusCode::OK, body),
        Err(fail) => fail.into_response(),
    }
}

/// Tries to send what's waiting now ("Retry").
pub(super) async fn sync(State(money): State<Money>) -> Response {
    if let Err(error) = drain(&money, None).await {
        return Fail::Storage(error).into_response();
    }
    match listed(&money, false).await {
        Ok(body) => reply(StatusCode::OK, body),
        Err(fail) => fail.into_response(),
    }
}

async fn set_discarded(money: &Money, id: String, discarded: bool) -> Result<Response, Fail> {
    // Never while it's being sent.
    let _in_order = money.0.outbox.lock().await;
    let Some(row) = find(money, "id", id).await? else {
        return Err(Fail::Invalid(
            StatusCode::NOT_FOUND,
            "unknownChange",
            "Unknown change.".into(),
        ));
    };
    if row.state == "applied" {
        return Err(Fail::Invalid(
            StatusCode::CONFLICT,
            "alreadyApplied",
            "This change is already in your budget. Change it there instead.".into(),
        ));
    }
    let stamp = discarded.then(|| row.deleted_at.clone().unwrap_or_else(now));
    update(
        money,
        row.seq,
        UpdateBudgetOutbox::default().with_deleted_at(set_nullable(stamp)),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

pub(super) async fn discard(State(money): State<Money>, Path(id): Path<String>) -> Response {
    set_discarded(&money, id, true)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

pub(super) async fn restore(State(money): State<Money>, Path(id): Path<String>) -> Response {
    set_discarded(&money, id, false)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

// ---- Cash expenses ----

const MAX_CENTS: i64 = 1_000_000_000;

#[derive(Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct CashInput {
    request_id: String,
    amount_cents: i64,
    #[serde(default)]
    memo: Option<String>,
    /// Defaults to the server's local today.
    #[serde(default)]
    spent_on: Option<String>,
}

/// Keeps a cash expense waiting for its account, payee and category.
pub(super) async fn add_cash(State(money): State<Money>, Json(input): Json<CashInput>) -> Response {
    add_cash_entry(&money, input)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn add_cash_entry(money: &Money, input: CashInput) -> Result<Response, Fail> {
    if !valid_request_id(&input.request_id) {
        return Err(invalid("invalidRequestId", "Reload and try again."));
    }
    if !(1..=MAX_CENTS).contains(&input.amount_cents) {
        return Err(invalid(
            "invalidAmount",
            "Enter an amount from $0.01 to $10,000,000.",
        ));
    }
    let memo = input
        .memo
        .as_deref()
        .map(|memo| memo.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|memo| !memo.is_empty());
    if memo.as_ref().is_some_and(|memo| memo.chars().count() > 120) {
        return Err(invalid("invalidMemo", "Keep the note to 120 characters."));
    }
    let spent_on = match input.spent_on.as_deref().map(str::trim) {
        None | Some("") => today().to_string(),
        Some(day) if day.len() == 10 && day.parse::<jiff::civil::Date>().is_ok() => day.to_owned(),
        Some(_) => return Err(invalid("invalidDate", "Choose a valid day (YYYY-MM-DD).")),
    };
    let hash = request_hash(
        "CASH",
        "",
        None,
        Some(&serde_json::to_value(&input).unwrap_or(Value::Null)),
    );
    if let Some(earlier) = find(money, "key", input.request_id.clone()).await? {
        return Ok(if earlier.request_hash == hash {
            answer(&earlier)
        } else {
            idempotency_conflict()
        });
    }
    let body = json!({"date": spent_on, "amountMilliunits": -input.amount_cents * 10, "memo": memo.unwrap_or_default()});
    let row = InsertBudgetOutbox::new(
        uuid::Uuid::new_v4().to_string(),
        input.request_id.clone(),
        hash,
        "POST",
        "transactions",
        body,
        "needsDetails",
    );
    money
        .db()
        .write(move |tx, s| {
            tx.insert(s.budget_outbox)
                .values([row])
                .on_conflict_do_nothing()
                .execute()
        })
        .await?;
    let row = find(money, "key", input.request_id)
        .await?
        .ok_or_else(|| Fail::Storage("the new cash entry vanished".into()))?;
    Ok(reply(
        StatusCode::CREATED,
        json!({"outcome": "needsDetails", "change": view(&row)}),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Details {
    account_id: String,
    payee: String,
    /// `category` or `ready-to-assign`.
    category_kind: String,
    #[serde(default)]
    category_id: Option<String>,
    /// Accepted for the action layer; completing is idempotent by the entry's state.
    #[serde(default, rename = "requestId")]
    _request_id: Option<String>,
}

/// Completes a cash expense with what the owner chose, then sends it.
pub(super) async fn complete(
    State(money): State<Money>,
    Path(id): Path<String>,
    Json(details): Json<Details>,
) -> Response {
    complete_details(&money, id, details)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn complete_details(money: &Money, id: String, details: Details) -> Result<Response, Fail> {
    let text_ok = |text: &str, max: usize| {
        (1..=max).contains(&text.chars().count()) && !text.chars().any(char::is_control)
    };
    let payee = details.payee.trim().to_owned();
    if !text_ok(&details.account_id, 200) || !text_ok(&payee, 120) {
        return Err(invalid(
            "invalidDetails",
            "Choose the account and enter the payee.",
        ));
    }
    let category_id = match (details.category_kind.as_str(), details.category_id) {
        ("category", Some(category)) if text_ok(&category, 200) => Some(category),
        ("ready-to-assign", None) => None,
        _ => {
            return Err(invalid(
                "invalidDetails",
                "Choose a category, or Ready to Assign.",
            ));
        }
    };
    let budget = money.queue_budget_id().await?;
    let key = {
        let _in_order = money.0.outbox.lock().await;
        let Some(row) = find(money, "id", id).await? else {
            return Err(Fail::Invalid(
                StatusCode::NOT_FOUND,
                "unknownChange",
                "Unknown change.".into(),
            ));
        };
        if row.state != "needsDetails" || row.deleted_at.is_some() {
            return Ok(answer(&row));
        }
        let mut body = row.body.clone();
        body["accountId"] = json!(details.account_id);
        body["payee"] = json!(payee);
        body["categoryKind"] = json!(details.category_kind);
        if let Some(category) = category_id {
            body["categoryId"] = json!(category);
        }
        update(
            money,
            row.seq,
            UpdateBudgetOutbox::default()
                .with_state("waiting")
                .with_body(body)
                .with_budget_id(set_nullable(Some(budget))),
        )
        .await?;
        row.idempotency_key
    };
    drain(money, Some(&key)).await?;
    let row = find(money, "key", key)
        .await?
        .ok_or_else(|| Fail::Storage("the cash entry vanished".into()))?;
    Ok(answer(&row))
}

/// Writes that reached ynab-rs, for the tests.
#[cfg(test)]
pub(super) async fn applied(money: &Money) -> Vec<SelectBudgetOutbox> {
    money
        .db()
        .read(|tx, s| {
            let outbox = s.budget_outbox;
            tx.select(())
                .from(outbox)
                .r#where(and(
                    eq(outbox.state, "applied"),
                    drizzle::core::expr::is_not_null(outbox.applied_at),
                ))
                .order_by(asc(outbox.seq))
                .all()
        })
        .await
        .unwrap()
}
