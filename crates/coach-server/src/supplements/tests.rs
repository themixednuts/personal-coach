use serde_json::{Value, json};

use super::*;
use crate::clock::held;
use crate::pantry::tests::Kitchen;

const ZONE: &str = "America/Chicago";

async fn kitchen(name: &str) -> Kitchen {
    let mut kitchen = Kitchen::new(name).await;
    let db = &kitchen.db;
    kitchen.app = std::mem::take(&mut kitchen.app)
        .nest("/v1/supplements", routes(db.clone()))
        .nest("/v1/nutrition", crate::nutrition::routes(db.clone()))
        .nest("/v1/body", crate::body::routes(db.clone()))
        .nest("/v1/usual-sleep", crate::awake::routes(db.clone()));
    kitchen
}

async fn ok(kitchen: &Kitchen, method: &str, path: &str, body: Value) -> Value {
    let (status, answer) = kitchen.send(method, path, body).await;
    assert!((200..300).contains(&status), "{path}: {status} {answer}");
    answer
}

async fn add(kitchen: &Kitchen, request_id: &str, supplement: Value) -> String {
    let name = supplement["name"].clone();
    let body = json!({ "requestId": request_id, "supplement": supplement });
    let view = ok(kitchen, "POST", "/v1/supplements", body).await;
    let mut items = view["items"].as_array().unwrap().iter();
    items.find(|item| item["name"] == name).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn creatine() -> Value {
    json!({
        "name": "Creatine", "kind": "supplement", "often": "daily",
        "parts": [{ "name": "Creatine", "amount": 5, "unit": "g" }]
    })
}

fn shake(tub: Option<&str>) -> Value {
    json!({
        "name": "Sample shake", "kind": "shake", "often": "trainingDays",
        "parts": [
            {
                "name": "Pretend whey", "amount": 30, "unit": "g", "source": "packageLabel", "tub": tub,
                "values": { "calories": 120, "proteinG": 24, "carbsG": 3, "fatG": 1.5 }
            },
            {
                "name": "Milk", "amount": 250, "unit": "ml", "source": "packageLabel",
                "values": { "calories": 120, "proteinG": 8.5, "carbsG": 12, "fatG": 4 }
            }
        ]
    })
}

async fn take(kitchen: &Kitchen, id: &str, body: Value) -> Value {
    ok(
        kitchen,
        "POST",
        &format!("/v1/supplements/{id}/taken"),
        body,
    )
    .await
}

async fn item(kitchen: &Kitchen, id: &str) -> Value {
    let view = ok(kitchen, "GET", "/v1/supplements", Value::Null).await;
    let items = view["items"].as_array().unwrap();
    items.iter().find(|item| item["id"] == id).unwrap().clone()
}

async fn diary(kitchen: &Kitchen, day: &str) -> Value {
    let path = format!("/v1/nutrition/diary/{day}");
    ok(kitchen, "GET", &path, Value::Null).await
}

#[tokio::test]
async fn a_shake_counts_once_in_the_diary_and_can_be_taken_back_from_either_side() {
    let _held = held::at("2031-03-12T18:30", ZONE);
    let kitchen = kitchen("supplement-shake").await;
    let tub = kitchen
        .add("whey-0001", "Pretend whey", json!(900), "g")
        .await;
    let id = add(&kitchen, "shake-0001", shake(Some(&tub))).await;
    let before = item(&kitchen, &id).await;
    assert_eq!(before["values"]["proteinG"], 32.5);
    assert_eq!(before["amount"], "30 g Pretend whey, 250 ml Milk");
    assert_eq!(before["tubs"][0]["left"], 30);

    let tap = json!({ "requestId": "tap-000001", "seen": 0 });
    let logged = take(&kitchen, &id, tap.clone()).await;
    assert_eq!(logged["at"], "2031-03-12T18:30:00.000-05:00");
    assert_eq!(logged["inDiary"], true);
    assert_eq!(take(&kitchen, &id, tap).await, logged, "a retry");
    let other = json!({ "requestId": "tap-000002", "seen": 0 });
    let other = take(&kitchen, &id, other).await;
    assert_eq!(
        (&other["already"], &other["id"]),
        (&json!(true), &json!("tap-000001")),
        "tapped on a page that didn't know"
    );
    let entries = diary(&kitchen, "2031-03-12").await["entries"].clone();
    assert_eq!(entries.as_array().unwrap().len(), 1);
    assert_eq!(
        (&entries[0]["calories"], &entries[0]["proteinG"]),
        (&json!(240), &json!(33))
    );
    assert_eq!(item(&kitchen, &id).await["tubs"][0]["left"], 29);

    // Removed in the diary: it wasn't drunk, and the powder is back. And the other way.
    let entry = "/v1/nutrition/diary/2031-03-12/shake:tap-000001";
    let removed = ok(&kitchen, "DELETE", entry, Value::Null).await;
    let after = item(&kitchen, &id).await;
    assert_eq!(
        (&after["taken"], &after["tubs"][0]["left"]),
        (&json!([]), &json!(30))
    );
    ok(&kitchen, "PUT", entry, removed).await;
    let after = item(&kitchen, &id).await;
    assert_eq!(after["taken"][0]["at"], logged["at"]);
    assert_eq!(after["tubs"][0]["left"], 29);

    let undo = "/v1/supplements/taken/tap-000001";
    for _ in 0..2 {
        ok(&kitchen, "DELETE", undo, Value::Null).await;
    }
    assert_eq!(diary(&kitchen, "2031-03-12").await["entries"], json!([]));
    assert_eq!(item(&kitchen, &id).await["tubs"][0]["left"], 30);

    // Another amount, and one more on purpose.
    let half = json!({ "requestId": "tap-000003", "servings": 0.5 });
    assert_eq!(take(&kitchen, &id, half).await["amount"], "0.5 servings");
    let more = json!({ "requestId": "tap-000004", "seen": 1 });
    assert_eq!(take(&kitchen, &id, more).await["already"], false);
    let entries = diary(&kitchen, "2031-03-12").await["entries"].clone();
    let protein: Vec<_> = (entries.as_array().unwrap().iter())
        .map(|entry| entry["proteinG"].as_u64().unwrap())
        .collect();
    assert_eq!(protein, [33, 16]);
    let (status, _) = kitchen
        .send(
            "POST",
            &format!("/v1/supplements/{id}/taken"),
            json!({ "requestId": "tap-000003" }),
        )
        .await;
    assert_eq!(status, 409, "the same tap with another amount");
}

#[tokio::test]
async fn a_supplement_leaves_the_diary_alone_and_a_day_ends_with_sleep() {
    let kitchen = kitchen("supplement-night").await;
    let at_noon = held::at("2031-03-12T12:40", ZONE);
    let hours = json!({ "asleep": "03:30", "awake": "11:30" });
    ok(&kitchen, "PUT", "/v1/usual-sleep", hours).await;
    let id = add(&kitchen, "creatine-1", creatine()).await;
    assert_eq!(item(&kitchen, &id).await["due"], true);
    drop(at_noon);

    let night = held::at("2031-03-13T01:20", ZONE);
    assert_eq!(item(&kitchen, &id).await["due"], true, "still the 12th");
    let logged = take(&kitchen, &id, json!({ "requestId": "tap-000001" })).await;
    assert_eq!(logged["amount"], "5 g");
    assert_eq!(logged["inDiary"], false);
    let after = item(&kitchen, &id).await;
    assert_eq!(after["due"], false);
    assert_eq!(after["taken"][0]["afterMidnight"], true);
    assert_eq!(diary(&kitchen, "2031-03-13").await["entries"], json!([]));
    drop(night);

    let _next = held::at("2031-03-13T12:10", ZONE);
    let next = item(&kitchen, &id).await;
    assert_eq!(
        (&next["due"], &next["taken"]),
        (&json!(true), &json!([])),
        "a new day"
    );
}

#[tokio::test]
async fn an_empty_tub_goes_on_with_the_next_one_and_low_says_so_once() {
    let _held = held::at("2031-03-12T18:30", ZONE);
    let kitchen = kitchen("supplement-tub").await;
    let first = kitchen.add("creatine-a", "Creatine", json!(8), "g").await;
    let mut one = creatine();
    one["parts"][0]["tub"] = json!(first);
    let id = add(&kitchen, "creatine-1", one).await;
    let tub = item(&kitchen, &id).await["tubs"][0].clone();
    assert_eq!(
        (&tub["left"], &tub["low"], &tub["onList"]),
        (&json!(1), &json!(true), &json!(false))
    );
    let line = json!({ "requestId": "buy-000001", "name": tub["name"], "reason": "ranOut" });
    ok(&kitchen, "POST", "/v1/shopping", line).await;
    assert_eq!(item(&kitchen, &id).await["tubs"][0]["onList"], true);

    // The last of it is less than a serving. It was taken all the same.
    for n in 1..=2 {
        let tap = json!({ "requestId": format!("tap-00000{n}") });
        take(&kitchen, &id, tap).await;
    }
    let tub = item(&kitchen, &id).await["tubs"][0].clone();
    assert_eq!((&tub["left"], &tub["itemId"]), (&json!(0), &json!(first)));
    let second = kitchen.add("creatine-b", "Creatine", json!(500), "g").await;
    let tub = item(&kitchen, &id).await["tubs"][0].clone();
    assert_eq!(
        (&tub["left"], &tub["itemId"]),
        (&json!(100), &json!(second))
    );
    take(&kitchen, &id, json!({ "requestId": "tap-000003" })).await;
    let view = item(&kitchen, &id).await;
    assert_eq!(view["tubs"][0]["left"], 99);
}

#[tokio::test]
async fn new_creatine_is_water_where_weight_is_read() {
    let _held = held::at("2031-03-12T18:30", ZONE);
    let kitchen = kitchen("supplement-water").await;
    let id = add(&kitchen, "creatine-1", creatine()).await;
    let water = async |path: &str| ok(&kitchen, "GET", path, Value::Null).await["water"].clone();
    let paths = ["/v1/supplements", "/v1/body/weight", "/v1/nutrition/intake"];
    assert_eq!(water(paths[0]).await, Value::Null, "never taken yet");

    take(&kitchen, &id, json!({ "requestId": "tap-000001" })).await;
    let weight = json!({ "requestId": "weight-001", "weightLb": 171.5 });
    ok(&kitchen, "POST", "/v1/body/weight", weight).await;
    let guess = json!({ "from": "2031-03-12", "until": "2031-04-09", "sure": false });
    for path in paths {
        assert_eq!(water(path).await, guess, "{path}");
    }

    let change = async |version: u32, started: Value| {
        let mut one = creatine();
        one["started"] = started;
        let body = json!({ "version": version, "supplement": one });
        kitchen
            .send("PUT", &format!("/v1/supplements/{id}"), body)
            .await
    };
    let on = json!({ "when": "on", "day": "2031-03-01" });
    assert_eq!(change(1, on.clone()).await.0, 200);
    assert_eq!(water(paths[1]).await["from"], "2031-03-01");
    assert_eq!(change(2, json!({ "when": "before" })).await.0, 200);
    for path in paths {
        assert_eq!(water(path).await, Value::Null, "{path}");
    }
    assert_eq!(change(1, on).await.0, 409, "from an old page");
    let ahead = json!({ "when": "on", "day": "2031-03-20" });
    assert_eq!(change(3, ahead).await.0, 422);
}

#[tokio::test]
async fn one_that_was_removed_keeps_what_was_taken() {
    let _held = held::at("2031-03-12T18:30", ZONE);
    let kitchen = kitchen("supplement-removed").await;
    let id = add(&kitchen, "shake-0001", shake(None)).await;
    take(&kitchen, &id, json!({ "requestId": "tap-000001" })).await;
    let path = format!("/v1/supplements/{id}");
    let view = ok(&kitchen, "DELETE", &path, Value::Null).await;
    assert_eq!(view["items"], json!([]));
    let entries = diary(&kitchen, "2031-03-12").await["entries"].clone();
    assert_eq!(entries.as_array().unwrap().len(), 1, "it was drunk");
    let tap = json!({ "requestId": "tap-000002" });
    let (status, _) = kitchen.send("POST", &format!("{path}/taken"), tap).await;
    assert_eq!(status, 404);
    ok(&kitchen, "POST", &format!("{path}/restore"), Value::Null).await;
    assert_eq!(item(&kitchen, &id).await["taken"][0]["id"], "tap-000001");
}

#[tokio::test]
async fn what_the_owner_takes_is_understood_when_said() {
    let _held = held::at("2031-03-12T18:30", ZONE);
    let mut kitchen = kitchen("supplement-said").await;
    let db = kitchen.db.clone();
    let money = crate::money::Money::offline(db.clone());
    let schedule = std::sync::Arc::new(crate::schedule::sources(
        db.clone(),
        money,
        crate::plan::test_library(),
    ));
    let coach = crate::coach::Coach::new(db, Vec::new(), schedule);
    kitchen.app = std::mem::take(&mut kitchen.app).nest("/v1/coach", crate::coach::routes(coach));
    let shake = add(&kitchen, "shake-0001", shake(None)).await;
    let powder = add(&kitchen, "creatine-1", creatine()).await;
    let said = async |text: &str| {
        let body = json!({ "text": text });
        let read = ok(&kitchen, "POST", "/v1/coach/parse", body).await;
        read["proposals"][0].clone()
    };
    for (text, id) in [("had my shake", &shake), ("took creatine", &powder)] {
        let proposal = said(text).await;
        assert_eq!(proposal["tool"], "log_supplement", "{text}");
        assert_eq!(proposal["input"]["id"], json!(id), "{text}");
        assert_eq!(proposal["assumptions"], json!([]), "{text}");
    }
    take(&kitchen, &powder, json!({ "requestId": "tap-000001" })).await;
    assert_eq!(
        said("took creatine").await["assumptions"],
        json!(["You logged it at 18:30 already. This is another one."])
    );
}

#[tokio::test]
async fn dinners_know_what_a_routine_shake_brings() {
    let _held = held::at("2031-03-12T18:30", ZONE);
    let kitchen = kitchen("supplement-dinners").await;
    let brings = async || {
        let read = kitchen.db.read(|tx, s| {
            let today = jiff::civil::date(2031, 3, 12);
            Ok(crate::recipes::suggest::load(tx, s, today)?.shakes_g(today))
        });
        read.await.unwrap()
    };
    let mut daily = shake(None);
    daily["often"] = json!("daily");
    add(&kitchen, "creatine-1", creatine()).await;
    assert_eq!(brings().await, 0);
    let id = add(&kitchen, "shake-0001", daily.clone()).await;
    assert_eq!(brings().await, 33, "24 g and 8.5 g");
    daily["often"] = json!("whenever");
    let body = json!({ "version": 1, "supplement": daily });
    ok(&kitchen, "PUT", &format!("/v1/supplements/{id}"), body).await;
    assert_eq!(brings().await, 0);
}
