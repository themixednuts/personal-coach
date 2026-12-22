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
//!
//! `PlannedSessions` puts a workout on the schedule on each of the plan's preferred days.

use std::{collections::HashMap, sync::Arc};

use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use coach_core::exercises::Exercise;
use coach_core::fitness::{LibrarySet, SetEffort, parse_set_load, parse_set_rpe};
use coach_core::plan::{DayType, FieldError, LocationPreset, PlanGoal, PlanVersion, Weekday};
use coach_core::schedule::{
    AppAction, ItemKind, ScheduleDay, ScheduleItem, ScheduleSource, ScheduleTime,
};
use coach_core::sync::{EntityType, SINGLETON_ID};
use coach_core::training::{self, LoggedSets, Today, Unavailable};
use drizzle::core::{
    desc,
    expr::{alias, coalesce, count, eq, gte, is_not_null, is_null, lt, lte, max},
};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::json;
use uuid::Uuid;

mod sessions;

pub use sessions::summary_routes;
pub(crate) use sessions::{session_missing, session_record};

use crate::clock;
use crate::storage::{
    CoachDb, DbResult, InsertTrainingPlan, InsertTrainingSet, Schema, SelectTrainingPlan,
    SelectTrainingSet, SelectWorkoutSession, StorageError, Tx, UpdateTrainingPlan, nullable,
    time_text,
};
use crate::sync::touch;

