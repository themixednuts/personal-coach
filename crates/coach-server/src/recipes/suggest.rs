//! `GET /v1/recipes/suggest`: a short, ranked list of dishes to cook, from the pantry, today's
//! remaining calories and protein, the owner's cuisine preferences and the recipe facts. The
//! rules live in `coach_core::suggest`; this module only loads their inputs and pages the
//! result.
//!
//! Cost to buy uses prices the owner paid (`price_observation`, latest within 180 days,
//! `coach_core::pricing`). Macro fit uses each variation's effective nutrition
//! (`coach_core::recipe_nutrition::effective`): USDA-computed when every line is counted and
//! servings are set, else nutrition the page or MyPlate declared.

use std::collections::HashMap;

use axum::{
    Json,
    extract::{Query, State},
};
use coach_core::{
    amounts::{self, Usda},
    diet::Avoided,
    dinners::LATELY_DAYS,
    goals::{CUISINES, Goal},
    intake::{DayTargets, beside_shakes, meal_protein_g},
    kitchen::Stock,
    nutrition::{Nutrient, totals},
    plan::TrainingPlan,
    portions::{Made, made},
    recipe_identity::fold_text,
    step_timer,
    suggest::{
        Breakdown, Candidate, Library, Line, MainFood, Meal, NutritionBasis, PackagePrice, Pantry,
        PerServing, Remaining, Request, Soon, Whole, compact_key, left_out, suggest,
    },
    supplements::{Supplement, shake_protein},
};
use drizzle::core::{
    asc, desc,
    expr::{gte, is_not_null, is_null},
};
use jiff::{ToSpan, civil::Date};
use serde::{Deserialize, Serialize};

use super::{
    Recipes, Reply, happened::Happened, invalid, nutrition, store::image_url, unavailable,
};
use crate::awake::Awake;
use crate::intake::Numbers;
use crate::storage::{
    DbResult, Schema, SelectCook, SelectDish, SelectRecipe, SelectRecipeIngredient,
    SelectRecipeSource, SelectRecipeStep, SelectRefusedDish, Tx,
};

