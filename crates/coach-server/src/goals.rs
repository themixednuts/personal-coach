use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use coach_core::goals::{Goal, GoalInput};
use serde::Serialize;

use crate::storage::CoachDb;

pub fn routes(db: CoachDb) -> Router {
    Router::new().route("/", get(read).put(save)).with_state(db)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GoalView {
    version: u32,
    goal: Goal,
    carbs_g: Option<i32>,
}

async fn read(State(db): State<CoachDb>) -> Result<Json<GoalView>, StatusCode> {
    let (version, goal) = db.read_goal().await.map_err(|error| {
        eprintln!("Unable to read goals: {error}");
        StatusCode::SERVICE_UNAVAILABLE
    })?;
    Ok(Json(GoalView {
        version,
        carbs_g: goal.carbs_g(),
        goal,
    }))
}

async fn save(
    State(db): State<CoachDb>,
    Json(input): Json<GoalInput>,
) -> Result<StatusCode, (StatusCode, &'static str)> {
    let goal = input
        .validate()
        .map_err(|message| (StatusCode::UNPROCESSABLE_ENTITY, message))?;
    match db.save_goal(input.version, goal).await {
        Ok(true) => Ok(StatusCode::NO_CONTENT),
        Ok(false) => Err((
            StatusCode::CONFLICT,
            "Goals changed in another tab. Reload before saving.",
        )),
        Err(error) => {
            eprintln!("Unable to save goals: {error}");
            Err((
                StatusCode::SERVICE_UNAVAILABLE,
                "Couldn’t confirm your goals were saved. Try again.",
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::foods::tests::temp_db;

    #[tokio::test]
    async fn cuisine_preferences_round_trip_and_unknown_ids_are_refused() {
        let (db, path) = temp_db("goals-cuisines");
        let input = |cuisines: serde_json::Value| {
            Json(
                serde_json::from_value::<GoalInput>(json!({
                    "version": 0, "weightLb": "", "heightIn": "", "exercise": "",
                    "calories": "2200", "proteinG": "", "fatG": "",
                    "cuisinePreferences": cuisines
                }))
                .unwrap(),
            )
        };
        assert_eq!(
            save(State(db.clone()), input(json!(["klingon"])))
                .await
                .unwrap_err()
                .0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            save(State(db.clone()), input(json!(["thai", "mexican"]))).await,
            Ok(StatusCode::NO_CONTENT)
        );
        let Json(view) = read(State(db.clone())).await.unwrap();
        let view = serde_json::to_value(view).unwrap();
        assert_eq!(view["version"], 1);
        assert_eq!(
            view["goal"]["cuisinePreferences"],
            json!(["thai", "mexican"])
        );
        drop(db);
        let _ = std::fs::remove_file(path);
    }
}
