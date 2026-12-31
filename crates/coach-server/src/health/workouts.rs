//! Workouts from Apple Health under `/v1/health/workouts`.
//!
//! - `GET /?from=&to=`: those that started in that time, newest first.
//! - `DELETE /{id}` and `POST /{id}/restore`.
//!
//! They stay apart from the sessions logged in Train, which hold the sets. When one covers the
//! same time as a session, `sessionId` names it: that is one workout, recorded twice, so it is
//! shown with the session and not counted again. The link is worked out on each read, so it is
//! right whichever of the two arrives first. The list also has those sessions, so whoever counts
//! workouts has all of them.

use std::cmp::Reverse;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use coach_core::health_import::WorkoutReading;
use coach_core::training::signals::Activity;
use drizzle::core::{
    asc, desc,
    expr::{coalesce, eq, gt, gte, is_not_null, is_null, lt, or},
};
use jiff::{SignedDuration, Timestamp, civil::Date, tz::TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{Imported, invalid, no_store, unavailable};
use crate::clock;
use crate::places::Places;
use crate::plan::running;
use crate::storage::{
    CoachDb, DbResult, InsertHealthSample, InsertHealthWorkout, Schema, SelectHealthSample,
    SelectHealthWorkout, SelectTrainingSet, SelectWorkoutSession, Tx, UpdateHealthWorkout, now,
    nullable, set_nullable, time_text,
};

const LONGEST_RANGE: SignedDuration = SignedDuration::from_hours(400 * 24);

/// A watch that sent nothing for longer may be gone.
const WORN_LATELY: SignedDuration = SignedDuration::from_hours(14 * 24);

pub fn routes(db: CoachDb) -> Router {
    Router::new()
        .route("/", get(list))
        .route("/{id}", delete(remove))
        .route("/{id}/restore", post(restore))
        .with_state(db)
}

// ---- Import ----

/// Stores one workout, known by Apple Health's identifier. A later copy can fill in or correct
/// a measure, but one that arrives without it doesn't erase it. A copy that was on its way when
/// Apple Health said the workout was deleted adds nothing.
pub fn import(tx: &Tx<'_>, s: Schema, reading: WorkoutReading) -> DbResult<Imported> {
    let table = s.health_workout;
    let started_at = time_text(reading.started_at);
    let ended_at = time_text(reading.ended_at);
    let existing: Option<SelectHealthWorkout> = tx
        .select(())
        .from(table)
        .r#where(eq(table.external_id, &reading.id))
        .get()?;
    let Some(row) = existing else {
        if deleted_there(tx, s, &reading.id)? {
            return Ok(Imported::Late);
        }
        tx.insert(table)
            .values([InsertHealthWorkout::new(
                uuid::Uuid::new_v4().to_string(),
                reading.id,
                reading.activity,
                started_at,
                ended_at,
            )
            .with_active_kcal(nullable(reading.active_kcal))
            .with_avg_bpm(nullable(reading.avg_bpm))
            .with_max_bpm(nullable(reading.max_bpm))
            .with_distance_m(nullable(reading.distance_m))
            .with_source_name(nullable(reading.source))])
            .execute()?;
        return Ok(Imported::Added);
    };
    if row.deleted_at.is_some() {
        return Ok(Imported::KeptRemoved);
    }
    let active_kcal = reading.active_kcal.or(row.active_kcal);
    let avg_bpm = reading.avg_bpm.or(row.avg_bpm);
    let max_bpm = reading.max_bpm.or(row.max_bpm);
    let distance_m = reading.distance_m.or(row.distance_m);
    let source_name = reading.source.or_else(|| row.source_name.clone());
    if (
        &reading.activity,
        &started_at,
        &ended_at,
        active_kcal,
        avg_bpm,
        max_bpm,
        distance_m,
        &source_name,
    ) == (
        &row.activity,
        &row.started_at,
        &row.ended_at,
        row.active_kcal,
        row.avg_bpm,
        row.max_bpm,
        row.distance_m,
        &row.source_name,
    ) {
        return Ok(Imported::AlreadyThere);
    }
    tx.update(table)
        .set(
            UpdateHealthWorkout::default()
                .with_activity(reading.activity)
                .with_started_at(started_at)
                .with_ended_at(ended_at)
                .with_active_kcal(set_nullable(active_kcal))
                .with_avg_bpm(set_nullable(avg_bpm))
                .with_max_bpm(set_nullable(max_bpm))
                .with_distance_m(set_nullable(distance_m))
                .with_source_name(set_nullable(source_name))
                .with_updated_at(now()),
        )
        .r#where(eq(table.id, row.id))
        .execute()?;
    Ok(Imported::Updated)
}

/// Takes out a workout that was deleted in Apple Health, and says whether one was showing. A
/// session logged in Train at the same time isn't touched: it only loses what the watch measured.
pub fn forget(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<bool> {
    if deleted_there(tx, s, id)? {
        return Ok(false);
    }
    tx.insert(s.health_sample)
        .values([InsertHealthSample::new(id).with_deleted_at(nullable(Some(now())))])
        .execute()?;
    let table = s.health_workout;
    let row: Option<SelectHealthWorkout> = tx
        .select(())
        .from(table)
        .r#where(eq(table.external_id, id))
        .get()?;
    let Some(row) = row else { return Ok(false) };
    tx.delete(table).r#where(eq(table.id, row.id)).execute()?;
    Ok(row.deleted_at.is_none())
}

fn deleted_there(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<bool> {
    let sample: Option<SelectHealthSample> = tx
        .select(())
        .from(s.health_sample)
        .r#where(eq(s.health_sample.id, id))
        .get()?;
    Ok(sample.is_some_and(|sample| sample.deleted_at.is_some()))
}

// ---- The same workout in Train ----

#[derive(Clone, Copy, Debug)]
struct Span {
    start: Timestamp,
    end: Timestamp,
}

impl Span {
    fn length(self) -> SignedDuration {
        self.end.duration_since(self.start)
    }

    fn overlap(self, other: Self) -> Option<SignedDuration> {
        let start = self.start.max(other.start);
        let end = self.end.min(other.end);
        (start <= end).then(|| end.duration_since(start))
    }
}

struct Session {
    id: String,
    title: String,
    /// Until its last set.
    span: Span,
    /// The parts of it that weren't paused.
    trained: Vec<Span>,
    zone: TimeZone,
}

impl Session {
    fn length(&self) -> SignedDuration {
        let parts = self.trained.iter();
        parts.fold(SignedDuration::ZERO, |sum, part| sum + part.length())
    }

    /// How long both ran, when that is at least half of the shorter one. Back-to-back workouts
    /// that overlap by a minute stay two. A walk in a pause is something else, but a watch that
    /// records strength training through one is still recording this workout.
    fn shared(&self, workout: Span, strength: bool) -> Option<SignedDuration> {
        let (shared, length) = if strength {
            (self.span.overlap(workout)?, self.span.length())
        } else {
            let shared = (self.trained.iter())
                .filter_map(|part| part.overlap(workout))
                .reduce(|sum, part| sum + part)?;
            (shared, self.length())
        };
        (shared * 2 >= length.min(workout.length())).then_some(shared)
    }
}

/// Sessions that could overlap `from..to`, each until its last set. "Finish" may be pressed hours
/// later or not yet, and what happened in between isn't part of it.
fn sessions(tx: &Tx<'_>, s: Schema, from: &str, to: &str) -> DbResult<Vec<Session>> {
    let (table, sets) = (s.workout_session, s.training_set);
    let rows: Vec<SelectWorkoutSession> = tx
        .select(())
        .from(table)
        .r#where((
            is_null(table.deleted_at),
            // Of one logged on a later day only the day is known.
            is_null(table.logged_at),
            or(is_null(table.finished_at), gt(table.finished_at, from)),
            lt(table.started_at, to),
        ))
        .all()?;
    let mut found = Vec::new();
    for row in rows {
        let last: Option<SelectTrainingSet> = tx
            .select(())
            .from(sets)
            .r#where((
                eq(sets.workout_session_id, &row.id),
                is_null(sets.deleted_at),
            ))
            .order_by(desc(coalesce(sets.performed_at, sets.recorded_at)))
            .limit(1)
            .get()?;
        // Sets keep SQLite's own time format, in UTC.
        let last_set = last
            .map(|set| set.performed_at.unwrap_or(set.recorded_at))
            .and_then(|at| format!("{at}Z").parse::<Timestamp>().ok());
        let finished = row.finished_at.as_deref().and_then(|at| at.parse().ok());
        let (Ok(start), Some(end)) = (row.started_at.parse::<Timestamp>(), last_set.or(finished))
        else {
            continue;
        };
        let end = end.max(start);
        let trained = running::trained(&row, &running::pauses(tx, s, &row.id)?, end)
            .into_iter()
            .map(|(start, end)| Span { start, end })
            .collect();
        found.push(Session {
            id: row.id,
            title: row.title,
            zone: clock::zone_of(row.context.zone.as_deref()),
            span: Span { start, end },
            trained,
        });
    }
    Ok(found)
}

