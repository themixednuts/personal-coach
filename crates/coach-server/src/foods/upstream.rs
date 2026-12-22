//! Upstream product databases. Each is a [`ProductSource`] so tests can swap in fakes; the
//! HTTP clients are only built by [`from_env`]. Parsing keeps a missing value missing: a
//! nutrient the source didn't report is `None`, never zero.

use std::{
    collections::VecDeque,
    env, fmt,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use coach_core::{
    barcode::Gtin,
    food::{Measure, Nutrients, ProductData, Source},
    units::canonical_unit,
};
use futures_util::future::BoxFuture;
use serde_json::Value;

pub const USER_AGENT: &str = "PersonalCoach/0.1 (self-hosted)";
const OFF_BASE: &str = "https://world.openfoodfacts.org";
const OFF_FIELDS: &str = "code,product_name,product_name_en,generic_name,brands,quantity,\
product_quantity,product_quantity_unit,serving_size,serving_quantity,serving_quantity_unit,\
nutrition_data_per,no_nutrition_data,nutriments";
pub const OFF_ATTRIBUTION: &str = "Data from Open Food Facts, ODbL";
const OFF_LICENSE: &str = "ODbL-1.0";
const OFF_LICENSE_URL: &str = "https://opendatacommons.org/licenses/odbl/1-0/";
/// Open Food Facts allows 15 product reads per minute per IP.
const OFF_READS_PER_MINUTE: usize = 15;
const FDC_BASE: &str = "https://api.nal.usda.gov/fdc/v1";
pub const FDC_ATTRIBUTION: &str = "U.S. Department of Agriculture, Agricultural Research Service. FoodData Central. fdc.nal.usda.gov";
const FDC_LICENSE: &str = "CC0-1.0";
const FDC_LICENSE_URL: &str = "https://creativecommons.org/publicdomain/zero/1.0/";
/// Product JSON is a few kilobytes; anything far larger is not what we asked for.
const MAX_BODY_BYTES: u64 = 4 * 1024 * 1024;

pub trait ProductSource: Send + Sync {
    fn source(&self) -> Source;

    /// `Ok(None)` when the source answered and doesn't know the barcode.
    fn fetch<'a>(
        &'a self,
        gtin: &'a Gtin,
    ) -> BoxFuture<'a, Result<Option<ProductData>, UpstreamError>>;
}

#[derive(Debug)]
pub enum UpstreamError {
    RateLimited,
    Unreachable(String),
    Invalid(String),
}

impl fmt::Display for UpstreamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RateLimited => f.write_str("rate limited"),
            Self::Unreachable(detail) => write!(f, "unreachable: {detail}"),
            Self::Invalid(detail) => write!(f, "unexpected response: {detail}"),
        }
    }
}

/// USDA first when `COACH_FDC_API_KEY` is set, then Open Food Facts.
pub fn from_env() -> Vec<Arc<dyn ProductSource>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .user_agent(USER_AGENT)
        .timeout_connect(Some(Duration::from_secs(4)))
        .timeout_global(Some(Duration::from_secs(8)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut sources: Vec<Arc<dyn ProductSource>> = Vec::new();
    if let Some(key) = env::var("COACH_FDC_API_KEY")
        .ok()
        .map(|key| key.trim().to_owned())
        .filter(|key| !key.is_empty())
    {
        sources.push(Arc::new(FoodDataCentral {
            agent: agent.clone(),
            key,
        }));
    }
    sources.push(Arc::new(OpenFoodFacts {
        agent,
        limiter: RateLimiter::new(OFF_READS_PER_MINUTE, Duration::from_secs(60)),
    }));
    sources
}

// ---- Rate limiting ----

/// Sliding-window limiter. Callers that are over the limit fail fast instead of queueing,
/// so a scan never hangs; the cache absorbs repeat scans.
pub struct RateLimiter {
    max: usize,
    window: Duration,
    state: Mutex<(VecDeque<Instant>, Option<Instant>)>,
}

impl RateLimiter {
    pub fn new(max: usize, window: Duration) -> Self {
        Self {
            max,
            window,
            state: Mutex::new((VecDeque::new(), None)),
        }
    }

    pub fn try_acquire(&self, now: Instant) -> bool {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let (calls, paused_until) = &mut *state;
        if paused_until.is_some_and(|until| now < until) {
            return false;
        }
        while calls
            .front()
            .is_some_and(|call| now.duration_since(*call) >= self.window)
        {
            calls.pop_front();
        }
        if calls.len() >= self.max {
            return false;
        }
        calls.push_back(now);
        true
    }

    /// After a 429 or 503 from upstream, stop calling for a full window.
    pub fn pause(&self, now: Instant) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        state.1 = Some(now + self.window);
    }
}

