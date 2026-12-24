//! The requests Apple's Shortcuts app makes, through the whole server: its headers, its text
//! columns and its plain-text answers.

use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use jiff::{SignedDuration, Timestamp};
use serde_json::Value;
use tower::ServiceExt;

use super::*;
use crate::Options;
use crate::auth::INTERNAL_TOKEN_HEADER;
use crate::storage::time_text;

const SECRET: &str = "web-and-server-secret";

struct World {
    app: Router,
    dir: std::path::PathBuf,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Unoptimized, building the whole app needs more stack than a test thread has.
fn on_a_big_stack<F: Future<Output = ()>>(test: impl FnOnce() -> F + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(test());
        })
        .unwrap()
        .join()
        .unwrap();
}

async fn world(name: &str) -> World {
    let dir = std::env::temp_dir().join(format!(
        "coach-health-{name}-{}-{}",
        std::process::id(),
        Timestamp::now().as_nanosecond()
    ));
    let app = crate::app(Options {
        db_path: dir.join("coach.sqlite3"),
        media_dir: dir.join("media"),
        internal_token: Some(SECRET.to_owned()),
        background: false,
    })
    .await
    .unwrap();
    World { app, dir }
}

impl World {
    async fn send(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Vec<u8>,
    ) -> (u16, String) {
        let mut request = Request::builder().method(method).uri(path);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request.body(Body::from(body)).unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status().as_u16();
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, String::from_utf8(bytes.to_vec()).unwrap())
    }

    async fn owner(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let headers = [
            (INTERNAL_TOKEN_HEADER, SECRET),
            ("content-type", "application/json"),
        ];
        let body = body.map(|body| body.to_string().into_bytes());
        let (status, text) = self
            .send(method, path, &headers, body.unwrap_or_default())
            .await;
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    async fn key(&self) -> String {
        let (status, body) = self.owner("POST", "/v1/devices/apple-health", None).await;
        assert_eq!(status, 201, "{body}");
        assert_eq!(body["device"]["platform"], "appleHealth");
        body["token"].as_str().unwrap().to_owned()
    }

    /// As it arrives from the phone through `tailscale serve`.
    async fn shortcut(&self, key: &str, method: &str, path: &str, body: &str) -> (u16, String) {
        let bearer = format!("Bearer {key}");
        let headers = [
            ("host", "coach.tail1234.ts.net"),
            ("x-forwarded-for", "100.64.0.9"),
            ("x-forwarded-proto", "https"),
            ("tailscale-user-login", "owner@example.com"),
            ("content-type", "application/json"),
            ("accept", "*/*"),
            ("accept-language", "en-US,en;q=0.9"),
            (
                "user-agent",
                "BackgroundShortcutRunner/4042 CFNetwork Darwin",
            ),
            ("authorization", &bearer),
        ];
        self.send(method, path, &headers, body.as_bytes().to_vec())
            .await
    }

    async fn post(&self, key: &str, body: &Value) -> (u16, String) {
        self.shortcut(key, "POST", "/v1/health/import", &body.to_string())
            .await
    }

    async fn weights(&self) -> Vec<Value> {
        let (_, list) = self.owner("GET", "/v1/body/weight", None).await;
        list["entries"].as_array().unwrap().clone()
    }
}

fn ago(hours: i64) -> Timestamp {
    Timestamp::now() - SignedDuration::from_hours(hours)
}

/// ISO 8601 with an offset, as Shortcuts formats a date.
fn phone_time(at: Timestamp) -> String {
    let zone = jiff::tz::TimeZone::fixed(jiff::tz::offset(1));
    at.to_zoned_datetime(zone)
        .strftime("%Y-%m-%dT%H:%M:%S%:z")
        .to_string()
}

