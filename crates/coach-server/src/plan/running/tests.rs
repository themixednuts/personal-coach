use serde_json::{Value, json};
use uuid::Uuid;

use crate::places::tests::{CHICAGO, Trip, it_is, on_a_trip};

const GOBLET: &str = "goblet-squat";
const PRESS: &str = "dumbbell-shoulder-press";
const PLANK: &str = "plank";

/// A workout of these exercises, started at 15:30 with nothing logged.
struct Workout<'a> {
    trip: &'a Trip,
    path: String,
}

fn time(minute: &str) {
    it_is(&format!("2027-03-03T{minute}"), CHICAGO);
}

impl<'a> Workout<'a> {
    async fn start(trip: &'a Trip, exercises: &[&str]) -> Self {
        let plan = json!({
            "version": 0, "sessionMinutes": 30, "includeWarmup": false, "defaultRestSec": 60,
            "locations": [{
                "id": "home", "name": "Home", "isDefault": true,
                "equipment": ["dumbbells", "kettlebell"],
                "sizes": { "kettlebells": [{ "weight": 20, "unit": "lb" }] }
            }]
        });
        trip.send(CHICAGO, "PUT", "/v1/fitness/plan", plan).await;
        time("15:30");
        let start = json!({ "requestId": Uuid::new_v4() });
        let session = trip
            .send(CHICAGO, "POST", "/v1/fitness/plan/sessions", start)
            .await;
        let path = format!(
            "/v1/fitness/plan/sessions/{}",
            session["id"].as_str().unwrap()
        );
        let workout = Self { trip, path };
        let planned = |session: &Value| -> Vec<String> {
            let all = session["workout"]["exercises"].as_array().unwrap().iter();
            all.map(|one| one["exerciseId"].as_str().unwrap().to_owned())
                .collect()
        };
        let there = planned(&session);
        for id in exercises {
            if !there.iter().any(|one| one == id) {
                workout
                    .edit(json!({ "op": "add", "exerciseId": id, "sets": 3 }))
                    .await;
            }
        }
        for id in there.iter().filter(|id| !exercises.contains(&id.as_str())) {
            workout
                .edit(json!({ "op": "remove", "exerciseId": id }))
                .await;
        }
        workout
    }

    async fn now(&self) -> Value {
        self.trip.get(CHICAGO, &self.path).await
    }

    async fn edit(&self, mut op: Value) -> Value {
        op["version"] = self.now().await["version"].clone();
        self.trip.send(CHICAGO, "PATCH", &self.path, op).await
    }

    async fn send(&self, method: &str, what: &str, body: Value) -> Value {
        let path = format!("{}/{what}", self.path);
        self.trip.send(CHICAGO, method, &path, body).await
    }

    async fn log(&self, sets: Vec<Value>) -> Value {
        self.send("POST", "sets", json!({ "sets": sets })).await
    }
}

fn set(exercise: &str) -> Value {
    let mut set = json!({ "requestId": Uuid::new_v4(), "exerciseId": exercise });
    if exercise == PLANK {
        set["durationSec"] = json!(30);
    } else {
        set["reps"] = json!(10);
        set["loadLb"] = json!(20);
    }
    set
}

fn at(value: &Value) -> &str {
    &value.as_str().unwrap()[11..16]
}

#[test]
fn a_rest_goes_on_until_the_owner_ends_it_or_logs_the_next_set() {
    on_a_trip(async |trip| {
        let workout = Workout::start(&trip, &[GOBLET]).await;
        assert_eq!(workout.now().await["live"]["rest"], Value::Null);
        time("15:32");
        let live = &workout.log(vec![set(GOBLET)]).await["live"];
        assert_eq!(
            (at(&live["rest"]["startedAt"]), &live["rest"]["seconds"]),
            ("15:32", &json!(60))
        );
        // Well over a minute later it still counts.
        time("15:36");
        assert_eq!(
            at(&workout.now().await["live"]["rest"]["startedAt"]),
            "15:32"
        );
        let longer = workout.send("PUT", "rest", json!({ "seconds": 90 })).await;
        assert_eq!(longer["live"]["rest"]["seconds"], 90);
        assert_eq!(at(&longer["live"]["rest"]["startedAt"]), "15:32");
        assert_eq!(longer["workout"]["exercises"][0]["restSec"], 90);
        let ready = workout.send("DELETE", "rest", Value::Null).await;
        assert_eq!(ready["live"]["rest"], Value::Null);
        time("15:38");
        let next = workout.log(vec![set(GOBLET)]).await;
        assert_eq!(at(&next["live"]["rest"]["startedAt"]), "15:38");
        assert_eq!(next["live"]["rest"]["seconds"], 90);
        // Nothing follows the last one.
        let last = workout.log(vec![set(GOBLET)]).await;
        assert_eq!(
            (&last["live"]["rest"], &last["live"]["next"]),
            (&Value::Null, &Value::Null)
        );
    });
}

