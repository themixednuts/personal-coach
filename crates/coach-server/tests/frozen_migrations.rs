//! The build fails when a migration that databases may have run is edited or removed.

#[path = "../build_support/frozen.rs"]
mod frozen;

use std::{
    fs,
    path::{Path, PathBuf},
};

struct Folder(PathBuf);

impl Folder {
    /// Two migrations, already listed.
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("coach-frozen-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let folder = Self(root);
        folder.add("20310101000000_first");
        folder.add("20310201000000_second");
        frozen::check(&folder.0).unwrap_err();
        frozen::record(&folder.0).unwrap();
        frozen::check(&folder.0).unwrap();
        folder
    }

    fn add(&self, tag: &str) {
        let folder = self.0.join(tag);
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join("migration.sql"),
            format!("-- {tag}\nSELECT 1;\n"),
        )
        .unwrap();
        fs::write(folder.join("snapshot.json"), "{}\n").unwrap();
    }

    fn lock(&self) -> String {
        fs::read_to_string(self.0.join("migrations.lock")).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn an_edited_migration_or_snapshot_fails() {
    let folder = Folder::new("edited");
    for file in ["migration.sql", "snapshot.json"] {
        let path = folder.0.join("20310101000000_first").join(file);
        let text = fs::read_to_string(&path).unwrap();
        fs::write(&path, format!("{text} ")).unwrap();
        let error = frozen::check(&folder.0).unwrap_err();
        assert!(
            error.starts_with("20310101000000_first was edited."),
            "{error}"
        );
        // Windows line endings aren't an edit.
        fs::write(&path, text.replace('\n', "\r\n")).unwrap();
        frozen::check(&folder.0).unwrap();
    }
}

#[test]
fn a_removed_migration_or_list_fails() {
    let folder = Folder::new("removed");
    fs::remove_dir_all(folder.0.join("20310201000000_second")).unwrap();
    let error = frozen::check(&folder.0).unwrap_err();
    assert!(
        error.starts_with("20310201000000_second was removed."),
        "{error}"
    );
    folder.add("20310201000000_second");
    frozen::check(&folder.0).unwrap();
    fs::remove_file(folder.0.join("migrations.lock")).unwrap();
    let error = frozen::check(&folder.0).unwrap_err();
    assert!(error.contains("migrations.lock is missing"), "{error}");
}

#[test]
fn a_new_migration_is_added_to_the_list() {
    let folder = Folder::new("added");
    let before = folder.lock();
    folder.add("20310301000000_third");
    frozen::check(&folder.0).unwrap();
    frozen::record(&folder.0).unwrap();
    let after = folder.lock();
    assert!(after.starts_with(&before));
    assert!(
        after[before.len()..].starts_with("20310301000000_third "),
        "{after}"
    );
}

#[test]
fn this_repositorys_migrations_are_listed() {
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("drizzle");
    frozen::check(&out).unwrap();
    let lock = fs::read_to_string(out.join("migrations.lock")).unwrap();
    // The first one that holds an owner's data.
    assert!(lock.starts_with("20261222154516_real_warhawk "), "{lock}");
}
