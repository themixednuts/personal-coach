//! Recipe suggestions: which dishes to cook now, ranked by facts the owner can check. There is
//! no score. Variations are ordered lexicographically by
//! 1. pantry coverage, the share of lines on hand (highest first, as exact fractions; nothing
//!    on hand always last), then fewest missing lines,
//! 2. known cost to buy them (known before unknown, cheapest first),
//! 3. fit with the day's remaining calories (only when that remainder is known),
//! 4. the owner's cuisine preferences (a boost, never a filter),
//! 5. total time (unknown last),
//! 6. name, then id.
//!
//! Each dish is represented by its best variation for the request. Pantry matching is exact on
//! a deterministic name key ([`match_key`]); anything else is missing, never guessed. Amounts
//! are compared only through exact unit conversions (`crate::units`).

use std::{
    cmp::{Ordering, Reverse},
    collections::{HashMap, HashSet},
};

use serde::Serialize;

use crate::{
    ingredient_line::IngredientUsage,
    recipe_identity::{ingredient_name_key, without_descriptors},
    units::{Quantity, canonical_unit},
};

/// The unit a line without one is counted in ("2 eggs").
const COUNT_UNIT: &str = "each";

/// Default pantry staples when the owner has not customized `/v1/preferences`.
pub const DEFAULT_PANTRY_STAPLES: &[&str] = &["water", "salt", "black pepper"];

/// Maximum number of owner-configured pantry staples.
pub const MAX_PANTRY_STAPLES: usize = 100;

/// Maximum character length of a single pantry staple entry.
pub const MAX_PANTRY_STAPLE_LEN: usize = 80;

pub fn default_pantry_staples() -> Vec<String> {
    DEFAULT_PANTRY_STAPLES
        .iter()
        .map(|entry| (*entry).to_owned())
        .collect()
}

/// Validates, trims and deduplicates owner-configured pantry staples by the same space-folded
/// match key used for pantry items. An empty list is valid and disables staple exclusions.
pub fn normalize_pantry_staples(entries: &[String]) -> Result<Vec<String>, &'static str> {
    if entries.len() > MAX_PANTRY_STAPLES {
        return Err("Keep pantry staples to 100 items or fewer.");
    }
    let mut out = Vec::with_capacity(entries.len());
    let mut seen: HashSet<String> = HashSet::new();
    for entry in entries {
        let cleaned = entry.split_whitespace().collect::<Vec<_>>().join(" ");
        if cleaned.is_empty() {
            return Err("Pantry staple entries cannot be blank.");
        }
        if cleaned.chars().count() > MAX_PANTRY_STAPLE_LEN {
            return Err("Keep each pantry staple to 80 characters or fewer.");
        }
        let Some(key) = match_key(&cleaned, None) else {
            return Err("Enter a real ingredient name for each pantry staple.");
        };
        if seen.insert(compact_key(&key)) {
            out.push(cleaned);
        }
    }
    Ok(out)
}

/// Space-folded comparison key so compound spelling variants ("egg plant" vs "eggplant",
/// "bread crumb" vs "breadcrumb", "chick pea" vs "chickpea") match identically while keeping
/// the readable spaced `match_key` on `LineFact.key`.
pub fn compact_key(key: &str) -> String {
    key.chars().filter(|c| !c.is_whitespace()).collect()
}

fn norm_unit(unit: &str) -> String {
    canonical_unit(unit).unwrap_or_else(|| unit.to_owned())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Meal {
    Breakfast,
    Lunch,
    Dinner,
    Snack,
}

impl Meal {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "breakfast" => Some(Self::Breakfast),
            "lunch" => Some(Self::Lunch),
            "dinner" => Some(Self::Dinner),
            "snack" => Some(Self::Snack),
            _ => None,
        }
    }

    /// The meal for a local clock hour: breakfast 04–10, lunch 11–14, snack 15–16,
    /// dinner 17–21, otherwise snack.
    pub fn at_hour(hour: i8) -> Self {
        match hour {
            4..=10 => Self::Breakfast,
            11..=14 => Self::Lunch,
            15..=16 => Self::Snack,
            17..=21 => Self::Dinner,
            _ => Self::Snack,
        }
    }

    /// Recipe courses that serve this meal. Lunch and dinner are mains only: sides, sauces,
    /// desserts, drinks and recipes with an unknown course are never suggested for them (they
    /// stay reachable with no meal filter or a search). Courses come from
    /// `crate::recipe::map_course`.
    pub fn courses(self) -> &'static [&'static str] {
        match self {
            Self::Breakfast => &["breakfast"],
            Self::Lunch | Self::Dinner => &["main"],
            Self::Snack => &["snack"],
        }
    }
}

/// The key pantry items and recipe lines match on: the ingredient name key (folded, no
/// parentheses, post-nominal note after comma dropped, stop words dropped, singular) without
/// removable descriptors such as "chopped", "fresh" or "large". Tokens of the item's product
/// brand are dropped too. `None` when nothing is left.
pub fn match_key(name: &str, brand: Option<&str>) -> Option<String> {
    let key = ingredient_name_key(name)?;
    let brand_key = brand.and_then(ingredient_name_key).unwrap_or_default();
    let brand_tokens: Vec<&str> = brand_key.split_whitespace().collect();
    let kept: Vec<&str> = key
        .split_whitespace()
        .filter(|token| !brand_tokens.contains(token))
        .collect();
    (!kept.is_empty()).then(|| without_descriptors(&kept.join(" ")))
}

/// One pantry item with stock.
#[derive(Clone, Debug)]
pub struct Stock {
    pub key: String,
    pub quantity: Quantity,
    /// A canonical unit (`units::canonical_unit`).
    pub unit: String,
}

impl Stock {
    /// `None` for an empty item or a name with no key.
    pub fn new(name: &str, brand: Option<&str>, quantity: Quantity, unit: &str) -> Option<Self> {
        if quantity.is_zero() {
            return None;
        }
        Some(Self {
            key: match_key(name, brand)?,
            quantity,
            unit: norm_unit(unit),
        })
    }
}

/// Pantry stock by space-folded match key.
#[derive(Debug, Default)]
pub struct Pantry {
    by_key: HashMap<String, Vec<Stock>>,
}

impl Pantry {
    pub fn new(stocks: impl IntoIterator<Item = Stock>) -> Self {
        let mut by_key: HashMap<String, Vec<Stock>> = HashMap::new();
        for stock in stocks {
            by_key
                .entry(compact_key(&stock.key))
                .or_default()
                .push(stock);
        }
        Self { by_key }
    }
}

/// The last price paid for one package of an ingredient (already chosen by the caller as the
/// most recent observation no older than 180 days).
#[derive(Clone, Debug)]
pub struct PackagePrice {
    pub key: String,
    pub amount: Quantity,
    pub unit: String,
    pub cents: u64,
}

/// One ingredient line of a variation.
#[derive(Clone, Debug)]
pub struct Line {
    pub position: u16,
    pub line: String,
    pub item: Option<String>,
    pub quantity: Option<Quantity>,
    pub unit: Option<String>,
    pub usage: IngredientUsage,
}

impl Line {
    /// The parsed item's key, else the whole line's.
    pub fn key(&self) -> Option<String> {
        self.item
            .as_deref()
            .and_then(|item| match_key(item, None))
            .or_else(|| match_key(&self.line, None))
    }
}

