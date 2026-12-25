//! The days the plan had a workout on, and what became of each.
//!
//! The plan is one document that changes, so the weekdays it had are kept from each day they were
//! saved (`PlannedDays`): changing the plan never changes which days gone by were planned, and
//! before the first row nothing was, as far as is known.
//!
//! A planned day that is over with nothing logged is only that, "not logged". It isn't when
//! - a workout was logged for it, or Apple Health has a strength workout on it;
//! - the workout moved: one on a day without one planned, within three days, is that workout;
//! - the owner checked it off, or said that it didn't happen (`skip`);
//! - the owner never had that day, over the date line.

use std::collections::BTreeSet;

use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use coach_core::plan::Weekday;
use drizzle::core::{
    asc,
    expr::{eq, gt, gte, in_array, is_null, lt, lte},
};
use jiff::{
    SignedDuration, Timestamp, ToSpan,
    civil::{Date, DateTime},
};

use super::{Arc, PlanState, field, read_plan, sessions, sets, unavailable};
use crate::clock;
use crate::health::workouts::is_strength;
use crate::places::Places;
use crate::storage::{
    CoachDb, DbResult, InsertPlannedDays, InsertWorkoutSkip, Schema, SelectHealthWorkout,
    SelectPlannedDays, SelectScheduleBlockDone, SelectTrainingPlan, SelectWorkoutSession,
    SelectWorkoutSkip, StorageError, Tx, UpdatePlannedDays, now, time_text,
};

/// How far from its day a workout can be and still be the planned one.
const MOVED_DAYS: i32 = 3;
/// A day begins elsewhere at most this much earlier or later.
const APART: SignedDuration = SignedDuration::from_hours(26);

const WEEKDAYS: [Weekday; 7] = [
    Weekday::Mon,
    Weekday::Tue,
    Weekday::Wed,
    Weekday::Thu,
    Weekday::Fri,
    Weekday::Sat,
    Weekday::Sun,
];

fn weekday(day: Date) -> Weekday {
    WEEKDAYS[usize::from(day.weekday().to_monday_zero_offset().unsigned_abs())]
}

/// The planned workout's id on the schedule, within its source.
pub(super) fn block_id(day: Date) -> String {
    format!("{day}:workout")
}

// ---- Which days ----

/// Keeps the plan's weekdays from today on.
pub(super) fn remember(tx: &Tx<'_>, s: Schema, days: &BTreeSet<Weekday>) -> DbResult<()> {
    let table = s.planned_days;
    let today = clock::today().to_string();
    // Saved further east, where a later day had begun.
    tx.delete(table)
        .r#where(gt(table.since, &today))
        .execute()?;
    let last = history(tx, s)?.pop();
    match last {
        Some(last) if last.days == *days => return Ok(()),
        Some(last) if last.since == today => tx
            .update(table)
            .set(UpdatePlannedDays::default().with_days(days.clone()))
            .r#where(eq(table.since, today))
            .execute()?,
        _ => tx
            .insert(table)
            .values([InsertPlannedDays::new(today, days.clone())])
            .execute()?,
    };
    Ok(())
}

/// For a plan from before its days were kept: they are known from today on.
pub fn remember_days(db: &CoachDb) -> Result<(), StorageError> {
    db.write_sync(|tx, s| {
        let plan: Option<SelectTrainingPlan> = tx.select(()).from(s.training_plan).get()?;
        match plan {
            Some(plan) if history(tx, s)?.is_empty() => {
                remember(tx, s, &plan.payload.preferred_days)
            }
            _ => Ok(()),
        }
    })
}

/// Oldest first.
fn history(tx: &Tx<'_>, s: Schema) -> DbResult<Vec<SelectPlannedDays>> {
    tx.select(())
        .from(s.planned_days)
        .order_by(asc(s.planned_days.since))
        .all()
}

// ---- What became of them ----

pub(super) struct Done {
    pub title: String,
    /// When it began, by the clock of the place it was done, and its minutes. `None` when only
    /// the day is known.
    pub at: Option<(DateTime, i64)>,
    /// Working sets. `None` for one that only Apple Health has.
    pub sets: Option<usize>,
}

pub(super) enum Became {
    Ahead,
    Active { sets: usize },
    Done(Done),
    Unlogged,
}

