//! The owner's recipe library: normalized Dish -> Concrete Variations (`recipe`) -> Provenance
//! (`recipe_source`), Ingredients (`recipe_ingredient`) and Steps (`recipe_step`).
//!
//! Catalog recipes (`catalog/recipes.json`) and imported web pages (schema.org `Recipe`) flow
//! through the exact same SQLite tables and deduplication pipeline. Imported text and photos
//! stay private to the owner and live in `<media dir>/recipe-images/`. Removing a variation
//! only sets `deleted_at`.

pub mod fetch;
pub(crate) mod nutrition;
pub(crate) mod schema_org;
pub(crate) mod store;
pub(crate) mod suggest;

use std::{path::PathBuf, sync::Arc, time::Duration};

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use coach_core::{
    diet::Avoided,
    goals::CUISINES,
    ingredient_line::{self, Ingredient},
    recipe::{map_course, map_cuisine},
    recipe_identity::{build_search_text, canonicalize_url},
    sync::EntityType,
    units::canonical_unit,
};
use drizzle::core::expr::eq;
use serde::{Deserialize, Deserializer, Serialize};

use crate::foods::{clean_text, valid_request_id};
use crate::storage::{
    CoachDb, InsertRecipe, InsertRecipeSource, SelectPersonalGoal, StorageError, UpdateRecipe, now,
    nullable, set_nullable, vanished,
};
use crate::sync::touch;
use fetch::{
    FetchError, IMAGE_MAX_BYTES, PAGE_MAX_BYTES, UrlProblem, check_url, image_format, join_url,
};
pub use fetch::{HttpFetcher, PageFetcher};
use store::{
    DishDetail, DishSummary, IngredientDraft, ListFilter, MergeActionOutcome, MergeSuggestionView,
    RecipeDraft, RecipeRecord, StepDraft, accept_merge_suggestion, content_fingerprint,
    find_receipt, find_recipe_by_fingerprint, find_recipe_row, find_recipe_sources,
    find_source_by_canonical_url, hydrate_dish, hydrate_recipe, ingest_draft, is_built_in_sources,
    is_library_only_sources, list_dishes, list_merge_suggestions, list_recipe_summaries,
    record_receipt, reject_merge_suggestion, restore_if_deleted, seed_catalog, sha256_hex,
    write_recipe_children,
};

type Reply = (StatusCode, String);

/// Upper bound per fetch, on top of the HTTP client's own 10 s timeout.
const FETCH_TIMEOUT: Duration = Duration::from_secs(12);
const MAX_INGREDIENTS: usize = 200;
const MAX_STEPS: usize = 200;
const MAX_TAGS: usize = 30;
const NO_RECIPE: &str = "No recipe found on that page. Import works with pages that publish \
schema.org Recipe data (JSON-LD or microdata), which most recipe sites do.";
const VALID_COURSES: [&str; 7] = [
    "main",
    "side",
    "dessert",
    "breakfast",
    "snack",
    "drink",
    "other",
];
const VALID_SOURCES: [&str; 5] = ["coach", "import", "owner", "themealdb", "myplate"];

// ---- Types ----

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Step {
    pub text: String,
    #[serde(default)]
    pub minutes: Option<u32>,
    /// The page's section ("For the sauce"), or the catalog step's phase.
    #[serde(default)]
    pub section: Option<String>,
}

// ---- State and routing ----

#[derive(Clone)]
pub struct Recipes {
    db: CoachDb,
    images: Arc<PathBuf>,
    fetcher: Arc<dyn PageFetcher>,
}

impl Recipes {
    pub fn new(
        db: CoachDb,
        images: PathBuf,
        fetcher: impl PageFetcher,
    ) -> Result<Self, StorageError> {
        db.write_sync(seed_catalog)?;
        Ok(Self {
            db,
            images: Arc::new(images),
            fetcher: Arc::new(fetcher),
        })
    }
}

pub fn routes(
    db: CoachDb,
    images: PathBuf,
    fetcher: impl PageFetcher,
) -> Result<Router, StorageError> {
    Ok(Router::new()
        .route("/", get(list))
        .route("/import", post(import))
        .route("/suggest", get(suggest::suggest_dishes))
        .route("/dishes", get(dishes_list))
        .route("/dishes/{dish_id}", get(dish_detail))
        .route("/merge-suggestions", get(merge_suggestions_list))
        .route(
            "/merge-suggestions/{id}/accept",
            post(merge_suggestion_accept),
        )
        .route(
            "/merge-suggestions/{id}/reject",
            post(merge_suggestion_reject),
        )
        .route("/{id}", get(detail).patch(update).delete(remove))
        .route("/{id}/restore", post(restore))
        .route("/{id}/variations", post(create_variation))
        .route("/{id}/image", get(image))
        .with_state(Recipes::new(db, images, fetcher)?))
}

fn unavailable(error: StorageError) -> Reply {
    eprintln!("Recipe storage unavailable: {error}");
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "Couldn't reach your recipes. Try again.".into(),
    )
}

fn invalid(message: impl Into<String>) -> Reply {
    (StatusCode::UNPROCESSABLE_ENTITY, message.into())
}

fn not_found() -> Reply {
    (StatusCode::NOT_FOUND, "Unknown recipe.".into())
}

fn dish_not_found() -> Reply {
    (StatusCode::NOT_FOUND, "Unknown dish.".into())
}

fn read_only() -> Reply {
    (
        StatusCode::FORBIDDEN,
        "Built-in recipes can't be changed.".into(),
    )
}

/// Distinguishes a field set to `null` from one that was left out.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

/// At most `max` characters, cut on a character boundary.
fn clip(text: String, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => text[..end].trim_end().to_owned(),
        None => text,
    }
}

// ---- Reads ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListQuery {
    q: Option<String>,
    tag: Option<String>,
    source: Option<String>,
    course: Option<String>,
    cuisine: Option<String>,
    #[serde(default)]
    include_deleted: bool,
}

/// Catalog variations first (in stable catalog order), then newest variations first.
async fn list(
    State(recipes): State<Recipes>,
    Query(query): Query<ListQuery>,
) -> Result<Response, Reply> {
    let q = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|q| !q.is_empty())
        .map(str::to_owned);
    let tag = query
        .tag
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned);
    let source = query
        .source
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    if let Some(ref src) = source
        && !VALID_SOURCES.contains(&src.as_str())
    {
        return Err(invalid("Unknown recipe source filter."));
    }
    let course = query
        .course
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(str::to_owned);
    if let Some(ref c) = course
        && !VALID_COURSES.contains(&c.as_str())
    {
        return Err(invalid("Unknown course filter."));
    }
    let cuisine = query
        .cuisine
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(str::to_owned);
    if let Some(ref c) = cuisine
        && !CUISINES.contains(&c.as_str())
    {
        return Err(invalid("Unknown cuisine filter."));
    }
    let include_deleted = query.include_deleted;
    let rows = recipes
        .db
        .read(move |tx, s| {
            list_recipe_summaries(
                tx,
                s,
                &ListFilter {
                    q: q.as_deref(),
                    tag: tag.as_deref(),
                    source: source.as_deref(),
                    course: course.as_deref(),
                    cuisine: cuisine.as_deref(),
                    include_deleted,
                },
            )
        })
        .await
        .map_err(unavailable)?;
    Ok(Json(rows).into_response())
}

/// Removed variations are still returned, with `deletedAt` set, so they can be restored.
#[derive(Serialize)]
struct Detail {
    #[serde(flatten)]
    recipe: RecipeRecord,
    /// The foods the owner avoids that its lines name. Empty is not a promise that there are none.
    avoided: Vec<String>,
}

async fn detail(
    State(recipes): State<Recipes>,
    Path(id): Path<String>,
) -> Result<Json<Detail>, Reply> {
    recipes
        .db
        .read(move |tx, s| {
            let Some(recipe) = hydrate_recipe(tx, s, &id, None)? else {
                return Ok(None);
            };
            let goal: Option<SelectPersonalGoal> = tx
                .select(())
                .from(s.personal_goal)
                .r#where(eq(s.personal_goal.id, 1))
                .get()?;
            let foods = goal.map(|row| row.payload.avoid_foods).unwrap_or_default();
            let lines = recipe.ingredients.iter().map(|line| line.line.as_str());
            let avoided = Avoided::new(&foods).found_in(lines);
            Ok(Some(Detail { recipe, avoided }))
        })
        .await
        .map_err(unavailable)?
        .map(Json)
        .ok_or_else(not_found)
}

async fn image(State(recipes): State<Recipes>, Path(id): Path<String>) -> Result<Response, Reply> {
    const NO_IMAGE: &str = "No photo for this recipe.";
    let missing = || (StatusCode::NOT_FOUND, NO_IMAGE.to_owned());
    let lookup_id = id.clone();
    let row = recipes
        .db
        .read(move |tx, s| find_recipe_row(tx, s, &lookup_id))
        .await
        .map_err(unavailable)?
        .ok_or_else(missing)?;

    let bytes = if let Some(name) = row.image_path.as_deref()
        && let Ok(cached) = tokio::fs::read(recipes.images.join(name)).await
    {
        cached
    } else if let Some(source_url) = row.image_source_url.as_deref() {
        let checked = check_url(source_url).map_err(|_| missing())?;
        let fetched =
            tokio::time::timeout(FETCH_TIMEOUT, recipes.fetcher.get(checked, IMAGE_MAX_BYTES))
                .await
                .map_err(|_| missing())?
                .map_err(|_| missing())?;
        let (extension, _) = image_format(&fetched.body).ok_or_else(missing)?;
        let file_name = format!("{id}.{extension}");
        if store_file(&recipes.images.join(&file_name), &fetched.body)
            .await
            .is_ok()
        {
            let update_id = id.clone();
            let saved_name = file_name.clone();
            let _ = recipes
                .db
                .write(move |tx, s| {
                    tx.update(s.recipe)
                        .set(
                            UpdateRecipe::default()
                                .with_image_path(set_nullable(Some(&saved_name))),
                        )
                        .r#where(eq(s.recipe.id, &update_id))
                        .execute()?;
                    touch(tx, s, EntityType::Recipe, &update_id)
                })
                .await;
        }
        fetched.body
    } else {
        return Err(missing());
    };

    let (_, content_type) = image_format(&bytes).ok_or_else(missing)?;
    Ok((
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "private, max-age=86400"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    )
        .into_response())
}

