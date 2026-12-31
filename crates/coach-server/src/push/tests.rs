//! Notifications against a push service that stands in for a real one: it reads what it gets as a
//! browser would. Nothing here leaves this computer.

use std::path::PathBuf;

use aes_gcm::{Aes128Gcm, Key, KeyInit, Nonce, aead::Aead};
use axum::{
    Extension,
    body::{Body, Bytes, to_bytes},
    extract::Request,
    http::HeaderMap,
};
use hkdf::Hkdf;
use p256::{
    PublicKey, SecretKey,
    ecdsa::{Signature, VerifyingKey, signature::Verifier},
    elliptic_curve::sec1::ToSec1Point,
};
use serde_json::Value;
use sha2::Sha256;
use tower::ServiceExt;
use uuid::Uuid;

use super::*;
use crate::auth::Caller;
use crate::places::tests::{CHICAGO, Trip, it_is, on_a_trip};

const GOBLET: &str = "goblet-squat";
const AUTH: [u8; 16] = [9; 16];
const APP: &str = "https://coach.example.ts.net";

type Post = (String, HeaderMap, Bytes);

/// A push service and the browsers subscribed with it.
#[derive(Clone)]
struct PushService {
    url: String,
    got: Arc<Mutex<Vec<Post>>>,
    status: Arc<Mutex<u16>>,
}

impl PushService {
    async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let service = Self {
            url: format!("http://{}", listener.local_addr().unwrap()),
            got: Arc::default(),
            status: Arc::new(Mutex::new(201)),
        };
        let own = service.clone();
        let app = Router::new().fallback(move |request: Request| async move {
            let (parts, body) = request.into_parts();
            let body = to_bytes(body, usize::MAX).await.unwrap();
            let post = (parts.uri.path().to_owned(), parts.headers, body);
            own.got.lock().unwrap().push(post);
            let status = StatusCode::from_u16(*own.status.lock().unwrap()).unwrap();
            (status, r#"{"reason":"BadJwtToken"}"#)
        });
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        service
    }

    fn answers(&self, status: u16) {
        *self.status.lock().unwrap() = status;
    }

    fn got(&self) -> Vec<Post> {
        std::mem::take(&mut *self.got.lock().unwrap())
    }

    /// The titles and texts of what came since the last call.
    fn said(&self) -> Vec<(String, String)> {
        let text = |value: &Value| value.as_str().unwrap().to_owned();
        let read = self.got().into_iter().map(|(_, _, body)| {
            let shown = &decrypt(&body)["notification"];
            (text(&shown["title"]), text(&shown["body"]))
        });
        read.collect()
    }
}

fn browser() -> SecretKey {
    SecretKey::from_slice(&[5; 32]).unwrap()
}

/// What a browser does with a message, written from RFC 8188 and RFC 8291 rather than with the
/// crate that made it.
fn decrypt(body: &[u8]) -> Value {
    let (salt, rest) = body.split_at(16);
    let (_, rest) = rest.split_at(4);
    let (server, sealed) = rest[1..].split_at(rest[0].into());
    let theirs = PublicKey::from_sec1_bytes(server).unwrap();
    let mine = browser();
    let shared = p256::ecdh::diffie_hellman(mine.to_nonzero_scalar(), theirs.as_affine());
    let derive = |salt: &[u8], secret: &[u8], info: &[u8], length: usize| {
        let mut out = vec![0; length];
        Hkdf::<Sha256>::new(Some(salt), secret)
            .expand(info, &mut out)
            .unwrap();
        out
    };
    let own = mine.public_key().to_sec1_point(false);
    let info = [b"WebPush: info\0", own.as_bytes(), server].concat();
    let secret = derive(&AUTH, shared.raw_secret_bytes(), &info, 32);
    let key = derive(salt, &secret, b"Content-Encoding: aes128gcm\0", 16);
    let nonce = derive(salt, &secret, b"Content-Encoding: nonce\0", 12);
    let cipher = Aes128Gcm::new(&Key::<Aes128Gcm>::try_from(&key[..]).unwrap());
    let nonce = Nonce::try_from(&nonce[..]).unwrap();
    let plain = cipher.decrypt(&nonce, sealed).unwrap();
    let (last, text) = plain.split_last().unwrap();
    assert_eq!(*last, 2, "one record, without padding");
    serde_json::from_slice(text).unwrap()
}

/// A workout on March 3 with one move of three sets, started at 15:30, whose rest is 60 seconds
/// long.
pub(crate) struct Workout<'a> {
    pub trip: &'a Trip,
    path: String,
}

