//! The live timer against a server that stands in for PushWard's and does with a request what its
//! documentation says. Nothing here leaves this computer.

use std::path::PathBuf;

use axum::{
    Extension,
    body::{Body, to_bytes},
    extract::Request,
};
use serde_json::Value;
use tower::ServiceExt;
use uuid::Uuid;

use super::*;
use crate::auth::Caller;
use crate::places::tests::{CHICAGO, Trip, it_is, on_a_trip};
use crate::push::Push;
use crate::push::tests::{Workout, ask, time};

const KEY: &str = "hlk_0123456789abcdefghijklmnopqrstuv";
const GOBLET: &str = "goblet-squat";
const ROW: &str = "two-arm-kettlebell-row";
const APP: &str = "https://coach.example.ts.net";

#[derive(Default)]
struct There {
    /// The settings and content of the one activity, while it is there.
    settings: Option<Value>,
    content: Option<Value>,
    used: i64,
    limit: Option<i64>,
    permissions: Value,
    /// Answers this instead, and does nothing.
    answers: Option<(u16, Value)>,
    asked: Vec<String>,
    keys: BTreeSet<String>,
}

#[derive(Clone)]
struct PushWardThere {
    url: String,
    state: Arc<Mutex<There>>,
}

fn merge(into: &mut Value, patch: Value) {
    let Value::Object(patch) = patch else {
        *into = patch;
        return;
    };
    if !into.is_object() {
        *into = json!({});
    }
    for (name, value) in patch {
        if value.is_null() {
            into.as_object_mut().unwrap().remove(&name);
        } else {
            merge(&mut into[&name], value);
        }
    }
}

impl There {
    fn answer(&mut self, method: &str, path: &str, body: Value) -> (u16, Value) {
        self.asked.push(format!("{method} {path}"));
        if let Some(answer) = &self.answers {
            return answer.clone();
        }
        match (method, path) {
            ("GET", "/auth/me") => (
                200,
                json!({
                    "live_activity_updates_used": self.used,
                    "live_activity_updates_limit": self.limit,
                    "integration_key": { "permissions": self.permissions },
                }),
            ),
            ("POST", "/activities") => {
                assert_eq!(body["slug"], "coach-workout");
                self.settings = Some(body);
                (201, json!({}))
            }
            ("PATCH", "/activities/coach-workout") => {
                if self.settings.is_none() {
                    return (404, json!({}));
                }
                if self.limit.is_some_and(|limit| self.used >= limit) {
                    return (429, json!({ "code": "quota.exceeded" }));
                }
                assert_eq!(body["state"], "ongoing");
                self.used += 1;
                merge(
                    self.content.get_or_insert(Value::Null),
                    body["content"].clone(),
                );
                (200, json!({}))
            }
            ("DELETE", "/activities/coach-workout") => {
                self.content = None;
                match self.settings.take() {
                    Some(_) => (204, Value::Null),
                    None => (404, json!({})),
                }
            }
            _ => panic!("PushWard has no {method} {path}"),
        }
    }
}

impl PushWardThere {
    async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let there = Self {
            url: format!("http://{}", listener.local_addr().unwrap()),
            state: Arc::new(Mutex::new(There {
                limit: Some(250),
                permissions: json!({ "activities": "manage" }),
                ..There::default()
            })),
        };
        let own = there.clone();
        let app = Router::new().fallback(move |request: Request| async move {
            let (parts, body) = request.into_parts();
            let body = to_bytes(body, usize::MAX).await.unwrap();
            let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let mut state = own.state.lock().unwrap();
            let key = parts.headers["authorization"].to_str().unwrap();
            state.keys.insert(key.to_owned());
            let (status, body) = state.answer(parts.method.as_str(), parts.uri.path(), body);
            (StatusCode::from_u16(status).unwrap(), body.to_string())
        });
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        there
    }

    fn set(&self, change: impl FnOnce(&mut There)) {
        change(&mut self.state.lock().unwrap());
    }

    /// What was asked since the last call.
    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut self.state.lock().unwrap().asked)
    }

    fn content(&self) -> Option<Value> {
        self.state.lock().unwrap().content.clone()
    }

    /// The lock screen in one line: the texts, since when it counts, the rest, and a pause.
    fn shows(&self) -> String {
        let Some(shown) = self.content() else {
            return "nothing".to_owned();
        };
        let since = Timestamp::from_second(shown["start_date"].as_i64().unwrap()).unwrap();
        let since = &clock::written(since, clock::zone())[11..19];
        let mut line = shown["state"].as_str().unwrap().to_owned();
        if let Some(names) = shown["subtitle"].as_str() {
            line = format!("{line} · {names}");
        }
        line = format!("{line} since {since}");
        if let Some(goal) = shown["goal"].as_i64() {
            line = format!("{line} of {goal} s");
        }
        if shown["paused"] == true {
            line.push_str(", stands still");
        }
        line
    }
}