fn weigh_ins(times: &[Timestamp], values: &str) -> Value {
    let column = |text: &str| vec![text; times.len()].join("\n");
    let starts: Vec<String> = times.iter().map(|at| phone_time(*at)).collect();
    json!({
        "Type": "Weight", "Value": values, "Unit": column("kg"),
        "Start": starts.join("\n"), "Source": column("Scale"),
    })
}

#[test]
fn weights_are_added_once_and_a_removed_one_stays_removed() {
    on_a_big_stack(|| async {
        let world = world("weight").await;
        let key = world.key().await;
        let times = [ago(2), ago(26)];
        let sent = weigh_ins(&times, "81.4\n81.19999999999999");
        let (status, said) = world.post(&key, &sent).await;
        assert_eq!((status, said.as_str()), (200, "2 weights added."));
        let entries = world.weights().await;
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0]["weightLb"], 179.5);
        assert_eq!(entries[0]["source"], "appleHealth");
        assert_eq!(entries[0]["deviceName"], "Scale");

        let (status, said) = world.post(&key, &sent).await;
        assert_eq!((status, said.as_str()), (200, "2 weights already there."));

        let path = format!("/v1/body/weight/{}", entries[0]["id"].as_str().unwrap());
        assert_eq!(world.owner("DELETE", &path, None).await.0, 204);
        let (status, said) = world.post(&key, &sent).await;
        assert_eq!(status, 200);
        assert_eq!(
            said,
            "1 weight already there. 1 weight you removed earlier left out."
        );
        assert_eq!(world.weights().await.len(), 1);

        // Corrected in Health: the same weigh-in, not another.
        let (_, said) = world.post(&key, &weigh_ins(&times[1..], "80.9")).await;
        assert_eq!(said, "1 weight updated.");
        let entries = world.weights().await;
        assert_eq!((entries.len(), &entries[0]["weightLb"]), (1, &json!(178.4)));
    });
}

#[test]
fn good_samples_land_and_unclear_ones_say_why() {
    on_a_big_stack(|| async {
        let world = world("refused").await;
        let key = world.key().await;
        let mut sent = weigh_ins(&[ago(1), ago(25)], "81.4\n1,234");
        let (status, said) = world.post(&key, &sent).await;
        assert_eq!(status, 200);
        assert_eq!(
            said,
            "1 weight added. 1 weight refused. Number 2: “1,234” could mean 1.234 or 1234."
        );
        sent["Start"] = json!("12/5/26, 7:02 AM\n12/4/26, 7:02 AM");
        let (status, said) = world.post(&key, &sent).await;
        assert_eq!(status, 422);
        assert!(
            said.contains("2 weights refused") && said.contains("ISO 8601"),
            "{said}"
        );
        assert_eq!(world.weights().await.len(), 1);

        let bearer = format!("Bearer {key}");
        let headers = [
            ("authorization", bearer.as_str()),
            ("accept", "application/json"),
        ];
        let body = sent.to_string().into_bytes();
        let (_, said) = world
            .send("POST", "/v1/health/import", &headers, body)
            .await;
        let said: Value = serde_json::from_str(&said).unwrap();
        assert_eq!(
            (&said["added"], &said["refused"][1]["item"]),
            (&json!(0), &json!(2))
        );
    });
}

