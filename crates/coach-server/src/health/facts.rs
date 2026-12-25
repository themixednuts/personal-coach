//! `coach_core::health_facts` from what is stored: `load` for the plans, and
//! `GET /v1/health/facts?days=28` for a screen.

use axum::{
    Json, Router,
    extract::{Query, State},
    response::{IntoResponse, Response},
    routing::get,
};
use coach_core::{
    health_facts::{
        HealthDay, HealthFacts,
        days::{Newest, Recorded, Sample, Stage, Stretch, USUAL_DAYS, usual, work_out},
    },
    health_import::Kind,
};
use drizzle::core::{
    desc,
    expr::{eq, gte, lt},
};
use jiff::{ToSpan, civil::Date};
use serde::Deserialize;

use super::{invalid, no_store, readings, unavailable};
use crate::{
    clock,
    storage::{CoachDb, DbResult, Schema, Tx},
};

/// As many days as one answer holds.
const MOST_DAYS: usize = 400;

pub fn routes(db: CoachDb) -> Router {
    Router::new().route("/facts", get(facts)).with_state(db)
}

/// The latest `days` days with today as the last, and what is usual. `days` doesn't change what is
/// usual: that is always from the four weeks before today.
pub(crate) fn load(tx: &Tx<'_>, s: Schema, days: usize) -> DbResult<HealthFacts> {
    let today = clock::today();
    let read = days.clamp(USUAL_DAYS + 1, MOST_DAYS);
    let first = today.saturating_sub((read as i64 - 1).days());
    let mut found = between(tx, s, first, today)?;
    let before_today = &found[..found.len().saturating_sub(1)];
    let usual = usual(&before_today[before_today.len().saturating_sub(USUAL_DAYS)..]);
    found.drain(..found.len().saturating_sub(days));
    Ok(HealthFacts { days: found, usual })
}

/// The facts of each day from `first` to `last`.
pub(super) fn between(tx: &Tx<'_>, s: Schema, first: Date, last: Date) -> DbResult<Vec<HealthDay>> {
    let zone = clock::zone();
    // Midnight, a day early for what began before it. A date without one is off jiff's calendar.
    let second = |day: Date| {
        day.to_zoned_datetime(zone.clone())
            .map(|at| at.timestamp().as_second())
    };
    let (Ok(from), Ok(until)) = (
        second(first.saturating_sub(1.day())),
        second(last.saturating_add(1.day())),
    ) else {
        return Ok(Vec::new());
    };
    let samples = |kind: Kind| -> DbResult<Vec<Sample>> {
        let table = s.health_reading;
        let Some(code) = readings::code(kind) else {
            return Ok(Vec::new());
        };
        let rows: Vec<(i64, Option<i64>, i64, Option<i64>)> = tx
            .select((
                table.started_at,
                table.ended_at,
                table.value,
                table.source_id,
            ))
            .from(table)
            .r#where((
                eq(table.kind, code),
                gte(table.started_at, from),
                lt(table.started_at, until),
            ))
            .all()?;
        Ok(rows
            .into_iter()
            .map(|(start, end, thousandths, source)| Sample {
                start,
                end,
                thousandths,
                source,
            })
            .collect())
    };
    let newest = |kind: Kind| -> DbResult<Option<i64>> {
        let table = s.health_reading;
        let Some(code) = readings::code(kind) else {
            return Ok(None);
        };
        let row: Option<(i64,)> = tx
            .select((table.started_at,))
            .from(table)
            .r#where(eq(table.kind, code))
            .order_by(desc(table.started_at))
            .limit(1)
            .get()?;
        Ok(row.map(|(at,)| at))
    };
    let table = s.health_sleep;
    let sleep: Vec<(i64, i64, String, Option<i64>)> = tx
        .select((
            table.started_at,
            table.ended_at,
            table.stage,
            table.source_id,
        ))
        .from(table)
        .r#where((gte(table.started_at, from), lt(table.started_at, until)))
        .all()?;
    let recorded = Recorded {
        heart_rate: samples(Kind::HeartRate)?,
        resting_heart_rate: samples(Kind::RestingHeartRate)?,
        hrv: samples(Kind::HeartRateVariability)?,
        steps: samples(Kind::Steps)?,
        active_energy: samples(Kind::ActiveEnergy)?,
        exercise: samples(Kind::ExerciseMinutes)?,
        sleep: sleep
            .into_iter()
            .filter_map(|(start, end, stage, source)| {
                Some(Stretch {
                    start,
                    end,
                    stage: Stage::from_word(&stage)?,
                    source,
                })
            })
            .collect(),
    };
    let newest = Newest {
        heart_rate: newest(Kind::HeartRate)?,
        steps: newest(Kind::Steps)?,
        active_energy: newest(Kind::ActiveEnergy)?,
    };
    Ok(work_out(
        (first, last),
        &zone,
        clock::now(),
        &recorded,
        newest,
    ))
}

#[derive(Deserialize)]
struct Asked {
    days: Option<usize>,
}

async fn facts(State(db): State<CoachDb>, Query(asked): Query<Asked>) -> Response {
    let days = asked.days.unwrap_or(USUAL_DAYS);
    if !(1..=MOST_DAYS).contains(&days) {
        return invalid("Choose 1 to 400 days.");
    }
    match db.read(move |tx, s| load(tx, s, days)).await {
        Ok(facts) => (no_store(), Json(facts)).into_response(),
        Err(error) => unavailable(error),
    }
}
