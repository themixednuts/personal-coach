//! Cooks: each time a recipe is made, from starting it to what it did.
//!
//! - `POST /recipes/{id}/start {requestId}` → the cook under way, or a new one. A recipe has at
//!   most one, so every tab is in the same one.
//! - `PATCH /cooks/{id} {version, step?, timers?, scale?}` → where it is, and how much of the
//!   recipe is made. 409 with the cook as it now is when `version` is stale.
//! - `POST /cooks/{id}/abandon` → stops one that wasn't finished. Nothing was taken yet.
//! - `POST /recipes/{id}/complete {requestId, servingsEaten?, deductPantry?, day?, scale?,
//!   again?}` → logs the meal when its nutrition is known and takes its ingredients out of the
//!   kitchen, as many as `scale` makes; without one, the cook under way's.
//!   `requestId` is the cook's id when it was started. Sending it again gives the same receipt.
//!   Without a `day` it is today's, and a resend after midnight still the day it was saved for.
//!   409 `cookedAlready` when the recipe was just cooked: `again: true` records a second one.
//!   `feeds`: how many portions the owner says it made. A recipe that doesn't say keeps it.
//!   `share`: how much of all of it they ate, 0.5 for half, where nobody says how many it feeds.
//!   Without either the meal is in the diary with its numbers unknown.
//! - `POST /cooks/{id}/ate {servingsEaten?, feeds?, share?}` → how much of it was eaten, or how
//!   many it fed, said later or corrected: the meal in the diary follows, and so does what a portion
//!   of the leftovers is.
//! - `GET /cooks/{id}` → what it took, and what of that can go back.
//! - `POST /cooks/{id}/undo` → takes the meal out of the diary and puts back exactly what it
//!   took. A batch the owner has counted, changed or removed since is left alone and named.
//!   409 once leftovers were eaten or thrown out: then it really was cooked.
//! - `POST /cooks/{id}/leftovers {requestId, servings, location}` → servings to keep.

use std::collections::HashMap;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use coach_core::{
    cooking::{
        CookCompleteReceipt, CookTimer, PantryBatch, PantryDeduction, PantryShort, PantrySkip,
        PantrySkipReason, Scale, dish_serving, exact, in_portions, servings_of, with_share,
    },
    ingredient_line::IngredientUsage,
    kitchen::{self, COUNT_UNIT, EventKind, Snapshot, Stock},
    nutrition::FoodEntry,
    suggest::{Line as RecipeLine, NotCountedReason, Staples},
    sync::EntityType,
    units::Quantity,
};
use drizzle::core::{
    asc, desc,
    expr::{and, eq, gte, is_not_null, is_null, or},
};
use jiff::SignedDuration;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{Meal, Reply, invalid, no_store, not_found, unavailable};
use crate::clock;
use crate::foods::{today, valid_request_id};
use crate::pantry::{
    self, Location,
    ledger::{self, Line, Undone},
    leftovers::SERVING,
    stock,
};
use crate::preferences::current_pantry_staples;
use crate::recipes::nutrition;
use crate::storage::{
    CoachDb, DbResult, InsertCook, InsertFoodLog, Schema, SelectCook, SelectPantryEvent,
    SelectPantryItem, SelectRecipe, SelectRecipeIngredient, Tx, UpdateCook, UpdateFoodLog,
    UpdateRecipe, now, set_nullable, time_text, vanished,
};
use crate::sync::touch;

/// Two tabs finishing one cook around midnight choose different days. This far apart it is
/// still taken for the same cook, until the owner says it isn't.
const SAME_COOK: SignedDuration = SignedDuration::from_hours(3);

const MAX_TIMERS: usize = 20;
const MAX_STEP: u32 = 500;
/// A tenth of the recipe to twenty of it.
const SCALES: std::ops::RangeInclusive<f64> = 0.1..=20.0;

pub fn meal_id(cook_id: &str) -> String {
    format!("cook:{cook_id}")
}

fn unknown_cook() -> Reply {
    (StatusCode::NOT_FOUND, "Unknown cook.".into())
}

fn conflict(message: &str) -> Reply {
    (StatusCode::CONFLICT, message.into())
}

fn find(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<SelectCook>> {
    tx.select(()).from(s.cook).r#where(eq(s.cook.id, id)).get()
}

fn find_recipe(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<SelectRecipe>> {
    tx.select(())
        .from(s.recipe)
        .r#where(and(eq(s.recipe.id, id), is_null(s.recipe.deleted_at)))
        .get()
}

// ---- Views ----

/// A cook under way.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenCook {
    id: String,
    step: u32,
    timers: Vec<CookTimer>,
    /// How much of the recipe is made.
    scale: Quantity,
    started_at: String,
    version: u32,
}

impl From<SelectCook> for OpenCook {
    fn from(row: SelectCook) -> Self {
        Self {
            id: row.id,
            step: row.step,
            timers: row.timers,
            scale: Quantity::from_milli(row.scale_milli.into()).unwrap_or(Quantity::ONE),
            started_at: clock::placed(&row.started_at, row.zone.as_deref()),
            version: row.version,
        }
    }
}

/// How much of the recipe the cook under way makes; without one, what the recipe says.
pub fn scale(cook: Option<&OpenCook>, recipe: &SelectRecipe) -> Scale {
    let milli = cook.map_or(1000, |cook| cook.scale.milli() as u32);
    Scale::new(milli, nutrition::servings(recipe))
}

pub fn scale_milli(scale: f64) -> Result<u32, Reply> {
    if scale.is_finite() && SCALES.contains(&scale) {
        Ok((scale * 1000.0).round() as u32)
    } else {
        Err(invalid(
            "Make between a tenth of the recipe and 20 times it.",
        ))
    }
}

/// The recipe's cook under way.
pub fn open(tx: &Tx<'_>, s: Schema, recipe_id: &str) -> DbResult<Option<OpenCook>> {
    Ok(open_row(tx, s, recipe_id)?.map(OpenCook::from))
}

fn open_row(tx: &Tx<'_>, s: Schema, recipe_id: &str) -> DbResult<Option<SelectCook>> {
    tx.select(())
        .from(s.cook)
        .r#where((
            eq(s.cook.recipe_id, recipe_id),
            is_null(s.cook.finished_at),
            is_null(s.cook.abandoned_at),
        ))
        .get()
}

