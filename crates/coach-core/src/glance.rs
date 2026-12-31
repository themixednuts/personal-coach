//! What matters now, for a screen as small as a widget: the workout, the food so far and what is
//! still ahead today. The wire contract between coach-server and anything that shows it outside the
//! app, which keeps the last answer and shows it with its time while the server can't be reached.

use jiff::civil::Date;
use serde::Serialize;

use crate::{
    goals::Goal,
    intake::{Intake, Range, day_targets},
    nutrition::{FoodEntry, Nutrient, totals},
};

/// Goes up when an older reader would show something wrong. A script stays on a phone for as long as
/// its owner likes, so rather add a field that an older one leaves out, as `Food::estimated` is.
pub const VERSION: u32 = 1;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Glance {
    pub version: u32,
    /// When it was true.
    pub at: String,
    /// The day it is for the owner. The food and what is ahead are only of this day.
    pub day: Date,
    /// The open workout, else the next one.
    pub workout: Option<Workout>,
    /// `None` when nothing is known, or the owner doesn't want any numbers.
    pub food: Option<Food>,
    /// The one to do next first.
    pub ahead: Vec<Ahead>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Workout {
    pub title: String,
    pub place: Option<String>,
    #[serde(flatten)]
    pub stands: Stands,
    /// Where the app shows it.
    pub path: &'static str,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Stands {
    /// Open since it was started.
    Going {
        since: String,
    },
    Paused {
        since: String,
    },
    /// Paused so long ago that it is probably over, but nobody finished it.
    Left {
        since: String,
    },
    /// Not started yet.
    Next {
        /// `None` when the plan has no days.
        day: Option<Date>,
        /// About how long it takes.
        minutes: u16,
    },
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Food {
    /// How many things were logged.
    pub logged: usize,
    pub protein: Option<Amount>,
    pub energy: Option<Amount>,
    /// In place of the ones above, where some of it is only estimated: "about 42 g", never a bare 42.
    /// Apart, so a reader that knows nothing of estimates shows less and nothing as measured.
    pub estimated: Estimated,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Estimated {
    pub protein: Option<Amount>,
    pub energy: Option<Amount>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Amount {
    pub eaten: u64,
    pub unit: &'static str,
    /// Things logged that don't say, so it is more than `eaten`.
    pub unknown: usize,
    /// What the day is planned for. Both ends are the same for the owner's own target.
    pub range: Option<Range>,
}

#[derive(Debug, Serialize)]
pub struct Ahead {
    pub title: String,
    /// What to call it when its title doesn't say. A bill comes without its amount: a small screen
    /// can be read by anyone nearby.
    pub kind: Option<Kind>,
    /// `17:30`. `None` for something without a time.
    pub at: Option<String>,
    /// How long it takes from then, when that is known.
    pub minutes: Option<i64>,
    pub path: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Dinner,
    Bill,
}

impl Food {
    pub fn of(eaten: &[FoodEntry], goal: &Goal, intake: &Intake) -> Option<Self> {
        if goal.food_numbers_off {
            return None;
        }
        let [energy, protein, ..] = totals(eaten, goal);
        let own = goal.protein_g.map(u32::from);
        let protein_range = own
            .map(|grams| Range {
                low: grams,
                high: grams,
            })
            .or(intake.protein.map(|protein| protein.grams));
        let apart = |so_far: &Nutrient, range| {
            let amount = Amount::of(so_far, eaten, range);
            if so_far.estimated > 0 {
                (None, amount)
            } else {
                (amount, None)
            }
        };
        let (protein, about_protein) = apart(&protein, protein_range);
        let (energy, about_energy) = apart(&energy, day_targets(goal, intake).kcal);
        let estimated = Estimated {
            protein: about_protein,
            energy: about_energy,
        };
        let known = protein.is_some() || energy.is_some() || estimated != Estimated::default();
        known.then_some(Self {
            logged: eaten.len(),
            protein,
            energy,
            estimated,
        })
    }
}

impl Amount {
    /// `None` when nothing that was logged says, or nothing was and there is no range either.
    fn of(so_far: &Nutrient, eaten: &[FoodEntry], range: Option<Range>) -> Option<Self> {
        let known = if eaten.is_empty() {
            range.map(|_| 0)
        } else {
            so_far.known
        };
        Some(Self {
            eaten: known?,
            unit: so_far.unit,
            unknown: so_far.missing,
            range,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nutrition::FoodSource;

    fn food(calories: Option<u16>, protein_g: Option<u16>) -> FoodEntry {
        FoodEntry {
            name: "Pretend stew".into(),
            portion: "1 bowl".into(),
            source: FoodSource::PackageLabel,
            calories,
            protein_g,
            carbs_g: None,
            fat_g: None,
            of_dish: None,
        }
    }

    fn amount(eaten: u64, unit: &'static str, unknown: usize, own: Option<u32>) -> Option<Amount> {
        Some(Amount {
            eaten,
            unit,
            unknown,
            range: own.map(|own| Range {
                low: own,
                high: own,
            }),
        })
    }

    #[test]
    fn food_says_only_what_is_known() {
        let none = Goal::default();
        let own = Goal {
            calories: Some(2000),
            protein_g: Some(120),
            ..Goal::default()
        };
        let intake = Intake::default();
        assert_eq!(Food::of(&[], &none, &intake), None);
        assert_eq!(Food::of(&[food(None, None)], &none, &intake), None);
        assert_eq!(Food::of(&[food(None, None)], &own, &intake), None);
        assert_eq!(
            Food::of(&[], &own, &intake),
            Some(Food {
                logged: 0,
                protein: amount(0, "g", 0, Some(120)),
                energy: amount(0, "kcal", 0, Some(2000)),
                estimated: Estimated::default(),
            })
        );
        assert_eq!(
            Food::of(
                &[food(Some(400), None), food(Some(90), None)],
                &own,
                &intake
            ),
            Some(Food {
                logged: 2,
                protein: None,
                energy: amount(490, "kcal", 0, Some(2000)),
                estimated: Estimated::default(),
            })
        );
        assert_eq!(
            Food::of(
                &[food(Some(400), Some(30)), food(None, Some(5))],
                &none,
                &intake
            ),
            Some(Food {
                logged: 2,
                protein: amount(35, "g", 0, None),
                energy: amount(400, "kcal", 1, None),
                estimated: Estimated::default(),
            })
        );
        let guessed = FoodEntry {
            source: FoodSource::Estimate,
            ..food(Some(300), None)
        };
        let day = Food::of(&[food(Some(400), Some(30)), guessed], &own, &intake).unwrap();
        assert_eq!(day.energy, None, "never as if it were measured");
        assert_eq!(day.estimated.energy.unwrap().eaten, 700);
        // The guess says nothing of protein.
        assert_eq!(
            (day.protein.unwrap().eaten, day.estimated.protein),
            (30, None)
        );
        let off = Goal {
            food_numbers_off: true,
            ..own
        };
        assert_eq!(Food::of(&[food(Some(400), Some(30))], &off, &intake), None);
    }
}