impl<'a> Workout<'a> {
    pub async fn new(trip: &'a Trip) -> Self {
        let plan = json!({
            "version": 0, "sessionMinutes": 30, "includeWarmup": false, "defaultRestSec": 60,
            "locations": [{
                "id": "home", "name": "Home", "isDefault": true, "equipment": ["kettlebell"]
            }]
        });
        trip.send(CHICAGO, "PUT", "/v1/fitness/plan", plan).await;
        time("15:30");
        Self::start(trip).await
    }

    pub async fn start(trip: &'a Trip) -> Self {
        let sessions = "/v1/fitness/plan/sessions";
        let start = json!({ "requestId": Uuid::new_v4() });
        let session = trip.send(CHICAGO, "POST", sessions, start).await;
        let path = format!("{sessions}/{}", session["id"].as_str().unwrap());
        let workout = Self { trip, path };
        let there = session["workout"]["exercises"].as_array().unwrap();
        for one in there {
            let id = &one["exerciseId"];
            let remove = json!({ "op": "remove", "exerciseId": id });
            workout.edit(remove).await;
        }
        let add = json!({ "op": "add", "exerciseId": GOBLET, "sets": 3 });
        workout.edit(add).await;
        workout
    }

    pub async fn edit(&self, mut op: Value) {
        let now = self.trip.get(CHICAGO, &self.path).await;
        op["version"] = now["version"].clone();
        self.trip.send(CHICAGO, "PATCH", &self.path, op).await;
    }

    pub async fn act(&self, method: &str, what: &str, body: Value) {
        let path = format!("{}/{what}", self.path);
        self.trip.send(CHICAGO, method, &path, body).await;
    }

    pub async fn log(&self) {
        self.log_move(GOBLET).await;
    }

    pub async fn log_move(&self, id: &str) {
        let set = json!({
            "requestId": Uuid::new_v4(), "exerciseId": id, "reps": 10, "loadLb": 20
        });
        self.act("POST", "sets", json!({ "sets": [set] })).await;
    }

    pub async fn remove(&self) {
        self.trip
            .send(CHICAGO, "DELETE", &self.path, Value::Null)
            .await;
    }
}

/// Asks one module's routes as the owner.
pub(crate) async fn ask(routes: Router, method: &str, path: &str, body: Value) -> (u16, Value) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let app = routes.layer(Extension(Caller::Owner));
    let answer = app.oneshot(request).await.unwrap();
    let status = answer.status().as_u16();
    let bytes = to_bytes(answer.into_body(), usize::MAX).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

struct World<'a> {
    workout: Workout<'a>,
    push: Push,
    service: PushService,
    key_file: PathBuf,
}

impl Drop for World<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.key_file);
    }
}

pub(crate) fn time(clock: &str) {
    it_is(&format!("2027-03-03T{clock}"), CHICAGO);
}

impl<'a> World<'a> {
    async fn new(trip: &'a Trip) -> Self {
        let service = PushService::start().await;
        let key_file = std::env::temp_dir().join(format!("coach-push-{}", Uuid::new_v4()));
        let push = Push::new(trip.db.clone(), key_file.clone(), Some(service.url.clone()));
        Self {
            workout: Workout::new(trip).await,
            push,
            service,
            key_file,
        }
    }

    async fn act(&self, method: &str, what: &str, body: Value) {
        self.workout.act(method, what, body).await;
    }

    async fn log(&self) {
        self.workout.log().await;
    }

    async fn ask(&self, method: &str, path: &str, body: Value) -> (u16, Value) {
        ask(routes(self.push.clone()), method, path, body).await
    }

    fn subscription(&self, name: &str) -> Value {
        let key = browser().public_key().to_sec1_point(false);
        json!({
            "name": name, "origin": APP, "endpoint": format!("{}/{name}", self.service.url),
            "keys": {
                "p256dh": URL_SAFE_NO_PAD.encode(key.as_bytes()),
                "auth": URL_SAFE_NO_PAD.encode(AUTH),
            }
        })
    }

    async fn subscribe(&self, name: &str) -> String {
        let (status, _) = self.ask("POST", "/key", Value::Null).await;
        assert_eq!(status, 200);
        let (status, answer) = self.ask("POST", "/", self.subscription(name)).await;
        assert_eq!(status, 201, "{answer}");
        answer["id"].as_str().unwrap().to_owned()
    }

