use serde_json::{Value, json};
use uuid::Uuid;

use crate::places::tests::{CHICAGO, LISBON, Trip, it_is, on_a_trip};

// 1 March 2027 is a Monday. The clocks in Chicago go forward on the 14th.

/// A week of nights before Monday, and Monday's own: asleep at 3:00, up at 11:00.
async fn sleeps_from_three_to_eleven(trip: &Trip) {
    for day in 22..=28 {
        let day = format!("2027-02-{day}");
        trip.slept(&format!("{day}T03:00"), &format!("{day}T11:00"), CHICAGO)
            .await;
    }
    trip.slept("2027-03-01T03:00", "2027-03-01T11:00", CHICAGO)
        .await;
}

async fn says(trip: &Trip, asleep: &str, awake: &str) {
    let hours = json!({ "asleep": asleep, "awake": awake });
    trip.send(CHICAGO, "PUT", "/v1/usual-sleep", hours).await;
}

async fn target(trip: &Trip, calories: &str) {
    let goal = json!({
        "version": 0, "loseFat": null, "weightLb": "", "weightBy": "", "heightIn": "",
        "exercise": "", "calories": calories, "proteinG": "", "fatG": "",
        "cuisinePreferences": [], "avoidFoods": []
    });
    trip.send(CHICAGO, "PUT", "/v1/goals", goal).await;
}

async fn diary(trip: &Trip, zone: &str, day: &str) -> Value {
    trip.get(zone, &format!("/v1/nutrition/diary/{day}")).await
}

fn kcal(nutrients: &Value) -> (&Value, &Value) {
    (&nutrients[0]["known"], &nutrients[0]["remaining"])
}

#[test]
fn a_snack_at_one_is_in_the_new_day_and_in_the_evening_it_belongs_to() {
    on_a_trip(async |trip| {
        target(&trip, "2000").await;
        sleeps_from_three_to_eleven(&trip).await;
        it_is("2027-03-01T20:00", CHICAGO);
        trip.eat(CHICAGO, "2027-03-01", "Dinner").await;
        // Nothing after midnight yet: the day is all there is to say.
        assert_eq!(
            diary(&trip, CHICAGO, "2027-03-01").await["whileUp"],
            Value::Null
        );

        it_is("2027-03-02T00:50", CHICAGO);
        trip.eat(CHICAGO, "2027-03-02", "Snack").await;
        it_is("2027-03-02T01:30", CHICAGO);
        let tuesday = diary(&trip, CHICAGO, "2027-03-02").await;
        let snack = &tuesday["entries"][0];
        assert_eq!(snack["at"], "2027-03-02T00:50:00.000-06:00");
        assert_eq!(snack["afterMidnight"], true);
        // The calendar day has the snack only. The target is for everything since 11:00.
        assert_eq!(kcal(&tuesday["nutrients"]).0, 400);
        let up = &tuesday["whileUp"];
        assert_eq!(
            (&up["day"], &up["wokeAt"]),
            (
                &json!("2027-03-01"),
                &json!("2027-03-01T11:00:00.000-06:00")
            )
        );
        assert_eq!(kcal(&up["nutrients"]), (&json!(800), &json!(1200)));
        assert_eq!(up["afterMidnight"]["foods"], 1);
        assert_eq!(up["afterMidnight"]["calories"]["known"], 400);
        // A dish for now is held against the same evening. Dinners are planned by the calendar.
        let dishes = trip.get(CHICAGO, "/v1/recipes/suggest").await;
        assert_eq!(dishes["remaining"]["kcal"], 1200);
        let week = trip.get(CHICAGO, "/v1/dinners").await;
        assert_eq!(week["days"][0]["day"], "2027-03-02");
        // Lunch comes after sleep, so what is left tonight isn't for it.
        let lunch = async || {
            let today = trip.get(CHICAGO, "/v1/schedule/day").await;
            let blocks = today["blocks"].as_array().unwrap().iter();
            let meals = blocks.filter(|block| block["start"] == "12:30");
            meals.map(|meal| meal["reason"].clone()).collect::<Vec<_>>()
        };
        assert_eq!(lunch().await, [Value::Null]);

        // After sleeping, Tuesday starts with nothing eaten and Monday keeps its snack.
        trip.slept("2027-03-02T03:00", "2027-03-02T11:00", CHICAGO)
            .await;
        it_is("2027-03-02T12:00", CHICAGO);
        let tuesday = diary(&trip, CHICAGO, "2027-03-02").await;
        assert_eq!(kcal(&tuesday["nutrients"]).0, 400);
        assert_eq!(tuesday["whileUp"]["day"], "2027-03-02");
        assert_eq!(
            kcal(&tuesday["whileUp"]["nutrients"]),
            (&json!(0), &json!(2000))
        );
        let monday = diary(&trip, CHICAGO, "2027-03-01").await;
        assert_eq!(kcal(&monday["nutrients"]).0, 400);
        assert_eq!(kcal(&monday["whileUp"]["nutrients"]).0, 800);

        // The first meal is breakfast, with the whole target ahead.
        let dishes = trip.get(CHICAGO, "/v1/recipes/suggest").await;
        assert_eq!(dishes["meal"], "breakfast");
        assert_eq!(dishes["remaining"]["kcal"], 2000);
    });
}

