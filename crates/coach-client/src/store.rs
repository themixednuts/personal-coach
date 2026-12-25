//! The device's database: the mirror, the outbox and the place in the feed. Every method is one
//! short transaction.

use std::{
    fs,
    path::Path,
    sync::{Mutex, PoisonError},
};

use coach_core::sync::{Change, ChangePage, EntityType};
use drizzle::{
    core::{
        asc,
        expr::{and, eq, lt},
    },
    error::DrizzleError,
    migrations::Tracking,
    sqlite::{
        TransactionConfig,
        prelude::{SQLiteInsertValue, SQLiteUpdateValue},
        rusqlite::{Drizzle, Transaction},
    },
};
use rusqlite::Connection;
use serde_json::Value;

use crate::{
    ClientError, Mutation, MutationState, Record,
    routes::{self, Kind, Target},
    schema::*,
    transport::Method,
};

type Tx<'a> = Transaction<'a, Schema>;
type DbResult<T> = Result<T, DrizzleError>;

/// An outbox row with what its route says about it.
#[derive(Clone)]
pub struct Pending {
    pub seq: i64,
    pub request_id: String,
    pub method: Method,
    pub path: String,
    pub body: Value,
    pub base_version: Option<u32>,
    pub state: MutationState,
    pub attempts: u32,
    pub message: Option<String>,
    pub created_at: String,
    pub zone: Option<String>,
    pub target: Target,
}

impl Pending {
    fn from_row(row: SelectPendingMutation) -> DbResult<Self> {
        let method = Method::parse(&row.method).ok_or_else(|| corrupt("a method"))?;
        Ok(Self {
            target: routes::target(method, &row.path, &row.body, &row.request_id)
                .ok_or_else(|| corrupt("a queued write"))?,
            state: MutationState::parse(&row.state).ok_or_else(|| corrupt("a state"))?,
            seq: row.seq,
            request_id: row.request_id,
            method,
            path: row.path,
            body: row.body,
            base_version: row.base_version,
            attempts: row.attempts,
            message: row.message,
            created_at: row.created_at,
            zone: row.zone,
        })
    }

    /// The body to send, with the version it is based on.
    pub fn wire_body(&self) -> Option<Value> {
        let mut body = self.body.clone();
        if let (Some(fields), Some(version)) = (body.as_object_mut(), self.base_version) {
            fields.insert("version".to_owned(), version.into());
        }
        (!body.is_null()).then_some(body)
    }

    pub fn view(&self) -> Mutation {
        Mutation {
            request_id: self.request_id.clone(),
            method: self.method,
            path: self.path.clone(),
            body_json: (!self.body.is_null()).then(|| self.body.to_string()),
            base_version: self.base_version,
            entity_type: self.target.entity_type,
            entity_id: self.target.entity_id.clone(),
            state: self.state,
            attempts: self.attempts,
            message: self.message.clone(),
            created_at: self.created_at.clone(),
        }
    }
}

fn corrupt(what: &str) -> DrizzleError {
    DrizzleError::Other(format!("{what} can't be read").into())
}