// ---- Dishes & merge suggestions ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DishListQuery {
    q: Option<String>,
    course: Option<String>,
    cuisine: Option<String>,
    #[serde(default)]
    include_deleted: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DishesEnvelope {
    items: Vec<DishSummary>,
}

async fn dishes_list(
    State(recipes): State<Recipes>,
    Query(query): Query<DishListQuery>,
) -> Result<Json<DishesEnvelope>, Reply> {
    let q = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|q| !q.is_empty())
        .map(str::to_owned);
    let course = query
        .course
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(str::to_owned);
    if let Some(ref c) = course
        && !VALID_COURSES.contains(&c.as_str())
    {
        return Err(invalid("Unknown course filter."));
    }
    let cuisine = query
        .cuisine
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(str::to_owned);
    if let Some(ref c) = cuisine
        && !CUISINES.contains(&c.as_str())
    {
        return Err(invalid("Unknown cuisine filter."));
    }
    let include_deleted = query.include_deleted;
    let items = recipes
        .db
        .read(move |tx, s| {
            list_dishes(
                tx,
                s,
                q.as_deref(),
                course.as_deref(),
                cuisine.as_deref(),
                include_deleted,
            )
        })
        .await
        .map_err(unavailable)?;
    Ok(Json(DishesEnvelope { items }))
}

