//! Dinners for the days ahead: a few dishes to cook, and their leftovers in between.
//!
//! Each evening in turn is given
//! 1. what the owner already chose for it,
//! 2. else leftovers, when a cooked dish still has servings, is no older than
//!    [`LEFTOVER_DAYS`], and wasn't dinner the evening before,
//! 3. else the first dish by the same order suggestions have (`suggest`), with everything the
//!    earlier dishes use and leave over already counted.
//!
//! A dish is dinner twice at most: what is left after that is lunch. Nobody has to follow it.

use jiff::{ToSpan, civil::Date};
use serde::{Deserialize, Serialize};

use crate::{
    groceries::{self, Cooking, FoodWeights, Sold},
    intake::beside_shakes,
    kitchen::Stock,
    portions::{Made, made},
    suggest::{
        Candidate, MainFood, PackagePrice, Pantry, Past, Request, Staples, is_tender, suggest,
    },
};

/// How long cooked food keeps in the fridge (USDA: 3 to 4 days).
pub const LEFTOVER_DAYS: i32 = 4;
/// How long it keeps its taste in the freezer (USDA: 2 to 6 months).
pub const FROZEN_DAYS: i32 = 90;
/// A dish comes back after this many days.
pub const LATELY_DAYS: u8 = 10;
pub(crate) const EVENINGS_A_DISH: usize = 2;
/// Dishes a week that may be ones they come back to.
const LIKED_A_WEEK: usize = 2;
/// From this many days after the shop, tender vegetables from it are at the end of their days.
const TENDER_DAYS: i32 = 5;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Dinner {
    #[serde(rename_all = "camelCase")]
    Cook { recipe_id: String },
    #[serde(rename_all = "camelCase")]
    Leftovers { recipe_id: String },
    /// Eating out, or nothing planned.
    Out,
}

#[derive(Clone, Debug)]
pub struct Evening {
    pub date: Date,
    pub trains: bool,
    /// Protein that shakes bring that day, in grams.
    pub shakes_g: u32,
    /// The most a dish may take. `None` when nobody said.
    pub minutes: Option<u32>,
    /// What the owner chose.
    pub chosen: Option<Dinner>,
    /// Recipes swapped away for this evening.
    pub not: Vec<String>,
    /// They were out on this day of the last weeks, so many in a row: nothing is planned for it.
    pub often_out: Option<u8>,
}

/// A cooked dish with servings left.
#[derive(Clone, Debug)]
pub struct Kept {
    pub recipe_id: String,
    pub servings: u32,
    pub cooked: Date,
    pub frozen: bool,
    /// Evenings it was dinner already, with the one it was cooked.
    pub evenings: usize,
}

pub struct Ahead<'a> {
    pub candidates: &'a [Candidate],
    pub stocks: Vec<Stock>,
    pub sold: &'a [Sold],
    pub weights: &'a FoodWeights,
    pub kept: Vec<Kept>,
    /// The recipe that was dinner on the evening before the first one.
    pub yesterday: Option<String>,
    pub evenings: Vec<Evening>,
    /// They shop before the first evening. Otherwise it goes with what is in the kitchen.
    pub shops_first: bool,
    /// Everything but what changes from evening to evening.
    pub request: Request<'a>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Planned {
    pub date: Date,
    pub dinner: Dinner,
    pub why: String,
    pub chosen: bool,
    /// For a dish to cook: how much of the recipe, and what that makes.
    pub made: Option<Made>,
}

impl Planned {
    /// How much of the recipe is made, in thousandths.
    pub fn scale_milli(&self) -> u32 {
        self.made.map_or(1000, |made| made.scale_milli)
    }
}

struct Cooked {
    recipe_id: String,
    left: u32,
    cooked: Date,
    evenings: usize,
    frozen: bool,
}

struct State<'a> {
    ahead: &'a Ahead<'a>,
    stocks: Vec<Stock>,
    cooked: Vec<Cooked>,
    lately: Vec<(String, u8)>,
    main: Option<MainFood>,
    yesterday: Option<String>,
    /// Foods bought for these days.
    buying: Vec<String>,
    /// Dishes in it that they come back to.
    liked: usize,
    /// Names of the dishes in it (`spelling`).
    names: Vec<String>,
}

/// "Fettuccine Alfredo" and "Fettucine alfredo" are one dish to whoever eats them.
fn spelling(name: &str) -> String {
    let mut letters: Vec<char> = name
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    letters.dedup();
    letters.into_iter().collect()
}

