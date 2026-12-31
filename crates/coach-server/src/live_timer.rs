//! The running workout on the lock screen, under `/v1/live-timer` (owner only): a Live Activity
//! with a clock that the phone counts itself. Another app shows it, which the owner connects with
//! a key from it (`relay`, `pushward`).
//!
//! - `GET /`: how it stands, or null before a key was given.
//! - `PUT / {key, origin}`: connects that app and turns it on.
//! - `PUT /on {on}`: turns it on or off and keeps the key.
//! - `DELETE /`: takes it off the lock screen and forgets the key.
//!
//! It is sent in the background, from what the workout is by then: nothing the owner does waits
//! for it, and one that failed is tried again only while it still matters. The free updates of a
//! month are few, so one is sent only when the lock screen would else be wrong. When they run low
//! it shows just how long the workout has gone on, which hardly needs any.

use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{State, rejection::JsonRejection},
    http::StatusCode,
    middleware::from_fn,
    response::{IntoResponse, Response},
    routing::{get, put},
};
use coach_core::training::rounds::Next;
use drizzle::core::NonEmpty;
use jiff::{SignedDuration, Timestamp, ToSpan, civil::Date, tz::TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::task::spawn_blocking;

mod pushward;
mod relay;
#[cfg(test)]
mod tests;

use crate::auth::owner_only;
use crate::clock;
use crate::plan::{Standing, standing};
use crate::push::{self, is_origin};
use crate::storage::{
    CoachDb, DbResult, InsertLiveTimer, Schema, SelectLiveTimer, StorageError, Tx, UpdateLiveTimer,
    now, nullable, set_nullable,
};
use crate::vault::{KeySource, Purpose};
pub use pushward::PushWard;
use relay::{Card, Relay, Trouble, Usage};

/// Changes that come right after each other are one: a set, its correction and the rest after it.
const SETTLE: Duration = Duration::from_secs(2);
/// As in `push`: a computer that slept would else wake too late.
const LOOK: Duration = Duration::from_secs(30);
const RETRY: Duration = Duration::from_secs(5);
const LONGEST_RETRY: Duration = Duration::from_mins(5);
/// The app takes it off after this long without an update. Longer than a paused workout stays
/// (an hour), so that only happens when this computer is off.
const SILENCE: SignedDuration = SignedDuration::from_mins(75);
/// Sent again before that, when a workout goes on so long without a change.
const REFRESH: SignedDuration = SignedDuration::from_mins(65);
/// With this many updates left it shows only the workout's time. That takes about three a workout,
/// so it lasts for ten more.
const SPARE: i64 = 30;
/// It isn't started with fewer.
const FEWEST: i64 = 3;

#[derive(Clone)]
pub struct LiveTimer(Arc<Inner>);

struct Inner {
    db: CoachDb,
    key: KeySource,
    relay: Arc<dyn Relay>,
    /// One at a time: what is sent and what is noted as sent belong together.
    turn: tokio::sync::Mutex<()>,
    retry: Mutex<Option<Retry>>,
}

#[derive(Clone, Copy)]
struct Retry {
    after: Timestamp,
    wait: Duration,
}

// ---- What it shows ----

/// What is on the lock screen, as far as it decides whether that is still right.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Shown {
    workout: String,
    paused: bool,
    clock: Clock,
    sent_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
enum Clock {
    /// Since the last set, with what comes next.
    Round {
        round: Option<Round>,
        since: Timestamp,
        rest: Option<u16>,
    },
    /// Since the workout began.
    Workout,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Round {
    number: usize,
    of: usize,
    names: BTreeSet<String>,
}

impl Round {
    fn of(next: &Next) -> Self {
        Self {
            number: next.round,
            of: next.rounds,
            names: next.names.iter().cloned().collect(),
        }
    }

    /// The same one, or what is left of it after one of its moves was logged.
    fn covers(&self, later: &Self) -> bool {
        (self.number, self.of) == (later.number, later.of) && later.names.is_subset(&self.names)
    }
}

impl Shown {
    fn new(standing: &Standing, simple: bool) -> Self {
        let clock = if simple {
            Clock::Workout
        } else {
            Clock::Round {
                round: standing.next.as_ref().map(Round::of),
                since: standing.rest.map_or(standing.since, |(at, _)| at),
                rest: standing.rest.map(|(_, seconds)| seconds),
            }
        };
        Self {
            workout: standing.workout.clone(),
            paused: standing.paused.is_some(),
            clock,
            sent_at: clock::received(),
        }
    }

    /// Whether the lock screen still tells the truth when the workout is at `now`. Its clock runs
    /// since the last set, so Ready changes nothing on it.
    fn is_right(&self, now: &Self) -> bool {
        let same = self.workout == now.workout && self.paused == now.paused;
        let clock = match (&self.clock, &now.clock) {
            (Clock::Workout, Clock::Workout) => true,
            (Clock::Round { .. }, Clock::Round { .. }) if self.paused => true,
            (
                Clock::Round { round, since, rest },
                Clock::Round {
                    round: next,
                    since: starts,
                    rest: suggested,
                },
            ) => {
                let same_round = match (round, next) {
                    (Some(round), Some(next)) => round.covers(next),
                    (None, None) => true,
                    _ => false,
                };
                same_round && (suggested.is_none() || (since, rest) == (starts, suggested))
            }
            _ => false,
        };
        same && clock && now.sent_at.duration_since(self.sent_at) < REFRESH
    }
}

fn card(standing: &Standing, simple: bool, origin: &str) -> Card {
    let next = standing.next.as_ref().filter(|_| !simple);
    let title = match next {
        _ if standing.paused.is_some() => "Paused".to_owned(),
        _ if simple => "Workout".to_owned(),
        None => "All sets done".to_owned(),
        Some(next) => {
            let what = if next.superset { "Round" } else { "Set" };
            format!("{what} {} of {}", next.round, next.rounds)
        }
    };
    let since = if simple {
        standing.began
    } else {
        standing.rest.map_or(standing.since, |(at, _)| at)
    };
    Card {
        title,
        line: next.map(|next| next.names.join(" + ")),
        since,
        goal: standing.rest.filter(|_| !simple).map(|(_, rest)| rest),
        paused: standing.paused.is_some(),
        opens: format!("{origin}/train/workout"),
    }
}

// ---- The month's updates ----

/// The app counts in UTC months.
fn month() -> Date {
    let today = clock::received().to_zoned_datetime(TimeZone::UTC).date();
    today.first_of_month()
}

fn month_text() -> String {
    month().strftime("%Y-%m").to_string()
}

fn used(row: &SelectLiveTimer) -> i64 {
    if row.month == month_text() {
        row.used
    } else {
        0
    }
}

fn left(row: &SelectLiveTimer) -> i64 {
    row.monthly_limit
        .map_or(i64::MAX, |limit| (limit - used(row)).max(0))
}

// ---- Storage ----

fn load(tx: &Tx<'_>, s: Schema) -> DbResult<Option<SelectLiveTimer>> {
    tx.select(()).from(s.live_timer).get()
}

type Update = UpdateLiveTimer<'static, NonEmpty>;

fn update(tx: &Tx<'_>, s: Schema, values: Update) -> DbResult<u64> {
    tx.update(s.live_timer).set(values).r#where(true).execute()
}

/// The browsers get notifications instead (`push`).
pub(crate) fn turn_off(tx: &Tx<'_>, s: Schema) -> DbResult<u64> {
    update(tx, s, UpdateLiveTimer::default().with_is_on(false))
}

impl LiveTimer {
    pub fn new(db: CoachDb, key: KeySource, relay: Arc<dyn Relay>) -> Self {
        Self(Arc::new(Inner {
            db,
            key,
            relay,
            turn: tokio::sync::Mutex::default(),
            retry: Mutex::default(),
        }))
    }

    /// Keeps the lock screen right for as long as the server runs, and takes off what one before
    /// it left there.
    pub fn spawn(&self) {
        let timer = self.clone();
        let mut changes = timer.0.db.changes();
        tokio::spawn(async move {
            loop {
                let wait = match timer.look().await {
                    Ok(Some(next)) => until(next).min(LOOK),
                    // Nothing to do until something changes.
                    Ok(None) => Duration::MAX,
                    Err(_) => {
                        eprintln!("Live timer: the database didn't answer.");
                        RETRY
                    }
                };
                tokio::select! {
                    _ = changes.changed() => tokio::time::sleep(SETTLE).await,
                    () = tokio::time::sleep(wait) => {}
                }
                changes.mark_unchanged();
            }
        });
    }

    /// Makes the lock screen right, and answers when to look again.
    async fn look(&self) -> Result<Option<Timestamp>, StorageError> {
        let _turn = self.0.turn.lock().await;
        let Some((row, standing)) = self.stands().await? else {
            return Ok(None);
        };
        if !row.is_up && standing.is_none() || row.problem.as_deref() == Some("refused") {
            return Ok(None);
        }
        let retry = *self.0.retry.lock().expect("no panic while it is held");
        if let Some(retry) = retry.filter(|retry| retry.after > clock::received()) {
            return Ok(Some(retry.after));
        }
        let Some(key) = self.key_of(&row) else {
            self.keep(UpdateLiveTimer::default().with_problem("refused"))
                .await?;
            return Ok(None);
        };
        let Some(standing) = standing else {
            return self.end(key).await;
        };
        let changes_at = standing.changes_at;
        let next = match (row.is_up, left(&row)) {
            // An empty month: better nothing than a clock that is wrong.
            (true, 0) => return self.end(key).await,
            (true, left) => self.show(key, &row, &standing, left <= SPARE).await?,
            // It starts when the owner goes on.
            (false, _) if standing.paused.is_some() => None,
            (false, _) => self.start(key, row, &standing).await?,
        };
        Ok(Some(next.map_or(changes_at, |next| next.min(changes_at))))
    }

    async fn stands(&self) -> Result<Option<(SelectLiveTimer, Option<Standing>)>, StorageError> {
        self.0
            .db
            .read(|tx, s| {
                let Some(row) = load(tx, s)? else {
                    return Ok(None);
                };
                let standing = if row.is_on { standing(tx, s)? } else { None };
                Ok(Some((row, standing)))
            })
            .await
    }

    fn key_of(&self, row: &SelectLiveTimer) -> Option<String> {
        let vault = self.0.key.vault(false).ok()??;
        vault.open(Purpose::LiveTimerKey, &row.key_sealed)
    }

    async fn keep(&self, values: Update) -> Result<(), StorageError> {
        let kept = self.0.db.write(move |tx, s| update(tx, s, values)).await;
        kept.map(drop)
    }

    async fn ask<T: Send + 'static>(
        &self,
        ask: impl FnOnce(&dyn Relay) -> Result<T, Trouble> + Send + 'static,
    ) -> Result<T, Trouble> {
        let relay = self.0.relay.clone();
        let answer = spawn_blocking(move || ask(&*relay)).await;
        answer.unwrap_or_else(|_| {
            Err(Trouble::Failed {
                why: "sending it stopped".to_owned(),
                maybe_sent: true,
                wait: None,
            })
        })
    }

    async fn start(
        &self,
        key: String,
        mut row: SelectLiveTimer,
        standing: &Standing,
    ) -> Result<Option<Timestamp>, StorageError> {
        // The app's own count is the true one: others may use up its updates too.
        let asked = key.clone();
        match self.ask(move |relay| relay.usage(&asked)).await {
            Ok(usage) => {
                self.keep(counted(usage)).await?;
                row.month = month_text();
                row.used = usage.used;
                row.monthly_limit = usage.limit;
            }
            Err(trouble) => return self.failed(&row, trouble).await,
        }
        let left = left(&row);
        if left < FEWEST {
            return Ok(None);
        }
        self.keep(
            UpdateLiveTimer::default()
                .with_is_up(true)
                .with_shown(set_nullable(None::<serde_json::Value>)),
        )
        .await?;
        self.show(key, &row, standing, left <= SPARE).await
    }

    async fn show(
        &self,
        key: String,
        row: &SelectLiveTimer,
        standing: &Standing,
        simple: bool,
    ) -> Result<Option<Timestamp>, StorageError> {
        let next = Shown::new(standing, simple);
        let shown = row.shown.clone().filter(|_| row.is_up);
        let shown: Option<Shown> = shown.and_then(|shown| serde_json::from_value(shown).ok());
        if let Some(shown) = shown.as_ref().filter(|shown| shown.is_right(&next)) {
            return Ok(Some(shown.sent_at + REFRESH));
        }
        let card = card(standing, simple, &row.origin);
        let is_there = shown.is_some();
        let sent = self.ask(move |relay| {
            if is_there {
                relay.show(&key, &card)
            } else {
                relay.start(&key, &card, SILENCE.unsigned_abs())
            }
        });
        match sent.await {
            Ok(()) => {
                *self.0.retry.lock().expect("no panic while it is held") = None;
                let shown = serde_json::to_value(&next).expect("plain data");
                self.keep(
                    counted_up(row)
                        .with_shown(shown)
                        .with_last_sent_at(now())
                        .with_problem(set_nullable(None::<String>)),
                )
                .await?;
                Ok(Some(next.sent_at + REFRESH))
            }
            Err(trouble) => self.failed(row, trouble).await,
        }
    }

    async fn end(&self, key: String) -> Result<Option<Timestamp>, StorageError> {
        match self.ask(move |relay| relay.end(&key)).await {
            Ok(()) => {
                *self.0.retry.lock().expect("no panic while it is held") = None;
                self.keep(off_screen()).await?;
                Ok(None)
            }
            Err(trouble) => {
                let row = self.stands().await?;
                match row {
                    Some((row, _)) => self.failed(&row, trouble).await,
                    None => Ok(None),
                }
            }
        }
    }

    /// Notes why, and answers when to try again.
    async fn failed(
        &self,
        row: &SelectLiveTimer,
        trouble: Trouble,
    ) -> Result<Option<Timestamp>, StorageError> {
        let (why, maybe_sent, wait) = match trouble {
            Trouble::Refused => {
                eprintln!("Live timer: its key was refused.");
                self.keep(UpdateLiveTimer::default().with_problem("refused"))
                    .await?;
                return Ok(None);
            }
            Trouble::UsedUp => {
                let limit = row.monthly_limit.unwrap_or(0);
                self.keep(
                    UpdateLiveTimer::default()
                        .with_month(month_text())
                        .with_used(limit)
                        .with_monthly_limit(limit),
                )
                .await?;
                return Ok(Some(clock::received()));
            }
            Trouble::Gone => {
                self.keep(off_screen()).await?;
                return Ok(Some(clock::received()));
            }
            Trouble::Failed {
                why,
                maybe_sent,
                wait,
            } => (why, maybe_sent, wait),
        };
        eprintln!("Live timer: an update wasn't taken: {why}.");
        let after = {
            let mut retry = self.0.retry.lock().expect("no panic while it is held");
            let next = retry.map_or(RETRY, |last| (last.wait * 3).min(LONGEST_RETRY));
            let wait = wait.unwrap_or(next).clamp(next, LONGEST_RETRY.max(next));
            let after = clock::received() + wait;
            *retry = Some(Retry { after, wait: next });
            after
        };
        let values = if maybe_sent {
            counted_up(row)
        } else {
            UpdateLiveTimer::default().with_problem("failed")
        };
        self.keep(values.with_problem("failed")).await?;
        Ok(Some(after))
    }
}

fn until(at: Timestamp) -> Duration {
    Duration::try_from(at.duration_since(clock::received())).unwrap_or_default()
}

fn counted(usage: Usage) -> Update {
    UpdateLiveTimer::default()
        .with_month(month_text())
        .with_used(usage.used)
        .with_monthly_limit(set_nullable(usage.limit))
}

fn counted_up(row: &SelectLiveTimer) -> Update {
    UpdateLiveTimer::default()
        .with_month(month_text())
        .with_used(used(row) + 1)
}

fn off_screen() -> Update {
    UpdateLiveTimer::default()
        .with_is_up(false)
        .with_shown(set_nullable(None::<serde_json::Value>))
}

// ---- Requests ----

pub fn routes(timer: LiveTimer) -> Router {
    Router::new()
        .route("/", get(read).put(connect).delete(remove))
        .route("/on", put(switch))
        .route_layer(from_fn(owner_only))
        .with_state(timer)
}

fn problem(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "message": message }))).into_response()
}

