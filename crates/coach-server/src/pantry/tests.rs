use coach_core::food::Source;
use serde_json::{Value, json};

use super::*;
use crate::foods::tests::{Answer, Fake, fetched, temp_db};
use crate::storage::CoachDb;

async fn body(response: Response) -> (StatusCode, Value) {
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn reply<T: IntoResponse>(result: Result<T, Reply>) -> Response {
    match result {
        Ok(value) => value.into_response(),
        Err(reply) => reply.into_response(),
    }
}

async fn post_item(foods: &Foods, input: Value) -> (StatusCode, Value) {
    body(reply(
        add(
            State(foods.clone()),
            Json(serde_json::from_value(input).unwrap()),
        )
        .await,
    ))
    .await
}

async fn patch_item(foods: &Foods, id: &str, input: Value) -> (StatusCode, Value) {
    body(reply(
        update(
            State(foods.clone()),
            Path(id.to_owned()),
            Json(serde_json::from_value(input).unwrap()),
        )
        .await,
    ))
    .await
}

async fn use_some(foods: &Foods, id: &str, input: Value) -> (StatusCode, Value) {
    body(reply(
        consume(
            State(foods.clone()),
            Path(id.to_owned()),
            Json(serde_json::from_value(input).unwrap()),
        )
        .await,
    ))
    .await
}

async fn listed(foods: &Foods, include_deleted: bool) -> Value {
    let query = ListQuery {
        location: None,
        include_deleted,
    };
    body(reply(list(State(foods.clone()), Query(query)).await))
        .await
        .1
}

async fn price_item(foods: &Foods, id: &str, input: Value) -> (StatusCode, Value) {
    body(reply(
        add_price(
            State(foods.clone()),
            Path(id.to_owned()),
            Json(serde_json::from_value(input).unwrap()),
        )
        .await,
    ))
    .await
}

async fn prices_listed(foods: &Foods, include_deleted: bool) -> Vec<Value> {
    let Json(page) = crate::prices::list(
        State(foods.db().clone()),
        Query(crate::prices::ListQuery {
            ingredient_id: None,
            include_deleted: Some(include_deleted.to_string()),
            limit: None,
            offset: None,
        }),
    )
    .await
    .unwrap();
    page.items
        .into_iter()
        .map(|item| serde_json::to_value(item).unwrap())
        .collect()
}

#[tokio::test]
async fn prices_paid_are_recorded_once_per_item_and_follow_the_items_ingredient() {
    let (foods, _off, path) = setup("pantry-prices", Answer::Missing);
    let today = today().to_string();

    // With the add: amount and unit default to what is added.
    let input = json!({"requestId": "pantry-price-1", "name": "Tomato paste", "quantity": 6,
        "unit": "oz", "location": "pantry", "price": {"cents": 129}});
    let (status, paste) = post_item(&foods, input.clone()).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        paste["price"],
        json!({"id": paste["price"]["id"], "ingredientId": "tomato-paste", "cents": 129,
            "amount": 6.0, "unit": "oz", "observedOn": today, "deletedAt": null})
    );
    assert_eq!(post_item(&foods, input.clone()).await.1["id"], paste["id"]);
    let mut changed = input;
    changed["price"]["cents"] = json!(139);
    assert_eq!(post_item(&foods, changed).await.0, StatusCode::CONFLICT);
    for bad in [
        json!({"cents": 0}),
        json!({"cents": 100, "amount": 0}),
        json!({"cents": 100, "unit": " "}),
    ] {
        let (status, _) = post_item(
            &foods,
            json!({"requestId": "pantry-price-bad", "name": "Beans", "quantity": 1,
                "unit": "can", "location": "pantry", "price": bad}),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let (status, _) = post_item(
        &foods,
        json!({"requestId": "pantry-price-unkeyed", "name": "(optional)", "quantity": 1,
            "unit": "each", "location": "pantry", "price": {"cents": 100}}),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "no ingredient to price"
    );

    // Afterwards, once per item; a package size other than the stock.
    let (_, milk) = post_item(
        &foods,
        json!({"requestId": "pantry-price-2", "name": "Milk", "quantity": 0.5, "unit": "l",
            "location": "fridge"}),
    )
    .await;
    assert_eq!(milk["price"], Value::Null);
    let id = milk["id"].as_str().unwrap();
    let priced = json!({"requestId": "price-milk-1", "cents": 249, "amount": 1, "unit": "litre"});
    let (status, item) = price_item(&foods, id, priced.clone()).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        (
            &item["price"]["cents"],
            &item["price"]["amount"],
            &item["price"]["unit"]
        ),
        (&json!(249), &json!(1.0), &json!("l"))
    );
    assert_eq!(price_item(&foods, id, priced).await.0, StatusCode::OK);
    assert_eq!(
        price_item(
            &foods,
            id,
            json!({"requestId": "price-milk-1", "cents": 259})
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        price_item(
            &foods,
            id,
            json!({"requestId": "price-milk-2", "cents": 259})
        )
        .await
        .0,
        StatusCode::CONFLICT,
        "one price per item"
    );
    assert_eq!(
        price_item(
            &foods,
            "nope",
            json!({"requestId": "price-nope-1", "cents": 1})
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );

    // Renaming moves the price to the new name's ingredient.
    let (status, renamed) =
        patch_item(&foods, id, json!({"version": 1, "name": "Whole milk"})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(renamed["price"]["ingredientId"], "whole-milk");

    // Listed under /v1/prices, newest first; removing the item keeps the price.
    assert_eq!(
        remove(State(foods.clone()), Path(id.to_owned()))
            .await
            .unwrap(),
        StatusCode::NO_CONTENT
    );
    let listed = prices_listed(&foods, false).await;
    assert_eq!(
        listed
            .iter()
            .map(|p| (
                p["ingredientName"].as_str().unwrap(),
                p["origin"].as_str().unwrap(),
                p["current"].as_bool().unwrap()
            ))
            .collect::<Vec<_>>(),
        [
            ("whole milk", "pantryItem", true),
            ("tomato paste", "pantryAdd", true)
        ]
    );
    assert_eq!(listed[0]["pantryItemName"], "Whole milk");

    // A mistaken price: soft delete, then restore.
    let price_id = listed[1]["id"].as_str().unwrap().to_owned();
    let db = foods.db().clone();
    assert_eq!(
        crate::prices::remove(State(db.clone()), Path(price_id.clone()))
            .await
            .unwrap(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(prices_listed(&foods, false).await.len(), 1);
    let all = prices_listed(&foods, true).await;
    assert_eq!((all.len(), &all[1]["current"]), (2, &json!(false)));
    crate::prices::restore(State(db), Path(price_id))
        .await
        .unwrap();
    assert_eq!(prices_listed(&foods, false).await.len(), 2);
    let _ = std::fs::remove_file(path);
}

#[tokio::test]
async fn a_deleted_price_can_be_replaced() {
    let (foods, _off, path) = setup("pantry-reprice", Answer::Missing);
    let (_, item) = post_item(
        &foods,
        json!({"requestId": "reprice-item", "name": "Milk", "quantity": 1, "unit": "l",
            "location": "fridge", "price": {"cents": 9249}}),
    )
    .await;
    let id = item["id"].as_str().unwrap();
    let db = foods.db().clone();
    let delete = async |price: &Value| {
        let price = price["id"].as_str().unwrap().to_owned();
        crate::prices::remove(State(db.clone()), Path(price)).await
    };
    let restore = async |price: &Value| {
        let price = price["id"].as_str().unwrap().to_owned();
        crate::prices::restore(State(db.clone()), Path(price)).await
    };
    let mistake = item["price"].clone();
    delete(&mistake).await.unwrap();

    let second = json!({"requestId": "reprice-second", "cents": 259});
    let (status, item) = price_item(&foods, id, second.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{item}");
    assert_eq!(
        (&item["price"]["cents"], &item["price"]["deletedAt"]),
        (&json!(259), &Value::Null)
    );
    // Sending it again adds nothing, and there is still only one at a time.
    assert_eq!(price_item(&foods, id, second).await.0, StatusCode::OK);
    let third = json!({"requestId": "reprice-third", "cents": 269});
    assert_eq!(
        price_item(&foods, id, third.clone()).await.0,
        StatusCode::CONFLICT
    );

    // The list shows the price that counts, and both stay in the history.
    assert_eq!(listed(&foods, false).await[0]["price"]["cents"], 259);
    assert_eq!(prices_listed(&foods, false).await.len(), 1);
    assert_eq!(prices_listed(&foods, true).await.len(), 2);

    // The mistake can't come back beside it, only instead of it.
    let (status, message) = restore(&mistake).await.unwrap_err();
    assert_eq!(status, StatusCode::CONFLICT, "{message}");
    delete(&item["price"]).await.unwrap();
    restore(&mistake).await.unwrap();
    delete(&mistake).await.unwrap();
    // Deleted twice, it can be priced a third time.
    assert_eq!(price_item(&foods, id, third).await.0, StatusCode::CREATED);
    let _ = std::fs::remove_file(path);
}

fn setup(name: &str, answer: Answer) -> (Foods, std::sync::Arc<Fake>, std::path::PathBuf) {
    let (db, path) = temp_db(name);
    let off = Fake::new(Source::OpenFoodFacts, answer);
    (Foods::new(db, vec![off.clone()]), off, path)
}

#[tokio::test]
async fn scanned_items_are_prefilled_from_the_product() {
    let (foods, off, path) = setup(
        "pantry-scan",
        Answer::Found(fetched(Source::OpenFoodFacts, "Rolled oats")),
    );
    let input = json!({
        "requestId": "pantry-0001",
        "barcode": "(01)00036000291452(17)270615",
        "location": "pantry"
    });
    let (status, item) = post_item(&foods, input.clone()).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(item["name"], "Rolled oats");
    assert_eq!(item["quantity"], 400.0);
    assert_eq!(item["unit"], "g");
    assert_eq!(item["gtin"], "00036000291452");
    assert!(item["productId"].is_string());
    assert_eq!(item["expiresOn"], "2027-06-15", "from GS1 AI (17)");
    assert_eq!(item["version"], 1);

    let (status, retry) = post_item(&foods, input.clone()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(retry["id"], item["id"]);
    assert_eq!(off.calls(), 1, "a retry doesn't look the product up again");
    let mut changed = input;
    changed["location"] = json!("fridge");
    assert_eq!(post_item(&foods, changed).await.0, StatusCode::CONFLICT);

    // Typed values win over the product's.
    let (status, typed) = post_item(
        &foods,
        json!({"requestId": "pantry-0002", "barcode": "036000291452", "name": "Oats (open bag)",
               "quantity": "0.25", "unit": "kg", "location": "pantry", "expiresOn": "2027-01-01"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        (
            &typed["name"],
            &typed["quantity"],
            &typed["unit"],
            &typed["expiresOn"]
        ),
        (
            &json!("Oats (open bag)"),
            &json!(0.25),
            &json!("kg"),
            &json!("2027-01-01")
        )
    );
    drop(foods);
    let _ = std::fs::remove_file(path);
}

#[tokio::test]
async fn unknown_or_unreachable_barcodes_need_a_name() {
    let (foods, off, path) = setup("pantry-unknown", Answer::Missing);
    let scan =
        |id: &str| json!({"requestId": id, "barcode": "4006381333931", "location": "pantry"});
    let (status, _) = post_item(&foods, scan("pantry-0001")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let mut named = scan("pantry-0002");
    named["name"] = json!("Mystery crackers");
    named["quantity"] = json!(1);
    named["unit"] = json!("box");
    let (status, item) = post_item(&foods, named).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(item["gtin"], "04006381333931");
    assert!(item["productId"].is_null());

    off.answer(Answer::Down);
    let (status, _) = post_item(
        &foods,
        json!({"requestId": "pantry-0003",
        "barcode": "96385074", "location": "pantry"}),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);

    let (status, garlic) = post_item(
        &foods,
        json!({"requestId": "pantry-0004",
        "name": "Garlic", "quantity": 5, "unit": "Cloves", "location": "pantry"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert!(garlic["gtin"].is_null());
    assert_eq!(garlic["unit"], "clove");

    for bad in [
        json!({"requestId": "pantry-0005", "name": "Garlic", "quantity": 0, "unit": "clove",
            "location": "pantry"}),
        json!({"requestId": "pantry-0006", "name": "Garlic", "quantity": 1, "location": "pantry"}),
        json!({"requestId": "pantry-0007", "quantity": 1, "unit": "each", "location": "pantry"}),
        json!({"requestId": "pantry-0008", "name": "Eggs", "quantity": 6, "unit": "each",
               "location": "fridge", "expiresOn": "2027-02-30"}),
        json!({"requestId": "pantry-0009", "name": "Rice", "quantity": 9000, "unit": "kg",
               "location": "pantry"}),
        json!({"requestId": "short", "name": "Eggs", "quantity": 6, "unit": "each", "location": "fridge"}),
    ] {
        assert_eq!(
            post_item(&foods, bad).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    drop(foods);
    let _ = std::fs::remove_file(path);
}

#[tokio::test]
async fn edits_need_the_current_version_and_use_converts_only_exact_units() {
    let (foods, _, path) = setup("pantry-edit", Answer::Missing);
    let (_, rice) = post_item(
        &foods,
        json!({"requestId": "pantry-0001", "name": "Rice",
        "quantity": 1, "unit": "kg", "location": "pantry", "expiresOn": "2027-03-01"}),
    )
    .await;
    let id = rice["id"].as_str().unwrap().to_owned();

    let edit = json!({"version": 1, "quantity": 900, "unit": "g", "expiresOn": null});
    let (status, edited) = patch_item(&foods, &id, edit.clone()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (&edited["quantity"], &edited["unit"]),
        (&json!(900.0), &json!("g"))
    );
    assert!(edited["expiresOn"].is_null());
    assert_eq!(edited["version"], 2);
    let (status, retried) = patch_item(&foods, &id, edit).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a repeated edit that already applied succeeds"
    );
    assert_eq!(retried["version"], 2);
    let (status, _) = patch_item(&foods, &id, json!({"version": 1, "location": "fridge"})).await;
    assert_eq!(status, StatusCode::CONFLICT);

    let used = json!({"requestId": "use-000001", "amount": 0.2, "unit": "kg"});
    let (status, after) = use_some(&foods, &id, used.clone()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(after["quantity"], 700.0);
    assert_eq!(after["version"], 3);
    let (_, again) = use_some(&foods, &id, used).await;
    assert_eq!(again["quantity"], 700.0, "a retry doesn't subtract twice");
    let (status, _) = use_some(
        &foods,
        &id,
        json!({"requestId": "use-000001", "amount": 0.3, "unit": "kg"}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let refused = consume(
        State(foods.clone()),
        Path(id.clone()),
        Json(
            serde_json::from_value(json!({"requestId": "use-000002", "amount": 1, "unit": "cup"}))
                .unwrap(),
        ),
    )
    .await
    .unwrap_err();
    assert_eq!(
        refused.0,
        StatusCode::UNPROCESSABLE_ENTITY,
        "cups of rice need a density"
    );
    assert!(refused.1.contains("tracked in g"));
    let (_, after) = use_some(
        &foods,
        &id,
        json!({"requestId": "use-000003", "amount": 2, "unit": "lb"}),
    )
    .await;
    assert_eq!(
        after["quantity"], 0.0,
        "using more than is left stops at zero"
    );

    let (status, _) = patch_item(&foods, "nope", json!({"version": 1, "quantity": 1})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    drop(foods);
    let _ = std::fs::remove_file(path);
}

#[tokio::test]
async fn removed_items_can_be_restored() {
    let (foods, _, path) = setup("pantry-remove", Answer::Missing);
    let (_, milk) = post_item(
        &foods,
        json!({"requestId": "pantry-0001", "name": "Milk",
        "quantity": 1, "unit": "l", "location": "fridge", "expiresOn": "2026-12-09"}),
    )
    .await;
    let (_, beans) = post_item(
        &foods,
        json!({"requestId": "pantry-0002", "name": "Black beans",
        "quantity": 2, "unit": "can", "location": "pantry"}),
    )
    .await;
    let id = milk["id"].as_str().unwrap().to_owned();
    let order: Vec<_> = listed(&foods, false)
        .await
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["name"].clone())
        .collect();
    assert_eq!(
        order,
        [json!("Milk"), json!("Black beans")],
        "soonest expiry first"
    );

    assert_eq!(
        remove(State(foods.clone()), Path(id.clone())).await,
        Ok(StatusCode::NO_CONTENT)
    );
    let visible = listed(&foods, false).await;
    assert_eq!(visible.as_array().unwrap().len(), 1);
    assert_eq!(visible[0]["id"], beans["id"]);
    let all = listed(&foods, true).await;
    assert!(
        all.as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == milk["id"] && item["deletedAt"].is_string())
    );
    let (status, _) = patch_item(&foods, &id, json!({"version": 1, "quantity": 0.5})).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "restore before editing");
    let (status, _) = use_some(
        &foods,
        &id,
        json!({"requestId": "use-000001", "amount": 100, "unit": "ml"}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    assert_eq!(
        restore(State(foods.clone()), Path(id.clone())).await,
        Ok(StatusCode::NO_CONTENT)
    );
    let (status, used) = use_some(
        &foods,
        &id,
        json!({"requestId": "use-000002", "amount": 250, "unit": "ml"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(used["quantity"], 0.75);
    assert!(used["deletedAt"].is_null());
    assert_eq!(
        remove(State(foods.clone()), Path("nope".into()))
            .await
            .unwrap_err()
            .0,
        StatusCode::NOT_FOUND
    );
    drop(foods);
    let _ = std::fs::remove_file(path);
}

// ---- Through the routes, with cooking and shopping ----

/// The kitchen's own routes over a new database.
pub struct Kitchen {
    pub db: CoachDb,
    pub app: Router,
    path: std::path::PathBuf,
}

impl Drop for Kitchen {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

impl Kitchen {
    pub async fn new(name: &str) -> Self {
        let (db, path) = temp_db(name);
        let foods = Foods::new(db.clone(), Vec::new());
        let app = Router::new()
            .nest("/v1/pantry", routes(foods))
            .nest("/v1/cooking", crate::cooking::routes(db.clone()))
            .nest("/v1/shopping", crate::shopping::routes(db.clone()));
        Self { db, app, path }
    }

    pub async fn send(&self, method: &str, path: &str, input: Value) -> (u16, Value) {
        let request = axum::http::Request::builder()
            .method(method)
            .uri(path)
            .header("content-type", "application/json")
            .body(axum::body::Body::from(input.to_string()))
            .unwrap();
        let response = tower::ServiceExt::oneshot(self.app.clone(), request)
            .await
            .unwrap();
        let status = response.status().as_u16();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let value = serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| json!(String::from_utf8_lossy(&bytes)));
        (status, value)
    }

    /// A recipe for 4 whose nutrition the page declares: 300 kcal a serving.
    pub async fn recipe(&self, id: &'static str, lines: &'static [&'static str]) {
        self.db
            .write(move |tx, s| {
                let mut draft =
                    crate::recipes::nutrition::test_support::draft(id, id, Some(4), lines);
                draft.declared_nutrition = Some(coach_core::recipe::DeclaredNutrition {
                    basis: coach_core::recipe::DeclaredNutritionBasis::Page,
                    serving_size: None,
                    per_serving: coach_core::food::Nutrients {
                        kcal: Some(300.0),
                        protein_g: Some(20.0),
                        carbs_g: Some(30.0),
                        fat_g: Some(10.0),
                        ..Default::default()
                    },
                });
                crate::recipes::store::ingest_draft(tx, s, draft).map(|_| ())
            })
            .await
            .unwrap();
    }

    pub async fn add(&self, request_id: &str, name: &str, quantity: Value, unit: &str) -> String {
        let (status, item) = self
            .send(
                "POST",
                "/v1/pantry",
                json!({"requestId": request_id, "name": name, "quantity": quantity,
                    "unit": unit, "location": "pantry"}),
            )
            .await;
        assert_eq!(status, 201, "{item}");
        item["id"].as_str().unwrap().to_owned()
    }

    pub async fn pantry(&self) -> Vec<Value> {
        let (_, items) = self.send("GET", "/v1/pantry", Value::Null).await;
        items.as_array().unwrap().clone()
    }

    pub async fn quantity(&self, id: &str) -> Value {
        let (_, items) = self
            .send("GET", "/v1/pantry?includeDeleted=true", Value::Null)
            .await;
        let items = items.as_array().unwrap();
        items.iter().find(|item| item["id"] == id).unwrap()["quantity"].clone()
    }

    async fn history(&self, id: &str) -> Vec<Value> {
        let path = format!("/v1/pantry/{id}/history");
        let (_, lines) = self.send("GET", &path, Value::Null).await;
        lines.as_array().unwrap().clone()
    }

    async fn undo(&self, line: &Value, request_id: &str) -> (u16, Value) {
        let path = format!("/v1/pantry/events/{}/undo", line["seq"]);
        self.send("POST", &path, json!({ "requestId": request_id }))
            .await
    }

    async fn cook(&self, recipe: &str, request_id: &str, more: Value) -> (u16, Value) {
        let mut input = json!({"requestId": request_id, "day": "2026-12-20"});
        input
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        let path = format!("/v1/cooking/recipes/{recipe}/complete");
        self.send("POST", &path, input).await
    }

    async fn meals(&self) -> usize {
        let day = "2026-12-20".to_owned();
        self.db.food_entries(day).await.unwrap().len()
    }
}

fn kinds(lines: &[Value]) -> Vec<&str> {
    lines.iter().map(|l| l["kind"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn a_price_is_for_what_was_brought_in() {
    let kitchen = Kitchen::new("kitchen-price").await;
    let (_, butter) = kitchen
        .send(
            "POST",
            "/v1/pantry",
            json!({"requestId": "butter-0001", "name": "Butter", "quantity": 250, "unit": "g", "location": "fridge"}),
        )
        .await;
    let path = format!("/v1/pantry/{}", butter["id"].as_str().unwrap());
    let (status, _) = kitchen
        .send("PATCH", &path, json!({"version": 1, "quantity": 100}))
        .await;
    assert_eq!(status, 200);
    let (status, priced) = kitchen
        .send(
            "POST",
            &format!("{path}/price"),
            json!({"requestId": "butter-price", "cents": 425}),
        )
        .await;
    assert_eq!((status, &priced["price"]["amount"]), (201, &json!(250.0)));
}

#[tokio::test]
async fn an_unknown_amount_is_never_zero() {
    let kitchen = Kitchen::new("kitchen-unknown").await;
    let (_, flour) = kitchen
        .send(
            "POST",
            "/v1/pantry",
            json!({"requestId": "flour-0001", "name": "Flour", "location": "pantry"}),
        )
        .await;
    assert_eq!(
        (&flour["quantity"], &flour["unit"]),
        (&Value::Null, &json!("each"))
    );
    let id = flour["id"].as_str().unwrap();
    let consume = format!("/v1/pantry/{id}/consume");
    let some = json!({"requestId": "flour-use-1", "amount": 1});
    let (_, after) = kitchen.send("POST", &consume, some).await;
    assert_eq!(after["quantity"], Value::Null, "some of it is still some");
    let patch = json!({"version": 2, "quantity": 300, "unit": "g", "approximate": true});
    let (_, counted) = kitchen
        .send("PATCH", &format!("/v1/pantry/{id}"), patch)
        .await;
    assert_eq!(
        (&counted["quantity"], &counted["approximate"]),
        (&json!(300.0), &json!(true))
    );
    let half = json!({"requestId": "flour-use-2", "amount": 100, "unit": "g"});
    let (_, after) = kitchen.send("POST", &consume, half).await;
    assert_eq!(
        (&after["quantity"], &after["approximate"]),
        (&json!(200.0), &json!(true))
    );

    let gone = json!({"requestId": "flour-gone-1"});
    let (_, after) = kitchen.send("POST", &consume, gone.clone()).await;
    assert_eq!(
        (&after["quantity"], &after["approximate"]),
        (&json!(0.0), &json!(false))
    );
    let (_, again) = kitchen.send("POST", &consume, gone).await;
    assert_eq!(again["version"], after["version"]);
    let tiny = json!({"requestId": "flour-use-3", "amount": 0.0001, "unit": "g"});
    assert_eq!(kitchen.send("POST", &consume, tiny).await.0, 422);
}

#[tokio::test]
async fn each_change_is_in_the_history_and_can_be_undone_once() {
    let kitchen = Kitchen::new("kitchen-history").await;
    let rice = kitchen.add("rice-00001", "Rice", json!(1000), "g").await;
    let consume = format!("/v1/pantry/{rice}/consume");
    kitchen
        .send(
            "POST",
            &consume,
            json!({"requestId": "rice-use-1", "amount": 200}),
        )
        .await;
    kitchen
        .send(
            "POST",
            &consume,
            json!({"requestId": "rice-use-2", "amount": 1, "unit": "lb", "kind": "threwOut"}),
        )
        .await;
    kitchen
        .send(
            "PATCH",
            &format!("/v1/pantry/{rice}"),
            json!({"version": 3, "location": "freezer"}),
        )
        .await;
    let lines = kitchen.history(&rice).await;
    assert_eq!(kinds(&lines), ["moved", "threwOut", "used", "added"]);
    assert_eq!(
        lines[0]["details"],
        json!([{"field": "location", "from": "pantry", "to": "freezer"}])
    );
    assert_eq!(
        (
            &lines[1]["amount"],
            &lines[1]["amountUnit"],
            &lines[1]["before"],
            &lines[1]["after"]
        ),
        (&json!(1.0), &json!("lb"), &json!(800.0), &json!(346.408))
    );

    // The older use, with a later one standing.
    let (status, item) = kitchen.undo(&lines[2], "undo-rice-1").await;
    assert_eq!((status, &item["quantity"]), (200, &json!(546.408)));
    assert_eq!(item["location"], "freezer");
    let (_, again) = kitchen.undo(&lines[2], "undo-rice-1").await;
    assert_eq!(again["quantity"], 546.408, "a resend");
    let (status, why) = kitchen.undo(&lines[2], "undo-rice-2").await;
    assert_eq!((status, why), (409, json!("That was already undone.")));

    // Counting settles everything before it.
    let version = item["version"].clone();
    kitchen
        .send(
            "PATCH",
            &format!("/v1/pantry/{rice}"),
            json!({"version": version, "quantity": 400}),
        )
        .await;
    let lines = kitchen.history(&rice).await;
    assert_eq!(kinds(&lines[..2]), ["counted", "undone"]);
    let threw = lines.iter().find(|l| l["kind"] == "threwOut").unwrap();
    assert_eq!(threw["canUndo"], false);
    let (status, why) = kitchen.undo(threw, "undo-rice-3").await;
    assert_eq!(status, 409);
    assert!(why.as_str().unwrap().contains("counted"), "{why}");
    assert_eq!(kitchen.quantity(&rice).await, 400.0);
    // The count itself can be taken back.
    let (status, item) = kitchen.undo(&lines[0], "undo-rice-4").await;
    assert_eq!((status, &item["quantity"]), (200, &json!(546.408)));

    // Looking again changes nothing but when it was last seen.
    let check = json!({"requestId": "rice-check"});
    let path = format!("/v1/pantry/{rice}/check");
    let (_, seen) = kitchen.send("POST", &path, check.clone()).await;
    kitchen.send("POST", &path, check).await;
    assert_eq!(seen["quantity"], 546.408);
    assert!(seen["seenAt"].as_str() >= item["seenAt"].as_str());
    let lines = kitchen.history(&rice).await;
    assert_eq!(kinds(&lines[..2]), ["checked", "undone"]);
}

const STEW: &[&str] = &["4 eggs", "200 g rice", "2 cloves garlic"];

#[tokio::test]
async fn undoing_a_cook_puts_back_exactly_what_it_took_once() {
    let kitchen = Kitchen::new("kitchen-undo-cook").await;
    kitchen.recipe("stew", STEW).await;
    let eggs = kitchen.add("eggs-old-1", "Eggs", json!(3), "each").await;
    let more = kitchen.add("eggs-new-1", "Eggs", json!(12), "each").await;
    let rice = kitchen.add("rice-00001", "Rice", json!(150), "g").await;

    let (status, receipt) = kitchen.cook("stew", "cook-stew-1", json!({})).await;
    assert_eq!(status, 201, "{receipt}");
    assert_eq!(receipt["pantryShort"][0]["short"], 50.0);
    assert_eq!(receipt["pantrySkipped"][0]["reason"], "notInPantry");
    let left = async || {
        (
            kitchen.quantity(&eggs).await,
            kitchen.quantity(&more).await,
            kitchen.quantity(&rice).await,
        )
    };
    assert_eq!(left().await, (json!(0.0), json!(11.0), json!(0.0)));
    assert_eq!(kitchen.meals().await, 1);

    // More was used, and the rice counted, before undoing.
    kitchen
        .send(
            "POST",
            &format!("/v1/pantry/{more}/consume"),
            json!({"requestId": "egg-snack", "amount": 2}),
        )
        .await;
    kitchen
        .send(
            "PATCH",
            &format!("/v1/pantry/{rice}"),
            json!({"version": 2, "quantity": 500}),
        )
        .await;
    let path = "/v1/cooking/cooks/cook-stew-1";
    let (_, before) = kitchen.send("GET", path, Value::Null).await;
    assert_eq!(before["taken"].as_array().unwrap().len(), 3);
    assert_eq!(before["inDiary"], true);
    let (status, undone) = kitchen
        .send("POST", &format!("{path}/undo"), json!({}))
        .await;
    assert_eq!(status, 200, "{undone}");
    let returned: Vec<_> = undone["taken"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            (
                t["name"].as_str().unwrap(),
                t["returned"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(returned, [("Eggs", true), ("Eggs", true), ("Rice", false)]);
    assert!(
        undone["taken"][2]["kept"]
            .as_str()
            .unwrap()
            .contains("counted")
    );
    assert_eq!(left().await, (json!(3.0), json!(10.0), json!(500.0)));
    assert_eq!(kitchen.meals().await, 0);

    let (status, again) = kitchen
        .send("POST", &format!("{path}/undo"), json!({}))
        .await;
    assert_eq!((status, &again), (200, &undone), "undone once");
    assert_eq!(left().await, (json!(3.0), json!(10.0), json!(500.0)));
    // It can be cooked again the same day without asking.
    assert_eq!(kitchen.cook("stew", "cook-stew-2", json!({})).await.0, 201);
}

/// What a batch's own history says is there: its first amount and every line that still stands.
fn replayed(history: &[Value]) -> Value {
    let mut there = Some(0.0);
    for line in history.iter().rev() {
        let (before, after) = (line["before"].as_f64(), line["after"].as_f64());
        match line["kind"].as_str().unwrap() {
            _ if line["undone"] == true => {}
            "added" | "counted" => there = after,
            "used" | "threwOut" if line["amount"].is_null() => there = Some(0.0),
            "used" | "cooked" | "threwOut" => {
                there = match (before, after) {
                    (Some(before), Some(after)) if before == after => there,
                    (Some(before), Some(after)) => there.map(|there| there - (before - after)),
                    _ => None,
                }
            }
            _ => {}
        }
    }
    there.map_or(Value::Null, |there| {
        json!((there.max(0.0) * 1000.0).round() / 1000.0)
    })
}

#[tokio::test]
async fn uses_counts_and_cooks_undone_in_any_order_leave_the_right_amounts() {
    for seed in 1..=3_u64 {
        let kitchen = Kitchen::new(&format!("kitchen-any-order-{seed}")).await;
        kitchen.recipe("stew", STEW).await;
        kitchen
            .recipe("pilaf", &["350 g rice", "7 cloves garlic", "1 egg"])
            .await;
        let mut state = seed;
        let mut below = move |sides: u64| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (state >> 33) % sides
        };
        let mut made = 0;
        let mut request = move || {
            made += 1;
            format!("any-order-{made}")
        };
        let mut batches = Vec::new();
        for (name, quantity, unit) in [
            ("Eggs", json!(5), "each"),
            ("Eggs", json!(12), "each"),
            ("Rice", json!(900), "g"),
            ("Rice", json!(2000), "g"),
            ("Garlic", json!(30), "cloves"),
            ("Garlic", Value::Null, "cloves"),
        ] {
            let id = kitchen.add(&request(), name, quantity.clone(), unit).await;
            let quantity = quantity.as_f64().map_or(Value::Null, |q| json!(q));
            batches.push((id, quantity));
        }
        let check = async |step: &str| {
            for (id, _) in &batches {
                let lines = kitchen.history(id).await;
                let told = replayed(&lines);
                assert_eq!(
                    kitchen.quantity(id).await,
                    told,
                    "seed {seed}, {step}: {lines:#?}"
                );
            }
        };
        let undo_cook = async |id: String| {
            let path = format!("/v1/cooking/cooks/{id}/undo");
            let (status, undone) = kitchen.send("POST", &path, json!({})).await;
            assert_eq!(status, 200, "{undone}");
            for line in undone["taken"].as_array().unwrap() {
                let why = line["kept"].as_str();
                assert!(
                    line["returned"] == true
                        || why
                            .is_some_and(|why| why.contains("counted") || why.contains("all gone")),
                    "{line}"
                );
            }
        };
        let mut cooks: Vec<String> = Vec::new();
        for _ in 0..40 {
            let (id, _) = &batches[below(6) as usize];
            let (path, sent) = (format!("/v1/pantry/{id}"), request());
            let step = match below(12) {
                0..=3 => {
                    let used =
                        json!({"requestId": sent, "amount": below(300) as f64 / 8.0 + 0.125});
                    let path = format!("{path}/consume");
                    assert_eq!(kitchen.send("POST", &path, used).await.0, 200);
                    "used"
                }
                4 => {
                    let gone = json!({"requestId": sent, "kind": "threwOut"});
                    let path = format!("{path}/consume");
                    assert_eq!(kitchen.send("POST", &path, gone).await.0, 200);
                    "threw out"
                }
                5 => {
                    let items = kitchen.pantry().await;
                    let item = items.iter().find(|item| item["id"] == **id).unwrap();
                    let quantity = match below(4) {
                        0 => Value::Null,
                        _ => json!(below(1000)),
                    };
                    let count = json!({"version": item["version"], "quantity": quantity});
                    assert_eq!(kitchen.send("PATCH", &path, count).await.0, 200);
                    "counted"
                }
                6..=8 => {
                    let recipe = ["stew", "pilaf"][below(2) as usize];
                    let (status, _) = kitchen.cook(recipe, &sent, json!({"again": true})).await;
                    assert_eq!(status, 201);
                    cooks.push(sent);
                    "cooked"
                }
                9 if !cooks.is_empty() => {
                    let at = below(cooks.len() as u64) as usize;
                    undo_cook(cooks.swap_remove(at)).await;
                    "undid a cook"
                }
                _ => {
                    let lines = kitchen.history(id).await;
                    let used: Vec<&Value> = lines
                        .iter()
                        .filter(|l| l["canUndo"] == true && l["kind"] != "added")
                        .collect();
                    if !used.is_empty() {
                        let line = used[below(used.len() as u64) as usize];
                        assert_eq!(kitchen.undo(line, &sent).await.0, 200);
                    }
                    "undid a line"
                }
            };
            check(step).await;
        }
        while !cooks.is_empty() {
            let at = below(cooks.len() as u64) as usize;
            undo_cook(cooks.swap_remove(at)).await;
            check("undid the last cooks").await;
        }
        assert_eq!(kitchen.meals().await, 0);
        for (id, start) in &batches {
            loop {
                let lines = kitchen.history(id).await;
                let standing: Vec<&Value> = lines
                    .iter()
                    .filter(|l| l["undone"] == false && l["kind"] != "added")
                    .filter(|l| l["kind"] != "undone")
                    .collect();
                if standing.is_empty() {
                    break;
                }
                let open: Vec<&&Value> = standing.iter().filter(|l| l["canUndo"] == true).collect();
                assert!(!open.is_empty(), "seed {seed}: stuck in {lines:#?}");
                let line = open[below(open.len() as u64) as usize];
                assert_eq!(kitchen.undo(line, &request()).await.0, 200);
                check("undid the last lines").await;
            }
            let (_, items) = kitchen.send("GET", "/v1/pantry", Value::Null).await;
            let items = items.as_array().unwrap();
            let item = items.iter().find(|item| item["id"] == **id).unwrap();
            assert_eq!(
                (&item["quantity"], &item["approximate"]),
                (start, &json!(false)),
                "seed {seed}"
            );
        }
    }
}

#[tokio::test]
async fn the_same_cook_is_recorded_once_and_a_second_one_only_on_purpose() {
    let kitchen = Kitchen::new("kitchen-twice").await;
    kitchen.recipe("stew", STEW).await;
    let eggs = kitchen.add("eggs-00001", "Eggs", json!(12), "each").await;
    let start = "/v1/cooking/recipes/stew/start";
    let (_, tab) = kitchen
        .send("POST", start, json!({"requestId": "tab-one-1"}))
        .await;
    let (_, other) = kitchen
        .send("POST", start, json!({"requestId": "tab-two-1"}))
        .await;
    assert_eq!(tab["id"], other["id"], "both tabs are in one cook");

    let (status, _) = kitchen.cook("stew", "tab-one-1", json!({})).await;
    assert_eq!(status, 201);
    let (status, again) = kitchen.cook("stew", "tab-one-1", json!({})).await;
    assert_eq!((status, &again["id"]), (200, &json!("tab-one-1")));
    // The answer was lost and it is sent again days later: still the day it was saved for.
    let (status, again) = kitchen
        .cook("stew", "tab-one-1", json!({"day": null}))
        .await;
    assert_eq!((status, &again["day"]), (200, &json!("2026-12-20")));
    // A page from before cooks were shared sends an id of its own.
    let (status, asked) = kitchen.cook("stew", "stale-page-1", json!({})).await;
    assert_eq!((status, &asked["code"]), (409, &json!("cookedAlready")));
    // Also just after midnight.
    let (status, _) = kitchen
        .cook("stew", "stale-page-1", json!({"day": "2026-12-21"}))
        .await;
    assert_eq!(status, 409);
    assert_eq!(kitchen.quantity(&eggs).await, 8.0);

    let (status, _) = kitchen
        .cook("stew", "really-twice", json!({"again": true}))
        .await;
    assert_eq!(status, 201);
    assert_eq!(kitchen.quantity(&eggs).await, 4.0);
    assert_eq!(kitchen.meals().await, 2);
}

#[tokio::test]
async fn a_started_cook_comes_back_and_abandoning_it_takes_nothing() {
    let kitchen = Kitchen::new("kitchen-abandon").await;
    kitchen.recipe("stew", STEW).await;
    let eggs = kitchen.add("eggs-00001", "Eggs", json!(12), "each").await;
    let start = "/v1/cooking/recipes/stew/start";
    let begin = json!({"requestId": "cook-left-1"});
    kitchen.send("POST", start, begin.clone()).await;
    let path = "/v1/cooking/cooks/cook-left-1";
    let timer = json!({"id": "t1", "label": "Rice", "seconds": 600,
        "endsAt": "2026-12-20T18:10:00Z", "leftSeconds": null});
    let (status, moved) = kitchen
        .send(
            "PATCH",
            path,
            json!({"version": 1, "step": 2, "timers": [timer]}),
        )
        .await;
    assert_eq!((status, &moved["step"]), (200, &json!(2)));
    let (_, view) = kitchen
        .send("GET", "/v1/cooking/recipes/stew", Value::Null)
        .await;
    assert_eq!(view["cook"], moved);
    // A tab that was behind gets where it is now.
    let (status, now) = kitchen
        .send("PATCH", path, json!({"version": 1, "step": 5}))
        .await;
    assert_eq!((status, &now), (409, &moved));

    let abandon = format!("{path}/abandon");
    for _ in 0..2 {
        assert_eq!(kitchen.send("POST", &abandon, json!({})).await.0, 204);
    }
    let (_, view) = kitchen
        .send("GET", "/v1/cooking/recipes/stew", Value::Null)
        .await;
    assert_eq!(view["cook"], Value::Null);
    assert_eq!(kitchen.quantity(&eggs).await, 12.0);
    assert_eq!(kitchen.send("POST", start, begin).await.0, 409, "it ended");
    // The page left open after all: finishing it still counts.
    assert_eq!(kitchen.cook("stew", "cook-left-1", json!({})).await.0, 201);
    assert_eq!(kitchen.quantity(&eggs).await, 8.0);
    assert_eq!(kitchen.send("POST", &abandon, json!({})).await.0, 409);
}

#[tokio::test]
async fn making_more_takes_more_and_a_serving_stays_a_serving() {
    let kitchen = Kitchen::new("kitchen-scale").await;
    let lines = &["600 g chicken thighs", "2 tbsp oil", "1 onion"];
    kitchen.recipe("braise", lines).await;
    let chicken = kitchen
        .add("chicken-01", "Chicken thighs", json!(1000), "g")
        .await;
    let onions = kitchen.add("onions-0001", "Onions", json!(5), "each").await;
    let view = "/v1/cooking/recipes/braise";
    let (_, as_written) = kitchen.send("GET", view, Value::Null).await;
    assert_eq!(
        (&as_written["scale"], &as_written["servingsMade"]),
        (&json!(1.0), &json!(4.0))
    );

    let begin = json!({"requestId": "cook-more-1"});
    kitchen
        .send("POST", &format!("{view}/start"), begin.clone())
        .await;
    let path = "/v1/cooking/cooks/cook-more-1";
    for wrong in [0.0, 0.05, 21.0, -1.0] {
        let change = json!({"version": 1, "scale": wrong});
        assert_eq!(kitchen.send("PATCH", path, change).await.0, 422, "{wrong}");
    }
    // 8 servings of a recipe for 4: every tab and a reload show it.
    let double = json!({"version": 1, "scale": 2});
    let (status, cook) = kitchen.send("PATCH", path, double.clone()).await;
    assert_eq!((status, &cook["scale"]), (200, &json!(2.0)));
    assert_eq!(kitchen.send("PATCH", path, double).await.0, 200, "resent");
    let (_, scaled) = kitchen.send("GET", view, Value::Null).await;
    assert_eq!(scaled["servingsMade"], 8.0);
    let of = |at: usize| &scaled["ingredients"][at];
    assert_eq!(of(0)["line"], "600 g chicken thighs");
    assert_eq!(
        of(0)["amount"],
        json!({"quantity": 1200.0, "quantityMax": null, "unit": "g"})
    );
    assert_eq!(
        of(1)["amount"],
        json!({"quantity": 0.25, "quantityMax": null, "unit": "cup"})
    );
    assert_eq!(
        (&of(0)["pantry"]["status"], &of(0)["pantry"]["short"]),
        (&json!("short"), &json!(200.0))
    );

    let (status, receipt) = kitchen
        .cook("braise", "cook-more-1", json!({"servingsEaten": 2}))
        .await;
    assert_eq!(status, 201, "{receipt}");
    assert_eq!(
        (&receipt["scale"], &receipt["servingsMade"]),
        (&json!(2.0), &json!(8.0))
    );
    // 300 kcal a serving, however many are made.
    assert_eq!(receipt["foodLogEntry"]["calories"], 600);
    assert_eq!(kitchen.quantity(&chicken).await, 0.0);
    assert_eq!(kitchen.quantity(&onions).await, 3.0);
    assert_eq!(receipt["pantryShort"][0]["short"], 200.0);
    // Sent again without an answer, with or without the scale the page showed.
    for more in [
        json!({"servingsEaten": 2}),
        json!({"servingsEaten": 2, "scale": 2}),
    ] {
        assert_eq!(kitchen.cook("braise", "cook-more-1", more).await.0, 200);
    }
    assert_eq!(kitchen.quantity(&onions).await, 3.0);
    kitchen
        .send("POST", &format!("{path}/undo"), json!({}))
        .await;
    assert_eq!(kitchen.quantity(&chicken).await, 1000.0);
    assert_eq!(kitchen.quantity(&onions).await, 5.0);
    // The next one is the recipe as written again.
    let (_, after) = kitchen.send("GET", view, Value::Null).await;
    assert_eq!(after["scale"], 1.0);
}

#[tokio::test]
async fn what_the_page_showed_is_what_is_taken() {
    let kitchen = Kitchen::new("kitchen-scale-shown").await;
    kitchen.recipe("omelette", &["3 eggs"]).await;
    let eggs = kitchen.add("eggs-00001", "Eggs", json!(12), "each").await;
    let begin = json!({"requestId": "cook-eggs-1"});
    kitchen
        .send("POST", "/v1/cooking/recipes/omelette/start", begin)
        .await;
    let double = json!({"version": 1, "scale": 2});
    kitchen
        .send("PATCH", "/v1/cooking/cooks/cook-eggs-1", double)
        .await;
    // Another tab was still at the recipe's own amounts, or without a connection.
    let (_, receipt) = kitchen
        .cook("omelette", "cook-eggs-1", json!({"scale": 1}))
        .await;
    assert_eq!(receipt["scale"], 1.0);
    assert_eq!(kitchen.quantity(&eggs).await, 9.0);
    // One that never started a cook takes the scale of the one under way.
    let begin = json!({"requestId": "cook-eggs-2"});
    kitchen
        .send("POST", "/v1/cooking/recipes/omelette/start", begin)
        .await;
    let five_servings = json!({"version": 1, "scale": 1.25});
    kitchen
        .send("PATCH", "/v1/cooking/cooks/cook-eggs-2", five_servings)
        .await;
    kitchen
        .cook("omelette", "said-by-voice", json!({"again": true}))
        .await;
    assert_eq!(kitchen.quantity(&eggs).await, 5.25);
}

#[tokio::test]
async fn leftovers_are_eaten_by_the_serving_and_hold_their_cook() {
    let kitchen = Kitchen::new("kitchen-leftovers").await;
    kitchen.recipe("stew", STEW).await;
    let eggs = kitchen.add("eggs-00001", "Eggs", json!(4), "each").await;
    kitchen.cook("stew", "cook-stew-1", json!({})).await;
    let keep = json!({"requestId": "keep-stew-1", "servings": 3, "location": "fridge"});
    let path = "/v1/cooking/cooks/cook-stew-1";
    let leftovers = format!("{path}/leftovers");
    let (status, box_) = kitchen.send("POST", &leftovers, keep.clone()).await;
    assert_eq!(status, 201, "{box_}");
    assert_eq!(kitchen.send("POST", &leftovers, keep).await.0, 200);
    assert_eq!(
        (&box_["quantity"], &box_["unit"], &box_["cookId"]),
        (&json!(3.0), &json!("serving"), &json!("cook-stew-1"))
    );
    // A stew called "eggs" would be no eggs for a recipe: leftovers aren't ingredients.
    let id = box_["id"].as_str().unwrap();
    let eat = format!("/v1/pantry/{id}/eat");
    let two = json!({"requestId": "eat-stew-01", "servings": 2, "day": "2026-12-20"});
    let (_, eaten) = kitchen.send("POST", &eat, two.clone()).await;
    assert_eq!(
        (&eaten["foodLogged"], &eaten["item"]["quantity"]),
        (&json!(true), &json!(1.0))
    );
    kitchen.send("POST", &eat, two).await;
    let entries = kitchen.db.food_entries("2026-12-20".into()).await.unwrap();
    assert_eq!(entries.len(), 2, "the cook's meal and this one, once");
    assert!(entries.iter().any(|(_, entry)| entry.calories == Some(600)));
    let many = json!({"requestId": "eat-stew-02", "servings": 2});
    assert_eq!(kitchen.send("POST", &eat, many).await.0, 422);

    // It was eaten, so it was cooked.
    let undo = format!("{path}/undo");
    let (status, why) = kitchen.send("POST", &undo, json!({})).await;
    assert_eq!(status, 409);
    assert!(why.as_str().unwrap().contains("leftovers"), "{why}");
    assert_eq!(kitchen.quantity(&eggs).await, 0.0);

    // Taking the meal back frees it, and undoing removes the leftovers.
    let lines = kitchen.history(id).await;
    let meal = "/v1/pantry/meals/eat-stew-01";
    let (_, source) = kitchen.send("GET", meal, Value::Null).await;
    assert_eq!(
        (&source["seq"], &source["itemId"], &source["kept"]),
        (&lines[0]["seq"], &json!(id), &Value::Null)
    );
    let (_, item) = kitchen.undo(&lines[0], "undo-eat-01").await;
    assert_eq!(item["quantity"], 3.0);
    assert_eq!(kitchen.meals().await, 1);
    assert_eq!(kitchen.send("GET", meal, Value::Null).await.0, 404);
    assert_eq!(kitchen.send("POST", &undo, json!({})).await.0, 200);
    assert_eq!(
        (kitchen.meals().await, kitchen.quantity(&eggs).await),
        (0, json!(4.0))
    );
    let names: Vec<Value> = kitchen
        .pantry()
        .await
        .iter()
        .map(|i| i["name"].clone())
        .collect();
    assert_eq!(names, ["Eggs"]);
}

#[tokio::test]
async fn several_lines_are_added_at_once_and_go_where_each_food_was_kept_last() {
    let kitchen = Kitchen::new("lines").await;
    let milk = kitchen.add("milk-first", "Milk", json!(1), "carton").await;
    let version = kitchen.pantry().await[0]["version"].clone();
    let (status, moved) = kitchen
        .send(
            "PATCH",
            &format!("/v1/pantry/{milk}"),
            json!({"version": version, "location": "fridge"}),
        )
        .await;
    assert_eq!(status, 200, "{moved}");
    let lines = json!({"requestId": "lines-0001",
        "lines": ["2 cans black beans", " ", "1 l milk", "Rice", "1/2 lb chicken thighs, boneless"]});
    let (status, added) = kitchen
        .send("POST", "/v1/pantry/lines", lines.clone())
        .await;
    assert_eq!(status, 200, "{added}");
    let read: Vec<Value> = added
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            json!([
                item["name"],
                item["quantity"],
                item["unit"],
                item["location"]
            ])
        })
        .collect();
    assert_eq!(
        read,
        [
            json!(["black beans", 2.0, "can", "pantry"]),
            json!(["milk", 1.0, "l", "fridge"]),
            json!(["Rice", null, "each", "pantry"]),
            json!(["chicken thighs", 0.5, "lb", "pantry"]),
        ]
    );
    // The answer got lost: the same lines again add nothing.
    let (_, again) = kitchen.send("POST", "/v1/pantry/lines", lines).await;
    assert_eq!(again, added);
    assert_eq!(kitchen.pantry().await.len(), 5);
    let (status, _) = kitchen
        .send(
            "POST",
            "/v1/pantry/lines",
            json!({"requestId": "lines-0001", "lines": ["Bread"]}),
        )
        .await;
    assert_eq!(status, 409);
    // One line that can't be right adds none.
    let (status, _) = kitchen
        .send(
            "POST",
            "/v1/pantry/lines",
            json!({"requestId": "lines-0002", "lines": ["Bread", "50000 kg flour"]}),
        )
        .await;
    assert_eq!(status, 422);
    assert_eq!(kitchen.pantry().await.len(), 5);
}

#[tokio::test]
async fn what_one_holds_is_only_said_once_for_a_food() {
    let kitchen = Kitchen::new("kitchen-holds").await;
    let id = kitchen
        .add("beans-0001", "Black beans", json!(1), "can")
        .await;
    let holds = json!({"version": 1, "each": {"amount": 240, "unit": "g"}});
    let path = format!("/v1/pantry/{id}");
    assert_eq!(kitchen.send("PATCH", &path, holds).await.0, 200);
    kitchen
        .add("beans-0002", "black beans", json!(2), "can")
        .await;
    kitchen
        .add("beans-0003", "Black beans", json!(1), "bag")
        .await;
    kitchen
        .add("corn-00001", "Sweet corn", json!(1), "can")
        .await;
    let each: Vec<Value> = kitchen
        .pantry()
        .await
        .iter()
        .map(|item| json!([item["quantity"], item["unit"], item["each"]["amount"]]))
        .collect();
    assert_eq!(each.iter().filter(|e| e[2] == json!(240.0)).count(), 2);
    assert!(each.contains(&json!([2.0, "can", 240.0])), "{each:?}");
}

#[tokio::test]
async fn what_was_added_before_is_offered_as_it_was_added() {
    let kitchen = Kitchen::new("kitchen-past").await;
    let milk = kitchen.add("milk-00001", "Milk", json!(1), "l").await;
    kitchen
        .send(
            "POST",
            &format!("/v1/pantry/{milk}/consume"),
            json!({"requestId": "milk-gone-1"}),
        )
        .await;
    kitchen.add("rice-00001", "Rice", json!(500), "g").await;
    let (_, past) = kitchen.send("GET", "/v1/pantry/past", Value::Null).await;
    let past: Vec<_> = past
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["name"].clone(),
                p["quantity"].clone(),
                p["inKitchen"].clone(),
            )
        })
        .collect();
    assert_eq!(
        past,
        [
            (json!("Rice"), json!(500.0), json!(true)),
            (json!("Milk"), json!(1.0), json!(false)),
        ]
    );
}

#[tokio::test]
async fn groceries_from_money_are_offered_until_put_away() {
    let kitchen = Kitchen::new("kitchen-bought").await;
    let days = |n: i32| {
        today()
            .checked_sub(jiff::ToSpan::days(n))
            .unwrap()
            .to_string()
    };
    let (recent, old) = (days(3), days(40));
    kitchen
        .db
        .write(move |tx, s| {
            for (id, name, on) in [
                ("price-oil", "olive oil", &recent),
                ("price-rice", "rice", &old),
            ] {
                let ingredient = ingredients::ensure(tx, s, name)?.unwrap();
                tx.insert(s.price_observation)
                    .values([crate::storage::InsertPriceObservation::new(
                        id,
                        format!("request-{id}"),
                        "{}",
                        ingredient,
                        on,
                        899,
                        500_000,
                        "ml",
                        Origin::GROCERY,
                    )
                    .with_source_transaction_id(id)])
                    .execute()?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let (_, bought) = kitchen.send("GET", "/v1/pantry/bought", Value::Null).await;
    assert_eq!(bought.as_array().unwrap().len(), 1, "{bought}");
    assert_eq!(
        (&bought[0]["name"], &bought[0]["quantity"]),
        (&json!("Olive oil"), &json!(500.0))
    );
    let request = bought[0]["requestId"].as_str().unwrap();
    kitchen.add(request, "Olive oil", json!(500), "ml").await;
    let (_, bought) = kitchen.send("GET", "/v1/pantry/bought", Value::Null).await;
    assert_eq!(bought, json!([]));
}
