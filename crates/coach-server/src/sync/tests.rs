//! The feed read over the real server, with every domain written through its own endpoint.

use std::{collections::BTreeMap, path::PathBuf};

use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use coach_core::sync::SINGLETON_ID;
use tower::ServiceExt;

use super::*;
use crate::storage::{StorageError, UpdateSyncChange};

const DAY: &str = "2026-12-20";

struct World {
    app: Router,
    /// A second connection to the server's database.
    db: CoachDb,
    root: PathBuf,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Building the whole server needs more than a test thread's stack in debug builds.
fn on_big_stack<F: Future<Output = ()> + 'static>(test: fn() -> F) {
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(async {
                    tokio::time::timeout(std::time::Duration::from_secs(120), test())
                        .await
                        .expect("the test is stuck");
                })
        })
        .unwrap()
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
}

async fn world(name: &str) -> World {
    let root = std::env::temp_dir().join(format!(
        "coach-sync-{name}-{}-{}",
        std::process::id(),
        Timestamp::now().as_nanosecond()
    ));
    let db_path = root.join("coach.sqlite3");
    let app = Box::pin(crate::app(crate::Options {
        db_path: db_path.clone(),
        media_dir: root.join("media"),
        internal_token: None,
        background: false,
        stand_ins: Default::default(),
    }))
    .await
    .unwrap();
    let db = CoachDb::open(&db_path).unwrap();
    World { app, db, root }
}

impl World {
    async fn send(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", "127.0.0.1");
        let request = match body {
            Some(body) => request
                .header("content-type", "application/json")
                .body(Body::from(body.to_string())),
            None => request.body(Body::empty()),
        }
        .unwrap();
        let response = Box::pin(self.app.clone().oneshot(request)).await.unwrap();
        let status = response.status().as_u16();
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body = serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
        (status, body)
    }

    async fn ok(&self, method: &str, path: &str, body: Option<Value>) -> Value {
        let (status, answer) = self.send(method, path, body).await;
        assert!(
            (200..300).contains(&status),
            "{method} {path}: {status} {answer}"
        );
        answer
    }

    async fn page(&self, since: &str, limit: usize) -> ChangePage {
        let path = format!("/v1/sync/changes?since={since}&limit={limit}");
        serde_json::from_value(self.ok("GET", &path, None).await).unwrap()
    }

    /// Every page from `since`, and the last cursor.
    async fn pull(&self, since: &str, limit: usize) -> (Vec<Change>, String) {
        let (mut changes, mut since) = (Vec::new(), since.to_owned());
        loop {
            let page = self.page(&since, limit).await;
            changes.extend(page.changes);
            since = page.next;
            if !page.has_more {
                return (changes, since);
            }
        }
    }

    /// The single change since `since`, moving it on.
    async fn next(&self, since: &mut String) -> Change {
        let (mut changes, next) = self.pull(since, 100).await;
        *since = next;
        assert_eq!(changes.len(), 1, "{changes:#?}");
        changes.remove(0)
    }

    async fn add_item(&self, request_id: &str, name: &str) -> String {
        let item = self
            .ok(
                "POST",
                "/v1/pantry",
                Some(json!({
                    "requestId": request_id, "name": name, "quantity": 2, "unit": "each",
                    "location": "pantry"
                })),
            )
            .await;
        item["id"].as_str().unwrap().to_owned()
    }
}

fn expect(change: &Change, entity: EntityType, id: &str, op: ChangeOp) {
    assert_eq!(
        (
            change.entity_type.as_str(),
            change.entity_id.as_str(),
            change.op
        ),
        (entity.as_str(), id, op)
    );
    assert_eq!(change.record.is_some(), op == ChangeOp::Upsert);
}

fn gym_plan() -> Value {
    json!({
        "version": 0, "goal": "strength", "experience": "intermediate", "daysPerWeek": 1,
        "preferredDays": ["mon"], "sessionMinutes": 45, "splitMode": "automatic",
        "locations": [{
            "id": "home", "name": "Home", "isDefault": true, "equipment": [],
            "sizes": {}
        }],
        "limitations": [], "exercisePrefs": {}, "units": "lb", "defaultRestSec": null,
        "includeWarmup": true
    })
}

