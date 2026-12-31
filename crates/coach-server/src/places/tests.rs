use std::path::PathBuf;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::Request,
};
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

use super::*;
use crate::clock::held;
use crate::storage::InsertHealthWorkout;

pub(crate) const CHICAGO: &str = "America/Chicago";
pub(crate) const LISBON: &str = "Europe/Lisbon";
const TOKYO: &str = "Asia/Tokyo";
const APIA: &str = "Pacific/Apia";
const HONOLULU: &str = "Pacific/Honolulu";

/// The whole server, at home in Chicago, and the time and place of the device that asks.
pub(crate) struct Trip {
    app: Router,
    pub db: CoachDb,
    root: PathBuf,
}

impl Drop for Trip {
    fn drop(&mut self) {
        held::set(None);
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Building the whole server needs more than a test thread's stack in debug builds.
pub(crate) fn on_a_trip<F: Future<Output = ()>>(work: impl FnOnce(Trip) -> F + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(async { work(Box::pin(Trip::new()).await).await });
        })
        .unwrap()
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
}

/// Sets the time everywhere, by the clock of one place. The server stays at home.
pub(crate) fn it_is(local: &str, zone: &str) {
    let zone = TimeZone::get(zone).unwrap();
    let time: jiff::civil::DateTime = local.parse().unwrap();
    let now = time.to_zoned_datetime(zone).unwrap().timestamp();
    held::set(Some((now, TimeZone::get(CHICAGO).unwrap())));
}

impl Trip {
    async fn new() -> Self {
        let root = std::env::temp_dir().join(format!("coach-trip-{}", Uuid::new_v4()));
        it_is("2027-03-01T08:00", CHICAGO);
        let options = crate::Options {
            db_path: root.join("coach.sqlite3"),
            media_dir: root.join("media"),
            internal_token: None,
            background: false,
            stand_ins: Default::default(),
        };
        let db = CoachDb::open(&options.db_path).unwrap();
        let outside = crate::Outside {
            money: crate::money::Money::offline(db.clone()),
            foods: Vec::new(),
            recipe_pages: crate::recipes::HttpFetcher::default(),
        };
        let app = Box::pin(crate::router(options, db.clone(), outside))
            .await
            .unwrap();
        Self { app, db, root }
    }

    pub async fn call(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Value,
    ) -> (u16, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", "127.0.0.1")
            .header("content-type", "application/json");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let body = match body {
            Value::Null => Body::empty(),
            body => Body::from(body.to_string()),
        };
        let request = request.body(body).unwrap();
        let response = Box::pin(self.app.clone().oneshot(request)).await.unwrap();
        let status = response.status().as_u16();
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let text = String::from_utf8_lossy(&bytes).into_owned();
        (
            status,
            serde_json::from_str(&text).unwrap_or(Value::String(text)),
        )
    }

    pub async fn get(&self, zone: &str, path: &str) -> Value {
        let (status, body) = self
            .call("GET", path, &[(ZONE_HEADER, zone)], Value::Null)
            .await;
        assert_eq!(status, 200, "{path}: {body}");
        body
    }

    pub async fn send(&self, zone: &str, method: &str, path: &str, body: Value) -> Value {
        let headers = [(ZONE_HEADER, zone)];
        let (status, answer) = self.call(method, path, &headers, body).await;
        assert!(
            (200..300).contains(&status),
            "{method} {path}: {status} {answer}"
        );
        answer
    }

    pub async fn arrive(&self, zone: &str) {
        self.send(zone, "PUT", "/v1/time-zone", json!({ "zone": zone }))
            .await;
    }

    pub async fn eat(&self, zone: &str, day: &str, name: &str) -> String {
        let id = Uuid::new_v4();
        let path = format!("/v1/nutrition/diary/{day}");
        self.send(zone, "POST", &path, food(id, name)).await;
        id.to_string()
    }

