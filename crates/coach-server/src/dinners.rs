//! Dinners for the days ahead and what to buy for them (`/v1/dinners`). Everything is a
//! suggestion until the owner settles on it, and nothing gets on the shopping list by itself.
//!
//! - `GET /?minutes=` → the next days, each with a dinner and why, and what they need.
//! - `PUT /{day} {kind, recipeId?}` → what the owner wants that day: `cook` or `leftovers` of a
//!   recipe, or `out`. `DELETE /{day}` → back to a suggestion.
//! - `POST /{day}/swap {recipeId, minutes?}` → something else instead of this.
//! - `POST /list {foods, minutes?}` → settles the dinners and puts these foods on the shopping
//!   list. Doing it twice adds nothing.
//! - `GET /refused`, `PUT /refused/{dishId}`, `DELETE /refused/{dishId}` → dishes never to
//!   suggest again.

pub mod tonight;

use std::collections::{HashMap, HashSet};

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post, put},
};
use coach_core::actions::parse::{DinnersAhead, EveningKind, EveningRef, FoodRef};
use coach_core::dinners::{self, Ahead, Dinner, Evening, Kept};
use coach_core::foods;
use coach_core::groceries::{
    self, Aisle, Amount, Cooking, Cost, Doubt, FoodWeights, Need, Needs, Purchase, Sold,
};
use coach_core::kitchen::{COUNT_UNIT, SizeSource};
use coach_core::portions::{Made, part_name};
use coach_core::suggest::{
    Candidate, Meal, NutritionBasis, Pantry, Remaining, Request, Staples, suggest,
};
use coach_core::units::{Quantity, canonical_unit};
use drizzle::core::{
    asc, desc,
    expr::{and, eq, gte, is_not_null, is_null},
};
use jiff::{ToSpan, civil::Date};
use serde::{Deserialize, Serialize};

use crate::clock;
use crate::money::Money;
use crate::pantry::stock::{self, Products};
use crate::recipes::happened::often_out;
use crate::recipes::store::image_url;
use crate::recipes::suggest::{DINNER_KCAL, Loaded, load};
use crate::shopping;
use crate::storage::{
    CoachDb, DbResult, InsertDinner, InsertRefusedDish, Schema, SelectCook, SelectDinner,
    SelectDish, SelectPantryItem, SelectRecipe, SelectRefusedDish, StorageError, Tx, now, nullable,
};

type Reply = (StatusCode, String);

const DAYS: i32 = 7;

pub fn routes(db: CoachDb, money: Money) -> Router {
    Router::new()
        .route("/", get(read))
        .route("/list", post(make_list))
        .route("/refused", get(refused))
        .route("/refused/{dish_id}", put(refuse).delete(take_back))
        .route("/{day}", put(choose).delete(unchoose))
        .route("/{day}/swap", post(swap))
        .with_state(Planner { db, money })
}

#[derive(Clone)]
struct Planner {
    db: CoachDb,
    money: Money,
}

fn invalid(message: impl Into<String>) -> Reply {
    (StatusCode::UNPROCESSABLE_ENTITY, message.into())
}

fn unavailable(error: StorageError) -> Reply {
    eprintln!("Dinners unavailable: {error}");
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "Couldn't open your dinners. Try again.".into(),
    )
}

// ---- What the shop sells, as far as the owner bought it ----