#[test]
fn every_mirrored_domain_is_in_the_feed() {
    on_big_stack(|| async {
        let world = world("domains").await;
        // From the start: the catalog recipes and sample leads the server begins with.
        let (first, mut since) = world.pull("0", 200).await;
        let count = |entity: EntityType| {
            first
                .iter()
                .filter(|change| change.entity_type == entity.as_str())
                .count()
        };
        assert!(count(EntityType::Recipe) > 0 && count(EntityType::CareerLead) > 0);
        assert_eq!(
            count(EntityType::Recipe) + count(EntityType::CareerLead),
            first.len()
        );
        let since = &mut since;

        // Fitness.
        let plan = world.ok("PUT", "/v1/fitness/plan", Some(gym_plan())).await;
        let change = world.next(since).await;
        expect(
            &change,
            EntityType::TrainingPlan,
            SINGLETON_ID,
            ChangeOp::Upsert,
        );
        assert_eq!(change.record, Some(plan));

        let session = world
            .ok(
                "POST",
                "/v1/fitness/plan/sessions",
                Some(json!({ "requestId": uuid::Uuid::new_v4() })),
            )
            .await;
        let session_id = session["id"].as_str().unwrap().to_owned();
        let session_path = format!("/v1/fitness/plan/sessions/{session_id}");
        let change = world.next(since).await;
        expect(
            &change,
            EntityType::WorkoutSession,
            &session_id,
            ChangeOp::Upsert,
        );
        assert_eq!(change.record, Some(session.clone()));

        world.ok("DELETE", &session_path, None).await;
        let change = world.next(since).await;
        expect(
            &change,
            EntityType::WorkoutSession,
            &session_id,
            ChangeOp::Delete,
        );

        let session = world
            .ok(
                "POST",
                "/v1/fitness/plan/sessions",
                Some(json!({ "requestId": uuid::Uuid::new_v4() })),
            )
            .await;
        let session_id = session["id"].as_str().unwrap().to_owned();
        let session_path = format!("/v1/fitness/plan/sessions/{session_id}");
        world.next(since).await;
        let exercise = &session["workout"]["exercises"][0];
        let set_id = uuid::Uuid::new_v4().to_string();
        let mut set = json!({
            "requestId": set_id, "exerciseId": exercise["exerciseId"],
            "workoutSessionId": session_id
        });
        let effort = if exercise["prescription"]["kind"] == "seconds" {
            "durationSec"
        } else {
            "reps"
        };
        set[effort] = json!(8);
        world
            .ok("POST", "/v1/fitness/plan/sets", Some(set.clone()))
            .await;
        let (changes, next) = world.pull(since, 100).await;
        *since = next;
        assert_eq!(changes.len(), 2, "the set and its workout");
        expect(
            &changes[0],
            EntityType::TrainingSet,
            &set_id,
            ChangeOp::Upsert,
        );
        let record = changes[0].record.as_ref().unwrap();
        assert_eq!(record["exerciseId"], exercise["exerciseId"]);
        assert_eq!(record[effort], 8);
        assert_eq!(record["workoutSessionId"], session_id);
        expect(
            &changes[1],
            EntityType::WorkoutSession,
            &session_id,
            ChangeOp::Upsert,
        );
        assert_eq!(
            changes[1].record,
            Some(world.ok("GET", &session_path, None).await)
        );
        // A retry changes nothing, so the feed stays put.
        world.ok("POST", "/v1/fitness/plan/sets", Some(set)).await;
        assert!(world.pull(since, 100).await.0.is_empty());
        world
            .ok("POST", &format!("{session_path}/finish"), None)
            .await;
        let change = world.next(since).await;
        assert!(change.record.unwrap()["finishedAt"].is_string());

        // Goals, diary, preferences.
        world
            .ok(
                "PUT",
                "/v1/goals",
                Some(json!({
                    "version": 0, "weightLb": "", "heightIn": "", "exercise": "",
                    "calories": "2200", "proteinG": "", "fatG": "", "cuisinePreferences": []
                })),
            )
            .await;
        let change = world.next(since).await;
        expect(
            &change,
            EntityType::PersonalGoal,
            SINGLETON_ID,
            ChangeOp::Upsert,
        );
        assert_eq!(
            change.record,
            Some(world.ok("GET", "/v1/goals", None).await)
        );

        let food_id = uuid::Uuid::new_v4().to_string();
        world
            .ok(
                "POST",
                &format!("/v1/nutrition/diary/{DAY}"),
                Some(json!({
                    "requestId": food_id, "name": "Oats", "portion": "1 cup",
                    "source": "packageLabel", "calories": "300", "proteinG": "", "carbsG": "",
                    "fatG": ""
                })),
            )
            .await;
        let change = world.next(since).await;
        expect(&change, EntityType::FoodLog, &food_id, ChangeOp::Upsert);
        let record = change.record.unwrap();
        assert_eq!(
            (&record["day"], &record["name"]),
            (&json!(DAY), &json!("Oats"))
        );
        assert_eq!(record["proteinG"], Value::Null, "unknown stays unknown");

        // Undo takes the entry back, on every device; asking twice changes nothing more.
        let diary = format!("/v1/nutrition/diary/{DAY}");
        let entry = format!("{diary}/{food_id}");
        let listed = world.ok("GET", &diary, None).await;
        assert_eq!(listed["entries"][0]["requestId"], json!(food_id));
        let removed = world.ok("DELETE", &entry, None).await;
        assert_eq!(removed["entry"]["name"], json!("Oats"));
        let change = world.next(since).await;
        expect(&change, EntityType::FoodLog, &food_id, ChangeOp::Delete);
        assert_eq!(change.record, None);
        let left = world.ok("GET", &diary, None).await;
        assert_eq!(left["entries"], json!([]));
        assert_eq!(world.ok("DELETE", &entry, None).await, Value::Null);
        world.ok("PUT", &entry, Some(removed.clone())).await;
        let change = world.next(since).await;
        expect(&change, EntityType::FoodLog, &food_id, ChangeOp::Upsert);
        assert_eq!(world.ok("GET", &diary, None).await, listed);
        world.ok("PUT", &entry, Some(removed)).await;
        world.ok("DELETE", &entry, None).await;
        world.next(since).await;

        let prefs = world
            .ok(
                "PUT",
                "/v1/preferences",
                Some(json!({ "version": 0, "pantryStaples": ["water"] })),
            )
            .await;
        let change = world.next(since).await;
        expect(
            &change,
            EntityType::AppPreferences,
            SINGLETON_ID,
            ChangeOp::Upsert,
        );
        assert_eq!(change.record, Some(prefs));

        // Body and health.
        let weight = world
            .ok(
                "POST",
                "/v1/body/weight",
                Some(json!({ "requestId": "weight-0001", "weightLb": 180.4 })),
            )
            .await;
        let weight_id = weight["id"].as_str().unwrap();
        let change = world.next(since).await;
        expect(&change, EntityType::BodyWeight, weight_id, ChangeOp::Upsert);
        let record = change.record.unwrap();
        assert_eq!(record["weightLb"], 180.4);
        assert!(record.get("deltaLb").is_none());
        for (method, path, op) in [
            (
                "DELETE",
                format!("/v1/body/weight/{weight_id}"),
                ChangeOp::Delete,
            ),
            (
                "POST",
                format!("/v1/body/weight/{weight_id}/restore"),
                ChangeOp::Upsert,
            ),
        ] {
            world.ok(method, &path, None).await;
            expect(
                &world.next(since).await,
                EntityType::BodyWeight,
                weight_id,
                op,
            );
        }

        let health = world
            .ok(
                "PUT",
                "/v1/health/status",
                Some(json!({ "deviceId": "phone", "linked": true, "version": 0 })),
            )
            .await;
        let change = world.next(since).await;
        expect(&change, EntityType::HealthDevice, "phone", ChangeOp::Upsert);
        assert_eq!(change.record, Some(health["devices"][0].clone()));

        // Career, with its log.
        let lead = world
            .ok(
                "POST",
                "/v1/career",
                Some(json!({ "requestId": "lead-0001", "company": "Acme", "role": "Engineer" })),
            )
            .await;
        let lead_path = format!("/v1/career/{}", lead["id"].as_str().unwrap());
        world.next(since).await;
        world
            .ok(
                "POST",
                &format!("{lead_path}/log"),
                Some(json!({ "requestId": "log-00001", "text": "Called" })),
            )
            .await;
        let change = world.next(since).await;
        assert_eq!(change.record, Some(world.ok("GET", &lead_path, None).await));
        assert_eq!(change.record.unwrap()["log"][0]["text"], "Called");

        // Today's check-offs.
        let done = world
            .ok("PUT", "/v1/schedule/blocks/block-1/done", None)
            .await;
        let change = world.next(since).await;
        expect(
            &change,
            EntityType::ScheduleDone,
            "block-1",
            ChangeOp::Upsert,
        );
        assert_eq!(change.record, Some(done));
        world
            .ok("PUT", "/v1/schedule/blocks/block-1/done", None)
            .await;
        assert!(world.pull(since, 100).await.0.is_empty());
        world
            .ok("DELETE", "/v1/schedule/blocks/block-1/done", None)
            .await;
        expect(
            &world.next(since).await,
            EntityType::ScheduleDone,
            "block-1",
            ChangeOp::Delete,
        );
    });
}

