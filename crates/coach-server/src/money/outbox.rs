//! Budget writes and the outbox (owner, 21:15: queue and replay; docs/budget-api.md, "Replaying
//! queued writes").
//!
//! Every write through `/v1/money/budget/*` is kept with its `Idempotency-Key` and `If-Match`,
//! then sent in order. While ynab-rs can't be reached (or is in maintenance, or the connection
//! needs reconnecting), the write waits: it is shown as "Waiting to sync", is never part of any
//! balance (balances come from ynab-rs only), and is replayed later with the same key. It is
//! sent with the revision it was prepared against, or a later one when our own earlier changes
//! are all that came between (`chain`). A replay that ynab-rs refuses (409 and its `details.reason`,
//! 403, 422…) moves to the owner's review list; it is never dropped or forced. A refusal
//! while the owner is submitting goes straight back to the form instead.
//!
//! A write whose answer never arrived may already be in the budget (`outcomeUnknown`). It says
//! so, and can't be discarded, until sending the same key again settles it. ynab-rs keeps keys
//! per user, so it is only ever resent as the user it was first sent as.
//!
//! Sending never depends on the request that asked for it: that request answers within
//! `Config::answer_within` with what is known, and the sending carries on.
//!
//! Cash expenses ("$6.40 coffee") are outbox items too: kept as `needsDetails` until the owner
//! picks the account, payee and category (never guessed), then sent like any write. If ynab-rs
//! refuses them they come back as `needsDetails` with its reason.

use axum::{
    Json,
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, Method as HttpMethod, StatusCode, Uri},
    response::{IntoResponse, Response},
};
use drizzle::core::{
    NonEmpty, asc,
    expr::{and, eq, gt, is_null, lt, ne, or},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{
    Down, Fail, Money, chain,
    client::{Method, Reply, encode},
    invalid, proxy, reply,
};
use crate::foods::{today, valid_request_id};
use crate::storage::{
    InsertBudgetOutbox, SelectBudgetOutbox, StorageError, UpdateBudgetOutbox, now, nullable,
    set_nullable, vanished,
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
        "outcomeUnknown": row.outcome_unknown,
        "method": row.method,
        "path": row.path,
        "body": row.body,
        "ifMatch": row.if_match,
        "sentIfMatch": row.sent_if_match,
        "sentBody": row.sent_body,
        "budgetRevision": row.budget_revision,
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

/// Changes a row that is still in `state` and not discarded; false when it no longer is.
async fn update_while(
    money: &Money,
    seq: i64,
    state: &'static str,
    update: UpdateBudgetOutbox<'static, NonEmpty>,
) -> Result<bool, StorageError> {
    money
        .db()
        .write(move |tx, s| {
            let outbox = s.budget_outbox;
            let changed = tx
                .update(outbox)
                .set(update)
                .r#where(and(
                    and(eq(outbox.seq, seq), eq(outbox.state, state)),
                    is_null(outbox.deleted_at),
                ))
                .execute()?;
            Ok(changed == 1)
        })
        .await
}

/// Keeps a new row, or finds the one its key already has.
async fn insert_or_find(
    money: &Money,
    key: String,
    row: InsertBudgetOutbox<'static, impl Send + 'static>,
) -> Result<(SelectBudgetOutbox, bool), StorageError> {
    money
        .db()
        .write(move |tx, s| {
            let outbox = s.budget_outbox;
            let inserted = tx
                .insert(outbox)
                .values([row])
                .on_conflict_do_nothing()
                .execute()?;
            let row: Option<SelectBudgetOutbox> = tx
                .select(())
                .from(outbox)
                .r#where(eq(outbox.idempotency_key, key))
                .get()?;
            Ok((row.ok_or_else(|| vanished("the change"))?, inserted == 1))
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
        "outcomeUnknown": rows
            .iter()
            .filter(|r| r.outcome_unknown && SHOWN.contains(&r.state.as_str()))
            .count(),
    }))
}

