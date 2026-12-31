//! The answers the web app's contracts are tested against, taken from the real server.
//!
//! `tests/fixtures/contracts/*.json` holds one answer per file. The test here builds the whole
//! server on an empty database at a held time, fills it through its own endpoints with
//! invented data, and fails when an answer differs from its file. The web app decodes the same
//! files in `src/lib/server/contracts/contracts.test.ts`.
//!
//! After changing an answer on purpose, write the files again and review their diff:
//!
//! ```sh
//! cargo test -p coach-server --locked write_contract_fixtures -- --ignored
//! ```

use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, header},
};
use coach_core::{
    fdc::description_keys,
    food::{Measure, Nutrients, ProductData, Source},
};
use futures_util::future::BoxFuture;
use jiff::{SignedDuration, Timestamp, tz::TimeZone};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::{
    clock::held,
    foods::tests::{Answer, Fake},
    recipes::fetch::{FetchError, Page, PageFetcher},
    storage::{
        CoachDb, InsertDataSource, InsertDeviceToken, InsertFdcFood, InsertFdcFoodKey,
        InsertFdcNutrient, InsertFdcPortion, InsertLiveTimer, Schema, Tx, UpdateDataSource, now,
    },
};

const ZONE: &str = "America/Chicago";
const TODAY: &str = "2031-03-12";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\nnot really a picture";
const WEBM: &[u8] = b"\x1A\x45\xDF\xA3not really a clip";

/// Barcodes under GS1's demonstration prefix (952).
const FULL_BARCODE: &str = "9521234543213";
const SPARSE_BARCODE: &str = "9521234543220";
const UNKNOWN_BARCODE: &str = "9521234543237";

const BOWL_URL: &str = "https://recipes.example.com/bean-bowl";
const STEW_URL: &str = "https://recipes.example.com/mystery-stew";

type Fixtures = BTreeMap<&'static str, String>;

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/contracts")
}

/// The files on disk, by name.
fn stored() -> BTreeMap<String, String> {
    let Ok(entries) = std::fs::read_dir(dir()) else {
        return BTreeMap::new();
    };
    entries
        .map(|entry| {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            let text = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
            (name, text)
        })
        .collect()
}

#[test]
fn answers_match_the_contract_fixtures() {
    let answers = answers();
    let stored = stored();
    let mut wrong: Vec<String> = Vec::new();
    for (name, answer) in &answers {
        match stored.get(*name) {
            None => wrong.push(format!("{name}: no file")),
            Some(file) if file != answer => {
                let line = file
                    .lines()
                    .zip(answer.lines())
                    .position(|(file, answer)| file != answer)
                    .unwrap_or_else(|| file.lines().count().min(answer.lines().count()));
                let at = |text: &str| text.lines().nth(line).unwrap_or("(end)").trim().to_owned();
                wrong.push(format!(
                    "{name}:{}: the file has `{}`, the server answers `{}`",
                    line + 1,
                    at(file),
                    at(answer)
                ));
            }
            Some(_) => {}
        }
    }
    for name in stored.keys() {
        if !answers.contains_key(name.as_str()) {
            wrong.push(format!("{name}: nothing answers this any more"));
        }
    }
    assert!(
        wrong.is_empty(),
        "The server's answers changed:\n{}\nIf that's intended, run\n  \
         cargo test -p coach-server --locked write_contract_fixtures -- --ignored\n\
         then `vp test`, and review the diff.",
        wrong.join("\n")
    );
}

#[test]
#[ignore = "overwrites the contract fixtures"]
fn write_contract_fixtures() {
    let answers = answers();
    std::fs::create_dir_all(dir()).unwrap();
    for name in stored().keys() {
        if !answers.contains_key(name.as_str()) {
            std::fs::remove_file(dir().join(name)).unwrap();
        }
    }
    for (name, answer) in answers {
        std::fs::write(dir().join(name), answer).unwrap();
    }
}

/// Building the whole server needs more than a test thread's stack in debug builds.
fn answers() -> Fixtures {
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(collect())
        })
        .unwrap()
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

/// Ids are random, so each is replaced by its order of appearance in the answer.
fn number_ids(text: &str) -> String {
    let is_id = |text: &str| {
        text.len() == 36
            && text.bytes().enumerate().all(|(at, byte)| match at {
                8 | 13 | 18 | 23 => byte == b'-',
                _ => byte.is_ascii_hexdigit(),
            })
    };
    let mut seen: HashMap<&str, usize> = HashMap::new();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(next) = text[at..].chars().next() {
        match text.get(at..at + 36).filter(|id| is_id(id)) {
            Some(id) => {
                let count = seen.len() + 1;
                let number = *seen.entry(id).or_insert(count);
                out.push_str(&format!("00000000-0000-4000-8000-{number:012}"));
                at += id.len();
            }
            None => {
                out.push(next);
                at += next.len_utf8();
            }
        }
    }
    out
}

/// The invented recipe pages, and nothing else on the web.
struct Pages;

impl PageFetcher for Pages {
    fn get(&self, url: String, _max: u64) -> BoxFuture<'static, Result<Page, FetchError>> {
        let page = match url.as_str() {
            BOWL_URL => Some(("text/html", recipe_page(&bowl()))),
            STEW_URL => Some(("text/html", recipe_page(&stew()))),
            "https://recipes.example.com/bean-bowl.png" => Some(("image/png", PNG.to_vec())),
            _ => None,
        };
        Box::pin(async move {
            let (content_type, body) = page.ok_or(FetchError::Status(404))?;
            Ok(Page {
                url,
                content_type: Some(content_type.to_owned()),
                body,
            })
        })
    }
}

fn recipe_page(recipe: &Value) -> Vec<u8> {
    format!("<html><head><script type=\"application/ld+json\">{recipe}</script></head></html>")
        .into_bytes()
}

