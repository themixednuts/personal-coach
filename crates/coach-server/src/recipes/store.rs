//! Normalized SQLite persistence, exact-content deduplication, provenance linking, and
//! deterministic dish grouping for recipes.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use coach_core::{
    ingredient_line::{Ingredient, IngredientUsage},
    recipe::{DeclaredNutrition, DeclaredNutritionBasis},
    recipe_identity::{
        DishMatch, ExistingDish, FingerprintInput, FingerprintStep, build_search_text,
        canonical_content_payload, core_ingredient_set_from_keys, dish_name_key,
        ingredient_name_key, without_descriptors,
    },
    recipe_nutrition::NutritionView,
    suggest::match_key,
    sync::EntityType,
    units::{Quantity, canonical_unit},
};
use drizzle::core::{
    asc, desc,
    expr::{and, eq, is_not_null, is_null, or},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::storage::{
    DbResult, InsertDish, InsertDishMergeDecision, InsertDishNameAlias, InsertRecipe,
    InsertRecipeImportReceipt, InsertRecipeIngredient, InsertRecipeSource, InsertRecipeStep,
    Schema, SelectDish, SelectDishMergeDecision, SelectDishNameAlias, SelectRecipe,
    SelectRecipeImportReceipt, SelectRecipeIngredient, SelectRecipeSource, SelectRecipeStep, Tx,
    UpdateDish, UpdateDishMergeDecision, UpdateDishNameAlias, UpdateRecipe, UpdateRecipeIngredient,
    UpdateRecipeSource, now, nullable, set_nullable, vanished,
};
use crate::sync::touch;

use super::Step;
use super::nutrition::Estimate;

// ---- Shared view models ----

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NutritionSource {
    Page,
}

/// Backward-compatible projection of `DeclaredNutrition` for the current SvelteKit UI.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageNutrition {
    pub source: NutritionSource,
    pub serving_size: Option<String>,
    pub per_serving: coach_core::food::Nutrients,
}

