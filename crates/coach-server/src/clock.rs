//! The current time and the server's time zone. Handlers ask here instead of the system, so
//! a test can hold both still.

use jiff::{Timestamp, civil::Date, tz::TimeZone};

pub fn now() -> Timestamp {
    #[cfg(test)]
    if let Some((now, _)) = held::get() {
        return now;
    }
    Timestamp::now()
}

/// The server's time zone.
pub fn zone() -> TimeZone {
    #[cfg(test)]
    if let Some((_, zone)) = held::get() {
        return zone;
    }
    TimeZone::system()
}

/// The server's local day.
pub fn today() -> Date {
    now().to_zoned_datetime(zone()).date()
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
