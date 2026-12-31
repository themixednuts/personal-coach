//! Which day it is, for an owner who travels.
//!
//! - **A request has the day of the device that sends it.** It names its zone in `X-Coach-Zone`
//!   (`told`), and "today" is that device's day. A computer at home and a phone abroad can be a
//!   day apart, and each is right about its own.
//! - **A record keeps the zone it was made in**, beside its moment. Answers write the moment with
//!   that zone's offset (`clock::placed`), so the day and time read the same wherever the owner
//!   is later.
//! - **Everything else goes by where the owner is**: an agent that names no zone, and Apple Health,
//!   which doesn't say where it measured. That is this log (`ZoneChange`), `/v1/time-zone`.
//!
//! - `GET /` → `{zone}`: where the owner is, as far as is known.
//! - `PUT / {zone}`: the owner is there now. Only a device that travelled says so: a computer at
//!   home that is merely in use doesn't bring its owner back.
//!
//! A request that waited, such as one from a phone's outbox, also says when it was made
//! (`X-Coach-Made-At`). It is then done as of that time, in that zone.

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Request, State},
    http::{HeaderMap, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::get,
};
use coach_core::health_facts::days::Stay;
use drizzle::core::{asc, desc};
use jiff::{SignedDuration, Timestamp, civil::Date, tz::TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::OnceCell;

use crate::clock;
use crate::storage::{
    CoachDb, DbResult, InsertZoneChange, Schema, SelectZoneChange, StorageError, Tx, now,
};

pub const ZONE_HEADER: &str = "x-coach-zone";
pub const MADE_AT_HEADER: &str = "x-coach-made-at";

pub fn routes(db: CoachDb) -> Router {
    Router::new()
        .route("/", get(read).put(moved))
        .with_state(db)
}

// ---- Each request ----

/// Until a zone is told, the owner is where the server is: that is the first row. Everything from
/// before zones were kept was made there.
pub fn remember_home(db: &CoachDb) -> Result<(), StorageError> {
    db.write_sync(|tx, s| {
        if last(tx, s)?.is_none() {
            tx.insert(s.zone_change)
                .values([InsertZoneChange::new(clock::zone_name())])
                .execute()?;
        }
        Ok(())
    })
}

fn last(tx: &Tx<'_>, s: Schema) -> DbResult<Option<TimeZone>> {
    let row: Option<SelectZoneChange> = tx
        .select(())
        .from(s.zone_change)
        .order_by(desc(s.zone_change.seq))
        .limit(1)
        .get()?;
    Ok(row.map(|row| clock::zone_of(Some(&row.zone))))
}

#[derive(Clone)]
pub struct Told {
    db: CoachDb,
    /// It never changes once it is known.
    home: Arc<OnceCell<TimeZone>>,
}

impl Told {
    pub fn new(db: CoachDb) -> Self {
        Self {
            db,
            home: Arc::default(),
        }
    }

    async fn of(&self, headers: &HeaderMap) -> Result<clock::Told, Response> {
        let refused = |message: &str| {
            let body = Json(json!({ "message": message }));
            (StatusCode::BAD_REQUEST, body).into_response()
        };
        let named = |name: &str| headers.get(name).map(|value| value.to_str().unwrap_or(""));
        let zone = match named(ZONE_HEADER) {
            Some(name) => TimeZone::get(name).map_err(|_| refused("Unknown time zone."))?,
            None => {
                let last = self.db.read(last).await.map_err(unavailable)?;
                last.unwrap_or_else(clock::zone)
            }
        };
        let at = match named(MADE_AT_HEADER) {
            // A device whose clock is ahead didn't make it in the future.
            Some(at) => (at.parse::<Timestamp>())
                .map(|at| Some(at).filter(|at| *at < clock::now()))
                .map_err(|_| refused("Use an ISO timestamp for X-Coach-Made-At."))?,
            None => None,
        };
        let home = self
            .home
            .get_or_try_init(|| self.db.read(|tx, s| Ok(Places::load(tx, s)?.home)))
            .await
            .map_err(unavailable)?;
        Ok(clock::Told {
            zone,
            at,
            home: home.clone(),
        })
    }
}

/// Answers the request by the clock of the device that sent it.
pub async fn told(State(told): State<Told>, request: Request, next: Next) -> Response {
    match told.of(request.headers()).await {
        Ok(told) => clock::during(told, next.run(request)).await,
        Err(refused) => refused,
    }
}

// ---- Where the owner is ----

/// Where the owner was at each moment.
pub struct Places {
    home: TimeZone,
    /// Oldest first.
    moves: Vec<(Timestamp, TimeZone)>,
}

impl Places {
    pub fn load(tx: &Tx<'_>, s: Schema) -> DbResult<Self> {
        let rows: Vec<SelectZoneChange> = tx
            .select(())
            .from(s.zone_change)
            .order_by(asc(s.zone_change.seq))
            .all()?;
        let zone = |row: &SelectZoneChange| clock::zone_of(Some(&row.zone));
        Ok(Self {
            home: rows.first().map_or_else(clock::zone, zone),
            moves: rows
                .iter()
                .filter_map(|row| Some((row.since.as_ref()?.parse().ok()?, zone(row))))
                .collect(),
        })
    }

    pub fn at(&self, moment: Timestamp) -> TimeZone {
        let earlier = self.moves.iter().rev().find(|(since, _)| *since <= moment);
        earlier.map_or(&self.home, |(_, zone)| zone).clone()
    }

    /// All of it, in order.
    pub fn stays(&self) -> Vec<Stay> {
        let home = Stay {
            since: i64::MIN,
            zone: self.home.clone(),
        };
        let moves = self.moves.iter().map(|(since, zone)| Stay {
            since: since.as_second(),
            zone: zone.clone(),
        });
        std::iter::once(home).chain(moves).collect()
    }

    /// `clock::placed` for a moment that may come without a zone: Apple Health's.
    pub fn placed(&self, at: &str, kept: Option<&str>) -> String {
        match (kept, at.parse()) {
            (None, Ok(moment)) => clock::written(moment, self.at(moment)),
            _ => clock::placed(at, kept),
        }
    }

    /// Whether the owner had at least half of this day. Flying west over the date line leaves one
    /// out but for some hours in the air, and nothing can be expected of it.
    pub fn had(&self, day: Date) -> bool {
        let begins = |day: Date, zone: &TimeZone| {
            Some(day.to_zoned_datetime(zone.clone()).ok()?.timestamp())
        };
        let mut had = SignedDuration::ZERO;
        let mut since = Timestamp::MIN;
        let mut zone = &self.home;
        let last = (Timestamp::MAX, &self.home);
        for (until, next) in (self.moves.iter().map(|(at, zone)| (*at, zone))).chain([last]) {
            let start = begins(day, zone);
            let end = (day.tomorrow().ok()).and_then(|day| begins(day, zone));
            if let (Some(start), Some(end)) = (start, end) {
                let there = end.min(until).duration_since(start.max(since));
                had += there.max(SignedDuration::ZERO);
            }
            (since, zone) = (until, next);
        }
        had >= SignedDuration::from_hours(12)
    }
}

#[derive(Serialize, Deserialize)]
struct Zone {
    zone: String,
}

fn unavailable(error: StorageError) -> Response {
    eprintln!("Time zone storage unavailable: {error}");
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "message": "Couldn't reach your coach. Try again." })),
    )
        .into_response()
}

