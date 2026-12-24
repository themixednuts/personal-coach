use serde_json::{Value, json};

use crate::pantry::tests::Kitchen;

fn names(list: &Value) -> Vec<(&str, &str)> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|line| {
            (
                line["name"].as_str().unwrap(),
                line["reason"].as_str().unwrap(),
            )
        })
        .collect()
}

#[tokio::test]
async fn a_recipes_missing_things_go_on_the_list_once() {
    let kitchen = Kitchen::new("shopping-recipe").await;
    kitchen
        .recipe(
            "omelette",
            &[
                "4 eggs",
                "100 ml milk",
                "50 ml milk",
                "1 tsp salt",
                "1 tbsp chives, optional",
                "butter",
            ],
        )
        .await;
    let eggs = kitchen.add("eggs-0001", "Eggs", json!(1), "each").await;

    let (_, first) = kitchen
        .send("POST", "/v1/shopping/recipes/omelette", json!({}))
        .await;
    assert_eq!((&first["added"], &first["already"]), (&json!(3), &json!(0)));
    let amounts: Vec<_> = first["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| {
            (
                line["name"].as_str().unwrap().to_lowercase(),
                line["quantity"].clone(),
                line["unit"].clone(),
            )
        })
        .collect();
    assert_eq!(
        amounts,
        [
            ("eggs".into(), json!(3.0), json!("each")),
            // Asked for twice, bought once.
            ("milk".into(), json!(150.0), json!("ml")),
            ("butter".into(), Value::Null, Value::Null),
        ]
    );

    // One egg went bad meanwhile. The same line now asks for one more.
    let all = json!({"requestId": "eggs-gone-1", "kind": "threwOut"});
    kitchen
        .send("POST", &format!("/v1/pantry/{eggs}/consume"), all)
        .await;
    let (_, again) = kitchen
        .send("POST", "/v1/shopping/recipes/omelette", json!({}))
        .await;
    assert_eq!((&again["added"], &again["already"]), (&json!(0), &json!(3)));
    assert_eq!(again["lines"][0]["quantity"], 4.0);
    let (_, list) = kitchen.send("GET", "/v1/shopping", Value::Null).await;
    assert_eq!(list.as_array().unwrap().len(), 3);
    assert_eq!(list[0]["recipeName"], "omelette");

    let (status, _) = kitchen
        .send("POST", "/v1/shopping/recipes/nothing", json!({}))
        .await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn ticking_puts_a_line_in_the_kitchen_once_and_unticking_takes_it_out() {
    let kitchen = Kitchen::new("shopping-tick").await;
    let line = json!({"requestId": "buy-milk-01", "name": "Milk", "quantity": 2, "unit": "l",
        "reason": "manual"});
    let (status, milk) = kitchen.send("POST", "/v1/shopping", line.clone()).await;
    assert_eq!(status, 201);
    assert_eq!(kitchen.send("POST", "/v1/shopping", line).await.0, 200);
    // It ran out as well: it is on the list already.
    let ran_out = json!({"requestId": "out-milk-01", "name": "milk", "reason": "ranOut"});
    let (status, same) = kitchen.send("POST", "/v1/shopping", ran_out).await;
    assert_eq!((status, &same["id"]), (200, &milk["id"]));

    let path = format!("/v1/shopping/{}", milk["id"].as_str().unwrap());
    let tick = format!("{path}/tick");
    let (_, ticked) = kitchen
        .send("POST", &tick, json!({"location": "fridge"}))
        .await;
    let (_, twice) = kitchen
        .send("POST", &tick, json!({"location": "fridge"}))
        .await;
    assert_eq!(ticked, twice);
    let pantry = kitchen.pantry().await;
    assert_eq!(pantry.len(), 1);
    assert_eq!(pantry[0]["id"], ticked["itemId"]);
    assert_eq!(
        (
            &pantry[0]["quantity"],
            &pantry[0]["unit"],
            &pantry[0]["location"]
        ),
        (&json!(2.0), &json!("l"), &json!("fridge"))
    );
    // Still in the list, to untick it.
    let (_, list) = kitchen.send("GET", "/v1/shopping", Value::Null).await;
    assert_eq!(names(&list), [("Milk", "manual")]);

    let untick = format!("{path}/untick");
    let (_, back) = kitchen.send("POST", &untick, json!({})).await;
    assert_eq!(
        (&back["tickedAt"], &back["itemId"]),
        (&Value::Null, &Value::Null)
    );
    assert!(kitchen.pantry().await.is_empty());

    // Bought again and partly used: unticking leaves what is there.
    let (_, ticked) = kitchen
        .send("POST", &tick, json!({"location": "fridge"}))
        .await;
    let item = ticked["itemId"].as_str().unwrap();
    kitchen
        .send(
            "POST",
            &format!("/v1/pantry/{item}/consume"),
            json!({"requestId": "drink-milk", "amount": 250, "unit": "ml"}),
        )
        .await;
    kitchen.send("POST", &untick, json!({})).await;
    assert_eq!(kitchen.pantry().await[0]["quantity"], 1.75);
}

