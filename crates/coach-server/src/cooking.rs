//! Cook mode endpoints under `/v1/cooking`.
//!
//! `GET /v1/cooking/recipes/{id}` loads any non-deleted recipe variation from SQLite (`coach`,
//! `myplate`, `themealdb`, `import`, `owner`), returning ordered steps, parsed ingredients with
//! live pantry availability, and verified technique clips when available.
//!
//! `cooks` records cooking one: starting, finishing, undoing it and keeping leftovers. A meal is
//! logged at the recipe's effective per-serving nutrition (`recipe_nutrition::effective`):
//! USDA-computed when every line is counted and servings are set, else what the page or
//! MyPlate declared, else what is worked out from its ingredients (`coach_core::amounts`), as an
//! estimate. Unknown nutrition is never logged as zero. When nobody says how many a dish feeds, the
//! owner says how much of all of it they ate, and until then the meal has no numbers.

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    routing::{get, post},
};
use coach_core::{
    cooking::{Measured, Scale, dish_entry, food_entry},
    food::Nutrients,
    ingredient_line::IngredientUsage,
    kitchen::COUNT_UNIT,
    lesson::{self, Lesson},
    nutrition::{FoodEntry, OfDish},
    recipe::DeclaredNutrition,
    recipe_nutrition::{NutritionView, RecipeNutrition},
    step_ingredients::{self, IngredientLine, Share, StepText, Used},
    step_timer::{self, StepTimer},
    suggest::{Line, LineState, NotCountedReason, NutritionBasis, Staples, line_state},
    units::{Quantity, canonical_unit},
};
use drizzle::core::{
    asc,
    expr::{and, eq, is_null},
};
use serde::{Deserialize, Serialize};

use crate::pantry::stock;
use crate::preferences::current_pantry_staples;
use crate::recipes::{
    nutrition::{self, Estimate},
    store::image_url,
};
use crate::storage::{
    CoachDb, SelectDish, SelectRecipe, SelectRecipeIngredient, SelectRecipeSource,
    SelectRecipeStep, StorageError,
};

mod cooks;

pub(crate) use cooks::{Ate, correct, usual_shares};

type Reply = (StatusCode, String);

pub fn routes(db: CoachDb) -> Router {
    Router::new()
        .route("/recipes/{id}", get(recipe))
        .route("/recipes/{id}/start", post(cooks::start))
        .route("/recipes/{id}/complete", post(cooks::complete))
        .route("/cooks/{id}", get(cooks::one).patch(cooks::progress))
        .route("/cooks/{id}/abandon", post(cooks::abandon))
        .route("/cooks/{id}/undo", post(cooks::undo))
        .route("/cooks/{id}/ate", post(cooks::ate))
        .route("/cooks/{id}/leftovers", post(cooks::keep))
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
    /// Amounts for this many times the recipe, instead of the cook under way's.
    scale: Option<f64>,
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
    /// As the recipe has it, whatever is made of it.
    line: String,
    /// What this cook needs. None when the recipe doesn't say.
    amount: Option<Measured>,
    item: Option<String>,
    note: Option<String>,
    usage: IngredientUsage,
    pantry: IngredientPantryView,
}

/// An ingredient a step uses, for the amount this cook makes.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct StepIngredientView {
    /// The ingredient line's.
    position: u16,
    amount: Option<Measured>,
    /// The amount is all there is, of which the step takes some.
    part: bool,
    /// The step's own words give the amount.
    stated: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct CookStepView {
    position: u16,
    number: usize,
    section: Option<String>,
    text: String,
    cue: Option<String>,
    /// What it uses, where its words leave no doubt.
    ingredients: Vec<StepIngredientView>,
    /// Its words give amounts, which are for what the recipe makes.
    states_amount: bool,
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
    /// How much is made, against what the recipe says.
    scale: f64,
    /// How many servings that is. None when the recipe doesn't say what it serves.
    servings_made: Option<f64>,
    yield_text: Option<String>,
    serving_size: Option<String>,
    total_minutes: Option<u32>,
    prep_minutes: Option<u32>,
    cook_minutes: Option<u32>,
    declared_nutrition: Option<DeclaredNutrition>,
    /// Same as `GET /v1/recipes/{id}`'s `nutrition`.
    nutrition: NutritionView,
    /// Same as `GET /v1/recipes/{id}`'s `estimate`.
    estimate: Option<Estimate>,
    can_log_food: bool,
    /// All of what is made, when nobody says how many it feeds: then the owner says how much of it
    /// they ate.
    of_dish: Option<OfDish>,
    ingredients: Vec<CookIngredientView>,
    steps: Vec<CookStepView>,
    step: usize,
    step_count: usize,
    back: Option<usize>,
    next: Option<usize>,
    clip: Option<Clip>,
    /// The cook of it under way.
    cook: Option<cooks::OpenCook>,
}

