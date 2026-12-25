//! Logged sets under `/v1/fitness/plan/sets`, known by the `requestId` they were logged with.
//!
//! - `POST / {requestId, exerciseId, performedAt?, workoutSessionId?, loggedBefore?, …}` → 204.
//!   What was done is `reps` or `durationSec`, then optionally `loadLb` or `loadKg`,
//!   `loadMode`, `kind`, `side` and `rpe`. Repeating it never logs twice. With `loggedBefore`,
//!   409 `loggedElsewhere` when the workout holds another number of sets of the exercise than
//!   the page showed: two tabs would otherwise log the same one twice.
//! - `GET /?exerciseId=` → its recent sets, newest first.
//! - `PUT /{id} {version, …}` corrects one: all of what was done, as it should be. 409 when
//!   `version` is stale.
//! - `DELETE /{id}` and `POST /{id}/restore`.
//!
//! A set added to a finished workout was done during it, so it takes the workout's end as its
//! time. Removed sets are kept, and count nowhere.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use axum::{
    Json,
    body::Bytes,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use coach_core::fitness::{
    LibrarySet, LoadMode, SetEffort, SetKind, SetResult, Side, parse_set_load, parse_set_rpe,
    working_sets,
};
use coach_core::sync::EntityType;
use coach_core::training::history;
use coach_core::training::progress::{DoneSet, Exposure};
use drizzle::core::{
    asc, desc,
    expr::{coalesce, eq, is_null},
};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::json;
use uuid::Uuid;

use super::{
    PlanState, field, iso_time, message, parse_body, parse_sql_time, reply, sessions, sql_time,
    unavailable,
};
use crate::clock;
use crate::storage::{
    DbResult, InsertTrainingSet, Schema, SelectTrainingSet, Tx, UpdateTrainingSet, now, nullable,
    set_nullable, vanished,
};
use crate::sync::touch;

const HISTORY_LIMIT: usize = 30;

/// Reps and loads may be sent as JSON numbers or as the strings a form posts.
fn text_or_number<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    Ok(match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::String(text) => text,
        serde_json::Value::Number(number) => number.to_string(),
        serde_json::Value::Null => String::new(),
        _ => return Err(serde::de::Error::custom("expected a number or a string")),
    })
}

/// What was done, as it was typed.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ResultBody {
    #[serde(default, deserialize_with = "text_or_number")]
    reps: String,
    #[serde(default, deserialize_with = "text_or_number")]
    duration_sec: String,
    #[serde(default, deserialize_with = "text_or_number")]
    load_lb: String,
    #[serde(default, deserialize_with = "text_or_number")]
    load_kg: String,
    #[serde(default, deserialize_with = "text_or_number")]
    rpe: String,
    #[serde(default)]
    kind: SetKind,
    #[serde(default)]
    side: Option<Side>,
    #[serde(default)]
    load_mode: Option<LoadMode>,
}

impl ResultBody {
    fn parse(&self) -> Result<SetResult, Response> {
        let load = parse_set_load(&self.load_lb, &self.load_kg)
            .map_err(|(name, text)| field(name, text))?;
        Ok(SetResult {
            kind: self.kind,
            side: self.side,
            effort: SetEffort::parse(&self.reps, &self.duration_sec)
                .map_err(|(name, text)| field(name, text))?,
            load,
            // No load is neither added nor taken off.
            load_mode: self
                .load_mode
                .filter(|_| load.is_some_and(|load| load.tenths_lb > 0)),
            rpe_tenths: parse_set_rpe(&self.rpe).map_err(|text| field("rpe", text))?,
        })
    }
}

/// Splits a body into its own fields and what was done, so each refuses what it doesn't know.
fn split_body<T: DeserializeOwned>(body: &[u8], own: &[&str]) -> Result<(T, ResultBody), Response> {
    let mut rest: serde_json::Map<String, serde_json::Value> = parse_body(body)?;
    let head: serde_json::Map<_, _> = own
        .iter()
        .filter_map(|&key| rest.remove_entry(key))
        .collect();
    let problem = |error: serde_json::Error| field("", &error.to_string());
    Ok((
        serde_json::from_value(head.into()).map_err(problem)?,
        serde_json::from_value(rest.into()).map_err(problem)?,
    ))
}

