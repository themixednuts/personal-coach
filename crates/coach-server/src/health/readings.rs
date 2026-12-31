//! Numbers over time (heart rate, steps and the like) and sleep, sample by sample as Apple Health
//! has them, and what this version can't read yet.
//!
//! Every sample is kept, not a value per day. Apple Health deletes single samples later, two
//! devices count the same steps, and a highest value can't be taken back out of a day, so a day
//! can only be worked out from its samples. Five years are about two million of them. In rows like
//! the other tables' that is 400 MB. So these rows are small (40 bytes: whole seconds, thousandths
//! and a 16-byte identifier) and lie in the order of their time: 78 MB, a page of 500 in 8 ms, and
//! a stretch of days is read in one go. The time is part of the key, so a sample that comes again
//! lands on its own row. Only a deletion, which names no time, has to look through its whole kind.

use std::collections::{HashMap, HashSet};

use coach_core::health_import::{
    Counts, Kind, Measured, SleepStretch,
    app::{Held, HeldRecord},
};
use drizzle::core::{
    asc, desc,
    expr::{eq, gte, in_array, lte},
};
use jiff::Timestamp;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::storage::{
    DbResult, InsertHealthDeleted, InsertHealthHeld, InsertHealthReading, InsertHealthSleep,
    InsertHealthSource, Schema, SelectHealthDeleted, SelectHealthReading, SelectHealthSleep,
    SelectHealthSource, Tx, now, nullable,
};

/// Rows in one statement. SQLite takes 32,766 values, and a row has six.
const ROWS: usize = 1000;

const HEART_RATE: i64 = 1;

/// How `HealthReading::kind` says it, or `None` for a kind with a table of its own.
pub fn code(kind: Kind) -> Option<i64> {
    match kind {
        Kind::HeartRate => Some(HEART_RATE),
        Kind::RestingHeartRate => Some(2),
        Kind::HeartRateVariability => Some(3),
        Kind::Steps => Some(4),
        Kind::ActiveEnergy => Some(5),
        Kind::ExerciseMinutes => Some(6),
        Kind::Weight | Kind::Workout | Kind::Sleep => None,
    }
}

/// The heart rate readings from one second to another, in beats a minute.
pub fn heart_rate(tx: &Tx<'_>, s: Schema, start: i64, end: i64) -> DbResult<Vec<u32>> {
    let table = s.health_reading;
    let rows: Vec<(i64,)> = tx
        .select((table.value,))
        .from(table)
        .r#where((
            eq(table.kind, code(Kind::HeartRate)),
            gte(table.started_at, start),
            lte(table.started_at, end),
        ))
        .all()?;
    let beats = rows
        .into_iter()
        .map(|(thousandths,)| (thousandths + 500) / 1000);
    Ok(beats
        .filter_map(|beats| u32::try_from(beats).ok())
        .collect())
}

/// How many rows a statement changed.
fn changed(rows: u64) -> usize {
    usize::try_from(rows).unwrap_or(usize::MAX)
}

fn blob(id: Uuid) -> Vec<u8> {
    id.as_bytes().to_vec()
}

/// Those of `ids` that Apple Health has said were deleted.
fn deleted_there(
    tx: &Tx<'_>,
    s: Schema,
    ids: impl Iterator<Item = Uuid>,
) -> DbResult<HashSet<Vec<u8>>> {
    let ids: Vec<Vec<u8>> = ids.map(blob).collect();
    let mut found = HashSet::new();
    for chunk in ids.chunks(ROWS) {
        let rows: Vec<SelectHealthDeleted> = tx
            .select(())
            .from(s.health_deleted)
            .r#where(in_array(s.health_deleted.id, chunk.iter().cloned()))
            .all()?;
        found.extend(rows.into_iter().map(|row| row.id));
    }
    Ok(found)
}

/// Remembers what was deleted, so a late copy stays out. Answers with those that are news.
fn remember_deleted(tx: &Tx<'_>, s: Schema, ids: &[String]) -> DbResult<Vec<Vec<u8>>> {
    let ids: HashSet<Uuid> = ids.iter().filter_map(|id| id.parse().ok()).collect();
    let known = deleted_there(tx, s, ids.iter().copied())?;
    let new: Vec<Vec<u8>> = ids
        .into_iter()
        .map(blob)
        .filter(|id| !known.contains(id))
        .collect();
    for chunk in new.chunks(ROWS) {
        tx.insert(s.health_deleted)
            .values(chunk.iter().cloned().map(InsertHealthDeleted::new))
            .execute()?;
    }
    Ok(new)
}