/// The revision and body to send a write with. One that may already have been sent goes again
/// exactly as it was.
async fn request(
    money: &Money,
    row: &SelectBudgetOutbox,
    budget: &str,
    user: &str,
) -> Result<(Option<String>, Option<Value>), StorageError> {
    if row.outcome_unknown {
        let if_match = row.sent_if_match.clone().or(row.if_match.clone());
        return Ok((if_match, row.sent_body.clone()));
    }
    let as_prepared = (row.if_match.clone(), None);
    let Some(prepared) = row.if_match.as_deref().and_then(chain::revision_of) else {
        return Ok(as_prepared);
    };
    let seq = row.seq;
    let earlier: Vec<SelectBudgetOutbox> = money
        .db()
        .read(move |tx, s| {
            let outbox = s.budget_outbox;
            tx.select(())
                .from(outbox)
                .r#where(and(
                    lt(outbox.seq, seq),
                    or(
                        ne(outbox.state, "applied"),
                        gt(outbox.budget_revision, prepared),
                    ),
                ))
                .order_by(asc(outbox.seq))
                .all()
        })
        .await?;
    Ok(match chain::repoint(row, &earlier, budget, user) {
        Some(moved) => (Some(moved.if_match), moved.body),
        None => as_prepared,
    })
}

/// Sends waiting writes oldest first until one has to wait. A write ynab-rs refuses goes back to
/// the form that is still waiting for it (`rejected`), else onto the review list.
pub(super) async fn drain(money: &Money) -> Result<(), StorageError> {
    Box::pin(drain_now(money)).await
}

async fn drain_now(money: &Money) -> Result<(), StorageError> {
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
        // Still waiting: nothing was sent, or ynab-rs turned it away unread, unless `down` says
        // the answer was lost.
        let waits = |fail: Fail| {
            let down = match fail {
                Fail::Down(down) => down,
                Fail::Storage(error) => return Err(error),
                Fail::Upstream(_) | Fail::Invalid(..) => Down::Unreachable,
            };
            Ok(UpdateBudgetOutbox::default()
                .with_attempts(row.attempts + 1)
                .with_last_attempt_at(set_nullable(Some(now())))
                .with_last_error(set_nullable(Some(down.status().to_owned())))
                .with_outcome_unknown(row.outcome_unknown || down == Down::NoAnswer))
        };
        let live = match money.live().await {
            Ok(live) => live,
            Err(fail) => return update(money, row.seq, waits(fail)?).await,
        };
        let user = match money.user_id(&live).await {
            Ok(user) => user,
            Err(fail) => return update(money, row.seq, waits(fail)?).await,
        };
        let Some(budget) = row.budget_id.clone().or(live.conn.budget_id.clone()) else {
            return update(money, row.seq, waits(Down::BudgetNotChosen.into())?).await;
        };
        if row.outcome_unknown && row.user_id.as_ref().is_some_and(|sent_as| *sent_as != user) {
            let problem = json!({
                "code": "differentUser",
                "message": "It was sent while your budget was connected as someone else, and no answer came back.",
                "retryable": false,
            });
            let review = UpdateBudgetOutbox::default()
                .with_state("review")
                .with_problem(set_nullable(Some(problem)));
            update(money, row.seq, review).await?;
            continue;
        }
        let (if_match, changed) = request(money, &row, &budget, &user).await?;
        let sending = UpdateBudgetOutbox::default()
            .with_budget_id(set_nullable(Some(budget.clone())))
            .with_user_id(set_nullable(Some(user)))
            .with_sent_if_match(set_nullable(if_match.clone()))
            .with_sent_body(set_nullable(changed.clone()))
            .with_outcome_unknown(true);
        if !update_while(money, row.seq, "waiting", sending).await? {
            // Discarded just now.
            continue;
        }
        let mut headers = vec![("idempotency-key", row.idempotency_key.clone())];
        if let Some(revision) = if_match {
            headers.push(("if-match", revision));
        }
        let method = Method::parse(&row.method).unwrap_or(Method::Post);
        let rel = format!("budgets/{}/{}", encode(&budget), row.path);
        let body = changed.unwrap_or_else(|| row.body.clone());
        let body = Some(body).filter(|body| !body.is_null());
        let sent = money.send(&live, method, &rel, headers, body).await;
        // Applied, refused or unanswered, the budget may have changed.
        money.0.cache.clear();
        let reply = match sent {
            Ok(reply) => reply,
            Err(fail) => return update(money, row.seq, waits(fail)?).await,
        };
        if let Some(down) = Down::from_reply(&reply).filter(Down::is_temporary) {
            return update(money, row.seq, waits(down.into())?).await;
        }
        settle(money, &row, &reply).await?;
    }
}

