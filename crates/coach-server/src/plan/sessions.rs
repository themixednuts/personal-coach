//! Pinned workout sessions under `/v1/fitness/plan/sessions`, and the day summary under
//! `/v1/fitness/summary`. Starting a session stores today's generated workout, so later plan
//! changes or new history don't reshuffle a workout in progress.
//!
//! - `POST /sessions {requestId, location?, minutes?, focus?}` → 201 with the session.
//!   Idempotent per `requestId`: the same request again → 200 with the session as it is now;
//!   a different request under a used id → 409. A request that can't generate a workout is
//!   422 (or 409 `noLocation`). Only one session may be unfinished (409 with
//!   `activeSessionId` otherwise).
//! - `GET /sessions?active=true` → the unfinished session, or `null`.
//! - `GET /sessions/{id}` → the session with the sets logged against it, grouped by exercise.
//! - `PATCH /sessions/{id} {version, op, …}` → one edit (`swap`, `add`, `remove`,
//!   `reorder`). 409 when `version` is stale or the session is finished.
//! - `POST /sessions/{id}/finish` → sets `finishedAt` and returns a summary of sets, reps
//!   and volume per exercise. Finishing again returns the same result.
//! - `DELETE /sessions/{id}` → discards a session with no sets (409 once a set is logged).
//! - `GET /v1/fitness/summary?date=YYYY-MM-DD&zone=` → that day's sets, the unfinished
//!   session and the sessions finished that day. `zone` (IANA) defaults to the server's.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use coach_core::fitness::{LibrarySet, SetEffort};
use coach_core::plan::DayType;
use coach_core::schedule::ScheduleDay;
use coach_core::sync::EntityType;
use coach_core::training::{
    self, PlannedExercise, Prescription, SessionContext, Today, Unavailable,
};
use drizzle::core::{
    asc,
    expr::{alias, coalesce, count, count_distinct, eq, gte, is_not_null, is_null, lt},
};
use jiff::{SignedDuration, civil::Date, tz::TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use super::{
    PlanState, field, iso_time, logged_sets, message, parse_body, read_plan, reply, sql_time,
    unavailable,
};
use crate::clock;
use crate::storage::{
    CoachDb, DbResult, InsertWorkoutSession, Schema, SelectTrainingSet, SelectWorkoutSession, Tx,
    UpdateWorkoutSession, now, time_text, vanished,
};
use crate::sync::touch;

/// Sets for an exercise added by hand. A validation bound only; added exercises default to
/// the session's volume row.
const ADDED_SETS: std::ops::RangeInclusive<u8> = 1..=10;

// ---- Views ----

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LoggedSet {
    reps: Option<u16>,
    duration_sec: Option<u16>,
    load_lb: Option<f64>,
    rpe: Option<f64>,
    performed_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LoggedExercise {
    exercise_id: String,
    name: String,
    sets: Vec<LoggedSet>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionView {
    id: String,
    version: u32,
    started_at: String,
    finished_at: Option<String>,
    workout: serde_json::Value,
    logged: Vec<LoggedExercise>,
    #[serde(skip_serializing_if = "Option::is_none")]
    summary: Option<Summary>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ExerciseSummary {
    exercise_id: String,
    name: String,
    sets: usize,
    reps: u32,
    duration_sec: u32,
    /// Reps × load over the sets that have a load; `null` when none do.
    volume_lb: Option<f64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Summary {
    sets: usize,
    reps: u32,
    duration_sec: u32,
    volume_lb: Option<f64>,
    exercises: Vec<ExerciseSummary>,
}

fn planned(row: &SelectWorkoutSession) -> Vec<PlannedExercise> {
    serde_json::from_value(row.workout["exercises"].clone()).unwrap_or_default()
}

fn session_sets(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Vec<SelectTrainingSet>> {
    let sets = s.training_set;
    tx.select(())
        .from(sets)
        .r#where(eq(sets.workout_session_id, id))
        .order_by((
            asc(coalesce(sets.performed_at, sets.recorded_at)),
            asc(sets.id),
        ))
        .all()
}

/// Sets grouped by exercise: the workout's order first, then anything else logged against it
/// in the order it was first logged.
fn group_sets(
    state: &PlanState,
    exercises: &[PlannedExercise],
    rows: Vec<SelectTrainingSet>,
) -> Vec<LoggedExercise> {
    let mut groups: BTreeMap<String, Vec<SelectTrainingSet>> = BTreeMap::new();
    let mut extra_order = Vec::new();
    for row in rows {
        if !exercises.iter().any(|e| e.exercise_id == row.exercise_id)
            && !extra_order.contains(&row.exercise_id)
        {
            extra_order.push(row.exercise_id.clone());
        }
        groups.entry(row.exercise_id.clone()).or_default().push(row);
    }
    exercises
        .iter()
        .map(|e| e.exercise_id.clone())
        .chain(extra_order)
        .filter_map(|id| {
            let rows = groups.remove(&id)?;
            Some(LoggedExercise {
                name: state
                    .exercise(&id)
                    .map_or_else(|| id.clone(), |exercise| exercise.name.clone()),
                exercise_id: id,
                sets: rows
                    .into_iter()
                    .map(|row| LoggedSet {
                        reps: row.reps,
                        duration_sec: row.duration_sec,
                        load_lb: row.load_tenths_lb.map(|load| f64::from(load) / 10.0),
                        rpe: row.rpe_tenths.map(|rpe| f64::from(rpe) / 10.0),
                        performed_at: iso_time(
                            row.performed_at.as_deref().unwrap_or(&row.recorded_at),
                        ),
                    })
                    .collect(),
            })
        })
        .collect()
}

fn view(
    tx: &Tx<'_>,
    s: Schema,
    state: &PlanState,
    row: SelectWorkoutSession,
) -> DbResult<SessionView> {
    let sets = session_sets(tx, s, &row.id)?;
    let logged = group_sets(state, &planned(&row), sets);
    Ok(SessionView {
        summary: row.finished_at.as_ref().map(|_| summarize(&logged)),
        logged,
        id: row.id,
        version: row.version,
        started_at: row.started_at,
        finished_at: row.finished_at,
        workout: row.workout,
    })
}

fn summarize(logged: &[LoggedExercise]) -> Summary {
    let volume = |sets: &[LoggedSet]| -> Option<u64> {
        let loaded: Vec<u64> = sets
            .iter()
            .filter_map(|set| {
                let tenths = (set.load_lb? * 10.0).round() as u64;
                Some(tenths * u64::from(set.reps?))
            })
            .collect();
        (!loaded.is_empty()).then(|| loaded.iter().sum())
    };
    let to_lb = |tenths: u64| tenths as f64 / 10.0;
    let exercises: Vec<(ExerciseSummary, Option<u64>)> = logged
        .iter()
        .map(|exercise| {
            let tenths = volume(&exercise.sets);
            (
                ExerciseSummary {
                    exercise_id: exercise.exercise_id.clone(),
                    name: exercise.name.clone(),
                    sets: exercise.sets.len(),
                    reps: exercise
                        .sets
                        .iter()
                        .filter_map(|set| set.reps.map(u32::from))
                        .sum(),
                    duration_sec: exercise
                        .sets
                        .iter()
                        .filter_map(|set| set.duration_sec.map(u32::from))
                        .sum(),
                    volume_lb: tenths.map(to_lb),
                },
                tenths,
            )
        })
        .collect();
    let loaded: Vec<u64> = exercises.iter().filter_map(|(_, tenths)| *tenths).collect();
    Summary {
        sets: exercises.iter().map(|(e, _)| e.sets).sum(),
        reps: exercises.iter().map(|(e, _)| e.reps).sum(),
        duration_sec: exercises.iter().map(|(e, _)| e.duration_sec).sum(),
        volume_lb: (!loaded.is_empty()).then(|| to_lb(loaded.iter().sum())),
        exercises: exercises.into_iter().map(|(e, _)| e).collect(),
    }
}

fn find(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<SelectWorkoutSession>> {
    tx.select(())
        .from(s.workout_session)
        .r#where(eq(s.workout_session.id, id))
        .get()
}

/// Whether a workout was discarded.
pub(crate) fn session_missing(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<bool> {
    Ok(find(tx, s, id)?.is_none())
}

/// A workout as the change feed sends it: `GET /sessions/{id}`.
pub(crate) fn session_record(
    tx: &Tx<'_>,
    s: Schema,
    state: &PlanState,
    id: &str,
) -> DbResult<Option<serde_json::Value>> {
    find(tx, s, id)?
        .map(|row| Ok(serde_json::to_value(view(tx, s, state, row)?)?))
        .transpose()
}

fn active(tx: &Tx<'_>, s: Schema) -> DbResult<Option<SelectWorkoutSession>> {
    tx.select(())
        .from(s.workout_session)
        .r#where(is_null(s.workout_session.finished_at))
        .get()
}

pub(super) fn set_error(
    tx: &Tx<'_>,
    s: Schema,
    id: &str,
    set: &LibrarySet,
) -> DbResult<Option<Response>> {
    let Some(row) = find(tx, s, id)?.filter(|row| row.finished_at.is_none()) else {
        return Ok(Some(field(
            "workoutSessionId",
            "Log sets in a workout that's in progress.",
        )));
    };
    let Some(exercise) = planned(&row)
        .into_iter()
        .find(|exercise| exercise.exercise_id == set.exercise_id)
    else {
        return Ok(Some(field(
            "exerciseId",
            "That exercise isn't in this workout.",
        )));
    };
    Ok(match (exercise.prescription, set.effort) {
        (Prescription::Reps { .. }, SetEffort::DurationSec(_)) => {
            Some(field("reps", "Enter reps for this exercise."))
        }
        (Prescription::Seconds { .. }, SetEffort::Reps(_)) => {
            Some(field("durationSec", "Enter seconds for this hold."))
        }
        _ => None,
    })
}

fn session_unavailable(error: crate::storage::StorageError) -> Response {
    eprintln!("Workout session storage unavailable: {error}");
    message(
        StatusCode::SERVICE_UNAVAILABLE,
        "Couldn't reach your workout. Try again.",
    )
}

fn not_found() -> Response {
    message(StatusCode::NOT_FOUND, "Unknown workout.")
}

fn finished_conflict() -> Response {
    message(StatusCode::CONFLICT, "This workout is finished.")
}

// ---- Start ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StartBody {
    request_id: Uuid,
    #[serde(default)]
    location: Option<String>,
    #[serde(default)]
    minutes: Option<u16>,
    #[serde(default)]
    focus: Option<String>,
}

/// The cleaned request. A retry must match it exactly.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StartRequest {
    location: Option<String>,
    minutes: Option<u16>,
    focus: Option<DayType>,
}

enum Started {
    Created(Box<SessionView>),
    Existing(Box<SessionView>),
    Conflict,
    Busy(String),
    Empty,
    Unavailable(Unavailable),
}

pub(super) async fn start(State(state): State<Arc<PlanState>>, body: Bytes) -> Response {
    let body: StartBody = match parse_body(&body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    let focus = match body.focus.as_deref().map(str::trim) {
        None | Some("" | "auto" | "automatic") => None,
        Some(text) => match serde_json::from_value::<DayType>(json!(text)) {
            Ok(focus) => Some(focus),
            Err(_) => return field("focus", "Unknown focus."),
        },
    };
    let request = StartRequest {
        location: body
            .location
            .map(|location| location.trim().to_owned())
            .filter(|location| !location.is_empty()),
        minutes: body.minutes,
        focus,
    };
    let Ok(request_body) = serde_json::to_string(&request) else {
        return message(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Couldn't read the request.",
        );
    };
    let request_id = body.request_id.to_string();
    let through = clock::now();
    let Ok(since) = through.checked_sub(SignedDuration::from_hours(training::WINDOW_DAYS * 24))
    else {
        return message(StatusCode::INTERNAL_SERVER_ERROR, "Clock error.");
    };
    let worker = state.clone();
    let started = state
        .db
        .write(move |tx, s| {
            let sessions = s.workout_session;
            let stored: Option<SelectWorkoutSession> = tx
                .select(())
                .from(sessions)
                .r#where(eq(sessions.request_id, &request_id))
                .get()?;
            if let Some(stored) = stored {
                return Ok(if stored.request_body == request_body {
                    Started::Existing(Box::new(view(tx, s, &worker, stored)?))
                } else {
                    Started::Conflict
                });
            }
            let plan = read_plan(tx, s)?;
            let history =
                training::resolve_history(&worker.library, &logged_sets(tx, s, since, through)?);
            let today = Today {
                location: request.location.as_deref(),
                minutes: request.minutes,
                focus: request.focus,
            };
            let workout = match training::generate(&plan.plan, &worker.library, &history, &today) {
                Ok(workout) => workout,
                Err(reason) => return Ok(Started::Unavailable(reason)),
            };
            if let Some(current) = active(tx, s)? {
                return Ok(Started::Busy(current.id));
            }
            if workout.exercises.is_empty() {
                return Ok(Started::Empty);
            }
            let id = Uuid::new_v4().to_string();
            let snapshot = serde_json::to_value(&workout)?;
            tx.insert(sessions)
                .values([InsertWorkoutSession::new(
                    &id,
                    &request_id,
                    &request_body,
                    &workout.title,
                    snapshot,
                    workout.context,
                )])
                .execute()?;
            touch(tx, s, EntityType::WorkoutSession, &id)?;
            let row = find(tx, s, &id)?.ok_or_else(|| vanished("the new workout"))?;
            Ok(Started::Created(Box::new(view(tx, s, &worker, row)?)))
        })
        .await;
    match started {
        Ok(Started::Created(session)) => (StatusCode::CREATED, Json(session)).into_response(),
        Ok(Started::Existing(session)) => Json(session).into_response(),
        Ok(Started::Conflict) => message(
            StatusCode::CONFLICT,
            "This request id already started a different workout.",
        ),
        Ok(Started::Busy(id)) => reply(
            StatusCode::CONFLICT,
            json!({
                "message": "Finish or discard the workout in progress first.",
                "activeSessionId": id,
            }),
        ),
        Ok(Started::Empty) => reply(
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({
                "message": "No exercises fit. Try another focus or place.",
                "reason": "noExercises",
            }),
        ),
        Ok(Started::Unavailable(Unavailable::NoLocation)) => reply(
            StatusCode::CONFLICT,
            json!({ "message": "Choose where you train first.", "reason": "noLocation" }),
        ),
        Ok(Started::Unavailable(Unavailable::UnknownLocation)) => {
            field("location", "Unknown place.")
        }
        Ok(Started::Unavailable(Unavailable::InvalidMinutes)) => {
            field("minutes", "Choose a session from 10 to 180 minutes.")
        }
        Err(error) => unavailable(error),
    }
}

// ---- Read ----

#[derive(Deserialize)]
pub(super) struct ListQuery {
    active: Option<String>,
}

pub(super) async fn current(
    State(state): State<Arc<PlanState>>,
    Query(query): Query<ListQuery>,
) -> Response {
    if query.active.as_deref() != Some("true") {
        return field("active", "Ask for the active workout with active=true.");
    }
    let worker = state.clone();
    let found = state
        .db
        .read(move |tx, s| {
            active(tx, s)?
                .map(|row| view(tx, s, &worker, row))
                .transpose()
        })
        .await;
    match found {
        Ok(session) => Json(session).into_response(),
        Err(error) => session_unavailable(error),
    }
}

pub(super) async fn one(State(state): State<Arc<PlanState>>, Path(id): Path<String>) -> Response {
    let worker = state.clone();
    let found = state
        .db
        .read(move |tx, s| {
            find(tx, s, &id)?
                .map(|row| view(tx, s, &worker, row))
                .transpose()
        })
        .await;
    match found {
        Ok(Some(session)) => Json(session).into_response(),
        Ok(None) => not_found(),
        Err(error) => session_unavailable(error),
    }
}

// ---- Edit ----

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
enum Op {
    #[serde(rename_all = "camelCase")]
    Swap { from: String, to: String },
    #[serde(rename_all = "camelCase")]
    Add {
        exercise_id: String,
        #[serde(default)]
        sets: Option<u8>,
    },
    #[serde(rename_all = "camelCase")]
    Remove { exercise_id: String },
    #[serde(rename_all = "camelCase")]
    Reorder { exercise_ids: Vec<String> },
}

#[derive(Debug, Deserialize)]
struct Edit {
    version: u32,
    #[serde(flatten)]
    op: Op,
}

impl PlanState {
    /// A library exercise that the session's place has the equipment for, and that isn't
    /// already in the workout.
    fn addable(
        &self,
        name: &str,
        id: &str,
        context: &SessionContext,
        exercises: &[PlannedExercise],
    ) -> Result<PlannedExercise, Response> {
        let exercise = self
            .exercise(id)
            .ok_or_else(|| field(name, "Unknown exercise."))?;
        if !context.has_equipment(exercise) {
            return Err(field(
                name,
                "This place doesn't have the equipment for that exercise.",
            ));
        }
        if exercises.iter().any(|e| e.exercise_id == exercise.id) {
            return Err(field(name, "That exercise is already in this workout."));
        }
        Ok(context.plan(exercise))
    }

    /// The workout's exercises after `op`, or the field error.
    fn apply(
        &self,
        op: Op,
        context: &SessionContext,
        mut exercises: Vec<PlannedExercise>,
    ) -> Result<Vec<PlannedExercise>, Response> {
        let position = |exercises: &[PlannedExercise], name: &str, id: &str| {
            exercises
                .iter()
                .position(|e| e.exercise_id == id)
                .ok_or_else(|| field(name, "That exercise isn't in this workout."))
        };
        match op {
            Op::Swap { from, to } => {
                let at = position(&exercises, "from", &from)?;
                let mut next = self.addable("to", &to, context, &exercises)?;
                let sets = exercises[at].sets;
                next = self
                    .exercise(&next.exercise_id)
                    .map_or(next, |exercise| context.plan_with_sets(exercise, sets));
                exercises[at] = next;
            }
            Op::Add { exercise_id, sets } => {
                let mut next = self.addable("exerciseId", &exercise_id, context, &exercises)?;
                if let Some(sets) = sets {
                    if !ADDED_SETS.contains(&sets) {
                        return Err(field("sets", "Choose 1 to 10 sets."));
                    }
                    next.sets = sets;
                }
                exercises.push(next);
            }
            Op::Remove { exercise_id } => {
                let at = position(&exercises, "exerciseId", &exercise_id)?;
                exercises.remove(at);
            }
            Op::Reorder { exercise_ids } => {
                let current: HashSet<&str> =
                    exercises.iter().map(|e| e.exercise_id.as_str()).collect();
                let requested: HashSet<&str> = exercise_ids.iter().map(String::as_str).collect();
                if exercise_ids.len() != exercises.len() || requested != current {
                    return Err(field(
                        "exerciseIds",
                        "List every exercise in this workout once.",
                    ));
                }
                exercises.sort_by_key(|e| {
                    exercise_ids
                        .iter()
                        .position(|id| *id == e.exercise_id)
                        .unwrap_or(usize::MAX)
                });
            }
        }
        Ok(exercises)
    }
}

enum Edited {
    Saved(Box<SessionView>),
    Invalid(Response),
    Stale(Box<SessionView>),
    Finished,
    Missing,
}

pub(super) async fn edit(
    State(state): State<Arc<PlanState>>,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let edit: Edit = match parse_body(&body) {
        Ok(edit) => edit,
        Err(response) => return response,
    };
    let worker = state.clone();
    let edited = state
        .db
        .write(move |tx, s| {
            let Some(row) = find(tx, s, &id)? else {
                return Ok(Edited::Missing);
            };
            if row.finished_at.is_some() {
                return Ok(Edited::Finished);
            }
            if row.version != edit.version {
                return Ok(Edited::Stale(Box::new(view(tx, s, &worker, row)?)));
            }
            let replaced = match &edit.op {
                Op::Swap { from, .. } => Some(from),
                Op::Remove { exercise_id } => Some(exercise_id),
                _ => None,
            };
            if let Some(exercise_id) = replaced
                && session_sets(tx, s, &id)?
                    .iter()
                    .any(|set| &set.exercise_id == exercise_id)
            {
                return Ok(Edited::Invalid(message(
                    StatusCode::CONFLICT,
                    "Sets are already logged for this exercise.",
                )));
            }
            let exercises = match worker.apply(edit.op, &row.context, planned(&row)) {
                Ok(exercises) => exercises,
                Err(response) => return Ok(Edited::Invalid(response)),
            };
            let mut workout = row.workout.clone();
            workout["exercises"] = serde_json::to_value(&exercises)?;
            let sessions = s.workout_session;
            tx.update(sessions)
                .set(
                    UpdateWorkoutSession::default()
                        .with_workout(workout)
                        .with_version(row.version + 1),
                )
                .r#where(eq(sessions.id, &id))
                .execute()?;
            touch(tx, s, EntityType::WorkoutSession, &id)?;
            let row = find(tx, s, &id)?.ok_or_else(|| vanished("the edited workout"))?;
            Ok(Edited::Saved(Box::new(view(tx, s, &worker, row)?)))
        })
        .await;
    match edited {
        Ok(Edited::Saved(session)) => Json(session).into_response(),
        Ok(Edited::Invalid(response)) => response,
        Ok(Edited::Stale(current)) => reply(
            StatusCode::CONFLICT,
            json!({
                "message": "This workout changed somewhere else. Review it and try again.",
                "current": current,
            }),
        ),
        Ok(Edited::Finished) => finished_conflict(),
        Ok(Edited::Missing) => not_found(),
        Err(error) => session_unavailable(error),
    }
}

// ---- Finish and discard ----

pub(super) async fn finish(
    State(state): State<Arc<PlanState>>,
    Path(id): Path<String>,
) -> Response {
    let worker = state.clone();
    let finished = state
        .db
        .write(move |tx, s| {
            let Some(row) = find(tx, s, &id)? else {
                return Ok(None);
            };
            let row = if row.finished_at.is_some() {
                row
            } else {
                let sessions = s.workout_session;
                tx.update(sessions)
                    .set(
                        UpdateWorkoutSession::default()
                            .with_finished_at(now())
                            .with_version(row.version + 1),
                    )
                    .r#where(eq(sessions.id, &id))
                    .execute()?;
                touch(tx, s, EntityType::WorkoutSession, &id)?;
                find(tx, s, &id)?.ok_or_else(|| vanished("the finished workout"))?
            };
            view(tx, s, &worker, row).map(Some)
        })
        .await;
    match finished {
        Ok(Some(finished)) => Json(finished).into_response(),
        Ok(None) => not_found(),
        Err(error) => session_unavailable(error),
    }
}

enum Discarded {
    Done,
    HasSets,
    Missing,
}

pub(super) async fn discard(
    State(state): State<Arc<PlanState>>,
    Path(id): Path<String>,
) -> Response {
    let discarded = state
        .db
        .write(move |tx, s| {
            if find(tx, s, &id)?.is_none() {
                return Ok(Discarded::Missing);
            }
            if !session_sets(tx, s, &id)?.is_empty() {
                return Ok(Discarded::HasSets);
            }
            let sessions = s.workout_session;
            tx.delete(sessions)
                .r#where(eq(sessions.id, &id))
                .execute()?;
            touch(tx, s, EntityType::WorkoutSession, &id)?;
            Ok(Discarded::Done)
        })
        .await;
    match discarded {
        Ok(Discarded::Done) => StatusCode::NO_CONTENT.into_response(),
        Ok(Discarded::HasSets) => message(
            StatusCode::CONFLICT,
            "Sets are logged in this workout. Finish it instead.",
        ),
        Ok(Discarded::Missing) => not_found(),
        Err(error) => session_unavailable(error),
    }
}

// ---- Day summary ----

pub fn summary_routes(db: CoachDb) -> Router {
    Router::new().route("/", get(day_summary)).with_state(db)
}

#[derive(Deserialize)]
struct SummaryQuery {
    date: Option<String>,
    zone: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct FinishedSession {
    id: String,
    title: String,
    finished_at: String,
    sets: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DaySummary {
    date: Date,
    sets_logged: u64,
    /// Distinct exercises with a set that day.
    exercises: u64,
    active_session_id: Option<String>,
    finished_sessions: Vec<FinishedSession>,
}

async fn day_summary(State(db): State<CoachDb>, Query(query): Query<SummaryQuery>) -> Response {
    let zone = match query.zone.as_deref() {
        Some(name) => match TimeZone::get(name) {
            Ok(zone) => zone,
            Err(_) => return field("zone", "Unknown time zone."),
        },
        None => clock::zone(),
    };
    let date = match query.date.as_deref() {
        None => clock::now().to_zoned_datetime(zone.clone()).date(),
        Some(text) => match text.parse::<Date>() {
            Ok(date) => date,
            Err(_) => return field("date", "Use a date like 2026-12-03."),
        },
    };
    let Ok(day) = ScheduleDay::new(date, zone) else {
        return field("date", "Use a date like 2026-12-03.");
    };
    let summary = db
        .read(move |tx, s| {
            let sets = s.training_set;
            let performed = || coalesce(sets.performed_at, sets.recorded_at);
            let (start, end) = (sql_time(day.start), sql_time(day.end));
            let (sets_logged, exercises): (i64, i64) = tx
                .select((
                    alias(count(sets.id), "sets"),
                    alias(count_distinct(sets.exercise_id), "exercises"),
                ))
                .from(sets)
                .r#where((gte(performed(), start), lt(performed(), end)))
                .get::<(i64, i64), _, _>()?;
            let sessions = s.workout_session;
            let finished: Vec<SelectWorkoutSession> = tx
                .select(())
                .from(sessions)
                .r#where((
                    is_not_null(sessions.finished_at),
                    gte(sessions.finished_at, time_text(day.start)),
                    lt(sessions.finished_at, time_text(day.end)),
                ))
                .order_by((asc(sessions.finished_at), asc(sessions.id)))
                .all()?;
            let mut finished_sessions = Vec::new();
            for row in finished {
                let (logged,) = tx
                    .select(alias(count(sets.id), "sets"))
                    .from(sets)
                    .r#where(eq(sets.workout_session_id, &row.id))
                    .get::<(i64,), _, _>()?;
                finished_sessions.push(FinishedSession {
                    finished_at: row.finished_at.unwrap_or_default(),
                    id: row.id,
                    title: row.title,
                    sets: logged.unsigned_abs(),
                });
            }
            Ok(DaySummary {
                date,
                sets_logged: sets_logged.unsigned_abs(),
                exercises: exercises.unsigned_abs(),
                active_session_id: active(tx, s)?.map(|row| row.id),
                finished_sessions,
            })
        })
        .await;
    match summary {
        Ok(summary) => Json(summary).into_response(),
        Err(error) => session_unavailable(error),
    }
}
