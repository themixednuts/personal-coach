//! A queued change may follow the owner's own earlier changes, and nothing else.

use super::*;

const TTL: Duration = Duration::from_secs(30);
const ASSIGN: &str = "months/2026-12/assignments";
const MOVE: &str = "months/2026-12/moves";

impl World {
    /// Queues a change while the budget is updating, so nothing has been sent yet.
    async fn queued(&self, key: &str, call: (&str, &str), revision: Option<i64>, body: Value) {
        self.fake.state().maintenance = true;
        let tag = revision.map(|n| format!("\"rev-{n}\""));
        let mut headers = vec![("idempotency-key", key)];
        headers.extend(tag.as_deref().map(|tag| ("if-match", tag)));
        let body = Some(body).filter(|body| !body.is_null());
        let (status, kept) = self.call(call.0, call.1, &headers, body).await;
        assert_eq!(status, StatusCode::ACCEPTED, "{kept}");
        self.fake.state().maintenance = false;
    }

    async fn queued_transaction(&self, key: &str) {
        let body = json!({"accountId": "checking", "date": "2026-12-10", "payee": "Corner Market", "categoryKind": "category", "categoryId": "api-groceries", "amountMilliunits": -12340});
        self.queued(key, ("POST", "transactions"), None, body).await;
    }

    async fn queued_move(&self, key: &str) {
        let body = json!({"fromCategoryId": "api-groceries", "toCategoryId": "api-rent", "amountMilliunits": 50_000});
        self.queued(key, ("POST", MOVE), Some(7), body).await;
    }

    /// Sets groceries to a figure, seen as $0 before.
    async fn queued_assignment(&self, key: &str, assigned: i64) {
        let body = json!({"categoryId": "api-groceries", "assignedMilliunits": assigned, "previousAssignedMilliunits": 0});
        self.queued(key, ("POST", ASSIGN), Some(7), body).await;
    }

    /// Sends what waits, with this happening to each write in turn.
    async fn sends(&self, happening: &[&'static str]) {
        self.fake.state().next_write = happening.iter().copied().collect();
        outbox::drain(&self.money).await.unwrap();
    }

    /// Each change: its state, and the revision it was sent with.
    async fn ended(&self) -> Vec<(String, String)> {
        let rows = self.outbox().await.into_iter();
        rows.map(|r| {
            (
                r.state,
                r.sent_if_match.unwrap_or_default().replace('"', ""),
            )
        })
        .collect()
    }

    fn assigned(&self, category: &str) -> i64 {
        let key = ("2026-12".to_owned(), category.to_owned());
        self.fake.state().assigned[&key]
    }

    fn received(&self, key: &str) -> Vec<(String, Option<String>, Value)> {
        let state = self.fake.state();
        state
            .writes
            .iter()
            .filter(|w| w.0 == key)
            .cloned()
            .collect()
    }

    /// The server stops and starts again on the same database.
    fn restarted(mut self) -> Self {
        self.money = Money::new(
            self.db.clone(),
            Config {
                base_url: Some(format!("{}/", self.fake.base)),
                key: KeySource::file(self.key_dir.join("budget.key")),
                plan_ttl: TTL,
                other_ttl: TTL,
                replay_every: Duration::from_secs(3600),
                answer_within: Duration::from_secs(4),
            },
        );
        self
    }
}

fn are(ended: &[(String, String)], expected: &[(&str, &str)]) {
    let ended: Vec<(&str, &str)> = ended.iter().map(|(a, b)| (&**a, &**b)).collect();
    assert_eq!(ended, expected);
}

#[test]
fn queued_changes_follow_each_other() {
    on_big_stack(queued_changes_follow_each_other_body);
}

async fn queued_changes_follow_each_other_body() {
    let world = World::connected("chain-row", TTL).await;
    world.queued_transaction("chain-0001").await;
    world.queued_move("chain-0002").await;
    world.queued_move("chain-0003").await;
    world.sends(&[]).await;
    are(
        &world.ended().await,
        &[("applied", ""), ("applied", "rev-8"), ("applied", "rev-9")],
    );
    assert_eq!(world.assigned("api-rent"), 100_000);
    // The revision it was prepared against stays on record.
    let row = &world.outbox().await[2];
    assert_eq!(
        (row.if_match.as_deref(), row.budget_revision),
        (Some("\"rev-7\""), Some(10))
    );
    world.finish();
}

#[test]
fn a_bank_sync_anywhere_in_the_chain_ends_it() {
    on_big_stack(a_bank_sync_anywhere_in_the_chain_ends_it_body);
}

async fn a_bank_sync_anywhere_in_the_chain_ends_it_body() {
    type Case = (&'static [&'static str], [(&'static str, &'static str); 3]);
    // Before the first change: the transaction still lands, on top of a sync nobody has seen, so
    // its receipt is no proof.
    let cases: [Case; 3] = [
        (
            &["bank sync"],
            [("applied", ""), ("review", "rev-7"), ("review", "rev-7")],
        ),
        (
            &["ok", "bank sync"],
            [("applied", ""), ("review", "rev-8"), ("review", "rev-7")],
        ),
        (
            &["ok", "ok", "bank sync"],
            [("applied", ""), ("applied", "rev-8"), ("review", "rev-9")],
        ),
    ];
    for (i, (happening, expected)) in cases.into_iter().enumerate() {
        let world = World::connected(&format!("chain-sync-{i}"), TTL).await;
        world.queued_transaction("chain-0001").await;
        world.queued_move("chain-0002").await;
        world.queued_move("chain-0003").await;
        world.sends(happening).await;
        are(&world.ended().await, &expected);
        let listed = world.listed().await;
        let last = listed["items"].as_array().unwrap().last().unwrap().clone();
        assert_eq!(last["reason"], "revision_changed");
        world.finish();
    }