/// The number of each source, which most samples share with thousands of others.
fn sources<'a>(
    tx: &Tx<'_>,
    s: Schema,
    names: impl Iterator<Item = Option<&'a String>>,
) -> DbResult<HashMap<String, i64>> {
    let names: HashSet<&String> = names.flatten().collect();
    let table = s.health_source;
    let mut found = HashMap::new();
    for name in names {
        tx.insert(table)
            .values([InsertHealthSource::new(name)])
            .on_conflict_do_nothing()
            .execute()?;
        let row: Option<SelectHealthSource> = tx
            .select(())
            .from(table)
            .r#where(eq(table.name, name))
            .get()?;
        found.extend(row.map(|row| (row.name, row.id)));
    }
    Ok(found)
}

/// Stores samples of one kind that has a `code`.
pub fn import(tx: &Tx<'_>, s: Schema, code: i64, readings: Vec<Measured>) -> DbResult<Counts> {
    let gone = deleted_there(tx, s, readings.iter().map(|one| one.id))?;
    let sources = sources(tx, s, readings.iter().map(|one| one.source.as_ref()))?;
    let all = readings.len();
    let mut rows = readings
        .into_iter()
        .map(|one| (blob(one.id), one))
        .filter(|(id, _)| !gone.contains(id))
        .map(|(id, one)| {
            InsertHealthReading::new(code, one.started_at.as_second(), id, one.thousandths)
                .with_ended_at(nullable(one.ended_at.map(|at| at.as_second())))
                .with_source_id(nullable(
                    one.source.and_then(|name| sources.get(&name).copied()),
                ))
        });
    let mut counts = Counts::default();
    loop {
        let chunk: Vec<_> = rows.by_ref().take(ROWS).collect();
        if chunk.is_empty() {
            break;
        }
        let sent = chunk.len();
        let added = changed(
            tx.insert(s.health_reading)
                .values(chunk)
                .on_conflict_do_nothing()
                .execute()?,
        );
        counts.added += added;
        counts.already_there += sent - added;
    }
    counts.late = all - counts.added - counts.already_there;
    Ok(counts)
}

pub fn import_sleep(tx: &Tx<'_>, s: Schema, readings: Vec<SleepStretch>) -> DbResult<Counts> {
    let gone = deleted_there(tx, s, readings.iter().map(|one| one.id))?;
    let sources = sources(tx, s, readings.iter().map(|one| one.source.as_ref()))?;
    let all = readings.len();
    let mut rows = readings
        .into_iter()
        .map(|one| (blob(one.id), one))
        .filter(|(id, _)| !gone.contains(id))
        .map(|(id, one)| {
            InsertHealthSleep::new(
                one.started_at.as_second(),
                id,
                one.ended_at.as_second(),
                one.stage,
            )
            .with_source_id(nullable(
                one.source.and_then(|name| sources.get(&name).copied()),
            ))
        });
    let mut counts = Counts::default();
    loop {
        let chunk: Vec<_> = rows.by_ref().take(ROWS).collect();
        if chunk.is_empty() {
            break;
        }
        let sent = chunk.len();
        let added = changed(
            tx.insert(s.health_sleep)
                .values(chunk)
                .on_conflict_do_nothing()
                .execute()?,
        );
        counts.added += added;
        counts.already_there += sent - added;
    }
    counts.late = all - counts.added - counts.already_there;
    Ok(counts)
}

/// Takes out samples that were deleted in Apple Health, and says how many were here.
pub fn forget(tx: &Tx<'_>, s: Schema, code: i64, ids: &[String]) -> DbResult<usize> {
    let mut removed = 0;
    for chunk in remember_deleted(tx, s, ids)?.chunks(ROWS) {
        removed += changed(
            tx.delete(s.health_reading)
                .r#where((
                    eq(s.health_reading.kind, code),
                    in_array(s.health_reading.id, chunk.iter().cloned()),
                ))
                .execute()?,
        );
    }
    Ok(removed)
}