/// Packages from receipts, else what was in the kitchen, without a price: "1 can" with what the
/// owner said it holds, or what its label says.
pub fn sold(tx: &Tx<'_>, s: Schema, today: Date) -> DbResult<Vec<Sold>> {
    let mut sold = groceries::sold(crate::prices::observations(tx, s)?, today);
    let products = Products::load(tx, s)?;
    let items: Vec<SelectPantryItem> = tx
        .select(())
        .from(s.pantry_item)
        .r#where(is_null(s.pantry_item.cook_id))
        .order_by(desc(s.pantry_item.added_at))
        .all()?;
    for item in &items {
        let food = shopping::food_key(&item.name);
        let holds = stock::size(item, products.of(item))
            // What such a package usually holds is known without this one.
            .filter(|size| !matches!(size.source, SizeSource::Usual { .. }));
        if let Some(holds) = holds.filter(|_| item.unit != COUNT_UNIT) {
            let same = |one: &&mut Sold| one.food == food && one.amount.unit == item.unit;
            match sold.iter_mut().find(same) {
                Some(one) => {
                    one.holds.get_or_insert(holds);
                }
                None => sold.push(Sold {
                    food,
                    amount: Amount {
                        quantity: Quantity::ONE,
                        unit: item.unit.clone(),
                    },
                    holds: Some(holds),
                    price: None,
                }),
            }
            continue;
        }
        let package = products.of(item).and_then(|product| {
            let label = product.payload.package_size.as_ref()?;
            Some(Amount {
                quantity: Quantity::from_f64(label.amount?).filter(|amount| !amount.is_zero())?,
                unit: canonical_unit(label.unit.as_deref()?)?,
            })
        });
        let known = |food: &str, amount: &Amount| {
            sold.iter()
                .any(|one: &Sold| one.food == food && one.amount.unit == amount.unit)
        };
        if let Some(amount) = package.filter(|amount| !known(&food, amount)) {
            sold.push(Sold {
                food,
                amount,
                holds: None,
                price: None,
            });
        }
    }
    Ok(sold)
}

// ---- The days ahead ----

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DishView {
    dish_id: String,
    recipe_id: String,
    name: String,
    image_url: Option<String>,
    total_minutes: Option<u32>,
    servings: Option<u32>,
    /// The owner said how many it feeds; the recipe doesn't.
    servings_said: bool,
    /// About what is in all of it as it is made, when nobody says how many it feeds.
    whole: Option<WholeView>,
    /// How much of it is made, for a dish to cook.
    made: Option<MadeView>,
    /// Protein and calories are worked out where the recipe leaves something open.
    about: bool,
    /// What it takes most of by weight, to say how many it feeds from. Empty when the recipe
    /// says that itself.
    takes: Vec<Takes>,
    protein_g: Option<u32>,
    kcal: Option<u32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct WholeView {
    kcal: Option<u32>,
    protein_g: Option<u32>,
}

/// How much of a recipe is made for who eats.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MadeView {
    /// Against what the recipe says: 0.5 is half of it.
    scale: f64,
    /// "half", or null for all of it.
    part: Option<&'static str>,
    /// Null when neither the recipe nor the owner says how many it feeds.
    portions: Option<u32>,
    /// Portions for the freezer.
    freeze: u32,
}

#[derive(Debug, PartialEq, Serialize)]
struct Takes {
    name: String,
    amount: Amount,
}

