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

/// As TheMealDB has them: how many it feeds isn't said.
async fn without_servings(kitchen: &Kitchen, id: &'static str, lines: &'static [&'static str]) {
    use crate::recipes::{nutrition::test_support::draft, store::ingest_draft};
    let recipe = move |tx: &Tx<'_>, s| ingest_draft(tx, s, draft(id, id, None, lines)).map(|_| ());
    kitchen.db.write(recipe).await.unwrap();
}

#[tokio::test]
async fn how_many_a_dish_feeds_is_the_owners_to_say_and_makes_leftovers() {
    let mut kitchen = with_dinners("dinners-servings").await;
    let recipes = crate::recipes::routes(
        kitchen.db.clone(),
        std::env::temp_dir(),
        crate::library::fdc::fixtures::NoNetwork,
    );
    kitchen.app = std::mem::take(&mut kitchen.app).nest("/v1/recipes", recipes.unwrap());
    let lines = &["1 kg beef", "400 g potatoes", "1 tbsp oil", "50 g butter"];
    without_servings(&kitchen, "goulash", lines).await;
    without_servings(&kitchen, "soup", &["1 onion"]).await;
    // The built-in ones say how many they feed.
    for day in week(&kitchen).await["days"].as_array().unwrap() {
        if !day["dish"]["servings"].is_null() {
            let path = format!(
                "/v1/dinners/refused/{}",
                day["dish"]["dishId"].as_str().unwrap()
            );
            kitchen.send("PUT", &path, Value::Null).await;
        }
    }
    let dish = |week: &Value, id: &str| {
        let days = week["days"].as_array().unwrap();
        let day = days.iter().find(|day| day["dish"]["recipeId"] == id);
        day.unwrap()["dish"].clone()
    };
    let leftovers = |week: &Value| {
        let kinds = dinners(week);
        kinds.iter().filter(|(kind, _)| kind == "leftovers").count()
    };

    let before = week(&kitchen).await;
    assert_eq!(leftovers(&before), 0, "none are counted on");
    let goulash = dish(&before, "goulash");
    assert_eq!(
        (&goulash["servings"], &goulash["servingsSaid"]),
        (&Value::Null, &json!(false))
    );
    assert_eq!(
        goulash["takes"],
        json!([
            {"name": "beef", "amount": {"quantity": 1.0, "unit": "kg"}},
            {"name": "potatoes", "amount": {"quantity": 400.0, "unit": "g"}},
        ]),
        "what one can say it from"
    );
    assert_eq!(dish(&before, "soup")["takes"], json!([]));

    let say = async |version: u32, servings: Value| {
        let path = "/v1/recipes/goulash";
        let input = json!({"version": version, "servings": servings});
        let (status, recipe) = kitchen.send("PATCH", path, input).await;
        assert_eq!(status, 200, "{recipe}");
        recipe
    };
    let said = say(1, json!(4)).await;
    assert_eq!(
        (&said["servings"], &said["servingsSaid"]),
        (&json!(4), &json!(true))
    );
    let after = week(&kitchen).await;
    assert_eq!(leftovers(&after), 1);
    assert_eq!(
        dish(&after, "goulash")["servingsSaid"],
        true,
        "and can be put right"
    );

    let undone = say(2, Value::Null).await;
    assert_eq!(undone["servings"], Value::Null);
    assert_eq!(dinners(&week(&kitchen).await), dinners(&before));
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

/// The open lines for a food, as the owner sees them: name, amount, unit and why it is there.
async fn asked_for(kitchen: &Kitchen, food: &str) -> Vec<Value> {
    let (_, list) = kitchen.send("GET", "/v1/shopping", Value::Null).await;
    let lines = list.as_array().unwrap().iter();
    lines
        .filter(|line| line["foodKey"] == food && line["tickedAt"] == Value::Null)
        .map(|line| json!([line["quantity"], line["unit"], line["reason"]]))
        .collect()
}

async fn put_on_the_list(kitchen: &Kitchen, food: &str) -> String {
    let foods = json!({ "foods": [food] });
    let (status, _) = kitchen.send("POST", "/v1/dinners/list", foods).await;
    assert_eq!(status, 200);
    line_of(kitchen, food).await
}

async fn line_of(kitchen: &Kitchen, food: &str) -> String {
    let (_, list) = kitchen.send("GET", "/v1/shopping", Value::Null).await;
    let mut lines = list.as_array().unwrap().iter();
    let open = lines.find(|line| line["foodKey"] == food && line["tickedAt"] == Value::Null);
    format!("/v1/shopping/{}", open.unwrap()["id"].as_str().unwrap())
}

#[tokio::test]
async fn a_removed_line_put_back_after_the_list_was_remade_is_there_once() {
    let kitchen = with_dinners("dinners-restore").await;
    kitchen.recipe("stew", &["2 lb beef"]).await;
    let line = put_on_the_list(&kitchen, "beef").await;
    kitchen.send("DELETE", &line, Value::Null).await;
    put_on_the_list(&kitchen, "beef").await;
    for _ in 0..2 {
        let (status, _) = kitchen
            .send("POST", &format!("{line}/restore"), json!({}))
            .await;
        assert_eq!(status, 204);
        assert_eq!(
            asked_for(&kitchen, "beef").await,
            [json!([2.0, "lb", "recipe"])]
        );
    }
    // Making it once more still adds nothing.
    put_on_the_list(&kitchen, "beef").await;
    assert_eq!(asked_for(&kitchen, "beef").await.len(), 1);
}

#[tokio::test]
async fn an_unticked_line_is_there_once_and_asks_for_what_left_the_kitchen_with_it() {
    let kitchen = with_dinners("dinners-untick").await;
    kitchen.recipe("stew", &["2 lb beef"]).await;
    let line = put_on_the_list(&kitchen, "beef").await;
    let untick = format!("{line}/untick");

    // Only ticked: the list still wants all of it.
    kitchen
        .send("POST", &format!("{line}/tick"), json!({}))
        .await;
    put_on_the_list(&kitchen, "beef").await;
    let (status, back) = kitchen.send("POST", &untick, json!({})).await;
    assert_eq!(status, 200, "{back}");
    assert_eq!(
        asked_for(&kitchen, "beef").await,
        [json!([2.0, "lb", "recipe"])]
    );

    // In the kitchen: the list, remade for one more dish, counted on it.
    let line = line_of(&kitchen, "beef").await;
    let fridge = json!({"location": "fridge"});
    kitchen.send("POST", &format!("{line}/tick"), fridge).await;
    assert_eq!(kitchen.pantry().await.len(), 1);
    kitchen.recipe("chili", &["1 lb beef"]).await;
    put_on_the_list(&kitchen, "beef").await;
    assert_eq!(
        asked_for(&kitchen, "beef").await,
        [json!([1.0, "lb", "recipe"])]
    );
    let (status, _) = kitchen
        .send("POST", &format!("{line}/untick"), json!({}))
        .await;
    assert_eq!(status, 200);
    assert!(kitchen.pantry().await.is_empty(), "it wasn't bought");
    assert_eq!(
        asked_for(&kitchen, "beef").await,
        [json!([3.0, "lb", "recipe"])]
    );
}

#[tokio::test]
async fn the_owners_own_line_put_back_takes_the_place_of_the_lists() {
    let kitchen = with_dinners("dinners-restore-own").await;
    kitchen.recipe("stew", &["2 lb beef"]).await;
    let typed = json!({"requestId": "typed-beef-1", "name": "Beef", "quantity": 3, "unit": "lb",
        "reason": "manual"});
    kitchen.send("POST", "/v1/shopping", typed).await;
    let line = line_of(&kitchen, "beef").await;
    kitchen.send("DELETE", &line, Value::Null).await;
    put_on_the_list(&kitchen, "beef").await;
    kitchen
        .send("POST", &format!("{line}/restore"), json!({}))
        .await;
    let own = [json!([3.0, "lb", "manual"])];
    assert_eq!(asked_for(&kitchen, "beef").await, own);
    // The recipe's own button counts on it too.
    let (_, stew) = kitchen
        .send("POST", "/v1/shopping/recipes/stew", json!({}))
        .await;
    assert_eq!((&stew["added"], &stew["already"]), (&json!(0), &json!(1)));
    assert_eq!(asked_for(&kitchen, "beef").await, own);
}

/// Two lines that stood side by side do so again: nothing took the place of the one removed.
#[tokio::test]
async fn undoing_a_removal_changes_nothing_when_nothing_happened_since() {
    let kitchen = with_dinners("dinners-restore-both").await;
    for (id, quantity) in [("typed-milk-1", 1), ("typed-milk-2", 2)] {
        let typed = json!({"requestId": id, "name": "Milk", "quantity": quantity, "unit": "l",
            "reason": "manual"});
        kitchen.send("POST", "/v1/shopping", typed).await;
    }
    let before = asked_for(&kitchen, "milk").await;
    let line = line_of(&kitchen, "milk").await;
    kitchen.send("DELETE", &line, Value::Null).await;
    kitchen
        .send("POST", &format!("{line}/restore"), json!({}))
        .await;
    assert_eq!(asked_for(&kitchen, "milk").await, before);
}

/// The three things the owner's own list said in grams, millilitres and cloves.
#[tokio::test]
async fn what_a_recipe_measures_is_bought_as_stores_sell_it_and_the_rest_stays_in_the_kitchen() {
    let kitchen = with_dinners("dinners-shop-sizes").await;
    let lines = &[
        "240 g Chickpeas, drained",
        "7 cloves garlic",
        "4 eggs",
        "190 g long-grain rice",
    ];
    kitchen.recipe("shakshuka", lines).await;
    let foods = json!({"foods": ["chickpea", "garlic", "egg", "longgrainrice"]});
    let buy = week(&kitchen).await["buy"].clone();
    let chickpeas = buy.as_array().unwrap().iter();
    let mut chickpeas = chickpeas.filter(|need| need["food"] == "chickpea");
    let purchase = &chickpeas.next().unwrap()["purchase"];
    assert_eq!(
        (&purchase["package"], &purchase["holds"]),
        (
            &json!({"quantity": 1.0, "unit": "can"}),
            &json!({"quantity": 8.9, "unit": "oz"})
        )
    );
    assert_eq!(purchase["source"], "USDA FoodData Central 173800");
    assert_eq!(purchase["cents"], Value::Null, "a size isn't a price");

    kitchen.send("POST", "/v1/dinners/list", foods).await;
    let (_, list) = kitchen.send("GET", "/v1/shopping", Value::Null).await;
    for line in list.as_array().unwrap() {
        let tick = format!("/v1/shopping/{}/tick", line["id"].as_str().unwrap());
        kitchen
            .send("POST", &tick, json!({"location": "pantry"}))
            .await;
    }
    let pantry = kitchen.pantry().await;
    let there = |food: &str| {
        let item = pantry.iter().find(|item| item["foodKey"] == food).unwrap();
        json!([
            item["quantity"],
            item["unit"],
            item["each"],
            item["approximate"]
        ])
    };
    let can = json!([1.0, "can", {"amount": 8.9, "unit": "oz"}, false]);
    assert_eq!(there("chickpea"), can);
    let head = json!([1.0, "head", {"amount": 10.0, "unit": "clove"}, false]);
    assert_eq!(there("garlic"), head);
    assert_eq!(there("egg"), json!([12.0, "each", null, false]));
    // No source says what a bag of rice holds: what the recipe needs, and that is a guess.
    assert_eq!(there("longgrainrice"), json!([190.0, "g", null, true]));

    // Cooking leaves the rest, and says who says so.
    let garlic = pantry.iter().find(|item| item["foodKey"] == "garlic");
    let id = garlic.unwrap()["id"].as_str().unwrap();
    let some = json!({"requestId": "use-cloves-1", "amount": 7, "unit": "clove"});
    let (status, left) = kitchen
        .send("POST", &format!("/v1/pantry/{id}/consume"), some)
        .await;
    assert_eq!(status, 200, "{left}");
    assert_eq!(
        (&left["quantity"], &left["approximate"]),
        (&json!(0.3), &json!(true))
    );

    // Bought once, it is still what stores sell, not a package the owner chose.
    let again = json!({"requestId": "typed-more-1", "name": "Garlic", "reason": "manual"});
    kitchen.send("POST", "/v1/shopping", again).await;
    let (_, list) = kitchen.send("GET", "/v1/shopping", Value::Null).await;
    let mut typed = list.as_array().unwrap().iter();
    let typed = typed.find(|line| line["reason"] == "manual").unwrap();
    assert_eq!(typed["purchase"], Value::Null, "they know what they meant");
}
