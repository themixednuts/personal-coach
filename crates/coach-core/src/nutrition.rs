use std::collections::{HashMap, HashSet};

use jiff::civil::DateTime;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{goals::Goal, recipe_identity::fold_text, units::Quantity};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FoodInput {
    pub request_id: Uuid,
    pub name: String,
    pub portion: String,
    pub source: FoodSource,
    pub calories: String,
    pub protein_g: String,
    pub carbs_g: String,
    pub fat_g: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FoodSource {
    PackageLabel,
    FoodDatabase,
    Estimate,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoodEntry {
    pub name: String,
    /// Blank when the owner didn't say how much.
    pub portion: String,
    pub source: FoodSource,
    pub calories: Option<u16>,
    pub protein_g: Option<u16>,
    pub carbs_g: Option<u16>,
    pub fat_g: Option<u16>,
    /// The dish it was taken from, where nobody says how many that feeds.
    #[serde(default)]
    pub of_dish: Option<OfDish>,
}

/// All of a dish, and how much of that was eaten. Until the owner says, the entry has no numbers.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfDish {
    pub calories: Option<u32>,
    pub protein_g: Option<u32>,
    pub carbs_g: Option<u32>,
    pub fat_g: Option<u32>,
    /// 0.5 is half of it.
    pub share: Option<Quantity>,
    /// What they said the last times, to offer first.
    #[serde(default)]
    pub usual: Option<Quantity>,
}

/// What a removal took out of the diary; sent back unchanged, it puts the entry where it was.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovedFood {
    pub position: i64,
    pub entry: FoodEntry,
    /// When it was logged, and in which time zone, when that is known.
    #[serde(default)]
    pub logged_at: Option<String>,
    #[serde(default)]
    pub zone: Option<String>,
}

/// How far off an estimate may be, either way: nine in ten of the USDA recipes that state their
/// own calories are within this of what is worked out for them.
pub const ESTIMATE_OFF: f64 = 0.35;

impl FoodEntry {
    /// Its numbers are somebody's guess or worked out, not from a label or a database.
    pub fn is_estimate(&self) -> bool {
        self.source == FoodSource::Estimate
    }

    pub fn checked(self) -> Result<Self, &'static str> {
        Ok(Self {
            name: required_text(
                &self.name,
                "Enter a food or meal name, up to 120 characters.",
            )?,
            portion: portion_text(&self.portion)?,
            ..self
        })
    }
}

impl FoodInput {
    pub fn entry(self) -> Result<FoodEntry, &'static str> {
        Ok(FoodEntry {
            name: required_text(
                &self.name,
                "Enter a food or meal name, up to 120 characters.",
            )?,
            portion: portion_text(&self.portion)?,
            source: self.source,
            calories: amount(
                &self.calories,
                "Enter whole calories for this portion, or leave them blank.",
            )?,
            protein_g: amount(
                &self.protein_g,
                "Enter whole grams of protein, or leave them blank.",
            )?,
            carbs_g: amount(
                &self.carbs_g,
                "Enter whole grams of carbs, or leave them blank.",
            )?,
            fat_g: amount(
                &self.fat_g,
                "Enter whole grams of fat, or leave them blank.",
            )?,
            of_dish: None,
        })
    }
}

fn required_text(value: &str, message: &'static str) -> Result<String, &'static str> {
    let value = value.trim();
    if value.is_empty() || value.encode_utf16().count() > 120 {
        return Err(message);
    }
    Ok(value.to_owned())
}

fn portion_text(value: &str) -> Result<String, &'static str> {
    if value.trim().is_empty() {
        return Ok(String::new());
    }
    required_text(value, "Enter the portion in up to 120 characters.")
}

fn amount(value: &str, message: &'static str) -> Result<Option<u16>, &'static str> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    value.parse().map(Some).map_err(|_| message)
}

/// How far back a food counts as one that is eaten.
pub const LATELY_DAYS: i32 = 28;
/// Eaten within this many minutes of an hour is around that hour.
const AROUND_MINUTES: i64 = 90;
/// On this many days around the same hour, it is usual then.
const USUAL_DAYS: usize = 3;
/// Had this recently, it isn't the next thing to log.
const JUST_HAD_MINUTES: i64 = 4 * 60;

/// Something in the diary, and when it was eaten when that is known.
pub struct Eaten<'a> {
    pub entry: &'a FoodEntry,
    pub at: Option<DateTime>,
    /// In the last `LATELY_DAYS`.
    pub lately: bool,
}

/// A food from the diary, to log again as it was the last time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EatenBefore {
    #[serde(flatten)]
    pub entry: FoodEntry,
    /// How often in the last `LATELY_DAYS`.
    pub times: usize,
    /// Had around this hour on several days, and not in the last hours.
    pub usual_now: bool,
}

