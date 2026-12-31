//! Notifications about the workout, under `/v1/notifications` (owner only). They go through Web Push
//! (`service`), because a locked phone runs nothing of this app.
//!
//! - `GET /`: the browsers that get them.
//! - `POST /key`: the public key a browser subscribes with. The first call makes the private one.
//! - `POST /`: adds a browser's subscription, or renews it.
//! - `DELETE /{id}`: stops them for one.
//! - `PUT /{id}/screen {visible}`: whether that browser shows the workout now.
//!
//! The owner has either these or the live timer (`live_timer`), so nothing tells them twice:
//! turning one on turns the other off.
//!
//! There are two: the suggested rest is over, and the workout paused by itself. Each is sent once,
//! at its moment or not at all. Whether it still holds is read in the same transaction that notes
//! it as sent, so none follows Ready, the next set or Finish.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    middleware::from_fn,
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use coach_core::training::rounds::Next;
use drizzle::core::{asc, expr::eq};
use futures_util::future::join_all;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use serde_json::json;

mod service;
#[cfg(test)]
pub(crate) mod tests;

use crate::auth::owner_only;
use crate::clock;
use crate::foods::clean_text;
use crate::live_timer;
use crate::plan::{NoticeKind, notices};
use crate::recipes::store::sha256_hex;
use crate::storage::{
    CoachDb, DbResult, InsertPushDevice, InsertWorkoutTold, Schema, SelectPushDevice,
    SelectWorkoutTold, StorageError, Tx, UpdatePushDevice, UpdateWorkoutTold, now, time_text,
};
pub(crate) use service::is_origin;
use service::{Sent, Service};

/// Later than this, one is no use: the owner has gone on, or the computer was asleep.
const LATE: SignedDuration = SignedDuration::from_secs(30);
/// How long a browser counts as showing the workout after it said so. It does every 5 seconds
/// shortly before there is something to tell, and says at once when it no longer shows it.
const ON_SCREEN: SignedDuration = SignedDuration::from_secs(8);
/// The clock is looked at this often while something is to come: a computer that slept, or whose
/// time was set, would else wake too late.
const LOOK: Duration = Duration::from_secs(10);
const RETRY: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub struct Push(Arc<Inner>);

struct Inner {
    db: CoachDb,
    service: Service,
    /// When each browser last said that it shows the workout.
    on_screen: Mutex<HashMap<String, Timestamp>>,
}

/// What a notification says: how the workout stands, and what comes next in it. Nothing else.
#[derive(Debug, PartialEq)]
struct Words {
    title: &'static str,
    body: String,
}

fn words(kind: NoticeKind, next: Option<&Next>) -> Words {
    let title = match kind {
        NoticeKind::Rest => "Suggested rest is over",
        NoticeKind::Pause => "Workout paused",
    };
    let body = next.map_or_else(
        || "All sets done".to_owned(),
        |next| {
            let names = next.names.join(" + ");
            let what = if next.superset { "Round" } else { "Set" };
            format!("{what} {} of {} · {names}", next.round, next.rounds)
        },
    );
    Words { title, body }
}

fn kind_name(kind: NoticeKind) -> &'static str {
    match kind {
        NoticeKind::Rest => "rest",
        NoticeKind::Pause => "pause",
    }
}

fn devices(tx: &Tx<'_>, s: Schema) -> DbResult<Vec<SelectPushDevice>> {
    let table = s.push_device;
    tx.select(())
        .from(table)
        .order_by((asc(table.added_at), asc(table.id)))
        .all()
}

/// One that is due now, and until when it is worth sending.
struct Due {
    kind: NoticeKind,
    since: Timestamp,
    words: Words,
    until: Timestamp,
}

/// What is due now, and when the next one will be. Late ones, and ones already told, are neither.
fn look(tx: &Tx<'_>, s: Schema) -> DbResult<(Vec<Due>, Option<Timestamp>)> {
    let now = clock::now();
    let told: Vec<SelectWorkoutTold> = tx.select(()).from(s.workout_told).all()?;
    let mut due = Vec::new();
    let mut next = None;
    for notice in notices(tx, s)? {
        let since = time_text(notice.since);
        let known = told.iter().find(|row| row.kind == kind_name(notice.kind));
        if known.is_some_and(|row| row.since >= since) {
            continue;
        }
        if notice.at > now {
            next = Some(next.map_or(notice.at, |next: Timestamp| next.min(notice.at)));
        } else if now.duration_since(notice.at) <= LATE {
            due.push(Due {
                kind: notice.kind,
                since: notice.since,
                words: words(notice.kind, notice.next.as_ref()),
                until: notice.at + LATE,
            });
        }
    }
    Ok((due, next))
}

