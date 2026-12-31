//! What someone finds who starts with an empty database: nothing that isn't theirs. This uses the
//! server as it is released, without what `cfg(test)` adds.

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, header},
};
use serde_json::{Value, json};
use tower::ServiceExt as _;

async fn get(app: &Router, path: &str) -> Value {
    let request = Request::get(path)
        .header(header::HOST, "127.0.0.1")
        .body(Body::empty())
        .unwrap();
    let response = Box::pin(app.clone().oneshot(request)).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    assert!(status.is_success(), "{path}: {status}");
    serde_json::from_slice(&bytes).unwrap()
}

async fn an_empty_start() {
    let root = std::env::temp_dir().join(format!("coach-empty-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let options = || coach_server::Options {
        db_path: root.join("coach.sqlite3"),
        media_dir: root.join("media"),
        internal_token: None,
        background: false,
        stand_ins: Default::default(),
    };
    // The second start finds the database of the first.
    for start in ["first", "second"] {
        let app = Box::pin(coach_server::app(options())).await.unwrap();

        let day = get(&app, "/v1/schedule/day").await;
        for (key, none) in [
            ("blocks", json!([])),
            ("beforeBed", json!([])),
            ("failedSources", json!([])),
            ("evening", Value::Null),
            ("ahead", Value::Null),
            ("nextActionId", Value::Null),
            ("remaining", json!(0)),
        ] {
            assert_eq!(day[key], none, "{start}: {key} of the day");
        }
        let week = get(&app, "/v1/schedule/week").await;
        for day in week["days"].as_array().unwrap() {
            assert_eq!(day["blocks"], json!([]), "{start}: {day}");
        }
        let expected = get(&app, "/v1/schedule/expected").await;
        assert_eq!(expected["items"], json!([]), "{start}");

        assert_eq!(get(&app, "/v1/career?includeDeleted=true").await, json!([]));
        let career = get(&app, "/v1/career/summary").await;
        assert_eq!(career["counts"]["active"], 0);

        let today = week["today"].as_str().unwrap();
        let diary = get(&app, &format!("/v1/nutrition/diary/{today}")).await;
        assert_eq!(diary["entries"], json!([]));
        // The dinners are ideas from the recipes the app comes with. None is planned.
        let dinners = get(&app, "/v1/dinners").await;
        for day in dinners["days"].as_array().unwrap() {
            assert_eq!(day["chosen"], false, "{start}: {day}");
        }
        assert_eq!(dinners["budgetLeftCents"], Value::Null);

        let money = get(&app, "/v1/money/status").await;
        assert_eq!(money["status"], "notConnected");
        assert_eq!(money["budget"], Value::Null);
        assert_eq!(get(&app, "/v1/money/outbox").await["items"], json!([]));

        let weights = get(&app, "/v1/body/weight").await;
        assert_eq!(weights["entries"], json!([]));

        // Everything a device would copy: the recipes, and nothing else.
        let feed = get(&app, "/v1/sync/changes?limit=200").await;
        for change in feed["changes"].as_array().unwrap() {
            assert_eq!(change["entityType"], "recipe", "{start}: {change}");
        }
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_empty_database_has_nothing_invented_in_it() {
    // Building the router in an unoptimized build needs more stack than a test has.
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(an_empty_start());
        })
        .unwrap()
        .join()
        .unwrap();
}
