//! USDA FoodData Central loader for Foundation Foods (`fdcFoundation`) and SR Legacy
//! (`fdcSrLegacy`), both CC0 1.0. Downloaded at runtime when the owner enables a source and
//! refreshes it; nothing is committed.
//!
//! 1. Download the release zip to `<downloads>/{sourceId}.zip` (written as `.part`, renamed
//!    when complete). `COACH_FDC_FOUNDATION_URL` / `COACH_FDC_SR_LEGACY_URL` override the URL,
//!    or name a local zip (offline installs; a local file is read in place, never deleted).
//! 2. SHA-256 the zip. The hash already loaded (`data_source.release`) means nothing changed.
//! 3. Stream the single JSON entry one food at a time (the SR Legacy JSON is 205 MB) and write
//!    foods, their 13 nutrients, portions and match keys in transactions of 500, recording
//!    `done` after each. Disabling the source pauses between batches.
//! 4. Foods missing from the new release are deleted, unless the owner linked or rejected
//!    them: those stay, marked `retired`. Then every automatic ingredient link is recomputed.
//!
//! Resume: a downloaded zip is kept until its load succeeds. A refresh after an interruption
//! reuses it and skips the foods already written (`done`), so neither the download nor the
//! finished batches are repeated.

use std::{
    collections::HashSet,
    fmt,
    fs::File,
    io::{BufReader, Read},
    path::{Path, PathBuf},
    sync::Arc,
};

use coach_core::fdc::{
    Dataset, DescriptionKeys, NUTRIENT_IDS, PortionMeasure, description_keys, portion_measure,
};
use drizzle::core::expr::{and, eq, in_array};
use serde::{
    Deserialize, Deserializer,
    de::{DeserializeSeed, Error as _, IgnoredAny, MapAccess, SeqAccess, Visitor},
};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;

use crate::{
    ingredients,
    recipes::fetch::{FetchError, PageFetcher},
    storage::{
        CoachDb, DbResult, InsertFdcFood, InsertFdcFoodKey, InsertFdcNutrient, InsertFdcPortion,
        Schema, SelectDataSource, SelectFdcFood, SelectIngredientFdcMap,
        SelectIngredientFdcRejection, Tx, UpdateDataSource, UpdateFdcFood, UpdateFdcPortion,
        set_nullable,
    },
};

pub const FOUNDATION_URL: &str =
    "https://fdc.nal.usda.gov/fdc-datasets/FoodData_Central_foundation_food_json_2026-10-29.zip";
pub const SR_LEGACY_URL: &str =
    "https://fdc.nal.usda.gov/fdc-datasets/FoodData_Central_sr_legacy_food_json_2018-04.zip";
pub const FOUNDATION_ENV: &str = "COACH_FDC_FOUNDATION_URL";
pub const SR_LEGACY_ENV: &str = "COACH_FDC_SR_LEGACY_URL";

/// The SR Legacy zip is 12.3 MB; leave room for future Foundation releases.
const MAX_ZIP_BYTES: u64 = 64 * 1024 * 1024;
const BATCH_SIZE: usize = 500;

#[derive(Clone, Debug)]
pub struct FdcConfig {
    pub foundation: String,
    pub sr_legacy: String,
    pub downloads: PathBuf,
    pub batch_size: usize,
}

impl FdcConfig {
    pub fn new(downloads: PathBuf) -> Self {
        Self {
            foundation: FOUNDATION_URL.to_owned(),
            sr_legacy: SR_LEGACY_URL.to_owned(),
            downloads,
            batch_size: BATCH_SIZE,
        }
    }

    pub fn from_env(downloads: PathBuf) -> Self {
        let read = |name: &str, default: &str| {
            std::env::var(name)
                .ok()
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| default.to_owned())
        };
        Self {
            foundation: read(FOUNDATION_ENV, FOUNDATION_URL),
            sr_legacy: read(SR_LEGACY_ENV, SR_LEGACY_URL),
            ..Self::new(downloads)
        }
    }

    fn location(&self, dataset: Dataset) -> &str {
        match dataset {
            Dataset::Foundation => &self.foundation,
            Dataset::SrLegacy => &self.sr_legacy,
        }
    }
}

pub enum FdcSyncOutcome {
    Succeeded(i64),
    Paused(i64),
}

// ---- The FDC JSON, only the fields the coach reads ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FoodJson {
    fdc_id: i64,
    description: String,
    #[serde(default)]
    food_category: Option<CategoryJson>,
    #[serde(default)]
    food_nutrients: Vec<NutrientJson>,
    #[serde(default)]
    food_portions: Vec<PortionJson>,
}

