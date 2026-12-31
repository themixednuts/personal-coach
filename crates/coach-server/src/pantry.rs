//! The kitchen's inventory (`/v1/pantry`). Each item is one batch, with its own amount, dates
//! and place. It may point at a product (by GTIN or product id) or stand alone ("Garlic").
//!
//! - An amount may be unknown (`quantity: null`, "some flour"), which is never zero, or
//!   `approximate`. Units meet only by the rules in `coach_core::kitchen`.
//! - Every change is a line in the batch's ledger (`ledger`): `GET /{id}/history`, and
//!   `POST /events/{seq}/undo` takes one back.
//! - `POST /{id}/consume` takes some or, without an amount, all of it: `used` or `threwOut`.
//!   `POST /{id}/check` says it is still there as it was.
//! - `POST /lines` adds several at once, as typed: "2 cans black beans". An add without a
//!   `location` goes where that food was kept last.
//! - `GET /past` is what was added before, to add again; `GET /bought` is what Money's grocery
//!   purchases say was bought and hasn't been put away.
//! - Leftovers are batches of servings (`leftovers`): `POST /{id}/eat`. `GET /meals/{requestId}`
//!   finds the ones a meal in the diary came from.
//!
//! An add may carry the price paid (`price`), and an item added without one may get it later
//! (`POST /{id}/price`): one price per item, recorded as a `price_observation` for the item's
//! ingredient (`crate::prices`). Removing the item keeps its price: it was still paid.

use std::collections::{HashMap, HashSet};

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use coach_core::{
    barcode::{Scan, Symbology, parse_scan},
    ingredient_line::{self, Amount},
    kitchen::{self, COUNT_UNIT, EventKind, Snapshot},
    suggest::{compact_key, match_key},
    sync::EntityType,
    units::{Quantity, base_factor, canonical_unit},
};
use drizzle::core::{
    asc, desc,
    expr::{alias, eq, gte, in_array, is_not_null, is_null, max},
};
use serde::{Deserialize, Deserializer, Serialize};

use crate::clock;
use crate::foods::{Foods, Product, Resolved, clean_text, today, valid_request_id};
use crate::ingredients;
use crate::prices::{self, NewPrice, Origin, PriceInput};
use crate::storage::{
    DbResult, InsertPantryItem, Schema, SelectCanonicalIngredient, SelectFoodProduct,
    SelectPantryEvent, SelectPantryItem, SelectPriceObservation, StorageError, Tx, now, nullable,
    vanished,
};
use crate::sync::touch;

pub mod ledger;
pub mod leftovers;
pub mod stock;

use ledger::{Line, Undone};
use stock::Products;

type Reply = (StatusCode, String);

pub fn routes(foods: Foods) -> Router {
    Router::new()
        .route("/", get(list).post(add))
        .route("/lines", post(add_lines))
        .route("/past", get(past))
        .route("/bought", get(bought))
        .route("/events/{seq}/undo", post(undo))
        .route("/meals/{request_id}", get(leftovers::meal_source))
        .route("/{id}", patch(update).delete(remove))
        .route("/{id}/history", get(history))
        .route("/{id}/check", post(check))
        .route("/{id}/eat", post(leftovers::eat))
        .route("/{id}/consume", post(consume))
        .route("/{id}/price", post(add_price))
        .route("/{id}/restore", post(restore))
        .with_state(foods)
}

const UNKEYED_PRICE: &str =
    "Name the item with an ingredient (like \"Tomato paste\") so its price can be used.";

fn unavailable(error: StorageError) -> Reply {
    eprintln!("Pantry storage unavailable: {error}");
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "Couldn't reach your pantry. Try again.".into(),
    )
}

fn invalid(message: impl Into<String>) -> Reply {
    (StatusCode::UNPROCESSABLE_ENTITY, message.into())
}

