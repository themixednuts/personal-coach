//! The shopping list (`/v1/shopping`): what recipes are missing, what ran out, and what the
//! owner typed. Nothing is added by itself.
//!
//! - `GET /` → open lines, oldest first, then lines ticked in the last `TICKED_HOURS`.
//! - `POST / {requestId, name, quantity?, unit?, reason}` → a line. What ran out isn't added
//!   again while a line for that food is open.
//!   An amount in what the owner typed is read: "2 cans black beans".
//! - `POST /recipes/{id}` → adds what the recipe is missing. Doing it twice adds nothing, and
//!   lines it added before follow what is missing now.
//! - `PATCH /{id} {version, name?, quantity?, unit?}` → 409 when `version` is stale.
//! - `POST /{id}/tick {location?}` → bought. With a `location` it also goes in the kitchen.
//! - `POST /{id}/untick` → not bought after all. What ticking put in the kitchen comes out
//!   again, unless some of it was used since.
//! - `DELETE /{id}`, `POST /{id}/restore`.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use coach_core::{
    ingredient_line::{self, Amount, IngredientUsage},
    kitchen::{COUNT_UNIT, EventKind, Snapshot},
    suggest::{Line as RecipeLine, LineState, Staples, compact_key, line_state, match_key},
    sync::EntityType,
    units::Quantity,
};
use drizzle::core::{
    asc,
    expr::{and, eq, gte, is_null, or},
};
use jiff::SignedDuration;
use serde::{Deserialize, Deserializer, Serialize};

use crate::clock;
use crate::foods::valid_request_id;
use crate::pantry::{self, Location, ledger, stock};
use crate::preferences::current_pantry_staples;
use crate::storage::{
    CoachDb, DbResult, InsertShoppingItem, Schema, SelectRecipe, SelectRecipeIngredient,
    SelectShoppingItem, StorageError, Tx, UpdateShoppingItem, now, nullable, set_nullable,
    time_text, vanished,
};
use crate::sync::touch;

type Reply = (StatusCode, String);

/// How long a ticked line stays in the list, to untick it.
const TICKED_HOURS: i64 = 24;

pub fn routes(db: CoachDb) -> Router {
    Router::new()
        .route("/", get(list).post(add))
        .route("/recipes/{id}", post(add_missing))
        .route("/{id}", patch(update).delete(remove))
        .route("/{id}/restore", post(restore))
        .route("/{id}/tick", post(tick))
        .route("/{id}/untick", post(untick))
        .with_state(db)
}

fn invalid(message: impl Into<String>) -> Reply {
    (StatusCode::UNPROCESSABLE_ENTITY, message.into())
}

fn unnamed() -> Reply {
    invalid("Enter what to buy.")
}

fn not_found() -> Reply {
    (
        StatusCode::NOT_FOUND,
        "That isn't on your shopping list.".into(),
    )
}

