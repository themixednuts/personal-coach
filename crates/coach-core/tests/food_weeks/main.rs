//! Weeks of eating, cooking and shopping with invented people, recipes and prices. Everyone
//! follows what Food says, as someone would with a small kitchen and little time.
//!
//! `cargo test -p coach-core --test food_weeks -- --ignored --nocapture` prints the weeks.

mod world;

use std::collections::{BTreeMap, BTreeSet, HashSet};

use coach_core::diet::Avoided;
use coach_core::dinners::{self, Ahead, Dinner, Evening, Kept, LATELY_DAYS, Planned};
use coach_core::goals::Goal;
use coach_core::groceries::{self, Amount, Cooking, FoodWeights, Need, Price, Purchase, Sold};
use coach_core::intake::{self, DayTargets};
use coach_core::kitchen;
use coach_core::plan::PlanGoal;
use coach_core::suggest::{
    Candidate, MainFood, Meal, Pantry, Remaining, Request, Staples, compact_key,
    default_pantry_staples,
};
use coach_core::units::Quantity;
use jiff::ToSpan;
use jiff::civil::Date;

use world::{Batch, Kitchen, Leftover, Package, START, recipes, shop, sold};

const DAYS: i64 = 28;

#[derive(Clone, Default)]
struct Person {
    name: &'static str,
    /// Protein a day, when a weight or a target is known.
    protein: Option<u32>,
    lifts: bool,
    kcal: Option<u64>,
    cuisines: Vec<String>,
    avoid: Vec<String>,
    /// Days of the week with a workout, Monday first.
    trains: &'static [i64],
    minutes: Option<u32>,
    /// Keeps receipts, so sizes and prices are learned from the first shop on.
    receipts: bool,
    /// Every so many dinners it is something else: eating out, or not hungry.
    skips: Option<i64>,
}

fn strings(all: &[&str]) -> Vec<String> {
    all.iter().map(|one| (*one).to_owned()).collect()
}

fn people() -> Vec<Person> {
    vec![
        // Muscle and less fat, 4 x 30 minutes, nothing known, up until 4.
        Person {
            name: "Night owl, nothing known yet",
            trains: &[0, 1, 3, 5],
            lifts: true,
            ..Person::default()
        },
        Person {
            name: "Night owl, one weigh-in and receipts",
            protein: Some(130),
            trains: &[0, 1, 3, 5],
            cuisines: strings(&["dominican", "mexican"]),
            receipts: true,
            ..Person::default()
        },
        Person {
            name: "Losing fat, all targets",
            protein: Some(150),
            kcal: Some(2200),
            trains: &[1, 3, 5],
            cuisines: strings(&["chinese"]),
            receipts: true,
            ..Person::default()
        },
        Person {
            name: "Twenty-five minutes at most",
            protein: Some(110),
            minutes: Some(25),
            receipts: true,
            ..Person::default()
        },
        Person {
            name: "No meat or fish, often out",
            avoid: strings(&["meat", "fish", "shellfish"]),
            receipts: true,
            skips: Some(4),
            ..Person::default()
        },
    ]
}

#[derive(Default)]
struct Month {
    dinners: Vec<(Date, String, String)>,
    lists: Vec<(Date, Vec<String>)>,
    cooked: Vec<(i64, String, Option<MainFood>, Option<u32>)>,
    trips: u32,
    /// Something was missing at the stove although the list was bought.
    missing: u32,
    spent: u64,
    spoiled: u64,
    thrown: u32,
    protein: Vec<f64>,
    yesterday: Option<String>,
    gone: Vec<String>,
}

fn stocked(kitchen: &Kitchen, need: &Need, packages: &[Package]) -> (Package, u64) {
    let unit = need.amount.as_ref().map_or("each", |amount| &amount.unit);
    let package = sold(packages, &need.food, unit)
        .unwrap_or_else(|| panic!("the shop has no {} in {unit}", need.food));
    assert!(kitchen.batches.iter().all(|b| b.stock.quantity.is_some()));
    let asked = need.amount.as_ref().map_or(package.amount, |amount| {
        amount
            .quantity
            .convert(&amount.unit, &package.unit)
            .unwrap()
    });
    let count = (asked.milli() as u64).div_ceil(package.amount.milli() as u64);
    (package.clone(), count.max(1))
}

