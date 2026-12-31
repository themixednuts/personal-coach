//! Voice against fake Hex servers (axum, in-test) and WAVs generated in memory. The embedded
//! backend runs this test binary as its child (`fake_hex_child`), so the real spawn, ready-line,
//! pid, lease and cleared-environment paths are exercised without Hex. Nothing touches the
//! network or a real model.

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Router,
    body::Bytes,
    extract::{Path as UrlPath, Query as UrlQuery, State as UrlState},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};

use super::{
    backend::{App, Auto, Embedded, HexCommand, SpeechToText},
    hex::HexClient,
    *,
};
use crate::{coach::exercise_refs, foods::tests::temp_db, storage::CoachDb};

const TOKEN: &str = "hex_test_token_7f3a91";
const HEARD: &str = "push-ups ten";

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Ready,
    NotReady,
    QueueFull,
    Slow,
    Says(&'static str),
}

#[derive(Clone)]
struct Fake {
    mode: Arc<Mutex<Mode>>,
    seen: Arc<Mutex<Vec<String>>>,
}

fn authorized(headers: &HeaderMap) -> bool {
    headers.get("authorization").and_then(|v| v.to_str().ok()) == Some(&format!("Bearer {TOKEN}"))
}

async fn fake_health(headers: HeaderMap) -> Response {
    if !authorized(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    axum::Json(json!({"version": "9.9.9-test", "apiVersion": "2"})).into_response()
}

async fn fake_models(UrlState(fake): UrlState<Fake>, headers: HeaderMap) -> Response {
    if !authorized(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let ready = *fake.mode.lock().unwrap() != Mode::NotReady;
    axum::Json(json!([
        {"id": "parakeet_unified_en", "name": "Parakeet Unified English", "installed": ready, "verified": ready,
         "managed": false, "downloadBytes": 731357568, "languages": ["en"], "supportsLanguageDetection": false, "source": "download"},
        {"id": "parakeet_v3", "name": "Parakeet v3", "installed": false, "verified": false, "managed": false,
         "downloadBytes": 739508576, "languages": ["en", "es", "auto"], "supportsLanguageDetection": true}
    ]))
    .into_response()
}

async fn fake_prepare(UrlPath(id): UrlPath<String>, headers: HeaderMap) -> Response {
    if !authorized(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let body = format!(
        "event: progress\ndata: {{\"type\":\"downloading\",\"downloadedBytes\":10,\"totalBytes\":20,\"model\":\"{id}\"}}\n\n\
         event: progress\ndata: {{\"type\":\"verifying\"}}\n\n\
         event: ok\ndata: {{\"type\":\"ok\"}}\n\n"
    );
    ([("content-type", "text/event-stream")], body).into_response()
}

async fn fake_transcribe(
    UrlState(fake): UrlState<Fake>,
    UrlQuery(query): UrlQuery<std::collections::HashMap<String, String>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !authorized(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    // Hex requires a model and a Content-Length (no chunked uploads).
    if !query.contains_key("model") || headers.get("content-length").is_none() {
        return (
            StatusCode::BAD_REQUEST,
            axum::Json(json!({"code": "invalid-request"})),
        )
            .into_response();
    }
    fake.seen.lock().unwrap().push(format!(
        "{}:{}:{}",
        query["model"],
        query.get("language").cloned().unwrap_or_default(),
        body.len()
    ));
    let mode = *fake.mode.lock().unwrap();
    match mode {
        Mode::NotReady => (
            StatusCode::CONFLICT,
            axum::Json(json!({"code": "model-not-ready"})),
        )
            .into_response(),
        Mode::QueueFull => (
            StatusCode::TOO_MANY_REQUESTS,
            axum::Json(json!({"code": "queue-full"})),
        )
            .into_response(),
        Mode::Slow => {
            tokio::time::sleep(Duration::from_secs(3)).await;
            axum::Json(json!({"transcript": HEARD, "durationMs": 1000})).into_response()
        }
        Mode::Says(said) => {
            axum::Json(json!({"transcript": said, "durationMs": 700})).into_response()
        }
        Mode::Ready => axum::Json(json!({"transcript": format!(" {HEARD} "), "durationMs": 1000}))
            .into_response(),
    }
}

/// A fake Hex local API on 127.0.0.1; returns its URL.
async fn fake_hex(mode: Mode) -> (String, Fake) {
    let fake = Fake {
        mode: Arc::new(Mutex::new(mode)),
        seen: Arc::new(Mutex::new(Vec::new())),
    };
    let app = Router::new()
        .route("/health", get(fake_health))
        .route("/models", get(fake_models))
        .route("/models/{id}/prepare", post(fake_prepare))
        .route("/transcriptions", post(fake_transcribe))
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, fake)
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("coach-voice-{name}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn discovery(dir: &std::path::Path, url: &str) -> PathBuf {
    let path = dir.join("local-api.json");
    let port = url.rsplit(':').next().unwrap();
    std::fs::write(
        &path,
        json!({"port": port.parse::<u16>().unwrap(), "token": TOKEN, "apiVersion": "2", "pid": 1})
            .to_string(),
    )
    .unwrap();
    path
}

fn coach(db: &CoachDb) -> Coach {
    let library = crate::exercises::Library::load().unwrap();
    Coach::new(
        db.clone(),
        exercise_refs(library.exercises()),
        std::sync::Arc::new(crate::schedule::sources(
            db.clone(),
            crate::money::Money::offline(db.clone()),
            crate::plan::test_library(),
        )),
    )
}

fn app_voice(db: &CoachDb, discovery: PathBuf, timeout: Duration) -> Voice {
    let app = App {
        discovery,
        client: HexClient::new(Duration::from_secs(5)),
    };
    Voice::new(db.clone(), coach(db), Arc::new(app), timeout)
}

async fn read(response: Response) -> (StatusCode, Value) {
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into())),
    )
}

fn wav_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("audio/wav"));
    headers
}