fn unavailable(_: StorageError) -> Response {
    eprintln!("Live timer storage unavailable.");
    problem(
        StatusCode::SERVICE_UNAVAILABLE,
        "Couldn't reach your live timer's settings. Try again.",
    )
}

/// The key itself is never in an answer.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct View {
    on: bool,
    added_at: String,
    last_sent_at: Option<String>,
    problem: Option<String>,
    used: i64,
    /// Null when there is none.
    limit: Option<i64>,
    /// At this many left it shows only the workout's time.
    simple_from: i64,
    /// The day the count starts again.
    resets_on: Date,
}

fn view(row: SelectLiveTimer) -> View {
    View {
        used: used(&row),
        limit: row.monthly_limit,
        simple_from: SPARE,
        resets_on: month().saturating_add(1.month()),
        on: row.is_on,
        added_at: row.added_at,
        last_sent_at: row.last_sent_at,
        problem: row.problem,
    }
}

async fn read(State(timer): State<LiveTimer>) -> Response {
    match timer.0.db.read(load).await {
        Ok(row) => Json(json!({ "timer": row.map(view) })).into_response(),
        Err(error) => unavailable(error),
    }
}

#[derive(Deserialize)]
struct Connection {
    key: String,
    origin: String,
}

async fn connect(
    State(timer): State<LiveTimer>,
    input: Result<Json<Connection>, JsonRejection>,
) -> Response {
    // Neither the key nor the body is repeated in an answer.
    let refused = |message| problem(StatusCode::UNPROCESSABLE_ENTITY, message);
    let not_a_key = "That isn't a PushWard key. It starts with hlk_.";
    let Ok(Json(Connection { key, origin })) = input else {
        return refused(not_a_key);
    };
    let key = key.trim().to_owned();
    if !timer.0.relay.is_key(&key) {
        return refused(not_a_key);
    }
    if !is_origin(&origin) {
        return refused("Open the app at its https address to connect PushWard.");
    }
    let asked = key.clone();
    let usage = match timer.ask(move |relay| relay.usage(&asked)).await {
        Ok(usage) if usage.may_show => usage,
        Ok(_) => {
            return refused(
                "This key can't show a Live Activity. In PushWard, let it manage activities.",
            );
        }
        Err(Trouble::Refused) => {
            return refused("PushWard doesn't know this key. Copy it again.");
        }
        Err(_) => {
            return problem(
                StatusCode::BAD_GATEWAY,
                "Couldn't reach PushWard to check the key. Try again.",
            );
        }
    };
    let sealed = match timer.0.key.vault(true) {
        Ok(Some(vault)) => vault.seal(Purpose::LiveTimerKey, &key),
        Ok(None) | Err(_) => {
            eprintln!("Live timer: the coach's own secret key can't be used.");
            return problem(
                StatusCode::SERVICE_UNAVAILABLE,
                "The coach couldn't store the key safely. Its log says why.",
            );
        }
    };
    let _turn = timer.0.turn.lock().await;
    *timer.0.retry.lock().expect("no panic while it is held") = None;
    let saved = timer.0.db.write(move |tx, s| {
        push::forget_all(tx, s)?;
        let before = load(tx, s)?;
        tx.delete(s.live_timer).r#where(true).execute()?;
        let row = InsertLiveTimer::new(sealed, origin, now(), month_text())
            .with_id(1i64)
            .with_used(usage.used)
            .with_monthly_limit(nullable(usage.limit))
            // What an earlier key put there is sent again with this one.
            .with_is_up(before.is_some_and(|row| row.is_up));
        tx.insert(s.live_timer).values([row]).execute()?;
        load(tx, s)
    });
    match saved.await {
        Ok(row) => (StatusCode::CREATED, Json(json!({ "timer": row.map(view) }))).into_response(),
        Err(error) => unavailable(error),
    }
}