impl State<'_> {
    fn eaters(&self) -> u32 {
        self.ahead.request.eaters.unwrap_or(1).max(1)
    }

    fn made(&self, recipe: &Candidate) -> Option<Made> {
        let evenings = self.past(&recipe.dish_id).evenings();
        made(recipe, self.ahead.request.eaters?, evenings)
    }

    fn past(&self, dish: &str) -> Past {
        let past = self.ahead.request.past;
        past.and_then(|past| past.get(dish).copied())
            .unwrap_or_default()
    }

    fn candidate(&self, recipe_id: &str) -> Option<&Candidate> {
        let mut all = self.ahead.candidates.iter();
        all.find(|candidate| candidate.recipe_id == recipe_id)
    }

    fn after_shop(&self, date: Date) -> i32 {
        let first = self.ahead.evenings.first().map_or(date, |first| first.date);
        (date - first).get_days()
    }

    /// Whether these leftovers will be there: a skipped dish leaves none.
    fn has_left(&self, dinner: &Dinner) -> bool {
        match dinner {
            Dinner::Leftovers { recipe_id } => {
                let mut all = self.cooked.iter();
                all.any(|dish| dish.recipe_id == *recipe_id && dish.left >= self.eaters())
            }
            Dinner::Cook { .. } | Dinner::Out => true,
        }
    }

    fn leftovers(&self, evening: &Evening) -> Option<&Cooked> {
        // The freezer is for an evening with training: it can wait for one.
        let keeps = |dish: &Cooked| match dish.frozen {
            true if evening.trains => FROZEN_DAYS,
            true => 0,
            false => LEFTOVER_DAYS,
        };
        self.cooked
            .iter()
            .filter(|dish| {
                dish.left >= self.eaters()
                    && dish.evenings < EVENINGS_A_DISH
                    && (evening.date - dish.cooked).get_days() <= keeps(dish)
                    && self.yesterday.as_ref() != Some(&dish.recipe_id)
                    && !evening.not.contains(&dish.recipe_id)
            })
            .min_by_key(|dish| (dish.frozen, dish.cooked))
    }

    fn first(&self, evening: &Evening) -> Option<(String, String)> {
        // Refused for this evening, or dinner on another one.
        let mut refused = self.ahead.request.refused.to_vec();
        for recipe in &evening.not {
            refused.extend(self.candidate(recipe).map(|c| c.dish_id.clone()));
        }
        let mut lately = self.ahead.request.lately.to_vec();
        lately.extend(self.lately.iter().cloned());
        let day = evening.date.day_of_year().unsigned_abs();
        let request = Request {
            refused: &refused,
            lately: &lately,
            last_main: self.main,
            trains: evening.trains,
            shops_first: self.ahead.shops_first,
            long_after_shop: self.ahead.shops_first && self.after_shop(evening.date) >= TENDER_DAYS,
            max_minutes: evening.minutes.or(self.ahead.request.max_minutes),
            turn: self.ahead.request.turn ^ u64::from(day),
            buying: &self.buying,
            liked_first: self.liked < LIKED_A_WEEK,
            meal_protein_g: beside_shakes(self.ahead.request.meal_protein_g, evening.shakes_g),
            ..self.ahead.request.clone()
        };
        let day = evening.date.to_string();
        let good = |stock: &&Stock| stock.expires_on.as_ref().is_none_or(|date| *date >= day);
        let pantry = Pantry::new(self.stocks.iter().filter(good).cloned());
        let prices: Vec<_> = self
            .ahead
            .sold
            .iter()
            .filter_map(|one| {
                Some(PackagePrice {
                    key: one.food.clone(),
                    amount: one.amount.quantity,
                    unit: one.amount.unit.clone(),
                    cents: one.price?.cents,
                })
            })
            .collect();
        suggest(self.ahead.candidates, &pantry, &prices, &request)
            .into_iter()
            // A pot for a crowd is something to choose, not what an evening brings.
            .filter(|found| {
                let made = found.breakdown.made;
                made.is_none_or(|made| !made.batch && !made.few)
            })
            // A dish of the last days is better than none, but not one of this very plan, nor the
            // same under another spelling.
            .find(|found| {
                let name = spelling(&found.candidate.name);
                !self.names.contains(&name)
                    && !(self.lately.iter()).any(|(dish, _)| *dish == found.candidate.dish_id)
            })
            .map(|found| (found.candidate.recipe_id.clone(), found.why))
    }

    /// Cooking takes its ingredients, and what is bought for it leaves the rest of its packages.
    fn cook(&mut self, recipe_id: &str, date: Date) -> Option<Made> {
        let candidate = self.candidate(recipe_id)?.clone();
        let made = self.made(&candidate);
        let scale = made.map_or(1000, |made| made.scale_milli);
        let staples = Staples::new(self.ahead.request.pantry_staples);
        let pantry = Pantry::new(std::mem::take(&mut self.stocks));
        let mut shelf = pantry.open();
        let cooking = Cooking::of(&candidate, date).times(scale);
        let needs = groceries::needs(&[cooking], &mut shelf, &staples);
        self.stocks = shelf.left();
        for need in needs.buy {
            let (sold, weights) = (self.ahead.sold, self.ahead.weights);
            let bought = groceries::purchase_of(&need, sold, weights);
            self.buying.push(need.food.clone());
            let rest = bought.and_then(|bought| groceries::rest(&need, &bought, weights));
            self.stocks.extend(rest.map(|rest| Stock {
                // Half a head of broccoli from Monday is no dinner on Sunday.
                expires_on: is_tender(&rest.key).then(|| {
                    let bought = date.saturating_sub(self.after_shop(date).days());
                    bought.saturating_add((TENDER_DAYS - 1).days()).to_string()
                }),
                ..rest
            }));
        }
        self.main = candidate.main_food().or(self.main);
        self.liked += usize::from(self.past(&candidate.dish_id).liked());
        self.lately.push((candidate.dish_id.clone(), 0));
        self.names.push(spelling(&candidate.name));
        let eaters = self.eaters();
        // Without a number of portions there is another evening only where one can't take it all.
        let portions = match made {
            Some(made) => made.portions.unwrap_or(made.evenings * eaters),
            None => candidate.servings.unwrap_or(eaters),
        };
        self.cooked.push(Cooked {
            recipe_id: recipe_id.to_owned(),
            left: portions.saturating_sub(eaters),
            cooked: date,
            evenings: 1,
            frozen: false,
        });
        made
    }
}

