//! Eight weeks of dinners for five invented people over a real recipe library, written down to be
//! judged. It needs a copy of a database with recipes in it, so it only runs when asked:
//!
//! `COACH_WEEKS_DATABASE=copy.sqlite3 COACH_WEEKS_OUT=weeks.json cargo test -p coach-server --lib
//! dinners::weeks -- --ignored`

use std::path::PathBuf;

use coach_core::{
    diet::Avoided,
    dinners::LATELY_DAYS,
    kitchen::Stock,
    suggest::{Library, MainFood, Past, compact_key, match_key},
};
use serde_json::{Value, json};

use super::*;

const WEEKS: i32 = 8;
const START: Date = jiff::civil::date(2027, 1, 4);

struct Person {
    name: &'static str,
    eats: u32,
    /// Protein and calories a day, where known.
    protein: Option<u32>,
    kcal: Option<u64>,
    lifts: bool,
    /// Days of the week with a workout, Monday first.
    trains: &'static [i32],
    cuisines: &'static [&'static str],
    avoid: &'static [&'static str],
}

const PEOPLE: &[Person] = &[
    Person {
        name: "Alone, building muscle and losing fat, 4 x 30 minutes, up late",
        eats: 1,
        protein: Some(145),
        kcal: None,
        lifts: true,
        trains: &[0, 1, 3, 5],
        cuisines: &[],
        avoid: &[],
    },
    Person {
        name: "Two people, no goal, like Italian and Mexican",
        eats: 2,
        protein: None,
        kcal: None,
        lifts: false,
        trains: &[2],
        cuisines: &["italian", "mexican"],
        avoid: &[],
    },
    Person {
        name: "Alone, no meat or fish, 90 g protein",
        eats: 1,
        protein: Some(90),
        kcal: Some(2100),
        lifts: false,
        trains: &[1, 4],
        cuisines: &["indian"],
        avoid: &["meat", "fish", "shellfish"],
    },
    Person {
        name: "Family of four, no shellfish",
        eats: 4,
        protein: None,
        kcal: None,
        lifts: false,
        trains: &[],
        cuisines: &["american"],
        avoid: &["shellfish"],
    },
    Person {
        name: "Alone, 68, small appetite, no pork",
        eats: 1,
        protein: Some(80),
        kcal: Some(1700),
        lifts: false,
        trains: &[0, 3],
        cuisines: &["mediterranean"],
        avoid: &["pork"],
    },
];

/// How long what is over from a shop is still good, roughly, by where it is sold.
fn keeps(name: &str) -> Option<i32> {
    match groceries::aisle(name, None) {
        Aisle::Produce | Aisle::Bakery => Some(8),
        Aisle::Dairy => Some(14),
        _ => None,
    }
}

