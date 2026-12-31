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
//! - `GET /sessions/{id}/choices?q=&instead=&otherGear=` → exercises that can be added: the
//!   workout's place has the gear and they aren't in it yet. `instead` offers those for the same
//!   muscles as one being swapped, `otherGear` only those that need none of its gear.
//! - `PATCH /sessions/{id} {version, op, …}` — one edit (`swap`, `add`, `remove`, `reorder`,
//!   `superset`, `separate`, `lowering`). 409 when `version` is stale or the session is finished. Sets
//!   logged for an exercise that is swapped or removed stay in the workout.
//! - `POST /sessions/{id}/finish` — sets `finishedAt` and returns a summary of sets, reps
//!   and volume per exercise. Finishing again returns the same result. A paused workout
//!   ends at its last set, because nothing was done after it.
//! - `POST /sessions/{id}/reopen` — back in progress (409 while another one is).
//! - `DELETE /sessions/{id}` — removes a session with its sets, and
//!   `POST /sessions/{id}/restore` brings them back. One without any sets is really gone.
//! - `GET /v1/fitness/summary?date=YYYY-MM-DD` → that day's sets, the unfinished
//!   session and the sessions finished that day.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use coach_core::exercises::{self, Exercise, ExerciseEquipment, ExerciseQuery};
use coach_core::fitness::{LibrarySet, SetEffort, SetKind, Side, working_sets};
use coach_core::goals::Goal;
use coach_core::plan::DayType;
use coach_core::schedule::ScheduleDay;
use coach_core::sync::EntityType;
use coach_core::training::{
    self, GeneratedWorkout, PlannedExercise, Prescription, SessionContext, Today, Unavailable, aim,
    history::{Easier, History, PastSession, Version},
    pace::{Timed, Took},
    signals::{ActiveDay, LegCardio, ShortSleep, Signals},
};
use drizzle::core::{
    asc,
    expr::{coalesce, eq, gte, is_null, lt},
};
use jiff::{SignedDuration, Timestamp, ToSpan, civil::Date};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use super::running::{self, Live, Open};
use super::sets::{LoggedSet, PlannedSets, Problem, exposures, work_sets, working};
use super::{
    PlanState, answers, field, message, parse_body, parse_sql_time, read_plan, reply, sql_time,
    unavailable,
};
use crate::clock;
use crate::exercises::Row;
use crate::health;
use crate::storage::{
    CoachDb, DbResult, InsertWorkoutSession, Schema, SelectPersonalGoal, SelectTrainingSet,
    SelectWorkoutSession, Tx, UpdateTrainingSet, UpdateWorkoutSession, now, nullable, set_nullable,
    time_text, vanished,
};
use crate::sync::touch;

/// Sets for an exercise added by hand.
const ADDED_SETS: std::ops::RangeInclusive<u8> = 1..=10;
const SUPERSET: std::ops::RangeInclusive<usize> = 2..=4;