fn bowl() -> Value {
    json!({
        "@context": "https://schema.org", "@type": "Recipe",
        "name": "Example Bean Bowl",
        "author": { "@type": "Person", "name": "Sample Cook" },
        "image": "https://recipes.example.com/bean-bowl.png",
        "recipeYield": "4 servings", "totalTime": "PT35M", "recipeCategory": "Main",
        "recipeCuisine": "Mexican",
        "recipeIngredient": [
            "2 cups examplebeans, rinsed", "1 to 2 tbsp pretendoil", "3 inventedpeppers",
            "salt to taste", "1/4 cup cilantro, for garnish (optional)"
        ],
        "recipeInstructions": [
            { "@type": "HowToSection", "name": "Beans", "itemListElement": [
                { "@type": "HowToStep", "text": "Simmer the beans for 20 minutes." }
            ]},
            { "@type": "HowToSection", "name": "Bowl", "itemListElement": [
                { "@type": "HowToStep", "text": "Slice the peppers and toss with the oil." }
            ]}
        ],
        "nutrition": {
            "@type": "NutritionInformation", "servingSize": "1 bowl",
            "calories": "412.5 calories", "proteinContent": "45 g", "fatContent": "0 g"
        }
    })
}

/// A page that says as little as a recipe can.
fn stew() -> Value {
    json!({
        "@context": "https://schema.org", "@type": "Recipe",
        "name": "Example Mystery Stew",
        "recipeIngredient": ["examplebeans", "a little of everything"],
        "recipeInstructions": "Cook until done."
    })
}

fn product(name: Option<&str>) -> ProductData {
    ProductData {
        gtin: None,
        name: name.map(str::to_owned),
        brand: Some("Sample Foods".into()),
        package_size: None,
        serving_size: None,
        per_100: None,
        per_100_unit: None,
        per_serving: None,
        source: Source::OpenFoodFacts,
        source_id: None,
        source_url: None,
        license: None,
        license_url: None,
        attribution: None,
    }
}

fn full_product() -> ProductData {
    ProductData {
        package_size: Measure::from_text("400 g"),
        serving_size: Measure::from_text("125 g"),
        per_100: Some(Nutrients {
            kcal: Some(91.5),
            protein_g: Some(6.0),
            carbs_g: Some(16.25),
            fat_g: Some(0.0),
            ..Nutrients::default()
        }),
        per_100_unit: Some("g".into()),
        per_serving: Some(Nutrients {
            kcal: Some(114.0),
            protein_g: Some(7.5),
            ..Nutrients::default()
        }),
        source_id: Some(FULL_BARCODE.into()),
        source_url: Some("https://foods.example.com/examplebeans".into()),
        license: Some("Example licence".into()),
        license_url: Some("https://foods.example.com/licence".into()),
        attribution: Some("Example food database".into()),
        ..product(Some("Examplebeans"))
    }
}

struct World {
    app: Router,
    db: CoachDb,
    barcodes: Arc<Fake>,
    fixtures: Mutex<Fixtures>,
    root: PathBuf,
}

impl Drop for World {
    fn drop(&mut self) {
        held::set(None);
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Moves the held time to a local time.
fn at(local: &str) {
    let time = local.parse::<jiff::civil::DateTime>().unwrap();
    let zone = TimeZone::get(ZONE).unwrap();
    let now = time.to_zoned_datetime(zone.clone()).unwrap().timestamp();
    held::set(Some((now, zone)));
}

/// Moves the held time on a second, so nothing is written at the same moment.
fn tick() {
    held::set(held::get().map(|(now, zone)| (now + SignedDuration::from_secs(1), zone)));
}

fn request_id(number: u32) -> String {
    format!("00000000-0000-4000-9000-{number:012}")
}

impl World {
    async fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "coach-contracts-{}-{}",
            std::process::id(),
            Timestamp::now().as_nanosecond()
        ));
        at("2031-03-10T08:00:00");
        let options = crate::Options {
            db_path: root.join("coach.sqlite3"),
            media_dir: root.join("media"),
            internal_token: None,
            background: false,
            stand_ins: Default::default(),
        };
        let db = CoachDb::open(&options.db_path).unwrap();
        let barcodes = Fake::new(Source::OpenFoodFacts, Answer::Missing);
        let outside = crate::Outside {
            money: crate::money::Money::offline(db.clone()),
            foods: vec![barcodes.clone()],
            recipe_pages: Pages,
        };
        let app = Box::pin(crate::router(options, db.clone(), outside))
            .await
            .unwrap();
        Self {
            app,
            db,
            barcodes,
            fixtures: Mutex::default(),
            root,
        }
    }

    async fn call(&self, request: Request<Body>) -> (u16, Value) {
        tick();
        let response = Box::pin(self.app.clone().oneshot(request)).await.unwrap();
        let status = response.status().as_u16();
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()))
        };
        (status, body)
    }

    /// A write that has to work.
    async fn send(&self, method: &str, path: &str, body: Value) -> Value {
        self.send_from(ZONE, method, path, body).await
    }

    /// The same from a device in `zone`.
    async fn send_from(&self, zone: &str, method: &str, path: &str, body: Value) -> Value {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::HOST, "127.0.0.1")
            .header(crate::places::ZONE_HEADER, zone)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let (status, answer) = self.call(request).await;
        assert!(
            (200..300).contains(&status),
            "{method} {path}: {status} {answer}"
        );
        answer
    }

    async fn upload(&self, id: u32, bytes: &'static [u8], headers: &[(&str, &str)]) {
        let mut request = Request::builder()
            .method("POST")
            .uri("/v1/media")
            .header(header::HOST, "127.0.0.1")
            .header("x-request-id", request_id(id));
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let (status, answer) = self.call(request.body(Body::from(bytes)).unwrap()).await;
        assert_eq!(status, 201, "{answer}");
    }

    /// Keeps the answer to a read as a fixture.
    async fn keep(&self, name: &'static str, status: u16, path: &str) -> Value {
        let request = Request::builder()
            .uri(path)
            .header(header::HOST, "127.0.0.1")
            .body(Body::empty())
            .unwrap();
        let (answered, answer) = self.call(request).await;
        assert_eq!(answered, status, "{path}: {answer}");
        let text = serde_json::to_string_pretty(&answer).unwrap();
        let before = self
            .fixtures
            .lock()
            .unwrap()
            .insert(name, number_ids(&text) + "\n");
        assert!(before.is_none(), "{name} is written twice");
        answer
    }

    /// Two invented USDA foods for the bean bowl. The peppers have none.
    async fn add_usda_foods(&self) {
        self.db
            .write(|tx, s| {
                tx.insert(s.data_source)
                    .values([InsertDataSource::new(
                        "fdcSrLegacy",
                        "foods",
                        "Invented foods",
                        "Nobody",
                        "None",
                        true,
                    )])
                    .on_conflict(s.data_source.id)
                    .do_update(UpdateDataSource::default().with_enabled(true))
                    .execute()?;
                // Calories, protein, fat and carbs per 100 g. The oil's carbs aren't known.
                for (id, name, cup_grams, nutrients) in [
                    (
                        900_001,
                        "Examplebeans",
                        170.0,
                        &[(1008, 120.0), (1003, 8.0), (1004, 0.5), (1005, 21.0)][..],
                    ),
                    (
                        900_002,
                        "Pretendoil",
                        216.0,
                        &[(1008, 884.0), (1003, 0.0), (1004, 100.0)][..],
                    ),
                ] {
                    let keys = description_keys(name).unwrap();
                    tx.insert(s.fdc_food)
                        .values([InsertFdcFood::new(
                            "fdcSrLegacy",
                            name,
                            &keys.name_key,
                            &keys.head_key,
                            keys.qualifiers.clone(),
                        )
                        .with_fdc_id(id)])
                        .execute()?;
                    for key in &keys.match_keys {
                        tx.insert(s.fdc_food_key)
                            .values([InsertFdcFoodKey::new(key, id)])
                            .execute()?;
                    }
                    for (nutrient, amount) in nutrients {
                        tx.insert(s.fdc_nutrient)
                            .values([InsertFdcNutrient::new(id, *nutrient, *amount)])
                            .execute()?;
                    }
                    tx.insert(s.fdc_portion)
                        .values([InsertFdcPortion::new(
                            id,
                            1.0,
                            "undetermined",
                            cup_grams,
                            "volume",
                        )
                        .with_id(id)
                        .with_modifier("cup")
                        .with_unit("cup")])
                        .execute()?;
                }
                Ok(())
            })
            .await
            .unwrap();
    }
}