const DEFAULT_LIMIT: usize = 6;
const MAX_LIMIT: usize = 20;
const MAX_USES: usize = 20;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SuggestQuery {
    meal: Option<String>,
    day: Option<String>,
    cuisine: Option<String>,
    max_minutes: Option<String>,
    cook_now: Option<String>,
    /// Foods to use up, by pantry `foodKey`, separated by commas.
    uses: Option<String>,
    q: Option<String>,
    limit: Option<String>,
    offset: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RemainingView {
    kcal: Option<u64>,
    protein_g: Option<u64>,
    /// Some of what was eaten is only estimated.
    about: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SuggestionView {
    dish_id: String,
    dish_name: String,
    variation_count: usize,
    id: String,
    variation_label: Option<String>,
    name: String,
    image_url: Option<String>,
    source_name: Option<String>,
    course: Option<String>,
    cuisine: Option<String>,
    area: Option<String>,
    servings: Option<u32>,
    total_minutes: Option<u32>,
    /// One line: what put it here.
    why: String,
    reasons: Vec<String>,
    breakdown: Breakdown,
    /// Which of the foods asked for it uses.
    uses: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SuggestPage {
    day: Date,
    /// Null when `meal=any`.
    meal: Option<Meal>,
    courses: Vec<&'static str>,
    remaining: RemainingView,
    cuisine_preferences: Vec<String>,
    /// Dishes that match but name a food the owner avoids.
    left_out: usize,
    total: usize,
    limit: usize,
    offset: usize,
    next_offset: Option<usize>,
    items: Vec<SuggestionView>,
}

fn text(value: Option<&String>) -> Option<&str> {
    value
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
}

fn whole(value: Option<&String>, range: std::ops::RangeInclusive<usize>) -> Option<Option<usize>> {
    match text(value) {
        None => Some(None),
        Some(value) => value
            .parse::<usize>()
            .ok()
            .filter(|value| range.contains(value))
            .map(Some),
    }
}

/// The variation facts the rules rank on, keyed for the response, and what is known about the
/// owner and the kitchen that day.
pub(crate) struct Loaded {
    pub candidates: Vec<Candidate>,
    pub rows: HashMap<String, (SelectRecipe, Option<String>)>,
    pub dish_names: HashMap<String, String>,
    pub stocks: Vec<Stock>,
    pub plan: TrainingPlan,
    pub targets: DayTargets,
    /// The day the owner got up on: after midnight, and before sleep, the day before.
    pub up: Date,
    prices: Vec<PackagePrice>,
    /// Of that day, as the diary has it.
    pub energy: Nutrient,
    pub protein: Nutrient,
    preferences: Vec<String>,
    pub pantry_staples: Vec<String>,
    avoid: Avoided,
    lately: Vec<(String, u8)>,
    refused: Vec<String>,
    soon: Vec<Soon>,
    last_main: Option<MainFood>,
    /// How many people dinner is for.
    pub eaters: u32,
    /// The owner said how many.
    pub eaters_said: bool,
    library: Library,
    happened: Happened,
    /// The USDA foods recipes need. Empty until the owner turns them on.
    pub usda: Usda,
    pub numbers_off: bool,
    meal_protein_g: Option<u32>,
    /// Shakes bring some of a day's protein, so its meals bring less.
    supplements: Vec<Supplement>,
    turn: u64,
}

impl Loaded {
    /// Everything known, for a dinner or any other meal.
    pub fn request(&self) -> Request<'_> {
        Request {
            remaining: Remaining {
                kcal: self.energy.remaining,
                protein_g: self.protein.remaining,
                kcal_off: self.energy.off(),
            },
            preferences: &self.preferences,
            pantry_staples: &self.pantry_staples,
            avoid: Some(&self.avoid),
            lately: &self.lately,
            refused: &self.refused,
            soon: &self.soon,
            last_main: self.last_main,
            eaters: Some(self.eaters),
            library: Some(&self.library),
            past: Some(&self.happened.past),
            wasted: &self.happened.wasted,
            not_mains: &self.happened.not_mains,
            meal_protein_g: self.meal_protein_g,
            meal_kcal: (self.targets.kcal).map(|kcal| kcal.low * DINNER_KCAL.0 / DINNER_KCAL.1),
            turn: self.turn,
            ..Request::default()
        }
    }

    /// How a recipe is made for who eats.
    pub fn made(&self, recipe: &Candidate) -> Option<Made> {
        let past = self.happened.past.get(&recipe.dish_id);
        let evenings = past.copied().unwrap_or_default().evenings();
        made(recipe, self.eaters, evenings)
    }

    /// Whether a food is one the owner never wants.
    pub fn avoids(&self, name: &str) -> bool {
        !self.avoid.found_in([name]).is_empty()
    }

    /// Protein from shakes on a day, in grams.
    pub fn shakes_g(&self, day: Date) -> u32 {
        shake_protein(&self.supplements, self.trains_on(day))
    }

    pub fn trains_on(&self, day: Date) -> bool {
        self.plan
            .preferred_days
            .contains(&crate::plan::weekday(day))
    }
}

/// Dinner's share of a day's calories.
pub(crate) const DINNER_KCAL: (u32, u32) = (2, 5);

/// How near its date food is "used up first".
const SOON_DAYS: i32 = 3;

/// What goes off in the next days, the soonest first.
fn soon(stocks: &[Stock], today: Date) -> Vec<Soon> {
    let mut soon: Vec<Soon> = stocks
        .iter()
        .filter_map(|stock| {
            let expires: Date = stock.expires_on.as_deref()?.parse().ok()?;
            let days = (expires - today).get_days();
            (0..=SOON_DAYS).contains(&days).then(|| Soon {
                food: compact_key(&stock.key),
                name: stock.name.clone(),
                days: days.unsigned_abs().try_into().unwrap_or(u8::MAX),
            })
        })
        .collect();
    soon.sort_by_key(|soon| soon.days);
    soon.dedup_by(|a, b| a.food == b.food);
    soon
}

/// Finished cooks of the last days, the latest first.
fn cooked(tx: &Tx<'_>, s: Schema, today: Date) -> DbResult<Vec<(String, u8)>> {
    let since = today.saturating_sub(i32::from(LATELY_DAYS).days());
    let cooks: Vec<SelectCook> = tx
        .select(())
        .from(s.cook)
        .r#where((
            is_not_null(s.cook.finished_at),
            is_null(s.cook.undone_at),
            gte(s.cook.day, since.to_string()),
        ))
        .order_by(desc(s.cook.finished_at))
        .all()?;
    Ok(cooks
        .into_iter()
        .filter_map(|cook| {
            let day: Date = cook.day?.parse().ok()?;
            let days = u8::try_from((today - day).get_days().max(0)).ok()?;
            Some((cook.recipe_id, days))
        })
        .collect())
}

/// The times its steps state, together, in minutes. `None` when they state none.
fn steps_minutes(tx: &Tx<'_>, s: Schema) -> DbResult<HashMap<String, u32>> {
    let steps: Vec<SelectRecipeStep> = tx.select(()).from(s.recipe_step).all()?;
    let mut out: HashMap<String, u32> = HashMap::new();
    for step in steps {
        let seconds: u32 = (step_timer::for_step(&step.text).iter())
            .map(|timer| timer.seconds)
            .fold(0, u32::saturating_add);
        if seconds > 0 {
            let all = out.entry(step.recipe_id).or_default();
            *all = all.saturating_add(seconds.div_ceil(60));
        }
    }
    Ok(out)
}

/// What all of a recipe brings, where the USDA lists are loaded.
fn whole_of(
    lines: &[Line],
    rows: &[SelectRecipeIngredient],
    usda: &Usda,
    foods: &nutrition::FoodIndex,
) -> Option<Whole> {
    if usda.is_empty() {
        return None;
    }
    let all = amounts::in_all(lines, usda, |line| foods.chosen(rows, line.position));
    Some(Whole {
        kcal: all.energy(),
        protein_g: all.protein(),
        protein_most: all.protein_most(),
        kcal_between: all.kcal_between(),
    })
    .filter(|whole| *whole != Whole::default())
}

