//! Loads what `coach_core::recipe_nutrition` needs: each line's canonical ingredient, the FDC
//! food it links to, that food's per-100 g nutrients and its household portions. Computed
//! on read (nothing cached), so a new link, rejection or FDC load shows up at once.

use std::collections::{HashMap, HashSet};

use coach_core::{
    fdc::{PortionKind, per_100g},
    ingredient_line::IngredientUsage,
    recipe::DeclaredNutrition,
    recipe_nutrition::{self, Food, Line, NutritionView, Portion, RecipeNutrition},
    units::Quantity,
};
use drizzle::core::expr::{eq, in_array};

use crate::{
    ingredients::IN_CHUNK,
    storage::{
        DbResult, Schema, SelectCanonicalIngredient, SelectFdcFood, SelectFdcNutrient,
        SelectFdcPortion, SelectIngredientFdcMap, SelectRecipe, SelectRecipeIngredient, Tx,
    },
};

/// Canonical ingredients by id, with the FDC food each links to.
#[derive(Default)]
pub struct FoodIndex {
    keys: HashMap<String, String>,
    foods: HashMap<String, Food>,
}

impl FoodIndex {
    pub fn food(&self, ingredient_id: &str) -> Option<&Food> {
        self.foods.get(ingredient_id)
    }
}

fn chunked<T, R>(ids: &[T], mut load: impl FnMut(&[T]) -> DbResult<Vec<R>>) -> DbResult<Vec<R>> {
    let mut out = Vec::new();
    for chunk in ids.chunks(IN_CHUNK) {
        out.extend(load(chunk)?);
    }
    Ok(out)
}

fn portion(row: &SelectFdcPortion) -> Option<Portion> {
    let kind = PortionKind::parse(&row.kind)?;
    (row.amount > 0.0 && row.gram_weight > 0.0).then(|| Portion {
        kind,
        unit: row.unit.clone(),
        descriptor: row.descriptor.clone(),
        grams_per_unit: row.gram_weight / row.amount,
        sequence: row.sequence,
    })
}

fn usable(portions: &[Portion]) -> bool {
    portions
        .iter()
        .any(|p| matches!(p.kind, PortionKind::Volume | PortionKind::Count))
}

/// Loads the linked foods of these canonical ingredients.
pub fn load_foods(tx: &Tx<'_>, s: Schema, ingredient_ids: &HashSet<String>) -> DbResult<FoodIndex> {
    let ids: Vec<String> = ingredient_ids.iter().cloned().collect();
    let canonical: Vec<SelectCanonicalIngredient> = chunked(&ids, |chunk| {
        tx.select(())
            .from(s.canonical_ingredient)
            .r#where(in_array(
                s.canonical_ingredient.id,
                chunk.iter().map(String::as_str),
            ))
            .all()
    })?;
    let keys: HashMap<String, String> = canonical
        .into_iter()
        .map(|row| (row.id, row.name_key))
        .collect();
    let maps: Vec<SelectIngredientFdcMap> = chunked(&ids, |chunk| {
        tx.select(())
            .from(s.ingredient_fdc_map)
            .r#where(in_array(
                s.ingredient_fdc_map.canonical_ingredient_id,
                chunk.iter().map(String::as_str),
            ))
            .all()
    })?;
    let mut fdc_ids: Vec<i64> = maps.iter().map(|m| m.fdc_id).collect();
    fdc_ids.sort_unstable();
    fdc_ids.dedup();
    let foods: Vec<SelectFdcFood> = chunked(&fdc_ids, |chunk| {
        tx.select(())
            .from(s.fdc_food)
            .r#where(in_array(s.fdc_food.fdc_id, chunk.iter().copied()))
            .all()
    })?;
    let nutrients: Vec<SelectFdcNutrient> = chunked(&fdc_ids, |chunk| {
        tx.select(())
            .from(s.fdc_nutrient)
            .r#where(in_array(s.fdc_nutrient.fdc_id, chunk.iter().copied()))
            .all()
    })?;
    let mut amounts: HashMap<i64, Vec<(u16, f64)>> = HashMap::new();
    for row in nutrients {
        amounts
            .entry(row.fdc_id)
            .or_default()
            .push((row.nutrient_id, row.amount));
    }
    let mut portions = load_portions(tx, s, &fdc_ids)?;

    // Twin rule: a food with no usable portion borrows those of the food with the identical
    // description in the other dataset ("Garlic, raw": Foundation has only RACC, SR Legacy
    // has `clove`). Same description, same food; nothing else is borrowed.
    for food in &foods {
        if portions.get(&food.fdc_id).is_some_and(|p| usable(p)) {
            continue;
        }
        let twins: Vec<SelectFdcFood> = tx
            .select(())
            .from(s.fdc_food)
            .r#where(eq(s.fdc_food.description, &food.description))
            .all()?;
        let twin_ids: Vec<i64> = twins
            .iter()
            .filter(|twin| twin.source_id != food.source_id)
            .map(|twin| twin.fdc_id)
            .collect();
        if let Some(borrowed) = load_portions(tx, s, &twin_ids)?
            .into_values()
            .find(|p| usable(p))
        {
            portions.insert(food.fdc_id, borrowed);
        }
    }

    let by_fdc: HashMap<i64, Food> = foods
        .into_iter()
        .map(|food| {
            let fdc_id = food.fdc_id;
            (
                fdc_id,
                Food {
                    fdc_id,
                    description: food.description,
                    per_100g: per_100g(amounts.get(&fdc_id).map_or(&[][..], Vec::as_slice)),
                    portions: portions.remove(&fdc_id).unwrap_or_default(),
                },
            )
        })
        .collect();
    let foods = maps
        .into_iter()
        .filter_map(|map| {
            by_fdc
                .get(&map.fdc_id)
                .map(|food| (map.canonical_ingredient_id, food.clone()))
        })
        .collect();
    Ok(FoodIndex { keys, foods })
}

