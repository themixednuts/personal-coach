//! What an iPhone sends from Apple Health, through the App Store app Actually Free Health Data or
//! a shortcut (`coach_core::health_import` has both formats).
//!
//! - `POST /v1/health/import`: samples, one or many. Sending them again changes nothing.
//! - `GET /v1/health/import`: whether the key works. It says nothing about the owner's data.
//! - `GET /v1/health/received`: the latest of each kind, for Settings > Apple Health.
//!
//! The app moves on only after a 2xx, and sends the same page again after anything else, before
//! everything that comes after it. So it gets 200 once a page is stored, even with refusals: those
//! would be refused every time, and Settings shows them. An error means the page may work later:
//! 503 when it couldn't be stored, 422 for a format from a newer app, 413 for a page with GPS
//! routes that is too big, 401 for a key that was removed.
//!
//! A shortcut shows the answer to the owner, so it gets 422 when nothing was accepted.
//!
//! Answers are plain text, because both show an answer as it is. A caller that accepts
//! `application/json` gets the counts too.

use axum::{
    Extension, Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, State, rejection::BytesRejection},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use coach_core::health_import::{
    self, Batch, Counts, Kind, Readings, Refusal, Sent, Unreadable, app::Page,
};
use drizzle::core::expr::{eq, max};
use jiff::Timestamp;
use serde::Serialize;
use serde_json::json;

use super::{arrival, no_store, readings, unavailable, workouts};
use crate::auth::Caller;
use crate::body;
use crate::storage::{
    CoachDb, DbResult, InsertHealthReceipt, Schema, SelectDeviceToken, StorageError, Tx, now,
    nullable, time_text,
};

/// The app's largest page, 5,000 workouts, is under 2 MB. The rest is for GPS routes, about 200 KB
/// for an hour outdoors: they aren't kept, but refusing them would hold back the workouts.
const MAX_BODY: usize = 64 * 1024 * 1024;
/// The receipt of "Send test".
const TEST: &str = "test";
const TEST_ANSWER: &str = "Test received. Personal Coach is ready. Tap Save in the app to start.";

pub fn routes(db: CoachDb) -> Router {
    Router::new()
        .route("/import", post(receive).get(check))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .route("/received", get(received))
        .with_state(db)
}

/// What storing one reading did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Imported {
    Added,
    Updated,
    AlreadyThere,
    KeptRemoved,
    /// Apple Health said it was deleted before this copy came.
    Late,
}

/// What a request says about how far the phone is with a kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum History {
    /// Nothing new: a shortcut, a test, or a page of what was already here.
    Unknown,
    /// A full page that starts here, so more follows.
    UpTo(Timestamp),
    /// The app has no more of it.
    AllHere,
}

fn count(outcomes: impl Iterator<Item = DbResult<Imported>>) -> DbResult<Counts> {
    let mut counts = Counts::default();
    for outcome in outcomes {
        *match outcome? {
            Imported::Added => &mut counts.added,
            Imported::Updated => &mut counts.updated,
            Imported::AlreadyThere => &mut counts.already_there,
            Imported::KeptRemoved => &mut counts.kept_removed,
            Imported::Late => &mut counts.late,
        } += 1;
    }
    Ok(counts)
}

// ---- Answers ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Refused {
    /// Its place in the request, or its time.
    which: String,
    reason: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Answer {
    message: String,
    added: usize,
    updated: usize,
    already_there: usize,
    kept_removed: usize,
    deleted: usize,
    late: usize,
    refused: Vec<Refused>,
    left_out: Vec<String>,
}

impl Answer {
    fn words(message: impl Into<String>) -> Self {
        Self::new(message.into(), Counts::default(), Vec::new(), Vec::new())
    }

    fn new(message: String, counts: Counts, refused: Vec<Refusal>, left_out: Vec<String>) -> Self {
        Self {
            message,
            added: counts.added,
            updated: counts.updated,
            already_there: counts.already_there,
            kept_removed: counts.kept_removed,
            deleted: counts.deleted,
            late: counts.late,
            refused: refused
                .into_iter()
                .map(|Refusal { which, reason }| Refused { which, reason })
                .collect(),
            left_out,
        }
    }
}

fn answer(headers: &HeaderMap, status: StatusCode, answer: Answer) -> Response {
    let wants_json = headers
        .get(header::ACCEPT)
        .and_then(|accept| accept.to_str().ok())
        .is_some_and(|accept| accept.contains("application/json"));
    if wants_json {
        (status, no_store(), Json(answer)).into_response()
    } else {
        (status, no_store(), answer.message).into_response()
    }
}

/// A request nothing was stored from.
fn unread(headers: &HeaderMap, status: StatusCode, reason: impl Into<String>) -> Response {
    answer(headers, status, Answer::words(reason))
}

fn storage_down(headers: &HeaderMap, error: StorageError) -> Response {
    eprintln!("Health import storage unavailable: {error}");
    unread(
        headers,
        StatusCode::SERVICE_UNAVAILABLE,
        "Personal Coach couldn't save this. Nothing was added, and it's safe to send it again.",
    )
}

// ---- Receiving ----