async fn collect() -> Fixtures {
    let world = World::new().await;
    unset(&world).await;
    food(&world).await;
    recipes(&world).await;
    training(&world).await;
    body(&world).await;
    career(&world).await;
    // The day itself comes last: its lines read everything above.
    at("2031-03-12T12:40:00");
    world
        .send(
            "PUT",
            "/v1/schedule/blocks/dinner:2031-03-12:dinner/done",
            Value::Null,
        )
        .await;
    world
        .keep("schedule-day.json", 200, "/v1/schedule/day")
        .await;
    world
        .keep(
            "schedule-week.json",
            200,
            "/v1/schedule/week?start=2031-03-10",
        )
        .await;
    after_midnight(&world).await;
    apple_health(&world).await;
    supplements(&world).await;
    // Near the end: it changes the goals.
    intake(&world).await;
    notifications(&world).await;
    live_timer(&world).await;
    glance(&world).await;
    // Says something about all of the above.
    world
        .keep("fitness-basis.json", 200, "/v1/fitness/plan/basis")
        .await;
    std::mem::take(&mut *world.fixtures.lock().unwrap())
}

/// The same evening at 1:20, before the owner sleeps, with something due at 9:00.
async fn after_midnight(world: &World) {
    let hours = json!({ "asleep": "03:30", "awake": "11:30" });
    world.send("PUT", "/v1/usual-sleep", hours).await;
    world.keep("usual-sleep.json", 200, "/v1/usual-sleep").await;
    world
        .send(
            "POST",
            "/v1/career",
            json!({
                "requestId": request_id(901), "company": "Pretend Pots", "role": "Potter",
                "nextStep": { "text": "Call the studio", "dueOn": "2031-03-13", "time": "09:00" }
            }),
        )
        .await;
    at("2031-03-13T01:20:00");
    let diary = "/v1/nutrition/diary/2031-03-13";
    let snack = json!({
        "requestId": request_id(902), "name": "Sample toast", "portion": "2 slices",
        "source": "estimate", "calories": "180", "proteinG": "", "carbsG": "", "fatG": ""
    });
    world.send("POST", diary, snack).await;
    for (name, path) in [
        ("nutrition-diary-night.json", diary),
        ("schedule-day-night.json", "/v1/schedule/day"),
        ("career-summary-night.json", "/v1/career/summary"),
    ] {
        world.keep(name, 200, path).await;
    }
    world.send("DELETE", "/v1/usual-sleep", Value::Null).await;
    at("2031-03-12T12:40:00");
}

/// A browser with an invented subscription. Adding one sends nothing.
async fn notifications(world: &World) {
    let subscription = json!({
        "name": "iPhone", "origin": "https://coach.example.ts.net",
        "endpoint": "https://web.push.apple.com/pretend",
        "keys": {
            // The curve's own base point, nobody's key.
            "p256dh": "BGsX0fLhLEJH-Lzm5WOkQPJ3A32BLeszoPShOUXYmMKWT-NC4v4af5uO5-tKfA-eFivOM1drMV7Oy7ZAaDe_UfU",
            "auth": "AAAAAAAAAAAAAAAAAAAAAA"
        }
    });
    let path = "/v1/notifications";
    world.keep("notifications-none.json", 200, path).await;
    world.send("POST", path, subscription).await;
    world.keep("notifications.json", 200, path).await;
}

/// An app that was connected before. Connecting one here would ask it about the key.
async fn live_timer(world: &World) {
    let path = "/v1/live-timer";
    world.keep("live-timer-none.json", 200, path).await;
    let row = InsertLiveTimer::new("sealed", "https://coach.example.ts.net", now(), "2031-03")
        .with_id(1i64)
        .with_used(192)
        .with_monthly_limit(250)
        .with_last_sent_at(now());
    let insert = move |tx: &Tx<'_>, s: Schema| tx.insert(s.live_timer).values([row]).execute();
    world.db.write(insert).await.unwrap();
    world.keep("live-timer.json", 200, path).await;
}