    async fn shows(&self, id: &str, visible: bool) {
        let path = format!("/{id}/screen");
        let (status, _) = self.ask("PUT", &path, json!({ "visible": visible })).await;
        assert_eq!(status, 204);
    }

    async fn devices(&self) -> Vec<Value> {
        let (_, answer) = self.ask("GET", "/", Value::Null).await;
        answer["devices"].as_array().unwrap().clone()
    }

    async fn tell(&self) -> Option<String> {
        let next = self.push.tell().await.unwrap()?;
        Some(clock::written(next, clock::zone())[11..19].to_owned())
    }
}

fn rest_over(set: u8) -> Vec<(String, String)> {
    vec![(
        "Suggested rest is over".to_owned(),
        format!("Set {set} of 3 · Goblet Squat"),
    )]
}

fn paused() -> Vec<(String, String)> {
    vec![(
        "Workout paused".to_owned(),
        "Set 2 of 3 · Goblet Squat".to_owned(),
    )]
}

#[test]
fn a_rest_that_is_over_is_sent_once_encrypted_and_signed() {
    on_a_trip(async |trip| {
        let world = World::new(&trip).await;
        world.subscribe("phone").await;
        time("15:32");
        world.log().await;
        assert_eq!(world.tell().await.as_deref(), Some("15:33:00"));
        time("15:32:59");
        world.tell().await;
        assert!(world.service.got().is_empty(), "not before its time");

        time("15:33:02");
        // The pause that would come next: the rest and five minutes after the set.
        assert_eq!(world.tell().await.as_deref(), Some("15:38:00"));
        let got = world.service.got();
        assert_eq!(got.len(), 1);
        let (path, headers, body) = &got[0];
        assert_eq!(path, "/phone");
        let header = |name: &str| headers[name].to_str().unwrap();
        assert_eq!(header("content-encoding"), "aes128gcm");
        assert_eq!((header("ttl"), header("urgency")), ("28", "high"));
        assert_eq!(header("topic"), "workout");
        let readable = |text: &str| body.windows(text.len()).any(|part| part == text.as_bytes());
        assert!(!readable("Goblet") && !readable("rest"));
        assert_eq!(
            decrypt(body),
            json!({
                "web_push": 8030,
                "mutable": true,
                "notification": {
                    "title": "Suggested rest is over",
                    "body": "Set 2 of 3 · Goblet Squat",
                    "lang": "en",
                    "tag": "workout",
                    "navigate": "https://coach.example.ts.net/train/workout",
                    "mutable": true,
                }
            })
        );

        let signed = header("authorization").strip_prefix("vapid t=").unwrap();
        let (token, key) = signed.split_once(", k=").unwrap();
        let (_, public) = world.ask("POST", "/key", Value::Null).await;
        assert_eq!(public["key"], key);
        let (text, signature) = token.rsplit_once('.').unwrap();
        let bytes = |text: &str| URL_SAFE_NO_PAD.decode(text).unwrap();
        VerifyingKey::from_sec1_bytes(&bytes(key))
            .unwrap()
            .verify(
                text.as_bytes(),
                &Signature::from_slice(&bytes(signature)).unwrap(),
            )
            .unwrap();
        let claims = text.split_once('.').unwrap().1;
        let claims: Value = serde_json::from_slice(&bytes(claims)).unwrap();
        assert_eq!(claims["aud"], world.service.url);
        assert_eq!(
            claims["sub"],
            "https://github.com/themixednuts/personal-coach"
        );
        let lasts = claims["exp"].as_i64().unwrap() - clock::now().as_second();
        assert_eq!(lasts, 12 * 60 * 60);

        // Not again, also not when the rest is made longer and passes its new length.
        world.tell().await;
        world.act("PUT", "rest", json!({ "seconds": 90 })).await;
        time("15:33:31");
        world.tell().await;
        assert!(world.service.got().is_empty());
        // The next rest is another one.
        world.log().await;
        time("15:35:01");
        world.tell().await;
        assert_eq!(world.service.said(), rest_over(3));
    });
}

