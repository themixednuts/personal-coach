//! What the owner wants to tell or ask at a doctor's visit, under `/v1/health/notes`.
//!
//! - `GET /`: questions, then notes, each with the newest first.
//! - `POST /`: `{ requestId, kind: "note" | "question", text, day? }`. The same request twice adds
//!   one. `day` is what a note is about, today unless it says otherwise.
//! - `DELETE /{id}` and `POST /{id}/restore`.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use drizzle::core::{
    desc,
    expr::{eq, is_null},
};
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{invalid, no_store, unavailable};
use crate::{
    clock,
    foods::valid_request_id,
    storage::{CoachDb, InsertHealthNote, SelectHealthNote, UpdateHealthNote, now, set_nullable},
};

const LONGEST: usize = 1000;

pub fn routes(db: CoachDb) -> Router {
    Router::new()
        .route("/", get(list).post(add))
        .route("/{id}", delete(remove))
        .route("/{id}/restore", post(restore))
        .with_state(db)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NoteView {
    id: String,
    kind: String,
    text: String,
    /// The day a note is about, or a question was written down.
    day: String,
}

impl From<SelectHealthNote> for NoteView {
    fn from(row: SelectHealthNote) -> Self {
        Self {
            id: row.id,
            kind: row.kind,
            text: row.text,
            day: row.day,
        }
    }
}

async fn list(State(db): State<CoachDb>) -> Response {
    let found = db
        .read(|tx, s| {
            let table = s.health_note;
            let rows: Vec<SelectHealthNote> = tx
                .select(())
                .from(table)
                .r#where(is_null(table.deleted_at))
                .order_by((desc(table.kind), desc(table.day), desc(table.created_at)))
                .all()?;
            Ok(rows.into_iter().map(NoteView::from).collect::<Vec<_>>())
        })
        .await;
    match found {
        Ok(notes) => (no_store(), Json(json!({ "notes": notes }))).into_response(),
        Err(error) => unavailable(error),
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum About {
    Note,
    Question,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NewNote {
    request_id: String,
    kind: About,
    text: String,
    #[serde(default)]
    day: Option<Date>,
}

async fn add(State(db): State<CoachDb>, Json(input): Json<NewNote>) -> Response {
    let text = input.text.trim().replace("\r\n", "\n");
    if text.is_empty() {
        return invalid("Write something first.");
    }
    if text.chars().count() > LONGEST {
        return invalid("Keep it to 1,000 characters.");
    }
    if !valid_request_id(&input.request_id) {
        return invalid("Use a UUID as requestId.");
    }
    let day = input.day.unwrap_or_else(clock::today);
    if day > clock::today() {
        return invalid("Choose today or an earlier day.");
    }
    let kind = match input.kind {
        About::Note => "note",
        About::Question => "question",
    };
    let saved = db
        .write(move |tx, s| {
            let table = s.health_note;
            tx.insert(table)
                .values([InsertHealthNote::new(
                    &input.request_id,
                    kind,
                    text,
                    day.to_string(),
                    now(),
                )])
                .on_conflict_do_nothing()
                .execute()?;
            let row: Option<SelectHealthNote> = tx
                .select(())
                .from(table)
                .r#where(eq(table.id, &input.request_id))
                .get()?;
            Ok(row.map(NoteView::from))
        })
        .await;
    match saved {
        Ok(note) => (StatusCode::CREATED, no_store(), Json(note)).into_response(),
        Err(error) => unavailable(error),
    }
}

async fn set_deleted(db: CoachDb, id: String, deleted: bool) -> Response {
    let changed = db
        .write(move |tx, s| {
            tx.update(s.health_note)
                .set(UpdateHealthNote::default().with_deleted_at(set_nullable(deleted.then(now))))
                .r#where(eq(s.health_note.id, id))
                .execute()
        })
        .await;
    match changed {
        Ok(0) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "message": "Unknown note." })),
        )
            .into_response(),
        Ok(_) => (StatusCode::NO_CONTENT, no_store()).into_response(),
        Err(error) => unavailable(error),
    }
}

async fn remove(State(db): State<CoachDb>, Path(id): Path<String>) -> Response {
    set_deleted(db, id, true).await
}

async fn restore(State(db): State<CoachDb>, Path(id): Path<String>) -> Response {
    set_deleted(db, id, false).await
}