/// What a widget shows on a Thursday: the workout left open the day before, the next one, the open
/// one and the paused one.
async fn glance(world: &World) {
    at("2031-03-13T14:05:00");
    let path = "/v1/glance";
    let sessions = "/v1/fitness/plan/sessions";
    let lunch = json!({
        "requestId": request_id(910), "name": "Sample stew", "portion": "1 bowl",
        "source": "estimate", "calories": "640", "proteinG": "42", "carbsG": "", "fatG": ""
    });
    let diary = "/v1/nutrition/diary/2031-03-13";
    world.send("POST", diary, lunch).await;
    let out = json!({ "kind": "out" });
    world.send("PUT", "/v1/dinners/2031-03-13", out).await;
    let open = format!("{sessions}?active=true");
    let session = async || {
        let open = world.send("GET", &open, Value::Null).await;
        format!("{sessions}/{}", open["id"].as_str().unwrap())
    };
    world.keep("glance-left.json", 200, path).await;
    world.send("DELETE", &session().await, Value::Null).await;
    world.keep("glance.json", 200, path).await;
    let start = json!({ "requestId": request_id(911) });
    world.send("POST", sessions, start).await;
    world.keep("glance-going.json", 200, path).await;
    let pause = format!("{}/pause", session().await);
    world.send("POST", &pause, Value::Null).await;
    world.keep("glance-paused.json", 200, path).await;
}

/// Answers before the owner has entered anything.
async fn unset(world: &World) {
    for (name, path) in [
        ("goals-unset.json", "/v1/goals"),
        ("setup-unset.json", "/v1/setup"),
        ("usual-sleep-unset.json", "/v1/usual-sleep"),
        ("body-weight-none.json", "/v1/body/weight"),
        ("health-status-unlinked.json", "/v1/health/status"),
        ("preferences-unset.json", "/v1/preferences"),
        ("nutrition-intake-unset.json", "/v1/nutrition/intake"),
        ("dinners-unset.json", "/v1/dinners"),
        ("fitness-plan-unset.json", "/v1/fitness/plan"),
        (
            "fitness-active-session-none.json",
            "/v1/fitness/plan/sessions?active=true",
        ),
    ] {
        world.keep(name, 200, path).await;
    }
}

async fn food(world: &World) {
    world
        .send(
            "PUT",
            "/v1/preferences",
            json!({
                "version": 0, "tabOrder": ["today", "fitness", "nutrition", "kitchen", "career"],
                "pantryStaples": ["water", "salt"], "voice": { "enabled": false, "language": "auto" }
            }),
        )
        .await;
    world.keep("preferences.json", 200, "/v1/preferences").await;
    world
        .send(
            "PUT",
            "/v1/goals",
            json!({
                "version": 0, "loseFat": true, "weightLb": "171.5", "weightBy": "2031-09-01", "heightIn": "", "exercise": "Pretend lifting",
                "calories": "2300", "proteinG": "150", "fatG": "", "cuisinePreferences": ["thai"], "avoidFoods": ["peanuts", "Okra"]
            }),
        )
        .await;
    world.keep("goals.json", 200, "/v1/goals").await;
    let diary = format!("/v1/nutrition/diary/{TODAY}");
    for (id, name, source, calories, protein, carbs, fat) in [
        (1, "Sample porridge", "packageLabel", "310", "0", "54", "6"),
        (2, "Something at a party", "estimate", "", "", "", ""),
    ] {
        world
            .send(
                "POST",
                &diary,
                json!({
                    "requestId": request_id(id), "name": name, "portion": "1 bowl",
                    "source": source, "calories": calories, "proteinG": protein,
                    "carbsG": carbs, "fatG": fat
                }),
            )
            .await;
    }
    world.keep("nutrition-diary.json", 200, &diary).await;
    world
        .keep("nutrition-again.json", 200, "/v1/nutrition/again")
        .await;
    world
        .send(
            "PUT",
            "/v1/nutrition/days/2031-03-11",
            json!({ "whole": false }),
        )
        .await;

    let answers = [
        (
            "foods-barcode.json",
            FULL_BARCODE,
            Answer::Found(Box::new(full_product())),
            200,
        ),
        (
            "foods-barcode-sparse.json",
            SPARSE_BARCODE,
            Answer::Found(Box::new(product(None))),
            200,
        ),
        (
            "foods-barcode-unknown.json",
            UNKNOWN_BARCODE,
            Answer::Missing,
            404,
        ),
    ];
    for (name, barcode, answer, status) in answers {
        world.barcodes.answer(answer);
        world
            .keep(name, status, &format!("/v1/foods/barcode/{barcode}"))
            .await;
    }

    // One bought by barcode, one with nothing known, one whose price was taken back, and one
    // used up but still priced. Of the flour only a rough amount is known.
    world
        .send(
            "POST",
            "/v1/pantry",
            json!({
                "requestId": request_id(3), "barcode": FULL_BARCODE, "location": "pantry",
                "expiresOn": "2031-09-30", "price": { "cents": 149 }
            }),
        )
        .await;
    world
        .send(
            "POST",
            "/v1/pantry",
            json!({
                "requestId": request_id(4), "name": "Leftover something", "quantity": 1.5,
                "unit": "cup", "location": "fridge"
            }),
        )
        .await;
    let oil = world
        .send(
            "POST",
            "/v1/pantry",
            json!({
                "requestId": request_id(5), "name": "Pretendoil", "quantity": 0.5, "unit": "tbsp",
                "location": "pantry", "price": { "cents": 700, "amount": 1, "unit": "l" }
            }),
        )
        .await;
    let price = oil["price"]["id"].as_str().unwrap();
    world
        .send("DELETE", &format!("/v1/prices/{price}"), Value::Null)
        .await;
    let peppers = world
        .send(
            "POST",
            "/v1/pantry",
            json!({
                "requestId": request_id(6), "name": "Inventedpeppers", "quantity": 4, "unit": "each",
                "location": "freezer", "price": { "cents": 320 }
            }),
        )
        .await;
    let peppers = peppers["id"].as_str().unwrap();
    world
        .send(
            "POST",
            &format!("/v1/pantry/{peppers}/consume"),
            json!({ "requestId": request_id(7) }),
        )
        .await;
    let flour = world
        .send(
            "POST",
            "/v1/pantry",
            json!({ "requestId": request_id(8), "name": "Pretendflour", "location": "pantry" }),
        )
        .await;
    let flour = flour["id"].as_str().unwrap();
    world
        .send(
            "PATCH",
            &format!("/v1/pantry/{flour}"),
            json!({
                "version": 1, "quantity": 2, "unit": "bag", "approximate": true,
                "each": { "amount": 5, "unit": "lb" }, "openedOn": "2031-03-01"
            }),
        )
        .await;
    world
        .keep(
            "pantry-history.json",
            200,
            &format!("/v1/pantry/{flour}/history"),
        )
        .await;
    world.keep("pantry-past.json", 200, "/v1/pantry/past").await;
    world.keep("pantry.json", 200, "/v1/pantry").await;
    for (id, line) in [
        (9, json!({ "name": "Inventedpeppers", "reason": "ranOut" })),
        (
            10,
            json!({ "name": "Pretendoil", "quantity": 1, "unit": "bottle", "reason": "manual" }),
        ),
    ] {
        let mut line = line;
        line["requestId"] = json!(request_id(id));
        let line = world.send("POST", "/v1/shopping", line).await;
        if id == 10 {
            let id = line["id"].as_str().unwrap();
            world
                .send(
                    "POST",
                    &format!("/v1/shopping/{id}/tick"),
                    json!({ "location": "pantry" }),
                )
                .await;
        }
    }
    world.keep("shopping.json", 200, "/v1/shopping").await;
}