impl PageNutrition {
    pub fn from_declared(declared: &DeclaredNutrition) -> Option<Self> {
        match declared.basis {
            DeclaredNutritionBasis::Page => Some(Self {
                source: NutritionSource::Page,
                serving_size: declared.serving_size.clone(),
                per_serving: declared.per_serving.clone(),
            }),
            DeclaredNutritionBasis::MyPlate => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeSourceView {
    pub id: String,
    pub source_id: String,
    pub source_key: String,
    pub canonical_url: Option<String>,
    pub source_url: Option<String>,
    pub source_name: Option<String>,
    pub created_at: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VariationSummary {
    pub id: String,
    pub name: String,
    pub variation_label: Option<String>,
    pub source_name: Option<String>,
    pub servings: Option<u32>,
    pub total_minutes: Option<u32>,
    pub derived_from_recipe_id: Option<String>,
    pub source_count: usize,
    pub built_in: bool,
    pub created_at: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MergeDishRef {
    pub id: String,
    pub name: String,
    pub variation_count: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MergeSuggestionView {
    pub id: String,
    pub dish_a: MergeDishRef,
    pub dish_b: MergeDishRef,
    pub status: String,
    pub reason: String,
    pub shared_core_count: i64,
    pub total_core_count: i64,
    pub name_match: bool,
    pub created_at: String,
    pub decided_at: Option<String>,
    pub version: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DishSummary {
    pub id: String,
    pub name: String,
    pub cuisine: Option<String>,
    pub primary_course: Option<String>,
    pub variation_count: usize,
    pub pending_merge_count: usize,
    pub variations: Vec<VariationSummary>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DishDetail {
    pub id: String,
    pub name: String,
    pub cuisine: Option<String>,
    pub primary_course: Option<String>,
    pub aliases: Vec<String>,
    pub variation_count: usize,
    pub variations: Vec<RecipeRecord>,
    pub merge_suggestions: Vec<MergeSuggestionView>,
    pub deleted_at: Option<String>,
    pub version: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeRecord {
    pub id: String,
    pub dish_id: String,
    pub dish_name: String,
    pub variation_label: Option<String>,
    pub derived_from_recipe_id: Option<String>,
    pub built_in: bool,
    pub name: String,
    pub description: Option<String>,
    pub source_url: Option<String>,
    pub source_name: Option<String>,
    pub image_url: Option<String>,
    pub image_source_url: Option<String>,
    pub video_url: Option<String>,
    pub servings: Option<u32>,
    pub yield_text: Option<String>,
    pub serving_size: Option<String>,
    pub total_minutes: Option<u32>,
    pub prep_minutes: Option<u32>,
    pub cook_minutes: Option<u32>,
    pub category: Option<String>,
    pub course: Option<String>,
    pub area: Option<String>,
    pub cuisine: Option<String>,
    pub tags: Vec<String>,
    pub ingredients: Vec<Ingredient>,
    pub steps: Vec<Step>,
    pub nutrition_from_page: Option<PageNutrition>,
    pub declared_nutrition: Option<DeclaredNutrition>,
    /// USDA-computed nutrition, the effective basis and per-serving values
    /// (`coach_core::recipe_nutrition::view`).
    pub nutrition: NutritionView,
    /// About what a portion brings, when the above doesn't say.
    pub estimate: Option<Estimate>,
    pub content_fingerprint: String,
    pub sources: Vec<RecipeSourceView>,
    pub variations: Vec<VariationSummary>,
    pub merge_suggestions: Vec<MergeSuggestionView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub import_outcome: Option<String>,
    pub private: bool,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
    pub version: u32,
    #[serde(skip)]
    pub image_path: Option<String>,
    #[serde(skip)]
    pub source_servings: Option<u32>,
    /// The owner said how many it feeds.
    pub servings_said: bool,
    #[serde(skip)]
    pub servings_owner: Option<u32>,
    #[serde(skip)]
    pub search_text: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeSummary {
    pub id: String,
    pub dish_id: String,
    pub dish_name: String,
    pub variation_label: Option<String>,
    pub variation_count: usize,
    pub source_count: usize,
    pub built_in: bool,
    pub name: String,
    pub source_name: Option<String>,
    pub image_url: Option<String>,
    pub servings: Option<u32>,
    pub total_minutes: Option<u32>,
    pub course: Option<String>,
    pub area: Option<String>,
    pub cuisine: Option<String>,
    pub tags: Vec<String>,
    pub ingredient_count: usize,
    pub step_count: usize,
    pub private: bool,
    pub updated_at: String,
    pub deleted_at: Option<String>,
}

// ---- Draft & ingestion types ----

pub struct IngredientDraft {
    pub section: Option<String>,
    pub ingredient: Ingredient,
    pub guide_key: Option<String>,
}

pub struct StepDraft {
    pub text: String,
    pub section: Option<String>,
    pub minutes: Option<u32>,
    pub cue: Option<String>,
}

pub struct RecipeDraft {
    pub preferred_id: Option<String>,
    pub source_id: String,
    pub source_key: String,
    pub canonical_url: Option<String>,
    pub raw_url: Option<String>,
    pub source_name: Option<String>,
    pub label: Option<String>,
    pub name: String,
    pub description: Option<String>,
    pub image_source_url: Option<String>,
    pub image_path: Option<String>,
    pub video_url: Option<String>,
    pub servings: Option<u32>,
    pub yield_text: Option<String>,
    pub serving_size: Option<String>,
    pub total_minutes: Option<u32>,
    pub prep_minutes: Option<u32>,
    pub cook_minutes: Option<u32>,
    pub category: Option<String>,
    pub course: Option<String>,
    pub area: Option<String>,
    pub cuisine: Option<String>,
    pub tags: Vec<String>,
    pub declared_nutrition: Option<DeclaredNutrition>,
    pub ingredients: Vec<IngredientDraft>,
    pub steps: Vec<StepDraft>,
    pub private: bool,
    pub created_at_override: Option<String>,
}

pub enum IngestOutcome {
    Created { recipe_id: String },
    ExistingSource { recipe_id: String },
    MatchedContent { recipe_id: String, kept_image: bool },
}

impl IngestOutcome {
    pub fn recipe_id(&self) -> &str {
        match self {
            Self::Created { recipe_id }
            | Self::ExistingSource { recipe_id }
            | Self::MatchedContent { recipe_id, .. } => recipe_id,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::Created { .. } => "created",
            Self::ExistingSource { .. } => "existingSource",
            Self::MatchedContent { .. } => "matchedContent",
        }
    }

    pub fn kept_image(&self) -> bool {
        match self {
            Self::Created { .. } => true,
            Self::ExistingSource { .. } => false,
            Self::MatchedContent { kept_image, .. } => *kept_image,
        }
    }
}

// ---- Hashing & helpers ----

pub fn sha256_hex(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    let mut hex = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

pub fn content_fingerprint(
    servings: Option<u32>,
    yield_text: Option<&str>,
    ingredients: &[Ingredient],
    steps: &[Step],
) -> String {
    let fp_steps: Vec<FingerprintStep<'_>> = steps
        .iter()
        .map(|step| FingerprintStep {
            section: step.section.as_deref(),
            text: &step.text,
        })
        .collect();
    let payload = canonical_content_payload(&FingerprintInput {
        servings,
        yield_text,
        ingredients,
        steps: &fp_steps,
    });
    sha256_hex(&payload)
}

pub(crate) fn image_url(id: &str) -> String {
    format!("/v1/recipes/{id}/image")
}

fn ingredient_from_row(row: &SelectRecipeIngredient) -> Ingredient {
    Ingredient {
        line: row.line.clone(),
        quantity: row.quantity_milli.and_then(Quantity::from_milli),
        quantity_max: row.quantity_max_milli.and_then(Quantity::from_milli),
        unit: row.unit.clone(),
        item: row.item.clone(),
        note: row.note.clone(),
    }
}

fn step_from_row(row: &SelectRecipeStep) -> Step {
    Step {
        text: row.text.clone(),
        minutes: row.minutes,
        section: row.section.clone(),
    }
}

pub fn is_built_in_sources(sources: &[SelectRecipeSource]) -> bool {
    sources.iter().any(|src| src.source_id == "coach")
}

pub fn is_library_only_sources(sources: &[SelectRecipeSource]) -> bool {
    !sources.is_empty()
        && sources
            .iter()
            .all(|src| matches!(src.source_id.as_str(), "coach" | "themealdb" | "myplate"))
}

fn canonical_pair(a: &str, b: &str) -> (String, String) {
    if a < b {
        (a.to_owned(), b.to_owned())
    } else {
        (b.to_owned(), a.to_owned())
    }
}

// ---- Catalog seeding (single SQLite path, idempotent) ----

pub fn seed_catalog(tx: &Tx<'_>, s: Schema) -> DbResult<()> {
    let catalog: Vec<coach_core::cooking::Recipe> =
        serde_json::from_str(include_str!("../../catalog/recipes.json"))
            .map_err(|error| drizzle::error::DrizzleError::Other(error.to_string().into()))?;
    for (idx, item) in catalog.iter().enumerate() {
        let existing: Option<SelectRecipeSource> = tx
            .select(())
            .from(s.recipe_source)
            .r#where(and(
                eq(s.recipe_source.source_id, "coach"),
                eq(s.recipe_source.source_key, &item.id),
            ))
            .get()?;
        if existing.is_some() {
            continue;
        }
        let ingredients: Vec<IngredientDraft> = item
            .ingredients
            .iter()
            .map(|ingredient| {
                let counted = ingredient.unit == "whole";
                let line = if counted {
                    format!("{} {}", ingredient.needed, ingredient.name)
                } else {
                    format!(
                        "{} {} {}",
                        ingredient.needed, ingredient.unit, ingredient.name
                    )
                };
                let parsed = Ingredient {
                    line,
                    quantity: Quantity::from_f64(f64::from(ingredient.needed)),
                    quantity_max: None,
                    unit: (!counted)
                        .then(|| canonical_unit(&ingredient.unit))
                        .flatten(),
                    item: Some(ingredient.name.clone()),
                    note: None,
                };
                IngredientDraft {
                    section: None,
                    ingredient: parsed,
                    guide_key: ingredient.id.clone(),
                }
            })
            .collect();
        let steps: Vec<StepDraft> = item
            .steps
            .iter()
            .map(|step| StepDraft {
                text: step.text.clone(),
                section: Some(step.phase.clone()),
                minutes: step.minutes.map(u32::from),
                cue: step.cue.clone(),
            })
            .collect();
        let cuisine = match item.id.as_str() {
            "pollo-guisado" => Some("dominican".to_owned()),
            _ => None,
        };
        let draft = RecipeDraft {
            preferred_id: Some(item.id.clone()),
            source_id: "coach".to_owned(),
            source_key: item.id.clone(),
            canonical_url: None,
            raw_url: None,
            source_name: None,
            label: Some("Personal Coach".to_owned()),
            name: item.name.clone(),
            description: None,
            image_source_url: None,
            image_path: None,
            video_url: None,
            servings: Some(u32::from(item.servings)),
            yield_text: None,
            serving_size: None,
            total_minutes: Some(u32::from(item.minutes)),
            prep_minutes: None,
            cook_minutes: None,
            category: Some("Main".to_owned()),
            course: Some("main".to_owned()),
            area: None,
            cuisine,
            tags: Vec::new(),
            declared_nutrition: None,
            ingredients,
            steps,
            private: false,
            // Stable early timestamps keep catalog ordering deterministic.
            created_at_override: Some(format!("2020-01-01T00:00:{idx:02}.000Z")),
        };
        ingest_draft(tx, s, draft)?;
    }
    Ok(())
}

// ---- Lookups & receipt helpers ----

pub fn find_receipt(
    tx: &Tx<'_>,
    s: Schema,
    request_id: &str,
) -> DbResult<Option<SelectRecipeImportReceipt>> {
    tx.select(())
        .from(s.recipe_import_receipt)
        .r#where(eq(s.recipe_import_receipt.request_id, request_id))
        .get()
}

pub fn record_receipt(
    tx: &Tx<'_>,
    s: Schema,
    request_id: &str,
    request_body: &str,
    recipe_id: &str,
    outcome: &str,
) -> DbResult<()> {
    tx.insert(s.recipe_import_receipt)
        .values([InsertRecipeImportReceipt::new(
            request_id,
            request_body,
            recipe_id,
            outcome,
        )])
        .on_conflict_do_nothing()
        .execute()?;
    Ok(())
}

pub fn find_source_by_canonical_url(
    tx: &Tx<'_>,
    s: Schema,
    canonical_url: &str,
) -> DbResult<Option<SelectRecipeSource>> {
    tx.select(())
        .from(s.recipe_source)
        .r#where(eq(s.recipe_source.canonical_url, canonical_url))
        .get()
}

pub fn find_recipe_row(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<SelectRecipe>> {
    tx.select(())
        .from(s.recipe)
        .r#where(eq(s.recipe.id, id))
        .get()
}

pub fn find_recipe_sources(
    tx: &Tx<'_>,
    s: Schema,
    recipe_id: &str,
) -> DbResult<Vec<SelectRecipeSource>> {
    tx.select(())
        .from(s.recipe_source)
        .r#where(eq(s.recipe_source.recipe_id, recipe_id))
        .order_by((asc(s.recipe_source.created_at), asc(s.recipe_source.id)))
        .all()
}

pub fn find_recipe_by_fingerprint(
    tx: &Tx<'_>,
    s: Schema,
    fingerprint: &str,
) -> DbResult<Option<SelectRecipe>> {
    tx.select(())
        .from(s.recipe)
        .r#where(eq(s.recipe.content_fingerprint, fingerprint))
        .get()
}

pub fn restore_if_deleted(tx: &Tx<'_>, s: Schema, recipe_id: &str) -> DbResult<()> {
    let Some(row) = find_recipe_row(tx, s, recipe_id)? else {
        return Ok(());
    };
    let ts = now();
    if row.deleted_at.is_some() {
        tx.update(s.recipe)
            .set(
                UpdateRecipe::default()
                    .with_deleted_at(set_nullable::<String, _, _, _>(None))
                    .with_updated_at(&ts),
            )
            .r#where(eq(s.recipe.id, recipe_id))
            .execute()?;
        touch(tx, s, EntityType::Recipe, recipe_id)?;
    }
    let dish: Option<SelectDish> = tx
        .select(())
        .from(s.dish)
        .r#where(eq(s.dish.id, &row.dish_id))
        .get()?;
    if let Some(dish) = dish
        && dish.deleted_at.is_some()
    {
        tx.update(s.dish)
            .set(
                UpdateDish::default()
                    .with_deleted_at(set_nullable::<String, _, _, _>(None))
                    .with_updated_at(&ts),
            )
            .r#where(eq(s.dish.id, &dish.id))
            .execute()?;
    }
    Ok(())
}

// ---- Normalized write helpers ----

/// The `recipe_ingredient` columns current code derives from a line as written: its usage
/// and its name key.
fn derived_line_columns(ing: &Ingredient) -> (&'static str, Option<String>) {
    let usage = IngredientUsage::infer(&ing.line, ing.note.as_deref()).as_str();
    let key = ing
        .item
        .as_deref()
        .and_then(ingredient_name_key)
        .or_else(|| ingredient_name_key(&ing.line));
    (usage, key)
}

/// The line's canonical ingredient (created on first use): the parsed item's match key, else
/// the whole line's, the same key pantry matching uses (`suggest::Line::key`).
fn line_ingredient(tx: &Tx<'_>, s: Schema, ing: &Ingredient) -> DbResult<Option<String>> {
    let key = ing
        .item
        .as_deref()
        .and_then(|item| match_key(item, None))
        .or_else(|| match_key(&ing.line, None));
    match key {
        Some(key) => crate::ingredients::ensure(tx, s, &key),
        None => Ok(None),
    }
}

/// Rewrites derived line columns that no longer match what current code derives.
fn rederive_line_columns(tx: &Tx<'_>, s: Schema, recipe_id: &str) -> DbResult<()> {
    let rows: Vec<SelectRecipeIngredient> = tx
        .select(())
        .from(s.recipe_ingredient)
        .r#where(eq(s.recipe_ingredient.recipe_id, recipe_id))
        .all()?;
    for row in rows {
        let ingredient = ingredient_from_row(&row);
        let (usage, key) = derived_line_columns(&ingredient);
        let canonical = line_ingredient(tx, s, &ingredient)?;
        if row.usage != usage || row.name_key != key || row.canonical_ingredient_id != canonical {
            tx.update(s.recipe_ingredient)
                .set(
                    UpdateRecipeIngredient::default()
                        .with_usage(usage)
                        .with_name_key(set_nullable(key.as_deref()))
                        .with_canonical_ingredient_id(set_nullable(canonical.as_deref())),
                )
                .r#where(eq(s.recipe_ingredient.id, row.id))
                .execute()?;
        }
    }
    Ok(())
}

/// Whether a sole-source variation's stored metadata differs from what the source's draft
/// now says (the fields a library refresh writes).
fn source_metadata_differs(
    row: &SelectRecipe,
    draft: &RecipeDraft,
    search_text: &str,
    serving_size: Option<&str>,
) -> bool {
    row.name != draft.name
        || row.description != draft.description
        || row.image_source_url != draft.image_source_url
        || row.video_url != draft.video_url
        || row.servings != draft.servings
        || row.yield_text != draft.yield_text
        || row.serving_size.as_deref() != serving_size
        || row.total_minutes != draft.total_minutes
        || row.prep_minutes != draft.prep_minutes
        || row.cook_minutes != draft.cook_minutes
        || row.category != draft.category
        || row.course != draft.course
        || row.area != draft.area
        || row.cuisine != draft.cuisine
        || row.tags != draft.tags
        || row.search_text != search_text
        || draft
            .declared_nutrition
            .as_ref()
            .is_some_and(|nutrition| row.declared_nutrition.as_ref() != Some(nutrition))
}

/// A dish's cuisine and course are its variations': the first known value among its
/// non-deleted variations in creation order (what grouping fills in as variations arrive).
/// Rewritten when a variation's own values change.
fn rederive_dish_facets(tx: &Tx<'_>, s: Schema, dish_id: &str, ts: &str) -> DbResult<()> {
    let variations: Vec<SelectRecipe> = tx
        .select(())
        .from(s.recipe)
        .r#where(and(
            eq(s.recipe.dish_id, dish_id),
            is_null(s.recipe.deleted_at),
        ))
        .order_by((asc(s.recipe.created_at), asc(s.recipe.id)))
        .all()?;
    if variations.is_empty() {
        return Ok(());
    }
    let cuisine = variations.iter().find_map(|v| v.cuisine.as_deref());
    let course = variations.iter().find_map(|v| v.course.as_deref());
    let dish: Option<SelectDish> = tx
        .select(())
        .from(s.dish)
        .r#where(eq(s.dish.id, dish_id))
        .get()?;
    let Some(dish) = dish else {
        return Ok(());
    };
    if dish.cuisine.as_deref() != cuisine || dish.primary_course.as_deref() != course {
        tx.update(s.dish)
            .set(
                UpdateDish::default()
                    .with_cuisine(set_nullable(cuisine))
                    .with_primary_course(set_nullable(course))
                    .with_updated_at(ts),
            )
            .r#where(eq(s.dish.id, dish_id))
            .execute()?;
    }
    Ok(())
}

pub fn write_recipe_children(
    tx: &Tx<'_>,
    s: Schema,
    recipe_id: &str,
    ingredients: &[IngredientDraft],
    steps: &[StepDraft],
) -> DbResult<()> {
    tx.delete(s.recipe_ingredient)
        .r#where(eq(s.recipe_ingredient.recipe_id, recipe_id))
        .execute()?;
    tx.delete(s.recipe_step)
        .r#where(eq(s.recipe_step.recipe_id, recipe_id))
        .execute()?;

    for (position, draft) in ingredients.iter().enumerate() {
        let ing = &draft.ingredient;
        let (usage, key) = derived_line_columns(ing);
        let canonical = line_ingredient(tx, s, ing)?;
        let qty_milli = ing.quantity.map(Quantity::milli);
        let qty_max_milli = ing
            .quantity_max
            .map(Quantity::milli)
            .filter(|max| qty_milli.is_some_and(|low| *max > low));
        let row = InsertRecipeIngredient::new(recipe_id, position as u16, &ing.line)
            .with_section(nullable(draft.section.as_deref()))
            .with_quantity_milli(nullable(qty_milli))
            .with_quantity_max_milli(nullable(qty_max_milli))
            .with_unit(nullable(ing.unit.as_deref()))
            .with_item(nullable(ing.item.as_deref()))
            .with_note(nullable(ing.note.as_deref()))
            .with_usage(usage)
            .with_name_key(nullable(key.as_deref()))
            .with_guide_key(nullable(draft.guide_key.as_deref()))
            .with_canonical_ingredient_id(nullable(canonical.as_deref()));
        tx.insert(s.recipe_ingredient).values([row]).execute()?;
    }

    for (position, step) in steps.iter().enumerate() {
        let row = InsertRecipeStep::new(recipe_id, position as u16, &step.text)
            .with_section(nullable(step.section.as_deref()))
            .with_minutes(nullable(step.minutes))
            .with_cue(nullable(step.cue.as_deref()));
        tx.insert(s.recipe_step).values([row]).execute()?;
    }
    Ok(())
}

fn create_dish(
    tx: &Tx<'_>,
    s: Schema,
    name: &str,
    name_key: &str,
    cuisine: Option<&str>,
    primary_course: Option<&str>,
    created_at: &str,
) -> DbResult<String> {
    let dish_id = uuid::Uuid::new_v4().to_string();
    let existing_primary: Option<SelectDish> = tx
        .select(())
        .from(s.dish)
        .r#where(and(
            eq(s.dish.name_key, name_key),
            eq(s.dish.disambiguator, ""),
        ))
        .get()?;
    let disambiguator = if existing_primary.is_some() {
        dish_id.as_str()
    } else {
        ""
    };
    let row = InsertDish::new(&dish_id, name, name_key)
        .with_disambiguator(disambiguator)
        .with_cuisine(nullable(cuisine))
        .with_primary_course(nullable(primary_course))
        .with_created_at(created_at)
        .with_updated_at(created_at);
    tx.insert(s.dish).values([row]).execute()?;
    Ok(dish_id)
}

struct LoadedDish {
    id: String,
    name: String,
    name_key: String,
    cuisine: Option<String>,
    primary_course: Option<String>,
    aliases: Vec<String>,
    all_keys: BTreeSet<String>,
    core: BTreeSet<String>,
}

type DishRow = (String, String, String, Option<String>, Option<String>);

fn load_existing_dishes_for_grouping(tx: &Tx<'_>, s: Schema) -> DbResult<Vec<LoadedDish>> {
    let dishes: Vec<DishRow> = tx
        .select((
            s.dish.id,
            s.dish.name,
            s.dish.name_key,
            s.dish.cuisine,
            s.dish.primary_course,
        ))
        .from(s.dish)
        .r#where(is_null(s.dish.deleted_at))
        .order_by(asc(s.dish.id))
        .all()?;
    if dishes.is_empty() {
        return Ok(Vec::new());
    }
    let aliases: Vec<(String, String)> = tx
        .select((s.dish_alias.dish_id, s.dish_alias.key))
        .from(s.dish_alias)
        .all()?;
    let mut alias_map: HashMap<String, Vec<String>> = HashMap::new();
    for (dish_id, key) in aliases {
        alias_map.entry(dish_id).or_default().push(key);
    }

    let recipes: Vec<(String, String)> = tx
        .select((s.recipe.id, s.recipe.dish_id))
        .from(s.recipe)
        .r#where(is_null(s.recipe.deleted_at))
        .all()?;
    let mut recipe_to_dish: HashMap<String, String> = HashMap::with_capacity(recipes.len());
    for (recipe_id, dish_id) in recipes {
        recipe_to_dish.insert(recipe_id, dish_id);
    }

    let ingredients: Vec<(String, Option<String>)> = tx
        .select((s.recipe_ingredient.recipe_id, s.recipe_ingredient.name_key))
        .from(s.recipe_ingredient)
        .r#where(is_not_null(s.recipe_ingredient.name_key))
        .all()?;
    let mut dish_keys: HashMap<String, BTreeSet<String>> = HashMap::with_capacity(dishes.len());
    for (recipe_id, name_key) in ingredients {
        if let Some(name_key) = name_key
            && !name_key.is_empty()
            && let Some(dish_id) = recipe_to_dish.get(&recipe_id)
        {
            dish_keys
                .entry(dish_id.clone())
                .or_default()
                .insert(without_descriptors(&name_key));
        }
    }

    let mut out = Vec::with_capacity(dishes.len());
    for (id, name, name_key, cuisine, primary_course) in dishes {
        let dish_aliases = alias_map.remove(&id).unwrap_or_default();
        let all_keys = dish_keys.remove(&id).unwrap_or_default();
        let core = core_ingredient_set_from_keys(all_keys.iter().map(String::as_str));
        out.push(LoadedDish {
            id,
            name,
            name_key,
            cuisine,
            primary_course,
            aliases: dish_aliases,
            all_keys,
            core,
        });
    }
    Ok(out)
}

// ---- Main ingestion pipeline ----

pub fn ingest_draft(tx: &Tx<'_>, s: Schema, draft: RecipeDraft) -> DbResult<IngestOutcome> {
    let mut cache = None;
    ingest_draft_with_cache(tx, s, draft, &mut cache)
}

/// Ingests a small batch of drafts in one transaction, loading existing dishes for grouping at
/// most once and keeping that in-memory index in sync as new dishes and variations are added.
pub fn ingest_drafts_batch(
    tx: &Tx<'_>,
    s: Schema,
    drafts: Vec<RecipeDraft>,
) -> DbResult<Vec<IngestOutcome>> {
    let mut cache = None;
    let mut outcomes = Vec::with_capacity(drafts.len());
    for draft in drafts {
        outcomes.push(ingest_draft_with_cache(tx, s, draft, &mut cache)?);
    }
    Ok(outcomes)
}

fn ingest_draft_with_cache(
    tx: &Tx<'_>,
    s: Schema,
    draft: RecipeDraft,
    grouping_cache: &mut Option<Vec<LoadedDish>>,
) -> DbResult<IngestOutcome> {
    let ts = draft.created_at_override.clone().unwrap_or_else(now);
    let is_explicit_import = draft.source_id == "import";

    let plain_ingredients: Vec<Ingredient> = draft
        .ingredients
        .iter()
        .map(|entry| entry.ingredient.clone())
        .collect();
    let plain_steps: Vec<Step> = draft
        .steps
        .iter()
        .map(|entry| Step {
            text: entry.text.clone(),
            minutes: entry.minutes,
            section: entry.section.clone(),
        })
        .collect();
    let fp = content_fingerprint(
        draft.servings,
        draft.yield_text.as_deref(),
        &plain_ingredients,
        &plain_steps,
    );

    // 1. Repeat source check by (source_id, source_key) or canonical_url.
    let existing_source = tx
        .select(())
        .from(s.recipe_source)
        .r#where(and(
            eq(s.recipe_source.source_id, &draft.source_id),
            eq(s.recipe_source.source_key, &draft.source_key),
        ))
        .get()?
        .or_else(|| {
            draft
                .canonical_url
                .as_deref()
                .and_then(|url| find_source_by_canonical_url(tx, s, url).ok().flatten())
        });
    if let Some(src) = existing_source {
        if is_explicit_import {
            restore_if_deleted(tx, s, &src.recipe_id)?;
            *grouping_cache = None;
            tx.update(s.recipe_source)
                .set(UpdateRecipeSource::default().with_updated_at(&ts))
                .r#where(eq(s.recipe_source.id, &src.id))
                .execute()?;
            return Ok(IngestOutcome::ExistingSource {
                recipe_id: src.recipe_id,
            });
        }

        // Background library refresh: never touch owner state (`deleted_at`, `servings_owner`).
        let existing_recipe = find_recipe_row(tx, s, &src.recipe_id)?
            .ok_or_else(|| vanished("the existing recipe"))?;
        let same_content = existing_recipe.content_fingerprint == fp;

        // Upstream content changed: reuse an existing variation with the new fingerprint if present.
        if !same_content && let Some(target) = find_recipe_by_fingerprint(tx, s, &fp)? {
            tx.update(s.recipe_source)
                .set(
                    UpdateRecipeSource::default()
                        .with_recipe_id(&target.id)
                        .with_updated_at(&ts),
                )
                .r#where(eq(s.recipe_source.id, &src.id))
                .execute()?;
            // The source moved from one to the other.
            touch(tx, s, EntityType::Recipe, &existing_recipe.id)?;
            touch(tx, s, EntityType::Recipe, &target.id)?;
            return Ok(IngestOutcome::ExistingSource {
                recipe_id: target.id,
            });
        }

        let all_sources = find_recipe_sources(tx, s, &existing_recipe.id)?;
        let search_text = build_search_text(
            &draft.name,
            draft.label.as_deref(),
            draft.area.as_deref(),
            draft.category.as_deref(),
            &draft.tags,
        );
        let serving_size = draft.serving_size.clone().or_else(|| {
            draft
                .declared_nutrition
                .as_ref()
                .and_then(|n| n.serving_size.clone())
        });

        let sole_source = all_sources.len() == 1;
        // Every refresh re-applies what current code derives from the source (course, cuisine,
        // search text, line usage and keys …), not only when upstream content changed, so a
        // mapping change in code reaches stored rows on the next refresh. Rows are written
        // only when a value differs.
        let metadata_changed = sole_source
            && source_metadata_differs(
                &existing_recipe,
                &draft,
                &search_text,
                serving_size.as_deref(),
            );
        if sole_source && (!same_content || metadata_changed) {
            // Sole source of this variation: update it in place while preserving owner state.
            let mut update = UpdateRecipe::default()
                .with_name(&draft.name)
                .with_description(set_nullable(draft.description.as_deref()))
                .with_image_source_url(set_nullable(draft.image_source_url.as_deref()))
                .with_video_url(set_nullable(draft.video_url.as_deref()))
                .with_servings(set_nullable(draft.servings))
                .with_yield_text(set_nullable(draft.yield_text.as_deref()))
                .with_serving_size(set_nullable(serving_size.as_deref()))
                .with_total_minutes(set_nullable(draft.total_minutes))
                .with_prep_minutes(set_nullable(draft.prep_minutes))
                .with_cook_minutes(set_nullable(draft.cook_minutes))
                .with_category(set_nullable(draft.category.as_deref()))
                .with_course(set_nullable(draft.course.as_deref()))
                .with_area(set_nullable(draft.area.as_deref()))
                .with_cuisine(set_nullable(draft.cuisine.as_deref()))
                .with_tags(draft.tags.clone())
                .with_search_text(&search_text)
                .with_content_fingerprint(&fp)
                .with_updated_at(&ts);
            if let Some(nutrition) = draft.declared_nutrition.clone() {
                update = update.with_declared_nutrition(nutrition);
            }
            tx.update(s.recipe)
                .set(update)
                .r#where(eq(s.recipe.id, &existing_recipe.id))
                .execute()?;
            if !same_content {
                write_recipe_children(
                    tx,
                    s,
                    &existing_recipe.id,
                    &draft.ingredients,
                    &draft.steps,
                )?;
            }
            rederive_dish_facets(tx, s, &existing_recipe.dish_id, &ts)?;
            touch(tx, s, EntityType::Recipe, &existing_recipe.id)?;
            *grouping_cache = None;
        }
        if same_content {
            rederive_line_columns(tx, s, &existing_recipe.id)?;
        }
        if sole_source || same_content {
            tx.update(s.recipe_source)
                .set(UpdateRecipeSource::default().with_updated_at(&ts))
                .r#where(eq(s.recipe_source.id, &src.id))
                .execute()?;
            return Ok(IngestOutcome::ExistingSource {
                recipe_id: existing_recipe.id,
            });
        }

        // Shared variation: keep the old variation for other sources and create a sibling under
        // the same dish for the updated upstream content.
        let new_id = uuid::Uuid::new_v4().to_string();
        let row = InsertRecipe::new(
            &new_id,
            &existing_recipe.dish_id,
            &draft.name,
            draft.tags,
            &search_text,
            &fp,
        )
        .with_label(nullable(draft.label.as_deref()))
        .with_description(nullable(draft.description.as_deref()))
        .with_image_source_url(nullable(draft.image_source_url.as_deref()))
        .with_image_path(nullable(draft.image_path.as_deref()))
        .with_video_url(nullable(draft.video_url.as_deref()))
        .with_servings(nullable(draft.servings))
        .with_yield_text(nullable(draft.yield_text.as_deref()))
        .with_serving_size(nullable(serving_size.as_deref()))
        .with_total_minutes(nullable(draft.total_minutes))
        .with_prep_minutes(nullable(draft.prep_minutes))
        .with_cook_minutes(nullable(draft.cook_minutes))
        .with_category(nullable(draft.category.as_deref()))
        .with_course(nullable(draft.course.as_deref()))
        .with_area(nullable(draft.area.as_deref()))
        .with_cuisine(nullable(draft.cuisine.as_deref()))
        .with_private(draft.private)
        .with_created_at(&ts)
        .with_updated_at(&ts);
        match draft.declared_nutrition {
            Some(nutrition) => tx
                .insert(s.recipe)
                .values([row.with_declared_nutrition(nutrition)])
                .execute()?,
            None => tx.insert(s.recipe).values([row]).execute()?,
        };
        write_recipe_children(tx, s, &new_id, &draft.ingredients, &draft.steps)?;
        tx.update(s.recipe_source)
            .set(
                UpdateRecipeSource::default()
                    .with_recipe_id(&new_id)
                    .with_updated_at(&ts),
            )
            .r#where(eq(s.recipe_source.id, &src.id))
            .execute()?;
        touch(tx, s, EntityType::Recipe, &existing_recipe.id)?;
        touch(tx, s, EntityType::Recipe, &new_id)?;
        *grouping_cache = None;
        return Ok(IngestOutcome::Created { recipe_id: new_id });
    }

    // 2. Exact content fingerprint check across all sources.
    if let Some(existing) = find_recipe_by_fingerprint(tx, s, &fp)? {
        if is_explicit_import {
            restore_if_deleted(tx, s, &existing.id)?;
            *grouping_cache = None;
        }
        let src_id = uuid::Uuid::new_v4().to_string();
        let src_row =
            InsertRecipeSource::new(&src_id, &existing.id, &draft.source_id, &draft.source_key)
                .with_canonical_url(nullable(draft.canonical_url.as_deref()))
                .with_raw_url(nullable(draft.raw_url.as_deref()))
                .with_source_name(nullable(draft.source_name.as_deref()))
                .with_created_at(&ts)
                .with_updated_at(&ts);
        tx.insert(s.recipe_source).values([src_row]).execute()?;

        let kept_image = if existing.image_path.is_none() && draft.image_path.is_some() {
            tx.update(s.recipe)
                .set(
                    UpdateRecipe::default()
                        .with_image_path(set_nullable(draft.image_path.as_deref()))
                        .with_image_source_url(set_nullable(draft.image_source_url.as_deref()))
                        .with_updated_at(&ts),
                )
                .r#where(eq(s.recipe.id, &existing.id))
                .execute()?;
            true
        } else {
            false
        };
        touch(tx, s, EntityType::Recipe, &existing.id)?;
        return Ok(IngestOutcome::MatchedContent {
            recipe_id: existing.id,
            kept_image,
        });
    }

    // 3. New distinct variation -> deterministic dish grouping.
    let raw_key = dish_name_key(&draft.name);
    let cand_name_key = if raw_key.is_empty() {
        draft.name.to_lowercase()
    } else {
        raw_key
    };
    let cand_all_keys: BTreeSet<String> = plain_ingredients
        .iter()
        .filter_map(|ing| derived_line_columns(ing).1)
        .map(|key| without_descriptors(&key))
        .collect();
    let cand_core = core_ingredient_set_from_keys(cand_all_keys.iter().map(String::as_str));
    let loaded_dishes = match grouping_cache {
        Some(dishes) => dishes,
        None => grouping_cache.insert(load_existing_dishes_for_grouping(tx, s)?),
    };
    let match_result = {
        let existing_refs: Vec<ExistingDish<'_>> = loaded_dishes
            .iter()
            .map(|entry| ExistingDish {
                id: &entry.id,
                name: &entry.name,
                name_key: &entry.name_key,
                aliases: &entry.aliases,
                core_ingredients: &entry.core,
            })
            .collect();
        coach_core::recipe_identity::classify_dish_match(&cand_name_key, &cand_core, &existing_refs)
    };

    let (dish_id, pending_merges) = match match_result {
        DishMatch::Attach { dish_id } => {
            // Backfill missing dish cuisine/course when newly known and update the batch cache.
            if let Some(entry) = loaded_dishes.iter_mut().find(|entry| entry.id == dish_id) {
                let next_cuisine = entry.cuisine.as_deref().or(draft.cuisine.as_deref());
                let next_course = entry.primary_course.as_deref().or(draft.course.as_deref());
                if next_cuisine != entry.cuisine.as_deref()
                    || next_course != entry.primary_course.as_deref()
                {
                    tx.update(s.dish)
                        .set(
                            UpdateDish::default()
                                .with_cuisine(set_nullable(next_cuisine))
                                .with_primary_course(set_nullable(next_course))
                                .with_updated_at(&ts),
                        )
                        .r#where(eq(s.dish.id, &dish_id))
                        .execute()?;
                    entry.cuisine = next_cuisine.map(str::to_owned);
                    entry.primary_course = next_course.map(str::to_owned);
                }
                entry.all_keys.extend(cand_all_keys);
                entry.core =
                    core_ingredient_set_from_keys(entry.all_keys.iter().map(String::as_str));
            }
            (dish_id, Vec::new())
        }
        DishMatch::Ambiguous { candidates } => {
            let new_dish_id = create_dish(
                tx,
                s,
                &draft.name,
                &cand_name_key,
                draft.cuisine.as_deref(),
                draft.course.as_deref(),
                &ts,
            )?;
            let pos = loaded_dishes
                .binary_search_by(|entry| entry.id.cmp(&new_dish_id))
                .unwrap_or_else(|pos| pos);
            loaded_dishes.insert(
                pos,
                LoadedDish {
                    id: new_dish_id.clone(),
                    name: draft.name.clone(),
                    name_key: cand_name_key,
                    cuisine: draft.cuisine.clone(),
                    primary_course: draft.course.clone(),
                    aliases: Vec::new(),
                    all_keys: cand_all_keys,
                    core: cand_core,
                },
            );
            (new_dish_id, candidates)
        }
        DishMatch::NewDish => {
            let new_dish_id = create_dish(
                tx,
                s,
                &draft.name,
                &cand_name_key,
                draft.cuisine.as_deref(),
                draft.course.as_deref(),
                &ts,
            )?;
            let pos = loaded_dishes
                .binary_search_by(|entry| entry.id.cmp(&new_dish_id))
                .unwrap_or_else(|pos| pos);
            loaded_dishes.insert(
                pos,
                LoadedDish {
                    id: new_dish_id.clone(),
                    name: draft.name.clone(),
                    name_key: cand_name_key,
                    cuisine: draft.cuisine.clone(),
                    primary_course: draft.course.clone(),
                    aliases: Vec::new(),
                    all_keys: cand_all_keys,
                    core: cand_core,
                },
            );
            (new_dish_id, Vec::new())
        }
    };

    let recipe_id = draft
        .preferred_id
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let search_text = build_search_text(
        &draft.name,
        draft.label.as_deref(),
        draft.area.as_deref(),
        draft.category.as_deref(),
        &draft.tags,
    );
    let serving_size = draft.serving_size.clone().or_else(|| {
        draft
            .declared_nutrition
            .as_ref()
            .and_then(|n| n.serving_size.clone())
    });

    let row = InsertRecipe::new(
        &recipe_id,
        &dish_id,
        &draft.name,
        draft.tags,
        &search_text,
        &fp,
    )
    .with_label(nullable(draft.label.as_deref()))
    .with_description(nullable(draft.description.as_deref()))
    .with_image_source_url(nullable(draft.image_source_url.as_deref()))
    .with_image_path(nullable(draft.image_path.as_deref()))
    .with_video_url(nullable(draft.video_url.as_deref()))
    .with_servings(nullable(draft.servings))
    .with_yield_text(nullable(draft.yield_text.as_deref()))
    .with_serving_size(nullable(serving_size.as_deref()))
    .with_total_minutes(nullable(draft.total_minutes))
    .with_prep_minutes(nullable(draft.prep_minutes))
    .with_cook_minutes(nullable(draft.cook_minutes))
    .with_category(nullable(draft.category.as_deref()))
    .with_course(nullable(draft.course.as_deref()))
    .with_area(nullable(draft.area.as_deref()))
    .with_cuisine(nullable(draft.cuisine.as_deref()))
    .with_private(draft.private)
    .with_created_at(&ts)
    .with_updated_at(&ts);
    match draft.declared_nutrition {
        Some(nutrition) => tx
            .insert(s.recipe)
            .values([row.with_declared_nutrition(nutrition)])
            .execute()?,
        None => tx.insert(s.recipe).values([row]).execute()?,
    };

    let src_id = uuid::Uuid::new_v4().to_string();
    let src_row = InsertRecipeSource::new(&src_id, &recipe_id, &draft.source_id, &draft.source_key)
        .with_canonical_url(nullable(draft.canonical_url.as_deref()))
        .with_raw_url(nullable(draft.raw_url.as_deref()))
        .with_source_name(nullable(draft.source_name.as_deref()))
        .with_created_at(&ts)
        .with_updated_at(&ts);
    tx.insert(s.recipe_source).values([src_row]).execute()?;

    write_recipe_children(tx, s, &recipe_id, &draft.ingredients, &draft.steps)?;
    touch(tx, s, EntityType::Recipe, &recipe_id)?;

    for candidate in pending_merges {
        if candidate.dish_id == dish_id {
            continue;
        }
        let (dish_a_id, dish_b_id) = canonical_pair(&dish_id, &candidate.dish_id);
        let decision_id = uuid::Uuid::new_v4().to_string();
        let decision = InsertDishMergeDecision::new(
            &decision_id,
            &dish_a_id,
            &dish_b_id,
            &candidate.reason,
            candidate.shared_core_count as i64,
            candidate.total_core_count as i64,
        )
        .with_name_match(candidate.name_match)
        .with_created_at(&ts);
        tx.insert(s.dish_merge_decision)
            .values([decision])
            .on_conflict_do_nothing()
            .execute()?;
    }

    Ok(IngestOutcome::Created { recipe_id })
}

// ---- Hydration ----

fn hydrate_merge_suggestions(
    tx: &Tx<'_>,
    s: Schema,
    decisions: Vec<SelectDishMergeDecision>,
) -> DbResult<Vec<MergeSuggestionView>> {
    if decisions.is_empty() {
        return Ok(Vec::new());
    }
    let dish_rows: Vec<SelectDish> = tx.select(()).from(s.dish).all()?;
    let dishes: HashMap<String, SelectDish> =
        dish_rows.into_iter().map(|d| (d.id.clone(), d)).collect();
    let active_recipes: Vec<SelectRecipe> = tx
        .select(())
        .from(s.recipe)
        .r#where(is_null(s.recipe.deleted_at))
        .all()?;
    let mut counts: HashMap<String, usize> = HashMap::new();
    for r in active_recipes {
        *counts.entry(r.dish_id).or_default() += 1;
    }

    let mut out = Vec::with_capacity(decisions.len());
    for dec in decisions {
        let Some(a) = dishes.get(&dec.dish_a_id) else {
            continue;
        };
        let Some(b) = dishes.get(&dec.dish_b_id) else {
            continue;
        };
        out.push(MergeSuggestionView {
            id: dec.id,
            dish_a: MergeDishRef {
                id: a.id.clone(),
                name: a.name.clone(),
                variation_count: counts.get(&a.id).copied().unwrap_or(0),
            },
            dish_b: MergeDishRef {
                id: b.id.clone(),
                name: b.name.clone(),
                variation_count: counts.get(&b.id).copied().unwrap_or(0),
            },
            status: dec.status,
            reason: dec.reason,
            shared_core_count: dec.shared_core_count,
            total_core_count: dec.total_core_count,
            name_match: dec.name_match,
            created_at: dec.created_at,
            decided_at: dec.decided_at,
            version: dec.version,
        });
    }
    Ok(out)
}

fn load_ingredients(tx: &Tx<'_>, s: Schema, recipe_id: &str) -> DbResult<Vec<Ingredient>> {
    let rows: Vec<SelectRecipeIngredient> = tx
        .select(())
        .from(s.recipe_ingredient)
        .r#where(eq(s.recipe_ingredient.recipe_id, recipe_id))
        .order_by(asc(s.recipe_ingredient.position))
        .all()?;
    Ok(rows.iter().map(ingredient_from_row).collect())
}

fn load_steps(tx: &Tx<'_>, s: Schema, recipe_id: &str) -> DbResult<Vec<Step>> {
    let rows: Vec<SelectRecipeStep> = tx
        .select(())
        .from(s.recipe_step)
        .r#where(eq(s.recipe_step.recipe_id, recipe_id))
        .order_by(asc(s.recipe_step.position))
        .all()?;
    Ok(rows.iter().map(step_from_row).collect())
}

/// A recipe as the change feed sends it: the fields of `GET /v1/recipes/{id}` that are its own.
/// `variations` and `mergeSuggestions` belong to its dish, and `nutrition` changes with
/// ingredient links and USDA loads; a device asks the server for those.
pub fn sync_record(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<serde_json::Value>> {
    let Some(row) = find_recipe_row(tx, s, id)? else {
        return Ok(None);
    };
    let dish: SelectDish = tx
        .select(())
        .from(s.dish)
        .r#where(eq(s.dish.id, &row.dish_id))
        .get()?
        .ok_or_else(|| vanished("the recipe's dish"))?;
    let sources = find_recipe_sources(tx, s, id)?;
    let primary = sources.first();
    Ok(Some(serde_json::json!({
        "id": row.id,
        "dishId": row.dish_id,
        "dishName": dish.name,
        "variationLabel": row.label,
        "derivedFromRecipeId": row.derived_from_recipe_id,
        "builtIn": is_built_in_sources(&sources),
        "name": row.name,
        "description": row.description,
        "sourceUrl": primary.and_then(|src| src.raw_url.as_ref().or(src.canonical_url.as_ref())),
        "sourceName": primary.and_then(|src| src.source_name.as_ref()),
        "imageUrl": row.image_path.as_ref().map(|_| image_url(&row.id)),
        "imageSourceUrl": row.image_source_url,
        "videoUrl": row.video_url,
        "servings": row.servings_owner.or(row.servings),
        "servingsSaid": row.servings_owner.is_some(),
        "yieldText": row.yield_text,
        "servingSize": row.serving_size,
        "totalMinutes": row.total_minutes,
        "prepMinutes": row.prep_minutes,
        "cookMinutes": row.cook_minutes,
        "category": row.category,
        "course": row.course,
        "area": row.area,
        "cuisine": row.cuisine,
        "tags": row.tags,
        "ingredients": load_ingredients(tx, s, id)?,
        "steps": load_steps(tx, s, id)?,
        "nutritionFromPage": row.declared_nutrition.as_ref().and_then(PageNutrition::from_declared),
        "declaredNutrition": row.declared_nutrition,
        "contentFingerprint": row.content_fingerprint,
        "sources": source_views(sources),
        "private": row.private,
        "createdAt": row.created_at,
        "updatedAt": row.updated_at,
        "deletedAt": row.deleted_at,
        "version": row.version,
    })))
}

fn source_views(sources: Vec<SelectRecipeSource>) -> Vec<RecipeSourceView> {
    sources
        .into_iter()
        .map(|src| RecipeSourceView {
            id: src.id,
            source_id: src.source_id,
            source_key: src.source_key,
            canonical_url: src.canonical_url,
            source_url: src.raw_url,
            source_name: src.source_name,
            created_at: src.created_at,
        })
        .collect()
}

pub fn hydrate_recipe(
    tx: &Tx<'_>,
    s: Schema,
    id: &str,
    import_outcome: Option<String>,
) -> DbResult<Option<RecipeRecord>> {
    let Some(row) = find_recipe_row(tx, s, id)? else {
        return Ok(None);
    };
    let dish: SelectDish = tx
        .select(())
        .from(s.dish)
        .r#where(eq(s.dish.id, &row.dish_id))
        .get()?
        .ok_or_else(|| vanished("the recipe's dish"))?;

    let sources = find_recipe_sources(tx, s, &row.id)?;
    let built_in = is_built_in_sources(&sources);
    let primary_source = sources.first();
    let source_url =
        primary_source.and_then(|src| src.raw_url.clone().or_else(|| src.canonical_url.clone()));
    let source_name = primary_source.and_then(|src| src.source_name.clone());

    let ingredients = load_ingredients(tx, s, &row.id)?;

    let steps = load_steps(tx, s, &row.id)?;

    // Sibling variations under the same dish.
    let sibling_rows: Vec<SelectRecipe> = tx
        .select(())
        .from(s.recipe)
        .r#where(and(
            eq(s.recipe.dish_id, &row.dish_id),
            is_null(s.recipe.deleted_at),
        ))
        .order_by((asc(s.recipe.created_at), asc(s.recipe.id)))
        .all()?;
    let mut variations = Vec::with_capacity(sibling_rows.len());
    for sib in sibling_rows {
        let sib_sources = find_recipe_sources(tx, s, &sib.id)?;
        variations.push(VariationSummary {
            id: sib.id,
            name: sib.name,
            variation_label: sib.label,
            source_name: sib_sources.first().and_then(|src| src.source_name.clone()),
            servings: sib.servings_owner.or(sib.servings),
            total_minutes: sib.total_minutes,
            derived_from_recipe_id: sib.derived_from_recipe_id,
            source_count: sib_sources.len(),
            built_in: is_built_in_sources(&sib_sources),
            created_at: sib.created_at,
        });
    }

    let pending_decisions: Vec<SelectDishMergeDecision> = tx
        .select(())
        .from(s.dish_merge_decision)
        .r#where(and(
            eq(s.dish_merge_decision.status, "pending"),
            or(
                eq(s.dish_merge_decision.dish_a_id, &row.dish_id),
                eq(s.dish_merge_decision.dish_b_id, &row.dish_id),
            ),
        ))
        .order_by(desc(s.dish_merge_decision.created_at))
        .all()?;
    let merge_suggestions = hydrate_merge_suggestions(tx, s, pending_decisions)?;

    let nutrition_from_page = row
        .declared_nutrition
        .as_ref()
        .and_then(PageNutrition::from_declared);
    let (_, nutrition) = super::nutrition::for_recipe(tx, s, &row)?;
    let known = nutrition.per_serving.as_ref();
    let estimate = match known.and_then(|known| known.protein_g) {
        Some(_) => None,
        None => super::nutrition::estimate(tx, s, &row)?,
    };

    Ok(Some(RecipeRecord {
        image_url: row.image_path.as_ref().map(|_| image_url(&row.id)),
        servings: row.servings_owner.or(row.servings),
        source_servings: row.servings,
        servings_said: row.servings_owner.is_some(),
        servings_owner: row.servings_owner,
        id: row.id,
        dish_id: row.dish_id,
        dish_name: dish.name,
        variation_label: row.label,
        derived_from_recipe_id: row.derived_from_recipe_id,
        built_in,
        name: row.name,
        description: row.description,
        source_url,
        source_name,
        image_source_url: row.image_source_url,
        image_path: row.image_path,
        video_url: row.video_url,
        yield_text: row.yield_text,
        serving_size: row.serving_size,
        total_minutes: row.total_minutes,
        prep_minutes: row.prep_minutes,
        cook_minutes: row.cook_minutes,
        category: row.category,
        course: row.course,
        area: row.area,
        cuisine: row.cuisine,
        tags: row.tags,
        ingredients,
        steps,
        nutrition_from_page,
        declared_nutrition: row.declared_nutrition,
        nutrition,
        estimate,
        content_fingerprint: row.content_fingerprint,
        sources: source_views(sources),
        variations,
        merge_suggestions,
        import_outcome,
        private: row.private,
        created_at: row.created_at,
        updated_at: row.updated_at,
        deleted_at: row.deleted_at,
        version: row.version,
        search_text: row.search_text,
    }))
}

#[derive(Default)]
pub struct ListFilter<'a> {
    pub q: Option<&'a str>,
    pub tag: Option<&'a str>,
    pub source: Option<&'a str>,
    pub course: Option<&'a str>,
    pub cuisine: Option<&'a str>,
    pub include_deleted: bool,
}