async fn dish_detail(
    State(recipes): State<Recipes>,
    Path(dish_id): Path<String>,
) -> Result<Json<DishDetail>, Reply> {
    recipes
        .db
        .read(move |tx, s| hydrate_dish(tx, s, &dish_id))
        .await
        .map_err(unavailable)?
        .map(Json)
        .ok_or_else(dish_not_found)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MergeListQuery {
    status: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MergeSuggestionsEnvelope {
    items: Vec<MergeSuggestionView>,
}

async fn merge_suggestions_list(
    State(recipes): State<Recipes>,
    Query(query): Query<MergeListQuery>,
) -> Result<Json<MergeSuggestionsEnvelope>, Reply> {
    let status = query
        .status
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("pending")
        .to_owned();
    if !matches!(status.as_str(), "pending" | "accepted" | "rejected") {
        return Err(invalid("Status must be pending, accepted, or rejected."));
    }
    let items = recipes
        .db
        .read(move |tx, s| list_merge_suggestions(tx, s, &status))
        .await
        .map_err(unavailable)?;
    Ok(Json(MergeSuggestionsEnvelope { items }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct VersionBody {
    version: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AcceptMergeBody {
    version: u32,
    #[serde(default)]
    target_dish_id: Option<String>,
}

async fn merge_suggestion_accept(
    State(recipes): State<Recipes>,
    Path(id): Path<String>,
    Json(body): Json<AcceptMergeBody>,
) -> Result<Json<DishDetail>, Reply> {
    let version = body.version;
    let target_dish_id = body.target_dish_id;
    let outcome = recipes
        .db
        .write(move |tx, s| accept_merge_suggestion(tx, s, &id, version, target_dish_id.as_deref()))
        .await
        .map_err(unavailable)?;
    match outcome {
        MergeActionOutcome::Done(dish) => Ok(Json(dish)),
        MergeActionOutcome::Stale => Err((
            StatusCode::CONFLICT,
            "This merge suggestion already changed. Reload and try again.".into(),
        )),
        MergeActionOutcome::Missing => Err((
            StatusCode::NOT_FOUND,
            "Unknown dish merge suggestion.".into(),
        )),
        MergeActionOutcome::InvalidTarget => Err(invalid(
            "Target dish must be one of the two dishes in this merge suggestion.",
        )),
    }
}

async fn merge_suggestion_reject(
    State(recipes): State<Recipes>,
    Path(id): Path<String>,
    Json(body): Json<VersionBody>,
) -> Result<Json<MergeSuggestionView>, Reply> {
    let version = body.version;
    let outcome = recipes
        .db
        .write(move |tx, s| reject_merge_suggestion(tx, s, &id, version))
        .await
        .map_err(unavailable)?;
    match outcome {
        MergeActionOutcome::Done(view) => Ok(Json(view)),
        MergeActionOutcome::Stale => Err((
            StatusCode::CONFLICT,
            "This merge suggestion already changed. Reload and try again.".into(),
        )),
        MergeActionOutcome::Missing => Err((
            StatusCode::NOT_FOUND,
            "Unknown dish merge suggestion.".into(),
        )),
        MergeActionOutcome::InvalidTarget => Err(invalid("Invalid merge decision target.")),
    }
}

// ---- Import ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ImportRequest {
    pub(crate) request_id: String,
    pub(crate) url: String,
}

enum Saved {
    Created(Box<RecipeRecord>),
    Existing(Box<RecipeRecord>),
    Conflict,
}

fn check_receipt(
    tx: &crate::storage::Tx<'_>,
    s: crate::storage::Schema,
    request_id: &str,
    body: &str,
) -> crate::storage::DbResult<Option<Saved>> {
    let Some(stored) = find_receipt(tx, s, request_id)? else {
        return Ok(None);
    };
    if stored.request_body != body {
        return Ok(Some(Saved::Conflict));
    }
    let recipe = hydrate_recipe(tx, s, &stored.recipe_id, Some(stored.outcome))?
        .ok_or_else(|| vanished("the imported recipe"))?;
    Ok(Some(Saved::Existing(Box::new(recipe))))
}

fn respond(saved: Saved) -> Response {
    match saved {
        Saved::Created(recipe) => (StatusCode::CREATED, Json(*recipe)).into_response(),
        Saved::Existing(recipe) => Json(*recipe).into_response(),
        Saved::Conflict => (
            StatusCode::CONFLICT,
            "This import was already sent with a different link. Reload to import another.",
        )
            .into_response(),
    }
}

fn fetch_failed(error: FetchError) -> Reply {
    match error {
        FetchError::Blocked => invalid(
            "Only public web pages can be imported, not local or private network addresses.",
        ),
        FetchError::TooLarge => invalid("That page is larger than 5 MB, so it can't be imported."),
        FetchError::Status(status) => (
            StatusCode::BAD_GATEWAY,
            format!(
                "The site answered with HTTP {status}. Check the link; some sites block imports."
            ),
        ),
        FetchError::Unreachable(detail) => {
            eprintln!("Recipe page unreachable: {detail}");
            (
                StatusCode::BAD_GATEWAY,
                "Couldn't load that page. Check the link and try again.".into(),
            )
        }
    }
}

async fn fetch(recipes: &Recipes, url: String, max_bytes: u64) -> Result<fetch::Page, FetchError> {
    tokio::time::timeout(FETCH_TIMEOUT, recipes.fetcher.get(url, max_bytes))
        .await
        .unwrap_or_else(|_| Err(FetchError::Unreachable("timed out".into())))
}

/// Writes beside the target, then renames, so a reader never sees a partial file.
pub(crate) async fn store_file(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let partial = path.with_extension(format!("{}.part", uuid::Uuid::new_v4()));
    tokio::fs::write(&partial, bytes).await?;
    let placed = tokio::fs::rename(&partial, path).await;
    if placed.is_err() {
        let _ = tokio::fs::remove_file(&partial).await;
    }
    placed
}

/// Downloads the recipe's main photo. A missing or unusable photo never fails the import.
/// Returns the stored file name and the photo's absolute URL.
async fn download_image(
    recipes: &Recipes,
    page_url: &str,
    link: Option<&str>,
    id: &str,
) -> (Option<String>, Option<String>) {
    let Some(source) = link.and_then(|link| join_url(page_url, link)) else {
        return (None, None);
    };
    let Ok(checked) = check_url(&source) else {
        return (None, None);
    };
    let bytes = match fetch(recipes, checked, IMAGE_MAX_BYTES).await {
        Ok(page) => page.body,
        Err(error) => {
            eprintln!("Recipe photo {source} unavailable: {error}");
            return (None, Some(source));
        }
    };
    let Some((extension, _)) = image_format(&bytes) else {
        eprintln!("Recipe photo {source} isn't a JPEG, PNG or WebP image");
        return (None, Some(source));
    };
    let name = format!("{id}.{extension}");
    match store_file(&recipes.images.join(&name), &bytes).await {
        Ok(()) => (Some(name), Some(source)),
        Err(error) => {
            eprintln!("Couldn't save recipe photo {name}: {error}");
            (None, Some(source))
        }
    }
}

fn host(url: &str) -> Option<String> {
    let uri: ureq::http::Uri = url.parse().ok()?;
    let host = uri.host()?.trim_start_matches("www.");
    Some(host.to_owned())
}

pub(crate) async fn import(
    State(recipes): State<Recipes>,
    Json(input): Json<ImportRequest>,
) -> Result<Response, Reply> {
    if !valid_request_id(&input.request_id) {
        return Err(invalid("Reload and try again."));
    }
    let url = check_url(&input.url).map_err(|problem| match problem {
        UrlProblem::Invalid => {
            invalid("Paste the recipe's full web address, starting with https:// or http://.")
        }
        UrlProblem::Blocked => fetch_failed(FetchError::Blocked),
    })?;
    let submitted_canonical = canonicalize_url(&url).ok_or_else(|| {
        invalid("Paste the recipe's full web address, starting with https:// or http://.")
    })?;
    let body = serde_json::json!({ "url": url }).to_string();
    let request_id = input.request_id;

    // 1. Pre-fetch idempotency: exact requestId retry OR already-imported canonical URL.
    let (check_id, check_body, check_canon) = (
        request_id.clone(),
        body.clone(),
        submitted_canonical.clone(),
    );
    enum Precheck {
        Receipt(Saved),
        ExistingCanonicalUrl,
        Proceed,
    }
    let precheck = recipes
        .db
        .read(move |tx, s| {
            if let Some(saved) = check_receipt(tx, s, &check_id, &check_body)? {
                return Ok(Precheck::Receipt(saved));
            }
            if find_source_by_canonical_url(tx, s, &check_canon)?.is_some() {
                return Ok(Precheck::ExistingCanonicalUrl);
            }
            Ok(Precheck::Proceed)
        })
        .await
        .map_err(unavailable)?;

    match precheck {
        Precheck::Receipt(saved) => return Ok(respond(saved)),
        Precheck::ExistingCanonicalUrl => {
            let (rid, rbody, canon) = (
                request_id.clone(),
                body.clone(),
                submitted_canonical.clone(),
            );
            let saved = recipes
                .db
                .write(move |tx, s| {
                    if let Some(saved) = check_receipt(tx, s, &rid, &rbody)? {
                        return Ok(saved);
                    }
                    let Some(src) = find_source_by_canonical_url(tx, s, &canon)? else {
                        return Err(vanished("the existing recipe source"));
                    };
                    restore_if_deleted(tx, s, &src.recipe_id)?;
                    record_receipt(tx, s, &rid, &rbody, &src.recipe_id, "existingSource")?;
                    let recipe =
                        hydrate_recipe(tx, s, &src.recipe_id, Some("existingSource".to_owned()))?
                            .ok_or_else(|| vanished("the existing recipe"))?;
                    Ok(Saved::Existing(Box::new(recipe)))
                })
                .await
                .map_err(unavailable)?;
            return Ok(respond(saved));
        }
        Precheck::Proceed => {}
    }

    // 2. Fetch page via SSRF-defended fetcher.
    let page = fetch(&recipes, url.clone(), PAGE_MAX_BYTES)
        .await
        .map_err(fetch_failed)?;
    if let Some(content_type) = &page.content_type {
        let content_type = content_type.to_ascii_lowercase();
        if !["html", "xml", "text/plain"]
            .iter()
            .any(|kind| content_type.contains(kind))
        {
            return Err(invalid("That link isn't a web page."));
        }
    }

    let final_canonical =
        canonicalize_url(&page.url).unwrap_or_else(|| submitted_canonical.clone());

    // If redirects landed on a URL already in our library, return it without downloading a photo.
    if final_canonical != submitted_canonical {
        let check_final = final_canonical.clone();
        let existing_final = recipes
            .db
            .read(move |tx, s| Ok(find_source_by_canonical_url(tx, s, &check_final)?.is_some()))
            .await
            .map_err(unavailable)?;
        if existing_final {
            let (rid, rbody, canon) = (request_id.clone(), body.clone(), final_canonical.clone());
            let saved = recipes
                .db
                .write(move |tx, s| {
                    if let Some(saved) = check_receipt(tx, s, &rid, &rbody)? {
                        return Ok(saved);
                    }
                    let Some(src) = find_source_by_canonical_url(tx, s, &canon)? else {
                        return Err(vanished("the existing recipe source"));
                    };
                    restore_if_deleted(tx, s, &src.recipe_id)?;
                    record_receipt(tx, s, &rid, &rbody, &src.recipe_id, "existingSource")?;
                    let recipe =
                        hydrate_recipe(tx, s, &src.recipe_id, Some("existingSource".to_owned()))?
                            .ok_or_else(|| vanished("the existing recipe"))?;
                    Ok(Saved::Existing(Box::new(recipe)))
                })
                .await
                .map_err(unavailable)?;
            return Ok(respond(saved));
        }
    }

    let html = String::from_utf8_lossy(&page.body);
    let extracted = schema_org::extract(&html).ok_or_else(|| invalid(NO_RECIPE))?;

    let id = uuid::Uuid::new_v4().to_string();
    let (image_path, image_source_url) =
        download_image(&recipes, &page.url, extracted.image.as_deref(), &id).await;
    let ingredients: Vec<IngredientDraft> = extracted
        .ingredients
        .into_iter()
        .take(MAX_INGREDIENTS)
        .map(|line| IngredientDraft {
            section: None,
            ingredient: ingredient_line::parse(&clip(line, 500)),
            guide_key: None,
        })
        .collect();
    let steps: Vec<StepDraft> = extracted
        .steps
        .into_iter()
        .take(MAX_STEPS)
        .map(|step| StepDraft {
            text: clip(step.text, 4000),
            minutes: step.minutes,
            section: step.section.map(|section| clip(section, 120)),
            cue: None,
        })
        .collect();
    let source_name = extracted
        .source_name
        .or_else(|| host(&page.url))
        .map(|name| clip(name, 200));
    let label = source_name.as_ref().map(|s| clip(s.clone(), 120));
    let name = clip(extracted.name, 200);
    let description = extracted.description.map(|d| clip(d, 2000));
    let servings = extracted
        .servings
        .filter(|servings| (1..=1000).contains(servings));
    let yield_text = extracted.yield_text.map(|text| clip(text, 120));
    let category = extracted.category.map(|c| clip(c, 60));
    let course = category.as_deref().and_then(map_course).map(str::to_owned);
    let raw_cuisine = extracted.cuisine.map(|c| clip(c, 60));
    let cuisine = raw_cuisine
        .as_deref()
        .and_then(map_cuisine)
        .map(str::to_owned);
    let area = raw_cuisine;
    let source_key = sha256_hex(&final_canonical);
    let stored_image = image_path.clone();

    let draft = RecipeDraft {
        preferred_id: Some(id),
        source_id: "import".to_owned(),
        source_key,
        canonical_url: Some(final_canonical),
        raw_url: Some(page.url),
        source_name,
        label,
        name,
        description,
        image_source_url,
        image_path,
        video_url: None,
        servings,
        yield_text,
        serving_size: extracted
            .nutrition
            .as_ref()
            .and_then(|n| n.serving_size.clone())
            .map(|s| clip(s, 120)),
        total_minutes: extracted.total_minutes,
        prep_minutes: extracted.prep_minutes,
        cook_minutes: extracted.cook_minutes,
        category,
        course,
        area,
        cuisine,
        tags: extracted.tags,
        declared_nutrition: extracted.nutrition,
        ingredients,
        steps,
        private: true,
        sample: false,
        created_at_override: None,
    };

    let result = recipes
        .db
        .write(move |tx, s| {
            if let Some(saved) = check_receipt(tx, s, &request_id, &body)? {
                return Ok((saved, false));
            }
            let outcome = ingest_draft(tx, s, draft)?;
            let code = outcome.code().to_owned();
            let recipe_id = outcome.recipe_id().to_owned();
            let kept_image = outcome.kept_image();
            record_receipt(tx, s, &request_id, &body, &recipe_id, &code)?;
            let recipe = hydrate_recipe(tx, s, &recipe_id, Some(code))?
                .ok_or_else(|| vanished("the imported recipe"))?;
            let saved = match outcome {
                store::IngestOutcome::Created { .. } => Saved::Created(Box::new(recipe)),
                store::IngestOutcome::ExistingSource { .. }
                | store::IngestOutcome::MatchedContent { .. } => Saved::Existing(Box::new(recipe)),
            };
            Ok((saved, kept_image))
        })
        .await;

    let (saved, kept_image) = match result {
        Ok(pair) => pair,
        Err(error) => {
            if let Some(name) = stored_image {
                let _ = tokio::fs::remove_file(recipes.images.join(name)).await;
            }
            return Err(unavailable(error));
        }
    };
    if !kept_image && let Some(name) = stored_image {
        let _ = tokio::fs::remove_file(recipes.images.join(name)).await;
    }
    Ok(respond(saved))
}

// ---- Owner variations ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CreateVariationRequest {
    request_id: String,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default, deserialize_with = "present")]
    servings: Option<Option<u32>>,
    #[serde(default)]
    ingredients: Option<Vec<Ingredient>>,
    #[serde(default)]
    steps: Option<Vec<Step>>,
    #[serde(default)]
    tags: Option<Vec<String>>,
}

enum VariationOutcome {
    Created(Box<RecipeRecord>),
    Existing(Box<RecipeRecord>),
    Conflict,
    MissingBase,
    IdenticalContent,
}

async fn create_variation(
    State(recipes): State<Recipes>,
    Path(base_id): Path<String>,
    Json(input): Json<CreateVariationRequest>,
) -> Result<Response, Reply> {
    if !valid_request_id(&input.request_id) {
        return Err(invalid("Reload and try again."));
    }
    let label = match input.label.as_deref().map(|v| clean_text(v, 120)) {
        None => None,
        Some(Ok(val)) => val,
        Some(Err(())) => return Err(invalid("Shorten the variation label to 120 characters.")),
    };
    let name = match input.name.as_deref().map(|v| clean_text(v, 200)) {
        None => None,
        Some(Ok(Some(val))) => Some(val),
        Some(Ok(None)) => return Err(invalid("Name the recipe.")),
        Some(Err(())) => return Err(invalid("Shorten the name to 200 characters.")),
    };
    if let Some(Some(servings)) = input.servings
        && !(1..=1000).contains(&servings)
    {
        return Err(invalid("Servings must be between 1 and 1,000."));
    }
    let ingredients = input
        .ingredients
        .map(|list| {
            if list.len() > MAX_INGREDIENTS {
                return Err(invalid("Use up to 200 ingredients."));
            }
            list.into_iter().map(clean_ingredient).collect()
        })
        .transpose()?;
    let steps = input
        .steps
        .map(|list| {
            if list.len() > MAX_STEPS {
                return Err(invalid("Use up to 200 steps."));
            }
            list.into_iter().map(clean_step).collect()
        })
        .transpose()?;
    let tags = input.tags.map(clean_tags).transpose()?;

    let body = serde_json::json!({
        "baseId": &base_id,
        "label": &label,
        "name": &name,
        "servings": &input.servings,
        "ingredients": &ingredients,
        "steps": &steps,
        "tags": &tags,
    })
    .to_string();
    let request_id = input.request_id;
    let servings_override = input.servings;

    let outcome = recipes
        .db
        .write(move |tx, s| {
            if let Some(saved) = check_receipt(tx, s, &request_id, &body)? {
                return Ok(match saved {
                    Saved::Existing(r) => VariationOutcome::Existing(r),
                    Saved::Created(r) => VariationOutcome::Created(r),
                    Saved::Conflict => VariationOutcome::Conflict,
                });
            }
            let Some(base) =
                hydrate_recipe(tx, s, &base_id, None)?.filter(|recipe| recipe.deleted_at.is_none())
            else {
                return Ok(VariationOutcome::MissingBase);
            };
            let next_name = name.unwrap_or_else(|| base.name.clone());
            let next_label = label.or_else(|| Some("My way".to_owned()));
            let next_servings = servings_override.unwrap_or(base.servings);
            let next_ingredients = ingredients.unwrap_or_else(|| base.ingredients.clone());
            let next_steps = steps.unwrap_or_else(|| base.steps.clone());
            let next_tags = tags.unwrap_or_else(|| base.tags.clone());

            let fp = content_fingerprint(
                next_servings,
                base.yield_text.as_deref(),
                &next_ingredients,
                &next_steps,
            );
            if find_recipe_by_fingerprint(tx, s, &fp)?.is_some() {
                return Ok(VariationOutcome::IdenticalContent);
            }

            let new_id = uuid::Uuid::new_v4().to_string();
            let ts = now();
            let search_text = build_search_text(
                &next_name,
                next_label.as_deref(),
                base.area.as_deref(),
                base.category.as_deref(),
                &next_tags,
            );
            let row = InsertRecipe::new(
                &new_id,
                &base.dish_id,
                &next_name,
                next_tags,
                &search_text,
                &fp,
            )
            .with_derived_from_recipe_id(nullable(Some(base.id.as_str())))
            .with_label(nullable(next_label.as_deref()))
            .with_description(nullable(base.description.as_deref()))
            .with_servings(nullable(next_servings))
            .with_yield_text(nullable(base.yield_text.as_deref()))
            .with_serving_size(nullable(base.serving_size.as_deref()))
            .with_total_minutes(nullable(base.total_minutes))
            .with_prep_minutes(nullable(base.prep_minutes))
            .with_cook_minutes(nullable(base.cook_minutes))
            .with_category(nullable(base.category.as_deref()))
            .with_course(nullable(base.course.as_deref()))
            .with_area(nullable(base.area.as_deref()))
            .with_cuisine(nullable(base.cuisine.as_deref()))
            .with_private(true)
            .with_sample(false)
            .with_created_at(&ts)
            .with_updated_at(&ts);
            tx.insert(s.recipe).values([row]).execute()?;

            let src_id = uuid::Uuid::new_v4().to_string();
            let src = InsertRecipeSource::new(&src_id, &new_id, "owner", &new_id)
                .with_source_name(nullable(Some("My variation")))
                .with_created_at(&ts)
                .with_updated_at(&ts);
            tx.insert(s.recipe_source).values([src]).execute()?;

            let ing_drafts: Vec<IngredientDraft> = next_ingredients
                .into_iter()
                .map(|ingredient| IngredientDraft {
                    section: None,
                    ingredient,
                    guide_key: None,
                })
                .collect();
            let step_drafts: Vec<StepDraft> = next_steps
                .into_iter()
                .map(|step| StepDraft {
                    text: step.text,
                    section: step.section,
                    minutes: step.minutes,
                    cue: None,
                })
                .collect();
            write_recipe_children(tx, s, &new_id, &ing_drafts, &step_drafts)?;
            record_receipt(tx, s, &request_id, &body, &new_id, "created")?;

            touch(tx, s, EntityType::Recipe, &new_id)?;
            let created = hydrate_recipe(tx, s, &new_id, None)?
                .ok_or_else(|| vanished("the new recipe variation"))?;
            Ok(VariationOutcome::Created(Box::new(created)))
        })
        .await
        .map_err(unavailable)?;

    match outcome {
        VariationOutcome::Created(recipe) => {
            Ok((StatusCode::CREATED, Json(*recipe)).into_response())
        }
        VariationOutcome::Existing(recipe) => Ok(Json(*recipe).into_response()),
        VariationOutcome::Conflict => Err((
            StatusCode::CONFLICT,
            "This variation request was already sent with different changes.".into(),
        )),
        VariationOutcome::MissingBase => Err(not_found()),
        VariationOutcome::IdenticalContent => Err(invalid(
            "Change the ingredients, servings, or steps to save a new variation.",
        )),
    }
}

// ---- Edit ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Changes {
    version: u32,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default, deserialize_with = "present")]
    servings: Option<Option<u32>>,
    #[serde(default)]
    ingredients: Option<Vec<Ingredient>>,
    #[serde(default)]
    steps: Option<Vec<Step>>,
    #[serde(default)]
    tags: Option<Vec<String>>,
}