fn buy(
    month: &mut Month,
    kitchen: &mut Kitchen,
    receipts: &mut Vec<Sold>,
    needs: &[Need],
    packages: &[Package],
    day: i64,
    plan: &[Planned],
) {
    let today = START.checked_add(day.days()).unwrap();
    for need in needs {
        let (package, count) = stocked(kitchen, need, packages);
        month.spent += package.cents * count;
        let mut batch = Batch::of(&package, count, day);
        let last = last_cooked_in(need, plan, today);
        let whole = Purchase {
            packages: count as u32,
            package: Amount {
                quantity: package.amount,
                unit: package.unit.clone(),
            },
            holds: None,
            source: None,
            labelled: false,
            approximate: false,
            cents: None,
            paid_on: None,
        };
        // At home they see how much is over, whether or not the list knew the package.
        if groceries::freeze(need, Some(&whole), last) {
            batch.keeps = None;
            batch.stock.expires_on = None;
        }
        kitchen.batches.push(batch);
        receipts.insert(
            0,
            Sold {
                food: package.key.clone(),
                amount: Amount {
                    quantity: package.amount,
                    unit: package.unit.clone(),
                },
                holds: None,
                price: Some(Price {
                    cents: package.cents,
                    on: today,
                }),
            },
        );
    }
    month.trips += 1;
}

/// How many days from now the last dish that needs it is cooked.
fn last_cooked_in(need: &Need, plan: &[Planned], today: Date) -> i32 {
    plan.iter()
        .filter(|planned| {
            matches!(&planned.dinner, Dinner::Cook { recipe_id } if need.recipes.contains(recipe_id))
        })
        .map(|planned| (planned.date - today).get_days())
        .max()
        .unwrap_or(0)
}

fn cook(kitchen: &mut Kitchen, recipe: &Candidate, staples: &Staples, day: i64) {
    for line in &recipe.lines {
        let key = line.key();
        if staples.not_counted(line, key.as_deref()).is_some() {
            continue;
        }
        let key = compact_key(&key.unwrap());
        let mut stocks: Vec<_> = kitchen
            .batches
            .iter()
            .map(|batch| batch.stock.clone())
            .filter(|stock| compact_key(&stock.key) == key)
            .collect();
        let unit = line.unit.as_deref().unwrap_or("each");
        kitchen::take(line.quantity.unwrap(), unit, &line.line, &mut stocks);
        for stock in stocks {
            let batch = kitchen.batches.iter_mut().find(|b| b.stock.id == stock.id);
            batch.unwrap().stock = stock;
        }
    }
    kitchen.leftovers.push(Leftover {
        recipe_id: recipe.recipe_id.clone(),
        servings: recipe.servings.unwrap_or(1),
        cooked: day,
        evenings: 0,
    });
}

fn eat(kitchen: &mut Kitchen, recipe_id: &str) -> bool {
    let kept = kitchen.leftovers.iter_mut().filter(|l| l.servings > 0);
    let found = kept
        .filter(|l| l.recipe_id == recipe_id)
        .min_by_key(|l| l.cooked);
    found
        .map(|left| {
            left.servings -= 1;
            left.evenings += 1;
        })
        .is_some()
}