/// Words in Apple Health's names for the kind of workout that Train logs.
const STRENGTH: [&str; 3] = ["strength", "core training", "cross training"];

pub(crate) fn is_strength(activity: &str) -> bool {
    let name = activity.to_lowercase();
    STRENGTH.iter().any(|word| name.contains(word))
}

/// The sessions logged on a later day, by the day they are of: that is all that is known.
fn logged_later(tx: &Tx<'_>, s: Schema) -> DbResult<Vec<(String, Date)>> {
    let table = s.workout_session;
    let rows: Vec<SelectWorkoutSession> = tx
        .select(())
        .from(table)
        .r#where((
            is_null(table.deleted_at),
            is_not_null(table.finished_at),
            is_not_null(table.logged_at),
        ))
        .all()?;
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let at = row.started_at.parse().ok()?;
            Some((row.id, clock::day_of(at, row.context.zone.as_deref())))
        })
        .collect())
}

/// The session that shares the most time with it.
fn matching(workout: Span, activity: &str, sessions: &[Session]) -> Option<String> {
    let strength = is_strength(activity);
    sessions
        .iter()
        .filter_map(|session| Some((session.shared(workout, strength)?, &session.id)))
        .max()
        .map(|(_, id)| id.clone())
}

/// What other apps recorded since `from`, oldest first, without the workouts that were logged
/// in Train too.
pub(crate) fn activities(tx: &Tx<'_>, s: Schema, from: Timestamp) -> DbResult<Vec<Activity>> {
    let table = s.health_workout;
    let from = time_text(from);
    let rows: Vec<SelectHealthWorkout> = tx
        .select(())
        .from(table)
        .r#where((is_null(table.deleted_at), gte(table.started_at, &from)))
        .order_by(asc(table.started_at))
        .all()?;
    let until = rows.iter().map(|row| row.ended_at.as_str()).max();
    let sessions = match until {
        Some(until) => sessions(tx, s, &from, until)?,
        None => Vec::new(),
    };
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let span = Span {
                start: row.started_at.parse().ok()?,
                end: row.ended_at.parse().ok()?,
            };
            let logged = matching(span, &row.activity, &sessions).is_some();
            (!logged).then_some(Activity {
                name: row.activity,
                started_at: span.start,
                ended_at: span.end,
            })
        })
        .collect())
}

