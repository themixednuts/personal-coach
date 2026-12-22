//! Canonical ingredients and their USDA FoodData Central links (`/v1/ingredients`).
//!
//! A canonical ingredient is one space-folded match key (`coach_core::suggest::match_key`),
//! created the first time a recipe line or a priced pantry item uses it. Its FDC link is
//! either `auto` (the matching rule found exactly one food, `coach_core::fdc::pick_auto`) or
//! the owner's (`PUT /{id}/fdc`). The owner can also reject a food for an ingredient
//! (`PUT /{id}/fdc/rejections/{fdcId}`): it is never linked automatically or offered again.
//! Nothing else links: an ingredient with zero or several qualifying foods stays unlinked,
//! and its lines are listed as missing in recipe nutrition.

use std::collections::{HashMap, HashSet};

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, put},
};
use coach_core::{
    fdc::{Candidate, Dataset, FoodRef, pick_auto, rank_candidates},
    recipe_identity::fold_text,
    suggest::{compact_key, match_key},
};
use drizzle::core::{
    asc,
    expr::{and, eq, in_array, is_null},
};
use serde::{Deserialize, Serialize};

use crate::storage::{
    CoachDb, DbResult, InsertCanonicalIngredient, InsertIngredientFdcMap,
    InsertIngredientFdcRejection, Schema, SelectCanonicalIngredient, SelectFdcFood,
    SelectFdcFoodKey, SelectIngredientFdcMap, SelectIngredientFdcRejection, SelectRecipe,
    SelectRecipeIngredient, StorageError, Tx,
};

type Reply = (StatusCode, String);

const DEFAULT_LIMIT: usize = 50;
const MAX_LIMIT: usize = 200;
const CANDIDATES: usize = 10;
/// SQLite binds at most 32,766 parameters; stay far below.
pub(crate) const IN_CHUNK: usize = 500;

/// `name_key` with spaces as hyphens.
fn slug(name_key: &str) -> String {
    name_key.split_whitespace().collect::<Vec<_>>().join("-")
}

/// The canonical ingredient for a match key, created (and auto-linked) on first use.
pub fn ensure(tx: &Tx<'_>, s: Schema, key: &str) -> DbResult<Option<String>> {
    let compact = compact_key(key);
    if compact.is_empty() {
        return Ok(None);
    }
    let existing: Option<SelectCanonicalIngredient> = tx
        .select(())
        .from(s.canonical_ingredient)
        .r#where(eq(s.canonical_ingredient.compact_key, &compact))
        .get()?;
    if let Some(existing) = existing {
        return Ok(Some(existing.id));
    }
    let name_key = key.split_whitespace().collect::<Vec<_>>().join(" ");
    let id = slug(&name_key);
    tx.insert(s.canonical_ingredient)
        .values([InsertCanonicalIngredient::new(&id, &name_key, &compact)])
        .execute()?;
    auto_link(tx, s, &id, &compact)?;
    Ok(Some(id))
}

/// The canonical ingredient for a name as written (a recipe item or pantry item name, with
/// the product's brand removed), created on first use.
pub fn for_name(
    tx: &Tx<'_>,
    s: Schema,
    name: &str,
    brand: Option<&str>,
) -> DbResult<Option<String>> {
    match match_key(name, brand) {
        Some(key) => ensure(tx, s, &key),
        None => Ok(None),
    }
}

fn food_refs(tx: &Tx<'_>, s: Schema, ids: &[i64]) -> DbResult<Vec<SelectFdcFood>> {
    let mut out = Vec::with_capacity(ids.len());
    for chunk in ids.chunks(IN_CHUNK) {
        let rows: Vec<SelectFdcFood> = tx
            .select(())
            .from(s.fdc_food)
            .r#where(in_array(s.fdc_food.fdc_id, chunk.iter().copied()))
            .all()?;
        out.extend(rows);
    }
    Ok(out)
}

fn dataset(source_id: &str) -> Dataset {
    Dataset::parse(source_id).unwrap_or(Dataset::SrLegacy)
}