    async fn diary(&self, zone: &str, day: &str) -> Vec<String> {
        let diary = self.get(zone, &format!("/v1/nutrition/diary/{day}")).await;
        let entries = diary["entries"].as_array().unwrap().iter();
        entries
            .map(|entry| entry["name"].as_str().unwrap().to_owned())
            .collect()
    }

    /// Today for a device in `zone`.
    async fn today(&self, zone: &str) -> Value {
        self.get(zone, "/v1/schedule/week").await["today"].clone()
    }

    /// A night as a watch records it: one stretch asleep.
    pub async fn slept(&self, from: &str, to: &str, zone: &str) {
        let second = |local: &str| {
            let time: jiff::civil::DateTime = local.parse().unwrap();
            let at = time.to_zoned_datetime(TimeZone::get(zone).unwrap());
            at.unwrap().timestamp().as_second()
        };
        let (from, to) = (second(from), second(to));
        self.db
            .write_fixture(move |tx, s| {
                let id = Uuid::new_v4().as_bytes().to_vec();
                tx.insert(s.health_sleep)
                    .values([crate::storage::InsertHealthSleep::new(
                        from, id, to, "asleep",
                    )])
                    .execute()
            })
            .await
            .unwrap();
    }

    pub async fn measured(&self, activity: &'static str, from: &str, to: &str) {
        let utc = |local: &str| {
            let (time, zone) = local.split_once(' ').unwrap();
            let time: jiff::civil::DateTime = time.parse().unwrap();
            let zone = TimeZone::get(zone).unwrap();
            crate::storage::time_text(time.to_zoned_datetime(zone).unwrap().timestamp())
        };
        let (from, to) = (utc(from), utc(to));
        self.db
            .write_fixture(move |tx, s| {
                let id = Uuid::new_v4().to_string();
                tx.insert(s.health_workout)
                    .values([InsertHealthWorkout::new(
                        &id,
                        format!("external-{id}"),
                        activity,
                        from,
                        to,
                    )])
                    .execute()
            })
            .await
            .unwrap();
    }
}

fn food(id: Uuid, name: &str) -> Value {
    json!({
        "requestId": id, "name": name, "portion": "1 bowl", "source": "estimate",
        "calories": "400", "proteinG": "", "carbsG": "", "fatG": ""
    })
}

#[test]
fn a_device_gets_its_own_day_and_an_agent_the_owners() {
    on_a_trip(async |trip| {
        // 23:30 on Monday in Chicago is 05:30 on Tuesday in Lisbon.
        it_is("2027-03-01T23:30", CHICAGO);
        assert_eq!(trip.today(CHICAGO).await, "2027-03-01");
        assert_eq!(trip.today(LISBON).await, "2027-03-02");
        // Asked side by side, each still gets its own.
        let (home, phone) = tokio::join!(trip.today(CHICAGO), trip.today(LISBON));
        assert_eq!((home, phone), (json!("2027-03-01"), json!("2027-03-02")));

        // One that doesn't say where it is: where the owner was last.
        let agent = async || {
            let (_, week) = trip
                .call("GET", "/v1/schedule/week", &[], Value::Null)
                .await;
            week["today"].clone()
        };
        assert_eq!(agent().await, "2027-03-01");
        // The computer at home in use doesn't tell where the owner is; the phone that moved does.
        trip.arrive(LISBON).await;
        trip.today(CHICAGO).await;
        assert_eq!(agent().await, "2027-03-02");
        let (_, zone) = trip.call("GET", "/v1/time-zone", &[], Value::Null).await;
        assert_eq!(zone, json!({ "zone": LISBON }));

        for (name, value) in [
            (ZONE_HEADER, "Mars/Base"),
            (ZONE_HEADER, ""),
            (MADE_AT_HEADER, "yesterday"),
        ] {
            let headers = [(name, value)];
            let (status, _) = trip
                .call("GET", "/v1/time-zone", &headers, Value::Null)
                .await;
            assert_eq!(status, 400, "{name}: {value}");
        }
        let nowhere = json!({ "zone": "Mars/Base" });
        let (status, _) = trip.call("PUT", "/v1/time-zone", &[], nowhere).await;
        assert_eq!(status, 422);
    });
}

