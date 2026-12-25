//! My Plan and today's `training-context` session under `/v1/fitness/plan`. The plan is
//! one versioned JSON document.
//!
//! - `GET /` → the plan with its `version` (version 0 and no places before the first save).
//! - `PUT /` → saves the whole plan. 422 lists field errors, 409 means the version is stale
//!   (the current plan is in the body). Repeating a save that already landed succeeds.
//! - `POST /locations/presets/{commercialGym|homeGym|bodyweight}` → pre-checked equipment.
//!   Nothing is written.
//! - `GET /today?location=&minutes=&focus=` → today's generated session; overrides apply to
//!   this request only and nothing is stored.
//! - `POST /sets` → logs a set against a library exercise, optionally in an unfinished
//!   workout session (`workoutSessionId`). `GET /sets?exerciseId=` → its recent sets.
//! - `/sessions` → pinned workout sessions (`sessions`).
//! - `GET /progress` → whether it is going up (`progress`).
//! - `PUT /answers` → what the owner says about a change the plan made (`answers`).
//!
//! `PlannedSessions` puts a workout on the schedule on each of the plan's preferred days.

use std::{collections::HashMap, sync::Arc};

use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use coach_core::exercises::Exercise;
use coach_core::plan::{DayType, FieldError, LocationPreset, PlanGoal, PlanVersion, Weekday};
use coach_core::schedule::{
    AppAction, ItemKind, ScheduleDay, ScheduleItem, ScheduleSource, ScheduleTime,
};
use coach_core::sync::{EntityType, SINGLETON_ID};
use coach_core::training::{self, Unavailable};
use drizzle::core::expr::eq;
use jiff::Timestamp;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;

mod answers;
mod progress;
mod sessions;
mod sets;
#[cfg(test)]
mod simulations;

pub use sessions::summary_routes;
pub(crate) use sessions::{active as active_session, session_missing, session_record};
pub(crate) use sets::set_record;

use crate::storage::{
    CoachDb, DbResult, InsertTrainingPlan, Schema, SelectTrainingPlan, SelectWorkoutSession,
    StorageError, Tx, UpdateTrainingPlan,
};
use crate::sync::touch;

pub(crate) struct PlanState {
    db: CoachDb,
    library: Arc<[Exercise]>,
    index: HashMap<String, usize>,
}

impl PlanState {
    fn exercise(&self, id: &str) -> Option<&Exercise> {
        self.index.get(id).map(|&position| &self.library[position])
    }
}

pub(crate) fn state(db: CoachDb, library: Arc<[Exercise]>) -> Arc<PlanState> {
    let index = library
        .iter()
        .enumerate()
        .map(|(position, exercise)| (exercise.id.clone(), position))
        .collect();
    Arc::new(PlanState { db, library, index })
}

pub fn routes(db: CoachDb, library: Arc<[Exercise]>) -> Router {
    Router::new()
        .route("/", get(read).put(save))
        .route("/locations/presets/{preset}", post(preset))
        .route("/today", get(today))
        .route("/answers", put(answers::save))
        .route("/progress", get(progress::read))
        .route("/sets", get(sets::history).post(sets::record))
        .route("/sets/{id}", put(sets::correct).delete(sets::remove))
        .route("/sets/{id}/restore", post(sets::restore))
        .route("/sessions", get(sessions::current).post(sessions::start))
        .route(
            "/sessions/{id}",
            get(sessions::one)
                .patch(sessions::edit)
                .delete(sessions::discard),
        )
        .route("/sessions/{id}/choices", get(sessions::choices))
        .route("/sessions/{id}/finish", post(sessions::finish))
        .route("/sessions/{id}/reopen", post(sessions::reopen))
        .route("/sessions/{id}/restore", post(sessions::restore))
        .with_state(state(db, library))
}

// ---- Replies ----

fn reply(status: StatusCode, body: serde_json::Value) -> Response {
    (status, Json(body)).into_response()
}

fn message(status: StatusCode, text: &str) -> Response {
    reply(status, json!({ "message": text }))
}

fn invalid(errors: Vec<FieldError>) -> Response {
    reply(
        StatusCode::UNPROCESSABLE_ENTITY,
        json!({ "message": "Check the highlighted fields.", "errors": errors }),
    )
}

fn field(field: &str, text: &str) -> Response {
    invalid(vec![FieldError {
        field: field.to_owned(),
        message: text.to_owned(),
    }])
}

fn unavailable(error: StorageError) -> Response {
    eprintln!("Training plan storage unavailable: {error}");
    message(
        StatusCode::SERVICE_UNAVAILABLE,
        "Couldn't reach your training plan. Try again.",
    )
}

fn parse_body<T: DeserializeOwned>(body: &[u8]) -> Result<T, Response> {
    serde_json::from_slice(body).map_err(|error| field("", &error.to_string()))
}

// ---- Plan ----

async fn read(State(state): State<Arc<PlanState>>) -> Response {
    match state.db.read(read_plan).await {
        Ok(plan) => Json(plan).into_response(),
        Err(error) => unavailable(error),
    }
}

async fn save(State(state): State<Arc<PlanState>>, body: Bytes) -> Response {
    let mut doc: PlanVersion = match parse_body(&body) {
        Ok(doc) => doc,
        Err(response) => return response,
    };
    doc.plan.normalize();
    let errors = doc.plan.validate(|id| state.index.contains_key(id));
    if !errors.is_empty() {
        return invalid(errors);
    }
    match state.db.write(move |tx, s| save_plan(tx, s, doc)).await {
        Ok(Saved::Current(plan)) => Json(plan).into_response(),
        Ok(Saved::Stale(current)) => reply(
            StatusCode::CONFLICT,
            json!({
                "message": "Your plan changed somewhere else. Review it and save again.",
                "current": current,
            }),
        ),
        Err(error) => unavailable(error),
    }
}

async fn preset(Path(name): Path<String>) -> Response {
    match serde_json::from_value::<LocationPreset>(serde_json::Value::String(name)) {
        Ok(preset) => Json(preset.equipment()).into_response(),
        Err(_) => message(StatusCode::NOT_FOUND, "Unknown equipment preset."),
    }
}

#[derive(Deserialize)]
struct TodayQuery {
    location: Option<String>,
    minutes: Option<String>,
    focus: Option<String>,
}

async fn today(State(state): State<Arc<PlanState>>, Query(query): Query<TodayQuery>) -> Response {
    let location = query.location.filter(|value| !value.trim().is_empty());
    let minutes = match query.minutes.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(text) => match text.parse::<u16>() {
            Ok(minutes) => Some(minutes),
            Err(_) => return field("minutes", "Choose a session from 10 to 180 minutes."),
        },
    };
    let focus = match query.focus.as_deref().map(str::trim) {
        None | Some("" | "auto" | "automatic") => None,
        Some(text) => {
            match serde_json::from_value::<DayType>(serde_json::Value::String(text.to_owned())) {
                Ok(focus) => Some(focus),
                Err(_) => return field("focus", "Unknown focus."),
            }
        }
    };
    let worker = state.clone();
    let planned = state
        .db
        .read(move |tx, s| {
            let asked = sessions::Asked {
                location: location.as_deref(),
                minutes,
                focus,
            };
            sessions::plan_today(tx, s, &worker, asked)
        })
        .await;
    let planned = match planned {
        Ok(planned) => planned,
        Err(error) => return unavailable(error),
    };
    match planned {
        Ok(workout) => Json(workout).into_response(),
        Err(Unavailable::NoLocation) => reply(
            StatusCode::CONFLICT,
            json!({ "message": "Choose where you train first.", "reason": "noLocation" }),
        ),
        Err(Unavailable::UnknownLocation) => field("location", "Unknown place."),
        Err(Unavailable::InvalidMinutes) => {
            field("minutes", "Choose a session from 10 to 180 minutes.")
        }
    }
}

// ---- Storage ----

pub(crate) fn read_plan(tx: &Tx<'_>, s: Schema) -> DbResult<PlanVersion> {
    let row: Option<SelectTrainingPlan> = tx
        .select(())
        .from(s.training_plan)
        .r#where(eq(s.training_plan.id, 1))
        .get()?;
    Ok(row.map_or_else(PlanVersion::default, |row| PlanVersion {
        version: row.version,
        plan: row.payload,
    }))
}

enum Saved {
    Current(PlanVersion),
    Stale(PlanVersion),
}

fn save_plan(tx: &Tx<'_>, s: Schema, doc: PlanVersion) -> DbResult<Saved> {
    let current = read_plan(tx, s)?;
    // A retry of a save that already landed (or a no-op save) succeeds without a new version.
    if current.plan == doc.plan {
        return Ok(Saved::Current(current));
    }
    if current.version != doc.version {
        return Ok(Saved::Stale(current));
    }
    let plans = s.training_plan;
    if current.version == 0 {
        tx.insert(plans)
            .values([InsertTrainingPlan::new(1u32, doc.plan).with_id(1)])
            .execute()?;
    } else {
        tx.update(plans)
            .set(
                UpdateTrainingPlan::default()
                    .with_version(current.version + 1)
                    .with_payload(doc.plan),
            )
            .r#where(eq(plans.id, 1))
            .execute()?;
    }
    touch(tx, s, EntityType::TrainingPlan, SINGLETON_ID)?;
    Ok(Saved::Current(read_plan(tx, s)?))
}

/// SQLite's `CURRENT_TIMESTAMP` format, in UTC, so stored times compare as text.
fn sql_time(value: Timestamp) -> String {
    value
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .strftime("%F %T")
        .to_string()
}

fn parse_sql_time(value: &str) -> Option<Timestamp> {
    iso_time(value).parse().ok()
}

fn iso_time(value: &str) -> String {
    format!("{}Z", value.replace(' ', "T"))
}

/// The plan as the change feed sends it.
pub(crate) fn plan_record(tx: &Tx<'_>, s: Schema) -> DbResult<serde_json::Value> {
    Ok(serde_json::to_value(read_plan(tx, s)?)?)
}

