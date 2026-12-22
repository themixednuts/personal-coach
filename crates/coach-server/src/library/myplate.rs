//! Loader for **public-domain USDA MyPlate Kitchen originals** from archived `myplate.gov`
//! HTML pages ONLY. Never calls `myplate.food` and never uses any licensed third-party edition.
//!
//! ## Original-source feasibility & resumable Wayback design
//! - Live `www.myplate.gov` was retired in Jan 2026 (redirects to `realfood.gov`).
//! - Archived original `www.myplate.gov/recipes/...` captures on `web.archive.org` ARE reachable
//!   via `https://web.archive.org/web/{timestamp}id_/{original}`, with ~1,181 unique 200 HTML URLs
//!   indexed across scoped CDX prefixes (`myplate-cnpp/` ≈ 244, `supplemental-nutrition-assistance-program-snap/` ≈ 937).
//! - Because Wayback CDX throttles consecutive queries and page fetches take ~3.5s each, `myplate`
//!   stays **disabled by default** and never autoloads: enabling it and triggering refresh is an
//!   explicit owner action (`PATCH /v1/library/sources/myplate` + `POST /v1/library/refresh`).
//! - Wayback sync enumerates CNPP + SNAP prefixes via CDX **once**, persisting discovered URLs and
//!   per-prefix completion in `library_sync_prefix` + `library_sync_item`, then fetches pages at a
//!   polite pace with exponential backoff on HTTP 429/503/5xx/timeouts and resumes from the cursor
//!   across restarts or failures without redoing CDX. `COACH_MYPLATE_ARCHIVE_DIR` remains supported
//!   as a local-archive alternative.
//! - Original `myplate.gov` Drupal HTML quirks verified on real 2021–2024 captures:
//!   - 2024 captures include JSON-LD (`@type: "Recipe"`) omitting `recipeIngredient` /
//!     `recipeInstructions` and encoding minutes as `PT{n}S`; 2021 captures have **no JSON-LD**.
//!   - Title, description, yield, optional prep/cook time, ingredients (`field--name-field-ingredients`),
//!     instructions (`field--name-field-instructions`), image (`field--name-field-recipe-image`),
//!     and 14-row USDA per-serving nutrition (`mp-recipe-full__nutrition-form`) live consistently in
//!     Drupal HTML across 2021–2024 captures.