    // After them all: what they did stands, and a change still open from before goes to review.
    let world = World::connected("chain-sync-after", TTL).await;
    world.queued_transaction("chain-0001").await;
    world.queued_move("chain-0002").await;
    world.sends(&[]).await;
    world.fake.state().bank_sync();
    world.queued_move("chain-0003").await;
    world.sends(&[]).await;
    are(
        &world.ended().await,
        &[("applied", ""), ("applied", "rev-8"), ("review", "rev-9")],
    );
    world.finish();
}

#[test]
fn a_refused_or_discarded_change_ends_the_chain() {
    on_big_stack(a_refused_or_discarded_change_ends_the_chain_body);
}

async fn a_refused_or_discarded_change_ends_the_chain_body() {
    // Refused on its own, it changed nothing: the move still meets the budget it was made for.
    let world = World::connected("chain-refused", TTL).await;
    world.queued_transaction("chain-0001").await;
    world.queued_move("chain-0002").await;
    world.sends(&["422"]).await;
    are(
        &world.ended().await,
        &[("review", ""), ("applied", "rev-7")],
    );
    world.finish();

    let world = World::connected("chain-refused-between", TTL).await;
    world.queued_transaction("chain-0001").await;
    world.queued_transaction("chain-0002").await;
    world.queued_move("chain-0003").await;
    world.sends(&["ok", "422"]).await;
    are(
        &world.ended().await,
        &[("applied", ""), ("review", ""), ("review", "rev-7")],
    );
    // Long settled, it says nothing about a change made since.
    tokio::time::sleep(Duration::from_millis(5)).await;
    world.queued_transaction("chain-0004").await;
    let at_eight =
        json!({"fromCategoryId": null, "toCategoryId": "api-rent", "amountMilliunits": 5_000});
    world
        .queued("chain-0005", ("POST", MOVE), Some(8), at_eight)
        .await;
    world.sends(&[]).await;
    assert_eq!(world.ended().await[4], ("applied".into(), "rev-9".into()));
    world.finish();

    let world = World::connected("chain-discarded", TTL).await;
    world.queued_transaction("chain-0001").await;
    world.queued_transaction("chain-0002").await;
    world.queued_move("chain-0003").await;
    let id = world.outbox().await[1].id.clone();
    let discarded = outbox::discard(State(world.money.clone()), Path(id)).await;
    assert_eq!(discarded.status(), StatusCode::NO_CONTENT);
    world.sends(&[]).await;
    are(
        &world.ended().await,
        &[("applied", ""), ("waiting", ""), ("review", "rev-7")],
    );
    world.finish();
}