fn not_found() -> Reply {
    (StatusCode::NOT_FOUND, "Unknown pantry item.".into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Location {
    Pantry,
    Fridge,
    Freezer,
}

impl Location {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pantry => "pantry",
            Self::Fridge => "fridge",
            Self::Freezer => "freezer",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        [Self::Pantry, Self::Fridge, Self::Freezer]
            .into_iter()
            .find(|location| location.as_str() == value)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    id: String,
    product_id: Option<String>,
    gtin: Option<String>,
    name: String,
    /// Batches of one food share this. Null when the name says no food.
    food_key: Option<String>,
    /// Null when there is some, but not how much. Zero means it ran out.
    quantity: Option<Quantity>,
    /// About right: a rough count, or worked out with an average weight.
    approximate: bool,
    unit: String,
    /// What one unit holds, as the owner entered it: 1 can is 400 g.
    each: Option<Each>,
    location: Location,
    /// What the owner entered or the barcode carried.
    expires_on: Option<String>,
    opened_on: Option<String>,
    /// Leftovers: the cook they came from.
    cook_id: Option<String>,
    added_at: String,
    /// When the owner last said how much there is, or that it is still there.
    seen_at: String,
    /// The newest line of its ledger: after a change, the one to undo.
    last_event: Option<i64>,
    updated_at: String,
    deleted_at: Option<String>,
    version: u32,
    /// What the owner paid for this item, when recorded.
    price: Option<ItemPrice>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Each {
    amount: Quantity,
    unit: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct ItemPrice {
    id: String,
    ingredient_id: String,
    cents: i64,
    amount: Quantity,
    unit: String,
    observed_on: String,
    deleted_at: Option<String>,
}

impl From<SelectPriceObservation> for ItemPrice {
    fn from(row: SelectPriceObservation) -> Self {
        Self {
            amount: Quantity::from_milli(row.package_milli).unwrap_or_default(),
            id: row.id,
            ingredient_id: row.canonical_ingredient_id,
            cents: row.price_cents,
            unit: row.package_unit,
            observed_on: row.observed_on,
            deleted_at: row.deleted_at,
        }
    }
}

/// An item scanned by barcode links to the product stored for that barcode, even when the
/// product was added later.
fn to_item(
    row: SelectPantryItem,
    product: Option<&SelectFoodProduct>,
    price: Option<SelectPriceObservation>,
    marks: Marks,
) -> Item {
    let brand = product.and_then(|product| product.payload.brand.as_deref());
    let zone = row.zone.as_deref();
    Item {
        added_at: clock::placed(&row.added_at, zone),
        price: price.map(ItemPrice::from),
        food_key: match_key(&row.name, brand).map(|key| compact_key(&key)),
        product_id: row.product_id.or(product.map(|product| product.id.clone())),
        quantity: row.quantity_milli.and_then(Quantity::from_milli),
        approximate: row.approximate,
        each: row
            .each_milli
            .and_then(Quantity::from_milli)
            .zip(row.each_unit)
            .map(|(amount, unit)| Each { amount, unit }),
        location: Location::parse(&row.location).unwrap_or(Location::Pantry),
        seen_at: (marks.seen_at).unwrap_or_else(|| clock::placed(&row.added_at, zone)),
        last_event: marks.last_event,
        id: row.id,
        gtin: row.gtin,
        name: row.name,
        unit: row.unit,
        expires_on: row.expires_on,
        opened_on: row.opened_on,
        cook_id: row.cook_id,
        updated_at: row.updated_at,
        deleted_at: row.deleted_at,
        version: row.version,
    }
}

/// What an item shows of its ledger.
#[derive(Default)]
struct Marks {
    /// When it was last looked at.
    seen_at: Option<String>,
    last_event: Option<i64>,
}

/// By item id: one item's, or every one's.
fn marks(tx: &Tx<'_>, s: Schema, id: Option<&str>) -> DbResult<HashMap<String, Marks>> {
    let events = s.pantry_event;
    let looked = [EventKind::Added, EventKind::Counted, EventKind::Checked].map(EventKind::as_str);
    let of = || id.map(|id| eq(events.item_id, id));
    let last: Vec<(String, Option<i64>)> = tx
        .select((events.item_id, alias(max(events.seq), "last")))
        .from(events)
        .r#where(of())
        .group_by(events.item_id)
        .all()?;
    let seen: Vec<(String, String, Option<String>)> = tx
        .select((events.item_id, events.created_at, events.zone))
        .from(events)
        .r#where((in_array(events.kind, looked), of()))
        .order_by(asc(events.created_at))
        .all()?;
    let mut marks: HashMap<String, Marks> = last
        .into_iter()
        .map(|(id, last_event)| {
            let seen_at = None;
            (
                id,
                Marks {
                    seen_at,
                    last_event,
                },
            )
        })
        .collect();
    for (id, at, zone) in seen {
        marks.entry(id).or_default().seen_at = Some(clock::placed(&at, zone.as_deref()));
    }
    Ok(marks)
}

pub fn find_row(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<SelectPantryItem>> {
    tx.select(())
        .from(s.pantry_item)
        .r#where(eq(s.pantry_item.id, id))
        .get()
}

fn find(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<Item>> {
    let Some(row) = find_row(tx, s, id)? else {
        return Ok(None);
    };
    let product = item_product(tx, s, &row)?;
    let price = prices::for_item(tx, s, id)?;
    let marks = marks(tx, s, Some(id))?.remove(id).unwrap_or_default();
    Ok(Some(to_item(row, product.as_ref(), price, marks)))
}

/// An item as the change feed sends it, with its price.
pub(crate) fn sync_record(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<serde_json::Value>> {
    find(tx, s, id)?
        .map(|item| Ok(serde_json::to_value(item)?))
        .transpose()
}

/// Records the items with this barcode as changed: they now link to its new product.
pub(crate) fn product_added(tx: &Tx<'_>, s: Schema, gtin: &str) -> DbResult<()> {
    let items: Vec<SelectPantryItem> = tx
        .select(())
        .from(s.pantry_item)
        .r#where(eq(s.pantry_item.gtin, gtin))
        .all()?;
    for item in items {
        touch(tx, s, EntityType::PantryItem, &item.id)?;
    }
    Ok(())
}

/// The item's product, by product id, else by barcode.
fn item_product(
    tx: &Tx<'_>,
    s: Schema,
    row: &SelectPantryItem,
) -> DbResult<Option<SelectFoodProduct>> {
    let products = s.food_product;
    match (&row.product_id, &row.gtin) {
        (Some(id), _) => tx
            .select(())
            .from(products)
            .r#where(eq(products.id, id))
            .get(),
        (None, Some(gtin)) => tx
            .select(())
            .from(products)
            .r#where(eq(products.gtin, gtin))
            .get(),
        (None, None) => Ok(None),
    }
}

/// The brand of the item's product, removed from its ingredient key ("Goya Black Beans" is
/// black beans).
fn item_brand(tx: &Tx<'_>, s: Schema, row: &SelectPantryItem) -> DbResult<Option<String>> {
    Ok(item_product(tx, s, row)?.and_then(|product| product.payload.brand))
}

fn valid_date(value: &str) -> bool {
    value.len() == 10 && value.parse::<jiff::civil::Date>().is_ok()
}

pub fn clean_name(value: &str) -> Result<Option<String>, Reply> {
    clean_text(value, 120).map_err(|()| invalid("Shorten the name to 120 characters."))
}

pub fn clean_unit(value: &str) -> Result<String, Reply> {
    canonical_unit(value).ok_or_else(|| invalid("Enter a unit, up to 24 characters."))
}

fn clean_date(value: &str) -> Result<Option<String>, Reply> {
    match value.trim() {
        "" => Ok(None),
        date if valid_date(date) => Ok(Some(date.to_owned())),
        _ => Err(invalid("Check the date.")),
    }
}

/// Refuses more than a kitchen holds: a slip of the keyboard, or the wrong unit.
pub fn check_amount(amount: Quantity, unit: &str) -> Result<(), Reply> {
    let most = match base_factor(unit) {
        // A tonne, or a thousand litres.
        Some((_, factor)) => 1_000_000.0 / factor,
        None => 10_000.0,
    };
    if amount.as_f64() > most {
        return Err(invalid(format!(
            "{amount} {unit} is more than a kitchen holds. Check the amount and the unit."
        )));
    }
    Ok(())
}

fn clean_each(each: &Each, unit: &str) -> Result<(Quantity, String), Reply> {
    let holds = clean_unit(&each.unit)?;
    if each.amount.is_zero() {
        return Err(invalid(format!("Enter how much 1 {unit} holds.")));
    }
    if holds == unit || base_factor(unit).is_some() {
        return Err(invalid(format!("{unit} is already an amount.")));
    }
    check_amount(each.amount, &holds)?;
    Ok((each.amount, holds))
}

/// Distinguishes a field set to `null` from one that was left out.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

// ---- Reads ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListQuery {
    location: Option<Location>,
    #[serde(default)]
    include_deleted: bool,
}

/// Soonest expiry first; items without a date after those with one.
async fn list(
    State(foods): State<Foods>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<Item>>, Reply> {
    foods
        .db()
        .read(move |tx, s| {
            let items = s.pantry_item;
            let products = Products::load(tx, s)?;
            let rows: Vec<SelectPantryItem> = tx
                .select(())
                .from(items)
                .r#where((
                    query
                        .location
                        .map(|location| eq(items.location, location.as_str())),
                    (!query.include_deleted).then(|| is_null(items.deleted_at)),
                ))
                .all()?;
            let mut prices = prices::by_item(tx, s)?;
            let mut marks = marks(tx, s, None)?;
            let mut items: Vec<Item> = rows
                .into_iter()
                .map(|row| {
                    let price = prices.remove(&row.id);
                    let marks = marks.remove(&row.id).unwrap_or_default();
                    let product = products.of(&row);
                    to_item(row, product, price, marks)
                })
                .collect();
            items.sort_by_cached_key(|item| {
                (
                    item.expires_on.is_none(),
                    item.expires_on.clone(),
                    item.name.to_lowercase(),
                    item.added_at.clone(),
                    item.id.clone(),
                )
            });
            Ok(items)
        })
        .await
        .map(Json)
        .map_err(unavailable)
}

// ---- Add ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NewItem {
    request_id: String,
    /// Decoded barcode text in any form `parse_scan` accepts, including GS1 QR codes.
    #[serde(default)]
    barcode: Option<String>,
    #[serde(default)]
    symbology: Option<Symbology>,
    #[serde(default)]
    product_id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    /// Left out: the package's own amount, else unknown.
    #[serde(default)]
    quantity: Option<Quantity>,
    #[serde(default)]
    approximate: bool,
    #[serde(default)]
    unit: Option<String>,
    /// Where that food was kept last, when left out.
    #[serde(default)]
    location: Option<Location>,
    #[serde(default)]
    expires_on: Option<String>,
    /// What was paid; `amount`/`unit` default to the quantity and unit being added.
    #[serde(default)]
    price: Option<PriceInput>,
}

/// The cleaned request. A retry must match it exactly; the product looked up for it may differ.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AddRequest {
    gtin: Option<String>,
    scan_expires_on: Option<String>,
    product_id: Option<String>,
    name: Option<String>,
    quantity: Option<Quantity>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    approximate: bool,
    unit: Option<String>,
    location: Option<Location>,
    expires_on: Option<String>,
    price: Option<PriceInput>,
}

enum Saved {
    Created(Item),
    Existing(Item),
    Conflict,
}

fn receipt(tx: &Tx<'_>, s: Schema, request_id: &str, body: &str) -> DbResult<Option<Saved>> {
    let items = s.pantry_item;
    let stored: Option<SelectPantryItem> = tx
        .select(())
        .from(items)
        .r#where(eq(items.request_id, request_id))
        .get()?;
    let Some(stored) = stored else {
        return Ok(None);
    };
    if stored.request_body != body {
        return Ok(Some(Saved::Conflict));
    }
    let item = find(tx, s, &stored.id)?.ok_or_else(|| vanished("the receipt"))?;
    Ok(Some(Saved::Existing(item)))
}
fn scan_expiry(scan: &Scan) -> Option<String> {
    scan.expires_on
        .or(scan.best_before)
        .map(|date| date.to_string())
}

/// The package size as an amount the pantry can track, when the product states one.
fn package(product: Option<&Product>) -> Option<(Quantity, String)> {
    let size = product?.data.package_size.as_ref()?;
    let amount = Quantity::from_f64(size.amount?)?;
    let unit = canonical_unit(size.unit.as_deref()?)?;
    Some((amount, unit))
}

async fn add(State(foods): State<Foods>, Json(input): Json<NewItem>) -> Result<Response, Reply> {
    if !valid_request_id(&input.request_id) {
        return Err(invalid("Reload and try again."));
    }
    let name = input.name.as_deref().map(clean_name).transpose()?.flatten();
    let unit = input.unit.as_deref().map(clean_unit).transpose()?;
    let expires_on = input
        .expires_on
        .as_deref()
        .map(clean_date)
        .transpose()?
        .flatten();
    let barcode = input
        .barcode
        .as_deref()
        .map(str::trim)
        .filter(|code| !code.is_empty());
    if barcode.is_some() && input.product_id.is_some() {
        return Err(invalid("Choose a barcode or a product, not both."));
    }
    let scan = barcode
        .map(|code| parse_scan(code, input.symbology, today()))
        .transpose()
        .map_err(|error| invalid(error.message()))?;
    let request = AddRequest {
        gtin: scan.as_ref().map(|scan| scan.gtin.as_str().to_owned()),
        scan_expires_on: scan.as_ref().and_then(scan_expiry),
        product_id: input.product_id.clone(),
        name: name.clone(),
        quantity: input.quantity,
        approximate: input.approximate,
        unit: unit.clone(),
        location: input.location,
        expires_on: expires_on.clone(),
        price: input.price.clone(),
    };
    let body = serde_json::to_string(&request).map_err(|error| unavailable(error.into()))?;

    // A retry is answered from the saved row, before any product lookup.
    let request_id = input.request_id.clone();
    let check = body.clone();
    if let Some(saved) = foods
        .db()
        .read(move |tx, s| receipt(tx, s, &request_id, &check))
        .await
        .map_err(unavailable)?
    {
        return Ok(respond(saved));
    }

    let mut lookup_down = false;
    let mut unknown_barcode = false;
    let product = match (&scan, &input.product_id) {
        (Some(scan), _) => match foods
            .resolve(&scan.gtin, false)
            .await
            .map_err(unavailable)?
        {
            Resolved::Found { product, .. } => Some(*product),
            Resolved::NotFound { .. } => {
                unknown_barcode = true;
                None
            }
            Resolved::Unavailable => {
                lookup_down = true;
                None
            }
        },
        (None, Some(id)) => Some(
            foods
                .product(id.clone())
                .await
                .map_err(unavailable)?
                .ok_or_else(|| invalid("Unknown product."))?,
        ),
        (None, None) => None,
    };

    let name = match name.or_else(|| product.as_ref().and_then(|p| p.data.name.clone())) {
        Some(name) => name,
        None if lookup_down => {
            return Err((
                StatusCode::SERVICE_UNAVAILABLE,
                "Couldn't look up that barcode. Enter a name, or try again.".into(),
            ));
        }
        None if unknown_barcode => {
            return Err(invalid("We don't know this barcode yet. Enter a name."));
        }
        None => return Err(invalid("Name the item.")),
    };
    let package = package(product.as_ref());
    let (quantity, unit) = match (input.quantity, unit) {
        (Some(quantity), Some(unit)) => (Some(quantity), unit),
        (Some(quantity), None) => match package {
            Some((_, unit)) => (Some(quantity), unit),
            None => return Err(invalid("Choose a unit.")),
        },
        (None, Some(unit)) => match package {
            Some((amount, package_unit)) if package_unit == unit => (Some(amount), unit),
            _ => (None, unit),
        },
        (None, None) => match package {
            Some((amount, unit)) => (Some(amount), unit),
            None => (None, COUNT_UNIT.to_owned()),
        },
    };
    if let Some(quantity) = quantity {
        if quantity.is_zero() {
            return Err(invalid("Enter how much you have, or leave it out."));
        }
        check_amount(quantity, &unit)?;
    }
    let price = input
        .price
        .as_ref()
        .map(|price| prices::clean(price, quantity.unwrap_or_default(), &unit))
        .transpose()
        .map_err(invalid)?;
    let brand = product.as_ref().and_then(|p| p.data.brand.clone());
    let price_key = match &price {
        Some(_) => Some(match_key(&name, brand.as_deref()).ok_or_else(|| invalid(UNKEYED_PRICE))?),
        None => None,
    };
    let expires_on = expires_on.or_else(|| scan.as_ref().and_then(scan_expiry));
    let gtin = request
        .gtin
        .clone()
        .or_else(|| product.as_ref().and_then(|p| p.data.gtin.clone()));
    let product_id = product.map(|product| product.id);
    let request_id = input.request_id;
    let location = input.location;
    let price_body =
        serde_json::to_string(&input.price).map_err(|error| unavailable(error.into()))?;

    let saved = foods
        .db()
        .write(move |tx, s| {
            if let Some(saved) = receipt(tx, s, &request_id, &body)? {
                return Ok(saved);
            }
            let location = match location {
                Some(location) => location,
                None => LastPlaces::load(tx, s)?.of(&name, brand.as_deref()),
            };
            let id = insert(
                tx,
                s,
                NewBatch {
                    request_id: &request_id,
                    request_body: &body,
                    product_id: product_id.as_deref(),
                    gtin: gtin.as_deref(),
                    cook_id: None,
                    batch: Snapshot {
                        name,
                        quantity,
                        approximate: input.approximate && quantity.is_some(),
                        unit,
                        location: location.as_str().to_owned(),
                        expires_on,
                        opened_on: None,
                        each: None,
                        removed: false,
                    },
                },
            )?;
            if let (Some(price), Some(key)) = (&price, &price_key) {
                let ingredient = ingredients::ensure(tx, s, key)?
                    .ok_or_else(|| vanished("the price's ingredient"))?;
                prices::record(
                    tx,
                    s,
                    NewPrice {
                        request_id: &request_id,
                        request_body: &price_body,
                        origin: Origin::PantryAdd { item_id: &id },
                        ingredient_id: &ingredient,
                        price,
                        observed_on: today(),
                    },
                )?;
            }
            let item = find(tx, s, &id)?.ok_or_else(|| vanished("the new item"))?;
            Ok(Saved::Created(item))
        })
        .await
        .map_err(unavailable)?;
    Ok(respond(saved))
}

// ---- Several at once ----

/// The most lines added at once.
const MAX_LINES: usize = 50;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NewLines {
    request_id: String,
    /// "2 cans black beans", or a name alone when it isn't known how much.
    lines: Vec<String>,
    /// Where each food was kept last, when left out.
    #[serde(default)]
    location: Option<Location>,
}

/// What a typed line says there is.
struct Typed {
    line: String,
    name: String,
    quantity: Option<Quantity>,
    unit: String,
}

fn read_line(line: &str) -> Result<Typed, Reply> {
    let about = |(status, message): Reply| (status, format!("“{line}”: {message}"));
    let Amount {
        name,
        quantity,
        unit,
    } = ingredient_line::stock(line);
    let name = clean_name(&name)
        .map_err(about)?
        .ok_or_else(|| about(invalid("Name the item.")))?;
    let unit = clean_unit(unit.as_deref().unwrap_or(COUNT_UNIT)).map_err(about)?;
    if let Some(quantity) = quantity {
        if quantity.is_zero() {
            return Err(about(invalid("Enter how much you have, or only its name.")));
        }
        check_amount(quantity, &unit).map_err(about)?;
    }
    Ok(Typed {
        line: line.to_owned(),
        name,
        quantity,
        unit,
    })
}

/// Adds every line, or none when one can't be read. Sent again, it answers what it added.
async fn add_lines(
    State(foods): State<Foods>,
    Json(input): Json<NewLines>,
) -> Result<Json<Vec<Item>>, Reply> {
    // Each line has its own request id under this one.
    if !valid_request_id(&input.request_id) || input.request_id.len() > 60 {
        return Err(invalid("Reload and try again."));
    }
    let typed = input
        .lines
        .iter()
        .map(|line| line.trim())
        .filter(|line| !line.is_empty())
        .map(read_line)
        .collect::<Result<Vec<_>, _>>()?;
    if typed.is_empty() {
        return Err(invalid("Enter what you have."));
    }
    if typed.len() > MAX_LINES {
        return Err(invalid(format!("Add up to {MAX_LINES} at a time.")));
    }
    foods
        .db()
        .write(move |tx, s| {
            let places = LastPlaces::load(tx, s)?;
            let mut added = Vec::with_capacity(typed.len());
            for (at, typed) in typed.into_iter().enumerate() {
                let request_id = format!("{}-{at}", input.request_id);
                let body =
                    serde_json::to_string(&(&typed.line, input.location.map(Location::as_str)))?;
                match receipt(tx, s, &request_id, &body)? {
                    Some(Saved::Conflict) => return Ok(None),
                    Some(Saved::Created(item) | Saved::Existing(item)) => {
                        added.push(item);
                        continue;
                    }
                    None => {}
                }
                let location = input
                    .location
                    .unwrap_or_else(|| places.of(&typed.name, None));
                let id = insert(
                    tx,
                    s,
                    NewBatch {
                        request_id: &request_id,
                        request_body: &body,
                        product_id: None,
                        gtin: None,
                        cook_id: None,
                        batch: Snapshot {
                            name: typed.name,
                            quantity: typed.quantity,
                            approximate: false,
                            unit: typed.unit,
                            location: location.as_str().to_owned(),
                            expires_on: None,
                            opened_on: None,
                            each: None,
                            removed: false,
                        },
                    },
                )?;
                added.push(find(tx, s, &id)?.ok_or_else(|| vanished("the new item"))?);
            }
            Ok(Some(added))
        })
        .await
        .map_err(unavailable)?
        .map(Json)
        .ok_or((
            StatusCode::CONFLICT,
            "These were already added with different details. Reload to add more.".into(),
        ))
}

/// Where each food was kept last.
struct LastPlaces(HashMap<String, Location>);

impl LastPlaces {
    fn load(tx: &Tx<'_>, s: Schema) -> DbResult<Self> {
        let products = Products::load(tx, s)?;
        let rows: Vec<SelectPantryItem> = tx
            .select(())
            .from(s.pantry_item)
            .r#where(is_null(s.pantry_item.cook_id))
            .order_by((asc(s.pantry_item.added_at), asc(s.pantry_item.id)))
            .all()?;
        Ok(Self(
            rows.into_iter()
                .filter_map(|row| {
                    let brand = products
                        .of(&row)
                        .and_then(|product| product.payload.brand.as_deref());
                    let key = compact_key(&match_key(&row.name, brand)?);
                    Some((key, Location::parse(&row.location)?))
                })
                .collect(),
        ))
    }

    /// The pantry, for a food that is new.
    fn of(&self, name: &str, brand: Option<&str>) -> Location {
        match_key(name, brand)
            .and_then(|key| self.0.get(&compact_key(&key)).copied())
            .unwrap_or(Location::Pantry)
    }
}

/// A batch to put in the kitchen.
pub struct NewBatch<'a> {
    pub request_id: &'a str,
    pub request_body: &'a str,
    pub product_id: Option<&'a str>,
    pub gtin: Option<&'a str>,
    pub cook_id: Option<&'a str>,
    pub batch: Snapshot,
}

/// What the owner said one can (or bag, or head) of this food holds, the last time.
fn held_before(tx: &Tx<'_>, s: Schema, new: &NewBatch<'_>) -> DbResult<Option<(Quantity, String)>> {
    let key = |name: &str| match_key(name, None).map(|key| compact_key(&key));
    let Some(food) = key(&new.batch.name) else {
        return Ok(None);
    };
    let rows: Vec<SelectPantryItem> = tx
        .select(())
        .from(s.pantry_item)
        .r#where((
            eq(s.pantry_item.unit, &new.batch.unit),
            is_not_null(s.pantry_item.each_milli),
        ))
        .order_by((desc(s.pantry_item.added_at), desc(s.pantry_item.id)))
        .all()?;
    Ok(rows
        .into_iter()
        // A scanned product's label knows better than another brand's can.
        .filter(|row| new.product_id.is_none() || row.product_id.as_deref() == new.product_id)
        .find(|row| key(&row.name).as_ref() == Some(&food))
        .and_then(|row| Quantity::from_milli(row.each_milli?).zip(row.each_unit)))
}

