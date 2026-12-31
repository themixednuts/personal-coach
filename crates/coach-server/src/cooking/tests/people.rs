//! What an estimated meal does for people who cook and eat unlike each other. Nothing here is of a
//! real person.

use coach_core::glance::Food;
use serde_json::{Value, json};

use crate::clock;
use crate::clock::held;
use crate::pantry::tests::Kitchen;
use crate::recipes::nutrition::test_support::draft;
use crate::recipes::store::ingest_draft;

/// 278 g of rice and 27 g of oil: about 1,330 kcal. The recipe doesn't say how many it feeds.
const RICE: &[&str] = &[
    "1 large onion, diced",
    "2 cloves garlic, minced",
    "2 tbsp canola oil",
    "1 1/2 cups white rice",
];
const COOK: &str = "/v1/cooking/recipes/pretend-rice";
const DAY: &str = "2026-12-20";

async fn kitchen(name: &str) -> Kitchen {
    let mut kitchen = Kitchen::new(name).await;
    let db = &kitchen.db;
    kitchen.app = std::mem::take(&mut kitchen.app)
        .nest("/v1/goals", crate::goals::routes(db.clone()))
        .nest("/v1/nutrition", crate::nutrition::routes(db.clone()));
    db.write(|tx, s| {
        for (id, servings) in [("pretend-rice", None), ("pretend-rice-for-3", Some(3))] {
            ingest_draft(tx, s, draft(id, "Pretend rice", servings, RICE))?;
        }
        Ok(())
    })
    .await
    .unwrap();
    crate::library::fdc::fixtures::load(db).await;
    kitchen
}

async fn ok(kitchen: &Kitchen, method: &str, path: &str, body: Value) -> Value {
    let (status, answer) = kitchen.send(method, path, body).await;
    assert!((200..300).contains(&status), "{path}: {status} {answer}");
    answer
}

async fn get(kitchen: &Kitchen, path: &str) -> Value {
    ok(kitchen, "GET", path, Value::Null).await
}

/// What was eaten that day: calories, how many of those are estimated, and what is left.
async fn energy(kitchen: &Kitchen) -> (i64, i64) {
    let diary = get(kitchen, &format!("/v1/nutrition/diary/{DAY}")).await;
    let energy = &diary["nutrients"][0];
    (
        energy["known"].as_i64().unwrap(),
        energy["estimated"].as_i64().unwrap(),
    )
}

async fn feeds(kitchen: &Kitchen) -> Value {
    kitchen
        .db
        .read(|tx, s| {
            let recipe: Option<crate::storage::SelectRecipe> = tx
                .select(())
                .from(s.recipe)
                .r#where(drizzle::core::expr::eq(s.recipe.id, "pretend-rice"))
                .get()?;
            Ok(json!(recipe.unwrap().servings_owner))
        })
        .await
        .unwrap()
}

async fn cook(kitchen: &Kitchen, body: Value) -> Value {
    ok(kitchen, "POST", &format!("{COOK}/complete"), body).await
}