#[test]
fn a_workout_with_nothing_done_pauses_and_that_time_is_no_training() {
    on_a_trip(async |trip| {
        let workout = Workout::start(&trip, &[GOBLET]).await;
        time("15:32");
        workout.log(vec![set(GOBLET)]).await;
        time("15:37");
        let live = &workout.now().await["live"];
        assert_eq!(
            (&live["pause"], at(&live["pausesAt"])),
            (&Value::Null, "15:38")
        );
        // A tap on the workout counts as being there.
        workout.send("POST", "touch", Value::Null).await;
        time("15:42");
        assert_eq!(workout.now().await["live"]["pause"], Value::Null);
        time("15:50");
        let paused = workout.now().await;
        let pause = &paused["live"]["pause"];
        assert_eq!(
            (at(&pause["at"]), &pause["byItself"], &pause["left"]),
            ("15:43", &json!(true), &json!(false))
        );
        assert_eq!(
            (&paused["live"]["rest"], &paused["pausedSec"]),
            (&Value::Null, &json!(0))
        );
        // Looking doesn't end it, a set does.
        workout.send("POST", "touch", Value::Null).await;
        assert!(workout.now().await["live"]["pause"].is_object());
        let on = workout.log(vec![set(GOBLET)]).await;
        assert_eq!(
            (&on["live"]["pause"], &on["pausedSec"]),
            (&Value::Null, &json!(7 * 60))
        );
        assert_eq!(at(&on["live"]["rest"]["startedAt"]), "15:50");
        // By hand, for 5 minutes.
        time("15:52");
        let paused = workout.send("POST", "pause", Value::Null).await;
        assert_eq!(paused["live"]["pause"]["byItself"], false);
        assert_eq!(paused["live"]["rest"], Value::Null);
        time("15:57");
        let on = workout.send("POST", "go-on", Value::Null).await;
        assert_eq!(
            (&on["live"]["pause"], &on["pausedSec"]),
            (&Value::Null, &json!(12 * 60))
        );
        time("16:00");
        workout.log(vec![set(GOBLET)]).await;
        let done = workout.send("POST", "finish", Value::Null).await;
        assert_eq!(
            (at(&done["finishedAt"]), &done["pausedSec"]),
            ("16:00", &json!(12 * 60))
        );
        assert_eq!(done.get("live"), None);
        let day = trip
            .get(CHICAGO, "/v1/fitness/summary?date=2027-03-03")
            .await;
        assert_eq!(day["finishedSessions"][0]["pausedSec"], 12 * 60);
        // Reopened later, the time in between was no training either.
        time("18:00");
        let again = workout.send("POST", "reopen", Value::Null).await;
        assert_eq!(
            (&again["live"]["pause"], &again["pausedSec"]),
            (&Value::Null, &json!(132 * 60))
        );
    });
}

#[test]
fn one_that_was_left_ends_at_its_last_set() {
    on_a_trip(async |trip| {
        let workout = Workout::start(&trip, &[GOBLET]).await;
        time("15:51");
        workout.log(vec![set(GOBLET)]).await;
        it_is("2027-03-04T09:00", CHICAGO);
        let live = &workout.now().await["live"];
        assert_eq!(
            (at(&live["pause"]["at"]), &live["pause"]["left"]),
            ("15:57", &json!(true))
        );
        assert_eq!(at(&live["lastSetAt"]), "15:51");
        assert_eq!(live["pause"]["idleSec"], 6 * 60);
        let day = trip.get(CHICAGO, "/v1/fitness/summary").await;
        assert_eq!(day["active"]["live"]["pause"]["left"], true);
        let done = workout.send("POST", "finish", Value::Null).await;
        assert_eq!(done["finishedAt"], "2027-03-03T15:51:00.000-06:00");
        // The first set came 21 minutes in, 6 of them before it paused.
        assert_eq!(done["pausedSec"], 15 * 60);

        // Opened again to look, or to go on after all: without another set it ends there too.
        workout.send("POST", "reopen", Value::Null).await;
        it_is("2027-03-04T09:04", CHICAGO);
        let done = workout.send("POST", "finish", Value::Null).await;
        assert_eq!(done["finishedAt"], "2027-03-03T15:51:00.000-06:00");
        assert_eq!(done["pausedSec"], 15 * 60);
    });
}

