//! When the owner was up, and when they usually sleep (`coach_core::awake`), from what is stored.
//!
//! - `GET /`  `UsualSleepView`: the usual hours, and where they come from.
//! - `PUT / {asleep, awake}`: the owner's own. Both null switches it off: then nothing goes by
//!   their sleep, also not by what Apple Health recorded.
//! - `DELETE /`: back to what Apple Health says.

use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use coach_core::{
    awake::{self, Hours, Learned, Sleep, StillUp},
    health_facts::days::{Arrivals, Recorded, Stage, Stretch, work_out},
};
use drizzle::core::expr::{eq, gte, is_null, lt};
use jiff::{
    SignedDuration, Timestamp, ToSpan,
    civil::{Date, Time},
    tz::TimeZone,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::clock;
use crate::places::Places;
use crate::plan::{parse_sql_time, sql_time};
use crate::storage::{
    CoachDb, DbResult, InsertUsualSleep, Schema, SelectUsualSleep, StorageError, Tx, now, nullable,
    time_text,
};

/// How far back nights are read to learn the usual hours: many have no record.
const LEARN_DAYS: i64 = 42;

pub fn routes(db: CoachDb) -> Router {
    Router::new()
        .route("/", get(read).put(say).delete(forget))
        .with_state(db)
}

/// The times the owner was up around some days.
pub(crate) struct Awake {
    all: Vec<StillUp>,
    usual: Option<Hours>,
}

impl Awake {
    pub fn load(tx: &Tx<'_>, s: Schema, first: Date, last: Date) -> DbResult<Self> {
        let said = row(tx, s)?;
        if said.as_ref().is_some_and(|row| row.asleep.is_none()) {
            return Ok(Self {
                all: Vec::new(),
                usual: None,
            });
        }
        let places = Places::load(tx, s)?;
        // The night before the first day, and the one that ends its evening.
        let first = first.saturating_sub(2.days());
        let last = last.saturating_add(1.day());
        let nights = nights(tx, s, &places, first.min(learn_from()), last)?;
        let usual = match said {
            Some(row) => hours_of(&row),
            None => learned(&nights, &places).and_then(|learned| learned.hours()),
        };
        let signs = signs(tx, s, first, last)?;
        let zone_at = |at| places.at(at);
        Ok(Self {
            all: awake::still_up(&nights, &signs, usual, zone_at, (first, last), clock::now()),
            usual,
        })
    }

    /// The day whose evening a moment still belongs to, for one after midnight and before sleep.
    pub fn evening_of(&self, at: Timestamp, zone: &TimeZone) -> Option<Date> {
        awake::evening_of(&self.all, at, zone)
    }

    /// The same for now, on the device that asks.
    pub fn evening(&self) -> Option<Date> {
        self.evening_of(clock::now(), &clock::zone())
    }

    /// The time up that began on a day.
    pub fn began_on(&self, day: Date) -> Option<&StillUp> {
        self.all.iter().rfind(|up| up.day == day)
    }

    /// The usual sleep that comes next, or that it is time for.
    pub fn next_sleep(&self) -> Option<Sleep> {
        self.usual?.next(clock::now(), &clock::zone())
    }

    /// The clock as someone who gets up in the morning would have it now, to pick a meal by:
    /// after getting up at 14:00, that is the hour for breakfast.
    pub fn meal_hour(&self) -> i8 {
        let local = clock::now().to_zoned_datetime(clock::zone());
        let day = self.evening().unwrap_or_else(|| local.date());
        match self.began_on(day) {
            Some(up) => awake::meal_hour(up.woke.at, clock::now(), &clock::zone()),
            None => local.hour(),
        }
    }
}

fn learn_from() -> Date {
    clock::today().saturating_sub(LEARN_DAYS.days())
}

fn hours_of(row: &SelectUsualSleep) -> Option<Hours> {
    let time = |text: &Option<String>| text.as_ref()?.parse::<Time>().ok();
    Hours::new(time(&row.asleep)?, time(&row.awake)?)
}

fn row(tx: &Tx<'_>, s: Schema) -> DbResult<Option<SelectUsualSleep>> {
    tx.select(()).from(s.usual_sleep).get()
}

fn learned(nights: &[Sleep], places: &Places) -> Option<Learned> {
    let from = learn_from();
    let nights: Vec<(Time, Time)> = (nights.iter())
        .map(|night| {
            let zone = places.at(night.woke);
            [night.fell_asleep, night.woke].map(|at| at.to_zoned_datetime(zone.clone()).datetime())
        })
        .filter(|[_, woke]| woke.date() >= from)
        .map(|[asleep, woke]| (asleep.time(), woke.time()))
        .collect();
    awake::learn(&nights)
}

/// The night of each day, by the clock where the owner was. Which sleep that is, and which day it
/// belongs to, is `health_facts`' rule.
fn nights(
    tx: &Tx<'_>,
    s: Schema,
    places: &Places,
    first: Date,
    last: Date,
) -> DbResult<Vec<Sleep>> {
    let (Some(from), Some(until)) = (
        noon(first.saturating_sub(2.days())),
        noon(last.saturating_add(2.days())),
    ) else {
        return Ok(Vec::new());
    };
    let table = s.health_sleep;
    let rows: Vec<(i64, i64, String, Option<i64>)> = tx
        .select((
            table.started_at,
            table.ended_at,
            table.stage,
            table.source_id,
        ))
        .from(table)
        .r#where((
            gte(table.started_at, from.as_second()),
            lt(table.started_at, until.as_second()),
        ))
        .all()?;
    let recorded = Recorded {
        sleep: rows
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
        ..Recorded::default()
    };
    if recorded.sleep.is_empty() {
        return Ok(Vec::new());
    }
    // Days in one place at a time.
    let mut found = Vec::new();
    let mut day = first;
    while day <= last {
        let zone = zone_on(places, day);
        let mut end = day;
        while end < last && zone_on(places, end.saturating_add(1.day())) == zone {
            end = end.saturating_add(1.day());
        }
        let days = work_out(
            (day, end),
            &zone,
            clock::now(),
            &recorded,
            &Arrivals::default(),
        );
        let nights = days.into_iter().filter_map(|day| day.facts.sleep);
        found.extend(nights.map(|night| Sleep {
            fell_asleep: night.fell_asleep_at,
            woke: night.woke_at,
        }));
        day = end.saturating_add(1.day());
    }
    Ok(found)
}

