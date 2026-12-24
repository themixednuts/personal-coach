//! What happens when answers are slow, lost or refused: a budget change is never applied twice,
//! never lost, and never described as something it isn't.

use super::*;

const TTL: Duration = Duration::from_secs(30);

async fn pause(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

async fn discard(world: &World, id: &Value) -> (StatusCode, Value) {
    let id = id.as_str().unwrap().to_owned();
    json_of(outbox::discard(State(world.money.clone()), Path(id)).await).await
}

async fn add_cash(world: &World, body: Value) -> (StatusCode, Value) {
    let input = Json(serde_json::from_value(body).unwrap());
    json_of(outbox::add_cash(State(world.money.clone()), input).await).await
}

async fn complete(world: &World, id: &Value, payee: &str) -> (StatusCode, Value) {
    let details = json!({"accountId": "checking", "payee": payee, "categoryKind": "category", "categoryId": "api-groceries"});
    let response = outbox::complete(
        State(world.money.clone()),
        Path(id.as_str().unwrap().to_owned()),
        Json(serde_json::from_value(details).unwrap()),
    );
    json_of(response.await).await
}

#[test]
fn a_lost_answer_may_be_saved_until_a_resend_settles_it() {
    on_big_stack(a_lost_answer_may_be_saved_until_a_resend_settles_it_body);
}

async fn a_lost_answer_may_be_saved_until_a_resend_settles_it_body() {
    let world = World::connected("money-lost", TTL).await;
    world.fake.state().lose_answer = true;
    let (status, body) = world.add_transaction("lost-0001", "Corner Market").await;
    assert_eq!(
        (status, &body["outcome"], &body["change"]["outcomeUnknown"]),
        (StatusCode::ACCEPTED, &json!("waitingToSync"), &json!(true))
    );
    assert!(
        body["message"].as_str().unwrap().contains("may already be"),
        "{body}"
    );
    assert_eq!(world.listed().await["counts"]["outcomeUnknown"], 1);
    // Throwing it away now, and entering it again, would record it twice.
    let id = &body["change"]["id"];
    let (status, refused) = discard(&world, id).await;
    assert_eq!(
        (status, &refused["code"]),
        (StatusCode::CONFLICT, &json!("outcomeUnknown"))
    );
    // Pressing the button again sends the same key, and hears that it was saved.
    let (status, again) = world.add_transaction("lost-0001", "Corner Market").await;
    assert_eq!(
        (
            status,
            &again["outcome"],
            &again["change"]["outcomeUnknown"]
        ),
        (StatusCode::CREATED, &json!("applied"), &json!(false))
    );
    assert_eq!(world.fake.state().applied.len(), 1, "applied once");
    assert_eq!(discard(&world, id).await.1["code"], "alreadyApplied");

    // Maintenance turned this one away before looking at it, so it can be discarded.
    world.fake.state().maintenance = true;
    let (_, turned_away) = world.add_transaction("lost-0002", "Bakery").await;
    assert_eq!(turned_away["change"]["outcomeUnknown"], false);
    let id = &turned_away["change"]["id"];
    assert_eq!(discard(&world, id).await.0, StatusCode::NO_CONTENT);
    // A form still open on it doesn't bring it back.
    world.fake.state().maintenance = false;
    let (status, body) = world.add_transaction("lost-0002", "Bakery").await;
    assert_eq!(
        (status, &body["code"]),
        (StatusCode::CONFLICT, &json!("changeDiscarded"))
    );

    // A refusal that says nothing about the first send leaves the doubt in place.
    world.fake.state().lose_answer = true;
    world.add_transaction("lost-0003", "Cafe").await;
    world.fake.state().access_refused = true;
    outbox::drain(&world.money).await.unwrap();
    let listed = world.listed().await;
    let item = &listed["items"][0];
    assert_eq!(
        (&item["state"], &item["outcomeUnknown"]),
        (&json!("review"), &json!(true))
    );
    world.finish();
}

#[test]
fn a_slow_budget_is_answered_for_in_time_and_the_change_finishes_by_itself() {
    on_big_stack(a_slow_budget_is_answered_for_in_time_and_the_change_finishes_by_itself_body);
}

async fn a_slow_budget_is_answered_for_in_time_and_the_change_finishes_by_itself_body() {
    let within = Duration::from_millis(150);
    let world = World::answering("money-slow", TTL, within)
        .await
        .connected_now()
        .await;
    let slow = Some(Duration::from_millis(600));
    world.fake.state().api_delay = slow;
    let started = Instant::now();
    let (status, body) = world.add_transaction("slow-0001", "Corner Market").await;
    assert!(started.elapsed() < Duration::from_millis(500), "too late");
    assert_eq!(
        (status, &body["outcome"], &body["change"]["outcomeUnknown"]),
        (StatusCode::ACCEPTED, &json!("waitingToSync"), &json!(true))
    );
    pause(800).await;
    assert_eq!(outbox::applied(&world.money).await.len(), 1);

    // Refused after the form was answered: the owner still hears of it, on the review list.
    world.fake.state().api_delay = slow;
    world.fake.state().next_write.push_back("422");
    let (status, _) = world.add_transaction("slow-0002", "Corner Market").await;
    assert_eq!(status, StatusCode::ACCEPTED);
    world.reviews(1).await;

    // A read that hangs is "unreachable" in time, too.
    world.fake.state().api_delay = slow;
    let started = Instant::now();
    let (status, body) = world.get("accounts").await;
    assert!(started.elapsed() < Duration::from_millis(500), "too late");
    assert_eq!(
        (status, &body["status"]),
        (StatusCode::SERVICE_UNAVAILABLE, &json!("unreachable"))
    );
    world.finish();
}

impl World {
    /// Waits until the budget has a write to answer.
    async fn sending(&self) {
        while self.fake.state().writes.is_empty() {
            pause(5).await;
        }
    }

    /// Waits until this many changes are up for review: how long sending takes depends on how
    /// busy the machine is.
    async fn reviews(&self, count: i64) {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let listed = self.listed().await["counts"]["review"].clone();
            if listed == count {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "{listed} for review, not {count}"
            );
            pause(25).await;
        }
    }
}

