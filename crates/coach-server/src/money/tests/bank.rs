//! Answers about bank activity, and refusals that depend on what a change is: closing an account
//! that isn't empty, or filing an entry under what is set aside for a card.

use super::*;

const TTL: Duration = Duration::from_secs(30);
const ITEM: &str = "bank-item:[\"feed-checking\",\"bank-1\"]";
const ITEM_PATH: &str = "bank-items/bank-item%3A%5B%22feed-checking%22%2C%22bank-1%22%5D";

fn item(changes: Value) -> Value {
    let mut item = fake::response("bank-items").1["items"][0].clone();
    item["itemId"] = json!(ITEM);
    for (key, value) in changes.as_object().unwrap() {
        item[key] = value.clone();
    }
    item
}

/// Settled for $52.00, and nobody has said yet what it is.
fn undecided() -> Value {
    item(json!({
        "amountMilliunits": -52_000, "transactionId": null, "matchKind": "none",
        "reviewRequired": true, "standing": "start-day",
        "matchCandidates": [{"transactionId": "t-1", "date": "2026-12-10", "payee": "Diner", "memo": "",
            "amountMilliunits": -40_000, "clearedStatus": "uncleared", "approved": true}],
    }))
}

impl World {
    async fn answers(&self, key: &str, action: &str, body: Value) -> (StatusCode, Value) {
        let revision = format!("\"rev-{}\"", self.fake.state().revision);
        let headers = [("idempotency-key", key), ("if-match", revision.as_str())];
        let body = Some(body).filter(|body| !body.is_null());
        let path = format!("{ITEM_PATH}/{action}");
        self.call("POST", &path, &headers, body).await
    }

    async fn bank_item(&self) -> Value {
        let (_, body) = self.get("bank-items?attention=all").await;
        body["data"]["items"][0].clone()
    }
}

#[test]
fn each_answer_about_bank_activity_reaches_the_budget_once() {
    on_big_stack(each_answer_about_bank_activity_reaches_the_budget_once_body);
}

async fn each_answer_about_bank_activity_reaches_the_budget_once_body() {
    let world = World::connected("bank-answers", TTL).await;
    world.fake.state().bank_items = vec![undecided()];
    let target = json!({"transactionId": "t-1"});

    // The entry has the amount it was held for: matched, and still asking which amount is right.
    let (status, matched) = world.answers("bank-0001", "match", target.clone()).await;
    assert_eq!(status, StatusCode::OK, "{matched}");
    assert_eq!(
        (
            &matched["change"]["operation"],
            &matched["change"]["budgetRevision"]
        ),
        (&json!("matchBankItem"), &json!(8)),
        "the revision it committed, for what follows it"
    );
    assert_eq!(world.bank_item().await["reviewRequired"], true);
    // The same match again, as a change of its own, keeps the entry as it is.
    world.answers("bank-0002", "match", target.clone()).await;
    assert_eq!(world.bank_item().await["reviewRequired"], false);
    world.answers("bank-0003", "unmatch", Value::Null).await;
    assert_eq!(world.bank_item().await["reviewRequired"], true);

    // Left out, then added after all; and nothing is added a second time.
    let (_, left_out) = world.answers("bank-0004", "leave-out", Value::Null).await;
    assert_eq!(left_out["change"]["operation"], "leaveOutBankItem");
    let (_, added) = world.answers("bank-0005", "add", Value::Null).await;
    assert_eq!(
        (&added["change"]["operation"], &added["data"]["matchKind"]),
        (&json!("addBankItem"), &json!("imported"))
    );
    let (status, again) = world.answers("bank-0006", "add", Value::Null).await;
    assert_eq!(
        (status, &again["outcome"], &again["error"]["message"]),
        (
            StatusCode::CONFLICT,
            &json!("rejected"),
            &json!("That bank activity is in your Budget already.")
        )
    );
    assert_eq!(world.fake.state().applied.len(), 5);
    world.finish();
}

#[test]
fn a_queued_answer_is_added_once_or_goes_to_review() {
    on_big_stack(a_queued_answer_is_added_once_or_goes_to_review_body);
}

