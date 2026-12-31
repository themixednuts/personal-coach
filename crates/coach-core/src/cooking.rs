use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recipe {
    pub id: String,
    pub name: String,
    pub servings: u8,
    pub minutes: u8,
    pub ingredients: Vec<Ingredient>,
    pub steps: Vec<Step>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ingredient {
    pub id: Option<String>,
    pub name: String,
    pub unit: String,
    pub needed: u32,
    pub in_pantry: u32,
    pub package: Option<Package>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Package {
    pub quantity: u32,
    pub price_cents: u32,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub phase: String,
    pub text: String,
    pub cue: Option<String>,
    pub minutes: Option<u8>,
    pub clip_id: Option<String>,
    pub guide: Option<StepGuide>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepGuide {
    pub title: String,
    pub checkpoint: String,
    pub ingredient_ids: Vec<String>,
    pub visual: Option<GuideImage>,
    pub parallel_step: Option<usize>,
}

#[derive(Deserialize, Serialize)]
pub struct GuideImage {
    pub src: String,
    pub alt: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IngredientNeed<'a> {
    pub name: &'a str,
    pub unit: &'a str,
    pub needed: u32,
    pub in_pantry: u32,
    pub short: u32,
    pub package_count: Option<u32>,
    pub price_cents: Option<u64>,
}

impl Ingredient {
    pub fn grocery_need(&self) -> IngredientNeed<'_> {
        let short = self.needed.saturating_sub(self.in_pantry);
        let (package_count, price_cents) = match &self.package {
            _ if short == 0 => (None, Some(0)),
            Some(package) if package.quantity > 0 => {
                let packages = short.div_ceil(package.quantity);
                (
                    Some(packages),
                    Some(u64::from(packages) * u64::from(package.price_cents)),
                )
            }
            _ => (None, None),
        };
        IngredientNeed {
            name: &self.name,
            unit: &self.unit,
            needed: self.needed,
            in_pantry: self.in_pantry,
            short,
            package_count,
            price_cents,
        }
    }
}

use crate::{
    food::Nutrients,
    nutrition::{FoodEntry, FoodSource, OfDish},
    suggest::NutritionBasis,
    units::Quantity,
};

/// How much of a recipe is made, against what it says. Only ingredient amounts follow it: times,
/// temperatures and pan sizes don't.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    milli: u32,
    servings: Option<u32>,
}

impl Scale {
    /// As it is stored. A recipe for `servings` made for a whole number of them is exact: 3 made
    /// for 4 is 4/3, not 1.333.
    pub fn new(milli: u32, servings: Option<u32>) -> Self {
        Self {
            milli,
            servings: servings.filter(|n| *n > 0),
        }
    }

    pub fn milli(self) -> u32 {
        self.milli
    }

    pub fn is_one(self) -> bool {
        self.milli == 1000
    }

    pub fn factor(self) -> f64 {
        let stored = f64::from(self.milli) / 1000.0;
        let Some(servings) = self.servings.map(f64::from) else {
            return stored;
        };
        let exact = (stored * servings).round() / servings;
        if (exact * 1000.0).round() == f64::from(self.milli) {
            exact
        } else {
            stored
        }
    }

    /// How many servings that makes. None when the recipe doesn't say what it serves.
    pub fn made(self) -> Option<f64> {
        let made = f64::from(self.servings?) * self.factor();
        Some((made * 100.0).round() / 100.0)
    }

    pub fn of(self, quantity: Quantity) -> Quantity {
        Quantity::from_f64(quantity.as_f64() * self.factor()).unwrap_or(quantity)
    }

    /// An amount as a cook would measure it: 8 tbsp is ½ cup. The recipe's own amounts stay as
    /// they are written.
    pub fn measure(
        self,
        quantity: Quantity,
        max: Option<Quantity>,
        unit: Option<&str>,
    ) -> Measured {
        let as_written = Measured {
            quantity: self.of(quantity),
            quantity_max: max.map(|max| self.of(max)),
            unit: unit.map(str::to_owned),
        };
        let spoons = [("cup", 48.0, 0.25), ("tbsp", 3.0, 1.0), ("tsp", 1.0, 0.0)];
        let one = |unit: &str| spoons.iter().find(|(name, ..)| *name == unit).map(|s| s.1);
        let Some(teaspoons) = unit.and_then(one).filter(|_| !self.is_one()) else {
            return as_written;
        };
        let clean = |amount: f64, parts: f64| {
            let parts = amount * parts;
            (parts - parts.round()).abs() < 0.02
        };
        for (name, size, least) in spoons {
            let into = |q: Quantity| q.as_f64() * self.factor() * teaspoons / size;
            let amounts = || std::iter::once(quantity).chain(max).map(into);
            let reads = |amount: f64| {
                amount >= least
                    && match name {
                        "cup" => clean(amount, 4.0) || clean(amount, 3.0),
                        "tbsp" => clean(amount, 2.0),
                        _ => true,
                    }
            };
            if amounts().all(reads)
                && let Some(quantity) = Quantity::from_f64(into(quantity))
            {
                return Measured {
                    quantity,
                    quantity_max: max.and_then(|max| Quantity::from_f64(into(max))),
                    unit: Some(name.to_owned()),
                };
            }
        }
        as_written
    }
}

/// An amount to weigh, measure or count out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Measured {
    pub quantity: Quantity,
    /// The upper end of a range.
    pub quantity_max: Option<Quantity>,
    pub unit: Option<String>,
}

