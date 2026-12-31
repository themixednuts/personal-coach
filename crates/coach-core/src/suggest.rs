//! Recipe suggestions: which dishes to cook now, ranked by facts the owner can check. There is
//! no score. Variations are ordered lexicographically by
//! 1. not eaten in the last days, so a week isn't one dish,
//! 2. how many foods that go off soon it uses,
//! 3. not far too little protein for a meal, when it is known what a meal should bring,
//! 4. what there is to buy, in steps (nothing, one or two things, a few, many): an exact count
//!    would leave nothing for the rest to decide,
//! 5. quick ones on a training day,
//! 6. another main food than last time,
//! 7. known cost to buy them (known before unknown, in steps of a few dollars),
//! 8. fit with the day: calories left (when known), then enough protein for a meal,
//! 9. the owner's cuisine preferences (a boost, never a filter),
//! 10. total time in quarters of an hour (unknown last),
//! 11. a turn that changes with the day, so equals take turns.
//!
//! Each dish is represented by its best variation for the request. Pantry matching is exact on
//! a deterministic name key ([`match_key`]); anything else is missing, never guessed. Amounts
//! are compared by the same rules cooking takes them by (`crate::kitchen`).

use std::{
    cmp::{Ordering, Reverse},
    collections::{HashMap, HashSet},
};

use serde::Serialize;

use crate::{
    diet::Avoided,
    foods,
    ingredient_line::{self, IngredientUsage},
    kitchen::{self, COUNT_UNIT, Stock, norm_unit},
    recipe_identity::{ingredient_name_key, without_descriptors},
    units::Quantity,
};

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

/// A key without spaces, so compound spellings ("egg plant" and "eggplant") are one.
pub fn folded_key(key: &str) -> String {
    key.chars().filter(|c| !c.is_whitespace()).collect()
}

/// What foods are compared by: the folded key, and one for all names of the same food
/// ("aubergine" is "eggplant"). `LineFact.key` keeps the readable `match_key`.
pub fn compact_key(key: &str) -> String {
    foods::goes_by(folded_key(key))
}

/// A compact key without the words for a cut, so thighs on the shelf are the recipe's "bone-in,
/// skin-on" thighs. Only for finding food: the names stay as they are.
pub(crate) fn any_cut(compact: &str) -> String {
    let food = ["bonein", "skinon", "boneless", "skinless"]
        .iter()
        .fold(compact.to_owned(), |food, cut| food.replace(cut, ""));
    if food.is_empty() {
        compact.to_owned()
    } else {
        food
    }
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

    /// The meal to suggest at an hour of someone who gets up in the morning: breakfast 04–10,
    /// lunch 11–14, a snack 15–16, and dinner from 17 through the night. Whoever looks for
    /// something to cook at 1 in the morning hasn't had it.
    pub fn at_hour(hour: i8) -> Self {
        match hour {
            4..=10 => Self::Breakfast,
            11..=14 => Self::Lunch,
            15..=16 => Self::Snack,
            _ => Self::Dinner,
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
    let kept = kept.join(" ");
    (!kept.is_empty()).then(|| {
        if foods::is_name(&kept) {
            kept
        } else {
            without_descriptors(&kept)
        }
    })
}

/// Pantry stock by food (`any_cut`).
#[derive(Debug, Default)]
pub struct Pantry {
    by_food: HashMap<String, Vec<Stock>>,
}

impl Pantry {
    pub fn new(stocks: impl IntoIterator<Item = Stock>) -> Self {
        let mut by_food: HashMap<String, Vec<Stock>> = HashMap::new();
        for stock in stocks {
            by_food
                .entry(any_cut(&compact_key(&stock.key)))
                .or_default()
                .push(stock);
        }
        Self { by_food }
    }

    /// The pantry as one recipe goes through it.
    pub fn open(&self) -> Shelf<'_> {
        Shelf {
            pantry: self,
            taken_from: HashMap::new(),
        }
    }
}

/// The pantry with what a recipe's earlier lines took already gone.
pub struct Shelf<'p> {
    pantry: &'p Pantry,
    taken_from: HashMap<String, Vec<Stock>>,
}