/// Something a cook took from one batch.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct TakenFrom {
    item_id: String,
    name: String,
    amount: Quantity,
    unit: String,
    approximate: bool,
    basis: Option<String>,
    /// It was put back.
    returned: bool,
    /// Why it can't be put back. Null when it can, or was.
    kept: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct CookView {
    id: String,
    recipe_id: String,
    recipe_name: String,
    started_at: String,
    finished_at: Option<String>,
    abandoned_at: Option<String>,
    undone_at: Option<String>,
    receipt: Option<CookCompleteReceipt>,
    taken: Vec<TakenFrom>,
    /// Its meal is in the diary.
    in_diary: bool,
    /// Leftovers of it that were eaten or thrown out, so it can't be undone.
    leftovers_used: bool,
}

/// What a cook took, in the order it took it.
fn taken_lines(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Vec<SelectPantryEvent>> {
    tx.select(())
        .from(s.pantry_event)
        .r#where(and(
            eq(s.pantry_event.cook_id, id),
            eq(s.pantry_event.kind, EventKind::Cooked.as_str()),
        ))
        .order_by(asc(s.pantry_event.seq))
        .all()
}

/// The batches of its leftovers that are still in the kitchen.
fn leftovers(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Vec<SelectPantryItem>> {
    tx.select(())
        .from(s.pantry_item)
        .r#where(eq(s.pantry_item.cook_id, id))
        .all()
}

fn leftovers_used(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<bool> {
    for item in leftovers(tx, s, id)? {
        if ledger::taken_from(tx, s, &item.id)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn view(tx: &Tx<'_>, s: Schema, row: SelectCook) -> DbResult<CookView> {
    let recipe: Option<SelectRecipe> = tx
        .select(())
        .from(s.recipe)
        .r#where(eq(s.recipe.id, &row.recipe_id))
        .get()?;
    let mut taken = Vec::new();
    for line in taken_lines(tx, s, &row.id)? {
        let state = ledger::state(tx, s, &line)?;
        // Lines from before the ledger kept the change have what was taken as the amount.
        let milli = line
            .change_milli
            .map(|change| -change)
            .or(line.amount_milli);
        taken.push(TakenFrom {
            item_id: line.item_id,
            name: state.name,
            amount: milli.and_then(Quantity::from_milli).unwrap_or_default(),
            unit: line.unit,
            approximate: line.approximate,
            basis: line.basis,
            returned: state.undone,
            kept: state.kept,
        });
    }
    let meal: Option<crate::storage::SelectFoodLog> = tx
        .select(())
        .from(s.food_log)
        .r#where(eq(s.food_log.request_id, meal_id(&row.id)))
        .get()?;
    let placed = |at: &str| clock::placed(at, row.zone.as_deref());
    Ok(CookView {
        started_at: placed(&row.started_at),
        finished_at: row.finished_at.as_deref().map(placed),
        leftovers_used: leftovers_used(tx, s, &row.id)?,
        in_diary: meal.is_some(),
        taken,
        receipt: receipt(&row),
        recipe_name: recipe.map_or_else(String::new, |recipe| recipe.name),
        recipe_id: row.recipe_id,
        abandoned_at: row.abandoned_at,
        undone_at: row.undone_at,
        id: row.id,
    })
}

fn receipt(row: &SelectCook) -> Option<CookCompleteReceipt> {
    row.response.clone().map(|receipt| CookCompleteReceipt {
        id: row.id.clone(),
        ..receipt
    })
}

pub async fn one(State(db): State<CoachDb>, Path(id): Path<String>) -> Result<Response, Reply> {
    let found = db
        .read(move |tx, s| find(tx, s, &id)?.map(|row| view(tx, s, row)).transpose())
        .await
        .map_err(unavailable)?;
    let cook = found.ok_or_else(unknown_cook)?;
    Ok((no_store(), Json(cook)).into_response())
}

// ---- Under way ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Start {
    request_id: String,
}

pub async fn start(
    State(db): State<CoachDb>,
    Path(recipe_id): Path<String>,
    Json(input): Json<Start>,
) -> Result<Response, Reply> {
    if !valid_request_id(&input.request_id) {
        return Err(invalid("Reload and try again."));
    }
    let cook = db
        .write(move |tx, s| {
            if find_recipe(tx, s, &recipe_id)?.is_none() {
                return Ok(Err(not_found()));
            }
            if let Some(open) = open(tx, s, &recipe_id)? {
                return Ok(Ok(open));
            }
            // A resent start whose cook has ended since.
            if find(tx, s, &input.request_id)?.is_some() {
                return Ok(Err(conflict("That cook has ended. Reload to start again.")));
            }
            let at = now();
            // As much as was planned and shopped for.
            let scale = crate::dinners::scale_of(tx, s, &recipe_id)?;
            tx.insert(s.cook)
                .values([InsertCook::new(&input.request_id, &recipe_id, Vec::new())
                    .with_scale_milli(scale)
                    .with_started_at(&at)
                    .with_updated_at(&at)
                    .with_zone(clock::zone_name())])
                .execute()?;
            let open = open(tx, s, &recipe_id)?.ok_or_else(|| vanished("the new cook"))?;
            Ok(Ok(open))
        })
        .await
        .map_err(unavailable)??;
    Ok((no_store(), Json(cook)).into_response())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Progress {
    version: u32,
    #[serde(default)]
    step: Option<u32>,
    #[serde(default)]
    timers: Option<Vec<CookTimer>>,
    #[serde(default)]
    scale: Option<f64>,
}

pub async fn progress(
    State(db): State<CoachDb>,
    Path(id): Path<String>,
    Json(input): Json<Progress>,
) -> Result<Response, Reply> {
    if input
        .step
        .is_some_and(|step| !(1..=MAX_STEP).contains(&step))
    {
        return Err(invalid("Choose one of the recipe's steps."));
    }
    if input
        .timers
        .as_ref()
        .is_some_and(|timers| timers.len() > MAX_TIMERS)
    {
        return Err(invalid("Stop a timer before starting another."));
    }
    let scale = input.scale.map(scale_milli).transpose()?;
    let (status, cook) = db
        .write(move |tx, s| {
            let Some(row) = find(tx, s, &id)? else {
                return Ok(Err(unknown_cook()));
            };
            if row.finished_at.is_some() || row.abandoned_at.is_some() {
                return Ok(Err(conflict("This cook has ended.")));
            }
            let step = input.step.unwrap_or(row.step);
            let timers = input.timers.unwrap_or_else(|| row.timers.clone());
            let scale = scale.unwrap_or(row.scale_milli);
            if (step, &timers, scale) == (row.step, &row.timers, row.scale_milli) {
                return Ok(Ok((StatusCode::OK, OpenCook::from(row))));
            }
            if row.version != input.version {
                return Ok(Ok((StatusCode::CONFLICT, OpenCook::from(row))));
            }
            tx.update(s.cook)
                .set(
                    UpdateCook::default()
                        .with_step(step)
                        .with_timers(timers)
                        .with_scale_milli(scale)
                        .with_version(row.version + 1)
                        .with_updated_at(now()),
                )
                .r#where(eq(s.cook.id, &id))
                .execute()?;
            let row = find(tx, s, &id)?.ok_or_else(|| vanished("the cook"))?;
            Ok(Ok((StatusCode::OK, OpenCook::from(row))))
        })
        .await
        .map_err(unavailable)??;
    Ok((status, no_store(), Json(cook)).into_response())
}

pub async fn abandon(
    State(db): State<CoachDb>,
    Path(id): Path<String>,
) -> Result<StatusCode, Reply> {
    db.write(move |tx, s| {
        let Some(row) = find(tx, s, &id)? else {
            return Ok(Err(unknown_cook()));
        };
        if row.finished_at.is_some() {
            return Ok(Err(conflict(
                "You already recorded cooking this. Undo that instead.",
            )));
        }
        if row.abandoned_at.is_none() {
            end_open(tx, s, &row.recipe_id)?;
        }
        Ok(Ok(StatusCode::NO_CONTENT))
    })
    .await
    .map_err(unavailable)?
}

/// Stops the recipe's cook under way, if there is one.
fn end_open(tx: &Tx<'_>, s: Schema, recipe_id: &str) -> DbResult<()> {
    if let Some(open) = open_row(tx, s, recipe_id)? {
        let at = now();
        tx.update(s.cook)
            .set(
                UpdateCook::default()
                    .with_abandoned_at(&at)
                    .with_updated_at(&at)
                    .with_version(open.version + 1),
            )
            .r#where(eq(s.cook.id, &open.id))
            .execute()?;
    }
    Ok(())
}

// ---- Finishing ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Complete {
    request_id: String,
    #[serde(default)]
    servings_eaten: Option<f64>,
    #[serde(default)]
    deduct_pantry: Option<bool>,
    #[serde(default)]
    day: Option<String>,
    /// How much of the recipe was made, when the sender knows.
    #[serde(default)]
    scale: Option<f64>,
    /// How many portions it made, when the owner says so.
    #[serde(default)]
    feeds: Option<f64>,
    /// How much of all of it they ate.
    #[serde(default)]
    share: Option<f64>,
    /// The owner knows it was just cooked, and cooked it again.
    #[serde(default)]
    again: bool,
}

/// What a retry must match.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CompleteRequest {
    recipe_id: String,
    servings_eaten_hundredths: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    share: Option<Quantity>,
    deduct_pantry: bool,
    day: String,
    /// Left out for the recipe as written.
    #[serde(skip_serializing_if = "Option::is_none")]
    scale_milli: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    feeds: Option<f64>,
}

/// Portions, in hundredths of one.
fn portions(amount: f64, message: &str) -> Result<f64, Reply> {
    if !amount.is_finite() || !(0.01..=100.0).contains(&amount) {
        return Err(invalid(message));
    }
    Ok((amount * 100.0).round() / 100.0)
}

/// How much was eaten: servings, of how many when the owner says so, or a share of all of it.
#[derive(Clone, Copy, Debug)]
struct Said {
    servings: Option<f64>,
    feeds: Option<f64>,
    share: Option<Quantity>,
}

impl Said {
    fn read(servings: Option<f64>, feeds: Option<f64>, share: Option<f64>) -> Result<Self, Reply> {
        let share = match share {
            Some(share) if share > 0.0 && share <= 1.0 => Quantity::from_f64(share)
                .filter(|share| !share.is_zero() && servings.is_none())
                .map(Some)
                .ok_or(()),
            Some(_) => Err(()),
            None => Ok(None),
        }
        .map_err(|()| invalid("Say how much of it you ate, up to all of it."))?;
        let (servings, feeds) = eaten_of(servings, feeds)?;
        Ok(Self {
            servings,
            feeds,
            share,
        })
    }

    /// In servings, of a cook that made so many. `None` when a share of it can't be told.
    fn servings_of(self, made: Option<f64>) -> Option<f64> {
        match self.share {
            Some(share) => Some((exact(share) * made? * 100.0).round().max(1.0) / 100.0),
            None => Some(self.servings.unwrap_or(1.0)),
        }
    }
}

fn eaten_of(
    servings: Option<f64>,
    feeds: Option<f64>,
) -> Result<(Option<f64>, Option<f64>), Reply> {
    let eaten = servings
        .map(|servings| portions(servings, "Enter servings eaten between 0.01 and 100."))
        .transpose()?;
    let feeds = feeds
        .map(|feeds| portions(feeds, "Enter how many it feeds, up to 100."))
        .transpose()?;
    if feeds.is_some_and(|feeds| eaten.unwrap_or(1.0) > feeds) {
        return Err(invalid("You can't have eaten more servings than it made."));
    }
    Ok((eaten, feeds))
}

/// Keeps how many a recipe feeds, when it doesn't say itself and the owner did. What a scaled cook
/// fed may be no whole number of the recipe's servings: then only that cook has it.
fn keep_feeds(
    tx: &Tx<'_>,
    s: Schema,
    recipe: SelectRecipe,
    feeds: f64,
    scale: Scale,
) -> DbResult<SelectRecipe> {
    let as_written = feeds / scale.factor();
    let whole = as_written.round();
    if recipe.servings.is_some()
        || !(1.0..=1000.0).contains(&whole)
        || (as_written - whole).abs() > 0.02
        || recipe.servings_owner == Some(whole as u32)
    {
        return Ok(recipe);
    }
    tx.update(s.recipe)
        .set(
            UpdateRecipe::default()
                .with_servings_owner(whole as u32)
                .with_version(recipe.version + 1)
                .with_updated_at(now()),
        )
        .r#where(eq(s.recipe.id, &recipe.id))
        .execute()?;
    touch(tx, s, EntityType::Recipe, &recipe.id)?;
    find_recipe(tx, s, &recipe.id)?.ok_or_else(|| vanished("the cook's recipe"))
}

enum Completed {
    Created(Box<CookCompleteReceipt>),
    Existing(Box<CookCompleteReceipt>),
    Conflict,
    /// Nobody can tell how many servings a share of it is.
    ShareUnknown,
    /// Another tab, or the owner earlier today, already recorded it.
    Already {
        id: String,
        finished_at: String,
        day: String,
    },
    Missing,
}

pub async fn complete(
    State(db): State<CoachDb>,
    Path(id): Path<String>,
    Json(input): Json<Complete>,
) -> Result<Response, Reply> {
    if !valid_request_id(&input.request_id) {
        return Err(invalid("Reload and try again."));
    }
    let said = Said::read(input.servings_eaten, input.feeds, input.share)?;
    let feeds = said.feeds;
    let servings_eaten_hundredths = (said.servings.unwrap_or(1.0) * 100.0).round() as u32;
    let deduct_pantry = input.deduct_pantry.unwrap_or(true);
    let day = match input.day.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(raw) if raw.len() == 10 && raw.parse::<jiff::civil::Date>().is_ok() => {
            Some(raw.to_owned())
        }
        Some(_) => return Err(invalid("Choose a valid diary day (YYYY-MM-DD).")),
    };
    let asked_scale = input.scale.map(scale_milli).transpose()?;
    let (cook_id, again) = (input.request_id, input.again);

    let outcome = db
        .write(move |tx, s| {
            let started = find(tx, s, &cook_id)?;
            let day = day
                .or_else(|| started.as_ref().and_then(|row| row.day.clone()))
                .unwrap_or_else(|| today().to_string());
            let scale_milli = match (asked_scale, &started) {
                (Some(scale), _) => scale,
                (None, Some(row)) => row.scale_milli,
                (None, None) => open_row(tx, s, &id)?.map_or(1000, |row| row.scale_milli),
            };
            let request_body = serde_json::to_string(&CompleteRequest {
                recipe_id: id.clone(),
                servings_eaten_hundredths,
                share: said.share,
                deduct_pantry,
                day: day.clone(),
                scale_milli: (scale_milli != 1000).then_some(scale_milli),
                feeds,
            })?;
            if let Some(row) = &started
                && let Some(receipt) = receipt(row)
            {
                return Ok(if row.request_body.as_deref() == Some(&request_body) {
                    Completed::Existing(Box::new(receipt))
                } else {
                    Completed::Conflict
                });
            }
            let Some(recipe) = find_recipe(tx, s, &id)? else {
                return Ok(Completed::Missing);
            };
            if started
                .as_ref()
                .is_some_and(|row| row.recipe_id != recipe.id)
            {
                return Ok(Completed::Conflict);
            }
            if !again && let Some(last) = just_cooked(tx, s, &recipe.id, &day)? {
                return Ok(Completed::Already {
                    finished_at: last
                        .finished_at
                        .map_or_else(String::new, |at| clock::placed(&at, last.zone.as_deref())),
                    day: last.day.unwrap_or_default(),
                    id: last.id,
                });
            }
            // Another tab's cook of it under way is this one.
            end_open(tx, s, &recipe.id)?;
            if started.is_none() {
                let at = now();
                tx.insert(s.cook)
                    .values([InsertCook::new(&cook_id, &recipe.id, Vec::new())
                        .with_started_at(&at)
                        .with_updated_at(&at)
                        .with_abandoned_at(&at)
                        .with_zone(clock::zone_name())])
                    .execute()?;
            }

            let as_made =
                |recipe: &SelectRecipe| Scale::new(scale_milli, nutrition::servings(recipe));
            let recipe = match feeds {
                Some(feeds) => {
                    let scale = as_made(&recipe);
                    keep_feeds(tx, s, recipe, feeds, scale)?
                }
                None => recipe,
            };
            let scale = as_made(&recipe);
            let meal = match meal_of(tx, s, &recipe, scale)? {
                Ok(Meal::Dish(dish)) => Ok(Finished::dish(dish, said)),
                Ok(Meal::Servings(one)) => {
                    let one = match feeds {
                        Some(feeds) => one.feeding(feeds),
                        None => one,
                    };
                    let Some(eaten) = said.servings_of(one.made) else {
                        return Ok(Completed::ShareUnknown);
                    };
                    Ok(Finished {
                        entry: one.entry(eaten),
                        serving: one.entry(1.0),
                        eaten: Some(eaten),
                        made: one.made,
                    })
                }
                Err(reason) => Err(reason),
            };
            let (meal, food_skipped_reason) = match meal {
                Ok(meal) => (meal, None),
                Err(reason) => {
                    let made = feeds.or(scale.made());
                    let unknown = Finished {
                        entry: None,
                        serving: None,
                        eaten: said.servings_of(made),
                        made,
                    };
                    (unknown, Some(reason))
                }
            };
            let food_log_entry = meal.entry;
            if let Some(entry) = &food_log_entry {
                log_meal(tx, s, &cook_id, &day, entry)?;
            }
            let mut receipt = CookCompleteReceipt {
                id: cook_id.clone(),
                recipe_id: recipe.id.clone(),
                recipe_name: recipe.name.clone(),
                day: day.clone(),
                servings_eaten: meal.eaten,
                scale: scale.factor(),
                servings_made: meal.made,
                food_logged: food_log_entry.is_some(),
                food_log_entry,
                food_skipped_reason,
                deduct_pantry,
                pantry_deducted: Vec::new(),
                pantry_short: Vec::new(),
                pantry_skipped: Vec::new(),
            };
            if deduct_pantry {
                take_ingredients(tx, s, &recipe.id, scale, &mut receipt)?;
            }

            let at = now();
            let mut done = UpdateCook::default()
                .with_abandoned_at(set_nullable(None::<&str>))
                .with_finished_at(&at)
                .with_updated_at(&at)
                .with_version(started.map_or(1, |row| row.version + 1))
                .with_scale_milli(scale_milli)
                .with_day(&day)
                .with_request_body(&request_body)
                .with_response(receipt.clone());
            if let Some(serving) = meal.serving {
                done = done.with_serving(serving);
            }
            tx.update(s.cook)
                .set(done)
                .r#where(eq(s.cook.id, &cook_id))
                .execute()?;
            Ok(Completed::Created(Box::new(receipt)))
        })
        .await
        .map_err(unavailable)?;

    Ok(match outcome {
        Completed::Created(receipt) => {
            (StatusCode::CREATED, no_store(), Json(receipt)).into_response()
        }
        Completed::Existing(receipt) => (StatusCode::OK, no_store(), Json(receipt)).into_response(),
        Completed::Conflict => {
            conflict("This cook was already recorded with different details. Reload and try again.")
                .into_response()
        }
        Completed::Already {
            id,
            finished_at,
            day,
        } => (
            StatusCode::CONFLICT,
            no_store(),
            Json(json!({
                "code": "cookedAlready",
                "message": "You already recorded cooking this.",
                "cookId": id,
                "finishedAt": finished_at,
                "day": day,
            })),
        )
            .into_response(),
        Completed::ShareUnknown => share_unknown().into_response(),
        Completed::Missing => not_found().into_response(),
    })
}

fn share_unknown() -> Reply {
    invalid("Enter how many servings you ate: nobody says how many it makes.")
}

/// What is kept of a finished cook's meal.
struct Finished {
    /// As eaten.
    entry: Option<FoodEntry>,
    /// One serving, or all of the dish while nobody says how many it feeds.
    serving: Option<FoodEntry>,
    eaten: Option<f64>,
    made: Option<f64>,
}

impl Finished {
    /// Of a dish nobody said the servings of until now.
    fn dish(dish: FoodEntry, said: Said) -> Self {
        let served = said
            .feeds
            .and_then(|feeds| Some((feeds, dish_serving(&dish, feeds)?)));
        match served {
            Some((feeds, one)) => {
                let eaten = said.servings_of(Some(feeds));
                Self {
                    entry: eaten.map(|eaten| servings_of(&one, eaten)),
                    serving: Some(one),
                    eaten,
                    made: Some(feeds),
                }
            }
            None => Self {
                entry: Some(with_share(&dish, said.share)),
                serving: Some(with_share(&dish, None)),
                eaten: None,
                made: None,
            },
        }
    }
}

fn meal_of(
    tx: &Tx<'_>,
    s: Schema,
    recipe: &SelectRecipe,
    scale: Scale,
) -> DbResult<Result<Meal, String>> {
    let (computed, _) = nutrition::for_recipe(tx, s, recipe)?;
    let estimate = nutrition::estimate(tx, s, recipe)?;
    let usual = usual(tx, s, &recipe.id)?;
    Ok(Meal::of(recipe, &computed, estimate, usual, scale))
}

// ---- The share they usually eat ----

/// The share of a dish the owner said twice in a row, by the recipe, and how much of the recipe was
/// made. Read from its cooks, so undoing or correcting one changes it.
fn usual_of(tx: &Tx<'_>, s: Schema, recipe_id: Option<&str>) -> DbResult<HashMap<String, Usual>> {
    let cooks: Vec<SelectCook> = tx
        .select(())
        .from(s.cook)
        .r#where((
            is_not_null(s.cook.finished_at),
            is_null(s.cook.undone_at),
            recipe_id.map(|id| eq(s.cook.recipe_id, id)),
        ))
        .order_by(desc(s.cook.finished_at))
        .all()?;
    let mut said: HashMap<String, Vec<Usual>> = HashMap::new();
    for cook in cooks {
        let entry = cook.response.and_then(|receipt| receipt.food_log_entry);
        let share = entry.and_then(|entry| entry.of_dish?.share);
        if let Some(share) = share {
            said.entry(cook.recipe_id).or_default().push(Usual {
                share,
                scale_milli: cook.scale_milli,
            });
        }
    }
    Ok(said
        .into_iter()
        .filter_map(|(recipe, said)| match said[..] {
            [last, before, ..] if last.share == before.share => Some((recipe, last)),
            _ => None,
        })
        .collect())
}

