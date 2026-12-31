//! An invented kitchen, shop and recipe library. Days are counted from the first one.

use coach_core::ingredient_line;
use coach_core::kitchen::Stock;
use coach_core::suggest::{Candidate, Line, NutritionBasis, PerServing, compact_key, match_key};
use coach_core::units::{Quantity, canonical_unit};
use jiff::ToSpan;
use jiff::civil::{Date, date};

/// How long a cooked meal is eaten from the fridge (USDA: 3 to 4 days).
pub const LEFTOVER_DAYS: i64 = 4;

#[derive(Clone, Debug)]
pub struct Package {
    pub name: String,
    pub key: String,
    pub amount: Quantity,
    pub unit: String,
    pub cents: u64,
    pub keeps: Option<i64>,
}

/// The first day of every month here.
pub const START: Date = date(2031, 3, 3);

pub fn food_key(name: &str) -> String {
    compact_key(&match_key(name, None).unwrap_or_else(|| name.to_owned()))
}

pub fn recipes() -> Vec<Candidate> {
    let text = include_str!("recipes.txt");
    let mut out: Vec<Candidate> = Vec::new();
    for line in text
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        if let [name, course, cuisine, minutes, servings, kcal, protein] = cells[..] {
            let id = name.to_lowercase().replace(' ', "-");
            let per_serving = kcal.parse().ok().map(|kcal| PerServing {
                kcal: Some(kcal),
                protein_g: protein.parse().ok(),
                basis: NutritionBasis::Computed,
            });
            out.push(Candidate {
                recipe_id: id.clone(),
                dish_id: id,
                name: name.to_owned(),
                course: Some(course.to_owned()),
                cuisine: Some(cuisine.to_owned()),
                total_minutes: minutes.parse().ok(),
                servings: servings.parse().ok(),
                per_serving,
                search_text: name.to_lowercase(),
                ..Candidate::default()
            });
        } else {
            let parsed = ingredient_line::parse(line);
            let lines = &mut out.last_mut().expect("a recipe before its lines").lines;
            lines.push(Line::read(
                lines.len() as u16,
                line.to_owned(),
                parsed.item,
                parsed.quantity,
                parsed.unit,
                ingredient_line::IngredientUsage::infer(line, parsed.note.as_deref()),
            ));
        }
    }
    out
}

/// Every package the shop sells. Fresh and canned tomatoes are one food in two packages.
pub fn shop() -> Vec<Package> {
    include_str!("shop.txt")
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|line| {
            let cells: Vec<&str> = line.split('|').map(str::trim).collect();
            let (amount, unit) = cells[1].split_once(' ').unwrap();
            Package {
                name: cells[0].to_owned(),
                key: food_key(cells[0]),
                amount: Quantity::from_f64(amount.parse().unwrap()).unwrap(),
                unit: canonical_unit(unit).unwrap(),
                cents: cells[2].parse().unwrap(),
                keeps: Some(cells[3].parse().unwrap()).filter(|days| *days > 0),
            }
        })
        .collect()
}

fn last_day(bought: i64, keeps: i64) -> String {
    let date = START.checked_add((bought + keeps).days()).unwrap();
    date.to_string()
}

/// A batch of food in the kitchen.
#[derive(Clone, Debug)]
pub struct Batch {
    pub stock: Stock,
    pub bought: i64,
    pub keeps: Option<i64>,
    pub cents: u64,
    pub whole: Quantity,
}

impl Batch {
    pub fn of(package: &Package, count: u64, day: i64) -> Self {
        let amount = Quantity::from_milli(package.amount.milli() * count as i64).unwrap();
        let mut stock = Stock::new(&package.name, None, Some(amount), &package.unit).unwrap();
        stock.added_at = format!("{day:04}");
        stock.id = format!("{}-{day}", package.key);
        stock.expires_on = package.keeps.map(|keeps| last_day(day, keeps));
        Self {
            stock,
            bought: day,
            keeps: package.keeps,
            cents: package.cents * count,
            whole: amount,
        }
    }

    /// What is left of it, in cents of what was paid.
    pub fn worth(&self) -> u64 {
        let left = self.stock.quantity.unwrap_or(Quantity::ZERO).milli() as u64;
        self.cents * left / self.whole.milli() as u64
    }
}

/// Cooked servings in the fridge.
#[derive(Clone, Debug)]
pub struct Leftover {
    pub recipe_id: String,
    pub servings: u32,
    pub cooked: i64,
    /// It was dinner.
    pub evenings: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Kitchen {
    pub batches: Vec<Batch>,
    pub leftovers: Vec<Leftover>,
}

impl Kitchen {
    pub fn stocks(&self) -> Vec<Stock> {
        self.batches
            .iter()
            .map(|batch| batch.stock.clone())
            .collect()
    }

    /// Takes out what has gone off: cents of food, and servings of cooked meals.
    pub fn throw_out(&mut self, day: i64) -> (u64, u32) {
        let mut cents = 0;
        self.batches.retain(|batch| {
            let good = !batch.stock.is_empty()
                && batch.keeps.is_none_or(|keeps| day <= batch.bought + keeps);
            if !good {
                cents += batch.worth();
            }
            good
        });
        let mut servings = 0;
        self.leftovers.retain(|meal| {
            let good = meal.servings > 0 && day <= meal.cooked + LEFTOVER_DAYS;
            if !good {
                servings += meal.servings;
            }
            good
        });
        (cents, servings)
    }
}
/// The package of a food that a recipe's unit can be measured in.
pub fn sold<'p>(shop: &'p [Package], key: &str, unit: &str) -> Option<&'p Package> {
    shop.iter()
        .find(|package| package.key == key && Quantity::ONE.convert(unit, &package.unit).is_some())
}