pub fn list_recipe_summaries(
    tx: &Tx<'_>,
    s: Schema,
    filter: &ListFilter<'_>,
) -> DbResult<Vec<RecipeSummary>> {
    let rows: Vec<SelectRecipe> = tx
        .select(())
        .from(s.recipe)
        .r#where((!filter.include_deleted).then(|| is_null(s.recipe.deleted_at)))
        .order_by((desc(s.recipe.created_at), desc(s.recipe.id)))
        .all()?;

    let dish_rows: Vec<SelectDish> = tx.select(()).from(s.dish).all()?;
    let dishes: HashMap<String, SelectDish> =
        dish_rows.into_iter().map(|d| (d.id.clone(), d)).collect();

    let all_sources: Vec<SelectRecipeSource> = tx
        .select(())
        .from(s.recipe_source)
        .order_by((asc(s.recipe_source.created_at), asc(s.recipe_source.id)))
        .all()?;
    let mut sources_by_recipe: HashMap<String, Vec<SelectRecipeSource>> = HashMap::new();
    for src in all_sources {
        sources_by_recipe
            .entry(src.recipe_id.clone())
            .or_default()
            .push(src);
    }

    let mut active_variations_per_dish: HashMap<String, usize> = HashMap::new();
    for r in &rows {
        if r.deleted_at.is_none() {
            *active_variations_per_dish
                .entry(r.dish_id.clone())
                .or_default() += 1;
        }
    }
    if filter.include_deleted {
        // Compute exact active variation count across all non-deleted rows.
        active_variations_per_dish.clear();
        let active: Vec<SelectRecipe> = tx
            .select(())
            .from(s.recipe)
            .r#where(is_null(s.recipe.deleted_at))
            .all()?;
        for r in active {
            *active_variations_per_dish.entry(r.dish_id).or_default() += 1;
        }
    }

    let ing_rows: Vec<SelectRecipeIngredient> = tx.select(()).from(s.recipe_ingredient).all()?;
    let mut ing_counts: HashMap<String, usize> = HashMap::new();
    for row in ing_rows {
        *ing_counts.entry(row.recipe_id).or_default() += 1;
    }

    let step_rows: Vec<SelectRecipeStep> = tx.select(()).from(s.recipe_step).all()?;
    let mut step_counts: HashMap<String, usize> = HashMap::new();
    for row in step_rows {
        *step_counts.entry(row.recipe_id).or_default() += 1;
    }

    // Put built-in coach catalog recipes first (in stable catalog order), then newest variations.
    let mut built_ins: Vec<(String, RecipeSummary)> = Vec::new();
    let mut others: Vec<RecipeSummary> = Vec::new();

    let q_lower = filter.q.map(str::to_lowercase);

    for row in rows {
        let sources = sources_by_recipe.remove(&row.id).unwrap_or_default();
        if let Some(wanted_source) = filter.source
            && !sources.iter().any(|src| src.source_id == wanted_source)
        {
            continue;
        }
        if let Some(wanted_course) = filter.course
            && row.course.as_deref() != Some(wanted_course)
        {
            continue;
        }
        if let Some(wanted_cuisine) = filter.cuisine
            && row.cuisine.as_deref() != Some(wanted_cuisine)
        {
            continue;
        }

        let source_name = sources.first().and_then(|src| src.source_name.clone());
        let dish_name = dishes
            .get(&row.dish_id)
            .map(|d| d.name.clone())
            .unwrap_or_else(|| row.name.clone());

        if let Some(ref q) = q_lower {
            let matches_q = [
                Some(row.name.as_str()),
                Some(dish_name.as_str()),
                row.cuisine.as_deref(),
                row.area.as_deref(),
                source_name.as_deref(),
            ]
            .into_iter()
            .flatten()
            .chain(row.tags.iter().map(String::as_str))
            .chain(sources.iter().filter_map(|s| s.source_name.as_deref()))
            .any(|field| field.to_lowercase().contains(q));
            if !matches_q {
                continue;
            }
        }
        if let Some(tag) = filter.tag {
            let matches_tag = row
                .tags
                .iter()
                .map(String::as_str)
                .chain(row.cuisine.as_deref())
                .chain(row.area.as_deref())
                .any(|own| own.eq_ignore_ascii_case(tag));
            if !matches_tag {
                continue;
            }
        }

        let built_in = is_built_in_sources(&sources);
        let created_at = row.created_at.clone();
        let summary = RecipeSummary {
            image_url: row.image_path.as_ref().map(|_| image_url(&row.id)),
            variation_count: active_variations_per_dish
                .get(&row.dish_id)
                .copied()
                .unwrap_or(0),
            source_count: sources.len(),
            ingredient_count: ing_counts.get(&row.id).copied().unwrap_or(0),
            step_count: step_counts.get(&row.id).copied().unwrap_or(0),
            id: row.id,
            dish_id: row.dish_id,
            dish_name,
            variation_label: row.label,
            built_in,
            name: row.name,
            source_name,
            servings: row.servings_owner.or(row.servings),
            total_minutes: row.total_minutes,
            course: row.course,
            area: row.area,
            cuisine: row.cuisine,
            tags: row.tags,
            private: row.private,
            updated_at: row.updated_at,
            deleted_at: row.deleted_at,
        };
        if built_in {
            built_ins.push((created_at, summary));
        } else {
            others.push(summary);
        }
    }

    built_ins.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out: Vec<RecipeSummary> = built_ins.into_iter().map(|(_, s)| s).collect();
    out.extend(others);
    Ok(out)
}