/// At most two foods, the heaviest first, as the recipe has them.
fn takes(candidate: &Candidate) -> Vec<Takes> {
    let mut weighed: Vec<(Quantity, Takes)> = candidate
        .lines
        .iter()
        .filter_map(|line| {
            let (quantity, unit) = (line.quantity?, line.unit.clone()?);
            let grams = quantity.convert(&unit, "g")?;
            let name = line.item.clone()?;
            let amount = Amount { quantity, unit };
            (!grams.is_zero()).then_some((grams, Takes { name, amount }))
        })
        .collect();
    weighed.sort_by_key(|(grams, _)| std::cmp::Reverse(*grams));
    weighed
        .into_iter()
        .map(|(_, takes)| takes)
        .take(2)
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Kind {
    Cook,
    Leftovers,
    Out,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Cook => "cook",
            Self::Leftovers => "leftovers",
            Self::Out => "out",
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DayView {
    day: Date,
    trains: bool,
    /// Null when nothing fits.
    kind: Option<Kind>,
    dish: Option<DishView>,
    why: String,
    /// The owner settled on it.
    chosen: bool,
    /// It was cooked already.
    done: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BuyView {
    food: String,
    /// What a store calls it.
    name: String,
    /// The recipe's own word, when that is another one.
    said: Option<String>,
    amount: Option<Amount>,
    /// The dishes that need it.
    dishes: Vec<String>,
    aisle: Aisle,
    /// Null when no package of it is known.
    purchase: Option<Purchase>,
    /// Meat or fish that won't keep until it is cooked, or more than the dishes take.
    freeze: bool,
    /// It is on the shopping list already.
    listed: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CheckView {
    food: String,
    name: String,
    line: String,
    doubt: Doubt,
    dishes: Vec<String>,
    listed: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct WeekView {
    /// How many people it is for, and whether the owner said so.
    eaters: u32,
    eaters_said: bool,
    /// The USDA foods protein and calories are worked out from are here.
    foods_known: bool,
    days: Vec<DayView>,
    /// Pots for many evenings, to choose for a day with time.
    big: Vec<BigView>,
    /// By aisle.
    buy: Vec<BuyView>,
    /// There, but maybe not enough or not good any more.
    check: Vec<CheckView>,
    cost: Cost,
    /// What is left for groceries this month, in cents. Null when the budget doesn't say.
    budget_left_cents: Option<i64>,
}

/// A dish that makes more than is eaten from the fridge.
#[derive(Debug, Serialize)]
struct BigView {
    dish: DishView,
    /// The first day without training that nothing is settled for.
    day: Date,
}

/// The week as it was worked out, to show it or to make a list of it.
struct Week {
    eaters: u32,
    eaters_said: bool,
    foods_known: bool,
    big: Vec<BigView>,
    days: Vec<DayView>,
    needs: Needs,
    bought: Vec<Option<Purchase>>,
    /// The day each recipe is cooked.
    cooked_on: HashMap<String, Date>,
    names: HashMap<String, String>,
}

fn kept(tx: &Tx<'_>, s: Schema, today: Date, dinners: &[SelectDinner]) -> DbResult<Vec<Kept>> {
    let rows: Vec<(SelectPantryItem, SelectCook)> = tx
        .select(())
        .from(s.pantry_item)
        .inner_join((s.cook, eq(s.pantry_item.cook_id, s.cook.id)))
        .r#where(is_null(s.pantry_item.deleted_at))
        .all()?;
    Ok(rows
        .into_iter()
        .filter_map(|(item, cook)| {
            let servings = item.quantity_milli.unwrap_or(0) / 1000;
            let day = cook.day?;
            let again = |dinner: &&SelectDinner| {
                dinner.kind.as_deref() == Some(Kind::Leftovers.as_str())
                    && dinner.recipe_id.as_ref() == Some(&cook.recipe_id)
                    && dinner.day > day
                    && dinner.day < today.to_string()
            };
            Some(Kept {
                evenings: 1 + dinners.iter().filter(again).count(),
                servings: u32::try_from(servings).ok().filter(|left| *left > 0)?,
                cooked: day.parse().ok()?,
                recipe_id: cook.recipe_id,
                frozen: item.location == "freezer",
            })
        })
        .collect())
}

/// What was cooked on a day, in order.
pub(crate) fn cooks(tx: &Tx<'_>, s: Schema, day: Date) -> DbResult<Vec<SelectCook>> {
    tx.select(())
        .from(s.cook)
        .r#where((
            is_not_null(s.cook.finished_at),
            is_null(s.cook.undone_at),
            eq(s.cook.day, day.to_string()),
        ))
        .order_by(asc(s.cook.finished_at))
        .all()
}

/// The recipe cooked last on a day.
fn cooked_on(tx: &Tx<'_>, s: Schema, day: Date) -> DbResult<Option<String>> {
    let last = cooks(tx, s, day)?.into_iter().next_back();
    Ok(last.map(|cook| cook.recipe_id))
}

fn chosen(row: &SelectDinner) -> Option<Dinner> {
    let recipe_id = row.recipe_id.clone();
    match row.kind.as_deref()? {
        "cook" => Some(Dinner::Cook {
            recipe_id: recipe_id?,
        }),
        "leftovers" => Some(Dinner::Leftovers {
            recipe_id: recipe_id?,
        }),
        _ => Some(Dinner::Out),
    }
}

fn made_view(loaded: &Loaded, made: Made) -> MadeView {
    MadeView {
        scale: f64::from(made.scale_milli) / 1000.0,
        part: part_name(made.scale_milli),
        portions: made.portions,
        freeze: made.to_freeze(loaded.eaters),
    }
}

/// How much of a recipe to make, in thousandths: as planned when it is one of the dinners ahead,
/// else all of it.
pub fn scale_of(tx: &Tx<'_>, s: Schema, recipe_id: &str) -> DbResult<u32> {
    let today = clock::today();
    // A dinner of yesterday is still cooked after midnight.
    let rows: Vec<SelectDinner> = tx
        .select(())
        .from(s.dinner)
        .r#where((
            gte(s.dinner.day, today.saturating_sub(1.day()).to_string()),
            eq(s.dinner.recipe_id, recipe_id),
            eq(s.dinner.kind, "cook"),
        ))
        .all()?;
    if rows.is_empty() {
        return Ok(1000);
    }
    let loaded = load(tx, s, today)?;
    let mut all = loaded.candidates.iter();
    let recipe = all.find(|candidate| candidate.recipe_id == recipe_id);
    Ok(recipe
        .and_then(|recipe| loaded.made(recipe))
        .map_or(1000, |made| made.scale_milli))
}

fn dish_view(loaded: &Loaded, candidate: &Candidate, made: Option<Made>) -> DishView {
    let row = loaded.rows.get(&candidate.recipe_id).map(|(row, _)| row);
    let whole = |value: Option<f64>| value.map(|value| value.round() as u32);
    let per = candidate.per_serving;
    let recipe_says = row.is_some_and(|row| row.servings.is_some());
    DishView {
        dish_id: candidate.dish_id.clone(),
        recipe_id: candidate.recipe_id.clone(),
        name: candidate.name.clone(),
        image_url: row
            .filter(|row| row.image_path.is_some())
            .map(|row| image_url(&row.id)),
        total_minutes: candidate.total_minutes.filter(|minutes| *minutes > 0),
        servings: candidate.servings,
        servings_said: row.is_some_and(|row| row.servings_owner.is_some()),
        whole: (candidate.whole.filter(|_| candidate.feeds().is_none()))
            .filter(|dish| dish.kcal.is_some() || dish.protein_g.is_some())
            .map(|dish| {
                let part = made.map_or(1.0, |made| f64::from(made.scale_milli) / 1000.0);
                let of = |value: Option<f64>| whole(value.map(|value| value * part));
                WholeView {
                    kcal: of(dish.kcal),
                    protein_g: of(dish.protein_g),
                }
            }),
        made: made.map(|made| made_view(loaded, made)),
        about: per.is_some_and(|per| per.basis == NutritionBasis::Estimated),
        takes: if recipe_says {
            Vec::new()
        } else {
            takes(candidate)
        },
        protein_g: per.and_then(|per| whole(per.protein_g)),
        kcal: per.and_then(|per| whole(per.kcal)),
    }
}

fn week(tx: &Tx<'_>, s: Schema, today: Date, minutes: Option<u32>) -> DbResult<Week> {
    let loaded = load(tx, s, today)?;
    let sold = sold(tx, s, today)?;
    let find = |id: &str| loaded.candidates.iter().find(|c| c.recipe_id == id);
    let rows: Vec<SelectDinner> = tx
        .select(())
        .from(s.dinner)
        .r#where(gte(
            s.dinner.day,
            today.saturating_sub(28.days()).to_string(),
        ))
        .all()?;
    let row_of = |day: Date| rows.iter().find(|row| row.day == day.to_string());

    // Today's dinner may be cooked already. The rest starts after it.
    let done = cooked_on(tx, s, today)?.and_then(|id| find(&id));
    let first = i32::from(done.is_some());
    let evenings: Vec<Evening> = (first..DAYS)
        .map(|n| {
            let date = today.saturating_add(n.days());
            let row = row_of(date);
            Evening {
                date,
                trains: loaded.trains_on(date),
                shakes_g: loaded.shakes_g(date),
                minutes: None,
                // A recipe that was removed since is no dinner.
                chosen: row.and_then(chosen).filter(|dinner| match dinner {
                    Dinner::Cook { recipe_id } | Dinner::Leftovers { recipe_id } => {
                        find(recipe_id).is_some()
                    }
                    Dinner::Out => true,
                }),
                not: row.map(|row| row.passed.clone()).unwrap_or_default(),
                // They asked for a suggestion that day after all.
                often_out: often_out(&rows, date).filter(|_| row.is_none()),
            }
        })
        .collect();
    let settled = evenings
        .iter()
        .any(|evening| matches!(evening.chosen, Some(Dinner::Cook { .. })));
    let yesterday = match done {
        Some(done) => Some(done.recipe_id.clone()),
        None => {
            let day = today.saturating_sub(1.day());
            cooked_on(tx, s, day)?.or_else(|| row_of(day).and_then(|row| row.recipe_id.clone()))
        }
    };

    let staples = Staples::new(&loaded.pantry_staples);
    let foods = sold.iter().map(|one| one.food.clone()).collect();
    let weights: FoodWeights = stock::food_weights(tx, s, foods)?;
    let known = loaded.request();
    let ahead = Ahead {
        candidates: &loaded.candidates,
        stocks: loaded.stocks.clone(),
        sold: &sold,
        weights: &weights,
        kept: kept(tx, s, today, &rows)?,
        yesterday,
        evenings,
        // Once the list is made, a gap is filled with what is there.
        shops_first: !settled,
        request: Request {
            meal: Some(Meal::Dinner),
            max_minutes: minutes,
            remaining: Remaining {
                kcal: loaded
                    .targets
                    .kcal
                    .map(|kcal| u64::from(kcal.high * DINNER_KCAL.0 / DINNER_KCAL.1)),
                protein_g: loaded.targets.protein_g.map(u64::from),
                ..Remaining::default()
            },
            ..known
        },
    };
    let planned = dinners::plan(&ahead);

    let mut days = Vec::new();
    if let Some(done) = done {
        days.push(DayView {
            day: today,
            trains: loaded.trains_on(today),
            kind: Some(Kind::Cook),
            dish: Some(dish_view(&loaded, done, None)),
            why: String::new(),
            chosen: true,
            done: true,
        });
    }
    let mut cooking = Vec::new();
    for evening in &ahead.evenings {
        let found = planned.iter().find(|one| one.date == evening.date);
        let (kind, dish) = match found.map(|one| &one.dinner) {
            Some(Dinner::Cook { recipe_id }) => (Some(Kind::Cook), find(recipe_id)),
            Some(Dinner::Leftovers { recipe_id }) => (Some(Kind::Leftovers), find(recipe_id)),
            Some(Dinner::Out) => (Some(Kind::Out), None),
            None => (None, None),
        };
        let made = found.and_then(|one| one.made);
        if let (Some(Kind::Cook), Some(dish)) = (kind, dish) {
            let scale = made.map_or(1000, |made| made.scale_milli);
            cooking.push(Cooking::of(dish, evening.date).times(scale));
        }
        days.push(DayView {
            day: evening.date,
            trains: evening.trains,
            kind,
            dish: dish.map(|dish| dish_view(&loaded, dish, made)),
            why: found.map(|one| one.why.clone()).unwrap_or_default(),
            chosen: found.is_some_and(|one| one.chosen),
            done: false,
        });
    }
    let big = big(&loaded, &ahead, &days);
    let pantry = Pantry::new(loaded.stocks.iter().cloned());
    let mut needs = groceries::needs(&cooking, &mut pantry.open(), &staples);
    let unit = |need: &Need| need.amount.as_ref().map(|amount| amount.unit.clone());
    needs
        .buy
        .sort_by_key(|need| groceries::aisle(&need.name, unit(need).as_deref()));
    let bought = needs
        .buy
        .iter()
        .map(|need| groceries::purchase_of(need, &sold, &weights))
        .collect();
    Ok(Week {
        eaters: loaded.eaters,
        eaters_said: loaded.eaters_said,
        foods_known: !loaded.usda.is_empty(),
        big,
        cooked_on: cooking
            .iter()
            .map(|dish| (dish.recipe_id.to_owned(), dish.on))
            .collect(),
        names: cooking
            .iter()
            .filter_map(|dish| {
                let name = find(dish.recipe_id)?.name.clone();
                Some((dish.recipe_id.to_owned(), name))
            })
            .collect(),
        days,
        needs,
        bought,
    })
}