#[derive(Clone, Copy)]
struct Usual {
    share: Quantity,
    scale_milli: u32,
}

pub fn usual(tx: &Tx<'_>, s: Schema, recipe_id: &str) -> DbResult<Option<Quantity>> {
    let usual = usual_of(tx, s, Some(recipe_id))?;
    Ok(usual.get(recipe_id).map(|usual| usual.share))
}

/// How much of the recipe as it is written the owner usually eats, by the recipe.
pub(crate) fn usual_shares(tx: &Tx<'_>, s: Schema) -> DbResult<HashMap<String, f64>> {
    let part = |usual: Usual| exact(usual.share) * f64::from(usual.scale_milli) / 1000.0;
    Ok((usual_of(tx, s, None)?.into_iter())
        .map(|(recipe, usual)| (recipe, part(usual)))
        .collect())
}

fn log_meal(tx: &Tx<'_>, s: Schema, cook_id: &str, day: &str, entry: &FoodEntry) -> DbResult<()> {
    let meal = meal_id(cook_id);
    tx.insert(s.food_log)
        .values([InsertFoodLog::new(&meal, day, entry.clone())
            .with_logged_at(now())
            .with_zone(clock::zone_name())])
        .execute()?;
    touch(tx, s, EntityType::FoodLog, &meal)
}