fn live(loaded: &Loaded, person: &Person) -> Value {
    let find = |id: &str| loaded.candidates.iter().find(|c| c.recipe_id == id);
    let staples = Staples::new(&loaded.pantry_staples);
    let strings = |all: &[&str]| -> Vec<String> { all.iter().map(|s| (*s).to_owned()).collect() };
    let (avoid, cuisines) = (
        Avoided::new(&strings(person.avoid)),
        strings(person.cuisines),
    );
    let weights = FoodWeights::new();
    let library = Library::of(&loaded.candidates);
    let mut stocks: Vec<Stock> = Vec::new();
    let mut kept: Vec<Kept> = Vec::new();
    let mut cooked: Vec<(Date, String, Option<MainFood>)> = Vec::new();
    let mut yesterday = None;
    let mut weeks = Vec::new();
    for week in 0..WEEKS {
        let first = START.saturating_add((week * 7).days());
        let day = first.to_string();
        let gone: Vec<String> = stocks
            .iter()
            .filter(|stock| stock.expires_on.as_ref().is_some_and(|date| *date < day))
            .map(|stock| stock.name.clone())
            .collect();
        stocks.retain(|stock| stock.expires_on.as_ref().is_none_or(|date| *date >= day));
        let lately: Vec<(String, u8)> = cooked
            .iter()
            .filter_map(|(on, dish, _)| {
                let days = (first - *on).get_days();
                (days <= i32::from(LATELY_DAYS)).then_some((dish.clone(), days as u8))
            })
            .collect();
        let mut past: HashMap<String, Past> = HashMap::new();
        for (on, dish, _) in &cooked {
            let one = past.entry(dish.clone()).or_default();
            one.cooked += 1;
            one.days = u16::try_from((first - *on).get_days()).ok();
        }
        let ahead = Ahead {
            candidates: &loaded.candidates,
            stocks: stocks.clone(),
            sold: &[],
            weights: &weights,
            kept: kept.clone(),
            yesterday: yesterday.clone(),
            evenings: (0..7)
                .map(|n| Evening {
                    date: first.saturating_add(n.days()),
                    trains: person.trains.contains(&n),
                    shakes_g: 0,
                    minutes: None,
                    chosen: None,
                    not: vec![],
                    often_out: None,
                })
                .collect(),
            shops_first: true,
            request: Request {
                meal: Some(Meal::Dinner),
                remaining: Remaining {
                    kcal: person
                        .kcal
                        .map(|kcal| kcal * u64::from(DINNER_KCAL.0) / u64::from(DINNER_KCAL.1)),
                    protein_g: person.protein.map(u64::from),
                    ..Remaining::default()
                },
                eaters: Some(person.eats),
                library: Some(&library),
                past: Some(&past),
                preferences: &cuisines,
                pantry_staples: &loaded.pantry_staples,
                avoid: Some(&avoid),
                lately: &lately,
                last_main: cooked.last().and_then(|(_, _, main)| *main),
                meal_protein_g: person
                    .protein
                    .map(|grams| grams / 4)
                    .or(person.lifts.then_some(25)),
                meal_kcal: person
                    .kcal
                    .map(|kcal| kcal as u32 * DINNER_KCAL.0 / DINNER_KCAL.1),
                turn: first.day_of_year().unsigned_abs().into(),
                ..Request::default()
            },
        };
        let planned = dinners::plan(&ahead);
        let mut cooking = Vec::new();
        let mut days = Vec::new();
        for one in &planned {
            let (kind, id) = match &one.dinner {
                Dinner::Cook { recipe_id } => ("cook", Some(recipe_id)),
                Dinner::Leftovers { recipe_id } => ("leftovers", Some(recipe_id)),
                Dinner::Out => ("out", None),
            };
            let dish = id.and_then(|id| find(id));
            if let (Dinner::Cook { .. }, Some(dish)) = (&one.dinner, dish) {
                cooking.push(Cooking::of(dish, one.date).times(one.scale_milli()));
                cooked.push((one.date, dish.dish_id.clone(), dish.main_food()));
                kept.push(Kept {
                    recipe_id: dish.recipe_id.clone(),
                    servings: one.made.map_or(person.eats, |made| {
                        made.portions.unwrap_or(made.evenings * person.eats)
                    }),
                    cooked: one.date,
                    frozen: false,
                    evenings: 0,
                });
            }
            yesterday = id.cloned();
            let n = (one.date - first).get_days();
            days.push(json!({
                "day": one.date, "kind": kind, "recipe": id, "name": dish.map(|d| &d.name),
                "times": f64::from(one.scale_milli()) / 1000.0, "why": one.why,
                "trains": person.trains.contains(&n), "made": one.made,
                "protein": dish.and_then(|d| d.per_serving).and_then(|per| per.protein_g),
                "kcal": dish.and_then(|d| d.per_serving).and_then(|per| per.kcal),
                "whole": dish.filter(|d| d.feeds().is_none()).and_then(|d| d.whole).map(|w| json!([w.kcal, w.protein_g, w.protein_most])),
                "minutes": dish.and_then(Candidate::minutes),
                "lines": dish.map(|d| d.lines.iter().map(|l| l.line.as_str()).collect::<Vec<_>>()),
            }));
        }
        for one in &planned {
            if let Dinner::Cook { recipe_id } | Dinner::Leftovers { recipe_id } = &one.dinner
                && let Some(left) = kept.iter_mut().find(|k| k.recipe_id == *recipe_id)
            {
                left.servings = left.servings.saturating_sub(person.eats);
                left.evenings += 1;
            }
        }
        let next = first.saturating_add(7.days());
        kept.retain(|k| k.servings > 0 && (next - k.cooked).get_days() <= dinners::LEFTOVER_DAYS);

        let pantry = Pantry::new(std::mem::take(&mut stocks));
        let mut shelf = pantry.open();
        let needs = groceries::needs(&cooking, &mut shelf, &staples);
        stocks = shelf.left();
        let mut list = Vec::new();
        for need in &needs.buy {
            let bought = groceries::purchase_of(need, &[], &weights);
            let rest = bought
                .as_ref()
                .and_then(|bought| groceries::rest(need, bought, &weights));
            if let Some(mut rest) = rest {
                rest.added_at = first.to_string();
                rest.id = format!("{}-{first}", need.food);
                rest.expires_on =
                    keeps(&need.name).map(|days| first.saturating_add(days.days()).to_string());
                stocks.push(rest);
            }
            list.push(json!({
                "food": need.food, "name": need.name, "amount": need.amount,
                "shown": need.on_a_list(),
                "purchase": bought, "recipes": need.recipes,
                "aisle": groceries::aisle(&need.name, None),
            }));
        }
        weeks.push(json!({ "first": first, "days": days, "list": list, "gone": gone }));
    }
    json!({ "person": person.name, "weeks": weeks })
}

#[tokio::test]
#[ignore = "needs a copy of a database with recipes"]
async fn write_weeks() {
    let path = PathBuf::from(std::env::var("COACH_WEEKS_DATABASE").unwrap());
    let db = CoachDb::open(&path).unwrap();
    let out = db
        .read(|tx, s| {
            let loaded = load(tx, s, START)?;
            Ok(PEOPLE
                .iter()
                .map(|person| live(&loaded, person))
                .collect::<Vec<_>>())
        })
        .await
        .unwrap();
    // One food, whatever a recipe calls it, for whoever reads this.
    assert!(match_key("Egg Plants", None).is_some_and(|key| compact_key(&key) == "eggplant"));
    std::fs::write(
        std::env::var("COACH_WEEKS_OUT").unwrap(),
        serde_json::to_string_pretty(&out).unwrap(),
    )
    .unwrap();
}