async fn a_queued_answer_is_added_once_or_goes_to_review_body() {
    // Added, but the answer is lost: asking again hears that it was, and adds nothing.
    let world = World::connected("bank-lost", TTL).await;
    world.fake.state().bank_items = vec![undecided()];
    world.fake.state().next_write.push_back("lost");
    let (status, lost) = world.answers("bank-0001", "add", Value::Null).await;
    assert_eq!(
        (status, &lost["change"]["outcomeUnknown"]),
        (StatusCode::ACCEPTED, &json!(true))
    );
    outbox::drain(&world.money).await.unwrap();
    assert_eq!(world.fake.state().writes.len(), 2);
    assert_eq!(world.fake.state().applied.len(), 1);
    assert_eq!(outbox::applied(&world.money).await.len(), 1);
    world.finish();

    // Answered elsewhere while it waited, whether or not it had been sent: to review, and why.
    for (i, first) in ["503", "dropped"].into_iter().enumerate() {
        let world = World::connected(&format!("bank-queued-{i}"), TTL).await;
        world.fake.state().bank_items = vec![undecided()];
        world.fake.state().next_write.push_back(first);
        let (status, _) = world.answers("bank-0001", "add", Value::Null).await;
        assert_eq!(status, StatusCode::ACCEPTED, "{first}");
        world.fake.state().bank_items[0]["transactionId"] = json!("t-1");
        outbox::drain(&world.money).await.unwrap();
        outbox::drain(&world.money).await.unwrap();
        let listed = world.listed().await;
        let kept = &listed["items"][0];
        assert_eq!(
            (&kept["state"], &kept["reason"], &kept["outcomeUnknown"]),
            (&json!("review"), &json!("bank_feed_changed"), &json!(false)),
            "{first}"
        );
        assert_eq!(
            kept["problem"]["message"],
            "That bank activity is in your Budget already."
        );
        assert_eq!(world.fake.state().writes.len(), 2, "not sent again");
        assert!(world.fake.state().applied.is_empty());
        world.finish();
    }
}

#[test]
fn closing_an_account_that_is_not_empty_is_refused_for_good() {
    on_big_stack(closing_an_account_that_is_not_empty_is_refused_for_good_body);
}

async fn closing_an_account_that_is_not_empty_is_refused_for_good_body() {
    let why = "Checking still has a balance. Move that to another account, or reconcile it to zero, and then close it.";
    let world = World::connected("bank-closing", TTL).await;
    world.fake.state().kept_open.insert("checking".into(), why);
    let close = json!({"name": "Checking", "status": "closed", "replacedByAccountId": null});
    let headers = |key| [("idempotency-key", key), ("if-match", "\"rev-7\"")];
    let (status, refused) = world
        .call(
            "PATCH",
            "accounts/checking",
            &headers("close-0001"),
            Some(close.clone()),
        )
        .await;
    assert_eq!(
        (status, &refused["outcome"], &refused["error"]["message"]),
        (StatusCode::CONFLICT, &json!("rejected"), &json!(why))
    );

    // The first try never got through. ynab-rs looks for its receipt before it looks at the
    // account, so the refusal says that it wasn't closed.
    world.fake.state().next_write.push_back("dropped");
    world
        .call(
            "PATCH",
            "accounts/checking",
            &headers("close-0002"),
            Some(close),
        )
        .await;
    outbox::drain(&world.money).await.unwrap();
    let listed = world.listed().await;
    let kept = &listed["items"][0];
    assert_eq!(
        (&kept["state"], &kept["reason"], &kept["outcomeUnknown"]),
        (&json!("review"), &json!("lifecycle"), &json!(false))
    );
    world.finish();
}

#[test]
fn an_entry_under_what_is_set_aside_for_a_card_is_refused() {
    on_big_stack(an_entry_under_what_is_set_aside_for_a_card_is_refused_body);
}

async fn an_entry_under_what_is_set_aside_for_a_card_is_refused_body() {
    let world = World::connected("bank-card-category", TTL).await;
    world.fake.state().payment_categories = vec!["visa-payment"];
    let input = json!({"requestId": "card-0001", "amountCents": 4_000});
    let input = Json(serde_json::from_value(input).unwrap());
    let (_, cash) = json_of(outbox::add_cash(State(world.money.clone()), input).await).await;
    let id = cash["change"]["id"].as_str().unwrap().to_owned();
    let details = json!({"accountId": "checking", "payee": "Visa", "categoryKind": "category", "categoryId": "visa-payment"});
    let details = Json(serde_json::from_value(details).unwrap());
    let sent = outbox::complete(State(world.money.clone()), Path(id), details).await;
    let (status, refused) = json_of(sent).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
    // It comes back for another category, in no balance.
    let listed = world.listed().await;
    assert_eq!(listed["items"][0]["state"], "needsDetails");
    assert!(world.fake.state().applied.is_empty());
    world.finish();
}