/// One pantry item decremented during `POST /v1/cooking/recipes/{id}/complete`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PantryDeduction {
    pub position: u16,
    pub line: String,
    pub item_id: String,
    pub item_name: String,
    pub deducted: Quantity,
    pub unit: String,
    pub remaining: Quantity,
    /// Worked out with an average weight.
    #[serde(default)]
    pub approximate: bool,
    /// How the recipe's unit became the item's, when that took more than arithmetic.
    #[serde(default)]
    pub basis: Option<String>,
    /// The line gave a range ("2 to 3"); the lower amount was taken.
    #[serde(default)]
    pub low_end: bool,
}

/// A line that needed more than the pantry had.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PantryShort {
    pub position: u16,
    pub line: String,
    #[serde(default)]
    pub item: Option<String>,
    pub needed: Quantity,
    /// How much of it wasn't there, in the line's unit.
    pub short: Quantity,
    pub unit: String,
}

/// A batch the owner may want to look at.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PantryBatch {
    pub id: String,
    pub name: String,
    pub unit: String,
}

/// Why an ingredient line was not deducted from the pantry on cook completion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PantrySkipReason {
    Optional,
    Garnish,
    ToTaste,
    Staple,
    NoQuantity,
    NoMatchKey,
    NotInPantry,
    /// `batches` are of it, in a unit that can't be compared.
    UnitMismatch,
    /// `batches` are of it, with an unknown amount.
    AmountUnknown,
}

/// One ingredient line skipped during cook-completion pantry deduction, with its factual reason.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PantrySkip {
    pub position: u16,
    /// As the recipe has it, for the servings the recipe makes.
    pub line: String,
    #[serde(default)]
    pub item: Option<String>,
    /// How much of it this cook needed.
    #[serde(default)]
    pub needed: Option<Measured>,
    pub reason: PantrySkipReason,
    #[serde(default)]
    pub batches: Vec<PantryBatch>,
}

/// A timer of a cook under way. It runs until `ends_at`, or is paused with `left_seconds` to go.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CookTimer {
    pub id: String,
    pub label: String,
    pub seconds: u32,
    pub ends_at: Option<jiff::Timestamp>,
    pub left_seconds: Option<u32>,
}

/// Idempotent receipt stored and returned by `POST /v1/cooking/recipes/{id}/complete`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CookCompleteReceipt {
    /// The cook's.
    #[serde(default)]
    pub id: String,
    pub recipe_id: String,
    pub recipe_name: String,
    pub day: String,
    /// None for a dish nobody says the servings of: `food_log_entry` then has the share.
    pub servings_eaten: Option<f64>,
    /// How much was made, against what the recipe says.
    #[serde(default = "as_written")]
    pub scale: f64,
    /// How many servings that was. None when nobody says: it isn't guessed.
    #[serde(default)]
    pub servings_made: Option<f64>,
    pub food_logged: bool,
    pub food_log_entry: Option<FoodEntry>,
    pub food_skipped_reason: Option<String>,
    pub deduct_pantry: bool,
    pub pantry_deducted: Vec<PantryDeduction>,
    #[serde(default)]
    pub pantry_short: Vec<PantryShort>,
    pub pantry_skipped: Vec<PantrySkip>,
}

fn as_written() -> f64 {
    1.0
}

fn clip_utf16(text: &str, max_units: usize) -> String {
    let mut out = String::new();
    let mut units = 0usize;
    for ch in text.trim().chars() {
        let len = ch.len_utf16();
        if units + len > max_units {
            break;
        }
        out.push(ch);
        units += len;
    }
    out.trim_end().to_owned()
}

