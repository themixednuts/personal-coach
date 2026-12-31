//! The requests an iPhone makes, through the whole server: the pages Actually Free Health Data
//! sends, and a shortcut's text columns. Each with its own headers.

use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use jiff::{SignedDuration, Timestamp, ToSpan as _};
use serde_json::Value;
use tower::ServiceExt;

use super::*;
use crate::Options;
use crate::auth::INTERNAL_TOKEN_HEADER;
use crate::storage::time_text;

const SECRET: &str = "web-and-server-secret";

/// The whole server with the secret it shares with the web app.
pub(crate) struct World {
    app: Router,
    dir: std::path::PathBuf,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Unoptimized, building the whole app needs more stack than a test thread has.
pub(crate) fn on_a_big_stack<F: Future<Output = ()>>(test: impl FnOnce() -> F + Send + 'static) {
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

pub(crate) async fn world(name: &str) -> World {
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
        stand_ins: Default::default(),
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

    pub(crate) async fn owner(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> (u16, Value) {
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

    pub(crate) async fn key(&self) -> String {
        let (status, body) = self.owner("POST", "/v1/devices/apple-health", None).await;
        assert_eq!(status, 201, "{body}");
        assert_eq!(body["device"]["platform"], "appleHealth");
        body["token"].as_str().unwrap().to_owned()
    }

    /// As it arrives from the phone through `tailscale serve`.
    pub(crate) async fn shortcut(
        &self,
        key: &str,
        method: &str,
        path: &str,
        body: &str,
    ) -> (u16, String) {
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

    /// As Actually Free Health Data sends it, through `tailscale serve`.
    async fn app(&self, key: &str, body: &str) -> (u16, String) {
        let headers = [
            ("host", "coach.tail1234.ts.net"),
            ("x-forwarded-for", "100.64.0.9"),
            ("x-forwarded-proto", "https"),
            ("tailscale-user-login", "owner@example.com"),
            ("content-type", "application/json"),
            ("accept", "*/*"),
            ("accept-encoding", "gzip, deflate, br"),
            ("user-agent", "ActuallyFreeHealthData/1.0.0 (1)"),
            ("authorization", key),
        ];
        self.send(
            "POST",
            "/v1/health/import",
            &headers,
            body.as_bytes().to_vec(),
        )
        .await
    }

    /// What Settings copies for the app's Authorization header.
    async fn header(&self) -> String {
        format!("Bearer {}", self.key().await)
    }

    async fn page(&self, key: &str, page: &Value) -> String {
        let (status, said) = self.app(key, &page.to_string()).await;
        assert_eq!(status, 200, "{said}");
        said
    }

    async fn workouts(&self) -> Vec<Value> {
        let range = format!(
            "/v1/health/workouts?from={}&to={}",
            time_text(ago(24 * 60)),
            time_text(ago(-1))
        );
        let (_, list) = self.owner("GET", &range, None).await;
        list["workouts"].as_array().unwrap().clone()
    }

    /// The database itself, for what no answer shows.
    fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.dir.join("coach.sqlite3")).unwrap()
    }

    async fn received(&self) -> Value {
        self.owner("GET", "/v1/health/received", None).await.1
    }

    async fn remove(&self, path: &str, row: &Value) {
        let path = format!("{path}/{}", row["id"].as_str().unwrap());
        assert_eq!(self.owner("DELETE", &path, None).await.0, 204);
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
            (&said["added"], &said["refused"][1]["which"]),
            (&json!(0), &json!("Number 2"))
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
            (&" ".repeat(MAX_BODY + 1), 413, "lower the limit"),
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

impl World {
    async fn plan(&self) {
        let plan = json!({
            "version": 0, "goal": "muscleGrowth", "experience": "intermediate",
            "daysPerWeek": 3, "preferredDays": ["mon", "wed", "fri"], "sessionMinutes": 45,
            "splitMode": "automatic", "limitations": [], "exercisePrefs": {}, "units": "lb",
            "defaultRestSec": null, "includeWarmup": true,
            "locations": [{ "id": "home", "name": "Home", "isDefault": true, "equipment": [] }],
        });
        let (status, saved) = self.owner("PUT", "/v1/fitness/plan", Some(plan)).await;
        assert_eq!(status, 200, "{saved}");
    }

    /// A workout started now.
    async fn start(&self) -> Value {
        let start = json!({ "requestId": uuid::Uuid::new_v4() });
        let (status, session) = self
            .owner("POST", "/v1/fitness/plan/sessions", Some(start))
            .await;
        assert!(status < 300, "{session}");
        session
    }

    /// A finished session in Train, from now until its one set. Answers with its id.
    async fn train(&self) -> String {
        self.plan().await;
        let id = self.start().await["id"].as_str().unwrap().to_owned();
        self.finish(&id).await;
        id
    }

    /// With one set.
    async fn finish(&self, id: &str) {
        let set = json!({
            "requestId": uuid::Uuid::new_v4(), "exerciseId": "pushups",
            "reps": 8, "workoutSessionId": id,
        });
        let (status, logged) = self.owner("POST", "/v1/fitness/plan/sets", Some(set)).await;
        assert!(status < 300, "{logged}");
        let path = format!("/v1/fitness/plan/sessions/{id}/finish");
        let (status, done) = self.owner("POST", &path, Some(json!({}))).await;
        assert!(status < 300, "{done}");
    }
}

#[test]
fn one_workout_ever_says_that_the_watch_can_record_it() {
    on_a_big_stack(|| async {
        for (name, source, recorded, says) in [
            ("tip-watch", Some("Apple Watch"), None, true),
            ("tip-strap", Some("Chest strap"), None, false),
            ("tip-none", None, None, false),
            ("tip-walks", Some("Apple Watch"), Some("Walking"), true),
            (
                "tip-known",
                Some("Apple Watch"),
                Some("Traditional Strength Training"),
                false,
            ),
        ] {
            let world = world(name).await;
            let key = world.header().await;
            if let Some(source) = source {
                let mut one = beat(1);
                one["source"] = json!(source);
                let page = app_metric("heart_rate", "count/min", vec![one]);
                world.page(&key, &page).await;
            }
            if let Some(activity) = recorded {
                let mut page = app_workout("W", ago(50), ago(49));
                page["workouts"][0]["type"] = json!(activity);
                assert_eq!(world.page(&key, &page).await, "1 workout added.");
            }
            world.plan().await;
            let first = world.start().await;
            assert_eq!(first["workout"]["watchTip"], says, "{name}");
            world.finish(first["id"].as_str().unwrap()).await;
            let second = world.start().await;
            assert_eq!(second["workout"]["watchTip"], false, "{name}");
        }
    });
}

#[test]
fn a_watch_workout_joins_the_train_session_it_covers() {
    on_a_big_stack(|| async {
        let world = world("workout").await;
        let key = world.key().await;
        let id = world.train().await;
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
        assert_eq!(weight["oldestAt"], weight["newestAt"]);
        assert!(weight["newestAt"].is_string() && weight["problemAt"].is_string());

        // A request nothing could be read from is a problem too.
        world.post(&key, &json!({ "type": "Workout" })).await;
        let (_, body) = received().await;
        assert_eq!(body["received"][1]["newestAt"], Value::Null);
        assert!(
            body["received"][1]["problem"]
                .as_str()
                .unwrap()
                .contains("“start”")
        );
    });
}

// ---- Actually Free Health Data ----

fn page() -> Value {
    json!({
        "schema": "open-health-export/v1", "exportedAt": time_text(Timestamp::now()),
        "app": { "name": "Actually Free Health Data", "version": "1.0.0 (1)" },
        "workouts": [], "metrics": [], "sleep": [], "deleted": [],
    })
}

/// Whole seconds in UTC, as the app writes them.
fn app_time(at: Timestamp) -> String {
    at.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn app_weights(samples: &[(&str, Timestamp, f64)]) -> Value {
    let data: Vec<Value> = samples
        .iter()
        .map(
            |(id, at, kg)| json!({ "id": id, "date": app_time(*at), "qty": kg, "source": "Scale" }),
        )
        .collect();
    let mut page = page();
    page["metrics"] = json!([{ "name": "weight_body_mass", "units": "kg", "data": data }]);
    page
}

fn app_workout(id: &str, start: Timestamp, end: Timestamp) -> Value {
    let mut page = page();
    page["workouts"] = json!([{
        "id": id, "type": "Traditional Strength Training", "durationMin": 33,
        "start": app_time(start), "end": app_time(end),
        "activeKcal": 212.4, "avgHr": 118.2, "maxHr": 161, "source": "Apple Watch",
    }]);
    page
}

fn gone(kind: &str, ids: &[&str]) -> Value {
    let mut page = page();
    page["deleted"] = ids
        .iter()
        .map(|id| json!({ "type": kind, "id": id }))
        .collect();
    page
}

const WEIGHT: &str = "weight_body_mass";

#[test]
fn the_apps_test_and_its_own_sample_page() {
    on_a_big_stack(|| async {
        let world = world("app-sample").await;
        let key = world.header().await;
        let mut test = page();
        test["test"] = json!(true);
        assert!(world.page(&key, &test).await.starts_with("Test received."));
        let received = world.received().await;
        assert_eq!(received["received"], json!([]));
        assert_eq!(received["test"]["sender"], "Apple Health key");

        // The field in the app already says "Bearer ", so the copied value may land after it.
        let twice = format!("Bearer {key}");
        assert_eq!(world.app(&twice, &test.to_string()).await.0, 200);

        let sample = include_str!("../../../../coach-core/src/health_import/sample-payload.json");
        let (status, said) = world.app(&key, sample).await;
        assert_eq!(
            (status, said.as_str()),
            (
                200,
                "1 workout added. 1 sleep reading added. 1 heart rate reading added. \
                 1 step reading added."
            )
        );
        let received = world.received().await;
        let kinds: Vec<_> = received["received"]
            .as_array()
            .unwrap()
            .iter()
            .map(|one| (one["kind"].as_str().unwrap(), one["sendAgain"].clone()))
            .collect();
        let fine = json!(false);
        assert_eq!(
            kinds,
            [
                ("workout", fine.clone()),
                ("sleep_analysis", fine.clone()),
                ("heart_rate", fine.clone()),
                ("step_count", fine)
            ]
        );
        assert_eq!(received["later"], json!([]));
        assert_eq!(
            received["received"][2]["newestAt"],
            "2026-12-14T14:58:03.000Z"
        );
        assert_eq!(
            world.app(&key, sample).await.1,
            "1 workout already there. 1 sleep reading already there. \
             1 heart rate reading already there. 1 step reading already there."
        );
    });
}

#[test]
fn a_page_sent_again_doubles_nothing_and_a_bad_record_costs_only_itself() {
    on_a_big_stack(|| async {
        let world = world("app-pages").await;
        let key = world.header().await;
        let ids: Vec<String> = (0..60).map(|n| format!("W-{n}")).collect();
        let all: Vec<(&str, Timestamp, f64)> = ids
            .iter()
            .zip(1i32..)
            .map(|(id, n)| {
                (
                    id.as_str(),
                    ago(i64::from(n) * 24),
                    80.0 + f64::from(n) / 10.0,
                )
            })
            .collect();
        // The newest page first, and one whose answer never reached the phone.
        for pages in [&all[40..], &all[..20], &all[..20], &all[20..40]] {
            world.page(&key, &app_weights(pages)).await;
        }
        assert_eq!(world.weights().await.len(), 60);
        assert_eq!(
            world.page(&key, &app_weights(&all)).await,
            "60 weights already there."
        );

        // An error would hold back this page and every later one, so it is a success.
        let mut odd = app_weights(&[("N-1", ago(5), 81.0), ("N-2", ago(6), 9000.0)]);
        odd["metrics"][0]["data"]
            .as_array_mut()
            .unwrap()
            .push(Value::Null);
        let said = world.page(&key, &odd).await;
        assert!(
            said.starts_with("1 weight added. 2 weights refused."),
            "{said}"
        );
        assert_eq!(world.weights().await.len(), 61);
        let only_bad = app_weights(&[("N-3", ago(6), 0.0)]);
        world.page(&key, &only_bad).await;
        world.page(&key, &app_weights(&all[..1])).await;
        let problem = world.received().await["received"][0]["problem"].clone();
        assert!(
            problem.as_str().unwrap().contains("0 kg isn't"),
            "{problem}"
        );
    });
}

#[test]
fn what_cant_be_stored_yet_is_an_error_so_the_app_keeps_it() {
    on_a_big_stack(|| async {
        let world = world("app-errors").await;
        let key = world.header().await;
        let whole = app_weights(&[("E-1", ago(5), 81.0)]).to_string();
        let newer = whole.replace("export/v1", "export/v2");
        for (body, status, says) in [
            (newer.as_str(), 422, "update Personal Coach"),
            (&whole[..whole.len() - 9], 422, "isn't JSON"),
            ("", 422, "Nothing was sent"),
        ] {
            let (answered, said) = world.app(&key, body).await;
            assert_eq!(answered, status, "{said}");
            assert!(said.contains(says), "{said}");
            assert!(said.chars().count() <= 200, "the app shows 200: {said}");
        }
        let (status, said) = world.app("Bearer removed", &whole).await;
        assert_eq!(status, 401);
        assert!(said.contains("Settings > Apple Health"), "{said}");
        assert!(world.weights().await.is_empty());
        world
            .page(&key, &serde_json::from_str(&whole).unwrap())
            .await;
        assert_eq!(world.weights().await.len(), 1);
    });
}

#[test]
fn a_weight_deleted_in_apple_health_goes_and_a_late_copy_stays_out() {
    on_a_big_stack(|| async {
        let world = world("app-deleted").await;
        let key = world.header().await;
        let by_hand = json!({ "requestId": uuid::Uuid::new_v4(), "weightLb": 179.5 });
        assert_eq!(
            world
                .owner("POST", "/v1/body/weight", Some(by_hand))
                .await
                .0,
            201
        );

        // Two apps wrote the same weigh-in: it shows once, until both copies are deleted.
        let at = ago(30);
        world
            .page(&key, &app_weights(&[("A", at, 81.4), ("B", at, 81.4)]))
            .await;
        assert_eq!(world.weights().await.len(), 2);
        assert_eq!(
            world.page(&key, &gone(WEIGHT, &["a"])).await,
            "Nothing to change."
        );
        assert_eq!(world.weights().await.len(), 2);
        let said = world.page(&key, &gone(WEIGHT, &["B"])).await;
        assert_eq!(said, "1 weight removed: deleted in Apple Health.");
        assert_eq!(
            world.page(&key, &gone(WEIGHT, &["B"])).await,
            "Nothing to change."
        );
        let left = world.weights().await;
        assert_eq!((left.len(), &left[0]["source"]), (1, &json!("manual")));

        // The deletion overtook the page with the weight, or that page is sent again.
        assert_eq!(
            world.page(&key, &gone(WEIGHT, &["C"])).await,
            "Nothing to change."
        );
        for id in ["B", "C"] {
            let said = world.page(&key, &app_weights(&[(id, at, 81.4)])).await;
            assert_eq!(said, "1 weight left out: deleted in Apple Health.");
        }
        // Corrected in Apple Health: the old one is deleted and a new one written.
        world.page(&key, &app_weights(&[("D", at, 81.4)])).await;
        let mut corrected = app_weights(&[("E", at, 80.9)]);
        corrected["deleted"] = json!([{ "type": WEIGHT, "id": "D" }]);
        world.page(&key, &corrected).await;
        let left = world.weights().await;
        assert_eq!((left.len(), &left[1]["weightLb"]), (2, &json!(178.4)));
    });
}

#[test]
fn what_the_owner_removed_stays_removed_whatever_apple_health_says() {
    on_a_big_stack(|| async {
        let world = world("app-removed").await;
        let key = world.header().await;
        let at = ago(30);
        world.page(&key, &app_weights(&[("A", at, 81.4)])).await;
        world
            .remove("/v1/body/weight", &world.weights().await[0])
            .await;
        // Sent again, deleted there, and written there once more.
        let again = "1 weight you removed earlier left out.";
        assert_eq!(
            world.page(&key, &app_weights(&[("A", at, 81.4)])).await,
            again
        );
        assert_eq!(
            world.page(&key, &gone(WEIGHT, &["A"])).await,
            "Nothing to change."
        );
        assert_eq!(
            world.page(&key, &app_weights(&[("B", at, 81.4)])).await,
            again
        );
        assert!(world.weights().await.is_empty());

        let run = app_workout("R", ago(30), ago(29));
        world.page(&key, &run).await;
        world
            .remove("/v1/health/workouts", &world.workouts().await[0])
            .await;
        let again = "1 workout you removed earlier left out.";
        assert_eq!(world.page(&key, &run).await, again);
        assert_eq!(
            world.page(&key, &gone("workouts", &["R"])).await,
            "Nothing to change."
        );
        assert_eq!(
            world.page(&key, &run).await,
            "1 workout left out: deleted in Apple Health."
        );
        assert!(world.workouts().await.is_empty());
    });
}

#[test]
fn a_weight_that_came_both_ways_is_one() {
    on_a_big_stack(|| async {
        let world = world("app-both").await;
        let (shortcut, key) = (world.key().await, world.header().await);
        // Pounds and kilograms round to neighbouring tenths: 81.397 kg is 179.45 lb.
        let mut in_pounds = weigh_ins(&[ago(2)], "179.45");
        in_pounds["Unit"] = json!("lb");
        let times = [ago(2), ago(26), ago(50)];
        world.post(&shortcut, &in_pounds).await;
        world.post(&shortcut, &weigh_ins(&times[1..2], "82")).await;
        let from_app = app_weights(&[
            ("A", times[0], 81.397),
            ("B", times[1], 82.0),
            ("C", times[2], 83.0),
        ]);
        world.page(&key, &from_app).await;
        assert_eq!(world.weights().await.len(), 3);
        world.post(&shortcut, &in_pounds).await;
        let said = world
            .post(&shortcut, &weigh_ins(&times[1..], "82\n83"))
            .await
            .1;
        assert_eq!(said, "2 weights already there.");
        assert_eq!(world.weights().await.len(), 3);
        // Now that the app has named it, a deletion finds the one Shortcuts sent.
        world.page(&key, &gone(WEIGHT, &["B"])).await;
        assert_eq!(world.weights().await.len(), 2);

        // A workout has the same identifier either way, and only the app knows the maximum.
        let run = json!({
            "type": "Workout", "id": "run-1", "activity": "Running", "source": "Apple Watch",
            "start": phone_time(ago(5)), "end": phone_time(ago(4)), "bpm": "118.2",
        });
        world.post(&shortcut, &run).await;
        let same = app_workout("RUN-1", ago(5), ago(4));
        assert_eq!(world.page(&key, &same).await, "1 workout updated.");
        let list = world.workouts().await;
        assert_eq!((list.len(), &list[0]["maxBpm"]), (1, &json!(161)));
        world.post(&shortcut, &run).await;
        assert_eq!(world.workouts().await[0]["maxBpm"], 161);
    });
}

#[test]
fn deleting_the_watchs_workout_leaves_the_session_and_its_sets() {
    on_a_big_stack(|| async {
        let world = world("app-session").await;
        let key = world.header().await;
        let id = world.train().await;
        let minutes = SignedDuration::from_mins;
        let now = Timestamp::now();
        let gym = app_workout("GYM", now - minutes(30), now + minutes(3));
        world.page(&key, &gym).await;
        assert_eq!(world.workouts().await[0]["sessionId"], id.as_str());
        let sets = "/v1/fitness/plan/sets?exerciseId=pushups";
        let before = world.owner("GET", sets, None).await;
        assert_eq!(before.0, 200);
        let said = world.page(&key, &gone("workouts", &["GYM"])).await;
        assert_eq!(said, "1 workout removed: deleted in Apple Health.");
        assert!(world.workouts().await.is_empty());
        assert_eq!(world.owner("GET", sets, None).await, before);
        assert!(before.1.to_string().contains("pushups"), "{}", before.1);
    });
}

#[test]
fn a_route_is_never_written_down() {
    on_a_big_stack(|| async {
        let world = world("app-route").await;
        let key = world.header().await;
        let mut run = app_workout("RUN", ago(5), ago(4));
        run["workouts"][0]["route"] = (0..3000)
            .map(|n| json!({ "t": app_time(ago(5)), "lat": 12.345_678, "lon": -98.765_432, "alt": n }))
            .collect();
        assert_eq!(world.page(&key, &run).await, "1 workout added.");
        // A page that also has something to complain about.
        run["workouts"][0]["id"] = json!("RUN-2");
        run["workouts"][0]["maxHr"] = json!("high");
        world.page(&key, &run).await;
        let mut files = 0;
        for entry in std::fs::read_dir(&world.dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_file() {
                files += 1;
                let bytes = std::fs::read(&path).unwrap();
                for part in [&b"12.345"[..], b"98.765", b"\"lat\"", b"route"] {
                    assert!(!bytes.windows(part.len()).any(|at| at == part), "{path:?}");
                }
            }
        }
        assert!(files > 0);
    });
}

fn uuid(n: usize) -> String {
    format!("5E3B7F42-0000-4000-8000-{n:012}")
}

fn app_metric(name: &str, units: &str, data: Vec<Value>) -> Value {
    let mut page = page();
    page["metrics"] = json!([{ "name": name, "units": units, "data": data }]);
    page
}

fn beat(n: usize) -> Value {
    json!({ "id": uuid(n), "date": app_time(ago(n as i64 / 60 + 1)), "qty": 60 + n % 40, "source": "Apple Watch" })
}

/// The owner's first month: sleep and heart from the watch with days missing, and no workout,
/// weight or logged set. The plan asks only after short nights, and never fills a gap.
#[test]
fn a_month_of_health_data_alone_changes_no_workout() {
    on_a_big_stack(|| async {
        for (name, short) in [("month", false), ("short-nights", true)] {
            let world = world(name).await;
            let gym = json!({
                "id": "home", "name": "Home", "isDefault": true,
                "equipment": ["kettlebell", "pullUpBar", "yogaMat"], "without": [],
                "sizes": { "kettlebells": [{ "weight": 35, "unit": "lb", "count": 1 }] },
            });
            let (_, mut plan) = world.owner("GET", "/v1/fitness/plan", None).await;
            plan["locations"] = json!([gym]);
            plan["daysPerWeek"] = json!(3);
            plan["sessionMinutes"] = json!(20);
            let (status, said) = world.owner("PUT", "/v1/fitness/plan", Some(plan)).await;
            assert!(status < 300, "{said}");
            let today = async || {
                let (status, workout) = world.owner("GET", "/v1/fitness/plan/today", None).await;
                assert_eq!(status, 200, "{workout}");
                workout
            };
            let before = today().await;

            let key = world.header().await;
            let mut all = page();
            let mut nights = Vec::new();
            let mut days: [Vec<Value>; 3] = Default::default();
            for day in 0..30_i64 {
                // Off the wrist: no night and no readings on these.
                if [6, 7, 13, 20].contains(&day) {
                    continue;
                }
                // Asleep from midnight on the owner's own clock.
                let zone = crate::clock::zone();
                let night = crate::clock::today().saturating_sub(day.days());
                let midnight = night.to_zoned_datetime(zone).unwrap().timestamp();
                let at = |hours: i64| midnight + SignedDuration::from_hours(hours);
                let hours = if short && day < 4 { 4 } else { 7 };
                let id = |kind: i64| uuid((kind * 1000 + day) as usize);
                if at(hours) < Timestamp::now() {
                    nights.push(json!({ "id": id(1), "start": app_time(at(0)), "end": app_time(at(hours)), "stage": "core" }));
                }
                if at(0) < Timestamp::now() {
                    for (nth, value) in [(0, 52 + day % 5), (1, 45 + day % 9), (2, 6000 + day * 50)]
                    {
                        days[nth].push(json!({ "id": id(2 + nth as i64), "date": app_time(at(0)), "qty": value, "source": "Apple Watch" }));
                    }
                }
            }
            all["sleep"] = json!(nights);
            let [resting, hrv, steps] = days;
            all["metrics"] = json!([
                { "name": "resting_heart_rate", "units": "count/min", "data": resting },
                { "name": "heart_rate_variability", "units": "ms", "data": hrv },
                { "name": "step_count", "units": "count", "data": steps },
            ]);
            world.page(&key, &all).await;

            let after = today().await;
            // What to do is the same either way: a question changes nothing.
            assert_eq!(after["exercises"], before["exercises"], "{name}");
            let asks: Vec<&Value> = after["changes"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|change| change["kind"] == "lessToday")
                .collect();
            assert_eq!(asks.len(), usize::from(short), "{name}: {asks:?}");
            for ask in asks {
                assert_eq!(ask["applied"], false);
                assert!(
                    ask["text"].as_str().unwrap().contains("7 h 0 min is usual"),
                    "{ask}"
                );
            }
            let (_, progress) = world.owner("GET", "/v1/fitness/plan/progress", None).await;
            assert_eq!(progress["cardioMinutes"], Value::Null, "{progress}");
            assert_eq!(progress["weight"], Value::Null);
            assert_eq!(progress["exercises"], json!([]));
        }
    });
}

/// Two workouts with three minutes from one set to the next, and heart rate in the last one.
#[test]
fn the_plan_learns_how_long_workouts_take_and_shows_their_heart_rate() {
    on_a_big_stack(|| async {
        let world = world("pace").await;
        let (_, mut plan) = world.owner("GET", "/v1/fitness/plan", None).await;
        plan["locations"] = json!([{
            "id": "home", "name": "Home", "isDefault": true,
            "equipment": ["kettlebell", "pullUpBar", "yogaMat"], "without": [],
            "sizes": { "kettlebells": [{ "weight": 35, "unit": "lb", "count": 1 }] },
        }]);
        plan["daysPerWeek"] = json!(3);
        plan["sessionMinutes"] = json!(20);
        let (status, said) = world.owner("PUT", "/v1/fitness/plan", Some(plan)).await;
        assert!(status < 300, "{said}");
        let basis = async |id: &str| {
            let (status, basis) = world.owner("GET", "/v1/fitness/plan/basis", None).await;
            assert_eq!(status, 200, "{basis}");
            let looks = basis["looks"].as_array().unwrap().iter();
            looks.clone().find(|look| look["id"] == id).unwrap().clone()
        };
        let sessions = "/v1/fitness/plan/sessions";
        let mut last_start = Timestamp::now();
        for (nth, days) in [4_i64, 2].into_iter().enumerate() {
            assert_eq!(basis("pace").await["found"], Value::Null, "after {nth}");
            let ask = json!({ "requestId": uuid::Uuid::new_v4() });
            let (_, session) = world.owner("POST", sessions, Some(ask)).await;
            let id = session["id"].as_str().unwrap().to_owned();
            let start = Timestamp::now() - SignedDuration::from_hours(days * 24);
            let text =
                |second: i64| crate::storage::time_text(start + SignedDuration::from_secs(second));
            let mut done = 0;
            for exercise in session["workout"]["exercises"].as_array().unwrap() {
                let hold = exercise["prescription"]["kind"] == "seconds";
                for _ in 0..2 {
                    let set = uuid::Uuid::new_v4().to_string();
                    let mut body = json!({
                        "requestId": set, "exerciseId": exercise["exerciseId"], "workoutSessionId": id
                    });
                    body[if hold { "durationSec" } else { "reps" }] = json!(10);
                    let weighted = session["workout"]["weighted"].as_array().unwrap();
                    if weighted.contains(&exercise["exerciseId"]) {
                        body["loadLb"] = json!(35);
                    }
                    let (status, said) = world
                        .owner("POST", "/v1/fitness/plan/sets", Some(body))
                        .await;
                    assert!(status < 300, "{said}");
                    done += 1;
                    world
                        .db()
                        .execute(
                            "UPDATE training_set SET performed_at = ?1 WHERE request_id = ?2",
                            [
                                crate::plan::sql_time(
                                    start + SignedDuration::from_secs(180 + done * 180),
                                ),
                                set,
                            ],
                        )
                        .unwrap();
                }
            }
            assert!(done >= 5, "{done} sets");
            let (status, said) = world
                .owner("POST", &format!("{sessions}/{id}/finish"), None)
                .await;
            assert_eq!(status, 200, "{said}");
            world
                .db()
                .execute(
                    "UPDATE workout_session SET started_at = ?1, finished_at = ?2 WHERE id = ?3",
                    [text(0), text(200 + done * 180), id],
                )
                .unwrap();
            last_start = start;
        }

        let pace = basis("pace").await;
        assert!(
            pace["found"].as_str().unwrap().contains("times as long"),
            "{pace}"
        );
        let (_, today) = world.owner("GET", "/v1/fitness/plan/today", None).await;
        let of = |today: &Value| {
            let changes = today["changes"].as_array().unwrap().iter();
            changes
                .clone()
                .find(|one| one["kind"] == "pace")
                .unwrap()
                .clone()
        };
        let sets = |today: &Value| -> u64 {
            let all = today["exercises"].as_array().unwrap().iter();
            all.map(|one| one["sets"].as_u64().unwrap()).sum()
        };
        let change = of(&today);
        assert_eq!(
            (&change["applied"], &pace["now"][0]),
            (&json!(true), &change["text"])
        );
        assert!(today["estimatedMinutes"].as_u64().unwrap() <= 20);
        let no = json!({ "key": change["key"], "answer": "refused" });
        world
            .owner("PUT", "/v1/fitness/plan/answers", Some(no))
            .await;
        let (_, as_before) = world.owner("GET", "/v1/fitness/plan/today", None).await;
        assert_eq!(of(&as_before)["applied"], false);
        assert!(sets(&as_before) > sets(&today));

        assert_eq!(basis("heart").await["found"], Value::Null);
        let key = world.header().await;
        let beats = [(-60, 200), (60, 71), (600, 140), (900, 118)].map(|(second, rate)| {
            let at = last_start + SignedDuration::from_secs(second);
            json!({ "id": uuid::Uuid::new_v4(), "date": app_time(at), "qty": rate, "source": "Apple Watch" })
        });
        world
            .page(&key, &app_metric("heart_rate", "count/min", beats.to_vec()))
            .await;
        let heart = basis("heart").await;
        let found = heart["found"].as_str().unwrap();
        assert!(
            found.contains("71 to 140 beats a minute, from 3 readings"),
            "{found}"
        );
        assert_eq!(
            (&heart["uses"], &heart["now"]),
            (&json!("nothing"), &json!([]))
        );
    });
}

#[test]
fn every_kind_is_kept_once_and_goes_when_apple_health_deletes_it() {
    on_a_big_stack(|| async {
        let world = world("app-kinds").await;
        let key = world.header().await;
        for (name, units, noun) in [
            ("heart_rate", "count/min", "heart rate reading"),
            (
                "resting_heart_rate",
                "count/min",
                "resting heart rate reading",
            ),
            (
                "heart_rate_variability",
                "ms",
                "heart rate variability reading",
            ),
            ("step_count", "count", "step reading"),
            ("active_energy", "kcal", "active energy reading"),
            ("apple_exercise_time", "min", "exercise reading"),
        ] {
            // More than one statement holds, and one that was sent twice.
            let beats = app_metric(name, units, (0..2500).map(beat).collect());
            assert_eq!(
                world.page(&key, &beats).await,
                format!("2500 {noun}s added.")
            );
            assert_eq!(
                world.page(&key, &beats).await,
                format!("2500 {noun}s already there.")
            );
            let ids: Vec<String> = (0..1200).map(uuid).collect();
            let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
            let said = world.page(&key, &gone(name, &ids)).await;
            assert_eq!(
                said,
                format!("1200 {noun}s removed: deleted in Apple Health.")
            );
            assert_eq!(
                world.page(&key, &gone(name, &ids)).await,
                "Nothing to change."
            );
            // A page that was on its way when they were deleted.
            assert_eq!(
                world.page(&key, &beats).await,
                format!(
                    "1300 {noun}s already there. 1200 {noun}s left out: deleted in Apple Health."
                )
            );
            // The next kind has the same identifiers, which Apple Health never does.
            world
                .db()
                .execute("DELETE FROM health_deleted", [])
                .unwrap();
        }
        let sleep = |n: usize, stage: &str| json!({ "id": uuid(n), "start": app_time(ago(9)), "end": app_time(ago(8)), "stage": stage });
        let mut night = page();
        night["sleep"] = json!([sleep(1, "core"), sleep(2, "deep"), sleep(3, "a later word")]);
        assert_eq!(world.page(&key, &night).await, "3 sleep readings added.");
        assert_eq!(
            world.page(&key, &night).await,
            "3 sleep readings already there."
        );
        let said = world.page(&key, &gone("sleep_analysis", &[&uuid(2)])).await;
        assert_eq!(said, "1 sleep reading removed: deleted in Apple Health.");

        let db = world.db();
        let count = |sql: &str| db.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap();
        assert_eq!(count("SELECT count(*) FROM health_reading"), 6 * 1300);
        assert_eq!(count("SELECT count(*) FROM health_sleep"), 2);
        assert_eq!(count("SELECT count(*) FROM health_source"), 1);
    });
}

#[test]
fn a_kind_from_a_later_app_waits_and_holds_nothing_back() {
    on_a_big_stack(|| async {
        let world = world("app-later").await;
        let key = world.header().await;
        let mut both = app_weights(&[("A", ago(2), 81.4)]);
        both["metrics"].as_array_mut().unwrap().push(json!({
            "name": "vo2_max", "units": "mL/kg/min", "data": [
                { "id": uuid(1), "date": app_time(ago(3)), "qty": 41.2, "lat": 12.345_678 },
                { "date": app_time(ago(4)), "qty": 41.1 },
            ],
        }));
        for said in ["1 weight added.", "1 weight already there."] {
            assert_eq!(
                world.page(&key, &both).await,
                format!(
                    "{said} vo2_max is new to Personal Coach, so it's kept until an update can use it."
                )
            );
        }
        let later = world.received().await["later"].clone();
        assert_eq!(
            (later.as_array().unwrap().len(), &later[0]["kind"]),
            (1, &json!("vo2_max"))
        );
        let held = || -> Vec<(String, String)> {
            world
                .db()
                .prepare("SELECT units, record FROM health_held")
                .unwrap()
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        assert_eq!(held().len(), 2);
        assert!(held().iter().all(|(units, record)| {
            units == "mL/kg/min" && record.contains("\"qty\":41.") && !record.contains("lat")
        }));
        world.page(&key, &gone("vo2_max", &[&uuid(1)])).await;
        assert_eq!(held().len(), 1);
    });
}

#[test]
fn what_was_dropped_before_is_asked_for_until_it_comes_again() {
    on_a_big_stack(|| async {
        let world = world("app-dropped").await;
        let key = world.header().await;
        world
            .page(&key, &app_metric("heart_rate", "count/min", vec![beat(1)]))
            .await;
        world
            .db()
            .execute("UPDATE health_receipt SET dropped_until = received_at", [])
            .unwrap();
        let send_again = async || world.received().await["received"][0]["sendAgain"].clone();
        assert_eq!(send_again().await, true);
        // What is new since doesn't fill the gap.
        world
            .page(&key, &app_metric("heart_rate", "count/min", vec![beat(2)]))
            .await;
        assert_eq!(send_again().await, true);
        world
            .page(
                &key,
                &app_metric("heart_rate", "count/min", vec![beat(60 * 24 * 20)]),
            )
            .await;
        assert_eq!(send_again().await, false);
    });
}

#[test]
fn what_arrives_becomes_the_facts_of_each_day() {
    on_a_big_stack(|| async {
        let zone = jiff::tz::TimeZone::get("America/Chicago").unwrap();
        let now = "2026-12-20T18:00:00Z".parse().unwrap();
        crate::clock::held::set(Some((now, zone)));
        let world = world("app-facts").await;
        let key = world.header().await;
        let facts = async |days: usize| {
            let (status, facts) = world
                .owner("GET", &format!("/v1/health/facts?days={days}"), None)
                .await;
            assert_eq!(status, 200, "{facts}");
            facts
        };
        let empty = facts(3).await;
        let days: Vec<_> = empty["days"].as_array().unwrap().iter().collect();
        assert_eq!(days.len(), 3);
        assert_eq!(days[2]["day"], "2026-12-20");
        assert!(
            days.iter()
                .all(|day| day["steps"].is_null() && day["sleep"].is_null())
        );
        assert!(empty["usual"]["steps"].is_null());

        let beat = |n: usize, at: &str, qty: u32| json!({ "id": uuid(n), "date": at, "qty": qty, "source": "Watch" });
        world
            .page(
                &key,
                &app_metric(
                    "heart_rate",
                    "count/min",
                    vec![
                        beat(1, "2026-12-19T16:00:00Z", 60),
                        beat(2, "2026-12-20T16:00:00Z", 80),
                    ],
                ),
            )
            .await;
        // Two devices on the same walk, at 23:00 of the 18th where the owner lives.
        let steps = |n: usize, at: &str, end: &str, qty: u32, source: &str| json!({ "id": uuid(n), "date": at, "end": end, "qty": qty, "source": source });
        world
            .page(
                &key,
                &app_metric(
                    "step_count",
                    "count",
                    vec![
                        steps(
                            3,
                            "2026-12-19T05:00:00Z",
                            "2026-12-19T05:10:00Z",
                            900,
                            "Watch",
                        ),
                        steps(
                            4,
                            "2026-12-19T05:00:00Z",
                            "2026-12-19T05:10:00Z",
                            1000,
                            "iPhone",
                        ),
                        steps(
                            5,
                            "2026-12-19T15:00:00Z",
                            "2026-12-19T15:10:00Z",
                            700,
                            "Watch",
                        ),
                        steps(
                            6,
                            "2026-12-19T15:05:00Z",
                            "2026-12-19T15:15:00Z",
                            600,
                            "iPhone",
                        ),
                        steps(
                            7,
                            "2026-12-20T15:00:00Z",
                            "2026-12-20T15:10:00Z",
                            50,
                            "Watch",
                        ),
                    ],
                ),
            )
            .await;
        let mut night = page();
        night["sleep"] = json!([
            { "id": uuid(8), "start": "2026-12-20T05:00:00Z", "end": "2026-12-20T12:00:00Z", "stage": "core", "source": "Watch" },
            { "id": uuid(9), "start": "2026-12-20T04:30:00Z", "end": "2026-12-20T13:00:00Z", "stage": "inBed", "source": "iPhone" },
        ]);
        world.page(&key, &night).await;
        let found = facts(3).await;
        let row = |day: usize| {
            let day = &found["days"][day];
            (day["steps"].clone(), day["partial"].clone())
        };
        // Nobody wore the Watch on the 18th, as far as is known: the phone counted more.
        assert_eq!(row(0), (json!(1000), json!(false)));
        assert_eq!(row(1), (json!(700 + 300), json!(false)));
        assert_eq!(row(2), (json!(50), json!(true)));
        assert_eq!(found["days"][2]["sleep"]["asleepMin"], 420);
        assert_eq!(
            found["days"][1]["heartRate"],
            json!({ "lowest": 60, "average": 60, "highest": 60 })
        );

        // What Apple Health deletes is gone from the day too.
        world.page(&key, &gone("step_count", &[&uuid(6)])).await;
        assert_eq!(facts(3).await["days"][1]["steps"], 700);
        for days in ["0", "401", "many"] {
            let path = format!("/v1/health/facts?days={days}");
            assert!(world.owner("GET", &path, None).await.0 >= 400);
        }
        crate::clock::held::set(None);
    });
}

#[test]
fn history_that_is_still_coming_is_said_to_be() {
    on_a_big_stack(|| async {
        let world = world("app-history").await;
        let key = world.header().await;
        let days = |from: usize, count: usize| {
            let beats = (from..from + count)
                .map(|n| {
                    json!({
                        "id": uuid(n), "date": app_time(ago((400 - n as i64) * 24)),
                        "qty": 55, "source": "Watch",
                    })
                })
                .collect();
            app_metric("resting_heart_rate", "count/min", beats)
        };
        let progress = async || {
            let row = world.received().await["received"][0]["arrivedUpTo"].clone();
            row.as_str().map(str::to_owned)
        };
        let facts = async || {
            world
                .owner("GET", "/v1/health/facts?days=250", None)
                .await
                .1
        };
        let days_ago = |at: Option<String>| {
            let at: Timestamp = at.unwrap().parse().unwrap();
            Timestamp::now().duration_since(at).as_hours() / 24
        };
        // The newest days were here before the owner sent everything again.
        world.page(&key, &days(370, 31)).await;
        assert_eq!(progress().await, None);
        assert_eq!(facts().await["usual"]["restingBpm"]["days"], 28);

        world.page(&key, &days(0, 100)).await;
        assert_eq!(days_ago(progress().await), 400);
        world.page(&key, &days(100, 100)).await;
        assert_eq!(days_ago(progress().await), 300);
        let found = facts().await;
        assert!(found["usual"]["restingBpm"].is_null(), "{}", found["usual"]);
        let waits = |day: &Value| {
            let unfinished = day["unfinished"].as_array().unwrap();
            unfinished.contains(&json!("resting_heart_rate"))
        };
        let list = found["days"].as_array().unwrap();
        assert!(list[1..].iter().all(waits));
        // A page of what is here already says nothing about what follows.
        world.page(&key, &days(100, 100)).await;
        assert!(progress().await.is_some());
        // Fewer than asked for: that was the last.
        world.page(&key, &days(200, 170)).await;
        assert_eq!(progress().await, None);
        assert_eq!(facts().await["usual"]["restingBpm"]["days"], 28);

        // A shortcut has no pages.
        let weights = (0..50).map(|_| "81").collect::<Vec<_>>().join("\n");
        let (_, _) = world
            .post(&key[7..], &json!({ "type": "Weight", "value": weights }))
            .await;
        let received = world.received().await;
        let rows = received["received"].as_array().unwrap();
        assert!(rows.iter().all(|row| row["arrivedUpTo"].is_null()));
    });
}

#[test]
fn a_kind_that_went_quiet_is_marked_and_the_others_are_not() {
    on_a_big_stack(|| async {
        let world = world("app-quiet").await;
        let key = world.header().await;
        let hourly = |name: &str, units: &str| {
            let data = (0..24 * 9 + 1)
                .map(|n| {
                    json!({ "id": uuid(n), "date": app_time(ago(n as i64)), "qty": 60, "source": "Watch" })
                })
                .collect();
            app_metric(name, units, data)
        };
        world.page(&key, &hourly("heart_rate", "count/min")).await;
        world.page(&key, &hourly("step_count", "count")).await;
        let quiet = async || {
            let received = world.received().await;
            let rows = received["received"].as_array().unwrap().clone();
            let quiet: Vec<String> = rows
                .iter()
                .filter(|row| row["quiet"] == true)
                .map(|row| row["kind"].as_str().unwrap().to_owned())
                .collect();
            quiet
        };
        assert!(quiet().await.is_empty());
        let zone = jiff::tz::TimeZone::UTC;
        let later = |hours: i64| Timestamp::now() + SignedDuration::from_hours(hours);
        crate::clock::held::set(Some((later(23), zone.clone())));
        assert!(quiet().await.is_empty());
        crate::clock::held::set(Some((later(26), zone)));
        assert_eq!(quiet().await, ["heart_rate", "step_count"]);
        // Anything of that kind ends it.
        let page = app_metric("heart_rate", "count/min", vec![beat(5000)]);
        world.page(&key, &page).await;
        assert_eq!(quiet().await, ["step_count"]);
        crate::clock::held::set(None);
    });
}

#[test]
fn facts_of_any_days_name_who_recorded_them() {
    on_a_big_stack(|| async {
        let zone = jiff::tz::TimeZone::UTC;
        let now = "2026-12-20T18:00:00Z".parse().unwrap();
        crate::clock::held::set(Some((now, zone)));
        let world = world("app-days").await;
        let key = world.header().await;
        let steps = |n: usize, source: &str| json!({ "id": uuid(n), "date": "2026-12-10T10:00:00Z", "end": "2026-12-10T10:10:00Z", "qty": 500, "source": source });
        let page = app_metric(
            "step_count",
            "count",
            vec![steps(1, "Watch"), steps(2, "iPhone"), steps(3, "Watch")],
        );
        world.page(&key, &page).await;
        let ask = async |query: &str| {
            world
                .owner("GET", &format!("/v1/health/facts?{query}"), None)
                .await
        };
        let (status, found) = ask("from=2026-12-09&to=2026-12-11").await;
        assert_eq!(status, 200);
        assert_eq!(found["days"].as_array().unwrap().len(), 3);
        assert_eq!(found["days"][1]["steps"], 1000);
        assert_eq!(
            found["recorders"],
            json!([
                { "kind": "step_count", "name": "Watch" },
                { "kind": "step_count", "name": "iPhone" }
            ])
        );
        for query in [
            "from=2026-12-11&to=2026-12-09",
            "from=2026-12-09&to=2026-12-21",
            "from=2025-01-01&to=2026-12-20",
            "from=2026-12-09",
            "days=3&from=2026-12-09&to=2026-12-11",
        ] {
            assert_eq!(ask(query).await.0, 422, "{query}");
        }
        crate::clock::held::set(None);
    });
}

#[test]
fn notes_for_a_doctor_are_kept_once_and_can_come_back() {
    on_a_big_stack(|| async {
        let world = world("notes").await;
        let note = |id: usize, kind: &str, text: &str, day: Value| json!({ "requestId": uuid(id).to_lowercase(), "kind": kind, "text": text, "day": day });
        let add = async |body: Value| world.owner("POST", "/v1/health/notes", Some(body)).await.0;
        assert_eq!(
            add(note(1, "note", "Pretend headache", json!("2026-01-05"))).await,
            201
        );
        assert_eq!(
            add(note(1, "note", "Pretend headache", json!("2026-01-05"))).await,
            201
        );
        assert_eq!(
            add(note(2, "question", " Pretend question? ", Value::Null)).await,
            201
        );
        for (text, day) in [
            ("  ", Value::Null),
            (&*"x".repeat(1001), Value::Null),
            ("x", json!("2999-01-01")),
        ] {
            assert_eq!(add(note(3, "note", text, day)).await, 422);
        }
        let texts = async || -> Vec<String> {
            let (_, found) = world.owner("GET", "/v1/health/notes", None).await;
            let notes = found["notes"].as_array().unwrap();
            notes
                .iter()
                .map(|note| note["text"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(texts().await, ["Pretend question?", "Pretend headache"]);
        let path = format!("/v1/health/notes/{}", uuid(1).to_lowercase());
        assert_eq!(world.owner("DELETE", &path, None).await.0, 204);
        assert_eq!(texts().await, ["Pretend question?"]);
        assert_eq!(
            world
                .owner("POST", &format!("{path}/restore"), None)
                .await
                .0,
            204
        );
        assert_eq!(texts().await.len(), 2);
        assert_eq!(
            world.owner("DELETE", "/v1/health/notes/none", None).await.0,
            404
        );
    });
}