// ---- HTTP helpers ----

/// GETs JSON on a blocking thread. Non-2xx statuses come back with a `Null` body. The FDC key
/// travels in a header, never in the URL, so it can't reach logs through error text.
async fn get_json(
    agent: &ureq::Agent,
    url: String,
    api_key: Option<&str>,
) -> Result<(u16, Value), UpstreamError> {
    let agent = agent.clone();
    let api_key = api_key.map(str::to_owned);
    tokio::task::spawn_blocking(move || {
        let mut request = agent.get(&url);
        if let Some(key) = &api_key {
            request = request.header("X-Api-Key", key);
        }
        let mut response = request
            .call()
            .map_err(|error| UpstreamError::Unreachable(error.to_string()))?;
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            return Ok((status, Value::Null));
        }
        let body = response
            .body_mut()
            .with_config()
            .limit(MAX_BODY_BYTES)
            .read_to_vec()
            .map_err(|error| UpstreamError::Unreachable(error.to_string()))?;
        let value = serde_json::from_slice(&body)
            .map_err(|error| UpstreamError::Invalid(error.to_string()))?;
        Ok((status, value))
    })
    .await
    .map_err(|error| UpstreamError::Unreachable(error.to_string()))?
}

/// A JSON number, or a numeric string as Open Food Facts sometimes sends. Negative and
/// non-finite values are treated as unreported.
fn number(value: Option<&Value>) -> Option<f64> {
    let number = match value? {
        Value::Number(number) => number.as_f64()?,
        Value::String(text) => text.trim().replace(',', ".").parse().ok()?,
        _ => return None,
    };
    (number.is_finite() && number >= 0.0).then_some(number)
}

fn text(value: Option<&Value>) -> Option<String> {
    let text = value?
        .as_str()?
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (!text.is_empty()).then_some(text)
}

/// Rounds to three decimals so unit conversions don't print float noise.
fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

// ---- Open Food Facts ----

pub struct OpenFoodFacts {
    agent: ureq::Agent,
    limiter: RateLimiter,
}

impl ProductSource for OpenFoodFacts {
    fn source(&self) -> Source {
        Source::OpenFoodFacts
    }

    fn fetch<'a>(
        &'a self,
        gtin: &'a Gtin,
    ) -> BoxFuture<'a, Result<Option<ProductData>, UpstreamError>> {
        Box::pin(async move {
            if !self.limiter.try_acquire(Instant::now()) {
                return Err(UpstreamError::RateLimited);
            }
            let code = gtin.off_code();
            let url = format!("{OFF_BASE}/api/v2/product/{code}.json?fields={OFF_FIELDS}");
            match get_json(&self.agent, url, None).await? {
                (404, _) => Ok(None),
                (429 | 503, _) => {
                    self.limiter.pause(Instant::now());
                    Err(UpstreamError::RateLimited)
                }
                (status, _) if !(200..300).contains(&status) => {
                    Err(UpstreamError::Unreachable(format!("HTTP {status}")))
                }
                (_, body) => Ok(parse_off(&body, gtin)),
            }
        })
    }
}