/// Four weeks: plan and shop on the first day of each, then cook what the plan says.
fn live(person: &Person) -> Month {
    let (library, packages) = (recipes(), shop());
    let recipe = |id: &str| library.iter().find(|c| c.recipe_id == id).unwrap();
    let staple_names = default_pantry_staples();
    let staples = Staples::new(&staple_names);
    let avoid = Avoided::new(&person.avoid);
    let weights = FoodWeights::new();
    let (mut month, mut kitchen, mut receipts) = (Month::default(), Kitchen::default(), vec![]);
    let mut plan: Vec<Planned> = Vec::new();
    for day in 0..DAYS {
        let today = START.checked_add(day.days()).unwrap();
        let (cents, servings) = kitchen.throw_out(day);
        month.spoiled += cents;
        month.thrown += servings;
        let shops = day % 7 == 0;
        {
            let lately: Vec<(String, u8)> = month
                .cooked
                .iter()
                .filter(|(on, ..)| day - on <= i64::from(LATELY_DAYS))
                .map(|(on, dish, ..)| (dish.clone(), (day - on) as u8))
                .collect();
            let known: &[Sold] = if person.receipts { &receipts } else { &[] };
            let ahead = Ahead {
                candidates: &library,
                stocks: kitchen.stocks(),
                sold: known,
                weights: &weights,
                kept: kitchen
                    .leftovers
                    .iter()
                    .map(|left| Kept {
                        recipe_id: left.recipe_id.clone(),
                        servings: left.servings,
                        cooked: START.checked_add(left.cooked.days()).unwrap(),
                        frozen: false,
                        evenings: left.evenings,
                    })
                    .collect(),
                yesterday: month.yesterday.clone(),
                shops_first: shops,
                // The week as it was planned at the shop, as far as it still works out.
                evenings: (day % 7..7)
                    .map(|n| {
                        let date = today.checked_add((n - day % 7).days()).unwrap();
                        let planned = plan.iter().find(|planned| planned.date == date);
                        Evening {
                            date,
                            trains: person.trains.contains(&n),
                            shakes_g: 0,
                            minutes: person.minutes,
                            chosen: planned.map(|planned| planned.dinner.clone()),
                            not: vec![],
                            often_out: None,
                        }
                    })
                    .collect(),
                request: Request {
                    meal: Some(Meal::Dinner),
                    remaining: Remaining {
                        kcal: person.kcal.map(|kcal| kcal * 2 / 5),
                        protein_g: person.protein.map(u64::from),
                        ..Remaining::default()
                    },
                    preferences: &person.cuisines,
                    pantry_staples: &staple_names,
                    avoid: Some(&avoid),
                    lately: &lately,
                    last_main: month.cooked.last().and_then(|(_, _, main, _)| *main),
                    meal_protein_g: intake::meal_protein_g(
                        &Goal::default(),
                        &DayTargets {
                            protein_g: person.protein,
                            ..DayTargets::default()
                        },
                        if person.lifts {
                            PlanGoal::MuscleGrowth
                        } else {
                            PlanGoal::General
                        },
                    ),
                    ..Request::default()
                },
            };
            let mut next = dinners::plan(&ahead);
            for planned in &mut next {
                let same = plan
                    .iter()
                    .find(|before| before.date == planned.date && before.dinner == planned.dinner);
                if let Some(before) = same {
                    planned.why.clone_from(&before.why);
                }
            }
            plan = next;
        }
        if shops {
            let known: &[Sold] = if person.receipts { &receipts } else { &[] };
            let cooks: Vec<Cooking<'_>> = plan
                .iter()
                .filter_map(|planned| match &planned.dinner {
                    Dinner::Cook { recipe_id } => {
                        Some(Cooking::of(recipe(recipe_id), planned.date))
                    }
                    _ => None,
                })
                .collect();
            let pantry = Pantry::new(kitchen.stocks());
            let mut needs = groceries::needs(&cooks, &mut pantry.open(), &staples);
            // They look at what the list says to check, and buy it again.
            if !needs.check.is_empty() {
                let old: Vec<String> = needs.check.iter().map(|c| c.food.clone()).collect();
                let mut stocks = kitchen.stocks();
                stocks.retain(|stock| !old.contains(&compact_key(&stock.key)));
                needs = groceries::needs(&cooks, &mut Pantry::new(stocks).open(), &staples);
                assert!(needs.check.is_empty());
            }
            let bought: Vec<_> = needs
                .buy
                .iter()
                .map(|need| groceries::purchase_of(need, known, &weights))
                .collect();
            month
                .lists
                .push((today, list_text(&needs.buy, &bought, recipe, &plan, today)));
            buy(
                &mut month,
                &mut kitchen,
                &mut receipts,
                &needs.buy,
                &packages,
                day,
                &plan,
            );
        }
        let Some(tonight) = plan.iter().find(|planned| planned.date == today) else {
            month.yesterday = None;
            month.dinners.push((today, "nothing".into(), String::new()));
            continue;
        };
        if person.skips.is_some_and(|every| day % every == every - 1) {
            month.yesterday = None;
            month.dinners.push((today, "out".into(), String::new()));
            continue;
        }
        let (name, dish) = match &tonight.dinner {
            Dinner::Cook { recipe_id } => {
                let dish = recipe(recipe_id);
                let pantry = Pantry::new(kitchen.stocks());
                let short =
                    groceries::needs(&[Cooking::of(dish, today)], &mut pantry.open(), &staples).buy;
                if !short.is_empty() {
                    month.missing += 1;
                    let foods = short.iter().map(|need| need.food.as_str());
                    month.gone.push(format!(
                        "{} for {} on {}",
                        foods.collect::<Vec<_>>().join(", "),
                        dish.name,
                        today.strftime("%a %b %-d")
                    ));
                    buy(
                        &mut month,
                        &mut kitchen,
                        &mut receipts,
                        &short,
                        &packages,
                        day,
                        &[],
                    );
                }
                cook(&mut kitchen, dish, &staples, day);
                month.cooked.push((
                    day,
                    dish.dish_id.clone(),
                    dish.main_food(),
                    dish.total_minutes,
                ));
                (dish.name.clone(), dish)
            }
            Dinner::Leftovers { recipe_id } => {
                let dish = recipe(recipe_id);
                (format!("{} (left over)", dish.name), dish)
            }
            Dinner::Out => unreachable!("nobody chose that"),
        };
        assert!(
            eat(&mut kitchen, &dish.recipe_id),
            "{today}: no {name} left"
        );
        month
            .protein
            .extend(dish.per_serving.and_then(|per| per.protein_g));
        month.yesterday = Some(dish.recipe_id.clone());
        month.dinners.push((today, name, tonight.why.clone()));
        // Lunch is what is left of an earlier day, without taking tomorrow's dinner.
        let planned: Vec<&str> = plan
            .iter()
            .filter(|planned| planned.date > today)
            .filter_map(|planned| match &planned.dinner {
                Dinner::Leftovers { recipe_id } => Some(recipe_id.as_str()),
                _ => None,
            })
            .collect();
        let lunch = kitchen
            .leftovers
            .iter_mut()
            .filter(|left| {
                let kept = u32::from(planned.contains(&left.recipe_id.as_str()));
                left.servings > kept && left.cooked < day
            })
            .min_by_key(|left| left.cooked);
        if let Some(lunch) = lunch {
            lunch.servings -= 1;
        }
    }
    month
}