/// Whether ynab-rs's answer says what became of a write that may have been sent before. It
/// looks for the key's receipt before it checks the change itself or whether the budget and the
/// account are open, so a conflict with the budget means the change was never made. Being refused
/// access says nothing about the past.
fn settles(reply: &Reply) -> bool {
    let reason = reply.body.pointer("/error/details/reason");
    let conflict = reason
        .and_then(Value::as_str)
        .is_some_and(|reason| reason != "idempotency_key_reused");
    reply.ok() || reply.status == 422 || (reply.status == 409 && conflict)
}

/// Records what ynab-rs answered.
async fn settle(
    money: &Money,
    row: &SelectBudgetOutbox,
    reply: &Reply,
) -> Result<(), StorageError> {
    let unknown = row.outcome_unknown && !settles(reply);
    let done = UpdateBudgetOutbox::default()
        .with_attempts(row.attempts + 1)
        .with_last_attempt_at(set_nullable(Some(now())))
        .with_last_error(set_nullable(None::<String>))
        .with_status_code(set_nullable(Some(i64::from(reply.status))))
        .with_outcome_unknown(unknown);
    if reply.ok() {
        let applied = done
            .with_state("applied")
            .with_problem(set_nullable(None::<Value>))
            .with_receipt(set_nullable(Some(reply.body.clone())))
            .with_budget_revision(set_nullable(reply.revision))
            .with_applied_at(set_nullable(Some(now())));
        return update(money, row.seq, applied).await;
    }
    let problem = match reply.error() {
        Value::Null => {
            json!({"code": format!("http{}", reply.status), "message": "Your budget refused this change."})
        }
        error => error,
    };
    let forms = money.0.forms.lock().await;
    let state = if unknown {
        "review"
    } else if row.cash {
        "needsDetails"
    } else if forms.contains_key(&row.idempotency_key) {
        "rejected"
    } else {
        "review"
    };
    let refused = done
        .with_state(state)
        .with_problem(set_nullable(Some(problem)));
    update(money, row.seq, refused).await
}

/// A form waiting to hear what became of its write. If it goes away unanswered, a refusal goes
/// to the review list, so the owner still hears of it.
struct WaitingForm {
    money: Money,
    key: Option<String>,
}

impl WaitingForm {
    async fn new(money: &Money, key: &str) -> Self {
        let mut forms = money.0.forms.lock().await;
        *forms.entry(key.to_owned()).or_insert(0) += 1;
        Self {
            money: money.clone(),
            key: Some(key.to_owned()),
        }
    }

    /// Sends what is waiting, and stops waiting for it after `answer_within`.
    async fn send(&self) -> Result<(), StorageError> {
        let money = self.money.clone();
        let sending = tokio::spawn(async move { drain(&money).await });
        match tokio::time::timeout(self.money.0.config.answer_within, sending).await {
            Ok(sent) => sent?,
            Err(_) => Ok(()),
        }
    }

    /// The write as it stands, to answer the form with.
    async fn answer(mut self) -> Result<SelectBudgetOutbox, StorageError> {
        match self.key.take() {
            Some(key) => stop_waiting(&self.money, key, true).await,
            None => Err("the form was already answered".into()),
        }
    }
}