#[test]
fn nothing_is_sent_once_the_rest_no_longer_matters() {
    on_a_trip(async |trip| {
        let world = World::new(&trip).await;
        world.subscribe("phone").await;
        time("15:32");
        world.log().await;
        time("15:32:40");
        world.act("DELETE", "rest", Value::Null).await;
        time("15:33");
        world.tell().await;
        assert!(world.service.got().is_empty(), "after Ready");

        world.log().await;
        time("15:33:50");
        // The next set: what counts is the rest after it.
        world.log().await;
        time("15:34:00");
        world.tell().await;
        assert!(world.service.got().is_empty(), "after the next set");

        world.act("POST", "rest", json!({})).await;
        world.act("POST", "pause", Value::Null).await;
        time("15:35");
        assert_eq!(world.tell().await, None);
        time("15:45");
        assert_eq!(world.tell().await, None);
        assert!(world.service.got().is_empty(), "after the owner's pause");

        world.act("POST", "rest", json!({})).await;
        world.act("POST", "finish", Value::Null).await;
        time("15:46");
        assert_eq!(world.tell().await, None);
        assert!(world.service.got().is_empty(), "after Finish");
    });
}

#[test]
fn one_that_is_late_is_never_sent() {
    on_a_trip(async |trip| {
        let world = World::new(&trip).await;
        world.subscribe("phone").await;
        time("15:32");
        world.log().await;
        // The computer was asleep.
        time("15:33:31");
        world.tell().await;
        // And after the pause, too: that one is an hour old.
        time("16:40");
        assert_eq!(world.tell().await, None);
        assert!(world.service.got().is_empty());
    });
}

#[test]
fn a_browser_that_shows_the_workout_gets_nothing_then_or_later() {
    on_a_trip(async |trip| {
        let world = World::new(&trip).await;
        let phone = world.subscribe("phone").await;
        world.subscribe("computer").await;
        time("15:32");
        world.log().await;
        time("15:32:52");
        world.shows(&phone, true).await;
        time("15:33");
        world.tell().await;
        let got: Vec<String> = world.service.got().into_iter().map(|post| post.0).collect();
        assert_eq!(got, ["/computer"], "each browser speaks for itself");
        world.shows(&phone, false).await;
        world.tell().await;
        assert!(world.service.got().is_empty());

        // Locked just before its time.
        world.log().await;
        time("15:33:55");
        world.shows(&phone, true).await;
        world.shows(&phone, false).await;
        time("15:34");
        world.tell().await;
        assert_eq!(world.service.got().len(), 2);
        // One that said so long ago may be locked by now.
        world.act("POST", "rest", json!({})).await;
        world.shows(&phone, true).await;
        time("15:35");
        world.tell().await;
        assert_eq!(world.service.got().len(), 2);
    });
}

#[test]
fn a_workout_that_pauses_by_itself_says_so_once() {
    on_a_trip(async |trip| {
        let world = World::new(&trip).await;
        world.subscribe("phone").await;
        time("15:32");
        world.log().await;
        world.act("DELETE", "rest", Value::Null).await;
        // The rest it had coming, and five minutes more.
        assert_eq!(world.tell().await.as_deref(), Some("15:38:00"));
        time("15:36");
        world.act("POST", "touch", Value::Null).await;
        time("15:38");
        assert_eq!(world.tell().await.as_deref(), Some("15:42:00"));
        assert!(world.service.got().is_empty(), "it was in use");
        time("15:42:01");
        assert_eq!(world.tell().await, None);
        assert_eq!(world.service.said(), paused());
        time("15:42:09");
        world.tell().await;
        assert!(world.service.got().is_empty());
        // It goes on, and is forgotten again.
        time("15:50");
        world.act("POST", "go-on", Value::Null).await;
        time("15:56");
        world.tell().await;
        assert_eq!(world.service.said(), paused());
    });
}

#[test]
fn a_dead_subscription_is_removed_and_a_failure_is_not_repeated() {
    on_a_trip(async |trip| {
        let world = World::new(&trip).await;
        world.subscribe("phone").await;
        world.service.answers(503);
        time("15:32");
        world.log().await;
        time("15:33");
        world.tell().await;
        world.tell().await;
        assert_eq!(world.service.got().len(), 1);
        assert_eq!(world.devices().await[0]["lastSentAt"], Value::Null);

        world.service.answers(201);
        world.log().await;
        time("15:34");
        world.tell().await;
        assert_eq!(
            world.devices().await[0]["lastSentAt"],
            "2027-03-03T21:34:00.000Z"
        );
        for status in [404, 410] {
            world.subscribe("phone").await;
            world.service.answers(status);
            world.act("POST", "rest", json!({})).await;
            time(if status == 404 { "15:35" } else { "15:36" });
            world.tell().await;
            assert!(world.devices().await.is_empty(), "{status}");
        }
        // With nobody to tell, nothing is waited for.
        world.act("POST", "rest", json!({})).await;
        assert_eq!(world.tell().await, None);
    });
}