use std::{
    collections::{HashMap, HashSet},
    env,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use coach_core::{
    food::Nutrients,
    ingredient_line,
    recipe::{DeclaredNutrition, DeclaredNutritionBasis, map_course, map_cuisine},
    recipe_identity::canonicalize_url,
};
use drizzle::core::{
    asc,
    expr::{alias, and, count, eq, is_null},
};
use serde_json::Value;

use crate::{
    foods::clean_text,
    library::mealdb::split_mealdb_instructions,
    recipes::{
        fetch::{
            FetchError, IMAGE_MAX_BYTES, PAGE_MAX_BYTES, Page, PageFetcher, check_url,
            image_format, join_url,
        },
        store::{IngredientDraft, RecipeDraft, StepDraft, ingest_draft},
        store_file,
    },
    storage::{
        CoachDb, DbResult, InsertLibrarySyncItem, InsertLibrarySyncPrefix, Schema,
        SelectDataSource, SelectLibrarySyncItem, SelectLibrarySyncPrefix, SelectRecipe, Tx,
        UpdateDataSource, UpdateLibrarySyncItem, UpdateRecipe, now, set_nullable,
    },
};

pub const ARCHIVE_DIR_ENV: &str = "COACH_MYPLATE_ARCHIVE_DIR";
pub const WAYBACK_LIMIT_ENV: &str = "COACH_MYPLATE_WAYBACK_LIMIT";

const DEFAULT_CDX_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_FETCH_TIMEOUT: Duration = Duration::from_secs(25);
const DEFAULT_WAYBACK_DELAY: Duration = Duration::from_millis(2500);
const DEFAULT_BACKOFF_BASE: Duration = Duration::from_secs(2);
const DEFAULT_BACKOFF_MAX: Duration = Duration::from_secs(60);
const DEFAULT_MAX_RETRIES: u32 = 4;
const DEFAULT_MAX_CONSECUTIVE_TRANSIENT_FAILURES: usize = 3;
const IMAGE_CONCURRENCY: usize = 2;
const WAYBACK_CDX_INSERT_BATCH_SIZE: usize = 100;

pub const WAYBACK_PREFIXES: &[&str] = &[
    "www.myplate.gov/recipes/myplate-cnpp/",
    "www.myplate.gov/recipes/supplemental-nutrition-assistance-program-snap/",
];

#[derive(Clone, Debug)]
pub struct WaybackSyncConfig {
    /// Optional cap on total queued captures (`None` = full CNPP + SNAP catalog).
    pub max_items: Option<usize>,
    /// Polite delay between consecutive Wayback requests.
    pub request_delay: Duration,
    /// Initial exponential backoff delay after a transient error (429/503/5xx/timeout).
    pub backoff_base: Duration,
    /// Upper bound for exponential backoff delay.
    pub backoff_max: Duration,
    /// Maximum retry attempts per CDX prefix or page fetch on transient errors.
    pub max_retries: u32,
    /// Stop the current run after this many consecutive captures exhaust transient retries.
    pub max_consecutive_transient_failures: usize,
    /// Per-request timeout for Wayback CDX queries.
    pub cdx_timeout: Duration,
    /// Per-request timeout for Wayback archived page and image fetches.
    pub fetch_timeout: Duration,
}

impl Default for WaybackSyncConfig {
    fn default() -> Self {
        Self {
            max_items: None,
            request_delay: DEFAULT_WAYBACK_DELAY,
            backoff_base: DEFAULT_BACKOFF_BASE,
            backoff_max: DEFAULT_BACKOFF_MAX,
            max_retries: DEFAULT_MAX_RETRIES,
            max_consecutive_transient_failures: DEFAULT_MAX_CONSECUTIVE_TRANSIENT_FAILURES,
            cdx_timeout: DEFAULT_CDX_TIMEOUT,
            fetch_timeout: DEFAULT_FETCH_TIMEOUT,
        }
    }
}

impl WaybackSyncConfig {
    pub fn from_env() -> Self {
        Self {
            max_items: wayback_limit_from_env(),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaybackSyncOutcome {
    /// All discovered captures processed (`ingested` or `skipped`).
    Succeeded(i64),
    /// Owner disabled `myplate` mid-run; cursor preserved for later resume.
    Paused(i64),
}

pub fn archive_dir_from_env() -> Option<PathBuf> {
    env::var_os(ARCHIVE_DIR_ENV)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

pub fn wayback_limit_from_env() -> Option<usize> {
    env::var(WAYBACK_LIMIT_ENV)
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|n| *n > 0)
}

/// Computes exponential backoff `base * 2^attempt`, capped at `max`.
pub fn backoff_delay(base: Duration, max: Duration, attempt: u32) -> Duration {
    if base.is_zero() || max.is_zero() {
        return Duration::ZERO;
    }
    let factor = 1u32.checked_shl(attempt).unwrap_or(u32::MAX);
    base.saturating_mul(factor).min(max)
}

#[derive(Default)]
struct JsonLdMeta {
    id_url: Option<String>,
    name: Option<String>,
    description: Option<String>,
    yield_text: Option<String>,
    image_url: Option<String>,
    category: Option<String>,
    cuisine: Option<String>,
}

/// Parses an archived original `myplate.gov` HTML document into a [`RecipeDraft`].
/// `fallback_slug` is used only if the HTML does not carry a `myplate.gov` canonical URL / `@id`.
pub fn parse_original_myplate_html(html: &str, fallback_slug: &str) -> Option<RecipeDraft> {
    let meta = extract_json_ld_meta(html);

    // Reject anything pointing at myplate.food or non-myplate.gov origins.
    if let Some(ref url) = meta.id_url
        && !is_myplate_gov_url(url)
    {
        return None;
    }
    let canonical_link = extract_canonical_link(html);
    if let Some(ref url) = canonical_link
        && !is_myplate_gov_url(url)
    {
        return None;
    }

    let raw_url = meta
        .id_url
        .clone()
        .or(canonical_link)
        .unwrap_or_else(|| format!("https://www.myplate.gov/recipes/{fallback_slug}"));
    let canonical = canonicalize_url(&raw_url)?;
    let slug = extract_slug(&canonical, fallback_slug)?;

    let name = meta
        .name
        .or_else(|| {
            find_element_inner_by_class(html, "mp-recipe-full__title")
                .map(|s| strip_tags_and_collapse(&s))
        })
        .or_else(|| find_first_tag_inner(html, "h1").map(|s| strip_tags_and_collapse(&s)))
        .and_then(|s| clean_text(&s, 200).ok().flatten())?;

    let description = meta
        .description
        .or_else(|| {
            find_element_inner_by_class(html, "mp-recipe-full__description")
                .map(|s| strip_tags_and_collapse(&s))
        })
        .and_then(|s| clean_text(&s, 1000).ok().flatten());

    let yield_html = find_element_inner_by_class(html, "mp-recipe-full__detail--yield")
        .and_then(|inner| find_element_inner_by_class(&inner, "mp-recipe-full__detail--data"))
        .map(|s| strip_tags_and_collapse(&s))
        .filter(|s| !s.is_empty());

    let yield_text = yield_html
        .or(meta.yield_text)
        .and_then(|s| clean_text(&s, 80).ok().flatten());
    let servings = yield_text.as_deref().and_then(parse_servings_number);

    // Intentionally read prep/cook times from the Drupal detail blocks rather than JSON-LD,
    // because original myplate.gov JSON-LD erroneously wrote minutes as PT{n}S.
    let prep_minutes = find_element_inner_by_class(html, "mp-recipe-full__detail--prep-time")
        .and_then(|inner| find_element_inner_by_class(&inner, "mp-recipe-full__detail--data"))
        .map(|s| strip_tags_and_collapse(&s))
        .and_then(|s| parse_human_minutes(&s));

    let cook_minutes = find_element_inner_by_class(html, "mp-recipe-full__detail--cook-time")
        .and_then(|inner| find_element_inner_by_class(&inner, "mp-recipe-full__detail--data"))
        .map(|s| strip_tags_and_collapse(&s))
        .and_then(|s| parse_human_minutes(&s));

    let total_minutes = match (prep_minutes, cook_minutes) {
        (Some(p), Some(c)) => Some(p.saturating_add(c)),
        (Some(p), None) => Some(p),
        (None, Some(c)) => Some(c),
        (None, None) => None,
    };

    let ingredients = extract_ingredients(html);
    let steps = extract_steps(html);
    if ingredients.is_empty() && steps.is_empty() {
        return None;
    }

    let serving_size = find_element_inner_by_class(html, "field--name-field-recipe-serving-size")
        .map(|inner| strip_tags_and_collapse(&inner))
        .map(|text| {
            text.strip_prefix("Serving Size:")
                .or_else(|| text.strip_prefix("Serving Size"))
                .unwrap_or(&text)
                .trim()
                .to_owned()
        })
        .and_then(|s| clean_text(&s, 80).ok().flatten());

    let declared_nutrition = extract_nutrition_table(html, serving_size.clone());

    let image_source_url = meta
        .image_url
        .or_else(|| extract_recipe_image_url(html, &raw_url))
        .filter(|u| !is_forbidden_myplate_food_url(u));

    let category = meta
        .category
        .and_then(|c| clean_text(&c, 80).ok().flatten());
    let course = category.as_deref().and_then(map_course).map(str::to_owned);
    let area = meta.cuisine.and_then(|c| clean_text(&c, 80).ok().flatten());
    let cuisine = area.as_deref().and_then(map_cuisine).map(str::to_owned);

    Some(RecipeDraft {
        preferred_id: None,
        source_id: "myplate".to_owned(),
        source_key: slug,
        canonical_url: Some(canonical),
        raw_url: Some(raw_url),
        source_name: Some("USDA MyPlate Kitchen".to_owned()),
        name,
        label: None,
        description,
        image_path: None,
        image_source_url,
        servings,
        yield_text,
        serving_size,
        total_minutes,
        prep_minutes,
        cook_minutes,
        category,
        course,
        area,
        cuisine,
        tags: Vec::new(),
        video_url: None,
        declared_nutrition,
        ingredients,
        steps,
        private: false,
        sample: false,
        created_at_override: None,
    })
}

fn is_myplate_gov_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("https://www.myplate.gov/")
        || lower.starts_with("http://www.myplate.gov/")
        || lower.starts_with("https://myplate.gov/")
        || lower.starts_with("http://myplate.gov/")
        || lower.starts_with("https://www.myplate.gov:443/")
        || lower.starts_with("http://www.myplate.gov:80/")
        || lower.starts_with("https://myplate.gov:443/")
        || lower.starts_with("http://myplate.gov:80/")
}

fn is_forbidden_myplate_food_url(url: &str) -> bool {
    url.to_ascii_lowercase().contains("myplate.food")
}

fn extract_recipe_image_url(html: &str, page_url: &str) -> Option<String> {
    let container = find_element_inner_by_class(html, "field--name-field-recipe-image")
        .or_else(|| find_element_inner_by_class(html, "mp-recipe-full__image"))?;
    let lower = container.to_ascii_lowercase();
    let img_pos = lower.find("<img")?;
    let tag_end = lower[img_pos..].find('>')? + img_pos;
    let img_tag = &container[img_pos..=tag_end];
    let src = extract_attr(img_tag, "src")?;
    let decoded = decode_entities(&src);
    join_url(page_url, &decoded)
}

fn extract_slug(canonical_url: &str, fallback_slug: &str) -> Option<String> {
    let from_url = canonical_url
        .split('?')
        .next()
        .unwrap_or(canonical_url)
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("")
        .trim();
    let candidate = if !from_url.is_empty() && from_url != "recipes" {
        from_url
    } else {
        fallback_slug.trim()
    };
    let clean: String = candidate
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect::<String>()
        .to_ascii_lowercase();
    if clean.is_empty() || clean.len() > 160 {
        None
    } else {
        Some(clean)
    }
}

fn extract_json_ld_meta(html: &str) -> JsonLdMeta {
    let mut meta = JsonLdMeta::default();
    let lower = html.to_ascii_lowercase();
    let mut cursor = 0;
    while let Some(rel_start) = lower[cursor..].find("<script") {
        let start = cursor + rel_start;
        let Some(tag_end_rel) = lower[start..].find('>') else {
            break;
        };
        let open_tag = &lower[start..start + tag_end_rel];
        let body_start = start + tag_end_rel + 1;
        let Some(close_rel) = lower[body_start..].find("</script") else {
            break;
        };
        let body_end = body_start + close_rel;
        cursor = body_end + 9;
        if !open_tag.contains("application/ld+json") {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(html[body_start..body_end].trim()) else {
            continue;
        };
        if let Some(recipe) = find_recipe_json_object(&value) {
            meta.id_url = recipe
                .get("@id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            meta.name = recipe
                .get("name")
                .and_then(Value::as_str)
                .map(decode_entities)
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
            meta.description = recipe
                .get("description")
                .and_then(Value::as_str)
                .map(decode_entities)
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
            meta.yield_text = match recipe.get("recipeYield") {
                Some(Value::String(s)) => Some(s.trim().to_owned()),
                Some(Value::Number(n)) => Some(n.to_string()),
                Some(Value::Array(arr)) => arr
                    .first()
                    .and_then(Value::as_str)
                    .map(|s| s.trim().to_owned()),
                _ => None,
            }
            .filter(|s| !s.is_empty());
            meta.image_url = match recipe.get("image") {
                Some(Value::String(s)) => Some(s.trim().to_owned()),
                Some(Value::Object(obj)) => obj
                    .get("url")
                    .and_then(Value::as_str)
                    .map(|s| s.trim().to_owned()),
                Some(Value::Array(arr)) => arr.first().and_then(|item| match item {
                    Value::String(s) => Some(s.trim().to_owned()),
                    Value::Object(obj) => obj
                        .get("url")
                        .and_then(Value::as_str)
                        .map(|s| s.trim().to_owned()),
                    _ => None,
                }),
                _ => None,
            }
            .filter(|u| u.starts_with("https://") || u.starts_with("http://"));
            meta.category = first_string_value(recipe.get("recipeCategory"));
            meta.cuisine = first_string_value(recipe.get("recipeCuisine"));
            break;
        }
    }
    meta
}

fn first_string_value(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(s)) => Some(s.trim().to_owned()).filter(|s| !s.is_empty()),
        Some(Value::Array(arr)) => arr
            .first()
            .and_then(Value::as_str)
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty()),
        _ => None,
    }
}

fn find_recipe_json_object(value: &Value) -> Option<&serde_json::Map<String, Value>> {
    match value {
        Value::Object(map) => {
            if let Some(ty) = map.get("@type") {
                let is_recipe = match ty {
                    Value::String(s) => s.eq_ignore_ascii_case("Recipe"),
                    Value::Array(arr) => arr
                        .iter()
                        .any(|v| v.as_str().is_some_and(|s| s.eq_ignore_ascii_case("Recipe"))),
                    _ => false,
                };
                if is_recipe {
                    return Some(map);
                }
            }
            if let Some(graph) = map.get("@graph") {
                return find_recipe_json_object(graph);
            }
            None
        }
        Value::Array(arr) => arr.iter().find_map(find_recipe_json_object),
        _ => None,
    }
}

fn extract_canonical_link(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut cursor = 0;
    while let Some(rel) = lower[cursor..].find("<link") {
        let start = cursor + rel;
        let end = lower[start..].find('>')? + start;
        let tag = &html[start..=end];
        let tag_lower = &lower[start..=end];
        cursor = end + 1;
        if (tag_lower.contains("rel=\"canonical\"") || tag_lower.contains("rel='canonical'"))
            && let Some(href) = extract_attr(tag, "href")
        {
            return Some(href);
        }
    }
    None
}

fn extract_attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let needle = format!("{name}=");
    let pos = lower.find(&needle)? + needle.len();
    let rest = tag[pos..].trim_start();
    let quote = rest.chars().next()?;
    if quote == '"' || quote == '\'' {
        let end = rest[1..].find(quote)?;
        Some(rest[1..1 + end].trim().to_owned())
    } else {
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '>')
            .unwrap_or(rest.len());
        Some(rest[..end].trim().to_owned())
    }
}