#[derive(Deserialize)]
struct CategoryJson {
    #[serde(default)]
    description: Option<String>,
}

#[derive(Deserialize)]
struct NutrientJson {
    #[serde(default)]
    nutrient: Option<NutrientRef>,
    #[serde(default)]
    amount: Option<f64>,
}

#[derive(Deserialize)]
struct NutrientRef {
    id: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PortionJson {
    id: i64,
    #[serde(default)]
    amount: Option<f64>,
    #[serde(default)]
    gram_weight: Option<f64>,
    #[serde(default)]
    sequence_number: Option<i64>,
    #[serde(default)]
    measure_unit: Option<MeasureUnitJson>,
    #[serde(default)]
    modifier: Option<String>,
}

#[derive(Deserialize)]
struct MeasureUnitJson {
    #[serde(default)]
    name: Option<String>,
}

struct PortionRow {
    id: i64,
    sequence: i64,
    amount: f64,
    measure_unit: String,
    modifier: Option<String>,
    gram_weight: f64,
    measure: PortionMeasure,
}

struct FoodRow {
    fdc_id: i64,
    description: String,
    category: Option<String>,
    keys: DescriptionKeys,
    nutrients: Vec<(u16, f64)>,
    portions: Vec<PortionRow>,
}

fn clip(text: &str, max: usize) -> Option<String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty() && text.chars().count() <= max).then_some(text)
}

/// Keeps what the schema accepts. A food whose description has no key is skipped.
fn to_row(food: FoodJson) -> Option<FoodRow> {
    let description = clip(&food.description, 400)?;
    let keys = description_keys(&description)?;
    let mut nutrients: Vec<(u16, f64)> = Vec::new();
    for entry in food.food_nutrients {
        let (Some(nutrient), Some(amount)) = (entry.nutrient, entry.amount) else {
            continue;
        };
        let Ok(id) = u16::try_from(nutrient.id) else {
            continue;
        };
        if NUTRIENT_IDS.contains(&id)
            && amount.is_finite()
            && amount >= 0.0
            && !nutrients.iter().any(|(seen, _)| *seen == id)
        {
            nutrients.push((id, amount));
        }
    }
    let mut seen_portions = HashSet::new();
    let portions = food
        .food_portions
        .into_iter()
        .filter_map(|p| {
            let amount = p.amount.filter(|a| a.is_finite() && *a > 0.0)?;
            let gram_weight = p.gram_weight.filter(|g| g.is_finite() && *g > 0.0)?;
            let measure_unit = p
                .measure_unit
                .and_then(|unit| unit.name)
                .and_then(|name| clip(&name, 120))
                .unwrap_or_else(|| "undetermined".to_owned());
            let modifier = p.modifier.as_deref().and_then(|m| clip(m, 400));
            seen_portions.insert(p.id).then(|| PortionRow {
                id: p.id,
                sequence: p.sequence_number.unwrap_or(0),
                amount,
                measure: portion_measure(&measure_unit, modifier.as_deref()),
                measure_unit,
                modifier,
                gram_weight,
            })
        })
        .collect();
    Some(FoodRow {
        fdc_id: food.fdc_id,
        category: food
            .food_category
            .and_then(|c| c.description)
            .and_then(|c| clip(&c, 200)),
        description,
        keys,
        nutrients,
        portions,
    })
}

// ---- Streaming parse ----

type Sink<'a> = &'a mut dyn FnMut(FoodJson) -> Result<(), String>;

/// The top-level object (`{"FoundationFoods": [...]}` / `{"SRLegacyFoods": [...]}`).
struct Root<'a>(Sink<'a>);

impl<'de> DeserializeSeed<'de> for Root<'_> {
    type Value = bool;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<bool, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for Root<'_> {
    type Value = bool;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a FoodData Central JSON download")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<bool, A::Error> {
        let mut found = false;
        while let Some(key) = map.next_key::<String>()? {
            if !found && key.ends_with("Foods") {
                map.next_value_seed(FoodList(&mut *self.0))?;
                found = true;
            } else {
                map.next_value::<IgnoredAny>()?;
            }
        }
        Ok(found)
    }
}

struct FoodList<'a>(Sink<'a>);