/// Adds a batch and the first line of its ledger. Returns its id.
pub fn insert(tx: &Tx<'_>, s: Schema, mut new: NewBatch<'_>) -> DbResult<String> {
    let id = uuid::Uuid::new_v4().to_string();
    if new.batch.each.is_none() && new.cook_id.is_none() {
        new.batch.each = held_before(tx, s, &new)?;
    }
    let batch = &new.batch;
    let at = now();
    tx.insert(s.pantry_item)
        .values([InsertPantryItem::new(
            &id,
            new.request_id,
            new.request_body,
            &batch.name,
            &batch.unit,
            &batch.location,
        )
        .with_quantity_milli(nullable(batch.quantity.map(Quantity::milli)))
        .with_approximate(batch.approximate)
        .with_product_id(nullable(new.product_id))
        .with_gtin(nullable(new.gtin))
        .with_cook_id(nullable(new.cook_id))
        .with_expires_on(nullable(batch.expires_on.as_deref()))
        .with_each_milli(nullable(
            batch.each.as_ref().map(|(amount, _)| amount.milli()),
        ))
        .with_each_unit(nullable(batch.each.as_ref().map(|(_, unit)| unit.as_str())))
        .with_added_at(&at)
        .with_zone(clock::zone_name())
        .with_updated_at(&at)])
        .execute()?;
    let line = format!("add:{id}");
    let line = Line {
        cook_id: new.cook_id,
        ..Line::new(&line, EventKind::Added)
    };
    ledger::record(tx, s, &id, None, batch, &line)?;
    touch(tx, s, EntityType::PantryItem, &id)?;
    Ok(id)
}