pub fn list_dishes(
    tx: &Tx<'_>,
    s: Schema,
    q: Option<&str>,
    course: Option<&str>,
    cuisine: Option<&str>,
    include_deleted: bool,
) -> DbResult<Vec<DishSummary>> {
    let dishes: Vec<SelectDish> = tx
        .select(())
        .from(s.dish)
        .r#where((!include_deleted).then(|| is_null(s.dish.deleted_at)))
        .order_by((asc(s.dish.created_at), asc(s.dish.id)))
        .all()?;

    let recipes: Vec<SelectRecipe> = tx
        .select(())
        .from(s.recipe)
        .r#where((!include_deleted).then(|| is_null(s.recipe.deleted_at)))
        .order_by((asc(s.recipe.created_at), asc(s.recipe.id)))
        .all()?;

    let sources: Vec<SelectRecipeSource> = tx
        .select(())
        .from(s.recipe_source)
        .order_by((asc(s.recipe_source.created_at), asc(s.recipe_source.id)))
        .all()?;
    let mut sources_by_recipe: HashMap<String, Vec<SelectRecipeSource>> = HashMap::new();
    for src in sources {
        sources_by_recipe
            .entry(src.recipe_id.clone())
            .or_default()
            .push(src);
    }

    let pending: Vec<SelectDishMergeDecision> = tx
        .select(())
        .from(s.dish_merge_decision)
        .r#where(eq(s.dish_merge_decision.status, "pending"))
        .all()?;
    let mut pending_counts: HashMap<String, usize> = HashMap::new();
    for dec in pending {
        *pending_counts.entry(dec.dish_a_id).or_default() += 1;
        *pending_counts.entry(dec.dish_b_id).or_default() += 1;
    }

    let mut by_dish: BTreeMap<String, Vec<VariationSummary>> = BTreeMap::new();
    for r in recipes {
        let srcs = sources_by_recipe.remove(&r.id).unwrap_or_default();
        by_dish
            .entry(r.dish_id)
            .or_default()
            .push(VariationSummary {
                id: r.id,
                name: r.name,
                variation_label: r.label,
                source_name: srcs.first().and_then(|s| s.source_name.clone()),
                servings: r.servings_owner.or(r.servings),
                total_minutes: r.total_minutes,
                derived_from_recipe_id: r.derived_from_recipe_id,
                source_count: srcs.len(),
                built_in: is_built_in_sources(&srcs),
                created_at: r.created_at,
            });
    }

    let q_lower = q.map(str::to_lowercase);
    let mut out = Vec::new();
    for dish in dishes {
        let variations = by_dish.remove(&dish.id).unwrap_or_default();
        if !include_deleted && variations.is_empty() {
            continue;
        }
        if let Some(wanted_course) = course
            && dish.primary_course.as_deref() != Some(wanted_course)
        {
            continue;
        }
        if let Some(wanted_cuisine) = cuisine
            && dish.cuisine.as_deref() != Some(wanted_cuisine)
        {
            continue;
        }
        if let Some(ref q) = q_lower {
            let matches_q = dish.name.to_lowercase().contains(q)
                || variations.iter().any(|v| v.name.to_lowercase().contains(q));
            if !matches_q {
                continue;
            }
        }
        out.push(DishSummary {
            variation_count: variations.len(),
            pending_merge_count: pending_counts.get(&dish.id).copied().unwrap_or(0),
            id: dish.id,
            name: dish.name,
            cuisine: dish.cuisine,
            primary_course: dish.primary_course,
            variations,
        });
    }
    Ok(out)
}

