use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::intake::Sex;

/// Cuisine ids the owner can prefer. A preference may only boost a recipe's rank; it never
/// filters other cuisines out.
pub const CUISINES: [&str; 14] = [
    "dominican",
    "mexican",
    "italian",
    "chinese",
    "japanese",
    "korean",
    "indian",
    "thai",
    "vietnamese",
    "mediterranean",
    "middleEastern",
    "american",
    "french",
    "caribbean",
];
pub const MAX_CUISINE_PREFERENCES: usize = 8;
const BIRTH_YEARS: std::ops::RangeInclusive<i16> = 1900..=2100;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Goal {
    /// Beside the training goal, not instead of it. `None` when the owner hasn't said. A weight
    /// and a day may go with it.
    pub lose_fat: Option<bool>,
    /// The weight to reach, not the weight now.
    pub weight_lb: Option<f64>,
    /// When to reach it. May be past; only ever there with `weight_lb`.
    pub weight_by: Option<Date>,
    pub height_in: Option<f64>,
    pub exercise: String,
    pub calories: Option<u16>,
    pub protein_g: Option<u16>,
    pub fat_g: Option<u16>,
    /// Ids from `CUISINES`, in the owner's order, without repeats.
    pub cuisine_preferences: Vec<String>,
    /// Never suggested: `diet` groups and foods in the owner's words.
    #[serde(default)]
    pub avoid_foods: Vec<String>,
    /// With the height, only for a first range of calories (`intake`).
    #[serde(default)]
    pub birth_year: Option<i16>,
    #[serde(default)]
    pub sex: Option<Sex>,
    /// No calorie or protein numbers anywhere, and none are worked out.
    #[serde(default)]
    pub food_numbers_off: bool,
    /// How many people dinner is for. `None` until the owner says: then it is for them alone.
    #[serde(default)]
    pub eaters: Option<u8>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalInput {
    pub version: u32,
    #[serde(default)]
    pub lose_fat: Option<bool>,
    pub weight_lb: String,
    #[serde(default)]
    pub weight_by: String,
    pub height_in: String,
    pub exercise: String,
    pub calories: String,
    pub protein_g: String,
    pub fat_g: String,
    #[serde(default)]
    pub cuisine_preferences: Vec<String>,
    #[serde(default)]
    pub avoid_foods: Vec<String>,
    #[serde(default)]
    pub birth_year: String,
    #[serde(default)]
    pub sex: Option<Sex>,
    #[serde(default)]
    pub food_numbers_off: bool,
    #[serde(default)]
    pub eaters: String,
}

/// More than this is catering.
const EATERS: std::ops::RangeInclusive<u8> = 1..=12;

impl GoalInput {
    pub fn validate(&self) -> Result<Goal, &'static str> {
        let mut goal = Goal {
            lose_fat: self.lose_fat,
            weight_lb: optional_number(&self.weight_lb, |value| {
                value
                    .parse::<f64>()
                    .ok()
                    .filter(|value| (1.0..=1500.0).contains(value))
            })
            .ok_or("Enter a weight between 1 and 1500 lb.")?,
            weight_by: optional_number(&self.weight_by, |value| value.parse().ok())
                .ok_or("Choose a day for your weight goal.")?,
            height_in: optional_number(&self.height_in, |value| {
                value
                    .parse::<f64>()
                    .ok()
                    .filter(|value| (1.0..=120.0).contains(value))
            })
            .ok_or("Enter a height between 1 and 120 inches.")?,
            exercise: self.exercise.trim().to_owned(),
            calories: optional_number(&self.calories, positive_whole)
                .ok_or("Enter a positive whole number for calories.")?,
            protein_g: optional_number(&self.protein_g, positive_whole)
                .ok_or("Enter a positive whole number for protein.")?,
            fat_g: optional_number(&self.fat_g, positive_whole)
                .ok_or("Enter a positive whole number for fat.")?,
            cuisine_preferences: cuisine_preferences(&self.cuisine_preferences)?,
            avoid_foods: crate::diet::avoided_foods(&self.avoid_foods)?,
            birth_year: optional_number(&self.birth_year, |value| {
                value
                    .parse::<i16>()
                    .ok()
                    .filter(|year| BIRTH_YEARS.contains(year))
            })
            .ok_or("Enter the year you were born, like 1990.")?,
            sex: self.sex,
            food_numbers_off: self.food_numbers_off,
            eaters: optional_number(&self.eaters, |value| {
                value.parse().ok().filter(|eaters| EATERS.contains(eaters))
            })
            .ok_or("Enter how many eat, from 1 to 12.")?,
        };
        if goal.weight_lb.is_none() {
            goal.weight_by = None;
        }
        if goal.exercise.encode_utf16().count() > 80 {
            return Err("Keep the exercise focus to 80 characters.");
        }
        if goal.carbs_g().is_some_and(|carbs| carbs < 0) {
            return Err("Protein and fat exceed the calorie target. Adjust those targets first.");
        }
        Ok(goal)
    }
}

