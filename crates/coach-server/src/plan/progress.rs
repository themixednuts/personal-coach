//! `GET /v1/fitness/plan/progress`: whether training is going up, from what was logged, and how
//! much was done in the last seven days. Nothing in it is an estimate.

use std::sync::Arc;

use axum::{
    Json,
    extract::State,
    response::{IntoResponse, Response},
};
use coach_core::training::{
    signals::cardio_minutes,
    trend::{SESSIONS_TO_TELL, Trend, trends},
};
use jiff::SignedDuration;
use serde::Serialize;

use super::{PlanState, read_plan, sessions, unavailable};
use crate::{clock, health};

const WEEK_DAYS: i64 = 7;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    /// Every exercise trained in the last four weeks, the most trained first.
    exercises: Vec<Trend>,
    /// How many sessions of an exercise it takes to tell.
    sessions_to_tell: usize,
    /// Days with a logged set in the last seven.
    days_trained: usize,
    days_planned: Option<u8>,
    /// Running, cycling, walking and the like that Apple Health recorded in the last seven days.
    /// `null` when it recorded none, which can also mean that none was sent.
    cardio_minutes: Option<u16>,
}

pub(super) async fn read(State(state): State<Arc<PlanState>>) -> Response {
    let worker = state.clone();
    let found = state
        .db
        .read(move |tx, s| {
            let plan = read_plan(tx, s)?.plan;
            let history = sessions::training_history(tx, s, &worker)?;
            let since = clock::now() - SignedDuration::from_hours(WEEK_DAYS * 24);
            let activities = health::workouts::activities(tx, s, since)?;
            Ok(Progress {
                exercises: trends(&history, &worker.library),
                sessions_to_tell: SESSIONS_TO_TELL,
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
