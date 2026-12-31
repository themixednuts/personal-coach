//! The workout while it goes on, under `/v1/fitness/plan/sessions/{id}`. The server keeps all of
//! it, because a locked phone runs nothing.
//!
//! - `POST /pause` and `POST /go-on`. Logging a set goes on too.
//! - `POST /rest {exerciseId?}` starts a rest, `PUT /rest {seconds}` changes how long it is
//!   suggested to be, for that exercise from now on, and `DELETE /rest` ends it.
//! - `POST /touch`: the owner is doing something in the workout.
//!
//! Each answers with the session. A rest never ends by itself. A workout with nothing done for the
//! suggested rest and `TrainingPlan::pause_after_min` pauses by itself: that is worked out from
//! the last thing done whenever it is asked for, so nothing has to run at that moment, and it
//! holds for a workout from before pauses were kept as well.

use std::sync::Arc;

use axum::{
    body::Bytes,
    extract::{Path, State},
    response::Response,
};
use coach_core::glance::Stands;
use coach_core::plan::REST_SECONDS;
use coach_core::sync::EntityType;
use coach_core::training::{
    PlannedExercise, live,
    rounds::{self, Logged, Next},
};
use drizzle::core::{NonEmpty, asc, expr::eq};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::sets::{kind, performed, side};
use super::{PlanState, field, parse_body, read_plan, sessions};
use crate::clock;
use crate::storage::{
    DbResult, InsertWorkoutPause, Schema, SelectTrainingSet, SelectWorkoutPause,
    SelectWorkoutSession, Tx, UpdateWorkoutPause, UpdateWorkoutSession, nullable, set_nullable,
    time_text,
};
use crate::sync::touch;

/// Without a set or a planned exercise to go by.
const USUAL_REST_SEC: u16 = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reason {
    Owner,
    Idle,
    Finished,
}

impl Reason {
    fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Idle => "idle",
            Self::Finished => "finished",
        }
    }
}

fn moment(at: &str) -> Option<Timestamp> {
    at.parse().ok()
}

// ---- What it is doing ----

#[derive(Debug, Clone, Copy)]
struct Paused {
    at: Timestamp,
    by_itself: bool,
}

/// A workout in progress, at one moment.
pub(super) struct Running {
    now: Timestamp,
    paused: Option<Paused>,
    /// When it pauses by itself if nothing more is done.
    pauses_at: Timestamp,
    /// When the owner last did anything.
    last: Timestamp,
    /// When the last set was done, or it began.
    last_set: Timestamp,
    any_set: bool,
    rest: Option<(Timestamp, u16)>,
    next: Option<Next>,
}

pub(super) fn logged(sets: &[SelectTrainingSet]) -> Vec<Logged> {
    sets.iter()
        .map(|set| Logged {
            exercise_id: set.exercise_id.clone(),
            kind: kind(set),
            side: side(set),
        })
        .collect()
}