/// Whether an Apple Watch is worn but has never recorded strength training: outside a workout most
/// of them measure the heart rate only now and then.
pub(crate) fn watch_unused(tx: &Tx<'_>, s: Schema) -> DbResult<bool> {
    let workouts: Vec<SelectHealthWorkout> = tx.select(()).from(s.health_workout).all()?;
    if workouts.iter().any(|row| is_strength(&row.activity)) {
        return Ok(false);
    }
    super::readings::watch_since(tx, s, clock::now() - WORN_LATELY)
}

// ---- Reading ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WorkoutView {
    id: String,
    activity: String,
    started_at: String,
    ended_at: String,
    active_kcal: Option<u32>,
    avg_bpm: Option<u32>,
    max_bpm: Option<u32>,
    distance_m: Option<u32>,
    source_name: Option<String>,
    /// The Train session it covers, when there is one.
    session_id: Option<String>,
}

/// A session logged in Train, until its last set.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionView {
    id: String,
    title: String,
    started_at: String,
    ended_at: String,
    /// Of the time in between, what was no training.
    paused_sec: i64,
}

#[derive(Deserialize)]
struct Range {
    from: String,
    to: String,
}

async fn list(State(db): State<CoachDb>, Query(range): Query<Range>) -> Response {
    let (Ok(from), Ok(to)) = (
        range.from.parse::<Timestamp>(),
        range.to.parse::<Timestamp>(),
    ) else {
        return invalid("Use ISO timestamps for from and to.");
    };
    if to <= from || to.duration_since(from) > LONGEST_RANGE {
        return invalid("Choose a range up to 400 days.");
    }
    let found = db
        .read(move |tx, s| {
            let table = s.health_workout;
            let rows: Vec<SelectHealthWorkout> = tx
                .select(())
                .from(table)
                .r#where((
                    is_null(table.deleted_at),
                    gte(table.started_at, time_text(from)),
                    lt(table.started_at, time_text(to)),
                ))
                .order_by((desc(table.started_at), desc(table.id)))
                .all()?;
            let until = rows.iter().map(|row| row.ended_at.clone()).max();
            let until = until.unwrap_or_default().max(time_text(to));
            let mut sessions = sessions(tx, s, &time_text(from), &until)?;
            let later = logged_later(tx, s)?;
            let places = Places::load(tx, s)?;
            let workouts: Vec<WorkoutView> = rows
                .into_iter()
                .map(|row| {
                    let span = row.started_at.parse().ok().zip(row.ended_at.parse().ok());
                    let session_id = span.and_then(|(start, end): (Timestamp, Timestamp)| {
                        let same_day = || {
                            let on = start.to_zoned_datetime(places.at(start)).date();
                            let mut later = later.iter().filter(|(_, day)| *day == on);
                            let (id, _) = later.next().filter(|_| is_strength(&row.activity))?;
                            Some(id.clone())
                        };
                        matching(Span { start, end }, &row.activity, &sessions).or_else(same_day)
                    });
                    WorkoutView {
                        session_id,
                        id: row.id,
                        activity: row.activity,
                        started_at: places.placed(&row.started_at, None),
                        ended_at: places.placed(&row.ended_at, None),
                        active_kcal: row.active_kcal,
                        avg_bpm: row.avg_bpm,
                        max_bpm: row.max_bpm,
                        distance_m: row.distance_m,
                        source_name: row.source_name,
                    }
                })
                .collect();
            sessions.sort_by_key(|session| Reverse(session.span.start));
            let logged: Vec<SessionView> = sessions
                .into_iter()
                .filter(|session| (from..to).contains(&session.span.start))
                .map(|session| SessionView {
                    paused_sec: (session.span.length() - session.length()).as_secs(),
                    id: session.id,
                    title: session.title,
                    started_at: clock::written(session.span.start, session.zone.clone()),
                    ended_at: clock::written(session.span.end, session.zone),
                })
                .collect();
            Ok(json!({ "workouts": workouts, "sessions": logged }))
        })
        .await;
    match found {
        Ok(found) => (no_store(), Json(found)).into_response(),
        Err(error) => unavailable(error),
    }
}