pub fn hydrate_dish(tx: &Tx<'_>, s: Schema, dish_id: &str) -> DbResult<Option<DishDetail>> {
    let dish: Option<SelectDish> = tx
        .select(())
        .from(s.dish)
        .r#where(eq(s.dish.id, dish_id))
        .get()?;
    let Some(dish) = dish else {
        return Ok(None);
    };
    let alias_rows: Vec<SelectDishNameAlias> = tx
        .select(())
        .from(s.dish_alias)
        .r#where(eq(s.dish_alias.dish_id, dish_id))
        .order_by(asc(s.dish_alias.key))
        .all()?;
    let aliases: Vec<String> = alias_rows.into_iter().map(|a| a.key).collect();
    let recipe_rows: Vec<SelectRecipe> = tx
        .select(())
        .from(s.recipe)
        .r#where(and(
            eq(s.recipe.dish_id, dish_id),
            is_null(s.recipe.deleted_at),
        ))
        .order_by((asc(s.recipe.created_at), asc(s.recipe.id)))
        .all()?;
    let mut variations = Vec::with_capacity(recipe_rows.len());
    for row in recipe_rows {
        if let Some(hydrated) = hydrate_recipe(tx, s, &row.id, None)? {
            variations.push(hydrated);
        }
    }
    let pending: Vec<SelectDishMergeDecision> = tx
        .select(())
        .from(s.dish_merge_decision)
        .r#where(and(
            eq(s.dish_merge_decision.status, "pending"),
            or(
                eq(s.dish_merge_decision.dish_a_id, dish_id),
                eq(s.dish_merge_decision.dish_b_id, dish_id),
            ),
        ))
        .order_by(desc(s.dish_merge_decision.created_at))
        .all()?;
    let merge_suggestions = hydrate_merge_suggestions(tx, s, pending)?;

    Ok(Some(DishDetail {
        variation_count: variations.len(),
        id: dish.id,
        name: dish.name,
        cuisine: dish.cuisine,
        primary_course: dish.primary_course,
        aliases,
        variations,
        merge_suggestions,
        deleted_at: dish.deleted_at,
        version: dish.version,
    }))
}

