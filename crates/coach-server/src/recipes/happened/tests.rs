use coach_core::suggest::Past;
use serde_json::{Value, json};

use super::*;
use crate::pantry::tests::Kitchen;
use crate::recipes::suggest::load;
use crate::storage::InsertDinner;

fn ago(days: i32) -> Date {
    crate::clock::today().saturating_sub(days.days())
}

async fn ok(kitchen: &Kitchen, path: &str, body: Value) -> Value {
    let (status, answer) = kitchen.send("POST", path, body).await;
    assert!((200..300).contains(&status), "{path}: {status} {answer}");
    answer
}

async fn cook(kitchen: &Kitchen, recipe: &str, id: &str, days: i32) {
    let input = json!({"requestId": id, "day": ago(days).to_string(), "deductPantry": false,
        "again": true});
    ok(
        kitchen,
        &format!("/v1/cooking/recipes/{recipe}/complete"),
        input,
    )
    .await;
}

async fn throw(kitchen: &Kitchen, item: &str, id: &str) -> Value {
    let input = json!({"requestId": id, "kind": "threwOut"});
    ok(kitchen, &format!("/v1/pantry/{item}/consume"), input).await
}

async fn swapped(kitchen: &Kitchen, recipe: &'static str, days: i32) {
    let write = move |tx: &Tx<'_>, s: Schema| {
        let passed = vec![recipe.to_owned()];
        tx.insert(s.dinner)
            .values([InsertDinner::new(
                ago(days).to_string(),
                passed,
                crate::storage::now(),
            )])
            .execute()?;
        Ok(())
    };
    kitchen.db.write(write).await.unwrap();
}

/// What is known of a dish, and which foods were thrown away.
async fn known(kitchen: &Kitchen, recipe: &'static str) -> (Past, Vec<String>) {
    let read = move |tx: &Tx<'_>, s: Schema| {
        let loaded = load(tx, s, crate::clock::today())?;
        let request = loaded.request();
        let dish = &loaded.rows[recipe].0.dish_id;
        let past = request.past.unwrap().get(dish).copied();
        Ok((past.unwrap_or_default(), request.wasted.to_vec()))
    };
    kitchen.db.read(read).await.unwrap()
}

#[tokio::test]
async fn a_dish_cooked_again_is_liked_until_it_is_swapped_away_more() {
    let kitchen = Kitchen::new("happened-liked").await;
    kitchen.recipe("stew", &["2 lb beef", "1 onion"]).await;
    kitchen.recipe("soup", &["1 lb lentils"]).await;
    swapped(&kitchen, "stew", 40).await;
    cook(&kitchen, "stew", "cook-stew-1", 30).await;
    let (past, _) = known(&kitchen, "stew").await;
    assert_eq!((past.cooked, past.swapped, past.days), (1, 0, Some(30)));
    assert!(!past.liked(), "once is a try");
    cook(&kitchen, "stew", "cook-stew-2", 12).await;
    let (past, _) = known(&kitchen, "stew").await;
    assert_eq!((past.cooked, past.days), (2, Some(12)));
    assert!(past.liked());
    for days in [8, 5] {
        swapped(&kitchen, "stew", days).await;
    }
    let (past, _) = known(&kitchen, "stew").await;
    assert_eq!(past.swapped, 2, "only what came after the last cook");
    assert!(!past.liked());
    assert_eq!(known(&kitchen, "soup").await.0, Past::default());
}

#[tokio::test]
async fn what_was_thrown_away_is_remembered_until_that_is_undone() {
    let kitchen = Kitchen::new("happened-thrown").await;
    kitchen.recipe("stew", &["2 lb beef", "1 onion"]).await;
    cook(&kitchen, "stew", "cook-stew-1", 3).await;
    let keep = json!({"requestId": "keep-stew-1", "servings": 2, "location": "fridge"});
    let left = ok(&kitchen, "/v1/cooking/cooks/cook-stew-1/leftovers", keep).await;
    let paste = kitchen
        .add("paste-0001", "Curry paste", json!(1), "jar")
        .await;
    let thrown = throw(&kitchen, left["id"].as_str().unwrap(), "throw-stew-1").await;
    throw(&kitchen, &paste, "throw-paste-1").await;
    let (past, wasted) = known(&kitchen, "stew").await;
    assert!(past.thrown);
    assert_eq!(past.evenings(), 1, "only enough for one evening next time");
    assert_eq!(wasted, ["currypaste"], "leftovers are no ingredient");

    let undo = format!("/v1/pantry/events/{}/undo", thrown["lastEvent"]);
    ok(&kitchen, &undo, json!({"requestId": "undo-throw-1"})).await;
    assert!(!known(&kitchen, "stew").await.0.thrown);
}

#[test]
fn three_weeks_out_on_a_day_is_a_habit() {
    let day = Date::constant(2026, 12, 25);
    let out = |weeks: i32, kind: &str| SelectDinner {
        day: day.saturating_sub((weeks * 7).days()).to_string(),
        kind: Some(kind.to_owned()),
        recipe_id: None,
        passed: Vec::new(),
        updated_at: String::new(),
    };
    let mut dinners = vec![out(1, "out"), out(2, "out")];
    assert_eq!(often_out(&dinners, day), None);
    dinners.push(out(3, "out"));
    assert_eq!(often_out(&dinners, day), Some(3));
    dinners[1] = out(2, "leftovers");
    assert_eq!(often_out(&dinners, day), None);
}