// ---- Price paid, afterwards ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NewItemPrice {
    request_id: String,
    cents: u64,
    #[serde(default)]
    amount: Option<Quantity>,
    #[serde(default)]
    unit: Option<String>,
}

enum Priced {
    Created(Box<Item>),
    Existing(Box<Item>),
    Conflict(&'static str),
    Missing,
    Invalid(&'static str),
}

/// What was brought in, which is what a price paid is for: some may be used by now.
fn added(tx: &Tx<'_>, s: Schema, row: &SelectPantryItem) -> DbResult<(Option<Quantity>, String)> {
    let events = s.pantry_event;
    let line: Option<SelectPantryEvent> = tx
        .select(())
        .from(events)
        .r#where((
            eq(events.item_id, &row.id),
            eq(events.kind, EventKind::Added.as_str()),
        ))
        .order_by(asc(events.seq))
        .get()?;
    let (milli, unit) = line.map_or_else(
        || (row.quantity_milli, row.unit.clone()),
        |line| (line.after_milli, line.unit),
    );
    Ok((milli.and_then(Quantity::from_milli), unit))
}

/// Records what was paid for an item added without a price. One price per item: a second,
/// different one is 409 (delete the first through `/v1/prices/{id}` to correct it).
async fn add_price(
    State(foods): State<Foods>,
    Path(id): Path<String>,
    Json(input): Json<NewItemPrice>,
) -> Result<Response, Reply> {
    if !valid_request_id(&input.request_id) {
        return Err(invalid("Reload and try again."));
    }
    let price_input = PriceInput {
        cents: input.cents,
        amount: input.amount,
        unit: input.unit,
    };
    let body = serde_json::to_string(&serde_json::json!({ "itemId": id, "price": price_input }))
        .map_err(|error| unavailable(error.into()))?;
    let priced = foods
        .db()
        .write(move |tx, s| {
            let p = s.price_observation;
            let earlier: Option<SelectPriceObservation> = tx
                .select(())
                .from(p)
                .r#where(eq(p.request_id, &input.request_id))
                .get()?;
            if let Some(earlier) = earlier {
                if earlier.request_body != body {
                    return Ok(Priced::Conflict(
                        "This price was already recorded with different details.",
                    ));
                }
                let item = find(tx, s, &id)?.ok_or_else(|| vanished("the priced item"))?;
                return Ok(Priced::Existing(Box::new(item)));
            }
            let Some(row) = find_row(tx, s, &id)?.filter(|row| row.deleted_at.is_none()) else {
                return Ok(Priced::Missing);
            };
            if prices::for_item(tx, s, &id)?.is_some_and(|price| price.deleted_at.is_none()) {
                return Ok(Priced::Conflict(
                    "This item already has a price. Delete it to enter a different one.",
                ));
            }
            let (quantity, unit) = added(tx, s, &row)?;
            let price = match prices::clean(&price_input, quantity.unwrap_or_default(), &unit) {
                Ok(price) => price,
                Err(message) => return Ok(Priced::Invalid(message)),
            };
            let brand = item_brand(tx, s, &row)?;
            let Some(ingredient) = ingredients::for_name(tx, s, &row.name, brand.as_deref())?
            else {
                return Ok(Priced::Invalid(UNKEYED_PRICE));
            };
            prices::record(
                tx,
                s,
                NewPrice {
                    request_id: &input.request_id,
                    request_body: &body,
                    origin: Origin::PantryItem { item_id: &id },
                    ingredient_id: &ingredient,
                    price: &price,
                    observed_on: today(),
                },
            )?;
            touch(tx, s, EntityType::PantryItem, &id)?;
            let item = find(tx, s, &id)?.ok_or_else(|| vanished("the priced item"))?;
            Ok(Priced::Created(Box::new(item)))
        })
        .await
        .map_err(unavailable)?;
    match priced {
        Priced::Created(item) => Ok((StatusCode::CREATED, Json(*item)).into_response()),
        Priced::Existing(item) => Ok(Json(*item).into_response()),
        Priced::Conflict(message) => Err((StatusCode::CONFLICT, message.into())),
        Priced::Missing => Err(not_found()),
        Priced::Invalid(message) => Err(invalid(message)),
    }
}