struct World<'a> {
    workout: Workout<'a>,
    timer: LiveTimer,
    there: PushWardThere,
    key_file: PathBuf,
}

impl Drop for World<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.key_file);
    }
}

impl<'a> World<'a> {
    async fn new(trip: &'a Trip) -> Self {
        let there = PushWardThere::start().await;
        let key_file = std::env::temp_dir().join(format!("coach-timer-{}", Uuid::new_v4()));
        let timer = LiveTimer::new(
            trip.db.clone(),
            KeySource::file(key_file.clone()),
            Arc::new(PushWard::new(Some(there.url.clone()))),
        );
        Self {
            workout: Workout::new(trip).await,
            timer,
            there,
            key_file,
        }
    }

    async fn connected(trip: &'a Trip) -> Self {
        let world = Self::new(trip).await;
        let (status, answer) = world.connect(KEY).await;
        assert_eq!(status, 201, "{answer}");
        world.there.asked();
        world
    }

    async fn ask(&self, method: &str, path: &str, body: Value) -> (u16, Value) {
        ask(routes(self.timer.clone()), method, path, body).await
    }

    async fn connect(&self, key: &str) -> (u16, Value) {
        let body = json!({ "key": key, "origin": APP });
        self.ask("PUT", "/", body).await
    }

    async fn state(&self) -> Value {
        self.ask("GET", "/", Value::Null).await.1["timer"].clone()
    }

    async fn turn(&self, on: bool) {
        let (status, _) = self.ask("PUT", "/on", json!({ "on": on })).await;
        assert_eq!(status, 204);
    }

    /// Looks, and answers what the lock screen shows then.
    async fn look(&self) -> String {
        self.timer.look().await.unwrap();
        self.there.shows()
    }