impl Push {
    pub fn new(db: CoachDb, key_file: PathBuf, stand_in: Option<String>) -> Self {
        Self(Arc::new(Inner {
            db,
            service: Service::new(key_file, stand_in),
            on_screen: Mutex::default(),
        }))
    }

    /// Sends them as they come due, for as long as the server runs.
    pub fn spawn(&self) {
        let push = self.clone();
        let mut changes = push.0.db.changes();
        tokio::spawn(async move {
            loop {
                let wait = match push.tell().await {
                    Ok(Some(next)) => until(next).min(LOOK),
                    // Nothing to come until something changes.
                    Ok(None) => Duration::MAX,
                    Err(_) => {
                        eprintln!("Notifications: the database didn't answer.");
                        RETRY
                    }
                };
                tokio::select! {
                    _ = changes.changed() => {}
                    () = tokio::time::sleep(wait) => {}
                }
            }
        });
    }

    /// Sends what is due and answers when the next one will be.
    async fn tell(&self) -> Result<Option<Timestamp>, StorageError> {
        let db = &self.0.db;
        let (any, next) = db
            .read(|tx, s| {
                if devices(tx, s)?.is_empty() {
                    return Ok((false, None));
                }
                let (due, next) = look(tx, s)?;
                Ok((!due.is_empty(), next))
            })
            .await?;
        if !any {
            return Ok(next);
        }
        let (due, devices, next) = db
            .write(|tx, s| {
                let (due, next) = look(tx, s)?;
                for due in &due {
                    let since = time_text(due.since);
                    tx.insert(s.workout_told)
                        .values([InsertWorkoutTold::new(kind_name(due.kind), &since)])
                        .on_conflict(s.workout_told.kind)
                        .do_update(UpdateWorkoutTold::default().with_since(&since))
                        .execute()?;
                }
                Ok((due, devices(tx, s)?, next))
            })
            .await?;
        // Nobody rests in a workout that has paused, so there is one at most.
        if let Some(due) = due.into_iter().next_back() {
            let elsewhere = devices
                .into_iter()
                .filter(|one| !self.is_on_screen(&one.id));
            join_all(elsewhere.map(|device| self.send(device, &due))).await;
        }
        Ok(next)
    }

    fn is_on_screen(&self, id: &str) -> bool {
        let seen = self.0.on_screen.lock().expect("no panic while it is held");
        seen.get(id)
            .is_some_and(|at| clock::now().duration_since(*at) <= ON_SCREEN)
    }

    async fn send(&self, device: SelectPushDevice, due: &Due) {
        let id = device.id.clone();
        let sent = self.0.service.send(device, &due.words, due.until).await;
        let kept = match sent {
            Sent::Taken => {
                self.0
                    .db
                    .write(move |tx, s| {
                        tx.update(s.push_device)
                            .set(UpdatePushDevice::default().with_last_sent_at(now()))
                            .r#where(eq(s.push_device.id, id))
                            .execute()
                    })
                    .await
            }
            Sent::Gone => self.0.db.write(move |tx, s| forget(tx, s, &id)).await,
            // Not again: it might arrive twice, or late.
            Sent::Failed(why) => {
                eprintln!("A notification wasn't sent: {why}.");
                Ok(0)
            }
        };
        if kept.is_err() {
            eprintln!("Notifications: the database didn't answer.");
        }
    }
}

fn until(at: Timestamp) -> Duration {
    Duration::try_from(at.duration_since(clock::now())).unwrap_or_default()
}

/// The live timer shows it instead: no browser gets any more.
pub(crate) fn forget_all(tx: &Tx<'_>, s: Schema) -> DbResult<u64> {
    tx.delete(s.push_device).r#where(true).execute()
}

fn forget(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<u64> {
    tx.delete(s.push_device)
        .r#where(eq(s.push_device.id, id))
        .execute()
}

// ---- Requests ----

pub fn routes(push: Push) -> Router {
    Router::new()
        .route("/", get(list).post(add))
        .route("/key", post(key))
        .route("/{id}", delete(remove))
        .route("/{id}/screen", put(screen))
        .route_layer(from_fn(owner_only))
        .with_state(push)
}

fn problem(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "message": message }))).into_response()
}