fn respond(saved: Saved) -> Response {
    match saved {
        Saved::Created(item) => (StatusCode::CREATED, Json(item)).into_response(),
        Saved::Existing(item) => Json(item).into_response(),
        Saved::Conflict => (
            StatusCode::CONFLICT,
            "This item was already added with different details. Reload to add another.",
        )
            .into_response(),
    }
}

// ---- Edit ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Changes {
    version: u32,
    #[serde(default)]
    name: Option<String>,
    /// Null when there is some, but not how much.
    #[serde(default, deserialize_with = "present")]
    quantity: Option<Option<Quantity>>,
    #[serde(default)]
    approximate: Option<bool>,
    #[serde(default)]
    unit: Option<String>,
    #[serde(default, deserialize_with = "present")]
    each: Option<Option<Each>>,
    #[serde(default)]
    location: Option<Location>,
    #[serde(default, deserialize_with = "present")]
    expires_on: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    opened_on: Option<Option<String>>,
}

enum Edited {
    Saved(Box<Item>),
    Stale,
    Missing,
    /// A priced item renamed to something with no ingredient key.
    Unkeyed,
    Invalid(Reply),
}

/// Which kind of line an edit of everything but the amount is.
fn edit_kind(from: &Snapshot, to: &Snapshot) -> EventKind {
    let moved = Snapshot {
        location: to.location.clone(),
        ..from.clone()
    };
    let opened = Snapshot {
        opened_on: to.opened_on.clone(),
        ..from.clone()
    };
    if moved == *to {
        EventKind::Moved
    } else if opened == *to {
        EventKind::Opened
    } else {
        EventKind::Edited
    }
}

