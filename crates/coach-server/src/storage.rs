//! The SQLite database: one connection behind a mutex, brought up to date at open (`upgrade`)
//! with the migrations `build.rs` generates from `schema.rs`. Modules run their queries with `read` (a deferred
//! transaction) or `write` (an immediate one), using the typed query builder.

use std::{error::Error, fs, path::Path, sync::Arc, time::Duration};

use coach_core::goals::Goal;
use coach_core::nutrition::{FoodEntry, RemovedFood};
use coach_core::sync::{EntityType, SINGLETON_ID};
use drizzle::{
    core::{
        expr::{Nullability, and, eq},
        types::DataType,
    },
    error::DrizzleError,
    migrations::Migration,
    sqlite::{
        TransactionConfig,
        prelude::{SQLiteInsertValue, SQLiteUpdateValue, SQLiteValue},
        rusqlite::{Drizzle, Transaction},
    },
};
#[cfg(test)]
use rusqlite::Connection;
use tokio::{
    sync::{Mutex, watch},
    task::spawn_blocking,
};

use crate::{supplements, sync::touch, upgrade::Upgrade};

pub use crate::schema::*;

pub type StorageError = Box<dyn Error + Send + Sync>;
pub type Tx<'a> = Transaction<'a, Schema>;
pub type DbResult<T> = Result<T, DrizzleError>;

/// What became of a correction.
#[derive(Debug, PartialEq, Eq)]
pub enum Changed {
    Done,
    Gone,
    /// It is no longer as it was seen.
    Differs,
}

/// The migrations `build.rs` generated into `drizzle/`, oldest first.
pub fn migrations() -> Vec<Migration> {
    drizzle::include_migrations!("./drizzle").to_vec()
}

/// The current time as stored in `*_at` columns.
pub fn now() -> String {
    time_text(crate::clock::now())
}

/// A time as stored in `*_at` columns: `YYYY-MM-DDTHH:MM:SS.sssZ`, UTC, so times compare as
/// text.
pub fn time_text(time: jiff::Timestamp) -> String {
    time.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

/// A value for a nullable column in an insert: `None` inserts NULL.
pub fn nullable<'a, T, U>(value: Option<T>) -> SQLiteInsertValue<'a, SQLiteValue<'a>, U>
where
    T: Into<SQLiteInsertValue<'a, SQLiteValue<'a>, U>>,
{
    value.map_or(SQLiteInsertValue::Null, Into::into)
}

/// A value for a nullable column in an update: `None` sets NULL.
pub fn set_nullable<'a, T, U, Target, N>(
    value: Option<T>,
) -> SQLiteUpdateValue<'a, SQLiteValue<'a>, U, Target, N>
where
    T: Into<SQLiteUpdateValue<'a, SQLiteValue<'a>, U, Target, N>>,
    Target: DataType,
    N: Nullability,
{
    value.map_or(SQLiteUpdateValue::Null, Into::into)
}

/// An error for a row that should exist inside the current transaction but doesn't.
pub fn vanished(what: &str) -> DrizzleError {
    DrizzleError::Other(format!("{what} vanished").into())
}

#[derive(Clone)]
pub struct CoachDb {
    db: Arc<Mutex<Drizzle<Schema>>>,
    changed: watch::Sender<()>,
    #[cfg(test)]
    feed_check: feed_check::FeedCheck,
}