async fn check() -> Response {
    (
        no_store(),
        "This key works. It can add data from Apple Health, and read nothing.",
    )
        .into_response()
}

async fn receive(
    State(db): State<CoachDb>,
    Extension(caller): Extension<Caller>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let body = match body {
        Ok(body) => body,
        Err(rejection) if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE => {
            return unread(
                &headers,
                StatusCode::PAYLOAD_TOO_LARGE,
                "That's too much at once. In Actually Free Health Data, turn off Include GPS routes or lower the batch size. In a shortcut, lower the limit of its Find action.",
            );
        }
        Err(_) => {
            return unread(
                &headers,
                StatusCode::BAD_REQUEST,
                "The request was cut off. Send it again.",
            );
        }
    };
    let sender = match caller {
        Caller::Owner => None,
        Caller::Device(id) | Caller::Key(id) => Some(id),
    };
    let sent = match health_import::read(&body, crate::clock::now()) {
        Ok(sent) => sent,
        Err(Unreadable { kind, reason }) => {
            if let Some(kind) = kind {
                let said = reason.clone();
                let saved = db
                    .write(move |tx, s| {
                        record(
                            tx,
                            s,
                            kind.as_str(),
                            sender.as_deref(),
                            (&said, true),
                            History::Unknown,
                        )
                    })
                    .await;
                if let Err(error) = saved {
                    return storage_down(&headers, error);
                }
            }
            return unread(&headers, StatusCode::UNPROCESSABLE_ENTITY, reason);
        }
    };
    // Everything in a request is stored, or none of it.
    let saved = db
        .write(move |tx, s| match sent {
            Sent::Shortcut(batch) => {
                let (said, accepted) = store(tx, s, batch, sender.as_deref(), false)?;
                let status = if accepted == 0 {
                    StatusCode::UNPROCESSABLE_ENTITY
                } else {
                    StatusCode::OK
                };
                Ok((status, said))
            }
            Sent::App(page) => Ok((StatusCode::OK, turn_page(tx, s, page, sender.as_deref())?)),
        })
        .await;
    match saved {
        Ok((status, said)) => answer(&headers, status, said),
        Err(error) => storage_down(&headers, error),
    }
}

/// Stores one kind and its receipt. Also says how many readings found their place.
fn store(
    tx: &Tx<'_>,
    s: Schema,
    batch: Batch,
    sender: Option<&str>,
    from_app: bool,
) -> DbResult<(Answer, usize)> {
    let more_from = batch.more_follows(crate::clock::now());
    let mut counts = match batch.readings {
        Readings::Weight(readings) => {
            count(readings.into_iter().map(|one| body::import(tx, s, one)))?
        }
        Readings::Workout(readings) => {
            count(readings.into_iter().map(|one| workouts::import(tx, s, one)))?
        }
        Readings::Measured(readings) => match readings::code(batch.kind) {
            Some(code) => readings::import(tx, s, code, readings)?,
            None => Counts::default(),
        },
        Readings::Sleep(readings) => readings::import_sleep(tx, s, readings)?,
    };
    match (batch.kind, readings::code(batch.kind)) {
        (_, Some(code)) => counts.deleted = readings::forget(tx, s, code, &batch.deleted)?,
        (Kind::Sleep, _) => counts.deleted = readings::forget_sleep(tx, s, &batch.deleted)?,
        (kind, _) => {
            for id in &batch.deleted {
                counts.deleted += usize::from(if kind == Kind::Weight {
                    body::forget(tx, s, id)?
                } else {
                    workouts::forget(tx, s, id)?
                });
            }
        }
    }
    let message = health_import::report(batch.kind, &counts, &batch.refused, &batch.left_out);
    let problem = !batch.refused.is_empty() || !batch.left_out.is_empty();
    let history = match more_from {
        _ if !from_app => History::Unknown,
        Some(from) if counts.added > 0 => History::UpTo(from),
        Some(_) => History::Unknown,
        None => History::AllHere,
    };
    record(
        tx,
        s,
        batch.kind.as_str(),
        sender,
        (&message, problem),
        history,
    )?;
    Ok((
        Answer::new(message, counts, batch.refused, batch.left_out),
        counts.accepted(),
    ))
}

/// Stores a page from the app. It sends one kind at a time, but a page may hold several.
fn turn_page(tx: &Tx<'_>, s: Schema, page: Page, sender: Option<&str>) -> DbResult<Answer> {
    if page.test {
        record(tx, s, TEST, sender, (TEST_ANSWER, false), History::Unknown)?;
        return Ok(Answer::words(TEST_ANSWER));
    }
    let mut all = Answer::words("");
    let mut messages = Vec::new();
    for batch in page.batches {
        let (said, _) = store(tx, s, batch, sender, true)?;
        all.added += said.added;
        all.updated += said.updated;
        all.already_there += said.already_there;
        all.kept_removed += said.kept_removed;
        all.deleted += said.deleted;
        all.late += said.late;
        all.refused.extend(said.refused);
        all.left_out.extend(said.left_out);
        messages.push(said.message);
    }
    for held in page.held {
        let kind = held.kind.clone();
        let counts = readings::hold(tx, s, held)?;
        all.added += counts.added;
        all.already_there += counts.already_there;
        all.deleted += counts.deleted;
        all.late += counts.late;
        messages.push(format!(
            "{kind} is new to Personal Coach, so it's kept until an update can use it."
        ));
    }
    all.message = if messages.is_empty() {
        "Nothing to change.".into()
    } else {
        messages.join(" ")
    };
    Ok(all)
}