/// Fails with 409 when `version` is stale, unless the item already holds exactly the
/// requested values (a retried request that succeeded the first time).
async fn update(
    State(foods): State<Foods>,
    Path(id): Path<String>,
    Json(changes): Json<Changes>,
) -> Result<Json<Item>, Reply> {
    let name = match changes.name.as_deref().map(clean_name).transpose()? {
        Some(None) => return Err(invalid("Name the item.")),
        other => other.flatten(),
    };
    let unit = changes.unit.as_deref().map(clean_unit).transpose()?;
    let date = |value: Option<Option<String>>| match value {
        Some(Some(value)) => clean_date(&value).map(Some),
        Some(None) => Ok(Some(None)),
        None => Ok(None),
    };
    let expires_on = date(changes.expires_on)?;
    let opened_on = date(changes.opened_on)?;
    if let Some(Some(opened)) = &opened_on
        && *opened > today().to_string()
    {
        return Err(invalid("That day hasn't come yet."));
    }
    let edited = foods
        .db()
        .write(move |tx, s| {
            let Some(row) = find_row(tx, s, &id)?.filter(|row| row.deleted_at.is_none()) else {
                return Ok(Edited::Missing);
            };
            let current = ledger::snapshot(&row);
            let unit = unit.unwrap_or_else(|| current.unit.clone());
            let each = match &changes.each {
                // What a can holds says nothing about a bag.
                None if unit != current.unit => None,
                None => current.each.clone(),
                Some(None) => None,
                Some(Some(each)) => match clean_each(each, &unit) {
                    Ok(each) => Some(each),
                    Err(reply) => return Ok(Edited::Invalid(reply)),
                },
            };
            let quantity = changes.quantity.unwrap_or(current.quantity);
            if let Some(quantity) = quantity
                && let Err(reply) = check_amount(quantity, &unit)
            {
                return Ok(Edited::Invalid(reply));
            }
            let approximate = match (changes.approximate, changes.quantity) {
                (Some(approximate), _) => approximate,
                (None, Some(_)) => false,
                (None, None) => current.approximate,
            };
            let counted = Snapshot {
                quantity,
                approximate: approximate && quantity.is_some_and(|q| !q.is_zero()),
                // What one unit holds goes with the unit.
                each: if unit == current.unit {
                    current.each.clone()
                } else {
                    each.clone()
                },
                unit,
                ..current.clone()
            };
            let next = Snapshot {
                name: name.unwrap_or_else(|| current.name.clone()),
                location: changes
                    .location
                    .map_or_else(|| current.location.clone(), |l| l.as_str().to_owned()),
                expires_on: expires_on.unwrap_or_else(|| current.expires_on.clone()),
                opened_on: opened_on.unwrap_or_else(|| current.opened_on.clone()),
                each,
                ..counted.clone()
            };
            if next == current {
                let item = find(tx, s, &id)?.ok_or_else(|| vanished("the item"))?;
                return Ok(Edited::Saved(Box::new(item)));
            }
            if row.version != changes.version {
                return Ok(Edited::Stale);
            }
            // A priced item's price follows its new name's ingredient.
            if next.name != current.name && prices::for_item(tx, s, &id)?.is_some() {
                let brand = item_brand(tx, s, &row)?;
                let Some(ingredient) = ingredients::for_name(tx, s, &next.name, brand.as_deref())?
                else {
                    return Ok(Edited::Unkeyed);
                };
                prices::follow_item(tx, s, &id, &ingredient)?;
            }
            // The amount and the rest are undone apart, so each has its own line.
            if counted != current {
                let line = format!("count:{id}:{}", row.version);
                let line = Line {
                    approximate: counted.approximate,
                    ..Line::new(&line, EventKind::Counted)
                };
                ledger::record(tx, s, &id, Some(current.clone()), &counted, &line)?;
            }
            if next != counted {
                let line = format!("edit:{id}:{}", row.version);
                let line = Line::new(&line, edit_kind(&counted, &next));
                ledger::record(tx, s, &id, Some(counted), &next, &line)?;
            }
            ledger::change(tx, s, &row, &next)?;
            let item = find(tx, s, &id)?.ok_or_else(|| vanished("the edited item"))?;
            Ok(Edited::Saved(Box::new(item)))
        })
        .await
        .map_err(unavailable)?;
    match edited {
        Edited::Saved(item) => Ok(Json(*item)),
        Edited::Stale => Err((
            StatusCode::CONFLICT,
            "This item changed since you opened it. Reload and try again.".into(),
        )),
        Edited::Missing => Err(not_found()),
        Edited::Unkeyed => Err(invalid(UNKEYED_PRICE)),
        Edited::Invalid(reply) => Err(reply),
    }
}