pub(crate) fn load(tx: &Tx<'_>, s: Schema, today: Date) -> DbResult<Loaded> {
    let recipes: Vec<SelectRecipe> = tx
        .select(())
        .from(s.recipe)
        .r#where(is_null(s.recipe.deleted_at))
        .all()?;
    let dishes: Vec<SelectDish> = tx.select(()).from(s.dish).all()?;
    let dish_names = dishes
        .into_iter()
        .map(|dish| (dish.id, dish.name))
        .collect();

    let ingredient_rows: Vec<SelectRecipeIngredient> = tx
        .select(())
        .from(s.recipe_ingredient)
        .order_by((
            asc(s.recipe_ingredient.recipe_id),
            asc(s.recipe_ingredient.position),
        ))
        .all()?;
    let foods = nutrition::load_foods(tx, s, &nutrition::ingredient_ids(&ingredient_rows))?;
    let mut lines: HashMap<String, Vec<Line>> = HashMap::new();
    let mut rows_by_recipe: HashMap<String, Vec<SelectRecipeIngredient>> = HashMap::new();
    for row in ingredient_rows {
        lines
            .entry(row.recipe_id.clone())
            .or_default()
            .push(nutrition::line(&row));
        rows_by_recipe
            .entry(row.recipe_id.clone())
            .or_default()
            .push(row);
    }

    let sources: Vec<SelectRecipeSource> = tx
        .select(())
        .from(s.recipe_source)
        .order_by((asc(s.recipe_source.created_at), asc(s.recipe_source.id)))
        .all()?;
    let mut source_names: HashMap<String, Option<String>> = HashMap::new();
    for source in sources {
        source_names
            .entry(source.recipe_id)
            .or_insert(source.source_name);
    }

    let Numbers {
        goal,
        plan,
        targets,
        ..
    } = crate::intake::numbers(tx, s, today)?;
    let usda = nutrition::usda(tx, s)?;
    let mut stated = steps_minutes(tx, s)?;
    let usual = crate::cooking::usual_shares(tx, s)?;
    let mut candidates = Vec::with_capacity(recipes.len());
    let mut rows = HashMap::with_capacity(recipes.len());
    for row in recipes {
        let ingredients = rows_by_recipe.get(&row.id).map_or(&[][..], Vec::as_slice);
        let computed = nutrition::compute(ingredients, &foods);
        let per_serving = nutrition::effective(&computed, &row)
            .filter(|_| !goal.food_numbers_off)
            .and_then(|effective| {
                effective.per_serving.map(|values| PerServing {
                    kcal: values.kcal,
                    protein_g: values.protein_g,
                    basis: effective.basis,
                })
            });
        let lines = lines.remove(&row.id).unwrap_or_default();
        let servings = nutrition::servings(&row);
        let whole = whole_of(&lines, ingredients, &usda, &foods);
        let worked_out = || {
            let whole = whole.filter(|_| !goal.food_numbers_off)?;
            // One portion, or as much of it as they said they ate, twice in a row.
            let part = match servings.filter(|feeds| *feeds > 0) {
                Some(feeds) => 1.0 / f64::from(feeds),
                None => *usual.get(&row.id)?,
            };
            Some(PerServing {
                kcal: whole.kcal.map(|kcal| kcal * part),
                protein_g: whole.protein_g.map(|grams| grams * part),
                basis: NutritionBasis::Estimated,
            })
        };
        candidates.push(Candidate {
            recipe_id: row.id.clone(),
            dish_id: row.dish_id.clone(),
            name: row.name.clone(),
            course: row.course.clone(),
            cuisine: row.cuisine.clone(),
            total_minutes: row.total_minutes,
            steps_minutes: stated.remove(&row.id),
            servings,
            per_serving: per_serving
                .filter(|per| per.protein_g.is_some())
                .or_else(worked_out)
                .or(per_serving),
            // Switched off, it still tells how big a pot is.
            whole: whole.map(|whole| Whole {
                kcal: whole.kcal.filter(|_| !goal.food_numbers_off),
                protein_g: whole.protein_g.filter(|_| !goal.food_numbers_off),
                ..whole
            }),
            search_text: row.search_text.clone(),
            lines,
        });
        let source_name = source_names.remove(&row.id).flatten();
        rows.insert(row.id.clone(), (row, source_name));
    }

    let stocks = crate::pantry::stock::kitchen(tx, s)?;
    let (up, entries) = crate::nutrition::toward_targets(tx, s, today)?;
    // The top of a range is what a day can still hold.
    let planned = Goal {
        calories: targets.kcal.and_then(|kcal| kcal.high.try_into().ok()),
        protein_g: targets.protein_g.and_then(|grams| grams.try_into().ok()),
        ..Goal::default()
    };
    let [energy, protein, ..] = totals(&entries, &planned);

    let pantry_staples = crate::preferences::current_pantry_staples(tx, s)?;
    let prices = crate::prices::usable(tx, s, today)?;
    let cooked = cooked(tx, s, today)?;
    let of = |recipe: &str| {
        let mut all = candidates.iter();
        all.find(|c: &&Candidate| c.recipe_id == recipe)
    };
    let last_main = cooked
        .first()
        .and_then(|(recipe, _)| of(recipe)?.main_food());
    let lately = cooked
        .iter()
        .filter_map(|(recipe, days)| Some((of(recipe)?.dish_id.clone(), *days)))
        .collect();
    let refused: Vec<SelectRefusedDish> = tx.select(()).from(s.refused_dish).all()?;
    let refused: Vec<String> = refused.into_iter().map(|row| row.dish_id).collect();

    Ok(Loaded {
        eaters: goal.eats(),
        eaters_said: goal.eaters.is_some(),
        library: Library::of(&candidates),
        happened: Happened::load(tx, s, today, &candidates, &refused)?,
        usda,
        numbers_off: goal.food_numbers_off,
        rows,
        dish_names,
        prices,
        energy,
        protein,
        meal_protein_g: meal_protein_g(&goal, &targets, plan.goal),
        supplements: crate::supplements::all(tx, s)?,
        up,
        plan,
        targets,
        avoid: Avoided::new(&goal.avoid_foods),
        preferences: goal.cuisine_preferences,
        pantry_staples,
        soon: soon(&stocks, today),
        stocks,
        last_main,
        lately,
        refused,
        turn: today.day_of_year().unsigned_abs().into(),
        candidates,
    })
}