fn format_servings_label(servings_eaten: f64, serving_size: Option<&str>) -> String {
    let scaled = (servings_eaten * 100.0).round() / 100.0;
    let base = if (scaled - 1.0).abs() < 1e-6 {
        "1 serving".to_owned()
    } else if (scaled.fract()).abs() < 1e-6 {
        format!("{} servings", scaled as u32)
    } else {
        let mut s = format!("{scaled:.2}");
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
        format!("{s} servings")
    };
    if let Some(size) = serving_size.map(str::trim).filter(|s| !s.is_empty()) {
        let combined = format!("{base} ({size})");
        if combined.encode_utf16().count() <= 120 {
            return combined;
        }
    }
    clip_utf16(&base, 120)
}

fn scale_nutrient(value: Option<f64>, servings_eaten: f64) -> Option<u16> {
    let v = value.filter(|v| v.is_finite() && *v >= 0.0)?;
    let scaled = (v * servings_eaten).round();
    if !scaled.is_finite() || scaled < 0.0 {
        return None;
    }
    Some(scaled.min(f64::from(u16::MAX)) as u16)
}

fn source_of(basis: NutritionBasis) -> FoodSource {
    match basis {
        NutritionBasis::Computed | NutritionBasis::MyPlate => FoodSource::FoodDatabase,
        NutritionBasis::Page | NutritionBasis::Estimated => FoodSource::Estimate,
    }
}

/// Builds a `FoodEntry` from a recipe's effective per-serving nutrition
/// (`recipe_nutrition::effective`) scaled by `servings_eaten`. USDA-computed and MyPlate
/// values are logged as food-database values; a recipe page's as an estimate. Returns `None`
/// when none of calories, protein, carbs, or fat are known (never invents zero).
pub fn food_entry(
    recipe_name: &str,
    basis: NutritionBasis,
    per_serving: &Nutrients,
    serving_size: Option<&str>,
    servings_eaten: f64,
) -> Option<FoodEntry> {
    if !servings_eaten.is_finite() || servings_eaten <= 0.0 {
        return None;
    }
    let calories = scale_nutrient(per_serving.kcal, servings_eaten);
    let protein_g = scale_nutrient(per_serving.protein_g, servings_eaten);
    let carbs_g = scale_nutrient(per_serving.carbs_g, servings_eaten);
    let fat_g = scale_nutrient(per_serving.fat_g, servings_eaten);
    if calories.is_none() && protein_g.is_none() && carbs_g.is_none() && fat_g.is_none() {
        return None;
    }
    let name = clip_utf16(recipe_name, 120);
    if name.is_empty() {
        return None;
    }
    Some(FoodEntry {
        name,
        portion: format_servings_label(servings_eaten, serving_size),
        source: source_of(basis),
        calories,
        protein_g,
        carbs_g,
        fat_g,
        of_dish: None,
    })
}

/// The diary entry for a dish nobody says the servings of, from all of it. It has no numbers until
/// somebody says how much was eaten (`with_share`). `None` when nothing is known of the dish.
pub fn dish_entry(
    name: &str,
    basis: NutritionBasis,
    dish: &Nutrients,
    usual: Option<Quantity>,
) -> Option<FoodEntry> {
    let of = |value: Option<f64>| {
        let value = value.filter(|value| value.is_finite() && *value >= 0.0)?;
        Some(value.round() as u32)
    };
    let dish = OfDish {
        calories: of(dish.kcal),
        protein_g: of(dish.protein_g),
        carbs_g: of(dish.carbs_g),
        fat_g: of(dish.fat_g),
        share: None,
        usual,
    };
    let known = [dish.calories, dish.protein_g, dish.carbs_g, dish.fat_g];
    let name = clip_utf16(name, 120);
    (known.iter().any(Option::is_some) && !name.is_empty()).then(|| FoodEntry {
        name,
        portion: String::new(),
        source: source_of(basis),
        calories: None,
        protein_g: None,
        carbs_g: None,
        fat_g: None,
        of_dish: Some(dish),
    })
}

/// A share as it is kept, and exactly: a third is 1/3, not 0.333.
pub fn exact(share: Quantity) -> f64 {
    let kept = share.as_f64();
    let parts = (2..=12).flat_map(|of| (1..of).map(move |some| f64::from(some) / f64::from(of)));
    (parts.into_iter())
        .find(|part| (part - kept).abs() < 0.0006)
        .unwrap_or(kept)
}