impl Shelf<'_> {
    /// Takes away what is past its date by a day, and says whether there was any of that food.
    pub fn past(&mut self, key: &str, day: &str) -> bool {
        let batches = self.batches(key);
        let gone = |stock: &Stock| stock.expires_on.as_deref().is_some_and(|date| date < day);
        let Some(first) = batches.iter().position(gone) else {
            return false;
        };
        for stock in &mut batches[first..] {
            if gone(stock) {
                stock.quantity = Some(Quantity::ZERO);
            }
        }
        true
    }

    /// Everything still on it.
    pub fn left(mut self) -> Vec<Stock> {
        for (food, stocks) in &self.pantry.by_food {
            self.taken_from
                .entry(food.clone())
                .or_insert_with(|| stocks.clone());
        }
        let mut left: Vec<Stock> = self.taken_from.into_values().flatten().collect();
        left.retain(|stock| !stock.is_empty());
        left
    }

    /// The batches an ingredient matches, to take from: the cut it names, else any of that food.
    pub fn batches(&mut self, key: &str) -> &mut [Stock] {
        let key = compact_key(key);
        let food = any_cut(&key);
        let Some(stocks) = self.pantry.by_food.get(&food) else {
            return &mut [];
        };
        let batches = self
            .taken_from
            .entry(food)
            .or_insert_with(|| stocks.clone());
        let named = |stock: &Stock| compact_key(&stock.key) == key;
        batches.sort_by_key(|stock| !named(stock));
        match batches.iter().filter(|stock| named(stock)).count() {
            0 => batches,
            of_that_cut => &mut batches[..of_that_cut],
        }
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
    /// A line as it is stored.
    pub fn read(
        position: u16,
        line: String,
        item: Option<String>,
        quantity: Option<Quantity>,
        unit: Option<String>,
        usage: IngredientUsage,
    ) -> Self {
        let part = match (&item, &unit, quantity) {
            (Some(item), None, Some(_)) => ingredient_line::part(item),
            _ => None,
        };
        let (unit, item) = match part {
            Some((unit, food)) => (Some(unit), Some(food)),
            None => (unit, item),
        };
        Self {
            position,
            line,
            item,
            quantity,
            unit,
            usage,
        }
    }

    /// The food as the recipe calls it, else the whole line.
    pub fn name(&self) -> &str {
        self.item.as_deref().unwrap_or(&self.line)
    }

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
    /// Worked out from USDA foods where the recipe leaves something open, to a stated accuracy.
    Estimated,
    Page,
    MyPlate,
}

impl NutritionBasis {
    /// Somebody's estimate, or ours: shown as "about", never as measured.
    pub fn is_about(self) -> bool {
        matches!(self, Self::Estimated | Self::Page)
    }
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
    /// Only dishes that use one of these foods (space-folded keys), most of them first.
    pub uses: &'a [String],
    /// Already folded with `recipe_identity::fold_text`.
    pub q: Option<&'a str>,
    pub remaining: Remaining,
    /// Preferred cuisine ids in the owner's order.
    pub preferences: &'a [String],
    /// Owner-configured pantry staples matched by the same space-folded name key as pantry
    /// items. Matching lines go into `breakdown.not_counted` with `NotCountedReason::Staple`
    /// and never count as `have`, `need`, or `missing`.
    pub pantry_staples: &'a [String],
    /// Recipes that name one of these are left out.
    pub avoid: Option<&'a Avoided>,
    /// Dishes eaten or planned lately, and how many days ago.
    pub lately: &'a [(String, u8)],
    /// Dishes the owner said no to.
    pub refused: &'a [String],
    /// Foods that go off soon.
    pub soon: &'a [Soon],
    /// The main food of the last cooked meal.
    pub last_main: Option<MainFood>,
    /// There is a workout that day.
    pub trains: bool,
    /// What one meal should bring of the day's protein.
    pub meal_protein_g: Option<u32>,
    /// They go to the store before cooking, so a few things to buy don't matter.
    pub shops_first: bool,
    /// It is cooked so long after the shop that tender vegetables bought there have gone off.
    pub long_after_shop: bool,
    /// Any number that is another one tomorrow.
    pub turn: u64,
}

/// A food that goes off soon.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Soon {
    /// Space-folded key.
    pub food: String,
    pub name: String,
    /// Days until its date; 0 is today.
    pub days: u8,
}

/// The food a dish is built on, to not have the same one twice in a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MainFood {
    Chicken,
    Turkey,
    Beef,
    Pork,
    Lamb,
    Fish,
    Seafood,
    Tofu,
    Beans,
    Eggs,
}

/// A stock, a sauce or a fat tastes of a food without being it.
const NOT_THE_FOOD: &[&str] = &[
    "broth",
    "stock",
    "sauce",
    "bouillon",
    "fat",
    "oil",
    "seasoning",
    "gravy",
    "paste",
    "powder",
    "noodle",
    "soup",
];
/// "Green beans" aren't beans to live on.
const NOT_BEANS: &[&str] = &["green", "string", "vanilla", "coffee"];

