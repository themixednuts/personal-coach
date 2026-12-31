mod bank;
mod chain;
mod outages;

use std::{path::PathBuf, time::Duration};

use axum::{
    Json,
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, Method as HttpMethod, StatusCode, Uri},
    response::Response,
};
use drizzle::core::expr::eq;
use serde_json::{Value, json};

use super::{
    fake::{self, BUDGET, Fake, REASONS},
    vault::{KeySource, Purpose},
    *,
};
use crate::foods::tests::temp_db;
use crate::storage::{SelectBudgetOutbox, SelectPriceObservation, UpdateBudgetOutbox};

/// Debug-build futures here are larger than a test thread's stack on Windows, so each test
/// runs on its own thread with room to spare.
fn on_big_stack<F: Future<Output = ()> + 'static>(test: fn() -> F) {
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(test())
        })
        .unwrap()
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
}

struct World {
    money: Money,
    fake: Fake,
    db: CoachDb,
    db_path: PathBuf,
    key_dir: PathBuf,
}

impl World {
    async fn new(name: &str, ttl: Duration) -> Self {
        Self::answering(name, ttl, Duration::from_secs(4)).await
    }

    async fn answering(name: &str, ttl: Duration, answer_within: Duration) -> Self {
        let (db, db_path) = temp_db(name);
        let fake = Fake::start().await;
        let key_dir = std::env::temp_dir().join(format!("coach-money-{}", uuid::Uuid::new_v4()));
        let money = Money::new(
            db.clone(),
            Config {
                base_url: Some(format!("{}/", fake.base)),
                key: KeySource::file(key_dir.join("budget.key")),
                plan_ttl: ttl,
                other_ttl: ttl,
                replay_every: Duration::from_secs(3600),
                answer_within,
            },
        );
        Self {
            money,
            fake,
            db,
            db_path,
            key_dir,
        }
    }

    async fn connected(name: &str, ttl: Duration) -> Self {
        Self::new(name, ttl).await.connected_now().await
    }

    async fn connected_now(self) -> Self {
        let world = self;
        let (status, body) = world.connect().await;
        assert_eq!(
            (status, &body["status"]),
            (StatusCode::OK, &json!("connected")),
            "{body}"
        );
        world
    }