fn now() -> String {
    jiff::Timestamp::now()
        .strftime("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string()
}

fn version_of(payload: &Value) -> Option<u32> {
    payload["version"].as_u64()?.try_into().ok()
}

pub struct Store {
    db: Mutex<Drizzle<Schema>>,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, ClientError> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).map_err(|_| ClientError::Storage)?;
        }
        let connection = Connection::open(path).map_err(|_| ClientError::Storage)?;
        let (mut db, _) = Drizzle::<Schema>::new(connection);
        Self::prepare(&mut db).map_err(|_| ClientError::Storage)?;
        Ok(Self { db: Mutex::new(db) })
    }

    fn prepare(db: &mut Drizzle<Schema>) -> DbResult<()> {
        let migrations = drizzle::include_migrations!("./drizzle").to_vec();
        db.migrate(&migrations, Tracking::SQLITE)?;
        db.transaction(TransactionConfig::Immediate, |tx| {
            tx.insert(tx.schema().sync_state)
                .values([InsertSyncState::new().with_id(1)])
                .on_conflict_do_nothing()
                .execute()?;
            Ok(())
        })
    }

    /// Storage errors carry no detail out: a message could quote a personal record.
    fn run<T>(
        &self,
        mode: TransactionConfig,
        work: impl FnOnce(&Tx<'_>, Schema) -> DbResult<T>,
    ) -> Result<T, ClientError> {
        // A panic mid-transaction rolled it back, so the database is still sound.
        let mut db = self.db.lock().unwrap_or_else(PoisonError::into_inner);
        db.transaction(mode, |tx| work(tx, *tx.schema()))
            .map_err(|_| ClientError::Storage)
    }

    fn read<T>(&self, work: impl FnOnce(&Tx<'_>, Schema) -> DbResult<T>) -> Result<T, ClientError> {
        self.run(TransactionConfig::Deferred, work)
    }

    fn write<T>(
        &self,
        work: impl FnOnce(&Tx<'_>, Schema) -> DbResult<T>,
    ) -> Result<T, ClientError> {
        self.run(TransactionConfig::Immediate, work)
    }

    // ---- Mirror ----

    pub fn records(&self, entity: EntityType) -> Result<Vec<Record>, ClientError> {
        self.read(|tx, s| {
            let rows: Vec<SelectMirrorRecord> = tx
                .select(())
                .from(s.mirror_record)
                .r#where(eq(s.mirror_record.entity_type, entity.as_str()))
                .order_by(asc(s.mirror_record.entity_id))
                .all()?;
            Ok(rows.into_iter().map(|row| to_record(entity, row)).collect())
        })
    }

    pub fn record(&self, entity: EntityType, id: &str) -> Result<Option<Record>, ClientError> {
        self.read(|tx, s| Ok(mirrored(tx, s, entity, id)?.map(|row| to_record(entity, row))))
    }

    pub fn state(&self) -> Result<SelectSyncState, ClientError> {
        self.read(sync_state)
    }

    /// Applies one page and moves on, together. The last page also settles the outbox. False
    /// when the copy was erased or started over since `generation` was read: the page no longer
    /// belongs here.
    pub fn apply(&self, page: ChangePage, generation: i64) -> Result<bool, ClientError> {
        self.write(|tx, s| {
            if sync_state(tx, s)?.generation != generation {
                return Ok(false);
            }
            for change in page.changes {
                apply_change(tx, s, change, generation)?;
            }
            tx.update(s.sync_state)
                .set(UpdateSyncState::default().with_since(page.next))
                .r#where(eq(s.sync_state.id, 1))
                .execute()?;
            if !page.has_more {
                tx.delete(s.mirror_record)
                    .r#where(lt(s.mirror_record.generation, generation))
                    .execute()?;
                settle(tx, s)?;
                tx.update(s.sync_state)
                    .set(UpdateSyncState::default().with_synced_at(now()))
                    .r#where(eq(s.sync_state.id, 1))
                    .execute()?;
            }
            Ok(true)
        })
    }

    /// Reads the feed from the start again. The old copy stays readable until the new one is
    /// complete.
    pub fn start_over(&self) -> Result<(), ClientError> {
        self.write(|tx, s| {
            let state = sync_state(tx, s)?;
            tx.update(s.sync_state)
                .set(
                    UpdateSyncState::default()
                        .with_since(SQLiteUpdateValue::Null)
                        .with_generation(state.generation + 1),
                )
                .r#where(eq(s.sync_state.id, 1))
                .execute()?;
            Ok(())
        })
    }

    pub fn erase(&self) -> Result<(), ClientError> {
        self.write(|tx, s| {
            let state = sync_state(tx, s)?;
            tx.delete(s.mirror_record).r#where(true).execute()?;
            tx.delete(s.pending_mutation).r#where(true).execute()?;
            tx.update(s.sync_state)
                .set(
                    UpdateSyncState::default()
                        .with_since(SQLiteUpdateValue::Null)
                        .with_synced_at(SQLiteUpdateValue::Null)
                        .with_told_zone(SQLiteUpdateValue::Null)
                        .with_generation(state.generation + 1),
                )
                .r#where(eq(s.sync_state.id, 1))
                .execute()?;
            Ok(())
        })
    }

    pub fn told_zone(&self, zone: String) -> Result<(), ClientError> {
        self.write(|tx, s| {
            tx.update(s.sync_state)
                .set(UpdateSyncState::default().with_told_zone(zone))
                .r#where(eq(s.sync_state.id, 1))
                .execute()?;
            Ok(())
        })
    }

    // ---- Outbox ----

    /// Queues a write once per request id: the same one again changes nothing, and a different
    /// one under a used id is refused (`None`).
    pub fn enqueue(
        &self,
        request_id: &str,
        method: Method,
        path: &str,
        body: Value,
        base_version: Option<u32>,
        zone: Option<String>,
    ) -> Result<Option<Pending>, ClientError> {
        self.write(|tx, s| {
            if let Some(row) = by_request(tx, s, request_id)? {
                let same = row.method == method.as_str()
                    && row.path == path
                    && row.body == body
                    && row.base_version == base_version;
                return same.then(|| Pending::from_row(row)).transpose();
            }
            tx.insert(s.pending_mutation)
                .values([InsertPendingMutation::new(
                    request_id,
                    method.as_str(),
                    path,
                    body,
                    now(),
                )
                .with_base_version(base_version.map_or(SQLiteInsertValue::Null, Into::into))
                .with_zone(zone.map_or(SQLiteInsertValue::Null, Into::into))])
                .execute()?;
            let row = by_request(tx, s, request_id)?.ok_or_else(|| corrupt("the new write"))?;
            Pending::from_row(row).map(Some)
        })
    }

    /// Oldest first.
    pub fn pending(&self) -> Result<Vec<Pending>, ClientError> {
        self.read(all_pending)
    }

    pub fn note_attempt(&self, seq: i64) -> Result<(), ClientError> {
        self.write(|tx, s| {
            let row: Option<SelectPendingMutation> = tx
                .select(())
                .from(s.pending_mutation)
                .r#where(eq(s.pending_mutation.seq, seq))
                .get()?;
            if let Some(row) = row {
                tx.update(s.pending_mutation)
                    .set(UpdatePendingMutation::default().with_attempts(row.attempts + 1))
                    .r#where(eq(s.pending_mutation.seq, seq))
                    .execute()?;
            }
            Ok(())
        })
    }

    /// Records the server's answer.
    pub fn answered(
        &self,
        seq: i64,
        state: MutationState,
        message: Option<String>,
    ) -> Result<(), ClientError> {
        self.write(|tx, s| {
            tx.update(s.pending_mutation)
                .set(
                    UpdatePendingMutation::default()
                        .with_state(state.as_str())
                        .with_message(message.map_or(SQLiteUpdateValue::Null, Into::into)),
                )
                .r#where(eq(s.pending_mutation.seq, seq))
                .execute()?;
            Ok(())
        })
    }

    /// Forgets a write that isn't accepted yet. False when there is none.
    pub fn discard(&self, request_id: &str) -> Result<bool, ClientError> {
        self.write(|tx, s| {
            let Some(row) = by_request(tx, s, request_id)? else {
                return Ok(false);
            };
            if row.state == MutationState::Sent.as_str() {
                return Ok(false);
            }
            tx.delete(s.pending_mutation)
                .r#where(eq(s.pending_mutation.seq, row.seq))
                .execute()?;
            Ok(true)
        })
    }

    /// Queues a conflicting edit again on top of `version`, as a new request in the same place.
    /// Later edits made on top of it move along.
    pub fn requeue(
        &self,
        request_id: &str,
        new_request_id: &str,
        version: u32,
    ) -> Result<bool, ClientError> {
        self.write(|tx, s| {
            let pending = all_pending(tx, s)?;
            let Some(edit) = pending
                .iter()
                .find(|p| p.request_id == request_id && p.state == MutationState::Conflict)
            else {
                return Ok(false);
            };
            tx.update(s.pending_mutation)
                .set(
                    UpdatePendingMutation::default()
                        .with_request_id(new_request_id)
                        .with_state(MutationState::Queued.as_str())
                        .with_attempts(0u32)
                        .with_message(SQLiteUpdateValue::Null)
                        .with_base_version(version),
                )
                .r#where(eq(s.pending_mutation.seq, edit.seq))
                .execute()?;
            for later in &pending {
                if later.seq > edit.seq
                    && later.state == MutationState::Queued
                    && later.target.kind == Kind::Versioned
                    && later.target.lane == edit.target.lane
                    && later.base_version == edit.base_version
                {
                    rebase(tx, s, later.seq, version)?;
                }
            }
            Ok(true)
        })
    }
}

fn to_record(entity: EntityType, row: SelectMirrorRecord) -> Record {
    Record {
        entity_type: entity,
        version: version_of(&row.payload),
        json: row.payload.to_string(),
        entity_id: row.entity_id,
        changed_at: row.changed_at,
    }
}

fn mirrored(
    tx: &Tx<'_>,
    s: Schema,
    entity: EntityType,
    id: &str,
) -> DbResult<Option<SelectMirrorRecord>> {
    tx.select(())
        .from(s.mirror_record)
        .r#where(and(
            eq(s.mirror_record.entity_type, entity.as_str()),
            eq(s.mirror_record.entity_id, id),
        ))
        .get()
}