/// Where a recipe's nutrition comes from (`recipe_nutrition::effective`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NutritionBasis {
    /// Computed from USDA FoodData Central foods linked to every line.
    Computed,
    Page,
    MyPlate,
}

/// Per-serving values from the variation's nutrition basis. Absent values are unknown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PerServing {
    pub kcal: Option<f64>,
    pub protein_g: Option<f64>,
    pub basis: NutritionBasis,
}

/// One non-deleted variation and the facts its rank depends on.
#[derive(Clone, Debug)]
pub struct Candidate {
    pub recipe_id: String,
    pub dish_id: String,
    pub name: String,
    pub course: Option<String>,
    pub cuisine: Option<String>,
    pub total_minutes: Option<u32>,
    pub servings: Option<u32>,
    pub per_serving: Option<PerServing>,
    /// Folded search text (`recipe.search_text`).
    pub search_text: String,
    pub lines: Vec<Line>,
}

/// What's left of today's targets; each is `None` unless its target is set and every logged
/// entry reports that nutrient.
#[derive(Clone, Copy, Debug, Default)]
pub struct Remaining {
    pub kcal: Option<u64>,
    pub protein_g: Option<u64>,
}

#[derive(Clone, Debug, Default)]
pub struct Request<'a> {
    pub meal: Option<Meal>,
    /// An explicit cuisine filter (a tapped chip), unlike `preferences`.
    pub cuisine: Option<&'a str>,
    pub max_minutes: Option<u32>,
    pub cook_now: bool,
    /// Already folded with `recipe_identity::fold_text`.
    pub q: Option<&'a str>,
    pub remaining: Remaining,
    /// Preferred cuisine ids in the owner's order.
    pub preferences: &'a [String],
    /// Owner-configured pantry staples matched by the same space-folded name key as pantry
    /// items. Matching lines go into `breakdown.not_counted` with `NotCountedReason::Staple`
    /// and never count as `have`, `need`, or `missing`.
    pub pantry_staples: &'a [String],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LineState {
    /// Exactly converted stock covers the amount.
    Enough,
    /// In the pantry, but the amount can't be compared (no amount on the line, or no exact
    /// unit conversion).
    AmountUnknown,
    /// Exactly converted stock is less than the amount.
    Short,
    /// Not in the pantry.
    None,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LineFact {
    pub position: u16,
    pub line: String,
    /// The match key, or null when the line has none (it can never be matched).
    pub key: Option<String>,
    pub state: LineState,
    /// Whole packages at the last price paid; null when unpriced. Only on missing lines.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_cents: Option<u64>,
}

/// Why an ingredient line was excluded from coverage (`need_count`, `have_count`, `missing`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NotCountedReason {
    Optional,
    Garnish,
    Staple,
    ToTaste,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LineRef {
    pub position: u16,
    pub line: String,
    pub usage: IngredientUsage,
    pub reason: NotCountedReason,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Fit {
    Fits,
    Over,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MacroFit {
    pub kcal: Option<u32>,
    pub protein_g: Option<u32>,
    pub basis: NutritionBasis,
    /// Null when the day's remaining calories or this recipe's calories are unknown.
    pub fit: Option<Fit>,
}

/// Every fact behind a variation's rank.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Breakdown {
    /// Lines in the pantry: enough, or amount unknown.
    pub have_count: usize,
    /// Lines considered (optional, garnish, staple, and unmeasured to-taste lines are not).
    pub need_count: usize,
    /// Short or not in the pantry, in recipe order.
    pub missing: Vec<LineFact>,
    /// In the pantry but the amount couldn't be compared.
    pub amount_unknown: Vec<LineFact>,
    /// Optional, garnish, staple, and unmeasured to-taste lines, left out of coverage.
    pub not_counted: Vec<LineRef>,
    /// Cost of everything missing; null unless every missing line is priced (0 when nothing
    /// is missing).
    pub cost_cents: Option<u64>,
    /// Sum of the priced missing lines; null when none is priced.
    pub priced_cents: Option<u64>,
    pub unpriced_count: usize,
    /// Null until per-serving nutrition and servings are known.
    pub macro_fit: Option<MacroFit>,
    /// Position in the owner's cuisine preferences; null when not preferred.
    pub preferred_cuisine_rank: Option<usize>,
    pub minutes: Option<u32>,
}

/// A dish, represented by its best variation for this request.
#[derive(Clone, Debug)]
pub struct Suggestion<'c> {
    pub candidate: &'c Candidate,
    /// Non-deleted variations of the dish, including ones this request filtered out.
    pub variation_count: usize,
    pub breakdown: Breakdown,
    pub reasons: Vec<String>,
}

pub fn staple_keys(staples: &[String]) -> HashSet<String> {
    staples
        .iter()
        .filter_map(|entry| match_key(entry, None))
        .map(|key| compact_key(&key))
        .collect()
}

/// Every matching dish, fully ordered. The caller pages the result.
pub fn suggest<'c>(
    candidates: &'c [Candidate],
    pantry: &Pantry,
    prices: &[PackagePrice],
    request: &Request<'_>,
) -> Vec<Suggestion<'c>> {
    let mut variation_counts: HashMap<&str, usize> = HashMap::new();
    for candidate in candidates {
        *variation_counts.entry(&candidate.dish_id).or_default() += 1;
    }
    let staples = staple_keys(request.pantry_staples);
    let mut ranked: Vec<(&Candidate, Breakdown)> = candidates
        .iter()
        .filter(|candidate| passes_filters(candidate, request))
        .map(|candidate| {
            (
                candidate,
                assess(candidate, pantry, prices, request, &staples),
            )
        })
        .filter(|(_, breakdown)| {
            !request.cook_now || (breakdown.need_count > 0 && breakdown.missing.is_empty())
        })
        .collect();
    ranked.sort_by(|a, b| order(a, b, request));

    let mut seen: HashSet<&str> = HashSet::new();
    ranked
        .into_iter()
        .filter(|(candidate, _)| seen.insert(&candidate.dish_id))
        .map(|(candidate, breakdown)| Suggestion {
            candidate,
            variation_count: variation_counts[candidate.dish_id.as_str()],
            reasons: reasons(candidate, &breakdown, request),
            breakdown,
        })
        .collect()
}

fn passes_filters(candidate: &Candidate, request: &Request<'_>) -> bool {
    if let Some(meal) = request.meal
        && !candidate
            .course
            .as_deref()
            .is_some_and(|course| meal.courses().contains(&course))
    {
        return false;
    }
    if let Some(cuisine) = request.cuisine
        && candidate.cuisine.as_deref() != Some(cuisine)
    {
        return false;
    }
    if let Some(max) = request.max_minutes
        && !candidate
            .total_minutes
            .is_some_and(|minutes| minutes <= max)
    {
        return false;
    }
    if let Some(q) = request.q
        && !candidate.search_text.contains(q)
    {
        return false;
    }
    true
}