fn step_ingredient(
    used: Used,
    rows: &[SelectRecipeIngredient],
    scale: Scale,
) -> StepIngredientView {
    let line = rows.iter().find(|row| row.position == used.position);
    let whole = || {
        let line = line?;
        let quantity = line.quantity_milli.and_then(Quantity::from_milli)?;
        let max = line.quantity_max_milli.and_then(Quantity::from_milli);
        Some(scale.measure(quantity, max, line.unit.as_deref()))
    };
    StepIngredientView {
        position: used.position,
        part: used.share == Share::Part,
        stated: matches!(used.share, Share::Stated { .. }),
        amount: match used.share {
            Share::All | Share::Part => whole(),
            Share::Stated {
                quantity,
                max,
                unit,
            } => Some(scale.measure(quantity, max, unit.as_deref())),
        },
    }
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

/// One portion of a cook as the diary gets it, and how many portions there are.
struct Portion {
    recipe_name: String,
    basis: NutritionBasis,
    per: Nutrients,
    size: Option<String>,
    /// How many this cook makes.
    made: Option<f64>,
}

/// What a cook brings: by the serving, or all of it when nobody says how many it feeds.
enum Meal {
    Servings(Portion),
    /// Its entry, without a share.
    Dish(FoodEntry),
}

impl Meal {
    /// At the recipe's effective nutrition, else at what is worked out from its ingredients, or the
    /// factual reason there is neither. Unknown values are never logged as zero.
    fn of(
        recipe: &SelectRecipe,
        computed: &RecipeNutrition,
        estimate: Option<Estimate>,
        usual: Option<Quantity>,
        scale: Scale,
    ) -> Result<Self, String> {
        let known = nutrition::effective(computed, recipe).and_then(|effective| {
            let size = match effective.basis {
                NutritionBasis::Computed => recipe.serving_size.as_deref(),
                NutritionBasis::Estimated => None,
                _ => recipe
                    .declared_nutrition
                    .as_ref()
                    .and_then(|declared| declared.serving_size.as_deref())
                    .or(recipe.serving_size.as_deref()),
            };
            Some(Portion {
                recipe_name: recipe.name.clone(),
                basis: effective.basis,
                per: effective.per_serving?,
                size: size.map(str::to_owned),
                made: scale.made(),
            })
        });
        let served = || {
            let about = estimate?;
            Some(Portion {
                recipe_name: recipe.name.clone(),
                basis: NutritionBasis::Estimated,
                per: about.per(f64::from(about.portions?)),
                size: None,
                made: scale.made(),
            })
        };
        let dish = || {
            let (basis, all) = if computed.macros_known() {
                (NutritionBasis::Computed, computed.total.clone())
            } else {
                (NutritionBasis::Estimated, estimate?.per(1.0))
            };
            let of = |value: Option<f64>| value.map(|value| value * scale.factor());
            let all = Nutrients {
                kcal: of(all.kcal),
                protein_g: of(all.protein_g),
                carbs_g: of(all.carbs_g),
                fat_g: of(all.fat_g),
                ..Nutrients::default()
            };
            dish_entry(&recipe.name, basis, &all, usual)
        };
        known
            .filter(|known| known.entry(1.0).is_some())
            .or_else(served)
            .map(Self::Servings)
            .or_else(|| dish().map(Self::Dish))
            .ok_or_else(|| match computed.missing.len() {
                0 => "No nutrition data is recorded for this recipe.".to_owned(),
                1 => "1 ingredient isn't counted yet, so this recipe's nutrition is unknown."
                    .to_owned(),
                n => format!(
                    "{n} ingredients aren't counted yet, so this recipe's nutrition is unknown."
                ),
            })
    }
}

impl Portion {
    /// The same pot in as many portions as the owner says it made.
    fn feeding(self, said: f64) -> Self {
        let Some(made) = self
            .made
            .filter(|made| *made > 0.0 && (made - said).abs() > 1e-6)
        else {
            return self;
        };
        let each = |value: Option<f64>| value.map(|value| value * made / said);
        Self {
            per: Nutrients {
                kcal: each(self.per.kcal),
                protein_g: each(self.per.protein_g),
                carbs_g: each(self.per.carbs_g),
                fat_g: each(self.per.fat_g),
                ..Nutrients::default()
            },
            size: None,
            made: Some(said),
            ..self
        }
    }

    fn entry(&self, servings_eaten: f64) -> Option<FoodEntry> {
        let size = self.size.as_deref();
        food_entry(
            &self.recipe_name,
            self.basis,
            &self.per,
            size,
            servings_eaten,
        )
    }
}

async fn recipe(
    State(db): State<CoachDb>,
    Path(id): Path<String>,
    Query(query): Query<StepQuery>,
) -> Result<(HeaderMap, Json<CookRecipeView>), Reply> {
    // Step 0 is before the first one: everything the recipe needs.
    let requested_step = query.step.unwrap_or(1);
    let asked_scale = query.scale.map(cooks::scale_milli).transpose()?;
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
            let pantry = stock::pantry(tx, s)?;
            let cook = cooks::open(tx, s, &row.id)?;
            let pantry_staples = current_pantry_staples(tx, s)?;
            let nutrition = nutrition::for_recipe(tx, s, &row)?;
            let estimate = nutrition::estimate(tx, s, &row)?;
            let usual = cooks::usual(tx, s, &row.id)?;
            Ok(Some((
                row,
                dish,
                sources,
                ingredient_rows,
                step_rows,
                pantry,
                cook,
                pantry_staples,
                nutrition,
                estimate,
                usual,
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
        pantry,
        cook,
        pantry_staples,
        (computed, nutrition_view),
        estimate,
        usual,
    )) = loaded
    else {
        return Err(not_found());
    };

    let step_count = step_rows.len();
    let finish = step_count + 1;
    if requested_step > finish {
        return Err(not_found());
    }

    let scale = match asked_scale {
        Some(milli) => Scale::new(milli, nutrition::servings(&row)),
        None => cooks::scale(cook.as_ref(), &row),
    };
    let step_texts: Vec<StepText<'_>> = step_rows
        .iter()
        .map(|step| StepText {
            section: step.section.as_deref(),
            text: &step.text,
        })
        .collect();
    let lines: Vec<IngredientLine<'_>> = ingredient_rows
        .iter()
        .map(|row| IngredientLine {
            position: row.position,
            section: row.section.as_deref(),
            item: row.item.as_deref(),
            quantity: row.quantity_milli.and_then(Quantity::from_milli),
            unit: row.unit.as_deref(),
        })
        .collect();
    let used: Vec<Vec<StepIngredientView>> = step_ingredients::for_steps(&lines, &step_texts)
        .into_iter()
        .map(|used| {
            used.into_iter()
                .map(|used| step_ingredient(used, &ingredient_rows, scale))
                .collect()
        })
        .collect();

    let mut shelf = pantry.open();
    let staples = Staples::new(&pantry_staples);

    let mut ingredients = Vec::with_capacity(ingredient_rows.len());
    for ing in ingredient_rows {
        let usage = IngredientUsage::parse(&ing.usage).unwrap_or(IngredientUsage::Needed);
        let quantity = ing.quantity_milli.and_then(Quantity::from_milli);
        let quantity_max = ing.quantity_max_milli.and_then(Quantity::from_milli);
        let line = Line {
            position: ing.position,
            line: ing.line.clone(),
            item: ing.item.clone(),
            quantity: quantity.map(|quantity| scale.of(quantity)),
            unit: ing.unit.clone(),
            usage,
        };
        let key = line.key();
        let not_counted_reason = staples.not_counted(&line, key.as_deref());
        let pantry_view = if let Some(reason) = not_counted_reason {
            IngredientPantryView {
                status: PantryLineStatus::NotCounted,
                not_counted_reason: Some(reason),
                short: None,
                short_unit: None,
            }
        } else {
            let (state, shortfall) = line_state(&line, key.as_deref(), &mut shelf);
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
            amount: quantity
                .map(|quantity| scale.measure(quantity, quantity_max, ing.unit.as_deref())),
            item: ing.item,
            note: ing.note,
            usage,
            pantry: pantry_view,
        });
    }

    let steps: Vec<CookStepView> = step_rows
        .into_iter()
        .zip(used)
        .map(|(s, ingredients)| CookStepView {
            ingredients,
            states_amount: step_ingredients::states_amount(&s.text),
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
    let meal = Meal::of(&row, &computed, estimate, usual, scale).ok();
    let can_log_food = meal.is_some();
    let of_dish = meal.and_then(|meal| match meal {
        Meal::Dish(entry) => entry.of_dish,
        Meal::Servings(_) => None,
    });
    let servings = nutrition::servings(&row);
    let view = CookRecipeView {
        image_url: row.image_path.as_deref().map(|_| image_url(&row.id)),
        source_name: sources.first().and_then(|src| src.source_name.clone()),
        dish_name: dish.map_or_else(|| row.name.clone(), |d| d.name),
        id: row.id,
        dish_id: row.dish_id,
        variation_label: row.label,
        name: row.name,
        servings,
        video_url: row.video_url,
        scale: scale.factor(),
        servings_made: scale.made(),
        yield_text: row.yield_text,
        serving_size: row.serving_size,
        total_minutes: row.total_minutes,
        prep_minutes: row.prep_minutes,
        cook_minutes: row.cook_minutes,
        declared_nutrition: row.declared_nutrition,
        nutrition: nutrition_view,
        estimate,
        can_log_food,
        of_dish,
        ingredients,
        steps,
        step: requested_step,
        step_count,
        back: requested_step.checked_sub(1),
        next: (requested_step < finish).then_some(requested_step + 1),
        clip: current_clip,
        cook,
    };
    Ok((no_store(), Json(view)))
}

#[cfg(test)]
mod tests;
