use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, get},
};
use coach_core::nutrition::{FoodEntry, FoodInput, Nutrient, totals};
use drizzle::core::expr::eq;
use serde::Serialize;
use time::{Date, macros::format_description};
use uuid::Uuid;

use crate::storage::{CoachDb, DbResult, Schema, SelectFoodLog, Tx};

pub fn routes(db: CoachDb) -> Router {
    Router::new()
        .route("/diary/{day}", get(diary).post(log_food))
        .route("/diary/{day}/{request_id}", delete(remove_food))
        .with_state(db)
}

#[derive(Serialize)]
struct Diary {
    entries: Vec<FoodEntry>,
    nutrients: [Nutrient; 4],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EntryRecord {
    request_id: String,
    day: String,
    #[serde(flatten)]
    entry: FoodEntry,
}

/// One diary entry as the change feed sends it, with its day.
pub(crate) fn sync_record(
    tx: &Tx<'_>,
    s: Schema,
    request_id: &str,
) -> DbResult<Option<serde_json::Value>> {
    let row: Option<SelectFoodLog> = tx
        .select(())
        .from(s.food_log)
        .r#where(eq(s.food_log.request_id, request_id))
        .get()?;
    row.map(|row| {
        Ok(serde_json::to_value(EntryRecord {
            request_id: row.request_id,
            day: row.day,
            entry: row.payload,
        })?)
    })
    .transpose()
}

fn valid_day(day: &str) -> bool {
    Date::parse(day, format_description!("[year]-[month]-[day]")).is_ok()
}

async fn diary(
    State(db): State<CoachDb>,
    Path(day): Path<String>,
) -> Result<Json<Diary>, StatusCode> {
    if !valid_day(&day) {
        return Err(StatusCode::NOT_FOUND);
    }
    let (entries, (_, goal)) =
        tokio::try_join!(db.food_entries(day), db.read_goal()).map_err(|error| {
            eprintln!("Unable to open diary: {error}");
            StatusCode::SERVICE_UNAVAILABLE
        })?;
    let nutrients = totals(&entries, &goal);
    Ok(Json(Diary { entries, nutrients }))
}

/// Takes back what one `requestId` logged that day. Already gone counts as done, so a retry is safe.
async fn remove_food(
    State(db): State<CoachDb>,
    Path((day, request_id)): Path<(String, Uuid)>,
) -> StatusCode {
    match db.remove_food(request_id.to_string(), day).await {
        Ok(()) => StatusCode::NO_CONTENT,
        Err(error) => {
            eprintln!("Unable to remove diary entry: {error}");
            StatusCode::SERVICE_UNAVAILABLE
        }
    }
}

async fn log_food(
    State(db): State<CoachDb>,
    Path(day): Path<String>,
    Json(input): Json<FoodInput>,
) -> Result<StatusCode, (StatusCode, &'static str)> {
    if !valid_day(&day) {
        return Err((StatusCode::NOT_FOUND, "Choose a valid diary date."));
    }
    let id = input.request_id.to_string();
    let entry = input
        .entry()
        .map_err(|message| (StatusCode::UNPROCESSABLE_ENTITY, message))?;
    match db.log_food(id, day, entry).await {
        Ok(true) => Ok(StatusCode::NO_CONTENT),
        Ok(false) => Err((
            StatusCode::CONFLICT,
            "This form was already used. Reload to log another item.",
        )),
        Err(error) => {
            eprintln!("Unable to write diary entry: {error}");
            Err((
                StatusCode::SERVICE_UNAVAILABLE,
                "Couldn’t confirm the food was logged. Try again.",
            ))
        }
    }
}