pub(crate) fn main_food_of(key: &str) -> Option<MainFood> {
    let words: Vec<&str> = key.split_whitespace().collect();
    let any = |of: &[&str]| words.iter().any(|word| of.contains(word));
    if any(NOT_THE_FOOD) || any(NOT_BEANS) {
        return None;
    }
    words.iter().find_map(|word| {
        Some(match *word {
            "chicken" => MainFood::Chicken,
            "turkey" | "duck" => MainFood::Turkey,
            "beef" | "steak" | "brisket" | "veal" | "oxtail" => MainFood::Beef,
            "pork" | "bacon" | "ham" | "sausage" | "chorizo" | "prosciutto" => MainFood::Pork,
            "lamb" | "goat" | "mutton" => MainFood::Lamb,
            "salmon" | "tuna" | "cod" | "fish" | "tilapia" | "haddock" | "trout" | "mackerel"
            | "sardine" | "halibut" => MainFood::Fish,
            "shrimp" | "prawn" | "crab" | "squid" | "mussel" | "clam" | "scallop" | "lobster" => {
                MainFood::Seafood
            }
            "tofu" | "tempeh" | "seitan" => MainFood::Tofu,
            "bean" | "lentil" | "chickpea" => MainFood::Beans,
            "egg" => MainFood::Eggs,
            _ => return None,
        })
    })
}

