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
    self, Batch, Counts, Kind, Readings, Refusal, Sent, Unreadable,
    app::{Page, Unused},
};
use drizzle::core::expr::{eq, is_null};
use serde::Serialize;
use serde_json::json;

use super::{no_store, unavailable, workouts};
use crate::auth::Caller;
use crate::body;
use crate::storage::{
    CoachDb, DbResult, InsertHealthReceipt, Schema, SelectBodyWeight, SelectDeviceToken,
    SelectHealthReceipt, SelectHealthWorkout, StorageError, Tx, now, nullable,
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
        "This key works. It can add weight and workouts from Apple Health, and read nothing.",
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
        Caller::Device(id) | Caller::HealthKey(id) => Some(id),
    };
    let sent = match health_import::read(&body, crate::clock::now()) {
        Ok(sent) => sent,
        Err(Unreadable { kind, reason }) => {
            if let Some(kind) = kind {
                let said = reason.clone();
                let saved = db
                    .write(move |tx, s| {
                        record(tx, s, kind.as_str(), sender.as_deref(), &said, true)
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
                let (said, accepted) = store(tx, s, batch, sender.as_deref())?;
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
fn store(tx: &Tx<'_>, s: Schema, batch: Batch, sender: Option<&str>) -> DbResult<(Answer, usize)> {
    let mut counts = match batch.readings {
        Readings::Weight(readings) => {
            count(readings.into_iter().map(|one| body::import(tx, s, one)))?
        }
        Readings::Workout(readings) => {
            count(readings.into_iter().map(|one| workouts::import(tx, s, one)))?
        }
    };
    for id in &batch.deleted {
        let removed = match batch.kind {
            Kind::Weight => body::forget(tx, s, id)?,
            Kind::Workout => workouts::forget(tx, s, id)?,
        };
        counts.deleted += usize::from(removed);
    }
    let message = health_import::report(batch.kind, &counts, &batch.refused, &batch.left_out);
    let problem = !batch.refused.is_empty() || !batch.left_out.is_empty();
    record(tx, s, batch.kind.as_str(), sender, &message, problem)?;
    Ok((
        Answer::new(message, counts, batch.refused, batch.left_out),
        counts.accepted(),
    ))
}

/// Stores a page from the app. It sends one kind at a time, but a page may hold several.
fn turn_page(tx: &Tx<'_>, s: Schema, page: Page, sender: Option<&str>) -> DbResult<Answer> {
    if page.test {
        record(tx, s, TEST, sender, TEST_ANSWER, false)?;
        return Ok(Answer::words(TEST_ANSWER));
    }
    for unused in page.unused {
        let said = format!("{} isn't used yet.", unused.title());
        record(tx, s, unused.as_str(), sender, &said, false)?;
    }
    let mut all = Answer::words("");
    let mut messages = Vec::new();
    for batch in page.batches {
        let (said, _) = store(tx, s, batch, sender)?;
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
    all.message = if messages.is_empty() {
        "Nothing here that Personal Coach uses yet.".into()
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
    message: &str,
    problem: bool,
) -> DbResult<()> {
    let receipts = s.health_receipt;
    let earlier: Option<SelectHealthReceipt> = tx
        .select(())
        .from(receipts)
        .r#where(eq(receipts.kind, kind))
        .get()?;
    let device: Option<SelectDeviceToken> = match sender {
        Some(id) => tx
            .select(())
            .from(s.device_token)
            .r#where(eq(s.device_token.id, id))
            .get()?,
        None => None,
    };
    let at = now();
    let (problem, problem_at) = if problem {
        (Some(message.to_owned()), Some(at.clone()))
    } else {
        earlier.map_or((None, None), |row| (row.problem, row.problem_at))
    };
    tx.delete(receipts)
        .r#where(eq(receipts.kind, kind))
        .execute()?;
    tx.insert(receipts)
        .values([InsertHealthReceipt::new(kind, at, message)
            .with_sender(nullable(device.map(|device| device.name)))
            .with_problem(nullable(problem))
            .with_problem_at(nullable(problem_at))])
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
    /// How many from Apple Health are here now, without removed ones.
    kept: usize,
    /// When the newest of them was measured or started.
    newest_at: Option<String>,
}

/// The times of what's kept, of one kind.
fn kept(tx: &Tx<'_>, s: Schema, kind: Kind) -> DbResult<Vec<String>> {
    Ok(match kind {
        Kind::Weight => {
            let rows: Vec<SelectBodyWeight> = tx
                .select(())
                .from(s.body_weight)
                .r#where((
                    is_null(s.body_weight.deleted_at),
                    eq(s.body_weight.source, "appleHealth"),
                ))
                .all()?;
            rows.into_iter().map(|row| row.measured_at).collect()
        }
        Kind::Workout => {
            let rows: Vec<SelectHealthWorkout> = tx
                .select(())
                .from(s.health_workout)
                .r#where(is_null(s.health_workout.deleted_at))
                .all()?;
            rows.into_iter().map(|row| row.started_at).collect()
        }
    })
}

/// "Send test" in the app.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Tested {
    received_at: String,
    sender: Option<String>,
}

/// Something the app sends that isn't kept.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NotUsed {
    /// What the app's own switch for it says.
    name: &'static str,
    received_at: String,
}

/// A kind that never arrived isn't listed.
async fn received(State(db): State<CoachDb>) -> Response {
    let found = db
        .read(|tx, s| {
            let receipt = |kind: &str| -> DbResult<Option<SelectHealthReceipt>> {
                tx.select(())
                    .from(s.health_receipt)
                    .r#where(eq(s.health_receipt.kind, kind))
                    .get()
            };
            let mut list = Vec::new();
            for kind in Kind::ALL {
                let Some(row) = receipt(kind.as_str())? else {
                    continue;
                };
                let times = kept(tx, s, kind)?;
                list.push(Received {
                    kind: kind.as_str(),
                    received_at: row.received_at,
                    sender: row.sender,
                    answer: row.answer,
                    problem: row.problem,
                    problem_at: row.problem_at,
                    kept: times.len(),
                    newest_at: times.into_iter().max(),
                });
            }
            let test = receipt(TEST)?.map(|row| Tested {
                received_at: row.received_at,
                sender: row.sender,
            });
            let mut unused = Vec::new();
            for kind in Unused::ALL {
                if let Some(row) = receipt(kind.as_str())? {
                    unused.push(NotUsed {
                        name: kind.title(),
                        received_at: row.received_at,
                    });
                }
            }
            Ok(json!({ "received": list, "test": test, "unused": unused }))
        })
        .await;
    match found {
        Ok(found) => (no_store(), Json(found)).into_response(),
        Err(error) => unavailable(error),
    }
}

#[cfg(test)]
mod tests;
