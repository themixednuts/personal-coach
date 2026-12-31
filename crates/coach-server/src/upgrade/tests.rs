//! Upgrades of a real old database: `tests/fixtures/databases/<migration>.sqlite3` was filled
//! by the server of that time, through its own endpoints, with invented rows in every table.
//!
//! Once a migration has run on an owner's database, add a database made by that version here
//! too, instead of changing an earlier one.

use std::{
    collections::BTreeMap,
    process::{Command, Stdio},
    time::Instant,
};

use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use drizzle::migrations::{
    DiffOptions, Schema as _, Snapshot, diff_with, generate::Plan, parser::SchemaParser,
};
use rusqlite::types::ValueRef;
use tower::ServiceExt as _;

use super::*;
use crate::storage::{CoachDb, migrations};

const OLD: &str = "20261222154516_real_warhawk";
/// Every version there is a database of, `OLD` first.
const VERSIONS: [&str; 6] = [
    OLD,
    "20261222162209_silky_captain_america",
    "20261224044128_great_scream",
    "20261224211851_big_toad",
    "20261224233828_high_vampiro",
    "20261225003115_blushing_hydra",
];
const CHILD: &str = "COACH_UPGRADE_TEST_DATABASE";

struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("coach-upgrade-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    /// With the old database in it.
    fn old(name: &str) -> Self {
        Self::of(name, OLD)
    }

    /// With the database of one version in it.
    fn of(name: &str, version: &str) -> Self {
        let place = Self::new(name);
        fs::copy(database_of(version), place.database()).unwrap();
        place
    }

    fn database(&self) -> PathBuf {
        self.0.join("coach.sqlite3")
    }

    fn copy(&self, migration: &str) -> PathBuf {
        self.0.join(format!("coach.before-{migration}.sqlite3"))
    }

    fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            // SQLite may leave an emptied journal until the next write.
            .filter(|name| !name.ends_with("-journal"))
            .collect();
        names.sort();
        names
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn old_database() -> PathBuf {
    database_of(OLD)
}

fn database_of(version: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/databases")
        .join(format!("{version}.sqlite3"))
}

type Row = BTreeMap<String, String>;

/// Every table's rows, each a value by column name.
type Rows = BTreeMap<String, Vec<Row>>;

fn rows(path: &Path) -> Rows {
    let conn = Connection::open(path).unwrap();
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_schema WHERE type = 'table'")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let read = |table: &String| {
        let mut statement = conn.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
        let columns: Vec<String> = statement
            .column_names()
            .into_iter()
            .map(Into::into)
            .collect();
        let mut rows: Vec<BTreeMap<String, String>> = statement
            .query_map([], |row| {
                columns
                    .iter()
                    .enumerate()
                    .map(|(at, name)| {
                        let value = match row.get_ref(at)? {
                            ValueRef::Text(text) => format!("{:?}", str::from_utf8(text).unwrap()),
                            other => format!("{other:?}"),
                        };
                        Ok((name.clone(), value))
                    })
                    .collect()
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        rows.sort();
        (table.clone(), rows)
    };
    tables.iter().map(read).collect()
}

/// Which column became which.
type Columns = &'static [(&'static str, &'static str)];

/// Tables a later one took over: the old name, the new one, and their columns.
const REPLACED: [(&str, &str, Columns); 2] = [
    (
        "cook_completion",
        "cook",
        &[
            ("request_id", "id"),
            ("request_body", "request_body"),
            ("recipe_id", "recipe_id"),
            ("day", "day"),
            ("response", "response"),
            ("created_at", "finished_at"),
        ],
    ),
    (
        "pantry_consumption",
        "pantry_event",
        &[
            ("request_id", "request_id"),
            ("item_id", "item_id"),
            ("amount_milli", "amount_milli"),
            ("unit", "amount_unit"),
            ("created_at", "created_at"),
        ],
    ),
];

/// Values a later version writes differently: the table, the column, the old value and the new.
const REWORDED: [(&str, &str, &str, &str); 1] =
    [("device_token", "platform", "shortcuts", "appleHealth")];

/// The migration that takes out what the app itself had made up.
const SAMPLES_GO: &str = "20261231100859_quick_chronomancer";

/// Columns that are gone on purpose: they marked what the app itself had made up.
const DROPPED: [(&str, &str); 2] = [("career_lead", "sample"), ("recipe", "sample")];

/// The training plan and its change are rewritten, so the feed's counter moves on: `dumbbell_weights_become_sizes`.
fn without_plan(table: &str, rows: &[Row]) -> Vec<Row> {
    let plan = |row: &Row| {
        table == "training_plan"
            || (table == "sqlite_sequence" && row["name"] == format!("{:?}", "sync_change"))
            || (table == "sync_change" && row["entity_type"] == format!("{:?}", "trainingPlan"))
    };
    rows.iter().filter(|row| !plan(row)).cloned().collect()
}

fn reworded(table: &str, rows: &[Row]) -> Vec<Row> {
    let mut rows = without_plan(table, rows);
    for (_, column) in DROPPED.iter().filter(|(of, _)| *of == table) {
        for row in &mut rows {
            row.remove(*column);
        }
    }
    for (_, column, old, new) in REWORDED.iter().filter(|(of, ..)| *of == table) {
        for value in rows.iter_mut().filter_map(|row| row.get_mut(*column)) {
            if *value == format!("{old:?}") {
                *value = format!("{new:?}");
            }
        }
    }
    rows.sort();
    rows
}

fn renamed<'a>(
    rows: &[Row],
    columns: &'a [(&'a str, &'a str)],
    name: impl Fn(&'a (&'a str, &'a str)) -> &'a str,
) -> Vec<Vec<String>> {
    rows.iter()
        .map(|row| columns.iter().map(|c| row[name(c)].clone()).collect())
        .collect()
}

/// Fails unless every row of `old` is in `new` with the same values. `new` may have tables and
/// columns of its own, and its list of migrations grows.
fn assert_kept(old: &Rows, new: &Rows) {
    for (table, before) in old {
        if let Some((_, target, columns)) = REPLACED.iter().find(|(from, ..)| from == table) {
            assert!(!new.contains_key(table), "{table} is still there");
            let mut before = renamed(before, columns, |(from, _)| from);
            let mut after = renamed(&new[*target], columns, |(_, to)| to);
            before.sort();
            after.sort();
            assert_eq!(before, after, "{table} isn't all in {target}");
            continue;
        }
        let after = new
            .get(table)
            .unwrap_or_else(|| panic!("the table {table} is gone"));
        let columns: Vec<&String> = before.iter().flat_map(|row| row.keys()).collect();
        let mut after: Vec<BTreeMap<String, String>> = without_plan(table, after)
            .iter()
            .map(|row| {
                let mut row = row.clone();
                row.retain(|column, _| columns.contains(&column));
                row
            })
            .collect();
        after.sort();
        // SQLite's own counters, and the list of migrations.
        if table == "sqlite_sequence" || table == Tracking::SQLITE.table.as_ref() {
            after.retain(|row| before.contains(row));
        }
        assert_eq!(reworded(table, before), after, "{table} changed");
    }
}

fn text(result: Result<Drizzle<Schema>, StorageError>) -> String {
    match result {
        Ok(_) => panic!("the database opened"),
        Err(error) => error.to_string(),
    }
}

fn snapshot(schema: &str) -> Snapshot {
    let parsed = SchemaParser::parse(schema);
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    Snapshot::from_parse_result(&parsed, Dialect::SQLite, None)
}

/// What drizzle-rs generates for a schema change.
fn plan(from: &str, to: &str) -> Plan {
    diff_with(&snapshot(from), &snapshot(to), &DiffOptions::new()).unwrap()
}

/// Adds a column to every table that SQLite can only add by rebuilding the table.
fn rebuild_every_table() -> Migration {
    let schema = include_str!("../schema.rs");
    let mut changed = String::new();
    let mut table = false;
    let mut tables = 0;
    for line in schema.lines() {
        changed.push_str(line);
        changed.push('\n');
        table |= line.starts_with("#[SQLiteTable");
        if table && line.starts_with("pub struct") {
            changed
                .push_str("#[column(default = strftime(\"%Y\", \"now\"))]\npub probe: String,\n");
            table = false;
            tables += 1;
        }
    }
    let plan = plan(schema, &changed);
    let rebuilt = |sql: &&String| sql.contains("RENAME TO");
    assert_eq!(plan.statements.iter().filter(rebuilt).count(), tables);
    Migration::new("20310101000000_rebuild", &plan.to_sql())
}

/// This version's migrations and later ones.
fn with(added: impl IntoIterator<Item = Migration>) -> Vec<Migration> {
    let mut all = migrations();
    all.extend(added);
    all
}

/// What the version that made the old database had.
fn baseline() -> Vec<Migration> {
    let first = migrations().remove(0);
    assert_eq!(first.tag(), OLD);
    vec![first]
}

// ---- What a version ships ----

#[test]
fn a_new_database_gets_the_declared_schema_and_no_copy() {
    let place = Place::new("new");
    let migrations = migrations();
    for _ in 0..2 {
        let db = Upgrade::new(&migrations).open(&place.database()).unwrap();
        assert_declared(&db);
        drop(db);
        assert_eq!(place.files(), ["coach.sqlite3"]);
    }
}

#[test]
fn every_old_database_keeps_every_row() {
    for version in VERSIONS {
        let mut tags = migrations().into_iter();
        let at = tags.position(|migration| migration.tag() == version);
        keeps_every_row(at.unwrap(), version);
    }
}

fn keeps_every_row(at: usize, version: &str) {
    let old = rows(&database_of(version));
    for (table, rows) in &old {
        assert!(!rows.is_empty(), "{table} has no data to lose");
    }
    let place = Place::of("real", version);
    let migrations = migrations();
    let db = Upgrade::new(&migrations).open(&place.database()).unwrap();
    assert_declared(&db);
    // The migration it ran is the one this version has.
    let hash: String = db
        .conn()
        .query_row(
            &format!(
                "SELECT hash FROM {} WHERE name = ?1",
                Tracking::SQLITE.table
            ),
            [version],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(hash, migrations[at].hash());
    drop(db);
    assert_kept(&old, &rows(&place.database()));
    if migrations.len() > at + 1 {
        assert_eq!(
            rows(&place.copy(migrations.last().unwrap().tag())),
            old,
            "the copy is the old database"
        );
    }
    // The server can work with it.
    CoachDb::open(&place.database()).unwrap();
}

/// Plans and workouts of every version still open, and the plan can make the next workout.
#[test]
fn every_old_plan_still_trains() {
    let work = async {
        for version in VERSIONS {
            let place = Place::of("trains", version);
            let app = crate::app(crate::Options {
                db_path: place.database(),
                media_dir: place.0.join("media"),
                internal_token: None,
                background: false,
                stand_ins: Default::default(),
            });
            let app = app.await.unwrap();
            let get = async |path: &str| {
                let request = Request::builder().uri(path).header("host", "127.0.0.1");
                let request = request.body(Body::empty()).unwrap();
                let answer = app.clone().oneshot(request).await.unwrap();
                let status = answer.status();
                let bytes = to_bytes(answer.into_body(), usize::MAX).await.unwrap();
                let body = String::from_utf8(bytes.to_vec()).unwrap();
                assert_eq!(status, 200, "{version} {path}: {body}");
                serde_json::from_str::<serde_json::Value>(&body).unwrap()
            };
            let saved = get("/v1/fitness/plan").await;
            assert!(saved["version"].as_u64().unwrap() > 0, "{version}: {saved}");
            get("/v1/fitness/plan/sessions?active=true").await;
            get("/v1/fitness/plan/progress").await;
            let today = get("/v1/fitness/plan/today").await;
            assert!(
                !today["exercises"].as_array().unwrap().is_empty(),
                "{version}: {today}"
            );
        }
    };
    let run = move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(work);
    };
    // Every router at once needs more than a test's own stack.
    let thread = std::thread::Builder::new().stack_size(8 * 1024 * 1024);
    thread.spawn(run).unwrap().join().unwrap();
}

/// `pantry_item` was rebuilt, and prices point at its rows.
#[test]
fn the_kitchen_ledger_keeps_prices_and_what_cooks_took() {
    let place = Place::of("ledger", VERSIONS[1]);
    let priced = |path: &Path| -> Vec<(String, String, i64)> {
        Connection::open(path)
            .unwrap()
            .prepare(
                "SELECT i.name, p.id, p.price_cents FROM price_observation p
                 JOIN pantry_item i ON i.id = p.pantry_item_id ORDER BY i.name",
            )
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    let before = priced(&place.database());
    assert!(before.len() >= 2);
    drop(Upgrade::new(&migrations()).open(&place.database()).unwrap());
    assert_eq!(priced(&place.database()), before);

    let conn = Connection::open(place.database()).unwrap();
    let lines: Vec<(String, String, Option<i64>, bool)> = conn
        .prepare(
            "SELECT i.name, e.kind, e.change_milli, e.cook_id IS NOT NULL FROM pantry_event e
             JOIN pantry_item i ON i.id = e.item_id WHERE e.created_at < '2031' ORDER BY e.seq",
        )
        .unwrap()
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let line =
        |name: &str, kind: &str, change| (name.into(), kind.into(), change, kind == "cooked");
    assert_eq!(
        lines,
        [
            // Uses by hand kept what was asked for, not what there was.
            line("White rice", "used", None),
            line("White rice", "used", None),
            line("Black beans", "used", None),
            // The onion was edited, the garlic never.
            line("Yellow onion", "cooked", None),
            line("Garlic", "cooked", Some(-3000)),
            line("Yellow onion", "cooked", None),
            line("Garlic", "cooked", Some(-3000)),
        ]
    );
}

/// Old plans listed only what the dumbbells weigh, in pounds.
#[test]
fn dumbbell_weights_become_sizes() {
    let place = Place::old("sizes");
    let read = |path: &Path| -> (u32, serde_json::Value, i64, i64) {
        Connection::open(path)
            .unwrap()
            .query_row(
                "SELECT p.version, p.payload, c.seq, (SELECT MAX(seq) FROM sync_change) FROM training_plan p
                 JOIN sync_change c ON c.entity_type = 'trainingPlan' AND c.entity_id = p.id",
                [],
                |row| { let plan: String = row.get(1)?; Ok((row.get(0)?, plan, row.get(2)?, row.get(3)?)) },
            )
            .map(|(version, plan, seq, last)| (version, serde_json::from_str(&plan).unwrap(), seq, last))
            .unwrap()
    };
    let (version, mut plan, _, last) = read(&place.database());
    drop(Upgrade::new(&migrations()).open(&place.database()).unwrap());
    let (new_version, new_plan, new_seq, _) = read(&place.database());

    // An app that kept the old plan can't save over the new one, and hears about it.
    assert_eq!(new_version, version + 1);
    assert!(new_seq > last);

    let sizes = [
        serde_json::json!({ "dumbbellRange": {
            "min": 5.0, "max": 50.0, "step": 2.5, "unit": "lb", "adjustable": false, "count": null
        } }),
        serde_json::json!({ "dumbbells": [
            { "weight": 10.0, "unit": "lb", "count": null },
            { "weight": 12.5, "unit": "lb", "count": null },
            { "weight": 20.0, "unit": "lb", "count": null }
        ] }),
        serde_json::json!({}),
    ];
    for (at, sizes) in sizes.into_iter().enumerate() {
        let place = plan["locations"][at].as_object_mut().unwrap();
        place.remove("dumbbellIncrements").unwrap();
        place.insert("sizes".into(), sizes);
    }
    assert_eq!(new_plan, plan, "nothing else changed");
    let read: coach_core::plan::TrainingPlan = serde_json::from_value(new_plan).unwrap();
    assert_eq!(read.validate(|_| true), []);
}

/// The database is exactly what `schema.rs` declares.
/// Until then the kinds below were answered with success and dropped.
#[test]
fn what_was_dropped_before_is_marked() {
    let place = Place::of("dropped", "20261224211851_big_toad");
    drop(CoachDb::open(&place.database()).unwrap());
    let conn = Connection::open(place.database()).unwrap();
    let marked: String = conn
        .query_row(
            "SELECT group_concat(kind, ' ') FROM (SELECT kind FROM health_receipt \
             WHERE dropped_until = received_at ORDER BY kind)",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        marked,
        "active_energy apple_exercise_time heart_rate heart_rate_variability resting_heart_rate \
         sleep_analysis step_count"
    );
}

/// Every table with a column that refers to `table`, which may be itself.
fn referring_to(conn: &Connection, table: &str) -> Vec<String> {
    conn.prepare(
        "SELECT DISTINCT m.name FROM sqlite_schema m, pragma_foreign_key_list(m.name) f
         WHERE m.type = 'table' AND f.\"table\" = ?1 ORDER BY 1",
    )
    .unwrap()
    .query_map([table], |row| row.get(0))
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

/// `career_lead` is made anew and `recipe` loses a column. With foreign keys on, `DROP TABLE`
/// deletes the rows first, and that would reach the tables that refer to them.
#[test]
fn only_cleared_invented_leads_go_and_everything_that_refers_to_the_rest_stays() {
    let mut all = migrations();
    let at = all
        .iter()
        .position(|migration| migration.tag() == SAMPLES_GO);
    let later = all.split_off(at.unwrap());
    let place = Place::of("samples", VERSIONS[VERSIONS.len() - 1]);
    let db = Upgrade::new(&all).open(&place.database()).unwrap();
    db.conn()
        .execute_batch(
            r#"DELETE FROM career_log; DELETE FROM career_lead;
            INSERT INTO career_lead(id, request_id, request_body, company, role, location, comp, stage, contact, fit, evidence,
                next_text, next_due_on, next_time, next_zone, sample, created_at, updated_at, deleted_at, version) VALUES
                ('own', 'request-own', '{"role":"Potter"}', 'Pretend Pots', 'Potter', 'Madeupville', '$10', 'interview', 'Somebody',
                 'Likes clay', '["a","b"]', 'Call the studio', '2027-01-04', '09:30', 'America/Chicago', 0,
                 '2026-12-01T01:02:03.004Z', '2026-12-02T01:02:03.004Z', NULL, 7),
                ('own-removed', 'request-removed', '{}', 'Example Works', 'Glazer', '', NULL, 'closed', NULL, NULL, '[]',
                 NULL, NULL, NULL, NULL, 0, '2026-12-01T01:02:03.004Z', '2026-12-03T01:02:03.004Z', '2026-12-03T01:02:03.004Z', 2),
                ('sample-kept', NULL, NULL, 'Invented Co', 'Engineer', 'Remote', '$20', 'applied', 'Nobody',
                 'Changed by the owner', '["c"]', 'Write to them', '2027-01-05', NULL, NULL, 1,
                 '2026-12-01T01:02:03.004Z', '2026-12-04T01:02:03.004Z', NULL, 3),
                ('sample-cleared', NULL, NULL, 'Made-up Studio', 'Engineer', '', NULL, 'sourced', NULL, NULL, '[]',
                 NULL, NULL, NULL, NULL, 1, '2026-12-01T01:02:03.004Z', '2026-12-05T01:02:03.004Z', '2026-12-05T01:02:03.004Z', 2);
            INSERT INTO career_log(lead_id, at, text) SELECT id, '2026-12-10T00:00:00.000Z', 'First of ' || id FROM career_lead;
            INSERT INTO career_log(lead_id, at, text) SELECT id, '2026-12-11T00:00:00.000Z', 'Second of ' || id FROM career_lead;
            INSERT INTO dinner(day, kind, recipe_id, passed, updated_at) SELECT '2027-01-02', 'cook', min(id), '[]', '2026-12-11T00:00:00.000Z' FROM recipe;"#,
        )
        .unwrap();
    let recipes = referring_to(db.conn(), "recipe");
    assert_eq!(referring_to(db.conn(), "career_lead"), ["career_log"]);
    assert!(recipes.len() > 5, "{recipes:?}");
    for table in &recipes {
        let count: i64 = (db.conn())
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap();
        assert!(count > 0, "{table} has no data to lose");
    }
    drop(db);

    let mut expected = rows(&place.database());
    all.extend(later);
    let db = Upgrade::new(&all).open(&place.database()).unwrap();
    let on: bool = (db.conn())
        .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
        .unwrap();
    assert!(on, "references are checked again");
    check(db.conn()).unwrap();
    assert_eq!(referring_to(db.conn(), "career_lead"), ["career_log"]);
    assert_eq!(referring_to(db.conn(), "recipe"), recipes);
    drop(db);

    let mut left = rows(&place.database());
    let text = |value: &str| format!("{value:?}");
    let mut leads: Vec<&String> = (left["career_lead"].iter()).map(|row| &row["id"]).collect();
    leads.sort();
    assert_eq!(
        leads,
        ["own", "own-removed", "sample-kept"].map(text).each_ref()
    );
    assert_eq!(left["career_log"].len(), 6);
    // Beside that, every value of every row of every table is what it was.
    for (table, column) in DROPPED {
        for row in expected.get_mut(table).unwrap() {
            assert!(row.remove(column).is_some());
        }
    }
    let gone = text("sample-cleared");
    let mut keep = |table: &str, column: &str| {
        let rows = expected.get_mut(table).unwrap();
        rows.retain(|row| row[column] != gone);
        rows.sort();
    };
    keep("career_lead", "id");
    keep("career_log", "lead_id");
    keep("recipe", "id");
    let ran = Tracking::SQLITE.table.as_ref();
    assert!(left.remove(ran).unwrap().len() > expected.remove(ran).unwrap().len());
    for (table, rows) in &expected {
        assert_eq!(Some(rows), left.get(table), "{table} changed");
    }
    assert_eq!(left.len(), expected.len());
}

fn assert_declared(db: &Drizzle<Schema>) {
    let live = db.introspect().unwrap();
    let diff = diff_with(&live, &Schema::new().to_snapshot(), &DiffOptions::new()).unwrap();
    assert!(diff.statements.is_empty(), "{:#?}", diff.statements);
}

// ---- Updates that work ----

#[test]
fn rebuilding_every_table_keeps_every_row() {
    let place = Place::old("rebuild");
    let all = with([rebuild_every_table()]);
    let old = rows(&old_database());
    drop(Upgrade::new(&all).open(&place.database()).unwrap());
    let new = rows(&place.database());
    assert_kept(&old, &new);
    assert!(new["recipe"].iter().all(|row| row.contains_key("probe")));

    let copy = place.copy("20310101000000_rebuild");
    assert_eq!(rows(&copy), old);
    assert_eq!(
        place.files(),
        [
            "coach.before-20310101000000_rebuild.sqlite3",
            "coach.sqlite3"
        ]
    );
    // Other programs can use it again, and opening it once more does nothing.
    let db = Upgrade::new(&all).open(&place.database()).unwrap();
    assert_eq!(rows(&place.database()), new);
    drop(db);
    assert_eq!(place.files().len(), 2);
}

#[test]
fn the_last_copies_are_kept() {
    let place = Place::old("keep");
    let mut all = migrations();
    fs::write(place.0.join("coach.before-x.sqlite3.partial"), "half").unwrap();
    fs::write(place.0.join("notes.sqlite3"), "not a copy").unwrap();
    for number in 1..=5 {
        all.push(Migration::new(
            &format!("2031010{number}000000_step"),
            &format!("CREATE TABLE step_{number} (id INTEGER PRIMARY KEY);"),
        ));
        drop(Upgrade::new(&all).open(&place.database()).unwrap());
        // Copies are kept by age, and some disks count that in hundredths of a second.
        std::thread::sleep(Duration::from_millis(30));
    }
    assert_eq!(
        place.files(),
        [
            "coach.before-20310103000000_step.sqlite3",
            "coach.before-20310104000000_step.sqlite3",
            "coach.before-20310105000000_step.sqlite3",
            "coach.sqlite3",
            "notes.sqlite3",
        ]
    );
}

// ---- Updates that don't ----

/// The database still holds what it did, for the version that made it, and says so.
fn assert_undone(place: &Place, error: &str, migration: &str) {
    let copy = place.copy(migration);
    assert!(
        error.starts_with("The database update didn't work, so it was undone."),
        "{error}"
    );
    assert!(error.contains(&copy.display().to_string()), "{error}");
    assert_eq!(error.lines().count(), 4, "{error}");
    let old = rows(&old_database());
    assert_eq!(rows(&copy), old);
    drop(
        Upgrade::new(&baseline())
            .open(&place.database())
            .expect("the old version still opens it"),
    );
    assert_eq!(rows(&place.database()), old);
}

#[test]
fn a_failure_partway_leaves_the_database_as_it_was() {
    let place = Place::old("partway");
    let bad = Migration::new(
        "20310102000000_bad",
        "DELETE FROM training_plan;\n--> statement-breakpoint\nINSERT INTO nowhere VALUES (1);",
    );
    let all = with([rebuild_every_table(), bad]);
    // Trying again at the next start doesn't add copies.
    for _ in 0..2 {
        let error = text(Upgrade::new(&all).open(&place.database()));
        assert!(error.contains("nowhere"), "{error}");
        assert_undone(&place, &error, "20310102000000_bad");
        assert_eq!(place.files().len(), 2);
    }
    // A version with the migration put right updates it.
    let fixed = with([rebuild_every_table()]);
    drop(Upgrade::new(&fixed).open(&place.database()).unwrap());
    assert_kept(&rows(&old_database()), &rows(&place.database()));
}

#[test]
fn a_disk_that_fills_up_partway_leaves_the_database_as_it_was() {
    let place = Place::old("full");
    let pages = fs::metadata(place.database()).unwrap().len() / 4096;
    let all = with([rebuild_every_table()]);
    let upgrade = Upgrade {
        max_pages: Some(u32::try_from(pages).unwrap() + 4),
        ..Upgrade::new(&all)
    };
    let error = text(upgrade.open(&place.database()));
    assert!(error.contains("full"), "{error}");
    assert_undone(&place, &error, "20310101000000_rebuild");
}

#[test]
fn a_disk_without_room_is_refused_before_anything_is_written() {
    let place = Place::old("room");
    let all = with([rebuild_every_table()]);
    let upgrade = Upgrade {
        free_space: |_| Ok(17_000_000),
        ..Upgrade::new(&all)
    };
    let error = text(upgrade.open(&place.database()));
    assert!(
        error.contains("needs 19 MB free and there is 17 MB. Nothing was changed."),
        "{error}"
    );
    assert_untouched(&place);
}

#[test]
fn without_a_copy_there_is_no_update() {
    let place = Place::old("no-copy");
    let all = with([rebuild_every_table()]);
    // A folder where the copy should go.
    let copy = place.copy("20310101000000_rebuild");
    fs::create_dir(&copy).unwrap();
    let error = text(Upgrade::new(&all).open(&place.database()));
    assert!(
        error.contains("it didn't start. Nothing was changed."),
        "{error}"
    );
    fs::remove_dir(&copy).unwrap();
    assert_untouched(&place);
}

#[test]
fn a_database_from_a_newer_version_is_refused_and_not_changed() {
    let place = Place::old("newer");
    let newer = with([rebuild_every_table()]);
    drop(Upgrade::new(&newer).open(&place.database()).unwrap());
    fs::remove_file(place.copy("20310101000000_rebuild")).unwrap();
    let before = fs::read(place.database()).unwrap();
    // Also when this version has a migration of its own to run.
    let other = Migration::new("20301231000000_other", "CREATE TABLE other (id INTEGER);");
    for older in [baseline(), with([other])] {
        let error = text(Upgrade::new(&older).open(&place.database()));
        assert!(error.contains("most likely a newer one"), "{error}");
        assert!(error.contains("20310101000000_rebuild"), "{error}");
        assert!(fs::read(place.database()).unwrap() == before);
        assert_eq!(place.files(), ["coach.sqlite3"]);
    }
}

#[test]
fn a_database_another_program_is_using_is_not_updated() {
    let place = Place::old("in-use");
    let all = with([rebuild_every_table()]);
    let upgrade = Upgrade {
        wait: Duration::from_millis(50),
        ..Upgrade::new(&all)
    };
    let other = Connection::open(place.database()).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    let error = text(upgrade.open(&place.database()));
    assert!(error.starts_with("Another program is using"), "{error}");
    drop(other);
    assert_untouched(&place);
}

#[test]
fn an_unsound_result_is_replaced_with_the_copy() {
    let place = Place::old("unsound");
    // Declares a column with missing values NOT NULL behind SQLite's back.
    let all = with([Migration::new(
        "20310101000000_unsound",
        "CREATE TABLE hidden (id INTEGER PRIMARY KEY, value TEXT);\n--> statement-breakpoint\n\
         INSERT INTO hidden VALUES (1, NULL);\n--> statement-breakpoint\n\
         PRAGMA writable_schema=ON;\n--> statement-breakpoint\n\
         UPDATE sqlite_schema SET sql = 'CREATE TABLE hidden (id INTEGER PRIMARY KEY, value TEXT NOT NULL)' WHERE name = 'hidden';\n--> statement-breakpoint\n\
         PRAGMA writable_schema=RESET;",
    )]);
    let error = text(Upgrade::new(&all).open(&place.database()));
    assert!(error.contains("the database isn't sound"), "{error}");
    assert_undone(&place, &error, "20310101000000_unsound");
}

fn assert_untouched(place: &Place) {
    assert!(fs::read(place.database()).unwrap() == fs::read(old_database()).unwrap());
    assert_eq!(place.files(), ["coach.sqlite3"]);
}

// ---- A kill during the update ----

/// Rebuilds every table, writes enough that SQLite has to change the database file before the
/// update is done, and never finishes.
fn endless() -> Vec<Migration> {
    let numbers = "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n";
    let endless = format!(
        "CREATE TABLE filler (value BLOB);\n--> statement-breakpoint\n\
         INSERT INTO filler {numbers} WHERE x < 12) SELECT randomblob(1000000) FROM n;\n\
         --> statement-breakpoint\n\
         INSERT INTO filler {numbers}) SELECT count(*) FROM n;"
    );
    with([
        rebuild_every_table(),
        Migration::new("20310102000000_endless", &endless),
    ])
}

#[test]
#[ignore = "a_kill_partway_leaves_the_database_as_it_was runs this as the server to kill"]
fn update_until_killed() {
    let path = std::env::var_os(CHILD).expect("started by the other test");
    let _ = Upgrade::new(&endless()).open(Path::new(&path));
    panic!("the endless update ended");
}

#[test]
fn a_kill_partway_leaves_the_database_as_it_was() {
    let place = Place::old("kill");
    let before = fs::metadata(place.database()).unwrap().len();
    let mut server = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "upgrade::tests::update_until_killed",
        ])
        .env(CHILD, place.database())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let started = Instant::now();
    loop {
        let size = fs::metadata(place.database()).unwrap().len();
        if size > before + 4_000_000 {
            break;
        }
        let ended = server.try_wait().unwrap();
        if ended.is_some() || started.elapsed() > Duration::from_secs(120) {
            let _ = server.kill();
            panic!("the update never got as far as the file: {size} bytes, {ended:?}");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    server.kill().unwrap();
    server.wait().unwrap();

    // The file is half updated. SQLite puts it right from its journal when it's next opened,
    // by the old version or by a new one.
    let journal = place.0.join("coach.sqlite3-journal");
    assert!(fs::metadata(&journal).unwrap().len() > 0);
    let old = rows(&old_database());
    let elsewhere = Place::new("kill-new");
    fs::copy(place.database(), elsewhere.database()).unwrap();
    fs::copy(&journal, elsewhere.0.join("coach.sqlite3-journal")).unwrap();

    drop(Upgrade::new(&baseline()).open(&place.database()).unwrap());
    assert_eq!(rows(&place.database()), old);
    assert_eq!(rows(&place.copy("20310102000000_endless")), old);

    let all = with([rebuild_every_table()]);
    drop(Upgrade::new(&all).open(&elsewhere.database()).unwrap());
    assert_kept(&old, &rows(&elsewhere.database()));
}
