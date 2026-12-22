//! Pantry inventory. An item may point at a product (by GTIN or product id) or stand alone
//! ("Garlic"). Quantities are thousandths of the item's unit. Unit changes during "used some"
//! only follow exact conversions (`coach_core::units`); anything else is refused, not guessed.
//! Removing an item only sets `deleted_at`.
//!
//! An add may carry the price paid (`price`), and an item added without one may get it later
//! (`POST /{id}/price`): one price per item, recorded as a `price_observation` for the item's
//! ingredient (`crate::prices`). Removing the item keeps its price: it was still paid.

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use coach_core::{
    barcode::{Scan, Symbology, parse_scan},
    suggest::match_key,
    sync::EntityType,
    units::{Quantity, canonical_unit},
};
use drizzle::core::expr::{eq, is_null};
use serde::{Deserialize, Deserializer, Serialize};

use crate::foods::{Foods, Product, Resolved, clean_text, today, valid_request_id};
use crate::ingredients;
use crate::prices::{self, NewPrice, Origin, PriceInput};
use crate::storage::{
    DbResult, InsertPantryConsumption, InsertPantryItem, Schema, SelectFoodProduct,
    SelectPantryConsumption, SelectPantryItem, SelectPriceObservation, StorageError, Tx,
    UpdatePantryItem, now, nullable, set_nullable, vanished,
};
use crate::sync::touch;

type Reply = (StatusCode, String);

