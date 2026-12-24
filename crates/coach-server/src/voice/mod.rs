//! Voice in (`/v1/voice/*`, tech-design-voice §1.1): the client records a short clip, the coach
//! has Hex transcribe it on this PC, and (when asked) the text goes straight through the same
//! "Tell the coach" rules as typed text (`/v1/coach/parse`). Voice never saves anything itself:
//! proposals are confirmed through the action layer like any other.
//!
//! Hex is reached behind [`backend::SpeechToText`]: the spawned `hex service --embedded` child
//! first, else the running Hex desktop app's local API (`COACH_VOICE_BACKEND` = `auto` |
//! `hexEmbedded` | `hexApp` | `off`). Model preparation (a download of hundreds of MB) happens
//! only from `POST /v1/voice/models/{id}/prepare`; transcription never prepares a model.
//!
//! Privacy: the WAV is held in memory for one request and dropped; nothing is written to disk.
//! Transcripts aren't stored. Logs carry only [`VoiceEvent`] fields (route, outcome, sizes and
//! durations), which have no place for text or the Hex token.

mod backend;
mod hex;
mod wav;

use std::{convert::Infallible, sync::Arc, time::Duration};

use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{
        IntoResponse, Response,
        sse::{Event, Sse},
    },
    routing::{get, post},
};
use coach_core::{
    actions::parse::ParseOutcome,
    cook_command::{self, CookCommand},
};
use futures_util::stream;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::{Semaphore, mpsc};

use crate::{
    coach::{Coach, ParseRequest, parse_request},
    preferences::{VoicePrefs, current_voice},
    storage::CoachDb,
};
use backend::{
    App, Auto, BackendKind, Connection, Embedded, HexCommand, Off, SpeechToText, Unavailable,
};
use hex::{HexClient, HexError, ModelInfo};

const TRANSCRIBE_TIMEOUT: Duration = Duration::from_secs(20);
const PREPARE_TIMEOUT: Duration = Duration::from_secs(4 * 3600);

#[derive(Clone)]
pub struct Voice {
    db: CoachDb,
    coach: Coach,
    stt: Arc<dyn SpeechToText>,
    client: HexClient,
    prepare_client: HexClient,
    busy: Arc<Semaphore>,
    timeout: Duration,
}

impl Voice {
    pub fn new(db: CoachDb, coach: Coach, stt: Arc<dyn SpeechToText>, timeout: Duration) -> Self {
        Self {
            db,
            coach,
            stt,
            client: HexClient::new(timeout),
            prepare_client: HexClient::new(PREPARE_TIMEOUT),
            busy: Arc::new(Semaphore::new(1)),
            timeout,
        }
    }

    /// The backend from `COACH_VOICE_BACKEND` (default `auto`).
    pub fn from_env(db: CoachDb, coach: Coach) -> Self {
        let app = || App {
            discovery: backend::default_discovery().unwrap_or_default(),
            client: HexClient::new(Duration::from_secs(5)),
        };
        let embedded = || {
            backend::find_hex().map(|program| {
                Embedded::new(HexCommand {
                    program,
                    args: vec!["service".into(), "--embedded".into()],
                    extra_env: Vec::new(),
                })
            })
        };
        let stt: Arc<dyn SpeechToText> = match std::env::var("COACH_VOICE_BACKEND").as_deref() {
            Ok("off") => Arc::new(Off),
            Ok("hexApp") => Arc::new(app()),
            // Forced embedded with no executable: report Hex as not installed.
            Ok("hexEmbedded") => match embedded() {
                Some(embedded) => embedded,
                None => Arc::new(Auto {
                    embedded: None,
                    app: App {
                        discovery: Default::default(),
                        client: HexClient::new(Duration::from_secs(5)),
                    },
                }),
            },
            _ => Arc::new(Auto {
                embedded: embedded(),
                app: app(),
            }),
        };
        Self::new(db, coach, stt, TRANSCRIBE_TIMEOUT)
    }
}

pub fn routes(voice: Voice) -> Router {
    Router::new()
        .route("/status", get(status))
        .route("/models", get(models))
        .route("/models/{id}/prepare", post(prepare))
        .route(
            "/transcribe",
            post(transcribe).layer(DefaultBodyLimit::max(wav::MAX_BODY_BYTES)),
        )
        .with_state(voice)
}

// ---- Logging: structured, never text ----

/// Everything voice logs. No field can hold a transcript, audio or the Hex token.
#[derive(Default)]
struct VoiceEvent {
    route: &'static str,
    outcome: &'static str,
    backend: Option<BackendKind>,
    audio_ms: Option<u32>,
    bytes: Option<usize>,
    transcript_chars: Option<usize>,
    millis: Option<u128>,
}

