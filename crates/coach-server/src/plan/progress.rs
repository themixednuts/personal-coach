//! `GET /v1/fitness/plan/progress`: whether training is going up and the targets come closer, from
//! what was logged, and how much was done in the last seven days. Until there is enough to tell,
//! it says so.

use std::sync::Arc;

use axum::{
    Json,
    extract::State,
    response::{IntoResponse, Response},
};
use coach_core::plan::{ExercisePref, Severity};
use coach_core::training::{
    SessionContext,
    signals::cardio_minutes,
    targets::{self, TargetProgress, WeightProgress},
    trend::{SESSIONS_TO_TELL, Trend, trends},
};
use drizzle::core::{asc, expr::is_null};
use jiff::{SignedDuration, Timestamp};
use serde::Serialize;

use super::{PlanState, read_plan, sessions, unavailable};
use crate::storage::{DbResult, Schema, SelectBodyWeight, Tx};
use crate::{clock, health, supplements};

const WEEK_DAYS: i64 = 7;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    /// Every exercise trained in the last four weeks, the most trained first.
    exercises: Vec<Trend>,
    /// How many sessions of an exercise it takes to tell.
    sessions_to_tell: usize,
    /// The owner's exercise targets, the most important first.
    targets: Vec<TargetProgress>,
    /// The body weight target, when there is one.
    weight: Option<WeightProgress>,
    /// Holding on counts as progress then.
    lose_fat: bool,
    /// Days with a logged set in the last seven.
    days_trained: usize,
    days_planned: Option<u8>,
    /// Running, cycling, walking and the like that Apple Health recorded in the last seven days.
    /// `null` when it recorded none, which can also mean that none was sent.
    cardio_minutes: Option<u16>,
}

/// Weigh-ins in pounds, oldest first.
pub(crate) fn weigh_ins(tx: &Tx<'_>, s: Schema) -> DbResult<Vec<(Timestamp, f64)>> {
    let weights = s.body_weight;
    let rows: Vec<SelectBodyWeight> = tx
        .select(())
        .from(weights)
        .r#where(is_null(weights.deleted_at))
        .order_by(asc(weights.measured_at))
        .all()?;
    let mut all: Vec<(Timestamp, f64)> = rows
        .iter()
        .filter_map(|row| {
            let at = row.measured_at.parse().ok()?;
            Some((at, f64::from(row.weight_tenths_lb) / 10.0))
        })
        .collect();
    all.sort_by_key(|(at, _)| *at);
    Ok(all)
}

pub(super) async fn read(State(state): State<Arc<PlanState>>) -> Response {
    let worker = state.clone();
    let found = state
        .db
        .read(move |tx, s| {
            let plan = read_plan(tx, s)?.plan;
            let goal = sessions::read_goal(tx, s)?;
            let lose_fat = goal.lose_fat == Some(true);
            let history = sessions::training_history(tx, s, &worker)?;
            let since = clock::now() - SignedDuration::from_hours(WEEK_DAYS * 24);
            let activities = health::workouts::activities(tx, s, since)?;
            let today = clock::today();
            let targets = plan.default_location().map_or_else(Vec::new, |place| {
                let context = SessionContext::new(&plan, place, lose_fat);
                let can_come_up = |exercise: &coach_core::exercises::Exercise| {
                    let left_out = context.limitations.iter().any(|limit| {
                        limit.severity == Severity::AvoidLoading
                            && coach_core::training::loads_region(exercise, limit.region)
                    });
                    context.has_equipment(exercise)
                        && !left_out
                        && plan.exercise_prefs.get(&exercise.id) != Some(&ExercisePref::Exclude)
                };
                targets::targets(&context, &worker.library, &history, today, can_come_up)
            });
            Ok(Progress {
                exercises: trends(&history, &worker.library),
                sessions_to_tell: SESSIONS_TO_TELL,
                targets,
                weight: targets::weight(
                    &goal,
                    &weigh_ins(tx, s)?,
                    supplements::water(tx, s)?,
                    clock::now(),
                    today,
                ),
                lose_fat,
                days_trained: history.days_trained(WEEK_DAYS),
                days_planned: plan.days_per_week,
                cardio_minutes: cardio_minutes(&activities),
            })
        })
        .await;
    match found {
        Ok(progress) => Json(progress).into_response(),
        Err(error) => unavailable(error),
    }
}