#[test]
fn a_refusal_nobody_waited_for_goes_to_review() {
    on_big_stack(a_refusal_nobody_waited_for_goes_to_review_body);
}

async fn a_refusal_nobody_waited_for_goes_to_review_body() {
    let world = World::connected("money-hangup", TTL).await;
    world.fake.state().api_delay = Some(Duration::from_millis(400));
    world.fake.state().next_write.push_back("422");
    // The browser goes away while the change is being sent. Not after a fixed time: on a busy
    // machine that could be before the change was even recorded, with nothing to refuse.
    tokio::select! {
        biased;
        () = world.sending() => {}
        _ = world.add_transaction("hangup-0001", "Corner Market") => panic!("it was answered"),
    }
    world.reviews(1).await;
    world.finish();
}

#[test]
fn a_refused_cash_entry_comes_back_for_new_details() {
    on_big_stack(a_refused_cash_entry_comes_back_for_new_details_body);
}

async fn a_refused_cash_entry_comes_back_for_new_details_body() {
    let world = World::connected("money-cash-refused", TTL).await;
    let entry = json!({"requestId": "cash-refused-1", "amountCents": 640, "memo": "coffee"});
    let (_, created) = add_cash(&world, entry).await;
    let id = &created["change"]["id"];
    // ynab-rs takes payees up to 100 characters.
    let (status, body) = complete(&world, id, &"x".repeat(101)).await;
    assert_eq!(
        (status, &body["code"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!("invalidDetails"))
    );

    world.fake.state().next_write.push_back("422");
    let (status, refused) = complete(&world, id, "Cafe").await;
    assert_eq!(
        (status, &refused["outcome"], &refused["error"]["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("rejected"),
            &json!("validation_error")
        )
    );
    let listed = world.listed().await;
    let item = &listed["items"][0];
    assert_eq!(
        (&item["state"], &item["problem"]["code"]),
        (&json!("needsDetails"), &json!("validation_error")),
        "the expense is still here"
    );

    // Refused on a replay, it comes back too.
    world.fake.state().maintenance = true;
    assert_eq!(complete(&world, id, "Cafe").await.0, StatusCode::ACCEPTED);
    world.fake.state().maintenance = false;
    world.fake.state().next_write.push_back("404");
    outbox::drain(&world.money).await.unwrap();
    assert_eq!(world.listed().await["counts"]["needsDetails"], 1);

    let (status, sent) = complete(&world, id, "Corner Cafe").await;
    assert_eq!(
        (status, &sent["outcome"], &sent["change"]["problem"]),
        (StatusCode::CREATED, &json!("applied"), &Value::Null)
    );
    assert_eq!(world.fake.state().applied.len(), 1);
    world.finish();
}

#[test]
fn creating_accounts_groups_and_categories_needs_the_revision() {
    on_big_stack(creating_accounts_groups_and_categories_needs_the_revision_body);
}

async fn creating_accounts_groups_and_categories_needs_the_revision_body() {
    let world = World::connected("money-create", TTL).await;
    for (i, path) in ["accounts", "category-groups", "categories"]
        .into_iter()
        .enumerate()
    {
        let body = Some(json!({"name": "Pets", "groupId": "api-bills"}));
        let key = format!("create-{i:04}");
        let bare = [("idempotency-key", key.as_str())];
        let (status, refused) = world.call("POST", path, &bare, body.clone()).await;
        assert_eq!(
            (status, &refused["code"]),
            (
                StatusCode::PRECONDITION_REQUIRED,
                &json!("revisionRequired")
            ),
            "{path}"
        );
        let revision = format!("\"rev-{}\"", world.fake.state().revision);
        let headers = [bare[0], ("if-match", revision.as_str())];
        let (_, created) = world.call("POST", path, &headers, body).await;
        assert_eq!(created["outcome"], "applied", "{path}: {created}");
    }
    world.finish();
}

#[test]
fn a_read_never_outlives_a_change_in_the_cache() {
    on_big_stack(a_read_never_outlives_a_change_in_the_cache_body);
}

async fn a_read_never_outlives_a_change_in_the_cache_body() {
    let world = World::connected("money-stale", TTL).await;
    // The read is answered from before the change, and arrives after it.
    world.fake.state().api_delay = Some(Duration::from_millis(400));
    let (before, _) = tokio::join!(world.get("accounts"), async {
        pause(100).await;
        world.add_transaction("stale-0001", "Corner Market").await
    });
    assert_eq!(before.1["revision"], 7);
    let (_, after) = world.get("accounts").await;
    assert_eq!(
        (&after["revision"], &after["source"]),
        (&json!(8), &json!("live"))
    );

    // A change whose answer was lost may be in, so what was read before it is stale.
    world.fake.state().lose_answer = true;
    world.add_transaction("stale-0002", "Corner Market").await;
    assert_eq!(world.get("accounts").await.1["revision"], 9);
    world.finish();
}

#[test]
fn reconnecting_during_a_refresh_keeps_the_new_connection() {
    on_big_stack(reconnecting_during_a_refresh_keeps_the_new_connection_body);
}

async fn reconnecting_during_a_refresh_keeps_the_new_connection_body() {
    let world = World::connected("money-reconnect", TTL).await;
    world.expire_soon().await;
    world.fake.state().token_delay = Some(Duration::from_millis(400));
    let (_, connected) = tokio::join!(world.get("accounts"), async {
        pause(100).await;
        world.fake.state().user = "someone-else".into();
        world.connect().await
    });
    assert_eq!(connected.1["status"], "connected");
    // The old connection's refresh finished last; it must not replace the new tokens.
    let sent = world.fake.state().authorization_headers.len();
    assert_eq!(world.get("accounts?refresh=1").await.0, StatusCode::OK);
    let token = world.fake.state().authorization_headers[sent].clone();
    assert_eq!(world.fake.user_of(&token), "someone-else");
    world.finish();
}

#[test]
fn a_change_sent_as_one_user_is_never_resent_as_another() {
    on_big_stack(a_change_sent_as_one_user_is_never_resent_as_another_body);
}

async fn a_change_sent_as_one_user_is_never_resent_as_another_body() {
    let world = World::connected("money-users", TTL).await;
    world.fake.state().lose_answer = true;
    world.add_transaction("users-0001", "Corner Market").await;
    // Turned away unread, so it is safe to send as anyone.
    world.fake.state().maintenance = true;
    let (_, second) = world.add_transaction("users-0002", "Bakery").await;
    assert_eq!(second["outcome"], "waitingToSync");
    world.fake.state().maintenance = false;

    world.fake.state().user = "someone-else".into();
    world.connect().await;
    outbox::drain(&world.money).await.unwrap();
    let keys: Vec<String> = world
        .fake
        .state()
        .applied
        .iter()
        .map(|a| a.2.clone())
        .collect();
    assert_eq!(keys, ["users-0001", "users-0002"], "each applied once");
    let listed = world.listed().await;
    let item = &listed["items"][0];
    assert_eq!(
        (
            &item["state"],
            &item["problem"]["code"],
            &item["outcomeUnknown"]
        ),
        (&json!("review"), &json!("differentUser"), &json!(true))
    );
    // It can't be settled by resending any more, so the owner may put it away.
    assert_eq!(discard(&world, &item["id"]).await.0, StatusCode::NO_CONTENT);
    world.finish();
}

#[test]
fn one_request_id_sent_twice_at_once_keeps_one_entry() {
    on_big_stack(one_request_id_sent_twice_at_once_keeps_one_entry_body);
}

async fn one_request_id_sent_twice_at_once_keeps_one_entry_body() {
    let world = World::connected("money-twice", TTL).await;
    let entry = |cents: i64| json!({"requestId": "twice-0001", "amountCents": cents});
    let (one, two) = tokio::join!(add_cash(&world, entry(640)), add_cash(&world, entry(650)));
    let mut statuses = [one.0, two.0];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::CREATED, StatusCode::CONFLICT]);

    let (one, two) = tokio::join!(
        world.add_transaction("twice-0002", "Corner Market"),
        world.add_transaction("twice-0002", "Bakery")
    );
    let mut statuses = [one.0, two.0];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::CREATED, StatusCode::CONFLICT]);
    world.finish();
}

#[test]
fn a_grocery_transaction_is_itemised_once() {
    on_big_stack(a_grocery_transaction_is_itemised_once_body);
}

async fn a_grocery_transaction_is_itemised_once_body() {
    let world = World::connected("money-itemise", TTL).await;
    let log = |request: &str, transaction: &str| {
        let today = crate::foods::today().to_string();
        let input = json!({"requestId": request, "date": today, "items": [{"name": "Whole milk", "cents": 389, "amount": 1, "unit": "gal"}]});
        groceries::log_prices(
            State(world.money.clone()),
            Path(transaction.to_owned()),
            Json(serde_json::from_value(input).unwrap()),
        )
    };
    let (status, _) = json_of(log("itemise-0001", "t-1").await).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, body) = json_of(log("itemise-0002", "t-1").await).await;
    assert_eq!(
        (status, &body["code"]),
        (StatusCode::CONFLICT, &json!("alreadyItemised"))
    );
    let (status, body) = json_of(log("itemise-0001", "t-2").await).await;
    assert_eq!(
        (status, &body["code"]),
        (StatusCode::CONFLICT, &json!("requestIdReused"))
    );
    assert_eq!(world.prices().await, 1);
    world.finish();
}
