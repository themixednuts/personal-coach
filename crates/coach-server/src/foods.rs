//! Barcode → product lookup and owner-entered products. Lookup order: the local
//! `food_product` table (the cache plus the owner's own products), then USDA FoodData Central
//! when `COACH_FDC_API_KEY` is set, then Open Food Facts. A barcode no source knows is
//! remembered for a week; found products are kept until a `?refresh=true` lookup.

pub mod upstream;

use std::{sync::Arc, time::Duration};

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use coach_core::{
    barcode::{Gtin, Scan, Symbology, parse_scan},
    food::{Measure, Nutrients, ProductData, Source},
    units::canonical_unit,
};
use drizzle::core::expr::{eq, gt};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use crate::storage::{
    CoachDb, DbResult, InsertFoodBarcodeMiss, InsertFoodProduct, Schema, SelectFoodBarcodeMiss,
    SelectFoodProduct, StorageError, Tx, UpdateFoodBarcodeMiss, UpdateFoodProduct, now, nullable,
    time_text, vanished,
};
pub use upstream::ProductSource;

type Reply = (StatusCode, &'static str);

/// Upper bound for one source, on top of the HTTP client's own timeouts.
const FETCH_TIMEOUT: Duration = Duration::from_secs(12);
const MISS_TTL: SignedDuration = SignedDuration::from_hours(7 * 24);
const NOT_FOUND_MESSAGE: &str =
    "No food database knows this barcode yet. Add the product yourself.";
const UPSTREAM_DOWN: Reply = (
    StatusCode::SERVICE_UNAVAILABLE,
    "Couldn't reach the food databases. Try again, or add the product yourself.",
);

#[derive(Clone)]
pub struct Foods {
    db: CoachDb,
    sources: Arc<[Arc<dyn ProductSource>]>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Product {
    pub id: String,
    #[serde(flatten)]
    pub data: ProductData,
    pub fetched_at: String,
}

pub enum Resolved {
    Found {
        product: Box<Product>,
        cached: bool,
    },
    NotFound {
        cached: bool,
    },
    /// A source failed and nothing was found or cached.
    Unavailable,
}

impl Foods {
    pub fn new(db: CoachDb, sources: Vec<Arc<dyn ProductSource>>) -> Self {
        Self {
            db,
            sources: sources.into(),
        }
    }

    pub fn db(&self) -> &CoachDb {
        &self.db
    }

    pub async fn resolve(&self, gtin: &Gtin, refresh: bool) -> Result<Resolved, StorageError> {
        let key = gtin.as_str().to_owned();
        let (cached, missed) = self
            .db
            .read(move |tx, s| Ok((product_by_gtin(tx, s, &key)?, fresh_miss(tx, s, &key)?)))
            .await?;
        match cached {
            Some(product) if !refresh || product.data.source == Source::User => {
                return Ok(Resolved::Found {
                    product: Box::new(product),
                    cached: true,
                });
            }
            None if missed && !refresh => return Ok(Resolved::NotFound { cached: true }),
            _ => {}
        }
        let mut failed = false;
        for source in self.sources.iter() {
            let name = source.source().as_str();
            match tokio::time::timeout(FETCH_TIMEOUT, source.fetch(gtin)).await {
                Ok(Ok(Some(mut data))) => {
                    data.gtin = Some(gtin.as_str().to_owned());
                    data.source = source.source();
                    let product = self
                        .db
                        .write(move |tx, s| store_fetched(tx, s, data))
                        .await?;
                    return Ok(Resolved::Found {
                        product: Box::new(product),
                        cached: false,
                    });
                }
                Ok(Ok(None)) => {}
                Ok(Err(error)) => {
                    eprintln!("Product lookup in {name} for {gtin} failed: {error}");
                    failed = true;
                }
                Err(_) => {
                    eprintln!("Product lookup in {name} for {gtin} timed out");
                    failed = true;
                }
            }
        }
        if let Some(product) = cached {
            // A refresh that couldn't get anything better keeps what we had.
            return Ok(Resolved::Found {
                product: Box::new(product),
                cached: true,
            });
        }
        if failed {
            return Ok(Resolved::Unavailable);
        }
        let key = gtin.as_str().to_owned();
        self.db
            .write(move |tx, s| {
                let misses = s.food_barcode_miss;
                let checked_at = now();
                tx.insert(misses)
                    .values([InsertFoodBarcodeMiss::new(key).with_checked_at(checked_at.clone())])
                    .on_conflict(misses.gtin)
                    .do_update(UpdateFoodBarcodeMiss::default().with_checked_at(checked_at))
                    .execute()?;
                Ok(())
            })
            .await?;
        Ok(Resolved::NotFound { cached: false })
    }

    pub async fn product(&self, id: String) -> Result<Option<Product>, StorageError> {
        self.db.read(move |tx, s| product_by_id(tx, s, &id)).await
    }
}

pub fn routes(foods: Foods) -> Router {
    Router::new()
        .route("/barcode/{code}", get(barcode))
        .route("/products", post(create_product))
        .route("/products/{id}", get(product))
        .with_state(foods)
}

pub(crate) fn unavailable(error: StorageError) -> (StatusCode, &'static str) {
    eprintln!("Food storage unavailable: {error}");
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "Couldn't reach your food data. Try again.",
    )
}

fn invalid(message: &'static str) -> Reply {
    (StatusCode::UNPROCESSABLE_ENTITY, message)
}

pub(crate) fn valid_request_id(value: &str) -> bool {
    (8..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Trimmed text with inner whitespace collapsed; `None` when blank, too long or not printable.
pub(crate) fn clean_text(value: &str, max: usize) -> Result<Option<String>, ()> {
    let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if value.is_empty() {
        return Ok(None);
    }
    if value.chars().count() > max || value.chars().any(char::is_control) {
        return Err(());
    }
    Ok(Some(value))
}

pub(crate) fn today() -> jiff::civil::Date {
    jiff::ZonedDateTime::now().date()
}

impl From<SelectFoodProduct> for Product {
    fn from(row: SelectFoodProduct) -> Self {
        Self {
            id: row.id,
            data: row.payload,
            fetched_at: row.fetched_at,
        }
    }
}

fn product_by_id(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<Product>> {
    let row: Option<SelectFoodProduct> = tx
        .select(())
        .from(s.food_product)
        .r#where(eq(s.food_product.id, id))
        .get()?;
    Ok(row.map(Product::from))
}

fn product_by_gtin(tx: &Tx<'_>, s: Schema, gtin: &str) -> DbResult<Option<Product>> {
    let row: Option<SelectFoodProduct> = tx
        .select(())
        .from(s.food_product)
        .r#where(eq(s.food_product.gtin, gtin))
        .get()?;
    Ok(row.map(Product::from))
}

/// A miss recorded within the last week.
fn fresh_miss(tx: &Tx<'_>, s: Schema, gtin: &str) -> DbResult<bool> {
    let misses = s.food_barcode_miss;
    let since = time_text(Timestamp::now() - MISS_TTL);
    let row: Option<SelectFoodBarcodeMiss> = tx
        .select(())
        .from(misses)
        .r#where((eq(misses.gtin, gtin), gt(misses.checked_at, since)))
        .get()?;
    Ok(row.is_some())
}

fn forget_miss(tx: &Tx<'_>, s: Schema, gtin: &str) -> DbResult<()> {
    let misses = s.food_barcode_miss;
    tx.delete(misses).r#where(eq(misses.gtin, gtin)).execute()?;
    Ok(())
}

/// Caches fetched data under its GTIN. The owner's own product for a barcode is never
/// replaced by fetched data.
fn store_fetched(tx: &Tx<'_>, s: Schema, data: ProductData) -> DbResult<Product> {
    let products = s.food_product;
    let gtin = data
        .gtin
        .clone()
        .ok_or_else(|| drizzle::error::DrizzleError::Other("fetched product has no GTIN".into()))?;
    match product_by_gtin(tx, s, &gtin)? {
        Some(owned) if owned.data.source == Source::User => return Ok(owned),
        Some(_) => {
            tx.update(products)
                .set(
                    UpdateFoodProduct::default()
                        .with_source(data.source.as_str())
                        .with_name(crate::storage::set_nullable(data.name.clone()))
                        .with_payload(data)
                        .with_fetched_at(now()),
                )
                .r#where(eq(products.gtin, &gtin))
                .execute()?;
        }
        None => {
            tx.insert(products)
                .values([InsertFoodProduct::new(
                    uuid::Uuid::new_v4().to_string(),
                    data.source.as_str(),
                    data.clone(),
                )
                .with_gtin(&gtin)
                .with_name(nullable(data.name))])
                .execute()?;
            crate::pantry::product_added(tx, s, &gtin)?;
        }
    }
    forget_miss(tx, s, &gtin)?;
    product_by_gtin(tx, s, &gtin)?.ok_or_else(|| vanished("the fetched product"))
}
// ---- Lookup ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LookupQuery {
    symbology: Option<Symbology>,
    #[serde(default)]
    refresh: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LookupView {
    scan: Scan,
    product: Option<Product>,
    /// Answered from the local database without calling a food database.
    cached: bool,
    message: Option<&'static str>,
}

/// `code` is the decoded barcode text, percent-encoded when it is a GS1 Digital Link URL or
/// contains a group separator.
async fn barcode(
    State(foods): State<Foods>,
    Path(code): Path<String>,
    Query(query): Query<LookupQuery>,
) -> Result<Response, Reply> {
    let scan =
        parse_scan(&code, query.symbology, today()).map_err(|error| invalid(error.message()))?;
    match foods
        .resolve(&scan.gtin, query.refresh)
        .await
        .map_err(unavailable)?
    {
        Resolved::Found { product, cached } => Ok(Json(LookupView {
            scan,
            product: Some(*product),
            cached,
            message: None,
        })
        .into_response()),
        Resolved::NotFound { cached } => Ok((
            StatusCode::NOT_FOUND,
            Json(LookupView {
                scan,
                product: None,
                cached,
                message: Some(NOT_FOUND_MESSAGE),
            }),
        )
            .into_response()),
        Resolved::Unavailable => Err(UPSTREAM_DOWN),
    }
}

async fn product(
    State(foods): State<Foods>,
    Path(id): Path<String>,
) -> Result<Json<Product>, Reply> {
    foods
        .product(id)
        .await
        .map_err(unavailable)?
        .map(Json)
        .ok_or((StatusCode::NOT_FOUND, "Unknown product."))
}

// ---- Owner-entered products ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NewProduct {
    request_id: String,
    #[serde(default)]
    barcode: Option<String>,
    #[serde(default)]
    symbology: Option<Symbology>,
    name: String,
    #[serde(default)]
    brand: Option<String>,
    #[serde(default)]
    package_size: Option<Measure>,
    #[serde(default)]
    serving_size: Option<Measure>,
    #[serde(default)]
    per100: Option<Nutrients>,
    #[serde(default)]
    per100_unit: Option<String>,
    #[serde(default)]
    per_serving: Option<Nutrients>,
}

/// The owner states the unit, so any unit is kept (`6 eggs` is a fine package size).
fn owner_measure(
    measure: Option<Measure>,
    message: &'static str,
) -> Result<Option<Measure>, Reply> {
    let Some(measure) = measure else {
        return Ok(None);
    };
    let text = measure
        .text
        .as_deref()
        .map(|text| clean_text(text, 120))
        .transpose()
        .map_err(|()| invalid(message))?
        .flatten();
    let unit = measure.unit.as_deref().map(canonical_unit);
    match (measure.amount, unit) {
        (Some(amount), Some(Some(unit))) if amount.is_finite() && amount > 0.0 => {
            Ok(Some(Measure {
                amount: Some(amount),
                unit: Some(unit),
                text,
            }))
        }
        (None, None) => Ok(text.as_deref().and_then(Measure::from_text)),
        _ => Err(invalid(message)),
    }
}

fn owner_nutrients(nutrients: Option<Nutrients>) -> Result<Option<Nutrients>, Reply> {
    match nutrients {
        Some(values) if !values.is_valid() => Err(invalid(
            "Enter nutrients as numbers of zero or more, or leave them blank.",
        )),
        Some(values) => Ok(values.reported()),
        None => Ok(None),
    }
}

impl NewProduct {
    fn data(self) -> Result<(String, ProductData), Reply> {
        if !valid_request_id(&self.request_id) {
            return Err(invalid("Reload and try again."));
        }
        let gtin = match self.barcode.as_deref().map(str::trim) {
            Some(code) if !code.is_empty() => Some(
                parse_scan(code, self.symbology, today())
                    .map_err(|error| invalid(error.message()))?
                    .gtin
                    .as_str()
                    .to_owned(),
            ),
            _ => None,
        };
        let name = clean_text(&self.name, 120)
            .ok()
            .flatten()
            .ok_or(invalid("Name the product, up to 120 characters."))?;
        let brand = self
            .brand
            .as_deref()
            .map(|brand| clean_text(brand, 120))
            .transpose()
            .map_err(|()| invalid("Shorten the brand."))?
            .flatten();
        let per_100 = owner_nutrients(self.per100)?;
        let per_100_unit = match &per_100 {
            None => None,
            Some(_) => Some(
                self.per100_unit
                    .as_deref()
                    .and_then(canonical_unit)
                    .filter(|unit| unit == "g" || unit == "ml")
                    .ok_or(invalid(
                        "Say whether the per-100 values are per 100 g or 100 ml.",
                    ))?,
            ),
        };
        Ok((
            self.request_id,
            ProductData {
                gtin,
                name: Some(name),
                brand,
                package_size: owner_measure(self.package_size, "Check the package size and unit.")?,
                serving_size: owner_measure(self.serving_size, "Check the serving size and unit.")?,
                per_100,
                per_100_unit,
                per_serving: owner_nutrients(self.per_serving)?,
                source: Source::User,
                source_id: None,
                source_url: None,
                license: None,
                license_url: None,
                attribution: None,
            },
        ))
    }
}

enum Saved {
    Created(Product),
    Existing(Product),
    Conflict(&'static str),
}

async fn create_product(
    State(foods): State<Foods>,
    Json(input): Json<NewProduct>,
) -> Result<Response, Reply> {
    let (request_id, data) = input.data()?;
    let saved = foods
        .db
        .write(move |tx, s| {
            let products = s.food_product;
            let receipt: Option<SelectFoodProduct> = tx
                .select(())
                .from(products)
                .r#where(eq(products.request_id, &request_id))
                .get()?;
            if let Some(receipt) = receipt {
                let same = serde_json::to_value(&receipt.payload).ok()
                    == serde_json::to_value(&data).ok();
                return Ok(if same {
                    Saved::Existing(receipt.into())
                } else {
                    Saved::Conflict(
                        "This product was already saved with different details. Reload to add another.",
                    )
                });
            }
            if let Some(gtin) = &data.gtin
                && product_by_gtin(tx, s, gtin)?.is_some()
            {
                return Ok(Saved::Conflict("This barcode already has a product."));
            }
            let id = uuid::Uuid::new_v4().to_string();
            let gtin = data.gtin.clone();
            tx.insert(products)
                .values([InsertFoodProduct::new(&id, Source::User.as_str(), data.clone())
                    .with_gtin(nullable(gtin.clone()))
                    .with_request_id(&request_id)
                    .with_name(nullable(data.name))])
                .execute()?;
            if let Some(gtin) = gtin {
                forget_miss(tx, s, &gtin)?;
                crate::pantry::product_added(tx, s, &gtin)?;
            }
            let product = product_by_id(tx, s, &id)?.ok_or_else(|| vanished("the new product"))?;
            Ok(Saved::Created(product))
        })
        .await
        .map_err(unavailable)?;
    match saved {
        Saved::Created(product) => Ok((StatusCode::CREATED, Json(product)).into_response()),
        Saved::Existing(product) => Ok(Json(product).into_response()),
        Saved::Conflict(message) => Err((StatusCode::CONFLICT, message)),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    use futures_util::future::BoxFuture;
    use serde_json::{Value, json};

    use super::upstream::UpstreamError;
    use super::*;

    #[derive(Clone)]
    pub(crate) enum Answer {
        Found(Box<ProductData>),
        Missing,
        Down,
    }

    pub(crate) struct Fake {
        source: Source,
        answer: Mutex<Answer>,
        calls: AtomicUsize,
    }

    impl Fake {
        pub(crate) fn new(source: Source, answer: Answer) -> Arc<Self> {
            Arc::new(Self {
                source,
                answer: Mutex::new(answer),
                calls: AtomicUsize::new(0),
            })
        }

        pub(crate) fn answer(&self, answer: Answer) {
            *self.answer.lock().unwrap() = answer;
        }

        pub(crate) fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    impl ProductSource for Fake {
        fn source(&self) -> Source {
            self.source
        }

        fn fetch<'a>(
            &'a self,
            _gtin: &'a Gtin,
        ) -> BoxFuture<'a, Result<Option<ProductData>, UpstreamError>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let answer = self.answer.lock().unwrap().clone();
            Box::pin(async move {
                match answer {
                    Answer::Found(data) => Ok(Some(*data)),
                    Answer::Missing => Ok(None),
                    Answer::Down => Err(UpstreamError::Unreachable("offline".into())),
                }
            })
        }
    }

    pub(crate) fn fetched(source: Source, name: &str) -> Box<ProductData> {
        Box::new(ProductData {
            gtin: None,
            name: Some(name.to_owned()),
            brand: Some("Acme".to_owned()),
            package_size: Measure::from_text("400 g"),
            serving_size: None,
            per_100: Some(Nutrients {
                kcal: Some(250.0),
                protein_g: Some(8.0),
                ..Nutrients::default()
            }),
            per_100_unit: Some("g".to_owned()),
            per_serving: None,
            source,
            source_id: Some("1".to_owned()),
            source_url: None,
            license: None,
            license_url: None,
            attribution: None,
        })
    }

    pub(crate) fn temp_db(name: &str) -> (CoachDb, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!(
            "coach-{name}-{}-{}.sqlite3",
            std::process::id(),
            jiff::Timestamp::now().as_nanosecond()
        ));
        (CoachDb::open(&path).unwrap(), path)
    }

    async fn lookup(foods: &Foods, code: &str, refresh: bool) -> (StatusCode, Value) {
        let query = LookupQuery {
            symbology: None,
            refresh,
        };
        let response =
            match barcode(State(foods.clone()), Path(code.to_owned()), Query(query)).await {
                Ok(response) => response,
                Err(reply) => reply.into_response(),
            };
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    async fn age_misses(foods: &Foods, days: i64) {
        foods
            .db
            .write(move |tx, s| {
                let misses = s.food_barcode_miss;
                let checked_at =
                    time_text(Timestamp::now() - SignedDuration::from_hours(days * 24));
                tx.update(misses)
                    .set(UpdateFoodBarcodeMiss::default().with_checked_at(checked_at))
                    .r#where(drizzle::core::expr::is_not_null(misses.gtin))
                    .execute()?;
                Ok(())
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn encoded_digital_links_and_hints_reach_the_parser_through_the_router() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let (db, path) = temp_db("foods-router");
        let off = Fake::new(
            Source::OpenFoodFacts,
            Answer::Found(fetched(Source::OpenFoodFacts, "Tea")),
        );
        let app = Router::new().nest("/v1/foods", routes(Foods::new(db, vec![off])));
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let get = |target: &'static str| async move {
            let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
            let request =
                format!("GET {target} HTTP/1.1\r\nhost: coach\r\nconnection: close\r\n\r\n");
            stream.write_all(request.as_bytes()).await.unwrap();
            let mut response = String::new();
            stream.read_to_string(&mut response).await.unwrap();
            let (head, body) = response.split_once("\r\n\r\n").unwrap();
            (
                head[9..12].to_owned(),
                serde_json::from_str::<Value>(body).unwrap_or_default(),
            )
        };

        let (status, body) = get(
            "/v1/foods/barcode/https%3A%2F%2Fid.gs1.org%2F01%2F09506000134352%2F10%2FL1%3F17%3D270615",
        )
        .await;
        assert_eq!(status, "200");
        assert_eq!(body["scan"]["format"], "gs1DigitalLink");
        assert_eq!(body["scan"]["expiresOn"], "2027-06-15");
        assert_eq!(body["scan"]["batch"], "L1");
        assert_eq!(body["product"]["gtin"], "09506000134352");

        let (_, hinted) = get("/v1/foods/barcode/01234565?symbology=upc_e").await;
        assert_eq!(hinted["scan"]["gtin"], "00012345000065");
        let (status, _) = get("/v1/foods/products/nope").await;
        assert_eq!(status, "404");
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn lookups_try_the_cache_then_usda_then_open_food_facts() {
        let (db, path) = temp_db("foods-order");
        let usda = Fake::new(Source::Usda, Answer::Missing);
        let off = Fake::new(
            Source::OpenFoodFacts,
            Answer::Found(fetched(Source::OpenFoodFacts, "Oats")),
        );
        let foods = Foods::new(db, vec![usda.clone(), off.clone()]);

        let (status, body) = lookup(&foods, "036000291452", false).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!((usda.calls(), off.calls()), (1, 1));
        assert_eq!(body["cached"], false);
        assert_eq!(body["scan"]["gtin"], "00036000291452");
        assert_eq!(body["product"]["gtin"], "00036000291452");
        assert_eq!(body["product"]["name"], "Oats");
        assert_eq!(body["product"]["source"], "openFoodFacts");
        assert_eq!(body["product"]["per100"]["kcal"], 250.0);
        assert!(
            body["product"]["per100"]["fiberG"].is_null(),
            "missing stays null"
        );
        assert!(body["product"]["fetchedAt"].is_string());

        // The same product scanned as EAN-13 is a cache hit; no upstream calls.
        let (status, again) = lookup(&foods, "0036000291452", false).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(again["cached"], true);
        assert_eq!(again["product"]["id"], body["product"]["id"]);
        assert_eq!((usda.calls(), off.calls()), (1, 1));

        // USDA answers first when it knows the product.
        usda.answer(Answer::Found(fetched(Source::Usda, "Rolled oats")));
        let (_, usda_hit) = lookup(&foods, "4006381333931", false).await;
        assert_eq!(usda_hit["product"]["source"], "usda");
        assert_eq!((usda.calls(), off.calls()), (2, 1));

        // One failing source doesn't hide another's answer.
        usda.answer(Answer::Down);
        let (status, off_hit) = lookup(&foods, "96385074", false).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(off_hit["product"]["source"], "openFoodFacts");

        // A refresh replaces fetched data, and keeps the old row if every source is down.
        usda.answer(Answer::Found(fetched(Source::Usda, "Oats, refreshed")));
        let (_, refreshed) = lookup(&foods, "036000291452", true).await;
        assert_eq!(refreshed["product"]["name"], "Oats, refreshed");
        assert_eq!(refreshed["product"]["id"], body["product"]["id"]);
        usda.answer(Answer::Down);
        off.answer(Answer::Down);
        let (status, kept) = lookup(&foods, "036000291452", true).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(kept["product"]["name"], "Oats, refreshed");

        let (status, _) = lookup(&foods, "036000291453", false).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        drop(foods);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn unknown_barcodes_are_remembered_for_a_week() {
        let (db, path) = temp_db("foods-miss");
        let usda = Fake::new(Source::Usda, Answer::Down);
        let off = Fake::new(Source::OpenFoodFacts, Answer::Missing);
        let foods = Foods::new(db, vec![usda.clone(), off.clone()]);

        // A source being down is not proof the product doesn't exist: 503, nothing cached.
        let (status, _) = lookup(&foods, "4006381333931", false).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);

        usda.answer(Answer::Missing);
        let (status, body) = lookup(&foods, "4006381333931", false).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["cached"], false);
        assert_eq!(body["scan"]["gtin"], "04006381333931");
        assert!(body["product"].is_null());
        assert_eq!((usda.calls(), off.calls()), (2, 2));

        let (status, body) = lookup(&foods, "4006381333931", false).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["cached"], true);
        assert_eq!((usda.calls(), off.calls()), (2, 2), "the miss is cached");

        age_misses(&foods, 8).await;
        off.answer(Answer::Found(fetched(
            Source::OpenFoodFacts,
            "Pencil cereal",
        )));
        let (status, body) = lookup(&foods, "4006381333931", false).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["product"]["name"], "Pencil cereal");
        assert_eq!(off.calls(), 3);
        drop(foods);
        let _ = std::fs::remove_file(path);
    }

    async fn create(foods: &Foods, body: Value) -> (StatusCode, Value) {
        let response = match create_product(
            State(foods.clone()),
            Json(serde_json::from_value(body).unwrap()),
        )
        .await
        {
            Ok(response) => response,
            Err(reply) => reply.into_response(),
        };
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    #[tokio::test]
    async fn owners_add_products_for_barcodes_nobody_knows() {
        let (db, path) = temp_db("foods-user");
        let off = Fake::new(Source::OpenFoodFacts, Answer::Missing);
        let foods = Foods::new(db, vec![off.clone()]);
        let (status, _) = lookup(&foods, "4006381333931", false).await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        let input = json!({
            "requestId": "product-0001",
            "barcode": "4006381333931",
            "name": "  Corner shop   granola ",
            "packageSize": {"amount": 500, "unit": "Grams"},
            "per100": {"kcal": 420, "proteinG": 9.5},
            "per100Unit": "g",
            "perServing": {}
        });
        let (status, created) = create(&foods, input.clone()).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(created["name"], "Corner shop granola");
        assert_eq!(created["source"], "user");
        assert_eq!(created["gtin"], "04006381333931");
        assert_eq!(created["packageSize"]["unit"], "g");
        assert_eq!(created["per100"]["proteinG"], 9.5);
        assert!(created["per100"]["fatG"].is_null());
        assert!(
            created["perServing"].is_null(),
            "an empty block is not data"
        );
        assert!(created["attribution"].is_null());

        let (status, retry) = create(&foods, input.clone()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(retry["id"], created["id"]);
        let mut changed = input.clone();
        changed["name"] = json!("Granola");
        assert_eq!(create(&foods, changed).await.0, StatusCode::CONFLICT);
        let mut duplicate = input.clone();
        duplicate["requestId"] = json!("product-0002");
        assert_eq!(create(&foods, duplicate).await.0, StatusCode::CONFLICT);

        // The owner's product answers the next scan, without asking upstream again.
        let (status, scanned) = lookup(&foods, "4006381333931", true).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(scanned["product"]["id"], created["id"]);
        assert_eq!(off.calls(), 1);

        let loose = json!({"requestId": "product-0003", "name": "Farm eggs",
            "packageSize": {"amount": 6, "unit": "eggs"}});
        let (status, eggs) = create(&foods, loose).await;
        assert_eq!(status, StatusCode::CREATED);
        assert!(eggs["gtin"].is_null());
        assert_eq!(eggs["packageSize"]["unit"], "eggs");

        for bad in [
            json!({"requestId": "product-0004", "name": " "}),
            json!({"requestId": "product-0005", "name": "X", "per100": {"kcal": -5}, "per100Unit": "g"}),
            json!({"requestId": "product-0006", "name": "X", "per100": {"kcal": 5}}),
            json!({"requestId": "product-0007", "name": "X", "packageSize": {"amount": 5}}),
            json!({"requestId": "product-0008", "name": "X", "barcode": "4006381333932"}),
        ] {
            assert_eq!(
                create(&foods, bad).await.0,
                StatusCode::UNPROCESSABLE_ENTITY
            );
        }
        drop(foods);
        let _ = std::fs::remove_file(path);
    }
}