#[test]
fn what_is_logged_stays_on_its_day_wherever_the_owner_is_later() {
    on_a_trip(async |trip| {
        it_is("2027-03-01T22:30", CHICAGO);
        let weight = json!({ "requestId": Uuid::new_v4(), "weightLb": 180 });
        trip.send(CHICAGO, "POST", "/v1/body/weight", weight).await;
        trip.eat(CHICAGO, "2027-03-01", "Late soup").await;

        for zone in [CHICAGO, LISBON, TOKYO, HONOLULU] {
            it_is("2027-03-04T12:00", zone);
            trip.arrive(zone).await;
            let weights = trip.get(zone, "/v1/body/weight").await;
            assert_eq!(
                weights["entries"][0]["measuredAt"], "2027-03-01T22:30:00.000-06:00",
                "{zone}"
            );
            assert_eq!(trip.diary(zone, "2027-03-01").await, ["Late soup"]);
        }
        // Abroad the new ones have the time there.
        it_is("2027-03-05T07:00", TOKYO);
        let weight = json!({ "requestId": Uuid::new_v4(), "weightLb": 181 });
        trip.send(TOKYO, "POST", "/v1/body/weight", weight).await;
        let weights = trip.get(CHICAGO, "/v1/body/weight").await;
        assert_eq!(
            weights["entries"][0]["measuredAt"],
            "2027-03-05T07:00:00.000+09:00"
        );
    });
}

#[test]
fn a_workout_stays_on_the_day_it_was_started() {
    on_a_trip(async |trip| {
        let plan = json!({
            "version": 0, "sessionMinutes": 30,
            "locations": [{ "id": "home", "name": "Home", "isDefault": true, "equipment": ["dumbbells"] }]
        });
        trip.send(CHICAGO, "PUT", "/v1/fitness/plan", plan).await;
        it_is("2027-03-01T23:40", CHICAGO);
        let start = json!({ "requestId": Uuid::new_v4() });
        let session = trip
            .send(CHICAGO, "POST", "/v1/fitness/plan/sessions", start)
            .await;
        let id = session["id"].as_str().unwrap();
        // Its last set, after midnight, on a phone that is on Lisbon time already.
        it_is("2027-03-02T00:20", CHICAGO);
        let set = json!({
            "requestId": Uuid::new_v4(), "reps": 8, "loadLb": 20, "workoutSessionId": id,
            "exerciseId": session["workout"]["exercises"][0]["exerciseId"]
        });
        trip.send(LISBON, "POST", "/v1/fitness/plan/sets", set)
            .await;
        let finish = format!("/v1/fitness/plan/sessions/{id}/finish");
        let finished = trip.send(LISBON, "POST", &finish, Value::Null).await;
        assert_eq!(finished["startedAt"], "2027-03-01T23:40:00.000-06:00");
        assert_eq!(finished["finishedAt"], "2027-03-02T00:20:00.000-06:00");
        let sets = finished["logged"].as_array().unwrap().iter();
        let set = sets
            .flat_map(|exercise| exercise["sets"].as_array().unwrap())
            .next()
            .unwrap();
        assert_eq!(set["performedAt"], "2027-03-02T00:20:00.000-06:00");
        for zone in [CHICAGO, LISBON, TOKYO, HONOLULU] {
            for (day, sets) in [("2027-03-01", 1), ("2027-03-02", 0)] {
                let path = format!("/v1/fitness/summary?date={day}");
                let summary = trip.get(zone, &path).await;
                assert_eq!(summary["setsLogged"], sets, "{zone} {day}");
                assert_eq!(
                    summary["finishedSessions"].as_array().unwrap().len(),
                    sets,
                    "{zone} {day}"
                );
            }
        }
    });
}