#[test]
fn requests_that_cant_be_read_get_plain_words() {
    on_a_big_stack(|| async {
        let world = world("unread").await;
        let key = world.key().await;
        let path = "/v1/health/import";
        for (body, status, says) in [
            ("", 422, "Nothing was sent"),
            ("Type=Weight&Value=81.4", 422, "Request Body to JSON"),
            (r#"{"Type":"Steps"}"#, 422, "only Weight and Workout"),
            (&" ".repeat(MAX_BODY + 1), 413, "Lower the limit"),
        ] {
            let (answered, said) = world.shortcut(&key, "POST", path, body).await;
            assert_eq!(answered, status, "{said}");
            assert!(said.contains(says), "{said}");
        }
        let (status, said) = world.shortcut("wrong", "POST", path, "{}").await;
        assert_eq!(status, 401);
        assert!(
            said.starts_with("Personal Coach doesn't know this key."),
            "{said}"
        );
    });
}

#[test]
fn an_apple_health_key_reaches_nothing_else() {
    on_a_big_stack(|| async {
        let world = world("scope").await;
        let key = world.key().await;
        assert_eq!(
            world.shortcut(&key, "GET", "/v1/health/import", "").await.0,
            200
        );
        let (status, own) = world.shortcut(&key, "GET", "/v1/devices/self", "").await;
        assert_eq!(status, 200);
        assert!(own.contains("Apple Health key"));
        for (method, path) in [
            ("GET", "/v1/body/weight"),
            ("POST", "/v1/body/weight"),
            ("GET", "/v1/health/status"),
            ("GET", "/v1/health/received"),
            (
                "GET",
                "/v1/health/workouts?from=2026-12-01T00:00:00Z&to=2026-12-02T00:00:00Z",
            ),
            ("DELETE", "/v1/health/import"),
            ("POST", "/v1/health/import/"),
            ("GET", "//v1/body/weight"),
            ("GET", "/v1/health/import/../../body/weight"),
            ("DELETE", "/v1/devices/self"),
            ("GET", "/v1/devices"),
            ("POST", "/v1/devices/apple-health"),
            ("GET", "/v1/money/summary"),
            ("GET", "/v1/sync/changes"),
            ("GET", "/v1/nope"),
        ] {
            let (status, said) = world.shortcut(&key, method, path, "").await;
            assert_eq!(status, 403, "{method} {path}: {said}");
            assert!(said.contains("healthOnly"), "{said}");
        }
        // A pairing code can't make one, and removing it ends it.
        let (_, code) = world.owner("POST", "/v1/devices/pairing-code", None).await;
        let pair = json!({ "code": code["code"], "name": "x", "platform": "appleHealth" });
        assert_eq!(
            world.owner("POST", "/v1/devices/pair", Some(pair)).await.0,
            422
        );
        let (_, list) = world.owner("GET", "/v1/devices", None).await;
        let path = format!("/v1/devices/{}", list["devices"][0]["id"].as_str().unwrap());
        assert_eq!(world.owner("DELETE", &path, None).await.0, 204);
        assert_eq!(
            world.shortcut(&key, "GET", "/v1/health/import", "").await.0,
            401
        );
    });
}

#[test]
fn a_watch_workout_joins_the_train_session_it_covers() {
    on_a_big_stack(|| async {
        let world = world("workout").await;
        let key = world.key().await;
        // A session in Train, from now until its one set.
        let plan = json!({
            "version": 0, "goal": "muscleGrowth", "experience": "intermediate",
            "daysPerWeek": 3, "preferredDays": ["mon", "wed", "fri"], "sessionMinutes": 45,
            "splitMode": "automatic", "limitations": [], "exercisePrefs": {}, "units": "lb",
            "defaultRestSec": null, "includeWarmup": true,
            "locations": [{ "id": "home", "name": "Home", "isDefault": true, "equipment": [] }],
        });
        let (status, saved) = world.owner("PUT", "/v1/fitness/plan", Some(plan)).await;
        assert_eq!(status, 200, "{saved}");
        let start = json!({ "requestId": uuid::Uuid::new_v4() });
        let (status, session) = world
            .owner("POST", "/v1/fitness/plan/sessions", Some(start))
            .await;
        assert!(status < 300, "{session}");
        let id = session["id"].as_str().unwrap().to_owned();
        let set = json!({
            "requestId": uuid::Uuid::new_v4(), "exerciseId": "pushups",
            "reps": 8, "workoutSessionId": id,
        });
        let (status, logged) = world
            .owner("POST", "/v1/fitness/plan/sets", Some(set))
            .await;
        assert!(status < 300, "{logged}");
        let path = format!("/v1/fitness/plan/sessions/{id}/finish");
        let (status, done) = world.owner("POST", &path, Some(json!({}))).await;
        assert!(status < 300, "{done}");

        let minutes = SignedDuration::from_mins;
        let now = Timestamp::now();
        let workout = |id: &str, start: Timestamp, end: Timestamp| {
            json!({
                "type": "Workout", "id": id, "activity": "Traditional Strength Training",
                "start": phone_time(start), "end": phone_time(end),
                "kcal": 212.4, "bpm": "", "distance": "", "source": "Apple Watch",
            })
        };
        let gym = workout("GYM", now - minutes(30), now + minutes(3));
        let (status, said) = world.post(&key, &gym).await;
        assert_eq!((status, said.as_str()), (200, "1 workout added."));
        let earlier = workout("WALK", now - minutes(300), now - minutes(270));
        world.post(&key, &earlier).await;
        assert_eq!(world.post(&key, &gym).await.1, "1 workout already there.");

        let range = format!(
            "/v1/health/workouts?from={}&to={}",
            time_text(now - minutes(600)),
            time_text(now + minutes(5))
        );
        let (_, list) = world.owner("GET", &range, None).await;
        let list = list["workouts"].as_array().unwrap().clone();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0]["sessionId"], id.as_str());
        assert_eq!(list[1]["sessionId"], Value::Null);
        assert_eq!(list[0]["activeKcal"], 212);
        assert_eq!(list[0]["avgBpm"], Value::Null, "unknown, not zero");
        assert_eq!(list[0]["distanceM"], Value::Null);

        // The heart rate arrives later, and a copy without it doesn't erase it.
        let mut fuller = gym.clone();
        fuller["bpm"] = json!("118.2");
        assert_eq!(world.post(&key, &fuller).await.1, "1 workout updated.");
        assert_eq!(world.post(&key, &gym).await.1, "1 workout already there.");

        let path = format!("/v1/health/workouts/{}", list[0]["id"].as_str().unwrap());
        assert_eq!(world.owner("DELETE", &path, None).await.0, 204);
        assert_eq!(
            world.post(&key, &gym).await.1,
            "1 workout you removed earlier left out."
        );
        let (_, left) = world.owner("GET", &range, None).await;
        assert_eq!(left["workouts"].as_array().unwrap().len(), 1);
        let path = format!("{path}/restore");
        assert_eq!(world.owner("POST", &path, None).await.0, 204);
        let (_, back) = world.owner("GET", &range, None).await;
        assert_eq!(back["workouts"][0]["avgBpm"], 118);
    });
}

