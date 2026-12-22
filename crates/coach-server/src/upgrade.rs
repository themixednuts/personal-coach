//! Opens the database and brings it up to this version's schema without risking what's in it.
//!
//! drizzle-rs runs every waiting migration in one transaction, so one that fails, or a server
//! that is killed, leaves the database as it was. Around that, an update of a database that is
//! in use:
//! - refuses one a newer version has updated, before anything is written;
//! - checks there is room for the whole update;
//! - copies the database beside it (`coach.before-<migration>.sqlite3`) and checks the copy;
//! - checks the result, and puts the copy back if it isn't sound;
//! - keeps the last `KEEP` copies.
//!
//! Errors here are shown to the owner as they are.

use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

use drizzle::{
    Dialect,
    migrations::{Migration, Migrations, Tracking},
    sqlite::{pragma::Pragma, rusqlite::Drizzle},
};
use rusqlite::{
    Connection, ErrorCode, OpenFlags,
    backup::{Backup, StepResult},
};

use crate::storage::{Schema, StorageError};

/// How many copies from before updates are kept.
const KEEP: usize = 3;

/// Room asked for on top of what the update itself can take.
const SPARE_BYTES: u64 = 16 * 1024 * 1024;

pub struct Upgrade<'a> {
    migrations: &'a [Migration],
    /// Free bytes on the disk that holds a folder.
    free_space: fn(&Path) -> io::Result<u64>,
    /// How long to wait for another program to let go of the database.
    wait: Duration,
    /// Fails like a full disk once the database has this many pages.
    #[cfg(test)]
    max_pages: Option<u32>,
}

impl<'a> Upgrade<'a> {
    pub fn new(migrations: &'a [Migration]) -> Self {
        Self {
            migrations,
            free_space: |folder| fs4::available_space(folder),
            wait: Duration::from_secs(30),
            #[cfg(test)]
            max_pages: None,
        }
    }

    /// Opens the database at `path`, new or not, with every migration applied.
    pub fn open(&self, path: &Path) -> Result<Drizzle<Schema>, StorageError> {
        let (mut db, _) = Drizzle::<Schema>::new(Connection::open(path)?);
        db.conn().busy_timeout(self.wait)?;
        db.execute(Pragma::foreign_keys(true))?;
        #[cfg(test)]
        if let Some(pages) = self.max_pages {
            db.conn().pragma_update(None, "max_page_count", pages)?;
        }
        let set =
            Migrations::with_tracking(self.migrations.to_vec(), Dialect::SQLite, Tracking::SQLITE);

        let look = |conn: &Connection| waiting(conn, &set, path);
        let waiting = look(db.conn()).map_err(|error| in_use(error, path))?;
        if waiting.is_empty() {
            return Ok(db);
        }
        if !holds_data(db.conn(), &set)? {
            db.migrate(self.migrations, Tracking::SQLITE)?;
            return Ok(db);
        }

        // Nothing else may write between the copy and the update. Another server may have
        // updated the database while this one waited, so look again.
        lock(db.conn()).map_err(|error| in_use(error.into(), path))?;
        if let Some(last) = look(db.conn())?.last() {
            let copy = copy_path(path, last);
            self.check_room(path)?;
            self.update(&mut db, &set, path, &copy)?;
            println!(
                "Updated the database. A copy from before the update: {}",
                copy.display()
            );
        }
        unlock(db.conn())?;
        Ok(db)
    }

    fn update(
        &self,
        db: &mut Drizzle<Schema>,
        set: &Migrations,
        path: &Path,
        copy: &Path,
    ) -> Result<(), StorageError> {
        copy_to(db.conn(), copy).map_err(|error| {
            format!(
                "Personal Coach has to update its database, but couldn't make a sound copy of it \
                 first, so it didn't start. Nothing was changed.\n\
                 Database: {}\n\
                 Reason: {error}",
                path.display()
            )
        })?;
        let before = applied(db.conn(), set)?;
        let updated = db
            .migrate(self.migrations, Tracking::SQLITE)
            .map_err(StorageError::from)
            .and_then(|_| check(db.conn()));
        let Err(reason) = updated else {
            keep_latest(path);
            return Ok(());
        };
        let (database, copy_shown) = (path.display(), copy.display());
        let reason = first_line(&reason);
        Err(match undo(db, set, &before, copy) {
            Ok(()) => format!(
                "The database update didn't work, so it was undone. Your data is as it was before, \
                 and the version of Personal Coach you used last still works with it.\n\
                 Database: {database}\n\
                 A copy from before the update: {copy_shown}\n\
                 Reason: {reason}"
            ),
            Err(undoing) => format!(
                "The database update didn't work, and it couldn't be undone. Your data is safe in \
                 the copy from before the update. Don't start Personal Coach again until that copy \
                 has replaced the database.\n\
                 Database: {database}\n\
                 A copy from before the update: {copy_shown}\n\
                 Reason: {reason}\n\
                 Undoing it failed: {}",
                first_line(&undoing)
            ),
        }
        .into())
    }