// ---- Log ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewSet {
    request_id: Uuid,
    #[serde(default)]
    exercise_id: String,
    #[serde(default)]
    performed_at: Option<Timestamp>,
    #[serde(default)]
    workout_session_id: Option<Uuid>,
    /// How many sets of the exercise the page showed in the workout.
    #[serde(default)]
    logged_before: Option<usize>,
}

const NEW_SET: &[&str] = &[
    "requestId",
    "exerciseId",
    "performedAt",
    "workoutSessionId",
    "loggedBefore",
];

pub(super) async fn record(State(state): State<Arc<PlanState>>, body: Bytes) -> Response {
    let (new, result) = match split_body::<NewSet>(&body, NEW_SET) {
        Ok(parts) => parts,
        Err(response) => return response,
    };
    let Some(exercise) = state.exercise(&new.exercise_id) else {
        return field("exerciseId", "Unknown exercise.");
    };
    let result = match result.parse() {
        Ok(result) => result,
        Err(response) => return response,
    };
    if new
        .performed_at
        .is_some_and(|at| at > clock::now() + SignedDuration::from_mins(5))
    {
        return field("performedAt", "That time hasn't happened yet.");
    }
    let set = LibrarySet {
        request_id: new.request_id,
        exercise_id: exercise.id.clone(),
        result,
        performed_at: new.performed_at,
        workout_session_id: new.workout_session_id,
    };
    let recorded = state
        .db
        .write(move |tx, s| record_set(tx, s, &set, new.logged_before))
        .await;
    match recorded {
        Ok(Recorded::Saved) => StatusCode::NO_CONTENT.into_response(),
        Ok(Recorded::Conflict) => message(
            StatusCode::CONFLICT,
            "This request id was already used for a different set.",
        ),
        Ok(Recorded::Elsewhere(sets)) => reply(
            StatusCode::CONFLICT,
            json!({
                "message": "This exercise's sets changed since this page showed them. Check them, then log again if this is another one.",
                "code": "loggedElsewhere",
                "sets": sets,
            }),
        ),
        Ok(Recorded::Refused(response)) => response,
        Err(error) => unavailable(error),
    }
}

enum Recorded {
    Saved,
    /// The id was already used for a different set.
    Conflict,
    /// The workout's sets of the exercise aren't the ones the page showed.
    Elsewhere(Vec<LoggedSet>),
    Refused(Response),
}

/// Whether a stored set holds this result.
fn holds(row: &SelectTrainingSet, result: &SetResult) -> bool {
    let (reps, duration_sec) = result.effort.columns();
    (row.reps, row.duration_sec) == (reps, duration_sec)
        && row.load_tenths_lb == result.load.map(|load| load.tenths_lb)
        && row.load_kg_hundredths == result.load.and_then(|load| load.kg_hundredths)
        && row.load_mode.as_deref() == result.load_mode.map(LoadMode::as_str)
        && row.kind == result.kind.as_str()
        && row.side.as_deref() == result.side.map(Side::as_str)
        && row.rpe_tenths == result.rpe_tenths
}