#[test]
fn a_change_that_may_have_been_sent_goes_again_exactly_as_it_was() {
    on_big_stack(a_change_that_may_have_been_sent_goes_again_exactly_as_it_was_body);
}

async fn a_change_that_may_have_been_sent_goes_again_exactly_as_it_was_body() {
    // The first answer is lost. Its receipt, when it comes, names the revision it committed,
    // so the second can follow it.
    let world = World::connected("chain-lost-first", TTL).await;
    world.queued_transaction("chain-0001").await;
    world.queued_move("chain-0002").await;
    world.sends(&["lost"]).await;
    are(&world.ended().await, &[("waiting", ""), ("waiting", "")]);
    assert!(world.received("chain-0002").is_empty(), "it waits its turn");
    world.sends(&[]).await;
    are(
        &world.ended().await,
        &[("applied", ""), ("applied", "rev-8")],
    );
    world.finish();

    // And if a bank sync landed meanwhile, it can't.
    let world = World::connected("chain-lost-first-sync", TTL).await;
    world.queued_transaction("chain-0001").await;
    world.queued_move("chain-0002").await;
    world.sends(&["lost"]).await;
    world.fake.state().bank_sync();
    world.sends(&[]).await;
    are(
        &world.ended().await,
        &[("applied", ""), ("review", "rev-8")],
    );
    world.finish();

    // The second answer is lost, a bank sync lands and the server restarts: the same request
    // again, which hears that it was saved.
    let world = World::connected("chain-lost-second", TTL).await;
    world.queued_assignment("chain-0001", 300_000).await;
    world.queued_assignment("chain-0002", 320_000).await;
    world.sends(&["ok", "lost"]).await;
    assert!(world.outbox().await[1].outcome_unknown);
    world.fake.state().bank_sync();
    let world = world.restarted();
    world.sends(&[]).await;
    are(
        &world.ended().await,
        &[("applied", "rev-7"), ("applied", "rev-8")],
    );
    let received = world.received("chain-0002");
    assert_eq!((received.len(), &received[0]), (2, &received[1]));
    assert_eq!(received[0].2["previousAssignedMilliunits"], 300_000);
    assert_eq!(world.assigned("api-groceries"), 320_000);
    assert_eq!(world.outbox().await[1].budget_revision, Some(9));
    world.finish();

    // It never arrived: still the same request, and ynab-rs refuses it because of the sync.
    let world = World::connected("chain-dropped-second", TTL).await;
    world.queued_transaction("chain-0001").await;
    world.queued_move("chain-0002").await;
    world.sends(&["ok", "dropped"]).await;
    world.fake.state().bank_sync();
    world.sends(&[]).await;
    are(
        &world.ended().await,
        &[("applied", ""), ("review", "rev-8")],
    );
    let received = world.received("chain-0002");
    assert_eq!((received.len(), &received[0]), (2, &received[1]));
    world.finish();
}

#[test]
fn a_change_already_sent_is_not_worked_out_again() {
    on_big_stack(a_change_already_sent_is_not_worked_out_again_body);
}

