//! Recipe nutrition computed from USDA FoodData Central foods. Every line is either counted
//! (its ingredient links to an FDC food and its grams are known), missing (with the reason),
//! or not counted (to-taste, optional and garnish lines with no amount). A missing line never
//! counts as zero: a nutrient's total is known only when nothing is missing, and otherwise
//! the counted part is returned as a lower bound ("at least").
//!
//! Grams come only from mass units, a mass size stated on the line ("1 (15 oz) can"), or an
//! FDC household portion that the line's unit and words settle without choice
//! ([`grams`]). Mass, volume and counts are never converted any other way.

use serde::Serialize;

use crate::{
    fdc::PortionKind,
    food::Nutrients,
    ingredient_line::IngredientUsage,
    recipe::{DeclaredNutrition, DeclaredNutritionBasis},
    recipe_identity::fold_text,
    suggest::NutritionBasis,
    units::{Dimension, Quantity, base_factor, canonical_unit},
};

pub(crate) const CONTAINERS: &[&str] = &[
    "can", "jar", "tin", "package", "packet", "bag", "box", "carton", "bottle",
];
const SIZE_WORDS: &[&str] = &["small", "medium", "large", "jumbo"];
const GENERIC_COUNTS: &[&str] = &["each", "piece", "whole", "fruit", "item"];
/// Volume portions agreeing within 2 % on grams per millilitre are the same density.
const AGREEMENT: f64 = 0.02;

/// One FDC household portion of the linked food, read by `fdc::portion_measure`.
#[derive(Clone, Debug, PartialEq)]
pub struct Portion {
    pub kind: PortionKind,
    pub unit: Option<String>,
    pub descriptor: Option<String>,
    /// `gram_weight / amount`.
    pub grams_per_unit: f64,
    pub sequence: i64,
}

/// The FDC food an ingredient links to.
#[derive(Clone, Debug, PartialEq)]
pub struct Food {
    pub fdc_id: i64,
    pub description: String,
    pub per_100g: Nutrients,
    pub portions: Vec<Portion>,
}