/// One dinner for each evening that has any.
pub fn plan(ahead: &Ahead<'_>) -> Vec<Planned> {
    let mut state = State {
        stocks: ahead.stocks.clone(),
        cooked: ahead
            .kept
            .iter()
            .map(|kept| Cooked {
                recipe_id: kept.recipe_id.clone(),
                left: kept.servings,
                cooked: kept.cooked,
                // After weeks in the freezer it is something else again.
                evenings: if kept.frozen { 1 } else { kept.evenings },
                frozen: kept.frozen,
            })
            .collect(),
        lately: Vec::new(),
        main: ahead.request.last_main,
        yesterday: ahead.yesterday.clone(),
        buying: Vec::new(),
        liked: 0,
        names: Vec::new(),
        ahead,
    };
    // A dish chosen for later isn't offered before it.
    for evening in &ahead.evenings {
        if let Some(Dinner::Cook { recipe_id }) = &evening.chosen
            && let Some(candidate) = state.candidate(recipe_id)
        {
            let dish = candidate.dish_id.clone();
            state.lately.push((dish, 0));
        }
    }
    let mut out = Vec::new();
    for evening in &ahead.evenings {
        let chosen = evening
            .chosen
            .as_ref()
            .filter(|dinner| state.has_left(dinner));
        let (dinner, why, chosen) = match (chosen, evening.often_out) {
            (Some(dinner), _) => (dinner.clone(), String::new(), true),
            (None, Some(weeks)) => {
                let day = evening.date.strftime("%A");
                let why = format!("You didn't cook on the last {weeks} {day}s");
                (Dinner::Out, why, false)
            }
            (None, None) => {
                if let Some(dish) = state.leftovers(evening) {
                    let recipe_id = dish.recipe_id.clone();
                    let days = (evening.date - dish.cooked).get_days();
                    let why = match days {
                        _ if dish.frozen => "From your freezer, for a training day".to_owned(),
                        1 => "Cooked the day before".to_owned(),
                        days => format!("Cooked {days} days before"),
                    };
                    (Dinner::Leftovers { recipe_id }, why, false)
                } else if let Some((recipe_id, why)) = state.first(evening) {
                    (Dinner::Cook { recipe_id }, why, false)
                } else {
                    state.yesterday = None;
                    continue;
                }
            }
        };
        let eaters = state.eaters();
        let mut made = None;
        match &dinner {
            Dinner::Cook { recipe_id } => {
                made = state.cook(recipe_id, evening.date);
                state.yesterday = Some(recipe_id.clone());
            }
            Dinner::Leftovers { recipe_id } => {
                let dish = state.cooked.iter_mut().find(|d| d.recipe_id == *recipe_id);
                if let Some(dish) = dish {
                    dish.left = dish.left.saturating_sub(eaters);
                    dish.evenings += 1;
                }
                state.yesterday = Some(recipe_id.clone());
            }
            Dinner::Out => state.yesterday = None,
        }
        // Lunch the next day is what is left, the oldest first.
        let lunch = state
            .cooked
            .iter_mut()
            .filter(|dish| {
                // Enough stays for its second evening.
                let kept = eaters * u32::from(dish.evenings < EVENINGS_A_DISH);
                dish.left > kept && dish.cooked < evening.date && !dish.frozen
            })
            .min_by_key(|dish| dish.cooked);
        if let Some(dish) = lunch {
            dish.left = dish.left.saturating_sub(eaters);
        }
        out.push(Planned {
            date: evening.date,
            dinner,
            why,
            chosen,
            made,
        });
    }
    out
}
