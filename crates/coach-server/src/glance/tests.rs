use serde_json::{Value, json};
use uuid::Uuid;

use crate::health::import::tests::{on_a_big_stack, world};
use crate::places::tests::{CHICAGO, Trip, it_is, on_a_trip};

// 1 March 2027 is a Monday.

async fn glance(trip: &Trip) -> Value {
    trip.get(CHICAGO, "/v1/glance").await
}

async fn plan(trip: &Trip, days: &[&str]) {
    let version = trip.get(CHICAGO, "/v1/fitness/plan").await["version"].clone();
    let plan = json!({
        "version": version, "daysPerWeek": days.len().max(1), "preferredDays": days, "sessionMinutes": 45,
        "locations": [{ "id": "home", "name": "Example Home", "isDefault": true, "equipment": ["dumbbells"] }]
    });
    trip.send(CHICAGO, "PUT", "/v1/fitness/plan", plan).await;
}

async fn lead(trip: &Trip, text: &str, due: &str, time: Option<&str>) {
    let lead = json!({
        "requestId": Uuid::new_v4(), "company": "Example Kites", "role": "Kite tester",
        "nextStep": { "text": text, "dueOn": due, "time": time }
    });
    trip.send(CHICAGO, "POST", "/v1/career", lead).await;
}

#[test]
fn nothing_is_made_up_before_anything_is_known() {
    on_a_trip(async |trip| {
        let glance = glance(&trip).await;
        assert_eq!(
            glance,
            json!({
                "version": 1, "at": "2027-03-01T08:00:00.000-06:00", "day": "2027-03-01",
                "workout": null, "food": null, "ahead": []
            })
        );
    });
}

#[test]
fn the_workout_is_the_open_one_and_else_the_next_with_its_day() {
    on_a_trip(async |trip| {
        plan(&trip, &["mon", "wed"]).await;
        let next = glance(&trip).await["workout"].clone();
        assert_eq!(next["state"], "next");
        assert_eq!(next["day"], "2027-03-01");
        assert_eq!(next["title"], "Full body");
        assert_eq!(next["place"], "Example Home");
        assert_eq!(next["path"], "/train");
        assert!(next["minutes"].as_u64().unwrap() > 10);

        it_is("2027-03-01T17:00", CHICAGO);
        let started = json!({ "requestId": Uuid::new_v4() });
        let started = trip
            .send(CHICAGO, "POST", "/v1/fitness/plan/sessions", started)
            .await;
        let session = format!(
            "/v1/fitness/plan/sessions/{}",
            started["id"].as_str().unwrap()
        );
        let open = |state: &str, since: &str| {
            json!({
                "title": "Full body", "place": "Example Home", "state": state,
                "since": format!("2027-03-01T{since}:00.000-06:00"), "path": "/train/workout"
            })
        };
        it_is("2027-03-01T17:02", CHICAGO);
        assert_eq!(glance(&trip).await["workout"], open("going", "17:00"));
        let set = json!({
            "requestId": Uuid::new_v4(), "reps": 8, "loadLb": 20,
            "exerciseId": started["workout"]["exercises"][0]["exerciseId"],
            "workoutSessionId": started["id"]
        });
        trip.send(CHICAGO, "POST", "/v1/fitness/plan/sets", set)
            .await;
        trip.send(CHICAGO, "POST", &format!("{session}/pause"), Value::Null)
            .await;
        it_is("2027-03-01T17:20", CHICAGO);
        assert_eq!(glance(&trip).await["workout"], open("paused", "17:02"));
        it_is("2027-03-01T21:00", CHICAGO);
        assert_eq!(glance(&trip).await["workout"], open("left", "17:02"));

        trip.send(CHICAGO, "POST", &format!("{session}/finish"), Value::Null)
            .await;
        assert_eq!(glance(&trip).await["workout"]["day"], "2027-03-03");
        // One day a week, and this week's is done.
        plan(&trip, &["mon"]).await;
        assert_eq!(glance(&trip).await["workout"]["day"], "2027-03-08");
        plan(&trip, &[]).await;
        let any_day = glance(&trip).await["workout"].clone();
        assert_eq!(
            (&any_day["state"], &any_day["day"]),
            (&json!("next"), &Value::Null)
        );
    });
}

#[test]
fn what_is_ahead_is_what_is_planned_and_not_over() {
    on_a_trip(async |trip| {
        plan(&trip, &["mon"]).await;
        lead(&trip, "Fly a kite", "2027-03-01", Some("14:30")).await;
        lead(&trip, "Call the studio", "2027-03-01", Some("09:30")).await;
        lead(&trip, "Write to Sam", "2027-03-01", None).await;
        lead(&trip, "Not today", "2027-03-02", None).await;
        let titles = async || -> Vec<(String, Value)> {
            let glance = glance(&trip).await;
            (glance["ahead"].as_array().unwrap().iter())
                .map(|one| (one["title"].as_str().unwrap().to_owned(), one["at"].clone()))
                .collect()
        };
        let seen = |rows: &[(&str, Option<&str>)]| -> Vec<(String, Value)> {
            (rows.iter())
                .map(|(title, at)| (format!("Example Kites: {title}"), json!(at)))
                .collect()
        };
        // The workout is on the schedule as well.
        assert_eq!(
            titles().await,
            seen(&[
                ("Call the studio", Some("09:30")),
                ("Fly a kite", Some("14:30")),
                ("Write to Sam", None),
            ])
        );
        it_is("2027-03-01T10:00", CHICAGO);
        assert_eq!(
            titles().await,
            seen(&[
                ("Fly a kite", Some("14:30")),
                ("Call the studio", Some("09:30")),
                ("Write to Sam", None),
            ])
        );
        let first = glance(&trip).await["ahead"][0].clone();
        assert!(first["path"].as_str().unwrap().starts_with("/career"));
    });
}