// ---- How much of it was eaten, corrected ----

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Ate {
    #[serde(default)]
    pub servings_eaten: Option<f64>,
    #[serde(default)]
    pub feeds: Option<f64>,
    #[serde(default)]
    pub share: Option<f64>,
}

pub async fn ate(
    State(db): State<CoachDb>,
    Path(id): Path<String>,
    Json(input): Json<Ate>,
) -> Result<Response, Reply> {
    let cook = db
        .write(move |tx, s| {
            if let Err(refused) = correct(tx, s, &id, &input)? {
                return Ok(Err(refused));
            }
            let row = find(tx, s, &id)?.ok_or_else(|| vanished("the cook"))?;
            Ok(Ok(view(tx, s, row)?))
        })
        .await
        .map_err(unavailable)??;
    Ok((no_store(), Json(cook)).into_response())
}

pub(crate) fn correct(
    tx: &Tx<'_>,
    s: Schema,
    id: &str,
    input: &Ate,
) -> DbResult<Result<(), Reply>> {
    let said = match Said::read(input.servings_eaten, input.feeds, input.share) {
        Ok(said) if said.servings.or(said.feeds).is_some() || said.share.is_some() => said,
        Ok(_) => return Ok(Err(invalid("Say how much of it you ate."))),
        Err(refused) => return Ok(Err(refused)),
    };
    let Some(row) = find(tx, s, id)? else {
        return Ok(Err(unknown_cook()));
    };
    let Some(before) = receipt(&row).filter(|_| row.undone_at.is_none()) else {
        return Ok(Err(conflict("Only a finished cook has a meal to correct.")));
    };
    if let Some(feeds) = said.feeds
        && before.servings_made != Some(feeds)
        && let Some(recipe) = find_recipe(tx, s, &row.recipe_id)?
    {
        let scale = Scale::new(row.scale_milli, nutrition::servings(&recipe));
        keep_feeds(tx, s, recipe, feeds, scale)?;
    }
    // What was cooked stays what it was that day, whatever the recipe says since.
    let made = said.feeds.or(before.servings_made);
    let meal = match row.serving.clone() {
        Some(dish) if dish.of_dish.is_some() => {
            if said.share.is_none() && said.feeds.is_none() {
                return Ok(Err(invalid(
                    "Say how much of all of it you ate, or how many it fed.",
                )));
            }
            Finished::dish(dish, said)
        }
        one => {
            let Some(eaten) = said.servings_of(made) else {
                return Ok(Err(share_unknown()));
            };
            let one = match (one, before.servings_made, said.feeds) {
                (Some(one), Some(made), Some(feeds)) if made != feeds => {
                    Some(in_portions(&one, made, feeds))
                }
                (one, ..) => one,
            };
            Finished {
                entry: one.as_ref().map(|one| servings_of(one, eaten)),
                serving: one,
                eaten: Some(eaten),
                made,
            }
        }
    };
    let receipt = CookCompleteReceipt {
        servings_eaten: meal.eaten,
        servings_made: meal.made,
        food_log_entry: meal.entry,
        ..before.clone()
    };
    if receipt == before {
        return Ok(Ok(()));
    }
    // An entry the owner took out of the diary stays out.
    if let Some(entry) = &receipt.food_log_entry {
        let diary = meal_id(id);
        let changed = tx
            .update(s.food_log)
            .set(UpdateFoodLog::default().with_payload(entry.clone()))
            .r#where(eq(s.food_log.request_id, &diary))
            .execute()?;
        if changed > 0 {
            touch(tx, s, EntityType::FoodLog, &diary)?;
        }
    }
    let mut change = UpdateCook::default()
        .with_response(receipt)
        .with_version(row.version + 1)
        .with_updated_at(now());
    if let Some(serving) = meal.serving {
        change = change.with_serving(serving);
    }
    tx.update(s.cook)
        .set(change)
        .r#where(eq(s.cook.id, id))
        .execute()?;
    Ok(Ok(()))
}