    /// Fails when the disk hasn't room for the copy and the update. Not knowing how much is
    /// free doesn't stop it: running out of room is undone like any other failure.
    fn check_room(&self, path: &Path) -> Result<(), StorageError> {
        let size = fs::metadata(path)?.len();
        // The copy, the old pages SQLite keeps until the update is done, and the new ones
        // beside the old while tables are rebuilt.
        let needed = size * 3 + SPARE_BYTES;
        let folder = path
            .parent()
            .filter(|folder| !folder.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let Ok(free) = (self.free_space)(folder) else {
            return Ok(());
        };
        if free >= needed {
            return Ok(());
        }
        Err(format!(
            "Personal Coach has to update its database, but the disk is too full to do that \
             safely: it needs {} MB free and there is {} MB. Nothing was changed.\n\
             Free up some space, then start Personal Coach again.\n\
             Database: {}",
            needed.div_ceil(1_000_000),
            free / 1_000_000,
            path.display()
        )
        .into())
    }
}

/// The migrations the database has run.
fn applied(conn: &Connection, set: &Migrations) -> rusqlite::Result<Vec<String>> {
    if !conn.table_exists(None, set.table_name())? {
        return Ok(Vec::new());
    }
    conn.prepare(&set.applied_names_sql())?
        .query_map([], |row| row.get(0))?
        .collect()
}

/// The migrations the database hasn't run. Fails when it has run one this version doesn't
/// have: drizzle-rs would ignore that and use it as it is.
fn waiting(conn: &Connection, set: &Migrations, path: &Path) -> Result<Vec<String>, StorageError> {
    let applied = applied(conn, set)?;
    let unknown = applied
        .iter()
        .rfind(|name| set.all().iter().all(|known| known.name() != *name));
    if let Some(unknown) = unknown {
        return Err(format!(
            "This database was last used by another version of Personal Coach, most likely a \
             newer one, so this version didn't open it. Nothing was changed.\n\
             Start the version you used last instead.\n\
             Database: {}\n\
             Update this version doesn't have: {unknown}",
            path.display()
        )
        .into());
    }
    Ok(set
        .pending(&applied)
        .map(|migration| migration.name().to_owned())
        .collect())
}

/// Whether there is anything to lose: tables besides the list of migrations.
fn holds_data(conn: &Connection, set: &Migrations) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema
         WHERE type = 'table' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' AND name <> ?1)",
        [set.table_name()],
        |row| row.get(0),
    )
}

/// Keeps every other program out until `unlock`, also between transactions.
fn lock(conn: &Connection) -> rusqlite::Result<()> {
    conn.pragma_update(None, "locking_mode", "EXCLUSIVE")?;
    conn.execute_batch("BEGIN EXCLUSIVE; COMMIT")
}

fn unlock(conn: &Connection) -> rusqlite::Result<()> {
    conn.pragma_update(None, "locking_mode", "NORMAL")?;
    // SQLite lets go at the next read.
    conn.query_row("SELECT count(*) FROM sqlite_schema", [], |_| Ok(()))
}

fn in_use(error: StorageError, path: &Path) -> StorageError {
    let busy = error
        .downcast_ref::<rusqlite::Error>()
        .and_then(rusqlite::Error::sqlite_error_code)
        .is_some_and(|code| matches!(code, ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked));
    if !busy {
        return error;
    }
    format!(
        "Another program is using the database, so Personal Coach couldn't update it. Nothing was \
         changed.\n\
         Close the Personal Coach that is already running, then start it again.\n\
         Database: {}",
        path.display()
    )
    .into()
}

/// The rest is the SQL statement.
fn first_line(error: &StorageError) -> String {
    let error = error.to_string();
    error.lines().next().unwrap_or_default().to_owned()
}

