//! The current time and the owner's time zone. Handlers ask here instead of the system, so the
//! answer is the one of the device that is asking (`places::told`), and a test can hold both
//! still.

use std::future::Future;

use jiff::{Timestamp, civil::Date, tz::TimeZone};

/// Where a request was made, and when, for one that waited before it was sent.
#[derive(Clone)]
pub struct Told {
    pub zone: TimeZone,
    pub at: Option<Timestamp>,
    /// Where records without a zone of their own were made.
    pub home: TimeZone,
}

tokio::task_local! {
    static TOLD: Told;
}

fn told<T>(read: impl FnOnce(&Told) -> T) -> Option<T> {
    TOLD.try_with(read).ok()
}

/// Now, or when the request was made if it waited.
pub fn now() -> Timestamp {
    told(|told| told.at).flatten().unwrap_or_else(received)
}

/// Now, whenever the request was made.
pub fn received() -> Timestamp {
    #[cfg(test)]
    if let Some((now, _)) = held::get() {
        return now;
    }
    Timestamp::now()
}

/// The time zone of the device that asks. Outside a request it is the server's.
pub fn zone() -> TimeZone {
    told(|told| told.zone.clone()).unwrap_or_else(system_zone)
}

fn system_zone() -> TimeZone {
    #[cfg(test)]
    if let Some((_, zone)) = held::get() {
        return zone;
    }
    TimeZone::system()
}

/// `zone()` as records keep it.
pub fn zone_name() -> String {
    name_of(&zone())
}

pub fn name_of(zone: &TimeZone) -> String {
    zone.iana_name().unwrap_or("UTC").to_owned()
}

/// The day it is for the owner.
pub fn today() -> Date {
    now().to_zoned_datetime(zone()).date()
}

/// The zone a record was made in: its own, or home for one from before zones were kept.
pub fn zone_of(kept: Option<&str>) -> TimeZone {
    kept.and_then(|name| TimeZone::get(name).ok())
        .or_else(|| told(|told| told.home.clone()))
        .unwrap_or_else(system_zone)
}

/// The day a record was made on, where it was made.
pub fn day_of(at: Timestamp, kept: Option<&str>) -> Date {
    at.to_zoned_datetime(zone_of(kept)).date()
}

/// A stored moment for a reader: the same moment, written by the clock of the place it was made.
/// `2026-12-24T05:30:00.000Z` in Chicago is `2026-12-23T23:30:00.000-06:00`.
pub fn placed(at: &str, kept: Option<&str>) -> String {
    match at.parse() {
        Ok(moment) => written(moment, zone_of(kept)),
        Err(_) => at.to_owned(),
    }
}

pub fn written(at: Timestamp, zone: TimeZone) -> String {
    at.to_zoned_datetime(zone)
        .strftime("%Y-%m-%dT%H:%M:%S%.3f%:z")
        .to_string()
}

/// Runs a request with what it told about itself.
pub async fn during<T>(told: Told, work: impl Future<Output = T>) -> T {
    TOLD.scope(told, work).await
}

/// Runs `work` as if it were `at`, for something done earlier that is logged now.
pub fn as_at<T>(at: Timestamp, work: impl FnOnce() -> T) -> T {
    let told = Told {
        zone: zone(),
        at: Some(at),
        home: zone_of(None),
    };
    TOLD.sync_scope(told, work)
}

/// This task's clock, for the thread that runs its query.
pub struct Carried {
    told: Option<Told>,
    #[cfg(test)]
    held: held::Held,
}

pub fn carry() -> Carried {
    Carried {
        told: told(Clone::clone),
        #[cfg(test)]
        held: held::get(),
    }
}

impl Carried {
    pub fn run<T>(self, work: impl FnOnce() -> T) -> T {
        #[cfg(test)]
        held::set(self.held);
        match self.told {
            Some(told) => TOLD.sync_scope(told, work),
            None => work(),
        }
    }
}

/// A time held for one test. It belongs to the thread, so tests running beside it keep the
/// real time; `CoachDb` carries it to the thread that runs a query.
#[cfg(test)]
pub mod held {
    use std::cell::RefCell;

    use rusqlite::{Connection, Error, functions::FunctionFlags};

    use super::*;

    pub type Held = Option<(Timestamp, TimeZone)>;

    thread_local! {
        static HELD: RefCell<Held> = const { RefCell::new(None) };
    }

    pub fn get() -> Held {
        HELD.with_borrow(Clone::clone)
    }

    pub fn set(held: Held) {
        HELD.set(held);
    }

    /// Lets the time go again when the test ends.
    pub struct Hold;

    impl Drop for Hold {
        fn drop(&mut self) {
            set(None);
        }
    }

    /// Holds a local time, such as `2026-12-02T12:00` in `Europe/Lisbon`, on a server there.
    #[must_use]
    pub fn at(local: &str, zone: &str) -> Hold {
        let zone = TimeZone::get(zone).unwrap();
        let time: jiff::civil::DateTime = local.parse().unwrap();
        let now = time.to_zoned_datetime(zone.clone()).unwrap().timestamp();
        set(Some((now, zone)));
        Hold
    }

    /// Makes the time SQLite fills in for column defaults the held one too.
    pub fn answer_sqlite(conn: &Connection) -> rusqlite::Result<()> {
        conn.create_scalar_function("strftime", 2, FunctionFlags::SQLITE_UTF8, |args| {
            match (
                args.get::<String>(0)?.as_str(),
                args.get::<String>(1)?.as_str(),
            ) {
                ("%Y-%m-%dT%H:%M:%fZ", "now") => Ok(crate::storage::now()),
                (format, time) => Err(Error::UserFunctionError(
                    format!("no held time for strftime('{format}', '{time}')").into(),
                )),
            }
        })?;
        conn.create_scalar_function("current_timestamp", 0, FunctionFlags::SQLITE_UTF8, |_| {
            Ok(now().strftime("%Y-%m-%d %H:%M:%S").to_string())
        })
    }
}
