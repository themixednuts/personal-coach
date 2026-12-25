//! `coach_core::health_facts` from what is stored: `load` for the plans, and `GET /v1/health/facts`
//! for the screens, with `?days=28` for the latest days or `?from=2026-10-01&to=2026-12-31`.

use std::collections::BTreeMap;

use axum::{
    Json, Router,
    extract::{Query, State},
    response::{IntoResponse, Response},
    routing::get,
};
use coach_core::{
    health_facts::{
        HealthDay, HealthFacts, Usual,
        days::{
            Arrivals, Day, KINDS, Recorded, Sample, Stage, Stretch, USUAL_DAYS, usual, work_out,
        },
    },
    health_import::Kind,
};
use drizzle::core::{
    asc,
    expr::{eq, gte, lt},
};
use jiff::{ToSpan, civil::Date};
use serde::{Deserialize, Serialize};

use super::{arrival, invalid, no_store, readings, unavailable};
use crate::{
    clock,
    storage::{CoachDb, DbResult, Schema, SelectHealthSource, Tx},
};

/// As many days as one answer holds.
const MOST_DAYS: usize = 400;

pub fn routes(db: CoachDb) -> Router {
    Router::new().route("/facts", get(facts)).with_state(db)
}

/// The latest `days` days with today as the last, and what is usual. `days` doesn't change what is
/// usual: that is always from the four weeks before today.
#[allow(dead_code, reason = "for Train's plans, which don't use it yet")]
pub(crate) fn load(tx: &Tx<'_>, s: Schema, days: usize) -> DbResult<HealthFacts> {
    let found = latest(tx, s, days)?;
    let shown = found.days.into_iter().map(|day| day.facts).collect();
    Ok(HealthFacts {
        days: shown,
        usual: found.usual,
    })
}

struct Found {
    days: Vec<Day>,
    usual: Usual,
    recorded: Recorded,
}

fn latest(tx: &Tx<'_>, s: Schema, days: usize) -> DbResult<Found> {
    let today = clock::today();
    let read = days.clamp(USUAL_DAYS + 1, MOST_DAYS);
    let first = today.saturating_sub((read as i64 - 1).days());
    let (mut found, recorded) = between(tx, s, first, today)?;
    let before_today = &found[..found.len().saturating_sub(1)];
    let usual = usual(&before_today[before_today.len().saturating_sub(USUAL_DAYS)..]);
    found.drain(..found.len().saturating_sub(days));
    Ok(Found {
        days: found,
        usual,
        recorded,
    })
}

/// The facts of each day from `first` to `last`, and what they come from.
fn between(tx: &Tx<'_>, s: Schema, first: Date, last: Date) -> DbResult<(Vec<Day>, Recorded)> {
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
        return Ok((Vec::new(), Recorded::default()));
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
    let mut arrivals = Arrivals::new();
    for kind in KINDS {
        arrivals.insert(kind, arrival::of(tx, s, kind)?);
    }
    let days = work_out((first, last), &zone, clock::now(), &recorded, &arrivals);
    Ok((days, recorded))
}

// ---- For a screen ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DayView {
    #[serde(flatten)]
    facts: HealthDay,
    /// The kinds of which more may come for this day.
    unfinished: Vec<&'static str>,
}

/// Who recorded a kind in these days.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Recorder {
    kind: &'static str,
    /// `None`: Apple Health didn't say.
    name: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FactsView {
    days: Vec<DayView>,
    /// Of the four weeks before today, whichever days are asked for.
    usual: Usual,
    recorders: Vec<Recorder>,
}

#[derive(Deserialize)]
struct Asked {
    days: Option<usize>,
    from: Option<Date>,
    to: Option<Date>,
}

/// The names of the sources, by kind and then by name.
fn recorders(tx: &Tx<'_>, s: Schema, recorded: &Recorded) -> DbResult<Vec<Recorder>> {
    let table = s.health_source;
    let rows: Vec<SelectHealthSource> =
        tx.select(()).from(table).order_by(asc(table.name)).all()?;
    let names: BTreeMap<i64, String> = rows.into_iter().map(|row| (row.id, row.name)).collect();
    let mut all = Vec::new();
    for kind in KINDS {
        let samples = match kind {
            Kind::HeartRate => &recorded.heart_rate,
            Kind::RestingHeartRate => &recorded.resting_heart_rate,
            Kind::HeartRateVariability => &recorded.hrv,
            Kind::Steps => &recorded.steps,
            Kind::ActiveEnergy => &recorded.active_energy,
            Kind::ExerciseMinutes => &recorded.exercise,
            Kind::Sleep | Kind::Weight | Kind::Workout => &Vec::new(),
        };
        let mut sources: Vec<Option<i64>> = samples.iter().map(|one| one.source).collect();
        if kind == Kind::Sleep {
            sources.extend(recorded.sleep.iter().map(|one| one.source));
        }
        let mut found: Vec<Option<String>> = Vec::new();
        for source in sources {
            let name = source.and_then(|id| names.get(&id));
            if !found.iter().any(|known| known.as_ref() == name) {
                found.push(name.cloned());
            }
        }
        found.sort();
        all.extend(found.into_iter().map(|name| Recorder {
            kind: kind.as_str(),
            name,
        }));
    }
    Ok(all)
}

async fn facts(State(db): State<CoachDb>, Query(asked): Query<Asked>) -> Response {
    let range = match asked {
        Asked {
            from: Some(from),
            to: Some(to),
            days: None,
        } => {
            let count = from.until(to).map_or(-1, |span| i64::from(span.get_days()));
            if !(0..MOST_DAYS as i64).contains(&count) || to > clock::today() {
                return invalid("Choose 1 to 400 days until today.");
            }
            Ok((from, to))
        }
        Asked {
            from: None,
            to: None,
            days,
        } => {
            let days = days.unwrap_or(USUAL_DAYS);
            if !(1..=MOST_DAYS).contains(&days) {
                return invalid("Choose 1 to 400 days.");
            }
            Err(days)
        }
        _ => return invalid("Choose days, or from and to."),
    };
    let found = db
        .read(move |tx, s| {
            let found = match range {
                Err(days) => latest(tx, s, days)?,
                Ok((from, to)) => {
                    let (days, recorded) = between(tx, s, from, to)?;
                    let usual = latest(tx, s, 1)?.usual;
                    Found {
                        days,
                        usual,
                        recorded,
                    }
                }
            };
            Ok(FactsView {
                recorders: recorders(tx, s, &found.recorded)?,
                usual: found.usual,
                days: found
                    .days
                    .into_iter()
                    .map(|day| DayView {
                        facts: day.facts,
                        unfinished: day.unfinished.into_iter().map(Kind::as_str).collect(),
                    })
                    .collect(),
            })
        })
        .await;
    match found {
        Ok(found) => (no_store(), Json(found)).into_response(),
        Err(error) => unavailable(error),
    }
}