#[test]
fn someone_who_sleeps_at_eleven_sees_nothing_of_it() {
    on_a_trip(async |trip| {
        says(&trip, "23:00", "07:00").await;
        for (time, name) in [("07:20", "Porridge"), ("22:40", "Tea and toast")] {
            it_is(&format!("2027-03-01T{time}"), CHICAGO);
            trip.eat(CHICAGO, "2027-03-01", name).await;
        }
        it_is("2027-03-02T06:50", CHICAGO);
        trip.eat(CHICAGO, "2027-03-02", "Eggs").await;
        for day in ["2027-03-01", "2027-03-02"] {
            let diary = diary(&trip, CHICAGO, day).await;
            assert_eq!(diary["whileUp"], Value::Null, "{day}");
            let entries = diary["entries"].as_array().unwrap();
            assert!(entries.iter().all(|entry| entry["afterMidnight"] == false));
        }
        let day = trip.get(CHICAGO, "/v1/schedule/day").await;
        assert_eq!(
            (&day["evening"], &day["beforeBed"]),
            (&Value::Null, &json!([]))
        );
    });
}

#[test]
fn without_any_sleep_nothing_is_claimed_until_it_arrives() {
    on_a_trip(async |trip| {
        it_is("2027-03-02T00:50", CHICAGO);
        trip.eat(CHICAGO, "2027-03-02", "Snack").await;
        it_is("2027-03-02T14:00", CHICAGO);
        let before = diary(&trip, CHICAGO, "2027-03-02").await;
        assert_eq!(before["whileUp"], Value::Null);
        assert_eq!(before["entries"][0]["afterMidnight"], false);
        // The watch sends two nights a day later. What was logged stays as it was.
        trip.slept("2027-03-01T03:00", "2027-03-01T11:00", CHICAGO)
            .await;
        trip.slept("2027-03-02T03:00", "2027-03-02T11:00", CHICAGO)
            .await;
        let after = diary(&trip, CHICAGO, "2027-03-02").await;
        assert_eq!(after["entries"][0]["afterMidnight"], true);
        assert_eq!(after["entries"][0]["at"], before["entries"][0]["at"]);
        assert_eq!(kcal(&after["whileUp"]["nutrients"]).0, 0);
    });
}

async fn plan(trip: &Trip, days: &[&str]) {
    let plan = json!({
        "version": 0, "daysPerWeek": days.len(), "preferredDays": days, "sessionMinutes": 30,
        "locations": [{ "id": "home", "name": "Home", "isDefault": true, "equipment": ["dumbbells"] }]
    });
    trip.send(CHICAGO, "PUT", "/v1/fitness/plan", plan).await;
}

/// The workouts on the schedule: day, time or word, and state.
async fn workouts(trip: &Trip) -> Vec<String> {
    let week = trip
        .get(CHICAGO, "/v1/schedule/week?start=2027-03-01")
        .await;
    let days = week["days"].as_array().unwrap().iter();
    days.flat_map(|day| {
        let blocks = day["blocks"].as_array().unwrap().iter();
        let fitness = blocks.filter(|block| block["area"] == "fitness");
        fitness.map(|block| {
            let text = |value: &Value| value.as_str().unwrap().to_owned();
            let date = text(&day["date"]);
            format!(
                "{} {} {}",
                &date[8..],
                text(&block["start"]),
                text(&block["state"])
            )
        })
    })
    .collect()
}

