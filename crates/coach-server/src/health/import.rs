//! What the iPhone's Shortcuts app sends from Apple Health.
//!
//! - `POST /v1/health/import`: one kind of sample, one or many (`coach_core::health_import` has
//!   the format). Sending it again changes nothing. 200 when anything was accepted, 422 when
//!   nothing was.
//! - `GET /v1/health/import`: whether the key works. It says nothing about the owner's data.
//! - `GET /v1/health/received`: the latest import of each kind, for Settings > Apple Health.
//!
//! Import answers are plain text, because a shortcut shows an answer as it is. A caller that
//! accepts `application/json` gets the counts too.

use axum::{
    Extension, Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, State, rejection::BytesRejection},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use coach_core::health_import::{self, Counts, Kind, Readings, Refusal, Unreadable};
use drizzle::core::expr::{eq, is_null};
use jiff::Timestamp;
use serde::Serialize;
use serde_json::json;

use super::{no_store, unavailable, workouts};
use crate::auth::Caller;
use crate::body;
use crate::storage::{
    CoachDb, DbResult, InsertHealthReceipt, Schema, SelectBodyWeight, SelectDeviceToken,
    SelectHealthReceipt, SelectHealthWorkout, StorageError, Tx, now, nullable,
};

/// Room for `MAX_SAMPLES` workouts.
const MAX_BODY: usize = 1024 * 1024;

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
}

fn count(outcomes: impl Iterator<Item = DbResult<Imported>>) -> DbResult<Counts> {
    let mut counts = Counts::default();
    for outcome in outcomes {
        *match outcome? {
            Imported::Added => &mut counts.added,
            Imported::Updated => &mut counts.updated,
            Imported::AlreadyThere => &mut counts.already_there,
            Imported::KeptRemoved => &mut counts.kept_removed,
        } += 1;
    }
    Ok(counts)
}

// ---- Answers ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Refused {
    /// Its place in the request, from 1.
    item: usize,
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
    refused: Vec<Refused>,
    left_out: Vec<String>,
}

impl Answer {
    fn new(message: String, counts: Counts, refused: Vec<Refusal>, left_out: Vec<String>) -> Self {
        Self {
            message,
            added: counts.added,
            updated: counts.updated,
            already_there: counts.already_there,
            kept_removed: counts.kept_removed,
            refused: refused
                .into_iter()
                .map(|Refusal { item, reason }| Refused { item, reason })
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

/// A request nothing could be read from.
fn unread(headers: &HeaderMap, status: StatusCode, reason: String) -> Response {
    answer(
        headers,
        status,
        Answer::new(reason, Counts::default(), Vec::new(), Vec::new()),
    )
}

fn storage_down(headers: &HeaderMap, error: StorageError) -> Response {
    eprintln!("Health import storage unavailable: {error}");
    unread(
        headers,
        StatusCode::SERVICE_UNAVAILABLE,
        "Personal Coach couldn't save this. Nothing was added. Run the shortcut again.".into(),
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
                "That's too much at once. Lower the limit in the shortcut's Find action.".into(),
            );
        }
        Err(_) => {
            return unread(
                &headers,
                StatusCode::BAD_REQUEST,
                "The request was cut off. Run the shortcut again.".into(),
            );
        }
    };
    let sender = match caller {
        Caller::Owner => None,
        Caller::Device(id) | Caller::Shortcuts(id) => Some(id),
    };
    let batch = match health_import::read(&body, Timestamp::now()) {
        Ok(batch) => batch,
        Err(Unreadable { kind, reason }) => {
            if let Some(kind) = kind {
                let said = reason.clone();
                let saved = db
                    .write(move |tx, s| record(tx, s, kind, sender.as_deref(), &said, true))
                    .await;
                if let Err(error) = saved {
                    return storage_down(&headers, error);
                }
            }
            return unread(&headers, StatusCode::UNPROCESSABLE_ENTITY, reason);
        }
    };
    let saved = db
        .write(move |tx, s| {
            let counts = match batch.readings {
                Readings::Weight(readings) => {
                    count(readings.into_iter().map(|one| body::import(tx, s, one)))?
                }
                Readings::Workout(readings) => {
                    count(readings.into_iter().map(|one| workouts::import(tx, s, one)))?
                }
            };
            let message =
                health_import::report(batch.kind, &counts, &batch.refused, &batch.left_out);
            let problem = !batch.refused.is_empty() || !batch.left_out.is_empty();
            record(tx, s, batch.kind, sender.as_deref(), &message, problem)?;
            let status = if counts.accepted() == 0 {
                StatusCode::UNPROCESSABLE_ENTITY
            } else {
                StatusCode::OK
            };
            Ok((
                status,
                Answer::new(message, counts, batch.refused, batch.left_out),
            ))
        })
        .await;
    match saved {
        Ok((status, said)) => answer(&headers, status, said),
        Err(error) => storage_down(&headers, error),
    }
}

/// Keeps the latest answer of each kind. A problem stays until a newer one, with its own time:
/// a shortcut that sends workouts one by one would otherwise hide it with the next.
fn record(
    tx: &Tx<'_>,
    s: Schema,
    kind: Kind,
    sender: Option<&str>,
    message: &str,
    problem: bool,
) -> DbResult<()> {
    let receipts = s.health_receipt;
    let earlier: Option<SelectHealthReceipt> = tx
        .select(())
        .from(receipts)
        .r#where(eq(receipts.kind, kind.as_str()))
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
        .r#where(eq(receipts.kind, kind.as_str()))
        .execute()?;
    tx.insert(receipts)
        .values([InsertHealthReceipt::new(kind.as_str(), at, message)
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

/// A kind that never arrived isn't listed.
async fn received(State(db): State<CoachDb>) -> Response {
    let found = db
        .read(|tx, s| {
            let mut list = Vec::new();
            for kind in Kind::ALL {
                let row: Option<SelectHealthReceipt> = tx
                    .select(())
                    .from(s.health_receipt)
                    .r#where(eq(s.health_receipt.kind, kind.as_str()))
                    .get()?;
                let Some(row) = row else { continue };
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
            Ok(list)
        })
        .await;
    match found {
        Ok(list) => (no_store(), Json(json!({ "received": list }))).into_response(),
        Err(error) => unavailable(error),
    }
}

#[cfg(test)]
mod tests;
