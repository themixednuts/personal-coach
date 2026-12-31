//! What to buy for some recipes, as one list.
//!
//! The recipes go through the kitchen one after the other, so two that need an onion don't both
//! count on the same one. What is there but can't be measured against the recipe ("some rice")
//! is something to check, never something to buy.
//!
//! A package size is one the owner bought before ([`Sold`]), else one a named source states
//! (`crate::packages`); without either the list says how much is needed and nothing about
//! packages. A price is the last one paid, with its day, and none after `pricing::MAX_AGE_DAYS`.
//! Nothing here is guessed.

use std::collections::HashMap;
use std::sync::Arc;

use jiff::civil::Date;
use serde::Serialize;

use crate::{
    foods,
    kitchen::{self, COUNT_UNIT, Size, SizeSource, Stock, Weights, norm_unit},
    packages,
    pricing::{MAX_AGE_DAYS, Observation},
    suggest::{
        Candidate, Line, LineState, MainFood, Shelf, Staples, any_cut, compact_key, line_state,
        main_food_of, match_key,
    },
    units::Quantity,
};

/// An amount with its unit.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Amount {
    pub quantity: Quantity,
    pub unit: String,
}

/// A food to buy.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Need {
    /// Space-folded key.
    pub food: String,
    pub name: String,
    /// What is short for all of them together. `None` when a recipe doesn't say, or when two ask
    /// in units that don't meet.
    pub amount: Option<Amount>,
    /// The recipes that need it, in the order they are cooked.
    pub recipes: Vec<String>,
}

impl Need {
    /// The store's name for it, and the recipe's own word when that is another one.
    pub fn on_a_list(&self) -> (String, Option<String>) {
        let amount = self.amount.as_ref();
        let amount = amount.map(|amount| (amount.quantity.as_f64(), amount.unit.as_str()));
        foods::on_a_list(&self.name, amount)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Doubt {
    /// There is some, but nobody knows how much.
    HowMuch,
    /// It is past its date by the time it is cooked.
    Past,
}

/// A food that is there, but maybe not enough of it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub food: String,
    pub name: String,
    /// The first recipe line that needs it.
    pub line: String,
    pub doubt: Doubt,
    pub recipes: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Needs {
    pub buy: Vec<Need>,
    pub check: Vec<Check>,
}

fn add(more: Amount, to: Option<Amount>) -> Option<Amount> {
    let to = to?;
    let more = more.quantity.convert(&more.unit, &to.unit)?;
    Some(Amount {
        quantity: Quantity::from_milli(to.quantity.milli() + more.milli())?,
        unit: to.unit,
    })
}

/// A recipe to cook, and the day.
#[derive(Clone, Copy, Debug)]
pub struct Cooking<'a> {
    pub recipe_id: &'a str,
    pub lines: &'a [Line],
    pub on: Date,
    /// How much of the recipe is made, in thousandths.
    pub scale_milli: u32,
}

impl<'a> Cooking<'a> {
    pub fn of(recipe: &'a Candidate, on: Date) -> Self {
        Self {
            recipe_id: &recipe.recipe_id,
            lines: &recipe.lines,
            on,
            scale_milli: 1000,
        }
    }