#[test]
fn pantry_and_recipe_records_follow_what_they_hold() {
    on_big_stack(|| async {
        let world = world("pantry").await;
        let (_, mut since) = world.pull("", 200).await;
        let since = &mut since;
        let id = world.add_item("item-0001", "Tomato paste").await;
        world.next(since).await;
        world
            .ok(
                "POST",
                &format!("/v1/pantry/{id}/price"),
                Some(json!({ "requestId": "price-001", "cents": 129 })),
            )
            .await;
        let change = world.next(since).await;
        let price = change.record.unwrap()["price"].clone();
        assert_eq!(price["cents"], 129);
        // Deleting a price changes the item that holds it.
        world
            .ok(
                "DELETE",
                &format!("/v1/prices/{}", price["id"].as_str().unwrap()),
                None,
            )
            .await;
        let change = world.next(since).await;
        expect(&change, EntityType::PantryItem, &id, ChangeOp::Upsert);
        assert!(change.record.unwrap()["price"]["deletedAt"].is_string());
        world.ok("DELETE", &format!("/v1/pantry/{id}"), None).await;
        expect(
            &world.next(since).await,
            EntityType::PantryItem,
            &id,
            ChangeOp::Delete,
        );
        // A change to what a deleted item holds doesn't bring it back.
        world
            .ok(
                "POST",
                &format!("/v1/prices/{}/restore", price["id"].as_str().unwrap()),
                None,
            )
            .await;
        expect(
            &world.next(since).await,
            EntityType::PantryItem,
            &id,
            ChangeOp::Delete,
        );

        let recipes = world.ok("GET", "/v1/recipes", None).await;
        let base = recipes[0]["id"].as_str().unwrap();
        let mine = world
            .ok(
                "POST",
                &format!("/v1/recipes/{base}/variations"),
                Some(json!({ "requestId": "variation-1", "servings": 7 })),
            )
            .await;
        let change = world.next(since).await;
        let mine_id = mine["id"].as_str().unwrap();
        expect(&change, EntityType::Recipe, mine_id, ChangeOp::Upsert);
        let mut expected = world
            .ok("GET", &format!("/v1/recipes/{mine_id}"), None)
            .await;
        for left_out in ["variations", "mergeSuggestions", "nutrition", "avoided"] {
            assert!(expected.as_object_mut().unwrap().remove(left_out).is_some());
        }
        assert_eq!(change.record, Some(expected));
        world
            .ok("DELETE", &format!("/v1/recipes/{mine_id}"), None)
            .await;
        expect(
            &world.next(since).await,
            EntityType::Recipe,
            mine_id,
            ChangeOp::Delete,
        );
    });
}