pub fn routes(foods: Foods) -> Router {
    Router::new()
        .route("/", get(list).post(add))
        .route("/{id}", patch(update).delete(remove))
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
enum Location {
    Pantry,
    Fridge,
    Freezer,
}

impl Location {
    fn as_str(self) -> &'static str {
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
struct Item {
    id: String,
    product_id: Option<String>,
    gtin: Option<String>,
    name: String,
    quantity: Quantity,
    unit: String,
    location: Location,
    expires_on: Option<String>,
    added_at: String,
    updated_at: String,
    deleted_at: Option<String>,
    version: u32,
    /// What the owner paid for this item, when recorded.
    price: Option<ItemPrice>,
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
    (row, product): (SelectPantryItem, Option<SelectFoodProduct>),
    price: Option<SelectPriceObservation>,
) -> Item {
    Item {
        price: price.map(ItemPrice::from),
        product_id: row.product_id.or(product.map(|product| product.id)),
        quantity: Quantity::from_milli(row.quantity_milli).unwrap_or_default(),
        location: Location::parse(&row.location).unwrap_or(Location::Pantry),
        id: row.id,
        gtin: row.gtin,
        name: row.name,
        unit: row.unit,
        expires_on: row.expires_on,
        added_at: row.added_at,
        updated_at: row.updated_at,
        deleted_at: row.deleted_at,
        version: row.version,
    }
}

fn find_row(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<SelectPantryItem>> {
    tx.select(())
        .from(s.pantry_item)
        .r#where(eq(s.pantry_item.id, id))
        .get()
}

fn find(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<Item>> {
    let (items, products) = (s.pantry_item, s.food_product);
    let row: Option<(SelectPantryItem, Option<SelectFoodProduct>)> = tx
        .select(())
        .from(items)
        .left_join((products, eq(products.gtin, items.gtin)))
        .r#where(eq(items.id, id))
        .get()?;
    let Some(row) = row else {
        return Ok(None);
    };
    let price = prices::for_item(tx, s, id)?;
    Ok(Some(to_item(row, price)))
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

/// The brand of the item's product (by product id, else by barcode), removed from its
/// ingredient key ("Goya Black Beans" is black beans).
fn item_brand(tx: &Tx<'_>, s: Schema, row: &SelectPantryItem) -> DbResult<Option<String>> {
    let products = s.food_product;
    let product: Option<SelectFoodProduct> = match (&row.product_id, &row.gtin) {
        (Some(id), _) => tx
            .select(())
            .from(products)
            .r#where(eq(products.id, id))
            .get()?,
        (None, Some(gtin)) => tx
            .select(())
            .from(products)
            .r#where(eq(products.gtin, gtin))
            .get()?,
        (None, None) => None,
    };
    Ok(product.and_then(|product| product.payload.brand))
}
fn valid_date(value: &str) -> bool {
    value.len() == 10 && value.parse::<jiff::civil::Date>().is_ok()
}

fn clean_name(value: &str) -> Result<Option<String>, Reply> {
    clean_text(value, 120).map_err(|()| invalid("Shorten the name to 120 characters."))
}

fn clean_unit(value: &str) -> Result<String, Reply> {
    canonical_unit(value).ok_or_else(|| invalid("Enter a unit, up to 24 characters."))
}

fn clean_date(value: &str) -> Result<Option<String>, Reply> {
    match value.trim() {
        "" => Ok(None),
        date if valid_date(date) => Ok(Some(date.to_owned())),
        _ => Err(invalid("Check the expiry date.")),
    }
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
            let (items, products) = (s.pantry_item, s.food_product);
            let rows: Vec<(SelectPantryItem, Option<SelectFoodProduct>)> = tx
                .select(())
                .from(items)
                .left_join((products, eq(products.gtin, items.gtin)))
                .r#where((
                    query
                        .location
                        .map(|location| eq(items.location, location.as_str())),
                    (!query.include_deleted).then(|| is_null(items.deleted_at)),
                ))
                .all()?;
            let mut prices = prices::by_item(tx, s)?;
            let mut items: Vec<Item> = rows
                .into_iter()
                .map(|row| {
                    let price = prices.remove(&row.0.id);
                    to_item(row, price)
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
    #[serde(default)]
    quantity: Option<Quantity>,
    #[serde(default)]
    unit: Option<String>,
    location: Location,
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
    unit: Option<String>,
    location: Location,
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
        (Some(quantity), Some(unit)) => (quantity, unit),
        (Some(quantity), None) => match package {
            Some((_, unit)) => (quantity, unit),
            None => return Err(invalid("Choose a unit.")),
        },
        (None, Some(unit)) => match package {
            Some((amount, package_unit)) if package_unit == unit => (amount, unit),
            _ => return Err(invalid("Enter how much you have.")),
        },
        (None, None) => package.ok_or_else(|| invalid("Enter how much you have."))?,
    };
    let price = input
        .price
        .as_ref()
        .map(|price| prices::clean(price, quantity, &unit))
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
            let id = uuid::Uuid::new_v4().to_string();
            tx.insert(s.pantry_item)
                .values([InsertPantryItem::new(
                    &id,
                    &request_id,
                    &body,
                    name,
                    quantity.milli(),
                    unit,
                    location.as_str(),
                )
                .with_product_id(nullable(product_id))
                .with_gtin(nullable(gtin))
                .with_expires_on(nullable(expires_on))])
                .execute()?;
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
            touch(tx, s, EntityType::PantryItem, &id)?;
            let item = find(tx, s, &id)?.ok_or_else(|| vanished("the new item"))?;
            Ok(Saved::Created(item))
        })
        .await
        .map_err(unavailable)?;
    Ok(respond(saved))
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
            let quantity = Quantity::from_milli(row.quantity_milli).unwrap_or_default();
            let price = match prices::clean(&price_input, quantity, &row.unit) {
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
    #[serde(default)]
    quantity: Option<Quantity>,
    #[serde(default)]
    unit: Option<String>,
    #[serde(default)]
    location: Option<Location>,
    #[serde(default, deserialize_with = "present")]
    expires_on: Option<Option<String>>,
}

enum Edited {
    Saved(Box<Item>),
    Stale,
    Missing,
    /// A priced item renamed to something with no ingredient key.
    Unkeyed,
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
    let expires_on = match changes.expires_on {
        Some(Some(value)) => Some(clean_date(&value)?),
        Some(None) => Some(None),
        None => None,
    };
    let edited = foods
        .db()
        .write(move |tx, s| {
            let Some(item) = find(tx, s, &id)?.filter(|item| item.deleted_at.is_none()) else {
                return Ok(Edited::Missing);
            };
            let next = Item {
                name: name.unwrap_or_else(|| item.name.clone()),
                quantity: changes.quantity.unwrap_or(item.quantity),
                unit: unit.unwrap_or_else(|| item.unit.clone()),
                location: changes.location.unwrap_or(item.location),
                expires_on: expires_on.unwrap_or_else(|| item.expires_on.clone()),
                ..item.clone()
            };
            if next == item {
                return Ok(Edited::Saved(Box::new(item)));
            }
            if item.version != changes.version {
                return Ok(Edited::Stale);
            }
            // A priced item's price follows its new name's ingredient.
            if item.price.is_some() && next.name != item.name {
                let row = find_row(tx, s, &id)?.ok_or_else(|| vanished("the edited item"))?;
                let brand = item_brand(tx, s, &row)?;
                let Some(ingredient) = ingredients::for_name(tx, s, &next.name, brand.as_deref())?
                else {
                    return Ok(Edited::Unkeyed);
                };
                prices::follow_item(tx, s, &id, &ingredient)?;
            }
            let items = s.pantry_item;
            tx.update(items)
                .set(
                    UpdatePantryItem::default()
                        .with_name(next.name)
                        .with_quantity_milli(next.quantity.milli())
                        .with_unit(next.unit)
                        .with_location(next.location.as_str())
                        .with_expires_on(set_nullable(next.expires_on))
                        .with_version(item.version + 1)
                        .with_updated_at(now()),
                )
                .r#where(eq(items.id, &id))
                .execute()?;
            touch(tx, s, EntityType::PantryItem, &id)?;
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
    }
}

// ---- Use some ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Consumption {
    request_id: String,
    amount: Quantity,
    unit: String,
}

enum Consumed {
    Saved(Box<Item>),
    Conflict,
    Missing,
    NoConversion(String),
}

/// Subtracts `amount` (converted exactly into the item's unit) and stops at zero.
async fn consume(
    State(foods): State<Foods>,
    Path(id): Path<String>,
    Json(input): Json<Consumption>,
) -> Result<Json<Item>, Reply> {
    if !valid_request_id(&input.request_id) {
        return Err(invalid("Reload and try again."));
    }
    if input.amount.is_zero() {
        return Err(invalid("Enter how much you used."));
    }
    let unit = clean_unit(&input.unit)?;
    let input_unit = unit.clone();
    let consumed = foods
        .db()
        .write(move |tx, s| {
            let uses = s.pantry_consumption;
            let receipt: Option<SelectPantryConsumption> = tx
                .select(())
                .from(uses)
                .r#where(eq(uses.request_id, &input.request_id))
                .get()?;
            if let Some(receipt) = receipt {
                if (receipt.item_id, receipt.amount_milli, receipt.unit)
                    != (id.clone(), input.amount.milli(), unit.clone())
                {
                    return Ok(Consumed::Conflict);
                }
                let item = find(tx, s, &id)?.ok_or_else(|| vanished("the receipt's item"))?;
                return Ok(Consumed::Saved(Box::new(item)));
            }
            let Some(item) = find(tx, s, &id)?.filter(|item| item.deleted_at.is_none()) else {
                return Ok(Consumed::Missing);
            };
            let item_unit = canonical_unit(&item.unit).unwrap_or_else(|| item.unit.clone());
            let Some(used) = input.amount.convert(&unit, &item_unit) else {
                return Ok(Consumed::NoConversion(item.unit));
            };
            let items = s.pantry_item;
            tx.update(items)
                .set(
                    UpdatePantryItem::default()
                        .with_quantity_milli(item.quantity.saturating_sub(used).milli())
                        .with_version(item.version + 1)
                        .with_updated_at(now()),
                )
                .r#where(eq(items.id, &id))
                .execute()?;
            tx.insert(uses)
                .values([InsertPantryConsumption::new(
                    &input.request_id,
                    &id,
                    input.amount.milli(),
                    &unit,
                    used.milli(),
                )])
                .execute()?;
            touch(tx, s, EntityType::PantryItem, &id)?;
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
        Consumed::NoConversion(item_unit) => Err(invalid(format!(
            "This item is tracked in {item_unit}, and {} can't be converted to it exactly. \
             Enter the amount in {item_unit}.",
            input_unit
        ))),
    }
}

// ---- Remove ----

async fn set_deleted(foods: Foods, id: String, deleted: bool) -> Result<StatusCode, Reply> {
    let changed = foods
        .db()
        .write(move |tx, s| {
            let Some(item) = find_row(tx, s, &id)? else {
                return Ok(false);
            };
            // Removing again keeps the first removal time.
            let deleted_at = deleted.then(|| item.deleted_at.unwrap_or_else(now));
            let items = s.pantry_item;
            tx.update(items)
                .set(
                    UpdatePantryItem::default()
                        .with_deleted_at(set_nullable(deleted_at))
                        .with_updated_at(now()),
                )
                .r#where(eq(items.id, &id))
                .execute()?;
            touch(tx, s, EntityType::PantryItem, &id)?;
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
mod tests {
    use coach_core::food::Source;
    use serde_json::{Value, json};

    use super::*;
    use crate::foods::tests::{Answer, Fake, fetched, temp_db};

    async fn body(response: Response) -> (StatusCode, Value) {
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    fn reply<T: IntoResponse>(result: Result<T, Reply>) -> Response {
        match result {
            Ok(value) => value.into_response(),
            Err(reply) => reply.into_response(),
        }
    }

    async fn post_item(foods: &Foods, input: Value) -> (StatusCode, Value) {
        body(reply(
            add(
                State(foods.clone()),
                Json(serde_json::from_value(input).unwrap()),
            )
            .await,
        ))
        .await
    }

    async fn patch_item(foods: &Foods, id: &str, input: Value) -> (StatusCode, Value) {
        body(reply(
            update(
                State(foods.clone()),
                Path(id.to_owned()),
                Json(serde_json::from_value(input).unwrap()),
            )
            .await,
        ))
        .await
    }

    async fn use_some(foods: &Foods, id: &str, input: Value) -> (StatusCode, Value) {
        body(reply(
            consume(
                State(foods.clone()),
                Path(id.to_owned()),
                Json(serde_json::from_value(input).unwrap()),
            )
            .await,
        ))
        .await
    }

    async fn listed(foods: &Foods, include_deleted: bool) -> Value {
        let query = ListQuery {
            location: None,
            include_deleted,
        };
        body(reply(list(State(foods.clone()), Query(query)).await))
            .await
            .1
    }

    async fn price_item(foods: &Foods, id: &str, input: Value) -> (StatusCode, Value) {
        body(reply(
            add_price(
                State(foods.clone()),
                Path(id.to_owned()),
                Json(serde_json::from_value(input).unwrap()),
            )
            .await,
        ))
        .await
    }

    async fn prices_listed(foods: &Foods, include_deleted: bool) -> Vec<Value> {
        let Json(page) = crate::prices::list(
            State(foods.db().clone()),
            Query(crate::prices::ListQuery {
                ingredient_id: None,
                include_deleted: Some(include_deleted.to_string()),
                limit: None,
                offset: None,
            }),
        )
        .await
        .unwrap();
        page.items
            .into_iter()
            .map(|item| serde_json::to_value(item).unwrap())
            .collect()
    }

    #[tokio::test]
    async fn prices_paid_are_recorded_once_per_item_and_follow_the_items_ingredient() {
        let (foods, _off, path) = setup("pantry-prices", Answer::Missing);
        let today = today().to_string();

        // With the add: amount and unit default to what is added.
        let input = json!({"requestId": "pantry-price-1", "name": "Tomato paste", "quantity": 6,
            "unit": "oz", "location": "pantry", "price": {"cents": 129}});
        let (status, paste) = post_item(&foods, input.clone()).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(
            paste["price"],
            json!({"id": paste["price"]["id"], "ingredientId": "tomato-paste", "cents": 129,
                "amount": 6.0, "unit": "oz", "observedOn": today, "deletedAt": null})
        );
        assert_eq!(post_item(&foods, input.clone()).await.1["id"], paste["id"]);
        let mut changed = input;
        changed["price"]["cents"] = json!(139);
        assert_eq!(post_item(&foods, changed).await.0, StatusCode::CONFLICT);
        for bad in [
            json!({"cents": 0}),
            json!({"cents": 100, "amount": 0}),
            json!({"cents": 100, "unit": " "}),
        ] {
            let (status, _) = post_item(
                &foods,
                json!({"requestId": "pantry-price-bad", "name": "Beans", "quantity": 1,
                    "unit": "can", "location": "pantry", "price": bad}),
            )
            .await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        }
        let (status, _) = post_item(
            &foods,
            json!({"requestId": "pantry-price-unkeyed", "name": "(optional)", "quantity": 1,
                "unit": "each", "location": "pantry", "price": {"cents": 100}}),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "no ingredient to price"
        );

        // Afterwards, once per item; a package size other than the stock.
        let (_, milk) = post_item(
            &foods,
            json!({"requestId": "pantry-price-2", "name": "Milk", "quantity": 0.5, "unit": "l",
                "location": "fridge"}),
        )
        .await;
        assert_eq!(milk["price"], Value::Null);
        let id = milk["id"].as_str().unwrap();
        let priced =
            json!({"requestId": "price-milk-1", "cents": 249, "amount": 1, "unit": "litre"});
        let (status, item) = price_item(&foods, id, priced.clone()).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(
            (
                &item["price"]["cents"],
                &item["price"]["amount"],
                &item["price"]["unit"]
            ),
            (&json!(249), &json!(1.0), &json!("l"))
        );
        assert_eq!(price_item(&foods, id, priced).await.0, StatusCode::OK);
        assert_eq!(
            price_item(
                &foods,
                id,
                json!({"requestId": "price-milk-1", "cents": 259})
            )
            .await
            .0,
            StatusCode::CONFLICT
        );
        assert_eq!(
            price_item(
                &foods,
                id,
                json!({"requestId": "price-milk-2", "cents": 259})
            )
            .await
            .0,
            StatusCode::CONFLICT,
            "one price per item"
        );
        assert_eq!(
            price_item(
                &foods,
                "nope",
                json!({"requestId": "price-nope-1", "cents": 1})
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );

        // Renaming moves the price to the new name's ingredient.
        let (status, renamed) =
            patch_item(&foods, id, json!({"version": 1, "name": "Whole milk"})).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(renamed["price"]["ingredientId"], "whole-milk");

        // Listed under /v1/prices, newest first; removing the item keeps the price.
        assert_eq!(
            remove(State(foods.clone()), Path(id.to_owned()))
                .await
                .unwrap(),
            StatusCode::NO_CONTENT
        );
        let listed = prices_listed(&foods, false).await;
        assert_eq!(
            listed
                .iter()
                .map(|p| (
                    p["ingredientName"].as_str().unwrap(),
                    p["origin"].as_str().unwrap(),
                    p["current"].as_bool().unwrap()
                ))
                .collect::<Vec<_>>(),
            [
                ("whole milk", "pantryItem", true),
                ("tomato paste", "pantryAdd", true)
            ]
        );
        assert_eq!(listed[0]["pantryItemName"], "Whole milk");

        // A mistaken price: soft delete, then restore.
        let price_id = listed[1]["id"].as_str().unwrap().to_owned();
        let db = foods.db().clone();
        assert_eq!(
            crate::prices::remove(State(db.clone()), Path(price_id.clone()))
                .await
                .unwrap(),
            StatusCode::NO_CONTENT
        );
        assert_eq!(prices_listed(&foods, false).await.len(), 1);
        let all = prices_listed(&foods, true).await;
        assert_eq!((all.len(), &all[1]["current"]), (2, &json!(false)));
        crate::prices::restore(State(db), Path(price_id))
            .await
            .unwrap();
        assert_eq!(prices_listed(&foods, false).await.len(), 2);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn a_deleted_price_can_be_replaced() {
        let (foods, _off, path) = setup("pantry-reprice", Answer::Missing);
        let (_, item) = post_item(
            &foods,
            json!({"requestId": "reprice-item", "name": "Milk", "quantity": 1, "unit": "l",
                "location": "fridge", "price": {"cents": 9249}}),
        )
        .await;
        let id = item["id"].as_str().unwrap();
        let db = foods.db().clone();
        let delete = async |price: &Value| {
            let price = price["id"].as_str().unwrap().to_owned();
            crate::prices::remove(State(db.clone()), Path(price)).await
        };
        let restore = async |price: &Value| {
            let price = price["id"].as_str().unwrap().to_owned();
            crate::prices::restore(State(db.clone()), Path(price)).await
        };
        let mistake = item["price"].clone();
        delete(&mistake).await.unwrap();

        let second = json!({"requestId": "reprice-second", "cents": 259});
        let (status, item) = price_item(&foods, id, second.clone()).await;
        assert_eq!(status, StatusCode::CREATED, "{item}");
        assert_eq!(
            (&item["price"]["cents"], &item["price"]["deletedAt"]),
            (&json!(259), &Value::Null)
        );
        // Sending it again adds nothing, and there is still only one at a time.
        assert_eq!(price_item(&foods, id, second).await.0, StatusCode::OK);
        let third = json!({"requestId": "reprice-third", "cents": 269});
        assert_eq!(
            price_item(&foods, id, third.clone()).await.0,
            StatusCode::CONFLICT
        );

        // The list shows the price that counts, and both stay in the history.
        assert_eq!(listed(&foods, false).await[0]["price"]["cents"], 259);
        assert_eq!(prices_listed(&foods, false).await.len(), 1);
        assert_eq!(prices_listed(&foods, true).await.len(), 2);

        // The mistake can't come back beside it, only instead of it.
        let (status, message) = restore(&mistake).await.unwrap_err();
        assert_eq!(status, StatusCode::CONFLICT, "{message}");
        delete(&item["price"]).await.unwrap();
        restore(&mistake).await.unwrap();
        delete(&mistake).await.unwrap();
        // Deleted twice, it can be priced a third time.
        assert_eq!(price_item(&foods, id, third).await.0, StatusCode::CREATED);
        let _ = std::fs::remove_file(path);
    }

    fn setup(name: &str, answer: Answer) -> (Foods, std::sync::Arc<Fake>, std::path::PathBuf) {
        let (db, path) = temp_db(name);
        let off = Fake::new(Source::OpenFoodFacts, answer);
        (Foods::new(db, vec![off.clone()]), off, path)
    }

    #[tokio::test]
    async fn scanned_items_are_prefilled_from_the_product() {
        let (foods, off, path) = setup(
            "pantry-scan",
            Answer::Found(fetched(Source::OpenFoodFacts, "Rolled oats")),
        );
        let input = json!({
            "requestId": "pantry-0001",
            "barcode": "(01)00036000291452(17)270615",
            "location": "pantry"
        });
        let (status, item) = post_item(&foods, input.clone()).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(item["name"], "Rolled oats");
        assert_eq!(item["quantity"], 400.0);
        assert_eq!(item["unit"], "g");
        assert_eq!(item["gtin"], "00036000291452");
        assert!(item["productId"].is_string());
        assert_eq!(item["expiresOn"], "2027-06-15", "from GS1 AI (17)");
        assert_eq!(item["version"], 1);

        let (status, retry) = post_item(&foods, input.clone()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(retry["id"], item["id"]);
        assert_eq!(off.calls(), 1, "a retry doesn't look the product up again");
        let mut changed = input;
        changed["location"] = json!("fridge");
        assert_eq!(post_item(&foods, changed).await.0, StatusCode::CONFLICT);

        // Typed values win over the product's.
        let (status, typed) = post_item(
            &foods,
            json!({"requestId": "pantry-0002", "barcode": "036000291452", "name": "Oats (open bag)",
                   "quantity": "0.25", "unit": "kg", "location": "pantry", "expiresOn": "2027-01-01"}),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(
            (
                &typed["name"],
                &typed["quantity"],
                &typed["unit"],
                &typed["expiresOn"]
            ),
            (
                &json!("Oats (open bag)"),
                &json!(0.25),
                &json!("kg"),
                &json!("2027-01-01")
            )
        );
        drop(foods);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn unknown_or_unreachable_barcodes_need_a_name() {
        let (foods, off, path) = setup("pantry-unknown", Answer::Missing);
        let scan =
            |id: &str| json!({"requestId": id, "barcode": "4006381333931", "location": "pantry"});
        let (status, _) = post_item(&foods, scan("pantry-0001")).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

        let mut named = scan("pantry-0002");
        named["name"] = json!("Mystery crackers");
        named["quantity"] = json!(1);
        named["unit"] = json!("box");
        let (status, item) = post_item(&foods, named).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(item["gtin"], "04006381333931");
        assert!(item["productId"].is_null());

        off.answer(Answer::Down);
        let (status, _) = post_item(
            &foods,
            json!({"requestId": "pantry-0003",
            "barcode": "96385074", "location": "pantry"}),
        )
        .await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);

        let (status, garlic) = post_item(
            &foods,
            json!({"requestId": "pantry-0004",
            "name": "Garlic", "quantity": 5, "unit": "Cloves", "location": "pantry"}),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert!(garlic["gtin"].is_null());
        assert_eq!(garlic["unit"], "clove");

        for bad in [
            json!({"requestId": "pantry-0005", "name": "Garlic", "location": "pantry"}),
            json!({"requestId": "pantry-0006", "name": "Garlic", "quantity": 1, "location": "pantry"}),
            json!({"requestId": "pantry-0007", "quantity": 1, "unit": "each", "location": "pantry"}),
            json!({"requestId": "pantry-0008", "name": "Eggs", "quantity": 6, "unit": "each",
                   "location": "fridge", "expiresOn": "2027-02-30"}),
            json!({"requestId": "short", "name": "Eggs", "quantity": 6, "unit": "each", "location": "fridge"}),
        ] {
            assert_eq!(
                post_item(&foods, bad).await.0,
                StatusCode::UNPROCESSABLE_ENTITY
            );
        }
        drop(foods);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn edits_need_the_current_version_and_use_converts_only_exact_units() {
        let (foods, _, path) = setup("pantry-edit", Answer::Missing);
        let (_, rice) = post_item(
            &foods,
            json!({"requestId": "pantry-0001", "name": "Rice",
            "quantity": 1, "unit": "kg", "location": "pantry", "expiresOn": "2027-03-01"}),
        )
        .await;
        let id = rice["id"].as_str().unwrap().to_owned();

        let edit = json!({"version": 1, "quantity": 900, "unit": "g", "expiresOn": null});
        let (status, edited) = patch_item(&foods, &id, edit.clone()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            (&edited["quantity"], &edited["unit"]),
            (&json!(900.0), &json!("g"))
        );
        assert!(edited["expiresOn"].is_null());
        assert_eq!(edited["version"], 2);
        let (status, retried) = patch_item(&foods, &id, edit).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "a repeated edit that already applied succeeds"
        );
        assert_eq!(retried["version"], 2);
        let (status, _) =
            patch_item(&foods, &id, json!({"version": 1, "location": "fridge"})).await;
        assert_eq!(status, StatusCode::CONFLICT);

        let used = json!({"requestId": "use-000001", "amount": 0.2, "unit": "kg"});
        let (status, after) = use_some(&foods, &id, used.clone()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(after["quantity"], 700.0);
        assert_eq!(after["version"], 3);
        let (_, again) = use_some(&foods, &id, used).await;
        assert_eq!(again["quantity"], 700.0, "a retry doesn't subtract twice");
        let (status, _) = use_some(
            &foods,
            &id,
            json!({"requestId": "use-000001", "amount": 0.3, "unit": "kg"}),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);

        let refused = consume(
            State(foods.clone()),
            Path(id.clone()),
            Json(
                serde_json::from_value(
                    json!({"requestId": "use-000002", "amount": 1, "unit": "cup"}),
                )
                .unwrap(),
            ),
        )
        .await
        .unwrap_err();
        assert_eq!(
            refused.0,
            StatusCode::UNPROCESSABLE_ENTITY,
            "cups of rice need a density"
        );
        assert!(refused.1.contains("tracked in g"));
        let (_, after) = use_some(
            &foods,
            &id,
            json!({"requestId": "use-000003", "amount": 2, "unit": "lb"}),
        )
        .await;
        assert_eq!(
            after["quantity"], 0.0,
            "using more than is left stops at zero"
        );

        let (status, _) = patch_item(&foods, "nope", json!({"version": 1, "quantity": 1})).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        drop(foods);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn removed_items_can_be_restored() {
        let (foods, _, path) = setup("pantry-remove", Answer::Missing);
        let (_, milk) = post_item(
            &foods,
            json!({"requestId": "pantry-0001", "name": "Milk",
            "quantity": 1, "unit": "l", "location": "fridge", "expiresOn": "2026-12-09"}),
        )
        .await;
        let (_, beans) = post_item(
            &foods,
            json!({"requestId": "pantry-0002", "name": "Black beans",
            "quantity": 2, "unit": "can", "location": "pantry"}),
        )
        .await;
        let id = milk["id"].as_str().unwrap().to_owned();
        let order: Vec<_> = listed(&foods, false)
            .await
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["name"].clone())
            .collect();
        assert_eq!(
            order,
            [json!("Milk"), json!("Black beans")],
            "soonest expiry first"
        );

        assert_eq!(
            remove(State(foods.clone()), Path(id.clone())).await,
            Ok(StatusCode::NO_CONTENT)
        );
        let visible = listed(&foods, false).await;
        assert_eq!(visible.as_array().unwrap().len(), 1);
        assert_eq!(visible[0]["id"], beans["id"]);
        let all = listed(&foods, true).await;
        assert!(
            all.as_array()
                .unwrap()
                .iter()
                .any(|item| item["id"] == milk["id"] && item["deletedAt"].is_string())
        );
        let (status, _) = patch_item(&foods, &id, json!({"version": 1, "quantity": 0.5})).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "restore before editing");
        let (status, _) = use_some(
            &foods,
            &id,
            json!({"requestId": "use-000001", "amount": 100, "unit": "ml"}),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        assert_eq!(
            restore(State(foods.clone()), Path(id.clone())).await,
            Ok(StatusCode::NO_CONTENT)
        );
        let (status, used) = use_some(
            &foods,
            &id,
            json!({"requestId": "use-000002", "amount": 250, "unit": "ml"}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(used["quantity"], 0.75);
        assert!(used["deletedAt"].is_null());
        assert_eq!(
            remove(State(foods.clone()), Path("nope".into()))
                .await
                .unwrap_err()
                .0,
            StatusCode::NOT_FOUND
        );
        drop(foods);
        let _ = std::fs::remove_file(path);
    }
}