impl Drop for WaitingForm {
    fn drop(&mut self) {
        if let Some(key) = self.key.take()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            let money = self.money.clone();
            runtime.spawn(async move {
                if let Err(error) = stop_waiting(&money, key, false).await {
                    eprintln!("money: couldn't settle an unanswered change: {error}");
                }
            });
        }
    }
}

async fn stop_waiting(
    money: &Money,
    key: String,
    answered: bool,
) -> Result<SelectBudgetOutbox, StorageError> {
    let mut forms = money.0.forms.lock().await;
    let others = forms.get(&key).map_or(0, |waiting| waiting - 1);
    if others == 0 {
        forms.remove(&key);
    } else {
        forms.insert(key.clone(), others);
    }
    let row = find(money, "key", key)
        .await?
        .ok_or("the change vanished")?;
    if !answered && others == 0 && row.state == "rejected" {
        let review = UpdateBudgetOutbox::default().with_state("review");
        update(money, row.seq, review).await?;
    }
    Ok(row)
}

fn status_of(row: &SelectBudgetOutbox) -> Option<StatusCode> {
    row.status_code
        .and_then(|code| u16::try_from(code).ok())
        .and_then(|code| StatusCode::from_u16(code).ok())
}

/// ynab-rs refused it while the owner was submitting it.
fn refused(row: &SelectBudgetOutbox) -> Response {
    let status = status_of(row);
    reply(
        status.unwrap_or(StatusCode::CONFLICT),
        json!({
            "status": if status == Some(StatusCode::FORBIDDEN) { "scopeInsufficient" } else { "connected" },
            "outcome": "rejected",
            "error": row.problem,
            "change": view(row),
        }),
    )
}