impl CoachDb {
    pub fn open(path: &Path) -> Result<Self, StorageError> {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent)?;
        }
        let mut db = Upgrade::new(&migrations()).open(path)?;
        db.conn().busy_timeout(Duration::from_secs(2))?;
        #[cfg(test)]
        crate::clock::held::answer_sqlite(db.conn())?;
        let feed_id = uuid::Uuid::new_v4().simple().to_string();
        db.transaction(TransactionConfig::Immediate, |tx| {
            tx.insert(tx.schema().sync_feed)
                .values([InsertSyncFeed::new(feed_id).with_id(1)])
                .on_conflict_do_nothing()
                .execute()
        })?;
        #[cfg(test)]
        let feed_check = feed_check::FeedCheck::watch(db.conn())?;
        Ok(Self {
            db: Arc::new(Mutex::new(db)),
            changed: watch::Sender::default(),
            #[cfg(test)]
            feed_check,
        })
    }

    async fn run<T: Send + 'static>(
        &self,
        mode: TransactionConfig,
        work: impl FnOnce(&Tx<'_>, Schema) -> DbResult<T> + Send + 'static,
    ) -> Result<T, StorageError> {
        let mut db = self.db.clone().lock_owned().await;
        let clock = crate::clock::carry();
        Ok(
            spawn_blocking(move || clock.run(|| db.transaction(mode, |tx| work(tx, *tx.schema()))))
                .await??,
        )
    }

    /// Runs `work` in a deferred transaction, for reads.
    pub async fn read<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Tx<'_>, Schema) -> DbResult<T> + Send + 'static,
    ) -> Result<T, StorageError> {
        self.run(TransactionConfig::Deferred, work).await
    }

    /// Runs `work` in an immediate transaction: it commits when `work` returns `Ok`.
    pub async fn write<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Tx<'_>, Schema) -> DbResult<T> + Send + 'static,
    ) -> Result<T, StorageError> {
        #[cfg(test)]
        let work = self.feed_check.clone().around(work);
        let done = self.run(TransactionConfig::Immediate, work).await?;
        self.changed.send_replace(());
        Ok(done)
    }

    /// Hears of every write from now on.
    pub fn changes(&self) -> watch::Receiver<()> {
        self.changed.subscribe()
    }

    /// A `write` for test fixtures that put rows straight into mirrored tables.
    #[cfg(test)]
    pub async fn write_fixture<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Tx<'_>, Schema) -> DbResult<T> + Send + 'static,
    ) -> Result<T, StorageError> {
        self.run(TransactionConfig::Immediate, work).await
    }

    /// Makes every write fail, as a full disk does, until it is called with `false`.
    #[cfg(test)]
    pub async fn refuse_writes(&self, refuse: bool) {
        let db = self.db.lock().await;
        db.conn().pragma_update(None, "query_only", refuse).unwrap();
    }

    /// Runs an immediate transaction synchronously during startup/setup before the database is
    /// shared across concurrent tasks.
    pub fn write_sync<T>(
        &self,
        work: impl FnOnce(&Tx<'_>, Schema) -> DbResult<T>,
    ) -> Result<T, StorageError> {
        let mut db = self
            .db
            .try_lock()
            .map_err(|_| StorageError::from("database busy during synchronous initialization"))?;
        #[cfg(test)]
        let work = self.feed_check.clone().around(work);
        Ok(db.transaction(TransactionConfig::Immediate, |tx| work(tx, *tx.schema()))?)
    }

    pub async fn read_goal(&self) -> Result<(u32, Goal), StorageError> {
        self.read(|tx, s| {
            let row: Option<SelectPersonalGoal> = tx
                .select(())
                .from(s.personal_goal)
                .r#where(eq(s.personal_goal.id, 1))
                .get()?;
            Ok(row.map_or_else(|| (0, Goal::default()), |row| (row.version, row.payload)))
        })
        .await
    }

    /// Saves when `version` is current. A save that doesn't apply still succeeds when the
    /// stored goal already equals `goal` (a retry of a save that landed).
    pub async fn save_goal(&self, version: u32, goal: Goal) -> Result<bool, StorageError> {
        self.write(move |tx, s| {
            let goals = s.personal_goal;
            let row: Option<SelectPersonalGoal> =
                tx.select(()).from(goals).r#where(eq(goals.id, 1)).get()?;
            match row {
                None if version == 0 => {
                    tx.insert(goals)
                        .values([InsertPersonalGoal::new(1u32, goal).with_id(1)])
                        .execute()?;
                    touch(tx, s, EntityType::PersonalGoal, SINGLETON_ID)?;
                    Ok(true)
                }
                Some(row) if row.version == version => {
                    tx.update(goals)
                        .set(
                            UpdatePersonalGoal::default()
                                .with_version(version + 1)
                                .with_payload(goal),
                        )
                        .r#where(eq(goals.id, 1))
                        .execute()?;
                    touch(tx, s, EntityType::PersonalGoal, SINGLETON_ID)?;
                    Ok(true)
                }
                row => Ok(row.is_some_and(|row| row.payload == goal)),
            }
        })
        .await
    }

    /// A day's entries with their IDs, newest first.
    #[cfg(test)]
    pub async fn food_entries(
        &self,
        day: String,
    ) -> Result<Vec<(String, FoodEntry)>, StorageError> {
        self.read(move |tx, s| {
            let entries: Vec<SelectFoodLog> = tx
                .select(())
                .from(s.food_log)
                .r#where(eq(s.food_log.day, day))
                .order_by(drizzle::core::desc(s.food_log.id))
                .all()?;
            Ok(entries
                .into_iter()
                .map(|row| (row.request_id, row.payload))
                .collect())
        })
        .await
    }

    /// Logs once per `request_id`; a retry with the same entry succeeds. It stays in the day it
    /// was logged in, also when a new one has begun since.
    pub async fn log_food(
        &self,
        request_id: String,
        day: String,
        entry: FoodEntry,
    ) -> Result<bool, StorageError> {
        self.write(move |tx, s| {
            let food = s.food_log;
            let payload = serde_json::to_value(&entry)?;
            let inserted = tx
                .insert(food)
                .values([InsertFoodLog::new(&request_id, &day, entry)
                    .with_logged_at(now())
                    .with_zone(crate::clock::zone_name())])
                .on_conflict_do_nothing()
                .execute()?;
            if inserted == 1 {
                touch(tx, s, EntityType::FoodLog, &request_id)?;
                return Ok(true);
            }
            let receipt: Option<SelectFoodLog> = tx
                .select(())
                .from(food)
                .r#where(eq(food.request_id, request_id))
                .get()?;
            Ok(receipt.is_some_and(|receipt| {
                serde_json::to_value(&receipt.payload).ok() == Some(payload)
            }))
        })
        .await
    }

    /// Corrects an entry that is still as `was`; one that already is as `entry` is done.
    pub async fn change_food(
        &self,
        request_id: String,
        day: String,
        was: FoodEntry,
        entry: FoodEntry,
    ) -> Result<Changed, StorageError> {
        self.write(move |tx, s| {
            let food = s.food_log;
            let row: Option<SelectFoodLog> = tx
                .select(())
                .from(food)
                .r#where(and(eq(food.request_id, &request_id), eq(food.day, &day)))
                .get()?;
            let Some(row) = row else {
                return Ok(Changed::Gone);
            };
            if row.payload == entry {
                return Ok(Changed::Done);
            }
            if row.payload != was {
                return Ok(Changed::Differs);
            }
            tx.update(food)
                .set(UpdateFoodLog::default().with_payload(entry))
                .r#where(eq(food.id, row.id))
                .execute()?;
            touch(tx, s, EntityType::FoodLog, &request_id)?;
            Ok(Changed::Done)
        })
        .await
    }

    pub async fn remove_food(
        &self,
        request_id: String,
        day: String,
    ) -> Result<Option<RemovedFood>, StorageError> {
        self.write(move |tx, s| {
            let food = s.food_log;
            let row: Option<SelectFoodLog> = tx
                .select(())
                .from(food)
                .r#where(and(eq(food.request_id, &request_id), eq(food.day, &day)))
                .get()?;
            let Some(row) = row else {
                return Ok(None);
            };
            tx.delete(food).r#where(eq(food.id, row.id)).execute()?;
            touch(tx, s, EntityType::FoodLog, &request_id)?;
            supplements::left_diary(tx, s, &request_id)?;
            Ok(Some(RemovedFood {
                position: row.id,
                entry: row.payload,
                logged_at: row.logged_at,
                zone: row.zone,
            }))
        })
        .await
    }

    /// Puts a removed entry back in its place, or last when a later entry took that place. False
    /// when its ID now belongs to a different entry.
    pub async fn restore_food(
        &self,
        request_id: String,
        day: String,
        removed: RemovedFood,
    ) -> Result<bool, StorageError> {
        let RemovedFood {
            position,
            entry,
            logged_at,
            zone,
        } = removed;
        self.write(move |tx, s| {
            let food = s.food_log;
            let there: Option<SelectFoodLog> = tx
                .select(())
                .from(food)
                .r#where(eq(food.request_id, &request_id))
                .get()?;
            if let Some(row) = there {
                return Ok(row.day == day && row.payload == entry);
            }
            let row = InsertFoodLog::new(&request_id, &day, entry)
                .with_logged_at(nullable(logged_at))
                .with_zone(nullable(zone));
            let taken: Option<SelectFoodLog> = tx
                .select(())
                .from(food)
                .r#where(eq(food.id, position))
                .get()?;
            if taken.is_some() {
                tx.insert(food).values([row]).execute()?;
            } else {
                tx.insert(food).values([row.with_id(position)]).execute()?;
            }
            touch(tx, s, EntityType::FoodLog, &request_id)?;
            supplements::back_in_diary(tx, s, &request_id)?;
            Ok(true)
        })
        .await
    }
}