async fn a_change_already_sent_is_not_worked_out_again_body() {
    let world = World::connected("chain-restored", TTL).await;
    world.queued_transaction("chain-0001").await;
    world.queued_move("chain-0002").await;
    let id = world.outbox().await[0].id.clone();
    outbox::discard(State(world.money.clone()), Path(id.clone())).await;
    world.sends(&["dropped"]).await;
    // Brought back, the first change goes in now. The move could follow it, had it not been sent.
    outbox::restore(State(world.money.clone()), Path(id)).await;
    world.sends(&[]).await;
    are(
        &world.ended().await,
        &[("applied", ""), ("review", "rev-7")],
    );
    let received = world.received("chain-0002");
    assert_eq!((received.len(), &received[0]), (2, &received[1]));
    world.finish();
}

#[test]
fn a_restart_partway_carries_on() {
    on_big_stack(a_restart_partway_carries_on_body);
}

async fn a_restart_partway_carries_on_body() {
    let world = World::connected("chain-restart", TTL).await;
    world.queued_transaction("chain-0001").await;
    world.queued_move("chain-0002").await;
    world.queued_move("chain-0003").await;
    world.sends(&["ok", "503"]).await;
    let world = world.restarted();
    world.sends(&[]).await;
    are(
        &world.ended().await,
        &[("applied", ""), ("applied", "rev-8"), ("applied", "rev-9")],
    );
    world.finish();
}

#[test]
fn an_assigned_figure_ends_where_the_owner_set_it_and_a_move_moves_its_amount() {
    on_big_stack(an_assigned_figure_ends_where_the_owner_set_it_and_a_move_moves_its_amount_body);
}

async fn an_assigned_figure_ends_where_the_owner_set_it_and_a_move_moves_its_amount_body() {
    // Set twice: $320, not $300 + $320.
    let world = World::connected("chain-assign-twice", TTL).await;
    world.queued_assignment("chain-0001", 300_000).await;
    world.queued_assignment("chain-0002", 320_000).await;
    world.sends(&[]).await;
    assert_eq!(world.assigned("api-groceries"), 320_000);
    // What the owner entered stays on record beside what was sent.
    let row = &world.outbox().await[1];
    assert_eq!(row.body["previousAssignedMilliunits"], 0);
    let sent = row.sent_body.as_ref().unwrap();
    assert_eq!(sent["previousAssignedMilliunits"], 300_000);
    world.finish();

    // Moved out of, topped up by auto-assign, then set: still $300. Rent isn't touched by it.
    let world = World::connected("chain-move-assign", TTL).await;
    world.queued_move("chain-0001").await;
    let strategy = json!({"strategy": "underfunded"});
    world.sends(&[]).await;
    world
        .queued(
            "chain-0002",
            ("POST", "months/2026-12/auto-assign"),
            Some(8),
            strategy,
        )
        .await;
    world.queued_assignment("chain-0003", 300_000).await;
    world.sends(&[]).await;
    assert_eq!(
        (world.assigned("api-groceries"), world.assigned("api-rent")),
        (300_000, 50_000)
    );
    let sent = world.outbox().await[2].sent_body.clone().unwrap();
    assert_eq!(sent["previousAssignedMilliunits"], -25_000);
    world.finish();

    // Set, then moved out of: $50 less than it was set to.
    let world = World::connected("chain-assign-move", TTL).await;
    world.queued_assignment("chain-0001", 300_000).await;
    world.queued_move("chain-0002").await;
    world.sends(&[]).await;
    assert_eq!(world.assigned("api-groceries"), 250_000);
    world.finish();

    // Another month's figure is another figure.
    let world = World::connected("chain-months", TTL).await;
    world.queued_assignment("chain-0001", 300_000).await;
    let january = json!({"categoryId": "api-groceries", "assignedMilliunits": 90_000, "previousAssignedMilliunits": 0});
    let path = ("POST", "months/2027-01/assignments");
    world.queued("chain-0002", path, Some(7), january).await;
    world.sends(&[]).await;
    assert_eq!(world.ended().await[1], ("applied".into(), "rev-8".into()));
    assert!(world.outbox().await[1].sent_body.is_none());
    world.finish();
}

#[test]
fn a_record_follows_its_own_receipts_and_never_the_budgets() {
    on_big_stack(a_record_follows_its_own_receipts_and_never_the_budgets_body);
}

