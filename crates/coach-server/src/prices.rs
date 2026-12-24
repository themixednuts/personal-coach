//! Prices the owner actually paid (`/v1/prices`). They are recorded with a pantry add
//! (`POST /v1/pantry` with `price`), afterwards for an item (`POST /v1/pantry/{id}/price`),
//! or from a budget grocery outflow the owner itemises in "Log grocery prices"
//! (`money::groceries`, `origin = groceryTransaction`, package sizes entered by the owner;
//! nothing is guessed).
//! Nothing here estimates a price. Suggest costs use the latest price within 180 days
//! (`coach_core::pricing`).

use std::collections::HashMap;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use coach_core::{
    pricing::{self, MAX_AGE_DAYS, Observation},
    suggest::PackagePrice,
    units::{Quantity, canonical_unit},
};
use drizzle::core::{
    desc,
    expr::{and, eq, gte, in_array, is_not_null, is_null},
};
use jiff::{ToSpan, civil::Date};
use serde::{Deserialize, Serialize};

use crate::{
    ingredients::IN_CHUNK,
    storage::{
        CoachDb, DbResult, InsertPriceObservation, Schema, SelectCanonicalIngredient,
        SelectPantryItem, SelectPriceObservation, StorageError, Tx, UpdatePriceObservation, now,
        nullable, set_nullable,
    },
};

type Reply = (StatusCode, String);

const DEFAULT_LIMIT: usize = 50;
const MAX_LIMIT: usize = 200;
const MAX_CENTS: u64 = 10_000_000;

/// What was paid and how much it bought. `amount` and `unit` default to what is being added.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PriceInput {
    pub cents: u64,
    #[serde(default)]
    pub amount: Option<Quantity>,
    #[serde(default)]
    pub unit: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CleanPrice {
    pub cents: u64,
    pub amount: Quantity,
    pub unit: String,
}

/// Validates a price against the amount being added (used when the price leaves it out).
pub fn clean(
    input: &PriceInput,
    default_amount: Quantity,
    default_unit: &str,
) -> Result<CleanPrice, &'static str> {
    if !(1..=MAX_CENTS).contains(&input.cents) {
        return Err("Enter what you paid, from $0.01 to $100,000.");
    }
    let amount = input.amount.unwrap_or(default_amount);
    if amount.is_zero() {
        return Err("Enter how much that price bought.");
    }
    let unit = match input.unit.as_deref() {
        Some(unit) => canonical_unit(unit).ok_or("Enter the price's unit, up to 24 characters.")?,
        None => default_unit.to_owned(),
    };
    Ok(CleanPrice {
        cents: input.cents,
        amount,
        unit,
    })
}

pub enum Origin<'a> {
    PantryAdd {
        item_id: &'a str,
    },
    PantryItem {
        item_id: &'a str,
    },
    /// Itemised from a budget grocery outflow ("Log grocery prices").
    GroceryTransaction {
        transaction_id: &'a str,
    },
}

impl Origin<'_> {
    pub const GROCERY: &'static str = "groceryTransaction";
}

/// One observation to write.
pub struct NewPrice<'a> {
    pub request_id: &'a str,
    pub request_body: &'a str,
    pub origin: Origin<'a>,
    pub ingredient_id: &'a str,
    pub price: &'a CleanPrice,
    /// The server's local day.
    pub observed_on: Date,
}

pub fn record(tx: &Tx<'_>, s: Schema, new: NewPrice<'_>) -> DbResult<String> {
    let id = uuid::Uuid::new_v4().to_string();
    let (origin, item_id, transaction_id) = match new.origin {
        Origin::PantryAdd { item_id } => ("pantryAdd", Some(item_id), None),
        Origin::PantryItem { item_id } => ("pantryItem", Some(item_id), None),
        Origin::GroceryTransaction { transaction_id } => {
            (Origin::GROCERY, None, Some(transaction_id))
        }
    };
    tx.insert(s.price_observation)
        .values([InsertPriceObservation::new(
            &id,
            new.request_id,
            new.request_body,
            new.ingredient_id,
            new.observed_on.to_string(),
            i64::try_from(new.price.cents).unwrap_or(i64::MAX),
            new.price.amount.milli(),
            &new.price.unit,
            origin,
        )
        .with_pantry_item_id(nullable(item_id))
        .with_source_transaction_id(nullable(transaction_id))])
        .execute()?;
    Ok(id)
}