#[test]
fn it_sends_by_itself_when_something_changes() {
    on_a_trip(async |trip| {
        let world = World::new(&trip).await;
        world.subscribe("phone").await;
        world.push.spawn();
        time("15:32");
        world.log().await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(world.service.got().is_empty());
        time("15:33");
        // Any write wakes it.
        world.workout.trip.arrive(CHICAGO).await;
        world.act("PUT", "rest", json!({ "seconds": 45 })).await;
        for _ in 0..50 {
            if !world.service.got.lock().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(world.service.said(), rest_over(2));
    });
}

#[test]
fn only_known_push_services_are_ever_sent_anything() {
    let service = Service::new(PathBuf::from("unused"), None);
    for known in [
        "https://web.push.apple.com/QGuQyavXutnMH",
        "https://fcm.googleapis.com/fcm/send/abc:def",
        "https://updates.push.services.mozilla.com/wpush/v2/abc",
        "https://db5p.notify.windows.com/w/?token=abc",
    ] {
        assert!(service.knows(known), "{known}");
    }
    for other in [
        "http://web.push.apple.com/abc",
        "https://web.push.apple.com:8443/abc",
        "https://someone@web.push.apple.com/abc",
        "https://web.push.apple.com@evil.example/abc",
        "https://web.push.apple.com.evil.example/abc",
        "https://evilpush.apple.com/abc",
        "https://push.apple.com.evil.example/abc",
        "https://evil.example/https://web.push.apple.com/abc",
        "https://127.0.0.1/abc",
        "http://127.0.0.1:4330/v1/goals",
        "https://192.168.1.1/abc",
        "file:///etc/passwd",
        "",
    ] {
        assert!(!service.knows(other), "{other}");
    }
    let elsewhere = Service::new(PathBuf::from("unused"), Some("https://evil.example".into()));
    assert!(!elsewhere.knows("https://evil.example/abc"));
}

#[test]
fn a_subscription_is_checked_and_nothing_secret_is_shown() {
    on_a_trip(async |trip| {
        let world = World::new(&trip).await;
        assert!(!world.key_file.exists(), "no key before it is asked for");
        let id = world.subscribe("phone").await;
        assert_eq!(id, sha256_hex(&format!("{}/phone", world.service.url)));
        // The same browser again is still one.
        assert_eq!(world.subscribe("phone").await, id);
        let secret = std::fs::read_to_string(&world.key_file).unwrap();
        let devices = world.devices().await;
        assert_eq!(
            devices,
            [json!({
                "id": id, "name": "phone", "addedAt": "2027-03-03T21:30:00.000Z",
                "lastSentAt": null
            })]
        );
        let (_, key) = world.ask("POST", "/key", Value::Null).await;
        assert!(!key.to_string().contains(secret.trim()));

        let wrong = |field: &str, value: Value| {
            let mut body = world.subscription("other");
            body[field] = value;
            body
        };
        for body in [
            wrong("endpoint", json!("https://evil.example/abc")),
            wrong("origin", json!("http://coach.example.com")),
            wrong("origin", json!("https://coach.example.com/elsewhere")),
            wrong("origin", json!("https://me@coach.example.com")),
            wrong("keys", json!({ "p256dh": "AAAA", "auth": "AAAA" })),
            json!({}),
        ] {
            let (status, answer) = world.ask("POST", "/", body).await;
            assert_eq!(status, 422, "{answer}");
            assert!(!answer.to_string().contains("example"), "{answer}");
        }
        for _ in 0..2 {
            let (status, _) = world.ask("DELETE", &format!("/{id}"), Value::Null).await;
            assert_eq!(status, 204);
        }
        assert!(world.devices().await.is_empty());

        // A paired device can't read or change them.
        let request = Request::builder().uri("/").body(Body::empty()).unwrap();
        let app = routes(world.push.clone()).layer(Extension(Caller::Device("d".into())));
        assert_eq!(app.oneshot(request).await.unwrap().status(), 403);
    });
}

#[test]
fn it_names_the_round_and_its_moves() {
    let next = Next {
        names: vec!["Pullups".into(), "Kettlebell Press".into()],
        superset: true,
        round: 2,
        rounds: 3,
    };
    assert_eq!(
        words(NoticeKind::Rest, Some(&next)).body,
        "Round 2 of 3 · Pullups + Kettlebell Press"
    );
    assert_eq!(words(NoticeKind::Pause, None).body, "All sets done");
}