/// The pantry state of one line, and the shortfall in the line's unit when it is exactly
/// known (`Short`, or `None` with an amount).
pub fn line_state(
    line: &Line,
    key: Option<&str>,
    pantry: &Pantry,
) -> (LineState, Option<Quantity>) {
    let stocks = key.map(compact_key).and_then(|key| pantry.by_key.get(&key));
    let Some(stocks) = stocks.filter(|stocks| !stocks.is_empty()) else {
        return (LineState::None, line.quantity);
    };
    let Some(need) = line.quantity else {
        return (LineState::AmountUnknown, None);
    };
    let unit = line
        .unit
        .as_deref()
        .map(norm_unit)
        .unwrap_or_else(|| COUNT_UNIT.to_owned());
    let mut have = 0i64;
    let mut uncomparable = false;
    for stock in stocks {
        let stock_unit = norm_unit(&stock.unit);
        match stock.quantity.convert(&stock_unit, &unit) {
            Some(converted) => have += converted.milli(),
            None => uncomparable = true,
        }
    }
    if have >= need.milli() {
        (LineState::Enough, None)
    } else if uncomparable {
        (LineState::AmountUnknown, None)
    } else {
        let shortfall = Quantity::from_milli(need.milli() - have);
        (LineState::Short, shortfall)
    }
}

/// Evaluates one line against mutable remaining stock for a single recipe so repeated lines
/// for the same ingredient ("1 cup milk" + "1 cup milk") don't double-count the same pantry
/// quantity.
pub fn consume_line_state(
    line: &Line,
    key: Option<&str>,
    pantry: &Pantry,
    remaining: &mut HashMap<String, Vec<(Quantity, String)>>,
) -> (LineState, Option<Quantity>) {
    let Some(compact) = key.map(compact_key) else {
        return (LineState::None, line.quantity);
    };
    let Some(initial) = pantry.by_key.get(&compact).filter(|s| !s.is_empty()) else {
        return (LineState::None, line.quantity);
    };
    let stocks = remaining.entry(compact).or_insert_with(|| {
        initial
            .iter()
            .map(|stock| (stock.quantity, norm_unit(&stock.unit)))
            .collect()
    });
    let Some(need) = line.quantity else {
        return if stocks.iter().any(|(qty, _)| !qty.is_zero()) {
            (LineState::AmountUnknown, None)
        } else {
            (LineState::Short, None)
        };
    };
    let unit = line
        .unit
        .as_deref()
        .map(norm_unit)
        .unwrap_or_else(|| COUNT_UNIT.to_owned());
    let mut have = 0i64;
    let mut uncomparable = false;
    for (qty, stock_unit) in stocks.iter() {
        match qty.convert(stock_unit, &unit) {
            Some(converted) => have += converted.milli(),
            None if !qty.is_zero() => uncomparable = true,
            None => {}
        }
    }
    if have >= need.milli() {
        let mut left_milli = need.milli();
        for (qty, stock_unit) in stocks.iter_mut() {
            if left_milli <= 0 {
                break;
            }
            let Some(avail) = qty.convert(stock_unit, &unit) else {
                continue;
            };
            if avail.milli() <= left_milli {
                left_milli -= avail.milli();
                *qty = Quantity::ZERO;
            } else {
                if let Some(take) = Quantity::from_milli(left_milli)
                    .and_then(|amount| amount.convert(&unit, stock_unit))
                {
                    *qty = qty.saturating_sub(take);
                }
                left_milli = 0;
            }
        }
        (LineState::Enough, None)
    } else if uncomparable {
        (LineState::AmountUnknown, None)
    } else {
        for (qty, stock_unit) in stocks.iter_mut() {
            if qty.convert(stock_unit, &unit).is_some() {
                *qty = Quantity::ZERO;
            }
        }
        let shortfall = Quantity::from_milli(need.milli() - have);
        (LineState::Short, shortfall)
    }
}

/// Whole packages at the last price paid for a missing line. A line with no amount costs one
/// package. `None` (unpriced) without a key, without a price, or without an exact conversion
/// into the package's unit.
pub fn line_cost(
    line: &Line,
    key: Option<&str>,
    shortfall: Option<Quantity>,
    prices: &[PackagePrice],
) -> Option<u64> {
    let key = compact_key(key?);
    let unit = line
        .unit
        .as_deref()
        .map(norm_unit)
        .unwrap_or_else(|| COUNT_UNIT.to_owned());
    prices
        .iter()
        .filter(|price| compact_key(&price.key) == key && !price.amount.is_zero())
        .find_map(|price| match (line.quantity, shortfall) {
            (None, _) => Some(price.cents),
            (Some(_), Some(short)) => {
                let price_unit = norm_unit(&price.unit);
                let short = u64::try_from(short.convert(&unit, &price_unit)?.milli()).ok()?;
                let packages = short.div_ceil(u64::try_from(price.amount.milli()).ok()?);
                Some(packages.max(1) * price.cents)
            }
            (Some(_), None) => None,
        })
}

fn assess(
    candidate: &Candidate,
    pantry: &Pantry,
    prices: &[PackagePrice],
    request: &Request<'_>,
    staples: &HashSet<String>,
) -> Breakdown {
    let mut missing = Vec::new();
    let mut amount_unknown = Vec::new();
    let mut not_counted = Vec::new();
    let mut remaining_stock: HashMap<String, Vec<(Quantity, String)>> = HashMap::new();
    let mut need_count = 0;
    let mut have_count = 0;
    for line in &candidate.lines {
        if let Some(reason) = match line.usage {
            IngredientUsage::Optional => Some(NotCountedReason::Optional),
            IngredientUsage::Garnish => Some(NotCountedReason::Garnish),
            _ => None,
        } {
            not_counted.push(LineRef {
                position: line.position,
                line: line.line.clone(),
                usage: line.usage,
                reason,
            });
            continue;
        }
        let key = line.key();
        if let Some(reason) = key
            .as_deref()
            .is_some_and(|key| staples.contains(&compact_key(key)))
            .then_some(NotCountedReason::Staple)
            .or_else(|| {
                (line.usage == IngredientUsage::ToTaste && line.quantity.is_none())
                    .then_some(NotCountedReason::ToTaste)
            })
        {
            not_counted.push(LineRef {
                position: line.position,
                line: line.line.clone(),
                usage: line.usage,
                reason,
            });
            continue;
        }
        need_count += 1;
        let (state, shortfall) =
            consume_line_state(line, key.as_deref(), pantry, &mut remaining_stock);
        let mut fact = LineFact {
            position: line.position,
            line: line.line.clone(),
            key,
            state,
            cost_cents: None,
        };
        match state {
            LineState::Enough => have_count += 1,
            LineState::AmountUnknown => {
                have_count += 1;
                amount_unknown.push(fact);
            }
            LineState::Short | LineState::None => {
                fact.cost_cents = line_cost(line, fact.key.as_deref(), shortfall, prices);
                missing.push(fact);
            }
        }
    }
    let priced: Vec<u64> = missing.iter().filter_map(|fact| fact.cost_cents).collect();
    let unpriced_count = missing.len() - priced.len();
    let priced_cents = (!priced.is_empty()).then(|| priced.iter().sum());
    let cost_cents = if missing.is_empty() {
        Some(0)
    } else {
        priced_cents.filter(|_| unpriced_count == 0)
    };
    Breakdown {
        have_count,
        need_count,
        missing,
        amount_unknown,
        not_counted,
        cost_cents,
        priced_cents,
        unpriced_count,
        macro_fit: macro_fit(candidate, request.remaining),
        preferred_cuisine_rank: candidate
            .cuisine
            .as_deref()
            .and_then(|cuisine| request.preferences.iter().position(|id| id == cuisine)),
        minutes: candidate.total_minutes,
    }
}