/// Recomputes the automatic link of one ingredient. An owner link is never touched.
pub fn auto_link(tx: &Tx<'_>, s: Schema, id: &str, compact: &str) -> DbResult<()> {
    let map = s.ingredient_fdc_map;
    let current: Option<SelectIngredientFdcMap> = tx
        .select(())
        .from(map)
        .r#where(eq(map.canonical_ingredient_id, id))
        .get()?;
    if current.as_ref().is_some_and(|row| row.origin == "owner") {
        return Ok(());
    }
    let keys: Vec<SelectFdcFoodKey> = tx
        .select(())
        .from(s.fdc_food_key)
        .r#where(eq(s.fdc_food_key.key, compact))
        .all()?;
    let ids: Vec<i64> = keys.iter().map(|row| row.fdc_id).collect();
    let qualifying: Vec<FoodRef> = food_refs(tx, s, &ids)?
        .into_iter()
        .map(|food| FoodRef {
            fdc_id: food.fdc_id,
            dataset: dataset(&food.source_id),
            description: food.description,
            retired: food.retired,
        })
        .collect();
    let rejected: HashSet<i64> = rejections(tx, s, id)?.into_iter().collect();
    let pick = pick_auto(&qualifying, &rejected);
    if current.as_ref().map(|row| row.fdc_id) == pick {
        return Ok(());
    }
    if current.is_some() {
        tx.delete(map)
            .r#where(eq(map.canonical_ingredient_id, id))
            .execute()?;
    }
    if let Some(fdc_id) = pick {
        tx.insert(map)
            .values([InsertIngredientFdcMap::new(id, fdc_id, "auto")])
            .execute()?;
    }
    Ok(())
}

/// Recomputes every automatic link (after an FDC load). Returns how many ingredients are
/// linked afterwards.
pub fn relink_all(tx: &Tx<'_>, s: Schema) -> DbResult<usize> {
    let all: Vec<SelectCanonicalIngredient> = tx.select(()).from(s.canonical_ingredient).all()?;
    for row in &all {
        auto_link(tx, s, &row.id, &row.compact_key)?;
    }
    let linked: Vec<SelectIngredientFdcMap> = tx.select(()).from(s.ingredient_fdc_map).all()?;
    Ok(linked.len())
}