/// Fails unless the whole database reads back as SQLite wrote it, with every row's references
/// in place.
fn check(conn: &Connection) -> Result<(), StorageError> {
    let found: String = conn.query_row("PRAGMA integrity_check(1)", [], |row| row.get(0))?;
    if found != "ok" {
        return Err(format!("the database isn't sound: {found}").into());
    }
    let mut broken = conn.prepare("PRAGMA foreign_key_check")?;
    if let Some(row) = broken.query([])?.next()? {
        let table: String = row.get(0)?;
        return Err(format!("a row in {table} refers to one that doesn't exist").into());
    }
    Ok(())
}

// ---- Copies ----

/// `coach.sqlite3` → `coach.before-<migration>.sqlite3`. A second try at the same update
/// replaces its own copy, so failing at every start doesn't fill the disk.
fn copy_path(path: &Path, migration: &str) -> PathBuf {
    let mut name = copy_prefix(path);
    name.push(migration);
    if let Some(extension) = path.extension() {
        name.push(".");
        name.push(extension);
    }
    path.with_file_name(name)
}

fn copy_prefix(path: &Path) -> OsString {
    let mut prefix = path.file_stem().unwrap_or_default().to_owned();
    prefix.push(".before-");
    prefix
}

/// Copies the open database to `copy`, which appears only once it is complete and checked.
fn copy_to(conn: &Connection, copy: &Path) -> Result<(), StorageError> {
    let mut partial = copy.as_os_str().to_owned();
    partial.push(".partial");
    let partial = PathBuf::from(partial);
    let made = write_copy(conn, &partial).and_then(|()| Ok(fs::rename(&partial, copy)?));
    if made.is_err() {
        // Gone already when it couldn't be created.
        let _ = fs::remove_file(&partial);
    }
    made
}

fn write_copy(conn: &Connection, partial: &Path) -> Result<(), StorageError> {
    // Also empties one that an interrupted start left behind.
    let file = fs::File::create(partial)?;
    if let Some(path) = conn.path().filter(|path| !path.is_empty()) {
        // It holds the same private data.
        file.set_permissions(fs::metadata(path)?.permissions())?;
    }
    let mut to = Connection::open_with_flags(partial, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    // A copy that is cut off is thrown away, so it needs no journal of its own.
    to.pragma_update(None, "journal_mode", "OFF")?;
    copy_pages(conn, &mut to)?;
    to.close().map_err(|(_, error)| error)?;
    file.sync_all()?;
    drop(file);
    check(&Connection::open_with_flags(
        partial,
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?)
}

fn copy_pages(from: &Connection, to: &mut Connection) -> Result<(), StorageError> {
    match Backup::new(from, to)?.step(-1)? {
        StepResult::Done => Ok(()),
        _ => Err("the database was in use while it was copied".into()),
    }
}

/// Leaves the database as it was before a failed update. SQLite has normally done so already;
/// if not, the copy is put back.
fn undo(
    db: &mut Drizzle<Schema>,
    set: &Migrations,
    before: &[String],
    copy: &Path,
) -> Result<(), StorageError> {
    let conn = db.conn();
    if !conn.is_autocommit() {
        // When this fails, so does the check below.
        let _ = conn.execute_batch("ROLLBACK");
    }
    if applied(conn, set).is_ok_and(|now| now == before) && check(conn).is_ok() {
        return Ok(());
    }
    let from = Connection::open_with_flags(copy, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    copy_pages(&from, db.conn_mut())?;
    check(db.conn())
}

/// Removes all but the newest copies, and any that an interrupted start left half made. One
/// that can't be removed only takes up room.
fn keep_latest(path: &Path) {
    let prefix = copy_prefix(path);
    let Some(Ok(entries)) = path.parent().map(|folder| {
        fs::read_dir(if folder.as_os_str().is_empty() {
            Path::new(".")
        } else {
            folder
        })
    }) else {
        return;
    };
    let (partial, mut copies): (Vec<_>, Vec<_>) = entries
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            name.as_encoded_bytes()
                .starts_with(prefix.as_encoded_bytes())
        })
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .partition(|(_, path)| path.extension().is_some_and(|ext| ext == "partial"));
    copies.sort();
    copies.truncate(copies.len().saturating_sub(KEEP));
    for (_, old) in partial.iter().chain(&copies) {
        if let Err(error) = fs::remove_file(old) {
            eprintln!("Couldn't remove the old copy {}: {error}", old.display());
        }
    }
}

#[cfg(test)]
mod tests;