#[cfg(test)]
static LOGGED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn log(event: VoiceEvent) {
    let mut line = format!("voice route={} outcome={}", event.route, event.outcome);
    let number =
        |name: &str, value: Option<u128>| value.map(|v| format!(" {name}={v}")).unwrap_or_default();
    if let Some(backend) = event.backend {
        line.push_str(match backend {
            BackendKind::HexEmbedded => " backend=hexEmbedded",
            BackendKind::HexApp => " backend=hexApp",
        });
    }
    line.push_str(&number("audioMs", event.audio_ms.map(u128::from)));
    line.push_str(&number("bytes", event.bytes.map(|b| b as u128)));
    line.push_str(&number(
        "transcriptChars",
        event.transcript_chars.map(|c| c as u128),
    ));
    line.push_str(&number("ms", event.millis));
    #[cfg(test)]
    LOGGED.lock().unwrap().push(line.clone());
    eprintln!("{line}");
}

// ---- Responses ----

fn no_store() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    headers
}

fn problem(status: StatusCode, code: &str, message: impl Into<String>) -> Response {
    (
        status,
        no_store(),
        Json(json!({"code": code, "message": message.into()})),
    )
        .into_response()
}

fn unavailable(why: &Unavailable) -> Response {
    problem(
        StatusCode::SERVICE_UNAVAILABLE,
        why.state,
        why.reason.clone(),
    )
}

async fn prefs(voice: &Voice) -> Result<VoicePrefs, Response> {
    voice.db.read(current_voice).await.map_err(|error| {
        eprintln!("Voice settings unavailable: {error}");
        problem(
            StatusCode::SERVICE_UNAVAILABLE,
            "unavailable",
            "Couldn't read your voice settings. Try again.",
        )
    })
}

fn disabled() -> Unavailable {
    Unavailable {
        state: "disabled",
        reason: "Voice is off. Turn it on in Settings › Voice.".into(),
    }
}

/// Runs a blocking Hex call against the connection.
async fn call<T: Send + 'static>(
    client: &HexClient,
    connection: &Connection,
    work: impl FnOnce(&HexClient, &hex::Endpoint) -> Result<T, HexError> + Send + 'static,
) -> Result<T, HexError> {
    let client = client.clone();
    let endpoint = connection.endpoint.clone();
    tokio::task::spawn_blocking(move || work(&client, &endpoint))
        .await
        .unwrap_or(Err(HexError::Unreachable))
}

fn hex_unavailable(error: &HexError) -> Unavailable {
    match error {
        HexError::Unauthorized => Unavailable {
            state: "unavailable",
            reason: "Hex refused the coach's credentials. Restart Hex.".into(),
        },
        HexError::Unsupported => Unavailable {
            state: "unsupported",
            reason: "This Hex version can't transcribe for other apps yet.".into(),
        },
        _ => Unavailable {
            state: "unavailable",
            reason: "Hex stopped answering. Try again.".into(),
        },
    }
}

// ---- GET /v1/voice/status ----

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StatusView {
    /// `ready` | `disabled` | `notInstalled` | `hexNotRunning` | `unsupported` |
    /// `modelUnknown` | `modelNotPrepared` | `unavailable`.
    state: &'static str,
    reason: Option<String>,
    backend: Option<BackendKind>,
    hex_version: Option<String>,
    model: String,
    language: String,
    model_ready: bool,
    /// The chosen model's download size, from Hex's catalog, when it isn't prepared.
    model_download_bytes: Option<u64>,
}