fn sync_state(tx: &Tx<'_>, s: Schema) -> DbResult<SelectSyncState> {
    let row: Option<SelectSyncState> = tx
        .select(())
        .from(s.sync_state)
        .r#where(eq(s.sync_state.id, 1))
        .get()?;
    row.ok_or_else(|| corrupt("the sync state"))
}

fn apply_change(tx: &Tx<'_>, s: Schema, change: Change, generation: i64) -> DbResult<()> {
    let mirror = s.mirror_record;
    tx.delete(mirror)
        .r#where(and(
            eq(mirror.entity_type, &change.entity_type),
            eq(mirror.entity_id, &change.entity_id),
        ))
        .execute()?;
    if let Some(record) = change.record {
        tx.insert(mirror)
            .values([InsertMirrorRecord::new(
                change.entity_type,
                change.entity_id,
                record,
                change.changed_at,
                generation,
            )])
            .execute()?;
    }
    Ok(())
}

fn by_request(tx: &Tx<'_>, s: Schema, request_id: &str) -> DbResult<Option<SelectPendingMutation>> {
    tx.select(())
        .from(s.pending_mutation)
        .r#where(eq(s.pending_mutation.request_id, request_id))
        .get()
}

fn all_pending(tx: &Tx<'_>, s: Schema) -> DbResult<Vec<Pending>> {
    let rows: Vec<SelectPendingMutation> = tx
        .select(())
        .from(s.pending_mutation)
        .order_by(asc(s.pending_mutation.seq))
        .all()?;
    let mut writes: Vec<Pending> = Vec::with_capacity(rows.len());
    for row in rows {
        let mut write = Pending::from_row(row)?;
        // A set logged in a workout waits in the workout's lane, and correcting it doesn't name
        // the workout. It goes behind the set it corrects.
        if let Some(earlier) = writes.iter().rev().find(|earlier| {
            write.target.entity_id.is_some()
                && earlier.target.entity_type == write.target.entity_type
                && earlier.target.entity_id == write.target.entity_id
        }) {
            write.target.lane.clone_from(&earlier.target.lane);
        }
        writes.push(write);
    }
    Ok(writes)
}