#[test]
fn settings_shows_the_latest_import_and_keeps_the_last_problem() {
    on_a_big_stack(|| async {
        let world = world("received").await;
        let key = world.key().await;
        let received = || world.owner("GET", "/v1/health/received", None);
        assert_eq!(received().await.1["received"], json!([]));

        let times = [ago(1), ago(25)];
        world.post(&key, &weigh_ins(&times, "81.4\n1,234")).await;
        world.post(&key, &weigh_ins(&times[..1], "81.4")).await;
        let (_, body) = received().await;
        let weight = &body["received"][0];
        assert_eq!(weight["kind"], "weight");
        assert_eq!(weight["sender"], "Apple Health key");
        assert_eq!(weight["answer"], "1 weight already there.");
        assert!(weight["problem"].as_str().unwrap().contains("1,234"));
        assert_eq!(weight["kept"], 1);
        assert!(weight["newestAt"].is_string() && weight["problemAt"].is_string());

        // A request nothing could be read from is a problem too.
        world.post(&key, &json!({ "type": "Workout" })).await;
        let (_, body) = received().await;
        assert_eq!(body["received"][1]["kept"], 0);
        assert_eq!(body["received"][1]["newestAt"], Value::Null);
        assert!(
            body["received"][1]["problem"]
                .as_str()
                .unwrap()
                .contains("“start”")
        );
    });
}