#[test]
fn a_request_that_waited_is_done_as_of_when_it_was_made() {
    on_a_trip(async |trip| {
        // Weighed offline at 23:50 in Chicago, sent the next noon from Lisbon.
        it_is("2027-03-02T12:00", LISBON);
        let waited = [
            (ZONE_HEADER, CHICAGO),
            (MADE_AT_HEADER, "2027-03-02T05:50:00.000Z"),
        ];
        let weight = json!({ "requestId": Uuid::new_v4(), "weightLb": 180 });
        let (status, _) = trip
            .call("POST", "/v1/body/weight", &waited, weight.clone())
            .await;
        assert_eq!(status, 201);
        let at = async || {
            let weights = trip.get(LISBON, "/v1/body/weight").await;
            let entries = weights["entries"].as_array().unwrap().clone();
            assert_eq!(entries.len(), 1);
            entries[0]["measuredAt"].clone()
        };
        assert_eq!(at().await, "2027-03-01T23:50:00.000-06:00");
        // Sent again after an answer that was lost, now with the phone on Lisbon time.
        let (status, _) = trip
            .call(
                "POST",
                "/v1/body/weight",
                &[
                    (ZONE_HEADER, LISBON),
                    (MADE_AT_HEADER, "2027-03-02T05:50:00.000Z"),
                ],
                weight,
            )
            .await;
        assert!((200..300).contains(&status));
        assert_eq!(at().await, "2027-03-01T23:50:00.000-06:00");

        // The same for food: the retry after midnight stays in the day it was logged in.
        let toast = food(Uuid::new_v4(), "Toast");
        for (zone, day) in [(CHICAGO, "2027-03-01"), (LISBON, "2027-03-02")] {
            let path = format!("/v1/nutrition/diary/{day}");
            trip.send(zone, "POST", &path, toast.clone()).await;
        }
        assert_eq!(trip.diary(LISBON, "2027-03-01").await, ["Toast"]);
        assert!(trip.diary(LISBON, "2027-03-02").await.is_empty());

        // A device whose clock is ahead didn't make anything in the future.
        let ahead = [
            (ZONE_HEADER, LISBON),
            (MADE_AT_HEADER, "2027-03-09T00:00:00Z"),
        ];
        let (_, week) = trip
            .call("GET", "/v1/schedule/week", &ahead, Value::Null)
            .await;
        assert_eq!(week["today"], "2027-03-02");
    });
}

#[test]
fn food_that_is_taken_out_and_put_back_keeps_when_and_where_it_was_logged() {
    on_a_trip(async |trip| {
        it_is("2027-03-01T21:00", CHICAGO);
        let id = trip.eat(CHICAGO, "2027-03-01", "Rice").await;
        let path = format!("/v1/nutrition/diary/2027-03-01/{id}");
        it_is("2027-03-03T09:00", LISBON);
        let removed = trip.send(LISBON, "DELETE", &path, Value::Null).await;
        assert_eq!(removed["zone"], CHICAGO);
        assert_eq!(removed["loggedAt"], "2027-03-02T03:00:00.000Z");
        trip.send(LISBON, "PUT", &path, removed.clone()).await;
        assert_eq!(
            trip.send(LISBON, "DELETE", &path, Value::Null).await,
            removed
        );
    });
}