/// A cook of this recipe that this one is most likely the same as.
fn just_cooked(tx: &Tx<'_>, s: Schema, recipe_id: &str, day: &str) -> DbResult<Option<SelectCook>> {
    let since = time_text(clock::now() - SAME_COOK);
    let cook = s.cook;
    tx.select(())
        .from(cook)
        .r#where((
            eq(cook.recipe_id, recipe_id),
            is_not_null(cook.finished_at),
            is_null(cook.undone_at),
            or(eq(cook.day, day), gte(cook.finished_at, since)),
        ))
        .order_by(desc(cook.finished_at))
        .limit(1)
        .get()
}

fn batch(stock: &Stock) -> PantryBatch {
    PantryBatch {
        id: stock.id.clone(),
        name: stock.name.clone(),
        unit: stock.unit.clone(),
    }
}

/// Takes the recipe's ingredients out of the kitchen and says what it did in the receipt.
fn take_ingredients(
    tx: &Tx<'_>,
    s: Schema,
    recipe_id: &str,
    scale: Scale,
    receipt: &mut CookCompleteReceipt,
) -> DbResult<()> {
    let ingredients: Vec<SelectRecipeIngredient> = tx
        .select(())
        .from(s.recipe_ingredient)
        .r#where(eq(s.recipe_ingredient.recipe_id, recipe_id))
        .order_by(asc(s.recipe_ingredient.position))
        .all()?;
    let staples = Staples::new(&current_pantry_staples(tx, s)?);
    let pantry = stock::pantry(tx, s)?;
    let mut shelf = pantry.open();
    for row in ingredients {
        let usage = IngredientUsage::parse(&row.usage).unwrap_or(IngredientUsage::Needed);
        let quantity = row.quantity_milli.and_then(Quantity::from_milli);
        let needed = quantity.map(|quantity| {
            let max = row.quantity_max_milli.and_then(Quantity::from_milli);
            scale.measure(quantity, max, row.unit.as_deref())
        });
        let line = RecipeLine::read(
            row.position,
            row.line,
            row.item,
            quantity.map(|quantity| scale.of(quantity)),
            row.unit,
            usage,
        );
        let mut skip = |reason, batches| {
            receipt.pantry_skipped.push(PantrySkip {
                position: line.position,
                line: line.line.clone(),
                item: line.item.clone(),
                needed: needed.clone(),
                reason,
                batches,
            });
        };
        let key = line.key();
        let reason = match staples.not_counted(&line, key.as_deref()) {
            Some(NotCountedReason::Optional) => Some(PantrySkipReason::Optional),
            Some(NotCountedReason::Garnish) => Some(PantrySkipReason::Garnish),
            Some(NotCountedReason::Staple) => Some(PantrySkipReason::Staple),
            Some(NotCountedReason::ToTaste) => Some(PantrySkipReason::ToTaste),
            None if key.is_none() => Some(PantrySkipReason::NoMatchKey),
            None if line.quantity.is_none_or(Quantity::is_zero) => {
                Some(PantrySkipReason::NoQuantity)
            }
            None => None,
        };
        let (Some(key), Some(need), None) = (key, line.quantity, reason) else {
            skip(reason.unwrap_or(PantrySkipReason::NoMatchKey), Vec::new());
            continue;
        };
        let unit = line.unit.as_deref().unwrap_or(COUNT_UNIT);
        let batches = shelf.batches(&key);
        let taken = kitchen::take(need, unit, &line.line, batches);
        if let Some(short) = taken.short {
            for (reason, which) in [
                (PantrySkipReason::AmountUnknown, &taken.uncounted),
                (PantrySkipReason::UnitMismatch, &taken.other_unit),
            ] {
                if !which.is_empty() {
                    skip(
                        reason,
                        which.iter().map(|at| batch(&batches[*at])).collect(),
                    );
                }
            }
            if !taken.takes.is_empty() {
                receipt.pantry_short.push(PantryShort {
                    position: line.position,
                    line: line.line.clone(),
                    item: line.item.clone(),
                    needed: need,
                    short,
                    unit: unit.to_owned(),
                });
            } else if taken.uncounted.is_empty() && taken.other_unit.is_empty() {
                skip(PantrySkipReason::NotInPantry, Vec::new());
            }
        }
        for (nth, take) in taken.takes.into_iter().enumerate() {
            let stock = &batches[take.batch];
            let item = pantry::find_row(tx, s, &stock.id)?
                .ok_or_else(|| vanished("an ingredient's batch"))?;
            let next = Snapshot {
                quantity: Some(take.left),
                approximate: (item.approximate || take.approximate) && !take.left.is_zero(),
                ..ledger::snapshot(&item)
            };
            let request_id = format!("{}:{}:{nth}", meal_id(&receipt.id), line.position);
            let entry = Line {
                approximate: take.approximate,
                basis: take.basis.as_deref(),
                cook_id: Some(&receipt.id),
                ..Line::new(&request_id, EventKind::Cooked)
            };
            ledger::write(tx, s, &item, &next, &entry)?;
            receipt.pantry_deducted.push(PantryDeduction {
                position: line.position,
                line: line.line.clone(),
                item_id: item.id,
                item_name: item.name,
                deducted: take.taken,
                unit: item.unit,
                remaining: take.left,
                approximate: take.approximate,
                basis: take.basis,
                low_end: row.quantity_max_milli.is_some(),
            });
        }
    }
    Ok(())
}

