//! The kitchen's batches as recipes see them: what is in them, what one of their units holds,
//! and the USDA portions of the food they are.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use coach_core::foods;
use coach_core::groceries::FoodWeights;
use coach_core::kitchen::{Size, SizeSource, Stock, Weights};
use coach_core::packages;
use coach_core::suggest::{Pantry, compact_key, match_key};
use coach_core::units::{Quantity, canonical_unit};
use drizzle::core::expr::{and, in_array, is_null};

use crate::ingredients::IN_CHUNK;
use crate::recipes::nutrition;
use crate::storage::{
    DbResult, Schema, SelectCanonicalIngredient, SelectFoodProduct, SelectPantryItem, Tx,
};

/// Units that a package label's size is the size of. "each" isn't one: eggs are counted each,
/// and their label is the whole carton's.
pub const PACKAGES: &[&str] = &[
    "can", "jar", "tin", "package", "packet", "bag", "box", "carton", "bottle",
];

/// Every product, to find an item's.
pub struct Products {
    by_id: HashMap<String, SelectFoodProduct>,
    id_by_gtin: HashMap<String, String>,
}

impl Products {
    pub fn load(tx: &Tx<'_>, s: Schema) -> DbResult<Self> {
        let rows: Vec<SelectFoodProduct> = tx.select(()).from(s.food_product).all()?;
        Ok(Self {
            id_by_gtin: rows
                .iter()
                .filter_map(|row| Some((row.gtin.clone()?, row.id.clone())))
                .collect(),
            by_id: rows.into_iter().map(|row| (row.id.clone(), row)).collect(),
        })
    }

    /// By product id, else by barcode.
    pub fn of(&self, item: &SelectPantryItem) -> Option<&SelectFoodProduct> {
        let id = item.product_id.as_ref().or_else(|| {
            item.gtin
                .as_ref()
                .and_then(|gtin| self.id_by_gtin.get(gtin))
        })?;
        self.by_id.get(id)
    }
}

/// What one of an item's units holds: what the owner entered, else the package label.
pub fn size(item: &SelectPantryItem, product: Option<&SelectFoodProduct>) -> Option<Size> {
    let owner = item
        .each_milli
        .and_then(Quantity::from_milli)
        .zip(item.each_unit.clone());
    if let Some((amount, unit)) = owner {
        // The shopping list fills in what such a package usually holds.
        let usual = match_key(&item.name, None)
            .and_then(|key| packages::known(&compact_key(&key), &item.unit, amount, &unit));
        return Some(Size {
            amount,
            unit,
            source: usual.map_or(SizeSource::Owner, |one| SizeSource::Usual {
                source: one.source,
                about: one.about,
            }),
        });
    }
    if !PACKAGES.contains(&item.unit.as_str()) {
        return None;
    }
    let label = product?.payload.package_size.as_ref()?;
    Some(Size {
        amount: Quantity::from_f64(label.amount?).filter(|amount| !amount.is_zero())?,
        unit: canonical_unit(label.unit.as_deref()?)?,
        source: SizeSource::Label,
    })
}

/// These items as batches, without the empty ones and those whose name says no food.
pub fn of(tx: &Tx<'_>, s: Schema, items: Vec<SelectPantryItem>) -> DbResult<Vec<Stock>> {
    let products = Products::load(tx, s)?;
    let mut stocks: Vec<Stock> = items
        .into_iter()
        .filter_map(|item| {
            let product = products.of(&item);
            let brand = product.and_then(|product| product.payload.brand.as_deref());
            let quantity = item.quantity_milli.and_then(Quantity::from_milli);
            let stock = Stock::new(&item.name, brand, quantity, &item.unit)?;
            Some(Stock {
                size: size(&item, product),
                approximate: item.approximate,
                id: item.id,
                opened_on: item.opened_on,
                expires_on: item.expires_on,
                added_at: item.added_at,
                ..stock
            })
        })
        .collect();
    let weights = weights(tx, s, &stocks)?;
    for stock in &mut stocks {
        stock.weights = weights.get(&compact_key(&stock.key)).cloned();
    }
    Ok(stocks)
}

/// The USDA portions of the foods these batches are, by compact key.
fn weights(tx: &Tx<'_>, s: Schema, stocks: &[Stock]) -> DbResult<FoodWeights> {
    let keys = stocks.iter().map(|s| compact_key(&s.key)).collect();
    food_weights(tx, s, keys)
}

/// The USDA portions of these foods, by compact key.
pub fn food_weights(tx: &Tx<'_>, s: Schema, keys: Vec<String>) -> DbResult<FoodWeights> {
    // An ingredient keeps the name it was first seen by.
    let mut keys: Vec<String> = keys.iter().flat_map(|key| foods::names_of(key)).collect();
    keys.sort_unstable();
    keys.dedup();
    let mut rows: Vec<SelectCanonicalIngredient> = Vec::new();
    for chunk in keys.chunks(IN_CHUNK) {
        rows.extend(
            tx.select(())
                .from(s.canonical_ingredient)
                .r#where(in_array(
                    s.canonical_ingredient.compact_key,
                    chunk.iter().map(String::as_str),
                ))
                .all::<SelectCanonicalIngredient, _, _>()?,
        );
    }
    let ids: HashSet<String> = rows.iter().map(|row| row.id.clone()).collect();
    let foods = nutrition::load_foods(tx, s, &ids)?;
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let portions = foods.food(&row.id)?.portions.clone();
            let weights = Weights {
                key: row.name_key,
                portions,
            };
            Some((compact_key(&row.compact_key), Arc::new(weights)))
        })
        .collect())
}

/// Everything a recipe may use: what is in the kitchen, except cooked meals.
pub fn pantry(tx: &Tx<'_>, s: Schema) -> DbResult<Pantry> {
    Ok(Pantry::new(kitchen(tx, s)?))
}

pub fn kitchen(tx: &Tx<'_>, s: Schema) -> DbResult<Vec<Stock>> {
    let items: Vec<SelectPantryItem> = tx
        .select(())
        .from(s.pantry_item)
        .r#where(and(
            is_null(s.pantry_item.deleted_at),
            is_null(s.pantry_item.cook_id),
        ))
        .all()?;
    of(tx, s, items)
}
