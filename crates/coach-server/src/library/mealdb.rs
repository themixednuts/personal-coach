//! Runtime loader for TheMealDB (personal use only, default test key `"1"` or
//! `COACH_MEALDB_KEY`, never requires a paid key).
//!
//! Fetches recipes through the shared SSRF-defended [`PageFetcher`] and ingests every meal
//! through [`crate::recipes::store::ingest_draft`] so deduplication, dish grouping, and
//! provenance links apply identically to URL imports and built-in catalog recipes.

use std::{
    collections::{HashMap, HashSet},
    env,
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use coach_core::{
    ingredient_line,
    recipe::{map_course, map_cuisine},
};
use drizzle::core::expr::{alias, and, count, eq, is_null};
use serde::Deserialize;
use serde_json::Value;

use crate::{
    foods::clean_text,
    library::myplate::backoff_delay,
    recipes::{
        fetch::{
            FetchError, IMAGE_MAX_BYTES, PAGE_MAX_BYTES, PageFetcher, check_url, image_format,
        },
        store::{IngredientDraft, RecipeDraft, StepDraft, ingest_drafts_batch},
        store_file,
    },
    storage::{
        CoachDb, DbResult, InsertLibrarySyncPrefix, Schema, SelectDataSource,
        SelectLibrarySyncPrefix, Tx, UpdateDataSource, UpdateRecipe, set_nullable,
    },
};

pub const DEFAULT_KEY: &str = "1";
const DEFAULT_REQUEST_DELAY: Duration = Duration::from_millis(150);
const DEFAULT_BACKOFF_BASE: Duration = Duration::from_secs(1);
const DEFAULT_BACKOFF_MAX: Duration = Duration::from_secs(16);
const DEFAULT_MAX_RETRIES: u32 = 3;
const DEFAULT_MAX_CONSECUTIVE_FAILURES: usize = 5;
const DEFAULT_FETCH_TIMEOUT: Duration = Duration::from_secs(20);
const IMAGE_CONCURRENCY: usize = 2;
/// Maximum recipes ingested per write transaction so concurrent API reads are never starved
/// behind a whole-letter import on a fresh database.
const INGEST_BATCH_SIZE: usize = 5;

#[derive(Clone, Debug)]
pub struct MealdbSyncConfig {
    pub key: String,
    /// Polite delay between consecutive letter queries.
    pub request_delay: Duration,
    /// Initial exponential backoff delay after a transient failure.
    pub backoff_base: Duration,
    /// Upper bound for exponential backoff delay.
    pub backoff_max: Duration,
    /// Maximum retries per letter on transient failures (total attempts = 1 + max_retries).
    pub max_retries: u32,
    /// Stop the current run after this many consecutive letters exhaust retries (protects
    /// against hanging across all 36 letters during a full outage).
    pub max_consecutive_failures: usize,
    /// Per-attempt timeout for each letter query and image download.
    pub fetch_timeout: Duration,
}

impl Default for MealdbSyncConfig {
    fn default() -> Self {
        Self {
            key: DEFAULT_KEY.to_owned(),
            request_delay: DEFAULT_REQUEST_DELAY,
            backoff_base: DEFAULT_BACKOFF_BASE,
            backoff_max: DEFAULT_BACKOFF_MAX,
            max_retries: DEFAULT_MAX_RETRIES,
            max_consecutive_failures: DEFAULT_MAX_CONSECUTIVE_FAILURES,
            fetch_timeout: DEFAULT_FETCH_TIMEOUT,
        }
    }
}

impl MealdbSyncConfig {
    pub fn from_env() -> Self {
        Self {
            key: api_key(),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MealdbSyncOutcome {
    /// All 36 letters (`a..z`, `0..9`) succeeded cleanly with zero gaps.
    Succeeded(i64),
    /// Some letters succeeded while one or more letters still failed after retries and were
    /// skipped. Completed letters stay checkpointed so the next refresh retries only the gaps.
    SucceededWithGaps { count: i64, warning: String },
    /// Owner disabled `themealdb` mid-run; completed letters stay checkpointed for later resume.
    Paused(i64),
}

pub fn api_key() -> String {
    env::var("COACH_MEALDB_KEY")
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| DEFAULT_KEY.to_owned())
}

#[derive(Debug, Deserialize)]
struct SearchResponse {
    meals: Option<Vec<MealRecord>>,
}

#[derive(Debug, Deserialize)]
pub struct MealRecord {
    #[serde(rename = "idMeal")]
    pub id_meal: String,
    #[serde(rename = "strMeal")]
    pub str_meal: String,
    #[serde(rename = "strCategory", default)]
    pub str_category: Option<String>,
    #[serde(rename = "strCountry", default)]
    pub str_country: Option<String>,
    #[serde(rename = "strArea", default)]
    pub str_area: Option<String>,
    #[serde(rename = "strInstructions", default)]
    pub str_instructions: Option<String>,
    #[serde(rename = "strMealThumb", default)]
    pub str_meal_thumb: Option<String>,
    #[serde(rename = "strTags", default)]
    pub str_tags: Option<String>,
    #[serde(rename = "strYoutube", default)]
    pub str_youtube: Option<String>,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

fn non_blank(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|s| !s.is_empty())
}

fn field_text(extra: &HashMap<String, Value>, key: &str) -> String {
    extra
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_owned()
}

fn is_standalone_step_marker(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    let rest = if let Some(after) = lower.strip_prefix("step") {
        let after = after.trim_start();
        if after.is_empty() {
            return false;
        }
        after
    } else {
        lower.as_str()
    };
    let rest = rest.trim_end_matches(['.', ')', ':', '-']).trim();
    !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit())
}

fn strip_leading_step_marker(line: &str) -> &str {
    let trimmed = line.trim();
    let lower = trimmed.to_ascii_lowercase();
    if let Some(after_step) = lower.strip_prefix("step") {
        let after_ws = after_step.trim_start();
        let digits = after_ws.chars().take_while(|c| c.is_ascii_digit()).count();
        if digits > 0 {
            let prefix_len = trimmed.len() - after_ws.len() + digits;
            let rest = &trimmed[prefix_len..];
            let stripped = rest.trim_start_matches(['.', ')', ':', '-', ' ']);
            if !stripped.is_empty() {
                return stripped;
            }
        }
    }
    let digits = trimmed.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && digits <= 3 {
        let rest = &trimmed[digits..];
        if let Some(after_punct) = rest
            .strip_prefix('.')
            .or_else(|| rest.strip_prefix(')'))
            .or_else(|| rest.strip_prefix(':'))
        {
            let stripped = after_punct.trim_start();
            if !stripped.is_empty() {
                return stripped;
            }
        }
    }
    trimmed
}

pub fn split_mealdb_instructions(raw: &str) -> Vec<StepDraft> {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut steps = Vec::new();
    for line in normalized.split('\n') {
        let trimmed = line.trim();
        if trimmed.is_empty() || is_standalone_step_marker(trimmed) {
            continue;
        }
        let cleaned = strip_leading_step_marker(trimmed);
        if cleaned.is_empty() {
            continue;
        }
        let text = if cleaned.chars().count() > 4000 {
            cleaned.chars().take(4000).collect::<String>()
        } else {
            cleaned.to_owned()
        };
        steps.push(StepDraft {
            text,
            section: None,
            minutes: None,
            cue: None,
        });
        if steps.len() >= 200 {
            break;
        }
    }
    steps
}

fn clean_http_url(raw: Option<&str>) -> Option<String> {
    let text = non_blank(raw)?;
    if text.starts_with("https://") || text.starts_with("http://") {
        Some(text.to_owned())
    } else {
        None
    }
}

fn meal_thumb_medium(raw: Option<&str>) -> Option<String> {
    let url = clean_http_url(raw)?;
    if url.ends_with("/medium") || url.ends_with("/preview") {
        Some(url)
    } else {
        Some(format!("{}/medium", url.trim_end_matches('/')))
    }
}

/// Converts a TheMealDB meal payload into a normalized [`RecipeDraft`].
/// Never invents `servings` or `total_minutes`; maps `strCountry` (falling back to `strArea`)
/// through [`map_cuisine`] (`Dominica -> caribbean`, `Dominican Republic -> dominican`).
pub fn parse_meal_to_draft(meal: &MealRecord) -> Option<RecipeDraft> {
    let id = meal.id_meal.trim();
    if id.is_empty() || id.len() > 80 {
        return None;
    }
    let name = clean_text(&meal.str_meal, 200).ok().flatten()?;
    let category = meal
        .str_category
        .as_deref()
        .and_then(|c| clean_text(c, 80).ok().flatten());
    let course = category.as_deref().and_then(map_course).map(str::to_owned);
    let area = non_blank(meal.str_country.as_deref())
        .or_else(|| non_blank(meal.str_area.as_deref()))
        .and_then(|a| clean_text(a, 80).ok().flatten());
    let cuisine = area.as_deref().and_then(map_cuisine).map(str::to_owned);

    let mut seen_tags = HashSet::new();
    let mut tags = Vec::new();
    if let Some(raw_tags) = non_blank(meal.str_tags.as_deref()) {
        for raw_tag in raw_tags.split(',') {
            if let Ok(Some(tag)) = clean_text(raw_tag, 40) {
                let lower = tag.to_ascii_lowercase();
                if seen_tags.insert(lower) {
                    tags.push(tag);
                    if tags.len() >= 30 {
                        break;
                    }
                }
            }
        }
    }

    let mut ingredients = Vec::new();
    for idx in 1..=20 {
        let item = field_text(&meal.extra, &format!("strIngredient{idx}"));
        if item.is_empty() {
            continue;
        }
        let measure = field_text(&meal.extra, &format!("strMeasure{idx}"));
        let ingredient = ingredient_line::parse_parts(&measure, &item);
        if ingredient.line.is_empty() || ingredient.line.len() > 500 {
            continue;
        }
        ingredients.push(IngredientDraft {
            section: None,
            ingredient,
            guide_key: None,
        });
    }

    let steps = meal
        .str_instructions
        .as_deref()
        .map(split_mealdb_instructions)
        .unwrap_or_default();

    if ingredients.is_empty() && steps.is_empty() {
        return None;
    }

    let raw_url = format!("https://www.themealdb.com/meal/{id}");
    let canonical_url = coach_core::recipe_identity::canonicalize_url(&raw_url);

    Some(RecipeDraft {
        preferred_id: None,
        source_id: "themealdb".to_owned(),
        source_key: id.to_owned(),
        canonical_url,
        raw_url: Some(raw_url),
        source_name: Some("TheMealDB".to_owned()),
        name,
        label: None,
        description: None,
        image_path: None,
        image_source_url: meal_thumb_medium(meal.str_meal_thumb.as_deref()),
        servings: None,
        yield_text: None,
        serving_size: None,
        total_minutes: None,
        prep_minutes: None,
        cook_minutes: None,
        category,
        course,
        area,
        cuisine,
        tags,
        video_url: clean_http_url(meal.str_youtube.as_deref()),
        declared_nutrition: None,
        ingredients,
        steps,
        private: false,
        sample: false,
        created_at_override: None,
    })
}

fn search_chars() -> Vec<char> {
    ('a'..='z').chain('0'..='9').collect()
}

fn is_transient_fetch_error(err: &FetchError) -> bool {
    match err {
        FetchError::Status(code) => matches!(code, 408 | 429 | 500 | 502 | 503 | 504),
        FetchError::Unreachable(_) => true,
        FetchError::Blocked | FetchError::TooLarge => false,
    }
}

async fn fetch_letter_with_backoff(
    fetcher: &Arc<dyn PageFetcher>,
    url: &str,
    config: &MealdbSyncConfig,
) -> Result<SearchResponse, String> {
    let checked = check_url(url).map_err(|_| "blocked URL".to_owned())?;
    let mut last_error = String::new();
    for attempt in 0..=config.max_retries {
        match tokio::time::timeout(
            config.fetch_timeout,
            fetcher.get(checked.clone(), PAGE_MAX_BYTES),
        )
        .await
        {
            Ok(Ok(page)) => match serde_json::from_slice::<SearchResponse>(&page.body) {
                Ok(parsed) => return Ok(parsed),
                Err(err) => {
                    last_error = format!("invalid JSON: {err}");
                }
            },
            Ok(Err(err)) if !is_transient_fetch_error(&err) => {
                return Err(err.to_string());
            }
            Ok(Err(err)) => {
                last_error = err.to_string();
            }
            Err(_) => {
                last_error = format!("timed out after {:.1}s", config.fetch_timeout.as_secs_f32());
            }
        }
        if attempt < config.max_retries {
            let delay = backoff_delay(config.backoff_base, config.backoff_max, attempt);
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
        }
    }
    Err(last_error)
}

async fn is_source_enabled(db: &CoachDb, source_id: &'static str) -> Result<bool, String> {
    db.read(move |tx, s| {
        let row: Option<SelectDataSource> = tx
            .select(())
            .from(s.data_source)
            .r#where(eq(s.data_source.id, source_id))
            .get()?;
        Ok(row.is_some_and(|r| r.enabled))
    })
    .await
    .map_err(|e| e.to_string())
}

fn count_mealdb_sources_tx(tx: &Tx<'_>, s: Schema) -> DbResult<i64> {
    let (total,) = tx
        .select(alias(count(s.recipe_source.id), "cnt"))
        .from(s.recipe_source)
        .r#where(eq(s.recipe_source.source_id, "themealdb"))
        .get::<(i64,), _, _>()?;
    Ok(total)
}

async fn count_mealdb_sources(db: &CoachDb) -> Result<i64, String> {
    db.read(count_mealdb_sources_tx)
        .await
        .map_err(|e| e.to_string())
}

fn format_failed_letters_summary(
    failed: &[(char, String)],
    completed: usize,
    total: usize,
    all_attempted_failed: bool,
    stopped_early: bool,
) -> String {
    let first_sample = failed
        .first()
        .map(|(ch, reason)| format!("'{ch}': {reason}"))
        .unwrap_or_else(|| "request failed".to_owned());
    let letters_preview = if failed.len() <= 8 {
        failed
            .iter()
            .map(|(ch, _)| format!("'{ch}'"))
            .collect::<Vec<_>>()
            .join(", ")
    } else {
        let head = failed
            .iter()
            .take(6)
            .map(|(ch, _)| format!("'{ch}'"))
            .collect::<Vec<_>>()
            .join(", ");
        format!("{head}, ... ({} total)", failed.len())
    };
    let remaining = total.saturating_sub(completed);
    if stopped_early {
        if all_attempted_failed {
            format!(
                "TheMealDB sync failed after {} consecutive letter failure(s) (e.g. {first_sample}). Refresh again to retry.",
                failed.len()
            )
        } else {
            format!(
                "TheMealDB synced {completed}/{total} letters before stopping after consecutive failures (e.g. {first_sample}); {remaining} letter(s) remaining. Refresh again to retry missing letters."
            )
        }
    } else if all_attempted_failed {
        if failed.len() == 1 {
            format!(
                "TheMealDB sync failed on {} ({}). Refresh again to retry missing letters.",
                letters_preview, failed[0].1
            )
        } else {
            format!(
                "TheMealDB sync failed on {} letter(s): {letters_preview} (e.g. {first_sample}). Refresh again to retry missing letters.",
                failed.len()
            )
        }
    } else if failed.len() == 1 {
        format!(
            "TheMealDB synced {completed}/{total} letters; skipped {} ({}). Refresh again to retry missing letters.",
            letters_preview, failed[0].1
        )
    } else {
        format!(
            "TheMealDB synced {completed}/{total} letters; skipped {letters_preview} (e.g. {first_sample}). Refresh again to retry missing letters."
        )
    }
}

/// Syncs TheMealDB across `a..=z` and `0..=9` with per-letter exponential-backoff retries and
/// persisted letter checkpoints in `library_sync_prefix`:
/// - Transient errors (timeouts, 408/429/5xx, network errors) retry with exponential backoff.
/// - A letter that still fails after retries is recorded and skipped so the rest of the catalog
///   still ingests and caches images, finishing as [`MealdbSyncOutcome::SucceededWithGaps`].
/// - The next refresh retries only the missing letters. Once all 36 letters have succeeded, a
///   subsequent refresh starts a new full cycle to pick up upstream additions/edits.
pub async fn sync_themealdb(
    db: CoachDb,
    images_dir: PathBuf,
    fetcher: Arc<dyn PageFetcher>,
    config: MealdbSyncConfig,
) -> Result<MealdbSyncOutcome, String> {
    let chars = search_chars();
    let total_letters = chars.len() as i64;
    let started_enabled = is_source_enabled(&db, "themealdb").await?;

    let existing_prefixes: HashSet<String> = db
        .read(|tx, s| {
            let rows: Vec<SelectLibrarySyncPrefix> = tx
                .select(())
                .from(s.library_sync_prefix)
                .r#where(eq(s.library_sync_prefix.source_id, "themealdb"))
                .all()?;
            Ok(rows.into_iter().map(|r| r.prefix).collect())
        })
        .await
        .map_err(|e| e.to_string())?;

    let mut done_letters: HashSet<char> = chars
        .iter()
        .copied()
        .filter(|ch| existing_prefixes.contains(&ch.to_string()))
        .collect();

    // If every letter already completed in an earlier full cycle, start a fresh cycle so a
    // manual refresh picks up upstream additions and edits.
    if done_letters.len() == chars.len() {
        done_letters.clear();
        db.write(|tx, s| {
            tx.delete(s.library_sync_prefix)
                .r#where(eq(s.library_sync_prefix.source_id, "themealdb"))
                .execute()?;
            Ok(())
        })
        .await
        .map_err(|e| e.to_string())?;
    }

    let initial_done = done_letters.len() as i64;
    db.write(move |tx, s| {
        tx.update(s.data_source)
            .set(
                UpdateDataSource::default()
                    .with_phase(set_nullable(Some("recipes")))
                    .with_done(initial_done)
                    .with_total(set_nullable(Some(total_letters))),
            )
            .r#where(eq(s.data_source.id, "themealdb"))
            .execute()?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?;

    let pending_letters: Vec<char> = chars
        .iter()
        .copied()
        .filter(|ch| !done_letters.contains(ch))
        .collect();

    let mut seen_ids = HashSet::new();
    let mut succeeded_this_run: usize = 0;
    let mut consecutive_failures: usize = 0;
    let mut stopped_early = false;
    let mut failed_letters: Vec<(char, String)> = Vec::new();
    let mut did_network = false;

    for ch in pending_letters {
        if started_enabled && !is_source_enabled(&db, "themealdb").await? {
            return Ok(MealdbSyncOutcome::Paused(count_mealdb_sources(&db).await?));
        }
        if did_network && !config.request_delay.is_zero() {
            tokio::time::sleep(config.request_delay).await;
        }
        did_network = true;

        let url = format!(
            "https://www.themealdb.com/api/json/v1/{}/search.php?f={ch}",
            config.key
        );
        match fetch_letter_with_backoff(&fetcher, &url, &config).await {
            Ok(parsed) => {
                consecutive_failures = 0;
                let mut drafts = Vec::new();
                for meal in parsed.meals.unwrap_or_default() {
                    let id = meal.id_meal.trim().to_owned();
                    if !seen_ids.insert(id) {
                        continue;
                    }
                    if let Some(draft) = parse_meal_to_draft(&meal) {
                        drafts.push(draft);
                    }
                }

                let discovered = drafts.len() as i64;
                let next_done = (done_letters.len() + 1) as i64;

                if drafts.is_empty() {
                    let prefix_key = ch.to_string();
                    db.write(move |tx, s| {
                        let prefix_row =
                            InsertLibrarySyncPrefix::new("themealdb", &prefix_key, discovered);
                        tx.insert(s.library_sync_prefix)
                            .values([prefix_row])
                            .on_conflict_do_nothing()
                            .execute()?;
                        let count = count_mealdb_sources_tx(tx, s)?;
                        tx.update(s.data_source)
                            .set(
                                UpdateDataSource::default()
                                    .with_done(next_done)
                                    .with_item_count(count),
                            )
                            .r#where(eq(s.data_source.id, "themealdb"))
                            .execute()?;
                        Ok(())
                    })
                    .await
                    .map_err(|e| e.to_string())?;
                } else {
                    let total_batches = drafts.len().div_ceil(INGEST_BATCH_SIZE);
                    let mut iter = drafts.into_iter();
                    for batch_index in 0..total_batches {
                        if batch_index > 0
                            && started_enabled
                            && !is_source_enabled(&db, "themealdb").await?
                        {
                            return Ok(MealdbSyncOutcome::Paused(count_mealdb_sources(&db).await?));
                        }
                        let batch: Vec<RecipeDraft> =
                            iter.by_ref().take(INGEST_BATCH_SIZE).collect();
                        let is_final_batch = batch_index + 1 == total_batches;
                        let prefix_key = ch.to_string();
                        db.write(move |tx, s| {
                            ingest_drafts_batch(tx, s, batch)?;
                            let count = count_mealdb_sources_tx(tx, s)?;
                            if is_final_batch {
                                let prefix_row = InsertLibrarySyncPrefix::new(
                                    "themealdb",
                                    &prefix_key,
                                    discovered,
                                );
                                tx.insert(s.library_sync_prefix)
                                    .values([prefix_row])
                                    .on_conflict_do_nothing()
                                    .execute()?;
                                tx.update(s.data_source)
                                    .set(
                                        UpdateDataSource::default()
                                            .with_done(next_done)
                                            .with_item_count(count),
                                    )
                                    .r#where(eq(s.data_source.id, "themealdb"))
                                    .execute()?;
                            } else {
                                tx.update(s.data_source)
                                    .set(UpdateDataSource::default().with_item_count(count))
                                    .r#where(eq(s.data_source.id, "themealdb"))
                                    .execute()?;
                            }
                            Ok(())
                        })
                        .await
                        .map_err(|e| e.to_string())?;
                        if !is_final_batch {
                            tokio::task::yield_now().await;
                        }
                    }
                }

                done_letters.insert(ch);
                succeeded_this_run += 1;
            }
            Err(reason) => {
                failed_letters.push((ch, reason));
                consecutive_failures += 1;
                if config.max_consecutive_failures > 0
                    && consecutive_failures >= config.max_consecutive_failures
                {
                    stopped_early = true;
                    break;
                }
            }
        }
    }

    if succeeded_this_run == 0 && !failed_letters.is_empty() {
        return Err(format_failed_letters_summary(
            &failed_letters,
            done_letters.len(),
            chars.len(),
            true,
            stopped_early,
        ));
    }

    // Images phase: download missing photos with bounded concurrency (2 at a time), unless we
    // stopped early on consecutive network failures (images will catch up on the next refresh).
    if !stopped_early {
        let missing_images: Vec<(String, String)> = db
            .read(|tx, s| {
                let sources: Vec<(String,)> = tx
                    .select((s.recipe_source.recipe_id,))
                    .from(s.recipe_source)
                    .r#where(eq(s.recipe_source.source_id, "themealdb"))
                    .all()?;
                let recipe_ids: HashSet<String> = sources.into_iter().map(|(id,)| id).collect();
                let recipes: Vec<(String, Option<String>, Option<String>)> = tx
                    .select((s.recipe.id, s.recipe.image_path, s.recipe.image_source_url))
                    .from(s.recipe)
                    .r#where(is_null(s.recipe.deleted_at))
                    .all()?;
                let mut work = Vec::new();
                for (id, image_path, image_source_url) in recipes {
                    if !recipe_ids.contains(&id) {
                        continue;
                    }
                    if image_path.is_none()
                        && let Some(url) = image_source_url
                    {
                        work.push((id, url));
                    }
                }
                Ok(work)
            })
            .await
            .map_err(|e| e.to_string())?;

        let total_images = missing_images.len() as i64;
        if total_images > 0 {
            db.write(move |tx, s| {
                tx.update(s.data_source)
                    .set(
                        UpdateDataSource::default()
                            .with_phase(set_nullable(Some("images")))
                            .with_done(0)
                            .with_total(set_nullable(Some(total_images))),
                    )
                    .r#where(eq(s.data_source.id, "themealdb"))
                    .execute()?;
                Ok(())
            })
            .await
            .map_err(|e| e.to_string())?;

            let mut done_images: i64 = 0;
            let fetch_timeout = config.fetch_timeout;
            for chunk in missing_images.chunks(IMAGE_CONCURRENCY) {
                if started_enabled && !is_source_enabled(&db, "themealdb").await? {
                    return Ok(MealdbSyncOutcome::Paused(count_mealdb_sources(&db).await?));
                }
                let mut join_set = tokio::task::JoinSet::new();
                for (recipe_id, url) in chunk {
                    let recipe_id = recipe_id.clone();
                    let url = url.clone();
                    let fetcher = fetcher.clone();
                    let images_dir = images_dir.clone();
                    join_set.spawn(async move {
                        let Ok(checked) = check_url(&url) else {
                            return (recipe_id, None);
                        };
                        let Ok(Ok(page)) = tokio::time::timeout(
                            fetch_timeout,
                            fetcher.get(checked, IMAGE_MAX_BYTES),
                        )
                        .await
                        else {
                            return (recipe_id, None);
                        };
                        let Some((ext, _)) = image_format(&page.body) else {
                            return (recipe_id, None);
                        };
                        let file_name = format!("{recipe_id}.{ext}");
                        if store_file(&images_dir.join(&file_name), &page.body)
                            .await
                            .is_ok()
                        {
                            (recipe_id, Some(file_name))
                        } else {
                            (recipe_id, None)
                        }
                    });
                }
                let mut saved = Vec::new();
                while let Some(res) = join_set.join_next().await {
                    if let Ok((recipe_id, maybe_name)) = res {
                        done_images += 1;
                        if let Some(name) = maybe_name {
                            saved.push((recipe_id, name));
                        }
                    }
                }
                let current_done = done_images;
                db.write(move |tx, s| {
                    for (recipe_id, file_name) in saved {
                        tx.update(s.recipe)
                            .set(
                                UpdateRecipe::default()
                                    .with_image_path(set_nullable(Some(&file_name))),
                            )
                            .r#where(and(
                                eq(s.recipe.id, &recipe_id),
                                is_null(s.recipe.image_path),
                            ))
                            .execute()?;
                        crate::sync::touch(
                            tx,
                            s,
                            coach_core::sync::EntityType::Recipe,
                            &recipe_id,
                        )?;
                    }
                    tx.update(s.data_source)
                        .set(UpdateDataSource::default().with_done(current_done))
                        .r#where(eq(s.data_source.id, "themealdb"))
                        .execute()?;
                    Ok(())
                })
                .await
                .map_err(|e| e.to_string())?;
            }
        }
    }

    let completed_letters = done_letters.len() as i64;
    db.write(move |tx, s| {
        tx.update(s.data_source)
            .set(
                UpdateDataSource::default()
                    .with_done(completed_letters)
                    .with_total(set_nullable(Some(total_letters))),
            )
            .r#where(eq(s.data_source.id, "themealdb"))
            .execute()?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?;

    let final_count = count_mealdb_sources(&db).await?;
    if failed_letters.is_empty() && done_letters.len() == chars.len() {
        Ok(MealdbSyncOutcome::Succeeded(final_count))
    } else {
        Ok(MealdbSyncOutcome::SucceededWithGaps {
            count: final_count,
            warning: format_failed_letters_summary(
                &failed_letters,
                done_letters.len(),
                chars.len(),
                false,
                stopped_early,
            ),
        })
    }
}