/// Logs a set once per request id; the stored row is the receipt. One corrected or removed
/// since still answers a late repeat of the first request, which then changes nothing.
fn record_set(
    tx: &Tx<'_>,
    s: Schema,
    set: &LibrarySet,
    logged_before: Option<usize>,
) -> DbResult<Recorded> {
    let sets = s.training_set;
    let request_id = set.request_id.to_string();
    let session = set.workout_session_id.map(|id| id.to_string());
    if let Some(receipt) = find(tx, s, &request_id)? {
        let changed = receipt.version > 1;
        let performed_at = set.performed_at.map(sql_time);
        let same = receipt.exercise_id == set.exercise_id
            && receipt.workout_session_id == session
            && (changed
                || (holds(&receipt, &set.result)
                    && (performed_at.is_none() || receipt.performed_at == performed_at)));
        return Ok(if same {
            Recorded::Saved
        } else {
            Recorded::Conflict
        });
    }
    let mut performed_at = set.performed_at;
    let mut zone = None;
    if let Some(id) = &session {
        let done = match sessions::check_set(tx, s, id, set)? {
            Ok(done) => done,
            Err(response) => return Ok(Recorded::Refused(response)),
        };
        performed_at = performed_at.or(done.at);
        zone = done.zone;
        if let Some(expected) = logged_before {
            let logged: Vec<SelectTrainingSet> = sessions::session_sets(tx, s, id)?
                .into_iter()
                .filter(|row| row.exercise_id == set.exercise_id)
                .collect();
            if logged.len() != expected {
                return Ok(Recorded::Elsewhere(
                    logged.into_iter().map(LoggedSet::from).collect(),
                ));
            }
        }
    }
    let result = &set.result;
    let (reps, duration_sec) = result.effort.columns();
    tx.insert(sets)
        .values([InsertTrainingSet::new(&request_id, &set.exercise_id)
            .with_kind(result.kind.as_str())
            .with_side(nullable(result.side.map(Side::as_str)))
            .with_reps(nullable(reps))
            .with_duration_sec(nullable(duration_sec))
            .with_load_tenths_lb(nullable(result.load.map(|load| load.tenths_lb)))
            .with_load_kg_hundredths(nullable(result.load.and_then(|load| load.kg_hundredths)))
            .with_load_mode(nullable(result.load_mode.map(LoadMode::as_str)))
            .with_rpe_tenths(nullable(result.rpe_tenths))
            .with_performed_at(nullable(performed_at.map(sql_time)))
            .with_recorded_at(sql_time(clock::now()))
            .with_zone(zone.unwrap_or_else(clock::zone_name))
            .with_workout_session_id(nullable(session.as_deref()))])
        .execute()?;
    changed(tx, s, &request_id, session.as_deref())?;
    Ok(Recorded::Saved)
}

/// A workout's record holds its sets, so both changed.
fn changed(tx: &Tx<'_>, s: Schema, id: &str, session: Option<&str>) -> DbResult<()> {
    touch(tx, s, EntityType::TrainingSet, id)?;
    match session {
        Some(session) => touch(tx, s, EntityType::WorkoutSession, session),
        None => Ok(()),
    }
}