pub fn forget_sleep(tx: &Tx<'_>, s: Schema, ids: &[String]) -> DbResult<usize> {
    let mut removed = 0;
    for chunk in remember_deleted(tx, s, ids)?.chunks(ROWS) {
        removed += changed(
            tx.delete(s.health_sleep)
                .r#where(in_array(s.health_sleep.id, chunk.iter().cloned()))
                .execute()?,
        );
    }
    Ok(removed)
}

/// Whether an Apple Watch measured a heart rate after `from`. It goes by the name in Apple Health,
/// so a watch that was given another name isn't known as one.
pub(super) fn watch_since(tx: &Tx<'_>, s: Schema, from: Timestamp) -> DbResult<bool> {
    let table = s.health_reading;
    let sources: Vec<SelectHealthSource> = tx.select(()).from(s.health_source).all()?;
    let watches: Vec<i64> = (sources.into_iter())
        .filter(|source| source.name.to_lowercase().contains("watch"))
        .map(|source| source.id)
        .collect();
    if watches.is_empty() {
        return Ok(false);
    }
    let beat: Option<SelectHealthReading> = tx
        .select(())
        .from(table)
        .r#where((
            eq(table.kind, HEART_RATE),
            gte(table.started_at, from.as_second()),
            in_array(table.source_id, watches),
        ))
        .limit(1)
        .get()?;
    Ok(beat.is_some())
}

/// When the oldest and the newest sample that is here started.
pub fn oldest_and_newest(tx: &Tx<'_>, s: Schema, kind: Kind) -> DbResult<Option<(i64, i64)>> {
    Ok(if let Some(code) = code(kind) {
        let table = s.health_reading;
        let mine = eq(table.kind, code);
        let first: Option<SelectHealthReading> = tx
            .select(())
            .from(table)
            .r#where(mine.clone())
            .order_by(asc(table.started_at))
            .limit(1)
            .get()?;
        let last: Option<SelectHealthReading> = tx
            .select(())
            .from(table)
            .r#where(mine)
            .order_by(desc(table.started_at))
            .limit(1)
            .get()?;
        first.zip(last).map(|(a, b)| (a.started_at, b.started_at))
    } else {
        let table = s.health_sleep;
        let first: Option<SelectHealthSleep> = tx
            .select(())
            .from(table)
            .order_by(asc(table.started_at))
            .limit(1)
            .get()?;
        let last: Option<SelectHealthSleep> = tx
            .select(())
            .from(table)
            .order_by(desc(table.started_at))
            .limit(1)
            .get()?;
        first.zip(last).map(|(a, b)| (a.started_at, b.started_at))
    })
}

// ---- What a later version will read ----

/// Keeps records of a kind this version doesn't know, as they came.
pub fn hold(tx: &Tx<'_>, s: Schema, held: Held) -> DbResult<Counts> {
    let table = s.health_held;
    let uuid = |record: &HeldRecord| record.id.as_ref()?.parse::<Uuid>().ok();
    let gone = deleted_there(tx, s, held.records.iter().filter_map(uuid))?;
    let mut counts = Counts::default();
    let received_at = now();
    for record in held.records {
        if uuid(&record).is_some_and(|id| gone.contains(&blob(id))) {
            counts.late += 1;
            continue;
        }
        // Without an identifier, the same words are the same record.
        let id = record.id.unwrap_or_else(|| {
            let hash = Sha256::digest(&record.json);
            hash.iter().map(|byte| format!("{byte:02x}")).collect()
        });
        let added = changed(
            tx.insert(table)
                .values([InsertHealthHeld::new(
                    &held.kind,
                    id,
                    &held.units,
                    record.json,
                    &received_at,
                )])
                .on_conflict_do_nothing()
                .execute()?,
        );
        counts.added += added;
        counts.already_there += 1 - added;
    }
    remember_deleted(tx, s, &held.deleted)?;
    for id in &held.deleted {
        counts.deleted += changed(
            tx.delete(table)
                .r#where((eq(table.kind, &held.kind), eq(table.id, id)))
                .execute()?,
        );
    }
    Ok(counts)
}