fn rebase(tx: &Tx<'_>, s: Schema, seq: i64, version: u32) -> DbResult<()> {
    tx.update(s.pending_mutation)
        .set(UpdatePendingMutation::default().with_base_version(version))
        .r#where(eq(s.pending_mutation.seq, seq))
        .execute()?;
    Ok(())
}

/// The mirror now holds everything accepted so far. An edit queued behind an accepted one was
/// made knowing it, so when the version went up by exactly that one write, the edit moves up
/// with it. Any other version means someone else changed the entity too, and the server's 409
/// will say so.
fn settle(tx: &Tx<'_>, s: Schema) -> DbResult<()> {
    let pending = all_pending(tx, s)?;
    for sent in pending.iter().filter(|p| p.state == MutationState::Sent) {
        if sent.target.moves_version
            && let (Some(entity), Some(id)) = (sent.target.entity_type, &sent.target.entity_id)
            && let Some(version) =
                mirrored(tx, s, entity, id)?.and_then(|row| version_of(&row.payload))
        {
            for later in &pending {
                if later.seq > sent.seq
                    && later.state == MutationState::Queued
                    && later.target.kind == Kind::Versioned
                    && later.target.lane == sent.target.lane
                    && later.base_version.map(|base| base + 1) == Some(version)
                {
                    rebase(tx, s, later.seq, version)?;
                }
            }
        }
    }
    tx.delete(s.pending_mutation)
        .r#where(eq(s.pending_mutation.state, MutationState::Sent.as_str()))
        .execute()?;
    Ok(())
}
