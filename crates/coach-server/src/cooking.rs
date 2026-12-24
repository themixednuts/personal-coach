//! Cook mode endpoints under `/v1/cooking`.
//!
//! `GET /v1/cooking/recipes/{id}` loads any non-deleted recipe variation from SQLite (`coach`,
//! `myplate`, `themealdb`, `import`, `owner`), returning ordered steps, parsed ingredients with
//! live pantry availability, and verified technique clips when available.
//!
//! `POST /v1/cooking/recipes/{id}/complete` atomically logs to `FoodLog` only when nutrition is
//! known (never inventing zero) and deducts matched ingredients from `PantryItem` +
//! `PantryConsumption` using exact unit conversions, with `requestId` idempotency. The logged
//! values are the recipe's effective per-serving nutrition (`recipe_nutrition::effective`):
//! USDA-computed when every line is counted and servings are set, else what the page or
//! MyPlate declared.

use std::collections::HashMap;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use coach_core::{
    cooking::{CookCompleteReceipt, PantryDeduction, PantrySkip, PantrySkipReason, food_entry},
    ingredient_line::IngredientUsage,
    lesson::{self, Lesson},
    nutrition::FoodEntry,
    recipe::DeclaredNutrition,
    recipe_nutrition::{NutritionView, RecipeNutrition},
    step_timer::{self, StepTimer},
    suggest::{
        Line, LineState, NotCountedReason, Pantry, Stock, compact_key, consume_line_state,
        match_key, staple_keys,
    },
    sync::EntityType,
    units::{Quantity, canonical_unit},
};
use drizzle::core::{
    asc,
    expr::{and, eq, is_null},
};
use serde::{Deserialize, Serialize};

use crate::foods::{today, valid_request_id};
use crate::preferences::current_pantry_staples;
use crate::recipes::{nutrition, store::image_url};
use crate::storage::{
    CoachDb, InsertCookCompletion, InsertFoodLog, InsertPantryConsumption, SelectCookCompletion,
    SelectDish, SelectFoodProduct, SelectPantryItem, SelectRecipe, SelectRecipeIngredient,
    SelectRecipeSource, SelectRecipeStep, StorageError, UpdatePantryItem, now,
};
use crate::sync::touch;

type Reply = (StatusCode, String);

const COUNT_UNIT: &str = "each";

pub fn routes(db: CoachDb) -> Router {
    Router::new()
        .route("/recipes/{id}", get(recipe))
        .route("/recipes/{id}/complete", post(complete))
        .with_state(db)
}

fn no_store() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    headers
}

fn unavailable(error: StorageError) -> Reply {
    eprintln!("Cooking storage unavailable: {error}");
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "Couldn't reach your recipe. Try again.".into(),
    )
}

fn invalid(message: impl Into<String>) -> Reply {
    (StatusCode::UNPROCESSABLE_ENTITY, message.into())
}

fn not_found() -> Reply {
    (StatusCode::NOT_FOUND, "Unknown recipe.".into())
}

// ---- Verified technique clips ----

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Clip {
    title: &'static str,
    url: &'static str,
    publisher: &'static str,
}

/// The verified clip for a step of a built-in `coach` recipe. Never invented for other recipes.
fn step_clip(sources: &[SelectRecipeSource], position: u16) -> Option<Clip> {
    let coach = sources.iter().find(|src| src.source_id == "coach")?;
    matches!(
        (coach.source_key.as_str(), position),
        ("pollo-guisado", 4) | ("chicken-rice-skillet", 5)
    )
    .then_some(Clip {
        title: "How to use a food thermometer",
        url: "https://ask.fsis.usda.gov/article/How-to-use-a-food-thermometer",
        publisher: "USDA Food Safety and Inspection Service",
    })
}

// ---- GET /v1/cooking/recipes/{id} ----