fn optional_text(
    value: Option<String>,
    max: usize,
    message: &str,
) -> Result<Option<String>, Reply> {
    value
        .as_deref()
        .map(|value| clean_text(value, max))
        .transpose()
        .map(Option::flatten)
        .map_err(|()| invalid(message))
}

/// An ingredient sent with only `line` is parsed; one with any other field is kept as sent.
fn clean_ingredient(input: Ingredient) -> Result<Ingredient, Reply> {
    let line = clean_text(&input.line, 500)
        .ok()
        .flatten()
        .ok_or_else(|| invalid("Each ingredient needs its text, up to 500 characters."))?;
    let structured = input.quantity.is_some()
        || input.quantity_max.is_some()
        || input.unit.is_some()
        || input.item.is_some()
        || input.note.is_some();
    if !structured {
        return Ok(ingredient_line::parse(&line));
    }
    let unit = match input.unit.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(unit) => Some(
            canonical_unit(unit).ok_or_else(|| invalid("Enter a unit, up to 24 characters."))?,
        ),
    };
    if let (Some(low), Some(high)) = (input.quantity, input.quantity_max)
        && high < low
    {
        return Err(invalid("A range has to end above where it starts."));
    }
    let quantity_max = match (input.quantity, input.quantity_max) {
        (Some(low), Some(high)) if high > low => Some(high),
        _ => None,
    };
    Ok(Ingredient {
        line,
        quantity: input.quantity,
        quantity_max,
        unit,
        item: optional_text(
            input.item,
            200,
            "Shorten the ingredient name to 200 characters.",
        )?,
        note: optional_text(
            input.note,
            300,
            "Shorten the ingredient note to 300 characters.",
        )?,
    })
}

fn clean_step(input: Step) -> Result<Step, Reply> {
    let text = clean_text(&input.text, 4000)
        .ok()
        .flatten()
        .ok_or_else(|| invalid("Each step needs its text, up to 4,000 characters."))?;
    if input.minutes.is_some_and(|minutes| minutes > 60 * 24 * 60) {
        return Err(invalid("Check the step's minutes."));
    }
    Ok(Step {
        text,
        minutes: input.minutes.filter(|minutes| *minutes > 0),
        section: optional_text(
            input.section,
            120,
            "Shorten the section name to 120 characters.",
        )?,
    })
}

fn clean_tags(input: Vec<String>) -> Result<Vec<String>, Reply> {
    let mut tags: Vec<String> = Vec::new();
    for tag in input {
        let Some(tag) =
            clean_text(&tag, 40).map_err(|()| invalid("Keep tags to 40 characters."))?
        else {
            continue;
        };
        if !tags.iter().any(|seen| seen.eq_ignore_ascii_case(&tag)) {
            tags.push(tag);
        }
    }
    if tags.len() > MAX_TAGS {
        return Err(invalid("Use up to 30 tags."));
    }
    Ok(tags)
}

enum Edited {
    Saved(Box<RecipeRecord>),
    Stale,
    DuplicateContent,
    ReadOnly,
    Missing,
}

/// Fails with 409 when `version` is stale, unless the recipe already holds exactly the
/// requested values (a retried request that succeeded the first time).
async fn update(
    State(recipes): State<Recipes>,
    Path(id): Path<String>,
    Json(changes): Json<Changes>,
) -> Result<Json<RecipeRecord>, Reply> {
    let label = match changes.label.as_deref().map(|v| clean_text(v, 120)) {
        None => None,
        Some(Ok(val)) => Some(val),
        Some(Err(())) => return Err(invalid("Shorten the variation label to 120 characters.")),
    };
    let name = match changes.name.as_deref().map(|name| clean_text(name, 200)) {
        None => None,
        Some(Ok(Some(name))) => Some(name),
        Some(Ok(None)) => return Err(invalid("Name the recipe.")),
        Some(Err(())) => return Err(invalid("Shorten the name to 200 characters.")),
    };
    if let Some(Some(servings)) = changes.servings
        && !(1..=1000).contains(&servings)
    {
        return Err(invalid("Servings must be between 1 and 1,000."));
    }
    let ingredients = changes
        .ingredients
        .map(|list| {
            if list.len() > MAX_INGREDIENTS {
                return Err(invalid("Use up to 200 ingredients."));
            }
            list.into_iter().map(clean_ingredient).collect()
        })
        .transpose()?;
    let steps = changes
        .steps
        .map(|list| {
            if list.len() > MAX_STEPS {
                return Err(invalid("Use up to 200 steps."));
            }
            list.into_iter().map(clean_step).collect()
        })
        .transpose()?;
    let tags = changes.tags.map(clean_tags).transpose()?;
    let version = changes.version;
    let servings = changes.servings;
    let non_servings_edit = label.is_some()
        || name.is_some()
        || ingredients.is_some()
        || steps.is_some()
        || tags.is_some();

    let edited = recipes
        .db
        .write(move |tx, s| {
            let Some(current) =
                hydrate_recipe(tx, s, &id, None)?.filter(|recipe| recipe.deleted_at.is_none())
            else {
                return Ok(Edited::Missing);
            };
            let sources = find_recipe_sources(tx, s, &id)?;
            let library_only = is_library_only_sources(&sources);
            if library_only && non_servings_edit {
                return Ok(Edited::ReadOnly);
            }

            // What a recipe doesn't say stays the owner's word, whoever's recipe it is.
            let owners_word = servings.is_some() && !non_servings_edit;
            if library_only || (owners_word && current.source_servings.is_none()) {
                let next_servings_owner = servings.unwrap_or(current.servings_owner);
                if next_servings_owner == current.servings_owner {
                    return Ok(Edited::Saved(Box::new(current)));
                }
                if current.version != version {
                    return Ok(Edited::Stale);
                }
                tx.update(s.recipe)
                    .set(
                        UpdateRecipe::default()
                            .with_servings_owner(set_nullable(next_servings_owner))
                            .with_version(current.version + 1)
                            .with_updated_at(now()),
                    )
                    .r#where(eq(s.recipe.id, &id))
                    .execute()?;
                touch(tx, s, EntityType::Recipe, &id)?;
                let updated = hydrate_recipe(tx, s, &id, None)?
                    .ok_or_else(|| vanished("the edited recipe"))?;
                return Ok(Edited::Saved(Box::new(updated)));
            }

            let next_label = label.unwrap_or_else(|| current.variation_label.clone());
            let next_name = name.unwrap_or_else(|| current.name.clone());
            let next_servings = servings.unwrap_or(current.servings);
            let next_ingredients = ingredients.unwrap_or_else(|| current.ingredients.clone());
            let next_steps = steps.unwrap_or_else(|| current.steps.clone());
            let next_tags = tags.unwrap_or_else(|| current.tags.clone());

            let unchanged = next_label == current.variation_label
                && next_name == current.name
                && next_servings == current.servings
                && next_ingredients == current.ingredients
                && next_steps == current.steps
                && next_tags == current.tags;
            if unchanged {
                return Ok(Edited::Saved(Box::new(current)));
            }
            if current.version != version {
                return Ok(Edited::Stale);
            }

            let next_fp = content_fingerprint(
                next_servings,
                current.yield_text.as_deref(),
                &next_ingredients,
                &next_steps,
            );
            if let Some(conflict) = find_recipe_by_fingerprint(tx, s, &next_fp)?
                && conflict.id != id
            {
                return Ok(Edited::DuplicateContent);
            }

            let next_search_text = build_search_text(
                &next_name,
                next_label.as_deref(),
                current.area.as_deref(),
                current.category.as_deref(),
                &next_tags,
            );

            tx.update(s.recipe)
                .set(
                    UpdateRecipe::default()
                        .with_label(set_nullable(next_label.as_deref()))
                        .with_name(next_name)
                        .with_servings(set_nullable(next_servings))
                        .with_servings_owner(set_nullable::<u32, _, _, _>(None))
                        .with_tags(next_tags)
                        .with_search_text(next_search_text)
                        .with_content_fingerprint(next_fp)
                        .with_version(current.version + 1)
                        .with_updated_at(now()),
                )
                .r#where(eq(s.recipe.id, &id))
                .execute()?;

            let ing_drafts: Vec<IngredientDraft> = next_ingredients
                .into_iter()
                .map(|ingredient| IngredientDraft {
                    section: None,
                    ingredient,
                    guide_key: None,
                })
                .collect();
            let step_drafts: Vec<StepDraft> = next_steps
                .into_iter()
                .map(|step| StepDraft {
                    text: step.text,
                    section: step.section,
                    minutes: step.minutes,
                    cue: None,
                })
                .collect();
            write_recipe_children(tx, s, &id, &ing_drafts, &step_drafts)?;
            touch(tx, s, EntityType::Recipe, &id)?;

            let recipe =
                hydrate_recipe(tx, s, &id, None)?.ok_or_else(|| vanished("the edited recipe"))?;
            Ok(Edited::Saved(Box::new(recipe)))
        })
        .await
        .map_err(unavailable)?;

    match edited {
        Edited::Saved(recipe) => Ok(Json(*recipe)),
        Edited::Stale => Err((
            StatusCode::CONFLICT,
            "This recipe changed since you opened it. Reload and try again.".into(),
        )),
        Edited::DuplicateContent => Err((
            StatusCode::CONFLICT,
            "Another recipe variation already has those exact ingredients, servings, and steps."
                .into(),
        )),
        Edited::ReadOnly => Err(read_only()),
        Edited::Missing => Err(not_found()),
    }
}