// ---- Undo ----

/// Takes a cook back: its meal, the ingredients it took, and leftovers nobody has touched.
pub async fn undo(State(db): State<CoachDb>, Path(id): Path<String>) -> Result<Response, Reply> {
    let cook = db
        .write(move |tx, s| {
            let Some(row) = find(tx, s, &id)? else {
                return Ok(Err(unknown_cook()));
            };
            if row.finished_at.is_none() {
                return Ok(Err(conflict("This cook wasn't finished.")));
            }
            if row.undone_at.is_none() {
                if leftovers_used(tx, s, &id)? {
                    return Ok(Err(conflict(
                        "Some of its leftovers were eaten or thrown out. Undo that first.",
                    )));
                }
                for line in taken_lines(tx, s, &id)? {
                    // One that can't go back stays as it is, and the answer says why.
                    let (Undone::Done | Undone::Refused(_) | Undone::Missing) =
                        ledger::undo(tx, s, line.seq, &format!("undo:{}", line.seq))?;
                }
                for item in leftovers(tx, s, &id)? {
                    if item.deleted_at.is_none() {
                        let next = Snapshot {
                            removed: true,
                            ..ledger::snapshot(&item)
                        };
                        let request_id = format!("undo:{id}:{}", item.id);
                        let line = Line::new(&request_id, EventKind::Removed);
                        ledger::write(tx, s, &item, &next, &line)?;
                    }
                }
                let meal = meal_id(&id);
                let removed = tx
                    .delete(s.food_log)
                    .r#where(eq(s.food_log.request_id, &meal))
                    .execute()?;
                if removed > 0 {
                    touch(tx, s, EntityType::FoodLog, &meal)?;
                }
                let at = now();
                tx.update(s.cook)
                    .set(
                        UpdateCook::default()
                            .with_undone_at(&at)
                            .with_updated_at(&at)
                            .with_version(row.version + 1),
                    )
                    .r#where(eq(s.cook.id, &id))
                    .execute()?;
            }
            let row = find(tx, s, &id)?.ok_or_else(|| vanished("the cook"))?;
            Ok(Ok(view(tx, s, row)?))
        })
        .await
        .map_err(unavailable)??;
    Ok((no_store(), Json(cook)).into_response())
}