// ---- Take some, or all of it ----

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Taking {
    #[default]
    Used,
    ThrewOut,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Consumption {
    request_id: String,
    /// All of it when left out.
    #[serde(default)]
    amount: Option<Quantity>,
    /// The item's own unit when left out.
    #[serde(default)]
    unit: Option<String>,
    #[serde(default)]
    kind: Taking,
}

enum Consumed {
    Saved(Box<Item>),
    Conflict,
    Missing,
    NoConversion { item: String, asked: String },
}

/// How some was taken from a batch.
#[derive(Default)]
pub struct Took {
    pub approximate: bool,
    /// How the units met, when it took more than arithmetic.
    pub basis: Option<String>,
}

/// Lowers `next` by an amount, stopping at zero. `None` when its unit can't be compared.
pub fn take_from(
    tx: &Tx<'_>,
    s: Schema,
    row: &SelectPantryItem,
    next: &mut Snapshot,
    amount: Quantity,
    unit: &str,
) -> DbResult<Option<Took>> {
    let mut stocks = stock::of(tx, s, vec![row.clone()])?;
    let taken = kitchen::take(amount, unit, &row.name, &mut stocks);
    if let Some(take) = taken.takes.into_iter().next() {
        next.quantity = Some(take.left);
        next.approximate |= take.approximate;
        next.approximate &= !take.left.is_zero();
        return Ok(Some(Took {
            approximate: take.approximate,
            basis: take.basis,
        }));
    }
    // Without a stock it is empty, or its name says no food.
    if !taken.other_unit.is_empty() || stocks.is_empty() {
        let Some(used) = amount.convert(unit, &row.unit) else {
            return Ok(None);
        };
        next.quantity = next.quantity.map(|have| have.saturating_sub(used));
    }
    Ok(Some(Took::default()))
}

/// Takes `amount` and stops at zero. An item with an unknown amount stays unknown, unless all
/// of it is gone.
async fn consume(
    State(foods): State<Foods>,
    Path(id): Path<String>,
    Json(input): Json<Consumption>,
) -> Result<Json<Item>, Reply> {
    if !valid_request_id(&input.request_id) {
        return Err(invalid("Reload and try again."));
    }
    if input.amount.is_some_and(Quantity::is_zero) {
        return Err(invalid("Enter how much you used."));
    }
    let unit = input.unit.as_deref().map(clean_unit).transpose()?;
    let kind = match input.kind {
        Taking::Used => EventKind::Used,
        Taking::ThrewOut => EventKind::ThrewOut,
    };
    let consumed = foods
        .db()
        .write(move |tx, s| {
            if let Some(receipt) = ledger::receipt(tx, s, &input.request_id)? {
                let same_unit =
                    unit.is_none() || input.amount.is_none() || receipt.amount_unit == unit;
                if receipt.item_id != id
                    || receipt.kind != kind.as_str()
                    || receipt.amount_milli != input.amount.map(Quantity::milli)
                    || !same_unit
                {
                    return Ok(Consumed::Conflict);
                }
                let item = find(tx, s, &id)?.ok_or_else(|| vanished("the receipt's item"))?;
                return Ok(Consumed::Saved(Box::new(item)));
            }
            let Some(row) = find_row(tx, s, &id)?.filter(|row| row.deleted_at.is_none()) else {
                return Ok(Consumed::Missing);
            };
            let mut next = ledger::snapshot(&row);
            let mut line = Line::new(&input.request_id, kind);
            let asked = unit.unwrap_or_else(|| row.unit.clone());
            let mut basis = None;
            match input.amount {
                None => {
                    next.quantity = Some(Quantity::ZERO);
                    next.approximate = false;
                }
                Some(amount) => {
                    line.asked = Some((amount, &asked));
                    let Some(took) = take_from(tx, s, &row, &mut next, amount, &asked)? else {
                        return Ok(Consumed::NoConversion {
                            item: row.unit,
                            asked,
                        });
                    };
                    line.approximate = took.approximate;
                    basis = took.basis;
                }
            }
            line.basis = basis.as_deref();
            ledger::write(tx, s, &row, &next, &line)?;
            let item = find(tx, s, &id)?.ok_or_else(|| vanished("the used item"))?;
            Ok(Consumed::Saved(Box::new(item)))
        })
        .await
        .map_err(unavailable)?;
    match consumed {
        Consumed::Saved(item) => Ok(Json(*item)),
        Consumed::Conflict => Err((
            StatusCode::CONFLICT,
            "This was already recorded with a different amount. Reload to record another.".into(),
        )),
        Consumed::Missing => Err(not_found()),
        Consumed::NoConversion { item, asked } => Err(invalid(format!(
            "This item is tracked in {item}, and {asked} can't be converted to it. Enter the \
             amount in {item}."
        ))),
    }
}

// ---- Still there ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Request {
    request_id: String,
}

/// The owner looked, and it is as it says.
async fn check(
    State(foods): State<Foods>,
    Path(id): Path<String>,
    Json(input): Json<Request>,
) -> Result<Json<Item>, Reply> {
    if !valid_request_id(&input.request_id) {
        return Err(invalid("Reload and try again."));
    }
    foods
        .db()
        .write(move |tx, s| {
            let Some(row) = find_row(tx, s, &id)?.filter(|row| row.deleted_at.is_none()) else {
                return Ok(None);
            };
            if ledger::receipt(tx, s, &input.request_id)?.is_none() {
                let now = ledger::snapshot(&row);
                let line = Line::new(&input.request_id, EventKind::Checked);
                ledger::record(tx, s, &id, Some(now.clone()), &now, &line)?;
                touch(tx, s, EntityType::PantryItem, &id)?;
            }
            find(tx, s, &id)
        })
        .await
        .map_err(unavailable)?
        .map(Json)
        .ok_or_else(not_found)
}

// ---- History and undo ----

async fn history(
    State(foods): State<Foods>,
    Path(id): Path<String>,
) -> Result<Json<Vec<ledger::Event>>, Reply> {
    foods
        .db()
        .read(move |tx, s| ledger::history(tx, s, &id))
        .await
        .map_err(unavailable)?
        .map(Json)
        .ok_or_else(not_found)
}