/// Normalises an Open Food Facts v2 product response.
pub fn parse_off(body: &Value, gtin: &Gtin) -> Option<ProductData> {
    if body.get("status").and_then(Value::as_i64) == Some(0) {
        return None;
    }
    let product = body.get("product").filter(|product| product.is_object())?;
    let field = |name: &str| product.get(name);
    let code = text(field("code"))
        .or_else(|| text(body.get("code")))
        .unwrap_or_else(|| gtin.off_code());
    let package_size = Measure::exact(
        number(field("product_quantity")),
        field("product_quantity_unit")
            .and_then(Value::as_str)
            .or(Some("g")),
        text(field("quantity")).as_deref(),
    )
    .or_else(|| {
        text(field("quantity"))
            .as_deref()
            .and_then(Measure::from_text)
    });
    let serving_size = Measure::exact(
        number(field("serving_quantity")),
        field("serving_quantity_unit")
            .and_then(Value::as_str)
            .or(Some("g")),
        text(field("serving_size")).as_deref(),
    );
    let no_nutrition = field("no_nutrition_data").and_then(Value::as_str) == Some("on");
    let nutriments = field("nutriments").filter(|_| !no_nutrition);
    let nutrients = |suffix: &str| {
        let value = |key: &str| number(nutriments?.get(format!("{key}{suffix}")));
        Nutrients {
            kcal: value("energy-kcal"),
            protein_g: value("proteins"),
            carbs_g: value("carbohydrates"),
            fat_g: value("fat"),
            fiber_g: value("fiber"),
            sugar_g: value("sugars"),
            // `sodium_100g` and `sodium_serving` are in grams.
            sodium_mg: value("sodium").map(|grams| round3(grams * 1000.0)),
            saturated_fat_g: value("saturated-fat"),
        }
        .reported()
    };
    let per_100 = nutrients("_100g");
    // OFF keys per-100 values `_100g` even for liquids; the product unit says which it is.
    let per_100_unit = per_100.as_ref().map(|_| {
        match field("product_quantity_unit").and_then(Value::as_str) {
            Some("ml") => "ml",
            _ => "g",
        }
        .to_owned()
    });
    let data = ProductData {
        gtin: Some(gtin.as_str().to_owned()),
        name: text(field("product_name"))
            .or_else(|| text(field("product_name_en")))
            .or_else(|| text(field("generic_name"))),
        brand: text(field("brands")),
        package_size,
        serving_size,
        per_100,
        per_100_unit,
        per_serving: nutrients("_serving"),
        source: Source::OpenFoodFacts,
        source_url: Some(format!("{OFF_BASE}/product/{code}")),
        source_id: Some(code),
        license: Some(OFF_LICENSE.to_owned()),
        license_url: Some(OFF_LICENSE_URL.to_owned()),
        attribution: Some(OFF_ATTRIBUTION.to_owned()),
    };
    (!data.is_stub()).then_some(data)
}

// ---- USDA FoodData Central ----

pub struct FoodDataCentral {
    agent: ureq::Agent,
    key: String,
}

impl FoodDataCentral {
    /// `path_and_query` only ever holds digits and fixed ASCII, so it needs no encoding.
    async fn get(&self, path_and_query: &str) -> Result<Value, UpstreamError> {
        let url = format!("{FDC_BASE}{path_and_query}");
        match get_json(&self.agent, url, Some(&self.key)).await? {
            (429, _) => Err(UpstreamError::RateLimited),
            (401 | 403, _) => Err(UpstreamError::Invalid(
                "COACH_FDC_API_KEY was rejected".into(),
            )),
            (status, _) if !(200..300).contains(&status) => {
                Err(UpstreamError::Unreachable(format!("HTTP {status}")))
            }
            (_, body) => Ok(body),
        }
    }
}

impl ProductSource for FoodDataCentral {
    fn source(&self) -> Source {
        Source::Usda
    }

    fn fetch<'a>(
        &'a self,
        gtin: &'a Gtin,
    ) -> BoxFuture<'a, Result<Option<ProductData>, UpstreamError>> {
        Box::pin(async move {
            // Branded foods mostly store the 12-digit UPC; results are matched on GTIN-14.
            let query = gtin.upc_a().or(gtin.ean13()).unwrap_or(gtin.as_str());
            let search = self
                .get(&format!(
                    "/foods/search?query={query}&dataType=Branded&pageSize=50"
                ))
                .await?;
            let Some(fdc_id) = fdc_match(&search, gtin) else {
                return Ok(None);
            };
            // The details record carries `labelNutrients` (per serving, as printed).
            let details = self.get(&format!("/food/{fdc_id}")).await?;
            Ok(parse_fdc(&details, gtin))
        })
    }
}