impl<'de> DeserializeSeed<'de> for FoodList<'_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for FoodList<'_> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a list of foods")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        while let Some(food) = seq.next_element::<FoodJson>()? {
            (self.0)(food).map_err(A::Error::custom)?;
        }
        Ok(())
    }
}

const STOPPED: &str = "stopped";

/// Reads the zip's JSON entry and sends foods in batches. Runs on a blocking thread.
fn parse_zip(
    path: &Path,
    batch_size: usize,
    sender: mpsc::Sender<Vec<FoodRow>>,
) -> Result<(), String> {
    let file = File::open(path).map_err(|e| format!("can't open the download ({e})"))?;
    let mut archive =
        zip::ZipArchive::new(BufReader::new(file)).map_err(|e| format!("not a zip file ({e})"))?;
    let name = archive
        .file_names()
        .filter_map(Result::ok)
        .find(|name| name.ends_with(".json"))
        .map(|name| name.into_owned())
        .ok_or("the zip has no JSON file")?;
    let entry = archive
        .by_name(&name)
        .map_err(|e| format!("can't read {name} ({e})"))?;
    let reader = BufReader::with_capacity(1 << 16, entry);
    let mut batch: Vec<FoodRow> = Vec::with_capacity(batch_size);
    let found = {
        let mut sink = |food: FoodJson| -> Result<(), String> {
            if let Some(row) = to_row(food) {
                batch.push(row);
                if batch.len() >= batch_size {
                    sender
                        .blocking_send(std::mem::take(&mut batch))
                        .map_err(|_| STOPPED.to_owned())?;
                }
            }
            Ok(())
        };
        let mut de = serde_json::Deserializer::from_reader(reader);
        let found = Root(&mut sink)
            .deserialize(&mut de)
            .map_err(|e| e.to_string())?;
        de.end().map_err(|e| e.to_string())?;
        found
    };
    if !found {
        return Err("the JSON has no food list".to_owned());
    }
    if !batch.is_empty() {
        sender
            .blocking_send(batch)
            .map_err(|_| STOPPED.to_owned())?;
    }
    Ok(())
}

fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 16];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

// ---- Writes ----

fn write_batch(tx: &Tx<'_>, s: Schema, source_id: &str, rows: &[FoodRow]) -> DbResult<()> {
    for food in rows {
        let foods = s.fdc_food;
        tx.insert(foods)
            .values([InsertFdcFood::new(
                source_id,
                &food.description,
                &food.keys.name_key,
                &food.keys.head_key,
                food.keys.qualifiers.clone(),
            )
            .with_fdc_id(food.fdc_id)
            .with_category(crate::storage::nullable(food.category.as_deref()))])
            .on_conflict(foods.fdc_id)
            .do_update(
                UpdateFdcFood::default()
                    .with_source_id(source_id)
                    .with_description(&food.description)
                    .with_category(set_nullable(food.category.as_deref()))
                    .with_name_key(&food.keys.name_key)
                    .with_head_key(&food.keys.head_key)
                    .with_qualifiers(food.keys.qualifiers.clone())
                    .with_retired(false),
            )
            .execute()?;
        tx.delete(s.fdc_food_key)
            .r#where(eq(s.fdc_food_key.fdc_id, food.fdc_id))
            .execute()?;
        for key in &food.keys.match_keys {
            if key.chars().count() <= 400 {
                tx.insert(s.fdc_food_key)
                    .values([InsertFdcFoodKey::new(key, food.fdc_id)])
                    .execute()?;
            }
        }
        tx.delete(s.fdc_nutrient)
            .r#where(eq(s.fdc_nutrient.fdc_id, food.fdc_id))
            .execute()?;
        for (nutrient, amount) in &food.nutrients {
            tx.insert(s.fdc_nutrient)
                .values([InsertFdcNutrient::new(food.fdc_id, *nutrient, *amount)])
                .execute()?;
        }
        tx.delete(s.fdc_portion)
            .r#where(eq(s.fdc_portion.fdc_id, food.fdc_id))
            .execute()?;
        for p in &food.portions {
            let portions = s.fdc_portion;
            tx.insert(portions)
                .values([InsertFdcPortion::new(
                    food.fdc_id,
                    p.amount,
                    &p.measure_unit,
                    p.gram_weight,
                    p.measure.kind.as_str(),
                )
                .with_id(p.id)
                .with_sequence(p.sequence)
                .with_modifier(crate::storage::nullable(p.modifier.as_deref()))
                .with_unit(crate::storage::nullable(p.measure.unit.as_deref()))
                .with_descriptor(crate::storage::nullable(p.measure.descriptor.as_deref()))])
                .on_conflict(portions.id)
                .do_update(
                    UpdateFdcPortion::default()
                        .with_fdc_id(food.fdc_id)
                        .with_sequence(p.sequence)
                        .with_amount(p.amount)
                        .with_measure_unit(&p.measure_unit)
                        .with_modifier(set_nullable(p.modifier.as_deref()))
                        .with_gram_weight(p.gram_weight)
                        .with_unit(set_nullable(p.measure.unit.as_deref()))
                        .with_descriptor(set_nullable(p.measure.descriptor.as_deref()))
                        .with_kind(p.measure.kind.as_str()),
                )
                .execute()?;
        }
    }
    Ok(())
}