/// What became of the workout planned for `day`. `None` when none was planned, and when there is
/// nothing left to say about it: it moved, or didn't happen.
pub(super) fn became(tx: &Tx<'_>, s: Schema, day: Date, today: Date) -> DbResult<Option<Became>> {
    let days = Days::load(tx, s, day, today)?;
    if !days.planned(day) {
        return Ok(None);
    }
    let (finished, active): (Vec<_>, Vec<_>) = (days.sessions.iter())
        .filter(|(on, _)| *on == day)
        .map(|(_, row)| row)
        .partition(|row| row.finished_at.is_some());
    let logged = |rows: &[&SelectWorkoutSession]| -> DbResult<usize> {
        rows.iter().try_fold(0, |sum, row| {
            Ok(sum + sets::working(&sessions::session_sets(tx, s, &row.id)?))
        })
    };
    if let Some(first) = finished.first() {
        let ended = first.finished_at.as_deref().unwrap_or_default();
        let at = (first.logged_at.is_none())
            .then(|| span(&first.started_at, ended, first.context.zone.as_deref()))
            .flatten();
        return Ok(Some(Became::Done(Done {
            title: first.title.clone(),
            at,
            sets: Some(logged(&finished)?),
        })));
    }
    if !active.is_empty() {
        let sets = logged(&active)?;
        return Ok(Some(Became::Active { sets }));
    }
    if let Some((_, row, zone)) = days.measured.iter().find(|(on, ..)| *on == day) {
        return Ok(Some(Became::Done(Done {
            title: row.activity.clone(),
            at: span(&row.started_at, &row.ended_at, Some(zone)),
            sets: None,
        })));
    }
    Ok(if day >= today {
        Some(Became::Ahead)
    } else if days.settled.contains(&day) {
        // Checked off by hand: the schedule shows it as done.
        days.checked.contains(&day).then_some(Became::Unlogged)
    } else {
        days.unlogged().contains(&day).then_some(Became::Unlogged)
    })
}

fn span(from: &str, to: &str, zone: Option<&str>) -> Option<(DateTime, i64)> {
    let (from, to): (Timestamp, Timestamp) = (from.parse().ok()?, to.parse().ok()?);
    let minutes = (to.duration_since(from).as_secs() + 30) / 60;
    let at = from.to_zoned_datetime(clock::zone_of(zone)).datetime();
    Some((at, minutes.max(1)))
}

/// The weeks around a day. Every day of one week sees the same ones, so they agree on which
/// workout moved where.
struct Days {
    first: Date,
    last: Date,
    today: Date,
    history: Vec<SelectPlannedDays>,
    current: BTreeSet<Weekday>,
    places: Places,
    /// By the day they belong to, earliest first.
    sessions: Vec<(Date, SelectWorkoutSession)>,
    /// Strength workouts that only Apple Health has, and the zone each was in.
    measured: Vec<(Date, SelectHealthWorkout, String)>,
    checked: BTreeSet<Date>,
    /// Checked off, or it didn't happen.
    settled: BTreeSet<Date>,
}