// ---- Schedule ----

const WEEKDAYS: [Weekday; 7] = [
    Weekday::Mon,
    Weekday::Tue,
    Weekday::Wed,
    Weekday::Thu,
    Weekday::Fri,
    Weekday::Sat,
    Weekday::Sun,
];

fn goal_label(goal: PlanGoal) -> &'static str {
    match goal {
        PlanGoal::Strength => "Strength",
        PlanGoal::MuscleGrowth => "Muscle growth",
        PlanGoal::General => "General fitness",
        PlanGoal::Endurance => "Endurance",
    }
}

fn focus_label(focus: DayType) -> &'static str {
    match focus {
        DayType::FullBody => "Full body",
        DayType::Upper => "Upper",
        DayType::Lower => "Lower",
        DayType::Push => "Push",
        DayType::Pull => "Pull",
        DayType::Legs => "Legs",
    }
}

fn sets_phrase(sets: usize) -> String {
    if sets == 1 {
        "1 set".to_owned()
    } else {
        format!("{sets} sets")
    }
}

/// A workout on each of the plan's preferred days. A plan without preferred days adds
/// nothing, since its sessions aren't tied to a day.
pub struct PlannedSessions(pub CoachDb);

impl ScheduleSource for PlannedSessions {
    type Error = StorageError;