/// The foods of a diary, `eaten` from the newest to the oldest: first what is usual around this
/// hour, then what is eaten most, then what was eaten last. Counted, never guessed.
pub fn eaten_before<'a>(eaten: impl Iterator<Item = Eaten<'a>>, now: DateTime) -> Vec<EatenBefore> {
    struct Found<'a> {
        entry: &'a FoodEntry,
        times: usize,
        /// How many days ago, for each day it was had around this hour.
        around: HashSet<i64>,
        just_had: bool,
    }
    let mut order = Vec::new();
    let mut found: HashMap<String, Found> = HashMap::new();
    for Eaten { entry, at, lately } in eaten {
        let key = fold_text(&entry.name);
        let food = found.entry(key.clone()).or_insert_with(|| {
            order.push(key);
            Found {
                entry,
                times: 0,
                around: HashSet::new(),
                just_had: false,
            }
        });
        if !lately {
            continue;
        }
        food.times += 1;
        let Some(at) = at else { continue };
        let ago = now.duration_since(at).as_mins();
        food.just_had |= (0..JUST_HAD_MINUTES).contains(&ago);
        // The same hour of some day, also across midnight.
        let (since, day) = (ago + AROUND_MINUTES, 24 * 60);
        if since.rem_euclid(day) <= 2 * AROUND_MINUTES {
            food.around.insert(since.div_euclid(day));
        }
    }
    let mut foods: Vec<(usize, EatenBefore)> = (order.iter())
        .filter_map(|key| found.remove(key))
        .map(|food| {
            let usual_now = food.around.len() >= USUAL_DAYS && !food.just_had;
            let entry = food.entry.clone();
            let around = if usual_now { food.around.len() } else { 0 };
            let times = food.times;
            (
                around,
                EatenBefore {
                    entry,
                    times,
                    usual_now,
                },
            )
        })
        .collect();
    // Stable: of two alike, the one eaten last stays first.
    foods.sort_by_key(|(around, food)| std::cmp::Reverse((*around, food.times)));
    foods.into_iter().map(|(_, food)| food).collect()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Nutrient {
    pub label: &'static str,
    pub unit: &'static str,
    pub target: Option<u32>,
    pub known: Option<u64>,
    /// How much of `known` is only estimated. With any, `known` and `remaining` are "about".
    pub estimated: u64,
    pub missing: usize,
    pub remaining: Option<u64>,
}

impl Nutrient {
    /// How far off `known` may be, either way.
    pub fn off(&self) -> u64 {
        (self.estimated as f64 * ESTIMATE_OFF).round() as u64
    }

    /// The most and the least that may be left, when some of what was eaten is an estimate.
    pub fn may_be_left(&self) -> Option<(u64, u64)> {
        let (target, known) = (u64::from(self.target?), self.known?);
        self.remaining?;
        let off = self.off();
        let left = |eaten: u64| target.saturating_sub(eaten);
        Some((left(known + off), left(known.saturating_sub(off))))
    }
}

pub fn totals(entries: &[FoodEntry], goal: &Goal) -> [Nutrient; 4] {
    [
        summarize(
            "Calories",
            "kcal",
            goal.calories.map(u32::from),
            entries.iter().map(|e| (e.calories, e.is_estimate())),
        ),
        summarize(
            "Protein",
            "g",
            goal.protein_g.map(u32::from),
            entries.iter().map(|e| (e.protein_g, e.is_estimate())),
        ),
        summarize(
            "Carbohydrates",
            "g",
            goal.carbs_g().and_then(|value| u32::try_from(value).ok()),
            entries.iter().map(|e| (e.carbs_g, e.is_estimate())),
        ),
        summarize(
            "Fat",
            "g",
            goal.fat_g.map(u32::from),
            entries.iter().map(|e| (e.fat_g, e.is_estimate())),
        ),
    ]
}