#[test]
fn paging_reads_each_entity_even_when_it_changes_midway() {
    on_big_stack(|| async {
        let world = world("paging").await;
        let mut ids = Vec::new();
        for n in 0..7 {
            ids.push(
                world
                    .add_item(&format!("item-000{n}"), &format!("Item {n}"))
                    .await,
            );
        }
        let (all, _) = world.pull("0", 200).await;
        let first = world.page("0", 3).await;
        assert!(first.has_more && first.changes.len() == 3);
        // Edit something already read, and delete something not read yet.
        world
            .ok(
                "PATCH",
                &format!("/v1/pantry/{}", ids[0]),
                Some(json!({ "version": 1, "quantity": 9 })),
            )
            .await;
        world
            .ok("DELETE", &format!("/v1/pantry/{}", ids[6]), None)
            .await;
        let (rest, next) = world.pull(&first.next, 3).await;
        let mut copy = BTreeMap::new();
        let mut last_seq = 0;
        for change in first.changes.into_iter().chain(rest) {
            assert!(change.seq > last_seq, "in order");
            last_seq = change.seq;
            match change.record {
                Some(record) => copy.insert((change.entity_type, change.entity_id), record),
                None => copy.remove(&(change.entity_type, change.entity_id)),
            };
        }
        assert_eq!(copy.len(), all.len() - 1);
        let key = |id: &str| ("pantryItem".to_owned(), id.to_owned());
        assert_eq!(copy[&key(&ids[0])]["quantity"], 9.0);
        assert!(!copy.contains_key(&key(&ids[6])));
        assert!(world.pull(&next, 3).await.0.is_empty());
    });
}