/// How many pots to offer. A week has one day for one, if any.
const BIG: usize = 3;

/// The best dishes that make more than these people eat from the fridge, for the first free day
/// without training.
fn big(loaded: &Loaded, ahead: &Ahead<'_>, days: &[DayView]) -> Vec<BigView> {
    let free = |day: &&DayView| !day.trains && !day.chosen && !day.done;
    let Some(day) = days.iter().find(free).map(|day| day.day) else {
        return Vec::new();
    };
    let shown = |id: &str| {
        let mut all = days.iter().filter_map(|day| day.dish.as_ref());
        all.any(|dish| dish.dish_id == id)
    };
    let pantry = Pantry::new(loaded.stocks.iter().cloned());
    let request = Request {
        shops_first: true,
        ..ahead.request.clone()
    };
    suggest(ahead.candidates, &pantry, &[], &request)
        .into_iter()
        .filter(|found| found.breakdown.made.is_some_and(|made| made.batch))
        .filter(|found| found.breakdown.last_eaten_days.is_none())
        .filter(|found| !shown(&found.candidate.dish_id))
        .take(BIG)
        .map(|found| BigView {
            dish: dish_view(loaded, found.candidate, found.breakdown.made),
            day,
        })
        .collect()
}

impl Week {
    fn names(&self, recipes: &[String]) -> Vec<String> {
        recipes
            .iter()
            .filter_map(|id| self.names.get(id).cloned())
            .collect()
    }