async fn recipes(world: &World) {
    world.add_usda_foods().await;
    let mut ids = Vec::new();
    for (id, url) in [(20, BOWL_URL), (21, STEW_URL)] {
        let recipe = world
            .send(
                "POST",
                "/v1/recipes/import",
                json!({ "requestId": request_id(id), "url": url }),
            )
            .await;
        ids.push(recipe["id"].as_str().unwrap().to_owned());
    }
    let [bowl, stew] = ids.try_into().unwrap();
    for (ingredient, food) in [("examplebean", 900_001), ("pretendoil", 900_002)] {
        world
            .send(
                "PUT",
                &format!("/v1/ingredients/{ingredient}/fdc"),
                json!({ "fdcId": food }),
            )
            .await;
    }
    world
        .send(
            "POST",
            &format!("/v1/recipes/{bowl}/variations"),
            json!({
                "requestId": request_id(22), "label": "Without beans", "servings": null,
                "ingredients": [{ "line": "1 cup imaginarygrain" }, { "line": "2 madeupfruits" }],
                "steps": [{ "text": "Mix.", "minutes": 5 }]
            }),
        )
        .await;
    for (name, path) in [
        ("recipe.json", format!("/v1/recipes/{bowl}")),
        ("recipe-sparse.json", format!("/v1/recipes/{stew}")),
        (
            "cooking-recipe.json",
            format!("/v1/cooking/recipes/{bowl}?step=1"),
        ),
        (
            "cooking-recipe-sparse.json",
            format!("/v1/cooking/recipes/{stew}?step=1"),
        ),
        (
            "recipes-dishes.json",
            "/v1/recipes/dishes?q=example".to_owned(),
        ),
        (
            "recipes-suggest.json",
            "/v1/recipes/suggest?day=2031-03-11&meal=any&q=example&limit=20".to_owned(),
        ),
        (
            "recipes-suggest-page.json",
            format!("/v1/recipes/suggest?day={TODAY}&meal=dinner&limit=1"),
        ),
    ] {
        world.keep(name, 200, &path).await;
    }
    dinners(world, &stew).await;
    world.keep("eat-now.json", 200, "/v1/eat-now").await;
    let cook = request_id(23);
    world
        .send(
            "POST",
            &format!("/v1/cooking/recipes/{bowl}/complete"),
            json!({ "requestId": cook, "servingsEaten": 1.5, "day": TODAY }),
        )
        .await;
    world
        .keep(
            "cooking-cook.json",
            200,
            &format!("/v1/cooking/cooks/{cook}"),
        )
        .await;
    let leftovers = world
        .send(
            "POST",
            &format!("/v1/cooking/cooks/{cook}/leftovers"),
            json!({ "requestId": request_id(24), "servings": 2, "location": "fridge" }),
        )
        .await;
    let meal = request_id(25);
    world
        .send(
            "POST",
            &format!(
                "/v1/pantry/{}/eat",
                leftovers["id"].as_str().expect("leftovers")
            ),
            json!({ "requestId": meal, "servings": 1, "day": "2026-11-30" }),
        )
        .await;
    world
        .keep("pantry-meal.json", 200, &format!("/v1/pantry/meals/{meal}"))
        .await;
}

/// The days ahead, the list made for them, and a dish never to suggest.
async fn dinners(world: &World, stew: &str) {
    let recipe = world
        .send("GET", &format!("/v1/recipes/{stew}"), Value::Null)
        .await;
    let dish = recipe["dishId"].as_str().unwrap();
    world
        .send("PUT", &format!("/v1/dinners/refused/{dish}"), Value::Null)
        .await;
    world
        .keep("dinners-refused.json", 200, "/v1/dinners/refused")
        .await;
    world
        .send("PUT", "/v1/dinners/2031-03-14", json!({ "kind": "out" }))
        .await;
    world.keep("dinners.json", 200, "/v1/dinners").await;
    let week = world.send("GET", "/v1/dinners", Value::Null).await;
    let foods: Vec<&Value> = (week["buy"].as_array().unwrap().iter())
        .map(|need| &need["food"])
        .collect();
    world
        .send("POST", "/v1/dinners/list", json!({ "foods": foods }))
        .await;
    world
        .keep("shopping-dinners.json", 200, "/v1/shopping")
        .await;
}