pub fn list_merge_suggestions(
    tx: &Tx<'_>,
    s: Schema,
    status: &str,
) -> DbResult<Vec<MergeSuggestionView>> {
    let rows: Vec<SelectDishMergeDecision> = tx
        .select(())
        .from(s.dish_merge_decision)
        .r#where(eq(s.dish_merge_decision.status, status))
        .order_by((
            desc(s.dish_merge_decision.created_at),
            asc(s.dish_merge_decision.id),
        ))
        .all()?;
    hydrate_merge_suggestions(tx, s, rows)
}

pub enum MergeActionOutcome<T> {
    Done(T),
    Stale,
    Missing,
    InvalidTarget,
}

pub fn accept_merge_suggestion(
    tx: &Tx<'_>,
    s: Schema,
    decision_id: &str,
    version: u32,
    target_dish_id: Option<&str>,
) -> DbResult<MergeActionOutcome<DishDetail>> {
    let decision: Option<SelectDishMergeDecision> = tx
        .select(())
        .from(s.dish_merge_decision)
        .r#where(eq(s.dish_merge_decision.id, decision_id))
        .get()?;
    let Some(decision) = decision else {
        return Ok(MergeActionOutcome::Missing);
    };

    let dish_a: Option<SelectDish> = tx
        .select(())
        .from(s.dish)
        .r#where(eq(s.dish.id, &decision.dish_a_id))
        .get()?;
    let dish_b: Option<SelectDish> = tx
        .select(())
        .from(s.dish)
        .r#where(eq(s.dish.id, &decision.dish_b_id))
        .get()?;
    let (Some(dish_a), Some(dish_b)) = (dish_a, dish_b) else {
        return Ok(MergeActionOutcome::Missing);
    };

    if decision.status == "accepted" && decision.version == version + 1 {
        let surviving = if dish_a.deleted_at.is_none() {
            &dish_a.id
        } else {
            &dish_b.id
        };
        let detail = hydrate_dish(tx, s, surviving)?.ok_or_else(|| vanished("the merged dish"))?;
        return Ok(MergeActionOutcome::Done(detail));
    }
    if decision.status != "pending" || decision.version != version {
        return Ok(MergeActionOutcome::Stale);
    }

    let (target, merged) = if let Some(preferred) = target_dish_id {
        if preferred == dish_a.id {
            (dish_a, dish_b)
        } else if preferred == dish_b.id {
            (dish_b, dish_a)
        } else {
            return Ok(MergeActionOutcome::InvalidTarget);
        }
    } else {
        let rows_a: Vec<SelectRecipe> = tx
            .select(())
            .from(s.recipe)
            .r#where(and(
                eq(s.recipe.dish_id, &dish_a.id),
                is_null(s.recipe.deleted_at),
            ))
            .all()?;
        let rows_b: Vec<SelectRecipe> = tx
            .select(())
            .from(s.recipe)
            .r#where(and(
                eq(s.recipe.dish_id, &dish_b.id),
                is_null(s.recipe.deleted_at),
            ))
            .all()?;
        let count_a = rows_a.len();
        let count_b = rows_b.len();
        let keep_a = (
            !dish_a.disambiguator.is_empty(),
            std::cmp::Reverse(count_a),
            &dish_a.created_at,
            &dish_a.id,
        ) <= (
            !dish_b.disambiguator.is_empty(),
            std::cmp::Reverse(count_b),
            &dish_b.created_at,
            &dish_b.id,
        );
        if keep_a {
            (dish_a, dish_b)
        } else {
            (dish_b, dish_a)
        }
    };

    let ts = now();

    // Move all variations from `merged` into `target`.
    let moved: Vec<SelectRecipe> = tx
        .select(())
        .from(s.recipe)
        .r#where(eq(s.recipe.dish_id, &merged.id))
        .all()?;
    tx.update(s.recipe)
        .set(
            UpdateRecipe::default()
                .with_dish_id(&target.id)
                .with_updated_at(&ts),
        )
        .r#where(eq(s.recipe.dish_id, &merged.id))
        .execute()?;
    for recipe in moved {
        touch(tx, s, EntityType::Recipe, &recipe.id)?;
    }

    // Move any aliases from `merged` to `target`.
    tx.update(s.dish_alias)
        .set(UpdateDishNameAlias::default().with_dish_id(&target.id))
        .r#where(eq(s.dish_alias.dish_id, &merged.id))
        .execute()?;

    // Record `merged.name_key` as a merge alias on `target` when distinct.
    if merged.name_key != target.name_key {
        tx.insert(s.dish_alias)
            .values([
                InsertDishNameAlias::new(&merged.name_key, &target.id, "merge")
                    .with_created_at(&ts),
            ])
            .on_conflict_do_nothing()
            .execute()?;
    }

    // Backfill cuisine/course on target if missing.
    let next_cuisine = target.cuisine.as_deref().or(merged.cuisine.as_deref());
    let next_course = target
        .primary_course
        .as_deref()
        .or(merged.primary_course.as_deref());
    tx.update(s.dish)
        .set(
            UpdateDish::default()
                .with_cuisine(set_nullable(next_cuisine))
                .with_primary_course(set_nullable(next_course))
                .with_updated_at(&ts)
                .with_version(target.version + 1),
        )
        .r#where(eq(s.dish.id, &target.id))
        .execute()?;

    // Mark decision accepted.
    tx.update(s.dish_merge_decision)
        .set(
            UpdateDishMergeDecision::default()
                .with_status("accepted")
                .with_decided_at(set_nullable(Some(ts.as_str())))
                .with_version(decision.version + 1),
        )
        .r#where(eq(s.dish_merge_decision.id, decision_id))
        .execute()?;

    // Re-point or remove other pending decisions referencing `merged`.
    let other_pending: Vec<SelectDishMergeDecision> = tx
        .select(())
        .from(s.dish_merge_decision)
        .r#where(and(
            eq(s.dish_merge_decision.status, "pending"),
            or(
                eq(s.dish_merge_decision.dish_a_id, &merged.id),
                eq(s.dish_merge_decision.dish_b_id, &merged.id),
            ),
        ))
        .all()?;
    for other in other_pending {
        let peer = if other.dish_a_id == merged.id {
            other.dish_b_id.clone()
        } else {
            other.dish_a_id.clone()
        };
        tx.delete(s.dish_merge_decision)
            .r#where(eq(s.dish_merge_decision.id, &other.id))
            .execute()?;
        if peer != target.id {
            let (new_a, new_b) = canonical_pair(&target.id, &peer);
            let new_id = uuid::Uuid::new_v4().to_string();
            tx.insert(s.dish_merge_decision)
                .values([InsertDishMergeDecision::new(
                    &new_id,
                    &new_a,
                    &new_b,
                    &other.reason,
                    other.shared_core_count,
                    other.total_core_count,
                )
                .with_name_match(other.name_match)
                .with_created_at(&other.created_at)])
                .on_conflict_do_nothing()
                .execute()?;
        }
    }

    // Soft-delete `merged` and disambiguate it so it never blocks future primary name_keys.
    tx.update(s.dish)
        .set(
            UpdateDish::default()
                .with_disambiguator(&merged.id)
                .with_deleted_at(set_nullable(Some(ts.as_str())))
                .with_updated_at(&ts)
                .with_version(merged.version + 1),
        )
        .r#where(eq(s.dish.id, &merged.id))
        .execute()?;

    let detail = hydrate_dish(tx, s, &target.id)?.ok_or_else(|| vanished("the target dish"))?;
    Ok(MergeActionOutcome::Done(detail))
}