    fn freeze(&self, need: &Need, bought: Option<&Purchase>, today: Date) -> bool {
        let last = need
            .recipes
            .iter()
            .filter_map(|id| self.cooked_on.get(id))
            .map(|day| (*day - today).get_days())
            .max();
        groceries::freeze(need, bought, last.unwrap_or(0))
    }

    fn view(self, listed: &HashSet<String>, today: Date) -> WeekView {
        let cost = groceries::cost(self.bought.iter().map(Option::as_ref));
        let buy = self
            .needs
            .buy
            .iter()
            .zip(&self.bought)
            .map(|(need, bought)| (need, bought, need.on_a_list()))
            .map(|(need, bought, (name, said))| BuyView {
                food: need.food.clone(),
                name,
                said,
                amount: need.amount.clone(),
                dishes: self.names(&need.recipes),
                aisle: groceries::aisle(
                    &need.name,
                    need.amount.as_ref().map(|amount| amount.unit.as_str()),
                ),
                freeze: self.freeze(need, bought.as_ref(), today),
                purchase: bought.clone(),
                listed: listed.contains(&need.food),
            })
            .collect();
        let check = self
            .needs
            .check
            .iter()
            .map(|check| CheckView {
                food: check.food.clone(),
                name: foods::on_a_list(&check.name, None).0,
                line: check.line.clone(),
                doubt: check.doubt,
                dishes: self.names(&check.recipes),
                listed: listed.contains(&check.food),
            })
            .collect();
        WeekView {
            eaters: self.eaters,
            eaters_said: self.eaters_said,
            foods_known: self.foods_known,
            days: self.days,
            big: self.big,
            buy,
            check,
            cost,
            budget_left_cents: None,
        }
    }
}