#[test]
fn a_workout_after_midnight_is_mondays_and_leaves_tuesdays_open() {
    on_a_trip(async |trip| {
        plan(&trip, &["mon", "tue"]).await;
        says(&trip, "03:00", "11:00").await;
        // Still Monday evening: its workout is open, and Today still has it.
        it_is("2027-03-02T00:10", CHICAGO);
        assert_eq!(workouts(&trip).await, ["01 All day due", "02 All day due"]);
        let today = trip.get(CHICAGO, "/v1/schedule/day").await;
        assert_eq!(today["evening"]["day"], "2027-03-01");
        let open = today["evening"]["blocks"].as_array().unwrap();
        assert_eq!(
            (&open[0]["id"], &open[0]["start"]),
            (&json!("fitness:2027-03-01:workout"), &json!("Monday"))
        );
        let happened = trip.get(CHICAGO, "/v1/schedule/expected").await;
        let items = happened["items"].as_array().unwrap();
        assert!(
            items
                .iter()
                .any(|item| item["blockId"] == "fitness:2027-03-01:workout")
        );

        it_is("2027-03-02T00:40", CHICAGO);
        let id = Uuid::new_v4();
        let session = trip
            .send(
                CHICAGO,
                "POST",
                "/v1/fitness/plan/sessions",
                json!({ "requestId": id }),
            )
            .await;
        let path = format!(
            "/v1/fitness/plan/sessions/{}",
            session["id"].as_str().unwrap()
        );
        it_is("2027-03-02T01:10", CHICAGO);
        trip.send(CHICAGO, "POST", &format!("{path}/finish"), Value::Null)
            .await;
        for now in ["2027-03-02T01:20", "2027-03-02T15:00"] {
            it_is(now, CHICAGO);
            assert_eq!(
                workouts(&trip).await,
                ["02 All day due", "02 00:40 past"],
                "{now}"
            );
        }
        let summary = trip
            .get(CHICAGO, "/v1/fitness/summary?date=2027-03-02")
            .await;
        assert_eq!(summary["finishedSessions"][0]["ofEveningBefore"], true);
        // On Wednesday, Monday's was done and Tuesday's wasn't.
        it_is("2027-03-03T12:00", CHICAGO);
        assert_eq!(
            workouts(&trip).await,
            ["02 Not logged unlogged", "02 00:40 past"]
        );
    });
}

#[test]
fn a_workout_left_after_midnight_is_still_mondays_when_it_is_finished_the_next_day() {
    on_a_trip(async |trip| {
        plan(&trip, &["mon", "tue"]).await;
        says(&trip, "03:00", "11:00").await;
        it_is("2027-03-02T00:40", CHICAGO);
        let sessions = "/v1/fitness/plan/sessions";
        let start = json!({ "requestId": Uuid::new_v4() });
        let session = trip.send(CHICAGO, "POST", sessions, start).await;
        let path = format!("{sessions}/{}", session["id"].as_str().unwrap());
        it_is("2027-03-02T00:45", CHICAGO);
        let set = json!({ "sets": [{
            "requestId": Uuid::new_v4(), "reps": "10", "loadLb": "0", "rpe": "",
            "exerciseId": session["workout"]["exercises"][0]["exerciseId"]
        }] });
        trip.send(CHICAGO, "POST", &format!("{path}/sets"), set)
            .await;

        // After sleeping it is still open. It ended with its last set, not now.
        it_is("2027-03-02T15:00", CHICAGO);
        let left = trip.get(CHICAGO, &path).await;
        assert_eq!(left["live"]["pause"]["left"], true);
        let finish = format!("{path}/finish");
        let finished = trip.send(CHICAGO, "POST", &finish, Value::Null).await;
        assert_eq!(finished["finishedAt"], "2027-03-02T00:45:00.000-06:00");
        assert_eq!(workouts(&trip).await, ["02 All day due", "02 00:40 past"]);
        let summary = trip
            .get(CHICAGO, "/v1/fitness/summary?date=2027-03-02")
            .await;
        let done = &summary["finishedSessions"][0];
        assert_eq!(done["ofEveningBefore"], true);
        assert_eq!(done["pausedSec"], 0);
    });
}

#[test]
fn a_second_workout_of_the_evening_is_the_new_days() {
    on_a_trip(async |trip| {
        plan(&trip, &["mon", "tue"]).await;
        says(&trip, "03:00", "11:00").await;
        let home = |time: &str| format!("{time} {CHICAGO}");
        for (from, to) in [
            ("2027-03-01T18:00", "2027-03-01T18:40"),
            ("2027-03-02T00:30", "2027-03-02T01:00"),
        ] {
            trip.measured("Traditional Strength Training", &home(from), &home(to))
                .await;
        }
        it_is("2027-03-02T15:00", CHICAGO);
        assert_eq!(workouts(&trip).await, ["01 18:00 past", "02 00:30 past"]);
    });
}