/// Finds the inner HTML of the first element whose `class` attribute contains `class_name`,
/// respecting nested elements of the same tag name.
fn find_element_inner_by_class(html: &str, class_name: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let class_lower = class_name.to_ascii_lowercase();
    let mut cursor = 0;
    while let Some(rel) = lower[cursor..].find(&class_lower) {
        let hit = cursor + rel;
        let open_start = lower[..hit].rfind('<')?;
        let open_end = lower[open_start..].find('>')? + open_start;
        if hit > open_end {
            cursor = hit + class_lower.len();
            continue;
        }
        let open_tag = &lower[open_start..=open_end];
        let tag_name = open_tag[1..]
            .split(|c: char| c.is_whitespace() || c == '>' || c == '/')
            .next()
            .unwrap_or("");
        if tag_name.is_empty() || tag_name.starts_with('/') || tag_name.starts_with('!') {
            cursor = open_end + 1;
            continue;
        }
        if !has_class_token(open_tag, &class_lower) {
            cursor = hit + class_lower.len();
            continue;
        }
        return extract_balanced_inner(html, &lower, tag_name, open_end + 1);
    }
    None
}

fn has_class_token(open_tag_lower: &str, class_lower: &str) -> bool {
    let Some(class_val) = extract_attr(open_tag_lower, "class") else {
        return false;
    };
    class_val.split_whitespace().any(|tok| tok == class_lower)
}

fn find_first_tag_inner(html: &str, tag_name: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let needle = format!("<{tag_name}");
    let mut cursor = 0;
    while let Some(rel) = lower[cursor..].find(&needle) {
        let start = cursor + rel;
        let after = lower.as_bytes().get(start + needle.len()).copied();
        if !matches!(after, Some(b'>' | b' ' | b'\t' | b'\n' | b'\r' | b'/')) {
            cursor = start + needle.len();
            continue;
        }
        let open_end = lower[start..].find('>')? + start;
        return extract_balanced_inner(html, &lower, tag_name, open_end + 1);
    }
    None
}