pub(super) async fn suggest_dishes(
    State(recipes): State<Recipes>,
    Query(query): Query<SuggestQuery>,
) -> Result<Json<SuggestPage>, Reply> {
    let now = crate::clock::now().to_zoned_datetime(crate::clock::zone());
    let meal = match text(query.meal.as_ref()) {
        None => {
            let today = now.date();
            let hour = (recipes.db)
                .read(move |tx, s| Ok(Awake::load(tx, s, today, today)?.meal_hour()))
                .await
                .map_err(unavailable)?;
            Some(Meal::at_hour(hour))
        }
        Some("any") => None,
        Some(meal) => Some(
            Meal::parse(meal)
                .ok_or_else(|| invalid("Choose breakfast, lunch, dinner, snack or any."))?,
        ),
    };
    let day = match text(query.day.as_ref()) {
        None => now.date(),
        Some(day) => (day.parse().ok())
            .filter(|_| day.len() == 10)
            .ok_or_else(|| invalid("Choose a valid day (YYYY-MM-DD)."))?,
    };
    let cuisine = text(query.cuisine.as_ref()).map(str::to_owned);
    if let Some(cuisine) = &cuisine
        && !CUISINES.contains(&cuisine.as_str())
    {
        return Err(invalid("Unknown cuisine filter."));
    }
    let max_minutes = whole(query.max_minutes.as_ref(), 1..=1440)
        .ok_or_else(|| invalid("Enter a time limit from 1 to 1440 minutes."))?;
    let cook_now = match text(query.cook_now.as_ref()) {
        None | Some("false" | "0") => false,
        Some("true" | "1") => true,
        Some(_) => return Err(invalid("cookNow is true or false.")),
    };
    let q = text(query.q.as_ref()).map(fold_text);
    let uses: Vec<String> = text(query.uses.as_ref())
        .map(|foods| foods.split(',').map(compact_key).collect())
        .unwrap_or_default();
    if uses.len() > MAX_USES {
        return Err(invalid("Ask for up to 20 foods to use."));
    }
    let limit = whole(query.limit.as_ref(), 1..=MAX_LIMIT)
        .ok_or_else(|| invalid("Ask for 1 to 20 suggestions."))?
        .unwrap_or(DEFAULT_LIMIT);
    let offset = whole(query.offset.as_ref(), 0..=usize::MAX)
        .ok_or_else(|| invalid("Enter an offset of 0 or more."))?
        .unwrap_or(0);

    let loaded = recipes
        .db
        .read(move |tx, s| load(tx, s, day))
        .await
        .map_err(unavailable)?;
    let known = loaded.request();
    let request = Request {
        meal,
        cuisine: cuisine.as_deref(),
        max_minutes: max_minutes.and_then(|minutes| u32::try_from(minutes).ok()),
        cook_now,
        uses: &uses,
        q: q.as_deref(),
        trains: loaded.trains_on(loaded.up),
        // A snack isn't where a day's protein comes from.
        meal_protein_g: beside_shakes(known.meal_protein_g, loaded.shakes_g(loaded.up))
            .filter(|_| meal != Some(Meal::Snack)),
        ..known
    };
    let left_out = left_out(&loaded.candidates, &request);
    let pantry = Pantry::new(loaded.stocks.iter().cloned());
    let ranked = suggest(&loaded.candidates, &pantry, &loaded.prices, &request);
    let total = ranked.len();
    let items = ranked
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(|suggestion| {
            let candidate = suggestion.candidate;
            let (row, source_name) = &loaded.rows[&candidate.recipe_id];
            SuggestionView {
                dish_name: loaded
                    .dish_names
                    .get(&candidate.dish_id)
                    .cloned()
                    .unwrap_or_else(|| candidate.name.clone()),
                dish_id: candidate.dish_id.clone(),
                variation_count: suggestion.variation_count,
                id: candidate.recipe_id.clone(),
                variation_label: row.label.clone(),
                name: candidate.name.clone(),
                image_url: row.image_path.as_ref().map(|_| image_url(&row.id)),
                source_name: source_name.clone(),
                course: candidate.course.clone(),
                cuisine: candidate.cuisine.clone(),
                area: row.area.clone(),
                servings: candidate.servings,
                total_minutes: candidate.total_minutes,
                why: suggestion.why,
                reasons: suggestion.reasons,
                breakdown: suggestion.breakdown,
                uses: suggestion.uses.into_iter().map(str::to_owned).collect(),
            }
        })
        .collect::<Vec<_>>();
    let next_offset = (offset.saturating_add(items.len()) < total).then(|| offset + items.len());
    Ok(Json(SuggestPage {
        day,
        meal,
        courses: meal.map(|meal| meal.courses().to_vec()).unwrap_or_default(),
        remaining: RemainingView {
            kcal: loaded.energy.remaining,
            protein_g: loaded.protein.remaining,
            about: loaded.energy.estimated + loaded.protein.estimated > 0,
        },
        cuisine_preferences: loaded.preferences,
        left_out,
        total,
        limit,
        offset,
        next_offset,
        items,
    }))
}