/// Moves a pantry item's price to the item's new ingredient (after a rename).
pub fn follow_item(tx: &Tx<'_>, s: Schema, item_id: &str, ingredient_id: &str) -> DbResult<()> {
    tx.update(s.price_observation)
        .set(UpdatePriceObservation::default().with_canonical_ingredient_id(ingredient_id))
        .r#where(eq(s.price_observation.pantry_item_id, item_id))
        .execute()?;
    Ok(())
}

/// The item's price, or the one deleted last when it has none.
pub fn for_item(tx: &Tx<'_>, s: Schema, item_id: &str) -> DbResult<Option<SelectPriceObservation>> {
    let rows: Vec<SelectPriceObservation> = tx
        .select(())
        .from(s.price_observation)
        .r#where(eq(s.price_observation.pantry_item_id, item_id))
        .all()?;
    Ok(rows.into_iter().reduce(shown))
}

/// Which of an item's prices to show: at most one isn't deleted.
fn shown(a: SelectPriceObservation, b: SelectPriceObservation) -> SelectPriceObservation {
    match (&a.deleted_at, &b.deleted_at) {
        (None, _) => a,
        (Some(first), Some(second)) if first >= second => a,
        _ => b,
    }
}

/// Every pantry item's price as `for_item` gives it, by item id.
pub fn by_item(tx: &Tx<'_>, s: Schema) -> DbResult<HashMap<String, SelectPriceObservation>> {
    let rows: Vec<SelectPriceObservation> = tx
        .select(())
        .from(s.price_observation)
        .r#where(is_not_null(s.price_observation.pantry_item_id))
        .all()?;
    let mut prices = HashMap::new();
    for row in rows {
        let Some(item_id) = row.pantry_item_id.clone() else {
            continue;
        };
        let price = match prices.remove(&item_id) {
            Some(other) => shown(other, row),
            None => row,
        };
        prices.insert(item_id, price);
    }
    Ok(prices)
}

fn oldest(today: Date) -> Option<Date> {
    today.checked_sub(MAX_AGE_DAYS.days()).ok()
}

fn ingredient_names(tx: &Tx<'_>, s: Schema, ids: &[String]) -> DbResult<HashMap<String, String>> {
    let mut out = HashMap::new();
    for chunk in ids.chunks(IN_CHUNK) {
        let rows: Vec<SelectCanonicalIngredient> = tx
            .select(())
            .from(s.canonical_ingredient)
            .r#where(in_array(
                s.canonical_ingredient.id,
                chunk.iter().map(String::as_str),
            ))
            .all()?;
        out.extend(rows.into_iter().map(|row| (row.id, row.name_key)));
    }
    Ok(out)
}

/// The prices that may cost a recipe on `today`, latest first.
pub fn usable(tx: &Tx<'_>, s: Schema, today: Date) -> DbResult<Vec<PackagePrice>> {
    let Some(oldest) = oldest(today) else {
        return Ok(Vec::new());
    };
    let rows: Vec<SelectPriceObservation> = tx
        .select(())
        .from(s.price_observation)
        .r#where(and(
            is_null(s.price_observation.deleted_at),
            gte(s.price_observation.observed_on, oldest.to_string()),
        ))
        .all()?;
    let mut ids: Vec<String> = rows
        .iter()
        .map(|r| r.canonical_ingredient_id.clone())
        .collect();
    ids.sort();
    ids.dedup();
    let names = ingredient_names(tx, s, &ids)?;
    let observations = rows
        .into_iter()
        .filter_map(|row| {
            Some(Observation {
                ingredient_key: names.get(&row.canonical_ingredient_id)?.clone(),
                observed_on: row.observed_on.parse().ok()?,
                created_at: row.created_at,
                cents: u64::try_from(row.price_cents).ok()?,
                amount: Quantity::from_milli(row.package_milli)?,
                unit: row.package_unit,
            })
        })
        .collect();
    Ok(pricing::usable(observations, today))
}