#[test]
fn a_step_with_a_time_is_a_moment_and_one_without_is_a_day() {
    on_a_trip(async |trip| {
        it_is("2027-03-01T09:00", CHICAGO);
        let lead = |company: &str, time: Value| {
            json!({
                "requestId": Uuid::new_v4(), "company": company, "role": "Baker",
                "stage": "applied",
                "nextStep": { "text": "Call", "dueOn": "2027-03-02", "time": time }
            })
        };
        let call = trip
            .send(
                CHICAGO,
                "POST",
                "/v1/career",
                lead("Oat Mill", json!("20:00")),
            )
            .await;
        let rye = trip
            .send(CHICAGO, "POST", "/v1/career", lead("Rye Mill", Value::Null))
            .await;

        let on = async |zone: &str, day: &str| -> Vec<(String, Value)> {
            let agenda = trip.get(zone, &format!("/v1/schedule/day?day={day}")).await;
            let blocks = agenda["blocks"].as_array().unwrap().iter();
            blocks
                .filter(|block| block["title"].as_str().unwrap().contains("Mill"))
                .map(|block| {
                    (
                        block["start"].as_str().unwrap().to_owned(),
                        block["reason"].clone(),
                    )
                })
                .collect()
        };
        assert_eq!(
            on(CHICAGO, "2027-03-02").await,
            [
                ("All day".to_owned(), json!("Baker · Applied")),
                ("20:00".to_owned(), json!("Baker · Applied"))
            ]
        );
        // 20:00 in Chicago is 02:00 the next day in Lisbon. The day-only step stays on its day.
        assert_eq!(on(LISBON, "2027-03-02").await.len(), 1);
        assert_eq!(
            on(LISBON, "2027-03-03").await,
            [(
                "02:00".to_owned(),
                json!("20:00 Chicago time · Baker · Applied")
            )]
        );

        // A form in Lisbon that sends the step back as it read it doesn't move the call.
        let path = format!("/v1/career/{}", call["id"].as_str().unwrap());
        let read = trip.get(LISBON, &path).await;
        assert_eq!(read["nextStep"]["dueOn"], "2027-03-03");
        assert_eq!(read["nextStep"]["time"], "02:00");
        assert_eq!(read["nextStep"]["written"], "20:00 Chicago time");
        let edit = json!({
            "version": read["version"], "company": "Oat Mill Ltd",
            "nextStep": { "text": "Call Ana", "dueOn": "2027-03-03", "time": "02:00" }
        });
        trip.send(LISBON, "PATCH", &path, edit).await;
        let read = trip.get(CHICAGO, &path).await;
        assert_eq!(read["nextStep"]["dueOn"], "2027-03-02");
        assert_eq!(read["nextStep"]["time"], "20:00");
        assert_eq!(read["nextStep"]["text"], "Call Ana");
        assert_eq!(read["nextStep"]["written"], Value::Null);

        // Finished at 23:30 in Chicago, it stays on that day.
        it_is("2027-03-02T23:30", CHICAGO);
        let done = format!(
            "/v1/schedule/blocks/career:{}/done",
            rye["id"].as_str().unwrap()
        );
        trip.send(CHICAGO, "PUT", &done, Value::Null).await;
        for zone in [CHICAGO, TOKYO] {
            let done = on(zone, "2027-03-02").await;
            assert!(done.iter().any(|(at, _)| at == "23:30"), "{zone}: {done:?}");
        }
    });
}

