use serde_json::{Value, json};

use super::*;
use crate::clock::held;
use crate::pantry::tests::Kitchen;
use crate::recipes::nutrition::test_support::usda;
use crate::storage::InsertWorkoutSession;

const YOGURT: &str = "Yogurt, Greek, plain, whole milk";

async fn kitchen(name: &str) -> Kitchen {
    let mut kitchen = Kitchen::new(name).await;
    let db = &kitchen.db;
    kitchen.app = std::mem::take(&mut kitchen.app)
        .nest("/v1/eat-now", routes(db.clone()))
        .nest("/v1/supplements", supplements::routes(db.clone()))
        .nest("/v1/goals", crate::goals::routes(db.clone()))
        .nest("/v1/usual-sleep", crate::awake::routes(db.clone()))
        .nest("/v1/nutrition", crate::nutrition::routes(db.clone()));
    kitchen
}

async fn ok(kitchen: &Kitchen, method: &str, path: &str, body: Value) -> Value {
    let (status, answer) = kitchen.send(method, path, body).await;
    assert!((200..300).contains(&status), "{path}: {status} {answer}");
    answer
}

async fn now(kitchen: &Kitchen) -> Value {
    ok(kitchen, "GET", "/v1/eat-now", Value::Null).await
}

fn names(now: &Value) -> Vec<&str> {
    let offers = now["offers"].as_array().unwrap();
    offers.iter().map(|o| o["name"].as_str().unwrap()).collect()
}

fn offer<'a>(now: &'a Value, name: &str) -> &'a Value {
    let mut offers = now["offers"].as_array().unwrap().iter();
    offers.find(|offer| offer["name"] == name).unwrap()
}

fn left(kcal: Option<u32>, protein_g: Option<u32>, about: bool) -> Value {
    json!({"kcal": kcal, "proteinG": protein_g, "kcalAbout": about, "proteinAbout": about})
}

async fn goal(kitchen: &Kitchen, fields: Value) {
    let version = ok(kitchen, "GET", "/v1/goals", Value::Null).await["version"].clone();
    let mut goal = json!({"version": version, "weightLb": "", "heightIn": "", "exercise": "", "calories": "",
        "proteinG": "", "fatG": "", "cuisinePreferences": [], "avoidFoods": []});
    goal.as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    ok(kitchen, "PUT", "/v1/goals", goal).await;
}