    pub fn times(self, scale_milli: u32) -> Self {
        Self {
            scale_milli,
            ..self
        }
    }
}

/// What these recipes need that the shelf doesn't have. They take what they use from it, in order.
pub fn needs(recipes: &[Cooking<'_>], shelf: &mut Shelf<'_>, staples: &Staples) -> Needs {
    let mut out = Needs::default();
    for recipe in recipes {
        let day = recipe.on.to_string();
        for line in recipe.lines {
            let line = &*line.scaled(recipe.scale_milli);
            let key = line.key();
            if staples.not_counted(line, key.as_deref()).is_some() {
                continue;
            }
            let past = key.as_deref().is_some_and(|key| shelf.past(key, &day));
            let (state, short) = line_state(line, key.as_deref(), shelf);
            let doubt = match state {
                LineState::AmountUnknown => Some(Doubt::HowMuch),
                LineState::Short | LineState::None if past => Some(Doubt::Past),
                _ => None,
            };
            let name: String = line.name().chars().take(120).collect();
            let food = key.map_or_else(|| name.to_lowercase(), |key| compact_key(&key));
            let name = packages::named(&food, &name, &line.line);
            match (state, doubt) {
                (LineState::Enough, _) => {}
                (_, Some(doubt)) => match out.check.iter_mut().find(|c| c.food == food) {
                    Some(check) => join(&mut check.recipes, recipe.recipe_id),
                    None => out.check.push(Check {
                        food,
                        name,
                        line: line.line.clone(),
                        doubt,
                        recipes: vec![recipe.recipe_id.to_owned()],
                    }),
                },
                (_, None) => {
                    let amount = short
                        .filter(|short| !short.is_zero())
                        .map(|quantity| Amount {
                            quantity,
                            unit: line.unit.clone().unwrap_or_else(|| COUNT_UNIT.to_owned()),
                        })
                        .filter(|amount| {
                            amount.unit != COUNT_UNIT || foods::comes_in_pieces(&food)
                        });
                    let mut buy = out.buy.iter_mut();
                    match buy.find(|need| one_purchase(&need.food, &food)) {
                        Some(need) => {
                            need.amount = amount.and_then(|more| add(more, need.amount.take()));
                            join(&mut need.recipes, recipe.recipe_id);
                        }
                        None => out.buy.push(Need {
                            food,
                            name,
                            amount,
                            recipes: vec![recipe.recipe_id.to_owned()],
                        }),
                    }
                }
            }
        }
    }
    out
}

/// One thing in the shop: "bone-in" thighs are the "bone-in, skin-on" ones, boneless ones aren't.
fn one_purchase(a: &str, b: &str) -> bool {
    let either = |a: &str, b: &str| a.contains("boneless") && b.contains("bonein");
    any_cut(a) == any_cut(b) && !either(a, b) && !either(b, a)
}

fn join(recipes: &mut Vec<String>, recipe: &str) {
    if !recipes.iter().any(|known| known == recipe) {
        recipes.push(recipe.to_owned());
    }
}

/// A package the owner has bought.
#[derive(Clone, Debug)]
pub struct Sold {
    /// Space-folded key.
    pub food: String,
    pub amount: Amount,
    /// What one of its units holds, where that is known: 1 can is 400 g.
    pub holds: Option<Size>,
    /// What it cost, unless that is too long ago.
    pub price: Option<Price>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Price {
    pub cents: u64,
    /// The day it was paid.
    pub on: Date,
}

/// The packages in these receipts, the latest first. A size is remembered longer than a price.
pub fn sold(mut receipts: Vec<Observation>, today: Date) -> Vec<Sold> {
    receipts.retain(|one| one.observed_on <= today && !one.amount.is_zero());
    receipts.sort_by(|a, b| (b.observed_on, &b.created_at).cmp(&(a.observed_on, &a.created_at)));
    receipts
        .into_iter()
        .map(|one| Sold {
            food: compact_key(&one.ingredient_key),
            price: ((today - one.observed_on).get_days() <= MAX_AGE_DAYS).then_some(Price {
                cents: one.cents,
                on: one.observed_on,
            }),
            amount: Amount {
                quantity: one.amount,
                unit: norm_unit(&one.unit),
            },
            holds: None,
        })
        .collect()
}

/// How a need is bought.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Purchase {
    pub packages: u32,
    /// What one picks up: 3 lb, or 1 can.
    pub package: Amount,
    /// What one of the package's units holds, where that is known.
    pub holds: Option<Amount>,
    /// Who says it holds that, when the owner never bought one.
    pub source: Option<&'static str>,
    /// What it holds is from the label of the one bought last.
    #[serde(skip)]
    pub labelled: bool,
    /// The units only met through an average ("1 onion is about 110 g").
    pub approximate: bool,
    /// For all the packages.
    pub cents: Option<u64>,
    pub paid_on: Option<Date>,
}

impl Purchase {
    /// Everything that comes home, as it is counted: 2 cans.
    pub fn amount(&self) -> Option<Amount> {
        let milli = self
            .package
            .quantity
            .milli()
            .checked_mul(i64::from(self.packages))?;
        Some(Amount {
            quantity: Quantity::from_milli(milli)?,
            unit: self.package.unit.clone(),
        })
    }

    /// Everything that comes home, as it is measured: 17.8 oz of beans.
    pub fn contents(&self) -> Option<Amount> {
        let all = self.amount()?;
        let Some(holds) = &self.holds else {
            return Some(all);
        };
        Some(Amount {
            quantity: Quantity::from_f64(all.quantity.as_f64() * holds.quantity.as_f64())?,
            unit: holds.unit.clone(),
        })
    }
}

/// Average weights of foods, by space-folded key.
pub type FoodWeights = HashMap<String, Arc<Weights>>;

/// More packages than this isn't a shopping list: the units were misread.
const MOST_PACKAGES: i64 = 50;

/// How a need is covered by packages of one kind. Without an amount it is one package.
fn covered(
    food: &str,
    name: &str,
    amount: Option<&Amount>,
    package: &Amount,
    holds: Option<&Size>,
    weights: &FoodWeights,
) -> Option<Purchase> {
    let (packages, approximate) = match amount {
        None => (1, false),
        Some(amount) => {
            let one_milli = package.quantity.milli();
            let shelf = Quantity::from_milli(one_milli.checked_mul(MOST_PACKAGES)?)?;
            let mut stock = Stock::new(name, None, Some(shelf), &package.unit)?;
            stock.weights = weights.get(food).cloned();
            stock.size = holds.cloned();
            let taken = kitchen::take(
                amount.quantity,
                &amount.unit,
                name,
                std::slice::from_mut(&mut stock),
            );
            let take = taken.takes.first().filter(|_| taken.short.is_none())?;
            let count = (take.taken.milli() + one_milli - 1) / one_milli;
            (u32::try_from(count.max(1)).ok()?, take.approximate)
        }
    };
    Some(Purchase {
        packages,
        package: package.clone(),
        holds: holds.map(|size| Amount {
            quantity: size.amount,
            unit: size.unit.clone(),
        }),
        source: holds.and_then(|size| match size.source {
            SizeSource::Usual { source, .. } => Some(source),
            SizeSource::Owner | SizeSource::Label => None,
        }),
        labelled: holds.is_some_and(|size| size.source == SizeSource::Label),
        approximate,
        cents: None,
        paid_on: None,
    })
}

fn usual_sizes(food: &str, name: &str) -> impl Iterator<Item = (Amount, Size)> {
    packages::of(food, name).filter_map(|one| {
        let package = Amount {
            quantity: Quantity::ONE,
            unit: one.unit.to_owned(),
        };
        let size = Size {
            amount: one.amount()?,
            unit: one.holds_unit.to_owned(),
            source: SizeSource::Usual {
                source: one.source,
                about: one.about,
            },
        };
        Some((package, size))
    })
}

/// How many packages cover an amount, by the last package bought whose unit can be compared.
pub fn purchase(
    food: &str,
    name: &str,
    amount: Option<&Amount>,
    sold: &[Sold],
    weights: &FoodWeights,
) -> Option<Purchase> {
    sold.iter().filter(|one| one.food == food).find_map(|one| {
        // "1 can", and nobody said what is in it.
        let usual =
            || usual_sizes(food, name).filter(|(package, _)| package.unit == one.amount.unit);
        let holds: Vec<Option<Size>> = match &one.holds {
            Some(size) => vec![Some(size.clone())],
            None => usual().map(|(_, size)| Some(size)).chain([None]).collect(),
        };
        let bought = holds
            .iter()
            .find_map(|size| covered(food, name, amount, &one.amount, size.as_ref(), weights))?;
        Some(Purchase {
            cents: one
                .price
                .map(|price| price.cents * u64::from(bought.packages)),
            paid_on: one.price.map(|price| price.on),
            ..bought
        })
    })
}

/// How a recipe's need is bought: by the owner's own packages, else by what stores usually sell,
/// in as few packages as it takes and no bigger than needed.
pub fn purchase_of(need: &Need, sold: &[Sold], weights: &FoodWeights) -> Option<Purchase> {
    let (food, name, amount) = (&need.food, &need.name, need.amount.as_ref());
    purchase(food, name, amount, sold, weights).or_else(|| {
        // What the sizes are measured in differs, so the first that can be compared decides.
        let mut found: Vec<Purchase> = usual_sizes(food, name)
            .filter_map(|(package, size)| {
                covered(food, name, amount, &package, Some(&size), weights)
            })
            .collect();
        let unit = found.first()?.holds.clone()?.unit;
        found.retain(|one| one.holds.as_ref().is_some_and(|holds| holds.unit == unit));
        found.into_iter().min_by_key(|one| {
            let holds = one.holds.as_ref().map(|holds| holds.quantity);
            (one.packages, holds)
        })
    })
}

/// What is over of a purchase when the need is cooked, as a batch.
pub fn rest(need: &Need, bought: &Purchase, weights: &FoodWeights) -> Option<Stock> {
    let (all, amount) = (bought.amount()?, need.amount.as_ref()?);
    let mut stock = Stock::new(&need.name, None, Some(all.quantity), &all.unit)?;
    stock.weights = weights.get(&need.food).cloned();
    stock.size = bought.holds.as_ref().map(|holds| Size {
        amount: holds.quantity,
        unit: holds.unit.clone(),
        source: SizeSource::Owner,
    });
    let taken = kitchen::take(
        amount.quantity,
        &amount.unit,
        &need.name,
        std::slice::from_mut(&mut stock),
    );
    (!taken.takes.is_empty() && !stock.is_empty()).then_some(stock)
}

/// How many days raw meat or fish keeps in the fridge, at the short end of FoodSafety.gov's
/// chart: 1 to 2 for poultry, fish and ground meat, 3 to 5 for steaks, chops and roasts.
/// `None` for anything else, and for what comes in a can.
pub fn days_raw(name: &str, unit: Option<&str>) -> Option<i32> {
    let name = name.to_lowercase();
    let kept = ["can", "canned", "tin", "tinned", "jar", "smoked", "frozen"];
    if unit.is_some_and(|unit| kept.contains(&unit))
        || name.split_whitespace().any(|word| kept.contains(&word))
    {
        return None;
    }
    match main_food_of(&match_key(&name, None)?)? {
        MainFood::Tofu | MainFood::Beans | MainFood::Eggs => None,
        MainFood::Beef | MainFood::Pork | MainFood::Lamb
            if !name.contains("ground") && !name.contains("mince") =>
        {
            Some(3)
        }
        _ => Some(2),
    }
}

/// Whether to freeze some of it at home: a dish needs it after it would have gone off, or its
/// packages hold more than the dishes take.
pub fn freeze(need: &Need, bought: Option<&Purchase>, last_cooked_in: i32) -> bool {
    let unit = need.amount.as_ref().map(|amount| amount.unit.as_str());
    let Some(days) = days_raw(&need.name, unit) else {
        return false;
    };
    let rest = || {
        let (all, need) = (bought?.contents()?, need.amount.as_ref()?);
        let used = need.quantity.convert(&need.unit, &all.unit)?;
        Some(all.quantity > used)
    };
    last_cooked_in > days || rest().unwrap_or(false)
}

/// What a list costs, as far as it is known.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cost {
    /// `None` when nothing on the list has a price.
    pub known_cents: Option<u64>,
    pub priced: usize,
    pub unpriced: usize,
    /// The oldest price in it.
    pub oldest: Option<Date>,
}

pub fn cost<'p>(lines: impl IntoIterator<Item = Option<&'p Purchase>>) -> Cost {
    let mut out = Cost::default();
    for line in lines {
        match line.and_then(|purchase| Some((purchase.cents?, purchase.paid_on?))) {
            Some((cents, on)) => {
                out.priced += 1;
                out.known_cents = Some(out.known_cents.unwrap_or(0) + cents);
                out.oldest = Some(out.oldest.map_or(on, |oldest| oldest.min(on)));
            }
            None => out.unpriced += 1,
        }
    }
    out
}