// ---- Views ----

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LoggedExercise {
    exercise_id: String,
    name: String,
    /// Warm-ups too.
    sets: Vec<LoggedSet>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SessionView {
    id: String,
    version: u32,
    /// By the clock of the place it was started in, like every time of it.
    started_at: String,
    finished_at: Option<String>,
    /// When it was logged, for one logged on a later day: its times then only say which day.
    #[serde(skip_serializing_if = "Option::is_none")]
    logged_at: Option<String>,
    /// Of the time since it started, or until it finished, what was no training.
    paused_sec: i64,
    /// How it stands, while it goes on.
    #[serde(skip_serializing_if = "Option::is_none")]
    live: Option<Live>,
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

pub(super) fn planned(row: &SelectWorkoutSession) -> Vec<PlannedExercise> {
    serde_json::from_value(row.workout["exercises"].clone()).unwrap_or_default()
}

/// How a finished workout was planned, as far as it says. One from before sessions took turns
/// was the first of its kind.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlannedAs {
    day_type: DayType,
    #[serde(default)]
    variant: u8,
    #[serde(default)]
    easier: Option<Easier>,
}

/// What was done of a workout, and what the owner went past to do something after it.
fn done_and_passed_over(
    row: &SelectWorkoutSession,
    done: &HashSet<&str>,
) -> (Vec<String>, Vec<String>) {
    let ids: Vec<String> = planned(row)
        .into_iter()
        .map(|one| one.exercise_id)
        .collect();
    let is_done = |id: &String| done.contains(id.as_str());
    let end = ids.iter().rposition(is_done).unwrap_or(0);
    let passed = ids[..end].iter().filter(|id| !is_done(id));
    let passed = passed.cloned().collect();
    (ids.into_iter().filter(is_done).collect(), passed)
}

/// How long a finished workout took. One logged on a later day has no times that say so.
fn took(row: &SelectWorkoutSession, sets: &[SelectTrainingSet]) -> Option<Took> {
    if row.logged_at.is_some() {
        return None;
    }
    let mut timed: Vec<Timed> = Vec::new();
    for set in sets {
        // The second side belongs to the set of the first.
        let other_side = timed
            .last()
            .filter(|_| super::sets::side(set) == Some(Side::Right));
        if other_side.is_some_and(|last| last.exercise_id == set.exercise_id) {
            timed.pop();
        }
        timed.push(Timed {
            exercise_id: set.exercise_id.clone(),
            at: super::sets::performed(set)?,
            amount: set.reps.or(set.duration_sec).unwrap_or(0),
        });
    }
    let warm_up = training::live::warm_up_sec(
        serde_json::from_value(row.workout["minutes"].clone()).ok()?,
        row.workout["includeWarmup"] == true,
    );
    Took::of(&planned(row), row.started_at.parse().ok()?, warm_up, &timed)
}

/// The workout the plan has for now.
pub(super) fn plan_today(
    tx: &Tx<'_>,
    s: Schema,
    state: &PlanState,
    asked: Asked<'_>,
) -> DbResult<Result<GeneratedWorkout, Unavailable>> {
    let plan = read_plan(tx, s)?;
    let history = training_history(tx, s, state)?;
    let today = Today {
        location: asked.location,
        minutes: asked.minutes,
        focus: asked.focus,
        lose_fat: read_goal(tx, s)?.lose_fat == Some(true),
        signals: signals(tx, s)?,
    };
    Ok(training::generate(
        &plan.plan,
        &state.library,
        &history,
        &today,
    ))
}

/// What the owner wants to weigh and eat, beside the plan's own goal.
pub(super) fn read_goal(tx: &Tx<'_>, s: Schema) -> DbResult<Goal> {
    let row: Option<SelectPersonalGoal> = tx
        .select(())
        .from(s.personal_goal)
        .r#where(eq(s.personal_goal.id, 1))
        .get()?;
    Ok(row.map(|row| row.payload).unwrap_or_default())
}

/// What the owner chose for this once.
#[derive(Clone, Copy)]
pub(super) struct Asked<'a> {
    pub location: Option<&'a str>,
    pub minutes: Option<u16>,
    pub focus: Option<DayType>,
}

/// What Apple Health says about the last days, as far as it does.
fn signals(tx: &Tx<'_>, s: Schema) -> DbResult<Signals> {
    /// Longer runs of short nights read the same.
    const NIGHTS: usize = 8;
    let today = clock::today();
    let facts = health::facts::load(tx, s, NIGHTS)?;
    let yesterday = today.saturating_sub(1.day());
    let activities = match yesterday.to_zoned_datetime(clock::zone()) {
        Ok(start) => health::workouts::activities(tx, s, start.timestamp())?,
        // Off jiff's calendar.
        Err(_) => Vec::new(),
    };
    let mut trained = HashSet::new();
    for day in [yesterday, today] {
        if let Ok(day) = ScheduleDay::new(day, clock::zone())
            && !started_on(tx, s, &day)?.is_empty()
        {
            trained.insert(day.date);
        }
    }
    Ok(Signals {
        short_sleep: ShortSleep::find(&facts),
        leg_cardio: LegCardio::find(&activities, today),
        active_day: ActiveDay::find(&facts, |day| trained.contains(&day)),
    })
}

/// Everything trained so far, as the rules read it.
pub(super) fn training_history(tx: &Tx<'_>, s: Schema, state: &PlanState) -> DbResult<History> {
    history_before(tx, s, state, None)
}

/// What was logged, without one workout: what that one was planned from.
pub(super) fn history_before(
    tx: &Tx<'_>,
    s: Schema,
    state: &PlanState,
    without: Option<&str>,
) -> DbResult<History> {
    let sessions = s.workout_session;
    let rows: Vec<SelectWorkoutSession> = tx
        .select(())
        .from(sessions)
        .r#where(is_null(sessions.deleted_at))
        .order_by(asc(sessions.started_at))
        .all()?;
    let mut sets = work_sets(tx, s)?;
    if without.is_some() {
        sets.retain(|set| set.workout_session_id.as_deref() != without);
    }
    let mut done: HashMap<&str, HashSet<&str>> = HashMap::new();
    let mut of_session: HashMap<&str, Vec<SelectTrainingSet>> = HashMap::new();
    for set in &sets {
        if let Some(session) = set.workout_session_id.as_deref() {
            done.entry(session).or_default().insert(&set.exercise_id);
            of_session.entry(session).or_default().push(set.clone());
        }
    }
    let mut versions: HashMap<(String, String), Version> = HashMap::new();
    let mut easier = HashSet::new();
    let mut past = Vec::new();
    for row in &rows {
        for one in planned(row) {
            versions.insert((row.id.clone(), one.exercise_id), one.version);
        }
        let Ok(as_planned) = serde_json::from_value::<PlannedAs>(row.workout.clone()) else {
            continue;
        };
        if as_planned.easier.is_some() {
            easier.insert(row.id.clone());
        }
        if let Some(done) = done.get(row.id.as_str())
            && let Ok(at) = row.started_at.parse()
        {
            let (all, passed_over) = done_and_passed_over(row, done);
            past.push(PastSession {
                at,
                day_type: as_planned.day_type,
                variant: as_planned.variant,
                easier: as_planned.easier,
                exercises: all,
                passed_over,
                context: Some(row.context.clone()),
                took: of_session
                    .get(row.id.as_str())
                    .filter(|_| row.finished_at.is_some())
                    .and_then(|sets| took(row, sets)),
            });
        }
    }
    let places: HashMap<&str, &String> = rows
        .iter()
        .filter_map(|row| Some((row.id.as_str(), row.context.place.as_ref()?)))
        .collect();
    let log = exposures(sets, |session, exercise| {
        let key = (session.to_owned(), exercise.to_owned());
        PlannedSets {
            version: versions.get(&key).copied().unwrap_or_default(),
            easier: easier.contains(session),
            place: places.get(session).map(|place| (*place).clone()),
        }
    });
    Ok(History::new(
        &state.library,
        clock::now(),
        log,
        past,
        answers::decisions(tx, s)?,
    ))
}