#[derive(Deserialize)]
struct Switch {
    on: bool,
}

async fn switch(State(timer): State<LiveTimer>, Json(Switch { on }): Json<Switch>) -> Response {
    let changed = timer.0.db.write(move |tx, s| {
        // A key that was refused gets another chance.
        let values = UpdateLiveTimer::default()
            .with_is_on(on)
            .with_problem(set_nullable(None::<String>));
        let changed = update(tx, s, values)?;
        if on && changed == 1 {
            push::forget_all(tx, s)?;
        }
        Ok(changed)
    });
    match changed.await {
        // Off is off, also before there was a key.
        Ok(0) if on => problem(
            StatusCode::CONFLICT,
            "Connect PushWard first, in Settings › Devices.",
        ),
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => unavailable(error),
    }
}

/// Takes it off the lock screen first, while the key is still there. When that fails, it ends by
/// itself after a while (`SILENCE`).
async fn remove(State(timer): State<LiveTimer>) -> Response {
    let _turn = timer.0.turn.lock().await;
    let row = match timer.0.db.read(load).await {
        Ok(row) => row,
        Err(error) => return unavailable(error),
    };
    if let Some(row) = row.filter(|row| row.is_up)
        && let Some(key) = timer.key_of(&row)
        && timer.ask(move |relay| relay.end(&key)).await.is_err()
    {
        eprintln!("Live timer: it couldn't be ended before its key was removed.");
    }
    let gone = timer
        .0
        .db
        .write(|tx, s| tx.delete(s.live_timer).r#where(true).execute());
    match gone.await {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => unavailable(error),
    }
}