/// Foods of this source that the release no longer has: deleted, unless the owner linked or
/// rejected them (then kept as `retired`, so their decision and nutrients survive).
fn retire_missing(tx: &Tx<'_>, s: Schema, source_id: &str, seen: &HashSet<i64>) -> DbResult<()> {
    let foods: Vec<SelectFdcFood> = tx
        .select(())
        .from(s.fdc_food)
        .r#where(eq(s.fdc_food.source_id, source_id))
        .all()?;
    let missing: Vec<i64> = foods
        .iter()
        .map(|food| food.fdc_id)
        .filter(|id| !seen.contains(id))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    let mut kept: HashSet<i64> = HashSet::new();
    for chunk in missing.chunks(ingredients::IN_CHUNK) {
        let owner: Vec<SelectIngredientFdcMap> = tx
            .select(())
            .from(s.ingredient_fdc_map)
            .r#where(and(
                in_array(s.ingredient_fdc_map.fdc_id, chunk.iter().copied()),
                eq(s.ingredient_fdc_map.origin, "owner"),
            ))
            .all()?;
        kept.extend(owner.into_iter().map(|row| row.fdc_id));
        let rejected: Vec<SelectIngredientFdcRejection> = tx
            .select(())
            .from(s.ingredient_fdc_rejection)
            .r#where(in_array(
                s.ingredient_fdc_rejection.fdc_id,
                chunk.iter().copied(),
            ))
            .all()?;
        kept.extend(rejected.into_iter().map(|row| row.fdc_id));
    }
    for id in missing {
        if kept.contains(&id) {
            tx.update(s.fdc_food)
                .set(UpdateFdcFood::default().with_retired(true))
                .r#where(eq(s.fdc_food.fdc_id, id))
                .execute()?;
        } else {
            tx.delete(s.ingredient_fdc_map)
                .r#where(eq(s.ingredient_fdc_map.fdc_id, id))
                .execute()?;
            tx.delete(s.fdc_food)
                .r#where(eq(s.fdc_food.fdc_id, id))
                .execute()?;
        }
    }
    Ok(())
}

fn live_count(tx: &Tx<'_>, s: Schema, source_id: &str) -> DbResult<i64> {
    let foods: Vec<SelectFdcFood> = tx
        .select(())
        .from(s.fdc_food)
        .r#where(and(
            eq(s.fdc_food.source_id, source_id),
            eq(s.fdc_food.retired, false),
        ))
        .all()?;
    Ok(i64::try_from(foods.len()).unwrap_or(i64::MAX))
}

/// About how many foods a list has, as of December 2026, to show how far along it is.
fn about(source_id: &str) -> Option<i64> {
    match Dataset::parse(source_id)? {
        Dataset::Foundation => Some(424),
        Dataset::SrLegacy => Some(7_793),
    }
}

