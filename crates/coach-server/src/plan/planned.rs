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
//!
//! An evening goes on until the owner sleeps (`awake`). A workout after midnight is the evening's
//! planned one when nothing else was: it is shown when it was done, and leaves the new day's
//! plan open. Until then the evening's workout is still open, not missing.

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
    tz::TimeZone,
};

use super::{Arc, PlanState, field, read_plan, running, sessions, sets, unavailable};
use crate::awake::Awake;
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

pub(crate) fn weekday(day: Date) -> Weekday {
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
    Active { title: String, sets: usize },
    Done(Done),
    Unlogged,
}

/// What the schedule says of a day's workouts, each with its block's id: the one of the evening
/// before, when that was done after midnight, and the one planned for the day.
pub(super) fn became(
    tx: &Tx<'_>,
    s: Schema,
    day: Date,
    today: Date,
) -> DbResult<Vec<(String, Became)>> {
    let days = Days::load(tx, s, day, today)?;
    let late = days.done(tx, s, |workout| {
        workout.on == day && workout.evening.is_some()
    })?;
    let own = days.of_plan(tx, s, day)?;
    let late = late.map(|became| (format!("{day}:late-workout"), became));
    Ok((late.into_iter())
        .chain(own.map(|became| (block_id(day), became)))
        .collect())
}

/// The next day with a workout still to do, today included. `None` when the plan has no days.
pub(super) fn next(tx: &Tx<'_>, s: Schema, today: Date) -> DbResult<Option<Date>> {
    let days = Days::load(tx, s, today, today)?;
    // A week from today is the same weekday again, for when today's is done.
    for day in today.series(1.day()).take(8) {
        if matches!(days.of_plan(tx, s, day)?, Some(Became::Ahead)) {
            return Ok(Some(day));
        }
    }
    Ok(None)
}

/// Workouts of a day that were the planned ones of the evening before, by id.
pub(super) fn of_the_evening_before(
    tx: &Tx<'_>,
    s: Schema,
    day: Date,
) -> DbResult<BTreeSet<String>> {
    let days = Days::load(tx, s, day, clock::today())?;
    Ok((days.sessions.into_iter())
        .filter(|workout| workout.on == day && workout.evening.is_some())
        .map(|workout| workout.row.id)
        .collect())
}

/// How many days ago the last workout was, when it was in this week or the one before.
pub(crate) fn last_workout(tx: &Tx<'_>, s: Schema) -> DbResult<Option<i32>> {
    let today = clock::today();
    let days = Days::load(tx, s, today, today)?;
    let last = (days.workouts().map(|one| one.on))
        .filter(|day| *day <= today)
        .max();
    Ok(last.map(|day| (today - day).get_days()))
}

impl Days {
    /// What became of the workout planned for `day`. `None` when none was planned, and when there
    /// is nothing left to say about it: it moved, or didn't happen.
    fn of_plan(&self, tx: &Tx<'_>, s: Schema, day: Date) -> DbResult<Option<Became>> {
        if !self.planned(day) {
            return Ok(None);
        }
        let done = self.done(tx, s, |workout| {
            workout.on == day && workout.evening.is_none()
        })?;
        if done.is_some() {
            return Ok(done);
        }
        if self.in_the_night_after(day) {
            return Ok(None);
        }
        Ok(if self.is_open(day) {
            Some(Became::Ahead)
        } else if self.settled.contains(&day) {
            // Checked off by hand: the schedule shows it as done.
            self.checked.contains(&day).then_some(Became::Unlogged)
        } else {
            self.unlogged().contains(&day).then_some(Became::Unlogged)
        })
    }

    /// The workouts asked for, as one. `None` when there is none.
    fn done(
        &self,
        tx: &Tx<'_>,
        s: Schema,
        which: impl Fn(&On) -> bool,
    ) -> DbResult<Option<Became>> {
        let (finished, active): (Vec<_>, Vec<_>) = (self.sessions.iter())
            .filter(|workout| which(&workout.when()))
            .map(|workout| &workout.row)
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
            let paused = running::paused_sec(first, &running::pauses(tx, s, &first.id)?);
            let at = at.map(|(at, seconds)| (at, seconds - paused));
            return Ok(Some(Became::Done(Done {
                title: first.title.clone(),
                at: at.map(in_minutes),
                sets: Some(logged(&finished)?),
            })));
        }
        if let Some(first) = active.first() {
            return Ok(Some(Became::Active {
                title: first.title.clone(),
                sets: logged(&active)?,
            }));
        }
        let measured = self.measured.iter().find(|workout| which(&workout.when()));
        Ok(measured.map(|workout| {
            let row = &workout.row;
            Became::Done(Done {
                title: row.activity.clone(),
                at: span(&row.started_at, &row.ended_at, Some(&workout.zone)).map(in_minutes),
                sets: None,
            })
        }))
    }
}