    async fn connect(&self) -> (StatusCode, Value) {
        let (status, started) = json_of(
            start(
                State(self.money.clone()),
                Json(StartInput {
                    redirect_uri: "http://coach.test/money/connect/callback".into(),
                    allow_changes: true,
                }),
            )
            .await,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{started}");
        let (code, state) = self.fake.approve(started["authorizeUrl"].as_str().unwrap());
        json_of(
            callback(
                State(self.money.clone()),
                Json(CallbackInput { code, state }),
            )
            .await,
        )
        .await
    }

    async fn status(&self) -> Value {
        json_of(
            status(
                State(self.money.clone()),
                Query(RefreshQuery { refresh: None }),
            )
            .await,
        )
        .await
        .1
    }

    async fn call(
        &self,
        method: &str,
        path: &str,
        headers: &[(&'static str, &str)],
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut map = HeaderMap::new();
        for (name, value) in headers {
            map.insert(*name, HeaderValue::from_str(value).unwrap());
        }
        let response = outbox::proxy(
            State(self.money.clone()),
            HttpMethod::from_bytes(method.as_bytes()).unwrap(),
            format!("/budget/{path}").parse::<Uri>().unwrap(),
            map,
            body.map(|b| Bytes::from(b.to_string())).unwrap_or_default(),
        )
        .await;
        json_of(response).await
    }

    async fn get(&self, path: &str) -> (StatusCode, Value) {
        self.call("GET", path, &[], None).await
    }

    async fn add_transaction(&self, key: &str, payee: &str) -> (StatusCode, Value) {
        self.call(
            "POST",
            "transactions",
            &[("idempotency-key", key)],
            Some(json!({"accountId": "checking", "date": "2026-12-10", "payee": payee, "categoryKind": "category", "categoryId": "api-groceries", "amountMilliunits": -12340})),
        )
        .await
    }

    /// The access token now needs a refresh before the next call.
    async fn expire_soon(&self) {
        self.db
            .write(|tx, s| {
                tx.update(s.budget_connection)
                    .set(UpdateBudgetConnection::default().with_access_expires_at(now()))
                    .r#where(eq(s.budget_connection.id, 1))
                    .execute()?;
                Ok(())
            })
            .await
            .unwrap();
    }

    async fn prices(&self) -> usize {
        let rows: Vec<SelectPriceObservation> = self
            .db
            .read(|tx, s| tx.select(()).from(s.price_observation).all())
            .await
            .unwrap();
        rows.len()
    }

    async fn outbox(&self) -> Vec<SelectBudgetOutbox> {
        self.db
            .read(|tx, s| tx.select(()).from(s.budget_outbox).all())
            .await
            .unwrap()
    }

    async fn listed(&self) -> Value {
        json_of(
            outbox::list(
                State(self.money.clone()),
                Query(serde_json::from_value(json!({})).unwrap()),
            )
            .await,
        )
        .await
        .1
    }

    fn api_writes(&self) -> usize {
        self.fake
            .state()
            .requests
            .iter()
            .filter(|(method, _, _)| method != "GET")
            .count()
    }

    fn finish(self) {
        drop(self.money);
        drop(self.db);
        let _ = std::fs::remove_file(&self.db_path);
        let _ = std::fs::remove_dir_all(&self.key_dir);
    }
}

async fn json_of(response: Response) -> (StatusCode, Value) {
    let status = response.status();
    assert_eq!(
        response
            .headers()
            .get("cache-control")
            .map(|v| v.to_str().unwrap()),
        if status == StatusCode::NO_CONTENT {
            None
        } else {
            Some("private, no-store")
        },
    );
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let text = String::from_utf8_lossy(&bytes);
    // No token, sealed or not, ever reaches a client.
    assert!(
        !text.contains("access-") && !text.contains("refresh-") && !text.contains("v1."),
        "{text}"
    );
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[test]
fn connecting_seals_the_tokens_and_the_browser_only_sees_the_authorize_url() {
    on_big_stack(connecting_seals_the_tokens_and_the_browser_only_sees_the_authorize_url_body);
}

async fn connecting_seals_the_tokens_and_the_browser_only_sees_the_authorize_url_body() {
    let world = World::new("money-connect", Duration::from_secs(30)).await;
    let before = world.status().await;
    assert_eq!(
        (&before["status"], &before["configured"], &before["budget"]),
        (&json!("notConnected"), &json!(true), &Value::Null)
    );
    // Nothing to show yet, and no zeros either.
    let (status, body) = world.get("months/current").await;
    assert_eq!(
        (status, &body["status"]),
        (StatusCode::CONFLICT, &json!("notConnected"))
    );
    assert!(body.get("data").is_none());

    let (status, after) = world.connect().await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (
            &after["status"],
            &after["budget"]["budgetId"],
            &after["canWrite"]
        ),
        (&json!("connected"), &json!(BUDGET), &json!(true)),
        "one budget is chosen by itself"
    );
    assert_eq!(after["scopes"], json!(["budget:read", "budget:write"]));

    let conn = world.money.connection().await.unwrap().unwrap();
    assert!(!conn.access_token_sealed.contains("access-"));
    assert!(!conn.refresh_token_sealed.contains("refresh-"));
    let vault = KeySource::file(world.key_dir.join("budget.key"))
        .vault(false)
        .unwrap()
        .unwrap();
    assert_eq!(
        vault
            .open(Purpose::AccessToken, &conn.access_token_sealed)
            .as_deref(),
        Some("access-2")
    );
    assert_eq!(
        vault
            .open(Purpose::RefreshToken, &conn.refresh_token_sealed)
            .as_deref(),
        Some("refresh-2")
    );
    assert_eq!(world.fake.state().registrations, 1);

    // A connect reuses the registered client; a used or unknown state is refused.
    assert_eq!(world.connect().await.0, StatusCode::OK);
    assert_eq!(world.fake.state().registrations, 1);
    let (status, body) = json_of(
        callback(
            State(world.money.clone()),
            Json(CallbackInput {
                code: "code-1".into(),
                state: "x".repeat(43),
            }),
        )
        .await,
    )
    .await;
    assert_eq!(
        (status, &body["code"]),
        (StatusCode::CONFLICT, &json!("authorizationExpired"))
    );

    // A server that lost the budget's address has no budget at all; it isn't "expired".
    let unset = Money::new(
        world.db.clone(),
        Config {
            base_url: None,
            key: KeySource::file(world.key_dir.join("budget.key")),
            plan_ttl: Duration::from_secs(30),
            other_ttl: Duration::from_secs(30),
            replay_every: Duration::from_secs(3600),
            answer_within: Duration::from_secs(4),
        },
    );
    let lost = status_body(&unset, false).await.ok().unwrap();
    assert_eq!(
        (&lost["status"], &lost["configured"], &lost["message"]),
        (&json!("notConnected"), &json!(false), &json!(NO_ADDRESS))
    );

    // Another key can't open the tokens: reconnect, never a guess.
    std::fs::write(world.key_dir.join("budget.key"), "ab".repeat(32)).unwrap();
    assert_eq!(world.status().await["status"], "reauthRequired");
    let (status, body) = world.get("accounts").await;
    assert_eq!(
        (status, &body["status"]),
        (StatusCode::UNAUTHORIZED, &json!("reauthRequired"))
    );

    // Disconnecting forgets the tokens here.
    let response = disconnect(State(world.money.clone())).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(world.money.connection().await.unwrap().is_none());
    assert_eq!(world.status().await["status"], "notConnected");
    world.finish();
}

#[test]
fn reads_are_cached_briefly_and_never_served_stale_when_the_budget_is_down() {
    on_big_stack(reads_are_cached_briefly_and_never_served_stale_when_the_budget_is_down_body);
}

async fn reads_are_cached_briefly_and_never_served_stale_when_the_budget_is_down_body() {
    let world = World::connected("money-reads", Duration::from_secs(60)).await;
    let (status, month) = world.get("months/current").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (
            &month["status"],
            &month["source"],
            &month["revision"],
            &month["data"]["readyToAssignMilliunits"]
        ),
        (
            &json!("connected"),
            &json!("live"),
            &json!(7),
            &json!(700_000)
        )
    );
    assert!(month["fetchedAt"].is_string());
    let requests = world.fake.state().requests.len();
    assert_eq!(world.get("months/current").await.1["source"], "cache");
    assert_eq!(
        world.fake.state().requests.len(),
        requests,
        "served from memory"
    );
    assert_eq!(
        world.get("months/current?refresh=1").await.1["source"],
        "live"
    );
    let (method, sent, _) = world.fake.state().requests.last().cloned().unwrap();
    assert_eq!(
        (method.as_str(), sent.as_str()),
        ("GET", "/api/v1/budgets/household-budget/months/current")
    );

    // A write clears the cache.
    assert_eq!(
        world.add_transaction("write-0001", "Corner Market").await.0,
        StatusCode::CREATED
    );
    assert_eq!(world.get("months/current").await.1["source"], "live");

    // Unknown endpoints and month-less writes are refused here.
    assert_eq!(world.get("members").await.0, StatusCode::NOT_FOUND);
    let (status, body) = world
        .call(
            "POST",
            "months/current/assignments",
            &[("idempotency-key", "write-0002"), ("if-match", "\"rev-8\"")],
            Some(json!({"categoryId": "api-groceries", "amountMilliunits": 1000})),
        )
        .await;
    assert_eq!(
        (status, &body["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("concreteMonthRequired")
        )
    );
    let (status, body) = world
        .call(
            "POST",
            "months/2026-12/assignments",
            &[("idempotency-key", "write-0003"), ("if-match", "\"rev-8\"")],
            Some(json!({"categoryId": "api-groceries", "assignedMilliunits": 1000})),
        )
        .await;
    assert_eq!(
        (status, &body["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("previousAssignedRequired")
        )
    );
    let (status, body) = world
        .call(
            "PATCH",
            "transactions/t-1",
            &[("idempotency-key", "write-0004")],
            Some(json!({})),
        )
        .await;
    assert_eq!(
        (status, &body["code"]),
        (
            StatusCode::PRECONDITION_REQUIRED,
            &json!("revisionRequired")
        )
    );
    world.finish();

    // With the cache expired, an unchanged budget is revalidated (304) rather than re-sent.
    let world = World::connected("money-revalidate", Duration::ZERO).await;
    assert_eq!(world.get("accounts").await.1["source"], "live");
    let (_, again) = world.get("accounts").await;
    assert_eq!(
        (&again["source"], &again["data"]["accounts"][0]["id"]),
        (&json!("revalidated"), &json!("checking"))
    );
    assert_eq!(
        world.fake.state().requests.last().unwrap().2.as_deref(),
        Some("\"rev-7\"")
    );

    // Down: no figures at all, not the cached ones and not zeros.
    world.fake.set_down(true);
    let (status, body) = world.get("accounts").await;
    assert_eq!(
        (status, &body["status"]),
        (StatusCode::SERVICE_UNAVAILABLE, &json!("unreachable"))
    );
    assert!(body.get("data").is_none() && body["checkedAt"].is_string());
    assert_eq!(world.status().await["status"], "unreachable");
    assert_eq!(world.money.groceries_left().await, None);
    world.fake.set_down(false);
    world.fake.state().maintenance = true;
    let (status, body) = world.get("accounts").await;
    assert_eq!(
        (status, &body["status"], &body["retryAfterSeconds"]),
        (
            StatusCode::SERVICE_UNAVAILABLE,
            &json!("maintenance"),
            &json!(60)
        )
    );
    world.finish();
}

#[test]
fn writes_wait_while_unreachable_and_replay_in_order_exactly_once() {
    on_big_stack(writes_wait_while_unreachable_and_replay_in_order_exactly_once_body);
}

async fn writes_wait_while_unreachable_and_replay_in_order_exactly_once_body() {
    let world = World::connected("money-replay", Duration::from_secs(30)).await;
    world.fake.set_down(true);
    // The assignment goes first: it is checked against the revision it was prepared with, and
    // anything sent before it would change that.
    let assign = json!({"categoryId": "api-groceries", "assignedMilliunits": 300_000, "previousAssignedMilliunits": 250_000});
    let headers = [
        ("idempotency-key", "queued-0001"),
        ("if-match", "\"rev-7\""),
    ];
    let (status, _) = world
        .call(
            "POST",
            "months/2026-12/assignments",
            &headers,
            Some(assign.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let (status, first) = world.add_transaction("queued-0002", "Corner Market").await;
    assert_eq!(
        (
            status,
            &first["outcome"],
            &first["status"],
            &first["change"]["operation"]
        ),
        (
            StatusCode::ACCEPTED,
            &json!("waitingToSync"),
            &json!("unreachable"),
            &json!("addTransaction")
        )
    );
    let listed = world.listed().await;
    assert_eq!(
        listed["counts"],
        json!({"needsDetails": 0, "waiting": 2, "review": 0, "outcomeUnknown": 1})
    );
    assert_eq!(
        listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["operation"].clone())
            .collect::<Vec<_>>(),
        [json!("assignMoney"), json!("addTransaction")]
    );
    assert!(world.fake.state().applied.is_empty());

    // Back: replayed in order, with the key and revision they were prepared with.
    world.fake.set_down(false);
    outbox::drain(&world.money).await.unwrap();
    let applied: Vec<_> = world
        .fake
        .state()
        .applied
        .iter()
        .map(|(m, p, k, i)| (m.clone(), p.clone(), k.clone(), i.clone()))
        .collect();
    assert_eq!(
        applied,
        [
            (
                "POST".to_owned(),
                format!("budgets/{BUDGET}/months/2026-12/assignments"),
                "queued-0001".to_owned(),
                Some("\"rev-7\"".to_owned())
            ),
            (
                "POST".to_owned(),
                format!("budgets/{BUDGET}/transactions"),
                "queued-0002".to_owned(),
                None
            ),
        ]
    );
    assert_eq!(world.listed().await["counts"]["waiting"], 0);

    // The owner's retry of a write that landed returns its receipt; nothing is sent twice.
    let writes = world.api_writes();
    let (status, again) = world
        .call("POST", "months/2026-12/assignments", &headers, Some(assign))
        .await;
    assert_eq!(
        (status, &again["outcome"], &again["data"]["categoryId"]),
        (StatusCode::OK, &json!("applied"), &json!("api-groceries"))
    );
    assert_eq!(world.api_writes(), writes);
    let (status, body) = world.add_transaction("queued-0002", "Someone Else").await;
    assert_eq!(
        (status, &body["code"]),
        (StatusCode::CONFLICT, &json!("idempotencyKeyReused"))
    );

    // An answer lost on the way back: the replay reaches ynab-rs again with the same key, and
    // ynab-rs returns the original receipt instead of applying it twice.
    world
        .db
        .write(|tx, s| {
            tx.update(s.budget_outbox)
                .set(UpdateBudgetOutbox::default().with_state("waiting"))
                .r#where(eq(s.budget_outbox.idempotency_key, "queued-0001"))
                .execute()?;
            Ok(())
        })
        .await
        .unwrap();
    outbox::drain(&world.money).await.unwrap();
    assert_eq!(world.api_writes(), writes + 1, "sent again");
    assert_eq!(world.fake.state().applied.len(), 2, "applied once");
    assert_eq!(outbox::applied(&world.money).await.len(), 2);

    // While the connection needs reconnecting, writes wait too.
    world.fake.state().revoked = true;
    world.fake.expire_access_tokens();
    let (status, body) = world.add_transaction("queued-0003", "Bakery").await;
    assert_eq!(
        (status, &body["status"]),
        (StatusCode::ACCEPTED, &json!("reauthRequired"))
    );
    let (status, body) = world.add_transaction("queued-0004", "Bakery").await;
    assert_eq!(
        (status, &body["outcome"]),
        (StatusCode::ACCEPTED, &json!("waitingToSync")),
        "still kept once the connection is known to need reconnecting"
    );
    // Reconnecting sends them, in order.
    world.fake.state().revoked = false;
    assert_eq!(world.connect().await.1["status"], "connected");
    outbox::drain(&world.money).await.unwrap();
    let keys: Vec<String> = world
        .fake
        .state()
        .applied
        .iter()
        .map(|a| a.2.clone())
        .collect();
    assert_eq!(
        keys,
        ["queued-0001", "queued-0002", "queued-0003", "queued-0004"]
    );
    world.finish();
}

#[test]
fn a_refused_replay_goes_to_review_with_its_reason_and_is_never_resent() {
    on_big_stack(a_refused_replay_goes_to_review_with_its_reason_and_is_never_resent_body);
}

async fn a_refused_replay_goes_to_review_with_its_reason_and_is_never_resent_body() {
    let world = World::connected("money-review", Duration::from_secs(30)).await;
    world.fake.set_down(true);
    let outcomes: Vec<&'static str> = REASONS.iter().copied().chain(["403", "422"]).collect();
    for i in 0..outcomes.len() {
        let key = format!("review-{i:04}");
        assert_eq!(
            world.add_transaction(&key, "Corner Market").await.0,
            StatusCode::ACCEPTED
        );
    }
    world.fake.set_down(false);
    world.fake.state().next_write = outcomes.iter().copied().collect();
    outbox::drain(&world.money).await.unwrap();
    assert!(world.fake.state().applied.is_empty(), "nothing forced");
    let listed = world.listed().await;
    assert_eq!(
        listed["counts"],
        json!({"needsDetails": 0, "waiting": 0, "review": 10, "outcomeUnknown": 0})
    );
    let items = listed["items"].as_array().unwrap();
    for (item, reason) in items.iter().zip(REASONS) {
        assert_eq!(
            (&item["state"], &item["reason"]),
            (&json!("review"), &json!(reason))
        );
        assert!(item["problem"]["message"].is_string());
    }
    assert_eq!(items[8]["problem"]["code"], "insufficient_scope");
    assert_eq!(items[9]["problem"]["code"], "validation_error");

    // Never re-sent by itself.
    let writes = world.api_writes();
    outbox::drain(&world.money).await.unwrap();
    assert_eq!(world.api_writes(), writes);

    // The owner dismisses one (and can bring it back); applied ones can't be dismissed.
    let id = items[0]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        outbox::discard(State(world.money.clone()), Path(id.clone()))
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(world.listed().await["counts"]["review"], 9);
    assert_eq!(
        outbox::restore(State(world.money.clone()), Path(id))
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(world.listed().await["counts"]["review"], 10);

    // Refused while the owner is submitting: the form gets the reason, the review list doesn't.
    world
        .fake
        .state()
        .next_write
        .push_back("409 bank_import_matched");
    let (status, body) = world.add_transaction("review-live", "Corner Market").await;
    assert_eq!(
        (
            status,
            &body["outcome"],
            &body["error"]["details"]["reason"]
        ),
        (
            StatusCode::CONFLICT,
            &json!("rejected"),
            &json!("bank_import_matched")
        )
    );
    assert_eq!(world.listed().await["counts"]["review"], 10);
    world.finish();
}

#[test]
fn tokens_refresh_once_rotate_and_a_revoked_grant_asks_to_reconnect() {
    on_big_stack(tokens_refresh_once_rotate_and_a_revoked_grant_asks_to_reconnect_body);
}

async fn tokens_refresh_once_rotate_and_a_revoked_grant_asks_to_reconnect_body() {
    let world = World::connected("money-refresh", Duration::from_secs(30)).await;
    let sealed_before = world
        .money
        .connection()
        .await
        .unwrap()
        .unwrap()
        .refresh_token_sealed;
    world.fake.expire_access_tokens();
    let paths = [
        "months/current",
        "accounts",
        "transactions",
        "bank-feeds",
        "scheduled-transactions",
    ];
    let results = futures_util::future::join_all(paths.iter().map(|path| world.get(path))).await;
    for (status, body) in &results {
        assert_eq!(
            (*status, &body["status"]),
            (StatusCode::OK, &json!("connected")),
            "{body}"
        );
    }
    assert_eq!(
        world.fake.state().refresh_calls,
        1,
        "concurrent requests refresh once"
    );
    let conn = world.money.connection().await.unwrap().unwrap();
    assert_ne!(conn.refresh_token_sealed, sealed_before);
    assert_eq!(conn.token_generation, 1);
    let vault = KeySource::file(world.key_dir.join("budget.key"))
        .vault(false)
        .unwrap()
        .unwrap();
    assert_eq!(
        vault
            .open(Purpose::RefreshToken, &conn.refresh_token_sealed)
            .as_deref(),
        Some("refresh-3")
    );

    // The next refresh uses the rotated token, and an access token near its end refreshes
    // before any call.
    world.expire_soon().await;
    assert_eq!(
        world.get("months/current?refresh=1").await.0,
        StatusCode::OK
    );
    assert_eq!(world.fake.state().refresh_seen, ["refresh-2", "refresh-3"]);

    // Revoked: reconnect, and say so everywhere.
    world.fake.state().revoked = true;
    world.fake.expire_access_tokens();
    let (status, body) = world.get("months/current?refresh=1").await;
    assert_eq!(
        (status, &body["status"]),
        (StatusCode::UNAUTHORIZED, &json!("reauthRequired"))
    );
    assert_eq!(world.status().await["status"], "reauthRequired");
    assert!(
        world
            .money
            .connection()
            .await
            .unwrap()
            .unwrap()
            .reauth_required
    );

    // Reconnecting clears it.
    world.fake.state().revoked = false;
    assert_eq!(world.connect().await.1["status"], "connected");
    world.finish();
}

#[test]
fn cash_expenses_wait_for_details_then_sync() {
    on_big_stack(cash_expenses_wait_for_details_then_sync_body);
}

async fn cash_expenses_wait_for_details_then_sync_body() {
    let world = World::new("money-cash", Duration::from_secs(30)).await;
    let cash = |body: Value| {
        outbox::add_cash(
            State(world.money.clone()),
            Json(serde_json::from_value(body).unwrap()),
        )
    };
    let entry = json!({"requestId": "cash-0001", "amountCents": 640, "memo": " coffee ", "spentOn": "2026-12-10"});
    // Kept even before the budget is connected.
    let (status, created) = json_of(cash(entry.clone()).await).await;
    assert_eq!(
        (
            status,
            &created["change"]["state"],
            &created["change"]["body"]
        ),
        (
            StatusCode::CREATED,
            &json!("needsDetails"),
            &json!({"date": "2026-12-10", "amountMilliunits": -6400, "memo": "coffee"})
        )
    );
    assert_eq!(json_of(cash(entry).await).await.0, StatusCode::OK);
    let (status, _) =
        json_of(cash(json!({"requestId": "cash-0001", "amountCents": 650})).await).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) =
        json_of(cash(json!({"requestId": "cash-0002", "amountCents": 0})).await).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(world.listed().await["counts"]["needsDetails"], 1);

    world.connect().await;
    // Connecting doesn't send it: the owner hasn't chosen where it goes.
    outbox::drain(&world.money).await.unwrap();
    assert!(world.fake.state().applied.is_empty());
    let id = created["change"]["id"].as_str().unwrap().to_owned();
    let details = |body: Value| {
        outbox::complete(
            State(world.money.clone()),
            Path(id.clone()),
            Json(serde_json::from_value(body).unwrap()),
        )
    };
    let (status, _) = json_of(
        details(json!({"accountId": "checking", "payee": "Cafe", "categoryKind": "category"}))
            .await,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a category kind needs its category"
    );
    let (status, sent) = json_of(details(json!({"accountId": "checking", "payee": "Cafe", "categoryKind": "category", "categoryId": "api-groceries"})).await).await;
    assert_eq!(
        (status, &sent["outcome"]),
        (StatusCode::CREATED, &json!("applied"))
    );
    let applied = world.fake.state().applied.clone();
    assert_eq!(applied.len(), 1);
    assert_eq!(applied[0].2, "cash-0001");
    let row = &world.outbox().await[0];
    assert_eq!(
        &row.body,
        &json!({"date": "2026-12-10", "amountMilliunits": -6400, "memo": "coffee", "accountId": "checking", "payee": "Cafe", "categoryKind": "category", "categoryId": "api-groceries"})
    );
    let (status, body) = json_of(outbox::discard(State(world.money.clone()), Path(id)).await).await;
    assert_eq!(
        (status, &body["code"]),
        (StatusCode::CONFLICT, &json!("alreadyApplied"))
    );
    world.finish();
}

#[test]
fn grocery_outflows_wait_for_prices_the_owner_enters() {
    on_big_stack(grocery_outflows_wait_for_prices_the_owner_enters_body);
}

async fn grocery_outflows_wait_for_prices_the_owner_enters_body() {
    let world = World::connected("money-groceries", Duration::from_secs(30)).await;
    let list = || async { json_of(groceries::list(State(world.money.clone())).await).await };
    let (status, empty) = list().await;
    assert_eq!(
        (status, &empty["items"], &empty["categoryIds"]),
        (StatusCode::OK, &json!([]), &json!([]))
    );
    assert!(empty["message"].is_string());
    assert_eq!(
        world.money.groceries_left().await,
        None,
        "no grocery categories, no figure"
    );

    let (status, saved) = json_of(
        settings(
            State(world.money.clone()),
            Json(SettingsInput {
                budget_id: None,
                grocery_category_ids: Some(vec!["api-groceries".into()]),
            }),
        )
        .await,
    )
    .await;
    assert_eq!(
        (status, &saved["groceryCategoryIds"]),
        (StatusCode::OK, &json!(["api-groceries"]))
    );
    // What's left this month comes from the budget: 205.00 in Groceries.
    assert_eq!(world.money.groceries_left().await, Some(205_000));

    let (status, pending) = list().await;
    assert_eq!(status, StatusCode::OK);
    let items = pending["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    let transaction = items[0]["transactionId"].as_str().unwrap().to_owned();
    assert_eq!(
        (
            &items[0]["payee"],
            &items[0]["amountMilliunits"],
            &items[0]["transactionAmountMilliunits"]
        ),
        (&json!("Corner Market"), &json!(-45_000), &json!(-60_000)),
        "a split counts only its grocery share"
    );
    let sent = &world.fake.state().requests.last().unwrap().1.clone();
    assert!(
        sent.contains("categoryId=api-groceries") && sent.contains("fromDate="),
        "{sent}"
    );

    let log = |body: Value| {
        groceries::log_prices(
            State(world.money.clone()),
            Path(transaction.clone()),
            Json(serde_json::from_value(body).unwrap()),
        )
    };
    let today = crate::foods::today().to_string();
    let input = json!({"requestId": "grocery-0001", "date": today, "items": [
        {"name": "Whole milk", "cents": 389, "amount": 1, "unit": "gal"},
        {"name": "Eggs", "cents": 449, "amount": 12, "unit": "each"},
    ]});
    let (status, first) = json_of(log(input.clone()).await).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, again) = json_of(log(input).await).await;
    assert_eq!(
        (status, &again["priceIds"]),
        (StatusCode::OK, &first["priceIds"])
    );
    let rows: Vec<SelectPriceObservation> = world
        .db
        .read(|tx, s| tx.select(()).from(s.price_observation).all())
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row.origin == "groceryTransaction"
        && row.source_transaction_id.as_deref() == Some(transaction.as_str())
        && row.pantry_item_id.is_none()));
    assert_eq!(list().await.1["items"], json!([]), "itemised");
    // A size is never guessed.
    let missing = serde_json::from_value::<groceries::LogInput>(
        json!({"requestId": "grocery-0002", "date": today, "items": [{"name": "Bread", "cents": 300}]}),
    );
    assert!(missing.is_err());

    // Skipping hides one; un-skipping brings it back.
    let skipped = Path("other-transaction".to_owned());
    assert_eq!(
        groceries::skip(State(world.money.clone()), skipped)
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        groceries::unskip(State(world.money.clone()), Path("other-transaction".into()))
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
    world.finish();
}

#[test]
fn every_golden_fixture_is_classified() {
    for name in fake::FIXTURES {
        let (status, body) = fake::response(name);
        let reply = Reply {
            status,
            etag: None,
            revision: None,
            retry_after: None,
            body,
        };
        match status {
            200..=299 => assert!(reply.ok() && reply.body.is_object(), "{name}"),
            401 => assert_eq!(reply.error_code(), "unauthenticated"),
            403 => assert!(matches!(
                Down::from_reply(&reply),
                Some(Down::ScopeInsufficient(_))
            )),
            // In ynab-rs's words: it may be updating, or out of disk space.
            503 => assert_eq!(
                Down::from_reply(&reply).map(|down| down.message()),
                Some(reply.error()["message"].as_str().unwrap().to_owned())
            ),
            409 => assert!(
                reply
                    .body
                    .pointer("/error/details/reason")
                    .is_some_and(Value::is_string),
                "{name}"
            ),
            404 | 422 | 428 => {
                assert!(Down::from_reply(&reply).is_none() && !reply.error_code().is_empty())
            }
            other => panic!("{name}: unexpected status {other}"),
        }
    }
    for reason in REASONS {
        assert_eq!(
            fake::conflict(reason)["error"]["details"]["reason"],
            *reason
        );
    }
}

#[test]
fn bills_are_on_the_schedule_the_day_they_are_due() {
    on_big_stack(bills_are_on_the_schedule_the_day_they_are_due_body);
}

async fn bills_are_on_the_schedule_the_day_they_are_due_body() {
    use coach_core::schedule::{ItemKind, ScheduleDay, ScheduleSource as _};

    let _held = crate::clock::held::at("2026-12-28T14:00", "America/Chicago");
    let world = World::new("money-bills", Duration::from_secs(30)).await;
    let bills = bills::Bills::new(world.money.clone());
    let on = async |day: &str| {
        let day = ScheduleDay::new(day.parse().unwrap(), crate::clock::zone()).unwrap();
        bills.read(&day).await
    };
    assert!(on("2027-01-01").await.unwrap().is_empty(), "no budget");

    let world = world.connected_now().await;
    let due = on("2027-01-01").await.unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(
        (due[0].title.as_str(), due[0].reason.as_deref()),
        ("Landlord", Some("$900 bill"))
    );
    assert!(matches!(due[0].kind, ItemKind::Bill));
    let asked = world.fake.state().requests.len();
    for day in ["2026-12-28", "2026-12-31", "2027-01-02"] {
        assert!(on(day).await.unwrap().is_empty(), "{day}");
    }
    assert_eq!(
        world.fake.state().requests.len(),
        asked,
        "one answer for all"
    );
    world.finish();
}

#[test]
fn a_small_screen_names_a_bill_and_never_its_amount() {
    on_big_stack(a_small_screen_names_a_bill_and_never_its_amount_body);
}

async fn a_small_screen_names_a_bill_and_never_its_amount_body() {
    let world = World::new("money-glance", Duration::ZERO).await;
    let sources = crate::schedule::sources(
        world.db.clone(),
        world.money.clone(),
        crate::plan::test_library(),
    );
    let ahead = async || json!(crate::glance::still_ahead(&sources).await);
    assert_eq!(ahead().await, json!([]), "no budget");

    let world = world.connected_now().await;
    // After connecting: a login lasts by the real clock.
    let _held = crate::clock::held::at("2027-01-01T14:00", "America/Chicago");
    assert_eq!(
        ahead().await,
        json!([{ "title": "Landlord", "kind": "bill", "at": null, "minutes": null, "path": "/money/bills" }])
    );
    // The rest of the day doesn't wait for the budget.
    world.fake.set_down(true);
    assert_eq!(ahead().await, json!([]));
    world.finish();
}