async fn progress(
    db: &CoachDb,
    source_id: &'static str,
    phase: Option<&'static str>,
    done: usize,
) -> Result<(), String> {
    let done = i64::try_from(done).unwrap_or(i64::MAX);
    // Only a file that was read to its end says how many it has.
    let total = (phase == Some("foods")).then(|| about(source_id)).flatten();
    db.write(move |tx, s| {
        tx.update(s.data_source)
            .set(
                UpdateDataSource::default()
                    .with_phase(set_nullable(phase))
                    .with_done(done)
                    .with_total(set_nullable(total)),
            )
            .r#where(eq(s.data_source.id, source_id))
            .execute()?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())
}

fn is_url(location: &str) -> bool {
    location.starts_with("https://") || location.starts_with("http://")
}

fn fetch_error(error: FetchError) -> String {
    match error {
        FetchError::Status(code) => format!("fdc.nal.usda.gov answered HTTP {code}."),
        FetchError::TooLarge => "The FoodData Central download is larger than expected.".to_owned(),
        FetchError::Blocked | FetchError::Unreachable(_) => {
            "Couldn't reach fdc.nal.usda.gov.".to_owned()
        }
    }
}

async fn download(fetcher: &Arc<dyn PageFetcher>, url: &str, target: &Path) -> Result<(), String> {
    let page = fetcher
        .get(url.to_owned(), MAX_ZIP_BYTES)
        .await
        .map_err(fetch_error)?;
    if let Some(parent) = target.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("Couldn't save the download ({e})."))?;
    }
    let part = target.with_extension("zip.part");
    tokio::fs::write(&part, &page.body)
        .await
        .map_err(|e| format!("Couldn't save the download ({e})."))?;
    tokio::fs::rename(&part, target)
        .await
        .map_err(|e| format!("Couldn't save the download ({e})."))
}

async fn is_enabled(db: &CoachDb, source_id: &'static str) -> Result<bool, String> {
    db.read(move |tx, s| {
        let row: Option<SelectDataSource> = tx
            .select(())
            .from(s.data_source)
            .r#where(eq(s.data_source.id, source_id))
            .get()?;
        Ok(row.is_some_and(|row| row.enabled))
    })
    .await
    .map_err(|e| e.to_string())
}

pub async fn sync_fdc(
    db: CoachDb,
    fetcher: Arc<dyn PageFetcher>,
    config: FdcConfig,
    dataset: Dataset,
) -> Result<FdcSyncOutcome, String> {
    let source_id = dataset.source_id();
    let start: SelectDataSource = db
        .read(move |tx, s| {
            tx.select(())
                .from(s.data_source)
                .r#where(eq(s.data_source.id, source_id))
                .get()
        })
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Unknown FoodData Central source.")?;

    let location = config.location(dataset).to_owned();
    let (zip_path, owned, reused) = if is_url(&location) {
        let path = config.downloads.join(format!("{source_id}.zip"));
        if tokio::fs::try_exists(&path).await.unwrap_or(false) {
            (path, true, true)
        } else {
            progress(&db, source_id, Some("download"), 0).await?;
            download(&fetcher, &location, &path).await?;
            (path, true, false)
        }
    } else {
        (PathBuf::from(&location), false, false)
    };
    let discard = |path: &Path| {
        if owned {
            let _ = std::fs::remove_file(path);
        }
    };

    let hash_path = zip_path.clone();
    let hash = tokio::task::spawn_blocking(move || sha256_file(&hash_path))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("Couldn't read the FoodData Central file ({e})."))?;
    if start.release.as_deref() == Some(hash.as_str()) {
        discard(&zip_path);
        progress(&db, source_id, None, 0).await?;
        let count = db
            .read(move |tx, s| live_count(tx, s, source_id))
            .await
            .map_err(|e| e.to_string())?;
        return Ok(FdcSyncOutcome::Succeeded(count));
    }

    let skip = if reused && start.phase.as_deref() == Some("foods") {
        usize::try_from(start.done).unwrap_or(0)
    } else {
        0
    };
    progress(&db, source_id, Some("foods"), skip).await?;

    let (sender, mut receiver) = mpsc::channel::<Vec<FoodRow>>(2);
    let parse_path = zip_path.clone();
    let batch_size = config.batch_size.max(1);
    let parser = tokio::task::spawn_blocking(move || parse_zip(&parse_path, batch_size, sender));

    let mut done = 0usize;
    let mut seen: HashSet<i64> = HashSet::new();
    let mut paused = false;
    while let Some(batch) = receiver.recv().await {
        let first = done;
        done += batch.len();
        seen.extend(batch.iter().map(|food| food.fdc_id));
        let rows: Vec<FoodRow> = batch
            .into_iter()
            .enumerate()
            .filter(|(index, _)| first + index >= skip)
            .map(|(_, row)| row)
            .collect();
        let written = i64::try_from(done).unwrap_or(i64::MAX);
        db.write(move |tx, s| {
            write_batch(tx, s, source_id, &rows)?;
            tx.update(s.data_source)
                .set(UpdateDataSource::default().with_done(written))
                .r#where(eq(s.data_source.id, source_id))
                .execute()?;
            Ok(())
        })
        .await
        .map_err(|e| e.to_string())?;
        if !is_enabled(&db, source_id).await? {
            paused = true;
            break;
        }
    }
    drop(receiver);
    let parsed = parser.await.map_err(|e| e.to_string())?;
    if paused {
        return Ok(FdcSyncOutcome::Paused(
            i64::try_from(done).unwrap_or(i64::MAX),
        ));
    }
    if let Err(message) = parsed {
        // A damaged download is fetched again next time.
        discard(&zip_path);
        progress(&db, source_id, None, 0).await?;
        return Err(format!(
            "Couldn't read the FoodData Central file: {message}."
        ));
    }

    let count = db
        .write(move |tx, s| {
            retire_missing(tx, s, source_id, &seen)?;
            tx.update(s.data_source)
                .set(
                    UpdateDataSource::default()
                        .with_release(set_nullable(Some(hash.as_str())))
                        .with_phase(set_nullable(Some("match")))
                        .with_done(0),
                )
                .r#where(eq(s.data_source.id, source_id))
                .execute()?;
            ingredients::relink_all(tx, s)?;
            live_count(tx, s, source_id)
        })
        .await
        .map_err(|e| e.to_string())?;
    discard(&zip_path);
    Ok(FdcSyncOutcome::Succeeded(count))
}