/// Fails a test when a transaction changes a mirrored table and doesn't record it in the feed.
#[cfg(test)]
mod feed_check {
    use std::{
        collections::BTreeSet,
        sync::{Arc, Mutex},
    };

    use drizzle::core::expr::gt;

    use super::*;
    use crate::sync::MIRRORED_TABLES;

    #[derive(Clone)]
    pub struct FeedCheck(Arc<Mutex<BTreeSet<String>>>);

    impl FeedCheck {
        pub fn watch(conn: &Connection) -> rusqlite::Result<Self> {
            let changed = Arc::new(Mutex::new(BTreeSet::new()));
            let seen = changed.clone();
            conn.update_hook(Some(move |_, _: &str, table: &str, _| {
                seen.lock().unwrap().insert(table.to_owned());
            }))?;
            Ok(Self(changed))
        }

        pub fn around<T>(
            self,
            work: impl FnOnce(&Tx<'_>, Schema) -> DbResult<T>,
        ) -> impl FnOnce(&Tx<'_>, Schema) -> DbResult<T> {
            let changed = self.0;
            move |tx, s| {
                changed.lock().unwrap().clear();
                let latest = |after: i64| -> DbResult<Vec<SelectSyncChange>> {
                    tx.select(())
                        .from(s.sync_change)
                        .r#where(gt(s.sync_change.seq, after))
                        .all()
                };
                let before = latest(0)?.iter().map(|row| row.seq).max().unwrap_or(0);
                let result = work(tx, s)?;
                let recorded = latest(before)?;
                let changed = std::mem::take(&mut *changed.lock().unwrap());
                for (table, entity) in MIRRORED_TABLES {
                    assert!(
                        !changed.contains(table)
                            || recorded
                                .iter()
                                .any(|row| row.entity_type == entity.as_str()),
                        "a write to {table} wasn't recorded in the change feed"
                    );
                }
                Ok(result)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn goals_save_once_per_version_and_a_retry_succeeds() {
        let (db, path) = crate::foods::tests::temp_db("goals");
        assert_eq!(db.read_goal().await.unwrap().0, 0);
        let goal = Goal {
            calories: Some(2200),
            cuisine_preferences: vec!["dominican".into(), "thai".into()],
            ..Goal::default()
        };
        assert!(db.save_goal(0, goal).await.unwrap());
        let (version, saved) = db.read_goal().await.unwrap();
        assert_eq!(version, 1);
        assert_eq!(saved.cuisine_preferences, ["dominican", "thai"]);

        let same = Goal {
            calories: Some(2200),
            cuisine_preferences: vec!["dominican".into(), "thai".into()],
            ..Goal::default()
        };
        assert!(db.save_goal(0, same).await.unwrap(), "a retry succeeds");
        assert!(!db.save_goal(0, Goal::default()).await.unwrap());
        assert!(db.save_goal(1, Goal::default()).await.unwrap());
        assert_eq!(db.read_goal().await.unwrap().0, 2);
        drop(db);
        let _ = fs::remove_file(path);
    }
}
