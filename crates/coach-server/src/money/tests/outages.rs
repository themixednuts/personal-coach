//! What happens when answers are slow, lost or refused: a budget change is never applied twice,
//! never lost, and never described as something it isn't.

use super::*;

const TTL: Duration = Duration::from_secs(30);

async fn pause(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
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