/// The error isn't logged: it could quote a subscription.
fn unavailable(_: StorageError) -> Response {
    eprintln!("Notification storage unavailable.");
    problem(
        StatusCode::SERVICE_UNAVAILABLE,
        "Couldn't reach your notification settings. Try again.",
    )
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DeviceView {
    id: String,
    name: String,
    added_at: String,
    /// Null before the first.
    last_sent_at: Option<String>,
}

impl From<SelectPushDevice> for DeviceView {
    fn from(row: SelectPushDevice) -> Self {
        Self {
            id: row.id,
            name: row.name,
            added_at: row.added_at,
            last_sent_at: row.last_sent_at,
        }
    }
}

async fn list(State(push): State<Push>) -> Response {
    match push.0.db.read(devices).await {
        Ok(rows) => {
            let devices: Vec<DeviceView> = rows.into_iter().map(Into::into).collect();
            Json(json!({ "devices": devices })).into_response()
        }
        Err(error) => unavailable(error),
    }
}

async fn key(State(push): State<Push>) -> Response {
    match push.0.service.public_key() {
        Ok(key) => Json(json!({ "key": key })).into_response(),
        Err(why) => {
            eprintln!("The key for notifications: {why}");
            problem(
                StatusCode::SERVICE_UNAVAILABLE,
                "The coach couldn't make its key for notifications. Its log says why.",
            )
        }
    }
}

/// A subscription as a browser writes it, and where it came from.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewDevice {
    name: String,
    origin: String,
    endpoint: String,
    keys: Keys,
}

#[derive(Deserialize)]
struct Keys {
    p256dh: String,
    auth: String,
}

async fn add(State(push): State<Push>, input: Result<Json<NewDevice>, JsonRejection>) -> Response {
    // The rejection isn't repeated back: it can quote the body.
    let refused = |message| problem(StatusCode::UNPROCESSABLE_ENTITY, message);
    let Ok(Json(new)) = input else {
        return refused("That isn't a subscription for notifications.");
    };
    let bytes = |text: &str| URL_SAFE_NO_PAD.decode(text.trim_end_matches('=')).ok();
    let (Some(public_key), Some(auth)) = (bytes(&new.keys.p256dh), bytes(&new.keys.auth)) else {
        return refused("That isn't a subscription for notifications.");
    };
    if !push.0.service.knows(&new.endpoint) {
        return refused("This browser's push service isn't one the coach knows.");
    }
    if service::browser_key(&public_key).is_none() || auth.len() != 16 {
        return refused("That isn't a subscription for notifications.");
    }
    if !is_origin(&new.origin) {
        return refused("Open the app at its https address to turn on notifications.");
    }
    let name = clean_text(&new.name, 80).ok().flatten();
    let name = name.unwrap_or_else(|| "A browser".to_owned());
    let id = sha256_hex(&new.endpoint);
    let saved = push
        .0
        .db
        .write(move |tx, s| {
            live_timer::turn_off(tx, s)?;
            tx.insert(s.push_device)
                .values([InsertPushDevice::new(
                    &id,
                    &name,
                    &new.endpoint,
                    public_key.clone(),
                    auth.clone(),
                    &new.origin,
                    now(),
                )])
                .on_conflict(s.push_device.id)
                .do_update(
                    UpdatePushDevice::default()
                        .with_name(&name)
                        .with_public_key(public_key)
                        .with_auth(auth)
                        .with_origin(&new.origin),
                )
                .execute()?;
            Ok(id)
        })
        .await;
    match saved {
        Ok(id) => (StatusCode::CREATED, Json(json!({ "id": id }))).into_response(),
        Err(error) => unavailable(error),
    }
}

/// One that is already gone counts as removed.
async fn remove(State(push): State<Push>, Path(id): Path<String>) -> Response {
    match push.0.db.write(move |tx, s| forget(tx, s, &id)).await {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => unavailable(error),
    }
}

#[derive(Deserialize)]
struct Screen {
    visible: bool,
}

async fn screen(
    State(push): State<Push>,
    Path(id): Path<String>,
    Json(Screen { visible }): Json<Screen>,
) -> Response {
    let known = push
        .0
        .db
        .read({
            let id = id.clone();
            move |tx, s| Ok(devices(tx, s)?.iter().any(|one| one.id == id))
        })
        .await;
    let known = match known {
        Ok(known) => known,
        Err(error) => return unavailable(error),
    };
    let mut seen = push.0.on_screen.lock().expect("no panic while it is held");
    if visible && known {
        seen.insert(id, clock::received());
    } else {
        seen.remove(&id);
    }
    StatusCode::NO_CONTENT.into_response()
}