    /// Waits until the running timer shows this without being asked.
    async fn shows_by_itself(&self, start: &str) {
        for _ in 0..3000 {
            if self.there.shows().starts_with(start) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("still shows {:?}, not {start:?}", self.there.shows());
    }
    /// When it looks again by itself.
    async fn next(&self) -> Option<String> {
        let next = self.timer.look().await.unwrap()?;
        Some(clock::written(next, clock::zone())[11..19].to_owned())
    }
}

#[test]
fn it_follows_the_workout_and_ends_with_it() {
    on_a_trip(async |trip| {
        let world = World::connected(&trip).await;
        assert_eq!(
            world.look().await,
            "Set 1 of 3 · Goblet Squat since 15:30:00"
        );
        assert_eq!(
            world.there.asked(),
            [
                "GET /auth/me",
                "POST /activities",
                "PATCH /activities/coach-workout"
            ]
        );
        // All that ever leaves this computer about a workout.
        assert_eq!(
            world.there.content().unwrap(),
            json!({
                "template": "timer", "direction": "up", "start_date": 1_804_109_400,
                "paused": false, "state": "Set 1 of 3", "subtitle": "Goblet Squat",
                "icon": "dumbbell.fill",
                "tap_action": {
                    "url": "https://coach.example.ts.net/train/workout", "foreground": true
                },
            })
        );
        time("15:32");
        world.workout.log().await;
        let resting = "Set 2 of 3 · Goblet Squat since 15:32:00 of 60 s";
        assert_eq!(world.look().await, resting);
        assert_eq!(world.next().await.as_deref(), Some("15:38:00"));

        time("15:33:20");
        world
            .workout
            .act("PUT", "rest", json!({ "seconds": 90 }))
            .await;
        let longer = "Set 2 of 3 · Goblet Squat since 15:32:00 of 90 s";
        assert_eq!(world.look().await, longer);
        time("15:34");
        world.workout.act("POST", "pause", Value::Null).await;
        assert_eq!(
            world.look().await,
            "Paused · Goblet Squat since 15:32:00, stands still"
        );
        time("15:40");
        world.workout.act("POST", "go-on", Value::Null).await;
        assert_eq!(
            world.look().await,
            "Set 2 of 3 · Goblet Squat since 15:40:00"
        );
        world.workout.log().await;
        world.workout.log().await;
        assert_eq!(world.look().await, "All sets done since 15:40:00");
        world.workout.act("POST", "finish", Value::Null).await;
        assert_eq!(world.look().await, "nothing");
        assert_eq!(world.next().await, None);
        let state = world.state().await;
        assert_eq!((&state["used"], &state["limit"]), (&json!(6), &json!(250)));
    });
}

#[test]
fn only_what_makes_it_wrong_costs_an_update() {
    on_a_trip(async |trip| {
        let world = World::connected(&trip).await;
        world
            .workout
            .edit(json!({ "op": "add", "exerciseId": ROW, "sets": 3 }))
            .await;
        world
            .workout
            .edit(json!({ "op": "superset", "exerciseIds": [GOBLET, ROW] }))
            .await;
        world.look().await;
        world.there.asked();
        time("15:32");
        world.workout.log().await;
        world.look().await;
        assert!(world.there.asked().is_empty(), "inside a round");
        world.workout.log_move(ROW).await;
        world.look().await;
        assert_eq!(world.there.asked().len(), 1, "a round is one");
        time("15:33");
        world.workout.act("DELETE", "rest", Value::Null).await;
        world.workout.act("POST", "touch", Value::Null).await;
        world.look().await;
        assert!(world.there.asked().is_empty(), "Ready");
        world.workout.act("POST", "rest", json!({})).await;
        world.look().await;
        assert_eq!(world.there.asked().len(), 1, "a new rest");
    });
}

#[test]
fn it_never_stays_behind() {
    on_a_trip(async |trip| {
        let world = World::connected(&trip).await;
        // Should this computer be turned off now, it ends by itself, and leaves nothing.
        world.look().await;
        let settings = world.there.state.lock().unwrap().settings.clone().unwrap();
        assert_eq!(settings["stale_ttl"], 75 * 60);
        assert_eq!(settings["dismissal_ttl"], 0);

        // Paused by itself, and an hour later probably over.
        time("15:41");
        assert_eq!(
            world.look().await,
            "Paused · Goblet Squat since 15:30:00, stands still"
        );
        let left = world.next().await.unwrap();
        time(&left);
        assert!(world.look().await.starts_with("Paused"));
        time("16:50");
        assert_eq!(world.look().await, "nothing");
        // The owner comes back to it.
        world.workout.log().await;
        assert!(world.look().await.starts_with("Set 2 of 3"));
        world.workout.remove().await;
        assert_eq!(world.look().await, "nothing");

        // Turned off, and turned on again, in a workout.
        let workout = Workout::start(&trip).await;
        assert!(world.look().await.starts_with("Set 1 of 3"));
        world.turn(false).await;
        assert_eq!(world.look().await, "nothing");
        world.turn(true).await;
        assert!(world.look().await.starts_with("Set 1 of 3"));

        // The server stops before it could end it: the next one does.
        workout.act("POST", "finish", Value::Null).await;
        let next = LiveTimer::new(
            trip.db.clone(),
            KeySource::file(world.key_file.clone()),
            Arc::new(PushWard::new(Some(world.there.url.clone()))),
        );
        next.look().await.unwrap();
        assert_eq!(world.there.shows(), "nothing");
    });
}

#[test]
fn a_long_workout_without_changes_stays_and_a_lost_one_comes_back() {
    on_a_trip(async |trip| {
        let world = World::connected(&trip).await;
        let mut plan = trip.get(CHICAGO, "/v1/fitness/plan").await;
        plan["plan"]["pauseAfterMin"] = Value::Null;
        let mut body = plan["plan"].clone();
        body["version"] = plan["version"].clone();
        trip.send(CHICAGO, "PUT", "/v1/fitness/plan", body).await;
        world.look().await;
        world.there.asked();
        assert_eq!(world.next().await.as_deref(), Some("16:35:00"));
        time("16:35");
        world.look().await;
        assert_eq!(world.there.asked(), ["PATCH /activities/coach-workout"]);
        // PushWard doesn't have it any more.
        world.there.set(|there| {
            there.settings = None;
            there.content = None;
        });
        world.workout.log().await;
        world.look().await;
        assert!(world.look().await.starts_with("Set 2 of 3"));
    });
}

#[test]
fn a_failed_update_is_tried_again_only_while_it_matters() {
    on_a_trip(async |trip| {
        let world = World::connected(&trip).await;
        world.look().await;
        world.there.asked();
        world
            .there
            .set(|there| there.answers = Some((503, Value::Null)));
        time("15:32");
        // Logging is done before any of this is sent.
        world.workout.log().await;
        assert_eq!(world.next().await.as_deref(), Some("15:32:05"));
        assert_eq!(world.next().await.as_deref(), Some("15:32:05"));
        assert_eq!(world.there.asked().len(), 1, "it waits");
        assert_eq!(world.state().await["problem"], "failed");
        assert_eq!(world.state().await["used"], 1);
        time("15:32:05");
        assert_eq!(world.next().await.as_deref(), Some("15:32:20"));
        world.there.set(|there| there.answers = None);
        world.workout.log().await;
        time("15:32:20");
        // What is right by now, not what failed.
        assert!(world.look().await.starts_with("Set 3 of 3"));
        assert_eq!(world.state().await["problem"], Value::Null);

        // Not being able to end it isn't given up.
        world
            .there
            .set(|there| there.answers = Some((500, Value::Null)));
        world.workout.act("POST", "finish", Value::Null).await;
        world.look().await;
        world.there.set(|there| there.answers = None);
        time("15:33");
        assert_eq!(world.look().await, "nothing");
    });
}

#[test]
fn a_month_that_runs_low_shows_less_and_never_something_wrong() {
    on_a_trip(async |trip| {
        let world = World::connected(&trip).await;
        world.there.set(|there| there.used = 219);
        assert!(world.look().await.starts_with("Set 1 of 3"));
        time("15:32");
        world.workout.log().await;
        // 30 are left: from here only the workout's time.
        assert_eq!(world.look().await, "Workout since 15:30:00");
        world.there.asked();
        world.workout.log().await;
        world.look().await;
        assert!(world.there.asked().is_empty());
        time("15:33");
        world.workout.act("POST", "pause", Value::Null).await;
        assert_eq!(world.look().await, "Paused since 15:30:00, stands still");
        time("15:40");
        world.workout.act("POST", "go-on", Value::Null).await;
        assert_eq!(
            world.look().await,
            "Workout since 15:37:00",
            "no pause in it"
        );

        // Something else used up the rest: it ends rather than say something wrong.
        world.there.set(|there| there.used = 250);
        world.workout.act("POST", "pause", Value::Null).await;
        world.look().await;
        assert_eq!(world.look().await, "nothing");
        world.workout.act("POST", "go-on", Value::Null).await;
        assert_eq!(world.look().await, "nothing");
        let state = world.state().await;
        assert_eq!(state["used"], 250);
        assert_eq!(state["resetsOn"], "2027-04-01");

        // A new month.
        it_is("2027-04-01T09:00", CHICAGO);
        assert_eq!(world.state().await["used"], 0);
        world.there.set(|there| there.used = 0);
        world.workout.act("POST", "go-on", Value::Null).await;
        assert!(world.look().await.starts_with("Set 3 of 3"));
    });
}

#[test]
fn a_refused_key_stops_it_until_there_is_another() {
    on_a_trip(async |trip| {
        let world = World::connected(&trip).await;
        world.look().await;
        world
            .there
            .set(|there| there.answers = Some((401, Value::Null)));
        world.workout.log().await;
        world.look().await;
        assert_eq!(world.state().await["problem"], "refused");
        world.there.asked();
        world.workout.log().await;
        assert_eq!(world.next().await, None);
        assert!(world.there.asked().is_empty());

        world.there.set(|there| there.answers = None);
        let other = KEY.replace('0', "9");
        assert_eq!(world.connect(&other).await.0, 201);
        assert!(world.look().await.starts_with("Set 3 of 3"));
        let keys = world.there.state.lock().unwrap().keys.clone();
        assert_eq!(keys, [KEY, &*other].map(bearer).into());
    });
}

fn bearer(key: &str) -> String {
    format!("Bearer {key}")
}

#[test]
fn the_key_is_checked_sealed_and_never_shown() {
    on_a_trip(async |trip| {
        let world = World::new(&trip).await;
        assert_eq!(world.state().await, Value::Null);
        assert_eq!(world.next().await, None);
        for wrong in [
            "",
            "hlk_",
            "abc",
            "hlk_0123456789abcdef/../auth",
            "hlk_0123 56789abcdefg",
        ] {
            let (status, answer) = world.connect(wrong).await;
            assert_eq!(status, 422, "{wrong}: {answer}");
        }
        assert!(world.there.asked().is_empty(), "none of them left here");
        let elsewhere = json!({ "key": KEY, "origin": "http://coach.example.com" });
        assert_eq!(world.ask("PUT", "/", elsewhere).await.0, 422);
        assert_eq!(world.ask("PUT", "/on", json!({ "on": true })).await.0, 409);
        world.turn(false).await;

        world
            .there
            .set(|there| there.answers = Some((401, Value::Null)));
        assert_eq!(world.connect(KEY).await.0, 422);
        world
            .there
            .set(|there| there.answers = Some((500, Value::Null)));
        assert_eq!(world.connect(KEY).await.0, 502);
        world.there.set(|there| {
            there.answers = None;
            there.permissions = json!({ "activities": "update" });
        });
        assert_eq!(world.connect(KEY).await.0, 422);
        assert_eq!(world.state().await, Value::Null, "nothing was kept");

        world
            .there
            .set(|there| there.permissions = json!({ "activities": "manage" }));
        let (status, answer) = world.connect(&format!("  {KEY}\n")).await;
        assert_eq!(status, 201);
        assert!(!answer.to_string().contains("hlk_"));
        assert_eq!(
            world.state().await,
            json!({
                "on": true, "addedAt": "2027-03-03T21:30:00.000Z", "lastSentAt": null,
                "problem": null, "used": 0, "limit": 250, "simpleFrom": 30,
                "resetsOn": "2027-04-01"
            })
        );
        let row = trip.db.read(load).await.unwrap().unwrap();
        assert!(!row.key_sealed.contains(&KEY[4..]));

        // Removing it takes it off the lock screen first.
        world.look().await;
        assert_ne!(world.there.shows(), "nothing");
        assert_eq!(world.ask("DELETE", "/", Value::Null).await.0, 204);
        assert_eq!(world.there.shows(), "nothing");
        assert_eq!(world.state().await, Value::Null);

        // A paired device can't read or change it.
        let request = Request::builder().uri("/").body(Body::empty()).unwrap();
        let app = routes(world.timer.clone()).layer(Extension(Caller::Device("d".into())));
        assert_eq!(app.oneshot(request).await.unwrap().status(), 403);
    });
}

#[test]
fn a_browser_gets_notifications_or_the_phone_shows_the_timer() {
    on_a_trip(async |trip| {
        let world = World::connected(&trip).await;
        let service = "http://127.0.0.1:9";
        let push = Push::new(trip.db.clone(), "unused".into(), Some(service.to_owned()));
        // The curve's own base point, nobody's key.
        let browser = json!({
            "name": "phone", "origin": APP, "endpoint": format!("{service}/phone"),
            "keys": {
                "p256dh": "BGsX0fLhLEJH-Lzm5WOkQPJ3A32BLeszoPShOUXYmMKWT-NC4v4af5uO5-tKfA-eFivOM1drMV7Oy7ZAaDe_UfU",
                "auth": "AAAAAAAAAAAAAAAAAAAAAA"
            }
        });
        let on = async || {
            let routes = || crate::push::routes(push.clone());
            assert_eq!(ask(routes(), "POST", "/", browser.clone()).await.0, 201);
        };
        let browsers = async || {
            let list = ask(crate::push::routes(push.clone()), "GET", "/", Value::Null).await;
            list.1["devices"].as_array().unwrap().len()
        };
        world.look().await;
        on().await;
        assert_eq!(world.state().await["on"], false);
        assert_eq!(world.look().await, "nothing");
        world.turn(true).await;
        assert_eq!(browsers().await, 0);
        on().await;
        assert_eq!(world.connect(KEY).await.0, 201);
        assert_eq!(browsers().await, 0);
    });
}

#[test]
fn it_sends_by_itself_and_at_once_what_changed_together() {
    on_a_trip(async |trip| {
        let world = World::connected(&trip).await;
        world.timer.spawn();
        world.shows_by_itself("Set 1 of 3").await;
        tokio::time::sleep(SETTLE + Duration::from_millis(300)).await;
        world.there.asked();
        time("15:32");
        let began = std::time::Instant::now();
        world.workout.log().await;
        world.workout.log().await;
        let together = began.elapsed() < SETTLE;
        world.shows_by_itself("Set 3 of 3").await;
        // Nothing more follows once it is right.
        tokio::time::sleep(SETTLE + Duration::from_millis(300)).await;
        let asked = world.there.asked();
        // On a PC so busy that logging both took longer, they didn't change together.
        let most = if together { 1 } else { 2 };
        assert!((1..=most).contains(&asked.len()), "{asked:?}");
        assert!(
            asked
                .iter()
                .all(|asked| asked == "PATCH /activities/coach-workout"),
            "{asked:?}"
        );
    });
}

#[test]
fn nothing_goes_anywhere_but_to_pushward() {
    let real = PushWard::new(None);
    let other = PushWard::new(Some("https://evil.example".into()));
    assert_eq!(real.host(), "https://api.pushward.app");
    assert_eq!(other.host(), "https://api.pushward.app");
}