fn extract_balanced_inner(
    html: &str,
    lower: &str,
    tag_name: &str,
    content_start: usize,
) -> Option<String> {
    let open_pat = format!("<{tag_name}");
    let close_pat = format!("</{tag_name}");
    let mut depth: usize = 1;
    let mut pos = content_start;

    while pos < lower.len() {
        let next_open = lower[pos..].find(&open_pat).map(|i| pos + i);
        let next_close = lower[pos..].find(&close_pat).map(|i| pos + i);
        match (next_open, next_close) {
            (Some(o), Some(c)) if o < c => {
                let after = lower.as_bytes().get(o + open_pat.len()).copied();
                if matches!(after, Some(b'>' | b' ' | b'\t' | b'\n' | b'\r')) {
                    depth += 1;
                }
                pos = o + open_pat.len();
            }
            (_, Some(c)) => {
                let after = lower.as_bytes().get(c + close_pat.len()).copied();
                if matches!(after, Some(b'>' | b' ' | b'\t' | b'\n' | b'\r')) {
                    depth -= 1;
                    if depth == 0 {
                        return Some(html[content_start..c].to_owned());
                    }
                }
                pos = c + close_pat.len();
            }
            _ => break,
        }
    }
    None
}

fn extract_all_tag_inners(html: &str, tag_name: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let needle = format!("<{tag_name}");
    let mut out = Vec::new();
    let mut cursor = 0;
    while let Some(rel) = lower[cursor..].find(&needle) {
        let start = cursor + rel;
        let after = lower.as_bytes().get(start + needle.len()).copied();
        if !matches!(after, Some(b'>' | b' ' | b'\t' | b'\n' | b'\r')) {
            cursor = start + needle.len();
            continue;
        }
        let Some(open_end_rel) = lower[start..].find('>') else {
            break;
        };
        let content_start = start + open_end_rel + 1;
        if let Some(inner) = extract_balanced_inner(html, &lower, tag_name, content_start) {
            cursor = content_start + inner.len();
            out.push(inner);
        } else {
            break;
        }
    }
    out
}

fn extract_ingredients(html: &str) -> Vec<IngredientDraft> {
    let Some(section_html) = find_element_inner_by_class(html, "field--name-field-ingredients")
    else {
        return Vec::new();
    };
    let lower = section_html.to_ascii_lowercase();
    let mut current_section: Option<String> = None;
    let mut out = Vec::new();
    let mut cursor = 0;

    while cursor < lower.len() {
        let next_b = find_next_open_tag(&lower, cursor, "b");
        let next_strong = find_next_open_tag(&lower, cursor, "strong");
        let next_li = find_next_open_tag(&lower, cursor, "li");

        let next_heading = match (next_b, next_strong) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };

        match (next_heading, next_li) {
            (Some(h), Some(l)) if h < l => {
                let tag = if Some(h) == next_b { "b" } else { "strong" };
                if let Some(end_rel) = lower[h..].find('>') {
                    let cs = h + end_rel + 1;
                    if let Some(inner) = extract_balanced_inner(&section_html, &lower, tag, cs) {
                        let text = strip_tags_and_collapse(&inner)
                            .trim_end_matches(':')
                            .trim()
                            .to_owned();
                        if !text.is_empty() && !text.eq_ignore_ascii_case("ingredients") {
                            current_section = clean_text(&text, 120).ok().flatten();
                        }
                        cursor = cs + inner.len();
                        continue;
                    }
                }
                cursor = h + 2;
            }
            (_, Some(l)) => {
                if let Some(end_rel) = lower[l..].find('>') {
                    let cs = l + end_rel + 1;
                    if let Some(inner) = extract_balanced_inner(&section_html, &lower, "li", cs) {
                        let text = strip_tags_and_collapse(&inner);
                        if !text.is_empty() && text.len() <= 500 {
                            out.push(IngredientDraft {
                                section: current_section.clone(),
                                ingredient: ingredient_line::parse(&text),
                                guide_key: None,
                            });
                        }
                        cursor = cs + inner.len();
                        continue;
                    }
                }
                cursor = l + 3;
            }
            _ => break,
        }
    }
    out
}

fn find_next_open_tag(lower: &str, from: usize, tag: &str) -> Option<usize> {
    let pat = format!("<{tag}");
    let mut pos = from;
    while let Some(rel) = lower[pos..].find(&pat) {
        let start = pos + rel;
        let after = lower.as_bytes().get(start + pat.len()).copied();
        if matches!(after, Some(b'>' | b' ' | b'\t' | b'\n' | b'\r')) {
            return Some(start);
        }
        pos = start + pat.len();
    }
    None
}

fn extract_steps(html: &str) -> Vec<StepDraft> {
    let Some(container) = find_element_inner_by_class(html, "field--name-field-instructions")
    else {
        return Vec::new();
    };
    let body = find_element_inner_by_class(&container, "field__item").unwrap_or(container);
    let li_items = extract_all_tag_inners(&body, "li");
    if !li_items.is_empty() {
        let mut steps = Vec::new();
        for item in li_items {
            let text = strip_tags_and_collapse(&item);
            if !text.is_empty() {
                for step in split_mealdb_instructions(&text) {
                    steps.push(step);
                }
            }
        }
        if !steps.is_empty() {
            return steps;
        }
    }
    let p_items = extract_all_tag_inners(&body, "p");
    if !p_items.is_empty() {
        let mut steps = Vec::new();
        for item in p_items {
            let text = strip_tags_and_collapse(&item);
            if !text.is_empty() {
                for step in split_mealdb_instructions(&text) {
                    steps.push(step);
                }
            }
        }
        if !steps.is_empty() {
            return steps;
        }
    }
    let plain = strip_tags_preserve_newlines(&body);
    split_mealdb_instructions(&plain)
}

fn extract_nutrition_table(html: &str, serving_size: Option<String>) -> Option<DeclaredNutrition> {
    let form = find_element_inner_by_class(html, "mp-recipe-full__nutrition-form")?;
    let table = find_first_tag_inner(&form, "table")?;
    let mut nutrients = Nutrients::default();
    let mut any = false;

    for row in extract_all_tag_inners(&table, "tr") {
        let cells: Vec<String> = extract_all_tag_inners(&row, "td")
            .into_iter()
            .map(|c| strip_tags_and_collapse(&c))
            .filter(|c| !c.is_empty())
            .collect();
        if cells.len() < 2 {
            continue;
        }
        let label = cells[0].to_ascii_lowercase();
        let Some(amount) = parse_first_number(&cells[1]) else {
            continue;
        };
        if label.contains("calories") {
            nutrients.kcal = Some(amount);
            any = true;
        } else if label == "protein" {
            nutrients.protein_g = Some(amount);
            any = true;
        } else if label.contains("carbohydrate") {
            nutrients.carbs_g = Some(amount);
            any = true;
        } else if label == "total fat" {
            nutrients.fat_g = Some(amount);
            any = true;
        } else if label.contains("saturated fat") {
            nutrients.saturated_fat_g = Some(amount);
            any = true;
        } else if label.contains("fiber") {
            nutrients.fiber_g = Some(amount);
            any = true;
        } else if label == "total sugars" || label == "sugars" {
            nutrients.sugar_g = Some(amount);
            any = true;
        } else if label == "sodium" {
            nutrients.sodium_mg = Some(amount);
            any = true;
        }
    }

    if !any {
        return None;
    }
    Some(DeclaredNutrition {
        basis: DeclaredNutritionBasis::MyPlate,
        serving_size,
        per_serving: nutrients,
    })
}