fn summarize(
    label: &'static str,
    unit: &'static str,
    target: Option<u32>,
    values: impl Iterator<Item = (Option<u16>, bool)>,
) -> Nutrient {
    let (mut known, mut estimated, mut reported, mut missing) = (0, 0, 0, 0);
    for (value, is_estimate) in values {
        let Some(value) = value.map(u64::from) else {
            missing += 1;
            continue;
        };
        reported += 1;
        known += value;
        if is_estimate {
            estimated += value;
        }
    }
    let remaining = target
        .filter(|_| missing == 0)
        .map(|target| u64::from(target).saturating_sub(known));
    Nutrient {
        label,
        unit,
        target,
        known: (reported > 0 || missing == 0).then_some(known),
        estimated,
        missing,
        remaining,
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::{DateTime, date};

    use super::{Eaten, FoodEntry, FoodInput, FoodSource, eaten_before, summarize};

    fn food(name: &str, calories: Option<u16>) -> FoodEntry {
        FoodEntry {
            name: name.into(),
            portion: "1 bowl".into(),
            source: FoodSource::Estimate,
            calories,
            protein_g: None,
            carbs_g: None,
            fat_g: None,
            of_dish: None,
        }
    }

    /// Eaten at these moments, newest first.
    fn listed(diary: &[(&FoodEntry, Option<DateTime>)], now: DateTime) -> Vec<(String, bool)> {
        let eaten = diary.iter().map(|&(entry, at)| Eaten {
            entry,
            at,
            lately: true,
        });
        (eaten_before(eaten, now).into_iter())
            .map(|food| (food.entry.name, food.usual_now))
            .collect()
    }

    #[test]
    fn what_is_usual_at_this_hour_comes_first_also_across_midnight() {
        let (oats, toast, tea) = (food("Oats", None), food("Toast", None), food("Tea", None));
        let on = |day: i8, hour: i8, minute: i8| Some(date(2031, 3, day).at(hour, minute, 0, 0));
        // Toast around midnight on three nights, on both sides of it; oats every noon.
        let diary = [
            (&tea, on(12, 21, 0)),
            (&oats, on(12, 12, 10)),
            (&toast, on(12, 0, 30)),
            (&oats, on(11, 12, 0)),
            (&toast, on(10, 23, 20)),
            (&oats, on(10, 11, 50)),
            (&toast, on(9, 23, 50)),
            (&oats, on(9, 12, 5)),
        ];
        let night = date(2031, 3, 13).at(0, 5, 0, 0);
        assert_eq!(
            listed(&diary, night),
            [
                ("Toast".to_owned(), true),
                ("Oats".to_owned(), false),
                ("Tea".to_owned(), false)
            ]
        );
        let noon = date(2031, 3, 13).at(12, 20, 0, 0);
        assert_eq!(listed(&diary, noon)[0], ("Oats".to_owned(), true));
        // Twenty minutes after having it, it isn't offered as the next thing.
        let after = date(2031, 3, 12).at(12, 30, 0, 0);
        assert!(listed(&diary, after).iter().all(|(_, usual)| !usual));
    }

    #[test]
    fn two_days_or_an_unknown_time_are_no_habit() {
        let oats = food("Oats", None);
        let on = |day: i8| Some(date(2031, 3, day).at(8, 0, 0, 0));
        let now = date(2031, 3, 13).at(8, 0, 0, 0);
        assert!(!listed(&[(&oats, on(12)), (&oats, on(11))], now)[0].1);
        // Twice on one morning is one day.
        let twice = [(&oats, on(12)), (&oats, on(12)), (&oats, on(11))];
        assert!(!listed(&twice, now)[0].1);
        assert!(!listed(&[(&oats, None), (&oats, None), (&oats, None)], now)[0].1);
    }

    #[test]
    fn a_food_is_listed_once_as_it_was_the_last_time() {
        let (new, old) = (
            food("Café con leche", Some(120)),
            food("cafe con leche", None),
        );
        let now = date(2031, 3, 13).at(8, 0, 0, 0);
        let eaten = [&new, &old].map(|entry| Eaten {
            entry,
            at: None,
            lately: true,
        });
        let foods = eaten_before(eaten.into_iter(), now);
        assert_eq!(foods.len(), 1);
        assert_eq!((foods[0].entry.calories, foods[0].times), (Some(120), 2));
        assert_eq!(eaten_before(std::iter::empty(), now), []);
    }

    #[test]
    fn only_the_name_is_needed() {
        let input = |name: &str, portion: &str| {
            let blank = String::new;
            FoodInput {
                request_id: uuid::Uuid::nil(),
                name: name.into(),
                portion: portion.into(),
                source: FoodSource::Estimate,
                calories: blank(),
                protein_g: blank(),
                carbs_g: blank(),
                fat_g: blank(),
            }
            .entry()
        };
        assert_eq!(input("Burrito", "  ").unwrap().portion, "");
        assert_eq!(input("Burrito", " half ").unwrap().portion, "half");
        assert!(input(" ", "1").is_err());
        assert!(input("Burrito", &"x".repeat(121)).is_err());
    }

    #[test]
    fn missing_nutrients_never_count_as_zero_or_report_a_remaining_target() {
        let partial = summarize(
            "Protein",
            "g",
            Some(140),
            [(Some(17), false), (None, true)].into_iter(),
        );
        assert_eq!(partial.known, Some(17));
        assert_eq!(partial.missing, 1);
        assert_eq!(partial.remaining, None);

        let unknown = summarize("Fat", "g", Some(60), [(None, false)].into_iter());
        assert_eq!(unknown.known, None);
        assert_eq!(unknown.remaining, None);

        let zero = summarize("Fat", "g", Some(60), [(Some(0), true)].into_iter());
        assert_eq!(zero.known, Some(0));
        assert_eq!((zero.remaining, zero.estimated), (Some(60), 0));
    }

    #[test]
    fn an_estimate_makes_the_total_and_what_is_left_about() {
        let day = [(Some(400), false), (Some(600), true)];
        let day = summarize("Calories", "kcal", Some(2000), day.into_iter());
        assert_eq!((day.known, day.estimated), (Some(1000), 600));
        assert_eq!(day.remaining, Some(1000));
        assert_eq!(day.may_be_left(), Some((790, 1210)));
        let measured = [(Some(1000), false)].into_iter();
        let measured = summarize("Calories", "kcal", Some(2000), measured);
        assert_eq!(measured.may_be_left(), Some((1000, 1000)));
    }
}