fn noon(day: Date) -> Option<Timestamp> {
    let noon = day.at(12, 0, 0, 0).to_zoned_datetime(TimeZone::UTC).ok()?;
    Some(noon.timestamp())
}

fn zone_on(places: &Places, day: Date) -> TimeZone {
    noon(day).map_or_else(clock::zone, |noon| places.at(noon))
}

/// When the owner logged something: they were awake.
fn signs(tx: &Tx<'_>, s: Schema, first: Date, last: Date) -> DbResult<Vec<Timestamp>> {
    let (Some(from), Some(until)) = (noon(first), noon(last)) else {
        return Ok(Vec::new());
    };
    // Days begin elsewhere up to 14 hours earlier or 12 later.
    let from = from - SignedDuration::from_hours(26);
    let until = until + SignedDuration::from_hours(38);
    let (set_from, set_until) = (sql_time(from), sql_time(until));
    let (from, until) = (time_text(from), time_text(until));
    let (food, sets, weights, workouts) =
        (s.food_log, s.training_set, s.body_weight, s.workout_session);
    let logged: Vec<(Option<String>,)> = tx
        .select((food.logged_at,))
        .from(food)
        .r#where((gte(food.logged_at, &from), lt(food.logged_at, &until)))
        .all()?;
    let performed: Vec<(Option<String>,)> = tx
        .select((sets.performed_at,))
        .from(sets)
        .r#where((
            gte(sets.performed_at, &set_from),
            lt(sets.performed_at, &set_until),
            is_null(sets.deleted_at),
            // The others are within their workout.
            is_null(sets.workout_session_id),
        ))
        .all()?;
    let weighed: Vec<(String,)> = tx
        .select((weights.measured_at,))
        .from(weights)
        .r#where((
            gte(weights.measured_at, &from),
            lt(weights.measured_at, &until),
            is_null(weights.deleted_at),
        ))
        .all()?;
    // One logged on a later day only knows its day.
    let trained: Vec<(String, Option<String>)> = tx
        .select((workouts.started_at, workouts.finished_at))
        .from(workouts)
        .r#where((
            gte(workouts.started_at, &from),
            lt(workouts.started_at, &until),
            is_null(workouts.deleted_at),
            is_null(workouts.logged_at),
        ))
        .all()?;
    let some = |rows: Vec<(Option<String>,)>| rows.into_iter().filter_map(|(at,)| at);
    Ok(some(logged)
        .chain(weighed.into_iter().map(|(at,)| at))
        .chain((trained.into_iter()).flat_map(|(start, end)| std::iter::once(start).chain(end)))
        .filter_map(|at| at.parse().ok())
        .chain(some(performed).filter_map(|at| parse_sql_time(&at)))
        .collect())
}