async fn status(State(voice): State<Voice>) -> Response {
    let prefs = match prefs(&voice).await {
        Ok(prefs) => prefs,
        Err(response) => return response,
    };
    let view = |state, reason: Option<String>| StatusView {
        state,
        reason,
        backend: None,
        hex_version: None,
        model: prefs.model.clone(),
        language: prefs.language.clone(),
        model_ready: false,
        model_download_bytes: None,
    };
    if !prefs.enabled {
        let off = disabled();
        return (no_store(), Json(view(off.state, Some(off.reason)))).into_response();
    }
    let connection = match voice.stt.connect().await {
        Ok(connection) => connection,
        Err(why) => {
            log(VoiceEvent {
                route: "status",
                outcome: why.state,
                ..Default::default()
            });
            return (no_store(), Json(view(why.state, Some(why.reason)))).into_response();
        }
    };
    let language = prefs.language.clone();
    let answer = call(&voice.client, &connection, move |client, endpoint| {
        Ok((
            client.health(endpoint)?,
            client.models(endpoint, &language)?,
        ))
    })
    .await;
    let (health, catalog) = match answer {
        Ok(answer) => answer,
        Err(error) => {
            let why = hex_unavailable(&error);
            return (
                no_store(),
                Json(StatusView {
                    backend: Some(connection.backend),
                    ..view(why.state, Some(why.reason))
                }),
            )
                .into_response();
        }
    };
    let mut out = StatusView {
        backend: Some(connection.backend),
        hex_version: Some(health.version),
        ..view("ready", None)
    };
    match catalog.iter().find(|m| m.id == prefs.model) {
        None => {
            out.state = "modelUnknown";
            out.reason = Some(
                "This Hex doesn't offer the chosen model. Choose one in Settings › Voice.".into(),
            );
        }
        Some(model) if model.installed && model.verified => out.model_ready = true,
        Some(model) => {
            out.state = "modelNotPrepared";
            out.model_download_bytes = model.download_bytes;
            out.reason = Some(match model.download_bytes {
                Some(bytes) => format!(
                    "Download the speech model first in Settings › Voice (about {} MB).",
                    bytes.div_ceil(1_000_000)
                ),
                None => "Prepare the speech model first in Settings › Voice.".into(),
            });
        }
    }
    log(VoiceEvent {
        route: "status",
        outcome: out.state,
        backend: out.backend,
        ..Default::default()
    });
    (no_store(), Json(out)).into_response()
}

// ---- GET /v1/voice/models ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ModelView {
    #[serde(flatten)]
    info: ModelInfo,
    /// The model chosen in Settings › Voice.
    selected: bool,
}

async fn models(State(voice): State<Voice>) -> Response {
    let prefs = match prefs(&voice).await {
        Ok(prefs) => prefs,
        Err(response) => return response,
    };
    let connection = match voice.stt.connect().await {
        Ok(connection) => connection,
        Err(why) => return unavailable(&why),
    };
    let language = prefs.language.clone();
    match call(&voice.client, &connection, move |client, endpoint| {
        client.models(endpoint, &language)
    })
    .await
    {
        Ok(catalog) => {
            let models: Vec<ModelView> = catalog
                .into_iter()
                .map(|info| ModelView {
                    selected: info.id == prefs.model,
                    info,
                })
                .collect();
            (
                no_store(),
                Json(json!({"backend": connection.backend, "models": models})),
            )
                .into_response()
        }
        Err(error) => unavailable(&hex_unavailable(&error)),
    }
}

// ---- POST /v1/voice/models/{id}/prepare ----

#[derive(Deserialize)]
struct PrepareQuery {
    language: Option<String>,
}

/// Owner-initiated only: downloads (if needed), verifies and loads a model, streaming Hex's
/// progress as server-sent events. Each event keeps Hex's name and JSON data
/// (`{"type":"downloading","downloadedBytes":…,"totalBytes":…}`, `verifying`, `loading`, then
/// `ok` or `error`); a failure to reach Hex mid-way ends with `event: error`.
async fn prepare(
    State(voice): State<Voice>,
    Path(id): Path<String>,
    Query(query): Query<PrepareQuery>,
) -> Response {
    let prefs = match prefs(&voice).await {
        Ok(prefs) => prefs,
        Err(response) => return response,
    };
    let language = query.language.unwrap_or_else(|| prefs.language.clone());
    // Hex model ids (`parakeet_unified_en`, `custom-…`) and language codes (`en`, `auto`).
    let valid = |text: &str| {
        (1..=80).contains(&text.len())
            && text
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
    };
    if !valid(&id) || !valid(&language) {
        return problem(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalidRequest",
            "Choose a model and language from the list.",
        );
    }
    let connection = match voice.stt.connect().await {
        Ok(connection) => connection,
        Err(why) => return unavailable(&why),
    };
    let lookup = language.clone();
    match call(&voice.client, &connection, move |client, endpoint| {
        client.models(endpoint, &lookup)
    })
    .await
    {
        Ok(catalog) if catalog.iter().any(|m| m.id == id) => {}
        Ok(_) => {
            return problem(
                StatusCode::NOT_FOUND,
                "modelUnknown",
                "This Hex doesn't offer that model.",
            );
        }
        Err(error) => return unavailable(&hex_unavailable(&error)),
    }
    log(VoiceEvent {
        route: "prepare",
        outcome: "started",
        backend: Some(connection.backend),
        ..Default::default()
    });
    let (sender, receiver) = mpsc::channel::<Event>(16);
    let client = voice.prepare_client.clone();
    let endpoint = connection.endpoint.clone();
    tokio::task::spawn_blocking(move || {
        let result = client.prepare(&endpoint, &id, &language, |name, data| {
            let event = Event::default()
                .event(name.unwrap_or("progress"))
                .data(data);
            sender.blocking_send(event).is_ok()
        });
        let outcome = match result {
            Ok(()) => "finished",
            Err(error) => {
                let code = match &error {
                    HexError::Refused { code, .. } if !code.is_empty() => code.clone(),
                    _ => "unreachable".to_owned(),
                };
                let _ = sender.blocking_send(
                    Event::default()
                        .event("error")
                        .data(json!({"type": "error", "code": code}).to_string()),
                );
                "failed"
            }
        };
        log(VoiceEvent {
            route: "prepare",
            outcome,
            ..Default::default()
        });
    });
    let events = stream::unfold(receiver, |mut receiver| async move {
        receiver
            .recv()
            .await
            .map(|event| (Ok::<_, Infallible>(event), receiver))
    });
    (no_store(), Sse::new(events)).into_response()
}