// ---- Remove and restore ----

async fn set_deleted(db: CoachDb, id: String, deleted: bool) -> Response {
    let changed = db
        .write(move |tx, s| {
            tx.update(s.health_workout)
                .set(
                    UpdateHealthWorkout::default()
                        .with_deleted_at(set_nullable(deleted.then(now)))
                        .with_updated_at(now()),
                )
                .r#where(eq(s.health_workout.id, id))
                .execute()
        })
        .await;
    match changed {
        Ok(0) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "message": "Unknown workout." })),
        )
            .into_response(),
        Ok(_) => (StatusCode::NO_CONTENT, no_store()).into_response(),
        Err(error) => unavailable(error),
    }
}

async fn remove(State(db): State<CoachDb>, Path(id): Path<String>) -> Response {
    set_deleted(db, id, true).await
}

async fn restore(State(db): State<CoachDb>, Path(id): Path<String>) -> Response {
    set_deleted(db, id, false).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(start: &str, end: &str) -> Span {
        let at = |time: &str| format!("2026-12-05T{time}:00Z").parse().unwrap();
        Span {
            start: at(start),
            end: at(end),
        }
    }

    fn session(id: &str, span: Span) -> Session {
        Session {
            id: id.to_owned(),
            title: "Strength".to_owned(),
            zone: TimeZone::UTC,
            span,
            trained: vec![span],
        }
    }

    #[test]
    fn sharing_half_of_the_shorter_one_makes_it_the_same_workout() {
        let session = session("a", span("18:00", "19:00"));
        for (other, same) in [
            (span("18:05", "19:10"), true),
            (span("17:30", "18:30"), true),
            (span("18:20", "18:30"), true),
            (span("17:00", "20:00"), true),
            // One set logged: the session has no length.
            (span("18:30", "18:30"), true),
            (span("18:55", "19:40"), false),
            (span("19:00", "19:30"), false),
            (span("20:00", "21:00"), false),
        ] {
            for strength in [true, false] {
                let shared = session.shared(other, strength);
                assert_eq!(shared.is_some(), same, "{other:?} {strength}");
            }
        }
    }

    #[test]
    fn a_walk_during_a_pause_is_not_the_workout() {
        let mut session = session("a", span("18:00", "20:00"));
        session.trained = vec![span("18:00", "18:30"), span("19:30", "20:00")];
        assert_eq!(session.shared(span("18:35", "19:25"), false), None);
        assert_eq!(
            session.shared(span("18:00", "20:00"), false),
            Some(SignedDuration::from_hours(1))
        );
    }

    #[test]
    fn a_watch_that_records_through_a_pause_is_still_on_this_workout() {
        let mut session = session("a", span("18:00", "20:00"));
        session.trained = vec![span("18:00", "18:30"), span("19:30", "20:00")];
        let through = span("18:20", "19:40");
        assert_eq!(session.shared(through, false), None);
        let sessions = [session];
        for (watch, joins) in [
            (through, true),
            // Started before the first set in Coach, ended after the last.
            (span("17:50", "20:15"), true),
            // Only for the part after the pause.
            (span("19:25", "20:10"), true),
            // Forgotten on the watch until late in the evening.
            (span("18:05", "23:30"), true),
            // The next workout, begun while this one was ending.
            (span("19:55", "20:45"), false),
        ] {
            let found = matching(watch, "Traditional Strength Training", &sessions);
            assert_eq!(found.is_some(), joins, "{watch:?}");
        }
    }

    #[test]
    fn it_joins_the_session_it_shares_most_time_with() {
        let sessions = [
            session("a", span("17:30", "18:20")),
            session("b", span("18:20", "19:00")),
        ];
        let found = matching(span("18:00", "19:00"), "Yoga", &sessions);
        assert_eq!(found.as_deref(), Some("b"));
        assert_eq!(matching(span("20:00", "21:00"), "Yoga", &sessions), None);
    }
}