#[tokio::test]
async fn lines_are_edited_by_version_and_removed_and_restored() {
    let kitchen = Kitchen::new("shopping-edit").await;
    let (_, line) = kitchen
        .send(
            "POST",
            "/v1/shopping",
            json!({"requestId": "buy-thing-1", "name": "  Olive oil ", "reason": "manual"}),
        )
        .await;
    assert_eq!(
        (&line["name"], &line["quantity"]),
        (&json!("Olive oil"), &Value::Null)
    );
    let path = format!("/v1/shopping/{}", line["id"].as_str().unwrap());
    let edit = json!({"version": 1, "quantity": 2, "unit": "bottles"});
    let (status, edited) = kitchen.send("PATCH", &path, edit.clone()).await;
    assert_eq!((status, &edited["unit"]), (200, &json!("bottle")));
    assert_eq!(kitchen.send("PATCH", &path, edit).await.0, 200, "a retry");
    let stale = json!({"version": 1, "quantity": 3});
    assert_eq!(kitchen.send("PATCH", &path, stale).await.0, 409);
    let open = json!({"version": 2, "quantity": null});
    let (_, open) = kitchen.send("PATCH", &path, open).await;
    assert_eq!(
        (&open["quantity"], &open["unit"]),
        (&Value::Null, &Value::Null)
    );

    for _ in 0..2 {
        assert_eq!(kitchen.send("DELETE", &path, Value::Null).await.0, 204);
    }
    assert_eq!(
        kitchen
            .send("POST", &format!("{path}/tick"), json!({}))
            .await
            .0,
        404
    );
    assert_eq!(
        kitchen.send("GET", "/v1/shopping", Value::Null).await.1,
        json!([])
    );
    assert_eq!(
        kitchen
            .send("POST", &format!("{path}/restore"), json!({}))
            .await
            .0,
        204
    );
    let (_, list) = kitchen.send("GET", "/v1/shopping", Value::Null).await;
    assert_eq!(names(&list), [("Olive oil", "manual")]);
    for bad in [
        json!({"requestId": "buy-thing-2", "name": " ", "reason": "manual"}),
        json!({"requestId": "buy-thing-3", "name": "Rice", "quantity": 5000, "unit": "kg",
            "reason": "manual"}),
    ] {
        assert_eq!(kitchen.send("POST", "/v1/shopping", bad).await.0, 422);
    }
}

#[tokio::test]
async fn an_amount_typed_with_the_name_is_read() {
    let kitchen = Kitchen::new("shopping-typed").await;
    for (at, (typed, name, quantity, unit)) in [
        (
            "2 cans black beans",
            "black beans",
            json!(2.0),
            json!("can"),
        ),
        ("2% milk", "2% milk", Value::Null, Value::Null),
    ]
    .into_iter()
    .enumerate()
    {
        let body =
            json!({"requestId": format!("typed-000{at}"), "name": typed, "reason": "manual"});
        let (status, line) = kitchen.send("POST", "/v1/shopping", body).await;
        assert_eq!(status, 201, "{line}");
        assert_eq!(
            (&line["name"], &line["quantity"], &line["unit"]),
            (&json!(name), &quantity, &unit)
        );
    }
}