fn whole(value: f64) -> Option<u32> {
    (value.is_finite() && value >= 0.0 && value <= f64::from(u32::MAX))
        .then(|| value.round() as u32)
}

fn macro_fit(candidate: &Candidate, remaining: Remaining) -> Option<MacroFit> {
    candidate.servings?;
    let per_serving = candidate.per_serving?;
    let kcal = per_serving.kcal.and_then(whole);
    let protein_g = per_serving.protein_g.and_then(whole);
    if kcal.is_none() && protein_g.is_none() {
        return None;
    }
    let fit = remaining.kcal.zip(kcal).map(|(left, kcal)| {
        if u64::from(kcal) <= left {
            Fit::Fits
        } else {
            Fit::Over
        }
    });
    Some(MacroFit {
        kcal,
        protein_g,
        basis: per_serving.basis,
        fit,
    })
}

fn order(
    (a, a_facts): &(&Candidate, Breakdown),
    (b, b_facts): &(&Candidate, Breakdown),
    request: &Request<'_>,
) -> Ordering {
    let cost = |facts: &Breakdown| (facts.cost_cents.is_none(), facts.cost_cents);
    coverage(a_facts, b_facts)
        .then_with(|| a_facts.missing.len().cmp(&b_facts.missing.len()))
        .then_with(|| cost(a_facts).cmp(&cost(b_facts)))
        .then_with(|| {
            if request.remaining.kcal.is_none() {
                return Ordering::Equal;
            }
            macro_key(a_facts).cmp(&macro_key(b_facts))
        })
        .then_with(|| {
            let rank = |facts: &Breakdown| facts.preferred_cuisine_rank.unwrap_or(usize::MAX);
            rank(a_facts).cmp(&rank(b_facts))
        })
        .then_with(|| {
            let time = |c: &Candidate| (c.total_minutes.is_none(), c.total_minutes);
            time(a).cmp(&time(b))
        })
        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        .then_with(|| a.recipe_id.cmp(&b.recipe_id))
}

/// Higher `have / need` first, compared exactly by cross-multiplying. Nothing on hand (which
/// includes recipes with no counted lines) sorts after any coverage above zero.
fn coverage(a: &Breakdown, b: &Breakdown) -> Ordering {
    match (a.have_count, b.have_count) {
        (0, 0) => Ordering::Equal,
        (0, _) => Ordering::Greater,
        (_, 0) => Ordering::Less,
        (a_have, b_have) => (b_have * a.need_count).cmp(&(a_have * b.need_count)),
    }
}

/// Fits before over before unknown; within fits and over, more protein first, unknown last.
fn macro_key(facts: &Breakdown) -> (u8, bool, Reverse<u32>) {
    let fit = facts.macro_fit.as_ref();
    let rank = match fit.and_then(|fit| fit.fit) {
        Some(Fit::Fits) => 0,
        Some(Fit::Over) => 1,
        None => 2,
    };
    let protein = fit.and_then(|fit| fit.protein_g).filter(|_| rank < 2);
    (rank, protein.is_none(), Reverse(protein.unwrap_or(0)))
}

/// The cuisine's display label.
pub fn cuisine_label(id: &str) -> Option<&'static str> {
    Some(match id {
        "dominican" => "Dominican",
        "mexican" => "Mexican",
        "italian" => "Italian",
        "chinese" => "Chinese",
        "japanese" => "Japanese",
        "korean" => "Korean",
        "indian" => "Indian",
        "thai" => "Thai",
        "vietnamese" => "Vietnamese",
        "mediterranean" => "Mediterranean",
        "middleEastern" => "Middle Eastern",
        "american" => "American",
        "french" => "French",
        "caribbean" => "Caribbean",
        _ => return None,
    })
}

/// A whole number with thousands commas: "2,300".
pub fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// `$` and dollars with two decimals and thousands commas: "$1,204.50".
pub fn money(cents: u64) -> String {
    format!("${}.{:02}", grouped(cents / 100), cents % 100)
}