/// Trims and drops repeats; rejects ids outside `CUISINES` and more than
/// `MAX_CUISINE_PREFERENCES`.
fn cuisine_preferences(ids: &[String]) -> Result<Vec<String>, &'static str> {
    let mut chosen: Vec<String> = Vec::new();
    for id in ids {
        let id = id.trim();
        if !CUISINES.contains(&id) {
            return Err("Choose cuisines from the list.");
        }
        if !chosen.iter().any(|known| known == id) {
            chosen.push(id.to_owned());
        }
    }
    if chosen.len() > MAX_CUISINE_PREFERENCES {
        return Err("Choose up to 8 cuisines.");
    }
    Ok(chosen)
}

fn positive_whole(value: &str) -> Option<u16> {
    value.parse::<u16>().ok().filter(|value| *value > 0)
}

fn optional_number<T>(value: &str, parse: impl FnOnce(&str) -> Option<T>) -> Option<Option<T>> {
    let value = value.trim();
    if value.is_empty() {
        Some(None)
    } else {
        parse(value).map(Some)
    }
}

impl Goal {
    /// How many people dinner is for.
    pub fn eats(&self) -> u32 {
        self.eaters.unwrap_or(1).max(1).into()
    }

    pub fn carbs_g(&self) -> Option<i32> {
        let energy = i32::from(self.calories?);
        let used = 4 * i32::from(self.protein_g?) + 9 * i32::from(self.fat_g?);
        Some((energy - used).div_euclid(4))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(cuisines: &[&str]) -> GoalInput {
        GoalInput {
            version: 0,
            lose_fat: None,
            weight_lb: String::new(),
            weight_by: String::new(),
            height_in: String::new(),
            exercise: String::new(),
            calories: String::new(),
            protein_g: String::new(),
            fat_g: String::new(),
            cuisine_preferences: cuisines.iter().map(|id| (*id).to_owned()).collect(),
            avoid_foods: Vec::new(),
            birth_year: String::new(),
            sex: None,
            food_numbers_off: false,
            eaters: String::new(),
        }
    }

    #[test]
    fn dinner_is_for_one_until_the_owner_says() {
        let eaters = |text: &str| {
            GoalInput {
                eaters: text.into(),
                ..input(&[])
            }
            .validate()
            .map(|goal| goal.eats())
        };
        assert_eq!(eaters(""), Ok(1));
        assert_eq!(eaters("4"), Ok(4));
        assert!(eaters("0").is_err() && eaters("13").is_err() && eaters("two").is_err());
    }

    #[test]
    fn cuisine_preferences_are_known_ids_without_repeats_and_at_most_eight() {
        let goal = input(&["dominican", " thai ", "dominican", "middleEastern"])
            .validate()
            .unwrap();
        assert_eq!(
            goal.cuisine_preferences,
            ["dominican", "thai", "middleEastern"]
        );
        assert!(
            input(&[])
                .validate()
                .unwrap()
                .cuisine_preferences
                .is_empty()
        );

        assert_eq!(
            input(&["Dominican"]).validate(),
            Err("Choose cuisines from the list.")
        );
        assert_eq!(
            input(&["klingon"]).validate(),
            Err("Choose cuisines from the list.")
        );
        assert_eq!(
            input(&CUISINES[..9]).validate(),
            Err("Choose up to 8 cuisines.")
        );
        assert_eq!(
            input(&CUISINES[..8])
                .validate()
                .unwrap()
                .cuisine_preferences
                .len(),
            8
        );
    }

    #[test]
    fn a_day_goes_with_a_weight_and_older_goals_have_none() {
        let dated = |weight: &str, by: &str| GoalInput {
            weight_lb: weight.into(),
            weight_by: by.into(),
            ..input(&[])
        };
        let by = |weight, day| dated(weight, day).validate().map(|goal| goal.weight_by);
        assert_eq!(
            by("170", "2031-09-01"),
            Ok(Some(jiff::civil::date(2031, 9, 1)))
        );
        assert_eq!(by("170", ""), Ok(None));
        assert_eq!(by("", "2031-09-01"), Ok(None));
        assert_eq!(by("170", "soon"), Err("Choose a day for your weight goal."));
    }

    #[test]
    fn json_uses_camel_case_cuisine_preferences() {
        let goal: Goal = serde_json::from_value(serde_json::json!({
            "weightLb": null, "heightIn": null, "exercise": "", "calories": null,
            "proteinG": null, "fatG": null, "cuisinePreferences": ["korean"]
        }))
        .unwrap();
        assert_eq!(goal.cuisine_preferences, ["korean"]);
        assert_eq!((goal.lose_fat, goal.weight_by), (None, None));
        assert_eq!(
            serde_json::to_value(&goal).unwrap()["cuisinePreferences"],
            serde_json::json!(["korean"])
        );
    }
}