#[cfg(test)]
pub(crate) mod fixtures {
    //! Real CC0 excerpts (`tests/fixtures/library/fdc/`), zipped in memory: Foundation
    //! "Onions, yellow, raw" (790646) and "Garlic, raw" (1104647); SR Legacy "Garlic, raw"
    //! (169230), "Rice, white, long-grain, regular, raw, unenriched" (169756), "Onions, raw"
    //! (170000), "Oil, canola" (172336) and "Salt, table" (173468).

    use std::{io::Write, sync::Arc};

    use coach_core::fdc::Dataset;
    use futures_util::future::BoxFuture;

    use super::{FdcConfig, FdcSyncOutcome, sync_fdc};
    use crate::{
        recipes::fetch::{FetchError, Page, PageFetcher},
        storage::{CoachDb, InsertDataSource, UpdateDataSource},
    };

    pub const FOUNDATION_JSON: &str =
        include_str!("../../tests/fixtures/library/fdc/foundation.json");
    pub const SR_LEGACY_JSON: &str =
        include_str!("../../tests/fixtures/library/fdc/sr_legacy.json");

    pub struct NoNetwork;

    impl PageFetcher for NoNetwork {
        fn get(&self, url: String, _max: u64) -> BoxFuture<'static, Result<Page, FetchError>> {
            panic!("tests never touch the network ({url})")
        }
    }

    /// Loads both excerpts into `db` through the real loader, from local zip files.
    pub async fn load(db: &CoachDb) {
        let dir = std::env::temp_dir().join(format!("coach-fdc-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let foundation = dir.join("foundation.zip");
        let sr = dir.join("sr.zip");
        std::fs::write(&foundation, zip("foundation.json", FOUNDATION_JSON)).unwrap();
        std::fs::write(&sr, zip("sr_legacy.json", SR_LEGACY_JSON)).unwrap();
        db.write(|tx, s| {
            for (id, name) in [
                ("fdcFoundation", "USDA FoodData Central Foundation"),
                ("fdcSrLegacy", "USDA FoodData Central SR Legacy"),
            ] {
                tx.insert(s.data_source)
                    .values([InsertDataSource::new(
                        id, "foods", name, "USDA", "CC0 1.0", true,
                    )])
                    .on_conflict(s.data_source.id)
                    .do_update(UpdateDataSource::default().with_enabled(true))
                    .execute()?;
            }
            Ok(())
        })
        .await
        .unwrap();
        let config = FdcConfig {
            foundation: foundation.to_string_lossy().into_owned(),
            sr_legacy: sr.to_string_lossy().into_owned(),
            ..FdcConfig::new(dir.join("downloads"))
        };
        for dataset in [Dataset::Foundation, Dataset::SrLegacy] {
            let outcome = sync_fdc(db.clone(), Arc::new(NoNetwork), config.clone(), dataset)
                .await
                .unwrap();
            assert!(matches!(outcome, FdcSyncOutcome::Succeeded(_)));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    pub fn zip(name: &str, json: &str) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut out);
            writer
                .start_file(
                    name,
                    zip::write::SimpleFileOptions::default()
                        .compression_method(zip::CompressionMethod::Deflated),
                )
                .unwrap();
            writer.write_all(json.as_bytes()).unwrap();
            writer.finish().unwrap();
        }
        out.into_inner()
    }
}
