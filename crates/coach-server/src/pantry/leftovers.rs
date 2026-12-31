//! Cooked meals kept in the kitchen. A leftover is a batch of servings that names the cook it
//! came from (`POST /v1/cooking/cooks/{id}/leftovers`). Eating some takes them from the batch
//! and logs the cook's own nutrition for them, when it was known. Food that is eaten as it is, like
//! yogurt, is eaten the same way, by the usual serving (`coach_core::eat_now`).

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use coach_core::cooking::{servings_of, with_share};
use coach_core::kitchen::EventKind;
use coach_core::nutrition::FoodEntry;
use coach_core::sync::EntityType;
use coach_core::units::Quantity;
use drizzle::core::expr::eq;
use serde::{Deserialize, Serialize};

use super::ledger::{self, Line};
use super::stock::{PACKAGES, Products};
use super::{
    Item, Reply, Took, find, find_row, invalid, not_found, take_from, unavailable, valid_date,
};
use crate::clock;
use crate::eat_now::Serving;
use crate::foods::{Foods, today, valid_request_id};
use crate::recipes::nutrition;
use crate::storage::{
    DbResult, InsertFoodLog, Schema, SelectCook, SelectFoodLog, Tx, now, vanished,
};
use crate::sync::touch;

/// The unit leftovers are kept in.
pub const SERVING: &str = "serving";

fn meal_id(request_id: &str) -> String {
    format!("leftover:{request_id}")
}

/// Takes the meal a ledger line logged out of the diary, if it logged one.
pub fn remove_meal(tx: &Tx<'_>, s: Schema, request_id: &str) -> DbResult<()> {
    let id = meal_id(request_id);
    let removed = tx
        .delete(s.food_log)
        .r#where(eq(s.food_log.request_id, &id))
        .execute()?;
    if removed > 0 {
        touch(tx, s, EntityType::FoodLog, &id)?;
    }
    Ok(())
}

/// The leftovers a meal in the diary came from.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    /// The ledger line that took them, to undo it.
    seq: i64,
    item_id: String,
    name: String,
    /// Why they can't go back. Null when they can.
    kept: Option<String>,
}