// ---- Views ----

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceView {
    pub id: String,
    pub ingredient_id: String,
    pub ingredient_name: String,
    pub pantry_item_id: Option<String>,
    pub pantry_item_name: Option<String>,
    pub source_transaction_id: Option<String>,
    pub origin: String,
    pub observed_on: String,
    pub cents: i64,
    pub amount: Quantity,
    pub unit: String,
    /// Not deleted and observed within the last 180 days, so it may price recipes.
    pub current: bool,
    pub created_at: String,
    pub deleted_at: Option<String>,
}

fn views(
    tx: &Tx<'_>,
    s: Schema,
    rows: Vec<SelectPriceObservation>,
    today: Date,
) -> DbResult<Vec<PriceView>> {
    let mut ids: Vec<String> = rows
        .iter()
        .map(|r| r.canonical_ingredient_id.clone())
        .collect();
    ids.sort();
    ids.dedup();
    let names = ingredient_names(tx, s, &ids)?;
    let mut item_ids: Vec<String> = rows
        .iter()
        .filter_map(|r| r.pantry_item_id.clone())
        .collect();
    item_ids.sort();
    item_ids.dedup();
    let mut items: HashMap<String, String> = HashMap::new();
    for chunk in item_ids.chunks(IN_CHUNK) {
        let rows: Vec<SelectPantryItem> = tx
            .select(())
            .from(s.pantry_item)
            .r#where(in_array(s.pantry_item.id, chunk.iter().map(String::as_str)))
            .all()?;
        items.extend(rows.into_iter().map(|row| (row.id, row.name)));
    }
    let oldest = oldest(today).map(|d| d.to_string()).unwrap_or_default();
    Ok(rows
        .into_iter()
        .map(|row| PriceView {
            ingredient_name: names
                .get(&row.canonical_ingredient_id)
                .cloned()
                .unwrap_or_default(),
            pantry_item_name: row
                .pantry_item_id
                .as_ref()
                .and_then(|id| items.get(id).cloned()),
            current: row.deleted_at.is_none()
                && row.observed_on >= oldest
                && row.observed_on <= today.to_string(),
            amount: Quantity::from_milli(row.package_milli).unwrap_or_default(),
            id: row.id,
            ingredient_id: row.canonical_ingredient_id,
            pantry_item_id: row.pantry_item_id,
            source_transaction_id: row.source_transaction_id,
            origin: row.origin,
            observed_on: row.observed_on,
            cents: row.price_cents,
            unit: row.package_unit,
            created_at: row.created_at,
            deleted_at: row.deleted_at,
        })
        .collect())
}

pub fn view(tx: &Tx<'_>, s: Schema, row: SelectPriceObservation) -> DbResult<PriceView> {
    views(tx, s, vec![row], crate::foods::today())?
        .pop()
        .ok_or_else(|| crate::storage::vanished("the price"))
}

// ---- Routes ----

pub fn routes(db: CoachDb) -> Router {
    Router::new()
        .route("/", get(list))
        .route("/{id}", get(one).delete(remove))
        .route("/{id}/restore", post(restore))
        .with_state(db)
}

fn unavailable(error: StorageError) -> Reply {
    eprintln!("Price storage unavailable: {error}");
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "Couldn't reach your prices. Try again.".into(),
    )
}

fn invalid(message: impl Into<String>) -> Reply {
    (StatusCode::UNPROCESSABLE_ENTITY, message.into())
}