/// The answer to a write, from its row after sending.
fn answer(row: &SelectBudgetOutbox) -> Response {
    if row.deleted_at.is_some() {
        return reply(
            StatusCode::CONFLICT,
            json!({"code": "changeDiscarded", "message": "You discarded this change. Reload the page to make it again."}),
        );
    }
    match row.state.as_str() {
        "applied" => reply(
            status_of(row).unwrap_or(StatusCode::OK),
            json!({"status": "connected", "outcome": "applied", "change": view(row), "data": row.receipt}),
        ),
        "rejected" => refused(row),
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
                "message": if row.outcome_unknown {
                    "Your budget hasn't confirmed this yet. It may already be saved, so don't enter it again: it's checked by itself."
                } else {
                    "Saved here, waiting to sync. It isn't in your budget or balances yet."
                },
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
        let budget = live.conn.budget_id.clone().ok_or(Down::BudgetNotChosen)?;
        let rel = format!("budgets/{}/{path}", encode(&budget));
        let reply = money
            .in_time(money.send(&live, Method::Post, &rel, vec![], body))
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
    let row = InsertBudgetOutbox::new(
        uuid::Uuid::new_v4().to_string(),
        key.clone(),
        hash.clone(),
        method.as_str(),
        path.to_owned(),
        body.unwrap_or(Value::Null),
        "waiting",
    )
    .with_budget_id(nullable(Some(budget)))
    .with_if_match(nullable(if_match));
    let form = WaitingForm::new(money, &key).await;
    let (row, _) = insert_or_find(money, key, row).await?;
    if row.request_hash == hash && row.state == "waiting" && row.deleted_at.is_none() {
        form.send().await?;
    }
    let row = form.answer().await?;
    Ok(if row.request_hash == hash {
        answer(&row)
    } else {
        idempotency_conflict()
    })
}

fn idempotency_conflict() -> Response {
    reply(
        StatusCode::CONFLICT,
        json!({"code": "idempotencyKeyReused", "message": "This was already sent with different details. Check Waiting to sync and your budget before making it again."}),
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
    let sending = {
        let money = money.clone();
        tokio::spawn(async move { drain(&money).await })
    };
    // Past the limit it carries on, and the list shows how far it got.
    if let Ok(sent) = tokio::time::timeout(money.0.config.answer_within, sending).await
        && let Err(error) = sent.unwrap_or_else(|error| Err(error.into()))
    {
        return Fail::Storage(error).into_response();
    }
    match listed(&money, false).await {
        Ok(body) => reply(StatusCode::OK, body),
        Err(fail) => fail.into_response(),
    }
}

async fn set_discarded(money: &Money, id: String, discarded: bool) -> Result<Response, Fail> {
    let refusal = money
        .db()
        .write(move |tx, s| {
            let outbox = s.budget_outbox;
            let row: Option<SelectBudgetOutbox> =
                tx.select(()).from(outbox).r#where(eq(outbox.id, id)).get()?;
            let Some(row) = row else {
                return Ok(Some((StatusCode::NOT_FOUND, "unknownChange", "Unknown change.")));
            };
            if row.state == "applied" {
                return Ok(Some((
                    StatusCode::CONFLICT,
                    "alreadyApplied",
                    "This change is already in your budget. Change it there instead.",
                )));
            }
            if discarded && row.state == "waiting" && row.outcome_unknown {
                return Ok(Some((
                    StatusCode::CONFLICT,
                    "outcomeUnknown",
                    "This may already be in your budget. You can discard it once your budget answers.",
                )));
            }
            let stamp = discarded.then(|| row.deleted_at.clone().unwrap_or_else(now));
            tx.update(outbox)
                .set(UpdateBudgetOutbox::default().with_deleted_at(set_nullable(stamp)))
                .r#where(eq(outbox.seq, row.seq))
                .execute()?;
            Ok(None)
        })
        .await?;
    match refusal {
        Some((status, code, message)) => Err(Fail::Invalid(status, code, message.into())),
        None => Ok(StatusCode::NO_CONTENT.into_response()),
    }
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
/// ynab-rs's limit on a payee.
const MAX_PAYEE: usize = 100;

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
    let body = json!({"date": spent_on, "amountMilliunits": -input.amount_cents * 10, "memo": memo.unwrap_or_default()});
    let row = InsertBudgetOutbox::new(
        uuid::Uuid::new_v4().to_string(),
        input.request_id.clone(),
        hash.clone(),
        "POST",
        "transactions",
        body,
        "needsDetails",
    );
    let (row, created) = insert_or_find(money, input.request_id, row).await?;
    if row.request_hash != hash {
        return Ok(idempotency_conflict());
    }
    if !created {
        return Ok(answer(&row));
    }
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
    if !text_ok(&details.account_id, 200) || !text_ok(&payee, MAX_PAYEE) {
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
    let Some(row) = find(money, "id", id).await? else {
        return Err(Fail::Invalid(
            StatusCode::NOT_FOUND,
            "unknownChange",
            "Unknown change.".into(),
        ));
    };
    let mut body = row.body.clone();
    body["accountId"] = json!(details.account_id);
    body["payee"] = json!(payee);
    body["categoryKind"] = json!(details.category_kind);
    // Null when it isn't a category, so an earlier choice doesn't stay behind.
    body["categoryId"] = json!(category_id);
    let form = WaitingForm::new(money, &row.idempotency_key).await;
    let ready = UpdateBudgetOutbox::default()
        .with_state("waiting")
        .with_cash(true)
        .with_body(body)
        .with_problem(set_nullable(None::<Value>))
        .with_status_code(set_nullable(None::<i64>))
        .with_budget_id(set_nullable(Some(budget)));
    if update_while(money, row.seq, "needsDetails", ready).await? || row.state == "waiting" {
        form.send().await?;
    }
    let row = form.answer().await?;
    Ok(if row.state == "needsDetails" && row.problem.is_some() {
        refused(&row)
    } else {
        answer(&row)
    })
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