// ---- Remove ----

enum DeleteOutcome {
    Done,
    ReadOnly,
    Missing,
}

async fn set_deleted(recipes: Recipes, id: String, deleted: bool) -> Result<StatusCode, Reply> {
    let outcome = recipes
        .db
        .write(move |tx, s| {
            let Some(recipe) = find_recipe_row(tx, s, &id)? else {
                return Ok(DeleteOutcome::Missing);
            };
            let sources = find_recipe_sources(tx, s, &id)?;
            if is_built_in_sources(&sources) {
                return Ok(DeleteOutcome::ReadOnly);
            }
            // Removing again keeps the first removal time.
            let deleted_at = deleted.then(|| recipe.deleted_at.unwrap_or_else(now));
            tx.update(s.recipe)
                .set(
                    UpdateRecipe::default()
                        .with_deleted_at(set_nullable(deleted_at))
                        .with_updated_at(now()),
                )
                .r#where(eq(s.recipe.id, &id))
                .execute()?;
            touch(tx, s, EntityType::Recipe, &id)?;
            Ok(DeleteOutcome::Done)
        })
        .await
        .map_err(unavailable)?;
    match outcome {
        DeleteOutcome::Done => Ok(StatusCode::NO_CONTENT),
        DeleteOutcome::ReadOnly => Err(read_only()),
        DeleteOutcome::Missing => Err(not_found()),
    }
}

async fn remove(
    State(recipes): State<Recipes>,
    Path(id): Path<String>,
) -> Result<StatusCode, Reply> {
    set_deleted(recipes, id, true).await
}