/// A set by its request id, removed or not.
fn find(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<SelectTrainingSet>> {
    tx.select(())
        .from(s.training_set)
        .r#where(eq(s.training_set.request_id, id))
        .get()
}

// ---- Correct, remove and restore ----

#[derive(Deserialize)]
struct Version {
    version: u32,
}

enum Corrected {
    Saved(LoggedSet),
    Stale(LoggedSet),
    Missing,
    /// Reps for a hold, or seconds for a set of reps.
    OtherEffort(&'static str),
}

fn not_found() -> Response {
    message(StatusCode::NOT_FOUND, "Unknown set.")
}

pub(super) async fn correct(
    State(state): State<Arc<PlanState>>,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let (Version { version }, result) = match split_body::<Version>(&body, &["version"]) {
        Ok(parts) => parts,
        Err(response) => return response,
    };
    let result = match result.parse() {
        Ok(result) => result,
        Err(response) => return response,
    };
    let corrected = state
        .db
        .write(move |tx, s| {
            let Some(row) = find(tx, s, &id)?.filter(|row| row.deleted_at.is_none()) else {
                return Ok(Corrected::Missing);
            };
            // A repeat of a correction that landed.
            if holds(&row, &result) {
                return Ok(Corrected::Saved(row.into()));
            }
            if row.version != version {
                return Ok(Corrected::Stale(row.into()));
            }
            let (reps, duration_sec) = result.effort.columns();
            if reps.is_some() != row.reps.is_some() {
                return Ok(Corrected::OtherEffort(if row.reps.is_some() {
                    "reps"
                } else {
                    "durationSec"
                }));
            }
            let sets = s.training_set;
            tx.update(sets)
                .set(
                    UpdateTrainingSet::default()
                        .with_kind(result.kind.as_str())
                        .with_side(set_nullable(result.side.map(Side::as_str)))
                        .with_reps(set_nullable(reps))
                        .with_duration_sec(set_nullable(duration_sec))
                        .with_load_tenths_lb(set_nullable(result.load.map(|load| load.tenths_lb)))
                        .with_load_kg_hundredths(set_nullable(
                            result.load.and_then(|load| load.kg_hundredths),
                        ))
                        .with_load_mode(set_nullable(result.load_mode.map(LoadMode::as_str)))
                        .with_rpe_tenths(set_nullable(result.rpe_tenths))
                        .with_version(row.version + 1)
                        .with_updated_at(now()),
                )
                .r#where(eq(sets.request_id, &id))
                .execute()?;
            changed(tx, s, &id, row.workout_session_id.as_deref())?;
            let row = find(tx, s, &id)?.ok_or_else(|| vanished("the corrected set"))?;
            Ok(Corrected::Saved(row.into()))
        })
        .await;
    match corrected {
        Ok(Corrected::Saved(set)) => Json(set).into_response(),
        Ok(Corrected::Stale(set)) => reply(
            StatusCode::CONFLICT,
            json!({
                "message": "This set changed somewhere else. Check it and try again.",
                "current": set,
            }),
        ),
        Ok(Corrected::Missing) => not_found(),
        Ok(Corrected::OtherEffort("reps")) => field("reps", "Enter reps for this set."),
        Ok(Corrected::OtherEffort(name)) => field(name, "Enter seconds for this hold."),
        Err(error) => unavailable(error),
    }
}

enum Moved {
    Done,
    Missing,
    /// Its workout is removed too.
    NoWorkout,
}

async fn set_removed(state: Arc<PlanState>, id: String, removed: bool) -> Response {
    let moved = state
        .db
        .write(move |tx, s| {
            let Some(row) = find(tx, s, &id)? else {
                return Ok(Moved::Missing);
            };
            if row.deleted_at.is_some() == removed {
                return Ok(Moved::Done);
            }
            if let Some(session) = &row.workout_session_id
                && !removed
                && sessions::session_missing(tx, s, session)?
            {
                return Ok(Moved::NoWorkout);
            }
            let sets = s.training_set;
            tx.update(sets)
                .set(
                    UpdateTrainingSet::default()
                        .with_deleted_at(set_nullable(removed.then(now)))
                        .with_version(row.version + 1)
                        .with_updated_at(now()),
                )
                .r#where(eq(sets.request_id, &id))
                .execute()?;
            changed(tx, s, &id, row.workout_session_id.as_deref())?;
            Ok(Moved::Done)
        })
        .await;
    match moved {
        Ok(Moved::Done) => StatusCode::NO_CONTENT.into_response(),
        Ok(Moved::Missing) => not_found(),
        Ok(Moved::NoWorkout) => message(
            StatusCode::CONFLICT,
            "Its workout was removed. Restore the workout first.",
        ),
        Err(error) => unavailable(error),
    }
}

pub(super) async fn remove(
    State(state): State<Arc<PlanState>>,
    Path(id): Path<String>,
) -> Response {
    set_removed(state, id, true).await
}

pub(super) async fn restore(
    State(state): State<Arc<PlanState>>,
    Path(id): Path<String>,
) -> Response {
    set_removed(state, id, false).await
}

// ---- Read ----

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LoggedSet {
    /// Its request id, to correct or remove it.
    pub id: String,
    pub version: u32,
    pub kind: SetKind,
    pub side: Option<Side>,
    pub reps: Option<u16>,
    pub duration_sec: Option<u16>,
    pub load_lb: Option<f64>,
    /// As it was typed, when it was typed in kilograms.
    pub load_kg: Option<f64>,
    pub load_mode: Option<LoadMode>,
    /// The owner's own entry; `null` when they gave none.
    pub rpe: Option<f64>,
    pub performed_at: String,
    pub workout_session_id: Option<String>,
}

impl From<SelectTrainingSet> for LoggedSet {
    fn from(row: SelectTrainingSet) -> Self {
        Self {
            kind: kind(&row),
            side: side(&row),
            load_mode: match row.load_mode.as_deref() {
                Some("added") => Some(LoadMode::Added),
                Some("assisted") => Some(LoadMode::Assisted),
                _ => None,
            },
            reps: row.reps,
            duration_sec: row.duration_sec,
            load_lb: row.load_tenths_lb.map(|load| f64::from(load) / 10.0),
            load_kg: row.load_kg_hundredths.map(|load| f64::from(load) / 100.0),
            rpe: row.rpe_tenths.map(|rpe| f64::from(rpe) / 10.0),
            performed_at: clock::placed(
                &iso_time(row.performed_at.as_deref().unwrap_or(&row.recorded_at)),
                row.zone.as_deref(),
            ),
            workout_session_id: row.workout_session_id,
            version: row.version,
            id: row.request_id,
        }
    }
}

fn kind(row: &SelectTrainingSet) -> SetKind {
    if row.kind == SetKind::Warmup.as_str() {
        SetKind::Warmup
    } else {
        SetKind::Work
    }
}

fn side(row: &SelectTrainingSet) -> Option<Side> {
    match row.side.as_deref() {
        Some("left") => Some(Side::Left),
        Some("right") => Some(Side::Right),
        _ => None,
    }
}

/// The working sets among these rows. A left and a right set of an exercise in one workout are
/// one.
pub(super) fn working<'a>(rows: impl IntoIterator<Item = &'a SelectTrainingSet>) -> usize {
    let mut groups: BTreeMap<(&str, Option<&str>), Vec<_>> = BTreeMap::new();
    for row in rows {
        groups
            .entry((&row.exercise_id, row.workout_session_id.as_deref()))
            .or_default()
            .push((kind(row), side(row)));
    }
    groups.into_values().map(working_sets).sum()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct HistoryQuery {
    exercise_id: String,
}

pub(super) async fn history(
    State(state): State<Arc<PlanState>>,
    Query(query): Query<HistoryQuery>,
) -> Response {
    let Some(exercise) = state.exercise(&query.exercise_id) else {
        return message(StatusCode::NOT_FOUND, "Unknown exercise.");
    };
    let id = exercise.id.clone();
    match state.db.read(move |tx, s| exercise_sets(tx, s, &id)).await {
        Ok(sets) => Json(json!({ "exerciseId": exercise.id, "sets": sets })).into_response(),
        Err(error) => unavailable(error),
    }
}

/// Newest first by when the set was performed.
fn exercise_sets(tx: &Tx<'_>, s: Schema, exercise_id: &str) -> DbResult<Vec<LoggedSet>> {
    let sets = s.training_set;
    let rows: Vec<SelectTrainingSet> = tx
        .select(())
        .from(sets)
        .r#where((eq(sets.exercise_id, exercise_id), is_null(sets.deleted_at)))
        .order_by((
            desc(coalesce(sets.performed_at, sets.recorded_at)),
            desc(sets.id),
        ))
        .limit(HISTORY_LIMIT)
        .all()?;
    Ok(rows.into_iter().map(LoggedSet::from).collect())
}

/// Every working set, in the order they were done.
pub(super) fn work_sets(tx: &Tx<'_>, s: Schema) -> DbResult<Vec<SelectTrainingSet>> {
    let sets = s.training_set;
    tx.select(())
        .from(sets)
        .r#where((
            is_null(sets.deleted_at),
            eq(sets.kind, SetKind::Work.as_str()),
        ))
        .order_by((
            asc(coalesce(sets.performed_at, sets.recorded_at)),
            asc(sets.id),
        ))
        .all()
}