/// `GET /meals/{requestId}`: `requestId` as `eat` was sent it.
pub async fn meal_source(
    State(foods): State<Foods>,
    Path(request_id): Path<String>,
) -> Result<Json<Source>, Reply> {
    foods
        .db()
        .read(move |tx, s| {
            let Some(line) = ledger::receipt(tx, s, &request_id)? else {
                return Ok(None);
            };
            let state = ledger::state(tx, s, &line)?;
            Ok((!state.undone).then_some(Source {
                seq: line.seq,
                item_id: line.item_id,
                name: state.name,
                kept: state.kept,
            }))
        })
        .await
        .map_err(unavailable)?
        .map(Json)
        .ok_or_else(not_found)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Meal {
    request_id: String,
    servings: Quantity,
    /// The diary day. Today when left out.
    #[serde(default)]
    day: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Eaten {
    item: Item,
    /// False when the recipe's nutrition wasn't known: the diary never gets a made-up meal.
    food_logged: bool,
}

enum Outcome {
    Saved(Box<Eaten>),
    Missing,
    NotReady,
    TooMany(Quantity),
    Conflict,
}

/// `POST /{id}/eat {requestId, servings, day?}`.
pub async fn eat(
    State(foods): State<Foods>,
    Path(id): Path<String>,
    Json(input): Json<Meal>,
) -> Result<Json<Eaten>, Reply> {
    if !valid_request_id(&input.request_id) {
        return Err(invalid("Reload and try again."));
    }
    if input.servings.is_zero() {
        return Err(invalid("Enter how many servings you ate."));
    }
    let day = match input.day.as_deref().map(str::trim) {
        None | Some("") => today().to_string(),
        Some(day) if valid_date(day) => day.to_owned(),
        Some(_) => return Err(invalid("Choose a valid diary day (YYYY-MM-DD).")),
    };
    let outcome = foods
        .db()
        .write(move |tx, s| {
            let meal = meal_id(&input.request_id);
            let saved = |tx: &Tx<'_>| -> DbResult<Outcome> {
                let logged: Option<SelectFoodLog> = tx
                    .select(())
                    .from(s.food_log)
                    .r#where(eq(s.food_log.request_id, &meal))
                    .get()?;
                Ok(Outcome::Saved(Box::new(Eaten {
                    item: find(tx, s, &id)?.ok_or_else(|| vanished("the leftovers"))?,
                    food_logged: logged.is_some(),
                })))
            };
            if let Some(receipt) = ledger::receipt(tx, s, &input.request_id)? {
                return if receipt.item_id == id
                    && receipt.amount_milli == Some(input.servings.milli())
                {
                    saved(tx)
                } else {
                    Ok(Outcome::Conflict)
                };
            }
            let Some(row) = find_row(tx, s, &id)?.filter(|row| row.deleted_at.is_none()) else {
                return Ok(Outcome::Missing);
            };
            let log = |tx: &Tx<'_>, entry: FoodEntry| -> DbResult<()> {
                tx.insert(s.food_log)
                    .values([InsertFoodLog::new(&meal, &day, entry)
                        .with_logged_at(now())
                        .with_zone(clock::zone_name())])
                    .execute()?;
                touch(tx, s, EntityType::FoodLog, &meal)
            };
            let mut next = ledger::snapshot(&row);
            let Some(cook_id) = row.cook_id.clone() else {
                let products = Products::load(tx, s)?;
                let product = products.of(&row).map(|product| &product.payload);
                let usda = nutrition::usda(tx, s)?;
                let Some(serving) = Serving::of(&row.name, product, &usda) else {
                    return Ok(Outcome::NotReady);
                };
                if next.quantity.is_some_and(Quantity::is_zero) {
                    return Ok(Outcome::TooMany(Quantity::ZERO));
                }
                let grams = f64::from(serving.ready.grams) * input.servings.as_f64();
                let grams = Quantity::from_f64(grams).unwrap_or_default();
                // Without a way to compare, there is less of it, and nobody knows how much.
                let took = take_from(tx, s, &row, &mut next, grams, "g")?.unwrap_or_else(|| {
                    next.approximate = true;
                    Took {
                        approximate: true,
                        basis: None,
                    }
                });
                if next.opened_on.is_none() && PACKAGES.contains(&row.unit.as_str()) {
                    next.opened_on = Some(today().to_string());
                }
                let line = Line {
                    asked: Some((input.servings, SERVING)),
                    approximate: took.approximate,
                    basis: took.basis.as_deref(),
                    ..Line::new(&input.request_id, EventKind::Used)
                };
                ledger::write(tx, s, &row, &next, &line)?;
                log(tx, serving.entry(&row.name, input.servings.as_f64()))?;
                return saved(tx);
            };
            if let Some(have) = next.quantity {
                if input.servings > have {
                    return Ok(Outcome::TooMany(have));
                }
                next.quantity = Some(have.saturating_sub(input.servings));
            }
            let line = Line {
                asked: Some((input.servings, SERVING)),
                ..Line::new(&input.request_id, EventKind::Used)
            };
            ledger::write(tx, s, &row, &next, &line)?;
            let cook: Option<SelectCook> = tx
                .select(())
                .from(s.cook)
                .r#where(eq(s.cook.id, &cook_id))
                .get()?;
            if let Some(cook) = cook
                && let Some(mut serving) = cook.serving
            {
                let entry = if let Some(dish) = &mut serving.of_dish {
                    // How much of the dish this is, only the owner knows. The share they had that
                    // evening is offered first.
                    let entry = cook.response.and_then(|receipt| receipt.food_log_entry);
                    let had = entry.and_then(|entry| entry.of_dish?.share);
                    dish.usual = had.or(dish.usual);
                    with_share(&serving, None)
                } else {
                    servings_of(&serving, input.servings.as_f64())
                };
                log(tx, entry)?;
            }
            saved(tx)
        })
        .await
        .map_err(unavailable)?;
    match outcome {
        Outcome::Saved(eaten) => Ok(Json(*eaten)),
        Outcome::Missing => Err(not_found()),
        Outcome::NotReady => Err(invalid(
            "Only leftovers and food that is ready to eat are eaten by the serving.",
        )),
        Outcome::TooMany(have) if have.is_zero() => Err(invalid("There are no servings left.")),
        Outcome::TooMany(have) => Err(invalid(format!("Only {have} left."))),
        Outcome::Conflict => Err((
            StatusCode::CONFLICT,
            "This was already recorded with a different amount. Reload to record another.".into(),
        )),
    }
}
