//! What happened with dishes and foods before, for what to suggest next: cooked, swapped away,
//! refused, thrown away, and evenings nobody cooked. Read from what the kitchen and the dinners
//! already keep; nothing is counted or stored for it.

use std::collections::{HashMap, HashSet};

use coach_core::{
    kitchen::EventKind,
    suggest::{Candidate, MainFood, Past, compact_key, match_key},
};
use drizzle::core::expr::{eq, gte, is_not_null, is_null};
use jiff::{ToSpan, civil::Date};

use crate::storage::{
    DbResult, Schema, SelectCook, SelectDinner, SelectPantryEvent, SelectPantryItem, Tx,
};

/// Longer ago than this says little about now.
const DAYS: i32 = 120;
/// Food thrown away in the last weeks isn't bought again for one dish.
const WASTED_DAYS: i32 = 42;
/// Refusing this many dishes of one main food, and never cooking one, is a no to the food.
const NEVER: usize = 3;
/// Weeks in a row without cooking on a day, before nothing is planned for it.
const WEEKS: i32 = 3;

#[derive(Debug, Default)]
pub struct Happened {
    /// By dish.
    pub past: HashMap<String, Past>,
    /// Space-folded keys of foods some of which was thrown away.
    pub wasted: Vec<String>,
    pub not_mains: Vec<MainFood>,
}

fn day_of(text: &str) -> Option<Date> {
    text.get(..10)?.parse().ok()
}

impl Happened {
    pub fn load(
        tx: &Tx<'_>,
        s: Schema,
        today: Date,
        candidates: &[Candidate],
        refused: &[String],
    ) -> DbResult<Self> {
        let since = today.saturating_sub(DAYS.days()).to_string();
        let dish: HashMap<&str, &Candidate> = candidates
            .iter()
            .map(|one| (one.recipe_id.as_str(), one))
            .collect();
        let cooks: Vec<SelectCook> = tx
            .select(())
            .from(s.cook)
            .r#where((
                is_not_null(s.cook.finished_at),
                is_null(s.cook.undone_at),
                gte(s.cook.day, &since),
            ))
            .all()?;
        let dinners: Vec<SelectDinner> = tx
            .select(())
            .from(s.dinner)
            .r#where(gte(s.dinner.day, &since))
            .all()?;
        let threw: Vec<(SelectPantryEvent, SelectPantryItem)> = tx
            .select(())
            .from(s.pantry_event)
            .inner_join((s.pantry_item, eq(s.pantry_event.item_id, s.pantry_item.id)))
            .r#where((
                eq(s.pantry_event.kind, EventKind::ThrewOut.as_str()),
                gte(s.pantry_event.created_at, &since),
            ))
            .all()?;
        let undone: Vec<SelectPantryEvent> = tx
            .select(())
            .from(s.pantry_event)
            .r#where(is_not_null(s.pantry_event.undoes))
            .all()?;
        let undone: HashSet<i64> = undone
            .into_iter()
            .filter_map(|event| event.undoes)
            .collect();
        let threw: Vec<_> = threw
            .into_iter()
            .filter(|(event, _)| !undone.contains(&event.seq))
            .collect();

        let mut past: HashMap<String, Past> = HashMap::new();
        // The last cook of each dish, to know what came after it.
        let mut last: HashMap<&str, (Date, &str)> = HashMap::new();
        for cook in &cooks {
            let (Some(recipe), Some(day)) = (
                dish.get(cook.recipe_id.as_str()),
                cook.day.as_deref().and_then(day_of),
            ) else {
                continue;
            };
            past.entry(recipe.dish_id.clone()).or_default().cooked += 1;
            let latest = last.entry(&recipe.dish_id).or_insert((day, &cook.id));
            if day >= latest.0 {
                *latest = (day, &cook.id);
            }
        }
        for (dish_id, (day, cook)) in &last {
            let thrown = (threw.iter()).any(|(_, item)| item.cook_id.as_deref() == Some(*cook));
            let past = past.entry((*dish_id).to_owned()).or_default();
            past.thrown = thrown;
            past.days = u16::try_from((today - *day).get_days().max(0)).ok();
        }
        for dinner in &dinners {
            let Some(day) = day_of(&dinner.day) else {
                continue;
            };
            let swapped: HashSet<&str> = (dinner.passed.iter())
                .filter_map(|recipe| Some(dish.get(recipe.as_str())?.dish_id.as_str()))
                .collect();
            for dish_id in swapped {
                if last.get(dish_id).is_none_or(|(cooked, _)| day > *cooked) {
                    past.entry(dish_id.to_owned()).or_default().swapped += 1;
                }
            }
        }

        let lately = today.saturating_sub(WASTED_DAYS.days());
        let mut wasted: Vec<String> = threw
            .iter()
            .filter(|(event, item)| {
                item.cook_id.is_none() && day_of(&event.created_at).is_some_and(|day| day >= lately)
            })
            .filter_map(|(_, item)| Some(compact_key(&match_key(&item.name, None)?)))
            .collect();
        wasted.sort();
        wasted.dedup();

        let mut said_no: HashMap<MainFood, usize> = HashMap::new();
        let mut cooked: HashSet<MainFood> = HashSet::new();
        let mut counted: HashSet<&str> = HashSet::new();
        for one in candidates {
            let Some(main) = one.main_food() else {
                continue;
            };
            if past.get(&one.dish_id).is_some_and(|past| past.cooked > 0) {
                cooked.insert(main);
            }
            if refused.contains(&one.dish_id) && counted.insert(&one.dish_id) {
                *said_no.entry(main).or_default() += 1;
            }
        }
        let not_mains = said_no
            .into_iter()
            .filter(|(main, times)| *times >= NEVER && !cooked.contains(main))
            .map(|(main, _)| main)
            .collect();
        Ok(Self {
            past,
            wasted,
            not_mains,
        })
    }
}

/// How many weeks in a row they said they weren't cooking on this day, when that is enough of them
/// to go by.
pub fn often_out(dinners: &[SelectDinner], day: Date) -> Option<u8> {
    let out = |weeks: i32| {
        let before = day.saturating_sub((weeks * 7).days()).to_string();
        let mut all = dinners.iter();
        all.any(|dinner| dinner.day == before && dinner.kind.as_deref() == Some("out"))
    };
    (1..=WEEKS).all(out).then_some(WEEKS as u8)
}

#[cfg(test)]
mod tests;