fn list_text<'c>(
    needs: &[Need],
    bought: &[Option<groceries::Purchase>],
    recipe: impl Fn(&str) -> &'c Candidate,
    plan: &[Planned],
    today: Date,
) -> Vec<String> {
    let mut lines: Vec<_> = needs
        .iter()
        .zip(bought)
        .map(|(need, bought)| {
            let unit = need.amount.as_ref().map(|amount| amount.unit.as_str());
            let mut text = need.name.clone();
            if let Some(amount) = &need.amount {
                let unit = if amount.unit == "each" {
                    ""
                } else {
                    &amount.unit
                };
                text = format!("{text}, {} {unit}", amount.quantity)
                    .trim_end()
                    .to_owned();
            }
            if let Some(bought) = bought {
                text = format!(
                    "{text} -> {} x {} {}",
                    bought.packages, bought.package.quantity, bought.package.unit
                );
                if let (Some(cents), Some(on)) = (bought.cents, bought.paid_on) {
                    text = format!(
                        "{text}, ${}.{:02} (paid {})",
                        cents / 100,
                        cents % 100,
                        on.strftime("%b %-d")
                    );
                }
            }
            if groceries::freeze(need, bought.as_ref(), last_cooked_in(need, plan, today)) {
                text = format!("{text}, freeze what is for later");
            }
            let dishes: Vec<&str> = need
                .recipes
                .iter()
                .map(|id| recipe(id).name.as_str())
                .collect();
            (
                groceries::aisle(&need.name, unit),
                format!("{text}  [{}]", dishes.join(", ")),
            )
        })
        .collect();
    lines.sort();
    let cost = groceries::cost(bought.iter().map(Option::as_ref));
    let mut out: Vec<String> = lines
        .into_iter()
        .map(|(aisle, text)| format!("{aisle:?}: {text}"))
        .collect();
    out.push(match cost.known_cents {
        Some(cents) => format!(
            "Known: ${}.{:02} for {} of {} things",
            cents / 100,
            cents % 100,
            cost.priced,
            cost.priced + cost.unpriced
        ),
        None => "No prices known yet".to_owned(),
    });
    out
}

