//! Keeps migrations as they were once written. Databases record which migrations they ran, so
//! editing or removing one leaves them different from what `schema.rs` says, with nothing to
//! notice it. drizzle-rs doesn't check for that, so `drizzle/migrations.lock` lists each
//! migration with the hash of its files: `<tag> <migration.sql> <snapshot.json>`.

use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use drizzle_migrations::Migration;

const LOCK: &str = "migrations.lock";
const FILES: [&str; 2] = ["migration.sql", "snapshot.json"];

fn lock_path(out: &Path) -> PathBuf {
    out.join(LOCK)
}

/// The migration's line in the lock, or `None` when one of its files is missing.
fn line(out: &Path, tag: &str) -> Result<Option<String>, String> {
    let mut line = tag.to_owned();
    for file in FILES {
        let path = out.join(tag).join(file);
        match fs::read_to_string(&path) {
            Ok(text) => {
                line.push(' ');
                line.push_str(Migration::new(tag, &text.replace("\r\n", "\n")).hash());
            }
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(format!("{}: {error}", path.display())),
        }
    }
    Ok(Some(line))
}

/// The migration folders, oldest first.
fn tags(out: &Path) -> Result<Vec<String>, String> {
    let entries = match fs::read_dir(out) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("{}: {error}", out.display())),
    };
    let mut tags = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| error.to_string())?;
        if entry.path().join(FILES[0]).exists() {
            tags.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    tags.sort();
    Ok(tags)
}

/// Fails when a listed migration was edited or removed.
pub fn check(out: &Path) -> Result<(), String> {
    let lock = match fs::read_to_string(lock_path(out)) {
        Ok(lock) => lock,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return if tags(out)?.is_empty() {
                Ok(())
            } else {
                Err(format!(
                    "{} is missing. Restore it with git: it keeps migrations from changing.",
                    lock_path(out).display()
                ))
            };
        }
        Err(error) => return Err(format!("{}: {error}", lock_path(out).display())),
    };
    let mut changed = Vec::new();
    for listed in lock.lines().filter(|line| !line.is_empty()) {
        let tag = listed.split(' ').next().unwrap_or_default();
        match line(out, tag)? {
            Some(now) if now == listed => {}
            Some(_) => changed.push(format!("{tag} was edited")),
            None => changed.push(format!("{tag} was removed")),
        }
    }
    if changed.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{}.\nDatabases may already have run it, so a migration never changes. Restore {} with \
         git, then change src/schema.rs: the build writes a new migration for it.\n(A migration \
         you generated and never committed can go: delete its folder and its line in {LOCK}.)",
        changed.join(", "),
        out.display()
    ))
}

/// Lists the migrations that are new since the last build.
pub fn record(out: &Path) -> Result<(), String> {
    let mut lines = String::new();
    for tag in tags(out)? {
        let line = line(out, &tag)?.ok_or(format!("{tag} has no {}", FILES[1]))?;
        lines.push_str(&line);
        lines.push('\n');
    }
    let path = lock_path(out);
    // Writing an unchanged file would make cargo run the build script again.
    if fs::read_to_string(&path).is_ok_and(|lock| lock.replace("\r\n", "\n") == lines) {
        return Ok(());
    }
    fs::write(&path, lines).map_err(|error| format!("{}: {error}", path.display()))
}