fn week_view(tx: &Tx<'_>, s: Schema, minutes: Option<u32>) -> DbResult<WeekView> {
    let today = clock::today();
    let listed = shopping::open_foods(tx, s)?;
    Ok(week(tx, s, today, minutes)?.view(&listed, today))
}

/// The week as "Tell the coach" reads it.
pub fn ahead(tx: &Tx<'_>, s: Schema) -> DbResult<DinnersAhead> {
    let week = week_view(tx, s, None)?;
    Ok(DinnersAhead {
        evenings: week
            .days
            .into_iter()
            .map(|day| EveningRef {
                day: day.day,
                kind: match day.kind {
                    Some(Kind::Cook) => EveningKind::Cook,
                    Some(Kind::Leftovers) => EveningKind::Leftovers,
                    Some(Kind::Out) => EveningKind::Out,
                    None => EveningKind::Open,
                },
                dish: day.dish.map(|dish| (dish.recipe_id, dish.name)),
                done: day.done,
            })
            .collect(),
        to_buy: week
            .buy
            .into_iter()
            .filter(|need| !need.listed)
            .map(|need| FoodRef {
                id: need.food,
                name: need.name,
                about: None,
            })
            .collect(),
    })
}

impl Planner {
    async fn with_budget(&self, mut view: WeekView) -> Json<WeekView> {
        view.budget_left_cents = self.money.groceries_left().await.map(|left| left / 10);
        Json(view)
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    /// The most a dish may take.
    #[serde(default)]
    minutes: Option<u32>,
}

fn check_minutes(minutes: Option<u32>) -> Result<Option<u32>, Reply> {
    if minutes.is_some_and(|minutes| !(5..=1440).contains(&minutes)) {
        return Err(invalid("Enter a time limit from 5 to 1440 minutes."));
    }
    Ok(minutes)
}

async fn read(
    State(planner): State<Planner>,
    Query(asked): Query<Asked>,
) -> Result<Json<WeekView>, Reply> {
    let minutes = check_minutes(asked.minutes)?;
    let view = planner
        .db
        .read(move |tx, s| week_view(tx, s, minutes))
        .await
        .map_err(unavailable)?;
    Ok(planner.with_budget(view).await)
}

// ---- Settling and swapping ----

fn valid_day(day: &str) -> Result<Date, Reply> {
    let today = clock::today();
    day.parse::<Date>()
        .ok()
        .filter(|date| day.len() == 10 && *date >= today && (*date - today).get_days() < DAYS)
        .ok_or_else(|| invalid("Choose one of the next seven days."))
}

fn save(
    tx: &Tx<'_>,
    s: Schema,
    day: Date,
    dinner: Option<(Kind, Option<&str>)>,
    pass: Option<&str>,
) -> DbResult<()> {
    let day = day.to_string();
    let before: Option<SelectDinner> = tx
        .select(())
        .from(s.dinner)
        .r#where(eq(s.dinner.day, &day))
        .get()?;
    let mut passed = before.map(|row| row.passed).unwrap_or_default();
    if let Some(recipe) = pass
        && !passed.iter().any(|known| known == recipe)
    {
        passed.push(recipe.to_owned());
    }
    if let Some((_, Some(recipe))) = dinner {
        passed.retain(|known| known != recipe);
    }
    tx.delete(s.dinner)
        .r#where(eq(s.dinner.day, &day))
        .execute()?;
    let (kind, recipe) = dinner.unzip();
    tx.insert(s.dinner)
        .values([InsertDinner::new(day, passed, now())
            .with_kind(nullable(kind.map(Kind::as_str)))
            .with_recipe_id(nullable(recipe.flatten()))])
        .execute()?;
    Ok(())
}

fn has_recipe(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<bool> {
    let row: Option<SelectRecipe> = tx
        .select(())
        .from(s.recipe)
        .r#where(and(eq(s.recipe.id, id), is_null(s.recipe.deleted_at)))
        .get()?;
    Ok(row.is_some())
}

fn no_recipe() -> Reply {
    (StatusCode::NOT_FOUND, "Unknown recipe.".into())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Choice {
    kind: Kind,
    #[serde(default)]
    recipe_id: Option<String>,
}

async fn choose(
    State(planner): State<Planner>,
    Path(day): Path<String>,
    Json(input): Json<Choice>,
) -> Result<StatusCode, Reply> {
    let day = valid_day(&day)?;
    if (input.kind == Kind::Out) == input.recipe_id.is_some() {
        return Err(invalid("Choose a recipe, or that you're not cooking."));
    }
    planner
        .db
        .write(move |tx, s| {
            if let Some(id) = &input.recipe_id
                && !has_recipe(tx, s, id)?
            {
                return Ok(Err(no_recipe()));
            }
            save(
                tx,
                s,
                day,
                Some((input.kind, input.recipe_id.as_deref())),
                None,
            )?;
            Ok(Ok(StatusCode::NO_CONTENT))
        })
        .await
        .map_err(unavailable)?
}

async fn unchoose(
    State(planner): State<Planner>,
    Path(day): Path<String>,
) -> Result<StatusCode, Reply> {
    let day = valid_day(&day)?;
    planner
        .db
        .write(move |tx, s| {
            tx.delete(s.dinner)
                .r#where(eq(s.dinner.day, day.to_string()))
                .execute()?;
            Ok(StatusCode::NO_CONTENT)
        })
        .await
        .map_err(unavailable)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Swap {
    recipe_id: String,
}

async fn swap(
    State(planner): State<Planner>,
    Path(day): Path<String>,
    Json(input): Json<Swap>,
) -> Result<StatusCode, Reply> {
    let day = valid_day(&day)?;
    planner
        .db
        .write(move |tx, s| {
            if !has_recipe(tx, s, &input.recipe_id)? {
                return Ok(Err(no_recipe()));
            }
            save(tx, s, day, None, Some(&input.recipe_id))?;
            Ok(Ok(StatusCode::NO_CONTENT))
        })
        .await
        .map_err(unavailable)?
}

// ---- The list ----

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MakeList {
    /// Which foods to put on the list, by key.
    foods: Vec<String>,
    #[serde(default)]
    minutes: Option<u32>,
}

#[derive(Debug, Serialize)]
struct ListMade {
    added: usize,
    /// On the list before, whatever put it there.
    already: usize,
}

async fn make_list(
    State(planner): State<Planner>,
    Json(input): Json<MakeList>,
) -> Result<Json<ListMade>, Reply> {
    let minutes = check_minutes(input.minutes)?;
    planner
        .db
        .write(move |tx, s| {
            let week = week(tx, s, clock::today(), minutes)?;
            for day in week.days.iter().filter(|day| !day.done) {
                if let Some(kind) = day.kind {
                    let recipe = day.dish.as_ref().map(|dish| dish.recipe_id.as_str());
                    save(tx, s, day.day, Some((kind, recipe)), None)?;
                }
            }
            let wanted: HashSet<&str> = input.foods.iter().map(String::as_str).collect();
            let checked = week.needs.check.iter().map(|check| Need {
                food: check.food.clone(),
                name: check.name.clone(),
                amount: None,
                recipes: check.recipes.clone(),
            });
            let mut made = ListMade {
                added: 0,
                already: 0,
            };
            for need in week.needs.buy.iter().cloned().chain(checked) {
                if !wanted.contains(need.food.as_str()) {
                    continue;
                }
                if shopping::add_for_dinners(tx, s, need)? {
                    made.added += 1;
                } else {
                    made.already += 1;
                }
            }
            Ok(made)
        })
        .await
        .map(Json)
        .map_err(unavailable)
}

// ---- Dishes never to suggest ----

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RefusedView {
    dish_id: String,
    name: String,
}

async fn refused(State(planner): State<Planner>) -> Result<Json<Vec<RefusedView>>, Reply> {
    planner
        .db
        .read(|tx, s| {
            let rows: Vec<(SelectRefusedDish, SelectDish)> = tx
                .select(())
                .from(s.refused_dish)
                .inner_join((s.dish, eq(s.refused_dish.dish_id, s.dish.id)))
                .order_by(asc(s.dish.name))
                .all()?;
            Ok(rows
                .into_iter()
                .map(|(_, dish)| RefusedView {
                    dish_id: dish.id,
                    name: dish.name,
                })
                .collect())
        })
        .await
        .map(Json)
        .map_err(unavailable)
}

async fn refuse(
    State(planner): State<Planner>,
    Path(dish_id): Path<String>,
) -> Result<StatusCode, Reply> {
    planner
        .db
        .write(move |tx, s| {
            let dish: Option<SelectDish> = tx
                .select(())
                .from(s.dish)
                .r#where(eq(s.dish.id, &dish_id))
                .get()?;
            if dish.is_none() {
                return Ok(Err((StatusCode::NOT_FOUND, "Unknown dish.".into())));
            }
            tx.insert(s.refused_dish)
                .values([InsertRefusedDish::new(dish_id, now())])
                .on_conflict_do_nothing()
                .execute()?;
            Ok(Ok(StatusCode::NO_CONTENT))
        })
        .await
        .map_err(unavailable)?
}

async fn take_back(
    State(planner): State<Planner>,
    Path(dish_id): Path<String>,
) -> Result<StatusCode, Reply> {
    planner
        .db
        .write(move |tx, s| {
            tx.delete(s.refused_dish)
                .r#where(eq(s.refused_dish.dish_id, dish_id))
                .execute()?;
            Ok(StatusCode::NO_CONTENT)
        })
        .await
        .map_err(unavailable)
}

#[cfg(test)]
mod library_amounts;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod weeks;