// ---- POST /v1/voice/transcribe ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TranscribeQuery {
    /// `true` also runs the text through "Tell the coach" (`/v1/coach/parse`), `cook` reads it
    /// as something said in cook mode.
    #[serde(default)]
    parse: Option<String>,
    exercise_id: Option<String>,
    choice: Option<String>,
    zone: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TranscribeView {
    /// Raw text from Hex; empty when no speech was heard ("Didn't catch that").
    transcript: String,
    duration_ms: u64,
    model: String,
    language: String,
    backend: BackendKind,
    /// With `parse=true` and some text: the same outcome `/v1/coach/parse` gives.
    parse: Option<ParseOutcome>,
    parse_error: Option<String>,
    /// With `parse=cook`: the command, or null for any other talk.
    cook: Option<CookCommand>,
}

fn wav_content_type(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|v| {
            v.split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase()
        })
        .is_some_and(|v| {
            matches!(
                v.as_str(),
                "audio/wav" | "audio/x-wav" | "audio/wave" | "audio/vnd.wave"
            )
        })
}

async fn transcribe(
    State(voice): State<Voice>,
    Query(query): Query<TranscribeQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let started = std::time::Instant::now();
    let bytes = body.len();
    let event = |outcome, audio_ms, chars| VoiceEvent {
        route: "transcribe",
        outcome,
        audio_ms,
        bytes: Some(bytes),
        transcript_chars: chars,
        millis: Some(started.elapsed().as_millis()),
        ..Default::default()
    };
    let (parse_wanted, in_cook_mode) = match query.parse.as_deref() {
        None | Some("" | "false" | "0") => (false, false),
        Some("true" | "1") => (true, false),
        Some("cook") => (false, true),
        Some(_) => {
            return problem(
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalidRequest",
                "parse is true, cook or false.",
            );
        }
    };
    if !wav_content_type(&headers) {
        return problem(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "invalidAudio",
            "Send the recording as audio/wav.",
        );
    }
    let clip = match wav::check(&body) {
        Ok(clip) => clip,
        Err(message) => {
            log(event("invalidAudio", None, None));
            return problem(StatusCode::UNPROCESSABLE_ENTITY, "invalidAudio", message);
        }
    };
    let prefs = match prefs(&voice).await {
        Ok(prefs) => prefs,
        Err(response) => return response,
    };
    if !prefs.enabled {
        return unavailable(&disabled());
    }
    let Ok(_permit) = voice.busy.clone().try_acquire_owned() else {
        log(event("voiceBusy", Some(clip.duration_ms), None));
        return problem(
            StatusCode::TOO_MANY_REQUESTS,
            "voiceBusy",
            "Still transcribing the last clip.",
        );
    };
    let connection = match voice.stt.connect().await {
        Ok(connection) => connection,
        Err(why) => {
            log(event(why.state, Some(clip.duration_ms), None));
            return unavailable(&why);
        }
    };
    // Hex refuses an unprepared model before reading the upload and closes the connection, so
    // a longer clip would end in a reset instead of its 409. Ask first; send audio only to a
    // model that can run it.
    let (model, language) = (prefs.model.clone(), prefs.language.clone());
    let (lookup_model, lookup_language) = (model.clone(), language.clone());
    let readiness = call(&voice.client, &connection, move |client, endpoint| {
        let catalog = client.models(endpoint, &lookup_language)?;
        Ok(catalog
            .into_iter()
            .find(|m| m.id == lookup_model)
            .map(|m| m.installed && m.verified))
    })
    .await;
    match readiness {
        Ok(Some(true)) => {}
        Ok(Some(false)) => {
            log(event("modelNotReady", Some(clip.duration_ms), None));
            return problem(
                StatusCode::CONFLICT,
                "modelNotReady",
                "Download the speech model first in Settings › Voice.",
            );
        }
        Ok(None) => {
            log(event("modelUnknown", Some(clip.duration_ms), None));
            return problem(
                StatusCode::CONFLICT,
                "modelUnknown",
                "This Hex doesn't offer the chosen model. Choose one in Settings › Voice.",
            );
        }
        Err(error) => {
            log(event("failed", Some(clip.duration_ms), None));
            return unavailable(&hex_unavailable(&error));
        }
    }
    let work = call(&voice.client, &connection, move |client, endpoint| {
        client.transcribe(endpoint, &model, &language, &body)
    });
    let result = match tokio::time::timeout(voice.timeout, work).await {
        Ok(result) => result,
        Err(_) => Err(HexError::Timeout),
    };
    let transcript = match result {
        Ok(transcript) => transcript,
        Err(error) => {
            let response = match &error {
                HexError::Refused { code, .. } if code == "model-not-ready" => problem(
                    StatusCode::CONFLICT,
                    "modelNotReady",
                    "Download the speech model first in Settings › Voice.",
                ),
                HexError::Refused { code, .. } if code == "queue-full" => problem(
                    StatusCode::TOO_MANY_REQUESTS,
                    "voiceBusy",
                    "Still transcribing the last clip.",
                ),
                HexError::Refused {
                    status: 400 | 413 | 415 | 422,
                    ..
                } => problem(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "invalidAudio",
                    "Hex couldn't read this recording.",
                ),
                HexError::Refused { .. } => problem(
                    StatusCode::BAD_GATEWAY,
                    "transcriptionFailed",
                    "Hex couldn't transcribe this clip. Try again.",
                ),
                HexError::Timeout => {
                    voice.stt.reset().await;
                    problem(
                        StatusCode::GATEWAY_TIMEOUT,
                        "voiceTimeout",
                        "Transcribing took too long. Try again.",
                    )
                }
                HexError::Unreachable | HexError::Unauthorized => {
                    voice.stt.reset().await;
                    unavailable(&hex_unavailable(&error))
                }
                HexError::Unsupported => unavailable(&hex_unavailable(&error)),
            };
            log(event("failed", Some(clip.duration_ms), None));
            return response;
        }
    };
    let text = transcript.transcript.trim().to_owned();
    let (parse, parse_error) = if parse_wanted && !text.is_empty() {
        let request = ParseRequest {
            text: text.clone(),
            exercise_id: query.exercise_id,
            choice: query.choice,
            zone: query.zone,
        };
        match parse_request(&voice.coach, request).await {
            Ok(outcome) => (Some(outcome), None),
            Err((_, message)) => (None, Some(message)),
        }
    } else {
        (None, None)
    };
    log(event(
        "ok",
        Some(clip.duration_ms),
        Some(text.chars().count()),
    ));
    let view = TranscribeView {
        duration_ms: transcript
            .duration_ms
            .unwrap_or(u64::from(clip.duration_ms)),
        cook: in_cook_mode.then(|| cook_command::parse(&text)).flatten(),
        transcript: text,
        model: prefs.model,
        language: prefs.language,
        backend: connection.backend,
        parse,
        parse_error,
    };
    (no_store(), Json(view)).into_response()
}