fn gtin_from_upc(value: Option<&Value>) -> Option<String> {
    let digits: String = value?
        .as_str()?
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    (!digits.is_empty() && digits.len() <= 14 && digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| format!("{digits:0>14}"))
}

/// The newest Branded record whose `gtinUpc` is this GTIN. FDC can list a GTIN more than once.
pub fn fdc_match(search: &Value, gtin: &Gtin) -> Option<i64> {
    search
        .get("foods")?
        .as_array()?
        .iter()
        .filter(|food| gtin_from_upc(food.get("gtinUpc")).as_deref() == Some(gtin.as_str()))
        .filter_map(|food| {
            let published = food
                .get("publishedDate")
                .and_then(Value::as_str)
                .unwrap_or_default();
            Some((published.to_owned(), food.get("fdcId")?.as_i64()?))
        })
        .max()
        .map(|(_, id)| id)
}

fn fdc_unit(value: Option<&Value>) -> Option<String> {
    let unit = value?.as_str()?.trim().to_ascii_lowercase();
    canonical_unit(match unit.as_str() {
        "grm" => "g",
        "mlt" => "ml",
        "mc" | "mcg" | "iu" => return None,
        other => other,
    })
}

/// Normalises an FDC `/food/{fdcId}` Branded record (or a search hit, which lacks label data).
pub fn parse_fdc(food: &Value, gtin: &Gtin) -> Option<ProductData> {
    let field = |name: &str| food.get(name);
    let fdc_id = field("fdcId")?.as_i64()?;
    let serving_unit = fdc_unit(field("servingSizeUnit"));
    let per_100_unit = serving_unit
        .as_deref()
        .filter(|unit| matches!(*unit, "g" | "ml"))
        .map(str::to_owned);

    // Per 100 g/ml. Details list `{nutrient: {id, unitName}, amount}`; search hits list
    // `{nutrientId, unitName, value}`.
    let mut per_100 = Nutrients::default();
    for entry in field("foodNutrients")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let nested = entry.get("nutrient");
        let id = nested
            .and_then(|nutrient| nutrient.get("id"))
            .or_else(|| entry.get("nutrientId"))
            .and_then(Value::as_i64);
        let unit = nested
            .and_then(|nutrient| nutrient.get("unitName"))
            .or_else(|| entry.get("unitName"))
            .and_then(Value::as_str)
            .map(str::to_ascii_lowercase);
        let Some(amount) = number(entry.get("amount").or_else(|| entry.get("value"))) else {
            continue;
        };
        let grams = || match unit.as_deref() {
            Some("g") => Some(amount),
            Some("mg") => Some(round3(amount / 1000.0)),
            _ => None,
        };
        match id {
            Some(1008) if unit.as_deref() == Some("kcal") => per_100.kcal = Some(amount),
            Some(1003) => per_100.protein_g = grams(),
            Some(1005) => per_100.carbs_g = grams(),
            Some(1004) => per_100.fat_g = grams(),
            Some(1079) => per_100.fiber_g = grams(),
            Some(2000) => per_100.sugar_g = grams(),
            Some(1258) => per_100.saturated_fat_g = grams(),
            Some(1093) => {
                per_100.sodium_mg = match unit.as_deref() {
                    Some("mg") => Some(amount),
                    Some("g") => Some(round3(amount * 1000.0)),
                    _ => None,
                }
            }
            _ => {}
        }
    }

    let label = field("labelNutrients");
    let label_value = |key: &str| number(label?.get(key)?.get("value"));
    let per_serving = Nutrients {
        kcal: label_value("calories"),
        protein_g: label_value("protein"),
        carbs_g: label_value("carbohydrates"),
        fat_g: label_value("fat"),
        fiber_g: label_value("fiber"),
        sugar_g: label_value("sugars"),
        sodium_mg: label_value("sodium"),
        saturated_fat_g: label_value("saturatedFat"),
    };

    let data = ProductData {
        gtin: Some(gtin.as_str().to_owned()),
        name: text(field("description")),
        brand: text(field("brandName")).or_else(|| text(field("brandOwner"))),
        package_size: text(field("packageWeight"))
            .as_deref()
            .and_then(Measure::from_text),
        serving_size: Measure::exact(
            number(field("servingSize")),
            serving_unit.as_deref(),
            text(field("householdServingFullText")).as_deref(),
        ),
        per_100_unit: per_100_unit.filter(|_| !per_100.is_empty()),
        per_100: per_100.reported(),
        per_serving: per_serving.reported(),
        source: Source::Usda,
        source_id: Some(fdc_id.to_string()),
        source_url: Some(format!(
            "https://fdc.nal.usda.gov/food-details/{fdc_id}/nutrients"
        )),
        license: Some(FDC_LICENSE.to_owned()),
        license_url: Some(FDC_LICENSE_URL.to_owned()),
        attribution: Some(FDC_ATTRIBUTION.to_owned()),
    };
    (!data.is_stub()).then_some(data)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn gtin(digits: &str) -> Gtin {
        Gtin::from_digits(digits).unwrap()
    }

    #[test]
    fn open_food_facts_products_keep_missing_values_missing() {
        let body = json!({
            "code": "3017624010701",
            "status": 1,
            "product": {
                "code": "3017624010701",
                "product_name": "Nutella",
                "brands": "Ferrero",
                "quantity": "400 g",
                "product_quantity": "400",
                "product_quantity_unit": "g",
                "serving_size": "15 g",
                "serving_quantity": 15,
                "nutriments": {
                    "energy-kcal_100g": 539,
                    "proteins_100g": 6.3,
                    "carbohydrates_100g": "57.5",
                    "fat_100g": 30.9,
                    "sugars_100g": 56.3,
                    "saturated-fat_100g": 10.6,
                    "sodium_100g": 0.0428,
                    "energy-kcal_serving": 80.9
                }
            }
        });
        let product = parse_off(&body, &gtin("3017624010701")).unwrap();
        assert_eq!(product.gtin.as_deref(), Some("03017624010701"));
        assert_eq!(product.name.as_deref(), Some("Nutella"));
        assert_eq!(product.brand.as_deref(), Some("Ferrero"));
        let package = product.package_size.unwrap();
        assert_eq!(
            (package.amount, package.unit.as_deref()),
            (Some(400.0), Some("g"))
        );
        assert_eq!(product.serving_size.unwrap().amount, Some(15.0));
        let per_100 = product.per_100.unwrap();
        assert_eq!(per_100.kcal, Some(539.0));
        assert_eq!(per_100.carbs_g, Some(57.5));
        assert_eq!(per_100.sodium_mg, Some(42.8), "grams become milligrams");
        assert_eq!(per_100.fiber_g, None, "not reported stays missing");
        assert_eq!(product.per_100_unit.as_deref(), Some("g"));
        let per_serving = product.per_serving.unwrap();
        assert_eq!(per_serving.kcal, Some(80.9));
        assert_eq!(per_serving.protein_g, None);
        assert_eq!(product.source, Source::OpenFoodFacts);
        assert_eq!(
            product.source_url.as_deref(),
            Some("https://world.openfoodfacts.org/product/3017624010701")
        );
        assert_eq!(product.attribution.as_deref(), Some(OFF_ATTRIBUTION));
    }

    #[test]
    fn open_food_facts_misses_and_stubs_are_not_found() {
        let code = gtin("4006381333931");
        assert_eq!(
            parse_off(
                &json!({"status": 0, "status_verbose": "product not found"}),
                &code
            ),
            None
        );
        assert_eq!(
            parse_off(
                &json!({"status": 1, "product": {"code": "4006381333931"}}),
                &code
            ),
            None
        );
        let no_nutrition = parse_off(
            &json!({"status": 1, "product": {
                "product_name": "Water", "no_nutrition_data": "on",
                "nutriments": {"energy-kcal_100g": 0}
            }}),
            &code,
        )
        .unwrap();
        assert_eq!(no_nutrition.per_100, None);
        assert_eq!(no_nutrition.per_100_unit, None);
    }

    #[test]
    fn fdc_matches_the_newest_record_for_the_gtin() {
        let search = json!({"foods": [
            {"fdcId": 1, "gtinUpc": "036000291452", "publishedDate": "2021-01-01"},
            {"fdcId": 2, "gtinUpc": "00036000291452", "publishedDate": "2024-04-01"},
            {"fdcId": 3, "gtinUpc": "036000291469", "publishedDate": "2025-01-01"}
        ]});
        assert_eq!(fdc_match(&search, &gtin("036000291452")), Some(2));
        assert_eq!(fdc_match(&search, &gtin("4006381333931")), None);
        assert_eq!(
            fdc_match(&json!({"foods": []}), &gtin("036000291452")),
            None
        );
    }

    #[test]
    fn fdc_details_give_per_100_and_label_values() {
        let details = json!({
            "fdcId": 2_345_678,
            "description": "CRUNCHY PEANUT BUTTER",
            "brandOwner": "Acme Foods",
            "gtinUpc": "036000291452",
            "servingSize": 32.0,
            "servingSizeUnit": "GRM",
            "householdServingFullText": "2 Tbsp",
            "packageWeight": "16 oz/454 g",
            "foodNutrients": [
                {"nutrient": {"id": 1008, "unitName": "kcal"}, "amount": 594},
                {"nutrient": {"id": 1062, "unitName": "kJ"}, "amount": 2485},
                {"nutrient": {"id": 1003, "unitName": "g"}, "amount": 21.9},
                {"nutrient": {"id": 1093, "unitName": "mg"}, "amount": 438},
                {"nutrient": {"id": 1258, "unitName": "g"}, "amount": 7.81}
            ],
            "labelNutrients": {
                "calories": {"value": 190},
                "protein": {"value": 7},
                "sodium": {"value": 140}
            }
        });
        let product = parse_fdc(&details, &gtin("036000291452")).unwrap();
        assert_eq!(product.name.as_deref(), Some("CRUNCHY PEANUT BUTTER"));
        assert_eq!(product.brand.as_deref(), Some("Acme Foods"));
        let package = product.package_size.unwrap();
        assert_eq!(
            (package.amount, package.unit.as_deref()),
            (Some(16.0), Some("oz"))
        );
        let serving = product.serving_size.unwrap();
        assert_eq!(
            (
                serving.amount,
                serving.unit.as_deref(),
                serving.text.as_deref()
            ),
            (Some(32.0), Some("g"), Some("2 Tbsp"))
        );
        let per_100 = product.per_100.unwrap();
        assert_eq!(per_100.kcal, Some(594.0));
        assert_eq!(per_100.protein_g, Some(21.9));
        assert_eq!(per_100.sodium_mg, Some(438.0));
        assert_eq!(per_100.carbs_g, None);
        assert_eq!(product.per_100_unit.as_deref(), Some("g"));
        let per_serving = product.per_serving.unwrap();
        assert_eq!(per_serving.kcal, Some(190.0));
        assert_eq!(per_serving.fat_g, None);
        assert_eq!(product.source, Source::Usda);
        assert_eq!(product.source_id.as_deref(), Some("2345678"));
        assert_eq!(product.license.as_deref(), Some("CC0-1.0"));
    }

    #[test]
    fn the_limiter_fails_fast_once_the_window_is_full() {
        let limiter = RateLimiter::new(2, Duration::from_secs(60));
        let start = Instant::now();
        assert!(limiter.try_acquire(start));
        assert!(limiter.try_acquire(start + Duration::from_secs(1)));
        assert!(!limiter.try_acquire(start + Duration::from_secs(2)));
        assert!(limiter.try_acquire(start + Duration::from_secs(60)));
        limiter.pause(start + Duration::from_secs(61));
        assert!(!limiter.try_acquire(start + Duration::from_secs(100)));
        assert!(limiter.try_acquire(start + Duration::from_secs(200)));
    }
}