/// A workout's sets in the order they were done.
pub(super) fn session_sets(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Vec<SelectTrainingSet>> {
    let sets = s.training_set;
    tx.select(())
        .from(sets)
        .r#where((eq(sets.workout_session_id, id), is_null(sets.deleted_at)))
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
                sets: rows.into_iter().map(LoggedSet::from).collect(),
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
    let open = Open::load(tx, s, row)?;
    let live = open.live(tx, s)?;
    let Open {
        row,
        exercises,
        sets,
        pauses,
    } = open;
    let zone = row.context.zone.as_deref();
    let paused_sec = running::paused_sec(&row, &pauses);
    let logged = group_sets(state, &exercises, sets);
    // A workout from an older version says what it didn't know then, too.
    let mut workout = row.workout;
    workout["exercises"] = serde_json::to_value(&exercises)?;
    let ids = exercises.iter().map(|one| one.exercise_id.as_str());
    workout["canLower"] = json!(
        ids.filter(|id| training::movement(id).is_some())
            .collect::<Vec<_>>()
    );
    let weighted = exercises.iter().map(|one| one.exercise_id.as_str());
    workout["weighted"] = json!(
        weighted
            .filter(|id| state.exercise(id).is_some_and(training::takes_weight))
            .collect::<Vec<_>>()
    );
    if workout["changes"].is_null() {
        workout["changes"] = json!([]);
    }
    workout["watchTip"] = json!(workout["watchTip"] == true);
    Ok(SessionView {
        summary: row.finished_at.as_ref().map(|_| summarize(&logged)),
        logged,
        id: row.id,
        version: row.version,
        started_at: clock::placed(&row.started_at, zone),
        finished_at: row.finished_at.map(|at| clock::placed(&at, zone)),
        logged_at: row.logged_at,
        paused_sec,
        live,
        workout,
    })
}

/// What was done in the working sets.
fn summarize(logged: &[LoggedExercise]) -> Summary {
    let mut exercises = Vec::new();
    let mut total_tenths: Option<u64> = None;
    for exercise in logged {
        let work: Vec<&LoggedSet> = exercise
            .sets
            .iter()
            .filter(|set| set.kind == SetKind::Work)
            .collect();
        if work.is_empty() {
            continue;
        }
        let tenths = work
            .iter()
            .filter(|set| set.load_mode.is_none())
            .filter_map(|set| Some((set.load_lb? * 10.0).round() as u64 * u64::from(set.reps?)))
            .reduce(|sum, tenths| sum + tenths);
        if let Some(tenths) = tenths {
            total_tenths = Some(total_tenths.unwrap_or(0) + tenths);
        }
        exercises.push(ExerciseSummary {
            exercise_id: exercise.exercise_id.clone(),
            name: exercise.name.clone(),
            sets: working_sets(work.iter().map(|set| (set.kind, set.side))),
            reps: work.iter().filter_map(|set| set.reps).map(u32::from).sum(),
            duration_sec: work
                .iter()
                .filter_map(|set| set.duration_sec)
                .map(u32::from)
                .sum(),
            volume_lb: tenths.map(to_lb),
        });
    }
    Summary {
        sets: exercises.iter().map(|e| e.sets).sum(),
        reps: exercises.iter().map(|e| e.reps).sum(),
        duration_sec: exercises.iter().map(|e| e.duration_sec).sum(),
        volume_lb: total_tenths.map(to_lb),
        exercises,
    }
}

fn to_lb(tenths: u64) -> f64 {
    tenths as f64 / 10.0
}

/// A session, removed or not.
fn find_any(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<SelectWorkoutSession>> {
    tx.select(())
        .from(s.workout_session)
        .r#where(eq(s.workout_session.id, id))
        .get()
}

pub(super) fn find(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<SelectWorkoutSession>> {
    Ok(find_any(tx, s, id)?.filter(|row| row.deleted_at.is_none()))
}

/// Whether a workout was discarded or removed.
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

/// The workout in progress.
pub(crate) fn active(tx: &Tx<'_>, s: Schema) -> DbResult<Option<SelectWorkoutSession>> {
    tx.select(())
        .from(s.workout_session)
        .r#where((
            is_null(s.workout_session.finished_at),
            is_null(s.workout_session.deleted_at),
        ))
        .get()
}

/// When and where a set was done, as far as its workout says.
pub(super) struct Done {
    pub at: Option<Timestamp>,
    pub zone: Option<String>,
}

/// Why a set can't go in this workout, or when it was done if the workout is over.
pub(super) fn check_set(
    tx: &Tx<'_>,
    s: Schema,
    state: &PlanState,
    id: &str,
    set: &LibrarySet,
) -> DbResult<Result<Done, Problem>> {
    let Some(row) = find(tx, s, id)? else {
        return Ok(Err(Problem::new(
            "workoutSessionId",
            "That workout isn't there any more.",
        )));
    };
    let planned = planned(&row)
        .into_iter()
        .find(|exercise| exercise.exercise_id == set.exercise_id);
    let holds = match planned {
        Some(exercise) => matches!(exercise.prescription, Prescription::Seconds { .. }),
        // Swapped out or removed after a set of it was logged.
        None => match session_sets(tx, s, id)?
            .iter()
            .find(|logged| logged.exercise_id == set.exercise_id)
        {
            Some(logged) => logged.duration_sec.is_some(),
            None => {
                return Ok(Err(Problem::new(
                    "exerciseId",
                    "That exercise isn't in this workout.",
                )));
            }
        },
    };
    let weighted = state
        .exercise(&set.exercise_id)
        .is_some_and(training::takes_weight);
    if weighted && set.result.load.is_none() {
        return Ok(Err(Problem::new(
            "load",
            "Enter the weight, or 0 for none.",
        )));
    }
    Ok(match (holds, set.result.effort) {
        (false, SetEffort::DurationSec(_)) => {
            Err(Problem::new("reps", "Enter reps for this exercise."))
        }
        (true, SetEffort::Reps(_)) => {
            Err(Problem::new("durationSec", "Enter seconds for this hold."))
        }
        _ => Ok(Done {
            at: match &row.logged_at {
                Some(_) => Some(&row.started_at),
                None => row.finished_at.as_ref(),
            }
            .and_then(|at| at.parse().ok()),
            zone: row.context.zone,
        }),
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
    /// The day it was done, for one that is logged on a later day.
    #[serde(default)]
    day: Option<Date>,
}

/// The cleaned request. A retry must match it exactly.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StartRequest {
    location: Option<String>,
    minutes: Option<u16>,
    focus: Option<DayType>,
    #[serde(skip_serializing_if = "Option::is_none")]
    day: Option<Date>,
}

enum Started {
    Created(Box<SessionView>),
    Existing(Box<SessionView>),
    Conflict,
    Busy(String),
    Empty,
    Unavailable(Unavailable),
}

/// Whether to say that the watch can record this workout too. One workout ever says it.
fn watch_tip(tx: &Tx<'_>, s: Schema) -> DbResult<bool> {
    if !health::workouts::watch_unused(tx, s)? {
        return Ok(false);
    }
    let rows: Vec<SelectWorkoutSession> = tx.select(()).from(s.workout_session).all()?;
    Ok(rows.iter().all(|row| row.workout["watchTip"] != true))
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
        day: body.day,
    };
    // Its time isn't known: noon stands for the day.
    let noon = match body.day {
        None => None,
        Some(day) if day < clock::today() => {
            match day.at(12, 0, 0, 0).to_zoned_datetime(clock::zone()) {
                Ok(noon) => Some(noon.timestamp()),
                Err(_) => return field("day", "Use a date like 2026-12-03."),
            }
        }
        Some(_) => return field("day", "That day isn't over yet."),
    };
    let Ok(request_body) = serde_json::to_string(&request) else {
        return message(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Couldn't read the request.",
        );
    };
    let request_id = body.request_id.to_string();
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
            let asked = Asked {
                location: request.location.as_deref(),
                minutes: request.minutes,
                focus: request.focus,
            };
            let generate = || plan_today(tx, s, &worker, asked);
            // A workout of an earlier day is the one the plan had then.
            let generated = match noon {
                Some(noon) => clock::as_at(noon, generate)?,
                None => generate()?,
            };
            let mut workout = match generated {
                Ok(workout) => workout,
                Err(reason) => return Ok(Started::Unavailable(reason)),
            };
            if let Some(current) = active(tx, s)? {
                return Ok(Started::Busy(current.id));
            }
            if workout.exercises.is_empty() {
                return Ok(Started::Empty);
            }
            workout.context.zone = Some(clock::zone_name());
            let id = Uuid::new_v4().to_string();
            let mut snapshot = serde_json::to_value(&workout)?;
            if noon.is_none() && watch_tip(tx, s)? {
                snapshot["watchTip"] = json!(true);
            }
            tx.insert(sessions)
                .values([InsertWorkoutSession::new(
                    &id,
                    &request_id,
                    &request_body,
                    &workout.title,
                    snapshot,
                    workout.context,
                )
                .with_started_at(noon.map_or_else(now, time_text))
                .with_logged_at(nullable(noon.map(|_| now())))])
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

// ---- What can be added ----

const CHOICES: usize = 30;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ChoicesQuery {
    #[serde(default)]
    q: String,
    instead: Option<String>,
    #[serde(default)]
    other_gear: bool,
}

pub(super) async fn choices(
    State(state): State<Arc<PlanState>>,
    Path(id): Path<String>,
    Query(query): Query<ChoicesQuery>,
) -> Response {
    let row = match state.db.read(move |tx, s| find(tx, s, &id)).await {
        Ok(Some(row)) => row,
        Ok(None) => return not_found(),
        Err(error) => return session_unavailable(error),
    };
    let text = Some(query.q.trim())
        .filter(|text| !text.is_empty())
        .map(str::to_owned);
    let swapped = query.instead.as_deref().and_then(|id| state.exercise(id));
    let search = ExerciseQuery {
        muscle: swapped
            .filter(|_| text.is_none())
            .and_then(|exercise| exercise.primary_areas.first().copied()),
        // For a lift another lift, not a stretch of the same muscle.
        category: swapped
            .filter(|_| text.is_none())
            .map(|exercise| exercise.category)
            .into_iter()
            .collect(),
        text,
        ..ExerciseQuery::default()
    };
    // Gear in use at the moment. A body needs none.
    let taken: BTreeSet<ExerciseEquipment> = swapped
        .filter(|_| query.other_gear)
        .map(|exercise| {
            let mut gear = exercise.equipment.clone();
            gear.remove(&ExerciseEquipment::BodyOnly);
            gear
        })
        .unwrap_or_default();
    let present: HashSet<String> = planned(&row)
        .into_iter()
        .map(|exercise| exercise.exercise_id)
        .collect();
    let (items, no_gear): (Vec<_>, Vec<_>) = exercises::search(&state.library, &search)
        .into_iter()
        .filter(|exercise| {
            !present.contains(&exercise.id) && taken.is_disjoint(&exercise.equipment)
        })
        .partition(|exercise| row.context.has_equipment(exercise));
    Json(json!({
        "items": items.into_iter().take(CHOICES).map(Row::from).collect::<Vec<_>>(),
        // Found, but this place can't do them.
        "noGear": no_gear.len(),
    }))
    .into_response()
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
    /// Done back to back, resting after the last.
    #[serde(rename_all = "camelCase")]
    Superset { exercise_ids: Vec<String> },
    #[serde(rename_all = "camelCase")]
    Separate { exercise_id: String },
    /// Only the lowering part of a pull-up or a push-up, or whole ones again.
    #[serde(rename_all = "camelCase")]
    Lowering { exercise_id: String, on: bool },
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
    ) -> Result<&Exercise, Response> {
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
        Ok(exercise)
    }

    /// The workout's exercises after `op`, or the field error. `logged` counts the working
    /// sets already done of an exercise.
    fn apply(
        &self,
        op: Op,
        context: &SessionContext,
        history: &History,
        mut exercises: Vec<PlannedExercise>,
        logged: impl Fn(&str) -> usize,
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
                let exercise = self.addable("to", &to, context, &exercises)?;
                // Only what is left of it moves over: the sets done stay with the exercise they
                // were done on.
                let done = u8::try_from(logged(&from)).unwrap_or(u8::MAX);
                let sets = exercises[at].sets.saturating_sub(done).max(1);
                let mut next = context.plan_from(exercise, sets, history);
                next.superset = exercises[at].superset;
                exercises[at] = next;
            }
            Op::Add { exercise_id, sets } => {
                let exercise = self.addable("exerciseId", &exercise_id, context, &exercises)?;
                let sets = sets.unwrap_or(training::USUAL_SETS);
                if !ADDED_SETS.contains(&sets) {
                    return Err(field("sets", "Choose 1 to 10 sets."));
                }
                exercises.push(context.plan_from(exercise, sets, history));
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
            Op::Superset { exercise_ids } => {
                let distinct: HashSet<&String> = exercise_ids.iter().collect();
                if !SUPERSET.contains(&exercise_ids.len()) || distinct.len() != exercise_ids.len() {
                    return Err(field("exerciseIds", "Choose 2 to 4 different exercises."));
                }
                for id in &exercise_ids {
                    position(&exercises, "exerciseIds", id)?;
                }
                let group = (1..=u8::MAX)
                    .find(|group| exercises.iter().all(|e| e.superset != Some(*group)))
                    .unwrap_or(u8::MAX);
                let first = position(&exercises, "exerciseIds", &exercise_ids[0])?;
                let before = exercises[..first]
                    .iter()
                    .filter(|e| !exercise_ids.contains(&e.exercise_id))
                    .count();
                let (mut paired, mut rest): (Vec<_>, Vec<_>) = exercises
                    .into_iter()
                    .partition(|e| exercise_ids.contains(&e.exercise_id));
                paired.sort_by_key(|e| exercise_ids.iter().position(|id| *id == e.exercise_id));
                for exercise in &mut paired {
                    exercise.superset = Some(group);
                }
                rest.splice(before..before, paired);
                exercises = rest;
            }
            Op::Separate { exercise_id } => {
                let at = position(&exercises, "exerciseId", &exercise_id)?;
                exercises[at].superset = None;
            }
            Op::Lowering { exercise_id, on } => {
                let at = position(&exercises, "exerciseId", &exercise_id)?;
                let one = &mut exercises[at];
                if training::movement(&exercise_id).is_none() {
                    return Err(field(
                        "exerciseId",
                        "Only pull-ups and push-ups can be done that way.",
                    ));
                }
                if on {
                    aim::only_lower(one);
                } else {
                    aim::whole_reps(one);
                }
            }
        }
        // One exercise alone is no superset, and neither are two that were moved apart.
        for at in 0..exercises.len() {
            let group = exercises[at].superset;
            let next_to = |other: Option<&PlannedExercise>| {
                other.is_some_and(|other| other.superset == group)
            };
            if group.is_some()
                && !next_to(at.checked_sub(1).and_then(|i| exercises.get(i)))
                && !next_to(exercises.get(at + 1))
            {
                exercises[at].superset = None;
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
            let sets = session_sets(tx, s, &id)?;
            let logged =
                |exercise: &str| working(sets.iter().filter(|set| set.exercise_id == exercise));
            let history = training_history(tx, s, &worker)?;
            let applied = worker.apply(edit.op, &row.context, &history, planned(&row), logged);
            let exercises = match applied {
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

// ---- Finish, reopen and remove ----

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
                let version = row.version + 1;
                let ended = Open::load(tx, s, row)?.finish(tx, s)?;
                tx.update(sessions)
                    .set(
                        UpdateWorkoutSession::default()
                            .with_finished_at(time_text(ended))
                            .with_rest_started_at(set_nullable(None::<&str>))
                            .with_version(version),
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

enum Changed {
    Done(Box<SessionView>),
    Missing,
    /// Another workout is in progress.
    Busy(String),
    Refused(Response),
}

/// Answers with the workout after `change`, which may not leave two in progress.
pub(super) async fn change(
    state: Arc<PlanState>,
    id: String,
    change: impl FnOnce(&Tx<'_>, Schema, SelectWorkoutSession) -> DbResult<Result<(), Response>>
    + Send
    + 'static,
    in_progress: fn(&SelectWorkoutSession) -> bool,
) -> Response {
    let worker = state.clone();
    let changed = state
        .db
        .write(move |tx, s| {
            let Some(row) = find_any(tx, s, &id)? else {
                return Ok(Changed::Missing);
            };
            if in_progress(&row)
                && let Some(other) = active(tx, s)?.filter(|other| other.id != id)
            {
                return Ok(Changed::Busy(other.id));
            }
            if let Err(refused) = change(tx, s, row)? {
                return Ok(Changed::Refused(refused));
            }
            Ok(match find(tx, s, &id)? {
                Some(row) => Changed::Done(Box::new(view(tx, s, &worker, row)?)),
                None => Changed::Missing,
            })
        })
        .await;
    match changed {
        Ok(Changed::Done(session)) => Json(session).into_response(),
        Ok(Changed::Missing) => not_found(),
        Ok(Changed::Refused(response)) => response,
        Ok(Changed::Busy(id)) => reply(
            StatusCode::CONFLICT,
            json!({
                "message": "Finish the workout in progress first.",
                "activeSessionId": id,
            }),
        ),
        Err(error) => session_unavailable(error),
    }
}

/// Finished too soon: back in progress.
pub(super) async fn reopen(
    State(state): State<Arc<PlanState>>,
    Path(id): Path<String>,
) -> Response {
    let reopen = |tx: &Tx<'_>, s: Schema, row: SelectWorkoutSession| {
        if row.finished_at.is_none() || row.deleted_at.is_some() {
            return Ok(Ok(()));
        }
        let open = Open::load(tx, s, row)?;
        open.reopen(tx, s)?;
        let sessions = s.workout_session;
        tx.update(sessions)
            .set(
                UpdateWorkoutSession::default()
                    .with_finished_at(set_nullable(None::<&str>))
                    .with_version(open.row.version + 1),
            )
            .r#where(eq(sessions.id, &open.row.id))
            .execute()?;
        touch(tx, s, EntityType::WorkoutSession, &open.row.id)?;
        Ok(Ok(()))
    };
    change(state, id, reopen, |_| true).await
}

/// Gives the sets that share a removal time another one.
fn mark_sets(
    tx: &Tx<'_>,
    s: Schema,
    session: &str,
    from: Option<&str>,
    to: Option<&str>,
) -> DbResult<()> {
    let sets = s.training_set;
    let rows: Vec<SelectTrainingSet> = tx
        .select(())
        .from(sets)
        .r#where(eq(sets.workout_session_id, session))
        .all()?;
    for row in rows
        .into_iter()
        .filter(|row| row.deleted_at.as_deref() == from)
    {
        tx.update(sets)
            .set(
                UpdateTrainingSet::default()
                    .with_deleted_at(set_nullable(to))
                    .with_version(row.version + 1)
                    .with_updated_at(now()),
            )
            .r#where(eq(sets.id, row.id))
            .execute()?;
        touch(tx, s, EntityType::TrainingSet, &row.request_id)?;
    }
    Ok(())
}

/// Removes a workout. Its sets go with it, and come back with it. One without sets left
/// nothing worth keeping.
pub(super) async fn discard(
    State(state): State<Arc<PlanState>>,
    Path(id): Path<String>,
) -> Response {
    let discarded = state
        .db
        .write(move |tx, s| {
            let Some(row) = find_any(tx, s, &id)? else {
                return Ok(false);
            };
            if row.deleted_at.is_some() {
                return Ok(true);
            }
            let sessions = s.workout_session;
            let sets = s.training_set;
            let any: Option<SelectTrainingSet> = tx
                .select(())
                .from(sets)
                .r#where(eq(sets.workout_session_id, &id))
                .limit(1)
                .get()?;
            if any.is_none() {
                tx.delete(s.workout_pause)
                    .r#where(eq(s.workout_pause.workout_session_id, &id))
                    .execute()?;
                tx.delete(sessions)
                    .r#where(eq(sessions.id, &id))
                    .execute()?;
            } else {
                let at = now();
                mark_sets(tx, s, &id, None, Some(&at))?;
                tx.update(sessions)
                    .set(
                        UpdateWorkoutSession::default()
                            .with_deleted_at(at)
                            .with_version(row.version + 1),
                    )
                    .r#where(eq(sessions.id, &id))
                    .execute()?;
            }
            touch(tx, s, EntityType::WorkoutSession, &id)?;
            Ok(true)
        })
        .await;
    match discarded {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => not_found(),
        Err(error) => session_unavailable(error),
    }
}

pub(super) async fn restore(
    State(state): State<Arc<PlanState>>,
    Path(id): Path<String>,
) -> Response {
    let restore = |tx: &Tx<'_>, s: Schema, row: SelectWorkoutSession| {
        let Some(at) = row.deleted_at.as_deref() else {
            return Ok(Ok(()));
        };
        mark_sets(tx, s, &row.id, Some(at), None)?;
        let sessions = s.workout_session;
        tx.update(sessions)
            .set(
                UpdateWorkoutSession::default()
                    .with_deleted_at(set_nullable(None::<&str>))
                    .with_version(row.version + 1),
            )
            .r#where(eq(sessions.id, &row.id))
            .execute()?;
        touch(tx, s, EntityType::WorkoutSession, &row.id)?;
        Ok(Ok(()))
    };
    change(state, id, restore, |row| row.finished_at.is_none()).await
}

// ---- Day summary ----

pub fn summary_routes(db: CoachDb) -> Router {
    Router::new().route("/", get(day_summary)).with_state(db)
}

#[derive(Deserialize)]
struct SummaryQuery {
    date: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct FinishedSession {
    id: String,
    title: String,
    /// The workout belongs to this day, also when it ends after midnight.
    started_at: String,
    finished_at: String,
    /// When it was logged, for one logged on a later day: its times then only say which day.
    #[serde(skip_serializing_if = "Option::is_none")]
    logged_at: Option<String>,
    /// Of the time in between, what was no training.
    paused_sec: i64,
    /// The workout planned for the evening before, done after midnight. This day's is still open.
    of_evening_before: bool,
    /// Working sets.
    sets: usize,
}

/// The workout of a day that isn't finished yet, with its sets so far.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct OpenSession {
    id: String,
    title: String,
    started_at: String,
    /// `None`: it is being done, not logged on a later day.
    logged_at: Option<String>,
    of_evening_before: bool,
    /// Working sets.
    sets: usize,
}

/// The workout in progress, for every screen that isn't its own.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Active {
    id: String,
    title: String,
    started_at: String,
    paused_sec: i64,
    /// Working sets so far.
    sets: usize,
    /// Missing for one logged on a later day.
    live: Option<Live>,
}

fn running_now(tx: &Tx<'_>, s: Schema) -> DbResult<Option<Active>> {
    let Some(row) = active(tx, s)? else {
        return Ok(None);
    };
    let open = Open::load(tx, s, row)?;
    let zone = open.row.context.zone.as_deref();
    let live = open.live(tx, s)?;
    Ok(Some(Active {
        started_at: clock::placed(&open.row.started_at, zone),
        paused_sec: running::paused_sec(&open.row, &open.pauses),
        sets: working(&open.sets),
        live,
        id: open.row.id,
        title: open.row.title,
    }))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DaySummary {
    date: Date,
    /// Working sets.
    sets_logged: usize,
    /// Distinct exercises with a set that day.
    exercises: usize,
    /// The one in progress now, also when it began on another day.
    active: Option<Active>,
    /// This day's own that isn't finished yet.
    open_session: Option<OpenSession>,
    finished_sessions: Vec<FinishedSession>,
}

/// The same day of the calendar starts at most this far apart around the world.
const APART: SignedDuration = SignedDuration::from_hours(26);

/// The workouts of a day, unfinished ones first. A workout belongs to the day it started where
/// it started, so it doesn't move when the owner is in another time zone later.
pub(super) fn started_on(
    tx: &Tx<'_>,
    s: Schema,
    day: &ScheduleDay,
) -> DbResult<Vec<SelectWorkoutSession>> {
    let sessions = s.workout_session;
    let near: Vec<SelectWorkoutSession> = tx
        .select(())
        .from(sessions)
        .r#where((
            is_null(sessions.deleted_at),
            gte(
                sessions.started_at,
                time_text(day.start.checked_sub(APART).unwrap_or(day.start)),
            ),
            lt(
                sessions.started_at,
                time_text(day.end.checked_add(APART).unwrap_or(day.end)),
            ),
        ))
        .order_by((asc(sessions.finished_at), asc(sessions.id)))
        .all()?;
    Ok(near
        .into_iter()
        .filter(|row| {
            let at = row.started_at.parse::<Timestamp>();
            at.is_ok_and(|at| clock::day_of(at, row.context.zone.as_deref()) == day.date)
        })
        .collect())
}

/// A workout and all its sets belong to the day it started, also when it ends after midnight.
async fn day_summary(State(db): State<CoachDb>, Query(query): Query<SummaryQuery>) -> Response {
    let date = match query.date.as_deref() {
        None => clock::today(),
        Some(text) => match text.parse::<Date>() {
            Ok(date) => date,
            Err(_) => return field("date", "Use a date like 2026-12-03."),
        },
    };
    let Ok(day) = ScheduleDay::new(date, clock::zone()) else {
        return field("date", "Use a date like 2026-12-03.");
    };
    let summary = db
        .read(move |tx, s| {
            let sets = s.training_set;
            let performed = || coalesce(sets.performed_at, sets.recorded_at);
            let (start, end) = (sql_time(day.start - APART), sql_time(day.end + APART));
            let started = started_on(tx, s, &day)?;
            let before = super::planned::of_the_evening_before(tx, s, date)?;
            let mut logged: Vec<SelectTrainingSet> = tx
                .select(())
                .from(sets)
                .r#where((
                    is_null(sets.deleted_at),
                    is_null(sets.workout_session_id),
                    gte(performed(), start),
                    lt(performed(), end),
                ))
                .all()?;
            logged.retain(|set| {
                let at = parse_sql_time(set.performed_at.as_deref().unwrap_or(&set.recorded_at));
                at.is_some_and(|at| clock::day_of(at, set.zone.as_deref()) == day.date)
            });
            let mut finished_sessions = Vec::new();
            let mut open_session = None;
            for row in started {
                let of_workout = session_sets(tx, s, &row.id)?;
                let sets = working(&of_workout);
                logged.extend(of_workout);
                let zone = row.context.zone.as_deref();
                if row.finished_at.is_none() {
                    open_session = Some(OpenSession {
                        sets,
                        started_at: clock::placed(&row.started_at, zone),
                        logged_at: row.logged_at,
                        of_evening_before: before.contains(&row.id),
                        id: row.id,
                        title: row.title,
                    });
                    continue;
                }
                let paused_sec = running::paused_sec(&row, &running::pauses(tx, s, &row.id)?);
                finished_sessions.push(FinishedSession {
                    sets,
                    started_at: clock::placed(&row.started_at, zone),
                    finished_at: clock::placed(&row.finished_at.unwrap_or_default(), zone),
                    logged_at: row.logged_at,
                    paused_sec,
                    of_evening_before: before.contains(&row.id),
                    id: row.id,
                    title: row.title,
                });
            }
            let exercises: HashSet<&str> =
                logged.iter().map(|set| set.exercise_id.as_str()).collect();
            Ok(DaySummary {
                date,
                sets_logged: working(&logged),
                exercises: exercises.len(),
                active: running_now(tx, s)?,
                open_session,
                finished_sessions,
            })
        })
        .await;
    match summary {
        Ok(summary) => Json(summary).into_response(),
        Err(error) => session_unavailable(error),
    }
}
