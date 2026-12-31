//! The client against a real coach-server in this process, over real HTTP, with the network
//! failing in the ways a phone sees.

use std::{
    net::Ipv4Addr,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use async_trait::async_trait;
use coach_client::{
    ClientError, CoachClient, HttpRequest, HttpResponse, HttpTransport, Method, Mutation,
    MutationState, NewMutation, Resolution, SyncOutcome, TransportError,
};
use coach_core::{devices::Platform, sync::EntityType};
use serde_json::{Value, json};
use tokio::{net::TcpListener, sync::Notify, task::JoinHandle};

const SECRET: &str = "web-and-server-secret";
const DAY: &str = "2026-12-20";

// ---- The network ----

/// What happens to the next request whose URL contains the text.
#[derive(Clone, Copy, PartialEq)]
enum Fault {
    /// It never leaves the phone.
    Lost,
    /// The server applies it, and the answer is lost.
    AnswerLost,
    /// The server answers with this status instead of handling it.
    Status(u16),
    /// Nothing ever comes back.
    Hangs,
    /// The answer arrives after `released`.
    Held,
}

#[derive(Default)]
struct Network {
    offline: Mutex<bool>,
    faults: Mutex<Vec<(String, usize, Fault)>>,
    /// `METHOD path` of everything that left the phone.
    log: Mutex<Vec<String>>,
    hung: Notify,
    released: Notify,
}

impl Network {
    fn offline(&self, offline: bool) {
        *self.offline.lock().unwrap() = offline;
    }

    /// `fault` hits the request after `skip` matching ones, once.
    fn fault(&self, contains: &str, skip: usize, fault: Fault) {
        self.faults
            .lock()
            .unwrap()
            .push((contains.to_owned(), skip, fault));
    }

    fn take_fault(&self, line: &str) -> Option<Fault> {
        let mut faults = self.faults.lock().unwrap();
        let at = faults.iter().position(|(text, _, _)| line.contains(text))?;
        if faults[at].1 > 0 {
            faults[at].1 -= 1;
            return None;
        }
        Some(faults.remove(at).2)
    }

    fn sent(&self, contains: &str) -> Vec<String> {
        let log = self.log.lock().unwrap();
        log.iter()
            .filter(|line| line.contains(contains))
            .cloned()
            .collect()
    }
}

#[async_trait]
impl HttpTransport for Network {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, TransportError> {
        let line = format!("{} {}", request.method.as_str(), request.url);
        if *self.offline.lock().unwrap() {
            return Err(TransportError::Unreachable);
        }
        let fault = self.take_fault(&line);
        match fault {
            Some(Fault::Lost) => return Err(TransportError::Unreachable),
            Some(Fault::Status(status)) => {
                return Ok(HttpResponse {
                    status,
                    body: Vec::new(),
                });
            }
            Some(Fault::Hangs) => {
                self.hung.notify_one();
                std::future::pending::<()>().await;
            }
            Some(Fault::AnswerLost | Fault::Held) | None => {}
        }
        self.log.lock().unwrap().push(line);
        let headers = request
            .headers
            .into_iter()
            .map(|header| (header.name, header.value))
            .collect();
        let answer = http(request.method, request.url, headers, request.body).await;
        if fault == Some(Fault::AnswerLost) {
            return Err(TransportError::Unreachable);
        }
        if fault == Some(Fault::Held) {
            self.hung.notify_one();
            self.released.notified().await;
        }
        let (status, body) = answer.ok_or(TransportError::Unreachable)?;
        Ok(HttpResponse { status, body })
    }
}

async fn http(
    method: Method,
    url: String,
    headers: Vec<(String, String)>,
    body: Option<Vec<u8>>,
) -> Option<(u16, Vec<u8>)> {
    tokio::task::spawn_blocking(move || {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .allow_non_standard_methods(true)
            .build()
            .into();
        let mut request = ureq::http::Request::builder()
            .method(method.as_str())
            .uri(url);
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let mut response = agent
            .run(request.body(body.unwrap_or_default()).ok()?)
            .ok()?;
        let status = response.status().as_u16();
        Some((status, response.body_mut().read_to_vec().ok()?))
    })
    .await
    .unwrap()
}

// ---- The world ----

struct Server {
    url: String,
    task: JoinHandle<()>,
}

struct World {
    root: PathBuf,
    server: Server,
    network: Arc<Network>,
    phone: Arc<CoachClient>,
}

impl Drop for World {
    fn drop(&mut self) {
        self.server.task.abort();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Building the whole server needs more than a test thread's stack in debug builds.
fn on_big_stack<F: Future<Output = ()> + 'static>(test: fn() -> F) {
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_stack_size(32 * 1024 * 1024)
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

async fn serve(dir: PathBuf) -> Server {
    let app = Box::pin(coach_server::app(coach_server::Options {
        db_path: dir.join("coach.sqlite3"),
        media_dir: dir.join("media"),
        internal_token: Some(SECRET.to_owned()),
        background: false,
        stand_ins: Default::default(),
    }))
    .await
    .unwrap();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    Server { url, task }
}

/// A server and a phone that is paired and has synced once.
async fn world(name: &str) -> World {
    let root = std::env::temp_dir().join(format!(
        "coach-client-{name}-{}-{}",
        std::process::id(),
        jiff::Timestamp::now().as_nanosecond()
    ));
    let server = serve(root.join("server")).await;
    let network = Arc::new(Network::default());
    let phone = CoachClient::open(
        root.join("phone.sqlite3").to_string_lossy().into_owned(),
        network.clone(),
    )
    .unwrap();
    let world = World {
        root,
        server,
        network,
        phone,
    };
    world.pair().await;
    world.sync(SyncOutcome::UpToDate).await;
    world
}

impl World {
    /// A request from the web app's server.
    async fn web(&self, method: Method, path: &str, body: Option<Value>) -> (u16, Value) {
        let headers = vec![
            ("x-coach-internal-token".to_owned(), SECRET.to_owned()),
            ("content-type".to_owned(), "application/json".to_owned()),
        ];
        let body = body.map(|body| body.to_string().into_bytes());
        let (status, body) = http(method, format!("{}{path}", self.server.url), headers, body)
            .await
            .unwrap();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    async fn web_ok(&self, method: Method, path: &str, body: Option<Value>) -> Value {
        let (status, body) = self.web(method, path, body).await;
        assert!((200..300).contains(&status), "{path}: {status} {body}");
        body
    }

    /// The token and the device's id.
    async fn pair(&self) -> (String, String) {
        let code = self
            .web_ok(Method::Post, "/v1/devices/pairing-code", None)
            .await;
        let pairing = self
            .phone
            .pair(
                self.server.url.clone(),
                code["code"].as_str().unwrap().to_owned(),
                "Phone".to_owned(),
                Platform::Iphone,
            )
            .await
            .unwrap();
        (pairing.token, pairing.device.id)
    }

    async fn sync(&self, expected: SyncOutcome) -> coach_client::SyncReport {
        let report = self.phone.sync().await.unwrap();
        assert_eq!(report.outcome, expected, "{report:?}");
        report
    }

    fn queue(&self, method: Method, path: &str, body: Option<Value>) -> Mutation {
        self.phone
            .enqueue(NewMutation {
                method,
                path: path.to_owned(),
                body_json: body.map(|body| body.to_string()),
            })
            .unwrap()
    }

    /// An item added on the web, and pulled.
    async fn item(&self, request_id: &str, name: &str) -> String {
        let item = self
            .web_ok(Method::Post, "/v1/pantry", Some(new_item(request_id, name)))
            .await;
        self.sync(SyncOutcome::UpToDate).await;
        item["id"].as_str().unwrap().to_owned()
    }

    fn mirrored(&self, entity: EntityType, id: &str) -> Option<Value> {
        let record = self.phone.record(entity, id.to_owned()).unwrap()?;
        Some(serde_json::from_str(&record.json).unwrap())
    }

    fn states(&self) -> Vec<MutationState> {
        let mutations = self.phone.mutations().unwrap();
        mutations.iter().map(|mutation| mutation.state).collect()
    }

    /// The phone's copy of the pantry is the server's.
    async fn assert_pantry_matches(&self) {
        let server = self.web_ok(Method::Get, "/v1/pantry", None).await;
        let mut server: Vec<Value> = server.as_array().unwrap().clone();
        server.sort_by_key(|item| item["id"].as_str().unwrap().to_owned());
        let phone: Vec<Value> = self
            .phone
            .records(EntityType::PantryItem)
            .unwrap()
            .iter()
            .map(|record| serde_json::from_str(&record.json).unwrap())
            .collect();
        assert_eq!(phone, server);
    }
}

fn new_item(request_id: &str, name: &str) -> Value {
    json!({
        "requestId": request_id, "name": name, "quantity": 10, "unit": "each",
        "location": "pantry"
    })
}

fn food(name: &str) -> Value {
    json!({
        "requestId": uuid::Uuid::new_v4(), "name": name, "portion": "1 cup",
        "source": "packageLabel", "calories": "300", "proteinG": "", "carbsG": "", "fatG": ""
    })
}

// ---- Tests ----

#[test]
fn offline_writes_wait_and_land_once_connected() {
    on_big_stack(|| async {
        let world = world("offline").await;
        let id = world.item("item-0001", "Lime").await;
        world.network.offline(true);
        let entry = world.queue(
            Method::Post,
            &format!("/v1/nutrition/diary/{DAY}"),
            Some(food("Oats")),
        );
        world.queue(
            Method::Post,
            "/v1/pantry",
            Some(new_item("item-0002", "Rice")),
        );
        world.queue(
            Method::Patch,
            &format!("/v1/pantry/{id}"),
            Some(json!({ "version": 1, "quantity": 4 })),
        );
        world.queue(
            Method::Post,
            "/v1/body/weight",
            Some(json!({ "weightLb": 181.2 })),
        );
        world.queue(Method::Put, "/v1/schedule/blocks/block-1/done", None);

        let report = world.sync(SyncOutcome::Offline).await;
        assert_eq!((report.sent, report.waiting), (0, 5));
        // The copy still answers, and still shows what the server has.
        assert_eq!(
            world.mirrored(EntityType::PantryItem, &id).unwrap()["quantity"],
            10.0
        );

        // Reopening the database keeps everything.
        let reopened = CoachClient::open(
            world
                .root
                .join("phone.sqlite3")
                .to_string_lossy()
                .into_owned(),
            world.network.clone(),
        )
        .unwrap();
        assert_eq!(
            reopened.mutations().unwrap(),
            world.phone.mutations().unwrap()
        );

        world.network.offline(false);
        let report = world.sync(SyncOutcome::UpToDate).await;
        assert_eq!((report.sent, report.waiting), (5, 0));
        assert!(world.phone.mutations().unwrap().is_empty());
        assert_eq!(
            world.mirrored(EntityType::PantryItem, &id).unwrap()["quantity"],
            4.0
        );
        let logged = world
            .mirrored(EntityType::FoodLog, &entry.request_id)
            .unwrap();
        assert_eq!(
            (&logged["day"], &logged["name"]),
            (&json!(DAY), &json!("Oats"))
        );
        assert!(
            world
                .mirrored(EntityType::ScheduleDone, "block-1")
                .is_some()
        );
        assert_eq!(
            world.phone.records(EntityType::BodyWeight).unwrap().len(),
            1
        );
        world.assert_pantry_matches().await;
    });
}

#[test]
fn a_write_that_waited_belongs_to_when_and_where_it_was_made() {
    on_big_stack(|| async {
        let world = world("zones").await;
        world.phone.set_time_zone("America/Chicago".to_owned());
        world.network.offline(true);
        world.queue(
            Method::Post,
            "/v1/body/weight",
            Some(json!({ "weightLb": 181.2 })),
        );
        let made = world.phone.mutations().unwrap()[0].created_at.clone();
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        // The phone lands in Tokyo before it is online again.
        world.phone.set_time_zone("Asia/Tokyo".to_owned());
        world.network.offline(false);
        world.sync(SyncOutcome::UpToDate).await;

        let weights = world.web_ok(Method::Get, "/v1/body/weight", None).await;
        let at = weights["entries"][0]["measuredAt"].as_str().unwrap();
        assert!(at.ends_with("-06:00") || at.ends_with("-05:00"), "{at}");
        assert_eq!(
            at.parse::<jiff::Timestamp>().unwrap(),
            made.parse::<jiff::Timestamp>().unwrap()
        );
        let zone = world.web_ok(Method::Get, "/v1/time-zone", None).await;
        assert_eq!(zone["zone"], "Asia/Tokyo");
        // Said once, until the phone moves again.
        world.sync(SyncOutcome::UpToDate).await;
        assert_eq!(world.network.sent("/v1/time-zone").len(), 1);
    });
}

/// The owner's RPE reaches the server and comes back on the set and its workout. A set without
/// one stays without one.
#[test]
fn a_sets_rpe_is_kept_and_never_filled_in() {
    on_big_stack(|| async {
        let world = world("rpe").await;
        let plan = json!({
            "version": 0, "goal": "strength", "experience": "intermediate", "daysPerWeek": 1,
            "preferredDays": ["mon"], "sessionMinutes": 45, "splitMode": "automatic",
            "locations": [{
                "id": "home", "name": "Home", "isDefault": true, "equipment": [],
                "sizes": {}
            }],
            "limitations": [], "exercisePrefs": {}, "units": "lb", "defaultRestSec": null,
            "includeWarmup": true
        });
        world
            .web_ok(Method::Put, "/v1/fitness/plan", Some(plan))
            .await;
        let workout = world
            .web_ok(
                Method::Post,
                "/v1/fitness/plan/sessions",
                Some(json!({ "requestId": uuid::Uuid::new_v4() })),
            )
            .await;
        let exercise = &workout["workout"]["exercises"][0];
        let effort = match exercise["prescription"]["kind"].as_str() {
            Some("seconds") => "durationSec",
            _ => "reps",
        };
        let set = json!({
            "exerciseId": exercise["exerciseId"], effort: 8, "workoutSessionId": workout["id"]
        });
        let mut rated = set.clone();
        rated["rpe"] = json!(8.5);
        world.network.offline(true);
        let [rated, unrated] = [rated, set].map(|set| {
            world
                .queue(Method::Post, "/v1/fitness/plan/sets", Some(set))
                .request_id
        });
        world.network.offline(false);
        let report = world.sync(SyncOutcome::UpToDate).await;
        assert_eq!((report.sent, report.waiting), (2, 0));

        let set = |id: &str| world.mirrored(EntityType::TrainingSet, id).unwrap();
        assert_eq!(set(&rated)["rpe"], json!(8.5));
        assert_eq!(set(&unrated).get("rpe"), Some(&Value::Null));
        let id = workout["id"].as_str().unwrap();
        let workout = world.mirrored(EntityType::WorkoutSession, id).unwrap();
        let sets = workout["logged"][0]["sets"].as_array().unwrap();
        let mut rpes: Vec<_> = sets.iter().map(|set| set["rpe"].as_f64()).collect();
        rpes.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert_eq!(rpes, [None, Some(8.5)]);
    });
}

#[test]
fn a_write_whose_answer_was_lost_is_applied_once() {
    on_big_stack(|| async {
        let world = world("replay").await;
        let (edited, removed) = (
            world.item("item-0001", "Lime").await,
            world.item("item-0002", "Lemon").await,
        );
        for (method, path, body) in [
            (
                Method::Post,
                "/v1/pantry".to_owned(),
                Some(new_item("item-0003", "Rice")),
            ),
            (
                Method::Post,
                format!("/v1/pantry/{edited}/consume"),
                Some(json!({ "amount": 3, "unit": "each" })),
            ),
            (
                Method::Patch,
                format!("/v1/pantry/{edited}"),
                Some(json!({ "version": 2, "location": "fridge" })),
            ),
            (Method::Delete, format!("/v1/pantry/{removed}"), None),
            (
                Method::Post,
                format!("/v1/nutrition/diary/{DAY}"),
                Some(food("Oats")),
            ),
        ] {
            world.queue(method, &path, body);
            let line = format!("{} {}{path}", method.as_str(), world.server.url);
            world.network.fault(&line, 0, Fault::AnswerLost);
            let report = world.sync(SyncOutcome::Offline).await;
            assert_eq!(report.waiting, 1, "{path}: it doesn't know");
            let report = world.sync(SyncOutcome::UpToDate).await;
            assert_eq!((report.sent, report.conflicts), (1, 0), "{path}");
            assert_eq!(world.network.sent(&line).len(), 2, "{path}: sent twice");
        }
        let pantry = world.web_ok(Method::Get, "/v1/pantry", None).await;
        assert_eq!(pantry.as_array().unwrap().len(), 2, "one Rice, no Lemon");
        let lime = world.mirrored(EntityType::PantryItem, &edited).unwrap();
        assert_eq!(
            (&lime["quantity"], &lime["location"], &lime["version"]),
            (&json!(7.0), &json!("fridge"), &json!(3))
        );
        let diary = world
            .web_ok(Method::Get, &format!("/v1/nutrition/diary/{DAY}"), None)
            .await;
        assert_eq!(diary["entries"].as_array().unwrap().len(), 1);
        world.assert_pantry_matches().await;
    });
}

#[test]
fn a_conflict_is_kept_for_the_owner_and_holds_only_its_own_entity() {
    on_big_stack(|| async {
        let world = world("conflict").await;
        let id = world.item("item-0001", "Lime").await;
        let other = world.item("item-0002", "Lemon").await;
        let path = format!("/v1/pantry/{id}");
        world
            .web_ok(
                Method::Patch,
                &path,
                Some(json!({ "version": 1, "quantity": 6 })),
            )
            .await;
        let mine = world.queue(
            Method::Patch,
            &path,
            Some(json!({ "version": 1, "quantity": 2 })),
        );
        world.queue(
            Method::Patch,
            &path,
            Some(json!({ "version": 1, "location": "fridge" })),
        );
        world.queue(
            Method::Patch,
            &format!("/v1/pantry/{other}"),
            Some(json!({ "version": 1, "quantity": 1 })),
        );
        let report = world.sync(SyncOutcome::UpToDate).await;
        assert_eq!((report.sent, report.conflicts, report.waiting), (1, 1, 1));
        let server = world.web_ok(Method::Get, "/v1/pantry", None).await;
        let quantity = |items: &Value, id: &str| {
            let items = items.as_array().unwrap();
            items.iter().find(|item| item["id"] == id).unwrap()["quantity"].clone()
        };
        assert_eq!(quantity(&server, &id), 6.0, "nothing was overwritten");
        assert_eq!(quantity(&server, &other), 1.0);

        // It stays put until the owner decides.
        world.sync(SyncOutcome::UpToDate).await;
        let conflicts = world.phone.conflicts().unwrap();
        assert_eq!(conflicts.len(), 1);
        let conflict = &conflicts[0];
        assert_eq!(conflict.mine.request_id, mine.request_id);
        assert_eq!(conflict.mine.base_version, Some(1));
        assert!(
            conflict
                .mine
                .message
                .as_deref()
                .unwrap()
                .contains("changed")
        );
        let theirs = conflict.server.as_ref().unwrap();
        assert_eq!(theirs.version, Some(2));
        assert_eq!(
            serde_json::from_str::<Value>(&theirs.json).unwrap()["quantity"],
            6.0
        );
        assert!(conflict.can_keep_mine);

        world
            .phone
            .resolve(mine.request_id.clone(), Resolution::KeepMine)
            .unwrap();
        assert_eq!(
            world.phone.resolve(mine.request_id, Resolution::KeepMine),
            Err(ClientError::UnknownMutation)
        );
        // Mine goes in on top of theirs, then the edit made after mine.
        let report = world.sync(SyncOutcome::UpToDate).await;
        assert_eq!((report.sent, report.conflicts, report.waiting), (2, 0, 0));
        let item = world.mirrored(EntityType::PantryItem, &id).unwrap();
        assert_eq!(
            (&item["quantity"], &item["location"], &item["version"]),
            (&json!(2.0), &json!("fridge"), &json!(4))
        );

        // Keeping the server's drops mine.
        world
            .web_ok(
                Method::Patch,
                &path,
                Some(json!({ "version": 4, "quantity": 8 })),
            )
            .await;
        let mine = world.queue(
            Method::Patch,
            &path,
            Some(json!({ "version": 4, "quantity": 5 })),
        );
        assert_eq!(world.sync(SyncOutcome::UpToDate).await.conflicts, 1);
        world
            .phone
            .resolve(mine.request_id, Resolution::KeepServer)
            .unwrap();
        world.sync(SyncOutcome::UpToDate).await;
        assert!(world.phone.mutations().unwrap().is_empty());
        assert_eq!(
            world.mirrored(EntityType::PantryItem, &id).unwrap()["quantity"],
            8.0
        );
    });
}

#[test]
fn a_document_conflict_and_edits_in_a_row_work_without_a_version_in_the_answer() {
    on_big_stack(|| async {
        let world = world("goals").await;
        let goals = |version: u32, calories: &str| {
            json!({
                "version": version, "weightLb": "", "heightIn": "", "exercise": "",
                "calories": calories, "proteinG": "", "fatG": "", "cuisinePreferences": []
            })
        };
        // Three edits before the first is known to have landed. `PUT /v1/goals` answers 204.
        for calories in ["2000", "2100", "2200"] {
            world.queue(Method::Put, "/v1/goals", Some(goals(0, calories)));
        }
        let report = world.sync(SyncOutcome::UpToDate).await;
        assert_eq!((report.sent, report.conflicts), (3, 0));
        let saved = world.mirrored(EntityType::PersonalGoal, "1").unwrap();
        assert_eq!(
            (&saved["version"], &saved["goal"]["calories"]),
            (&json!(3), &json!(2200))
        );

        // Someone else saves between two of ours: the second is a conflict, not a guess.
        world.queue(Method::Put, "/v1/goals", Some(goals(3, "2300")));
        world.queue(Method::Put, "/v1/goals", Some(goals(3, "2400")));
        world.network.fault("/v1/sync/changes", 0, Fault::Lost);
        world.sync(SyncOutcome::Offline).await;
        assert_eq!(world.states(), [MutationState::Sent, MutationState::Queued]);
        let (status, _) = world
            .web(Method::Put, "/v1/goals", Some(goals(4, "1900")))
            .await;
        assert_eq!(status, 204);
        let report = world.sync(SyncOutcome::UpToDate).await;
        assert_eq!((report.sent, report.conflicts), (0, 1));
        assert_eq!(
            world.mirrored(EntityType::PersonalGoal, "1").unwrap()["goal"]["calories"],
            1900
        );
    });
}

#[test]
fn a_revoked_device_keeps_its_data_and_goes_on_after_pairing_again() {
    on_big_stack(|| async {
        let world = world("revoked").await;
        let id = world.item("item-0001", "Lime").await;
        let (token, device_id) = world.pair().await;
        world.sync(SyncOutcome::UpToDate).await;
        world
            .web_ok(Method::Delete, &format!("/v1/devices/{device_id}"), None)
            .await;
        world.queue(
            Method::Patch,
            &format!("/v1/pantry/{id}"),
            Some(json!({ "version": 1, "quantity": 3 })),
        );
        let report = world.sync(SyncOutcome::Unauthorized).await;
        assert_eq!((report.sent, report.waiting), (0, 1));
        assert!(world.mirrored(EntityType::PantryItem, &id).is_some());
        let (_, server) = world.web(Method::Get, "/v1/pantry", None).await;
        assert_eq!(server[0]["quantity"], 10.0, "nothing got through");

        // The device's database never held the token.
        let bytes = std::fs::read(world.root.join("phone.sqlite3")).unwrap();
        assert!(!bytes.windows(token.len()).any(|w| w == token.as_bytes()));
        assert!(!format!("{:?}", world.phone).contains(&token));

        world.pair().await;
        assert_eq!(world.sync(SyncOutcome::UpToDate).await.sent, 1);
        assert_eq!(
            world.mirrored(EntityType::PantryItem, &id).unwrap()["quantity"],
            3.0
        );
        world.phone.erase().unwrap();
        world.sync(SyncOutcome::NotPaired).await;
        assert!(
            world
                .phone
                .records(EntityType::PantryItem)
                .unwrap()
                .is_empty()
        );
    });
}

#[test]
fn an_interrupted_pull_goes_on_where_it_stopped() {
    on_big_stack(|| async {
        let world = world("interrupted").await;
        for n in 0..205 {
            world
                .web_ok(
                    Method::Post,
                    "/v1/body/weight",
                    Some(json!({ "requestId": format!("weight-{n:04}"), "weightLb": 180.0 })),
                )
                .await;
        }
        world.network.fault("/v1/sync/changes", 1, Fault::Lost);
        let report = world.sync(SyncOutcome::Offline).await;
        assert_eq!(report.pulled, 200, "the first page is kept");
        assert_eq!(
            world.phone.records(EntityType::BodyWeight).unwrap().len(),
            200
        );
        let synced_at = world.phone.synced_at().unwrap();

        let report = world.sync(SyncOutcome::UpToDate).await;
        assert_eq!(report.pulled, 5, "only the rest");
        assert_eq!(
            world.phone.records(EntityType::BodyWeight).unwrap().len(),
            205
        );
        assert_ne!(world.phone.synced_at().unwrap(), synced_at);
    });
}

#[test]
fn a_feed_that_cannot_continue_is_copied_again_without_losing_the_old_copy_first() {
    on_big_stack(|| async {
        let mut world = world("resync").await;
        let old = world.item("item-0001", "Lime").await;
        // The server comes back with another database.
        let replacement = serve(world.root.join("replacement")).await;
        std::mem::replace(&mut world.server, replacement)
            .task
            .abort();
        for n in 0..205 {
            world
                .web_ok(
                    Method::Post,
                    "/v1/body/weight",
                    Some(json!({ "requestId": format!("weight-{n:04}"), "weightLb": 180.0 })),
                )
                .await;
        }
        world.pair().await;
        // 410, then one page of the new copy, then the connection drops.
        world.network.fault("/v1/sync/changes", 2, Fault::Lost);
        world.sync(SyncOutcome::Offline).await;
        assert!(
            world.mirrored(EntityType::PantryItem, &old).is_some(),
            "the old copy stays until the new one is complete"
        );
        world.sync(SyncOutcome::UpToDate).await;
        assert!(world.mirrored(EntityType::PantryItem, &old).is_none());
        assert_eq!(
            world.phone.records(EntityType::BodyWeight).unwrap().len(),
            205
        );
        assert!(!world.phone.records(EntityType::Recipe).unwrap().is_empty());
    });
}

#[test]
fn a_refused_or_failing_write_does_not_hold_up_the_rest() {
    on_big_stack(|| async {
        let world = world("refused").await;
        let refused = world.queue(
            Method::Post,
            "/v1/body/weight",
            Some(json!({ "weightLb": -4 })),
        );
        world.queue(
            Method::Post,
            "/v1/pantry",
            Some(new_item("item-0001", "Rice")),
        );
        world.queue(
            Method::Post,
            &format!("/v1/nutrition/diary/{DAY}"),
            Some(food("Oats")),
        );
        world.network.fault("/v1/pantry", 0, Fault::Status(500));
        let report = world.sync(SyncOutcome::UpToDate).await;
        assert_eq!((report.sent, report.rejected, report.waiting), (1, 1, 1));
        let mutations = world.phone.mutations().unwrap();
        assert_eq!(mutations[0].state, MutationState::Rejected);
        assert!(mutations[0].message.is_some());
        world.phone.discard(refused.request_id).unwrap();
        assert_eq!(world.sync(SyncOutcome::UpToDate).await.sent, 1);
        assert!(world.phone.mutations().unwrap().is_empty());

        // A server that is updating answers for everything: stop, and keep the write.
        world.queue(
            Method::Post,
            "/v1/pantry",
            Some(new_item("item-0002", "Beans")),
        );
        world.network.fault("/v1/pantry", 0, Fault::Status(503));
        let report = world.sync(SyncOutcome::ServerUnavailable).await;
        assert_eq!((report.sent, report.waiting), (0, 1));
        assert_eq!(world.sync(SyncOutcome::UpToDate).await.sent, 1);
    });
}

#[test]
fn only_personal_writes_are_queued_and_budget_data_is_never_mirrored() {
    on_big_stack(|| async {
        let world = world("budget").await;
        let refuse = |method, path: &str, body: &str| {
            world.phone.enqueue(NewMutation {
                method,
                path: path.to_owned(),
                body_json: Some(body.to_owned()),
            })
        };
        assert_eq!(
            refuse(Method::Post, "/v1/money/budget/transactions", "{}"),
            Err(ClientError::NotQueueable)
        );
        assert_eq!(
            refuse(Method::Put, "/v1/goals", "{}"),
            Err(ClientError::InvalidBody),
            "an edit says what it is based on"
        );
        let cash = json!({ "requestId": "cash-00001", "amountCents": 640, "memo": "coffee" });
        world.queue(Method::Post, "/v1/money/cash", Some(cash.clone()));
        // The same request once more is one write; another under its id isn't.
        world.queue(Method::Post, "/v1/money/cash", Some(cash));
        assert_eq!(
            refuse(
                Method::Post,
                "/v1/money/cash",
                r#"{"requestId":"cash-00001","amountCents":1}"#
            ),
            Err(ClientError::RequestIdReused)
        );
        let before: usize = EntityType::ALL
            .iter()
            .map(|entity| world.phone.records(*entity).unwrap().len())
            .sum();
        let report = world.sync(SyncOutcome::UpToDate).await;
        assert_eq!((report.sent, report.pulled), (1, 0));
        let after: usize = EntityType::ALL
            .iter()
            .map(|entity| world.phone.records(*entity).unwrap().len())
            .sum();
        assert_eq!(before, after);
        let outbox = world.web_ok(Method::Get, "/v1/money/outbox", None).await;
        assert_eq!(outbox["counts"]["needsDetails"], 1);
    });
}

#[test]
fn one_sync_runs_at_a_time_and_a_dropped_one_lets_the_next_run() {
    on_big_stack(|| async {
        let world = world("dropped").await;
        world.network.fault("/v1/sync/changes", 0, Fault::Hangs);
        tokio::select! {
            _ = world.phone.sync() => panic!("the request hangs"),
            () = async {
                world.network.hung.notified().await;
                world.sync(SyncOutcome::AlreadyRunning).await;
            } => {}
        }
        world.sync(SyncOutcome::UpToDate).await;
    });
}

#[test]
fn erasing_during_a_sync_leaves_nothing_behind() {
    on_big_stack(|| async {
        let world = world("erase").await;
        // A first copy, so the page on its way is full.
        world.phone.erase().unwrap();
        world.pair().await;
        world.network.fault("/v1/sync/changes", 0, Fault::Held);
        let erase = async {
            world.network.hung.notified().await;
            world.phone.erase().unwrap();
            world.network.released.notify_one();
        };
        let (report, ()) = tokio::join!(world.phone.sync(), erase);
        assert_eq!(report.unwrap().outcome, SyncOutcome::NotPaired);
        for entity in EntityType::ALL {
            assert!(world.phone.records(entity).unwrap().is_empty());
        }
        assert_eq!(world.phone.synced_at().unwrap(), None);
    });
}

#[test]
fn a_wrong_code_pairs_nothing() {
    on_big_stack(|| async {
        let world = world("code").await;
        world.phone.disconnect();
        let pair = |url: &str| {
            world.phone.pair(
                url.to_owned(),
                "01AB1-C0DEF".to_owned(),
                "Phone".to_owned(),
                Platform::Iphone,
            )
        };
        assert_eq!(
            pair(&world.server.url).await,
            Err(ClientError::PairingCodeInvalid)
        );
        assert_eq!(
            pair("http://coach.example").await,
            Err(ClientError::InvalidServer)
        );
        world.sync(SyncOutcome::NotPaired).await;
    });
}