#[test]
fn what_is_due_while_the_owner_sleeps_is_said_before_bed() {
    on_a_trip(async |trip| {
        says(&trip, "03:00", "11:00").await;
        let lead = |time: &str, company: &str| {
            json!({
                "requestId": Uuid::new_v4(), "company": company, "role": "Baker",
                "stage": "screen", "nextStep": { "text": "Call", "dueOn": "2027-03-02", "time": time }
            })
        };
        for (time, company) in [("09:00", "Early Oven"), ("15:00", "Late Oven")] {
            trip.send(CHICAGO, "POST", "/v1/career", lead(time, company))
                .await;
        }
        for now in ["2027-03-01T20:00", "2027-03-02T01:30"] {
            it_is(now, CHICAGO);
            let today = trip.get(CHICAGO, "/v1/schedule/day").await;
            let due = today["beforeBed"].as_array().unwrap();
            assert_eq!(due.len(), 1, "{now}: {due:?}");
            assert_eq!(due[0]["title"], "Early Oven: Call");
            assert_eq!(due[0]["at"], "2027-03-02T09:00:00.000-06:00");
        }
        it_is("2027-03-02T12:00", CHICAGO);
        let today = trip.get(CHICAGO, "/v1/schedule/day").await;
        assert_eq!(today["beforeBed"], json!([]));

        // Just after midnight, the day's two steps are still open. After sleep they are overdue,
        // like the two sample ones from Monday.
        for (now, overdue) in [("2027-03-03T01:00", 2), ("2027-03-03T12:00", 4)] {
            it_is(now, CHICAGO);
            let summary = trip
                .get(CHICAGO, "/v1/career/summary?today=2027-03-03")
                .await;
            assert_eq!(summary["counts"]["overdue"], overdue, "{now}");
        }
    });
}

#[test]
fn an_evenings_step_goes_back_to_its_own_day() {
    on_a_trip(async |trip| {
        says(&trip, "03:00", "11:00").await;
        let lead = json!({
            "requestId": Uuid::new_v4(), "company": "Night Oven", "role": "Baker",
            "stage": "screen", "nextStep": { "text": "Call", "dueOn": "2027-03-01", "time": "18:00" }
        });
        let lead = trip.send(CHICAGO, "POST", "/v1/career", lead).await;
        let id = format!("career:{}", lead["id"].as_str().unwrap());
        it_is("2027-03-02T01:30", CHICAGO);
        let happened = trip.get(CHICAGO, "/v1/schedule/expected").await;
        let items = happened["items"].as_array().unwrap();
        let item = items.iter().find(|item| item["blockId"] == id).unwrap();
        assert_eq!(item["day"], "2027-03-01");
        let done = format!("/v1/schedule/blocks/{id}/done");
        let done = trip.send(CHICAGO, "PUT", &done, Value::Null).await;
        let undo = format!(
            "/v1/schedule/blocks/{}/done?time=18:00&day=2027-03-01",
            done["id"].as_str().unwrap()
        );
        trip.send(CHICAGO, "DELETE", &undo, Value::Null).await;
        let path = format!("/v1/career/{}", lead["id"].as_str().unwrap());
        let step = trip.get(CHICAGO, &path).await["nextStep"].clone();
        assert_eq!(
            (&step["dueOn"], &step["time"]),
            (&json!("2027-03-01"), &json!("18:00"))
        );
    });
}

#[test]
fn the_coach_asks_which_day_yesterday_is_only_until_the_owner_sleeps() {
    on_a_trip(async |trip| {
        says(&trip, "03:00", "11:00").await;
        let read = async |text: &str| {
            let said = json!({ "text": text });
            trip.send(CHICAGO, "POST", "/v1/coach/parse", said).await
        };
        it_is("2027-03-02T01:30", CHICAGO);
        let asked = read("spent 5 dollars yesterday").await;
        let days: Vec<&Value> = (asked["choices"].as_array().unwrap().iter())
            .map(|choice| &choice["id"])
            .collect();
        assert_eq!(days, [&json!("2027-03-01"), &json!("2027-02-28")]);
        let weighed = read("weighed 180 tonight").await;
        assert_eq!(
            weighed["proposals"][0]["savedAs"],
            json!({ "day": "2027-03-02", "time": "01:30" })
        );
        it_is("2027-03-02T12:00", CHICAGO);
        let known = read("spent 5 dollars yesterday").await;
        assert_eq!(known["proposals"][0]["input"]["spentOn"], "2027-03-01");
    });
}