#[test]
#[ignore = "prints the weeks to read"]
fn report() {
    for person in people() {
        let month = live(&person);
        let dishes: BTreeSet<_> = month.cooked.iter().map(|(_, dish, ..)| dish).collect();
        let protein = month.protein.iter().sum::<f64>() / month.protein.len().max(1) as f64;
        println!(
            "\n==== {}\n{} dishes, cooked {} times in {DAYS} days | trips {} | short at the stove {} | \
             spent ${:.2} | spoiled ${:.2} | servings thrown out {} | {protein:.0} g protein a dinner",
            person.name,
            dishes.len(),
            month.cooked.len(),
            month.trips,
            month.missing,
            month.spent as f64 / 100.0,
            month.spoiled as f64 / 100.0,
            month.thrown,
        );
        for gone in &month.gone {
            println!("  gone: {gone}");
        }
        for (n, (date, name, why)) in month.dinners.iter().enumerate() {
            if n % 7 == 0 && n < 14 {
                println!("  list for the week of {date}:");
                for line in &month.lists[n / 7].1 {
                    println!("    {line}");
                }
            }
            if n < 14 {
                println!("  {}  {name}  - {why}", date.strftime("%a %b %-d"));
            }
        }
    }
}

#[test]
fn every_month_keeps_its_limits() {
    for person in people() {
        let month = live(&person);
        let name = person.name;
        assert!(
            month
                .dinners
                .iter()
                .all(|(_, dinner, _)| dinner != "nothing"),
            "{name}: an evening without an idea"
        );
        for pair in month.dinners.windows(2) {
            let same = pair[0].1.trim_end_matches(" (left over)")
                == pair[1].1.trim_end_matches(" (left over)");
            assert!(!same || pair[0].1 == "out", "{name}: {pair:?}");
        }
        let mut times: BTreeMap<&str, Vec<i64>> = BTreeMap::new();
        for (day, dish, ..) in &month.cooked {
            times.entry(dish).or_default().push(*day);
        }
        assert!(times.len() >= 8, "{name}: only {} dishes", times.len());
        for (dish, days) in &times {
            assert!(
                days.windows(2).all(|pair| pair[1] - pair[0] >= 7),
                "{name}: {dish} on {days:?}"
            );
        }
        assert_eq!(month.missing, 0, "{name}: something was not on the list");
        assert_eq!(month.trips, 4, "{name}: one shop a week");
        assert!(
            month.spoiled * 100 <= month.spent * 20,
            "{name}: ${} of ${} spoiled",
            month.spoiled / 100,
            month.spent / 100
        );
        if let Some(limit) = person.minutes {
            let slow = month.cooked.iter().find(|c| c.3.is_none_or(|m| m > limit));
            assert_eq!(slow, None, "{name}");
        }
        if !person.avoid.is_empty() {
            let meat = month.cooked.iter().find(|(_, _, main, _)| {
                !matches!(
                    main,
                    None | Some(MainFood::Beans | MainFood::Eggs | MainFood::Tofu)
                )
            });
            assert_eq!(meat, None, "{name}");
        }
        if let Some(protein) = person.protein {
            let mean = month.protein.iter().sum::<f64>() / month.protein.len() as f64;
            assert!(
                mean >= f64::from(protein) / 4.0,
                "{name}: {mean:.0} g a dinner"
            );
        }
    }
}

#[test]
fn the_same_week_is_planned_the_same_way_twice() {
    for person in people() {
        let names = |month: Month| {
            let all: Vec<String> = month.dinners.into_iter().map(|(_, name, _)| name).collect();
            all
        };
        assert_eq!(names(live(&person)), names(live(&person)));
    }
}

#[test]
fn the_shop_sells_what_every_recipe_needs() {
    let packages = shop();
    let staples = Staples::new(&default_pantry_staples());
    let library = recipes();
    let all: Vec<Cooking<'_>> = library.iter().map(|one| Cooking::of(one, START)).collect();
    let needs = groceries::needs(&all, &mut Pantry::default().open(), &staples);
    let foods: HashSet<&str> = needs.buy.iter().map(|need| need.food.as_str()).collect();
    for need in library.iter().flat_map(|one| {
        groceries::needs(
            &[Cooking::of(one, START)],
            &mut Pantry::default().open(),
            &staples,
        )
        .buy
    }) {
        assert!(foods.contains(need.food.as_str()));
        let unit = need.amount.map_or("each".to_owned(), |amount| amount.unit);
        assert!(
            sold(&packages, &need.food, &unit).is_some(),
            "{} in {unit}",
            need.food
        );
    }
    assert!(
        packages
            .iter()
            .all(|package| package.amount > Quantity::ZERO)
    );
}