/// How an exercise of a workout was planned, and where it was done.
#[derive(Default)]
pub(super) struct PlannedSets {
    pub version: history::Version,
    pub easier: bool,
    pub place: Option<String>,
}

/// Working sets by exercise, workout by workout. Sets logged outside a workout belong together
/// by day. `planned` says how an exercise of a workout was planned.
pub(super) fn exposures(
    rows: Vec<SelectTrainingSet>,
    planned: impl Fn(&str, &str) -> PlannedSets,
) -> BTreeMap<String, Vec<Exposure>> {
    let mut groups: BTreeMap<(String, String), Vec<SelectTrainingSet>> = BTreeMap::new();
    for row in rows {
        let time = row.performed_at.as_deref().unwrap_or(&row.recorded_at);
        let day = time.get(..10).unwrap_or(time).to_owned();
        let group = row.workout_session_id.clone().unwrap_or(day);
        let key = (row.exercise_id.clone(), group);
        groups.entry(key).or_default().push(row);
    }
    let mut log: BTreeMap<String, Vec<Exposure>> = BTreeMap::new();
    for ((exercise, group), rows) in groups {
        let time = |row: &SelectTrainingSet| {
            parse_sql_time(row.performed_at.as_deref().unwrap_or(&row.recorded_at))
        };
        let Some(at) = rows.iter().filter_map(time).min() else {
            continue;
        };
        let how = if rows[0].workout_session_id.is_some() {
            planned(&group, &exercise)
        } else {
            PlannedSets::default()
        };
        log.entry(exercise).or_default().push(Exposure {
            at,
            sets: done_sets(&rows),
            easier: how.easier,
            version: how.version,
            place: how.place,
        });
    }
    log
}