/// Where in the store something is, in the order most stores are walked: cold and frozen last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Aisle {
    Produce,
    Bakery,
    Shelves,
    Spices,
    Drinks,
    Household,
    Meat,
    Dairy,
    Frozen,
    Other,
}

/// Names that their words would put in the wrong place.
const NAMED: &[(&str, Aisle)] = &[
    ("peanut butter", Aisle::Shelves),
    ("almond butter", Aisle::Shelves),
    ("coconut milk", Aisle::Shelves),
    ("crushed tomato", Aisle::Shelves),
    ("black pepper", Aisle::Spices),
    ("white pepper", Aisle::Spices),
    ("green bean", Aisle::Produce),
    ("string bean", Aisle::Produce),
    ("egg noodle", Aisle::Shelves),
    ("egg plant", Aisle::Produce),
    ("lemon juice", Aisle::Produce),
    ("lime juice", Aisle::Produce),
];

/// Fresh with the vegetables, dried or ground with the spices.
const HERBS: &[&str] = &[
    "basil",
    "cilantro",
    "coriander",
    "dill",
    "ginger",
    "herb",
    "herbs",
    "mint",
    "oregano",
    "parsley",
    "pepper",
    "rosemary",
    "sage",
    "thyme",
];

/// A word that says how a food is sold beats the food.
const SOLD_AS: &[(&str, Aisle)] = &[
    ("frozen", Aisle::Frozen),
    ("canned", Aisle::Shelves),
    ("dried", Aisle::Shelves),
];