/// "Half of it", "40% of it".
pub fn share_words(share: Quantity) -> String {
    let share = exact(share);
    let named = [
        (1.0, "All"),
        (3.0 / 4.0, "Three quarters"),
        (2.0 / 3.0, "Two thirds"),
        (1.0 / 2.0, "Half"),
        (1.0 / 3.0, "A third"),
        (1.0 / 4.0, "A quarter"),
    ];
    let words = named.iter().find(|(part, _)| (part - share).abs() < 1e-6);
    match words {
        Some((_, words)) => format!("{words} of it"),
        None => format!("{}% of it", (share * 100.0).round().max(1.0)),
    }
}

/// The same entry, now that the owner said how much of the dish they ate, or no longer says.
pub fn with_share(entry: &FoodEntry, share: Option<Quantity>) -> FoodEntry {
    let Some(dish) = &entry.of_dish else {
        return entry.clone();
    };
    let part = share.map(exact);
    let of = |value: Option<u32>| scale_nutrient(value.map(f64::from), part?);
    FoodEntry {
        portion: share.map_or_else(String::new, share_words),
        calories: of(dish.calories),
        protein_g: of(dish.protein_g),
        carbs_g: of(dish.carbs_g),
        fat_g: of(dish.fat_g),
        of_dish: Some(OfDish {
            share,
            ..dish.clone()
        }),
        ..entry.clone()
    }
}

/// One serving of the dish, once the owner says how many it made.
pub fn dish_serving(entry: &FoodEntry, feeds: f64) -> Option<FoodEntry> {
    let dish = entry.of_dish.as_ref()?;
    let of = |value: Option<u32>| scale_nutrient(value.map(f64::from), 1.0 / feeds);
    Some(FoodEntry {
        portion: format_servings_label(1.0, None),
        calories: of(dish.calories),
        protein_g: of(dish.protein_g),
        carbs_g: of(dish.carbs_g),
        fat_g: of(dish.fat_g),
        of_dish: None,
        ..entry.clone()
    })
}

/// The entry for one serving of a cook that made `made`, when it turns out to be `feeds` servings.
pub fn in_portions(one: &FoodEntry, made: f64, feeds: f64) -> FoodEntry {
    FoodEntry {
        portion: format_servings_label(1.0, None),
        ..servings_of(one, made / feeds)
    }
}

