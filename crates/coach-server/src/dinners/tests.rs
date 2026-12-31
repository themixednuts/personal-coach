use serde_json::{Value, json};

use super::*;
use crate::pantry::tests::Kitchen;

async fn with_dinners(name: &str) -> Kitchen {
    let mut kitchen = Kitchen::new(name).await;
    let money = Money::offline(kitchen.db.clone());
    let dinners = routes(kitchen.db.clone(), money);
    let nutrition = crate::nutrition::routes(kitchen.db.clone());
    kitchen.app = std::mem::take(&mut kitchen.app)
        .nest("/v1/dinners", dinners)
        .nest("/v1/nutrition", nutrition);
    kitchen
}

async fn week(kitchen: &Kitchen) -> Value {
    let (status, week) = kitchen.send("GET", "/v1/dinners", Value::Null).await;
    assert_eq!(status, 200, "{week}");
    week
}

fn dinners(week: &Value) -> Vec<(String, String)> {
    let days = week["days"].as_array().unwrap();
    days.iter()
        .map(|day| {
            (
                day["kind"].as_str().unwrap_or("nothing").to_owned(),
                day["dish"]["recipeId"].as_str().unwrap_or("").to_owned(),
            )
        })
        .collect()
}

fn foods(list: &Value) -> Vec<&str> {
    let list = list.as_array().unwrap();
    list.iter()
        .map(|one| {
            let key = one.get("food").or_else(|| one.get("foodKey"));
            key.unwrap().as_str().unwrap()
        })
        .collect()
}

#[tokio::test]
async fn nothing_known_is_said_and_not_made_up() {
    let kitchen = with_dinners("dinners-empty").await;
    let week = week(&kitchen).await;
    assert_eq!(week["days"].as_array().unwrap().len(), 7);
    assert!(dinners(&week).iter().all(|(kind, _)| kind == "nothing"));
    assert_eq!(week["buy"], json!([]));
    assert_eq!(week["cost"]["knownCents"], Value::Null);
    assert_eq!(week["budgetLeftCents"], Value::Null);
}

/// A new owner has the three built-in recipes and nothing else.
#[tokio::test]
async fn three_recipes_make_six_evenings_and_one_open_one() {
    let kitchen = with_dinners("dinners-three").await;
    kitchen
        .recipe("stew", &["2 lb chicken thighs", "1 onion"])
        .await;
    kitchen
        .recipe("skillet", &["1 lb chicken thighs", "2 cups rice"])
        .await;
    kitchen.recipe("shakshuka", &["6 eggs", "1 onion"]).await;
    let week = week(&kitchen).await;
    let kinds = dinners(&week);
    let count = |kind: &str| kinds.iter().filter(|(k, _)| k == kind).count();
    assert_eq!(
        (count("cook"), count("leftovers"), count("nothing")),
        (3, 3, 1)
    );
    for pair in kinds.windows(2) {
        assert!(pair[0].1 != pair[1].1, "{kinds:?}");
    }
    let onions = week["buy"].as_array().unwrap();
    let onions = onions.iter().find(|need| need["food"] == "onion").unwrap();
    assert_eq!(onions["amount"], json!({"quantity": 2.0, "unit": "each"}));
    assert_eq!(
        onions["purchase"],
        Value::Null,
        "no package was ever bought"
    );
    assert_eq!(
        week["cost"]["unpriced"],
        week["buy"].as_array().unwrap().len()
    );
}

#[tokio::test]
async fn a_list_is_made_only_when_asked_and_only_once() {
    let kitchen = with_dinners("dinners-list").await;
    kitchen
        .recipe("stew", &["2 lb chicken thighs", "1 onion", "2 cups rice"])
        .await;
    kitchen.recipe("shakshuka", &["6 eggs", "1 onion"]).await;
    kitchen.add("rice-0001", "Rice", Value::Null, "g").await;
    let typed = json!({"requestId": "typed-eggs-1", "name": "eggs", "reason": "manual"});
    kitchen.send("POST", "/v1/shopping", typed).await;

    let before = week(&kitchen).await;
    assert_eq!(foods(&before["check"]), ["rice"], "there, but how much?");
    let (_, list) = kitchen.send("GET", "/v1/shopping", Value::Null).await;
    assert_eq!(foods(&list), ["egg"], "looking adds nothing");

    let all = json!({"foods": ["chickenthigh", "onion", "egg"]});
    let (status, made) = kitchen.send("POST", "/v1/dinners/list", all.clone()).await;
    assert_eq!((status, made), (200, json!({"added": 2, "already": 1})));
    let (_, again) = kitchen.send("POST", "/v1/dinners/list", all).await;
    assert_eq!(again, json!({"added": 0, "already": 3}));
    let (_, list) = kitchen.send("GET", "/v1/shopping", Value::Null).await;
    assert_eq!(list.as_array().unwrap().len(), 3, "eggs aren't there twice");
    let onion = list.as_array().unwrap();
    let onion = onion
        .iter()
        .find(|line| line["foodKey"] == "onion")
        .unwrap();
    assert_eq!(
        (&onion["quantity"], &onion["aisle"]),
        (&json!(2.0), &json!("produce"))
    );
    assert_eq!(onion["dishes"].as_array().unwrap().len(), 2);

    // The recipe's own button knows they are there.
    let (_, stew) = kitchen
        .send("POST", "/v1/shopping/recipes/stew", json!({}))
        .await;
    assert_eq!(stew["added"], 0);

    let after = week(&kitchen).await;
    assert_eq!(dinners(&after), dinners(&before), "the dinners stay");
    assert!(after["days"][0]["chosen"].as_bool().unwrap());
    assert!(
        after["buy"]
            .as_array()
            .unwrap()
            .iter()
            .all(|need| need["listed"] == true)
    );
}

