//! `GET /v1/fitness/plan/basis`: what the plan looks at, what today's workout does because of it,
//! what more of it would do, and what each rule is based on.

use std::sync::Arc;

use axum::{
    Json,
    extract::State,
    response::{IntoResponse, Response},
};
use coach_core::health_facts::days::USUAL_DAYS;
use coach_core::training::{
    basis::{Look, RULES, Rule, Seen, WorkoutHeart},
    history::HABIT_DAYS,
    signals::cardio_minutes,
};
use drizzle::core::{
    desc,
    expr::{gte, is_not_null, is_null},
};
use jiff::{SignedDuration, Timestamp};
use serde::Serialize;

use super::{PlanState, progress, read_plan, sessions, unavailable};
use crate::storage::{DbResult, Schema, SelectWorkoutSession, Tx, time_text};
use crate::{clock, health, supplements};

const WEEK_DAYS: i64 = 7;
const WEIGH_IN_DAYS: i64 = 42;

#[derive(Serialize)]
struct Basis {
    looks: Vec<Look>,
    rules: &'static [Rule],
}

/// The heart rate of the last finished workout that has any. Breaks belong to it: the heart
/// rate of a rest is one of the workout too.
fn heart(tx: &Tx<'_>, s: Schema) -> DbResult<Option<WorkoutHeart>> {
    let table = s.workout_session;
    let since = clock::now() - SignedDuration::from_hours(HABIT_DAYS * 24);
    let rows: Vec<SelectWorkoutSession> = tx
        .select(())
        .from(table)
        .r#where((
            is_null(table.deleted_at),
            is_null(table.logged_at),
            is_not_null(table.finished_at),
            gte(table.started_at, time_text(since)),
        ))
        .order_by(desc(table.started_at))
        .all()?;
    let at = |text: &str| text.parse::<Timestamp>().ok();
    for row in rows {
        let finished = row.finished_at.as_deref().and_then(at);
        let (Some(started), Some(finished)) = (at(&row.started_at), finished) else {
            continue;
        };
        let (start, end) = (started.as_second(), finished.as_second());
        let beats = health::heart_rate(tx, s, start, end)?;
        if let (Some(lowest), Some(highest)) = (beats.iter().min(), beats.iter().max()) {
            return Ok(Some(WorkoutHeart {
                day: clock::day_of(started, row.context.zone.as_deref()),
                minutes: u32::try_from((end - start + 30) / 60).unwrap_or(0),
                readings: u32::try_from(beats.len()).unwrap_or(u32::MAX),
                lowest: *lowest,
                highest: *highest,
            }));
        }
    }
    Ok(None)
}

pub(super) async fn read(State(state): State<Arc<PlanState>>) -> Response {
    let worker = state.clone();
    let found = state
        .db
        .read(move |tx, s| {
            let plan = read_plan(tx, s)?.plan;
            let now = clock::now();
            let since = |days: i64| now - SignedDuration::from_hours(days * 24);
            let asked = sessions::Asked {
                location: None,
                minutes: None,
                focus: None,
            };
            // Without a place there is no workout, and so nothing it does.
            let changes = sessions::plan_today(tx, s, &worker, asked)?
                .map_or_else(|_| Vec::new(), |workout| workout.changes);
            let weigh_ins = progress::weigh_ins(tx, s)?;
            let seen = Seen {
                plan: &plan,
                lose_fat: sessions::read_goal(tx, s)?.lose_fat == Some(true),
                history: &sessions::training_history(tx, s, &worker)?,
                facts: &health::facts::load(tx, s, USUAL_DAYS)?,
                cardio_minutes: cardio_minutes(&health::workouts::activities(
                    tx,
                    s,
                    since(WEEK_DAYS),
                )?),
                weigh_ins: weigh_ins
                    .iter()
                    .filter(|(at, _)| *at >= since(WEIGH_IN_DAYS))
                    .count(),
                water: supplements::water(tx, s)?
                    .filter(|water| water.is_in(clock::today(), clock::today())),
                heart: heart(tx, s)?,
                changes: &changes,
            };
            Ok(Basis {
                looks: seen.looks(),
                rules: &RULES,
            })
        })
        .await;
    match found {
        Ok(basis) => Json(basis).into_response(),
        Err(error) => unavailable(error),
    }
}