#[test]
fn budget_data_never_enters_the_feed() {
    on_big_stack(|| async {
        let world = world("budget").await;
        let (_, since) = world.pull("0", 200).await;
        let cash = world
            .ok(
                "POST",
                "/v1/money/cash",
                Some(json!({ "requestId": "cash-00001", "amountCents": 640, "memo": "coffee" })),
            )
            .await;
        assert_eq!(cash["outcome"], "needsDetails");
        world.ok("PUT", "/v1/money/groceries/tx-1/skip", None).await;
        assert!(world.pull(&since, 100).await.0.is_empty());
        for entity in EntityType::ALL {
            let name = entity.as_str().to_lowercase();
            assert!(!name.contains("budget") && !name.contains("grocery"));
        }
    });
}

#[test]
fn a_cursor_the_feed_cannot_continue_from_is_refused() {
    on_big_stack(|| async {
        let world = world("cursor").await;
        let gone = |answer: (u16, Value)| {
            assert_eq!(answer.0, 410, "{}", answer.1);
            assert_eq!(answer.1["code"], RESYNC_REQUIRED);
        };
        let ask = async |since: &str| {
            Box::pin(world.send("GET", &format!("/v1/sync/changes?since={since}"), None)).await
        };
        for bad in ["5", "x.1", "x.1.2.3", "x.-1.2", ".1.2", "x.1.y"] {
            assert_eq!(ask(bad).await.0, 422, "{bad}");
        }
        for bad in ["0", "201", "x"] {
            let path = format!("/v1/sync/changes?limit={bad}");
            assert_eq!(world.send("GET", &path, None).await.0, 422, "{bad}");
        }
        let (_, since) = world.pull("0", 200).await;
        let cursor = Cursor::parse(&since).unwrap();
        gone(
            ask(&Cursor {
                feed_id: "another".into(),
                ..cursor.clone()
            }
            .text())
            .await,
        );
        gone(
            ask(&Cursor {
                seq: cursor.seq + 1,
                ..cursor.clone()
            }
            .text())
            .await,
        );
        gone(
            ask(&Cursor {
                base: cursor.base + 1,
                ..cursor
            }
            .text())
            .await,
        );

        // A device last synced here; then an item is deleted, and the delete gets old.
        let id = world.add_item("item-0001", "Lime").await;
        let (_, stale) = world.pull(&since, 100).await;
        world.ok("DELETE", &format!("/v1/pantry/{id}"), None).await;
        let old = time_text(Timestamp::now() - KEEP_DELETES - SignedDuration::from_hours(1));
        world
            .db
            .write(move |tx, s| {
                tx.update(s.sync_change)
                    .set(UpdateSyncChange::default().with_changed_at(old))
                    .r#where(eq(s.sync_change.op, "delete"))
                    .execute()
            })
            .await
            .unwrap();
        assert_eq!(ask(&stale).await.0, 200, "still there, so still usable");
        // The next delete drops it.
        let other = world.add_item("item-0002", "Lemon").await;
        let fresh = world.pull(&stale, 100).await.1;
        world
            .ok("DELETE", &format!("/v1/pantry/{other}"), None)
            .await;
        gone(ask(&stale).await);
        assert_eq!(world.pull(&fresh, 100).await.0.len(), 1);
        // Reading from the start works page by page, though early pages are older than the
        // dropped delete.
        let (all, _) = world.pull("0", 5).await;
        assert!(all.len() > 5);
        assert!(all.iter().all(|change| change.entity_id != id));
    });
}

#[test]
fn a_write_that_fails_leaves_no_change() {
    on_big_stack(|| async {
        let world = world("rollback").await;
        let (_, since) = world.pull("0", 200).await;
        let failed: Result<(), StorageError> = world
            .db
            .write(|tx, s| {
                touch(tx, s, EntityType::AppPreferences, SINGLETON_ID)?;
                Err(vanished("something"))
            })
            .await;
        assert!(failed.is_err());
        assert!(world.pull(&since, 100).await.0.is_empty());
    });
}

#[test]
fn the_feed_check_catches_a_write_that_forgets_the_feed() {
    let (db, path) = crate::foods::tests::temp_db("feed-check");
    let write = std::panic::AssertUnwindSafe(|| {
        db.write_sync(|tx, s| {
            tx.insert(s.app_preferences)
                .values([crate::storage::InsertAppPreferences::new(
                    1u32,
                    Vec::new(),
                    Vec::new(),
                    crate::preferences::VoicePrefs::default(),
                )
                .with_id(1)])
                .execute()
        })
    });
    let caught = std::panic::catch_unwind(write).expect_err("the write should be caught");
    drop(db);
    // Only now: Linux deletes an open database, and the write would fail before the check.
    std::fs::remove_file(path).unwrap();
    let message = caught.downcast_ref::<String>().unwrap();
    assert!(
        message.contains("a write to app_preferences wasn't recorded"),
        "{message}"
    );
}