/// When it began, by the clock of the place, and its seconds.
fn span(from: &str, to: &str, zone: Option<&str>) -> Option<(DateTime, i64)> {
    let (from, to): (Timestamp, Timestamp) = (from.parse().ok()?, to.parse().ok()?);
    let at = from.to_zoned_datetime(clock::zone_of(zone)).datetime();
    Some((at, to.duration_since(from).as_secs()))
}

fn in_minutes((at, seconds): (DateTime, i64)) -> (DateTime, i64) {
    (at, ((seconds + 30) / 60).max(1))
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
    /// Earliest first.
    sessions: Vec<Workout<SelectWorkoutSession>>,
    /// Strength workouts that only Apple Health has.
    measured: Vec<Workout<SelectHealthWorkout>>,
    /// The day that isn't over for the owner yet, after midnight.
    evening: Option<Date>,
    checked: BTreeSet<Date>,
    /// Checked off, or it didn't happen.
    settled: BTreeSet<Date>,
}

/// The day a workout was done on, and the evening before when it was that one's planned workout.
#[derive(Clone, Copy)]
struct On {
    on: Date,
    evening: Option<Date>,
}

struct Workout<T> {
    on: Date,
    evening: Option<Date>,
    zone: String,
    row: T,
}

impl<T> Workout<T> {
    fn new(on: Date, zone: &TimeZone, row: T) -> Self {
        Self {
            on,
            evening: None,
            zone: clock::name_of(zone),
            row,
        }
    }

    fn when(&self) -> On {
        On {
            on: self.on,
            evening: self.evening,
        }
    }
}

impl Days {
    fn load(tx: &Tx<'_>, s: Schema, day: Date, today: Date) -> DbResult<Self> {
        let monday = i64::from(day.weekday().to_monday_zero_offset());
        let first = day.saturating_sub((monday + 7).days());
        let last = first.saturating_add(20.days());
        let places = Places::load(tx, s)?;
        let edge = |day: Date, add: SignedDuration| {
            let at = day.to_zoned_datetime(TimeZone::UTC);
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
        let sessions: Vec<Workout<SelectWorkoutSession>> = rows
            .into_iter()
            .filter_map(|row| {
                let at: Timestamp = row.started_at.parse().ok()?;
                let zone = clock::zone_of(row.context.zone.as_deref());
                let on = at.to_zoned_datetime(zone.clone()).date();
                Some(Workout::new(on, &zone, row))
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
                let copy = sessions.iter().any(|Workout { row: session, .. }| {
                    session.logged_at.is_none()
                        && session.started_at < row.ended_at
                        && (session.finished_at.as_ref()).is_none_or(|end| *end > row.started_at)
                });
                (!copy).then(|| Workout::new(on, &zone, row))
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
        let awake = Awake::load(tx, s, first, last)?;
        let mut days = Self {
            first,
            last,
            today,
            history: history(tx, s)?,
            current: read_plan(tx, s)?.plan.preferred_days,
            places,
            sessions,
            measured,
            evening: awake.evening().filter(|day| *day < today),
            settled: checked.iter().copied().chain(skipped).collect(),
            checked,
        };
        days.find_evenings(&awake);
        Ok(days)
    }

    /// Finds the workouts after midnight that were the evening's.
    fn find_evenings(&mut self, awake: &Awake) {
        let evening = |days: &Self, started: &str, zone: &str| {
            let at: Timestamp = started.parse().ok()?;
            let day = awake.evening_of(at, &clock::zone_of(Some(zone)))?;
            let open = days.planned(day) && !days.trained(day) && !days.settled.contains(&day);
            open.then_some(day)
        };
        let sessions: Vec<_> = (self.sessions.iter())
            // The time of one logged on a later day isn't known.
            .map(|one| {
                (one.row.logged_at.is_none())
                    .then(|| evening(self, &one.row.started_at, &one.zone))
                    .flatten()
            })
            .collect();
        let measured: Vec<_> = (self.measured.iter())
            .map(|one| evening(self, &one.row.started_at, &one.zone))
            .collect();
        for (one, evening) in self.sessions.iter_mut().zip(sessions) {
            one.evening = evening;
        }
        for (one, evening) in self.measured.iter_mut().zip(measured) {
            one.evening = evening;
        }
    }

    /// Whether the owner can still do that day's workout on that day.
    fn is_open(&self, day: Date) -> bool {
        day >= self.today || self.evening == Some(day)
    }

    fn workouts(&self) -> impl Iterator<Item = On> {
        let sessions = self.sessions.iter().map(Workout::when);
        sessions.chain(self.measured.iter().map(Workout::when))
    }

    /// Whether the workout planned for a day was done after midnight.
    fn in_the_night_after(&self, day: Date) -> bool {
        self.workouts().any(|workout| workout.evening == Some(day))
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
        (self.workouts()).any(|workout| workout.on == day && workout.evening.is_none())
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
                !self.is_open(day)
                    && self.planned(day)
                    && !self.trained(day)
                    && !self.in_the_night_after(day)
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