/// How much to eat, once there is a weight and a day that was written down.
/// A shake with a tub in the kitchen, creatine that was just started, and one with nothing known.
async fn supplements(world: &World) {
    world
        .keep("supplements-unset.json", 200, "/v1/supplements")
        .await;
    let powder = json!({
        "requestId": request_id(910), "name": "Pretend powder", "quantity": 150, "unit": "g",
        "location": "pantry"
    });
    let powder = world.send("POST", "/v1/pantry", powder).await;
    let mut ids = Vec::new();
    for (id, supplement) in [
        (
            911,
            json!({
                "name": "Sample shake", "kind": "shake", "often": "trainingDays",
                "parts": [
                    {
                        "name": "Pretend powder", "amount": 30, "unit": "g",
                        "source": "packageLabel", "tub": powder["id"],
                        "values": { "calories": 120, "proteinG": 24, "carbsG": 3, "fatG": 1.5 }
                    },
                    { "name": "Imaginary milk", "amount": 250, "unit": "ml" }
                ]
            }),
        ),
        (
            912,
            json!({
                "name": "Creatine", "kind": "supplement", "often": "daily",
                "parts": [{ "name": "Creatine", "amount": 6, "unit": "g" }],
                "started": { "when": "on", "day": "2031-03-05" }
            }),
        ),
        (
            913,
            json!({
                "name": "Invented vitamin", "kind": "supplement", "often": "whenever",
                "parts": [{ "name": "Invented vitamin" }]
            }),
        ),
    ] {
        let body = json!({ "requestId": request_id(id), "supplement": supplement });
        let view = world.send("POST", "/v1/supplements", body).await;
        let last = view["items"].as_array().unwrap().last().unwrap();
        ids.push(last["id"].as_str().unwrap().to_owned());
    }
    for (id, one, servings) in [(914, &ids[0], 1.0), (915, &ids[2], 2.0)] {
        let body = json!({ "requestId": request_id(id), "servings": servings });
        world
            .send("POST", &format!("/v1/supplements/{one}/taken"), body)
            .await;
    }
    world.keep("supplements.json", 200, "/v1/supplements").await;
    world
        .keep("body-weight-water.json", 200, "/v1/body/weight?limit=1")
        .await;
}

async fn intake(world: &World) {
    world
        .send(
            "PUT",
            "/v1/goals",
            json!({
                "version": 1, "loseFat": true, "weightLb": "171.5", "weightBy": "2031-09-01", "heightIn": "70", "exercise": "Pretend lifting",
                "calories": "", "proteinG": "", "fatG": "", "cuisinePreferences": ["thai"], "avoidFoods": ["peanuts", "Okra"],
                "birthYear": "1990", "sex": "male"
            }),
        )
        .await;
    world
        .keep("nutrition-intake.json", 200, "/v1/nutrition/intake")
        .await;
}