// ---- Tests ----

#[cfg(test)]
mod tests;

/// Hex's embedded child, played by this test binary (see `tests::embedded_child_*`). Ignored
/// in normal runs; it does nothing without `FAKE_HEX_URL`.
#[cfg(test)]
#[test]
#[ignore = "run as Hex's embedded child by the voice tests"]
fn fake_hex_child() {
    use std::io::{Read, Write};
    let Ok(url) = std::env::var("FAKE_HEX_URL") else {
        return;
    };
    if let Ok(out) = std::env::var("FAKE_HEX_ENV_OUT") {
        let names: Vec<String> = std::env::vars().map(|(k, _)| k).collect();
        std::fs::write(out, names.join("\n")).unwrap();
    }
    let offset: u32 = std::env::var("FAKE_HEX_PID_OFFSET")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let ready = json!({
        "type": "ready",
        "url": url,
        "token": std::env::var("FAKE_HEX_TOKEN").unwrap_or_default(),
        "apiVersion": "2",
        "pid": std::process::id() + offset,
    });
    let mut stdout = std::io::stdout();
    // libtest has printed "test … " without a newline: start the ready line on its own.
    writeln!(stdout, "\n{ready}").unwrap();
    stdout.flush().unwrap();
    let mut lease = Vec::new();
    let _ = std::io::stdin().read_to_end(&mut lease);
}