#[test]
fn dinner_is_there_by_name_once_it_is_settled_and_until_it_is_cooked() {
    on_a_trip(async |trip| {
        let ahead = async || glance(&trip).await["ahead"].clone();
        assert_eq!(ahead().await, json!([]), "a suggestion isn't a plan");
        let stew = json!({ "kind": "cook", "recipeId": "pollo-guisado" });
        trip.send(CHICAGO, "PUT", "/v1/dinners/2027-03-01", stew)
            .await;
        lead(&trip, "Write to Sam", "2027-03-01", None).await;
        let dinner = json!({
            "title": "Pollo guisado with habichuelas and rice", "kind": "dinner", "at": null,
            "minutes": null, "path": "/food/recipes/pollo-guisado"
        });
        let seen = ahead().await;
        assert_eq!(seen[0]["title"], "Example Kites: Write to Sam");
        assert_eq!(seen[0]["kind"], Value::Null);
        assert_eq!(seen[1], dinner);

        it_is("2027-03-01T20:00", CHICAGO);
        let cook = json!({ "requestId": Uuid::new_v4(), "servingsEaten": 1, "day": "2027-03-01" });
        let path = "/v1/cooking/recipes/pollo-guisado/complete";
        trip.send(CHICAGO, "POST", path, cook).await;
        assert_eq!(ahead().await.as_array().unwrap().len(), 1);
    });
}

#[test]
fn a_widget_key_reads_the_glance_and_nothing_else() {
    on_a_big_stack(|| async {
        let world = world("glance").await;
        let make = async || {
            let (status, made) = world.owner("POST", "/v1/devices/widget", None).await;
            assert_eq!(status, 201, "{made}");
            assert_eq!(made["device"]["platform"], "widget");
            made["token"].as_str().unwrap().to_owned()
        };
        let read = async |key: &str| world.shortcut(key, "GET", "/v1/glance", "").await.0;
        let first = make().await;
        // Nothing used the first one, so the second takes its place.
        let key = make().await;
        assert_eq!(read(&first).await, 401);
        assert_eq!(read(&key).await, 200);
        // One in use stays when another is made.
        let another = make().await;
        assert_eq!((read(&key).await, read(&another).await), (200, 200));

        for (method, path) in [
            ("POST", "/v1/glance"),
            ("DELETE", "/v1/glance"),
            ("GET", "/v1/glance/"),
            ("GET", "/v1/glance/../devices"),
            ("GET", "/v1/devices/self"),
            ("DELETE", "/v1/devices/self"),
            ("GET", "/v1/devices"),
            ("POST", "/v1/devices/widget"),
            ("GET", "/v1/health/import"),
            ("POST", "/v1/health/import"),
            ("GET", "/v1/schedule/day"),
            ("GET", "/v1/body/weight"),
            ("GET", "/v1/fitness/plan"),
            ("GET", "/v1/sync/changes"),
            ("GET", "/v1/nope"),
        ] {
            let (status, said) = world.shortcut(&key, method, path, "").await;
            assert_eq!(status, 403, "{method} {path}: {said}");
            assert!(said.contains("glanceOnly"), "{said}");
        }
        // The other key can't read it, and a pairing code can't make this one.
        let health = world.key().await;
        assert_eq!(read(&health).await, 403);
        assert_eq!(read("wrong").await, 401);
        let (_, code) = world.owner("POST", "/v1/devices/pairing-code", None).await;
        let pair = json!({ "code": code["code"], "name": "x", "platform": "widget" });
        assert_eq!(
            world.owner("POST", "/v1/devices/pair", Some(pair)).await.0,
            422
        );

        let (_, list) = world.owner("GET", "/v1/devices", None).await;
        let widgets: Vec<&Value> = (list["devices"].as_array().unwrap().iter())
            .filter(|device| device["platform"] == "widget")
            .collect();
        assert_eq!(widgets.len(), 2);
        assert!(
            widgets
                .iter()
                .all(|widget| widget["lastUsedAt"].is_string())
        );
        for widget in widgets {
            let path = format!("/v1/devices/{}", widget["id"].as_str().unwrap());
            assert_eq!(world.owner("DELETE", &path, None).await.0, 204);
        }
        assert_eq!(read(&key).await, 401);
    });
}