async fn training(world: &World) {
    let plan = world
        .send(
            "PUT",
            "/v1/fitness/plan",
            json!({
                "version": 0, "goal": "strength", "experience": "intermediate", "daysPerWeek": 3,
                "ability": {
                    "pullUps": { "reps": 3, "answeredOn": TODAY },
                    "pushUps": { "reps": null, "answeredOn": TODAY }
                },
                "targets": [
                    { "exerciseId": "pullups", "measure": { "kind": "reps", "reps": 10 }, "by": "2031-09-01" },
                    { "exerciseId": "barbell-squat", "measure": { "kind": "load", "weight": 100, "unit": "kg", "reps": 5 }, "by": null },
                    { "exerciseId": "plank", "measure": { "kind": "seconds", "seconds": 90 }, "by": null },
                    { "exerciseId": "pushups", "measure": null, "by": null }
                ],
                "preferredDays": ["mon", "wed", "fri"], "sessionMinutes": 45,
                "splitMode": "automatic", "focus": null,
                "locations": [
                    {
                        "id": "gym", "name": "Example Gym", "isDefault": true,
                        "equipment": ["barbell", "bench", "squatRack", "dumbbells", "bodyOnly"],
                        "sizes": {
                            "dumbbellRange": { "min": 5, "max": 50, "step": 2.5, "unit": "lb", "adjustable": false, "count": 2 },
                            "bars": [{ "kind": "barbell", "weight": 20, "unit": "kg", "count": null }],
                            "plates": [{ "weight": 20, "unit": "kg", "count": 4 }, { "weight": 45, "unit": "lb", "count": null }]
                        }
                    },
                    {
                        "id": "home", "name": "Pretend Home", "isDefault": false,
                        "equipment": ["dumbbells", "kettlebell", "bands", "weightedVest", "sturdyChair"],
                        "without": ["bench"],
                        "sizes": {
                            "dumbbells": [{ "weight": 10, "unit": "lb", "count": 2 }, { "weight": 12.5, "unit": "lb", "count": 1 }],
                            "kettlebells": [{ "weight": 16, "unit": "kg", "count": 1 }, { "weight": 44, "unit": "lb", "count": 2 }],
                            "bands": ["light", "heavy"],
                            "vest": { "weight": 20, "unit": "lb", "step": 2.5 }
                        }
                    },
                    {
                        "id": "park", "name": "Made-up Park", "isDefault": false, "equipment": []
                    }
                ],
                "limitations": [
                    { "region": "shoulder", "severity": "modify", "active": true, "note": "Fine below shoulder height" },
                    { "region": "neck", "severity": "avoidLoading", "active": true },
                    { "region": "knee", "severity": "avoidLoading", "active": false }
                ],
                "exercisePrefs": { "barbell-squat": "prefer", "pushups": "exclude" },
                "units": "lb", "defaultRestSec": null, "includeWarmup": true
            }),
        )
        .await;
    assert_eq!(plan["version"], 1);
    world
        .keep("fitness-plan.json", 200, "/v1/fitness/plan")
        .await;
    world
        .send(
            "POST",
            "/v1/setup/marks",
            json!({ "marks": { "cuisines": "dismissed", "foodTargets": "skipped" } }),
        )
        .await;
    world.keep("setup.json", 200, "/v1/setup").await;

    // A finished workout this morning, and one in progress at noon.
    at("2031-03-12T06:30:00");
    let first = world
        .send(
            "POST",
            "/v1/fitness/plan/sessions",
            json!({ "requestId": request_id(40), "focus": "legs" }),
        )
        .await;
    let first = first["id"].as_str().unwrap();
    let log = async |id: u32, set: Value| {
        let mut set = set;
        set["requestId"] = json!(request_id(id));
        world.send("POST", "/v1/fitness/plan/sets", set).await;
    };
    let squat = |load: Value, rpe: Value| json!({ "exerciseId": "barbell-squat", "reps": 5, "loadLb": load, "rpe": rpe, "workoutSessionId": first });
    log(41, squat(json!(182.5), json!(8))).await;
    at("2031-03-12T07:10:00");
    log(42, squat(json!(0), Value::Null)).await;
    world
        .send(
            "POST",
            &format!("/v1/fitness/plan/sessions/{first}/finish"),
            Value::Null,
        )
        .await;
    log(
        43,
        json!({
            "exerciseId": "barbell-squat", "reps": 3, "loadLb": 200,
            "performedAt": "2031-03-11T17:00:00-05:00"
        }),
    )
    .await;
    // The day before's workout, logged today.
    let later = world
        .send(
            "POST",
            "/v1/fitness/plan/sessions",
            json!({ "requestId": request_id(38), "day": "2031-03-11" }),
        )
        .await;
    let later = format!(
        "/v1/fitness/plan/sessions/{}",
        later["id"].as_str().unwrap()
    );
    world
        .send("POST", &format!("{later}/finish"), Value::Null)
        .await;
    world
        .keep("fitness-logged-later-session.json", 200, &later)
        .await;
    world
        .keep(
            "fitness-logged-later-summary.json",
            200,
            "/v1/fitness/summary?date=2031-03-11",
        )
        .await;
    at("2031-03-12T11:50:00");
    world
        .keep("fitness-today.json", 200, "/v1/fitness/plan/today")
        .await;
    world
        .keep("fitness-progress.json", 200, "/v1/fitness/plan/progress")
        .await;
    // Another answer since the last workout, which today's says.
    let mut changed = plan.clone();
    changed["goal"] = json!("muscleGrowth");
    let changed = world.send("PUT", "/v1/fitness/plan", changed).await;
    world
        .keep("fitness-today-changed.json", 200, "/v1/fitness/plan/today")
        .await;
    let mut back = plan.clone();
    back["version"] = changed["version"].clone();
    world.send("PUT", "/v1/fitness/plan", back).await;
    let second = world
        .send(
            "POST",
            "/v1/fitness/plan/sessions",
            json!({ "requestId": request_id(44) }),
        )
        .await;
    let session = second["id"].as_str().unwrap();
    world
        .send(
            "PATCH",
            &format!("/v1/fitness/plan/sessions/{session}"),
            json!({ "version": 1, "op": "add", "exerciseId": "side-bridge", "sets": 2 }),
        )
        .await;
    let lift = second["workout"]["exercises"]
        .as_array()
        .unwrap()
        .iter()
        .find(|exercise| exercise["prescription"]["kind"] == "reps")
        .unwrap();
    log(
        45,
        json!({
            "exerciseId": lift["exerciseId"], "reps": 6, "loadLb": 95.5, "rpe": 8.5,
            "workoutSessionId": session
        }),
    )
    .await;
    log(
        46,
        json!({ "exerciseId": lift["exerciseId"], "reps": 6, "loadLb": 0, "workoutSessionId": session }),
    )
    .await;
    log(
        47,
        json!({ "exerciseId": "plank", "durationSec": 40, "workoutSessionId": session }),
    )
    .await;
    log(
        48,
        json!({
            "exerciseId": lift["exerciseId"], "reps": 5, "loadKg": 22.5, "kind": "warmup",
            "side": "left", "workoutSessionId": session
        }),
    )
    .await;
    log(
        49,
        json!({
            "exerciseId": "plank", "durationSec": 30, "loadLb": 10, "loadMode": "added",
            "workoutSessionId": session
        }),
    )
    .await;
    world
        .send(
            "PATCH",
            &format!("/v1/fitness/plan/sessions/{session}"),
            json!({ "version": 2, "op": "superset", "exerciseIds": [lift["exerciseId"], "plank"] }),
        )
        .await;
    for (name, path) in [
        (
            "fitness-finished-session.json",
            format!("/v1/fitness/plan/sessions/{first}"),
        ),
        (
            "fitness-active-session.json",
            "/v1/fitness/plan/sessions?active=true".to_owned(),
        ),
        (
            "fitness-choices.json",
            format!("/v1/fitness/plan/sessions/{session}/choices?q=curl"),
        ),
        (
            "fitness-sets.json",
            "/v1/fitness/plan/sets?exerciseId=barbell-squat".to_owned(),
        ),
        (
            "fitness-sets-hold.json",
            "/v1/fitness/plan/sets?exerciseId=plank".to_owned(),
        ),
        (
            "fitness-summary.json",
            format!("/v1/fitness/summary?date={TODAY}"),
        ),
        (
            "fitness-exercises.json",
            "/v1/fitness/exercises?q=squat&limit=3".to_owned(),
        ),
        (
            "fitness-exercise.json",
            "/v1/fitness/exercises/barbell-squat".to_owned(),
        ),
        (
            "fitness-exercise-photos.json",
            "/v1/fitness/exercises/barbell-deadlift".to_owned(),
        ),
    ] {
        world.keep(name, 200, &path).await;
    }
}

async fn body(world: &World) {
    for (id, weight, measured_at) in [
        (60, 176.0, "2031-02-09T07:00:00-06:00"),
        (61, 173.2, "2031-03-04T07:05:00-06:00"),
        (62, 171.5, "2031-03-11T07:10:00-05:00"),
    ] {
        world
            .send(
                "POST",
                "/v1/body/weight",
                json!({
                    "requestId": request_id(id), "weightLb": weight, "measuredAt": measured_at
                }),
            )
            .await;
    }
    world
        .send(
            "POST",
            "/v1/body/weight",
            json!({
                "requestId": request_id(63), "weightLb": 171.5, "source": "appleHealth",
                "measuredAt": "2031-03-12T07:00:00-05:00", "externalId": "example-reading-1",
                "deviceName": "Pretend Scale", "note": "Before breakfast"
            }),
        )
        .await;
    world
        .keep("body-weight.json", 200, "/v1/body/weight?limit=3")
        .await;
    world
        .send(
            "PUT",
            "/v1/health/status",
            json!({
                "version": 0, "deviceId": "test-iphone", "deviceName": "Test iPhone",
                "linked": true, "readPrefs": { "weight": true, "heartRate": true },
                "writePrefs": { "food": true }, "recordsPrefs": { "allergies": true },
                "lastSyncedAt": "2031-03-12T07:01:00-05:00"
            }),
        )
        .await;
    world
        .keep("health-status.json", 200, "/v1/health/status")
        .await;
    world
        .upload(
            64,
            PNG,
            &[
                ("content-type", "image/png"),
                ("x-media-kind", "photo"),
                ("x-taken-on", TODAY),
                ("x-label", "Front%20caf%C3%A9"),
            ],
        )
        .await;
    world
        .upload(
            65,
            WEBM,
            &[
                ("content-type", "video/webm"),
                ("x-media-kind", "clip"),
                ("x-duration-ms", "12500"),
            ],
        )
        .await;
    world
        .upload(
            66,
            b"\x1A\x45\xDF\xA3a clip of unknown length",
            &[("content-type", "video/webm"), ("x-media-kind", "clip")],
        )
        .await;
    world.keep("media.json", 200, "/v1/media").await;
}