#[derive(Deserialize)]
struct StepQuery {
    step: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum PantryLineStatus {
    Have,
    Short,
    None,
    AmountUnknown,
    NotCounted,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct IngredientPantryView {
    status: PantryLineStatus,
    not_counted_reason: Option<NotCountedReason>,
    short: Option<Quantity>,
    short_unit: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct CookIngredientView {
    position: u16,
    section: Option<String>,
    line: String,
    quantity: Option<Quantity>,
    quantity_max: Option<Quantity>,
    unit: Option<String>,
    item: Option<String>,
    note: Option<String>,
    usage: IngredientUsage,
    pantry: IngredientPantryView,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct CookStepView {
    position: u16,
    number: usize,
    section: Option<String>,
    text: String,
    cue: Option<String>,
    /// The times its words state, each with a name. Only a step without any falls back on the
    /// minutes recorded for it.
    timers: Vec<StepTimer>,
    /// Our own lessons for what this step asks, from its words.
    lessons: Vec<Lesson>,
    clip: Option<Clip>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct CookRecipeView {
    id: String,
    dish_id: String,
    dish_name: String,
    variation_label: Option<String>,
    name: String,
    image_url: Option<String>,
    video_url: Option<String>,
    source_name: Option<String>,
    servings: Option<u32>,
    yield_text: Option<String>,
    serving_size: Option<String>,
    total_minutes: Option<u32>,
    prep_minutes: Option<u32>,
    cook_minutes: Option<u32>,
    declared_nutrition: Option<DeclaredNutrition>,
    /// Same as `GET /v1/recipes/{id}`'s `nutrition`.
    nutrition: NutritionView,
    can_log_food: bool,
    ingredients: Vec<CookIngredientView>,
    steps: Vec<CookStepView>,
    step: usize,
    step_count: usize,
    back: Option<usize>,
    next: Option<usize>,
    clip: Option<Clip>,
}

fn step_timers(text: &str, minutes: Option<u32>) -> Vec<StepTimer> {
    let stated = step_timer::for_step(text);
    match minutes.and_then(|n| n.checked_mul(60)) {
        Some(seconds) if stated.is_empty() && seconds > 0 => vec![StepTimer {
            label: None,
            seconds,
            max_seconds: None,
        }],
        _ => stated,
    }
}

/// The diary entry for `servings_eaten` servings at the recipe's effective nutrition, or the
/// factual reason there is none. Unknown values are never logged as zero.
fn meal_entry(
    recipe: &SelectRecipe,
    computed: &RecipeNutrition,
    servings_eaten: f64,
) -> Result<FoodEntry, String> {
    let entry = nutrition::effective(computed, recipe).and_then(|effective| {
        let serving_size = match effective.basis {
            coach_core::suggest::NutritionBasis::Computed => recipe.serving_size.as_deref(),
            _ => recipe
                .declared_nutrition
                .as_ref()
                .and_then(|declared| declared.serving_size.as_deref())
                .or(recipe.serving_size.as_deref()),
        };
        food_entry(
            &recipe.name,
            effective.basis,
            effective.per_serving.as_ref()?,
            serving_size,
            servings_eaten,
        )
    });
    entry.ok_or_else(|| {
        if computed.macros_known() && nutrition::servings(recipe).is_none() {
            "Servings aren't set, so a serving's nutrition is unknown.".to_owned()
        } else if !computed.missing.is_empty() {
            match computed.missing.len() {
                1 => "1 ingredient isn't counted yet, so this recipe's nutrition is unknown."
                    .to_owned(),
                n => format!(
                    "{n} ingredients aren't counted yet, so this recipe's nutrition is unknown."
                ),
            }
        } else {
            "No nutrition data is recorded for this recipe.".to_owned()
        }
    })
}

fn brand_maps(
    products: Vec<SelectFoodProduct>,
) -> (HashMap<String, String>, HashMap<String, String>) {
    let mut by_id = HashMap::new();
    let mut by_gtin = HashMap::new();
    for product in products {
        if let Some(brand) = product.payload.brand {
            by_id.insert(product.id, brand.clone());
            if let Some(gtin) = product.gtin {
                by_gtin.insert(gtin, brand);
            }
        }
    }
    (by_id, by_gtin)
}

async fn recipe(
    State(db): State<CoachDb>,
    Path(id): Path<String>,
    Query(query): Query<StepQuery>,
) -> Result<(HeaderMap, Json<CookRecipeView>), Reply> {
    let requested_step = query.step.unwrap_or(1);
    let loaded = db
        .read(move |tx, s| {
            let row: Option<SelectRecipe> = tx
                .select(())
                .from(s.recipe)
                .r#where(and(eq(s.recipe.id, &id), is_null(s.recipe.deleted_at)))
                .get()?;
            let Some(row) = row else {
                return Ok(None);
            };
            let dish: Option<SelectDish> = tx
                .select(())
                .from(s.dish)
                .r#where(eq(s.dish.id, &row.dish_id))
                .get()?;
            let sources: Vec<SelectRecipeSource> = tx
                .select(())
                .from(s.recipe_source)
                .r#where(eq(s.recipe_source.recipe_id, &row.id))
                .order_by((asc(s.recipe_source.created_at), asc(s.recipe_source.id)))
                .all()?;
            let ingredient_rows: Vec<SelectRecipeIngredient> = tx
                .select(())
                .from(s.recipe_ingredient)
                .r#where(eq(s.recipe_ingredient.recipe_id, &row.id))
                .order_by(asc(s.recipe_ingredient.position))
                .all()?;
            let step_rows: Vec<SelectRecipeStep> = tx
                .select(())
                .from(s.recipe_step)
                .r#where(eq(s.recipe_step.recipe_id, &row.id))
                .order_by(asc(s.recipe_step.position))
                .all()?;
            let pantry_rows: Vec<SelectPantryItem> = tx
                .select(())
                .from(s.pantry_item)
                .r#where(is_null(s.pantry_item.deleted_at))
                .all()?;
            let products: Vec<SelectFoodProduct> = tx.select(()).from(s.food_product).all()?;
            let pantry_staples = current_pantry_staples(tx, s)?;
            let nutrition = nutrition::for_recipe(tx, s, &row)?;
            Ok(Some((
                row,
                dish,
                sources,
                ingredient_rows,
                step_rows,
                pantry_rows,
                products,
                pantry_staples,
                nutrition,
            )))
        })
        .await
        .map_err(unavailable)?;

    let Some((
        row,
        dish,
        sources,
        ingredient_rows,
        step_rows,
        pantry_rows,
        products,
        pantry_staples,
        (computed, nutrition_view),
    )) = loaded
    else {
        return Err(not_found());
    };

    let step_count = step_rows.len();
    let finish = step_count + 1;
    if !(1..=finish).contains(&requested_step) {
        return Err(not_found());
    }

    let (brand_by_id, brand_by_gtin) = brand_maps(products);
    let pantry = Pantry::new(pantry_rows.into_iter().filter_map(|item| {
        let brand = item
            .product_id
            .as_deref()
            .and_then(|id| brand_by_id.get(id))
            .or_else(|| {
                item.gtin
                    .as_deref()
                    .and_then(|gtin| brand_by_gtin.get(gtin))
            })
            .map(String::as_str);
        Stock::new(
            &item.name,
            brand,
            Quantity::from_milli(item.quantity_milli)?,
            &item.unit,
        )
    }));
    let staples = staple_keys(&pantry_staples);
    let mut remaining_stock: HashMap<String, Vec<(Quantity, String)>> = HashMap::new();

    let mut ingredients = Vec::with_capacity(ingredient_rows.len());
    for ing in ingredient_rows {
        let usage = IngredientUsage::parse(&ing.usage).unwrap_or(IngredientUsage::Needed);
        let quantity = ing.quantity_milli.and_then(Quantity::from_milli);
        let quantity_max = ing.quantity_max_milli.and_then(Quantity::from_milli);
        let line = Line {
            position: ing.position,
            line: ing.line.clone(),
            item: ing.item.clone(),
            quantity,
            unit: ing.unit.clone(),
            usage,
        };
        let key = line.key();
        let not_counted_reason = match usage {
            IngredientUsage::Optional => Some(NotCountedReason::Optional),
            IngredientUsage::Garnish => Some(NotCountedReason::Garnish),
            _ => key
                .as_deref()
                .is_some_and(|k| staples.contains(&compact_key(k)))
                .then_some(NotCountedReason::Staple)
                .or_else(|| {
                    (usage == IngredientUsage::ToTaste && quantity.is_none())
                        .then_some(NotCountedReason::ToTaste)
                }),
        };
        let pantry_view = if let Some(reason) = not_counted_reason {
            IngredientPantryView {
                status: PantryLineStatus::NotCounted,
                not_counted_reason: Some(reason),
                short: None,
                short_unit: None,
            }
        } else {
            let (state, shortfall) =
                consume_line_state(&line, key.as_deref(), &pantry, &mut remaining_stock);
            let unit = ing
                .unit
                .as_deref()
                .and_then(canonical_unit)
                .unwrap_or_else(|| COUNT_UNIT.to_owned());
            let status = match state {
                LineState::Enough => PantryLineStatus::Have,
                LineState::Short => PantryLineStatus::Short,
                LineState::None => PantryLineStatus::None,
                LineState::AmountUnknown => PantryLineStatus::AmountUnknown,
            };
            let short_unit = shortfall.map(|_| unit);
            IngredientPantryView {
                status,
                not_counted_reason: None,
                short: shortfall,
                short_unit,
            }
        };
        ingredients.push(CookIngredientView {
            position: ing.position,
            section: ing.section,
            line: ing.line,
            quantity,
            quantity_max,
            unit: ing.unit,
            item: ing.item,
            note: ing.note,
            usage,
            pantry: pantry_view,
        });
    }

    let steps: Vec<CookStepView> = step_rows
        .into_iter()
        .map(|s| CookStepView {
            position: s.position,
            number: usize::from(s.position) + 1,
            section: s.section,
            lessons: lesson::for_step(&s.text),
            timers: step_timers(&s.text, s.minutes),
            text: s.text,
            cue: s.cue,
            clip: step_clip(&sources, s.position),
        })
        .collect();
    let current_clip = steps
        .get(requested_step.saturating_sub(1))
        .and_then(|s| s.clip.clone());
    let can_log_food = meal_entry(&row, &computed, 1.0).is_ok();
    let view = CookRecipeView {
        image_url: row.image_path.as_deref().map(|_| image_url(&row.id)),
        source_name: sources.first().and_then(|src| src.source_name.clone()),
        dish_name: dish.map_or_else(|| row.name.clone(), |d| d.name),
        id: row.id,
        dish_id: row.dish_id,
        variation_label: row.label,
        name: row.name,
        video_url: row.video_url,
        servings: row.servings_owner.or(row.servings),
        yield_text: row.yield_text,
        serving_size: row.serving_size,
        total_minutes: row.total_minutes,
        prep_minutes: row.prep_minutes,
        cook_minutes: row.cook_minutes,
        declared_nutrition: row.declared_nutrition,
        nutrition: nutrition_view,
        can_log_food,
        ingredients,
        steps,
        step: requested_step,
        step_count,
        back: (requested_step > 1).then_some(requested_step - 1),
        next: (requested_step < finish).then_some(requested_step + 1),
        clip: current_clip,
    };
    Ok((no_store(), Json(view)))
}

// ---- POST /v1/cooking/recipes/{id}/complete ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CompleteInput {
    request_id: String,
    #[serde(default)]
    servings_eaten: Option<f64>,
    #[serde(default)]
    deduct_pantry: Option<bool>,
    #[serde(default)]
    day: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CanonicalCompleteRequest {
    recipe_id: String,
    servings_eaten_hundredths: u32,
    deduct_pantry: bool,
    day: String,
}

enum Completed {
    Created(Box<CookCompleteReceipt>),
    Existing(Box<CookCompleteReceipt>),
    Conflict,
    Missing,
}

struct PantrySlot {
    id: String,
    name: String,
    unit: String,
    remaining: Quantity,
    version: u32,
    expires_on: Option<String>,
    added_at: String,
}

async fn complete(
    State(db): State<CoachDb>,
    Path(id): Path<String>,
    Json(input): Json<CompleteInput>,
) -> Result<Response, Reply> {
    if !valid_request_id(&input.request_id) {
        return Err(invalid("Reload and try again."));
    }
    let servings_eaten = input.servings_eaten.unwrap_or(1.0);
    if !servings_eaten.is_finite() || !(0.01..=100.0).contains(&servings_eaten) {
        return Err(invalid("Enter servings eaten between 0.01 and 100."));
    }
    let servings_eaten_hundredths = (servings_eaten * 100.0).round() as u32;
    let servings_eaten = f64::from(servings_eaten_hundredths) / 100.0;
    let deduct_pantry = input.deduct_pantry.unwrap_or(true);
    let day = match input.day.as_deref().map(str::trim) {
        None | Some("") => today().to_string(),
        Some(raw) if raw.len() == 10 && raw.parse::<jiff::civil::Date>().is_ok() => raw.to_owned(),
        Some(_) => return Err(invalid("Choose a valid diary day (YYYY-MM-DD).")),
    };

    let canonical = CanonicalCompleteRequest {
        recipe_id: id.clone(),
        servings_eaten_hundredths,
        deduct_pantry,
        day: day.clone(),
    };
    let request_body =
        serde_json::to_string(&canonical).map_err(|error| unavailable(error.into()))?;
    let request_id = input.request_id;

    let outcome = db
        .write(move |tx, s| {
            let completions = s.cook_completion;
            let existing: Option<SelectCookCompletion> = tx
                .select(())
                .from(completions)
                .r#where(eq(completions.request_id, &request_id))
                .get()?;
            if let Some(existing) = existing {
                if existing.request_body != request_body {
                    return Ok(Completed::Conflict);
                }
                return Ok(Completed::Existing(Box::new(existing.response)));
            }

            let recipe: Option<SelectRecipe> = tx
                .select(())
                .from(s.recipe)
                .r#where(and(eq(s.recipe.id, &id), is_null(s.recipe.deleted_at)))
                .get()?;
            let Some(recipe) = recipe else {
                return Ok(Completed::Missing);
            };

            let (computed, _) = nutrition::for_recipe(tx, s, &recipe)?;
            let (food_logged, food_log_entry, food_skipped_reason) =
                match meal_entry(&recipe, &computed, servings_eaten) {
                    Ok(entry) => {
                        let food_req = format!("cook:{request_id}");
                        tx.insert(s.food_log)
                            .values([InsertFoodLog::new(&food_req, &day, entry.clone())])
                            .on_conflict_do_nothing()
                            .execute()?;
                        touch(tx, s, EntityType::FoodLog, &food_req)?;
                        (true, Some(entry), None)
                    }
                    Err(reason) => (false, None, Some(reason)),
                };

            let mut pantry_deducted = Vec::new();
            let mut pantry_skipped = Vec::new();

            if deduct_pantry {
                let ingredient_rows: Vec<SelectRecipeIngredient> = tx
                    .select(())
                    .from(s.recipe_ingredient)
                    .r#where(eq(s.recipe_ingredient.recipe_id, &recipe.id))
                    .order_by(asc(s.recipe_ingredient.position))
                    .all()?;
                let pantry_staples = current_pantry_staples(tx, s)?;
                let staples = staple_keys(&pantry_staples);
                let pantry_rows: Vec<SelectPantryItem> = tx
                    .select(())
                    .from(s.pantry_item)
                    .r#where(is_null(s.pantry_item.deleted_at))
                    .all()?;
                let products: Vec<SelectFoodProduct> = tx.select(()).from(s.food_product).all()?;
                let (brand_by_id, brand_by_gtin) = brand_maps(products);

                let mut slots_by_key: HashMap<String, Vec<PantrySlot>> = HashMap::new();
                for item in pantry_rows {
                    let Some(remaining) =
                        Quantity::from_milli(item.quantity_milli).filter(|qty| !qty.is_zero())
                    else {
                        continue;
                    };
                    let brand = item
                        .product_id
                        .as_deref()
                        .and_then(|pid| brand_by_id.get(pid))
                        .or_else(|| item.gtin.as_deref().and_then(|g| brand_by_gtin.get(g)))
                        .map(String::as_str);
                    let Some(key) = match_key(&item.name, brand) else {
                        continue;
                    };
                    let unit = canonical_unit(&item.unit).unwrap_or(item.unit);
                    slots_by_key
                        .entry(compact_key(&key))
                        .or_default()
                        .push(PantrySlot {
                            id: item.id,
                            name: item.name,
                            unit,
                            remaining,
                            version: item.version,
                            expires_on: item.expires_on,
                            added_at: item.added_at,
                        });
                }
                for slots in slots_by_key.values_mut() {
                    slots.sort_by(|a, b| {
                        (a.expires_on.is_none(), &a.expires_on, &a.added_at, &a.id).cmp(&(
                            b.expires_on.is_none(),
                            &b.expires_on,
                            &b.added_at,
                            &b.id,
                        ))
                    });
                }

                let ts = now();
                for ing in ingredient_rows {
                    let usage =
                        IngredientUsage::parse(&ing.usage).unwrap_or(IngredientUsage::Needed);
                    match usage {
                        IngredientUsage::Optional => {
                            pantry_skipped.push(PantrySkip {
                                position: ing.position,
                                line: ing.line,
                                reason: PantrySkipReason::Optional,
                            });
                            continue;
                        }
                        IngredientUsage::Garnish => {
                            pantry_skipped.push(PantrySkip {
                                position: ing.position,
                                line: ing.line,
                                reason: PantrySkipReason::Garnish,
                            });
                            continue;
                        }
                        IngredientUsage::ToTaste if ing.quantity_milli.is_none() => {
                            pantry_skipped.push(PantrySkip {
                                position: ing.position,
                                line: ing.line,
                                reason: PantrySkipReason::ToTaste,
                            });
                            continue;
                        }
                        _ => {}
                    }

                    let key = ing
                        .item
                        .as_deref()
                        .and_then(|item| match_key(item, None))
                        .or_else(|| match_key(&ing.line, None));
                    let Some(key) = key else {
                        pantry_skipped.push(PantrySkip {
                            position: ing.position,
                            line: ing.line,
                            reason: PantrySkipReason::NoMatchKey,
                        });
                        continue;
                    };
                    let compact = compact_key(&key);
                    if staples.contains(&compact) {
                        pantry_skipped.push(PantrySkip {
                            position: ing.position,
                            line: ing.line,
                            reason: PantrySkipReason::Staple,
                        });
                        continue;
                    }
                    let Some(mut needed) = ing
                        .quantity_milli
                        .and_then(Quantity::from_milli)
                        .filter(|qty| !qty.is_zero())
                    else {
                        pantry_skipped.push(PantrySkip {
                            position: ing.position,
                            line: ing.line,
                            reason: PantrySkipReason::NoQuantity,
                        });
                        continue;
                    };
                    let line_unit = ing
                        .unit
                        .as_deref()
                        .and_then(canonical_unit)
                        .unwrap_or_else(|| COUNT_UNIT.to_owned());

                    let Some(slots) = slots_by_key.get_mut(&compact) else {
                        pantry_skipped.push(PantrySkip {
                            position: ing.position,
                            line: ing.line,
                            reason: PantrySkipReason::NotInPantry,
                        });
                        continue;
                    };

                    let mut deducted_any = false;
                    let mut had_unit_mismatch = false;
                    for (slot_idx, slot) in slots.iter_mut().enumerate() {
                        if needed.is_zero() {
                            break;
                        }
                        if slot.remaining.is_zero() {
                            continue;
                        }
                        let Some(needed_in_slot) = needed.convert(&line_unit, &slot.unit) else {
                            had_unit_mismatch = true;
                            continue;
                        };
                        let take = needed_in_slot.min(slot.remaining);
                        if take.is_zero() {
                            continue;
                        }
                        let next_remaining = slot.remaining.saturating_sub(take);
                        slot.remaining = next_remaining;
                        slot.version += 1;

                        tx.update(s.pantry_item)
                            .set(
                                UpdatePantryItem::default()
                                    .with_quantity_milli(next_remaining.milli())
                                    .with_version(slot.version)
                                    .with_updated_at(&ts),
                            )
                            .r#where(eq(s.pantry_item.id, &slot.id))
                            .execute()?;
                        touch(tx, s, EntityType::PantryItem, &slot.id)?;

                        let consume_req = format!("cook:{request_id}:{}:{slot_idx}", ing.position);
                        tx.insert(s.pantry_consumption)
                            .values([InsertPantryConsumption::new(
                                &consume_req,
                                &slot.id,
                                take.milli(),
                                &slot.unit,
                                take.milli(),
                            )])
                            .on_conflict_do_nothing()
                            .execute()?;

                        pantry_deducted.push(PantryDeduction {
                            position: ing.position,
                            line: ing.line.clone(),
                            item_id: slot.id.clone(),
                            item_name: slot.name.clone(),
                            deducted: take,
                            unit: slot.unit.clone(),
                            remaining: next_remaining,
                        });
                        deducted_any = true;
                        if let Some(taken_in_line) = take.convert(&slot.unit, &line_unit) {
                            needed = needed.saturating_sub(taken_in_line);
                        } else {
                            needed = Quantity::ZERO;
                        }
                    }

                    if !deducted_any {
                        pantry_skipped.push(PantrySkip {
                            position: ing.position,
                            line: ing.line,
                            reason: if had_unit_mismatch {
                                PantrySkipReason::UnitMismatch
                            } else {
                                PantrySkipReason::NotInPantry
                            },
                        });
                    }
                }
            }

            let receipt = CookCompleteReceipt {
                recipe_id: recipe.id.clone(),
                recipe_name: recipe.name,
                day: day.clone(),
                servings_eaten,
                food_logged,
                food_log_entry,
                food_skipped_reason,
                deduct_pantry,
                pantry_deducted,
                pantry_skipped,
            };

            tx.insert(completions)
                .values([InsertCookCompletion::new(
                    &request_id,
                    &request_body,
                    &recipe.id,
                    &day,
                    receipt.clone(),
                )])
                .execute()?;

            Ok(Completed::Created(Box::new(receipt)))
        })
        .await
        .map_err(unavailable)?;

    Ok(match outcome {
        Completed::Created(receipt) => (StatusCode::CREATED, no_store(), Json(receipt)).into_response(),
        Completed::Existing(receipt) => (StatusCode::OK, no_store(), Json(receipt)).into_response(),
        Completed::Conflict => (
            StatusCode::CONFLICT,
            "This cook completion was already recorded with different details. Reload and try again.",
        )
            .into_response(),
        Completed::Missing => not_found().into_response(),
    })
}

#[cfg(test)]
mod tests {
    use coach_core::{
        food::Nutrients,
        ingredient_line::parse as parse_ingredient,
        recipe::{DeclaredNutrition, DeclaredNutritionBasis},
    };
    use serde_json::{Value, json};

    use super::*;
    use crate::foods::tests::temp_db;
    use crate::recipes::store::{
        IngredientDraft, RecipeDraft, StepDraft, ingest_draft, seed_catalog,
    };
    use crate::storage::{InsertPantryItem, SelectPantryConsumption};

    async fn read_body(response: Response) -> (StatusCode, Value) {
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn post_complete(db: &CoachDb, id: &str, body: Value) -> (StatusCode, Value) {
        let res = match complete(
            State(db.clone()),
            Path(id.to_owned()),
            Json(serde_json::from_value(body).unwrap()),
        )
        .await
        {
            Ok(r) => r,
            Err(reply) => reply.into_response(),
        };
        read_body(res).await
    }

    fn sample_draft(
        id: &str,
        source_id: &str,
        name: &str,
        lines: &[&str],
        nutrition: Option<DeclaredNutrition>,
    ) -> RecipeDraft {
        RecipeDraft {
            preferred_id: Some(id.to_owned()),
            source_id: source_id.to_owned(),
            source_key: id.to_owned(),
            canonical_url: None,
            raw_url: None,
            source_name: Some(source_id.to_owned()),
            label: None,
            name: name.to_owned(),
            description: None,
            image_source_url: None,
            image_path: None,
            video_url: None,
            servings: Some(4),
            yield_text: None,
            serving_size: None,
            total_minutes: Some(30),
            prep_minutes: None,
            cook_minutes: None,
            category: Some("Main".to_owned()),
            course: Some("main".to_owned()),
            area: None,
            cuisine: None,
            tags: vec![],
            declared_nutrition: nutrition,
            ingredients: lines
                .iter()
                .map(|line| IngredientDraft {
                    section: None,
                    ingredient: parse_ingredient(line),
                    guide_key: None,
                })
                .collect(),
            steps: vec![
                StepDraft {
                    text: "Prep the ingredients.".to_owned(),
                    section: Some("Prep".to_owned()),
                    minutes: Some(10),
                    cue: None,
                },
                StepDraft {
                    text: "Cook until tender.".to_owned(),
                    section: Some("Cook".to_owned()),
                    minutes: Some(20),
                    cue: Some("Simmer gently.".to_owned()),
                },
            ],
            private: false,
            sample: false,
            created_at_override: None,
        }
    }

    #[tokio::test]
    async fn cook_view_loads_any_sqlite_recipe_with_pantry_availability_and_verified_clips() {
        let (db, path) = temp_db("cooking-view");
        db.write_fixture(|tx, s| {
            seed_catalog(tx, s)?;
            ingest_draft(
                tx,
                s,
                sample_draft(
                    "mealdb-test-1",
                    "themealdb",
                    "Garlic Rice Bowl",
                    &["200 g white rice", "1 tsp salt", "2 cloves garlic"],
                    None,
                ),
            )?;
            tx.insert(s.pantry_item)
                .values([InsertPantryItem::new(
                    "p-rice",
                    "p-rice-req",
                    "{}",
                    "White rice",
                    100_000, // 100 g -> short by 100 g
                    "g",
                    "pantry",
                )])
                .execute()?;
            Ok(())
        })
        .await
        .unwrap();

        // Built-in coach recipe comes from SQLite with its lessons for step 1 and a verified clip on step 5.
        let (_, Json(coach_view)) = recipe(
            State(db.clone()),
            Path("pollo-guisado".to_owned()),
            Query(StepQuery { step: Some(1) }),
        )
        .await
        .unwrap();
        assert_eq!(coach_view.id, "pollo-guisado");
        assert_eq!(coach_view.servings, Some(4));
        assert_eq!(coach_view.total_minutes, Some(45));
        assert_eq!(coach_view.step, 1);
        assert_eq!(coach_view.step_count, 5);
        assert_eq!(coach_view.back, None);
        assert_eq!(coach_view.next, Some(2));
        let lessons: Vec<_> = coach_view.steps.iter().map(|s| s.lessons.clone()).collect();
        assert_eq!(
            lessons,
            [
                vec![Lesson::Dice],
                vec![Lesson::Sear],
                vec![Lesson::Simmer],
                vec![Lesson::Simmer],
                vec![Lesson::Simmer],
            ]
        );
        assert_eq!(coach_view.clip, None);
        assert!(coach_view.steps[4].clip.is_some());
        assert!(!coach_view.can_log_food);

        // External library recipe (themealdb) works identically with pantry availability and no fake clip.
        let (_, Json(ext_view)) = recipe(
            State(db.clone()),
            Path("mealdb-test-1".to_owned()),
            Query(StepQuery { step: None }),
        )
        .await
        .unwrap();
        assert_eq!(ext_view.name, "Garlic Rice Bowl");
        assert_eq!(ext_view.clip, None);
        assert_eq!(ext_view.ingredients.len(), 3);
        assert_eq!(
            ext_view.ingredients[0].pantry.status,
            PantryLineStatus::Short
        );
        assert_eq!(
            ext_view.ingredients[0].pantry.short,
            Quantity::from_f64(100.0)
        );
        assert_eq!(
            ext_view.ingredients[0].pantry.short_unit.as_deref(),
            Some("g")
        );
        // Salt is a default pantry staple -> notCounted(staple).
        assert_eq!(
            ext_view.ingredients[1].pantry.status,
            PantryLineStatus::NotCounted
        );
        assert_eq!(
            ext_view.ingredients[1].pantry.not_counted_reason,
            Some(NotCountedReason::Staple)
        );
        // Garlic is not in pantry -> none.
        assert_eq!(
            ext_view.ingredients[2].pantry.status,
            PantryLineStatus::None
        );

        // Out-of-range step returns 404.
        assert_eq!(
            recipe(
                State(db.clone()),
                Path("mealdb-test-1".to_owned()),
                Query(StepQuery { step: Some(99) }),
            )
            .await
            .unwrap_err()
            .0,
            StatusCode::NOT_FOUND
        );

        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn cook_complete_logs_food_only_when_nutrition_is_known_deducts_pantry_and_is_idempotent()
    {
        let (db, path) = temp_db("cooking-complete");
        db.write_fixture(|tx, s| {
            // Recipe 1: known MyPlate nutrition + convertible units + staple + unconvertible unit.
            ingest_draft(
                tx,
                s,
                sample_draft(
                    "myplate-soup",
                    "myplate",
                    "Black Bean Soup",
                    &[
                        "1 lb black beans",
                        "1 tsp salt",
                        "1 cup vegetable broth",
                        "1 tbsp olive oil, optional",
                    ],
                    Some(DeclaredNutrition {
                        basis: DeclaredNutritionBasis::MyPlate,
                        serving_size: Some("1 bowl".to_owned()),
                        per_serving: Nutrients {
                            kcal: Some(260.0),
                            protein_g: Some(15.0),
                            carbs_g: Some(42.0),
                            fat_g: Some(3.0),
                            ..Nutrients::default()
                        },
                    }),
                ),
            )?;
            // Recipe 2: no declared nutrition at all (like TheMealDB).
            ingest_draft(
                tx,
                s,
                sample_draft(
                    "mealdb-plain",
                    "themealdb",
                    "Simple Toast",
                    &["2 slices bread"],
                    None,
                ),
            )?;
            tx.insert(s.pantry_item)
                .values([
                    // Stored in grams: 1 lb = 453.592 g exact conversion -> 546.408 g left.
                    InsertPantryItem::new(
                        "p-beans",
                        "p-beans-req",
                        "{}",
                        "Black beans",
                        1_000_000,
                        "g",
                        "pantry",
                    ),
                    // Stored in grams while recipe asks for 1 cup -> exact conversion unavailable (unitMismatch).
                    InsertPantryItem::new(
                        "p-broth",
                        "p-broth-req",
                        "{}",
                        "Vegetable broth",
                        500_000,
                        "g",
                        "pantry",
                    ),
                ])
                .execute()?;
            Ok(())
        })
        .await
        .unwrap();

        // Complete recipe 1: logs scaled FoodEntry (1.5 servings), deducts beans, skips salt/broth/optional.
        let req1 = json!({
            "requestId": "cook-req-soup-1",
            "servingsEaten": 1.5,
            "deductPantry": true,
            "day": "2026-12-03"
        });
        let (status, created) = post_complete(&db, "myplate-soup", req1.clone()).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(created["foodLogged"], true);
        assert_eq!(created["foodLogEntry"]["calories"], 390);
        assert_eq!(created["foodLogEntry"]["proteinG"], 23);
        assert_eq!(created["foodLogEntry"]["portion"], "1.5 servings (1 bowl)");
        assert_eq!(created["pantryDeducted"].as_array().unwrap().len(), 1);
        assert_eq!(created["pantryDeducted"][0]["itemId"], "p-beans");
        assert_eq!(created["pantryDeducted"][0]["deducted"], 453.592);
        assert_eq!(created["pantryDeducted"][0]["remaining"], 546.408);

        let skips = created["pantrySkipped"].as_array().unwrap();
        assert_eq!(skips.len(), 3);
        assert_eq!(skips[0]["reason"], "staple");
        assert_eq!(skips[1]["reason"], "unitMismatch");
        assert_eq!(skips[2]["reason"], "optional");

        // Exact retry returns 200 without double-logging or double-deducting.
        let (status, retry) = post_complete(&db, "myplate-soup", req1).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(retry, created);

        // Same requestId with different servings returns 409 Conflict.
        let (status, _) = post_complete(
            &db,
            "myplate-soup",
            json!({
                "requestId": "cook-req-soup-1",
                "servingsEaten": 2.0,
                "deductPantry": true,
                "day": "2026-12-03"
            }),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);

        // Verify FoodLog has 1 entry and PantryConsumption has 1 row.
        let entries = db.food_entries("2026-12-03".to_owned()).await.unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].1.calories, Some(390));
        let consumptions: Vec<SelectPantryConsumption> = db
            .read(|tx, s| tx.select(()).from(s.pantry_consumption).all())
            .await
            .unwrap();
        assert_eq!(consumptions.len(), 1);
        assert_eq!(consumptions[0].amount_milli, 453_592);

        // Complete recipe 2 (unknown nutrition): does NOT write FoodLog, returns foodLogged: false.
        let (status, no_nut) = post_complete(
            &db,
            "mealdb-plain",
            json!({
                "requestId": "cook-req-toast-1",
                "deductPantry": false,
                "day": "2026-12-03"
            }),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(no_nut["foodLogged"], false);
        assert!(no_nut["foodLogEntry"].is_null());
        assert!(no_nut["foodSkippedReason"].is_string());
        assert_eq!(
            db.food_entries("2026-12-03".to_owned())
                .await
                .unwrap()
                .len(),
            1,
            "unknown nutrition must never invent a FoodLog row"
        );

        // Unknown recipe returns 404.
        let (status, _) = post_complete(
            &db,
            "does-not-exist",
            json!({ "requestId": "cook-req-missing-1" }),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        drop(db);
        let _ = std::fs::remove_file(path);
    }

    async fn cook_view(db: &CoachDb, id: &str) -> Value {
        let (_, Json(view)) = recipe(
            State(db.clone()),
            Path(id.to_owned()),
            Query(StepQuery { step: None }),
        )
        .await
        .unwrap();
        serde_json::to_value(view).unwrap()
    }

    #[tokio::test]
    async fn cook_complete_logs_usda_nutrition_once_every_line_is_counted() {
        use crate::recipes::nutrition::test_support::{GARLIC_RICE, draft};

        let (db, path) = temp_db("cooking-usda");
        db.write(|tx, s| {
            ingest_draft(
                tx,
                s,
                draft("garlic-rice", "Garlic rice", Some(4), GARLIC_RICE),
            )?;
            ingest_draft(
                tx,
                s,
                draft(
                    "no-servings",
                    "Garlic rice, no yield",
                    None,
                    &GARLIC_RICE[..3],
                ),
            )?;
            Ok(())
        })
        .await
        .unwrap();
        crate::library::fdc::fixtures::load(&db).await;

        // White rice isn't linked: one line isn't counted, so nothing is logged.
        assert_eq!(cook_view(&db, "garlic-rice").await["canLogFood"], false);
        let (status, receipt) = post_complete(
            &db,
            "garlic-rice",
            json!({"requestId": "cook-usda-0001", "deductPantry": false, "day": "2026-12-10"}),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(receipt["foodLogged"], false);
        assert_eq!(
            receipt["foodSkippedReason"],
            "1 ingredient isn't counted yet, so this recipe's nutrition is unknown."
        );

        // Every line counted but no servings: per-serving values stay unknown.
        let (_, receipt) = post_complete(
            &db,
            "no-servings",
            json!({"requestId": "cook-usda-0002", "deductPantry": false, "day": "2026-12-10"}),
        )
        .await;
        assert_eq!(receipt["foodLogged"], false);
        assert_eq!(
            receipt["foodSkippedReason"],
            "Servings aren't set, so a serving's nutrition is unknown."
        );

        // The owner links white rice: the meal is logged from USDA values.
        db.write(|tx, s| {
            tx.insert(s.ingredient_fdc_map)
                .values([crate::storage::InsertIngredientFdcMap::new(
                    "white-rice",
                    169_756,
                    "owner",
                )])
                .execute()?;
            Ok(())
        })
        .await
        .unwrap();
        let view = cook_view(&db, "garlic-rice").await;
        assert_eq!(view["canLogFood"], true);
        assert_eq!(view["nutrition"]["basis"], "computed");
        let (status, receipt) = post_complete(
            &db,
            "garlic-rice",
            json!({"requestId": "cook-usda-0003", "servingsEaten": 2, "deductPantry": false,
                "day": "2026-12-10"}),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(receipt["foodLogged"], true);
        assert_eq!(
            receipt["foodLogEntry"],
            json!({"name": "Garlic rice", "portion": "2 servings", "source": "foodDatabase",
                "calories": 496, "proteinG": 8, "carbsG": 82, "fatG": 15})
        );
        let logged = db.food_entries("2026-12-10".into()).await.unwrap();
        assert_eq!(logged.len(), 1);
        assert_eq!(logged[0].1.calories, Some(496));
        drop(db);
        let _ = std::fs::remove_file(path);
    }
}