/// The last of these words in a name places it: olive *oil*, chicken *broth*, flour *tortilla*.
const WORDS: &[(Aisle, &str)] = &[
    (
        Aisle::Produce,
        "onion garlic pepper tomato potato carrot celery broccoli lettuce spinach cucumber lemon \
         lime apple banana avocado cilantro parsley basil ginger cabbage mushroom zucchini squash \
         pea corn berry peach orange scallion leek kale herb plantain mango eggplant cauliflower \
         thyme mint chili jalapeno radish beet yam yuca grape pear pineapple melon blueberry \
         strawberry raspberry shallot asparagus okra chilli aubergine courgette coriander \
         beetroot",
    ),
    (
        Aisle::Bakery,
        "bread bun tortilla pita bagel roll baguette naan loaf",
    ),
    (
        Aisle::Shelves,
        "broth stock bouillon sauce paste soup noodle pasta spaghetti macaroni penne rice flour \
         sugar oat cereal honey syrup jam vinegar ketchup mustard mayonnaise salsa peanut almond \
         walnut pecan cashew lentil chickpea bean cracker chip breadcrumb quinoa couscous yeast \
         cornstarch chocolate raisin olive pickle",
    ),
    (
        Aisle::Spices,
        "oil powder seasoning spice salt paprika cumin oregano cinnamon turmeric nutmeg cayenne \
         extract peppercorn",
    ),
    (Aisle::Drinks, "juice soda coffee tea beer wine seltzer"),
    (
        Aisle::Household,
        "paper towel soap detergent foil sponge trash toilet napkin bleach shampoo toothpaste \
         battery",
    ),
    (
        Aisle::Meat,
        "chicken beef pork turkey steak lamb bacon sausage ham salmon fish shrimp tilapia cod \
         prawn veal goat chorizo mince duck mussel clam squid",
    ),
    (
        Aisle::Dairy,
        "milk cheese yogurt butter cream egg cheddar mozzarella parmesan feta ricotta buttermilk \
         tofu",
    ),
];