/// What came from Apple Health: weights from a shortcut with a key, one of them unreadable,
/// workouts from this machine, one of them the session logged in Train, and a test and a page
/// from Actually Free Health Data.
async fn apple_health(world: &World) {
    const KEY: &str = "example-health-key";
    world
        .db
        .write(|tx, s| {
            tx.insert(s.device_token)
                .values([InsertDeviceToken::new(
                    "example-device",
                    "Apple Health key",
                    "appleHealth",
                    crate::recipes::store::sha256_hex(KEY),
                    now(),
                )])
                .execute()
        })
        .await
        .unwrap();
    let import = async |key: Option<&str>, samples: Value| {
        let mut request = Request::builder()
            .method("POST")
            .uri("/v1/health/import")
            .header(header::HOST, "127.0.0.1");
        if let Some(key) = key {
            request = request.header(header::AUTHORIZATION, format!("Bearer {key}"));
        }
        let (status, answer) = world
            .call(request.body(Body::from(samples.to_string())).unwrap())
            .await;
        assert_eq!(status, 200, "{answer}");
    };
    import(
        Some(KEY),
        json!({
            "Type": "Weight", "Value": "77.6\n1,234", "Unit": "kg\nkg",
            "Start": "2031-03-12T07:20:00-05:00\n2031-03-11T07:20:00-05:00",
            "Source": "Pretend Scale\nPretend Scale"
        }),
    )
    .await;
    import(
        None,
        json!({
            "Type": "Workout", "Id": "example-workout-1\nexample-workout-2",
            "Activity": "Pretend Lifting\nPretend Rowing",
            "Start": "2031-03-12T06:29:00-05:00\n2031-03-10T18:00:00-05:00",
            "End": "2031-03-12T07:10:00-05:00\n2031-03-10T18:31:00-05:00",
            "Kcal": "312\n", "Bpm": "128\n", "Distance": "1.5 km\n", "Source": "Pretend Watch\n"
        }),
    )
    .await;
    let page = |test: bool| {
        json!({
            "schema": "open-health-export/v1", "exportedAt": "2031-03-12T12:30:00Z", "test": test,
            "workouts": [{
                "id": "example-workout-3", "type": "Pretend Running", "durationMin": 30,
                "start": "2031-03-11T12:00:00Z", "end": "2031-03-11T12:30:00Z",
                "activeKcal": 301.5, "avgHr": 141.2, "maxHr": 167, "distanceKm": 5.2,
                "source": "Pretend Watch"
            }],
            "metrics": [
                {
                    "name": "step_count", "units": "count",
                    "data": [{
                        "id": "00000000-0000-4000-8000-000000000001", "qty": 900,
                        "date": "2031-03-11T12:00:00Z", "end": "2031-03-11T12:10:00Z",
                    }]
                },
                {
                    "name": "pretend_kind", "units": "",
                    "data": [{ "id": "example-1", "date": "2031-03-11T12:00:00Z", "qty": 1 }]
                }
            ],
            "sleep": [{
                "id": "00000000-0000-4000-8000-000000000002", "stage": "core",
                "start": "2031-03-11T04:00:00Z", "end": "2031-03-11T11:00:00Z",
                "source": "Pretend Watch"
            }],
            "deleted": []
        })
    };
    import(Some(KEY), page(true)).await;
    import(Some(KEY), page(false)).await;
    world
        .keep("health-received.json", 200, "/v1/health/received")
        .await;
    world
        .keep(
            "health-workouts.json",
            200,
            "/v1/health/workouts?from=2031-03-10T00:00:00Z&to=2031-03-13T00:00:00Z",
        )
        .await;
    world
        .keep(
            "health-facts.json",
            200,
            "/v1/health/facts?from=2031-03-10&to=2031-03-12",
        )
        .await;
    for (id, kind, text) in [
        (90, "note", "Pretend headache after rowing"),
        (91, "question", "Is a pretend question fine?"),
    ] {
        let note = json!({ "requestId": request_id(id), "kind": kind, "text": text });
        world.send("POST", "/v1/health/notes", note).await;
    }
    world
        .keep("health-notes.json", 200, "/v1/health/notes")
        .await;
}

async fn career(world: &World) {
    // 14:30 in Lisbon is 09:30 in Chicago.
    let lead = world
        .send_from(
            "Europe/Lisbon",
            "POST",
            "/v1/career",
            json!({
                "requestId": request_id(80), "company": "Example Kites", "role": "Kite tester",
                "location": "Nowhere", "comp": "$1 a year", "stage": "interview",
                "contact": { "name": "Sam Sample" }, "fit": "Enjoys wind.",
                "evidence": [
                    {
                        "need": "Kites", "proof": "Flew one.", "strength": "strong",
                        "guideUrl": "https://example.com/kites"
                    },
                    { "need": "Weather", "strength": "gap" }
                ],
                "nextStep": { "text": "Fly a kite", "dueOn": "2031-03-10", "time": "14:30" }
            }),
        )
        .await;
    let lead = format!("/v1/career/{}", lead["id"].as_str().unwrap());
    world
        .send(
            "POST",
            &format!("{lead}/log"),
            json!({ "requestId": request_id(81), "text": "Bought string" }),
        )
        .await;
    let sparse = world
        .send(
            "POST",
            "/v1/career",
            json!({ "requestId": request_id(82), "company": "Pretend Pots", "role": "Potter" }),
        )
        .await;
    let sparse = format!("/v1/career/{}", sparse["id"].as_str().unwrap());
    for (name, path) in [
        ("career-lead.json", lead.as_str()),
        ("career-lead-sparse.json", sparse.as_str()),
        ("career-summary.json", "/v1/career/summary"),
    ] {
        world.keep(name, 200, path).await;
    }
}
