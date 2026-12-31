use serde_json::{Value, json};
use uuid::Uuid;

use crate::places::tests::{CHICAGO, LISBON, Trip, it_is, on_a_trip};

// 1 March 2027 is a Monday.

async fn plan(trip: &Trip, days: &[&str]) {
    let version = trip.get(CHICAGO, "/v1/fitness/plan").await["version"].clone();
    let plan = json!({
        "version": version, "daysPerWeek": days.len(), "preferredDays": days,
        "sessionMinutes": 30, "pauseAfterMin": null,
        "locations": [{ "id": "home", "name": "Home", "isDefault": true, "equipment": ["dumbbells"] }]
    });
    trip.send(CHICAGO, "PUT", "/v1/fitness/plan", plan).await;
}

/// The workouts of the week from `start`: the day, what it shows, and its state.
async fn week(trip: &Trip, zone: &str, start: &str) -> Vec<(String, String, String)> {
    let week = trip
        .get(zone, &format!("/v1/schedule/week?start={start}"))
        .await;
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    (week["days"].as_array().unwrap().iter())
        .flat_map(|day| {
            let blocks = day["blocks"].as_array().unwrap().iter();
            blocks
                .filter(|block| block["area"] == "fitness")
                .map(|block| {
                    (
                        text(&day["date"])[5..].to_owned(),
                        text(&block["start"]),
                        text(&block["state"]),
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

fn shown(rows: &[(&str, &str, &str)]) -> Vec<(String, String, String)> {
    rows.iter()
        .map(|(day, start, state)| (day.to_string(), start.to_string(), state.to_string()))
        .collect()
}

async fn start(trip: &Trip, zone: &str, more: Value) -> String {
    let mut body = json!({ "requestId": Uuid::new_v4() });
    body.as_object_mut()
        .unwrap()
        .extend(more.as_object().cloned().unwrap_or_default());
    let session = trip
        .send(zone, "POST", "/v1/fitness/plan/sessions", body)
        .await;
    format!(
        "/v1/fitness/plan/sessions/{}",
        session["id"].as_str().unwrap()
    )
}

async fn log_set(trip: &Trip, zone: &str, path: &str) {
    let session = trip.get(zone, path).await;
    let exercise = &session["workout"]["exercises"][0]["exerciseId"];
    let set = json!({
        "requestId": Uuid::new_v4(), "exerciseId": exercise, "reps": 8, "loadLb": 20,
        "workoutSessionId": path.rsplit('/').next().unwrap()
    });
    trip.send(zone, "POST", "/v1/fitness/plan/sets", set).await;
}

async fn train(trip: &Trip, from: &str, to: &str, zone: &str) {
    it_is(from, zone);
    let path = start(trip, zone, Value::Null).await;
    it_is(to, zone);
    log_set(trip, zone, &path).await;
    trip.send(zone, "POST", &format!("{path}/finish"), Value::Null)
        .await;
}

#[test]
fn a_planned_day_that_is_over_says_not_logged_and_changing_the_plan_keeps_it() {
    on_a_trip(async |trip| {
        // The plan begins on Wednesday: Monday wasn't planned.
        it_is("2027-03-03T09:00", CHICAGO);
        plan(&trip, &["mon", "wed", "fri"]).await;
        assert_eq!(
            week(&trip, CHICAGO, "2027-03-01").await,
            shown(&[("03-03", "All day", "due"), ("03-05", "All day", "later")])
        );
        it_is("2027-03-03T23:59", CHICAGO);
        assert_eq!(week(&trip, CHICAGO, "2027-03-01").await[0].2, "due");
        it_is("2027-03-04T00:00", CHICAGO);
        let not_logged = ("03-03", "Not logged", "unlogged");
        assert_eq!(
            week(&trip, CHICAGO, "2027-03-01").await,
            shown(&[not_logged, ("03-05", "All day", "later")])
        );
        // Tuesdays from now on. Wednesday stays what it was, Friday isn't planned any more.
        plan(&trip, &["tue"]).await;
        assert_eq!(
            week(&trip, CHICAGO, "2027-03-01").await,
            shown(&[not_logged])
        );
        it_is("2027-03-11T09:00", CHICAGO);
        assert_eq!(
            week(&trip, CHICAGO, "2027-03-01").await,
            shown(&[not_logged])
        );
        assert_eq!(
            week(&trip, CHICAGO, "2027-03-08").await,
            shown(&[("03-09", "Not logged", "unlogged")])
        );
        assert!(week(&trip, CHICAGO, "2027-02-22").await.is_empty());
    });
}

#[test]
fn a_day_is_over_when_it_is_over_for_the_owner() {
    on_a_trip(async |trip| {
        plan(&trip, &["mon"]).await;
        // Tuesday in Lisbon, still Monday at home.
        it_is("2027-03-02T01:00", LISBON);
        assert_eq!(week(&trip, LISBON, "2027-03-01").await[0].2, "unlogged");
        assert_eq!(week(&trip, CHICAGO, "2027-03-01").await[0].2, "due");
    });
}

#[test]
fn a_workout_that_was_done_is_shown_once_with_its_time() {
    on_a_trip(async |trip| {
        plan(&trip, &["mon", "wed", "fri"]).await;
        train(&trip, "2027-03-01T18:10", "2027-03-01T18:50", CHICAGO).await;
        let monday = ("03-01", "18:10", "past");
        // Wednesday's was done on Thursday; Friday's nowhere.
        train(&trip, "2027-03-04T07:00", "2027-03-04T07:40", CHICAGO).await;
        it_is("2027-03-06T09:00", LISBON);
        for zone in [CHICAGO, LISBON] {
            assert_eq!(
                week(&trip, zone, "2027-03-01").await,
                shown(&[monday, ("03-05", "Not logged", "unlogged")]),
                "{zone}"
            );
        }
        let day = trip.get(LISBON, "/v1/schedule/day?day=2027-03-01").await;
        let blocks = day["blocks"].as_array().unwrap().iter();
        let done: Vec<_> = blocks.filter(|block| block["area"] == "fitness").collect();
        assert_eq!(done.len(), 1);
        assert_eq!(
            (&done[0]["done"], &done[0]["minutes"]),
            (&json!(true), &json!(40))
        );
        assert_eq!(done[0]["reason"], "Finished · 1 set");
    });
}

#[test]
fn apple_healths_strength_workouts_count_and_its_walks_do_not() {
    on_a_trip(async |trip| {
        plan(&trip, &["mon", "wed", "fri"]).await;
        let home = |time: &str| format!("{time} {CHICAGO}");
        trip.measured(
            "Traditional Strength Training",
            &home("2027-03-01T17:00"),
            &home("2027-03-01T17:45"),
        )
        .await;
        trip.measured(
            "Outdoor Walk",
            &home("2027-03-03T12:00"),
            &home("2027-03-03T12:30"),
        )
        .await;
        // The watch's copy of Friday's workout, which was logged in Train too.
        train(&trip, "2027-03-05T18:00", "2027-03-05T18:40", CHICAGO).await;
        trip.measured(
            "Functional Strength Training",
            &home("2027-03-05T17:58"),
            &home("2027-03-05T18:41"),
        )
        .await;
        it_is("2027-03-07T09:00", CHICAGO);
        assert_eq!(
            week(&trip, CHICAGO, "2027-03-01").await,
            shown(&[
                ("03-01", "17:00", "past"),
                ("03-03", "Not logged", "unlogged"),
                ("03-05", "18:00", "past")
            ])
        );
    });
}

#[test]
fn one_tap_logs_it_for_that_day_or_says_it_did_not_happen() {
    on_a_trip(async |trip| {
        plan(&trip, &["mon", "wed"]).await;
        it_is("2027-03-04T10:00", CHICAGO);
        // It didn't happen, and back again.
        let skipped = "/v1/fitness/plan/skipped/2027-03-01";
        for _ in 0..2 {
            trip.send(CHICAGO, "PUT", skipped, Value::Null).await;
        }
        let wednesday = ("03-03", "Not logged", "unlogged");
        assert_eq!(
            week(&trip, CHICAGO, "2027-03-01").await,
            shown(&[wednesday])
        );
        trip.send(CHICAGO, "DELETE", skipped, Value::Null).await;
        assert_eq!(week(&trip, CHICAGO, "2027-03-01").await.len(), 2);
        for (day, status) in [("2027-03-04", 422), ("2027-03-08", 422), ("monday", 422)] {
            let path = format!("/v1/fitness/plan/skipped/{day}");
            let (answered, _) = trip.call("PUT", &path, &[], Value::Null).await;
            assert_eq!(answered, status, "{day}");
        }

        // Logged for Monday, on Thursday.
        let path = start(&trip, CHICAGO, json!({ "day": "2027-03-01" })).await;
        log_set(&trip, CHICAGO, &path).await;
        let finished = trip
            .send(CHICAGO, "POST", &format!("{path}/finish"), Value::Null)
            .await;
        assert_eq!(&finished["startedAt"].as_str().unwrap()[..10], "2027-03-01");
        assert_eq!(finished["loggedAt"], "2027-03-04T16:00:00.000Z");
        // Its time isn't known, so none is shown.
        assert_eq!(
            week(&trip, CHICAGO, "2027-03-01").await,
            shown(&[("03-01", "Done", "past"), wednesday])
        );
        let summary = trip
            .get(CHICAGO, "/v1/fitness/summary?date=2027-03-01")
            .await;
        assert_eq!(summary["setsLogged"], 1);
        let today = trip.get(CHICAGO, "/v1/fitness/summary").await;
        assert_eq!(today["setsLogged"], 0);

        let (status, _) = trip
            .call(
                "POST",
                "/v1/fitness/plan/sessions",
                &[],
                json!({ "requestId": Uuid::new_v4(), "day": "2027-03-04" }),
            )
            .await;
        assert_eq!(status, 422, "today is started, not logged later");
    });
}