pub(crate) fn pauses(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Vec<SelectWorkoutPause>> {
    let table = s.workout_pause;
    tx.select(())
        .from(table)
        .r#where(eq(table.workout_session_id, id))
        .order_by((asc(table.started_at), asc(table.id)))
        .all()
}

/// The parts of a workout that were training, until `end`.
pub(crate) fn trained(
    row: &SelectWorkoutSession,
    pauses: &[SelectWorkoutPause],
    end: Timestamp,
) -> Vec<(Timestamp, Timestamp)> {
    let Some(start) = moment(&row.started_at) else {
        return Vec::new();
    };
    let pauses = pauses.iter().filter_map(|pause| {
        let until = pause.ended_at.as_deref().map_or(Some(end), moment)?;
        Some((moment(&pause.started_at)?, until))
    });
    live::trained(start, end.max(start), pauses)
}

/// The seconds of a workout that are in finished pauses, or in any once it is over.
pub(super) fn paused_sec(row: &SelectWorkoutSession, pauses: &[SelectWorkoutPause]) -> i64 {
    let end = row.finished_at.as_deref().and_then(moment);
    let closed: Vec<SelectWorkoutPause> = pauses
        .iter()
        .filter(|pause| end.is_some() || pause.ended_at.is_some())
        .cloned()
        .collect();
    let (Some(start), end) = (moment(&row.started_at), end.unwrap_or_else(clock::now)) else {
        return 0;
    };
    let all = end.max(start).duration_since(start);
    (all - live::length(&trained(row, &closed, end))).as_secs()
}

/// `sets` are its own, in the order they were done.
pub(super) fn state(
    tx: &Tx<'_>,
    s: Schema,
    row: &SelectWorkoutSession,
    exercises: &[PlannedExercise],
    sets: &[SelectTrainingSet],
    pauses: &[SelectWorkoutPause],
) -> DbResult<Running> {
    let now = clock::now();
    let started = moment(&row.started_at).unwrap_or(now);
    // A set's time has no fraction of a second, so one logged at once reads as before the start.
    let last_set = sets.iter().filter_map(performed).max();
    let since = |at: Option<&str>| at.and_then(moment);
    let resumed = pauses
        .iter()
        .filter_map(|one| since(one.ended_at.as_deref()));
    let last = resumed
        .chain(last_set)
        .chain(since(row.touched_at.as_deref()))
        .fold(started, Timestamp::max);
    let logged = logged(sets);
    let rest_sec = row
        .rest_sec
        .or_else(|| {
            let last = sets.last()?;
            let of = exercises
                .iter()
                .find(|one| one.exercise_id == last.exercise_id);
            of.map(|one| one.rest_sec)
        })
        .or_else(|| exercises.iter().map(|one| one.rest_sec).max())
        .unwrap_or(USUAL_REST_SEC);
    let warm_up = match last_set {
        Some(_) => 0,
        None => live::warm_up_sec(
            row.workout["minutes"].as_u64().unwrap_or_default() as u16,
            row.workout["includeWarmup"] == true,
        ),
    };
    let pauses_at = live::pauses_at(
        last,
        u32::from(rest_sec) + warm_up,
        read_plan(tx, s)?.plan.pause_after_min,
    );
    let by_hand = pauses.iter().find(|pause| pause.ended_at.is_none());
    let paused = match by_hand {
        Some(pause) => Some(Paused {
            at: moment(&pause.started_at).unwrap_or(now),
            by_itself: pause.reason == Reason::Idle.as_str(),
        }),
        None => (now >= pauses_at).then_some(Paused {
            at: pauses_at,
            by_itself: true,
        }),
    };
    Ok(Running {
        now,
        paused,
        pauses_at,
        last,
        last_set: last_set.map_or(started, |at| at.max(started)),
        any_set: last_set.is_some(),
        rest: since(row.rest_started_at.as_deref())
            .filter(|_| paused.is_none())
            .map(|at| (at, rest_sec)),
        next: rounds::next(exercises, &logged),
    })
}

/// How the workout stands, by the clock of the place it is in.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Live {
    pause: Option<PauseView>,
    /// When it pauses by itself if nothing more is done.
    pauses_at: String,
    rest: Option<RestView>,
    /// Null before the first.
    last_set_at: Option<String>,
    /// Null once every planned set is done.
    next: Option<Next>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PauseView {
    at: String,
    by_itself: bool,
    /// It paused so long ago that it is probably over.
    left: bool,
    /// How long nothing had been done then. Null when the owner paused it.
    idle_sec: Option<i64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RestView {
    started_at: String,
    /// Suggested, never an end.
    seconds: u16,
}

impl Running {
    pub(super) fn view(self, zone: Option<&str>) -> Live {
        let placed = |at: Timestamp| clock::written(at, clock::zone_of(zone));
        Live {
            pause: self.paused.map(|pause| PauseView {
                at: placed(pause.at),
                by_itself: pause.by_itself,
                left: live::is_left(pause.at, self.now),
                idle_sec: (pause.by_itself)
                    .then(|| pause.at.duration_since(self.last).as_secs().max(0)),
            }),
            pauses_at: placed(self.pauses_at),
            rest: self.rest.map(|(at, seconds)| RestView {
                started_at: placed(at),
                seconds,
            }),
            last_set_at: self.any_set.then(|| placed(self.last_set)),
            next: self.next,
        }
    }
}

/// What the owner may be told about a workout in progress while they look elsewhere (`push`).
pub(crate) struct Notice {
    pub kind: NoticeKind,
    /// When the rest began, or when the owner last did something before the pause.
    pub since: Timestamp,
    /// When there is something to tell, which may be to come.
    pub at: Timestamp,
    /// Null once every planned set is done.
    pub next: Option<Next>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NoticeKind {
    /// The suggested rest is over.
    Rest,
    /// It pauses by itself.
    Pause,
}

/// The rest that has a suggested end, and the pause that comes by itself. A pause by the owner is
/// no news to them.
pub(crate) fn notices(tx: &Tx<'_>, s: Schema) -> DbResult<Vec<Notice>> {
    let Some(row) = sessions::active(tx, s)?.filter(Open::goes_on) else {
        return Ok(Vec::new());
    };
    let state = Open::load(tx, s, row)?.state(tx, s)?;
    let rest = state.rest.map(|(since, seconds)| Notice {
        kind: NoticeKind::Rest,
        since,
        at: since + jiff::SignedDuration::from_secs(seconds.into()),
        next: state.next.clone(),
    });
    let by_hand = state.paused.is_some_and(|pause| !pause.by_itself);
    let pause = (!by_hand).then(|| Notice {
        kind: NoticeKind::Pause,
        since: state.last,
        at: state.paused.map_or(state.pauses_at, |pause| pause.at),
        next: state.next.clone(),
    });
    Ok(rest.into_iter().chain(pause).collect())
}

/// How the workout in progress stands, for a screen outside the app (`live_timer`).
pub(crate) struct Standing {
    pub workout: String,
    /// When it would have begun without its finished pauses.
    pub began: Timestamp,
    /// When the last set was done, or it began, or it went on after a pause.
    pub since: Timestamp,
    pub paused: Option<Timestamp>,
    /// When a rest began that is still on, and how long it is suggested to be.
    pub rest: Option<(Timestamp, u16)>,
    /// Null once every planned set is done.
    pub next: Option<Next>,
    /// When it changes by itself if nothing more is done: it pauses, or was probably left.
    pub changes_at: Timestamp,
}

/// None without one, and for one that was probably left.
pub(crate) fn standing(tx: &Tx<'_>, s: Schema) -> DbResult<Option<Standing>> {
    let Some(row) = sessions::active(tx, s)?.filter(Open::goes_on) else {
        return Ok(None);
    };
    let open = Open::load(tx, s, row)?;
    let state = open.state(tx, s)?;
    let paused = state.paused.map(|pause| pause.at);
    if paused.is_some_and(|at| live::is_left(at, state.now)) {
        return Ok(None);
    }
    let went_on = open.pauses.iter().filter_map(|one| one.ended_at.as_deref());
    let went_on = went_on.filter_map(moment).max();
    let started = moment(&open.row.started_at).unwrap_or(state.now);
    let away = paused_sec(&open.row, &open.pauses);
    Ok(Some(Standing {
        workout: open.row.id,
        began: started + jiff::SignedDuration::from_secs(away),
        since: went_on.map_or(state.last_set, |at| at.max(state.last_set)),
        paused,
        rest: state.rest,
        next: state.next,
        changes_at: paused.map_or(state.pauses_at, live::left_after),
    }))
}

/// Whether it goes on, for a screen that is seldom drawn. `None` for one that is over, or that is
/// logged on a later day.
pub(super) fn stands(
    tx: &Tx<'_>,
    s: Schema,
    row: &SelectWorkoutSession,
) -> DbResult<Option<Stands>> {
    if !Open::goes_on(row) {
        return Ok(None);
    }
    let zone = clock::zone_of(row.context.zone.as_deref());
    let started = moment(&row.started_at);
    let state = Open::load(tx, s, row.clone())?.state(tx, s)?;
    let written = |at: Timestamp| clock::written(at, zone.clone());
    Ok(Some(match state.paused {
        Some(pause) if live::is_left(pause.at, state.now) => Stands::Left {
            since: written(pause.at),
        },
        Some(pause) => Stands::Paused {
            since: written(pause.at),
        },
        None => Stands::Going {
            since: written(started.unwrap_or(state.now)),
        },
    }))
}

// ---- Changes ----

/// A workout in progress with all that `state` needs.
pub(super) struct Open {
    pub row: SelectWorkoutSession,
    pub exercises: Vec<PlannedExercise>,
    pub sets: Vec<SelectTrainingSet>,
    pub pauses: Vec<SelectWorkoutPause>,
}

impl Open {
    pub(super) fn load(tx: &Tx<'_>, s: Schema, row: SelectWorkoutSession) -> DbResult<Self> {
        Ok(Self {
            exercises: sessions::planned(&row),
            sets: sessions::session_sets(tx, s, &row.id)?,
            pauses: pauses(tx, s, &row.id)?,
            row,
        })
    }

    pub(super) fn state(&self, tx: &Tx<'_>, s: Schema) -> DbResult<Running> {
        state(tx, s, &self.row, &self.exercises, &self.sets, &self.pauses)
    }

    /// How it stands. None for one that is over.
    pub(super) fn live(&self, tx: &Tx<'_>, s: Schema) -> DbResult<Option<Live>> {
        if !Self::goes_on(&self.row) {
            return Ok(None);
        }
        let zone = self.row.context.zone.as_deref();
        Ok(Some(self.state(tx, s)?.view(zone)))
    }

    /// Whether it is one that goes on now: not finished, and not logged on a later day.
    pub(super) fn goes_on(row: &SelectWorkoutSession) -> bool {
        row.finished_at.is_none() && row.logged_at.is_none()
    }

    /// The owner did something: a pause is over, and the time until the next one starts again.
    pub(super) fn go_on(&self, tx: &Tx<'_>, s: Schema) -> DbResult<()> {
        let state = self.state(tx, s)?;
        let now = state.now;
        if let Some(paused) = state.paused {
            self.end_pause(tx, s, paused, now)?;
        }
        let touched = self.row.touched_at.as_deref().and_then(moment);
        // One that waited to be sent doesn't take the time back.
        let latest = touched.map_or(now, |touched| touched.max(now));
        // The rest before a pause was over long before.
        let rest = self.row.rest_started_at.clone();
        let rest = rest.filter(|_| state.paused.is_none());
        self.update(
            tx,
            s,
            UpdateWorkoutSession::default()
                .with_touched_at(time_text(latest))
                .with_rest_started_at(set_nullable(rest)),
        )
    }

    fn end_pause(&self, tx: &Tx<'_>, s: Schema, paused: Paused, now: Timestamp) -> DbResult<()> {
        let table = s.workout_pause;
        let kept = self.pauses.iter().find(|pause| pause.ended_at.is_none());
        match kept {
            // Something done before it, that was sent late.
            Some(pause) if now <= paused.at => {
                tx.delete(table).r#where(eq(table.id, pause.id)).execute()?;
            }
            Some(pause) => {
                tx.update(table)
                    .set(UpdateWorkoutPause::default().with_ended_at(time_text(now)))
                    .r#where(eq(table.id, pause.id))
                    .execute()?;
            }
            None => self.add_pause(tx, s, paused.at, Some(now), Reason::Idle)?,
        }
        Ok(())
    }

    fn add_pause(
        &self,
        tx: &Tx<'_>,
        s: Schema,
        from: Timestamp,
        to: Option<Timestamp>,
        reason: Reason,
    ) -> DbResult<()> {
        tx.insert(s.workout_pause)
            .values([
                InsertWorkoutPause::new(&self.row.id, time_text(from), reason.as_str())
                    .with_ended_at(nullable(to.map(time_text))),
            ])
            .execute()?;
        Ok(())
    }

    fn update(
        &self,
        tx: &Tx<'_>,
        s: Schema,
        values: UpdateWorkoutSession<'_, NonEmpty>,
    ) -> DbResult<()> {
        tx.update(s.workout_session)
            .set(values)
            .r#where(eq(s.workout_session.id, &self.row.id))
            .execute()?;
        touch(tx, s, EntityType::WorkoutSession, &self.row.id)
    }

    fn pause(&self, tx: &Tx<'_>, s: Schema) -> DbResult<()> {
        let state = self.state(tx, s)?;
        if state.paused.is_some() {
            return Ok(());
        }
        self.add_pause(tx, s, state.now, None, Reason::Owner)?;
        self.end_rest(tx, s)
    }

    fn rest(&self, tx: &Tx<'_>, s: Schema, seconds: Option<u16>) -> DbResult<()> {
        let now = seconds.map(|_| time_text(clock::now()));
        self.update(
            tx,
            s,
            UpdateWorkoutSession::default()
                .with_rest_started_at(set_nullable(now))
                .with_rest_sec(set_nullable(seconds.or(self.row.rest_sec))),
        )
    }

    /// After sets were logged: the rest before it is over, and the next begins when it comes.
    pub(super) fn after_sets(&self, tx: &Tx<'_>, s: Schema) -> DbResult<()> {
        let rest = rounds::rest_after(&self.exercises, &logged(&self.sets));
        self.rest(tx, s, rest)
    }

    pub(super) fn end_rest(&self, tx: &Tx<'_>, s: Schema) -> DbResult<()> {
        self.rest(tx, s, None)
    }

    /// When it ended, for one that is finished now: at its last set when it is paused, or when it
    /// only went on again after it was left, because nothing was done after that.
    pub(super) fn finish(&self, tx: &Tx<'_>, s: Schema) -> DbResult<Timestamp> {
        let state = self.state(tx, s)?;
        let left_since = self.pauses.iter().any(|pause| {
            let times = moment(&pause.started_at).zip(pause.ended_at.as_deref().and_then(moment));
            times.is_some_and(|(from, to)| to > state.last_set && live::is_left(from, to))
        });
        let end = if state.paused.is_some() || left_since {
            state.last_set
        } else {
            state.now
        };
        let table = s.workout_pause;
        for pause in &self.pauses {
            if moment(&pause.started_at).is_none_or(|at| at >= end) {
                tx.delete(table).r#where(eq(table.id, pause.id)).execute()?;
            }
        }
        Ok(end)
    }

    /// Back in progress: the time since it was finished was no training.
    pub(super) fn reopen(&self, tx: &Tx<'_>, s: Schema) -> DbResult<()> {
        let now = clock::now();
        let finished = self.row.finished_at.as_deref().and_then(moment);
        if let Some(finished) = finished.filter(|at| *at < now && self.row.logged_at.is_none()) {
            self.add_pause(tx, s, finished, Some(now), Reason::Finished)?;
        }
        Ok(())
    }
}

/// Before the owner changes when workouts pause: one that is paused by now stays so.
pub(super) fn keep_pause(tx: &Tx<'_>, s: Schema) -> DbResult<()> {
    let Some(row) = sessions::active(tx, s)?.filter(Open::goes_on) else {
        return Ok(());
    };
    let open = Open::load(tx, s, row)?;
    let kept = open.pauses.iter().any(|pause| pause.ended_at.is_none());
    match open.state(tx, s)?.paused {
        Some(paused) if !kept => {
            open.add_pause(tx, s, paused.at, None, Reason::Idle)?;
            touch(tx, s, EntityType::WorkoutSession, &open.row.id)
        }
        _ => Ok(()),
    }
}

// ---- Requests ----

/// One change to a workout in progress. Finished ones, and ones logged on a later day, have no
/// clock: nothing happens.
async fn change(
    state: Arc<PlanState>,
    id: String,
    change: impl FnOnce(&Tx<'_>, Schema, Open) -> DbResult<Result<(), Response>> + Send + 'static,
) -> Response {
    sessions::change(
        state,
        id,
        move |tx, s, row| {
            if row.deleted_at.is_some() || !Open::goes_on(&row) {
                return Ok(Ok(()));
            }
            change(tx, s, Open::load(tx, s, row)?)
        },
        |_| false,
    )
    .await
}

pub(super) async fn pause(State(state): State<Arc<PlanState>>, Path(id): Path<String>) -> Response {
    change(state, id, |tx, s, open| open.pause(tx, s).map(Ok)).await
}

pub(super) async fn go_on(State(state): State<Arc<PlanState>>, Path(id): Path<String>) -> Response {
    change(state, id, |tx, s, open| open.go_on(tx, s).map(Ok)).await
}

/// Only going on ends a pause, not a look at the workout.
pub(super) async fn touched(
    State(state): State<Arc<PlanState>>,
    Path(id): Path<String>,
) -> Response {
    change(state, id, |tx, s, open| {
        if open.state(tx, s)?.paused.is_none() {
            open.go_on(tx, s)?;
        }
        Ok(Ok(()))
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RestBody {
    #[serde(default)]
    exercise_id: Option<String>,
}

pub(super) async fn start_rest(
    State(state): State<Arc<PlanState>>,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let body: RestBody = match parse_body(&body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    change(state, id, move |tx, s, open| {
        let of = |id: &str| open.exercises.iter().find(|one| one.exercise_id == id);
        let last = open.sets.last().map(|set| set.exercise_id.as_str());
        let rest = body.exercise_id.as_deref().or(last).and_then(of);
        let seconds = rest.map_or(USUAL_REST_SEC, |one| one.rest_sec);
        open.go_on(tx, s)?;
        open.rest(tx, s, Some(seconds)).map(Ok)
    })
    .await
}

pub(super) async fn end_rest(
    State(state): State<Arc<PlanState>>,
    Path(id): Path<String>,
) -> Response {
    change(state, id, |tx, s, open| {
        open.go_on(tx, s)?;
        open.end_rest(tx, s).map(Ok)
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Length {
    seconds: u16,
}

pub(super) async fn change_rest(
    State(state): State<Arc<PlanState>>,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let Length { seconds } = match parse_body(&body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    if !REST_SECONDS.contains(&seconds) {
        return field("seconds", "Choose a rest from 10 to 600 seconds.");
    }
    change(state, id, move |tx, s, open| {
        open.go_on(tx, s)?;
        let mut exercises = open.exercises.clone();
        if let Some(last) = open.sets.last() {
            rounds::set_rest(&mut exercises, &last.exercise_id, seconds);
        }
        let mut workout = open.row.workout.clone();
        workout["exercises"] = serde_json::to_value(&exercises)?;
        let version = open.row.version + 1;
        open.update(
            tx,
            s,
            UpdateWorkoutSession::default()
                .with_rest_sec(seconds)
                .with_workout(workout)
                .with_version(version),
        )
        .map(Ok)
    })
    .await
}

#[cfg(test)]
mod tests;