fn parse_first_number(text: &str) -> Option<f64> {
    let start = text.find(|c: char| c.is_ascii_digit())?;
    let num: String = text[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let value: f64 = num.parse().ok()?;
    (value.is_finite() && value >= 0.0).then_some(value)
}

fn parse_servings_number(text: &str) -> Option<u32> {
    let start = text.find(|c: char| c.is_ascii_digit())?;
    let digits: String = text[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    let n: u32 = digits.parse().ok()?;
    (1..=1000).contains(&n).then_some(n)
}

pub fn parse_human_minutes(text: &str) -> Option<u32> {
    let lower = text.to_ascii_lowercase();
    let tokens: Vec<&str> = lower.split_whitespace().collect();
    let mut total: u32 = 0;
    let mut found = false;
    for window in tokens.windows(2) {
        let Ok(n) = window[0].parse::<u32>() else {
            continue;
        };
        let unit = window[1].trim_end_matches(|c: char| !c.is_ascii_alphabetic());
        if matches!(unit, "hour" | "hours" | "hr" | "hrs") {
            total = total.saturating_add(n.saturating_mul(60));
            found = true;
        } else if matches!(unit, "minute" | "minutes" | "min" | "mins") {
            total = total.saturating_add(n);
            found = true;
        }
    }
    if found && total > 0 {
        Some(total)
    } else {
        None
    }
}

fn strip_tags_and_collapse(input: &str) -> String {
    let plain = strip_tags(input, false);
    let decoded = decode_entities(&plain);
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn strip_tags_preserve_newlines(input: &str) -> String {
    let plain = strip_tags(input, true);
    decode_entities(&plain)
}

fn strip_tags(input: &str, block_newlines: bool) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '<' {
            let mut tag = String::new();
            for tc in chars.by_ref() {
                if tc == '>' {
                    break;
                }
                tag.push(tc);
            }
            if block_newlines {
                let lower = tag.trim().to_ascii_lowercase();
                if lower.starts_with("br")
                    || lower.starts_with("/p")
                    || lower.starts_with("/li")
                    || lower.starts_with("/div")
                {
                    out.push('\n');
                }
            } else {
                out.push(' ');
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn decode_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#039;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
}

/// Loads archived original `myplate.gov` HTML files from a local directory (`dir`),
/// ingesting each through [`ingest_draft`] and caching missing photos into `images_dir`.
pub async fn sync_myplate_from_dir(
    db: CoachDb,
    images_dir: PathBuf,
    fetcher: Arc<dyn PageFetcher>,
    dir: &Path,
) -> Result<i64, String> {
    let mut entries = tokio::fs::read_dir(dir).await.map_err(|e| {
        format!(
            "Could not read MyPlate archive directory {}: {e}",
            dir.display()
        )
    })?;
    let mut files = Vec::new();
    while let Some(entry) = entries
        .next_entry()
        .await
        .map_err(|e| format!("Failed scanning MyPlate archive directory: {e}"))?
    {
        let path = entry.path();
        let is_html = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| {
                ext.eq_ignore_ascii_case("html")
                    || ext.eq_ignore_ascii_case("htm")
                    || ext.eq_ignore_ascii_case("testhtml")
            });
        if is_html {
            files.push(path);
        }
    }
    files.sort();
    let total = files.len() as i64;
    if total == 0 {
        return Err(format!(
            "No archived original myplate.gov HTML files found in {}.",
            dir.display()
        ));
    }

    db.write(move |tx, s| {
        tx.update(s.data_source)
            .set(
                UpdateDataSource::default()
                    .with_phase(set_nullable(Some("recipes")))
                    .with_done(0)
                    .with_total(set_nullable(Some(total))),
            )
            .r#where(eq(s.data_source.id, "myplate"))
            .execute()?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?;

    for (idx, path) in files.iter().enumerate() {
        let bytes = tokio::fs::read(path)
            .await
            .map_err(|e| format!("Could not read {}: {e}", path.display()))?;
        let html = String::from_utf8_lossy(&bytes);
        let fallback_slug = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("recipe");
        let draft = parse_original_myplate_html(&html, fallback_slug);
        let done = (idx + 1) as i64;

        db.write(move |tx, s| {
            if let Some(draft) = draft {
                ingest_draft(tx, s, draft)?;
            }
            let count = count_myplate_sources_tx(tx, s)?;
            tx.update(s.data_source)
                .set(
                    UpdateDataSource::default()
                        .with_done(done)
                        .with_item_count(count),
                )
                .r#where(eq(s.data_source.id, "myplate"))
                .execute()?;
            Ok(())
        })
        .await
        .map_err(|e| e.to_string())?;
    }

    cache_myplate_images(db.clone(), images_dir, fetcher, &HashMap::new()).await?;
    count_myplate_sources(&db).await
}

#[derive(Debug, Clone)]
struct WaybackCapture {
    timestamp: String,
    original: String,
    canonical: String,
}

pub fn wayback_cdx_url(prefix: &str) -> String {
    format!(
        "https://web.archive.org/cdx/search/cdx?url={prefix}&matchType=prefix&output=json&fl=timestamp,original&filter=statuscode:200&filter=mimetype:text/html&filter=!original:.*%5C?.*&collapse=urlkey"
    )
}

fn is_bare_prefix_index(original: &str) -> bool {
    let trimmed = original.trim().trim_end_matches('/').to_ascii_lowercase();
    WAYBACK_PREFIXES.iter().any(|prefix| {
        let p = prefix.trim_end_matches('/');
        trimmed == format!("https://{p}")
            || trimmed == format!("http://{p}")
            || trimmed == format!("https://{p}:443")
            || trimmed == format!("http://{p}:80")
    })
}

fn parse_cdx_captures(body: &[u8]) -> Result<Vec<WaybackCapture>, String> {
    let rows: Vec<Vec<String>> = serde_json::from_slice(body)
        .map_err(|e| format!("Invalid Wayback CDX JSON response: {e}"))?;
    let mut out = Vec::new();
    for row in rows.into_iter().skip(1) {
        if row.len() < 2 {
            continue;
        }
        let timestamp = row[0].trim();
        let original = row[1].trim();
        if !(8..=20).contains(&timestamp.len())
            || !timestamp.chars().all(|c| c.is_ascii_digit())
            || original.len() > 1000
            || !is_myplate_gov_url(original)
            || original.contains('?')
            || is_bare_prefix_index(original)
        {
            continue;
        }
        let Some(canonical) = canonicalize_url(original) else {
            continue;
        };
        if canonical.is_empty() || canonical.len() > 1000 {
            continue;
        }
        out.push(WaybackCapture {
            timestamp: timestamp.to_owned(),
            original: original.to_owned(),
            canonical,
        });
    }
    Ok(out)
}

enum WaybackFetchError {
    Transient(String),
    Permanent(String),
}

fn is_transient_fetch_error(err: &FetchError) -> bool {
    match err {
        FetchError::Status(code) => matches!(code, 408 | 429 | 500 | 502 | 503 | 504),
        FetchError::Unreachable(_) => true,
        FetchError::Blocked | FetchError::TooLarge => false,
    }
}

async fn fetch_with_backoff(
    fetcher: &Arc<dyn PageFetcher>,
    url: &str,
    max_bytes: u64,
    timeout: Duration,
    config: &WaybackSyncConfig,
) -> Result<Page, WaybackFetchError> {
    let checked = check_url(url).map_err(|_| WaybackFetchError::Permanent("blocked URL".into()))?;
    let mut last_error = String::new();
    for attempt in 0..=config.max_retries {
        match tokio::time::timeout(timeout, fetcher.get(checked.clone(), max_bytes)).await {
            Ok(Ok(page)) => return Ok(page),
            Ok(Err(err)) if !is_transient_fetch_error(&err) => {
                return Err(WaybackFetchError::Permanent(err.to_string()));
            }
            Ok(Err(err)) => {
                last_error = err.to_string();
            }
            Err(_) => {
                last_error = format!("timed out after {:.1}s", timeout.as_secs_f32());
            }
        }
        if attempt < config.max_retries {
            let delay = backoff_delay(config.backoff_base, config.backoff_max, attempt);
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
        }
    }
    Err(WaybackFetchError::Transient(last_error))
}

fn truncate_error(msg: &str) -> Option<String> {
    let trimmed = msg.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(500).collect())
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

async fn cache_single_wayback_image(
    db: &CoachDb,
    images_dir: &Path,
    fetcher: &Arc<dyn PageFetcher>,
    recipe_id: &str,
    raw_url: &str,
    capture_timestamp: &str,
    timeout: Duration,
) {
    if is_forbidden_myplate_food_url(raw_url) {
        return;
    }
    let fetch_url = format!("https://web.archive.org/web/{capture_timestamp}im_/{raw_url}");
    let Ok(checked) = check_url(&fetch_url) else {
        return;
    };
    let Ok(Ok(page)) = tokio::time::timeout(timeout, fetcher.get(checked, IMAGE_MAX_BYTES)).await
    else {
        return;
    };
    let Some((ext, _)) = image_format(&page.body) else {
        return;
    };
    let file_name = format!("{recipe_id}.{ext}");
    if store_file(&images_dir.join(&file_name), &page.body)
        .await
        .is_err()
    {
        return;
    }
    let rid = recipe_id.to_owned();
    let _ = db
        .write(move |tx, s| {
            tx.update(s.recipe)
                .set(UpdateRecipe::default().with_image_path(set_nullable(Some(&file_name))))
                .r#where(and(eq(s.recipe.id, &rid), is_null(s.recipe.image_path)))
                .execute()?;
            crate::sync::touch(tx, s, coach_core::sync::EntityType::Recipe, &rid)
        })
        .await;
}

/// Resumable, checkpointed background sync of archived public-domain original `myplate.gov`
/// recipe pages from `web.archive.org`.
///
/// 1. Enumerates CNPP + SNAP CDX prefixes once, persisting each prefix's discovered URLs and
///    completion marker in `library_sync_item` + `library_sync_prefix` so restarts and retries
///    never redo already-enumerated CDX queries.
/// 2. Fetches remaining `'pending'` captures in order at a polite pace (`config.request_delay`)
///    with exponential backoff on 429/503/5xx/timeouts.
/// 3. Ingests every parsed recipe through [`ingest_draft`] (full dish/variation deduplication),
///    checkpoints progress on `library_sync_item` and `data_source`, and caches photos best-effort
///    via Wayback `im_` replay.
pub async fn sync_myplate_from_wayback(
    db: CoachDb,
    images_dir: PathBuf,
    fetcher: Arc<dyn PageFetcher>,
    config: WaybackSyncConfig,
) -> Result<WaybackSyncOutcome, String> {
    let started_enabled = is_source_enabled(&db, "myplate").await?;

    // ---- Phase 1: Checkpointed CDX enumeration (runs once per prefix) ----
    let (mut done_prefixes, mut existing_item_count): (HashSet<String>, usize) = db
        .read(|tx, s| {
            let prefixes: Vec<SelectLibrarySyncPrefix> = tx
                .select(())
                .from(s.library_sync_prefix)
                .r#where(eq(s.library_sync_prefix.source_id, "myplate"))
                .all()?;
            let items: Vec<SelectLibrarySyncItem> = tx
                .select(())
                .from(s.library_sync_item)
                .r#where(eq(s.library_sync_item.source_id, "myplate"))
                .all()?;
            Ok((
                prefixes.into_iter().map(|p| p.prefix).collect(),
                items.len(),
            ))
        })
        .await
        .map_err(|e| e.to_string())?;

    let cap_reached = config
        .max_items
        .is_some_and(|cap| existing_item_count >= cap);

    if done_prefixes.len() < WAYBACK_PREFIXES.len() && !cap_reached {
        let total_prefixes = WAYBACK_PREFIXES.len() as i64;
        let initial_done = done_prefixes.len() as i64;
        db.write(move |tx, s| {
            tx.update(s.data_source)
                .set(
                    UpdateDataSource::default()
                        .with_phase(set_nullable(Some("download")))
                        .with_done(initial_done)
                        .with_total(set_nullable(Some(total_prefixes))),
                )
                .r#where(eq(s.data_source.id, "myplate"))
                .execute()?;
            Ok(())
        })
        .await
        .map_err(|e| e.to_string())?;

        let mut did_cdx_network = false;
        for prefix in WAYBACK_PREFIXES {
            if done_prefixes.contains(*prefix) {
                continue;
            }
            if config
                .max_items
                .is_some_and(|cap| existing_item_count >= cap)
            {
                break;
            }
            if started_enabled && !is_source_enabled(&db, "myplate").await? {
                return Ok(WaybackSyncOutcome::Paused(
                    count_myplate_sources(&db).await?,
                ));
            }
            if did_cdx_network && !config.request_delay.is_zero() {
                tokio::time::sleep(config.request_delay).await;
            }
            did_cdx_network = true;

            let cdx_url = wayback_cdx_url(prefix);
            let page = fetch_with_backoff(
                &fetcher,
                &cdx_url,
                PAGE_MAX_BYTES,
                config.cdx_timeout,
                &config,
            )
            .await
            .map_err(|err| match err {
                WaybackFetchError::Transient(msg) | WaybackFetchError::Permanent(msg) => {
                    format!("Wayback CDX failed for {prefix}: {msg}")
                }
            })?;
            let captures = parse_cdx_captures(&page.body)?;
            let new_prefix_done = (done_prefixes.len() + 1) as i64;
            let max_items = config.max_items;
            let mut total_inserted_for_prefix: i64 = 0;

            if captures.is_empty() {
                let prefix_owned = (*prefix).to_owned();
                db.write(move |tx, s| {
                    let prefix_row = InsertLibrarySyncPrefix::new("myplate", &prefix_owned, 0);
                    tx.insert(s.library_sync_prefix)
                        .values([prefix_row])
                        .on_conflict_do_nothing()
                        .execute()?;
                    tx.update(s.data_source)
                        .set(UpdateDataSource::default().with_done(new_prefix_done))
                        .r#where(eq(s.data_source.id, "myplate"))
                        .execute()?;
                    Ok(())
                })
                .await
                .map_err(|e| e.to_string())?;
            } else {
                let total_batches = captures.len().div_ceil(WAYBACK_CDX_INSERT_BATCH_SIZE);
                let mut iter = captures.into_iter();
                for batch_index in 0..total_batches {
                    let chunk: Vec<WaybackCapture> =
                        iter.by_ref().take(WAYBACK_CDX_INSERT_BATCH_SIZE).collect();
                    let is_final_batch = batch_index + 1 == total_batches;
                    let prefix_owned = (*prefix).to_owned();
                    let prior_inserted = total_inserted_for_prefix;

                    let (updated_total, batch_inserted): (usize, i64) = db
                        .write(move |tx, s| {
                            let (current_count,) = tx
                                .select(alias(count(s.library_sync_item.seq), "cnt"))
                                .from(s.library_sync_item)
                                .r#where(eq(s.library_sync_item.source_id, "myplate"))
                                .get::<(i64,), _, _>()?;
                            let mut count = current_count as usize;
                            let mut inserted: i64 = 0;

                            for capture in chunk {
                                if max_items.is_some_and(|cap| count >= cap) {
                                    break;
                                }
                                let row = InsertLibrarySyncItem::new(
                                    "myplate",
                                    &capture.canonical,
                                    &capture.original,
                                    &capture.timestamp,
                                );
                                let added = tx
                                    .insert(s.library_sync_item)
                                    .values([row])
                                    .on_conflict_do_nothing()
                                    .execute()?;
                                if added > 0 {
                                    count += 1;
                                    inserted += 1;
                                }
                            }

                            let cap_hit = max_items.is_some_and(|cap| count >= cap);
                            if is_final_batch || cap_hit {
                                let prefix_row = InsertLibrarySyncPrefix::new(
                                    "myplate",
                                    &prefix_owned,
                                    prior_inserted + inserted,
                                );
                                tx.insert(s.library_sync_prefix)
                                    .values([prefix_row])
                                    .on_conflict_do_nothing()
                                    .execute()?;

                                tx.update(s.data_source)
                                    .set(UpdateDataSource::default().with_done(new_prefix_done))
                                    .r#where(eq(s.data_source.id, "myplate"))
                                    .execute()?;
                            }

                            Ok((count, inserted))
                        })
                        .await
                        .map_err(|e| e.to_string())?;

                    existing_item_count = updated_total;
                    total_inserted_for_prefix += batch_inserted;
                    if max_items.is_some_and(|cap| existing_item_count >= cap) {
                        break;
                    }
                    if !is_final_batch {
                        tokio::task::yield_now().await;
                    }
                }
            }

            done_prefixes.insert((*prefix).to_owned());
        }
    }

    // ---- Phase 2: Resumable page fetching from persisted cursor ----
    let (all_items, initial_source_count): (Vec<SelectLibrarySyncItem>, i64) = db
        .read(|tx, s| {
            let items: Vec<SelectLibrarySyncItem> = tx
                .select(())
                .from(s.library_sync_item)
                .r#where(eq(s.library_sync_item.source_id, "myplate"))
                .order_by(asc(s.library_sync_item.seq))
                .all()?;
            let count = count_myplate_sources_tx(tx, s)?;
            Ok((items, count))
        })
        .await
        .map_err(|e| e.to_string())?;

    if all_items.is_empty() {
        return Err(
            "No archived myplate.gov recipe captures returned by web.archive.org.".to_owned(),
        );
    }

    let total_items = all_items.len() as i64;
    let mut completed_count = all_items
        .iter()
        .filter(|item| matches!(item.status.as_str(), "ingested" | "skipped"))
        .count() as i64;
    let pending: Vec<SelectLibrarySyncItem> = all_items
        .into_iter()
        .filter(|item| item.status == "pending")
        .collect();

    let start_done = completed_count;
    db.write(move |tx, s| {
        tx.update(s.data_source)
            .set(
                UpdateDataSource::default()
                    .with_phase(set_nullable(Some("recipes")))
                    .with_done(start_done)
                    .with_total(set_nullable(Some(total_items)))
                    .with_item_count(initial_source_count),
            )
            .r#where(eq(s.data_source.id, "myplate"))
            .execute()?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?;

    let mut consecutive_transient_failures: usize = 0;
    let mut last_transient_error: Option<String> = None;
    let mut did_page_network = false;

    for item in pending {
        if started_enabled && !is_source_enabled(&db, "myplate").await? {
            return Ok(WaybackSyncOutcome::Paused(
                count_myplate_sources(&db).await?,
            ));
        }
        if did_page_network && !config.request_delay.is_zero() {
            tokio::time::sleep(config.request_delay).await;
        }
        did_page_network = true;

        let replay_url = format!(
            "https://web.archive.org/web/{}id_/{}",
            item.capture_timestamp, item.original_url
        );
        let next_attempts = item.attempts.saturating_add(1);
        let item_seq = item.seq;

        match fetch_with_backoff(
            &fetcher,
            &replay_url,
            PAGE_MAX_BYTES,
            config.fetch_timeout,
            &config,
        )
        .await
        {
            Ok(page) => {
                consecutive_transient_failures = 0;
                let html = String::from_utf8_lossy(&page.body);
                let fallback_slug = item
                    .original_url
                    .trim_end_matches('/')
                    .rsplit('/')
                    .next()
                    .unwrap_or("recipe");
                let draft = parse_original_myplate_html(&html, fallback_slug);
                completed_count += 1;
                let done_now = completed_count;
                let ts_now = now();

                let image_work: Option<(String, String)> = db
                    .write(move |tx, s| {
                        let image_candidate = if let Some(draft) = draft {
                            let recipe_id = ingest_draft(tx, s, draft)?.recipe_id().to_owned();
                            tx.update(s.library_sync_item)
                                .set(
                                    UpdateLibrarySyncItem::default()
                                        .with_status("ingested")
                                        .with_recipe_id(set_nullable(Some(&recipe_id)))
                                        .with_attempts(next_attempts)
                                        .with_last_error(set_nullable(None::<&str>))
                                        .with_updated_at(&ts_now),
                                )
                                .r#where(eq(s.library_sync_item.seq, item_seq))
                                .execute()?;

                            let recipe_row: Option<SelectRecipe> = tx
                                .select(())
                                .from(s.recipe)
                                .r#where(eq(s.recipe.id, &recipe_id))
                                .get()?;
                            recipe_row.and_then(|r| {
                                if r.image_path.is_none()
                                    && let Some(url) = r.image_source_url
                                    && !is_forbidden_myplate_food_url(&url)
                                {
                                    Some((recipe_id, url))
                                } else {
                                    None
                                }
                            })
                        } else {
                            tx.update(s.library_sync_item)
                                .set(
                                    UpdateLibrarySyncItem::default()
                                        .with_status("skipped")
                                        .with_attempts(next_attempts)
                                        .with_last_error(set_nullable(None::<&str>))
                                        .with_updated_at(&ts_now),
                                )
                                .r#where(eq(s.library_sync_item.seq, item_seq))
                                .execute()?;
                            None
                        };

                        let count = count_myplate_sources_tx(tx, s)?;
                        tx.update(s.data_source)
                            .set(
                                UpdateDataSource::default()
                                    .with_done(done_now)
                                    .with_item_count(count),
                            )
                            .r#where(eq(s.data_source.id, "myplate"))
                            .execute()?;

                        Ok(image_candidate)
                    })
                    .await
                    .map_err(|e| e.to_string())?;

                if let Some((recipe_id, raw_img_url)) = image_work {
                    cache_single_wayback_image(
                        &db,
                        &images_dir,
                        &fetcher,
                        &recipe_id,
                        &raw_img_url,
                        &item.capture_timestamp,
                        config.fetch_timeout,
                    )
                    .await;
                }
            }
            Err(WaybackFetchError::Permanent(reason)) => {
                consecutive_transient_failures = 0;
                completed_count += 1;
                let done_now = completed_count;
                let err_text = truncate_error(&reason);
                let ts_now = now();

                db.write(move |tx, s| {
                    tx.update(s.library_sync_item)
                        .set(
                            UpdateLibrarySyncItem::default()
                                .with_status("skipped")
                                .with_attempts(next_attempts)
                                .with_last_error(set_nullable(err_text.as_deref()))
                                .with_updated_at(&ts_now),
                        )
                        .r#where(eq(s.library_sync_item.seq, item_seq))
                        .execute()?;
                    tx.update(s.data_source)
                        .set(UpdateDataSource::default().with_done(done_now))
                        .r#where(eq(s.data_source.id, "myplate"))
                        .execute()?;
                    Ok(())
                })
                .await
                .map_err(|e| e.to_string())?;
            }
            Err(WaybackFetchError::Transient(reason)) => {
                consecutive_transient_failures += 1;
                last_transient_error = Some(format!("{} ({reason})", item.original_url));
                let err_text = truncate_error(&reason);
                let ts_now = now();

                db.write(move |tx, s| {
                    tx.update(s.library_sync_item)
                        .set(
                            UpdateLibrarySyncItem::default()
                                .with_attempts(next_attempts)
                                .with_last_error(set_nullable(err_text.as_deref()))
                                .with_updated_at(&ts_now),
                        )
                        .r#where(eq(s.library_sync_item.seq, item_seq))
                        .execute()?;
                    Ok(())
                })
                .await
                .map_err(|e| e.to_string())?;

                if consecutive_transient_failures >= config.max_consecutive_transient_failures {
                    break;
                }
            }
        }
    }

    let remaining_pending: usize = db
        .read(|tx, s| {
            let rows: Vec<SelectLibrarySyncItem> = tx
                .select(())
                .from(s.library_sync_item)
                .r#where(and(
                    eq(s.library_sync_item.source_id, "myplate"),
                    eq(s.library_sync_item.status, "pending"),
                ))
                .all()?;
            Ok(rows.len())
        })
        .await
        .map_err(|e| e.to_string())?;

    if remaining_pending > 0 {
        let detail = last_transient_error.unwrap_or_else(|| "transient Wayback error".to_owned());
        return Err(format!(
            "Wayback sync paused with {remaining_pending} capture(s) remaining ({completed_count}/{total_items} done): {detail}"
        ));
    }

    let count = count_myplate_sources(&db).await?;
    if count == 0 {
        return Err(
            "No archived myplate.gov recipe pages could be parsed from web.archive.org.".to_owned(),
        );
    }

    Ok(WaybackSyncOutcome::Succeeded(count))
}

async fn cache_myplate_images(
    db: CoachDb,
    images_dir: PathBuf,
    fetcher: Arc<dyn PageFetcher>,
    wayback_timestamps: &HashMap<String, String>,
) -> Result<(), String> {
    let missing_images: Vec<(String, String)> = db
        .read(|tx, s| {
            let sources: Vec<(String,)> = tx
                .select((s.recipe_source.recipe_id,))
                .from(s.recipe_source)
                .r#where(eq(s.recipe_source.source_id, "myplate"))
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
                    && !is_forbidden_myplate_food_url(&url)
                {
                    work.push((id, url));
                }
            }
            Ok(work)
        })
        .await
        .map_err(|e| e.to_string())?;

    let total_images = missing_images.len() as i64;
    db.write(move |tx, s| {
        tx.update(s.data_source)
            .set(
                UpdateDataSource::default()
                    .with_phase(set_nullable(Some("images")))
                    .with_done(0)
                    .with_total(set_nullable(Some(total_images))),
            )
            .r#where(eq(s.data_source.id, "myplate"))
            .execute()?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?;

    let mut done_images: i64 = 0;
    for chunk in missing_images.chunks(IMAGE_CONCURRENCY) {
        let mut join_set = tokio::task::JoinSet::new();
        for (recipe_id, raw_url) in chunk {
            let recipe_id = recipe_id.clone();
            let fetch_url = match wayback_timestamps.get(&recipe_id) {
                Some(ts) => format!("https://web.archive.org/web/{ts}im_/{raw_url}"),
                None => raw_url.clone(),
            };
            let fetcher = fetcher.clone();
            let images_dir = images_dir.clone();
            join_set.spawn(async move {
                let Ok(checked) = check_url(&fetch_url) else {
                    return (recipe_id, None);
                };
                let Ok(Ok(page)) = tokio::time::timeout(
                    DEFAULT_FETCH_TIMEOUT,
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
                    .set(UpdateRecipe::default().with_image_path(set_nullable(Some(&file_name))))
                    .r#where(and(
                        eq(s.recipe.id, &recipe_id),
                        is_null(s.recipe.image_path),
                    ))
                    .execute()?;
                crate::sync::touch(tx, s, coach_core::sync::EntityType::Recipe, &recipe_id)?;
            }
            tx.update(s.data_source)
                .set(UpdateDataSource::default().with_done(current_done))
                .r#where(eq(s.data_source.id, "myplate"))
                .execute()?;
            Ok(())
        })
        .await
        .map_err(|e| e.to_string())?;
    }

    Ok(())
}

fn count_myplate_sources_tx(tx: &Tx<'_>, s: Schema) -> DbResult<i64> {
    let (total,) = tx
        .select(alias(count(s.recipe_source.id), "cnt"))
        .from(s.recipe_source)
        .r#where(eq(s.recipe_source.source_id, "myplate"))
        .get::<(i64,), _, _>()?;
    Ok(total)
}

async fn count_myplate_sources(db: &CoachDb) -> Result<i64, String> {
    db.read(count_myplate_sources_tx)
        .await
        .map_err(|e| e.to_string())
}
