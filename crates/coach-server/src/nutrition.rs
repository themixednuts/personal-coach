use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::get,
};
use coach_core::nutrition::{FoodEntry, FoodInput, Nutrient, RemovedFood, totals};
use drizzle::core::expr::eq;
use jiff::{Timestamp, tz::TimeZone};
use serde::Serialize;
use time::{Date, macros::format_description};

use crate::storage::{CoachDb, DbResult, Schema, SelectFoodLog, Tx};

pub fn routes(db: CoachDb) -> Router {
    Router::new()
        .route("/diary/{day}", get(diary).post(log_food))
        .route(
            "/diary/{day}/{request_id}",
            axum::routing::delete(remove_food).put(restore_food),
        )
        .with_state(db)
}

#[derive(Serialize)]
struct Diary {
    entries: Vec<DiaryEntry>,
    nutrients: [Nutrient; 4],
}

/// An entry with its ID: what logged it, a form (a UUID) or a cooked meal (`cook:<uuid>`).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DiaryEntry {
    request_id: String,
    #[serde(flatten)]
    entry: FoodEntry,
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
    let (ids, entries): (Vec<_>, Vec<_>) = entries.into_iter().unzip();
    let nutrients = totals(&entries, &goal);
    let entries = ids
        .into_iter()
        .zip(entries)
        .map(|(request_id, entry)| DiaryEntry { request_id, entry })
        .collect();
    Ok(Json(Diary { entries, nutrients }))
}

/// Removes one entry and answers with what `restore_food` needs to put it back. Already gone is
/// `null`, so a retry is safe.
async fn remove_food(
    State(db): State<CoachDb>,
    Path((day, request_id)): Path<(String, String)>,
) -> Result<Json<Option<RemovedFood>>, StatusCode> {
    db.remove_food(request_id, day)
        .await
        .map(Json)
        .map_err(|error| {
            eprintln!("Unable to remove diary entry: {error}");
            StatusCode::SERVICE_UNAVAILABLE
        })
}

/// Undoes a removal: the same entry, ID and place in the day.
async fn restore_food(
    State(db): State<CoachDb>,
    Path((day, request_id)): Path<(String, String)>,
    Json(removed): Json<RemovedFood>,
) -> Result<StatusCode, (StatusCode, &'static str)> {
    if !valid_day(&day) {
        return Err((StatusCode::NOT_FOUND, "Choose a valid diary date."));
    }
    if removed.position < 1 || request_id.trim().is_empty() || request_id.len() > 100 {
        return Err((StatusCode::UNPROCESSABLE_ENTITY, "Reload and try again."));
    }
    let removed = RemovedFood {
        entry: (removed.entry.checked())
            .map_err(|message| (StatusCode::UNPROCESSABLE_ENTITY, message))?,
        logged_at: (removed.logged_at).filter(|at| at.parse::<Timestamp>().is_ok()),
        zone: removed.zone.filter(|zone| TimeZone::get(zone).is_ok()),
        ..removed
    };
    match db.restore_food(request_id, day, removed).await {
        Ok(true) => Ok(StatusCode::NO_CONTENT),
        Ok(false) => Err((
            StatusCode::CONFLICT,
            "This entry changed since you removed it. Reload to see it.",
        )),
        Err(error) => {
            eprintln!("Unable to restore diary entry: {error}");
            Err((
                StatusCode::SERVICE_UNAVAILABLE,
                "Couldn't put the food back. Try again.",
            ))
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