async fn read(State(db): State<CoachDb>) -> Result<Json<Zone>, Response> {
    let zone = db.read(last).await.map_err(unavailable)?;
    Ok(Json(Zone {
        zone: clock::name_of(&zone.unwrap_or_else(clock::zone)),
    }))
}

async fn moved(State(db): State<CoachDb>, Json(there): Json<Zone>) -> Result<Json<Zone>, Response> {
    let zone = TimeZone::get(&there.zone).ok().filter(|zone| {
        // `TimeZone::get` also takes names that aren't of a place on the map.
        zone.iana_name().is_some()
    });
    let Some(zone) = zone else {
        let body = Json(json!({ "message": "Unknown time zone." }));
        return Err((StatusCode::UNPROCESSABLE_ENTITY, body).into_response());
    };
    let name = clock::name_of(&zone);
    let there = Zone { zone: name.clone() };
    db.write(move |tx, s| {
        if last(tx, s)?.is_none_or(|last| clock::name_of(&last) != name) {
            tx.insert(s.zone_change)
                .values([InsertZoneChange::new(name).with_since(now())])
                .execute()?;
        }
        Ok(())
    })
    .await
    .map_err(unavailable)?;
    Ok(Json(there))
}

#[cfg(test)]
pub(crate) mod tests;