    fn id(&self) -> &'static str {
        "fitness"
    }

    async fn read(&self, day: &ScheduleDay) -> Result<Vec<ScheduleItem>, Self::Error> {
        let started_on = day.clone();
        let weekday =
            WEEKDAYS[usize::from(day.date.weekday().to_monday_zero_offset().unsigned_abs())];
        let (doc, finished_count, finished_sets, active_count, active_sets) = self
            .0
            .read(move |tx, s| {
                let doc = read_plan(tx, s)?;
                if !doc.plan.preferred_days.contains(&weekday) {
                    return Ok((doc, 0, 0, 0, 0));
                }
                let (active, finished): (Vec<_>, Vec<_>) =
                    sessions::started_on(tx, s, &started_on)?
                        .into_iter()
                        .partition(|row| row.finished_at.is_none());
                let logged = |rows: &[SelectWorkoutSession]| -> DbResult<usize> {
                    rows.iter().try_fold(0, |sum, row| {
                        Ok(sum + sets::working(&sessions::session_sets(tx, s, &row.id)?))
                    })
                };
                let (finished_sets, active_sets) = (logged(&finished)?, logged(&active)?);
                Ok((
                    doc,
                    finished.len(),
                    finished_sets,
                    active.len(),
                    active_sets,
                ))
            })
            .await?;
        if !doc.plan.preferred_days.contains(&weekday) {
            return Ok(Vec::new());
        }
        let minutes = doc
            .plan
            .session_minutes
            .unwrap_or(training::DEFAULT_SESSION_MINUTES);
        let title = match doc.plan.default_location() {
            Some(place) => format!("Workout · {} · {minutes} min", place.name),
            None => format!("Workout · {minutes} min"),
        };
        let (done, reason) = if finished_count > 0 {
            let reason = if finished_sets > 0 {
                format!("Finished · {}", sets_phrase(finished_sets))
            } else {
                "Finished".to_owned()
            };
            (true, Some(reason))
        } else if active_count > 0 {
            let reason = if active_sets > 0 {
                format!("In progress · {}", sets_phrase(active_sets))
            } else {
                "In progress".to_owned()
            };
            (false, Some(reason))
        } else {
            let reason = match doc.plan.focus {
                Some(focus) => format!("{} · {}", goal_label(doc.plan.goal), focus_label(focus)),
                None => goal_label(doc.plan.goal).to_owned(),
            };
            (false, Some(reason))
        };
        Ok(vec![ScheduleItem {
            id: format!("{}:workout", day.date),
            workspace: "fitness".to_owned(),
            title,
            reason,
            time: ScheduleTime::DueOn { date: day.date },
            kind: ItemKind::Block,
            sample: false,
            done,
            action: AppAction::new("Open today's workout", "/fitness"),
        }])
    }
}
#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, SocketAddr};

    use serde_json::Value;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, TcpStream},
    };
    use uuid::Uuid;

    use super::*;

    async fn serve(name: &str) -> (SocketAddr, std::path::PathBuf) {
        let (addr, root, _) = serve_with_db(name).await;
        (addr, root)
    }

    async fn serve_with_db(name: &str) -> (SocketAddr, std::path::PathBuf, CoachDb) {
        let root = std::env::temp_dir().join(format!(
            "coach-plan-{name}-{}-{}",
            std::process::id(),
            Timestamp::now().as_nanosecond()
        ));
        let db = CoachDb::open(&root.join("coach.sqlite3")).unwrap();
        let library = crate::exercises::Library::load().unwrap();
        let app = Router::new()
            .nest("/v1/fitness/summary", summary_routes(db.clone()))
            .nest(
                "/v1/fitness/plan",
                routes(db.clone(), library.exercises().into()),
            );
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (addr, root, db)
    }
    async fn send(
        addr: SocketAddr,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> (u16, Value) {
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        let mut stream = TcpStream::connect(addr).await.unwrap();
        stream
            .write_all(
                format!(
                    "{method} {path} HTTP/1.1\r\nhost: coach\r\nconnection: close\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        let mut response = Vec::new();
        stream.read_to_end(&mut response).await.unwrap();
        let split = response.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8_lossy(&response[..split]).to_string();
        let body = &response[split + 4..];
        (
            head[9..12].parse().unwrap(),
            serde_json::from_slice(body).unwrap_or(Value::Null),
        )
    }

    fn gym_plan(version: u64) -> Value {
        json!({
            "version": version,
            "goal": "muscleGrowth",
            "experience": "intermediate",
            "daysPerWeek": 3,
            "preferredDays": ["mon", "wed", "fri"],
            "sessionMinutes": 45,
            "splitMode": "automatic",
            "locations": [
                {
                    "id": "gym",
                    "name": "Gym",
                    "isDefault": true,
                    "equipment": ["barbell", "dumbbells", "bench", "squatRack", "cableStation", "machine", "pullUpBar"],
                    "sizes": { "dumbbellRange": { "min": 5, "max": 100, "step": 5, "unit": "lb", "adjustable": false, "count": 2 } }
                },
                { "id": "home", "name": "Home", "isDefault": false, "equipment": [] }
            ],
            "limitations": [{ "region": "knee", "severity": "modify", "active": true }],
            "exercisePrefs": { "pushups": "prefer", "barbell-deadlift": "exclude" },
            "units": "lb",
            "defaultRestSec": null,
            "includeWarmup": true
        })
    }

    #[tokio::test]
    async fn plan_saves_validate_and_reject_stale_versions() {
        let (addr, root) = serve("put").await;
        let (status, fresh) = send(addr, "GET", "/v1/fitness/plan", None).await;
        assert_eq!(status, 200);
        assert_eq!(fresh["version"], 0);
        assert_eq!(fresh["locations"], json!([]));
        assert_eq!(fresh["includeWarmup"], true);

        let mut bad = gym_plan(0);
        bad["daysPerWeek"] = json!(9);
        bad["locations"][1]["isDefault"] = json!(true);
        bad["exercisePrefs"]["not-an-exercise"] = json!("exclude");
        let (status, body) = send(addr, "PUT", "/v1/fitness/plan", Some(&bad)).await;
        assert_eq!(status, 422);
        let fields: Vec<_> = body["errors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["field"].as_str().unwrap())
            .collect();
        assert_eq!(
            fields,
            ["daysPerWeek", "locations", "exercisePrefs.not-an-exercise"]
        );
        let (status, body) = send(
            addr,
            "PUT",
            "/v1/fitness/plan",
            Some(&json!({ "version": 0, "goal": "yoga" })),
        )
        .await;
        assert_eq!(status, 422);
        assert_eq!(body["errors"][0]["field"], "");

        let (status, saved) = send(addr, "PUT", "/v1/fitness/plan", Some(&gym_plan(0))).await;
        assert_eq!(status, 200, "{saved}");
        assert_eq!(saved["version"], 1);
        assert_eq!(
            saved["locations"][0]["sizes"]["dumbbellRange"]["max"],
            100.0
        );
        // What nobody said stays unsaid.
        assert_eq!(saved["locations"][1]["sizes"]["kettlebells"], json!([]));
        assert_eq!(
            (&saved["ability"], &saved["targets"]),
            (&json!({}), &json!([]))
        );
        // Retrying the same save succeeds without a new version.
        let (status, again) = send(addr, "PUT", "/v1/fitness/plan", Some(&gym_plan(0))).await;
        assert_eq!((status, &again["version"]), (200, &json!(1)));

        let mut stale = gym_plan(0);
        stale["goal"] = json!("strength");
        let (status, conflict) = send(addr, "PUT", "/v1/fitness/plan", Some(&stale)).await;
        assert_eq!(status, 409);
        assert_eq!(conflict["current"]["goal"], "muscleGrowth");
        assert_eq!(conflict["current"]["version"], 1);
        let (status, updated) = send(
            addr,
            "PUT",
            "/v1/fitness/plan",
            Some(&{
                let mut fresh = stale.clone();
                fresh["version"] = json!(1);
                fresh
            }),
        )
        .await;
        assert_eq!((status, &updated["version"]), (200, &json!(2)));
        let (_, plan) = send(addr, "GET", "/v1/fitness/plan", None).await;
        assert_eq!(plan["goal"], "strength");
        assert_eq!(plan["limitations"][0]["region"], "knee");
        assert_eq!(
            plan["locations"][0]["equipment"],
            json!([
                "barbell",
                "dumbbells",
                "cableStation",
                "machine",
                "bench",
                "pullUpBar",
                "squatRack"
            ])
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn home_inventory_does_not_imply_a_barbell_or_a_rack() {
        use coach_core::exercises::ExerciseEquipment;

        let (addr, root) = serve("home-inventory").await;
        let mut doc = gym_plan(0);
        doc["locations"] = json!([{
            "id": "home", "name": "Home", "isDefault": true,
            "equipment": ["yogaMat", "pullUpBar", "plasticBarbell"]
        }]);
        let (status, saved) = send(addr, "PUT", "/v1/fitness/plan", Some(&doc)).await;
        assert_eq!(status, 200, "{saved}");
        assert_eq!(
            saved["locations"][0]["equipment"],
            json!(["pullUpBar", "yogaMat", "plasticBarbell"])
        );
        let (_, reread) = send(addr, "GET", "/v1/fitness/plan", None).await;
        assert_eq!(reread["locations"], saved["locations"]);

        let library = crate::exercises::Library::load().unwrap();
        let (status, workout) = send(
            addr,
            "GET",
            "/v1/fitness/plan/today?location=home&minutes=45&focus=upper",
            None,
        )
        .await;
        assert_eq!(status, 200, "{workout}");
        let exercises = workout["exercises"].as_array().unwrap();
        assert!(!exercises.is_empty());
        for planned in exercises {
            let id = planned["exerciseId"].as_str().unwrap();
            let exercise = library
                .exercises()
                .iter()
                .find(|item| item.id == id)
                .unwrap();
            assert!(
                exercise.equipment.iter().all(|item| matches!(
                    item,
                    ExerciseEquipment::BodyOnly
                        | ExerciseEquipment::PullUpBar
                        | ExerciseEquipment::YogaMat
                        | ExerciseEquipment::PlasticBarbell
                )),
                "{id} asks for equipment missing at Home"
            );
        }
        for id in ["inverted-row", "body-tricep-press"] {
            let exercise = library
                .exercises()
                .iter()
                .find(|item| item.id == id)
                .unwrap();
            assert_eq!(
                exercise.equipment,
                [ExerciseEquipment::Barbell, ExerciseEquipment::SquatRack].into()
            );
        }
        for id in ["incline-push-up-close-grip", "decline-push-up"] {
            let exercise = library
                .exercises()
                .iter()
                .find(|item| item.id == id)
                .unwrap();
            assert_eq!(exercise.equipment, [ExerciseEquipment::Bench].into());
        }
        // A pull-up bar at home is enough for a pull day.
        let (status, pull) = send(
            addr,
            "GET",
            "/v1/fitness/plan/today?location=home&focus=pull",
            None,
        )
        .await;
        assert_eq!(status, 200, "{pull}");
        assert!(
            pull["exercises"]
                .as_array()
                .unwrap()
                .iter()
                .any(|exercise| {
                    exercise["exerciseId"] == "pullups" || exercise["exerciseId"] == "chin-up"
                })
        );
        doc["version"] = saved["version"].clone();
        doc["locations"][0]["equipment"] = json!(["yogaMat", "plasticBarbell"]);
        assert_eq!(
            send(addr, "PUT", "/v1/fitness/plan", Some(&doc)).await.0,
            200
        );
        let (status, unavailable) = send(
            addr,
            "POST",
            "/v1/fitness/plan/sessions",
            Some(&json!({ "requestId": Uuid::new_v4(), "focus": "pull" })),
        )
        .await;
        assert_eq!(
            (status, unavailable["reason"].as_str()),
            (422, Some("noExercises"))
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn presets_return_equipment_without_writing() {
        let (addr, root) = serve("presets").await;
        let (status, gym) = send(
            addr,
            "POST",
            "/v1/fitness/plan/locations/presets/commercialGym",
            None,
        )
        .await;
        assert_eq!(status, 200);
        assert_eq!(gym["name"], "Commercial gym");
        assert!(
            gym["equipment"]
                .as_array()
                .unwrap()
                .contains(&json!("squatRack"))
        );
        let (_, home) = send(
            addr,
            "POST",
            "/v1/fitness/plan/locations/presets/homeGym",
            None,
        )
        .await;
        assert_eq!(
            home["equipment"],
            json!(["dumbbells", "bands", "bench", "pullUpBar"])
        );
        let (_, bodyweight) = send(
            addr,
            "POST",
            "/v1/fitness/plan/locations/presets/bodyweight",
            None,
        )
        .await;
        assert_eq!(bodyweight["equipment"], json!([]));
        let (status, _) = send(
            addr,
            "POST",
            "/v1/fitness/plan/locations/presets/spaceship",
            None,
        )
        .await;
        assert_eq!(status, 404);
        let (_, plan) = send(addr, "GET", "/v1/fitness/plan", None).await;
        assert_eq!(plan["version"], 0);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn today_generates_from_the_plan_and_overrides_without_saving() {
        let (addr, root) = serve("today").await;
        let (status, body) = send(addr, "GET", "/v1/fitness/plan/today", None).await;
        assert_eq!((status, &body["reason"]), (409, &json!("noLocation")));
        send(addr, "PUT", "/v1/fitness/plan", Some(&gym_plan(0))).await;

        let (status, workout) = send(addr, "GET", "/v1/fitness/plan/today", None).await;
        assert_eq!(status, 200, "{workout}");
        assert_eq!(workout["title"], "Full body · Gym");
        assert_eq!(workout["minutes"], 45);
        let exercises = workout["exercises"].as_array().unwrap();
        assert_eq!(exercises.len(), 6);
        for exercise in exercises {
            let eased = !exercise["lighterLoadNote"].is_null();
            let expected = match exercise["prescriptionRule"].as_str().unwrap() {
                // The plan goes easy on the knee.
                "primary" | "assistance" if eased => {
                    json!({ "kind": "reps", "low": 12, "high": 20 })
                }
                // Body mass only (the preferred push-ups): ACSM's endurance range.
                "unloaded" => json!({ "kind": "reps", "low": 10, "high": 15 }),
                _ => json!({ "kind": "reps", "low": 6, "high": 12 }),
            };
            assert_eq!(exercise["prescription"], expected, "{exercise}");
            assert!(exercise.get("loadLb").is_none());
            assert!(exercise.get("repsLow").is_none());
        }
        let rationale = &workout["rationale"];
        assert_eq!(rationale["policy"], "training-context");
        assert_eq!(rationale["split"], "fullBody");
        assert_eq!(rationale["evidence"].as_array().unwrap().len(), 8);
        // Same inputs, same session.
        let (_, again) = send(addr, "GET", "/v1/fitness/plan/today", None).await;
        assert_eq!(again, workout);

        let (_, short) = send(
            addr,
            "GET",
            "/v1/fitness/plan/today?minutes=20&focus=upper&location=home",
            None,
        )
        .await;
        assert_eq!(short["title"], "Upper body · Home");
        assert_eq!(short["dayType"], "upper");
        // Without gear there is only pushing to do.
        assert_eq!(short["exercises"].as_array().unwrap().len(), 2);
        assert_eq!(short["rationale"]["inputs"]["minutesSource"], "request");
        for bad in ["minutes=500", "minutes=abc", "focus=arms", "location=cabin"] {
            let (status, _) =
                send(addr, "GET", &format!("/v1/fitness/plan/today?{bad}"), None).await;
            assert_eq!(status, 422, "{bad}");
        }
        let (_, plan) = send(addr, "GET", "/v1/fitness/plan", None).await;
        assert_eq!(plan["version"], 1, "overrides are never saved");
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn sets_log_against_library_exercises_and_feed_history() {
        let (addr, root) = serve("sets").await;
        let first = json!({
            "requestId": Uuid::new_v4(),
            "exerciseId": "dumbbell-bench-press",
            "reps": 8,
            "loadLb": 50.5,
            "rpe": 8.5,
            "performedAt": "2026-12-01T18:30:00-05:00",
        });
        let (status, _) = send(addr, "POST", "/v1/fitness/plan/sets", Some(&first)).await;
        assert_eq!(status, 204);
        let (status, _) = send(addr, "POST", "/v1/fitness/plan/sets", Some(&first)).await;
        assert_eq!(status, 204, "a retry is idempotent");
        let mut changed = first.clone();
        changed["reps"] = json!("9");
        let (status, _) = send(addr, "POST", "/v1/fitness/plan/sets", Some(&changed)).await;
        assert_eq!(status, 409);

        // Leaving the RPE out, or giving another, is a different set.
        for rpe in [Value::Null, json!(8)] {
            let mut changed = first.clone();
            changed["rpe"] = rpe;
            let (status, _) = send(addr, "POST", "/v1/fitness/plan/sets", Some(&changed)).await;
            assert_eq!(status, 409);
        }

        // Numbers may come as form strings; an empty load means bodyweight, and an empty RPE
        // that the owner gave none.
        for (reps, load, rpe) in [("5", "", ""), ("3", "135", "7")] {
            let squat = json!({ "requestId": Uuid::new_v4(), "exerciseId": "barbell-squat", "reps": reps, "loadLb": load, "rpe": rpe });
            let (status, _) = send(addr, "POST", "/v1/fitness/plan/sets", Some(&squat)).await;
            assert_eq!(status, 204);
        }
        // Reusing a request id for a different exercise is a conflict, not a storage error.
        let reused = json!({ "requestId": first["requestId"], "exerciseId": "barbell-squat", "reps": 8, "loadLb": 50.5, "rpe": 8.5 });
        let (status, _) = send(addr, "POST", "/v1/fitness/plan/sets", Some(&reused)).await;
        assert_eq!(status, 409);

        for (bad, field) in [
            (
                json!({ "requestId": Uuid::new_v4(), "exerciseId": "nope", "reps": 5 }),
                "exerciseId",
            ),
            (
                json!({ "requestId": Uuid::new_v4(), "reps": 5 }),
                "exerciseId",
            ),
            (
                json!({ "requestId": Uuid::new_v4(), "movementId": "push-up", "reps": 5 }),
                "",
            ),
            (
                json!({ "requestId": Uuid::new_v4(), "exerciseId": "pushups", "reps": 0 }),
                "reps",
            ),
            (
                json!({ "requestId": Uuid::new_v4(), "exerciseId": "pushups", "reps": 5, "loadLb": 1.25 }),
                "loadLb",
            ),
            (
                json!({ "requestId": Uuid::new_v4(), "exerciseId": "pushups", "reps": 5, "rpe": 0 }),
                "rpe",
            ),
            (
                json!({ "requestId": Uuid::new_v4(), "exerciseId": "pushups", "reps": 5, "rpe": 8.3 }),
                "rpe",
            ),
            (
                json!({ "requestId": Uuid::new_v4(), "exerciseId": "pushups", "reps": 5, "performedAt": "2999-01-01T00:00:00Z" }),
                "performedAt",
            ),
            (
                json!({ "requestId": "x", "exerciseId": "pushups", "reps": 5 }),
                "",
            ),
            (
                json!({ "requestId": Uuid::new_v4(), "exerciseId": "pushups", "reps": 5, "workoutSessionId": Uuid::new_v4() }),
                "workoutSessionId",
            ),
        ] {
            let (status, body) = send(addr, "POST", "/v1/fitness/plan/sets", Some(&bad)).await;
            assert_eq!(
                (status, body["errors"][0]["field"].as_str()),
                (422, Some(field)),
                "{bad}"
            );
        }

        let (status, bench) = send(
            addr,
            "GET",
            "/v1/fitness/plan/sets?exerciseId=dumbbell-bench-press",
            None,
        )
        .await;
        assert_eq!(status, 200);
        assert_eq!(
            bench["sets"],
            json!([{
                "id": first["requestId"], "version": 1, "kind": "work", "side": null,
                "reps": 8, "durationSec": null, "loadLb": 50.5, "loadKg": null, "loadMode": null,
                "rpe": 8.5, "performedAt": "2026-12-01T23:30:00Z", "workoutSessionId": null
            }])
        );
        let (_, squats) = send(
            addr,
            "GET",
            "/v1/fitness/plan/sets?exerciseId=barbell-squat",
            None,
        )
        .await;
        let logged: Vec<_> = squats["sets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| (s["reps"].as_u64().unwrap(), s["loadLb"].as_f64(), &s["rpe"]))
            .collect();
        assert_eq!(logged.len(), 2);
        assert!(logged.contains(&(5, None, &Value::Null)));
        assert!(logged.contains(&(3, Some(135.0), &json!(7.0))));
        let (status, _) = send(addr, "GET", "/v1/fitness/plan/sets?exerciseId=nope", None).await;
        assert_eq!(status, 404);

        // Today's rationale counts the squat sets logged in the last 7 days per area.
        send(addr, "PUT", "/v1/fitness/plan", Some(&gym_plan(0))).await;
        let (_, workout) = send(addr, "GET", "/v1/fitness/plan/today", None).await;
        let quads = workout["rationale"]["areaSets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["area"] == "quadriceps")
            .unwrap()["sets"]
            .as_u64()
            .unwrap();
        assert_eq!(quads, 2);
        let _ = std::fs::remove_dir_all(root);
    }

    async fn log_set(
        addr: SocketAddr,
        exercise: &str,
        reps: u16,
        load: Option<f64>,
        session: &str,
    ) -> (u16, Value) {
        let body = json!({
            "requestId": Uuid::new_v4(),
            "exerciseId": exercise,
            "reps": reps,
            "loadLb": load,
            "workoutSessionId": session,
        });
        send(addr, "POST", "/v1/fitness/plan/sets", Some(&body)).await
    }

    fn exercise_ids(session: &Value) -> Vec<String> {
        session["workout"]["exercises"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["exerciseId"].as_str().unwrap().to_owned())
            .collect()
    }

    #[tokio::test]
    async fn sessions_pin_a_workout_edit_it_and_finish_with_a_summary() {
        let (addr, root) = serve("sessions").await;
        let start = json!({ "requestId": Uuid::new_v4(), "minutes": 30, "focus": "upper" });
        let (status, body) = send(addr, "POST", "/v1/fitness/plan/sessions", Some(&start)).await;
        assert_eq!((status, &body["reason"]), (409, &json!("noLocation")));
        send(addr, "PUT", "/v1/fitness/plan", Some(&gym_plan(0))).await;
        let (status, none) = send(addr, "GET", "/v1/fitness/plan/sessions?active=true", None).await;
        assert_eq!((status, none), (200, Value::Null));

        // Start: 201, then the same request again is 200 with the same session.
        let (status, session) = send(addr, "POST", "/v1/fitness/plan/sessions", Some(&start)).await;
        assert_eq!(status, 201, "{session}");
        let id = session["id"].as_str().unwrap().to_owned();
        assert_eq!(session["version"], 1);
        assert_eq!(session["finishedAt"], Value::Null);
        assert!(session["startedAt"].as_str().unwrap().ends_with('Z'));
        assert_eq!(session["workout"]["title"], "Upper body · Gym");
        assert_eq!(session["workout"]["exercises"].as_array().unwrap().len(), 5);
        assert_eq!(
            session["workout"]["exercises"][0]["prescription"]["kind"],
            "reps"
        );
        let (status, again) = send(addr, "POST", "/v1/fitness/plan/sessions", Some(&start)).await;
        assert_eq!((status, &again["id"]), (200, &json!(id)));
        let mut changed = start.clone();
        changed["minutes"] = json!(45);
        let (status, _) = send(addr, "POST", "/v1/fitness/plan/sessions", Some(&changed)).await;
        assert_eq!(status, 409, "a request id can't start a different workout");
        let other = json!({ "requestId": Uuid::new_v4() });
        let (status, busy) = send(addr, "POST", "/v1/fitness/plan/sessions", Some(&other)).await;
        assert_eq!((status, &busy["activeSessionId"]), (409, &json!(id)));
        for bad in [
            json!({ "requestId": Uuid::new_v4(), "focus": "arms" }),
            json!({ "requestId": Uuid::new_v4(), "minutes": 500 }),
            json!({ "requestId": Uuid::new_v4(), "location": "cabin" }),
        ] {
            let (status, _) = send(addr, "POST", "/v1/fitness/plan/sessions", Some(&bad)).await;
            assert_eq!(status, 422, "{bad}");
        }
        let (_, active) = send(addr, "GET", "/v1/fitness/plan/sessions?active=true", None).await;
        assert_eq!(active["id"], json!(id));

        // A plan change doesn't touch the pinned workout.
        let mut strength = gym_plan(1);
        strength["goal"] = json!("strength");
        send(addr, "PUT", "/v1/fitness/plan", Some(&strength)).await;
        let path = format!("/v1/fitness/plan/sessions/{id}");
        let (status, pinned) = send(addr, "GET", &path, None).await;
        assert_eq!(status, 200);
        assert_eq!(pinned["workout"], session["workout"]);
        assert_eq!(pinned["logged"], json!([]));

        // Edits: stale versions conflict; ids are checked against the library and the place.
        let first = exercise_ids(&session)[0].clone();
        let swap = json!({ "version": 1, "op": "swap", "from": first, "to": "barbell-bench-press-medium-grip" });
        let (status, swapped) = send(addr, "PATCH", &path, Some(&swap)).await;
        assert_eq!(status, 200, "{swapped}");
        assert_eq!(swapped["version"], 2);
        assert_eq!(exercise_ids(&swapped)[0], "barbell-bench-press-medium-grip");
        assert_eq!(
            swapped["workout"]["exercises"][0]["sets"],
            session["workout"]["exercises"][0]["sets"]
        );
        // Swapped-in work is dosed with the session's goal, not the plan's new one.
        assert_eq!(
            swapped["workout"]["exercises"][0]["prescription"],
            json!({ "kind": "reps", "low": 6, "high": 12 })
        );
        let (status, stale) = send(addr, "PATCH", &path, Some(&swap)).await;
        assert_eq!((status, &stale["current"]["version"]), (409, &json!(2)));
        for (bad, field) in [
            (
                json!({ "version": 2, "op": "add", "exerciseId": "nope" }),
                "exerciseId",
            ),
            (
                json!({ "version": 2, "op": "add", "exerciseId": "goblet-squat" }),
                "exerciseId",
            ),
            (
                json!({ "version": 2, "op": "add", "exerciseId": "barbell-bench-press-medium-grip" }),
                "exerciseId",
            ),
            (
                json!({ "version": 2, "op": "add", "exerciseId": "hammer-curls", "sets": 0 }),
                "sets",
            ),
            (
                json!({ "version": 2, "op": "remove", "exerciseId": "hammer-curls" }),
                "exerciseId",
            ),
            (
                json!({ "version": 2, "op": "reorder", "exerciseIds": [first] }),
                "exerciseIds",
            ),
            (
                json!({ "version": 2, "op": "swap", "from": "barbell-bench-press-medium-grip", "to": "kettlebell-sumo-high-pull" }),
                "to",
            ),
            (json!({ "version": 2, "op": "fly" }), ""),
        ] {
            let (status, body) = send(addr, "PATCH", &path, Some(&bad)).await;
            assert_eq!(
                (status, body["errors"][0]["field"].as_str()),
                (422, Some(field)),
                "{bad}"
            );
        }
        let add = json!({ "version": 2, "op": "add", "exerciseId": "hammer-curls", "sets": 2 });
        let (_, added) = send(addr, "PATCH", &path, Some(&add)).await;
        assert_eq!(added["version"], 3);
        let added_ids = exercise_ids(&added);
        assert_eq!(added_ids.last().unwrap(), "hammer-curls");
        assert_eq!(added["workout"]["exercises"][5]["sets"], 2);
        let reversed: Vec<_> = added_ids.iter().rev().cloned().collect();
        let (_, reordered) = send(
            addr,
            "PATCH",
            &path,
            Some(&json!({ "version": 3, "op": "reorder", "exerciseIds": reversed })),
        )
        .await;
        assert_eq!(exercise_ids(&reordered), reversed);
        let (_, removed) = send(
            addr,
            "PATCH",
            &path,
            Some(&json!({ "version": 4, "op": "remove", "exerciseId": "hammer-curls" })),
        )
        .await;
        assert_eq!(removed["version"], 5);
        assert_eq!(exercise_ids(&removed).len(), 5);

        // Sets log only against an unfinished session.
        assert_eq!(
            log_set(addr, "barbell-bench-press-medium-grip", 8, Some(135.0), &id)
                .await
                .0,
            204
        );
        assert_eq!(
            log_set(addr, "barbell-bench-press-medium-grip", 6, Some(145.0), &id)
                .await
                .0,
            204
        );
        let (status, added_hold) = send(
            addr,
            "PATCH",
            &path,
            Some(&json!({ "version": 5, "op": "add", "exerciseId": "plank" })),
        )
        .await;
        assert_eq!(status, 200, "{added_hold}");
        assert_eq!(
            added_hold["workout"]["exercises"][5]["prescription"]["kind"],
            "seconds"
        );
        assert_eq!(log_set(addr, "plank", 12, None, &id).await.0, 422);
        let hold = json!({
            "requestId": Uuid::new_v4(), "exerciseId": "plank", "durationSec": 12,
            "loadLb": 10, "workoutSessionId": id,
        });
        for _ in 0..2 {
            assert_eq!(
                send(addr, "POST", "/v1/fitness/plan/sets", Some(&hold))
                    .await
                    .0,
                204
            );
        }
        let (status, body) = log_set(addr, "pushups", 12, None, &Uuid::new_v4().to_string()).await;
        assert_eq!(
            (status, body["errors"][0]["field"].as_str()),
            (422, Some("workoutSessionId"))
        );
        let (_, logged) = send(addr, "GET", &path, None).await;
        let bench = logged["logged"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["exerciseId"] == "barbell-bench-press-medium-grip")
            .unwrap();
        assert_eq!(bench["name"], "Barbell Bench Press - Medium Grip");
        assert_eq!(bench["sets"].as_array().unwrap().len(), 2);
        assert_eq!(bench["sets"][0]["reps"], 8);

        let (status, today) = send(addr, "GET", "/v1/fitness/summary", None).await;
        assert_eq!(status, 200, "{today}");
        assert_eq!(today["setsLogged"], 3);
        assert_eq!(today["exercises"], 2);
        assert_eq!(today["activeSessionId"], json!(id));
        assert_eq!(today["finishedSessions"], json!([]));

        // Finish: a summary with no calorie estimate; finishing again changes nothing.
        let finish = format!("{path}/finish");
        let (status, finished) = send(addr, "POST", &finish, None).await;
        assert_eq!(status, 200, "{finished}");
        assert!(finished["finishedAt"].is_string());
        let summary = &finished["summary"];
        assert_eq!(
            (summary["sets"].as_u64(), summary["reps"].as_u64()),
            (Some(3), Some(14))
        );
        assert_eq!(summary["durationSec"], 12);
        assert_eq!(summary["volumeLb"], 1950.0);
        let by_id = |id: &str| {
            summary["exercises"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["exerciseId"] == id)
                .unwrap()
                .clone()
        };
        assert_eq!(by_id("barbell-bench-press-medium-grip")["volumeLb"], 1950.0);
        assert_eq!(by_id("plank")["volumeLb"], Value::Null);
        assert_eq!(by_id("plank")["durationSec"], 12);
        assert!(!finished.to_string().contains("alor"));
        let (_, twice) = send(addr, "POST", &finish, None).await;
        assert_eq!(twice["finishedAt"], finished["finishedAt"]);
        let (_, reread) = send(addr, "GET", &path, None).await;
        assert_eq!(reread["summary"], *summary);
        assert_eq!(
            send(addr, "POST", "/v1/fitness/plan/sets", Some(&hold))
                .await
                .0,
            204
        );
        let (status, _) = send(
            addr,
            "PATCH",
            &path,
            Some(&json!({ "version": 6, "op": "remove", "exerciseId": "pushups" })),
        )
        .await;
        assert_eq!(status, 409);
        assert_eq!(log_set(addr, "pushups", 10, None, &id).await.0, 422);
        let (_, none) = send(addr, "GET", "/v1/fitness/plan/sessions?active=true", None).await;
        assert_eq!(none, Value::Null);

        let (_, today) = send(addr, "GET", "/v1/fitness/summary", None).await;
        assert_eq!(today["activeSessionId"], Value::Null);
        assert_eq!(today["finishedSessions"][0]["id"], json!(id));
        assert_eq!(today["finishedSessions"][0]["title"], "Upper body · Gym");
        assert_eq!(today["finishedSessions"][0]["sets"], 3);
        let (_, past) = send(addr, "GET", "/v1/fitness/summary?date=2000-01-01", None).await;
        assert_eq!(
            (
                past["date"].as_str(),
                past["setsLogged"].as_u64(),
                past["finishedSessions"].as_array().map(Vec::len)
            ),
            (Some("2000-01-01"), Some(0), Some(0))
        );
        for bad in ["date=yesterday", "zone=Mars/Base"] {
            let (status, _) = send(addr, "GET", &format!("/v1/fitness/summary?{bad}"), None).await;
            assert_eq!(status, 422, "{bad}");
        }

        // A session with no sets can be discarded.
        let next = json!({ "requestId": Uuid::new_v4() });
        let (status, fresh) = send(addr, "POST", "/v1/fitness/plan/sessions", Some(&next)).await;
        assert_eq!(status, 201);
        let fresh_path = format!(
            "/v1/fitness/plan/sessions/{}",
            fresh["id"].as_str().unwrap()
        );
        let (status, _) = send(addr, "DELETE", &fresh_path, None).await;
        assert_eq!(status, 204);
        let (status, _) = send(addr, "GET", &fresh_path, None).await;
        assert_eq!(status, 404);
        let (status, _) = send(addr, "GET", "/v1/fitness/plan/sessions", None).await;
        assert_eq!(status, 422);
        let _ = std::fs::remove_dir_all(root);
    }

    /// Starts a workout and answers its path and the id of a first exercise done in reps.
    async fn start_workout(addr: SocketAddr) -> (String, Vec<String>) {
        send(addr, "PUT", "/v1/fitness/plan", Some(&gym_plan(0))).await;
        let start = json!({ "requestId": Uuid::new_v4(), "minutes": 45, "focus": "upper" });
        let (status, session) = send(addr, "POST", "/v1/fitness/plan/sessions", Some(&start)).await;
        assert_eq!(status, 201, "{session}");
        let path = format!(
            "/v1/fitness/plan/sessions/{}",
            session["id"].as_str().unwrap()
        );
        (path, exercise_ids(&session))
    }

    fn sets_of<'a>(session: &'a Value, exercise: &str) -> &'a [Value] {
        session["logged"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["exerciseId"] == exercise)
            .map_or(&[], |e| e["sets"].as_array().unwrap())
    }

    async fn history_of(addr: SocketAddr, exercise: &str) -> Vec<Value> {
        let path = format!("/v1/fitness/plan/sets?exerciseId={exercise}");
        let (_, body) = send(addr, "GET", &path, None).await;
        body["sets"].as_array().unwrap().clone()
    }

    #[tokio::test]
    async fn a_set_can_be_corrected_removed_and_restored() {
        let (addr, root) = serve("correct").await;
        let (path, exercises) = start_workout(addr).await;
        let session = path.rsplit('/').next().unwrap();
        let first = &exercises[0];
        assert_eq!(
            log_set(addr, first, 100, Some(1000.0), session).await.0,
            204
        );
        let (_, view) = send(addr, "GET", &path, None).await;
        let id = sets_of(&view, first)[0]["id"].as_str().unwrap().to_owned();
        let set = format!("/v1/fitness/plan/sets/{id}");

        let fixed = json!({ "version": 1, "reps": 10, "loadLb": 100, "rpe": 8 });
        let (status, saved) = send(addr, "PUT", &set, Some(&fixed)).await;
        assert_eq!(status, 200, "{saved}");
        assert_eq!((&saved["reps"], &saved["version"]), (&json!(10), &json!(2)));
        // The answer was lost: sending it again changes nothing.
        let (status, again) = send(addr, "PUT", &set, Some(&fixed)).await;
        assert_eq!((status, &again), (200, &saved));
        // A page from before the correction can't overwrite it unseen.
        let (status, stale) = send(
            addr,
            "PUT",
            &set,
            Some(&json!({ "version": 1, "reps": 12, "loadLb": 100 })),
        )
        .await;
        assert_eq!((status, &stale["current"]["reps"]), (409, &json!(10)));
        let (status, _) = send(
            addr,
            "PUT",
            &set,
            Some(&json!({ "version": 2, "durationSec": 30 })),
        )
        .await;
        assert_eq!(status, 422);
        // The first request arrives late: the set is there, corrected, and stays so.
        let late = json!({
            "requestId": id, "exerciseId": first, "reps": 100, "loadLb": 1000,
            "workoutSessionId": session,
        });
        assert_eq!(
            send(addr, "POST", "/v1/fitness/plan/sets", Some(&late))
                .await
                .0,
            204
        );
        assert_eq!(history_of(addr, first).await.len(), 1);
        let (_, finished) = send(addr, "POST", &format!("{path}/finish"), None).await;
        assert_eq!(finished["summary"]["volumeLb"], 1000.0);

        // After the workout is finished too.
        for _ in 0..2 {
            assert_eq!(send(addr, "DELETE", &set, None).await.0, 204);
        }
        assert_eq!(history_of(addr, first).await, Vec::<Value>::new());
        let (_, view) = send(addr, "GET", &path, None).await;
        assert_eq!(view["summary"]["sets"], 0);
        assert_eq!(view["summary"]["volumeLb"], Value::Null);
        let (_, today) = send(addr, "GET", "/v1/fitness/summary", None).await;
        assert_eq!(
            (&today["setsLogged"], &today["exercises"]),
            (&json!(0), &json!(0))
        );
        assert_eq!(send(addr, "PUT", &set, Some(&fixed)).await.0, 404);
        assert_eq!(
            send(addr, "POST", &format!("{set}/restore"), None).await.0,
            204
        );
        assert_eq!(history_of(addr, first).await[0]["reps"], 10);
        let nobody = format!("/v1/fitness/plan/sets/{}", Uuid::new_v4());
        assert_eq!(send(addr, "DELETE", &nobody, None).await.0, 404);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn the_same_set_from_two_tabs_is_asked_about() {
        let (addr, root) = serve("tabs").await;
        let (path, exercises) = start_workout(addr).await;
        let session = path.rsplit('/').next().unwrap();
        let set = |before: usize| {
            json!({
                "requestId": Uuid::new_v4(), "exerciseId": exercises[0], "reps": 8, "loadLb": 100,
                "workoutSessionId": session, "loggedBefore": before,
            })
        };
        let first = set(0);
        let log = "/v1/fitness/plan/sets";
        assert_eq!(send(addr, "POST", log, Some(&first)).await.0, 204);
        assert_eq!(send(addr, "POST", log, Some(&first)).await.0, 204);
        let (status, other) = send(addr, "POST", log, Some(&set(0))).await;
        assert_eq!((status, &other["code"]), (409, &json!("loggedElsewhere")));
        assert_eq!(other["sets"][0]["reps"], 8);
        // It really was another one.
        assert_eq!(send(addr, "POST", log, Some(&set(1))).await.0, 204);
        assert_eq!(history_of(addr, &exercises[0]).await.len(), 2);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn warm_ups_sides_and_kilograms_are_kept_as_logged() {
        let (addr, root) = serve("kinds").await;
        let (path, exercises) = start_workout(addr).await;
        let session = path.rsplit('/').next().unwrap();
        let log = |body: Value| {
            let mut set = json!({
                "requestId": Uuid::new_v4(), "exerciseId": exercises[0],
                "workoutSessionId": session,
            });
            set.as_object_mut()
                .unwrap()
                .extend(body.as_object().unwrap().clone());
            async move { send(addr, "POST", "/v1/fitness/plan/sets", Some(&set)).await }
        };
        for body in [
            json!({ "reps": 10, "loadLb": 45, "kind": "warmup" }),
            json!({ "reps": 8, "loadKg": 22.5, "side": "left" }),
            json!({ "reps": 7, "loadKg": 22.5, "side": "right" }),
            json!({ "reps": 6, "loadLb": 25, "loadMode": "added" }),
            json!({ "reps": 5, "loadMode": "assisted" }),
        ] {
            assert_eq!(log(body.clone()).await.0, 204, "{body}");
        }
        for (bad, name) in [
            (json!({ "reps": 5, "loadLb": 45, "loadKg": 20 }), "loadKg"),
            (json!({ "reps": 5, "loadKg": 0.125 }), "loadKg"),
            (json!({ "reps": 5, "side": "top" }), ""),
            (json!({ "reps": 5, "colour": "red" }), ""),
        ] {
            let (status, body) = log(bad.clone()).await;
            assert_eq!(
                (status, body["errors"][0]["field"].as_str()),
                (422, Some(name)),
                "{bad}"
            );
        }
        let (_, view) = send(addr, "GET", &path, None).await;
        let sets = sets_of(&view, &exercises[0]);
        assert_eq!(sets.len(), 5);
        assert_eq!(sets[0]["kind"], "warmup");
        assert_eq!(
            (&sets[1]["loadKg"], &sets[1]["loadLb"], &sets[1]["side"]),
            (&json!(22.5), &json!(49.6), &json!("left"))
        );
        assert_eq!(sets[3]["loadMode"], "added");
        assert_eq!(sets[4]["loadMode"], Value::Null, "help with no amount");

        // One pair of sides and two more are three; the warm-up and the vest are in no volume.
        let (_, finished) = send(addr, "POST", &format!("{path}/finish"), None).await;
        let summary = &finished["summary"];
        assert_eq!(
            (&summary["sets"], &summary["reps"]),
            (&json!(3), &json!(26))
        );
        assert_eq!(summary["volumeLb"], 744.0);
        let (_, today) = send(addr, "GET", "/v1/fitness/summary", None).await;
        assert_eq!(today["setsLogged"], 3);
        assert_eq!(today["finishedSessions"][0]["sets"], 3);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn a_workout_offers_only_what_its_place_has_the_gear_for() {
        let (addr, root) = serve("choices").await;
        let (path, exercises) = start_workout(addr).await;
        let ask = |query: String| {
            let path = path.clone();
            async move { send(addr, "GET", &format!("{path}/choices?{query}"), None).await }
        };
        let (status, all) = ask(String::new()).await;
        assert_eq!(status, 200, "{all}");
        let gone = &exercises[0];
        let (_, instead) = ask(format!("instead={gone}")).await;
        let (_, detail) = send(addr, "GET", &path, None).await;
        let areas = &detail["workout"]["exercises"][0]["primaryAreas"];
        let items = instead["items"].as_array().unwrap();
        assert!(!items.is_empty());
        for item in items {
            assert!(!exercises.iter().any(|id| item["id"] == **id), "{item}");
            assert!(
                item["primaryAreas"].as_array().unwrap().contains(&areas[0]),
                "{item}"
            );
        }
        // Every one offered can really be added.
        let (status, added) = send(
            addr,
            "PATCH",
            &path,
            Some(&json!({ "version": 1, "op": "swap", "from": gone, "to": items[0]["id"] })),
        )
        .await;
        assert_eq!(status, 200, "{added}");
        // Its gear is taken: nothing offered needs any of it.
        let gear: Vec<&Value> = items[0]["equipment"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| **item != "bodyOnly")
            .collect();
        assert!(!gear.is_empty());
        let swapped = items[0]["id"].as_str().unwrap();
        let (_, other) = ask(format!("instead={swapped}&otherGear=true")).await;
        let other = other["items"].as_array().unwrap();
        assert!(!other.is_empty());
        for item in other {
            let needs = item["equipment"].as_array().unwrap();
            assert!(!gear.iter().any(|gear| needs.contains(gear)), "{item}");
        }
        // Named, but the place can't do it: counted, not offered.
        let (_, named) = ask("q=atlas%20stones".into()).await;
        assert!(named["items"].as_array().unwrap().is_empty(), "{named}");
        assert!(named["noGear"].as_u64().unwrap() > 0, "{named}");
        let (status, _) = send(addr, "GET", "/v1/fitness/plan/sessions/nope/choices", None).await;
        assert_eq!(status, 404);
        let _ = std::fs::remove_dir_all(root);
    }

    /// Today's first exercise and the change of one kind, if it is there.
    async fn today_with(addr: SocketAddr, kind: &str) -> (Value, Option<Value>) {
        let (status, workout) = send(addr, "GET", "/v1/fitness/plan/today", None).await;
        assert_eq!(status, 200, "{workout}");
        let mut changes = workout["changes"].as_array().unwrap().iter();
        let change = changes.find(|change| change["kind"] == kind).cloned();
        (workout, change)
    }

    async fn answer(addr: SocketAddr, body: Value) -> u16 {
        send(addr, "PUT", "/v1/fitness/plan/answers", Some(&body))
            .await
            .0
    }

    #[tokio::test]
    async fn the_owner_accepts_changes_or_refuses_what_the_plan_does() {
        let (addr, root) = serve("answers").await;
        let doc = json!({
            "version": 0, "goal": "muscleGrowth", "experience": "intermediate",
            "daysPerWeek": 3, "sessionMinutes": 45,
            "locations": [{ "id": "gym", "name": "Gym", "isDefault": true,
                "equipment": ["barbell", "dumbbells", "bench", "squatRack", "cableStation"] }]
        });
        let (status, saved) = send(addr, "PUT", "/v1/fitness/plan", Some(&doc)).await;
        assert_eq!(status, 200, "{saved}");
        let (first, change) = today_with(addr, "heavier").await;
        assert!(change.is_none(), "nothing was logged");
        let id = first["exercises"][0]["exerciseId"].as_str().unwrap();
        let at = Timestamp::now() - jiff::SignedDuration::from_hours(48);
        for _ in 0..3 {
            let set = json!({
                "requestId": Uuid::new_v4(), "exerciseId": id, "performedAt": at,
                "reps": 12, "loadLb": 100
            });
            let (status, refused) = send(addr, "POST", "/v1/fitness/plan/sets", Some(&set)).await;
            assert_eq!(status, 204, "{refused}");
        }
        let load = |workout: &Value| workout["exercises"][0]["aim"]["loadLb"].clone();
        let (offered, change) = today_with(addr, "heavier").await;
        let change = change.expect("every set got there");
        assert_eq!(
            (&change["applied"], &change["answered"]),
            (&json!(true), &json!(false))
        );
        assert_eq!(load(&offered), 105.0);
        let key = &change["key"];

        assert_eq!(
            answer(addr, json!({ "key": key, "answer": "refused" })).await,
            204
        );
        let (kept, change) = today_with(addr, "heavier").await;
        let change = change.unwrap();
        assert_eq!(
            (&change["applied"], &change["answered"]),
            (&json!(false), &json!(true))
        );
        assert_eq!(load(&kept), 100.0);
        let basis = kept["exercises"][0]["basis"].as_str().unwrap();
        assert!(basis.contains("You chose to stay at 100 lb"), "{basis}");

        let other = json!({ "key": key, "answer": "instead", "loadLb": 102.5 });
        assert_eq!(answer(addr, other).await, 204);
        let (changed, change) = today_with(addr, "heavier").await;
        assert_eq!(load(&changed), 102.5);
        assert!(
            change.unwrap()["text"]
                .as_str()
                .unwrap()
                .contains("102.5 lb")
        );
        // A pinned workout has it too.
        let start = json!({ "requestId": Uuid::new_v4() });
        let (status, pinned) = send(addr, "POST", "/v1/fitness/plan/sessions", Some(&start)).await;
        assert_eq!(status, 201, "{pinned}");
        assert_eq!(load(&pinned["workout"]), 102.5);

        assert_eq!(
            answer(addr, json!({ "key": key, "answer": null })).await,
            204
        );
        let (back, _) = today_with(addr, "heavier").await;
        assert_eq!(load(&back), 105.0);
        // The workout in progress stays as it was started.
        let path = format!(
            "/v1/fitness/plan/sessions/{}",
            pinned["id"].as_str().unwrap()
        );
        let (_, still) = send(addr, "GET", &path, None).await;
        assert_eq!(load(&still["workout"]), 102.5);

        for wrong in [
            json!({ "key": key, "answer": "instead" }),
            json!({ "key": key, "answer": "instead", "loadLb": -5 }),
            json!({ "key": "", "answer": "refused" }),
            json!({ "key": key, "answer": "perhaps" }),
        ] {
            assert_eq!(answer(addr, wrong).await, 422);
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn a_pull_up_can_be_only_lowered_and_counts_as_that() {
        let (addr, root) = serve("lowering").await;
        let doc = json!({
            "version": 0, "goal": "muscleGrowth", "experience": "intermediate",
            "daysPerWeek": 3, "sessionMinutes": 45,
            "locations": [{ "id": "home", "name": "Home", "isDefault": true,
                "equipment": ["pullUpBar", "kettlebell"] }]
        });
        send(addr, "PUT", "/v1/fitness/plan", Some(&doc)).await;
        let start = json!({ "requestId": Uuid::new_v4() });
        let (_, session) = send(addr, "POST", "/v1/fitness/plan/sessions", Some(&start)).await;
        let id = session["id"].as_str().unwrap();
        let path = format!("/v1/fitness/plan/sessions/{id}");
        let edit = |version: u64, exercise: &str, on: bool| json!({ "version": version, "op": "lowering", "exerciseId": exercise, "on": on });
        let ids = exercise_ids(&session);
        let mut others = ids.iter().filter(|id| training::movement(id).is_none());
        let other = others.next().unwrap();
        let (status, _) = send(addr, "PATCH", &path, Some(&edit(1, other, true))).await;
        assert_eq!(status, 422, "{other} has no lowering version");
        let (status, lowered) = send(addr, "PATCH", &path, Some(&edit(1, "pullups", true))).await;
        assert_eq!(status, 200, "{lowered}");
        let pull_up = |workout: &Value| {
            let all = workout["exercises"].as_array().unwrap().iter();
            let mut found = all.filter(|one| one["exerciseId"] == "pullups");
            found.next().cloned()
        };
        assert_eq!(pull_up(&lowered["workout"]).unwrap()["version"], "lowering");
        for _ in 0..3 {
            assert_eq!(log_set(addr, "pullups", 5, None, id).await.0, 204);
        }
        send(addr, "POST", &format!("{path}/finish"), None).await;
        // Five lowered in every set: the next ones are whole.
        let upper = "/v1/fitness/plan/today?focus=pull";
        let (_, next) = send(addr, "GET", upper, None).await;
        let next = pull_up(&next).expect("the bar is still there");
        assert_eq!(next["version"], "full");
        assert!(
            next["basis"].as_str().unwrap().contains("whole ones"),
            "{next}"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn a_long_run_yesterday_only_asks_and_a_yes_takes_a_set_off() {
        let (addr, root, db) = serve_with_db("cardio").await;
        send(addr, "PUT", "/v1/fitness/plan", Some(&gym_plan(0))).await;
        let sets = |workout: &Value| -> u64 {
            let exercises = workout["exercises"].as_array().unwrap().iter();
            exercises.map(|one| one["sets"].as_u64().unwrap()).sum()
        };
        let (usual, asked) = today_with(addr, "lessToday").await;
        assert!(asked.is_none(), "nothing was measured");
        let at = |hours: i64| {
            crate::storage::time_text(Timestamp::now() - jiff::SignedDuration::from_hours(hours))
        };
        db.write(move |tx, s| {
            tx.insert(s.health_workout)
                .values([crate::storage::InsertHealthWorkout::new(
                    "run",
                    "apple-run",
                    "Running",
                    at(20),
                    at(18),
                )])
                .execute()?;
            Ok(())
        })
        .await
        .unwrap();
        let (same, asked) = today_with(addr, "lessToday").await;
        let asked = asked.expect("two hours of running");
        assert_eq!(asked["applied"], false);
        assert!(asked["text"].as_str().unwrap().contains("120 minutes"));
        assert_eq!(sets(&same), sets(&usual));

        assert_eq!(
            answer(addr, json!({ "key": asked["key"], "answer": "accepted" })).await,
            204
        );
        let (less, taken) = today_with(addr, "lessToday").await;
        assert_eq!(taken.unwrap()["applied"], true);
        assert_eq!(less["easier"], "today");
        assert!(sets(&less) < sets(&usual));

        assert_eq!(
            answer(addr, json!({ "key": asked["key"], "answer": "refused" })).await,
            204
        );
        let (back, gone) = today_with(addr, "lessToday").await;
        assert!(gone.is_none(), "asked again after a no");
        assert_eq!(sets(&back), sets(&usual));
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn an_exercise_with_sets_can_be_swapped_and_paired() {
        let (addr, root) = serve("swap").await;
        let (path, exercises) = start_workout(addr).await;
        let session = path.rsplit('/').next().unwrap();
        let (gone, planned) = (&exercises[0], {
            let (_, view) = send(addr, "GET", &path, None).await;
            view["workout"]["exercises"][0]["sets"].as_u64().unwrap()
        });
        assert_eq!(log_set(addr, gone, 8, Some(100.0), session).await.0, 204);
        let edit = |body: Value| {
            let path = path.clone();
            async move { send(addr, "PATCH", &path, Some(&body)).await }
        };
        let (status, swapped) = edit(json!({
            "version": 1, "op": "swap", "from": gone, "to": "hammer-curls",
        }))
        .await;
        assert_eq!(status, 200, "{swapped}");
        assert_eq!(exercise_ids(&swapped)[0], "hammer-curls");
        assert_eq!(swapped["workout"]["exercises"][0]["sets"], planned - 1);
        assert_eq!(sets_of(&swapped, gone).len(), 1, "the set done stays");
        // One more of it was done before the swap.
        assert_eq!(log_set(addr, gone, 7, Some(100.0), session).await.0, 204);

        let last = exercises.last().unwrap();
        let (status, paired) = edit(json!({
            "version": 2, "op": "superset", "exerciseIds": ["hammer-curls", last],
        }))
        .await;
        assert_eq!(status, 200, "{paired}");
        assert_eq!(exercise_ids(&paired)[..2], ["hammer-curls", last.as_str()]);
        for at in 0..2 {
            assert_eq!(paired["workout"]["exercises"][at]["superset"], 1);
        }
        for bad in [json!([last]), json!([last, last]), json!([last, "nope"])] {
            let (status, _) =
                edit(json!({ "version": 3, "op": "superset", "exerciseIds": bad })).await;
            assert_eq!(status, 422, "{bad}");
        }
        let (_, apart) = edit(json!({ "version": 3, "op": "separate", "exerciseId": last })).await;
        assert!(
            apart["workout"]["exercises"]
                .as_array()
                .unwrap()
                .iter()
                .all(|e| e["superset"] != 1),
            "one alone is no superset"
        );
        let (status, removed) =
            edit(json!({ "version": 4, "op": "remove", "exerciseId": "hammer-curls" })).await;
        assert_eq!(status, 200, "{removed}");
        assert_eq!(sets_of(&removed, gone).len(), 2);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn a_finished_workout_can_be_added_to_reopened_and_removed() {
        let (addr, root) = serve("reopen").await;
        let (path, exercises) = start_workout(addr).await;
        let session = path.rsplit('/').next().unwrap();
        let first = &exercises[0];
        assert_eq!(log_set(addr, first, 8, Some(100.0), session).await.0, 204);
        let (_, finished) = send(addr, "POST", &format!("{path}/finish"), None).await;

        // A set that was forgotten belongs to the workout, not to now.
        assert_eq!(log_set(addr, first, 7, Some(100.0), session).await.0, 204);
        let (_, view) = send(addr, "GET", &path, None).await;
        let sets = sets_of(&view, first);
        assert_eq!(sets.len(), 2);
        assert_eq!(
            sets[1]["performedAt"].as_str().unwrap()[..19],
            finished["finishedAt"].as_str().unwrap()[..19]
        );

        let reopen = format!("{path}/reopen");
        for _ in 0..2 {
            let (status, open) = send(addr, "POST", &reopen, None).await;
            assert_eq!((status, &open["finishedAt"]), (200, &Value::Null));
        }
        send(addr, "POST", &format!("{path}/finish"), None).await;

        // Another one is in progress now.
        let next = json!({ "requestId": Uuid::new_v4() });
        let (_, other) = send(addr, "POST", "/v1/fitness/plan/sessions", Some(&next)).await;
        let (status, busy) = send(addr, "POST", &reopen, None).await;
        assert_eq!((status, &busy["activeSessionId"]), (409, &other["id"]));

        // A set removed on its own stays removed when the workout comes back.
        let own = format!("/v1/fitness/plan/sets/{}", sets[1]["id"].as_str().unwrap());
        assert_eq!(send(addr, "DELETE", &own, None).await.0, 204);
        for _ in 0..2 {
            assert_eq!(send(addr, "DELETE", &path, None).await.0, 204);
        }
        assert_eq!(send(addr, "GET", &path, None).await.0, 404);
        assert_eq!(history_of(addr, first).await, Vec::<Value>::new());
        let (_, today) = send(addr, "GET", "/v1/fitness/summary", None).await;
        assert_eq!(
            (&today["setsLogged"], &today["finishedSessions"]),
            (&json!(0), &json!([]))
        );
        assert_eq!(
            send(addr, "POST", &format!("{own}/restore"), None).await.0,
            409
        );
        let (status, back) = send(addr, "POST", &format!("{path}/restore"), None).await;
        assert_eq!((status, &back["summary"]["sets"]), (200, &json!(1)));
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn a_workout_left_open_ends_at_its_last_set() {
        let (addr, root) = serve("left-open").await;
        let (path, exercises) = start_workout(addr).await;
        let session = path.rsplit('/').next().unwrap().to_owned();
        let db = CoachDb::open(&root.join("coach.sqlite3")).unwrap();
        db.write(move |tx, s| {
            use crate::storage::{InsertTrainingSet, UpdateWorkoutSession};
            tx.update(s.workout_session)
                .set(UpdateWorkoutSession::default().with_started_at("2026-12-01T23:40:00.000Z"))
                .r#where(eq(s.workout_session.id, &session))
                .execute()?;
            touch(tx, s, EntityType::WorkoutSession, &session)?;
            touch(tx, s, EntityType::TrainingSet, "late")?;
            tx.insert(s.training_set)
                .values([InsertTrainingSet::new("late", &exercises[0])
                    .with_reps(8)
                    .with_performed_at("2026-12-02 00:25:10")
                    .with_workout_session_id(session)])
                .execute()?;
            Ok(())
        })
        .await
        .unwrap();
        let (_, finished) = send(addr, "POST", &format!("{path}/finish"), None).await;
        assert_eq!(finished["finishedAt"], "2026-12-02T00:25:10.000Z");
        // It counts on the evening it started, with the set after midnight.
        for (day, sets, workouts) in [("2026-12-01", 1, 1), ("2026-12-02", 0, 0)] {
            let path = format!("/v1/fitness/summary?date={day}&zone=UTC");
            let (_, summary) = send(addr, "GET", &path, None).await;
            assert_eq!(summary["setsLogged"], sets, "{day}");
            assert_eq!(
                summary["finishedSessions"].as_array().unwrap().len(),
                workouts
            );
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn a_workout_stays_on_its_day_after_travelling() {
        let (addr, root) = serve("travel").await;
        let (path, _) = start_workout(addr).await;
        let session = path.rsplit('/').next().unwrap().to_owned();
        send(addr, "POST", &format!("{path}/finish"), None).await;
        let db = CoachDb::open(&root.join("coach.sqlite3")).unwrap();
        // 22:30 on December 1 in Los Angeles is 07:30 the next morning in Berlin.
        let set = async |zone: Option<&'static str>| {
            let session = session.clone();
            db.write(move |tx, s| {
                use crate::storage::{SelectWorkoutSession, UpdateWorkoutSession};
                let sessions = s.workout_session;
                let row: SelectWorkoutSession = tx
                    .select(())
                    .from(sessions)
                    .r#where(eq(sessions.id, &session))
                    .get()?
                    .unwrap();
                let mut context = row.context;
                context.zone = zone.map(str::to_owned);
                tx.update(sessions)
                    .set(
                        UpdateWorkoutSession::default()
                            .with_context(context)
                            .with_started_at("2026-12-02T06:30:00.000Z")
                            .with_finished_at("2026-12-02T07:15:00.000Z"),
                    )
                    .r#where(eq(sessions.id, &session))
                    .execute()?;
                touch(tx, s, EntityType::WorkoutSession, &session)?;
                Ok(())
            })
            .await
            .unwrap();
        };
        let on = async |day: &str, zone: &str| {
            let path = format!("/v1/fitness/summary?date={day}&zone={zone}");
            let (_, summary) = send(addr, "GET", &path, None).await;
            summary["finishedSessions"].as_array().unwrap().len()
        };
        set(Some("America/Los_Angeles")).await;
        for zone in ["America/Los_Angeles", "Europe/Berlin", "Pacific/Kiritimati"] {
            assert_eq!(on("2026-12-01", zone).await, 1, "{zone}");
            assert_eq!(on("2026-12-02", zone).await, 0, "{zone}");
        }
        // One from before its zone was kept shows on the day it is where the owner is now.
        set(None).await;
        assert_eq!(on("2026-12-01", "America/Los_Angeles").await, 1);
        assert_eq!(on("2026-12-02", "Europe/Berlin").await, 1);
        let _ = std::fs::remove_dir_all(root);
    }

    fn preset_plan(
        preset: LocationPreset,
        goal: coach_core::plan::PlanGoal,
        minutes: u16,
    ) -> coach_core::plan::TrainingPlan {
        let preset = preset.equipment();
        coach_core::plan::TrainingPlan {
            goal,
            experience: Some(coach_core::plan::Experience::Intermediate),
            session_minutes: Some(minutes),
            locations: vec![coach_core::plan::Location {
                id: "place".into(),
                name: preset.name.into(),
                is_default: true,
                equipment: preset.equipment,
                without: Default::default(),
                sizes: Default::default(),
            }],
            ..coach_core::plan::TrainingPlan::default()
        }
    }

    const PRESETS: [LocationPreset; 3] = [
        LocationPreset::CommercialGym,
        LocationPreset::HomeGym,
        LocationPreset::Bodyweight,
    ];
    const GOALS: [coach_core::plan::PlanGoal; 4] = [
        coach_core::plan::PlanGoal::Strength,
        coach_core::plan::PlanGoal::MuscleGrowth,
        coach_core::plan::PlanGoal::General,
        coach_core::plan::PlanGoal::Endurance,
    ];
    const DAY_TYPES: [DayType; 6] = [
        DayType::FullBody,
        DayType::Upper,
        DayType::Lower,
        DayType::Push,
        DayType::Pull,
        DayType::Legs,
    ];

    #[test]
    fn staple_ids_exist_and_classify_as_listed() {
        let library = crate::exercises::Library::load().unwrap();
        for staple in training::staples() {
            let exercise = library
                .exercises()
                .iter()
                .find(|e| e.id == staple.exercise_id)
                .unwrap_or_else(|| panic!("unknown staple {}", staple.exercise_id));
            assert_eq!(
                training::classify_pattern(exercise),
                staple.pattern,
                "{}",
                staple.exercise_id
            );
            assert!(
                !training::needs_partner_or_special_setup(exercise),
                "{}",
                staple.exercise_id
            );
        }
    }

    /// Prints every goal × day type × preset session (run with `--nocapture`) and checks
    /// the generator's guarantees on the real library.
    #[test]
    fn generator_audit_every_goal_day_type_and_preset() {
        use coach_core::training::MovementPattern;

        let library = crate::exercises::Library::load().unwrap();
        let exercises = library.exercises();
        let staples: HashMap<&str, MovementPattern> = training::staples()
            .iter()
            .map(|s| (s.exercise_id, s.pattern))
            .collect();
        let no_history = training::history::History::default();
        for minutes in [45, 90] {
            for preset in PRESETS {
                for goal in GOALS {
                    for day_type in DAY_TYPES {
                        let plan = preset_plan(preset, goal, minutes);
                        let today = training::Today {
                            focus: Some(day_type),
                            ..training::Today::default()
                        };
                        let workout =
                            training::generate(&plan, exercises, &no_history, &today).unwrap();
                        let again =
                            training::generate(&plan, exercises, &no_history, &today).unwrap();
                        assert_eq!(workout.exercises, again.exercises, "deterministic");
                        let label = format!("{preset:?} | {goal:?} | {day_type:?} ({minutes}m)");
                        if minutes == 45 {
                            let items: Vec<_> = workout
                                .exercises
                                .iter()
                                .map(|e| {
                                    let dose = match e.prescription {
                                        training::Prescription::Reps { low, high } => {
                                            format!("{low}-{high}")
                                        }
                                        training::Prescription::Seconds { low, high } => {
                                            format!("{low}-{high}s")
                                        }
                                    };
                                    format!(
                                        "{} [{}x{dose}, {}s]",
                                        e.exercise_id, e.sets, e.rest_sec
                                    )
                                })
                                .collect();
                            println!("{label} => {}", items.join(", "));
                        }
                        if matches!(
                            (preset, day_type),
                            (LocationPreset::Bodyweight, DayType::Pull)
                        ) {
                            assert!(workout.exercises.is_empty(), "{label}");
                        } else {
                            assert!(!workout.exercises.is_empty(), "{label}");
                        }

                        // Every exercise fits the place.
                        for planned in &workout.exercises {
                            let exercise = exercises
                                .iter()
                                .find(|e| e.id == planned.exercise_id)
                                .unwrap();
                            assert!(workout.context.has_equipment(exercise), "{label}");
                        }
                        // A primary pattern repeats only once every primary slot pattern of
                        // the day that the place can fill is covered.
                        let picked: Vec<MovementPattern> =
                            workout.exercises.iter().map(|e| e.pattern).collect();
                        let repeats = picked
                            .iter()
                            .enumerate()
                            .any(|(i, p)| p.is_primary() && picked[..i].contains(p));
                        if repeats {
                            for slot in day_type.slots()[0] {
                                let fillable = exercises.iter().any(|e| {
                                    training::classify_pattern(e) == slot.pattern
                                        && staples.contains_key(e.id.as_str())
                                        && workout.context.has_equipment(e)
                                        && training::allowed_levels(workout.context.experience)
                                            .contains(&e.level)
                                });
                                assert!(
                                    !slot.pattern.is_primary()
                                        || !fillable
                                        || picked.contains(&slot.pattern),
                                    "{label}: repeated a pattern before covering {:?}",
                                    slot.pattern
                                );
                            }
                        }
                        // Primary multi-joint work first, core last.
                        let tiers: Vec<u8> = picked
                            .iter()
                            .map(|p| match p {
                                MovementPattern::Accessory => 1,
                                MovementPattern::Core => 2,
                                _ => 0,
                            })
                            .collect();
                        assert!(tiers.is_sorted(), "{label}: {picked:?}");
                    }
                }
            }
        }
    }
}