async fn a_record_follows_its_own_receipts_and_never_the_budgets_body() {
    let edit = |payee: &str| json!({"date": "2026-12-10", "payee": payee, "memo": "", "categoryKind": "ready-to-assign", "amountMilliunits": -5_000, "clearedStatus": "uncleared"});
    let transaction = ("PATCH", "transactions/t-1");
    let approve = ("PATCH", "transactions/t-1/review");
    let world = World::connected("chain-record", TTL).await;
    world
        .fake
        .state()
        .records
        .insert("transactions/t-1".into(), 3);
    // An unrelated change first: the budget's step to 8 says nothing about the transaction.
    world.queued_transaction("chain-0001").await;
    world
        .queued("chain-0002", transaction, Some(3), edit("Corner Market"))
        .await;
    world
        .queued(
            "chain-0003",
            approve,
            Some(3),
            json!({"approved": true, "flag": null}),
        )
        .await;
    // A second edit from the same page would put the first one's payee back.
    world
        .queued("chain-0004", transaction, Some(3), edit("Corner Mkt"))
        .await;
    world.queued_move("chain-0005").await;
    world.sends(&[]).await;
    are(
        &world.ended().await,
        &[
            ("applied", ""),
            ("applied", "rev-3"),
            ("applied", "rev-9"),
            ("review", "rev-3"),
            // The refused edit was queued before it.
            ("review", "rev-7"),
        ],
    );
    world.finish();

    // An edit is a step for the budget, too.
    let world = World::connected("chain-record-budget", TTL).await;
    world
        .fake
        .state()
        .records
        .insert("transactions/t-1".into(), 3);
    world
        .queued("chain-0001", transaction, Some(3), edit("Corner Market"))
        .await;
    world.queued_move("chain-0002").await;
    world.sends(&[]).await;
    assert_eq!(world.ended().await[1], ("applied".into(), "rev-8".into()));
    world.finish();

    // Someone else edited it in between.
    let world = World::connected("chain-record-between", TTL).await;
    world
        .fake
        .state()
        .records
        .insert("transactions/t-1".into(), 3);
    world
        .queued("chain-0001", transaction, Some(3), edit("Corner Market"))
        .await;
    world.sends(&[]).await;
    world.fake.state().bank_sync();
    world
        .fake
        .state()
        .records
        .insert("transactions/t-1".into(), 9);
    world
        .queued(
            "chain-0002",
            approve,
            Some(3),
            json!({"approved": true, "flag": null}),
        )
        .await;
    world.sends(&[]).await;
    assert_eq!(world.ended().await[1], ("review".into(), "rev-8".into()));
    world.finish();

    // Edited, then removed; and a bill skipped, then ended.
    let world = World::connected("chain-record-gone", TTL).await;
    let transfer = json!({"date": "2026-12-10", "amountMilliunits": 5_000, "memo": "", "fromClearedStatus": "uncleared", "toClearedStatus": "uncleared"});
    world
        .queued("chain-0001", ("PATCH", "transfers/x-1"), Some(7), transfer)
        .await;
    world
        .queued(
            "chain-0002",
            ("DELETE", "transfers/x-1"),
            Some(7),
            Value::Null,
        )
        .await;
    let skip = json!({"occurrenceDate": "2026-12-15"});
    world
        .queued(
            "chain-0003",
            ("POST", "scheduled-transactions/s-1/skip"),
            Some(7),
            skip,
        )
        .await;
    world
        .queued(
            "chain-0004",
            ("DELETE", "scheduled-transactions/s-1"),
            Some(7),
            Value::Null,
        )
        .await;
    world.sends(&[]).await;
    are(
        &world.ended().await,
        &[
            ("applied", "rev-7"),
            ("applied", "rev-8"),
            ("applied", "rev-7"),
            ("applied", "rev-10"),
        ],
    );
    world.finish();
}

#[test]
fn each_operation_follows_only_where_it_is_safe() {
    on_big_stack(each_operation_follows_only_where_it_is_safe_body);
}