pub fn reject_merge_suggestion(
    tx: &Tx<'_>,
    s: Schema,
    decision_id: &str,
    version: u32,
) -> DbResult<MergeActionOutcome<MergeSuggestionView>> {
    let decision: Option<SelectDishMergeDecision> = tx
        .select(())
        .from(s.dish_merge_decision)
        .r#where(eq(s.dish_merge_decision.id, decision_id))
        .get()?;
    let Some(decision) = decision else {
        return Ok(MergeActionOutcome::Missing);
    };
    if decision.status == "rejected" && decision.version == version + 1 {
        let mut views = hydrate_merge_suggestions(tx, s, vec![decision])?;
        let view = views.pop().ok_or_else(|| vanished("the merge decision"))?;
        return Ok(MergeActionOutcome::Done(view));
    }
    if decision.status != "pending" || decision.version != version {
        return Ok(MergeActionOutcome::Stale);
    }

    let ts = now();
    tx.update(s.dish_merge_decision)
        .set(
            UpdateDishMergeDecision::default()
                .with_status("rejected")
                .with_decided_at(set_nullable(Some(ts.as_str())))
                .with_version(decision.version + 1),
        )
        .r#where(eq(s.dish_merge_decision.id, decision_id))
        .execute()?;

    let updated: SelectDishMergeDecision = tx
        .select(())
        .from(s.dish_merge_decision)
        .r#where(eq(s.dish_merge_decision.id, decision_id))
        .get()?
        .ok_or_else(|| vanished("the updated merge decision"))?;
    let mut views = hydrate_merge_suggestions(tx, s, vec![updated])?;
    let view = views
        .pop()
        .ok_or_else(|| vanished("the updated merge decision"))?;
    Ok(MergeActionOutcome::Done(view))
}