// ---- Leftovers ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Keep {
    request_id: String,
    servings: Quantity,
    location: Location,
}

pub async fn keep(
    State(db): State<CoachDb>,
    Path(id): Path<String>,
    Json(input): Json<Keep>,
) -> Result<Response, Reply> {
    if !valid_request_id(&input.request_id) {
        return Err(invalid("Reload and try again."));
    }
    if input.servings.is_zero() || input.servings.as_f64() > 100.0 {
        return Err(invalid("Enter how many servings are left, up to 100."));
    }
    let body = json!({
        "cookId": id,
        "servings": input.servings,
        "location": input.location,
    })
    .to_string();
    let (status, item) = db
        .write(move |tx, s| {
            let existing: Option<SelectPantryItem> = tx
                .select(())
                .from(s.pantry_item)
                .r#where(eq(s.pantry_item.request_id, &input.request_id))
                .get()?;
            if let Some(existing) = existing {
                return if existing.request_body == body {
                    let item = pantry::sync_record(tx, s, &existing.id)?;
                    Ok(Ok((StatusCode::OK, item)))
                } else {
                    Ok(Err(conflict(
                        "These leftovers were already saved with different details.",
                    )))
                };
            }
            let Some(row) = find(tx, s, &id)? else {
                return Ok(Err(unknown_cook()));
            };
            if row.finished_at.is_none() || row.undone_at.is_some() {
                return Ok(Err(conflict("Finish cooking before saving leftovers.")));
            }
            let recipe: Option<SelectRecipe> = tx
                .select(())
                .from(s.recipe)
                .r#where(eq(s.recipe.id, &row.recipe_id))
                .get()?;
            let recipe = recipe.ok_or_else(|| vanished("the cook's recipe"))?;
            let item = pantry::insert(
                tx,
                s,
                pantry::NewBatch {
                    request_id: &input.request_id,
                    request_body: &body,
                    product_id: None,
                    gtin: None,
                    cook_id: Some(&id),
                    batch: Snapshot {
                        name: recipe.name.chars().take(120).collect(),
                        quantity: Some(input.servings),
                        approximate: false,
                        unit: SERVING.to_owned(),
                        location: input.location.as_str().to_owned(),
                        expires_on: None,
                        opened_on: None,
                        each: None,
                        removed: false,
                    },
                },
            )?;
            Ok(Ok((
                StatusCode::CREATED,
                pantry::sync_record(tx, s, &item)?,
            )))
        })
        .await
        .map_err(unavailable)??;
    Ok((status, no_store(), Json(item)).into_response())
}