fn unavailable(error: StorageError) -> Reply {
    eprintln!("Shopping list unavailable: {error}");
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "Couldn't open your shopping list. Try again.".into(),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Reason {
    RanOut,
    Manual,
}

/// Lines a recipe is missing something for.
const RECIPE: &str = "recipe";

impl Reason {
    fn as_str(self) -> &'static str {
        match self {
            Self::RanOut => "ranOut",
            Self::Manual => "manual",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShoppingLine {
    id: String,
    name: String,
    /// Lines and pantry items for one food share this.
    food_key: String,
    /// Null when the line doesn't say how much.
    quantity: Option<Quantity>,
    unit: Option<String>,
    /// `recipe`, `ranOut` or `manual`.
    reason: String,
    recipe_id: Option<String>,
    created_at: String,
    ticked_at: Option<String>,
    /// The pantry item ticking it made.
    item_id: Option<String>,
    version: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    #[serde(flatten)]
    line: ShoppingLine,
    recipe_name: Option<String>,
}

impl From<SelectShoppingItem> for ShoppingLine {
    fn from(row: SelectShoppingItem) -> Self {
        Self {
            id: row.id,
            name: row.name,
            food_key: row.key,
            quantity: row.quantity_milli.and_then(Quantity::from_milli),
            unit: row.unit,
            reason: row.reason,
            recipe_id: row.recipe_id,
            created_at: row.created_at,
            ticked_at: row.ticked_at,
            item_id: row.item_id,
            version: row.version,
        }
    }
}

pub fn find_row(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<SelectShoppingItem>> {
    tx.select(())
        .from(s.shopping_item)
        .r#where(eq(s.shopping_item.id, id))
        .get()
}

/// A line as the change feed sends it. `None` when it was removed.
pub fn sync_record(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<serde_json::Value>> {
    find_row(tx, s, id)?
        .filter(|row| row.deleted_at.is_none())
        .map(|row| Ok(serde_json::to_value(ShoppingLine::from(row))?))
        .transpose()
}

fn line(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<ShoppingLine> {
    find_row(tx, s, id)?
        .map(ShoppingLine::from)
        .ok_or_else(|| vanished("the shopping line"))
}

fn food_key(name: &str) -> String {
    match_key(name, None).map_or_else(|| name.to_lowercase(), |key| compact_key(&key))
}

fn open_lines(tx: &Tx<'_>, s: Schema) -> DbResult<Vec<SelectShoppingItem>> {
    let items = s.shopping_item;
    tx.select(())
        .from(items)
        .r#where(and(is_null(items.ticked_at), is_null(items.deleted_at)))
        .order_by((asc(items.created_at), asc(items.id)))
        .all()
}

// ---- Reads ----

async fn list(State(db): State<CoachDb>) -> Result<Json<Vec<Listed>>, Reply> {
    let since = time_text(clock::now() - SignedDuration::from_hours(TICKED_HOURS));
    db.read(move |tx, s| {
        let items = s.shopping_item;
        let mut rows: Vec<(SelectShoppingItem, Option<SelectRecipe>)> = tx
            .select(())
            .from(items)
            .left_join((s.recipe, eq(s.recipe.id, items.recipe_id)))
            .r#where(and(
                is_null(items.deleted_at),
                or(is_null(items.ticked_at), gte(items.ticked_at, since)),
            ))
            .order_by((asc(items.created_at), asc(items.id)))
            .all()?;
        rows.sort_by_key(|(row, _)| row.ticked_at.is_some());
        Ok(rows
            .into_iter()
            .map(|(row, recipe)| Listed {
                line: row.into(),
                recipe_name: recipe.map(|recipe| recipe.name),
            })
            .collect())
    })
    .await
    .map(Json)
    .map_err(unavailable)
}

// ---- Adding ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NewLine {
    request_id: String,
    name: String,
    #[serde(default)]
    quantity: Option<Quantity>,
    #[serde(default)]
    unit: Option<String>,
    reason: Reason,
}

/// An amount and its unit, or neither. A number alone counts things.
fn clean_amount(
    quantity: Option<Quantity>,
    unit: Option<&str>,
) -> Result<Option<(Quantity, String)>, Reply> {
    let Some(quantity) = quantity.filter(|quantity| !quantity.is_zero()) else {
        return Ok(None);
    };
    let unit = match unit.map(str::trim).filter(|unit| !unit.is_empty()) {
        Some(unit) => pantry::clean_unit(unit)?,
        None => COUNT_UNIT.to_owned(),
    };
    pantry::check_amount(quantity, &unit)?;
    Ok(Some((quantity, unit)))
}

fn insert(
    tx: &Tx<'_>,
    s: Schema,
    request_id: &str,
    Wanted { name, key, amount }: Wanted,
    reason: &str,
    recipe_id: Option<&str>,
) -> DbResult<String> {
    let id = uuid::Uuid::new_v4().to_string();
    let (quantity, unit) = amount.unzip();
    let at = now();
    tx.insert(s.shopping_item)
        .values([
            InsertShoppingItem::new(&id, request_id, &name, &key, reason)
                .with_quantity_milli(nullable(quantity.map(Quantity::milli)))
                .with_unit(nullable(unit.as_deref()))
                .with_recipe_id(nullable(recipe_id))
                .with_created_at(&at)
                .with_updated_at(&at),
        ])
        .execute()?;
    touch(tx, s, EntityType::ShoppingItem, &id)?;
    Ok(id)
}

async fn add(State(db): State<CoachDb>, Json(input): Json<NewLine>) -> Result<Response, Reply> {
    if !valid_request_id(&input.request_id) {
        return Err(invalid("Reload and try again."));
    }
    let Amount {
        name,
        quantity,
        unit,
    } = match input.quantity {
        None => ingredient_line::stock(&input.name),
        quantity => Amount {
            name: input.name,
            quantity,
            unit: input.unit,
        },
    };
    let name = pantry::clean_name(&name)?.ok_or_else(unnamed)?;
    let amount = clean_amount(quantity, unit.as_deref())?;
    let (status, line) = db
        .write(move |tx, s| {
            let sent: Option<SelectShoppingItem> = tx
                .select(())
                .from(s.shopping_item)
                .r#where(eq(s.shopping_item.request_id, &input.request_id))
                .get()?;
            if let Some(sent) = sent {
                return Ok((StatusCode::OK, sent.into()));
            }
            let key = food_key(&name);
            if input.reason == Reason::RanOut
                && let Some(open) = open_lines(tx, s)?.into_iter().find(|row| row.key == key)
            {
                return Ok((StatusCode::OK, open.into()));
            }
            let id = insert(
                tx,
                s,
                &input.request_id,
                Wanted { name, key, amount },
                input.reason.as_str(),
                None,
            )?;
            Ok((StatusCode::CREATED, line(tx, s, &id)?))
        })
        .await
        .map_err(unavailable)?;
    Ok((status, Json(line)).into_response())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Missing {
    /// What is on the list for the recipe now.
    lines: Vec<ShoppingLine>,
    added: usize,
    /// Lines it added before that were already there.
    already: usize,
}

/// Something to buy.
struct Wanted {
    name: String,
    key: String,
    amount: Option<(Quantity, String)>,
}

/// What a recipe needs that isn't in the kitchen, one entry per food. Amounts of a food that is
/// asked for in units that don't meet leave the amount open.
fn lacking(tx: &Tx<'_>, s: Schema, recipe_id: &str) -> DbResult<Vec<Wanted>> {
    let rows: Vec<SelectRecipeIngredient> = tx
        .select(())
        .from(s.recipe_ingredient)
        .r#where(eq(s.recipe_ingredient.recipe_id, recipe_id))
        .order_by(asc(s.recipe_ingredient.position))
        .all()?;
    let staples = Staples::new(&current_pantry_staples(tx, s)?);
    let pantry = stock::pantry(tx, s)?;
    let mut shelf = pantry.open();
    let mut out: Vec<Wanted> = Vec::new();
    for row in rows {
        let line = RecipeLine {
            position: row.position,
            usage: IngredientUsage::parse(&row.usage).unwrap_or(IngredientUsage::Needed),
            line: row.line,
            item: row.item,
            quantity: row.quantity_milli.and_then(Quantity::from_milli),
            unit: row.unit,
        };
        let key = line.key();
        if staples.not_counted(&line, key.as_deref()).is_some() {
            continue;
        }
        let (state, short) = line_state(&line, key.as_deref(), &mut shelf);
        if !matches!(state, LineState::Short | LineState::None) {
            continue;
        }
        let name = line.item.as_deref().unwrap_or(&line.line);
        let name: String = name.chars().take(120).collect();
        let key = key.map_or_else(|| food_key(&name), |key| compact_key(&key));
        let unit = line.unit.as_deref().unwrap_or(COUNT_UNIT);
        let amount = short
            .filter(|short| !short.is_zero())
            .map(|short| (short, unit.to_owned()));
        match out.iter_mut().find(|other| other.key == key) {
            Some(other) => {
                other.amount = other.amount.take().zip(amount).and_then(|(a, b)| {
                    let more = b.0.convert(&b.1, &a.1)?;
                    Some((Quantity::from_milli(a.0.milli() + more.milli())?, a.1))
                });
            }
            None => out.push(Wanted { name, key, amount }),
        }
    }
    Ok(out)
}

async fn add_missing(
    State(db): State<CoachDb>,
    Path(recipe_id): Path<String>,
) -> Result<Json<Missing>, Reply> {
    db.write(move |tx, s| {
        let recipe: Option<SelectRecipe> = tx
            .select(())
            .from(s.recipe)
            .r#where(and(
                eq(s.recipe.id, &recipe_id),
                is_null(s.recipe.deleted_at),
            ))
            .get()?;
        if recipe.is_none() {
            return Ok(None);
        }
        let open: Vec<SelectShoppingItem> = open_lines(tx, s)?
            .into_iter()
            .filter(|row| row.recipe_id.as_ref() == Some(&recipe_id))
            .collect();
        let (mut lines, mut added, mut already) = (Vec::new(), 0, 0);
        for Wanted { name, key, amount } in lacking(tx, s, &recipe_id)? {
            let id = match open.iter().find(|row| row.key == key) {
                Some(row) => {
                    already += 1;
                    let (quantity, unit) = amount.unzip();
                    let quantity = quantity.map(Quantity::milli);
                    if (row.quantity_milli, row.unit.as_ref()) != (quantity, unit.as_ref()) {
                        change(
                            tx,
                            s,
                            row,
                            UpdateShoppingItem::default()
                                .with_quantity_milli(set_nullable(quantity))
                                .with_unit(set_nullable(unit.as_deref())),
                        )?;
                    }
                    row.id.clone()
                }
                None => {
                    added += 1;
                    let request_id = uuid::Uuid::new_v4().to_string();
                    insert(
                        tx,
                        s,
                        &request_id,
                        Wanted { name, key, amount },
                        RECIPE,
                        Some(&recipe_id),
                    )?
                }
            };
            lines.push(line(tx, s, &id)?);
        }
        Ok(Some(Missing {
            lines,
            added,
            already,
        }))
    })
    .await
    .map_err(unavailable)?
    .map(Json)
    .ok_or((StatusCode::NOT_FOUND, "Unknown recipe.".into()))
}

// ---- Changing ----

fn change<S>(
    tx: &Tx<'_>,
    s: Schema,
    row: &SelectShoppingItem,
    update: UpdateShoppingItem<'_, S>,
) -> DbResult<()> {
    tx.update(s.shopping_item)
        .set(update.with_version(row.version + 1).with_updated_at(now()))
        .r#where(eq(s.shopping_item.id, &row.id))
        .execute()?;
    touch(tx, s, EntityType::ShoppingItem, &row.id)
}

fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Changes {
    version: u32,
    #[serde(default)]
    name: Option<String>,
    /// Null when the line shouldn't say how much.
    #[serde(default, deserialize_with = "present")]
    quantity: Option<Option<Quantity>>,
    #[serde(default)]
    unit: Option<String>,
}

async fn update(
    State(db): State<CoachDb>,
    Path(id): Path<String>,
    Json(input): Json<Changes>,
) -> Result<Json<ShoppingLine>, Reply> {
    let name = match input.name.as_deref() {
        Some(name) => Some(pantry::clean_name(name)?.ok_or_else(unnamed)?),
        None => None,
    };
    db.write(move |tx, s| {
        let Some(row) = find_row(tx, s, &id)?.filter(|row| row.deleted_at.is_none()) else {
            return Ok(Err(not_found()));
        };
        let quantity = input
            .quantity
            .unwrap_or_else(|| row.quantity_milli.and_then(Quantity::from_milli));
        let unit = input.unit.as_deref().or(row.unit.as_deref());
        let amount = match clean_amount(quantity, unit) {
            Ok(amount) => amount,
            Err(reply) => return Ok(Err(reply)),
        };
        let (quantity, unit) = amount.unzip();
        let quantity = quantity.map(Quantity::milli);
        let name = name.unwrap_or_else(|| row.name.clone());
        if (&name, quantity, unit.as_ref()) == (&row.name, row.quantity_milli, row.unit.as_ref()) {
            return Ok(Ok(row.into()));
        }
        if row.version != input.version {
            return Ok(Err((
                StatusCode::CONFLICT,
                "That line changed somewhere else. Reload and try again.".into(),
            )));
        }
        // A recipe's line renamed is the owner's own: "buttermilk" for the recipe's milk.
        let key = if name == row.name {
            row.key.clone()
        } else {
            food_key(&name)
        };
        change(
            tx,
            s,
            &row,
            UpdateShoppingItem::default()
                .with_name(&name)
                .with_key(&key)
                .with_quantity_milli(set_nullable(quantity))
                .with_unit(set_nullable(unit.as_deref())),
        )?;
        Ok(Ok(line(tx, s, &id)?))
    })
    .await
    .map_err(unavailable)?
    .map(Json)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Tick {
    /// Where to put it in the kitchen. Left out, it is only ticked.
    #[serde(default)]
    location: Option<Location>,
}

async fn tick(
    State(db): State<CoachDb>,
    Path(id): Path<String>,
    Json(input): Json<Tick>,
) -> Result<Json<ShoppingLine>, Reply> {
    db.write(move |tx, s| {
        let Some(row) = find_row(tx, s, &id)?.filter(|row| row.deleted_at.is_none()) else {
            return Ok(None);
        };
        if row.ticked_at.is_none() {
            let item = match input.location {
                None => None,
                Some(location) => {
                    // Each time it is ticked is one purchase.
                    let request_id = format!("shopping:{id}:{}", row.version);
                    Some(pantry::insert(
                        tx,
                        s,
                        pantry::NewBatch {
                            request_id: &request_id,
                            request_body: "{}",
                            product_id: None,
                            gtin: None,
                            cook_id: None,
                            batch: Snapshot {
                                name: row.name.clone(),
                                quantity: row.quantity_milli.and_then(Quantity::from_milli),
                                approximate: false,
                                unit: row.unit.clone().unwrap_or_else(|| COUNT_UNIT.to_owned()),
                                location: location.as_str().to_owned(),
                                expires_on: None,
                                opened_on: None,
                                each: None,
                                removed: false,
                            },
                        },
                    )?)
                }
            };
            let at = now();
            change(
                tx,
                s,
                &row,
                UpdateShoppingItem::default()
                    .with_ticked_at(set_nullable(Some(at.as_str())))
                    .with_item_id(set_nullable(item.as_deref())),
            )?;
        }
        line(tx, s, &id).map(Some)
    })
    .await
    .map_err(unavailable)?
    .map(Json)
    .ok_or_else(not_found)
}

async fn untick(
    State(db): State<CoachDb>,
    Path(id): Path<String>,
) -> Result<Json<ShoppingLine>, Reply> {
    db.write(move |tx, s| {
        let Some(row) = find_row(tx, s, &id)?.filter(|row| row.deleted_at.is_none()) else {
            return Ok(Err(not_found()));
        };
        if row.ticked_at.is_some() {
            let twin = open_lines(tx, s)?.into_iter().any(|other| {
                other.recipe_id.is_some()
                    && other.recipe_id == row.recipe_id
                    && other.key == row.key
            });
            if twin {
                return Ok(Err((
                    StatusCode::CONFLICT,
                    format!("“{}” is already on the list again.", row.name),
                )));
            }
            if let Some(item) = &row.item_id
                && let Some(item) = pantry::find_row(tx, s, item)?
                && item.deleted_at.is_none()
                && !ledger::taken_from(tx, s, &item.id)?
            {
                let next = Snapshot {
                    removed: true,
                    ..ledger::snapshot(&item)
                };
                let request_id = format!("untick:{id}:{}", row.version);
                let removed = ledger::Line::new(&request_id, EventKind::Removed);
                ledger::write(tx, s, &item, &next, &removed)?;
            }
            change(
                tx,
                s,
                &row,
                UpdateShoppingItem::default()
                    .with_ticked_at(set_nullable(None::<&str>))
                    .with_item_id(set_nullable(None::<&str>)),
            )?;
        }
        Ok(Ok(line(tx, s, &id)?))
    })
    .await
    .map_err(unavailable)?
    .map(Json)
}

async fn set_deleted(db: CoachDb, id: String, deleted: bool) -> Result<StatusCode, Reply> {
    db.write(move |tx, s| {
        let Some(row) = find_row(tx, s, &id)? else {
            return Ok(Err(not_found()));
        };
        if row.deleted_at.is_some() != deleted {
            if !deleted && row.ticked_at.is_none() && row.recipe_id.is_some() {
                let twin = open_lines(tx, s)?
                    .into_iter()
                    .any(|other| other.recipe_id == row.recipe_id && other.key == row.key);
                // The recipe put it back on the list already.
                if twin {
                    return Ok(Ok(StatusCode::NO_CONTENT));
                }
            }
            let at = deleted.then(now);
            change(
                tx,
                s,
                &row,
                UpdateShoppingItem::default().with_deleted_at(set_nullable(at.as_deref())),
            )?;
        }
        Ok(Ok(StatusCode::NO_CONTENT))
    })
    .await
    .map_err(unavailable)?
}

async fn remove(State(db): State<CoachDb>, Path(id): Path<String>) -> Result<StatusCode, Reply> {
    set_deleted(db, id, true).await
}

async fn restore(State(db): State<CoachDb>, Path(id): Path<String>) -> Result<StatusCode, Reply> {
    set_deleted(db, id, false).await
}

#[cfg(test)]
mod tests;