/// For setup: whether the owner said it. `None` when Apple Health has sleep, so there is nothing
/// to ask: it is known from there, or will be after some more nights.
pub(crate) fn said(tx: &Tx<'_>, s: Schema) -> DbResult<Option<bool>> {
    if row(tx, s)?.is_some() {
        return Ok(Some(true));
    }
    let places = Places::load(tx, s)?;
    let nights = nights(tx, s, &places, learn_from(), clock::today())?;
    Ok(nights.is_empty().then_some(false))
}

// ---- Your setup ----

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
enum Source {
    Owner,
    AppleHealth,
    Off,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct UsualSleepView {
    /// `None`: nobody says it yet.
    source: Option<Source>,
    /// What is gone by. `None` when nothing is, or when no time is usual.
    asleep: Option<String>,
    awake: Option<String>,
    /// What Apple Health says, also when something else is gone by.
    learned: Option<Learned>,
    /// Nights it has from the last six weeks.
    nights: usize,
}

fn view(tx: &Tx<'_>, s: Schema) -> DbResult<UsualSleepView> {
    let said = row(tx, s)?;
    let places = Places::load(tx, s)?;
    let nights = nights(tx, s, &places, learn_from(), clock::today())?;
    let learned = learned(&nights, &places);
    let source = match &said {
        Some(row) if row.asleep.is_none() => Some(Source::Off),
        Some(_) => Some(Source::Owner),
        None => learned.map(|_| Source::AppleHealth),
    };
    let hours = match &said {
        Some(row) => hours_of(row),
        None => learned.and_then(|learned| learned.hours()),
    };
    let text = |time: Time| time.strftime("%H:%M").to_string();
    Ok(UsualSleepView {
        source,
        asleep: hours.map(|hours| text(hours.asleep)),
        awake: hours.map(|hours| text(hours.awake)),
        learned,
        nights: nights.len(),
    })
}

fn unavailable(error: StorageError) -> Response {
    eprintln!("Usual hours unavailable: {error}");
    let body = Json(json!({ "message": "Couldn't reach your coach. Try again." }));
    (StatusCode::SERVICE_UNAVAILABLE, body).into_response()
}

async fn read(State(db): State<CoachDb>) -> Result<Json<UsualSleepView>, Response> {
    db.read(view).await.map(Json).map_err(unavailable)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Said {
    asleep: Option<String>,
    awake: Option<String>,
}

async fn say(
    State(db): State<CoachDb>,
    Json(said): Json<Said>,
) -> Result<Json<UsualSleepView>, Response> {
    let refused = |field: &str, message: &str| {
        let body = json!({ "message": message, "fields": { field: message } });
        (StatusCode::UNPROCESSABLE_ENTITY, Json(body)).into_response()
    };
    let time = |text: &str| Time::strptime("%H:%M", text).ok();
    let hours = match (&said.asleep, &said.awake) {
        (None, None) => None,
        (asleep, awake) => {
            let asleep = (asleep.as_deref().and_then(time))
                .ok_or_else(|| refused("asleep", "Enter a time like 23:30."))?;
            let awake = (awake.as_deref().and_then(time))
                .ok_or_else(|| refused("awake", "Enter a time like 07:30."))?;
            let hours = Hours::new(asleep, awake)
                .ok_or_else(|| refused("awake", "Leave 3 to 16 hours for the night."))?;
            Some(hours)
        }
    };
    db.write(move |tx, s| {
        tx.delete(s.usual_sleep)
            .r#where(eq(s.usual_sleep.id, 1))
            .execute()?;
        let text = |time: Time| time.strftime("%H:%M").to_string();
        tx.insert(s.usual_sleep)
            .values([InsertUsualSleep::new(now())
                .with_id(1)
                .with_asleep(nullable(hours.map(|hours| text(hours.asleep))))
                .with_awake(nullable(hours.map(|hours| text(hours.awake))))])
            .execute()?;
        view(tx, s)
    })
    .await
    .map(Json)
    .map_err(unavailable)
}

async fn forget(State(db): State<CoachDb>) -> Result<Json<UsualSleepView>, Response> {
    db.write(|tx, s| {
        tx.delete(s.usual_sleep)
            .r#where(eq(s.usual_sleep.id, 1))
            .execute()?;
        view(tx, s)
    })
    .await
    .map(Json)
    .map_err(unavailable)
}

#[cfg(test)]
mod tests;