/// The factual reasons, in this order, each left out when its fact is unknown or empty:
/// coverage, cost, protein, calorie fit, preferred cuisine, time.
pub fn reasons(candidate: &Candidate, facts: &Breakdown, request: &Request<'_>) -> Vec<String> {
    let mut out = Vec::new();
    if facts.need_count > 0 {
        out.push(if facts.have_count == facts.need_count {
            format!("Have all {}", facts.need_count)
        } else {
            format!("Have {} of {}", facts.have_count, facts.need_count)
        });
    }
    if let Some(priced) = facts.priced_cents
        && !facts.missing.is_empty()
    {
        out.push(match facts.unpriced_count {
            0 => format!("{} to buy", money(priced)),
            unpriced => format!("{} to buy + {unpriced} unpriced", money(priced)),
        });
    }
    if let Some(fit) = &facts.macro_fit {
        if let Some(protein) = fit.protein_g {
            out.push(format!("+{protein} g protein"));
        }
        if let (Some(left), Some(kcal)) = (request.remaining.kcal, fit.kcal) {
            out.push(match fit.fit {
                Some(Fit::Over) => format!("{} kcal over", grouped(u64::from(kcal) - left)),
                _ => format!("Fits {} kcal left", grouped(left)),
            });
        }
    }
    if facts.preferred_cuisine_rank.is_some()
        && let Some(label) = candidate.cuisine.as_deref().and_then(cuisine_label)
    {
        out.push(label.to_owned());
    }
    if let Some(minutes) = candidate.total_minutes
        && minutes > 0
    {
        out.push(format!("{minutes} min"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(value: f64) -> Option<Quantity> {
        Quantity::from_f64(value)
    }

    /// A parsed line: `text` is "{quantity} {unit} {item}" as written.
    fn line(text: &str, quantity: f64, unit: Option<&str>, item: &str) -> Line {
        Line {
            position: 0,
            line: text.to_owned(),
            item: Some(item.to_owned()),
            quantity: q(quantity),
            unit: unit.map(str::to_owned),
            usage: IngredientUsage::Needed,
        }
    }

    impl Line {
        fn at(mut self, position: u16) -> Self {
            self.position = position;
            self
        }

        fn usage(mut self, usage: IngredientUsage) -> Self {
            self.usage = usage;
            self
        }
    }

    fn named(name: &str) -> Line {
        Line {
            position: 0,
            line: name.to_owned(),
            item: None,
            quantity: None,
            unit: None,
            usage: IngredientUsage::Needed,
        }
    }

    fn stock(name: &str, quantity: f64, unit: &str) -> Stock {
        Stock::new(name, None, q(quantity).unwrap(), unit).unwrap()
    }

    fn candidate(id: &str, dish: &str, lines: Vec<Line>) -> Candidate {
        Candidate {
            recipe_id: id.to_owned(),
            dish_id: dish.to_owned(),
            name: id.to_owned(),
            course: Some("main".to_owned()),
            cuisine: None,
            total_minutes: None,
            servings: None,
            per_serving: None,
            search_text: id.to_owned(),
            lines,
        }
    }

    fn ids<'a>(suggestions: &'a [Suggestion<'_>]) -> Vec<&'a str> {
        suggestions
            .iter()
            .map(|suggestion| suggestion.candidate.recipe_id.as_str())
            .collect()
    }

    fn per_serving(kcal: Option<f64>, protein_g: Option<f64>) -> Option<PerServing> {
        Some(PerServing {
            kcal,
            protein_g,
            basis: NutritionBasis::Page,
        })
    }

    #[test]
    fn match_keys_fold_case_plurals_accents_descriptors_parentheses_and_brands() {
        let key = |text| match_key(text, None);
        assert_eq!(key("2 Large Onions").as_deref(), Some("2 onion"));
        assert_eq!(key("Onions"), key("onion"));
        assert_eq!(key("Chopped fresh Tomatoes"), key("tomato"));
        assert_eq!(key("Jalapeño (seeded)"), key("jalapeno"));
        assert_eq!(key("Garlic, minced"), key("garlic"));
        assert_eq!(
            key("Bone-in, skin-on chicken thighs").as_deref(),
            Some("bone in skin on chicken thigh")
        );
        assert_eq!(
            key("Bone-in, skin-on chicken thighs, patted dry"),
            key("Bone-in, skin-on chicken thighs")
        );
        assert_eq!(key("Ancho Chillies").as_deref(), Some("ancho chilli"));
        assert_eq!(key("Green Chilies").as_deref(), Some("green chili"));
        assert_eq!(key("Kikkoman® Soy Sauce").as_deref(), Some("soy sauce"));
        assert_eq!(key("Crème fraîche").as_deref(), Some("creme fraiche"));
        assert_eq!(key("Berries").as_deref(), Some("berry"));
        assert_eq!(
            match_key("Goya Black Beans", Some("Goya")).as_deref(),
            Some("black bean")
        );
        // Food-changing words stay: these are different things until the owner says otherwise.
        assert_ne!(key("ground beef"), key("beef"));
        assert_ne!(key("yellow onion"), key("onion"));
        assert_ne!(key("canned tomatoes"), key("tomatoes"));
        assert_eq!(key("(optional)"), None);
        assert_eq!(match_key("Goya", Some("Goya")), None);
    }

    #[test]
    fn line_state_compares_amounts_only_through_exact_conversions() {
        let pantry = Pantry::new([
            stock("Flour", 1.0, "kg"),
            stock("Milk", 1.0, "cup"),
            stock("Eggs", 2.0, "each"),
            stock("Garlic", 3.0, "cloves"),
            stock("Ginger", 1.0, "knob"),
            stock("Eggplant", 2.0, "each"),
            stock("Bone-in, skin-on chicken thighs", 4.0, "thighs"),
        ]);
        let state = |line: Line| {
            let key = line.key();
            line_state(&line, key.as_deref(), &pantry)
        };
        assert_eq!(
            state(line("500 g flour", 500.0, Some("g"), "flour")),
            (LineState::Enough, None)
        );
        assert_eq!(
            state(line("2 cups milk", 2.0, Some("cup"), "milk")),
            (LineState::Short, q(1.0))
        );
        assert_eq!(
            state(line("3 eggs", 3.0, None, "eggs")).0,
            LineState::Short,
            "a line without a unit counts each"
        );
        assert_eq!(
            state(line("200 ml milk", 200.0, Some("ml"), "milk")).0,
            LineState::Enough
        );
        assert_eq!(
            state(line("2 cups flour", 2.0, Some("cup"), "flour")).0,
            LineState::AmountUnknown,
            "mass to volume is never guessed"
        );
        assert_eq!(
            state(line("2 cloves garlic", 2.0, Some("clove"), "garlic")),
            (LineState::Enough, None),
            "singular and plural count units compare equal"
        );
        assert_eq!(
            state(line("1 tbsp ginger", 1.0, Some("tbsp"), "ginger")).0,
            LineState::AmountUnknown,
            "distinct non-convertible units stay unknown"
        );
        assert_eq!(
            state(line("1 Egg Plants", 1.0, None, "Egg Plants")),
            (LineState::Enough, None),
            "compound word spacing matches (Egg Plants <-> eggplant)"
        );
        assert_eq!(
            state(line(
                "4 thighs Bone-in, skin-on chicken thighs",
                4.0,
                Some("thigh"),
                "Bone-in, skin-on chicken thighs"
            )),
            (LineState::Enough, None),
            "coordinate adjectives before a comma keep the full item key"
        );
        assert_eq!(state(named("Milk")).0, LineState::AmountUnknown);
        assert_eq!(
            state(line("1 lb butter", 1.0, Some("lb"), "butter")),
            (LineState::None, q(1.0))
        );
        assert_eq!(state(named("Yellow onion")).0, LineState::None);
    }

    #[test]
    fn missing_lines_cost_whole_packages_and_otherwise_stay_unpriced() {
        let prices = [PackagePrice {
            key: "milk".into(),
            amount: q(1.0).unwrap(),
            unit: "l".into(),
            cents: 249,
        }];
        let cost = |line: Line, shortfall: Option<f64>| {
            let key = line.key();
            line_cost(&line, key.as_deref(), shortfall.and_then(q), &prices)
        };
        let cups = line("3 cups milk", 3.0, Some("cup"), "milk");
        assert_eq!(
            cost(cups.clone(), Some(3.0)),
            Some(249),
            "710 ml is one litre"
        );
        assert_eq!(cost(cups, Some(5.0)), Some(498), "1.18 l is two litres");
        assert_eq!(
            cost(named("Milk"), None),
            Some(249),
            "no amount = one package"
        );
        assert_eq!(
            cost(line("2 lb milk", 2.0, Some("lb"), "milk"), Some(2.0)),
            None
        );
        assert_eq!(cost(named("Cream"), None), None);
    }

    /// `have` lines the pantry holds (rice) followed by `missing` lines it doesn't.
    fn covered(id: &str, have: usize, missing: usize) -> Candidate {
        let lines = (0..have)
            .map(|_| named("Rice"))
            .chain((0..missing).map(|n| named(&format!("Spice {n}"))))
            .collect();
        candidate(id, id, lines)
    }

    #[test]
    fn rank_by_pantry_coverage_then_fewest_missing() {
        let pantry = Pantry::new([stock("Rice", 1.0, "kg")]);
        let candidates = [
            covered("a-none-of-2", 0, 2),
            covered("b-half-of-2", 1, 1),
            covered("c-half-of-4", 2, 2),
            covered("d-9-of-11", 9, 2),
            covered("e-1-of-10", 1, 9),
            covered("f-all-1", 1, 0),
            covered("g-none-of-1", 0, 1),
            covered("h-no-lines", 0, 0),
            covered("i-third-of-3", 1, 2),
            covered("j-third-of-6", 2, 4),
        ];
        let out = suggest(&candidates, &pantry, &[], &Request::default());
        assert_eq!(
            ids(&out),
            [
                "f-all-1",
                "d-9-of-11",
                "b-half-of-2", // 1/2 ties 2/4 exactly; one missing beats two
                "c-half-of-4",
                "i-third-of-3", // 1/3 ties 2/6 exactly, which a float sum could break
                "j-third-of-6",
                "e-1-of-10",
                "h-no-lines", // nothing on hand: after every coverage above zero
                "g-none-of-1",
                "a-none-of-2",
            ]
        );
    }

    #[test]
    fn lower_tiers_apply_only_within_equal_coverage() {
        let pantry = Pantry::new([stock("Rice", 1.0, "kg")]);
        let mut quick_small = covered("quick", 1, 2);
        quick_small.total_minutes = Some(5);
        let candidates = [quick_small, covered("slow", 2, 1)];
        let out = suggest(&candidates, &pantry, &[], &Request::default());
        assert_eq!(
            ids(&out),
            ["slow", "quick"],
            "2/3 beats 1/3 whatever the time"
        );
    }

    #[test]
    fn rank_by_known_cost_then_cheapest() {
        let prices = [
            PackagePrice {
                key: "bean".into(),
                amount: q(1.0).unwrap(),
                unit: "can".into(),
                cents: 129,
            },
            PackagePrice {
                key: "beef".into(),
                amount: q(1.0).unwrap(),
                unit: "lb".into(),
                cents: 699,
            },
        ];
        let candidates = [
            candidate("a-unpriced", "d1", vec![named("Saffron")]),
            candidate("b-beef", "d2", vec![named("Beef")]),
            candidate("c-beans", "d3", vec![named("Beans")]),
        ];
        let out = suggest(
            &candidates,
            &Pantry::default(),
            &prices,
            &Request::default(),
        );
        assert_eq!(ids(&out), ["c-beans", "b-beef", "a-unpriced"]);
        assert_eq!(out[0].breakdown.cost_cents, Some(129));
        assert_eq!(out[2].breakdown.cost_cents, None);
    }

    #[test]
    fn rank_by_calorie_fit_then_protein_only_when_the_remainder_is_known() {
        let with = |id: &str, kcal: Option<f64>, protein: Option<f64>| {
            let mut c = candidate(id, id, vec![]);
            c.servings = Some(2);
            c.per_serving = per_serving(kcal, protein);
            c
        };
        let candidates = [
            with("a-over", Some(900.0), Some(60.0)),
            with("b-fits-lean", Some(400.0), Some(10.0)),
            with("c-fits-protein", Some(500.0), Some(40.0)),
            with("d-unknown", None, Some(80.0)),
        ];
        let known = Request {
            remaining: Remaining {
                kcal: Some(600),
                protein_g: Some(90),
            },
            ..Request::default()
        };
        let out = suggest(&candidates, &Pantry::default(), &[], &known);
        assert_eq!(
            ids(&out),
            ["c-fits-protein", "b-fits-lean", "a-over", "d-unknown"]
        );
        assert_eq!(
            out[0].reasons,
            ["+40 g protein", "Fits 600 kcal left"],
            "no lines, so no coverage reason"
        );
        assert_eq!(out[2].reasons, ["+60 g protein", "300 kcal over"]);

        let unknown = suggest(&candidates, &Pantry::default(), &[], &Request::default());
        assert_eq!(
            ids(&unknown),
            ["a-over", "b-fits-lean", "c-fits-protein", "d-unknown"],
            "without a remainder, fit is skipped and names decide"
        );
        assert_eq!(unknown[0].reasons, ["+60 g protein"]);
    }

    #[test]
    fn unknown_servings_leave_macro_fit_out() {
        let mut c = candidate("c", "d", vec![]);
        c.per_serving = per_serving(Some(500.0), Some(40.0));
        let request = Request {
            remaining: Remaining {
                kcal: Some(600),
                protein_g: None,
            },
            ..Request::default()
        };
        let candidates = [c];
        let out = suggest(&candidates, &Pantry::default(), &[], &request);
        assert_eq!(out[0].breakdown.macro_fit, None);
        assert!(out[0].reasons.is_empty());
    }

    #[test]
    fn preferred_cuisines_boost_in_the_owners_order_and_never_filter() {
        let with = |id: &str, cuisine: Option<&str>| {
            let mut c = candidate(id, id, vec![]);
            c.cuisine = cuisine.map(str::to_owned);
            c
        };
        let candidates = [
            with("a-italian", Some("italian")),
            with("b-thai", Some("thai")),
            with("c-dominican", Some("dominican")),
            with("d-none", None),
        ];
        let preferences = ["dominican".to_owned(), "thai".to_owned()];
        let request = Request {
            preferences: &preferences,
            ..Request::default()
        };
        let out = suggest(&candidates, &Pantry::default(), &[], &request);
        assert_eq!(ids(&out), ["c-dominican", "b-thai", "a-italian", "d-none"]);
        assert_eq!(out[0].reasons, ["Dominican"]);
        assert!(out[2].reasons.is_empty(), "not preferred: no label");
    }

    #[test]
    fn rank_by_time_with_unknown_last_then_name() {
        let with = |id: &str, minutes: Option<u32>| {
            let mut c = candidate(id, id, vec![]);
            c.total_minutes = minutes;
            c
        };
        let candidates = [
            with("a-unknown", None),
            with("b-slow", Some(60)),
            with("d-fast", Some(20)),
            with("c-fast", Some(20)),
        ];
        let out = suggest(&candidates, &Pantry::default(), &[], &Request::default());
        assert_eq!(ids(&out), ["c-fast", "d-fast", "b-slow", "a-unknown"]);
        assert_eq!(out[0].reasons, ["20 min"]);
    }

    #[test]
    fn a_dish_shows_its_best_variation_and_counts_every_variation() {
        let pantry = Pantry::new([stock("Chicken", 2.0, "lb")]);
        let candidates = [
            candidate("stew-a", "stew", vec![named("Chicken"), named("Sofrito")]),
            candidate("stew-b", "stew", vec![named("Chicken")]),
            {
                let mut c = candidate("stew-c", "stew", vec![]);
                c.course = Some("dessert".into());
                c
            },
            candidate("soup", "soup", vec![named("Lentils")]),
        ];
        let out = suggest(
            &candidates,
            &pantry,
            &[],
            &Request {
                meal: Some(Meal::Dinner),
                ..Request::default()
            },
        );
        assert_eq!(ids(&out), ["stew-b", "soup"]);
        assert_eq!(
            out[0].variation_count, 3,
            "filtered-out variations still count"
        );
        assert_eq!(out[1].variation_count, 1);
    }

    #[test]
    fn filters_meal_cuisine_time_query_and_cook_now() {
        let pantry = Pantry::new([stock("Eggs", 12.0, "each"), stock("Bread", 1.0, "each")]);
        let mut toast = candidate("toast", "toast", vec![named("Bread")]);
        toast.course = Some("breakfast".into());
        toast.total_minutes = Some(5);
        let mut omelette = candidate("omelette", "omelette", vec![named("Eggs"), named("Cheese")]);
        omelette.course = Some("breakfast".into());
        omelette.total_minutes = Some(15);
        let mut tacos = candidate("tacos", "tacos", vec![named("Eggs")]);
        tacos.cuisine = Some("mexican".into());
        let unknown_course = {
            let mut c = candidate("mystery", "mystery", vec![]);
            c.course = None;
            c
        };
        let mut salad = candidate("salad", "salad", vec![]);
        salad.course = Some("side".into());
        let mut sauce = candidate("sauce", "sauce", vec![]);
        sauce.course = Some("other".into());
        let candidates = [toast, omelette, tacos, unknown_course, salad, sauce];
        let run = |request: Request<'_>| {
            ids(&suggest(&candidates, &pantry, &[], &request))
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            run(Request {
                meal: Some(Meal::Breakfast),
                ..Request::default()
            }),
            ["toast", "omelette"]
        );
        assert_eq!(
            run(Request {
                meal: Some(Meal::Breakfast),
                cook_now: true,
                ..Request::default()
            }),
            ["toast"],
            "cook now needs nothing missing"
        );
        assert_eq!(
            run(Request {
                max_minutes: Some(10),
                ..Request::default()
            }),
            ["toast"],
            "unknown time is left out when a limit is set"
        );
        assert_eq!(
            run(Request {
                cuisine: Some("mexican"),
                ..Request::default()
            }),
            ["tacos"]
        );
        assert_eq!(
            run(Request {
                q: Some("omel"),
                ..Request::default()
            }),
            ["omelette"]
        );
        for meal in [Meal::Lunch, Meal::Dinner] {
            assert_eq!(
                run(Request {
                    meal: Some(meal),
                    ..Request::default()
                }),
                ["tacos"],
                "mains only: no sides, sauces, breakfasts or unknown courses"
            );
        }
        assert_eq!(
            run(Request::default()).len(),
            6,
            "no meal filter keeps every course"
        );
    }

    #[test]
    fn reasons_and_breakdown_state_facts_and_omit_unknowns() {
        let pantry = Pantry::new([
            stock("Rice", 2.0, "lb"),
            stock("Chicken thighs", 0.5, "kg"),
            stock("Onions", 1.0, "each"),
        ]);
        let prices = [PackagePrice {
            key: "tomato paste".into(),
            amount: q(6.0).unwrap(),
            unit: "oz".into(),
            cents: 320,
        }];
        let mut c = candidate(
            "pollo",
            "pollo",
            vec![
                line("1 cup rice", 1.0, Some("cup"), "rice"),
                line("2 lb chicken thighs", 2.0, Some("lb"), "chicken thighs").at(1),
                line("1 large onion, diced", 1.0, None, "large onion").at(2),
                line("2 tbsp tomato paste", 2.0, Some("tbsp"), "tomato paste").at(3),
                named("Cubanelle pepper").at(4),
                named("Cilantro, to garnish")
                    .at(5)
                    .usage(IngredientUsage::Garnish),
            ],
        );
        c.cuisine = Some("dominican".into());
        c.total_minutes = Some(45);
        c.servings = Some(4);
        c.per_serving = per_serving(Some(512.0), Some(37.6));
        let preferences = ["dominican".to_owned()];
        let request = Request {
            preferences: &preferences,
            remaining: Remaining {
                kcal: Some(640),
                protein_g: Some(52),
            },
            ..Request::default()
        };
        let candidates = [c];
        let out = suggest(&candidates, &pantry, &prices, &request);
        let facts = &out[0].breakdown;
        assert_eq!((facts.have_count, facts.need_count), (2, 5));
        assert_eq!(
            facts
                .missing
                .iter()
                .map(|fact| (fact.line.as_str(), fact.state, fact.cost_cents))
                .collect::<Vec<_>>(),
            [
                ("2 lb chicken thighs", LineState::Short, None),
                ("2 tbsp tomato paste", LineState::None, None),
                ("Cubanelle pepper", LineState::None, None),
            ],
            "tomato paste in tbsp doesn't convert to oz (mass), so it's unpriced"
        );
        assert_eq!(
            facts.amount_unknown[0].line, "1 cup rice",
            "rice is stocked by weight and needed by volume"
        );
        assert_eq!(facts.amount_unknown.len(), 1);
        assert_eq!(facts.not_counted.len(), 1);
        assert_eq!((facts.cost_cents, facts.priced_cents), (None, None));
        assert_eq!(
            out[0].reasons,
            [
                "Have 2 of 5",
                "+38 g protein",
                "Fits 640 kcal left",
                "Dominican",
                "45 min"
            ]
        );

        let json = serde_json::to_value(facts).unwrap();
        assert_eq!(json["missing"][0]["key"], "chicken thigh");
        assert_eq!(json["missing"][0]["state"], "short");
        assert_eq!(json["amountUnknown"][0]["state"], "amountUnknown");
        assert_eq!(json["macroFit"]["fit"], "fits");
        assert_eq!(json["macroFit"]["basis"], "page");
        assert_eq!(json["costCents"], serde_json::Value::Null);
        assert_eq!(json["preferredCuisineRank"], 0);
    }

    #[test]
    fn cost_reason_shows_priced_lines_and_counts_unpriced_ones() {
        let prices = [PackagePrice {
            key: "cubanelle pepper".into(),
            amount: q(1.0).unwrap(),
            unit: "each".into(),
            cents: 320,
        }];
        let candidates = [
            candidate("one", "one", vec![named("Cubanelle pepper")]),
            candidate(
                "two",
                "two",
                vec![named("Cubanelle pepper"), named("Saffron")],
            ),
        ];
        let out = suggest(
            &candidates,
            &Pantry::default(),
            &prices,
            &Request::default(),
        );
        assert_eq!(out[0].reasons, ["Have 0 of 1", "$3.20 to buy"]);
        assert_eq!(out[1].reasons, ["Have 0 of 2", "$3.20 to buy + 1 unpriced"]);
        assert_eq!(out[1].breakdown.cost_cents, None);

        let pantry = Pantry::new([stock("Saffron", 1.0, "g")]);
        let all = [candidate("all", "all", vec![named("Saffron")])];
        let out = suggest(&all, &pantry, &prices, &Request::default());
        assert_eq!(out[0].reasons, ["Have all 1"]);
        assert_eq!(out[0].breakdown.cost_cents, Some(0));
    }

    #[test]
    fn meals_follow_the_clock_and_map_to_courses() {
        assert_eq!(Meal::at_hour(7), Meal::Breakfast);
        assert_eq!(Meal::at_hour(12), Meal::Lunch);
        assert_eq!(Meal::at_hour(16), Meal::Snack);
        assert_eq!(Meal::at_hour(19), Meal::Dinner);
        assert_eq!(Meal::at_hour(23), Meal::Snack);
        assert_eq!(Meal::Lunch.courses(), ["main"]);
        assert_eq!(Meal::Dinner.courses(), ["main"]);
        assert_eq!(Meal::parse("brunch"), None);
    }

    #[test]
    fn money_has_two_decimals_and_thousands_commas() {
        assert_eq!(money(320), "$3.20");
        assert_eq!(money(5), "$0.05");
        assert_eq!(money(120_450), "$1,204.50");
        assert_eq!(money(123_456_789), "$1,234,567.89");
    }

    #[test]
    fn cook_now_excludes_recipes_without_counted_ingredients() {
        let pantry = Pantry::new([stock("Bread", 2.0, "slice")]);
        let candidates = [
            candidate("empty", "empty", vec![]),
            candidate(
                "garnish-only",
                "garnish-only",
                vec![named("Parsley").usage(IngredientUsage::Garnish)],
            ),
            candidate(
                "toast",
                "toast",
                vec![line("2 slices bread", 2.0, Some("slice"), "bread")],
            ),
        ];
        let out = suggest(
            &candidates,
            &pantry,
            &[],
            &Request {
                cook_now: true,
                ..Request::default()
            },
        );
        assert_eq!(ids(&out), ["toast"]);
    }

    #[test]
    fn repeated_ingredient_lines_share_pantry_stock() {
        let pantry = Pantry::new([stock("Milk", 1.5, "cup")]);
        let prices = [PackagePrice {
            key: "milk".into(),
            amount: q(1.0).unwrap(),
            unit: "cup".into(),
            cents: 150,
        }];
        let candidates = [candidate(
            "custard",
            "custard",
            vec![
                line("1 cup milk", 1.0, Some("cup"), "milk").at(0),
                line("1 cup milk", 1.0, Some("cup"), "milk").at(1),
            ],
        )];
        let out = suggest(&candidates, &pantry, &prices, &Request::default());
        let facts = &out[0].breakdown;
        assert_eq!((facts.have_count, facts.need_count), (1, 2));
        assert_eq!(facts.missing.len(), 1);
        assert_eq!(facts.missing[0].position, 1);
        assert_eq!(facts.missing[0].state, LineState::Short);
        assert_eq!(facts.missing[0].cost_cents, Some(150));

        let cook_now = suggest(
            &candidates,
            &pantry,
            &prices,
            &Request {
                cook_now: true,
                ..Request::default()
            },
        );
        assert!(cook_now.is_empty());
    }

    #[test]
    fn staples_and_unmeasured_to_taste_go_into_not_counted_and_never_count_as_have() {
        let pantry = Pantry::new([
            stock("Eggs", 6.0, "each"),
            stock("Water", 2.0, "l"),
            stock("Salt", 500.0, "g"),
            stock("Red pepper flakes", 1.0, "jar"),
        ]);
        let mut staples = default_pantry_staples();
        staples.push("Bread Crumbs".into());

        let c = candidate(
            "eggs",
            "eggs",
            vec![
                line("2 eggs", 2.0, None, "eggs").at(0),
                line("1 tsp Salt", 1.0, Some("tsp"), "Salt").at(1),
                line("2 tbsp water", 2.0, Some("tbsp"), "water").at(2),
                line("1/2 tsp Black Pepper", 0.5, Some("tsp"), "Black Pepper").at(3),
                line("1/4 cup breadcrumbs", 0.25, Some("cup"), "breadcrumbs").at(4),
                named("Red pepper flakes, to taste")
                    .at(5)
                    .usage(IngredientUsage::ToTaste),
                line("1 tsp cumin, to taste", 1.0, Some("tsp"), "cumin")
                    .at(6)
                    .usage(IngredientUsage::ToTaste),
                named("Chives, optional")
                    .at(7)
                    .usage(IngredientUsage::Optional),
                named("Parsley, to garnish")
                    .at(8)
                    .usage(IngredientUsage::Garnish),
            ],
        );

        let candidates = [c];
        let out = suggest(
            &candidates,
            &pantry,
            &[],
            &Request {
                pantry_staples: &staples,
                ..Request::default()
            },
        );
        let facts = &out[0].breakdown;
        assert_eq!(
            (facts.have_count, facts.need_count),
            (1, 2),
            "only eggs (have) and measured cumin (missing) are counted"
        );
        assert_eq!(facts.missing.len(), 1);
        assert_eq!(facts.missing[0].position, 6);
        assert_eq!(facts.missing[0].key.as_deref(), Some("cumin"));
        assert_eq!(
            facts
                .not_counted
                .iter()
                .map(|r| (r.position, r.reason))
                .collect::<Vec<_>>(),
            [
                (1, NotCountedReason::Staple),
                (2, NotCountedReason::Staple),
                (3, NotCountedReason::Staple),
                (4, NotCountedReason::Staple),
                (5, NotCountedReason::ToTaste),
                (7, NotCountedReason::Optional),
                (8, NotCountedReason::Garnish),
            ]
        );
        assert_eq!(out[0].reasons, ["Have 1 of 2"]);

        let json = serde_json::to_value(facts).unwrap();
        assert_eq!(json["notCounted"][0]["reason"], "staple");
        assert_eq!(json["notCounted"][4]["reason"], "toTaste");
        assert_eq!(json["notCounted"][5]["reason"], "optional");
        assert_eq!(json["notCounted"][6]["reason"], "garnish");

        // Clearing staples makes salt/water/black pepper/breadcrumbs count again, while
        // unmeasured ToTaste still stays in notCounted.
        let without_staples = suggest(&candidates, &pantry, &[], &Request::default());
        let facts = &without_staples[0].breakdown;
        assert_eq!((facts.have_count, facts.need_count), (3, 6));
        assert_eq!(
            facts
                .not_counted
                .iter()
                .map(|r| (r.position, r.reason))
                .collect::<Vec<_>>(),
            [
                (5, NotCountedReason::ToTaste),
                (7, NotCountedReason::Optional),
                (8, NotCountedReason::Garnish),
            ]
        );
    }

    #[test]
    fn staples_only_recipe_is_never_cook_now_even_when_stocked() {
        let pantry = Pantry::new([
            stock("Water", 2.0, "l"),
            stock("Salt", 500.0, "g"),
            stock("Black pepper", 50.0, "g"),
            stock("Eggs", 6.0, "each"),
        ]);
        let staples = default_pantry_staples();
        let candidates = [
            candidate(
                "brine",
                "brine",
                vec![
                    line("2 cups water", 2.0, Some("cup"), "water").at(0),
                    line("1 tbsp salt", 1.0, Some("tbsp"), "salt").at(1),
                    line("1 tsp black pepper", 1.0, Some("tsp"), "black pepper").at(2),
                ],
            ),
            candidate(
                "seasoned-water",
                "seasoned-water",
                vec![
                    line("1 cup water", 1.0, Some("cup"), "water").at(0),
                    named("Chili flakes, to taste")
                        .at(1)
                        .usage(IngredientUsage::ToTaste),
                ],
            ),
            candidate(
                "boiled-egg",
                "boiled-egg",
                vec![
                    line("2 eggs", 2.0, None, "eggs").at(0),
                    line("2 cups water", 2.0, Some("cup"), "water").at(1),
                    line("1 tsp salt", 1.0, Some("tsp"), "salt").at(2),
                ],
            ),
        ];

        let all = suggest(
            &candidates,
            &pantry,
            &[],
            &Request {
                pantry_staples: &staples,
                ..Request::default()
            },
        );
        assert_eq!(ids(&all)[0], "boiled-egg");
        let brine = all
            .iter()
            .find(|s| s.candidate.recipe_id == "brine")
            .unwrap();
        assert_eq!(brine.breakdown.have_count, 0);
        assert_eq!(brine.breakdown.need_count, 0);
        assert_eq!(brine.breakdown.not_counted.len(), 3);
        assert!(brine.reasons.is_empty());

        let cook_now = suggest(
            &candidates,
            &pantry,
            &[],
            &Request {
                cook_now: true,
                pantry_staples: &staples,
                ..Request::default()
            },
        );
        assert_eq!(ids(&cook_now), ["boiled-egg"]);
    }

    #[test]
    fn normalize_pantry_staples_validates_trims_and_deduplicates_by_match_key() {
        assert_eq!(normalize_pantry_staples(&[]).unwrap(), Vec::<String>::new());
        assert_eq!(
            normalize_pantry_staples(&[
                "  water ".into(),
                "Salt".into(),
                "salt".into(),
                "  Black   Pepper ".into(),
                "black pepper".into(),
                "Egg Plants".into(),
                "eggplant".into(),
            ])
            .unwrap(),
            ["water", "Salt", "Black Pepper", "Egg Plants"]
        );
        assert!(normalize_pantry_staples(&["   ".into()]).is_err());
        assert!(normalize_pantry_staples(&["(optional)".into()]).is_err());
        assert!(normalize_pantry_staples(&["a".repeat(81)]).is_err());
        let too_many: Vec<String> = (0..=MAX_PANTRY_STAPLES)
            .map(|i| format!("spice {i}"))
            .collect();
        assert!(normalize_pantry_staples(&too_many).is_err());
    }
}