/// Where to look for something, from its name and the unit the list asks in.
pub fn aisle(name: &str, unit: Option<&str>) -> Aisle {
    if matches!(unit, Some("can" | "tin" | "jar")) {
        return Aisle::Shelves;
    }
    let name = name.to_lowercase();
    if let Some((_, aisle)) = NAMED.iter().find(|(named, _)| name.contains(named)) {
        return *aisle;
    }
    let words: Vec<&str> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let dry = words.iter().any(|word| matches!(*word, "dried" | "ground"));
    if dry && words.iter().any(|word| HERBS.contains(word)) {
        return Aisle::Spices;
    }
    let sold_as = |word: &&str| SOLD_AS.iter().find(|(known, _)| known == word);
    if let Some((_, aisle)) = words.iter().find_map(sold_as) {
        return *aisle;
    }
    let same = |word: &str, known: &str| {
        word == known
            || word.strip_suffix('s') == Some(known)
            || word.strip_suffix("es") == Some(known)
    };
    let placed = |word: &&str| {
        WORDS
            .iter()
            .find(|(_, known)| known.split_whitespace().any(|known| same(word, known)))
            .map(|(aisle, _)| *aisle)
    };
    words.iter().rev().find_map(placed).unwrap_or(Aisle::Other)
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;
    use crate::ingredient_line;
    use crate::suggest::{Pantry, default_pantry_staples};

    const TODAY: Date = date(2031, 3, 14);

    fn recipe(id: &str, lines: &[&str]) -> Candidate {
        Candidate {
            recipe_id: id.into(),
            dish_id: id.into(),
            name: id.into(),
            lines: lines
                .iter()
                .map(|line| {
                    let read = ingredient_line::parse(line);
                    Line {
                        position: 0,
                        usage: ingredient_line::IngredientUsage::infer(line, read.note.as_deref()),
                        line: (*line).to_owned(),
                        item: read.item,
                        quantity: read.quantity,
                        unit: read.unit,
                    }
                })
                .collect(),
            ..Candidate::default()
        }
    }

    fn q(value: f64) -> Quantity {
        Quantity::from_f64(value).unwrap()
    }

    fn amount(value: f64, unit: &str) -> Amount {
        Amount {
            quantity: q(value),
            unit: unit.into(),
        }
    }

    fn receipt(key: &str, on: Date, cents: u64, size: f64, unit: &str) -> Observation {
        Observation {
            ingredient_key: key.into(),
            observed_on: on,
            created_at: String::new(),
            cents,
            amount: q(size),
            unit: unit.into(),
        }
    }

    #[test]
    fn two_recipes_never_count_on_the_same_onion() {
        let (stew, soup) = (
            recipe("stew", &["2 onions", "1 lb beef", "salt"]),
            recipe("soup", &["1 onion", "8 oz beef", "2 cups rice"]),
        );
        let pantry = Pantry::new([
            Stock::new("Onions", None, Some(q(2.0)), "each").unwrap(),
            Stock::new("Rice", None, None, "g").unwrap(),
        ]);
        let staples = Staples::new(&default_pantry_staples());
        let found = needs(
            &[Cooking::of(&stew, TODAY), Cooking::of(&soup, TODAY)],
            &mut pantry.open(),
            &staples,
        );
        let buy: Vec<_> = found
            .buy
            .iter()
            .map(|need| (need.food.as_str(), need.amount.clone(), need.recipes.len()))
            .collect();
        assert_eq!(
            buy,
            [
                ("beef", Some(amount(1.5, "lb")), 2),
                ("onion", Some(amount(1.0, "each")), 1)
            ]
        );
        assert_eq!(found.check.len(), 1, "some rice, but how much?");
        assert_eq!(found.check[0].line, "2 cups rice");
    }

    #[test]
    fn one_cut_is_bought_once_and_boneless_is_not_bone_in() {
        let (a, b, c) = (
            recipe("a", &["4 bone-in, skin-on chicken thighs"]),
            recipe("b", &["4 bone-in chicken thighs"]),
            recipe("c", &["2 boneless chicken thighs"]),
        );
        let all = [&a, &b, &c].map(|dish| Cooking::of(dish, TODAY));
        let found = needs(&all, &mut Pantry::default().open(), &Staples::default());
        let recipes: Vec<_> = found.buy.iter().map(|need| need.recipes.len()).collect();
        assert_eq!(recipes, [2, 1], "{:?}", found.buy);
    }

    #[test]
    fn what_is_past_its_date_by_then_is_checked_and_not_counted_on() {
        let dish = recipe("bowl", &["1 cup yogurt"]);
        let mut yogurt = Stock::new("Yogurt", None, Some(q(4.0)), "cup").unwrap();
        yogurt.expires_on = Some("2031-03-16".into());
        let pantry = Pantry::new([yogurt]);
        let on = |day| {
            needs(
                &[Cooking::of(&dish, day)],
                &mut pantry.open(),
                &Staples::default(),
            )
        };
        assert_eq!(on(date(2031, 3, 16)), Needs::default());
        let later = on(date(2031, 3, 17));
        assert_eq!((later.buy.len(), later.check[0].doubt), (0, Doubt::Past));
    }

    #[test]
    fn amounts_that_do_not_add_up_stay_open() {
        let (a, b) = (recipe("a", &["2 cups milk"]), recipe("b", &["1 milk"]));
        let found = needs(
            &[Cooking::of(&a, TODAY), Cooking::of(&b, TODAY)],
            &mut Pantry::default().open(),
            &Staples::default(),
        );
        assert_eq!((found.buy.len(), &found.buy[0].amount), (1, &None));
    }

    #[test]
    fn whole_packages_at_the_last_price_and_a_size_outlives_its_price() {
        let sold = sold(
            vec![
                receipt("chicken thigh", date(2031, 2, 1), 897, 3.0, "lb"),
                receipt("chicken thigh", date(2030, 12, 1), 500, 1.0, "lb"),
                receipt("rice", date(2030, 3, 1), 329, 2.0, "lb"),
                receipt("rice", date(2031, 4, 1), 1, 1.0, "lb"),
            ],
            TODAY,
        );
        let none = FoodWeights::new();
        let buy =
            |food: &str, need: Option<Amount>| purchase(food, food, need.as_ref(), &sold, &none);
        let thighs = buy("chickenthigh", Some(amount(4.0, "lb"))).unwrap();
        assert_eq!((thighs.packages, thighs.cents), (2, Some(1794)));
        assert_eq!(thighs.paid_on, Some(date(2031, 2, 1)));
        assert_eq!(thighs.amount(), Some(amount(6.0, "lb")));
        let rice = buy("rice", Some(amount(500.0, "g"))).unwrap();
        assert_eq!((rice.packages, rice.cents), (1, None), "a year-old price");
        assert_eq!(buy("rice", None).unwrap().packages, 1);
        assert_eq!(buy("rice", Some(amount(2.0, "cup"))), None, "not guessed");
        assert_eq!(buy("saffron", None), None);

        let total = cost([Some(&thighs), Some(&rice), None]);
        assert_eq!(
            total,
            Cost {
                known_cents: Some(1794),
                priced: 1,
                unpriced: 2,
                oldest: Some(date(2031, 2, 1))
            }
        );
        assert_eq!(cost([None]).known_cents, None, "unknown isn't free");
    }

    #[test]
    fn without_a_package_bought_before_the_list_says_what_stores_sell() {
        let none = FoodWeights::new();
        let need = |name: &str, amount: Option<Amount>| Need {
            food: compact_key(&match_key(name, None).unwrap()),
            name: name.into(),
            amount,
            recipes: vec![],
        };
        let buy = |name: &str, value: f64, unit: &str| {
            let need = need(name, Some(amount(value, unit)));
            let bought = purchase_of(&need, &[], &none)?;
            assert!(bought.source.is_some() && bought.cents.is_none());
            let holds = bought.holds.clone().unwrap();
            let rest = rest(&need, &bought, &none);
            Some((
                bought.packages,
                bought.package.unit,
                holds.quantity.as_f64(),
                rest.map(|stock| stock.quantity.unwrap().as_f64()),
            ))
        };
        let some = |n: u32, unit: &str, holds: f64, rest: f64| {
            Some((n, unit.to_owned(), holds, Some(rest)))
        };
        assert_eq!(
            buy("Chickpeas, drained", 240.0, "g"),
            some(1, "can", 8.9, 0.049)
        );
        assert_eq!(
            buy("Chicken stock", 415.0, "ml"),
            some(1, "carton", 32.0, 0.561)
        );
        assert_eq!(buy("Garlic", 7.0, "clove"), some(1, "head", 10.0, 0.3));
        assert_eq!(buy("Garlic", 12.0, "clove"), some(2, "head", 10.0, 0.8));
        assert_eq!(
            buy("Tomato paste", 2.0, "tbsp"),
            some(1, "can", 10.6, 0.811)
        );
        assert_eq!(buy("Eggs", 14.0, "each"), some(2, "carton", 12.0, 0.833));
        // The size that covers it with the least over.
        assert_eq!(buy("Crushed tomatoes", 400.0, "g").unwrap().2, 15.0);
        assert_eq!(buy("Crushed tomatoes", 700.0, "g").unwrap().2, 28.0);
        // No source, or one that can't be compared: the measured amount stays.
        assert_eq!(buy("Chickpeas", 240.0, "g"), None);
        assert_eq!(buy("Chicken stock", 400.0, "g"), None);
        assert_eq!(buy("Long-grain white rice", 380.0, "g"), None);
        let garlic = purchase_of(&need("Garlic", None), &[], &none).unwrap();
        assert_eq!((garlic.packages, garlic.package.unit.as_str()), (1, "head"));
    }

    #[test]
    fn the_owners_own_package_comes_before_what_stores_usually_sell() {
        let none = FoodWeights::new();
        let need = Need {
            food: "chickpea".into(),
            name: "Chickpeas, drained".into(),
            amount: Some(amount(240.0, "g")),
            recipes: vec![],
        };
        let paid = sold(
            vec![receipt("chickpea", date(2031, 3, 1), 129, 1.0, "can")],
            TODAY,
        );
        // They paid for a can and never said what is in it.
        let can = purchase_of(&need, &paid, &none).unwrap();
        assert_eq!((can.packages, can.cents), (1, Some(129)));
        assert!(can.source.is_some());
        // They said so.
        let own = Sold {
            holds: Some(Size {
                amount: q(130.0),
                unit: "g".into(),
                source: SizeSource::Owner,
            }),
            ..paid[0].clone()
        };
        let small = purchase_of(&need, &[own], &none).unwrap();
        assert_eq!((small.packages, small.cents), (2, Some(258)));
        assert_eq!((small.source, small.approximate), (None, false));
        assert_eq!(small.contents(), Some(amount(260.0, "g")));
    }

    #[test]
    fn raw_meat_for_later_or_too_much_of_it_goes_in_the_freezer() {
        let need = |name: &str, unit: &str| Need {
            food: name.replace(' ', ""),
            name: name.into(),
            amount: Some(amount(1.0, unit)),
            recipes: vec![],
        };
        assert!(!freeze(&need("chicken thighs", "lb"), None, 2));
        assert!(freeze(&need("chicken thighs", "lb"), None, 3));
        assert!(!freeze(&need("flank steak", "lb"), None, 3));
        assert!(freeze(&need("ground beef", "lb"), None, 3));
        assert!(!freeze(&need("tuna", "can"), None, 6));
        assert!(!freeze(&need("chicken broth", "cup"), None, 6));
        let three = Purchase {
            packages: 1,
            package: amount(3.0, "lb"),
            holds: None,
            source: None,
            labelled: false,
            approximate: false,
            cents: None,
            paid_on: None,
        };
        assert!(freeze(&need("chicken thighs", "lb"), Some(&three), 0));
    }

    #[test]
    fn aisles_follow_the_name_then_the_category() {
        for (name, unit, expected) in [
            ("onion", None, Aisle::Produce),
            ("bell pepper", None, Aisle::Produce),
            ("tomato", Some("can"), Aisle::Shelves),
            ("tomato", None, Aisle::Produce),
            ("Crushed tomatoes", None, Aisle::Shelves),
            ("Dried oregano", None, Aisle::Spices),
            ("dried lentils", None, Aisle::Shelves),
            ("chicken broth", None, Aisle::Shelves),
            ("chicken thigh", None, Aisle::Meat),
            ("frozen peas", None, Aisle::Frozen),
            ("peanut butter", None, Aisle::Shelves),
            ("olive oil", None, Aisle::Spices),
            ("chili powder", None, Aisle::Spices),
            ("flour tortilla", None, Aisle::Bakery),
            ("green beans", None, Aisle::Produce),
            ("black bean", None, Aisle::Shelves),
            ("Paper towels", None, Aisle::Household),
            ("egg", None, Aisle::Dairy),
            ("Egg Plants", None, Aisle::Produce),
            ("Lemon Juice", None, Aisle::Produce),
            ("Red Chilli", None, Aisle::Produce),
            ("chilli powder", None, Aisle::Spices),
            ("ground coriander", None, Aisle::Spices),
            ("fresh coriander", None, Aisle::Produce),
            ("ground beef", None, Aisle::Meat),
            ("eggplant", None, Aisle::Produce),
        ] {
            assert_eq!(aisle(name, unit), expected, "{name}");
        }
        assert_eq!(aisle("thing", None), Aisle::Other);
    }
}