#[test]
fn the_usual_hours_are_learned_said_or_switched_off() {
    on_a_trip(async |trip| {
        let question = async || {
            let setup = trip.get(CHICAGO, "/v1/setup").await;
            let all = setup["questions"].as_array().unwrap().clone();
            let sleep = all.into_iter().find(|question| question["id"] == "sleep");
            sleep.map(|question| question["state"].as_str().unwrap().to_owned())
        };
        let late = async || {
            let diary = diary(&trip, CHICAGO, "2027-03-02").await;
            diary["entries"][0]["afterMidnight"] == true
        };
        assert_eq!(question().await.as_deref(), Some("open"));
        let none = trip.get(CHICAGO, "/v1/usual-sleep").await;
        assert_eq!(
            (&none["source"], &none["nights"]),
            (&Value::Null, &json!(0))
        );

        sleeps_from_three_to_eleven(&trip).await;
        it_is("2027-03-01T15:00", CHICAGO);
        // Apple Health knows it, so there is nothing to ask.
        assert_eq!(question().await, None);
        let learned = trip.get(CHICAGO, "/v1/usual-sleep").await;
        assert_eq!(learned["source"], "appleHealth");
        assert_eq!(
            (&learned["asleep"], &learned["awake"]),
            (&json!("03:00"), &json!("11:00"))
        );
        assert_eq!(learned["nights"], 8);

        says(&trip, "04:00", "12:30").await;
        let said = trip.get(CHICAGO, "/v1/usual-sleep").await;
        assert_eq!(
            (&said["source"], &said["asleep"]),
            (&json!("owner"), &json!("04:00"))
        );
        assert_eq!(
            said["learned"]["asleep"]["middle"], "03:00",
            "beside what was recorded"
        );
        assert_eq!(question().await.as_deref(), Some("answered"));

        // Off: not even recorded sleep is gone by.
        trip.send(
            CHICAGO,
            "PUT",
            "/v1/usual-sleep",
            json!({ "asleep": null, "awake": null }),
        )
        .await;
        assert_eq!(trip.get(CHICAGO, "/v1/usual-sleep").await["source"], "off");
        it_is("2027-03-02T00:50", CHICAGO);
        trip.eat(CHICAGO, "2027-03-02", "Snack").await;
        assert!(!late().await);
        trip.send(CHICAGO, "DELETE", "/v1/usual-sleep", Value::Null)
            .await;
        assert_eq!(
            trip.get(CHICAGO, "/v1/usual-sleep").await["source"],
            "appleHealth"
        );
        assert!(late().await);

        for hours in [
            json!({ "asleep": "25:00", "awake": "07:00" }),
            json!({ "asleep": "23:00", "awake": null }),
            json!({ "asleep": "07:00", "awake": "08:00" }),
        ] {
            let (status, body) = trip.call("PUT", "/v1/usual-sleep", &[], hours).await;
            assert_eq!(status, 422, "{body}");
        }
    });
}

#[test]
fn an_evening_goes_with_the_owner_over_a_trip_and_a_clock_change() {
    on_a_trip(async |trip| {
        says(&trip, "03:00", "11:00").await;
        // Landed in Lisbon on Wednesday. 1:00 there is still Wednesday's evening.
        it_is("2027-03-03T12:00", LISBON);
        trip.arrive(LISBON).await;
        it_is("2027-03-04T01:00", LISBON);
        trip.eat(LISBON, "2027-03-04", "Snack").await;
        let there = diary(&trip, LISBON, "2027-03-04").await;
        assert_eq!(there["entries"][0]["at"], "2027-03-04T01:00:00.000+00:00");
        assert_eq!(there["entries"][0]["afterMidnight"], true);
        let wednesday = diary(&trip, LISBON, "2027-03-03").await;
        assert_eq!(kcal(&wednesday["whileUp"]["nutrients"]).0, 400);

        // Home again, in the night the clocks skip 2:00 to 3:00.
        it_is("2027-03-10T12:00", CHICAGO);
        trip.arrive(CHICAGO).await;
        it_is("2027-03-14T03:20", CHICAGO);
        trip.eat(CHICAGO, "2027-03-14", "Toast").await;
        let home = diary(&trip, CHICAGO, "2027-03-14").await;
        assert_eq!(home["entries"][0]["at"], "2027-03-14T03:20:00.000-05:00");
        assert_eq!(home["entries"][0]["afterMidnight"], true);
        it_is("2027-03-14T12:00", CHICAGO);
        let home = diary(&trip, CHICAGO, "2027-03-14").await;
        assert_eq!(home["whileUp"]["day"], "2027-03-14");
        assert_eq!(kcal(&home["whileUp"]["nutrients"]).0, 0);
    });
}