/// Keeps the latest answer of each kind. A problem stays until a newer one, with its own time:
/// the next page, or the next workout of a shortcut, would otherwise hide it.
fn record(
    tx: &Tx<'_>,
    s: Schema,
    kind: &str,
    sender: Option<&str>,
    (message, problem): (&str, bool),
    history: History,
) -> DbResult<()> {
    let receipts = s.health_receipt;
    let earlier = arrival::receipt(tx, s, kind)?;
    let device: Option<SelectDeviceToken> = match sender {
        Some(id) => tx
            .select(())
            .from(s.device_token)
            .r#where(eq(s.device_token.id, id))
            .get()?,
        None => None,
    };
    let at = now();
    let (earlier, dropped_until, up_to) = earlier.map_or((None, None, None), |row| {
        (
            row.problem.zip(row.problem_at),
            row.dropped_until,
            row.arrived_up_to,
        )
    });
    let up_to = match history {
        History::Unknown => up_to,
        History::UpTo(from) => Some(time_text(from)),
        History::AllHere => None,
    };
    let (problem, problem_at) = if problem {
        Some((message.to_owned(), at.clone()))
    } else {
        earlier
    }
    .unzip();
    tx.delete(receipts)
        .r#where(eq(receipts.kind, kind))
        .execute()?;
    tx.insert(receipts)
        .values([InsertHealthReceipt::new(kind, at, message)
            .with_sender(nullable(device.map(|device| device.name)))
            .with_problem(nullable(problem))
            .with_problem_at(nullable(problem_at))
            .with_dropped_until(nullable(dropped_until))
            .with_arrived_up_to(nullable(up_to))])
        .execute()?;
    Ok(())
}

// ---- Settings > Apple Health ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Received {
    kind: &'static str,
    received_at: String,
    sender: Option<String>,
    answer: String,
    problem: Option<String>,
    problem_at: Option<String>,
    /// When the oldest and the newest that is here was measured or started.
    oldest_at: Option<String>,
    newest_at: Option<String>,
    /// Some of it came before Personal Coach kept this kind, and hasn't come again.
    send_again: bool,
    /// While years of history are being sent, oldest first: how far they have come.
    arrived_up_to: Option<String>,
    /// Nothing has come for longer than this owner's records leave a reason for.
    quiet: bool,
}

/// "Send test" in the app.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Tested {
    received_at: String,
    sender: Option<String>,
}

/// A kind that is kept until a later version can read it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ForLater {
    /// The app's name for it.
    kind: String,
    received_at: String,
}

/// A kind that never arrived isn't listed.
async fn received(State(db): State<CoachDb>) -> Response {
    let found = db
        .read(|tx, s| {
            let text = |second: i64| Timestamp::from_second(second).ok().map(time_text);
            let now = crate::clock::now().as_second();
            let mut list = Vec::new();
            for kind in Kind::ALL {
                let Some(row) = arrival::receipt(tx, s, kind.as_str())? else {
                    continue;
                };
                let ends = arrival::ends(tx, s, kind)?;
                let (oldest, newest) = ends.unzip();
                let heard = arrival::second(&row.received_at).unwrap_or(now);
                let quiet = match newest {
                    Some(newest) if row.arrived_up_to.is_none() => {
                        arrival::is_quiet(tx, s, kind, newest, heard, now)?
                    }
                    _ => false,
                };
                list.push(Received {
                    kind: kind.as_str(),
                    received_at: row.received_at,
                    sender: row.sender,
                    answer: row.answer,
                    problem: row.problem,
                    problem_at: row.problem_at,
                    send_again: row
                        .dropped_until
                        .and_then(|dropped| arrival::second(&dropped))
                        .is_some_and(|dropped| arrival::still_missing(dropped, oldest)),
                    arrived_up_to: row.arrived_up_to,
                    quiet,
                    oldest_at: oldest.and_then(text),
                    newest_at: newest.and_then(text),
                });
            }
            let test = arrival::receipt(tx, s, TEST)?.map(|row| Tested {
                received_at: row.received_at,
                sender: row.sender,
            });
            let held = s.health_held;
            let later: Vec<(String, Option<String>)> = tx
                .select((held.kind, max(held.received_at)))
                .from(held)
                .group_by(held.kind)
                .all()?;
            let later: Vec<ForLater> = later
                .into_iter()
                .filter_map(|(kind, at)| {
                    Some(ForLater {
                        kind,
                        received_at: at?,
                    })
                })
                .collect();
            Ok(json!({ "received": list, "test": test, "later": later }))
        })
        .await;
    match found {
        Ok(found) => (no_store(), Json(found)).into_response(),
        Err(error) => unavailable(error),
    }
}

#[cfg(test)]
pub(crate) mod tests;