#[cfg(test)]
mod tests {
    use axum::{
        http::StatusCode,
        response::{IntoResponse, Response},
    };
    use coach_core::{
        food::Nutrients,
        goals::Goal,
        ingredient_line,
        nutrition::{FoodEntry, FoodSource},
        recipe::{DeclaredNutrition, DeclaredNutritionBasis},
    };
    use serde_json::{Value, json};

    use super::super::{
        HttpFetcher,
        store::{IngredientDraft, RecipeDraft, StepDraft, ingest_draft},
    };
    use coach_core::units::Quantity;

    use super::*;
    use crate::foods::tests::temp_db;
    use crate::storage::{CoachDb, InsertPantryItem};

    const DAY: &str = "2026-12-03";

    struct Fixture<'a> {
        key: &'a str,
        name: &'a str,
        course: &'a str,
        cuisine: Option<&'a str>,
        minutes: Option<u32>,
        servings: Option<u32>,
        nutrition: Option<(f64, f64)>,
        lines: &'a [&'a str],
    }

    fn draft(fixture: Fixture<'_>) -> RecipeDraft {
        RecipeDraft {
            preferred_id: Some(fixture.key.to_owned()),
            source_id: "import".into(),
            source_key: fixture.key.to_owned(),
            canonical_url: Some(format!("https://example.com/{}", fixture.key)),
            raw_url: Some(format!("https://example.com/{}", fixture.key)),
            source_name: Some("Example".into()),
            label: None,
            name: fixture.name.to_owned(),
            description: None,
            image_source_url: None,
            image_path: None,
            video_url: None,
            servings: fixture.servings,
            yield_text: None,
            serving_size: None,
            total_minutes: fixture.minutes,
            prep_minutes: None,
            cook_minutes: None,
            category: None,
            course: Some(fixture.course.to_owned()),
            area: None,
            cuisine: fixture.cuisine.map(str::to_owned),
            tags: vec![],
            declared_nutrition: fixture
                .nutrition
                .map(|(kcal, protein_g)| DeclaredNutrition {
                    basis: DeclaredNutritionBasis::Page,
                    serving_size: None,
                    per_serving: Nutrients {
                        kcal: Some(kcal),
                        protein_g: Some(protein_g),
                        ..Nutrients::default()
                    },
                }),
            ingredients: fixture
                .lines
                .iter()
                .map(|line| IngredientDraft {
                    section: None,
                    ingredient: ingredient_line::parse(line),
                    guide_key: None,
                })
                .collect(),
            steps: vec![StepDraft {
                text: format!("Cook the {}.", fixture.key),
                section: None,
                minutes: None,
                cue: None,
            }],
            private: true,
            created_at_override: None,
        }
    }

    async fn stock(db: &CoachDb, name: &'static str, quantity: f64, unit: &'static str) {
        db.write_fixture(move |tx, s| {
            let milli = Quantity::from_f64(quantity).unwrap().milli();
            tx.insert(s.pantry_item)
                .values([InsertPantryItem::new(
                    format!("item-{name}"),
                    format!("request-{name}"),
                    "{}",
                    name,
                    unit,
                    "pantry",
                )
                .with_quantity_milli(milli)])
                .execute()?;
            Ok(())
        })
        .await
        .unwrap();
    }

    async fn get(recipes: &Recipes, query: Value) -> (StatusCode, Value) {
        let query: SuggestQuery = serde_json::from_value(query).unwrap();
        let response: Response = match suggest_dishes(State(recipes.clone()), Query(query)).await {
            Ok(page) => page.into_response(),
            Err(reply) => reply.into_response(),
        };
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let value = serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()));
        (status, value)
    }

    fn ids(page: &Value) -> Vec<&str> {
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["id"].as_str().unwrap())
            .collect()
    }

    #[tokio::test]
    async fn suggestions_rank_dishes_from_the_pantry_diary_and_preferences() {
        let (db, path) = temp_db("recipes-suggest");
        let images = std::env::temp_dir().join(format!("coach-suggest-{}", std::process::id()));
        let recipes = Recipes::new(db.clone(), images, HttpFetcher::default()).unwrap();

        let stew = |key, chicken| Fixture {
            key,
            name: "Chicken and rice stew",
            course: "main",
            cuisine: Some("dominican"),
            minutes: Some(40),
            servings: Some(4),
            nutrition: None,
            lines: chicken,
        };
        let fixtures = [
            stew(
                "stew-a",
                &[
                    "2 lb chicken thighs",
                    "1 large onion, diced",
                    "2 cloves garlic, minced",
                    "1 cup rice",
                    "Cilantro, to garnish",
                ],
            ),
            stew(
                "stew-b",
                &[
                    "3 lb chicken thighs",
                    "1 large onion, diced",
                    "2 cloves garlic, minced",
                    "1 cup rice",
                    "Cilantro, to garnish",
                ],
            ),
            Fixture {
                key: "tacos",
                name: "Beef tacos",
                course: "main",
                cuisine: Some("mexican"),
                minutes: Some(20),
                servings: Some(4),
                nutrition: Some((600.0, 35.0)),
                lines: &["1 lb ground beef", "8 corn tortillas"],
            },
            Fixture {
                key: "garlic-rice",
                name: "Garlic rice",
                course: "side",
                cuisine: None,
                minutes: Some(15),
                servings: Some(2),
                nutrition: None,
                lines: &["1 cup rice", "4 cloves garlic"],
            },
            Fixture {
                key: "omelette",
                name: "Cheese omelette",
                course: "breakfast",
                cuisine: None,
                minutes: None,
                servings: None,
                nutrition: None,
                lines: &["3 eggs", "30 g cheddar"],
            },
        ];
        db.write(move |tx, s| {
            for fixture in fixtures {
                ingest_draft(tx, s, draft(fixture))?;
            }
            Ok(())
        })
        .await
        .unwrap();

        stock(&db, "Chicken thighs", 1.0, "kg").await;
        stock(&db, "Onions", 3.0, "each").await;
        stock(&db, "Garlic", 1.0, "each").await;
        stock(&db, "Rice", 2.0, "lb").await;
        stock(&db, "Eggs", 12.0, "each").await;
        let goal = Goal {
            calories: Some(2000),
            protein_g: Some(150),
            fat_g: Some(60),
            cuisine_preferences: vec!["dominican".into()],
            ..Goal::default()
        };
        assert!(db.save_goal(0, goal).await.unwrap());
        let lunch = FoodEntry {
            name: "Lunch".into(),
            portion: "1 plate".into(),
            source: FoodSource::Estimate,
            calories: Some(1500),
            protein_g: Some(100),
            carbs_g: None,
            fat_g: None,
            of_dish: None,
        };
        assert!(
            db.log_food("lunch".into(), DAY.into(), lunch)
                .await
                .unwrap()
        );

        let (status, page) = get(&recipes, json!({"meal": "dinner", "day": DAY})).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        assert_eq!(page["meal"], "dinner");
        assert_eq!(
            page["remaining"],
            json!({"kcal": 500, "proteinG": 50, "about": true})
        );
        assert_eq!(page["cuisinePreferences"], json!(["dominican"]));
        assert_eq!(page["limit"], 6);
        let (_, page) = get(
            &recipes,
            json!({"meal": "dinner", "day": DAY, "limit": "20"}),
        )
        .await;
        let dinner = ids(&page);
        assert_eq!(dinner[0], "stew-a");
        assert!(
            !dinner.contains(&"garlic-rice"),
            "a side is not a dinner suggestion even with everything on hand"
        );
        let items = page["items"].as_array().unwrap();
        let tacos_at = dinner.iter().position(|id| *id == "tacos").unwrap();
        let to_buy = |item: &Value| item["breakdown"]["missing"].as_array().unwrap().len();
        assert!(
            items[tacos_at..].iter().all(|item| to_buy(item) >= 2),
            "less to buy comes first"
        );
        let (_, lunch) = get(
            &recipes,
            json!({"meal": "lunch", "day": DAY, "limit": "20"}),
        )
        .await;
        assert_eq!(ids(&lunch), dinner, "lunch is mains too");
        let (_, any) = get(&recipes, json!({"meal": "any", "day": DAY, "limit": "20"})).await;
        assert!(ids(&any).contains(&"garlic-rice"));
        let stew = &page["items"][0];
        assert_eq!(stew["variationCount"], 2, "stew-b is the same dish");
        assert_eq!(stew["dishName"], "Chicken and rice stew");
        assert_eq!(
            stew["reasons"],
            json!(["Have all 4", "Dominican", "40 min"])
        );
        let breakdown = &stew["breakdown"];
        assert_eq!(breakdown["haveCount"], 4);
        assert_eq!(breakdown["needCount"], 4);
        assert_eq!(breakdown["missing"], json!([]));
        assert_eq!(breakdown["costCents"], 0);
        assert_eq!(
            breakdown["amountUnknown"]
                .as_array()
                .unwrap()
                .iter()
                .map(|fact| fact["key"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["garlic", "rice"],
            "cloves vs each, cups vs lb: present, amount not comparable"
        );
        assert_eq!(breakdown["notCounted"][0]["usage"], "garnish");
        assert_eq!(breakdown["notCounted"][0]["reason"], "garnish");
        let tacos = &items[tacos_at];
        assert_eq!(
            tacos["reasons"],
            json!([
                "Have 0 of 2",
                "about 35 g protein",
                "about 600 kcal",
                "20 min"
            ])
        );
        assert_eq!(
            tacos["breakdown"]["costCents"],
            Value::Null,
            "no prices stored"
        );
        assert_eq!(tacos["breakdown"]["missing"][0]["key"], "ground beef");
        assert_eq!(
            tacos["breakdown"]["macroFit"]["fit"],
            Value::Null,
            "about 600 may be under the about 500 that are left"
        );
        assert!(!ids(&page).contains(&"omelette"));

        let (_, ready) = get(
            &recipes,
            json!({"meal": "dinner", "day": DAY, "cookNow": "true"}),
        )
        .await;
        assert_eq!(ids(&ready), ["stew-a"]);

        let (_, using) = get(
            &recipes,
            json!({"meal": "any", "day": DAY, "uses": "garlic,chickenthigh,cilantro", "limit": "20"}),
        )
        .await;
        assert_eq!(using["items"][0]["id"], "stew-a", "uses the most of them");
        assert_eq!(using["items"][0]["uses"], json!(["garlic", "chickenthigh"]));
        let using = ids(&using);
        assert!(using.contains(&"garlic-rice") && !using.contains(&"tacos"));

        let (_, breakfast) = get(&recipes, json!({"meal": "breakfast", "day": DAY})).await;
        assert_eq!(ids(&breakfast), ["omelette"]);
        assert_eq!(breakfast["items"][0]["servings"], Value::Null);
        assert_eq!(breakfast["items"][0]["reasons"], json!(["Have 1 of 2"]));

        let (_, first) = get(&recipes, json!({"meal": "any", "day": DAY, "limit": "1"})).await;
        let total = first["total"].as_u64().unwrap();
        assert!(total >= 3, "every dish once, catalog included");
        assert_eq!(first["nextOffset"], 1);
        assert_eq!(first["courses"], json!([]));
        let (_, last) = get(
            &recipes,
            json!({"meal": "any", "day": DAY, "limit": "1", "offset": (total - 1).to_string()}),
        )
        .await;
        assert_eq!(last["items"].as_array().unwrap().len(), 1);
        assert_eq!(last["nextOffset"], Value::Null);

        for bad in [
            json!({"meal": "brunch"}),
            json!({"limit": "21"}),
            json!({"maxMinutes": "0"}),
            json!({"cuisine": "klingon"}),
            json!({"cookNow": "yes"}),
            json!({"day": "2026-13-01"}),
        ] {
            assert_eq!(
                get(&recipes, bad.clone()).await.0,
                StatusCode::UNPROCESSABLE_ENTITY,
                "{bad}"
            );
        }
        drop(recipes);
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn pantry_staples_and_to_taste_follow_preferences_and_exclude_staples_only_from_cook_now()
    {
        let (db, path) = temp_db("recipes-suggest-staples");
        let images =
            std::env::temp_dir().join(format!("coach-suggest-staples-{}", std::process::id()));
        let recipes = Recipes::new(db.clone(), images, HttpFetcher::default()).unwrap();

        let fixtures = [
            Fixture {
                key: "poached-eggs",
                name: "Poached eggs",
                course: "breakfast",
                cuisine: None,
                minutes: Some(10),
                servings: Some(1),
                nutrition: None,
                lines: &[
                    "2 eggs",
                    "2 cups water",
                    "1 tsp salt",
                    "1/2 tsp black pepper",
                    "Red pepper flakes, to taste",
                ],
            },
            Fixture {
                key: "brine-only",
                name: "Simple brine",
                course: "breakfast",
                cuisine: None,
                minutes: Some(5),
                servings: Some(1),
                nutrition: None,
                lines: &["2 cups water", "1 tbsp salt", "1 tsp black pepper"],
            },
        ];
        db.write(move |tx, s| {
            for fixture in fixtures {
                ingest_draft(tx, s, draft(fixture))?;
            }
            Ok(())
        })
        .await
        .unwrap();

        // Stock eggs AND salt/water/red pepper flakes: staples and unmeasured toTaste still
        // go to notCounted and never count as have.
        stock(&db, "Eggs", 6.0, "each").await;
        stock(&db, "Water", 4.0, "cup").await;
        stock(&db, "Salt", 500.0, "g").await;
        stock(&db, "Red pepper flakes", 1.0, "jar").await;

        let (status, page) = get(&recipes, json!({"meal": "breakfast", "day": DAY})).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        let items = page["items"].as_array().unwrap();
        let poached = items.iter().find(|i| i["id"] == "poached-eggs").unwrap();
        assert_eq!(poached["breakdown"]["haveCount"], 1);
        assert_eq!(poached["breakdown"]["needCount"], 1);
        assert_eq!(poached["breakdown"]["missing"], json!([]));
        assert_eq!(poached["reasons"], json!(["Have all 1", "10 min"]));
        let not_counted: Vec<(u64, &str)> = poached["breakdown"]["notCounted"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                (
                    r["position"].as_u64().unwrap(),
                    r["reason"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            not_counted,
            [(1, "staple"), (2, "staple"), (3, "staple"), (4, "toTaste")]
        );

        let brine = items.iter().find(|i| i["id"] == "brine-only").unwrap();
        assert_eq!(brine["breakdown"]["haveCount"], 0);
        assert_eq!(brine["breakdown"]["needCount"], 0);
        assert_eq!(
            brine["breakdown"]["notCounted"].as_array().unwrap().len(),
            3
        );

        // cookNow=true includes poached-eggs (1/1) and excludes brine-only (0/0 staples-only).
        let (_, ready) = get(
            &recipes,
            json!({"meal": "breakfast", "day": DAY, "cookNow": "true"}),
        )
        .await;
        assert_eq!(ids(&ready), ["poached-eggs"]);

        // Updating /v1/preferences to clear staples causes water/salt/black pepper to count:
        // black pepper is not in the pantry, so poached-eggs is no longer cookNow.
        crate::preferences::tests::put(&db, json!({"pantryStaples": [], "version": 0}))
            .await
            .unwrap();
        let (_, after_clear) = get(
            &recipes,
            json!({"meal": "breakfast", "day": DAY, "cookNow": "true"}),
        )
        .await;
        assert!(ids(&after_clear).is_empty());

        let (_, breakfast) = get(&recipes, json!({"meal": "breakfast", "day": DAY})).await;
        let poached = breakfast["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == "poached-eggs")
            .unwrap();
        assert_eq!(poached["breakdown"]["haveCount"], 3);
        assert_eq!(poached["breakdown"]["needCount"], 4);
        assert_eq!(poached["breakdown"]["missing"][0]["key"], "black pepper");
        assert_eq!(
            poached["breakdown"]["notCounted"].as_array().unwrap().len(),
            1
        );
        assert_eq!(poached["breakdown"]["notCounted"][0]["reason"], "toTaste");

        drop(recipes);
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    /// A price paid for `key`: an emptied pantry item (no stock) with its observation.
    async fn paid(
        db: &CoachDb,
        key: &'static str,
        cents: i64,
        amount: f64,
        unit: &'static str,
        days_ago: i32,
    ) {
        db.write_fixture(move |tx, s| {
            let item = format!("item-paid-{key}-{days_ago}");
            tx.insert(s.pantry_item)
                .values([
                    InsertPantryItem::new(&item, &item, "{}", key, unit, "pantry")
                        .with_quantity_milli(0),
                ])
                .execute()?;
            let ingredient = crate::ingredients::ensure(tx, s, key)?.unwrap();
            let observed_on = crate::foods::today()
                .checked_sub(jiff::ToSpan::days(days_ago))
                .unwrap()
                .to_string();
            tx.insert(s.price_observation)
                .values([crate::storage::InsertPriceObservation::new(
                    format!("price-{item}"),
                    format!("request-{item}"),
                    "{}",
                    ingredient,
                    observed_on,
                    cents,
                    Quantity::from_f64(amount).unwrap().milli(),
                    unit,
                    "pantryAdd",
                )
                .with_pantry_item_id(crate::storage::nullable(Some(item.as_str())))])
                .execute()?;
            Ok(())
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn costs_come_from_prices_paid_and_macro_fit_from_usda_nutrition() {
        use crate::recipes::nutrition::test_support::{GARLIC_RICE, draft as recipe};

        let (db, path) = temp_db("recipes-suggest-prices");
        let images =
            std::env::temp_dir().join(format!("coach-suggest-prices-{}", std::process::id()));
        let recipes = Recipes::new(db.clone(), images, HttpFetcher::default()).unwrap();
        db.write(|tx, s| {
            ingest_draft(
                tx,
                s,
                recipe("garlic-rice", "Garlic rice", Some(4), GARLIC_RICE),
            )?;
            Ok(())
        })
        .await
        .unwrap();
        let goal = Goal {
            calories: Some(2000),
            ..Goal::default()
        };
        assert!(db.save_goal(0, goal).await.unwrap());
        let today = crate::foods::today().to_string();
        let query = json!({"meal": "any", "q": "garlic rice", "day": today});

        // No prices and no USDA data yet: cost and fit are unknown, never zero.
        let (_, page) = get(&recipes, query.clone()).await;
        let item = &page["items"][0];
        assert_eq!(item["reasons"], json!(["Have 0 of 4", "30 min"]));
        assert_eq!(
            (
                &item["breakdown"]["costCents"],
                &item["breakdown"]["pricedCents"],
                &item["breakdown"]["unpricedCount"]
            ),
            (&Value::Null, &Value::Null, &json!(4))
        );
        assert_eq!(item["breakdown"]["macroFit"], Value::Null);

        // Whole packages at the last price paid within 180 days.
        paid(&db, "canola oil", 599, 48.0, "fl oz", 3).await; // 2 tbsp: one 48 fl oz bottle
        paid(&db, "garlic", 50, 10.0, "clove", 10).await; // 2 cloves: one 10-clove bag
        paid(&db, "garlic", 40, 10.0, "clove", 181).await; // too old to count
        paid(&db, "white rice", 249, 2.0, "lb", 1).await; // 1 cup: cups don't convert to lb
        paid(&db, "onion", 99, 1.0, "each", 181).await; // too old: the onion stays unpriced
        crate::library::fdc::fixtures::load(&db).await;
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

        let (status, page) = get(&recipes, query).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        let item = &page["items"][0];
        let facts = &item["breakdown"];
        assert_eq!(
            facts["missing"]
                .as_array()
                .unwrap()
                .iter()
                .map(|m| (m["line"].as_str().unwrap(), m.get("costCents").cloned()))
                .collect::<Vec<_>>(),
            [
                ("1 large onion, diced", None),
                ("2 cloves garlic, minced", Some(json!(50))),
                ("2 tbsp canola oil", Some(json!(599))),
                ("1 cup white rice", None),
            ]
        );
        assert_eq!(
            (
                &facts["costCents"],
                &facts["pricedCents"],
                &facts["unpricedCount"]
            ),
            (&Value::Null, &json!(649), &json!(2))
        );
        assert_eq!(
            facts["macroFit"],
            json!({"kcal": 248, "proteinG": 4, "basis": "computed", "fit": "fits"})
        );
        assert_eq!(
            item["reasons"],
            json!([
                "Have 0 of 4",
                "$6.49 to buy + 2 unpriced",
                "+4 g protein",
                "Fits 2,000 kcal left",
                "30 min"
            ])
        );
        drop(recipes);
        drop(db);
        let _ = std::fs::remove_file(path);
    }
}