/// Takes one line of the ledger back. 409 when something later settled it.
async fn undo(
    State(foods): State<Foods>,
    Path(seq): Path<i64>,
    Json(input): Json<Request>,
) -> Result<Json<Item>, Reply> {
    if !valid_request_id(&input.request_id) {
        return Err(invalid("Reload and try again."));
    }
    let undone = foods
        .db()
        .write(move |tx, s| {
            let line: Option<SelectPantryEvent> = tx
                .select(())
                .from(s.pantry_event)
                .r#where(eq(s.pantry_event.seq, seq))
                .get()?;
            let Some(line) = line else {
                return Ok(Err(not_found()));
            };
            let item = |tx: &Tx<'_>| {
                find(tx, s, &line.item_id)?.ok_or_else(|| vanished("the line's item"))
            };
            if let Some(receipt) = ledger::receipt(tx, s, &input.request_id)? {
                return Ok(if receipt.undoes == Some(seq) {
                    Ok(item(tx)?)
                } else {
                    Err(invalid("Reload and try again."))
                });
            }
            Ok(match ledger::undo(tx, s, seq, &input.request_id)? {
                Undone::Done => Ok(item(tx)?),
                Undone::Refused(refused) => Err((
                    StatusCode::CONFLICT,
                    ledger::refusal(refused, &item(tx)?.name),
                )),
                Undone::Missing => Err(not_found()),
            })
        })
        .await
        .map_err(unavailable)?;
    undone.map(Json)
}

// ---- Adding again ----

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Past {
    food_key: String,
    name: String,
    /// What was added last time. Null when it wasn't known.
    quantity: Option<Quantity>,
    unit: String,
    location: Location,
    product_id: Option<String>,
    added_at: String,
    /// Some of it is in the kitchen now.
    in_kitchen: bool,
}

/// What an add from before the ledger asked for.
#[derive(Deserialize)]
struct OldAdd {
    quantity: Option<Quantity>,
    unit: Option<String>,
}

/// Each food added before, as it was added last, newest first.
async fn past(State(foods): State<Foods>) -> Result<Json<Vec<Past>>, Reply> {
    foods
        .db()
        .read(|tx, s| {
            let products = Products::load(tx, s)?;
            let rows: Vec<SelectPantryItem> = tx
                .select(())
                .from(s.pantry_item)
                .r#where(is_null(s.pantry_item.cook_id))
                .order_by((desc(s.pantry_item.added_at), desc(s.pantry_item.id)))
                .all()?;
            let added: HashMap<String, SelectPantryEvent> = tx
                .select(())
                .from(s.pantry_event)
                .r#where(eq(s.pantry_event.kind, EventKind::Added.as_str()))
                .all::<SelectPantryEvent, _, _>()?
                .into_iter()
                .map(|line| (line.item_id.clone(), line))
                .collect();
            let mut out: Vec<Past> = Vec::new();
            let mut listed: HashMap<String, usize> = HashMap::new();
            for row in rows {
                let in_kitchen = row.deleted_at.is_none() && row.quantity_milli != Some(0);
                let old: Option<OldAdd> = serde_json::from_str(&row.request_body).ok();
                let (quantity, unit) = match (added.get(&row.id), old) {
                    (Some(line), _) => (
                        line.after_milli.and_then(Quantity::from_milli),
                        line.unit.clone(),
                    ),
                    (
                        None,
                        Some(OldAdd {
                            quantity,
                            unit: Some(unit),
                        }),
                    ) => (quantity, unit),
                    (None, _) => (None, row.unit.clone()),
                };
                let product = products.of(&row);
                let item = to_item(row, product, None, Marks::default());
                let Some(food_key) = item.food_key else {
                    continue;
                };
                if let Some(at) = listed.get(&food_key) {
                    out[*at].in_kitchen |= in_kitchen;
                    continue;
                }
                listed.insert(food_key.clone(), out.len());
                out.push(Past {
                    food_key,
                    name: item.name,
                    quantity: quantity.filter(|quantity| !quantity.is_zero()),
                    unit,
                    location: item.location,
                    product_id: item.product_id,
                    added_at: item.added_at,
                    in_kitchen,
                });
            }
            Ok(out)
        })
        .await
        .map(Json)
        .map_err(unavailable)
}

/// How long a grocery purchase is offered to be put away.
const BOUGHT_DAYS: i64 = 14;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Bought {
    /// Add it with this as the `requestId`: a purchase is put away once.
    request_id: String,
    name: String,
    quantity: Quantity,
    unit: String,
    bought_on: String,
}

/// Groceries itemised in Money in the last two weeks that haven't been put away.
async fn bought(State(foods): State<Foods>) -> Result<Json<Vec<Bought>>, Reply> {
    let since = today().saturating_sub(jiff::Span::new().days(BOUGHT_DAYS));
    foods
        .db()
        .read(move |tx, s| {
            let p = s.price_observation;
            let rows: Vec<(SelectPriceObservation, SelectCanonicalIngredient)> = tx
                .select(())
                .from(p)
                .inner_join((
                    s.canonical_ingredient,
                    eq(s.canonical_ingredient.id, p.canonical_ingredient_id),
                ))
                .r#where((
                    eq(p.origin, Origin::GROCERY),
                    is_null(p.deleted_at),
                    gte(p.observed_on, since.to_string()),
                ))
                .order_by((desc(p.observed_on), desc(p.created_at)))
                .all()?;
            let put_away: HashSet<String> = tx
                .select(())
                .from(s.pantry_item)
                .all::<SelectPantryItem, _, _>()?
                .into_iter()
                .map(|row| row.request_id)
                .collect();
            Ok(rows
                .into_iter()
                .map(|(price, ingredient)| Bought {
                    request_id: price.id,
                    name: sentence_case(&ingredient.name_key),
                    quantity: Quantity::from_milli(price.package_milli).unwrap_or_default(),
                    unit: price.package_unit,
                    bought_on: price.observed_on,
                })
                .filter(|bought| !put_away.contains(&bought.request_id))
                .collect())
        })
        .await
        .map(Json)
        .map_err(unavailable)
}

fn sentence_case(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

// ---- Remove ----

async fn set_deleted(foods: Foods, id: String, deleted: bool) -> Result<StatusCode, Reply> {
    let changed = foods
        .db()
        .write(move |tx, s| {
            let Some(row) = find_row(tx, s, &id)? else {
                return Ok(false);
            };
            if row.deleted_at.is_some() != deleted {
                let next = Snapshot {
                    removed: deleted,
                    ..ledger::snapshot(&row)
                };
                let kind = if deleted {
                    EventKind::Removed
                } else {
                    EventKind::Restored
                };
                let line = uuid::Uuid::new_v4().to_string();
                ledger::write(tx, s, &row, &next, &Line::new(&line, kind))?;
            }
            Ok(true)
        })
        .await
        .map_err(unavailable)?;
    if changed {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(not_found())
    }
}

async fn remove(State(foods): State<Foods>, Path(id): Path<String>) -> Result<StatusCode, Reply> {
    set_deleted(foods, id, true).await
}

async fn restore(State(foods): State<Foods>, Path(id): Path<String>) -> Result<StatusCode, Reply> {
    set_deleted(foods, id, false).await
}

#[cfg(test)]
pub mod tests;