async fn each_operation_follows_only_where_it_is_safe_body() {
    let named = |name: &str| json!({"name": name, "groupId": "g-1"});
    let hidden = |hidden: bool| json!({"name": "Fun", "groupId": "g-1", "hidden": hidden});
    let account =
        |status: &str| json!({"name": "Cash", "status": status, "replacedByAccountId": null});
    let follow = [
        ("POST", "accounts", named("Savings")),
        ("POST", "category-groups", named("Fun")),
        ("POST", "categories", named("Books")),
        (
            "POST",
            "scheduled-transactions",
            json!({"payee": "Landlord"}),
        ),
        ("PATCH", "accounts/a-1", account("active")),
        ("PATCH", "category-groups/g-1", hidden(false)),
        ("PATCH", "categories/c-1", hidden(false)),
        ("PUT", "categories/c-1/target", json!({"kind": "monthly"})),
        ("PATCH", "payees/p-1", named("Corner Market")),
    ];
    // Confirmed against a balance, a list or a preview.
    let review = [
        (
            "POST",
            "accounts/a-1/reconciliation",
            json!({"statementBalanceMilliunits": 1}),
        ),
        (
            "POST",
            "bank-items/b-1/match",
            json!({"transactionId": "t-1"}),
        ),
        ("POST", "bank-items/b-1/unmatch", Value::Null),
        ("POST", "bank-items/b-1/add", Value::Null),
        ("POST", "bank-items/b-1/leave-out", Value::Null),
        (
            "POST",
            "months/2026-12/auto-assign",
            json!({"strategy": "underfunded"}),
        ),
        (
            "POST",
            "payees/merge",
            json!({"sourcePayeeId": "p-1", "targetPayeeId": "p-2"}),
        ),
        ("DELETE", "payees/p-1", Value::Null),
        ("PATCH", "accounts/a-1", account("closed")),
        ("PATCH", "category-groups/g-1", hidden(true)),
        ("PATCH", "categories/c-1", hidden(true)),
    ];
    let expected = follow
        .map(|call| (call, ("applied", "rev-8")))
        .into_iter()
        .chain(review.map(|call| (call, ("review", "rev-7"))));
    for (i, ((method, path, body), expected)) in expected.enumerate() {
        let world = World::connected(&format!("chain-operation-{i}"), TTL).await;
        world.queued_transaction("chain-0001").await;
        world
            .queued("chain-0002", (method, path), Some(7), body)
            .await;
        world.sends(&[]).await;
        let ended = world.ended().await;
        assert_eq!((&*ended[1].0, &*ended[1].1), expected, "{method} {path}");
        world.finish();
    }

    // Two edits of one thing: the second would put back what the first changed.
    let world = World::connected("chain-same-thing", TTL).await;
    for (i, (path, body)) in [
        ("categories/c-1", hidden(false)),
        ("categories/c-2", hidden(false)),
        ("categories/c-1", hidden(false)),
    ]
    .into_iter()
    .enumerate()
    {
        let key = format!("chain-{i:04}");
        world.queued(&key, ("PATCH", path), Some(7), body).await;
    }
    world.sends(&[]).await;
    are(
        &world.ended().await,
        &[
            ("applied", "rev-7"),
            ("applied", "rev-8"),
            ("review", "rev-7"),
        ],
    );
    world.finish();
}

#[test]
fn only_this_users_receipts_count() {
    on_big_stack(only_this_users_receipts_count_body);
}

async fn only_this_users_receipts_count_body() {
    let world = World::connected("chain-user", TTL).await;
    world.queued_transaction("chain-0001").await;
    world.queued_move("chain-0002").await;
    world.sends(&["ok", "503"]).await;
    world.fake.state().user = "someone-else".into();
    world.connect().await;
    world.sends(&[]).await;
    are(
        &world.ended().await,
        &[("applied", ""), ("review", "rev-7")],
    );
    world.finish();
}