/// A left and a right set are one, with the weaker side's numbers.
fn done_sets(rows: &[SelectTrainingSet]) -> Vec<DoneSet> {
    let done = |row: &SelectTrainingSet| DoneSet {
        reps: row.reps.or(row.duration_sec).unwrap_or(0),
        load: row
            .load_tenths_lb
            .map(|load| match row.load_mode.as_deref() {
                Some("assisted") => -i32::from(load),
                _ => i32::from(load),
            }),
        rpe_tenths: row.rpe_tenths,
    };
    let mut sets: Vec<DoneSet> = Vec::new();
    let mut alone: BTreeMap<&str, VecDeque<usize>> = BTreeMap::new();
    for row in rows {
        let Some(side) = row.side.as_deref() else {
            sets.push(done(row));
            continue;
        };
        let other = if side == "left" { "right" } else { "left" };
        match alone.get_mut(other).and_then(VecDeque::pop_front) {
            Some(at) => {
                let (one, two) = (sets[at], done(row));
                sets[at] = DoneSet {
                    reps: one.reps.min(two.reps),
                    load: one.load.min(two.load).or(one.load).or(two.load),
                    rpe_tenths: one.rpe_tenths.max(two.rpe_tenths),
                };
            }
            None => {
                alone.entry(side).or_default().push_back(sets.len());
                sets.push(done(row));
            }
        }
    }
    sets
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SetRecord {
    exercise_id: String,
    #[serde(flatten)]
    set: LoggedSet,
}

/// One set as the change feed sends it: what `GET /sets` returns, with its exercise. `None` once
/// it is removed.
pub(crate) fn set_record(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<serde_json::Value>> {
    find(tx, s, id)?
        .filter(|row| row.deleted_at.is_none())
        .map(|row| {
            Ok(serde_json::to_value(SetRecord {
                exercise_id: row.exercise_id.clone(),
                set: row.into(),
            })?)
        })
        .transpose()
}