/// One recipe line, with its canonical ingredient when it has one.
#[derive(Clone, Debug)]
pub struct Line {
    pub position: u16,
    pub line: String,
    pub quantity: Option<Quantity>,
    pub quantity_max: Option<Quantity>,
    pub unit: Option<String>,
    pub usage: IngredientUsage,
    pub ingredient_id: Option<String>,
    /// The canonical ingredient's key ("chicken thigh").
    pub ingredient_key: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MissingReason {
    /// The line has no ingredient name the coach can key.
    NoIngredientMatch,
    /// Its ingredient isn't linked to a USDA food yet.
    NoFdcFood,
    /// No amount ("Salt", "Oil for frying").
    NoQuantity,
    /// The unit needs a weight the USDA food doesn't give ("1 bunch").
    UnitNeedsWeight,
    /// Several USDA portions fit and they disagree ("1 onion": small, medium or large).
    AmbiguousPortion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ExcludedReason {
    ToTaste,
    Optional,
    Garnish,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CountedLine {
    pub position: u16,
    pub line: String,
    pub ingredient_id: String,
    pub fdc_id: i64,
    pub food: String,
    pub grams: f64,
    /// The line gave a range ("2–3 tbsp"); the lower amount is counted.
    pub used_lower: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MissingLine {
    pub position: u16,
    pub line: String,
    pub ingredient_id: Option<String>,
    pub reason: MissingReason,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExcludedLine {
    pub position: u16,
    pub line: String,
    pub reason: ExcludedReason,
}

/// Whole-recipe nutrition from FDC.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecipeNutrition {
    /// Known totals only: a nutrient is set when at least one line is counted, no line is
    /// missing, and every counted food reports it.
    pub total: Nutrients,
    /// For each nutrient that isn't known but has counted parts: their sum, a true lower
    /// bound because no nutrient is negative.
    pub at_least: Nutrients,
    pub counted: Vec<CountedLine>,
    pub missing: Vec<MissingLine>,
    pub not_counted: Vec<ExcludedLine>,
}

fn nutrient_slots(n: &mut Nutrients) -> [&mut Option<f64>; 8] {
    [
        &mut n.kcal,
        &mut n.protein_g,
        &mut n.carbs_g,
        &mut n.fat_g,
        &mut n.fiber_g,
        &mut n.sugar_g,
        &mut n.sodium_mg,
        &mut n.saturated_fat_g,
    ]
}

fn nutrient_values(n: &Nutrients) -> [Option<f64>; 8] {
    [
        n.kcal,
        n.protein_g,
        n.carbs_g,
        n.fat_g,
        n.fiber_g,
        n.sugar_g,
        n.sodium_mg,
        n.saturated_fat_g,
    ]
}

fn map_nutrients(n: &Nutrients, f: impl Fn(f64) -> f64) -> Nutrients {
    let mut out = n.clone();
    for slot in nutrient_slots(&mut out) {
        *slot = slot.map(&f);
    }
    out
}

fn is_empty(n: &Nutrients) -> bool {
    nutrient_values(n).iter().all(Option::is_none)
}

/// kcal and mg to whole numbers; grams to one decimal under 10 g and whole above.
pub fn rounded(n: &Nutrients) -> Nutrients {
    let grams = |v: f64| {
        if v < 10.0 {
            (v * 10.0).round() / 10.0
        } else {
            v.round()
        }
    };
    Nutrients {
        kcal: n.kcal.map(f64::round),
        protein_g: n.protein_g.map(grams),
        carbs_g: n.carbs_g.map(grams),
        fat_g: n.fat_g.map(grams),
        fiber_g: n.fiber_g.map(grams),
        sugar_g: n.sugar_g.map(grams),
        sodium_mg: n.sodium_mg.map(f64::round),
        saturated_fat_g: n.saturated_fat_g.map(grams),
    }
}

impl RecipeNutrition {
    /// kcal, protein, carbs and fat are all known.
    pub fn macros_known(&self) -> bool {
        let t = &self.total;
        t.kcal.is_some() && t.protein_g.is_some() && t.carbs_g.is_some() && t.fat_g.is_some()
    }

    /// Known totals divided by servings; `None` when servings are unknown.
    pub fn per_serving(&self, servings: Option<u32>) -> Option<Nutrients> {
        let servings = f64::from(servings.filter(|s| *s > 0)?);
        Some(map_nutrients(&self.total, |v| v / servings))
    }

    pub fn at_least_per_serving(&self, servings: Option<u32>) -> Option<Nutrients> {
        let servings = f64::from(servings.filter(|s| *s > 0)?);
        Some(map_nutrients(&self.at_least, |v| v / servings))
    }
}

fn agree(a: f64, b: f64) -> bool {
    (a - b).abs() <= AGREEMENT * a.max(b)
}

fn words(text: &str) -> Vec<String> {
    fold_text(text)
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| w.len() > 2)
        .map(str::to_owned)
        .collect()
}

/// A size stated in parentheses on the line, as an amount of a mass or volume unit:
/// "1 (15 oz) can beans", "1 can (10.75 ounces) soup".
pub(crate) fn stated_size(line: &str) -> Option<(f64, String)> {
    let mut rest = line;
    while let Some(open) = rest.find('(') {
        let after = &rest[open + 1..];
        let close = after.find(')')?;
        // "(19 oz, drained)" is 19 oz.
        let inside = after[..close].split(',').next().unwrap_or_default().trim();
        let number_end = inside
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(inside.len());
        if let Ok(amount) = inside[..number_end].parse::<f64>()
            && amount > 0.0
            && let Some(unit) = canonical_unit(inside[number_end..].trim().trim_end_matches('.'))
            && base_factor(&unit).is_some()
        {
            return Some((amount, unit));
        }
        rest = &after[close + 1..];
    }
    None
}

/// The one grams-per-unit value a set of portions agrees on, or why there isn't one.
fn settle(portions: &[&Portion]) -> Result<f64, MissingReason> {
    let first = portions.first().ok_or(MissingReason::UnitNeedsWeight)?;
    if portions
        .iter()
        .all(|p| agree(p.grams_per_unit, first.grams_per_unit))
    {
        Ok(first.grams_per_unit)
    } else {
        Err(MissingReason::AmbiguousPortion)
    }
}

/// `amount` of the volume `unit`. Among the food's volume portions (those whose description
/// shares a word with the line, else all of them): portions in the line's own unit decide
/// when they agree with each other ("1 tbsp" uses USDA's tbsp weight); otherwise every
/// portion must agree on density within 2 %.
fn volume_grams(
    amount: f64,
    unit: &str,
    portions: &[Portion],
    line_words: &[String],
) -> Result<f64, MissingReason> {
    let ml = amount * base_factor(unit).map_or(1.0, |(_, factor)| factor);
    // Grams per millilitre for each volume portion, lowest sequence first.
    let mut volume: Vec<(&Portion, f64)> = portions
        .iter()
        .filter(|p| p.kind == PortionKind::Volume)
        .filter_map(|p| {
            let (dimension, ml_per_unit) = base_factor(p.unit.as_deref()?)?;
            (dimension == Dimension::Volume).then(|| (p, p.grams_per_unit / ml_per_unit))
        })
        .collect();
    volume.sort_by_key(|(p, _)| p.sequence);
    if volume.is_empty() {
        return Err(MissingReason::UnitNeedsWeight);
    }
    let described: Vec<(&Portion, f64)> = volume
        .iter()
        .copied()
        .filter(|(p, _)| {
            p.descriptor
                .as_deref()
                .is_some_and(|d| words(d).iter().any(|w| line_words.contains(w)))
        })
        .collect();
    let pool = if described.is_empty() {
        volume
    } else {
        described
    };
    let same_unit: Vec<&Portion> = pool
        .iter()
        .map(|(p, _)| *p)
        .filter(|p| p.unit.as_deref() == Some(unit))
        .collect();
    if let Ok(per_unit) = settle(&same_unit) {
        return Ok(amount * per_unit);
    }
    let first = pool[0].1;
    if pool.iter().all(|(_, density)| agree(*density, first)) {
        Ok(ml * first)
    } else {
        Err(MissingReason::AmbiguousPortion)
    }
}

/// Grams for one line of `quantity` (the lower amount of a range), in this order:
/// 1. a mass unit converts exactly;
/// 2. a container or bare count with a size in parentheses uses that size (mass exactly,
///    volume through step 3);
/// 3. a volume unit uses the food's volume portions: the ones whose description shares a
///    word with the line, else all of them, and only if they agree within 2 % on density;
/// 4. a count uses portions in the same unit; with no unit, portions named by a size word on
///    the line (small, medium, large), else by the ingredient's last word ("onion", "egg")
///    or a generic count (each, piece, whole, fruit, item); they must agree within 2 %.
///
/// Anything else is unknown: the reason says what the owner could settle.
pub fn grams(
    quantity: Quantity,
    unit: Option<&str>,
    line: &str,
    ingredient_key: &str,
    portions: &[Portion],
) -> Result<f64, MissingReason> {
    let amount = quantity.as_f64();
    let unit = unit.and_then(canonical_unit);
    let line_words = words(line);
    if let Some(unit) = unit.as_deref()
        && let Some((dimension, factor)) = base_factor(unit)
    {
        return match dimension {
            Dimension::Mass => Ok(amount * factor),
            Dimension::Volume => volume_grams(amount, unit, portions, &line_words),
        };
    }
    if unit.as_deref().is_none_or(|u| CONTAINERS.contains(&u))
        && let Some((size, size_unit)) = stated_size(line)
        && let Some((dimension, factor)) = base_factor(&size_unit)
    {
        return match dimension {
            Dimension::Mass => Ok(amount * size * factor),
            Dimension::Volume => volume_grams(amount * size, &size_unit, portions, &line_words),
        };
    }
    let counts: Vec<&Portion> = portions
        .iter()
        .filter(|p| p.kind == PortionKind::Count && p.unit.is_some())
        .collect();
    let named = |names: &[&str]| -> Vec<&Portion> {
        counts
            .iter()
            .copied()
            .filter(|p| p.unit.as_deref().is_some_and(|u| names.contains(&u)))
            .collect()
    };
    let chosen = match unit.as_deref() {
        Some(unit) if unit != "each" => named(&[unit]),
        _ => {
            let sizes: Vec<&str> = SIZE_WORDS
                .iter()
                .copied()
                .filter(|size| line_words.iter().any(|w| w == size))
                .collect();
            if sizes.is_empty() {
                let last = ingredient_key.split_whitespace().last().unwrap_or_default();
                let mut names = vec![last];
                names.extend_from_slice(GENERIC_COUNTS);
                let found = named(&names);
                if found.is_empty() && !named(SIZE_WORDS).is_empty() {
                    return Err(MissingReason::AmbiguousPortion);
                }
                found
            } else {
                named(&sizes)
            }
        }
    };
    settle(&chosen).map(|per_unit| amount * per_unit)
}

fn excluded(usage: IngredientUsage) -> Option<ExcludedReason> {
    match usage {
        IngredientUsage::ToTaste => Some(ExcludedReason::ToTaste),
        IngredientUsage::Optional => Some(ExcludedReason::Optional),
        IngredientUsage::Garnish => Some(ExcludedReason::Garnish),
        IngredientUsage::Needed => None,
    }
}

/// Computes a recipe's nutrition. `food_for` returns the FDC food linked to an ingredient id.
pub fn compute<'f>(lines: &[Line], food_for: impl Fn(&str) -> Option<&'f Food>) -> RecipeNutrition {
    let mut out = RecipeNutrition::default();
    let mut sums = Nutrients::default();
    // Per nutrient: whether a counted food lacked it.
    let mut lacking = [false; 8];
    for line in lines {
        if line.quantity.is_none()
            && let Some(reason) = excluded(line.usage)
        {
            out.not_counted.push(ExcludedLine {
                position: line.position,
                line: line.line.clone(),
                reason,
            });
            continue;
        }
        let missing = |reason| MissingLine {
            position: line.position,
            line: line.line.clone(),
            ingredient_id: line.ingredient_id.clone(),
            reason,
        };
        let (Some(id), Some(key)) = (
            line.ingredient_id.as_deref(),
            line.ingredient_key.as_deref(),
        ) else {
            out.missing.push(missing(MissingReason::NoIngredientMatch));
            continue;
        };
        let Some(food) = food_for(id) else {
            out.missing.push(missing(MissingReason::NoFdcFood));
            continue;
        };
        let Some(quantity) = line.quantity else {
            out.missing.push(missing(MissingReason::NoQuantity));
            continue;
        };
        let grams = match grams(
            quantity,
            line.unit.as_deref(),
            &line.line,
            key,
            &food.portions,
        ) {
            Ok(grams) => grams,
            Err(reason) => {
                out.missing.push(missing(reason));
                continue;
            }
        };
        let values = nutrient_values(&food.per_100g);
        for ((slot, value), lacks) in nutrient_slots(&mut sums)
            .into_iter()
            .zip(values)
            .zip(lacking.iter_mut())
        {
            match value {
                Some(per_100g) => *slot = Some(slot.unwrap_or(0.0) + grams * per_100g / 100.0),
                None => *lacks = true,
            }
        }
        out.counted.push(CountedLine {
            position: line.position,
            line: line.line.clone(),
            ingredient_id: id.to_owned(),
            fdc_id: food.fdc_id,
            food: food.description.clone(),
            grams: (grams * 10.0).round() / 10.0,
            used_lower: line.quantity_max.is_some(),
        });
    }
    let complete = out.missing.is_empty() && !out.counted.is_empty();
    let sum_values = nutrient_values(&sums);
    for (((total, at_least), sum), lacks) in nutrient_slots(&mut out.total)
        .into_iter()
        .zip(nutrient_slots(&mut out.at_least))
        .zip(sum_values)
        .zip(lacking)
    {
        if complete && !lacks {
            *total = sum;
        } else {
            *at_least = sum;
        }
    }
    out
}

/// The nutrition a recipe shows, logs and ranks on: one basis supplies every value.
#[derive(Clone, Debug, PartialEq)]
pub struct Effective {
    pub basis: NutritionBasis,
    /// Per serving; `None` when servings are unknown (computed) or nothing is known.
    pub per_serving: Option<Nutrients>,
}

pub fn basis_label(basis: NutritionBasis) -> &'static str {
    match basis {
        NutritionBasis::Computed => "Computed from USDA FoodData Central",
        NutritionBasis::Estimated => {
            "Worked out from USDA FoodData Central, within a third for 9 of 10 recipes checked"
        }
        NutritionBasis::MyPlate => "From MyPlate Kitchen (USDA)",
        NutritionBasis::Page => "From the recipe page",
    }
}

fn declared_basis(declared: &DeclaredNutrition) -> NutritionBasis {
    match declared.basis {
        DeclaredNutritionBasis::Page => NutritionBasis::Page,
        DeclaredNutritionBasis::MyPlate => NutritionBasis::MyPlate,
    }
}

/// The effective basis: computed when its four macros are known and servings are set; else
/// the declared basis (MyPlate or the recipe page) when it states calories; else computed
/// (partial, possibly with nothing known). Values are never mixed across bases.
pub fn effective(
    computed: &RecipeNutrition,
    servings: Option<u32>,
    declared: Option<&DeclaredNutrition>,
) -> Option<Effective> {
    if computed.macros_known()
        && let Some(per_serving) = computed.per_serving(servings)
    {
        return Some(Effective {
            basis: NutritionBasis::Computed,
            per_serving: Some(per_serving),
        });
    }
    if let Some(declared) = declared.filter(|d| d.per_serving.kcal.is_some()) {
        return Some(Effective {
            basis: declared_basis(declared),
            per_serving: Some(declared.per_serving.clone()),
        });
    }
    if computed.counted.is_empty() && computed.missing.is_empty() {
        return None;
    }
    Some(Effective {
        basis: NutritionBasis::Computed,
        per_serving: computed.per_serving(servings).filter(|n| !is_empty(n)),
    })
}

/// The API view of a recipe's nutrition.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NutritionView {
    /// The effective basis (`computed`, `page`, `myPlate`), or null when nothing is known.
    pub basis: Option<NutritionBasis>,
    pub label: Option<&'static str>,
    /// Effective servings (the owner's, else the source's); null when not set.
    pub servings: Option<u32>,
    /// Effective per-serving values, rounded; null when servings are unknown or nothing is
    /// known. Nutrients the basis doesn't know are null.
    pub per_serving: Option<Nutrients>,
    /// One line about the other basis when the effective one is different and states
    /// calories: "Recipe page says 480 kcal per serving."
    pub other_basis_note: Option<String>,
    pub computed: ComputedView,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComputedView {
    /// Whole-recipe known totals, rounded.
    pub whole_recipe: Nutrients,
    /// Known totals per serving, rounded; null when servings are unknown.
    pub per_serving: Option<Nutrients>,
    /// Lower bounds ("At least 420 kcal") for nutrients with counted parts that aren't known.
    pub at_least_whole_recipe: Nutrients,
    pub at_least_per_serving: Option<Nutrients>,
    pub counted: Vec<CountedLine>,
    pub missing: Vec<MissingLine>,
    pub not_counted: Vec<ExcludedLine>,
}

pub fn view(
    computed: &RecipeNutrition,
    servings: Option<u32>,
    declared: Option<&DeclaredNutrition>,
) -> NutritionView {
    let effective = effective(computed, servings, declared);
    let basis = effective.as_ref().map(|e| e.basis);
    let other_basis_note = match (basis, declared) {
        (Some(NutritionBasis::Computed), Some(declared)) => declared.per_serving.kcal.map(|kcal| {
            let source = match declared.basis {
                DeclaredNutritionBasis::Page => "Recipe page",
                DeclaredNutritionBasis::MyPlate => "MyPlate Kitchen",
            };
            format!("{source} says {} kcal per serving.", kcal.round())
        }),
        (Some(NutritionBasis::Page | NutritionBasis::MyPlate), _)
            if computed.macros_known() && servings.is_none() =>
        {
            Some(
                "USDA totals are known for the whole recipe; set servings to see them per serving."
                    .to_owned(),
            )
        }
        _ => None,
    };
    NutritionView {
        label: basis.map(basis_label),
        basis,
        servings,
        per_serving: effective.and_then(|e| e.per_serving).map(|n| rounded(&n)),
        other_basis_note,
        computed: ComputedView {
            whole_recipe: rounded(&computed.total),
            per_serving: computed.per_serving(servings).map(|n| rounded(&n)),
            at_least_whole_recipe: rounded(&computed.at_least),
            at_least_per_serving: computed.at_least_per_serving(servings).map(|n| rounded(&n)),
            counted: computed.counted.clone(),
            missing: computed.missing.clone(),
            not_counted: computed.not_counted.clone(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(value: f64) -> Quantity {
        Quantity::from_f64(value).unwrap()
    }

    fn portion(kind: PortionKind, unit: &str, descriptor: Option<&str>, grams: f64) -> Portion {
        Portion {
            kind,
            unit: Some(unit.to_owned()),
            descriptor: descriptor.map(str::to_owned),
            grams_per_unit: grams,
            sequence: 1,
        }
    }

    /// SR Legacy "Onions, raw" portions (CC0).
    fn sr_onion() -> Vec<Portion> {
        vec![
            portion(PortionKind::Volume, "cup", Some("chopped"), 160.0),
            portion(PortionKind::Volume, "cup", Some("sliced"), 115.0),
            portion(PortionKind::Count, "small", None, 70.0),
            portion(PortionKind::Count, "medium", Some("(2-1/2\" dia)"), 110.0),
            portion(PortionKind::Count, "large", None, 150.0),
            portion(
                PortionKind::Count,
                "slice",
                Some("medium (1/8\" thick)"),
                14.0,
            ),
        ]
    }

    #[test]
    fn grams_follow_the_stated_order_and_never_guess() {
        let onion = sr_onion();
        let g =
            |qty: f64, unit: Option<&str>, line: &str| grams(q(qty), unit, line, "onion", &onion);
        assert_eq!(g(1.0, Some("lb"), "1 lb onions"), Ok(453.59237));
        assert_eq!(
            g(2.0, Some("cup"), "2 cups chopped onion").map(f64::round),
            Ok(320.0)
        );
        assert_eq!(
            g(2.0, Some("cup"), "2 cups onion"),
            Err(MissingReason::AmbiguousPortion),
            "chopped and sliced cups disagree and the line names neither"
        );
        assert_eq!(g(1.0, None, "1 large onion"), Ok(150.0));
        assert_eq!(
            g(1.0, None, "1 onion"),
            Err(MissingReason::AmbiguousPortion),
            "small, medium or large: the owner picks"
        );
        assert_eq!(g(2.0, Some("slice"), "2 slices onion"), Ok(28.0));
        assert_eq!(
            g(1.0, Some("bunch"), "1 bunch onions"),
            Err(MissingReason::UnitNeedsWeight)
        );

        // Foundation "Onions, yellow, raw" has a single `onion` portion (143 g).
        let foundation = [portion(PortionKind::Count, "onion", Some("Edible"), 143.0)];
        assert_eq!(
            grams(q(1.0), None, "1 onion", "yellow onion", &foundation),
            Ok(143.0)
        );
        assert_eq!(
            grams(
                q(1.0),
                Some("cup"),
                "1 cup yellow onion",
                "yellow onion",
                &foundation
            ),
            Err(MissingReason::UnitNeedsWeight)
        );

        // SR Legacy "Oil, canola": USDA's own tsp/tbsp/cup weights, which disagree on density.
        let oil = [
            portion(PortionKind::Volume, "tbsp", None, 14.0),
            portion(PortionKind::Volume, "cup", None, 218.0),
            portion(PortionKind::Volume, "tsp", None, 4.5),
        ];
        let oil_grams = |qty, unit: &str| grams(q(qty), Some(unit), "oil", "canola oil", &oil);
        assert_eq!(
            oil_grams(2.0, "tbsp"),
            Ok(28.0),
            "the line's own unit decides"
        );
        assert_eq!(oil_grams(1.0, "tsp"), Ok(4.5));
        assert_eq!(
            oil_grams(1.0, "fl oz"),
            Err(MissingReason::AmbiguousPortion),
            "no fl oz portion and the others disagree"
        );
        // Portions that agree on density convert any volume.
        let water = [
            portion(PortionKind::Volume, "cup", None, 236.6),
            portion(PortionKind::Volume, "tbsp", None, 14.8),
        ];
        assert_eq!(
            grams(q(1.0), Some("tsp"), "1 tsp water", "water", &water).map(|g| (g * 10.0).round()),
            Ok(49.0)
        );

        // Stated container sizes.
        assert_eq!(
            grams(q(2.0), Some("can"), "2 (15 oz) cans beans", "bean", &[]).map(f64::round),
            Ok(850.0)
        );
        assert_eq!(
            grams(q(1.0), None, "1 can (10.75 ounces) soup", "soup", &[]).map(|g| g.round()),
            Ok(305.0)
        );
        assert_eq!(
            grams(q(1.0), Some("can"), "1 can beans", "bean", &[]),
            Err(MissingReason::UnitNeedsWeight)
        );

        // Same-unit count portions that agree ("clove" 3 g, "cloves" 9 g for 3).
        let garlic = [
            portion(PortionKind::Count, "clove", None, 3.0),
            portion(PortionKind::Count, "clove", None, 3.0),
            portion(PortionKind::Volume, "tsp", None, 2.8),
        ];
        assert_eq!(
            grams(q(4.0), Some("cloves"), "4 cloves garlic", "garlic", &garlic),
            Ok(12.0)
        );
        assert_eq!(
            grams(q(1.0), Some("pinch"), "1 pinch garlic", "garlic", &garlic),
            Err(MissingReason::UnitNeedsWeight),
            "vague units need a matching USDA portion"
        );
    }

    fn line(
        position: u16,
        text: &str,
        qty: Option<f64>,
        unit: Option<&str>,
        ingredient: Option<&str>,
    ) -> Line {
        Line {
            position,
            line: text.to_owned(),
            quantity: qty.map(q),
            quantity_max: None,
            unit: unit.map(str::to_owned),
            usage: IngredientUsage::Needed,
            ingredient_id: ingredient.map(|k| k.replace(' ', "-")),
            ingredient_key: ingredient.map(str::to_owned),
        }
    }

    fn food(fdc_id: i64, description: &str, kcal: f64, protein: f64, carbs: f64, fat: f64) -> Food {
        Food {
            fdc_id,
            description: description.to_owned(),
            per_100g: Nutrients {
                kcal: Some(kcal),
                protein_g: Some(protein),
                carbs_g: Some(carbs),
                fat_g: Some(fat),
                ..Nutrients::default()
            },
            portions: vec![],
        }
    }

    #[test]
    fn totals_are_known_only_when_nothing_is_missing() {
        let rice = food(1, "Rice, white, raw", 360.0, 7.0, 80.0, 0.5);
        let chicken = food(2, "Chicken thigh, raw", 120.0, 20.0, 0.0, 4.0);
        let lookup = |id: &str| match id {
            "rice" => Some(&rice),
            "chicken-thigh" => Some(&chicken),
            _ => None,
        };
        let mut salt = line(3, "Salt, to taste", None, None, Some("salt"));
        salt.usage = IngredientUsage::ToTaste;
        let complete = compute(
            &[
                line(0, "200 g rice", Some(200.0), Some("g"), Some("rice")),
                line(
                    1,
                    "500 g chicken thighs",
                    Some(500.0),
                    Some("g"),
                    Some("chicken thigh"),
                ),
                salt.clone(),
            ],
            lookup,
        );
        assert!(complete.macros_known());
        assert_eq!(complete.total.kcal, Some(1320.0));
        assert_eq!(complete.total.protein_g, Some(114.0));
        assert_eq!(
            complete.total.fiber_g, None,
            "a food without fibre leaves it unknown"
        );
        assert_eq!(complete.at_least.kcal, None);
        assert_eq!(
            complete.not_counted.len(),
            1,
            "to taste with no amount is left out"
        );
        assert_eq!(complete.per_serving(Some(4)).unwrap().kcal, Some(330.0));
        assert_eq!(
            complete.per_serving(None),
            None,
            "unknown servings: no per serving"
        );

        let partial = compute(
            &[
                line(0, "200 g rice", Some(200.0), Some("g"), Some("rice")),
                line(1, "1 onion", Some(1.0), None, Some("onion")),
                line(2, "Oil for frying", None, None, Some("oil")),
                line(3, "!!!", Some(1.0), None, None),
            ],
            lookup,
        );
        assert!(!partial.macros_known());
        assert_eq!(
            partial.total.kcal, None,
            "missing lines never count as zero"
        );
        assert_eq!(partial.at_least.kcal, Some(720.0));
        assert_eq!(
            partial.missing.iter().map(|m| m.reason).collect::<Vec<_>>(),
            [
                MissingReason::NoFdcFood,
                MissingReason::NoFdcFood,
                MissingReason::NoIngredientMatch
            ]
        );

        let with_oil = food(3, "Oil, canola", 884.0, 0.0, 0.0, 100.0);
        let lookup_oil = |id: &str| (id == "oil").then_some(&with_oil);
        let frying = compute(
            &[line(0, "Oil for frying", None, None, Some("oil"))],
            lookup_oil,
        );
        assert_eq!(
            frying.missing[0].reason,
            MissingReason::NoQuantity,
            "for frying is missing, not excluded"
        );
        let nothing = compute(&[salt], lookup);
        assert_eq!(
            nothing.total,
            Nutrients::default(),
            "nothing counted: nothing known"
        );
    }

    #[test]
    fn the_effective_basis_never_mixes_values() {
        let rice = food(1, "Rice, white, raw", 360.0, 7.0, 80.0, 0.5);
        let computed = compute(
            &[line(0, "100 g rice", Some(100.0), Some("g"), Some("rice"))],
            |_| Some(&rice),
        );
        let declared = DeclaredNutrition {
            basis: DeclaredNutritionBasis::Page,
            serving_size: None,
            per_serving: Nutrients {
                kcal: Some(480.0),
                ..Nutrients::default()
            },
        };
        let both = view(&computed, Some(2), Some(&declared));
        assert_eq!(both.basis, Some(NutritionBasis::Computed));
        assert_eq!(both.per_serving.as_ref().unwrap().kcal, Some(180.0));
        assert_eq!(both.label, Some("Computed from USDA FoodData Central"));
        assert_eq!(
            both.other_basis_note.as_deref(),
            Some("Recipe page says 480 kcal per serving.")
        );

        let no_servings = view(&computed, None, Some(&declared));
        assert_eq!(no_servings.basis, Some(NutritionBasis::Page));
        assert_eq!(
            no_servings.per_serving.unwrap().protein_g,
            None,
            "page values only"
        );
        assert_eq!(no_servings.computed.whole_recipe.kcal, Some(360.0));

        let unknown = compute(
            &[line(0, "1 onion", Some(1.0), None, Some("onion"))],
            |_| None,
        );
        let partial = view(&unknown, Some(2), None);
        assert_eq!(partial.basis, Some(NutritionBasis::Computed));
        assert_eq!(partial.per_serving, None);
        assert_eq!(view(&RecipeNutrition::default(), Some(2), None).basis, None);
    }

    #[test]
    fn rounding_follows_the_display_rule() {
        let n = rounded(&Nutrients {
            kcal: Some(512.4),
            protein_g: Some(37.6),
            fat_g: Some(4.26),
            sodium_mg: Some(812.5),
            ..Nutrients::default()
        });
        assert_eq!(
            (n.kcal, n.protein_g, n.fat_g, n.sodium_mg),
            (Some(512.0), Some(38.0), Some(4.3), Some(813.0))
        );
    }
}