fn rejections(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Vec<i64>> {
    let rows: Vec<SelectIngredientFdcRejection> = tx
        .select(())
        .from(s.ingredient_fdc_rejection)
        .r#where(eq(s.ingredient_fdc_rejection.canonical_ingredient_id, id))
        .all()?;
    Ok(rows.into_iter().map(|row| row.fdc_id).collect())
}

// ---- Views ----

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoodView {
    pub fdc_id: i64,
    pub description: String,
    pub source_id: String,
    pub category: Option<String>,
    pub retired: bool,
}

impl From<SelectFdcFood> for FoodView {
    fn from(row: SelectFdcFood) -> Self {
        Self {
            fdc_id: row.fdc_id,
            description: row.description,
            source_id: row.source_id,
            category: row.category,
            retired: row.retired,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkView {
    /// `auto`: the matching rule found exactly this food; `owner`: the owner chose it.
    pub origin: String,
    pub decided_at: String,
    pub food: FoodView,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IngredientView {
    pub id: String,
    pub name: String,
    /// Non-deleted recipe variations with a line for this ingredient.
    pub recipe_count: usize,
    pub link: Option<LinkView>,
    pub rejected_count: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IngredientDetail {
    #[serde(flatten)]
    pub ingredient: IngredientView,
    /// Foods the owner may choose, in a stated order (`coach_core::fdc::rank_candidates`),
    /// without the linked food and rejected foods. Never applied without the owner.
    pub candidates: Vec<FoodView>,
    pub rejected: Vec<FoodView>,
}

fn recipe_counts(tx: &Tx<'_>, s: Schema) -> DbResult<HashMap<String, usize>> {
    let live: HashSet<String> = tx
        .select(())
        .from(s.recipe)
        .r#where(is_null(s.recipe.deleted_at))
        .all::<SelectRecipe, _, _>()?
        .into_iter()
        .map(|row| row.id)
        .collect();
    let lines: Vec<SelectRecipeIngredient> = tx.select(()).from(s.recipe_ingredient).all()?;
    let mut seen: HashSet<(String, String)> = HashSet::new();
    let mut counts: HashMap<String, usize> = HashMap::new();
    for line in lines {
        let Some(id) = line.canonical_ingredient_id else {
            continue;
        };
        if live.contains(&line.recipe_id) && seen.insert((id.clone(), line.recipe_id)) {
            *counts.entry(id).or_default() += 1;
        }
    }
    Ok(counts)
}

fn views(
    tx: &Tx<'_>,
    s: Schema,
    rows: Vec<SelectCanonicalIngredient>,
    counts: &HashMap<String, usize>,
) -> DbResult<Vec<IngredientView>> {
    let maps: HashMap<String, SelectIngredientFdcMap> = tx
        .select(())
        .from(s.ingredient_fdc_map)
        .all::<SelectIngredientFdcMap, _, _>()?
        .into_iter()
        .map(|row| (row.canonical_ingredient_id.clone(), row))
        .collect();
    let mut rejected: HashMap<String, usize> = HashMap::new();
    for row in tx
        .select(())
        .from(s.ingredient_fdc_rejection)
        .all::<SelectIngredientFdcRejection, _, _>()?
    {
        *rejected.entry(row.canonical_ingredient_id).or_default() += 1;
    }
    let food_ids: Vec<i64> = rows
        .iter()
        .filter_map(|row| maps.get(&row.id).map(|map| map.fdc_id))
        .collect();
    let foods: HashMap<i64, SelectFdcFood> = food_refs(tx, s, &food_ids)?
        .into_iter()
        .map(|food| (food.fdc_id, food))
        .collect();
    Ok(rows
        .into_iter()
        .map(|row| {
            let link = maps.get(&row.id).and_then(|map| {
                foods.get(&map.fdc_id).map(|food| LinkView {
                    origin: map.origin.clone(),
                    decided_at: map.decided_at.clone(),
                    food: FoodView::from(food.clone()),
                })
            });
            IngredientView {
                recipe_count: counts.get(&row.id).copied().unwrap_or(0),
                rejected_count: rejected.get(&row.id).copied().unwrap_or(0),
                id: row.id,
                name: row.name_key,
                link,
            }
        })
        .collect())
}

fn find(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<SelectCanonicalIngredient>> {
    tx.select(())
        .from(s.canonical_ingredient)
        .r#where(eq(s.canonical_ingredient.id, id))
        .get()
}

fn detail(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<IngredientDetail>> {
    let Some(row) = find(tx, s, id)? else {
        return Ok(None);
    };
    let counts = recipe_counts(tx, s)?;
    let key = row.name_key.clone();
    let ingredient = views(tx, s, vec![row], &counts)?
        .pop()
        .ok_or_else(|| crate::storage::vanished("the ingredient"))?;
    let rejected_ids = rejections(tx, s, id)?;
    let mut excluded: HashSet<i64> = rejected_ids.iter().copied().collect();
    if let Some(link) = &ingredient.link {
        excluded.insert(link.food.fdc_id);
    }
    let foods: Vec<SelectFdcFood> = tx
        .select(())
        .from(s.fdc_food)
        .r#where(eq(s.fdc_food.retired, false))
        .all()?;
    let candidates: Vec<Candidate> = foods
        .iter()
        .map(|food| Candidate {
            fdc_id: food.fdc_id,
            dataset: dataset(&food.source_id),
            head_key: food.head_key.clone(),
            qualifiers: food.qualifiers.clone(),
        })
        .collect();
    let order = rank_candidates(&key, &candidates, &excluded, CANDIDATES);
    let by_id: HashMap<i64, &SelectFdcFood> = foods.iter().map(|f| (f.fdc_id, f)).collect();
    let candidates = order
        .into_iter()
        .filter_map(|fdc_id| {
            by_id
                .get(&fdc_id)
                .map(|food| FoodView::from((*food).clone()))
        })
        .collect();
    let rejected = food_refs(tx, s, &rejected_ids)?
        .into_iter()
        .map(FoodView::from)
        .collect();
    Ok(Some(IngredientDetail {
        ingredient,
        candidates,
        rejected,
    }))
}

// ---- Routes ----

pub fn routes(db: CoachDb) -> Router {
    Router::new()
        .route("/", get(list))
        .route("/fdc-foods", get(search_foods))
        .route("/{id}", get(one))
        .route("/{id}/fdc", put(link).delete(unlink))
        .route(
            "/{id}/fdc/rejections/{fdc_id}",
            put(reject).delete(unreject),
        )
        .with_state(db)
}

fn unavailable(error: StorageError) -> Reply {
    eprintln!("Ingredient storage unavailable: {error}");
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "Couldn't reach your ingredients. Try again.".into(),
    )
}

fn invalid(message: impl Into<String>) -> Reply {
    (StatusCode::UNPROCESSABLE_ENTITY, message.into())
}

fn not_found() -> Reply {
    (StatusCode::NOT_FOUND, "Unknown ingredient.".into())
}

fn page_bounds(limit: Option<&str>, offset: Option<&str>) -> Result<(usize, usize), Reply> {
    let limit = match limit.map(str::trim).filter(|v| !v.is_empty()) {
        None => DEFAULT_LIMIT,
        Some(raw) => raw
            .parse::<usize>()
            .ok()
            .filter(|v| (1..=MAX_LIMIT).contains(v))
            .ok_or_else(|| invalid("Ask for 1 to 200 ingredients."))?,
    };
    let offset = match offset.map(str::trim).filter(|v| !v.is_empty()) {
        None => 0,
        Some(raw) => raw
            .parse::<usize>()
            .map_err(|_| invalid("Enter an offset of 0 or more."))?,
    };
    Ok((limit, offset))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListQuery {
    status: Option<String>,
    q: Option<String>,
    limit: Option<String>,
    offset: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct IngredientPage {
    total: usize,
    limit: usize,
    offset: usize,
    next_offset: Option<usize>,
    items: Vec<IngredientView>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    All,
    Linked,
    Unlinked,
    Owner,
}

/// Ingredients used by the most recipes first, then by name.
async fn list(
    State(db): State<CoachDb>,
    Query(query): Query<ListQuery>,
) -> Result<Json<IngredientPage>, Reply> {
    let status = match query.status.as_deref().map(str::trim) {
        None | Some("" | "all") => Status::All,
        Some("linked") => Status::Linked,
        Some("unlinked") => Status::Unlinked,
        Some("owner") => Status::Owner,
        Some(_) => return Err(invalid("Choose all, linked, unlinked or owner.")),
    };
    let (limit, offset) = page_bounds(query.limit.as_deref(), query.offset.as_deref())?;
    let q = query.q.as_deref().map(fold_text).filter(|q| !q.is_empty());
    db.read(move |tx, s| {
        let rows: Vec<SelectCanonicalIngredient> = tx
            .select(())
            .from(s.canonical_ingredient)
            .order_by(asc(s.canonical_ingredient.name_key))
            .all()?;
        let rows = rows
            .into_iter()
            .filter(|row| q.as_deref().is_none_or(|q| row.name_key.contains(q)))
            .collect();
        let counts = recipe_counts(tx, s)?;
        let mut items: Vec<IngredientView> = views(tx, s, rows, &counts)?
            .into_iter()
            .filter(|view| match status {
                Status::All => true,
                Status::Linked => view.link.is_some(),
                Status::Unlinked => view.link.is_none(),
                Status::Owner => view.link.as_ref().is_some_and(|l| l.origin == "owner"),
            })
            .collect();
        items.sort_by(|a, b| {
            b.recipe_count
                .cmp(&a.recipe_count)
                .then_with(|| a.name.cmp(&b.name))
        });
        let total = items.len();
        let items: Vec<IngredientView> = items.into_iter().skip(offset).take(limit).collect();
        let next_offset = (offset + items.len() < total).then(|| offset + items.len());
        Ok(IngredientPage {
            total,
            limit,
            offset,
            next_offset,
            items,
        })
    })
    .await
    .map(Json)
    .map_err(unavailable)
}

async fn one(
    State(db): State<CoachDb>,
    Path(id): Path<String>,
) -> Result<Json<IngredientDetail>, Reply> {
    db.read(move |tx, s| detail(tx, s, &id))
        .await
        .map_err(unavailable)?
        .map(Json)
        .ok_or_else(not_found)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FoodQuery {
    q: Option<String>,
    limit: Option<String>,
}

/// FDC foods whose description holds every word of `q`, Foundation first, then by
/// description. Retired foods are left out.
async fn search_foods(
    State(db): State<CoachDb>,
    Query(query): Query<FoodQuery>,
) -> Result<Json<Vec<FoodView>>, Reply> {
    let (limit, _) = page_bounds(query.limit.as_deref(), None)?;
    let words: Vec<String> = query
        .q
        .as_deref()
        .map(fold_text)
        .unwrap_or_default()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect();
    if words.is_empty() {
        return Err(invalid("Enter a food to search for."));
    }
    db.read(move |tx, s| {
        let foods: Vec<SelectFdcFood> = tx
            .select(())
            .from(s.fdc_food)
            .r#where(eq(s.fdc_food.retired, false))
            .all()?;
        let mut hits: Vec<SelectFdcFood> = foods
            .into_iter()
            .filter(|food| {
                let folded = fold_text(&food.description);
                words.iter().all(|w| folded.contains(w.as_str()))
            })
            .collect();
        hits.sort_by(|a, b| {
            (
                a.source_id != "fdcFoundation",
                a.description.len(),
                &a.description,
            )
                .cmp(&(
                    b.source_id != "fdcFoundation",
                    b.description.len(),
                    &b.description,
                ))
        });
        Ok(hits.into_iter().take(limit).map(FoodView::from).collect())
    })
    .await
    .map(Json)
    .map_err(unavailable)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LinkBody {
    fdc_id: i64,
}

enum Decided {
    Done(Box<IngredientDetail>),
    UnknownIngredient,
    UnknownFood,
}

/// "Use this USDA food": the owner's link, kept through every FDC load. Choosing a food also
/// lifts any rejection of it for this ingredient.
async fn link(
    State(db): State<CoachDb>,
    Path(id): Path<String>,
    Json(body): Json<LinkBody>,
) -> Result<Json<IngredientDetail>, Reply> {
    let outcome = db
        .write(move |tx, s| {
            if find(tx, s, &id)?.is_none() {
                return Ok(Decided::UnknownIngredient);
            }
            let food: Option<SelectFdcFood> = tx
                .select(())
                .from(s.fdc_food)
                .r#where(eq(s.fdc_food.fdc_id, body.fdc_id))
                .get()?;
            if food.is_none_or(|food| food.retired) {
                return Ok(Decided::UnknownFood);
            }
            let map = s.ingredient_fdc_map;
            tx.delete(map)
                .r#where(eq(map.canonical_ingredient_id, &id))
                .execute()?;
            tx.insert(map)
                .values([InsertIngredientFdcMap::new(&id, body.fdc_id, "owner")])
                .execute()?;
            let rejections = s.ingredient_fdc_rejection;
            tx.delete(rejections)
                .r#where(and(
                    eq(rejections.canonical_ingredient_id, &id),
                    eq(rejections.fdc_id, body.fdc_id),
                ))
                .execute()?;
            Ok(detail(tx, s, &id)?
                .map_or(Decided::UnknownIngredient, |d| Decided::Done(Box::new(d))))
        })
        .await
        .map_err(unavailable)?;
    decided(outcome)
}

fn decided(outcome: Decided) -> Result<Json<IngredientDetail>, Reply> {
    match outcome {
        Decided::Done(detail) => Ok(Json(*detail)),
        Decided::UnknownIngredient => Err(not_found()),
        Decided::UnknownFood => Err(invalid(
            "Choose a USDA food from the current FoodData Central release.",
        )),
    }
}

/// Forgets the owner's link; the matching rule applies again.
async fn unlink(State(db): State<CoachDb>, Path(id): Path<String>) -> Result<StatusCode, Reply> {
    let found = db
        .write(move |tx, s| {
            let Some(row) = find(tx, s, &id)? else {
                return Ok(false);
            };
            let map = s.ingredient_fdc_map;
            tx.delete(map)
                .r#where(and(
                    eq(map.canonical_ingredient_id, &id),
                    eq(map.origin, "owner"),
                ))
                .execute()?;
            auto_link(tx, s, &id, &row.compact_key)?;
            Ok(true)
        })
        .await
        .map_err(unavailable)?;
    if found {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(not_found())
    }
}

/// "Not this food": remembered, unlinked if it was the link, and never matched again.
async fn reject(
    State(db): State<CoachDb>,
    Path((id, fdc_id)): Path<(String, i64)>,
) -> Result<Json<IngredientDetail>, Reply> {
    let outcome = db
        .write(move |tx, s| {
            let Some(row) = find(tx, s, &id)? else {
                return Ok(Decided::UnknownIngredient);
            };
            let food: Option<SelectFdcFood> = tx
                .select(())
                .from(s.fdc_food)
                .r#where(eq(s.fdc_food.fdc_id, fdc_id))
                .get()?;
            if food.is_none() {
                return Ok(Decided::UnknownFood);
            }
            tx.insert(s.ingredient_fdc_rejection)
                .values([InsertIngredientFdcRejection::new(&id, fdc_id)])
                .on_conflict_do_nothing()
                .execute()?;
            let map = s.ingredient_fdc_map;
            tx.delete(map)
                .r#where(and(
                    eq(map.canonical_ingredient_id, &id),
                    eq(map.fdc_id, fdc_id),
                ))
                .execute()?;
            auto_link(tx, s, &id, &row.compact_key)?;
            Ok(detail(tx, s, &id)?
                .map_or(Decided::UnknownIngredient, |d| Decided::Done(Box::new(d))))
        })
        .await
        .map_err(unavailable)?;
    decided(outcome)
}

/// Lifts a rejection; the matching rule may link the food again.
async fn unreject(
    State(db): State<CoachDb>,
    Path((id, fdc_id)): Path<(String, i64)>,
) -> Result<StatusCode, Reply> {
    let found = db
        .write(move |tx, s| {
            let Some(row) = find(tx, s, &id)? else {
                return Ok(false);
            };
            let rejections = s.ingredient_fdc_rejection;
            tx.delete(rejections)
                .r#where(and(
                    eq(rejections.canonical_ingredient_id, &id),
                    eq(rejections.fdc_id, fdc_id),
                ))
                .execute()?;
            auto_link(tx, s, &id, &row.compact_key)?;
            Ok(true)
        })
        .await
        .map_err(unavailable)?;
    if found {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(not_found())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::{
        foods::tests::temp_db,
        library::fdc::fixtures,
        recipes::{
            nutrition::test_support::{GARLIC_RICE, draft},
            store::{hydrate_recipe, ingest_draft},
        },
    };

    async fn nutrition(db: &CoachDb, id: &'static str) -> Value {
        let record = db
            .read(move |tx, s| hydrate_recipe(tx, s, id, None))
            .await
            .unwrap()
            .unwrap();
        serde_json::to_value(record).unwrap()["nutrition"].clone()
    }

    async fn detail(db: &CoachDb, id: &str) -> Value {
        let Json(found) = one(State(db.clone()), Path(id.to_owned())).await.unwrap();
        serde_json::to_value(found).unwrap()
    }

    fn reasons(view: &Value) -> Vec<(String, String)> {
        view["computed"]["missing"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| {
                (
                    m["line"].as_str().unwrap().to_owned(),
                    m["reason"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    }

    #[tokio::test]
    async fn recipe_nutrition_counts_linked_lines_lists_the_rest_and_owner_decisions_stick() {
        let (db, path) = temp_db("ingredients-nutrition");
        db.write(|tx, s| {
            ingest_draft(
                tx,
                s,
                draft("garlic-rice", "Garlic rice", Some(4), GARLIC_RICE),
            )?;
            Ok(())
        })
        .await
        .unwrap();

        // Before any FDC data: nothing is known, every keyed line is listed, none is zero.
        let before = nutrition(&db, "garlic-rice").await;
        assert_eq!(before["basis"], "computed");
        assert_eq!(before["perServing"], Value::Null);
        assert_eq!(before["computed"]["wholeRecipe"]["kcal"], Value::Null);
        assert_eq!(
            before["computed"]["atLeastWholeRecipe"]["kcal"],
            Value::Null
        );
        assert_eq!(reasons(&before).len(), 4);
        assert!(reasons(&before).iter().all(|(_, r)| r == "noFdcFood"));
        assert_eq!(
            before["computed"]["notCounted"],
            json!([{"position": 4, "line": "Salt, to taste", "reason": "toTaste"}])
        );

        fixtures::load(&db).await;
        let partial = nutrition(&db, "garlic-rice").await;
        let counted: Vec<(String, i64, f64)> = partial["computed"]["counted"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                (
                    c["line"].as_str().unwrap().to_owned(),
                    c["fdcId"].as_i64().unwrap(),
                    c["grams"].as_f64().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            counted,
            [
                ("1 large onion, diced".to_owned(), 170_000, 150.0),
                ("2 cloves garlic, minced".to_owned(), 1_104_647, 6.0),
                ("2 tbsp canola oil".to_owned(), 172_336, 28.0),
            ],
            "garlic uses Foundation values with SR Legacy's clove weight (same description)"
        );
        assert_eq!(
            reasons(&partial),
            [("1 cup white rice".to_owned(), "noFdcFood".to_owned())]
        );
        assert_eq!(partial["computed"]["wholeRecipe"]["kcal"], Value::Null);
        assert_eq!(partial["computed"]["atLeastWholeRecipe"]["kcal"], 316.0);
        assert_eq!(partial["computed"]["atLeastPerServing"]["kcal"], 79.0);
        assert_eq!(
            partial["perServing"],
            Value::Null,
            "partial values are never per-serving facts"
        );

        // The unlinked queue shows what to settle, with candidates the owner may pick.
        let Json(unlinked) = list(
            State(db.clone()),
            Query(ListQuery {
                status: Some("unlinked".into()),
                q: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .unwrap();
        let names: Vec<&str> = unlinked.items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["salt", "white rice"]);
        assert_eq!(unlinked.items[1].recipe_count, 1);
        let rice = detail(&db, "white-rice").await;
        assert_eq!(rice["link"], Value::Null);
        assert_eq!(rice["candidates"][0]["fdcId"], 169_756);

        // "Use this USDA food": every line counts and per-serving values follow.
        let Json(linked) = link(
            State(db.clone()),
            Path("white-rice".into()),
            Json(LinkBody { fdc_id: 169_756 }),
        )
        .await
        .unwrap();
        assert_eq!(linked.ingredient.link.as_ref().unwrap().origin, "owner");
        let complete = nutrition(&db, "garlic-rice").await;
        assert_eq!(complete["basis"], "computed");
        assert_eq!(complete["label"], "Computed from USDA FoodData Central");
        assert_eq!(complete["computed"]["wholeRecipe"]["kcal"], 991.0);
        assert_eq!(complete["perServing"]["kcal"], 248.0);
        assert_eq!(complete["perServing"]["proteinG"], 3.8);
        assert_eq!(complete["computed"]["missing"], json!([]));

        // Owner links survive relinking; rejections are remembered.
        db.write(relink_all).await.unwrap();
        assert_eq!(
            nutrition(&db, "garlic-rice").await["perServing"]["kcal"],
            248.0
        );
        let Json(rejected) = reject(State(db.clone()), Path(("onion".into(), 170_000)))
            .await
            .unwrap();
        assert!(rejected.ingredient.link.is_none());
        assert_eq!(rejected.rejected[0].fdc_id, 170_000);
        assert!(rejected.candidates.iter().all(|c| c.fdc_id != 170_000));
        db.write(relink_all).await.unwrap();
        assert_eq!(detail(&db, "onion").await["link"], Value::Null);
        assert_eq!(
            reasons(&nutrition(&db, "garlic-rice").await),
            [("1 large onion, diced".to_owned(), "noFdcFood".to_owned())]
        );
        assert_eq!(
            unreject(State(db.clone()), Path(("onion".into(), 170_000)))
                .await
                .unwrap(),
            StatusCode::NO_CONTENT
        );
        assert_eq!(detail(&db, "onion").await["link"]["food"]["fdcId"], 170_000);
        assert_eq!(detail(&db, "onion").await["link"]["origin"], "auto");

        // Forgetting the owner's choice returns to the rule (no food answers "white rice").
        assert_eq!(
            unlink(State(db.clone()), Path("white-rice".into()))
                .await
                .unwrap(),
            StatusCode::NO_CONTENT
        );
        assert_eq!(detail(&db, "white-rice").await["link"], Value::Null);

        // Search and errors.
        let Json(found) = search_foods(
            State(db.clone()),
            Query(FoodQuery {
                q: Some("garlic".into()),
                limit: None,
            }),
        )
        .await
        .unwrap();
        assert_eq!(
            found.iter().map(|f| f.fdc_id).collect::<Vec<_>>(),
            [1_104_647, 169_230],
            "Foundation first"
        );
        assert_eq!(
            one(State(db.clone()), Path("nope".into()))
                .await
                .err()
                .unwrap()
                .0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            link(
                State(db.clone()),
                Path("salt".into()),
                Json(LinkBody { fdc_id: 1 })
            )
            .await
            .err()
            .unwrap()
            .0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            reject(State(db.clone()), Path(("nope".into(), 170_000)))
                .await
                .err()
                .unwrap()
                .0,
            StatusCode::NOT_FOUND
        );
        drop(db);
        let _ = std::fs::remove_file(path);
    }
}