async fn restore(
    State(recipes): State<Recipes>,
    Path(id): Path<String>,
) -> Result<StatusCode, Reply> {
    set_deleted(recipes, id, false).await
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashMap,
        sync::{
            Mutex,
            atomic::{AtomicUsize, Ordering},
        },
    };

    use futures_util::future::BoxFuture;
    use serde_json::{Value, json};

    use super::fetch::Page;
    use super::*;
    use crate::foods::tests::temp_db;

    const SOUP: &str = include_str!("../tests/fixtures/recipes/simple.html");
    const NONE: &str = include_str!("../tests/fixtures/recipes/no-recipe.html");
    const JPEG: &[u8] = b"\xFF\xD8\xFF\xE0 fake jpeg";

    /// Content type, body, and optional final URL (after redirects), or an HTTP status (0 for blocked).
    type Answer = Result<(String, Vec<u8>, Option<String>), u16>;

    #[derive(Clone, Default)]
    struct Fake {
        pages: Arc<Mutex<HashMap<String, Answer>>>,
        calls: Arc<AtomicUsize>,
    }

    impl Fake {
        fn page(&self, url: &str, content_type: &str, body: &[u8]) {
            self.pages
                .lock()
                .unwrap()
                .insert(url.into(), Ok((content_type.into(), body.to_vec(), None)));
        }

        fn redirect(&self, url: &str, final_url: &str, content_type: &str, body: &[u8]) {
            self.pages.lock().unwrap().insert(
                url.into(),
                Ok((
                    content_type.into(),
                    body.to_vec(),
                    Some(final_url.to_owned()),
                )),
            );
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    impl PageFetcher for Fake {
        fn get(&self, url: String, _max: u64) -> BoxFuture<'static, Result<Page, FetchError>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let answer = self.pages.lock().unwrap().get(&url).cloned();
            Box::pin(async move {
                match answer {
                    Some(Ok((content_type, body, final_url))) => Ok(Page {
                        url: final_url.unwrap_or(url),
                        content_type: Some(content_type),
                        body,
                    }),
                    Some(Err(0)) => Err(FetchError::Blocked),
                    Some(Err(status)) => Err(FetchError::Status(status)),
                    None => Err(FetchError::Unreachable("offline".into())),
                }
            })
        }
    }

    struct Setup {
        recipes: Recipes,
        fake: Fake,
        db_path: PathBuf,
        images: PathBuf,
    }

    impl Drop for Setup {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.db_path);
            let _ = std::fs::remove_dir_all(&self.images);
        }
    }

    fn setup(name: &str) -> Setup {
        let (db, db_path) = temp_db(name);
        let images = std::env::temp_dir().join(format!(
            "coach-{name}-images-{}-{}",
            std::process::id(),
            jiff::Timestamp::now().as_nanosecond()
        ));
        let fake = Fake::default();
        Setup {
            recipes: Recipes::new(db, images.clone(), fake.clone()).unwrap(),
            fake,
            db_path,
            images,
        }
    }

    fn recipe_html(
        name: &str,
        publisher: &str,
        servings: &str,
        ingredients: &[&str],
        steps: &[&str],
    ) -> Vec<u8> {
        let step_objs: Vec<Value> = steps
            .iter()
            .map(|text| json!({"@type": "HowToStep", "text": text}))
            .collect();
        let ld = json!({
            "@context": "https://schema.org",
            "@type": "Recipe",
            "name": name,
            "publisher": {"@type": "Organization", "name": publisher},
            "recipeYield": servings,
            "recipeIngredient": ingredients,
            "recipeInstructions": step_objs
        });
        format!(
            r#"<!doctype html><html><head><script type="application/ld+json">{ld}</script></head><body></body></html>"#
        )
        .into_bytes()
    }

    async fn body(response: Response) -> (StatusCode, Value) {
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into())),
        )
    }

    fn reply<T: IntoResponse>(result: Result<T, Reply>) -> Response {
        match result {
            Ok(value) => value.into_response(),
            Err(reply) => reply.into_response(),
        }
    }

    async fn post_import(recipes: &Recipes, request_id: &str, url: &str) -> (StatusCode, Value) {
        let input = json!({"requestId": request_id, "url": url});
        body(reply(
            import(
                State(recipes.clone()),
                Json(serde_json::from_value(input).unwrap()),
            )
            .await,
        ))
        .await
    }

    async fn post_variation(recipes: &Recipes, base_id: &str, input: Value) -> (StatusCode, Value) {
        body(reply(
            create_variation(
                State(recipes.clone()),
                Path(base_id.to_owned()),
                Json(serde_json::from_value(input).unwrap()),
            )
            .await,
        ))
        .await
    }

    async fn get_one(recipes: &Recipes, id: &str) -> (StatusCode, Value) {
        body(reply(
            detail(State(recipes.clone()), Path(id.to_owned())).await,
        ))
        .await
    }

    async fn patch(recipes: &Recipes, id: &str, input: Value) -> (StatusCode, Value) {
        body(reply(
            update(
                State(recipes.clone()),
                Path(id.to_owned()),
                Json(serde_json::from_value(input).unwrap()),
            )
            .await,
        ))
        .await
    }

    async fn listed(recipes: &Recipes, q: Option<&str>, tag: Option<&str>, deleted: bool) -> Value {
        let query = ListQuery {
            q: q.map(str::to_owned),
            tag: tag.map(str::to_owned),
            source: None,
            course: None,
            cuisine: None,
            include_deleted: deleted,
        };
        body(reply(list(State(recipes.clone()), Query(query)).await))
            .await
            .1
    }

    async fn list_pending_merges(recipes: &Recipes) -> Value {
        body(reply(
            merge_suggestions_list(
                State(recipes.clone()),
                Query(MergeListQuery { status: None }),
            )
            .await,
        ))
        .await
        .1
    }

    fn ids(rows: &Value) -> Vec<&str> {
        rows.as_array()
            .unwrap()
            .iter()
            .map(|row| row["id"].as_str().unwrap())
            .collect()
    }

    #[tokio::test]
    async fn importing_saves_a_private_recipe_with_its_photo_and_retries_are_safe() {
        let setup = setup("recipes-import");
        let (recipes, fake) = (&setup.recipes, &setup.fake);
        fake.page(
            "https://cook.example/soup",
            "text/html; charset=utf-8",
            SOUP.as_bytes(),
        );
        fake.page(
            "https://cook.example/images/lentil-soup.jpg",
            "image/jpeg",
            JPEG,
        );

        let (status, recipe) =
            post_import(recipes, "import-0001", " https://cook.example/soup ").await;
        assert_eq!(status, StatusCode::CREATED, "{recipe}");
        assert_eq!(recipe["name"], "Weeknight Tomato Lentil Soup");
        assert_eq!(recipe["builtIn"], false);
        assert_eq!(recipe["private"], true);
        assert_eq!(recipe["sample"], false);
        assert_eq!(recipe["version"], 1);
        assert_eq!(recipe["sourceUrl"], "https://cook.example/soup");
        assert_eq!(recipe["sourceName"], "Test Kitchen Notes");
        assert_eq!(recipe["servings"], 4);
        assert_eq!(recipe["totalMinutes"], 40);
        assert_eq!(recipe["cuisine"], "mediterranean");
        assert_eq!(recipe["course"], "side");
        assert_eq!(recipe["importOutcome"], "created");
        assert_eq!(
            recipe["tags"],
            json!(["Mediterranean", "Soup", "vegan", "weeknight"])
        );
        assert_eq!(
            recipe["ingredients"][0],
            json!({"line": "1 cup red lentils", "quantity": 1.0, "quantityMax": null,
                   "unit": "cup", "item": "red lentils", "note": null})
        );
        assert_eq!(
            recipe["ingredients"][5],
            json!({"line": "Salt & pepper, to taste", "quantity": null, "quantityMax": null,
                   "unit": null, "item": null, "note": null}),
            "unparsed lines stay whole"
        );
        assert_eq!(
            recipe["steps"][2]["text"],
            "Simmer until the lentils are soft."
        );
        assert_eq!(recipe["nutritionFromPage"]["source"], "page");
        assert_eq!(recipe["nutritionFromPage"]["perServing"]["kcal"], 310.0);
        assert!(recipe["nutritionFromPage"]["perServing"]["fiberG"].is_null());
        let id = recipe["id"].as_str().unwrap().to_owned();
        assert_eq!(recipe["imageUrl"], format!("/v1/recipes/{id}/image"));
        assert_eq!(
            recipe["imageSourceUrl"],
            "https://cook.example/images/lentil-soup.jpg"
        );
        assert_eq!(
            std::fs::read(setup.images.join(format!("{id}.jpg"))).unwrap(),
            JPEG
        );
        assert_eq!(fake.calls(), 2);

        let photo = image(State(recipes.clone()), Path(id.clone()))
            .await
            .unwrap();
        assert_eq!(photo.headers()[header::CONTENT_TYPE], "image/jpeg");
        assert_eq!(
            axum::body::to_bytes(photo.into_body(), usize::MAX)
                .await
                .unwrap(),
            JPEG
        );

        let (status, retry) =
            post_import(recipes, "import-0001", "https://cook.example/soup").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(retry["id"], recipe["id"]);
        assert_eq!(fake.calls(), 2, "a retry doesn't fetch again");
        let (status, _) = post_import(recipes, "import-0001", "https://cook.example/other").await;
        assert_eq!(status, StatusCode::CONFLICT);

        // A distinct recipe with a non-JPEG/PNG/WebP photo skips the image and still saves.
        let modified_soup = SOUP
            .replace("/images/lentil-soup.jpg", "/x.svg")
            .replace("1 cup red lentils", "2 cups red lentils");
        fake.page(
            "https://cook.example/soup2",
            "text/html",
            modified_soup.as_bytes(),
        );
        fake.page(
            "https://cook.example/x.svg",
            "image/svg+xml",
            b"<svg></svg>",
        );
        let (status, plain) =
            post_import(recipes, "import-0002", "https://cook.example/soup2").await;
        assert_eq!(status, StatusCode::CREATED);
        assert!(plain["imageUrl"].is_null());
        assert_eq!(plain["imageSourceUrl"], "https://cook.example/x.svg");
        let (status, _) = body(reply(
            image(
                State(recipes.clone()),
                Path(plain["id"].as_str().unwrap().into()),
            )
            .await,
        ))
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn repeat_url_variants_and_redirects_are_idempotent_without_duplicating() {
        let setup = setup("recipes-repeat-url");
        let (recipes, fake) = (&setup.recipes, &setup.fake);
        fake.page("https://cook.example/soup", "text/html", SOUP.as_bytes());
        fake.redirect(
            "https://short.example/s",
            "https://www.cook.example/soup/?utm_medium=social",
            "text/html",
            SOUP.as_bytes(),
        );

        let (status, first) =
            post_import(recipes, "repeat-0001", "https://cook.example/soup").await;
        assert_eq!(status, StatusCode::CREATED);
        let calls_after_first = fake.calls();

        // Tracking parameters, www., default port, trailing slash and fragment resolve to the
        // same canonical URL BEFORE any network request is made.
        let (status, again) = post_import(
            recipes,
            "repeat-0002",
            "https://WWW.Cook.Example:443/soup/?utm_source=ig&fbclid=xyz#recipe",
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{again}");
        assert_eq!(again["id"], first["id"]);
        assert_eq!(again["importOutcome"], "existingSource");
        assert_eq!(
            fake.calls(),
            calls_after_first,
            "repeat canonical URL never hits the network"
        );
        assert_eq!(again["sources"].as_array().unwrap().len(), 1);

        // Retrying the repeat requestId is also idempotent (200), and conflicting body is 409.
        let (status, again_retry) = post_import(
            recipes,
            "repeat-0002",
            "https://WWW.Cook.Example:443/soup/?utm_source=ig&fbclid=xyz#recipe",
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(again_retry["id"], first["id"]);
        let (status, _) = post_import(recipes, "repeat-0002", "https://cook.example/other").await;
        assert_eq!(status, StatusCode::CONFLICT);

        // A shortlink that redirects to the same canonical URL also resolves idempotently.
        let (status, redirected) =
            post_import(recipes, "repeat-0003", "https://short.example/s").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(redirected["id"], first["id"]);
        assert_eq!(redirected["importOutcome"], "existingSource");
        assert_eq!(
            ids(&listed(recipes, None, None, false).await).len(),
            4,
            "3 catalog + 1 imported variation"
        );
    }

    #[tokio::test]
    async fn cross_source_exact_content_dedupes_variation_and_preserves_both_attributions() {
        let setup = setup("recipes-cross-source");
        let (recipes, fake) = (&setup.recipes, &setup.fake);

        let page_a = recipe_html(
            "Weeknight Chicken Adobo",
            "Site Alpha",
            "4 servings",
            &[
                "1 lb chicken thighs",
                "1 yellow onion, diced",
                "1/2 tsp kosher salt",
                "3 cloves garlic, minced",
            ],
            &[
                "Step 1: Brown the chicken in a skillet.",
                "Step 2: Add onion, garlic and salt, then simmer 25 minutes.",
            ],
        );
        // Second site publishes the exact same variation with a different SEO title,
        // equivalent mass/volume units (16 oz == 1 lb, 0.5 teaspoons == 1/2 tsp) and "1." markers.
        let page_b = recipe_html(
            "Best Easy Classic Chicken Adobo Recipe",
            "Site Beta",
            "Serves 4",
            &[
                "16 oz chicken thighs",
                "1 yellow onion, diced",
                "0.5 teaspoons kosher salt",
                "3 cloves garlic, minced",
            ],
            &[
                "1. Brown the chicken in a skillet.",
                "2. Add onion, garlic and salt, then simmer 25 minutes.",
            ],
        );

        fake.page("https://alpha.example/adobo", "text/html", &page_a);
        fake.page("https://beta.example/adobo", "text/html", &page_b);

        let (status_a, first) =
            post_import(recipes, "cross-0001", "https://alpha.example/adobo").await;
        assert_eq!(status_a, StatusCode::CREATED);

        let (status_b, second) =
            post_import(recipes, "cross-0002", "https://beta.example/adobo").await;
        assert_eq!(status_b, StatusCode::OK, "{second}");
        assert_eq!(
            second["id"], first["id"],
            "exact content match reuses the existing variation"
        );
        assert_eq!(second["importOutcome"], "matchedContent");
        let sources = second["sources"].as_array().unwrap();
        assert_eq!(
            sources.len(),
            2,
            "both source attributions are retained on the shared variation"
        );
        assert_eq!(sources[0]["sourceName"], "Site Alpha");
        assert_eq!(sources[0]["canonicalUrl"], "https://alpha.example/adobo");
        assert_eq!(sources[1]["sourceName"], "Site Beta");
        assert_eq!(sources[1]["canonicalUrl"], "https://beta.example/adobo");

        // No duplicate recipe row was created.
        assert_eq!(ids(&listed(recipes, None, None, false).await).len(), 4);
    }

    #[tokio::test]
    async fn different_quantities_prep_or_methods_stay_separate_variations_under_same_dish() {
        let setup = setup("recipes-variations");
        let (recipes, fake) = (&setup.recipes, &setup.fake);

        let base_html = recipe_html(
            "Tomato Lentil Soup",
            "Kitchen One",
            "4 servings",
            &[
                "1 cup red lentils",
                "1 can crushed tomatoes",
                "1 yellow onion, diced",
                "3 cloves garlic, minced",
                "1 tsp ground cumin",
            ],
            &[
                "Soften the onion and garlic.",
                "Add lentils, tomatoes, cumin and water, then simmer 25 minutes.",
            ],
        );
        // Same dish name & core ingredients, but double the lentils and sliced onion.
        let hearty_html = recipe_html(
            "Easy Classic Tomato Lentil Soup",
            "Kitchen Two",
            "4 servings",
            &[
                "2 cups red lentils",
                "1 can crushed tomatoes",
                "1 yellow onion, sliced",
                "3 cloves garlic, minced",
                "1 tsp ground cumin",
            ],
            &[
                "Soften the onion and garlic.",
                "Add lentils, tomatoes, cumin and water, then simmer 25 minutes.",
            ],
        );
        // Same amounts & ingredients, different cooking method (pressure cooker).
        let pressure_html = recipe_html(
            "Weeknight Tomato Lentil Soup",
            "Kitchen Three",
            "4 servings",
            &[
                "1 cup red lentils",
                "1 can crushed tomatoes",
                "1 yellow onion, diced",
                "3 cloves garlic, minced",
                "1 tsp ground cumin",
            ],
            &[
                "Combine all ingredients in a pressure cooker.",
                "Cook on high pressure for 10 minutes and natural release.",
            ],
        );

        fake.page("https://one.example/soup", "text/html", &base_html);
        fake.page("https://two.example/soup", "text/html", &hearty_html);
        fake.page("https://three.example/soup", "text/html", &pressure_html);

        let (s1, v1) = post_import(recipes, "var-0001", "https://one.example/soup").await;
        let (s2, v2) = post_import(recipes, "var-0002", "https://two.example/soup").await;
        let (s3, v3) = post_import(recipes, "var-0003", "https://three.example/soup").await;
        assert_eq!(
            (s1, s2, s3),
            (
                StatusCode::CREATED,
                StatusCode::CREATED,
                StatusCode::CREATED
            )
        );

        // All three are distinct variations grouped under ONE dish.
        assert_ne!(v1["id"], v2["id"]);
        assert_ne!(v1["id"], v3["id"]);
        assert_ne!(v2["id"], v3["id"]);
        assert_eq!(v1["dishId"], v2["dishId"]);
        assert_eq!(v1["dishId"], v3["dishId"]);
        assert_eq!(v3["variations"].as_array().unwrap().len(), 3);
        assert!(v3["mergeSuggestions"].as_array().unwrap().is_empty());

        // Each variation preserves its exact own quantities, prep notes, and steps.
        assert_eq!(v1["ingredients"][0]["quantity"], 1.0);
        assert_eq!(v1["ingredients"][2]["note"], "diced");
        assert_eq!(v2["ingredients"][0]["quantity"], 2.0);
        assert_eq!(v2["ingredients"][2]["note"], "sliced");
        assert!(
            v3["steps"][0]["text"]
                .as_str()
                .unwrap()
                .contains("pressure cooker")
        );

        // Owner forks their own variation from v1 under the same dish.
        let (sf, forked) = post_variation(
            recipes,
            v1["id"].as_str().unwrap(),
            json!({
                "requestId": "fork-0001",
                "label": "Spicier",
                "ingredients": [
                    {"line": "1 cup red lentils"},
                    {"line": "1 can crushed tomatoes"},
                    {"line": "1 yellow onion, diced"},
                    {"line": "3 cloves garlic, minced"},
                    {"line": "2 tsp ground cumin"},
                    {"line": "1/2 tsp cayenne pepper"}
                ]
            }),
        )
        .await;
        assert_eq!(sf, StatusCode::CREATED, "{forked}");
        assert_eq!(forked["dishId"], v1["dishId"]);
        assert_eq!(forked["derivedFromRecipeId"], v1["id"]);
        assert_eq!(forked["variationLabel"], "Spicier");
        assert_eq!(forked["variations"].as_array().unwrap().len(), 4);

        // Retry of fork requestId returns 200; identical content without changes returns 422.
        let (sf_retry, forked_retry) = post_variation(
            recipes,
            v1["id"].as_str().unwrap(),
            json!({
                "requestId": "fork-0001",
                "label": "Spicier",
                "ingredients": [
                    {"line": "1 cup red lentils"},
                    {"line": "1 can crushed tomatoes"},
                    {"line": "1 yellow onion, diced"},
                    {"line": "3 cloves garlic, minced"},
                    {"line": "2 tsp ground cumin"},
                    {"line": "1/2 tsp cayenne pepper"}
                ]
            }),
        )
        .await;
        assert_eq!(sf_retry, StatusCode::OK);
        assert_eq!(forked_retry["id"], forked["id"]);

        let (sf_same, _) = post_variation(
            recipes,
            v1["id"].as_str().unwrap(),
            json!({"requestId": "fork-0002", "label": "No changes"}),
        )
        .await;
        assert_eq!(sf_same, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn ambiguous_grouping_records_merge_suggestion_and_honors_accept_and_reject() {
        let setup = setup("recipes-ambiguous");
        let (recipes, fake) = (&setup.recipes, &setup.fake);

        // 1. First dish: Tomato Lentil Soup (red lentils + tomatoes + onion + garlic + cumin).
        let red_soup = recipe_html(
            "Tomato Lentil Soup",
            "Kitchen A",
            "4 servings",
            &[
                "1 cup red lentils",
                "1 can crushed tomatoes",
                "1 yellow onion, diced",
                "3 cloves garlic, minced",
                "1 tsp ground cumin",
            ],
            &["Simmer red lentils with tomatoes, onion, garlic and cumin."],
        );
        // 2. Same dish name, completely different ingredients -> AMBIGUOUS, NOT auto-merged!
        let bacon_soup = recipe_html(
            "Tomato Lentil Soup",
            "Kitchen B",
            "4 servings",
            &[
                "1 cup green lentils",
                "4 slices smoked bacon",
                "2 cups curly kale",
                "2 russet potatoes, cubed",
            ],
            &["Crisp the bacon, then simmer green lentils with potatoes and kale."],
        );
        // 3. Different dish name, same core ingredients as dish 1 -> AMBIGUOUS, NOT auto-merged!
        let dal_stew = recipe_html(
            "Mediterranean Dal Stew",
            "Kitchen C",
            "4 servings",
            &[
                "1 cup red lentils",
                "1 can crushed tomatoes",
                "1 yellow onion, sliced",
                "4 cloves garlic, crushed",
                "2 tsp ground cumin",
            ],
            &["Stew red lentils slowly with crushed tomatoes and cumin."],
        );
        // 4. Another take on Bacon Lentil Soup (same core as dish 2) after rejection.
        let bacon_soup_2 = recipe_html(
            "Classic Tomato Lentil Soup",
            "Kitchen D",
            "6 servings",
            &[
                "2 cups green lentils",
                "6 slices smoked bacon",
                "3 cups curly kale",
                "3 russet potatoes, cubed",
            ],
            &["Render bacon and simmer with green lentils, kale and potatoes."],
        );
        // 5. Another take named "Mediterranean Dal Stew" after accept (alias should auto-group!).
        let dal_stew_2 = recipe_html(
            "Easy Mediterranean Dal Stew",
            "Kitchen E",
            "6 servings",
            &[
                "2 cups red lentils",
                "2 cans crushed tomatoes",
                "1 yellow onion, diced",
                "3 cloves garlic, minced",
                "1 tbsp ground cumin",
            ],
            &["Cook lentils and tomatoes with extra cumin."],
        );

        fake.page("https://a.example/red", "text/html", &red_soup);
        fake.page("https://b.example/bacon", "text/html", &bacon_soup);
        fake.page("https://c.example/dal", "text/html", &dal_stew);
        fake.page("https://d.example/bacon2", "text/html", &bacon_soup_2);
        fake.page("https://e.example/dal2", "text/html", &dal_stew_2);

        let (_, v_red) = post_import(recipes, "amb-0001", "https://a.example/red").await;
        let (_, v_bacon) = post_import(recipes, "amb-0002", "https://b.example/bacon").await;

        assert_ne!(
            v_red["dishId"], v_bacon["dishId"],
            "ambiguous same-name divergent recipe must NOT be auto-merged"
        );
        let pending = list_pending_merges(recipes).await;
        let items = pending["items"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        let reject_id = items[0]["id"].as_str().unwrap().to_owned();
        assert_eq!(items[0]["nameMatch"], true);

        // Reject the merge between red lentil soup and bacon lentil soup.
        let (sr, rejected) = body(reply(
            merge_suggestion_reject(
                State(recipes.clone()),
                Path(reject_id.clone()),
                Json(VersionBody { version: 1 }),
            )
            .await,
        ))
        .await;
        assert_eq!(sr, StatusCode::OK, "{rejected}");
        assert_eq!(rejected["status"], "rejected");

        // Retry of reject is idempotent (200).
        let (sr_retry, _) = body(reply(
            merge_suggestion_reject(
                State(recipes.clone()),
                Path(reject_id),
                Json(VersionBody { version: 1 }),
            )
            .await,
        ))
        .await;
        assert_eq!(sr_retry, StatusCode::OK);

        // Importing another bacon lentil soup attaches to the bacon dish cleanly without
        // re-suggesting a merge with red lentil soup.
        let (_, v_bacon_2) = post_import(recipes, "amb-0004", "https://d.example/bacon2").await;
        assert_eq!(v_bacon_2["dishId"], v_bacon["dishId"]);
        assert!(
            list_pending_merges(recipes).await["items"]
                .as_array()
                .unwrap()
                .is_empty()
        );

        // Now import different-name, high-overlap "Mediterranean Dal Stew" -> provisional dish + pending merge.
        let (_, v_dal) = post_import(recipes, "amb-0003", "https://c.example/dal").await;
        assert_ne!(v_dal["dishId"], v_red["dishId"]);
        let pending2 = list_pending_merges(recipes).await;
        let items2 = pending2["items"].as_array().unwrap();
        assert_eq!(items2.len(), 1);
        let accept_id = items2[0]["id"].as_str().unwrap().to_owned();

        // Accept merge -> both variations now share one dish and alias is recorded.
        let red_dish_id = v_red["dishId"].as_str().unwrap().to_owned();
        let (sa, merged_dish) = body(reply(
            merge_suggestion_accept(
                State(recipes.clone()),
                Path(accept_id.clone()),
                Json(AcceptMergeBody {
                    version: 1,
                    target_dish_id: Some(red_dish_id.clone()),
                }),
            )
            .await,
        ))
        .await;
        assert_eq!(sa, StatusCode::OK, "{merged_dish}");
        assert_eq!(merged_dish["id"], v_red["dishId"]);
        assert_eq!(merged_dish["variationCount"], 2);
        assert_eq!(merged_dish["aliases"], json!(["mediterranean dal stew"]));

        // Retry of accept is idempotent (200).
        let (sa_retry, retry_dish) = body(reply(
            merge_suggestion_accept(
                State(recipes.clone()),
                Path(accept_id),
                Json(AcceptMergeBody {
                    version: 1,
                    target_dish_id: Some(red_dish_id),
                }),
            )
            .await,
        ))
        .await;
        assert_eq!(sa_retry, StatusCode::OK);
        assert_eq!(retry_dish["id"], v_red["dishId"]);

        // Future import named "Easy Mediterranean Dal Stew" now auto-groups into the merged dish via alias!
        let (s5, v_dal_2) = post_import(recipes, "amb-0005", "https://e.example/dal2").await;
        assert_eq!(s5, StatusCode::CREATED);
        assert_eq!(v_dal_2["dishId"], v_red["dishId"]);
        assert_eq!(v_dal_2["variations"].as_array().unwrap().len(), 3);
    }

    #[tokio::test]
    async fn pages_without_a_recipe_and_private_addresses_are_refused() {
        let setup = setup("recipes-refused");
        let (recipes, fake) = (&setup.recipes, &setup.fake);
        fake.page("https://news.example/tips", "text/html", NONE.as_bytes());
        let (status, message) =
            post_import(recipes, "import-0001", "https://news.example/tips").await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(
            message.as_str().unwrap().contains("No recipe found"),
            "{message}"
        );

        for blocked in [
            "http://127.0.0.1:4330/",
            "http://localhost/",
            "http://192.168.0.2/r",
            "http://[::1]/",
        ] {
            let (status, message) = post_import(recipes, "import-0002", blocked).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{blocked}");
            assert!(message.as_str().unwrap().contains("public web pages"));
        }
        assert_eq!(fake.calls(), 1, "blocked links are never requested");

        // A public name that resolves (or redirects) to a private address.
        fake.pages
            .lock()
            .unwrap()
            .insert("https://rebind.example/".into(), Err(0));
        let (status, _) = post_import(recipes, "import-0003", "https://rebind.example/").await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

        for bad in ["file:///etc/passwd", "not a url", "ftp://x.example/"] {
            assert_eq!(
                post_import(recipes, "import-0004", bad).await.0,
                StatusCode::UNPROCESSABLE_ENTITY
            );
        }
        assert_eq!(
            post_import(recipes, "short", "https://news.example/tips")
                .await
                .0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        fake.page("https://cook.example/photo.jpg", "image/jpeg", JPEG);
        assert_eq!(
            post_import(recipes, "import-0005", "https://cook.example/photo.jpg")
                .await
                .0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        fake.pages
            .lock()
            .unwrap()
            .insert("https://gone.example/".into(), Err(404));
        assert_eq!(
            post_import(recipes, "import-0006", "https://gone.example/")
                .await
                .0,
            StatusCode::BAD_GATEWAY
        );
        assert_eq!(
            post_import(recipes, "import-0007", "https://offline.example/")
                .await
                .0,
            StatusCode::BAD_GATEWAY
        );
        assert_eq!(
            ids(&listed(recipes, None, None, true).await).len(),
            3,
            "only built-ins"
        );
    }

    #[tokio::test]
    async fn the_library_lists_built_ins_and_imports_and_built_ins_are_read_only() {
        let setup = setup("recipes-library");
        let (recipes, fake) = (&setup.recipes, &setup.fake);
        fake.page("https://cook.example/soup", "text/html", SOUP.as_bytes());
        let (_, soup) = post_import(recipes, "import-0001", "https://cook.example/soup").await;
        assert!(soup["imageUrl"].is_null(), "the photo was offline");

        let all = listed(recipes, None, None, false).await;
        assert_eq!(
            ids(&all),
            [
                "pollo-guisado",
                "chicken-rice-skillet",
                "chickpea-shakshuka",
                soup["id"].as_str().unwrap()
            ]
        );
        assert_eq!(all[0]["builtIn"], true);
        assert_eq!(all[0]["private"], false);
        assert_eq!(all[0]["cuisine"], "dominican");
        assert_eq!(all[3]["builtIn"], false);
        assert_eq!(all[3]["ingredientCount"], 6);
        assert!(all[3].get("ingredients").is_none(), "rows are compact");
        assert_eq!(
            ids(&listed(recipes, Some("LENTIL"), None, false).await),
            [soup["id"].as_str().unwrap()]
        );
        assert_eq!(
            ids(&listed(recipes, Some("chick"), None, false).await),
            ["chicken-rice-skillet", "chickpea-shakshuka"]
        );
        assert_eq!(
            ids(&listed(recipes, None, Some("Vegan"), false).await).len(),
            1
        );
        assert_eq!(
            ids(&listed(recipes, None, Some("mediterranean"), false).await).len(),
            1
        );
        assert!(ids(&listed(recipes, None, Some("soup2"), false).await).is_empty());

        let (status, pollo) = get_one(recipes, "pollo-guisado").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(pollo["builtIn"], true);
        assert_eq!(pollo["version"], 1);
        assert_eq!(
            pollo["ingredients"][1]["line"],
            "190 g Long-grain white rice"
        );
        assert_eq!(pollo["ingredients"][1]["unit"], "g");
        assert_eq!(pollo["ingredients"][3]["line"], "1 Yellow onion");
        assert!(pollo["ingredients"][3]["unit"].is_null());
        assert_eq!(pollo["steps"][1]["section"], "Cook");
        assert_eq!(pollo["steps"][1]["minutes"], 8);
        assert_eq!(
            patch(recipes, "pollo-guisado", json!({"version": 1, "name": "X"}))
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        // Servings-only edit on a library recipe updates servings_owner cleanly.
        let (status, scaled) = patch(
            recipes,
            "pollo-guisado",
            json!({"version": 1, "servings": 6}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(scaled["servings"], 6);
        assert_eq!(
            remove(State(recipes.clone()), Path("pollo-guisado".into()))
                .await
                .unwrap_err()
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(get_one(recipes, "nope").await.0, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn edits_need_the_current_version_and_removed_recipes_can_be_restored() {
        let setup = setup("recipes-edit");
        let (recipes, fake) = (&setup.recipes, &setup.fake);
        fake.page("https://cook.example/soup", "text/html", SOUP.as_bytes());
        let (_, soup) = post_import(recipes, "import-0001", "https://cook.example/soup").await;
        let id = soup["id"].as_str().unwrap().to_owned();

        let edit = json!({
            "version": 1,
            "name": "  Red lentil   soup ",
            "servings": 6,
            "ingredients": [
                {"line": "2-3 cups red lentils"},
                {"line": "Lemon", "item": "Lemon", "note": "for serving"}
            ],
            "steps": [{"text": "Simmer everything.", "minutes": 30}],
            "tags": ["soup", "Soup", " quick "]
        });
        let (status, edited) = patch(recipes, &id, edit.clone()).await;
        assert_eq!(status, StatusCode::OK, "{edited}");
        assert_eq!(edited["name"], "Red lentil soup");
        assert_eq!(edited["servings"], 6);
        assert_eq!(edited["version"], 2);
        assert_eq!(
            (
                &edited["ingredients"][0]["quantity"],
                &edited["ingredients"][0]["quantityMax"],
                &edited["ingredients"][0]["unit"]
            ),
            (&json!(2.0), &json!(3.0), &json!("cup")),
            "a bare line is parsed"
        );
        assert_eq!(edited["ingredients"][1]["note"], "for serving");
        assert!(edited["ingredients"][1]["quantity"].is_null());
        assert_eq!(
            edited["steps"],
            json!([{"text": "Simmer everything.", "minutes": 30, "section": null}])
        );
        assert_eq!(edited["tags"], json!(["soup", "quick"]));
        assert_eq!(
            edited["sourceUrl"], soup["sourceUrl"],
            "untouched fields stay"
        );

        let (status, retried) = patch(recipes, &id, edit).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "a repeated edit that already applied succeeds"
        );
        assert_eq!(retried["version"], 2);
        assert_eq!(
            patch(recipes, &id, json!({"version": 1, "name": "Other"}))
                .await
                .0,
            StatusCode::CONFLICT
        );
        let (status, cleared) = patch(recipes, &id, json!({"version": 2, "servings": null})).await;
        assert_eq!(status, StatusCode::OK);
        assert!(cleared["servings"].is_null());
        for bad in [
            json!({"version": 3, "name": " "}),
            json!({"version": 3, "servings": 0}),
            json!({"version": 3, "steps": [{"text": ""}]}),
            json!({"version": 3, "ingredients": [{"line": "x", "quantity": 3, "quantityMax": 2}]}),
            json!({"version": 3, "tags": ["a tag that is far too long to be a useful label"]}),
        ] {
            assert_eq!(
                patch(recipes, &id, bad.clone()).await.0,
                StatusCode::UNPROCESSABLE_ENTITY,
                "{bad}"
            );
        }

        assert_eq!(
            remove(State(recipes.clone()), Path(id.clone())).await,
            Ok(StatusCode::NO_CONTENT)
        );
        assert_eq!(ids(&listed(recipes, None, None, false).await).len(), 3);
        let all = listed(recipes, None, None, true).await;
        assert!(
            all.as_array()
                .unwrap()
                .iter()
                .any(|row| row["id"] == id && row["deletedAt"].is_string())
        );
        let (status, removed) = get_one(recipes, &id).await;
        assert_eq!(status, StatusCode::OK);
        assert!(removed["deletedAt"].is_string());
        assert_eq!(
            patch(recipes, &id, json!({"version": 3, "name": "X"}))
                .await
                .0,
            StatusCode::NOT_FOUND,
            "restore before editing"
        );

        assert_eq!(
            restore(State(recipes.clone()), Path(id.clone())).await,
            Ok(StatusCode::NO_CONTENT)
        );
        assert_eq!(ids(&listed(recipes, None, None, false).await).len(), 4);
        assert_eq!(
            patch(recipes, &id, json!({"version": 3, "name": "Soup"}))
                .await
                .0,
            StatusCode::OK
        );
        assert_eq!(
            remove(State(recipes.clone()), Path("nope".into()))
                .await
                .unwrap_err()
                .0,
            StatusCode::NOT_FOUND
        );
    }
}
