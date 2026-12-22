use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::get,
};
use coach_core::nutrition::{FoodEntry, FoodInput, Nutrient, totals};
use serde::Serialize;
use time::{Date, macros::format_description};

use crate::storage::CoachDb;

pub fn routes(db: CoachDb) -> Router {
    Router::new()
        .route("/diary/{day}", get(diary).post(log_food))
        .with_state(db)
}

#[derive(Serialize)]
struct Diary {
    entries: Vec<FoodEntry>,
    nutrients: [Nutrient; 4],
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