const HISTORY_LIMIT: usize = 30;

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
        .route("/sets", get(history).post(record))
        .route("/sessions", get(sessions::current).post(sessions::start))
        .route(
            "/sessions/{id}",
            get(sessions::one)
                .patch(sessions::edit)
                .delete(sessions::discard),
        )
        .route("/sessions/{id}/finish", post(sessions::finish))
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
    let through = clock::now();
    let Ok(since) = through.checked_sub(SignedDuration::from_hours(training::WINDOW_DAYS * 24))
    else {
        return message(StatusCode::INTERNAL_SERVER_ERROR, "Clock error.");
    };
    let loaded = state
        .db
        .read(move |tx, s| Ok((read_plan(tx, s)?, logged_sets(tx, s, since, through)?)))
        .await;
    let (plan, rows) = match loaded {
        Ok(loaded) => loaded,
        Err(error) => return unavailable(error),
    };
    let history = training::resolve_history(&state.library, &rows);
    let request = Today {
        location: location.as_deref(),
        minutes,
        focus,
    };
    match training::generate(&plan.plan, &state.library, &history, &request) {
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

// ---- Sets ----

/// Reps and loads may be sent as JSON numbers or as the strings a form posts.
fn text_or_number<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    Ok(match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::String(text) => text,
        serde_json::Value::Number(number) => number.to_string(),
        serde_json::Value::Null => String::new(),
        _ => return Err(serde::de::Error::custom("expected a number or a string")),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetBody {
    request_id: Uuid,
    #[serde(default)]
    exercise_id: String,
    #[serde(default, deserialize_with = "text_or_number")]
    reps: String,
    #[serde(default, deserialize_with = "text_or_number")]
    duration_sec: String,
    #[serde(default, deserialize_with = "text_or_number")]
    load_lb: String,
    #[serde(default, deserialize_with = "text_or_number")]
    rpe: String,
    #[serde(default)]
    performed_at: Option<Timestamp>,
    #[serde(default)]
    workout_session_id: Option<Uuid>,
}

impl PlanState {
    fn prepare(&self, body: SetBody, now: Timestamp) -> Result<LibrarySet, Response> {
        let exercise = self
            .exercise(&body.exercise_id)
            .ok_or_else(|| field("exerciseId", "Unknown exercise."))?;
        let effort = SetEffort::parse(&body.reps, &body.duration_sec)
            .map_err(|(name, text)| field(name, text))?;
        let load_tenths_lb = parse_set_load(&body.load_lb).map_err(|text| field("loadLb", text))?;
        let rpe_tenths = parse_set_rpe(&body.rpe).map_err(|text| field("rpe", text))?;
        if body
            .performed_at
            .is_some_and(|at| at > now + SignedDuration::from_mins(5))
        {
            return Err(field("performedAt", "That time hasn't happened yet."));
        }
        Ok(LibrarySet {
            request_id: body.request_id,
            exercise_id: exercise.id.clone(),
            effort,
            load_tenths_lb,
            rpe_tenths,
            performed_at: body.performed_at,
            workout_session_id: body.workout_session_id,
        })
    }
}

async fn record(State(state): State<Arc<PlanState>>, body: Bytes) -> Response {
    let set = match parse_body::<SetBody>(&body).and_then(|body| state.prepare(body, clock::now()))
    {
        Ok(set) => set,
        Err(response) => return response,
    };
    let recorded = state.db.write(move |tx, s| record_set(tx, s, &set)).await;
    match recorded {
        Ok(Ok(true)) => StatusCode::NO_CONTENT.into_response(),
        Ok(Ok(false)) => message(
            StatusCode::CONFLICT,
            "This request id was already used for a different set.",
        ),
        Ok(Err(response)) => response,
        Err(error) => unavailable(error),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HistoryQuery {
    exercise_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LoggedSet {
    reps: Option<u16>,
    duration_sec: Option<u16>,
    load_lb: Option<f64>,
    /// The owner's own entry; `null` when they gave none.
    rpe: Option<f64>,
    performed_at: String,
    workout_session_id: Option<String>,
}

async fn history(
    State(state): State<Arc<PlanState>>,
    Query(query): Query<HistoryQuery>,
) -> Response {
    let Some(exercise) = state.exercise(&query.exercise_id) else {
        return message(StatusCode::NOT_FOUND, "Unknown exercise.");
    };
    let id = exercise.id.clone();
    match state.db.read(move |tx, s| exercise_sets(tx, s, id)).await {
        Ok(sets) => Json(json!({ "exerciseId": exercise.id, "sets": sets })).into_response(),
        Err(error) => unavailable(error),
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

/// Per exercise: sets performed in `since..=through`, and the last time it was performed.
fn logged_sets(
    tx: &Tx<'_>,
    s: Schema,
    since: Timestamp,
    through: Timestamp,
) -> DbResult<Vec<LoggedSets>> {
    let sets = s.training_set;
    let performed = || coalesce(sets.performed_at, sets.recorded_at);
    let (since, through) = (sql_time(since), sql_time(through));
    let last: Vec<(String, Option<String>)> = tx
        .select((sets.exercise_id, alias(max(performed()), "last_performed")))
        .from(sets)
        .r#where(lte(performed(), through.clone()))
        .group_by(sets.exercise_id)
        .all()?;
    let in_window: HashMap<String, i64> = tx
        .select((sets.exercise_id, alias(count(sets.id), "sets")))
        .from(sets)
        .r#where((gte(performed(), since), lte(performed(), through)))
        .group_by(sets.exercise_id)
        .all::<(String, i64), _, _>()?
        .into_iter()
        .collect();
    Ok(last
        .into_iter()
        .map(|(exercise_id, last_performed)| LoggedSets {
            sets_in_window: in_window
                .get(&exercise_id)
                .copied()
                .unwrap_or_default()
                .unsigned_abs(),
            last_performed: last_performed.as_deref().and_then(parse_sql_time),
            exercise_id,
        })
        .collect())
}

/// Logs a set once per request id. Returns false when the id was already used for a
/// different set; the stored row is the receipt, so a retry with the same set succeeds.
fn record_set(tx: &Tx<'_>, s: Schema, set: &LibrarySet) -> DbResult<Result<bool, Response>> {
    let sets = s.training_set;
    let request_id = set.request_id.to_string();
    let performed_at = set.performed_at.map(sql_time);
    let session = set.workout_session_id.map(|id| id.to_string());
    let (reps, duration_sec) = set.effort.columns();
    let receipt: Option<SelectTrainingSet> = tx
        .select(())
        .from(sets)
        .r#where(eq(sets.request_id, &request_id))
        .get()?;
    if let Some(receipt) = receipt {
        return Ok(Ok(receipt.exercise_id == set.exercise_id
            && receipt.reps == reps
            && receipt.duration_sec == duration_sec
            && receipt.load_tenths_lb == set.load_tenths_lb
            && receipt.rpe_tenths == set.rpe_tenths
            && receipt.performed_at == performed_at
            && receipt.workout_session_id == session));
    }
    if let Some(id) = &session
        && let Some(response) = sessions::set_error(tx, s, id, set)?
    {
        return Ok(Err(response));
    }
    tx.insert(sets)
        .values([InsertTrainingSet::new(&request_id, &set.exercise_id)
            .with_reps(nullable(reps))
            .with_duration_sec(nullable(duration_sec))
            .with_load_tenths_lb(nullable(set.load_tenths_lb))
            .with_rpe_tenths(nullable(set.rpe_tenths))
            .with_performed_at(nullable(performed_at))
            .with_workout_session_id(nullable(session.as_deref()))])
        .execute()?;
    touch(tx, s, EntityType::TrainingSet, &request_id)?;
    // The workout's record holds its sets.
    if let Some(session) = &session {
        touch(tx, s, EntityType::WorkoutSession, session)?;
    }
    Ok(Ok(true))
}

/// The plan as the change feed sends it.
pub(crate) fn plan_record(tx: &Tx<'_>, s: Schema) -> DbResult<serde_json::Value> {
    Ok(serde_json::to_value(read_plan(tx, s)?)?)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SetRecord {
    request_id: String,
    exercise_id: String,
    #[serde(flatten)]
    set: LoggedSet,
}

/// One set as the change feed sends it: what `GET /sets` returns, with its exercise.
pub(crate) fn set_record(
    tx: &Tx<'_>,
    s: Schema,
    request_id: &str,
) -> DbResult<Option<serde_json::Value>> {
    let row: Option<SelectTrainingSet> = tx
        .select(())
        .from(s.training_set)
        .r#where(eq(s.training_set.request_id, request_id))
        .get()?;
    row.map(|row| {
        Ok(serde_json::to_value(SetRecord {
            request_id: row.request_id.clone(),
            exercise_id: row.exercise_id.clone(),
            set: logged_set(row),
        })?)
    })
    .transpose()
}

fn logged_set(row: SelectTrainingSet) -> LoggedSet {
    LoggedSet {
        reps: row.reps,
        duration_sec: row.duration_sec,
        load_lb: row.load_tenths_lb.map(|load| f64::from(load) / 10.0),
        rpe: row.rpe_tenths.map(|rpe| f64::from(rpe) / 10.0),
        performed_at: iso_time(row.performed_at.as_deref().unwrap_or(&row.recorded_at)),
        workout_session_id: row.workout_session_id,
    }
}

/// Newest first by when the set was performed.
fn exercise_sets(tx: &Tx<'_>, s: Schema, exercise_id: String) -> DbResult<Vec<LoggedSet>> {
    let sets = s.training_set;
    let rows: Vec<SelectTrainingSet> = tx
        .select(())
        .from(sets)
        .r#where(eq(sets.exercise_id, exercise_id))
        .order_by((
            desc(coalesce(sets.performed_at, sets.recorded_at)),
            desc(sets.id),
        ))
        .limit(HISTORY_LIMIT)
        .all()?;
    Ok(rows.into_iter().map(logged_set).collect())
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

fn sets_phrase(sets: u64) -> String {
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
        let start = time_text(day.start);
        let end = time_text(day.end);
        let weekday =
            WEEKDAYS[usize::from(day.date.weekday().to_monday_zero_offset().unsigned_abs())];
        let (doc, finished_count, finished_sets, active_count, active_sets) = self
            .0
            .read(move |tx, s| {
                let doc = read_plan(tx, s)?;
                if !doc.plan.preferred_days.contains(&weekday) {
                    return Ok((doc, 0usize, 0u64, 0usize, 0u64));
                }
                let sessions = s.workout_session;
                let sets = s.training_set;
                let finished: Vec<SelectWorkoutSession> = tx
                    .select(())
                    .from(sessions)
                    .r#where((
                        is_not_null(sessions.finished_at),
                        gte(sessions.finished_at, &start),
                        lt(sessions.finished_at, &end),
                    ))
                    .all()?;
                let mut finished_sets = 0u64;
                for row in &finished {
                    let (logged,) = tx
                        .select(alias(count(sets.id), "sets"))
                        .from(sets)
                        .r#where(eq(sets.workout_session_id, &row.id))
                        .get::<(i64,), _, _>()?;
                    finished_sets += logged.unsigned_abs();
                }
                let active: Vec<SelectWorkoutSession> = tx
                    .select(())
                    .from(sessions)
                    .r#where((
                        is_null(sessions.finished_at),
                        gte(sessions.started_at, &start),
                        lt(sessions.started_at, &end),
                    ))
                    .all()?;
                let mut active_sets = 0u64;
                for row in &active {
                    let (logged,) = tx
                        .select(alias(count(sets.id), "sets"))
                        .from(sets)
                        .r#where(eq(sets.workout_session_id, &row.id))
                        .get::<(i64,), _, _>()?;
                    active_sets += logged.unsigned_abs();
                }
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

    use super::*;

    async fn serve(name: &str) -> (SocketAddr, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "coach-plan-{name}-{}-{}",
            std::process::id(),
            Timestamp::now().as_nanosecond()
        ));
        let db = CoachDb::open(&root.join("coach.sqlite3")).unwrap();
        let library = crate::exercises::Library::load().unwrap();
        let app = Router::new()
            .nest("/v1/fitness/summary", summary_routes(db.clone()))
            .nest("/v1/fitness/plan", routes(db, library.exercises().into()));
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (addr, root)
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
                    "dumbbellIncrements": { "minLb": 5, "maxLb": 100, "stepLb": 5 }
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
        assert_eq!(saved["locations"][0]["dumbbellIncrements"]["maxLb"], 100.0);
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
        assert_eq!(exercises.len(), 5);
        for exercise in exercises {
            let expected = match exercise["prescriptionRule"].as_str().unwrap() {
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
        assert_eq!(rationale["evidence"].as_array().unwrap().len(), 7);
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
        assert_eq!(short["exercises"].as_array().unwrap().len(), 3);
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
            json!([{ "reps": 8, "durationSec": null, "loadLb": 50.5, "rpe": 8.5, "performedAt": "2026-12-01T23:30:00Z", "workoutSessionId": null }])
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
        assert_eq!(session["workout"]["exercises"].as_array().unwrap().len(), 4);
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
        assert_eq!(added["workout"]["exercises"][4]["sets"], 2);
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
        assert_eq!(exercise_ids(&removed).len(), 4);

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
            added_hold["workout"]["exercises"][4]["prescription"]["kind"],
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
        let (status, _) = send(
            addr,
            "PATCH",
            &path,
            Some(&json!({ "version": 6, "op": "remove", "exerciseId": "plank" })),
        )
        .await;
        assert_eq!(status, 409, "a workout edit cannot hide a logged set");
        let (status, body) = log_set(addr, "pushups", 12, None, &Uuid::new_v4().to_string()).await;
        assert_eq!(
            (status, body["errors"][0]["field"].as_str()),
            (422, Some("workoutSessionId"))
        );
        let (status, _) = send(addr, "DELETE", &path, None).await;
        assert_eq!(status, 409, "a session with sets can't be discarded");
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
                dumbbell_increments: None,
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
        let no_history = std::collections::BTreeMap::new();
        for minutes in [45, 90] {
            for preset in PRESETS {
                for goal in GOALS {
                    for day_type in DAY_TYPES {
                        let plan = preset_plan(preset, goal, minutes);
                        let today = Today {
                            focus: Some(day_type),
                            ..Today::default()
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
                            for slot in day_type.slots() {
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
