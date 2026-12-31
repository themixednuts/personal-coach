//! After the owner corrected the weight of their gear, under `/v1/fitness/plan/gear`: the sets
//! that were logged with the old one, and the workout that was planned with it.
//!
//! - `POST /logged {place, before}`: `before` are the place's sizes until now. Answers with the
//!   sets that could be wrong: logged at that place with a weight that is gone, or with none.
//! - `POST /correct {place, changes: [{sets: [{id, version}], to}], workout}` gives those sets
//!   another weight, or none, and with `workout` plans the one in progress again with the place's
//!   gear. All of it happens or nothing does. The answer has the new versions, which take it back.
//!
//! Only the owner knows whether the old weight was a mistake or they got another one, so nothing
//! changes before they say so.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::{
    Json,
    body::Bytes,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use coach_core::exercises::ExerciseEquipment;
use coach_core::fitness::{SetLoad, parse_set_load};
use coach_core::plan::{GearSizes, Piece, TrainingPlan, Units};
use coach_core::sync::EntityType;
use coach_core::training::{aim, gear};
use drizzle::core::{
    asc,
    expr::{coalesce, eq, is_null},
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::running::Open;
use super::sets::{changed, find};
use super::{PlanState, field, parse_body, read_plan, reply, sessions, unavailable};
use crate::clock;
use crate::storage::{
    DbResult, Schema, SelectTrainingSet, SelectWorkoutSession, Tx, UpdateTrainingSet,
    UpdateWorkoutSession, now, set_nullable,
};
use crate::sync::touch;

fn sizes<'a>(plan: &'a TrainingPlan, place: &str) -> Option<&'a GearSizes> {
    let place = plan.locations.iter().find(|one| one.id == place)?;
    Some(&place.sizes)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LoggedBody {
    place: String,
    before: GearSizes,
}