impl Days {
    fn load(tx: &Tx<'_>, s: Schema, day: Date, today: Date) -> DbResult<Self> {
        let monday = i64::from(day.weekday().to_monday_zero_offset());
        let first = day.saturating_sub((monday + 7).days());
        let last = first.saturating_add(20.days());
        let places = Places::load(tx, s)?;
        let edge = |day: Date, add: SignedDuration| {
            let at = day.to_zoned_datetime(jiff::tz::TimeZone::UTC);
            at.map_or_else(|_| String::new(), |at| time_text(at.timestamp() + add))
        };
        let from = edge(first, -APART);
        let to = edge(last.saturating_add(1.day()), APART);

        let table = s.workout_session;
        let rows: Vec<SelectWorkoutSession> = tx
            .select(())
            .from(table)
            .r#where((
                is_null(table.deleted_at),
                gte(table.started_at, &from),
                lt(table.started_at, &to),
            ))
            .order_by((asc(table.started_at), asc(table.id)))
            .all()?;
        let sessions: Vec<_> = rows
            .into_iter()
            .filter_map(|row| {
                let at = row.started_at.parse().ok()?;
                Some((clock::day_of(at, row.context.zone.as_deref()), row))
            })
            .collect();

        let table = s.health_workout;
        let rows: Vec<SelectHealthWorkout> = tx
            .select(())
            .from(table)
            .r#where((
                is_null(table.deleted_at),
                gte(table.started_at, &from),
                lt(table.started_at, &to),
            ))
            .order_by((asc(table.started_at), asc(table.id)))
            .all()?;
        let measured = rows
            .into_iter()
            // A walk on a planned day isn't its workout.
            .filter(|row| is_strength(&row.activity))
            .filter_map(|row| {
                let at: Timestamp = row.started_at.parse().ok()?;
                let zone = places.at(at);
                let on = at.to_zoned_datetime(zone.clone()).date();
                // The watch's copy of one logged in Train says nothing new, also over midnight.
                let copy = sessions.iter().any(|(_, session)| {
                    session.logged_at.is_none()
                        && session.started_at < row.ended_at
                        && (session.finished_at.as_ref()).is_none_or(|end| *end > row.started_at)
                });
                (!copy).then(|| (on, row, clock::name_of(&zone)))
            })
            .collect();

        let all: Vec<Date> = first
            .series(1.day())
            .take_while(|day| *day <= last)
            .collect();
        let ids: Vec<String> = (all.iter())
            .map(|day| format!("fitness:{}", block_id(*day)))
            .collect();
        let done: Vec<SelectScheduleBlockDone> = tx
            .select(())
            .from(s.schedule_block_done)
            .r#where(in_array(s.schedule_block_done.block_id, ids.clone()))
            .all()?;
        let checked: BTreeSet<Date> = (all.iter().zip(&ids))
            .filter(|(_, id)| done.iter().any(|row| row.block_id == **id))
            .map(|(day, _)| *day)
            .collect();
        let skips: Vec<SelectWorkoutSkip> = tx
            .select(())
            .from(s.workout_skip)
            .r#where((
                gte(s.workout_skip.day, first.to_string()),
                lte(s.workout_skip.day, last.to_string()),
            ))
            .all()?;
        let skipped = skips.into_iter().filter_map(|row| row.day.parse().ok());
        Ok(Self {
            first,
            last,
            today,
            history: history(tx, s)?,
            current: read_plan(tx, s)?.plan.preferred_days,
            places,
            sessions,
            measured,
            settled: checked.iter().copied().chain(skipped).collect(),
            checked,
        })
    }

    fn planned(&self, day: Date) -> bool {
        if day >= self.today {
            return self.current.contains(&weekday(day));
        }
        let date = day.to_string();
        let then = self.history.iter().rfind(|row| row.since <= date);
        then.is_some_and(|row| row.days.contains(&weekday(day))) && self.places.had(day)
    }

    fn trained(&self, day: Date) -> bool {
        self.sessions.iter().any(|(on, _)| *on == day)
            || self.measured.iter().any(|(on, ..)| *on == day)
    }

    /// The planned days gone by that nothing was logged for. Each workout on a day that had none
    /// planned stands for the nearest of them, the earlier one of two.
    fn unlogged(&self) -> Vec<Date> {
        let all = || {
            self.first
                .series(1.day())
                .take_while(|day| *day <= self.last)
        };
        let mut open: Vec<Date> = all()
            .filter(|&day| {
                day < self.today
                    && self.planned(day)
                    && !self.trained(day)
                    && !self.settled.contains(&day)
            })
            .collect();
        for extra in all().filter(|&day| self.trained(day) && !self.planned(day)) {
            let apart = |day: Date| (extra - day).get_days().abs();
            let nearest = (0..open.len())
                .filter(|&at| apart(open[at]) <= MOVED_DAYS)
                .min_by_key(|&at| apart(open[at]));
            if let Some(at) = nearest {
                open.remove(at);
            }
        }
        open
    }
}

// ---- It didn't happen ----

pub(super) async fn skip(State(state): State<Arc<PlanState>>, Path(day): Path<String>) -> Response {
    let day = match day.parse::<Date>() {
        Ok(day) if day < clock::today() => day.to_string(),
        Ok(_) => return field("day", "That day isn't over yet."),
        Err(_) => return field("day", "Use a date like 2026-12-03."),
    };
    let said = state.db.write(move |tx, s| {
        tx.insert(s.workout_skip)
            .values([InsertWorkoutSkip::new(day, now())])
            .on_conflict_do_nothing()
            .execute()
    });
    answer(said.await)
}

pub(super) async fn unskip(
    State(state): State<Arc<PlanState>>,
    Path(day): Path<String>,
) -> Response {
    let taken_back = state.db.write(move |tx, s| {
        tx.delete(s.workout_skip)
            .r#where(eq(s.workout_skip.day, day))
            .execute()
    });
    answer(taken_back.await)
}

fn answer(saved: Result<u64, StorageError>) -> Response {
    match saved {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => unavailable(error),
    }
}

#[cfg(test)]
mod tests;