#[test]
fn days_of_a_flight_and_of_a_clock_change_have_their_own_length() {
    on_a_trip(async |trip| {
        // West over the date line: up at 22:00 on Monday, down at 02:30 on Wednesday. Tuesday was
        // three and a half hours in the air.
        it_is("2027-03-01T10:00", HONOLULU);
        trip.arrive(HONOLULU).await;
        it_is("2027-03-03T02:30", APIA);
        trip.arrive(APIA).await;
        let places = trip.db.read(Places::load).await.unwrap();
        let day = |text: &str| text.parse::<Date>().unwrap();
        assert!(places.had(day("2027-03-01")));
        assert!(!places.had(day("2027-03-02")), "hardly lived");
        assert!(places.had(day("2027-03-03")));
        // Back east, the same day comes again. It is one day in the diary.
        trip.eat(APIA, "2027-03-03", "Poi").await;
        it_is("2027-03-03T08:00", HONOLULU);
        trip.arrive(HONOLULU).await;
        assert_eq!(trip.today(HONOLULU).await, "2027-03-03");
        trip.eat(HONOLULU, "2027-03-03", "Papaya").await;
        assert_eq!(trip.diary(HONOLULU, "2027-03-03").await, ["Papaya", "Poi"]);

        // Clocks go forward on 14 March in Chicago: 01:59 is followed by 03:00.
        for (at, today) in [
            ("2027-03-14T05:59:00Z", "2027-03-13"),
            ("2027-03-14T06:00:00Z", "2027-03-14"),
            ("2027-03-15T04:59:00Z", "2027-03-14"),
            ("2027-03-15T05:00:00Z", "2027-03-15"),
            // And back on 7 November, a day of 25 hours.
            ("2027-11-08T05:59:00Z", "2027-11-07"),
            ("2027-11-08T06:00:00Z", "2027-11-08"),
        ] {
            it_is(at.trim_end_matches('Z'), "UTC");
            assert_eq!(trip.today(CHICAGO).await, today, "{at}");
        }
    });
}

#[test]
fn records_from_before_zones_were_kept_stay_on_their_days_at_home() {
    on_a_trip(async |trip| {
        it_is("2027-03-01T22:30", CHICAGO);
        let weight = json!({ "requestId": Uuid::new_v4(), "weightLb": 180 });
        trip.send(CHICAGO, "POST", "/v1/body/weight", weight).await;
        trip.db
            .write_fixture(|tx, s| {
                tx.update(s.body_weight)
                    .set(
                        crate::storage::UpdateBodyWeight::default()
                            .with_zone(crate::storage::set_nullable(None::<String>)),
                    )
                    .r#where(drizzle::core::expr::is_null(s.body_weight.deleted_at))
                    .execute()
            })
            .await
            .unwrap();
        it_is("2027-03-05T09:00", TOKYO);
        trip.arrive(TOKYO).await;
        let weights = trip.get(TOKYO, "/v1/body/weight").await;
        assert_eq!(
            weights["entries"][0]["measuredAt"],
            "2027-03-01T22:30:00.000-06:00"
        );
        // What Apple Health measured is told by where the owner was: at home, then in Tokyo.
        trip.measured(
            "Walking",
            "2027-03-01T23:00 America/Chicago",
            "2027-03-01T23:30 America/Chicago",
        )
        .await;
        trip.measured(
            "Running",
            "2027-03-05T09:30 Asia/Tokyo",
            "2027-03-05T10:00 Asia/Tokyo",
        )
        .await;
        it_is("2027-03-05T12:00", TOKYO);
        let workouts = trip
            .get(
                TOKYO,
                "/v1/health/workouts?from=2027-03-01T00:00:00Z&to=2027-03-06T00:00:00Z",
            )
            .await;
        let text = workouts.to_string();
        assert!(text.contains("2027-03-01T23:00:00.000-06:00"), "{text}");
        assert!(text.contains("2027-03-05T09:30:00.000+09:00"), "{text}");
    });
}

#[test]
fn a_night_abroad_belongs_to_the_morning_there() {
    on_a_trip(async |trip| {
        it_is("2027-03-03T12:00", LISBON);
        trip.arrive(LISBON).await;
        // Up at 4:00 in Lisbon, when it is still 22:00 the day before in Chicago.
        trip.slept("2027-03-04T23:00", "2027-03-05T04:00", LISBON)
            .await;
        it_is("2027-03-06T12:00", LISBON);
        for zone in [LISBON, CHICAGO] {
            let path = "/v1/health/facts?from=2027-03-04&to=2027-03-05";
            let facts = trip.get(zone, path).await;
            assert_eq!(facts["days"][0]["sleep"], Value::Null, "{zone}");
            assert_eq!(facts["days"][1]["sleep"]["asleepMin"], 300, "{zone}");
        }
    });
}