async fn shake(kitchen: &Kitchen) -> String {
    let shake = json!({"name": "Sample shake", "kind": "shake", "often": "whenever", "parts": [
        {"name": "Pretend whey", "amount": 30, "unit": "g", "source": "packageLabel",
            "values": {"calories": 120, "proteinG": 24}}]});
    let body = json!({"requestId": "shake-0001", "supplement": shake});
    let view = ok(kitchen, "POST", "/v1/supplements", body).await;
    view["items"][0]["id"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn an_empty_kitchen_offers_nothing_ready_and_makes_nothing_up() {
    let kitchen = kitchen("eat-now-empty").await;
    let now = now(&kitchen).await;
    let offers = now["offers"].as_array().unwrap();
    assert!(
        offers.iter().all(|offer| offer["kind"] == "cook"),
        "{offers:?}"
    );
    assert_eq!(now["left"], left(None, None, false));
}

#[tokio::test]
async fn ready_food_is_one_tap_into_the_diary_and_out_of_the_kitchen() {
    let _held = held::at("2026-12-20T15:00", "America/Chicago");
    let kitchen = kitchen("eat-now-ready").await;
    let yogurt = kitchen
        .add("yogurt-0001", "Greek yogurt", json!(500), "g")
        .await;
    kitchen
        .add("steak-00001", "Beef steak", json!(1), "lb")
        .await;
    let before = now(&kitchen).await;
    assert_eq!(names(&before)[0], "Greek yogurt", "{before}");
    assert!(!names(&before).contains(&"Beef steak"), "it is raw");
    assert_eq!(
        offer(&before, "Greek yogurt")["proteinG"],
        Value::Null,
        "nobody knows it yet"
    );

    kitchen
        .db
        .write(|tx, s| usda(tx, s, &[(YOGURT, 100.0, 9.0)]))
        .await
        .unwrap();
    let after = now(&kitchen).await;
    let offered = offer(&after, "Greek yogurt");
    assert_eq!(
        (
            &offered["portion"],
            &offered["proteinG"],
            &offered["kcal"],
            &offered["about"]
        ),
        (&json!("6 oz"), &json!(15), &json!(170), &json!(true))
    );
    assert_eq!(
        offered["why"], "About 15 g protein, nothing to cook",
        "{offered}"
    );

    let eat = format!("/v1/pantry/{yogurt}/eat");
    let one = json!({"requestId": "eat-yogurt-1", "servings": 1});
    let eaten = ok(&kitchen, "POST", &eat, one.clone()).await;
    assert_eq!(
        (&eaten["foodLogged"], &eaten["item"]["quantity"]),
        (&json!(true), &json!(330.0))
    );
    ok(&kitchen, "POST", &eat, one).await;
    let entries = kitchen.db.food_entries("2026-12-20".into()).await.unwrap();
    assert_eq!(entries.len(), 1, "twice is once");
    assert_eq!(
        (entries[0].1.protein_g, entries[0].1.calories),
        (Some(15), Some(170))
    );
    // Undoing it takes it out of the diary too.
    let undo = format!("/v1/pantry/events/{}/undo", eaten["item"]["lastEvent"]);
    ok(
        &kitchen,
        "POST",
        &undo,
        json!({"requestId": "undo-yogurt-1"}),
    )
    .await;
    let entries = kitchen.db.food_entries("2026-12-20".into()).await.unwrap();
    assert!(entries.is_empty());
    assert_eq!(kitchen.quantity(&yogurt).await, 500.0);
}

#[tokio::test]
async fn a_carton_nobody_weighed_is_less_and_nobody_says_how_much() {
    let kitchen = kitchen("eat-now-carton").await;
    let yogurt = kitchen
        .add("yogurt-0002", "Greek yogurt", json!(1), "carton")
        .await;
    let eat = format!("/v1/pantry/{yogurt}/eat");
    let one = json!({"requestId": "eat-yogurt-2", "servings": 1});
    let eaten = ok(&kitchen, "POST", &eat, one).await;
    assert_eq!(
        (&eaten["item"]["quantity"], &eaten["item"]["approximate"]),
        (&json!(1.0), &json!(true))
    );
    let entries = kitchen.db.food_entries(clock::today().to_string());
    let entries = entries.await.unwrap();
    assert_eq!(entries[0].1.protein_g, None, "unknown is not zero");
    let beef = kitchen
        .add("beef-000001", "Beef steak", json!(1), "lb")
        .await;
    let raw = json!({"requestId": "eat-beef-0001", "servings": 1});
    let path = format!("/v1/pantry/{beef}/eat");
    assert_eq!(kitchen.send("POST", &path, raw).await.0, 422);
}

#[tokio::test]
async fn a_saved_shake_is_offered_and_comes_first_after_a_workout() {
    let _held = held::at("2026-12-20T18:00", "America/Chicago");
    let kitchen = kitchen("eat-now-shake").await;
    goal(&kitchen, json!({"calories": "2400", "proteinG": "160"})).await;
    let id = shake(&kitchen).await;
    kitchen
        .add("banana-0001", "Bananas", json!(4), "each")
        .await;
    let before = now(&kitchen).await;
    assert_eq!(before["left"], left(Some(2400), Some(160), false));
    assert_eq!(offer(&before, "Sample shake")["id"], id.as_str());

    kitchen
        .db
        .write_fixture(|tx, s| {
            let context = serde_json::from_value(json!({"goal": "strength", "experience": "beginner",
                "targets": [], "loseFat": false, "units": "lb", "limitations": [], "equipment": []}))
            .unwrap();
            let at = crate::storage::time_text(clock::now() - SignedDuration::from_mins(40));
            tx.insert(s.workout_session)
                .values([InsertWorkoutSession::new(
                    "workout-01",
                    "request-01",
                    "{}",
                    "Upper",
                    json!({}),
                    context,
                )
                .with_started_at(&at)
                .with_finished_at(&at)])
                .execute()?;
            Ok(())
        })
        .await
        .unwrap();
    let after = now(&kitchen).await;
    assert_eq!(after["afterWorkout"], true);
    assert_eq!(names(&after)[0], "Sample shake");
    assert_eq!(
        after["offers"][0]["why"],
        "24 g protein after your workout, nothing to cook"
    );

    let taken = json!({"requestId": "take-shake-1", "seen": 0});
    let path = format!("/v1/supplements/{id}/taken");
    ok(&kitchen, "POST", &path, taken).await;
    let had = now(&kitchen).await;
    assert_eq!(had["left"], left(Some(2280), Some(136), false));
    let last = names(&had)
        .into_iter()
        .rfind(|name| ["Sample shake", "Bananas"].contains(name));
    assert_eq!(last, Some("Sample shake"), "they had one");
}

#[tokio::test]
async fn after_midnight_it_is_still_the_day_they_got_up() {
    let kitchen = kitchen("eat-now-late").await;
    {
        let _held = held::at("2026-12-20T21:00", "America/Chicago");
        goal(&kitchen, json!({"calories": "2400", "proteinG": "160"})).await;
        let hours = json!({"asleep": "04:00", "awake": "12:00"});
        ok(&kitchen, "PUT", "/v1/usual-sleep", hours).await;
        let food = json!({"requestId": uuid::Uuid::new_v4(), "name": "Pretend stew", "portion": "1 bowl",
            "source": "estimate", "calories": "700", "proteinG": "40",
            "carbsG": "", "fatG": ""});
        ok(&kitchen, "POST", "/v1/nutrition/diary/2026-12-20", food).await;
    }
    let _held = held::at("2026-12-21T01:30", "America/Chicago");
    let now = now(&kitchen).await;
    assert_eq!(
        (&now["day"], &now["late"]),
        (&json!("2026-12-20"), &json!(true))
    );
    assert_eq!(now["left"], left(Some(1700), Some(120), true));
}

#[tokio::test]
async fn numbers_that_are_off_stay_off_and_avoided_food_stays_out() {
    let kitchen = kitchen("eat-now-off").await;
    kitchen
        .db
        .write(|tx, s| usda(tx, s, &[(YOGURT, 100.0, 9.0)]))
        .await
        .unwrap();
    kitchen
        .add("yogurt-0003", "Greek yogurt", json!(500), "g")
        .await;
    kitchen
        .add("salmon-0003", "Smoked salmon", json!(200), "g")
        .await;
    shake(&kitchen).await;
    let fields = json!({"proteinG": "160", "foodNumbersOff": true, "avoidFoods": ["fish"]});
    goal(&kitchen, fields).await;
    let now = now(&kitchen).await;
    assert!(!names(&now).contains(&"Smoked salmon"));
    assert_eq!(now["left"]["proteinG"], Value::Null);
    for offer in now["offers"].as_array().unwrap() {
        assert_eq!(
            (&offer["proteinG"], &offer["kcal"]),
            (&Value::Null, &Value::Null)
        );
        assert!(!offer["why"].as_str().unwrap().contains(" g "), "{offer}");
    }
}

#[tokio::test]
async fn leftovers_come_before_they_go_off_and_not_after() {
    let kitchen = kitchen("eat-now-leftovers").await;
    kitchen.recipe("stew", &["2 lb beef", "1 onion"]).await;
    let day = |ago: i64| {
        let today = clock::today();
        today
            .saturating_sub(jiff::Span::new().days(ago))
            .to_string()
    };
    for (id, ago) in [("cook-old-01", 6), ("cook-new-01", 3)] {
        let input = json!({"requestId": id, "day": day(ago), "deductPantry": false, "again": true});
        ok(&kitchen, "POST", "/v1/cooking/recipes/stew/complete", input).await;
        let keep = json!({"requestId": format!("keep-{id}"), "servings": 2, "location": "fridge"});
        ok(
            &kitchen,
            "POST",
            &format!("/v1/cooking/cooks/{id}/leftovers"),
            keep,
        )
        .await;
    }
    kitchen
        .add("banana-0002", "Bananas", json!(4), "each")
        .await;
    let now = now(&kitchen).await;
    let leftovers: Vec<_> = (now["offers"].as_array().unwrap().iter())
        .filter(|offer| offer["kind"] == "leftovers")
        .collect();
    assert_eq!(leftovers.len(), 1, "six days is too old: {now}");
    assert_eq!(now["offers"][0]["kind"], "leftovers");
    assert_eq!(
        now["offers"][0]["why"],
        "Best eaten by tomorrow, about 20 g protein, only to warm up"
    );
}