/// The diary entry for `servings` of a cooked meal, from its entry for one.
pub fn servings_of(one: &FoodEntry, servings: f64) -> FoodEntry {
    let size = one
        .portion
        .strip_prefix("1 serving")
        .map(|rest| rest.trim().trim_start_matches('(').trim_end_matches(')'));
    let scale = |value: Option<u16>| scale_nutrient(value.map(f64::from), servings);
    FoodEntry {
        name: one.name.clone(),
        portion: format_servings_label(servings, size),
        source: one.source.clone(),
        calories: scale(one.calories),
        protein_g: scale(one.protein_g),
        carbs_g: scale(one.carbs_g),
        fat_g: scale(one.fat_g),
        of_dish: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_share_of_a_dish_has_numbers_only_once_it_is_said() {
        let q = |n: f64| Quantity::from_f64(n).unwrap();
        let dish = Nutrients {
            kcal: Some(1900.0),
            protein_g: Some(120.0),
            ..Nutrients::default()
        };
        let asked = dish_entry("Pretend pan", NutritionBasis::Estimated, &dish, None).unwrap();
        assert_eq!((asked.calories, asked.protein_g), (None, None));
        let half = with_share(&asked, Some(q(0.5)));
        assert_eq!((half.calories, half.protein_g), (Some(950), Some(60)));
        assert_eq!((half.portion.as_str(), half.carbs_g), ("Half of it", None));
        let third = with_share(&half, Some(q(1.0 / 3.0)));
        assert_eq!(
            (third.calories, third.portion.as_str()),
            (Some(633), "A third of it")
        );
        assert_eq!(with_share(&third, Some(q(0.4))).portion, "40% of it");
        assert_eq!(with_share(&third, None), asked);
        assert_eq!(dish_serving(&third, 4.0).unwrap().calories, Some(475));
        assert!(
            dish_entry(
                "Nothing",
                NutritionBasis::Estimated,
                &Nutrients::default(),
                None
            )
            .is_none()
        );
    }

    #[test]
    fn a_scale_is_exact_for_whole_servings() {
        let q = |n: f64| Quantity::from_f64(n).unwrap();
        // 3 servings made for 4: 600 g is 800 g, not 799.8.
        assert_eq!(Scale::new(1333, Some(3)).of(q(600.0)), q(800.0));
        assert_eq!(Scale::new(1333, Some(3)).made(), Some(4.0));
        assert_eq!(Scale::new(1500, None).of(q(3.0)), q(4.5));
        assert_eq!(Scale::new(1500, None).made(), None);
        assert_eq!(Scale::new(1000, Some(4)).made(), Some(4.0));
    }

    #[test]
    fn a_scaled_amount_is_one_a_spoon_or_a_cup_can_measure() {
        let read = |scale: u32, amount: f64, unit: &str| {
            let read = Scale::new(scale, None).measure(
                Quantity::from_f64(amount).unwrap(),
                None,
                Some(unit),
            );
            format!("{} {}", read.quantity, read.unit.unwrap())
        };
        assert_eq!(read(2000, 2.0, "tbsp"), "0.25 cup");
        assert_eq!(read(4000, 2.0, "tbsp"), "0.5 cup");
        assert_eq!(read(500, 1.0, "tbsp"), "1.5 tsp");
        assert_eq!(read(3000, 1.0, "tsp"), "1 tbsp");
        assert_eq!(read(4000, 1.0, "tsp"), "4 tsp");
        assert_eq!(read(500, 0.25, "cup"), "2 tbsp");
        assert_eq!(read(2000, 250.0, "ml"), "500 ml");
        assert_eq!(read(2000, 1.0, "can"), "2 can");
        // The recipe's own amount isn't rewritten.
        assert_eq!(read(1000, 4.0, "tbsp"), "4 tbsp");
    }

    #[test]
    fn servings_of_a_meal_scale_what_is_known() {
        let one = FoodEntry {
            name: "Soup".to_owned(),
            portion: "1 serving (1 bowl)".to_owned(),
            source: FoodSource::Estimate,
            calories: Some(260),
            protein_g: Some(15),
            carbs_g: None,
            fat_g: Some(3),
            of_dish: None,
        };
        let two = servings_of(&one, 2.0);
        assert_eq!(two.portion, "2 servings (1 bowl)");
        assert_eq!((two.calories, two.carbs_g), (Some(520), None));
        let half = servings_of(&one, 0.5);
        assert_eq!(
            (half.portion.as_str(), half.calories),
            ("0.5 servings (1 bowl)", Some(130))
        );
    }

    #[test]
    fn estimate_buys_whole_packages_only_for_the_amount_missing() {
        let mut eggs = Ingredient {
            id: None,
            name: "Eggs".to_owned(),
            unit: "whole".to_owned(),
            needed: 4,
            in_pantry: 2,
            package: Some(Package {
                quantity: 12,
                price_cents: 459,
            }),
        };
        let need = eggs.grocery_need();
        assert_eq!(
            (need.short, need.package_count, need.price_cents),
            (2, Some(1), Some(459))
        );

        eggs.package = None;
        assert_eq!(eggs.grocery_need().price_cents, None);
        eggs.in_pantry = 6;
        assert_eq!(eggs.grocery_need().price_cents, Some(0));
    }

    #[test]
    fn food_entries_scale_known_values_and_leave_unknown_as_none() {
        let empty = Nutrients::default();
        assert!(food_entry("Mystery Stew", NutritionBasis::Page, &empty, None, 1.0).is_none());

        let partial = Nutrients {
            kcal: Some(320.0),
            protein_g: Some(24.4),
            carbs_g: None,
            fat_g: Some(8.2),
            ..Nutrients::default()
        };
        let entry = food_entry(
            "Black Bean Soup",
            NutritionBasis::MyPlate,
            &partial,
            Some("1 cup"),
            1.5,
        )
        .unwrap();
        assert_eq!(entry.name, "Black Bean Soup");
        assert_eq!(entry.portion, "1.5 servings (1 cup)");
        assert!(matches!(entry.source, FoodSource::FoodDatabase));
        assert_eq!(entry.calories, Some(480));
        assert_eq!(entry.protein_g, Some(37));
        assert_eq!(entry.carbs_g, None);
        assert_eq!(entry.fat_g, Some(12));

        let computed = food_entry("Rice", NutritionBasis::Computed, &partial, None, 1.0).unwrap();
        assert!(matches!(computed.source, FoodSource::FoodDatabase));
        let page = food_entry("Rice", NutritionBasis::Page, &partial, None, 1.0).unwrap();
        assert!(matches!(page.source, FoodSource::Estimate));
    }
}
