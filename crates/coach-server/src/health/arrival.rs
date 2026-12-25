//! How far the phone is with each kind: whether years of history are still on their way, whether
//! something was dropped and never came again, and whether it has been quiet for unusually long.

use coach_core::{
    health_facts::days::{Arrival, is_unusually_quiet},
    health_import::Kind,
};
use drizzle::core::{
    desc,
    expr::{eq, gte, is_null},
};
use jiff::{SignedDuration, Timestamp};

use super::readings;
use crate::storage::{
    DbResult, Schema, SelectBodyWeight, SelectHealthReceipt, SelectHealthWorkout, Tx,
};

/// Data this much older than what was dropped shows that the app has started again from the
/// beginning.
const SENT_AGAIN: SignedDuration = SignedDuration::from_hours(24);
const FOUR_WEEKS: i64 = 28 * 24 * 60 * 60;

pub fn second(time: &str) -> Option<i64> {
    Some(time.parse::<Timestamp>().ok()?.as_second())
}

pub fn receipt(tx: &Tx<'_>, s: Schema, kind: &str) -> DbResult<Option<SelectHealthReceipt>> {
    tx.select(())
        .from(s.health_receipt)
        .r#where(eq(s.health_receipt.kind, kind))
        .get()
}

/// Whether what was dropped until `dropped` is still missing, going by the oldest that is here.
pub fn still_missing(dropped: i64, oldest: Option<i64>) -> bool {
    oldest.is_none_or(|oldest| dropped - oldest < SENT_AGAIN.as_secs())
}

/// When the oldest and the newest sample of a kind started, without removed ones.
pub fn ends(tx: &Tx<'_>, s: Schema, kind: Kind) -> DbResult<Option<(i64, i64)>> {
    if matches!(kind, Kind::Weight | Kind::Workout) {
        let starts = own_starts(tx, s, kind)?;
        return Ok(starts.iter().min().copied().zip(starts.into_iter().max()));
    }
    readings::oldest_and_newest(tx, s, kind)
}

/// How far the phone is with a kind that days are made of.
pub fn of(tx: &Tx<'_>, s: Schema, kind: Kind) -> DbResult<Arrival> {
    let row = receipt(tx, s, kind.as_str())?;
    let ends = ends(tx, s, kind)?;
    let row = row.as_ref();
    Ok(Arrival {
        newest: ends.map(|(_, newest)| newest),
        up_to: row.and_then(|row| second(row.arrived_up_to.as_deref()?)),
        dropped_until: row
            .and_then(|row| second(row.dropped_until.as_deref()?))
            .filter(|dropped| still_missing(*dropped, ends.map(|(oldest, _)| oldest))),
    })
}

/// When weights and workouts from Apple Health were: these have tables of their own.
fn own_starts(tx: &Tx<'_>, s: Schema, kind: Kind) -> DbResult<Vec<i64>> {
    let times: Vec<String> = if kind == Kind::Weight {
        let table = s.body_weight;
        let rows: Vec<SelectBodyWeight> = tx
            .select(())
            .from(table)
            .r#where((is_null(table.deleted_at), eq(table.source, "appleHealth")))
            .all()?;
        rows.into_iter().map(|row| row.measured_at).collect()
    } else {
        let table = s.health_workout;
        let rows: Vec<SelectHealthWorkout> = tx
            .select(())
            .from(table)
            .r#where(is_null(table.deleted_at))
            .all()?;
        rows.into_iter().map(|row| row.started_at).collect()
    };
    Ok(times.iter().filter_map(|time| second(time)).collect())
}

/// Whether nothing has come for unusually long. `heard` is when the phone last sent this kind.
pub fn is_quiet(
    tx: &Tx<'_>,
    s: Schema,
    kind: Kind,
    newest: i64,
    heard: i64,
    now: i64,
) -> DbResult<bool> {
    let from = newest - FOUR_WEEKS;
    let mut starts: Vec<i64> = match (kind, readings::code(kind)) {
        (_, Some(code)) => {
            let table = s.health_reading;
            let rows: Vec<(i64,)> = tx
                .select((table.started_at,))
                .from(table)
                .r#where((eq(table.kind, code), gte(table.started_at, from)))
                .order_by(desc(table.started_at))
                .all()?;
            rows.into_iter().map(|(at,)| at).collect()
        }
        (Kind::Sleep, _) => {
            let table = s.health_sleep;
            let rows: Vec<(i64,)> = tx
                .select((table.started_at,))
                .from(table)
                .r#where(gte(table.started_at, from))
                .all()?;
            rows.into_iter().map(|(at,)| at).collect()
        }
        _ => own_starts(tx, s, kind)?
            .into_iter()
            .filter(|at| *at >= from)
            .collect(),
    };
    Ok(is_unusually_quiet(
        kind,
        &mut starts,
        newest.max(heard),
        now,
    ))
}