/// The day as the widget gets it.
async fn widget(kitchen: &Kitchen) -> Option<Food> {
    kitchen
        .db
        .read(|tx, s| {
            let day = clock::today();
            let numbers = crate::intake::numbers(tx, s, day)?;
            let (_, eaten) = crate::nutrition::toward_targets(tx, s, day)?;
            Ok(Food::of(&eaten, &numbers.goal, &numbers.intake))
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn one_who_eats_half_says_so_with_one_tap_and_every_total_says_about() {
    let _held = held::at("2026-12-20T19:00", "America/Chicago");
    let kitchen = kitchen("people-half").await;
    let goal = json!({"version": get(&kitchen, "/v1/goals").await["version"], "weightLb": "", "heightIn": "",
        "exercise": "", "calories": "2000", "proteinG": "100", "fatG": "", "cuisinePreferences": [], "avoidFoods": []});
    ok(&kitchen, "PUT", "/v1/goals", goal).await;
    // The screen has all of it before anything is logged, and no number of portions.
    let shown = get(&kitchen, COOK).await;
    let all = shown["ofDish"]["calories"].as_i64().unwrap();
    assert!((1290..=1370).contains(&all), "{all}");
    assert_eq!(
        (&shown["servings"], &shown["estimate"]["portions"]),
        (&Value::Null, &Value::Null)
    );
    let half = json!({"requestId": "half-000001", "share": 0.5});
    let done = cook(&kitchen, half.clone()).await;
    let entry = &done["foodLogEntry"];
    assert_eq!(
        (&entry["portion"], &entry["source"], &done["servingsMade"]),
        (&json!("Half of it"), &json!("estimate"), &Value::Null)
    );
    let kcal = entry["calories"].as_i64().unwrap();
    assert!((kcal * 2 - all).abs() <= 1, "{kcal} of {all}");
    assert_eq!(cook(&kitchen, half).await, done, "sent again");
    assert_eq!(energy(&kitchen).await, (kcal, kcal), "all an estimate");
    assert_eq!(feeds(&kitchen).await, Value::Null, "nobody said that");
    // The widget has it apart, so one that knows no estimates doesn't show it as measured.
    let seen = widget(&kitchen).await.unwrap();
    assert_eq!((seen.energy, seen.protein), (None, None));
    assert_eq!(seen.estimated.energy.unwrap().eaten as i64, kcal);
    assert!(seen.estimated.protein.is_some());

    // The next time it isn't usual yet, and after that it is offered first.
    let usual = async || get(&kitchen, COOK).await["ofDish"]["usual"].clone();
    assert_eq!(usual().await, Value::Null);
    let again = json!({"requestId": "half-000002", "share": 0.5, "again": true});
    cook(&kitchen, again).await;
    assert_eq!(usual().await, 0.5);
    // Never logged by itself.
    let third = json!({"requestId": "half-000003", "again": true});
    let third = cook(&kitchen, third).await;
    let entry = &third["foodLogEntry"];
    assert_eq!(
        (&entry["calories"], &entry["ofDish"]["usual"]),
        (&Value::Null, &json!(0.5))
    );
    // A quarter this time: two different ones are no habit.
    let ate = "/v1/cooking/cooks/half-000003/ate";
    ok(&kitchen, "POST", ate, json!({"share": 0.25})).await;
    assert_eq!(usual().await, Value::Null);
}

#[tokio::test]
async fn one_who_cooks_for_four_says_so_once() {
    let _held = held::at("2026-12-20T19:00", "America/Chicago");
    let kitchen = kitchen("people-four").await;
    // Twice the recipe, for four: the recipe feeds two.
    let done = json!({"requestId": "family-0001", "scale": 2, "feeds": 4, "servingsEaten": 1});
    let done = cook(&kitchen, done).await;
    assert_eq!(
        (&done["servingsMade"], &done["foodLogEntry"]["portion"]),
        (&json!(4.0), &json!("1 serving"))
    );
    assert_eq!(feeds(&kitchen).await, 2);
    // From now on the recipe says it, and nobody is asked for a share.
    let shown = get(&kitchen, COOK).await;
    assert_eq!(
        (&shown["servings"], &shown["ofDish"]),
        (&json!(2), &Value::Null)
    );
    // Made for what is no whole number of the recipe's servings: only that pot has it.
    let third = json!({"requestId": "family-0002", "scale": 2, "feeds": 5, "again": true});
    let third = cook(&kitchen, third).await;
    assert_eq!(
        (&third["servingsMade"], feeds(&kitchen).await),
        (&json!(5.0), json!(2))
    );
    let kcal = |done: &Value| done["foodLogEntry"]["calories"].as_f64().unwrap();
    assert!(
        (kcal(&third) * 5.0 - kcal(&done) * 4.0).abs() < 5.0,
        "the same pot"
    );
}

#[tokio::test]
async fn one_who_does_not_answer_has_the_dinner_and_no_numbers() {
    let _held = held::at("2026-12-20T19:00", "America/Chicago");
    let kitchen = kitchen("people-silent").await;
    let done = cook(&kitchen, json!({"requestId": "silent-0001"})).await;
    assert_eq!(done["foodLogged"], true);
    // A number of servings of a pan nobody divided is no answer either.
    let served = json!({"requestId": "silent-0002", "servingsEaten": 1, "again": true});
    cook(&kitchen, served).await;
    let diary = get(&kitchen, &format!("/v1/nutrition/diary/{DAY}")).await;
    for entry in diary["entries"].as_array().unwrap() {
        assert_eq!(
            (&entry["name"], &entry["calories"], &entry["proteinG"]),
            (&json!("Pretend rice"), &Value::Null, &Value::Null)
        );
        assert_eq!(entry["ofDish"]["share"], Value::Null, "still asked");
    }
    assert!(matches!(
        diary["nutrients"][0]["known"],
        Value::Null | Value::Number(_)
    ));
    assert_eq!(diary["nutrients"][0]["known"].as_i64().unwrap_or(0), 0);
    assert_eq!(diary["nutrients"][0]["remaining"], Value::Null);
    let shown = widget(&kitchen).await;
    assert!(shown.is_none_or(|food| food.energy.is_none_or(|energy| energy.unknown == 2)));
}

#[tokio::test]
async fn one_who_answers_or_corrects_it_later_changes_the_day_and_the_leftovers() {
    let _held = held::at("2026-12-20T19:00", "America/Chicago");
    let kitchen = kitchen("people-corrects").await;
    cook(&kitchen, json!({"requestId": "later-00001"})).await;
    let entry = format!("/v1/nutrition/diary/{DAY}/cook:later-00001/share");
    let ate = "/v1/cooking/cooks/later-00001/ate";
    ok(&kitchen, "POST", &entry, json!({"share": 0.5})).await;
    let (half, estimated) = energy(&kitchen).await;
    assert!((645..=685).contains(&half) && half == estimated, "{half}");
    // The cook has it as well.
    let cooked = get(&kitchen, "/v1/cooking/cooks/later-00001").await;
    assert_eq!(cooked["receipt"]["foodLogEntry"]["ofDish"]["share"], 0.5);
    // A third after all, and what is no share changes nothing.
    ok(&kitchen, "POST", ate, json!({"share": 0.333})).await;
    let (third, _) = energy(&kitchen).await;
    assert!((third * 3 - half * 2).abs() <= 3, "{third} {half}");
    for wrong in [
        json!({"share": 0}),
        json!({"share": 1.5}),
        json!({}),
        json!({"servingsEaten": 1}),
    ] {
        assert_eq!(kitchen.send("POST", ate, wrong).await.0, 422);
    }
    assert_eq!(energy(&kitchen).await.0, third);

    // Some is kept. How much of the dish that is, they are asked when they eat it.
    let kept = json!({"requestId": "later-left-1", "servings": 2, "location": "fridge"});
    let left = "/v1/cooking/cooks/later-00001/leftovers";
    let kept = ok(&kitchen, "POST", left, kept).await;
    let eat = format!("/v1/pantry/{}/eat", kept["id"].as_str().unwrap());
    let one = json!({"requestId": "later-eat-01", "servings": 1});
    ok(&kitchen, "POST", &eat, one).await;
    assert_eq!(energy(&kitchen).await.0, third);
    let diary = get(&kitchen, &format!("/v1/nutrition/diary/{DAY}")).await;
    let asked = &diary["entries"][0];
    assert_eq!(asked["requestId"], "leftover:later-eat-01");
    assert_eq!(asked["ofDish"]["usual"], 0.333, "as much as that evening");
    let answer = format!("/v1/nutrition/diary/{DAY}/leftover:later-eat-01/share");
    ok(&kitchen, "POST", &answer, json!({"share": 0.333})).await;
    assert_eq!(energy(&kitchen).await.0, third * 2);

    // It fed four, and they had one of those: from now on a portion is known.
    let four = json!({"servingsEaten": 1, "feeds": 4});
    let cook = ok(&kitchen, "POST", ate, four.clone()).await;
    assert_eq!(cook["receipt"]["servingsMade"], 4.0);
    assert_eq!(feeds(&kitchen).await, 4, "kept for the next time");
    let (after, _) = energy(&kitchen).await;
    ok(&kitchen, "POST", ate, four).await;
    assert_eq!(energy(&kitchen).await.0, after);
    let one = json!({"requestId": "later-eat-02", "servings": 1});
    ok(&kitchen, "POST", &eat, one).await;
    let quarter = energy(&kitchen).await.0 - after;
    assert!((quarter * 2 - half).abs() <= 1, "{quarter} {half}");
    // More than there was.
    let five = json!({"servingsEaten": 5, "feeds": 4});
    assert_eq!(kitchen.send("POST", ate, five).await.0, 422);
}

#[tokio::test]
async fn one_whose_recipe_says_three_keeps_that_and_their_diary_is_theirs() {
    let _held = held::at("2026-12-20T19:00", "America/Chicago");
    let kitchen = kitchen("people-three").await;
    let recipe = "/v1/cooking/recipes/pretend-rice-for-3";
    let done = ok(
        &kitchen,
        "POST",
        &format!("{recipe}/complete"),
        json!({"requestId": "three-00001"}),
    )
    .await;
    // The recipe says how many; what is in it is still an estimate.
    assert_eq!(
        (
            &done["foodLogEntry"]["portion"],
            &done["foodLogEntry"]["source"]
        ),
        (&json!("1 serving"), &json!("estimate"))
    );
    // A share of it is as many of the three.
    ok(
        &kitchen,
        "POST",
        "/v1/cooking/cooks/three-00001/ate",
        json!({"share": 0.667}),
    )
    .await;
    let cooked = get(&kitchen, "/v1/cooking/cooks/three-00001").await;
    assert_eq!(cooked["receipt"]["servingsEaten"], 2.0);
    // This time it fed two. The recipe still says three.
    ok(
        &kitchen,
        "POST",
        "/v1/cooking/cooks/three-00001/ate",
        json!({"servingsEaten": 1, "feeds": 2}),
    )
    .await;
    assert_eq!(get(&kitchen, recipe).await["servings"], 3);
    // Taken out of the diary, a correction doesn't bring it back.
    ok(
        &kitchen,
        "DELETE",
        &format!("/v1/nutrition/diary/{DAY}/cook:three-00001"),
        Value::Null,
    )
    .await;
    ok(
        &kitchen,
        "POST",
        "/v1/cooking/cooks/three-00001/ate",
        json!({"servingsEaten": 2}),
    )
    .await;
    let diary = get(&kitchen, &format!("/v1/nutrition/diary/{DAY}")).await;
    assert_eq!(diary["entries"], json!([]));
}