fn not_found() -> Reply {
    (StatusCode::NOT_FOUND, "Unknown price.".into())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ListQuery {
    pub(crate) ingredient_id: Option<String>,
    #[serde(default)]
    pub(crate) include_deleted: Option<String>,
    pub(crate) limit: Option<String>,
    pub(crate) offset: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PricePage {
    pub(crate) total: usize,
    pub(crate) limit: usize,
    pub(crate) offset: usize,
    pub(crate) next_offset: Option<usize>,
    pub(crate) items: Vec<PriceView>,
}

/// Newest first (observed day, then record time). Old prices stay listed as history.
pub(crate) async fn list(
    State(db): State<CoachDb>,
    Query(query): Query<ListQuery>,
) -> Result<Json<PricePage>, Reply> {
    let limit = match query
        .limit
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        None => DEFAULT_LIMIT,
        Some(raw) => raw
            .parse::<usize>()
            .ok()
            .filter(|v| (1..=MAX_LIMIT).contains(v))
            .ok_or_else(|| invalid("Ask for 1 to 200 prices."))?,
    };
    let offset = match query
        .offset
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        None => 0,
        Some(raw) => raw
            .parse::<usize>()
            .map_err(|_| invalid("Enter an offset of 0 or more."))?,
    };
    let include_deleted = match query.include_deleted.as_deref().map(str::trim) {
        None | Some("" | "false" | "0") => false,
        Some("true" | "1") => true,
        Some(_) => return Err(invalid("includeDeleted is true or false.")),
    };
    let ingredient = query
        .ingredient_id
        .map(|id| id.trim().to_owned())
        .filter(|id| !id.is_empty());
    let today = crate::foods::today();
    db.read(move |tx, s| {
        let p = s.price_observation;
        let rows: Vec<SelectPriceObservation> = tx
            .select(())
            .from(p)
            .r#where((
                ingredient
                    .as_deref()
                    .map(|id| eq(p.canonical_ingredient_id, id)),
                (!include_deleted).then(|| is_null(p.deleted_at)),
            ))
            .order_by((desc(p.observed_on), desc(p.created_at)))
            .all()?;
        let total = rows.len();
        let page: Vec<SelectPriceObservation> = rows.into_iter().skip(offset).take(limit).collect();
        let items = views(tx, s, page, today)?;
        let next_offset = (offset + items.len() < total).then(|| offset + items.len());
        Ok(PricePage {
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

async fn one(State(db): State<CoachDb>, Path(id): Path<String>) -> Result<Json<PriceView>, Reply> {
    db.read(move |tx, s| {
        let row: Option<SelectPriceObservation> = tx
            .select(())
            .from(s.price_observation)
            .r#where(eq(s.price_observation.id, &id))
            .get()?;
        row.map(|row| view(tx, s, row)).transpose()
    })
    .await
    .map_err(unavailable)?
    .map(Json)
    .ok_or_else(not_found)
}

enum Marked {
    Done,
    Missing,
    /// The item has got another price since this one was deleted.
    Replaced,
}

async fn set_deleted(db: CoachDb, id: String, deleted: bool) -> Result<StatusCode, Reply> {
    let marked = db
        .write(move |tx, s| {
            let p = s.price_observation;
            let row: Option<SelectPriceObservation> =
                tx.select(()).from(p).r#where(eq(p.id, &id)).get()?;
            let Some(row) = row else {
                return Ok(Marked::Missing);
            };
            if row.deleted_at.is_some() != deleted {
                if let Some(item_id) = row.pantry_item_id.as_deref().filter(|_| !deleted)
                    && for_item(tx, s, item_id)?.is_some_and(|price| price.deleted_at.is_none())
                {
                    return Ok(Marked::Replaced);
                }
                let stamp = deleted.then(now);
                tx.update(p)
                    .set(
                        UpdatePriceObservation::default()
                            .with_deleted_at(set_nullable(stamp.as_deref())),
                    )
                    .r#where(eq(p.id, &id))
                    .execute()?;
                // A pantry item's record holds its price.
                if let Some(item_id) = &row.pantry_item_id {
                    crate::sync::touch(tx, s, coach_core::sync::EntityType::PantryItem, item_id)?;
                }
            }
            Ok(Marked::Done)
        })
        .await
        .map_err(unavailable)?;
    match marked {
        Marked::Done => Ok(StatusCode::NO_CONTENT),
        Marked::Missing => Err(not_found()),
        Marked::Replaced => Err((
            StatusCode::CONFLICT,
            "This item has a newer price. Delete that one to bring this one back.".into(),
        )),
    }
}

/// A price entered by mistake. Soft delete; restore undoes it, unless the item has another price
/// by then.
pub(crate) async fn remove(
    State(db): State<CoachDb>,
    Path(id): Path<String>,
) -> Result<StatusCode, Reply> {
    set_deleted(db, id, true).await
}

pub(crate) async fn restore(
    State(db): State<CoachDb>,
    Path(id): Path<String>,
) -> Result<StatusCode, Reply> {
    set_deleted(db, id, false).await
}