async fn post_wav(voice: &Voice, wav: Vec<u8>, parse: bool) -> (StatusCode, Value) {
    let query = TranscribeQuery {
        parse: parse.then(|| "true".to_owned()),
        exercise_id: None,
        choice: None,
    };
    read(
        transcribe(
            State(voice.clone()),
            Query(query),
            wav_headers(),
            Bytes::from(wav),
        )
        .await,
    )
    .await
}

#[tokio::test]
async fn transcribe_returns_text_and_the_same_proposals_as_typing() {
    let (db, path) = temp_db("voice-transcribe");
    let (url, fake) = fake_hex(Mode::Ready).await;
    let dir = scratch("app");
    let voice = app_voice(&db, discovery(&dir, &url), Duration::from_secs(10));

    let (status, view) = read(status_handler(&voice).await).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (
            &view["state"],
            &view["backend"],
            &view["hexVersion"],
            &view["modelReady"]
        ),
        (
            &json!("ready"),
            &json!("hexApp"),
            &json!("9.9.9-test"),
            &json!(true)
        )
    );

    let (status, out) = post_wav(&voice, wav::generate(1.0, 16_000, 1, 16, 440.0), true).await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert_eq!(
        (&out["transcript"], &out["durationMs"], &out["backend"]),
        (&json!(HEARD), &json!(1000), &json!("hexApp"))
    );
    assert_eq!(
        fake.seen.lock().unwrap().as_slice(),
        ["parakeet_unified_en:en:32044"]
    );
    let proposal = &out["parse"]["proposals"][0];
    assert_eq!(
        (
            &out["parse"]["status"],
            &proposal["tool"],
            &proposal["input"]["reps"]
        ),
        (&json!("match"), &json!("log_training_set"), &json!(10))
    );

    let (_, plain) = post_wav(&voice, wav::generate(1.0, 16_000, 1, 16, 440.0), false).await;
    assert_eq!(plain["parse"], Value::Null, "parse only when asked");

    // Wrong audio never reaches Hex.
    let before = fake.seen.lock().unwrap().len();
    for bad in [
        wav::generate(1.0, 48_000, 2, 16, 440.0),
        wav::generate(0.1, 16_000, 1, 16, 0.0),
        b"RIFF....".to_vec(),
    ] {
        assert_eq!(
            post_wav(&voice, bad, false).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    let mut not_wav = HeaderMap::new();
    not_wav.insert(header::CONTENT_TYPE, HeaderValue::from_static("audio/webm"));
    let query = TranscribeQuery {
        parse: None,
        exercise_id: None,
        choice: None,
    };
    let response = transcribe(
        State(voice.clone()),
        Query(query),
        not_wav,
        Bytes::from(wav::generate(1.0, 16_000, 1, 16, 0.0)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(fake.seen.lock().unwrap().len(), before);

    drop(voice);
    drop(db);
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn cook_mode_hears_its_commands_and_no_other_talk() {
    let (db, path) = temp_db("voice-cook");
    let (url, fake) = fake_hex(Mode::Ready).await;
    let dir = scratch("cook");
    let voice = app_voice(&db, discovery(&dir, &url), Duration::from_secs(10));
    for (said, command) in [
        ("Okay, next step.", json!({"kind": "next"})),
        (
            "Start the rice timer",
            json!({"kind": "startTimer", "name": "rice"}),
        ),
        ("Can you pass me the salt?", Value::Null),
    ] {
        *fake.mode.lock().unwrap() = Mode::Says(said);
        let query = TranscribeQuery {
            parse: Some("cook".to_owned()),
            exercise_id: None,
            choice: None,
        };
        let wav = Bytes::from(wav::generate(0.7, 16_000, 1, 16, 440.0));
        let (status, out) =
            read(transcribe(State(voice.clone()), Query(query), wav_headers(), wav).await).await;
        assert_eq!((status, &out["cook"]), (StatusCode::OK, &command), "{said}");
        assert_eq!(out["parse"], Value::Null);
    }
    drop(voice);
    drop(db);
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_dir_all(dir);
}

async fn status_handler(voice: &Voice) -> Response {
    status(State(voice.clone())).await
}

#[tokio::test]
async fn honest_states_for_models_busy_timeouts_and_missing_hex() {
    let (db, path) = temp_db("voice-states");
    let (url, fake) = fake_hex(Mode::NotReady).await;
    let dir = scratch("states");
    // Only the slow answer may run into the time limit, also on a busy PC.
    let voice = app_voice(&db, discovery(&dir, &url), Duration::from_secs(60));
    let impatient = app_voice(&db, discovery(&dir, &url), Duration::from_millis(500));
    let clip = || wav::generate(1.0, 16_000, 1, 16, 0.0);

    let (_, view) = read(status_handler(&voice).await).await;
    assert_eq!(
        (&view["state"], &view["modelDownloadBytes"], &view["reason"]),
        (
            &json!("modelNotPrepared"),
            &json!(731357568),
            &json!("Download the speech model first in Settings › Voice (about 732 MB).")
        )
    );
    // Transcribing never prepares, and no audio is uploaded to a model that can't run it.
    let (status, out) = post_wav(&voice, clip(), false).await;
    assert_eq!(
        (status, &out["code"]),
        (StatusCode::CONFLICT, &json!("modelNotReady"))
    );
    assert!(fake.seen.lock().unwrap().is_empty(), "nothing uploaded");

    *fake.mode.lock().unwrap() = Mode::QueueFull;
    assert_eq!(post_wav(&voice, clip(), false).await.1["code"], "voiceBusy");

    // One clip at a time on our side too.
    *fake.mode.lock().unwrap() = Mode::Ready;
    let held = voice.busy.clone().try_acquire_owned().unwrap();
    let (status, out) = post_wav(&voice, clip(), false).await;
    assert_eq!(
        (status, &out["message"]),
        (
            StatusCode::TOO_MANY_REQUESTS,
            &json!("Still transcribing the last clip.")
        )
    );
    drop(held);

    *fake.mode.lock().unwrap() = Mode::Slow;
    assert_eq!(
        post_wav(&impatient, clip(), false).await.0,
        StatusCode::GATEWAY_TIMEOUT
    );

    // Models for Settings, with the chosen one marked; preparation streams Hex's progress.
    *fake.mode.lock().unwrap() = Mode::Ready;
    let (_, models) = read(models(State(voice.clone())).await).await;
    assert_eq!(models["models"][0]["selected"], true);
    assert_eq!(models["models"][1]["downloadBytes"], 739508576);
    let prepare = super::prepare(
        State(voice.clone()),
        Path("parakeet_v3".into()),
        Query(PrepareQuery {
            language: Some("es".into()),
        }),
    )
    .await;
    let (status, stream) = read(prepare).await;
    assert_eq!(status, StatusCode::OK);
    let text = stream.as_str().unwrap();
    assert!(
        text.contains("event: progress")
            && text.contains("\"type\":\"verifying\"")
            && text.contains("event: ok"),
        "{text}"
    );
    let unknown = super::prepare(
        State(voice.clone()),
        Path("nope".into()),
        Query(PrepareQuery { language: None }),
    )
    .await;
    assert_eq!(unknown.status(), StatusCode::NOT_FOUND);

    // Turned off in preferences.
    crate::preferences::tests::put(&db, json!({"voice": {"enabled": false}, "version": 0}))
        .await
        .unwrap();
    assert_eq!(
        read(status_handler(&voice).await).await.1["state"],
        "disabled"
    );
    assert_eq!(post_wav(&voice, clip(), false).await.1["code"], "disabled");

    // No Hex at all: no discovery file and no executable.
    let missing = Voice::new(
        db.clone(),
        coach(&db),
        Arc::new(Auto {
            embedded: None,
            app: App {
                discovery: dir.join("absent.json"),
                client: HexClient::new(Duration::from_secs(1)),
            },
        }),
        Duration::from_secs(1),
    );
    crate::preferences::tests::put(&db, json!({"voice": {"enabled": true}, "version": 1}))
        .await
        .unwrap();
    let (_, view) = read(status_handler(&missing).await).await;
    assert_eq!(
        (&view["state"], &view["reason"]),
        (
            &json!("notInstalled"),
            &json!("Voice needs Hex on your PC. Install it from anoma.ly/hex.")
        )
    );
    // A stale discovery file (Hex quit): not running.
    let stale = dir.join("stale.json");
    std::fs::write(
        &stale,
        json!({"port": 9, "token": TOKEN, "apiVersion": "2"}).to_string(),
    )
    .unwrap();
    let quit = app_voice(&db, stale, Duration::from_secs(1));
    assert_eq!(
        read(status_handler(&quit).await).await.1["state"],
        "hexNotRunning"
    );

    drop((voice, missing, quit));
    drop(db);
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_dir_all(dir);
}

fn child_command(url: &str, env_out: Option<&std::path::Path>, pid_offset: u32) -> HexCommand {
    let mut extra_env = vec![
        ("FAKE_HEX_URL".to_owned(), url.to_owned()),
        ("FAKE_HEX_TOKEN".to_owned(), TOKEN.to_owned()),
        ("FAKE_HEX_PID_OFFSET".to_owned(), pid_offset.to_string()),
    ];
    if let Some(out) = env_out {
        extra_env.push((
            "FAKE_HEX_ENV_OUT".to_owned(),
            out.to_string_lossy().into_owned(),
        ));
    }
    HexCommand {
        program: std::env::current_exe().unwrap(),
        args: [
            "voice::fake_hex_child",
            "--exact",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ]
        .map(str::to_owned)
        .to_vec(),
        extra_env,
    }
}

#[tokio::test]
async fn embedded_child_starts_with_a_cleared_environment_and_closes_on_its_lease() {
    let (db, path) = temp_db("voice-embedded");
    let (url, _fake) = fake_hex(Mode::Ready).await;
    let dir = scratch("embedded");
    let env_out = dir.join("child-env.txt");
    let embedded = Embedded::new(child_command(&url, Some(&env_out), 0));

    let connection = embedded
        .connect()
        .await
        .expect("the fake child's ready line is accepted");
    assert_eq!(connection.backend, BackendKind::HexEmbedded);
    assert_eq!(connection.endpoint.url, url);
    let first = embedded.running_pid().await.unwrap();
    assert_eq!(
        embedded.running_pid().await,
        Some(first),
        "reused while alive"
    );

    // The child saw only the kept variables plus the test's own: cargo's variables (set for
    // this test process) and anything like TRANSCRIBE_DUMP_DIR never reach it.
    let seen = std::fs::read_to_string(&env_out).unwrap();
    for name in seen.lines() {
        assert!(
            [
                "PATH",
                "SYSTEMROOT",
                "APPDATA",
                "LOCALAPPDATA",
                "TEMP",
                "TMP",
                "HOME"
            ]
            .contains(&name.to_ascii_uppercase().as_str())
                || name.starts_with("FAKE_HEX_"),
            "the child inherited {name}"
        );
    }
    assert!(
        std::env::vars().any(|(k, _)| k.starts_with("CARGO")),
        "the parent does have more"
    );

    // Through the voice API, end to end with the embedded child.
    let voice = Voice::new(
        db.clone(),
        coach(&db),
        embedded.clone(),
        Duration::from_secs(10),
    );
    let (status, out) = post_wav(&voice, wav::generate(1.0, 16_000, 1, 16, 440.0), false).await;
    assert_eq!(
        (status, &out["backend"]),
        (StatusCode::OK, &json!("hexEmbedded")),
        "{out}"
    );

    // Idle close: the lease closes, the child exits, and the next use starts a new one.
    embedded.close_if_idle(Duration::ZERO).await;
    assert_eq!(embedded.running_pid().await, None);
    embedded.connect().await.unwrap();
    assert_ne!(embedded.running_pid().await, Some(first));
    embedded.reset().await;

    // A ready line naming another pid is refused.
    let impostor = Embedded::new(child_command(&url, None, 1));
    let refused = impostor.connect().await.err().unwrap();
    assert_eq!(refused.state, "unsupported");
    // No executable: not installed.
    let absent = Embedded::new(HexCommand {
        program: dir.join("no-hex.exe"),
        args: vec![],
        extra_env: vec![],
    });
    assert_eq!(absent.connect().await.err().unwrap().state, "notInstalled");

    drop(voice);
    drop(db);
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_dir_all(dir);
}

/// No audio is written anywhere, and no log line or response carries the transcript or token.
#[tokio::test]
async fn no_audio_is_stored_and_no_text_or_token_is_logged() {
    let (db, path) = temp_db("voice-privacy");
    let (url, _fake) = fake_hex(Mode::Ready).await;
    let dir = scratch("privacy");
    let voice = app_voice(&db, discovery(&dir, &url), Duration::from_secs(10));
    let started = std::time::SystemTime::now();
    // A clip with a recognisable byte pattern, to search for afterwards.
    let mut clip = wav::generate(1.0, 16_000, 1, 16, 0.0);
    let marker: Vec<u8> = b"COACH-VOICE-MARKER-"
        .iter()
        .cycle()
        .take(4000)
        .copied()
        .collect();
    let at = clip.len() - marker.len();
    clip[at..].copy_from_slice(&marker);

    let (status, out) = post_wav(&voice, clip, true).await;
    assert_eq!(status, StatusCode::OK);
    let _ = read(status_handler(&voice).await).await;
    let _ = read(models(State(voice.clone())).await).await;

    // Files written since the request started (temp dir, two levels): none holds the audio.
    let mut written = Vec::new();
    let roots = [std::env::temp_dir(), std::env::current_dir().unwrap()];
    for root in roots {
        for entry in walk(&root, 2) {
            if entry
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|m| m >= started)
            {
                written.push(entry);
            }
        }
    }
    for file in written {
        if let Ok(bytes) = std::fs::read(&file)
            && bytes.len() < 64 << 20
        {
            assert!(
                !bytes.windows(marker.len()).any(|w| w == marker.as_slice()),
                "audio written to {}",
                file.display()
            );
        }
    }

    let logged = LOGGED.lock().unwrap().join("\n");
    assert!(
        logged.contains("route=transcribe outcome=ok") && logged.contains("transcriptChars=12"),
        "{logged}"
    );
    assert!(
        !logged.to_lowercase().contains("push"),
        "transcript text was logged"
    );
    assert!(!logged.contains(TOKEN), "token was logged");
    assert!(!out.to_string().contains(TOKEN), "token was returned");
    drop(voice);
    drop(db);
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_dir_all(dir);
}

fn walk(root: &std::path::Path, depth: usize) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(root) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth > 0 && !path.ends_with("target") && !path.ends_with("node_modules") {
                out.extend(walk(&path, depth - 1));
            }
        } else {
            out.push(path);
        }
    }
    out
}