impl Candidate {
    /// Meat, fish or tofu first, then beans, then eggs: chili with beans is a meat dish.
    pub fn main_food(&self) -> Option<MainFood> {
        let foods: Vec<MainFood> = self
            .lines
            .iter()
            .filter_map(|line| main_food_of(&line.key()?))
            .collect();
        let small = [MainFood::Eggs, MainFood::Beans];
        foods
            .iter()
            .find(|food| !small.contains(food))
            .or_else(|| foods.iter().find(|food| **food == MainFood::Beans))
            .or_else(|| foods.first())
            .copied()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LineState {
    /// Stock covers the amount.
    Enough,
    /// In the pantry, but the amount can't be compared (no amount on the line or the batch, or
    /// units that don't meet).
    AmountUnknown,
    /// Stock is less than the amount.
    Short,
    /// Not in the pantry.
    None,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LineFact {
    pub position: u16,
    pub line: String,
    /// The food as the recipe calls it.
    pub name: String,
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
    /// Foods that go off soon and are used here.
    pub uses_soon: Vec<Soon>,
    /// Days since it was eaten, when that was lately.
    pub last_eaten_days: Option<u8>,
    pub main_food: Option<MainFood>,
}

/// A dish, represented by its best variation for this request.
#[derive(Clone, Debug)]
pub struct Suggestion<'c> {
    pub candidate: &'c Candidate,
    /// Non-deleted variations of the dish, including ones this request filtered out.
    pub variation_count: usize,
    pub breakdown: Breakdown,
    /// Which of the request's `uses` it needs.
    pub uses: Vec<&'c str>,
    /// One line: what put it here.
    pub why: String,
    pub reasons: Vec<String>,
}

/// The owner's staples, matched by name key. A kind of salt or water is that staple too, and
/// "salt and pepper" is two of them.
#[derive(Clone, Debug, Default)]
pub struct Staples(HashSet<String>);

const SALTS: &[&str] = &[
    "kosher",
    "sea",
    "table",
    "coarse",
    "fine",
    "flaky",
    "iodized",
    "rock",
    "himalayan",
    "pink",
];
const WATERS: &[&str] = &[
    "warm", "hot", "cold", "cool", "boiling", "lukewarm", "tepid", "tap", "ice", "iced",
];

impl Staples {
    pub fn new(entries: &[String]) -> Self {
        Self(
            entries
                .iter()
                .filter_map(|entry| match_key(entry, None))
                .map(|key| compact_key(&key))
                .collect(),
        )
    }

    /// Why a line isn't something to have or to buy.
    pub fn not_counted(&self, line: &Line, key: Option<&str>) -> Option<NotCountedReason> {
        match line.usage {
            IngredientUsage::Optional => Some(NotCountedReason::Optional),
            IngredientUsage::Garnish => Some(NotCountedReason::Garnish),
            _ if key.is_some_and(|key| self.contains(key)) => Some(NotCountedReason::Staple),
            IngredientUsage::ToTaste if line.quantity.is_none() => Some(NotCountedReason::ToTaste),
            _ => None,
        }
    }

    pub fn contains(&self, key: &str) -> bool {
        if self.0.contains(&compact_key(key)) {
            return true;
        }
        let words: Vec<&str> = key.split_whitespace().collect();
        match words.as_slice() {
            ["salt", "pepper"]
            | ["salt", "and", "pepper"]
            | ["salt", "black", "pepper"]
            | ["salt", "and", "black", "pepper"] => {
                self.0.contains("salt") && self.0.contains("blackpepper")
            }
            [kinds @ .., "salt"] => {
                self.0.contains("salt") && kinds.iter().all(|kind| SALTS.contains(kind))
            }
            [kinds @ .., "water"] => {
                self.0.contains("water") && kinds.iter().all(|kind| WATERS.contains(kind))
            }
            [kind, "black", "pepper"] => {
                self.0.contains("blackpepper") && ["ground", "cracked"].contains(kind)
            }
            _ => false,
        }
    }
}

/// Every matching dish, fully ordered. The caller pages the result.
pub fn suggest<'c>(
    candidates: &'c [Candidate],
    pantry: &Pantry,
    prices: &[PackagePrice],
    request: &Request<'c>,
) -> Vec<Suggestion<'c>> {
    let mut variation_counts: HashMap<&str, usize> = HashMap::new();
    for candidate in candidates {
        *variation_counts.entry(&candidate.dish_id).or_default() += 1;
    }
    let staples = Staples::new(request.pantry_staples);
    let mut ranked: Vec<(&Candidate, Breakdown, Vec<&'c str>)> = candidates
        .iter()
        .filter(|candidate| passes_filters(candidate, request) && !avoided(candidate, request))
        .map(|candidate| {
            (
                candidate,
                assess(candidate, pantry, prices, request, &staples),
                uses(candidate, request.uses, &staples),
            )
        })
        .filter(|(_, breakdown, uses)| {
            (!request.cook_now || (breakdown.need_count > 0 && breakdown.missing.is_empty()))
                && (request.uses.is_empty() || !uses.is_empty())
        })
        .collect();
    ranked.sort_by(|a, b| {
        (b.2.len().cmp(&a.2.len())).then_with(|| order((a.0, &a.1), (b.0, &b.1), request))
    });

    let mut seen: HashSet<&str> = HashSet::new();
    ranked
        .into_iter()
        .filter(|(candidate, ..)| seen.insert(&candidate.dish_id))
        .map(|(candidate, breakdown, uses)| Suggestion {
            candidate,
            variation_count: variation_counts[candidate.dish_id.as_str()],
            why: why(candidate, &breakdown, request),
            reasons: reasons(candidate, &breakdown, request),
            breakdown,
            uses,
        })
        .collect()
}

fn avoided(candidate: &Candidate, request: &Request<'_>) -> bool {
    let lines = candidate.lines.iter().map(|line| line.line.as_str());
    request
        .avoid
        .is_some_and(|avoid| !avoid.found_in(lines).is_empty())
}

/// How many dishes would match but have no recipe without a food the owner avoids.
pub fn left_out(candidates: &[Candidate], request: &Request<'_>) -> usize {
    if request.avoid.is_none_or(Avoided::is_empty) {
        return 0;
    }
    let mut dishes: HashMap<&str, bool> = HashMap::new();
    for candidate in candidates.iter().filter(|c| passes_filters(c, request)) {
        *dishes.entry(&candidate.dish_id).or_insert(true) &= avoided(candidate, request);
    }
    dishes.into_values().filter(|all| *all).count()
}

/// Which of the foods a recipe needs. An optional sprinkle of one doesn't use it up.
fn uses<'c>(candidate: &Candidate, foods: &'c [String], staples: &Staples) -> Vec<&'c str> {
    if foods.is_empty() {
        return Vec::new();
    }
    let needed: HashSet<String> = candidate
        .lines
        .iter()
        .filter_map(|line| {
            let key = line.key()?;
            (staples.not_counted(line, Some(&key)).is_none()).then(|| any_cut(&compact_key(&key)))
        })
        .collect();
    foods
        .iter()
        .map(String::as_str)
        .filter(|food| needed.contains(&any_cut(food)))
        .collect()
}