#[tokio::test]
async fn swapping_and_refusing_are_remembered_and_can_be_taken_back() {
    let kitchen = with_dinners("dinners-swap").await;
    kitchen.recipe("stew", &["2 lb beef"]).await;
    kitchen.recipe("soup", &["1 lb lentils"]).await;
    kitchen.recipe("bowl", &["1 lb tofu"]).await;
    let first = week(&kitchen).await;
    let day = first["days"][0]["day"].as_str().unwrap().to_owned();
    let recipe = first["days"][0]["dish"]["recipeId"].clone();
    let dish = first["days"][0]["dish"]["dishId"]
        .as_str()
        .unwrap()
        .to_owned();

    let swap = format!("/v1/dinners/{day}/swap");
    let (status, _) = kitchen
        .send("POST", &swap, json!({"recipeId": recipe}))
        .await;
    assert_eq!(status, 204);
    let swapped = week(&kitchen).await;
    assert_ne!(swapped["days"][0]["dish"]["recipeId"], recipe);
    let others = dinners(&swapped);
    assert!(
        others[1..].iter().any(|(_, id)| *id == recipe),
        "another day is fine"
    );

    let refuse = format!("/v1/dinners/refused/{dish}");
    assert_eq!(kitchen.send("PUT", &refuse, json!({})).await.0, 204);
    assert_eq!(
        kitchen.send("PUT", &refuse, json!({})).await.0,
        204,
        "twice is once"
    );
    let without = dinners(&week(&kitchen).await);
    assert!(without.iter().all(|(_, id)| *id != recipe));
    let (_, refused) = kitchen
        .send("GET", "/v1/dinners/refused", Value::Null)
        .await;
    assert_eq!(refused[0]["dishId"], dish.as_str());
    assert_eq!(kitchen.send("DELETE", &refuse, json!({})).await.0, 204);
    assert!(
        dinners(&week(&kitchen).await)
            .iter()
            .any(|(_, id)| *id == recipe)
    );

    let path = format!("/v1/dinners/{day}");
    let (status, _) = kitchen.send("PUT", &path, json!({"kind": "out"})).await;
    assert_eq!(status, 204);
    assert_eq!(dinners(&week(&kitchen).await)[0].0, "out");
    let wrong = json!({"kind": "cook"});
    assert_eq!(kitchen.send("PUT", &path, wrong).await.0, 422);
    let past = kitchen.send("PUT", "/v1/dinners/2020-01-01", json!({"kind": "out"}));
    assert_eq!(past.await.0, 422);
}

#[tokio::test]
async fn a_package_is_known_once_it_was_bought_and_goes_in_the_kitchen_whole() {
    let kitchen = with_dinners("dinners-package").await;
    kitchen.recipe("stew", &["1 lb chicken thighs"]).await;
    let bought = json!({"requestId": "thighs-0001", "name": "Chicken thighs", "quantity": 3,
        "unit": "lb", "location": "freezer", "price": {"cents": 897}});
    let (_, item) = kitchen.send("POST", "/v1/pantry", bought).await;
    let id = item["id"].as_str().unwrap();
    let gone = json!({"requestId": "thighs-gone1", "kind": "used"});
    kitchen
        .send("POST", &format!("/v1/pantry/{id}/consume"), gone)
        .await;

    let week = week(&kitchen).await;
    let need = &week["buy"][0];
    assert_eq!(need["purchase"]["packages"], 1, "{week}");
    assert_eq!(need["purchase"]["cents"], 897);
    assert_eq!(need["freeze"], true, "2 lb are over");
    assert_eq!(week["cost"]["knownCents"], 897);

    let foods = json!({"foods": ["chickenthigh"]});
    kitchen.send("POST", "/v1/dinners/list", foods).await;
    let (_, list) = kitchen.send("GET", "/v1/shopping", Value::Null).await;
    let tick = format!("/v1/shopping/{}/tick", list[0]["id"].as_str().unwrap());
    kitchen
        .send("POST", &tick, json!({"location": "freezer"}))
        .await;
    let pantry = kitchen.pantry().await;
    assert!(
        pantry.iter().any(|item| item["quantity"] == 3.0),
        "{pantry:?}"
    );
}