/// A weight as it was entered.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Weight {
    weight: f64,
    unit: Units,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Found {
    gear: ExerciseEquipment,
    /// What they were logged with. Null for no weight at all.
    from: Option<Weight>,
    /// What is there now, the likeliest first.
    to: Vec<Weight>,
    sets: Vec<FoundSet>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct FoundSet {
    id: String,
    version: u32,
    exercise_id: String,
    name: String,
    /// The day it was done, by the clock of the place.
    day: jiff::civil::Date,
}

fn weight_of(set: &SelectTrainingSet) -> Option<Weight> {
    match (set.load_kg_hundredths, set.load_tenths_lb) {
        (Some(kg), _) => Some(Weight {
            weight: f64::from(kg) / 100.0,
            unit: Units::Kg,
        }),
        (None, Some(lb)) => Some(Weight {
            weight: f64::from(lb) / 10.0,
            unit: Units::Lb,
        }),
        (None, None) => None,
    }
}

/// The workout in progress, when it was planned with other weights than this place has.
fn outdated(
    tx: &Tx<'_>,
    s: Schema,
    place: &str,
    sizes: &GearSizes,
) -> DbResult<Option<SelectWorkoutSession>> {
    Ok(sessions::active(tx, s)?
        .filter(|row| row.context.place.as_deref() == Some(place) && row.context.sizes != *sizes))
}

pub(super) async fn logged(State(state): State<Arc<PlanState>>, body: Bytes) -> Response {
    let LoggedBody { place, before } = match parse_body(&body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    let worker = state.clone();
    let found = state
        .db
        .read(move |tx, s| {
            let plan = read_plan(tx, s)?.plan;
            let Some(sizes) = sizes(&plan, &place) else {
                return Ok(None);
            };
            let mut changed = gear::resized(&before, sizes);
            // The right weight isn't there yet: it comes next, or that gear is gone.
            changed.retain(|one| !one.now.is_empty());
            let workout = outdated(tx, s, &place, sizes)?;
            let groups = groups(tx, s, &worker, &place, &changed)?;
            Ok(Some(json!({
                "groups": groups,
                "workout": workout
                    .filter(|_| !changed.is_empty())
                    .map(|row| json!({ "id": row.id, "title": row.title })),
            })))
        })
        .await;
    match found {
        Ok(Some(found)) => Json(found).into_response(),
        Ok(None) => field("place", "Unknown place."),
        Err(error) => unavailable(error),
    }
}

fn groups(
    tx: &Tx<'_>,
    s: Schema,
    state: &PlanState,
    place: &str,
    changed: &[gear::Resized],
) -> DbResult<Vec<Found>> {
    if changed.is_empty() {
        return Ok(Vec::new());
    }
    let workouts: Vec<SelectWorkoutSession> = tx
        .select(())
        .from(s.workout_session)
        .r#where(is_null(s.workout_session.deleted_at))
        .all()?;
    let zones: BTreeMap<&str, Option<&str>> = workouts
        .iter()
        .filter(|row| row.context.place.as_deref() == Some(place))
        .map(|row| (row.id.as_str(), row.context.zone.as_deref()))
        .collect();
    let sets = s.training_set;
    let rows: Vec<SelectTrainingSet> = tx
        .select(())
        .from(sets)
        .r#where(is_null(sets.deleted_at))
        .order_by((
            asc(coalesce(sets.performed_at, sets.recorded_at)),
            asc(sets.id),
        ))
        .all()?;
    let mut found: Vec<Found> = Vec::new();
    for row in rows {
        // Without a workout nobody knows where it was.
        let session = row.workout_session_id.as_deref();
        let Some(zone) = session.and_then(|id| zones.get(id)) else {
            continue;
        };
        let exercise = state.exercise(&row.exercise_id);
        let Some((exercise, with)) = exercise.and_then(|one| Some((one, gear::lifted_with(one)?)))
        else {
            continue;
        };
        let Some(change) = changed.iter().find(|one| one.gear == with) else {
            continue;
        };
        let load = row.load_tenths_lb.map(i32::from);
        if load.is_some_and(|load| !change.gone.contains(&load)) {
            continue;
        }
        let from = weight_of(&row);
        let set = FoundSet {
            version: row.version,
            exercise_id: row.exercise_id.clone(),
            name: exercise.name.clone(),
            day: clock::day_of(super::sets::performed(&row).unwrap_or_default(), *zone),
            id: row.request_id,
        };
        match found
            .iter_mut()
            .find(|one| one.gear == with && one.from == from)
        {
            Some(group) => group.sets.push(set),
            None => found.push(Found {
                gear: with,
                from,
                to: change
                    .now
                    .iter()
                    .map(|Piece { weight, unit, .. }| Weight {
                        weight: *weight,
                        unit: *unit,
                    })
                    .collect(),
                sets: vec![set],
            }),
        }
    }
    Ok(found)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CorrectBody {
    place: String,
    changes: Vec<Change>,
    #[serde(default)]
    workout: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    sets: Vec<Versioned>,
    to: Option<Weight>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Versioned {
    id: String,
    version: u32,
}

enum Corrected {
    Done(Vec<Versioned>),
    Changed,
    NoPlace,
}

fn load_of(to: Option<Weight>) -> Result<Option<SetLoad>, (&'static str, &'static str)> {
    let Some(Weight { weight, unit }) = to else {
        return Ok(None);
    };
    let text = weight.to_string();
    match unit {
        Units::Kg => parse_set_load("", &text),
        Units::Lb => parse_set_load(&text, ""),
    }
}

pub(super) async fn correct(State(state): State<Arc<PlanState>>, body: Bytes) -> Response {
    let body: CorrectBody = match parse_body(&body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    let loads: Result<Vec<_>, _> = body
        .changes
        .iter()
        .map(|change| load_of(change.to))
        .collect();
    let loads = match loads {
        Ok(loads) => loads,
        Err((_, text)) => return field("to", text),
    };
    let worker = state.clone();
    let corrected = state
        .db
        .write(move |tx, s| {
            let plan = read_plan(tx, s)?.plan;
            let Some(sizes) = sizes(&plan, &body.place) else {
                return Ok(Corrected::NoPlace);
            };
            let mut rows = Vec::new();
            let wanted = body.changes.iter().zip(loads);
            for (set, load) in
                wanted.flat_map(|(one, load)| one.sets.iter().map(move |set| (set, load)))
            {
                let row = find(tx, s, &set.id)?;
                let same = |row: &SelectTrainingSet| {
                    row.deleted_at.is_none() && row.version == set.version
                };
                match row.filter(same) {
                    Some(row) => rows.push((row, load)),
                    None => return Ok(Corrected::Changed),
                }
            }
            let table = s.training_set;
            for (row, load) in &rows {
                tx.update(table)
                    .set(
                        UpdateTrainingSet::default()
                            .with_load_tenths_lb(set_nullable(load.map(|load| load.tenths_lb)))
                            .with_load_kg_hundredths(set_nullable(
                                load.and_then(|load| load.kg_hundredths),
                            ))
                            .with_version(row.version + 1)
                            .with_updated_at(now()),
                    )
                    .r#where(eq(table.id, row.id))
                    .execute()?;
                changed(tx, s, &row.request_id, row.workout_session_id.as_deref())?;
            }
            if body.workout
                && let Some(row) = sessions::active(tx, s)?
                && row.context.place.as_deref() == Some(&body.place)
            {
                plan_again(tx, s, &worker, row, sizes)?;
            }
            let after = rows.into_iter().map(|(row, _)| Versioned {
                id: row.request_id,
                version: row.version + 1,
            });
            Ok(Corrected::Done(after.collect()))
        })
        .await;
    match corrected {
        Ok(Corrected::Done(sets)) => Json(json!({ "sets": sets })).into_response(),
        Ok(Corrected::Changed) => reply(
            StatusCode::CONFLICT,
            json!({ "message": "These sets changed in the meantime, so nothing was corrected. Look at them again." }),
        ),
        Ok(Corrected::NoPlace) => field("place", "Unknown place."),
        Err(error) => unavailable(error),
    }
}

/// Gives the exercises of a workout in progress that use dumbbells or kettlebells their targets
/// again, from the weights that are really there.
fn plan_again(
    tx: &Tx<'_>,
    s: Schema,
    state: &PlanState,
    row: SelectWorkoutSession,
    sizes: &GearSizes,
) -> DbResult<()> {
    let mut open = Open::load(tx, s, row)?;
    let history = sessions::history_before(tx, s, state, Some(&open.row.id))?;
    let mut context = open.row.context.clone();
    context.sizes = sizes.clone();
    for planned in &mut open.exercises {
        if let Some(exercise) = state.exercise(&planned.exercise_id)
            && gear::lifted_with(exercise).is_some()
        {
            aim::again(planned, exercise, &context, &history);
        }
    }
    let mut workout = open.row.workout.clone();
    workout["exercises"] = serde_json::to_value(&open.exercises)?;
    let table = s.workout_session;
    tx.update(table)
        .set(
            UpdateWorkoutSession::default()
                .with_context(context)
                .with_workout(workout)
                .with_version(open.row.version + 1),
        )
        .r#where(eq(table.id, &open.row.id))
        .execute()?;
    touch(tx, s, EntityType::WorkoutSession, &open.row.id)
}

#[cfg(test)]
mod tests;