fn passes_filters(candidate: &Candidate, request: &Request<'_>) -> bool {
    // Someone who searches for a dish they once refused is looking for it.
    if request.q.is_none() && request.refused.contains(&candidate.dish_id) {
        return false;
    }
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

/// The pantry state of one line, and the shortfall in the line's unit when it is known
/// (`Short`, or `None` with an amount). It takes what the line needs from the shelf, so two
/// lines for one ingredient ("1 cup milk" + "1 cup milk") don't count the same stock twice.
pub fn line_state(
    line: &Line,
    key: Option<&str>,
    shelf: &mut Shelf<'_>,
) -> (LineState, Option<Quantity>) {
    let batches = key.map_or(&mut [][..], |key| shelf.batches(key));
    if batches.is_empty() {
        return (LineState::None, line.quantity);
    }
    let Some(need) = line.quantity else {
        return if batches.iter().all(Stock::is_empty) {
            (LineState::Short, None)
        } else {
            (LineState::AmountUnknown, None)
        };
    };
    let unit = line.unit.as_deref().unwrap_or(COUNT_UNIT);
    let taken = kitchen::take(need, unit, &line.line, batches);
    if taken.short.is_none() {
        (LineState::Enough, None)
    } else if taken.uncounted.is_empty() && taken.other_unit.is_empty() {
        (LineState::Short, taken.short)
    } else {
        (LineState::AmountUnknown, None)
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
    staples: &Staples,
) -> Breakdown {
    let mut missing = Vec::new();
    let mut amount_unknown = Vec::new();
    let mut not_counted = Vec::new();
    let mut shelf = pantry.open();
    let mut need_count = 0;
    let mut have_count = 0;
    for line in &candidate.lines {
        let key = line.key();
        if let Some(reason) = staples.not_counted(line, key.as_deref()) {
            not_counted.push(LineRef {
                position: line.position,
                line: line.line.clone(),
                usage: line.usage,
                reason,
            });
            continue;
        }
        need_count += 1;
        let (state, shortfall) = line_state(line, key.as_deref(), &mut shelf);
        let mut fact = LineFact {
            position: line.position,
            line: line.line.clone(),
            name: line.name().to_owned(),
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
        uses_soon: uses_soon(candidate, request.soon, staples),
        last_eaten_days: request
            .lately
            .iter()
            .filter(|(dish, _)| *dish == candidate.dish_id)
            .map(|(_, days)| *days)
            .min(),
        main_food: candidate.main_food(),
    }
}

fn uses_soon(candidate: &Candidate, soon: &[Soon], staples: &Staples) -> Vec<Soon> {
    let foods: Vec<String> = soon.iter().map(|soon| soon.food.clone()).collect();
    let used = uses(candidate, &foods, staples);
    soon.iter()
        .filter(|soon| used.contains(&soon.food.as_str()))
        .cloned()
        .collect()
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
    (a, a_facts): (&Candidate, &Breakdown),
    (b, b_facts): (&Candidate, &Breakdown),
    request: &Request<'_>,
) -> Ordering {
    let key = |candidate: &Candidate, facts: &Breakdown| {
        let quick = facts
            .minutes
            .is_some_and(|minutes| minutes <= QUICK_MINUTES);
        (
            Reverse(facts.last_eaten_days.unwrap_or(u8::MAX)),
            Reverse(facts.uses_soon.len().min(2)),
            protein_step(facts, request) >= TOO_LITTLE,
            request.long_after_shop
                && facts
                    .missing
                    .iter()
                    .any(|line| line.key.as_deref().is_some_and(is_tender)),
            to_buy(facts, request.shops_first),
            request.trains && !quick,
            facts.main_food.is_some() && facts.main_food == request.last_main,
            (
                facts.cost_cents.is_none(),
                facts.cost_cents.map(|cents| cents / COST_STEP_CENTS),
            ),
            fit_key(facts, request),
            facts.preferred_cuisine_rank.unwrap_or(usize::MAX),
            (
                candidate.total_minutes.is_none(),
                candidate.total_minutes.map(|minutes| minutes.div_ceil(15)),
            ),
        )
    };
    key(a, a_facts)
        .cmp(&key(b, b_facts))
        .then_with(|| turn(&a.name, request.turn).cmp(&turn(&b.name, request.turn)))
        .then_with(|| a.recipe_id.cmp(&b.recipe_id))
}

/// What counts as quick on a training day.
pub const QUICK_MINUTES: u32 = 30;
const COST_STEP_CENTS: u64 = 500;

/// Vegetables and fruit that keep 5 days or less in the fridge (FoodKeeper; UF/IFAS FY699).
const TENDER: &[&str] = &[
    "asparagus",
    "avocado",
    "broccoli",
    "cauliflower",
    "cucumber",
    "eggplant",
    "green bean",
    "lettuce",
    "mushroom",
    "scallion",
    "spinach",
    "strawberry",
    "zucchini",
];

fn is_tender(key: &str) -> bool {
    let kept = ["frozen", "canned", "dried", "soup"];
    TENDER.iter().any(|name| key.ends_with(name))
        && !key.split_whitespace().any(|word| kept.contains(&word))
}

/// How much shopping a dish takes, in steps. With nothing of it on hand it is a step further,
/// and a recipe with no counted lines says nothing, so it comes last.
fn to_buy(facts: &Breakdown, shops_first: bool) -> u8 {
    if facts.need_count == 0 {
        return u8::MAX;
    }
    if shops_first {
        return match facts.missing.len() {
            0 => 0,
            1..=5 => 1,
            6..=9 => 2,
            _ => 3,
        };
    }
    let step = match facts.missing.len() {
        0 => 0,
        1..=2 => 1,
        3..=5 => 2,
        6..=9 => 3,
        _ => 4,
    };
    step + u8::from(facts.have_count == 0)
}

/// Within the calories left before over them; then enough protein for a meal, a main food whose
/// protein isn't known, too little, and nothing known.
fn fit_key(facts: &Breakdown, request: &Request<'_>) -> (u8, u8) {
    let fit = facts.macro_fit.as_ref().and_then(|fit| fit.fit);
    let energy = match (request.remaining.kcal, fit) {
        (None, _) | (_, Some(Fit::Fits)) => 0,
        (_, Some(Fit::Over)) => 1,
        (_, None) => 2,
    };
    (energy, protein_step(facts, request))
}

/// From here on a dish brings too little protein, or nothing says it brings any.
const TOO_LITTLE: u8 = 2;

fn protein_step(facts: &Breakdown, request: &Request<'_>) -> u8 {
    let protein = facts.macro_fit.as_ref().and_then(|fit| fit.protein_g);
    match (request.meal_protein_g, protein) {
        (None, _) => 0,
        (Some(wanted), Some(has)) if has >= wanted => 0,
        (Some(wanted), Some(has)) if has * 3 >= wanted * 2 => 1,
        (Some(_), None) if facts.main_food.is_some() => 1,
        (Some(_), Some(_)) => TOO_LITTLE,
        (Some(_), None) => TOO_LITTLE + 1,
    }
}

/// Equals take turns: the same all day, another order tomorrow.
fn turn(dish: &str, turn: u64) -> u64 {
    dish.bytes().fold(
        turn.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0xcbf2_9ce4_8422_2325,
        |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3),
    )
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

/// What put a dish here, in one line: the first two facts that apply, as the order weighs them.
pub fn why(candidate: &Candidate, facts: &Breakdown, request: &Request<'_>) -> String {
    let mut out = Vec::new();
    if let Some(soon) = facts.uses_soon.first() {
        let name = soon.name.to_lowercase();
        out.push(match soon.days {
            0 => format!("Uses the {name}, best today"),
            1 => format!("Uses the {name}, best by tomorrow"),
            days => format!("Uses the {name}, {days} days left"),
        });
    }
    let missing = facts.missing.len();
    match missing {
        0 if facts.need_count > 0 => out.push("You have everything".to_owned()),
        1 => out.push("One thing to buy".to_owned()),
        2 => out.push("Two things to buy".to_owned()),
        _ => {}
    }
    if request.trains
        && let Some(minutes) = facts.minutes.filter(|m| *m > 0 && *m <= QUICK_MINUTES)
    {
        out.push(format!("{minutes} min, for a training day"));
    }
    let protein = facts.macro_fit.as_ref().and_then(|fit| fit.protein_g);
    if let (Some(wanted), Some(has)) = (request.meal_protein_g, protein)
        && has >= wanted
    {
        out.push(format!("{has} g protein"));
    }
    if facts.preferred_cuisine_rank.is_some()
        && let Some(label) = candidate.cuisine.as_deref().and_then(cuisine_label)
    {
        out.push(format!("{label}, which you like"));
    }
    if out.is_empty() {
        if let Some(minutes) = candidate.total_minutes.filter(|m| *m > 0) {
            out.push(format!("{minutes} min"));
        }
        if missing > 0 {
            out.push(format!("{missing} things to buy"));
        }
    }
    out.truncate(2);
    out.join(" · ")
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
                Some(Fit::Over) => format!("{} kcal", grouped(u64::from(kcal))),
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
        Stock::new(name, None, q(quantity), unit).unwrap()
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
    fn a_cut_is_found_by_its_food_and_its_own_name_comes_first() {
        let thighs = "Bone-in, skin-on chicken thighs";
        let found = |pantry: &Pantry, item: &str| {
            let key = match_key(item, None).unwrap();
            let names: Vec<String> = pantry
                .open()
                .batches(&key)
                .iter()
                .map(|stock| stock.key.clone())
                .collect();
            names
        };
        let plain = Pantry::new([stock("Chicken thighs", 6.0, "each")]);
        assert_eq!(found(&plain, thighs), ["chicken thigh"]);
        assert!(found(&plain, "Chicken breasts").is_empty());
        let both = Pantry::new([
            stock("Boneless, skinless chicken thighs", 6.0, "each"),
            stock(thighs, 4.0, "each"),
        ]);
        assert_eq!(found(&both, thighs), ["bone in skin on chicken thigh"]);
        assert_eq!(found(&both, "Chicken thighs").len(), 2);
        // Two lines for one food share what there is.
        let mut shelf = plain.open();
        shelf.batches("chicken thigh")[0].quantity = Quantity::from_f64(1.0);
        let left = shelf.batches("bone in chicken thigh")[0].quantity;
        assert_eq!(left, Quantity::from_f64(1.0));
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
            line_state(&line, key.as_deref(), &mut pantry.open())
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
    fn rank_by_how_much_there_is_to_buy_in_steps() {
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
        let place = |id: &str| ids(&out).iter().position(|other| *other == id).unwrap();
        assert_eq!(place("f-all-1"), 0, "nothing to buy");
        for id in ["b-half-of-2", "c-half-of-4", "d-9-of-11", "i-third-of-3"] {
            assert!((1..=4).contains(&place(id)), "{id}: one or two to buy");
        }
        for id in ["a-none-of-2", "g-none-of-1", "j-third-of-6"] {
            assert!(
                (5..=7).contains(&place(id)),
                "{id}: a few, or none of it here"
            );
        }
        assert_eq!((place("e-1-of-10"), place("h-no-lines")), (8, 9));
    }

    #[test]
    fn the_rest_decides_within_a_step_and_never_across_steps() {
        let pantry = Pantry::new([stock("Rice", 1.0, "kg")]);
        let timed = |id: &str, have, missing, minutes| {
            let mut c = covered(id, have, missing);
            c.total_minutes = Some(minutes);
            c
        };
        let candidates = [
            timed("slow", 2, 1, 60),
            timed("quick", 1, 2, 5),
            timed("big", 5, 4, 5),
        ];
        let out = suggest(&candidates, &pantry, &[], &Request::default());
        assert_eq!(ids(&out), ["quick", "slow", "big"]);
    }

    #[test]
    fn what_was_eaten_lately_waits_and_what_goes_off_comes_first() {
        let pantry = Pantry::new([stock("Rice", 1.0, "kg"), stock("Spinach", 1.0, "lb")]);
        let candidates = [
            candidate("ready", "ready", vec![named("Rice")]),
            candidate("green", "green", vec![named("Spinach"), named("Feta")]),
            candidate("again", "again", vec![named("Rice"), named("Spinach")]),
            candidate("no", "no", vec![named("Rice")]),
        ];
        let lately = [("again".to_owned(), 2), ("ready".to_owned(), 5)];
        let refused = ["no".to_owned()];
        let soon = [Soon {
            food: "spinach".into(),
            name: "Spinach".into(),
            days: 1,
        }];
        let request = Request {
            lately: &lately,
            refused: &refused,
            soon: &soon,
            ..Request::default()
        };
        let out = suggest(&candidates, &pantry, &[], &request);
        assert_eq!(ids(&out), ["green", "ready", "again"]);
        assert_eq!(
            out[0].why,
            "Uses the spinach, best by tomorrow · One thing to buy"
        );
        let asked = Request {
            q: Some("no"),
            ..request
        };
        let out = suggest(&candidates, &pantry, &[], &asked);
        assert_eq!(ids(&out), ["no"], "a search finds a refused dish");
    }

    #[test]
    fn a_training_day_wants_it_quick_and_a_meal_wants_its_protein() {
        let with = |id: &str, main: &str, minutes, protein: Option<f64>| {
            let mut c = candidate(id, id, vec![named(main)]);
            c.total_minutes = Some(minutes);
            c.servings = Some(4);
            c.per_serving = protein.and_then(|grams| per_serving(Some(500.0), Some(grams)));
            c
        };
        let candidates = [
            with("a-stew", "Beef", 90, Some(45.0)),
            with("b-noodles", "Egg noodles", 15, Some(11.0)),
            with("c-tacos", "Ground beef", 25, Some(34.0)),
            with("d-chicken", "Chicken", 25, None),
        ];
        let run = |request: &Request<'_>| {
            let out = suggest(&candidates, &Pantry::default(), &[], request);
            let first = out[0].why.clone();
            let ids: Vec<String> = ids(&out).into_iter().map(str::to_owned).collect();
            (ids, first)
        };
        let protein = Request {
            meal_protein_g: Some(30),
            ..Request::default()
        };
        // No calorie target is needed for protein to count.
        let (order, _) = run(&protein);
        assert_eq!(order, ["c-tacos", "a-stew", "d-chicken", "b-noodles"]);
        let (order, why) = run(&Request {
            trains: true,
            ..protein.clone()
        });
        assert_eq!(order, ["c-tacos", "d-chicken", "a-stew", "b-noodles"]);
        assert_eq!(why, "One thing to buy · 25 min, for a training day");
        let (order, _) = run(&Request {
            last_main: Some(MainFood::Beef),
            ..protein
        });
        assert_eq!(order[0], "d-chicken", "beef was last time");
    }

    #[test]
    fn equals_take_turns_from_day_to_day() {
        let candidates: Vec<Candidate> = (0..8)
            .map(|n| {
                candidate(
                    &format!("dish-{n}"),
                    &format!("dish-{n}"),
                    vec![named("Leek")],
                )
            })
            .collect();
        let first = |turn| {
            let request = Request {
                turn,
                ..Request::default()
            };
            suggest(&candidates, &Pantry::default(), &[], &request)[0]
                .candidate
                .recipe_id
                .clone()
        };
        assert_eq!(first(3), first(3));
        let firsts: HashSet<String> = (0..8).map(first).collect();
        assert!(firsts.len() >= 3, "{firsts:?}");
    }

    #[test]
    fn the_main_food_is_the_meat_and_not_its_stock() {
        let main = |lines: &[&str]| {
            let lines = lines.iter().map(|line| named(line)).collect();
            candidate("c", "c", lines).main_food()
        };
        assert_eq!(main(&["Chicken stock", "Lentils"]), Some(MainFood::Beans));
        assert_eq!(
            main(&["Eggs", "Black beans", "Chorizo"]),
            Some(MainFood::Pork)
        );
        assert_eq!(main(&["Green beans", "Eggs"]), Some(MainFood::Eggs));
        assert_eq!(main(&["Fish sauce", "Rice"]), None);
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
        assert_eq!(out[2].reasons, ["+60 g protein", "900 kcal"]);

        let unknown = suggest(&candidates, &Pantry::default(), &[], &Request::default());
        let over = unknown.iter().find(|s| s.candidate.recipe_id == "a-over");
        assert_eq!(over.unwrap().reasons, ["+60 g protein"]);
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
    fn rank_by_time_with_unknown_last() {
        let with = |id: &str, minutes: Option<u32>| {
            let mut c = candidate(id, id, vec![]);
            c.total_minutes = minutes;
            c
        };
        let candidates = [
            with("a-unknown", None),
            with("b-slow", Some(60)),
            with("c-fast", Some(20)),
        ];
        let out = suggest(&candidates, &Pantry::default(), &[], &Request::default());
        assert_eq!(ids(&out), ["c-fast", "b-slow", "a-unknown"]);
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
        assert_eq!(Meal::at_hour(23), Meal::Dinner);
        assert_eq!(Meal::at_hour(1), Meal::Dinner);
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
                avoid: None,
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
                avoid: None,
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
                avoid: None,
                ..Request::default()
            },
        );
        assert_eq!(ids(&cook_now), ["boiled-egg"]);
    }

    #[test]
    fn a_kind_of_salt_or_water_is_that_staple() {
        let staples = Staples::new(&default_pantry_staples());
        let is = |line: &str| {
            let key = match_key(line, None).unwrap();
            staples.contains(&key)
        };
        for line in [
            "Salt",
            "Kosher salt",
            "Fine sea salt",
            "Boiling water",
            "Salt and pepper",
            "Salt and black pepper",
            "Freshly ground black pepper",
        ] {
            assert!(is(line), "{line}");
        }
        for line in [
            "Garlic salt",
            "Celery salt",
            "Coconut water",
            "Red pepper",
            "Rose water",
        ] {
            assert!(!is(line), "{line}");
        }
        let only_salt = Staples::new(&["Salt".to_owned()]);
        assert!(!only_salt.contains("salt pepper"), "pepper isn't one here");
        assert!(!Staples::new(&["Kosher salt".to_owned()]).contains("salt"));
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