fn load_portions(tx: &Tx<'_>, s: Schema, fdc_ids: &[i64]) -> DbResult<HashMap<i64, Vec<Portion>>> {
    let rows: Vec<SelectFdcPortion> = chunked(fdc_ids, |chunk| {
        tx.select(())
            .from(s.fdc_portion)
            .r#where(in_array(s.fdc_portion.fdc_id, chunk.iter().copied()))
            .all()
    })?;
    let mut out: HashMap<i64, Vec<Portion>> = HashMap::new();
    for row in rows {
        if let Some(p) = portion(&row) {
            out.entry(row.fdc_id).or_default().push(p);
        }
    }
    Ok(out)
}

/// The canonical ingredient ids these lines use.
pub fn ingredient_ids<'a>(
    rows: impl IntoIterator<Item = &'a SelectRecipeIngredient>,
) -> HashSet<String> {
    rows.into_iter()
        .filter_map(|row| row.canonical_ingredient_id.clone())
        .collect()
}

pub fn lines(rows: &[SelectRecipeIngredient], index: &FoodIndex) -> Vec<Line> {
    rows.iter()
        .map(|row| Line {
            position: row.position,
            line: row.line.clone(),
            quantity: row.quantity_milli.and_then(Quantity::from_milli),
            quantity_max: row.quantity_max_milli.and_then(Quantity::from_milli),
            unit: row.unit.clone(),
            usage: IngredientUsage::parse(&row.usage).unwrap_or(IngredientUsage::Needed),
            ingredient_key: row
                .canonical_ingredient_id
                .as_deref()
                .and_then(|id| index.keys.get(id).cloned()),
            ingredient_id: row.canonical_ingredient_id.clone(),
        })
        .collect()
}

pub fn compute(rows: &[SelectRecipeIngredient], index: &FoodIndex) -> RecipeNutrition {
    recipe_nutrition::compute(&lines(rows, index), |id| index.food(id))
}

/// Effective servings: the owner's, else the source's.
pub fn servings(recipe: &SelectRecipe) -> Option<u32> {
    recipe.servings_owner.or(recipe.servings)
}

/// One recipe's computed nutrition and its view, reading its lines.
pub fn for_recipe(
    tx: &Tx<'_>,
    s: Schema,
    recipe: &SelectRecipe,
) -> DbResult<(RecipeNutrition, NutritionView)> {
    let rows: Vec<SelectRecipeIngredient> = tx
        .select(())
        .from(s.recipe_ingredient)
        .r#where(eq(s.recipe_ingredient.recipe_id, &recipe.id))
        .all()?;
    let index = load_foods(tx, s, &ingredient_ids(&rows))?;
    let computed = compute(&rows, &index);
    let view = recipe_nutrition::view(
        &computed,
        servings(recipe),
        recipe.declared_nutrition.as_ref(),
    );
    Ok((computed, view))
}

/// The effective per-serving nutrition for logging and ranking.
pub fn effective(
    computed: &RecipeNutrition,
    recipe: &SelectRecipe,
) -> Option<recipe_nutrition::Effective> {
    let declared: Option<&DeclaredNutrition> = recipe.declared_nutrition.as_ref();
    recipe_nutrition::effective(computed, servings(recipe), declared)
}

#[cfg(test)]
pub(crate) mod test_support {
    use coach_core::ingredient_line;

    use crate::recipes::store::{IngredientDraft, RecipeDraft, StepDraft};

    /// An imported main-course recipe with these lines as written.
    pub fn draft(id: &str, name: &str, servings: Option<u32>, lines: &[&str]) -> RecipeDraft {
        RecipeDraft {
            preferred_id: Some(id.to_owned()),
            source_id: "import".into(),
            source_key: id.to_owned(),
            canonical_url: Some(format!("https://example.com/{id}")),
            raw_url: Some(format!("https://example.com/{id}")),
            source_name: Some("Example".into()),
            label: None,
            name: name.to_owned(),
            description: None,
            image_source_url: None,
            image_path: None,
            video_url: None,
            servings,
            yield_text: None,
            serving_size: None,
            total_minutes: Some(30),
            prep_minutes: None,
            cook_minutes: None,
            category: None,
            course: Some("main".into()),
            area: None,
            cuisine: None,
            tags: vec![],
            declared_nutrition: None,
            ingredients: lines
                .iter()
                .map(|line| IngredientDraft {
                    section: None,
                    ingredient: ingredient_line::parse(line),
                    guide_key: None,
                })
                .collect(),
            steps: vec![StepDraft {
                text: format!("Cook the {name}."),
                section: None,
                minutes: None,
                cue: None,
            }],
            private: true,
            sample: false,
            created_at_override: None,
        }
    }

    /// Lines whose ingredients the FDC excerpts cover (onion, garlic, canola oil) or don't
    /// (white rice, until the owner links it), plus a to-taste line.
    pub const GARLIC_RICE: &[&str] = &[
        "1 large onion, diced",
        "2 cloves garlic, minced",
        "2 tbsp canola oil",
        "1 cup white rice",
        "Salt, to taste",
    ];
}