#[test]
fn a_day_shows_its_open_workout_with_the_sets_so_far() {
    on_a_trip(async |trip| {
        let workout = Workout::start(&trip, &[GOBLET]).await;
        time("15:32");
        workout.log(vec![set(GOBLET)]).await;
        time("15:40");
        workout.log(vec![set(GOBLET)]).await;
        // The watch recorded it too. It is the same workout, also while that is open.
        let clock = |minute: &str| format!("2027-03-03T{minute} {CHICAGO}");
        trip.measured(
            "Traditional Strength Training",
            &clock("15:30"),
            &clock("15:41"),
        )
        .await;

        it_is("2027-03-04T00:39", CHICAGO);
        let day = "/v1/fitness/summary?date=2027-03-03";
        let summary = trip.get(CHICAGO, day).await;
        let open = &summary["openSession"];
        let id = workout.now().await["id"].clone();
        assert_eq!((&open["id"], &open["sets"]), (&id, &json!(2)));
        assert_eq!(at(&open["startedAt"]), "15:30");
        assert_eq!(summary["finishedSessions"], json!([]));
        // It is of the day it was done, though it is the one in progress today as well.
        let next = trip.get(CHICAGO, "/v1/fitness/summary").await;
        assert_eq!(next["openSession"], Value::Null);
        assert_eq!(next["active"]["id"], id);
        let health = "/v1/health/workouts?from=2027-03-03T00:00:00Z&to=2027-03-05T00:00:00Z";
        let health = trip.get(CHICAGO, health).await;
        assert_eq!(health["workouts"][0]["sessionId"], id);

        workout.send("POST", "finish", Value::Null).await;
        let summary = trip.get(CHICAGO, day).await;
        assert_eq!(summary["openSession"], Value::Null);
        assert_eq!(at(&summary["finishedSessions"][0]["finishedAt"]), "15:40");
    });
}

#[test]
fn turning_the_pause_off_keeps_one_that_is_paused() {
    on_a_trip(async |trip| {
        let workout = Workout::start(&trip, &[GOBLET]).await;
        workout.log(vec![set(GOBLET)]).await;
        let after = async |minutes: Value| {
            let mut plan = trip.get(CHICAGO, "/v1/fitness/plan").await;
            plan["pauseAfterMin"] = minutes;
            trip.send(CHICAGO, "PUT", "/v1/fitness/plan", plan).await;
        };
        time("15:35");
        after(json!(15)).await;
        assert_eq!(at(&workout.now().await["live"]["pausesAt"]), "15:46");
        time("15:50");
        after(Value::Null).await;
        assert_eq!(at(&workout.now().await["live"]["pause"]["at"]), "15:46");
        workout.send("POST", "go-on", Value::Null).await;
        time("17:00");
        assert_eq!(workout.now().await["live"]["pause"], Value::Null);
        // Hours later it was left, whatever the setting.
        time("19:00");
        assert_eq!(at(&workout.now().await["live"]["pause"]["at"]), "18:50");
    });
}

#[test]
fn a_round_is_logged_at_once_or_not_at_all() {
    on_a_trip(async |trip| {
        let workout = Workout::start(&trip, &[GOBLET, PRESS]).await;
        workout
            .edit(json!({ "op": "superset", "exerciseIds": [GOBLET, PRESS] }))
            .await;
        let next = workout.now().await["live"]["next"].clone();
        assert_eq!(
            (&next["superset"], &next["round"], &next["rounds"]),
            (&json!(true), &json!(1), &json!(3))
        );
        let count = async || {
            let now = workout.now().await;
            let logged = now["logged"].as_array().unwrap().clone();
            logged
                .iter()
                .map(|one| one["sets"].as_array().unwrap().len())
                .sum::<usize>()
        };
        let path = format!("{}/sets", workout.path);
        let round = json!({ "sets": [set(GOBLET), set(PRESS)] });
        // The second has no weight, so the first isn't logged either.
        let mut without = round.clone();
        without["sets"][1].as_object_mut().unwrap().remove("loadLb");
        let (status, refused) = trip.call("POST", &path, &[], without).await;
        assert_eq!(
            (status, &refused["errors"][0]["field"]),
            (422, &json!("sets[1].load"))
        );
        assert_eq!(count().await, 0);
        let first = workout.send("POST", "sets", round.clone()).await;
        assert_eq!(first["live"]["next"]["round"], 2);
        assert_eq!(at(&first["live"]["rest"]["startedAt"]), "15:30");
        // Sent again because the answer was lost.
        workout.send("POST", "sets", round.clone()).await;
        assert_eq!(count().await, 2);
        // The first alone: no rest before the second.
        let half = workout.log(vec![set(GOBLET)]).await;
        assert_eq!(half["live"]["rest"], Value::Null);
        assert_eq!(half["live"]["next"]["names"].as_array().unwrap().len(), 1);
        // Another page already logged one of them.
        let mut stale = json!({ "sets": [set(GOBLET), set(PRESS)] });
        stale["sets"][0]["loggedBefore"] = json!(1);
        let (status, elsewhere) = trip.call("POST", &path, &[], stale).await;
        assert_eq!(
            (status, &elsewhere["code"]),
            (409, &json!("loggedElsewhere"))
        );
        assert_eq!(count().await, 3);
        // Undo takes the round back, with its rest.
        let ids = [0, 1].map(|at| round["sets"][at]["requestId"].clone());
        let undone = workout.send("POST", "undo", json!({ "sets": ids })).await;
        assert_eq!(undone["live"]["rest"], Value::Null);
        assert_eq!(count().await, 1);
    });
}
