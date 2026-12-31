//! What makes sense next on a day with little or nothing planned, from what is really there.
//!
//! What is planned counts: together they are [`AT_MOST`] things at most, so Today never becomes a
//! list of chores. After midnight, before the owner sleeps, only a workout left open is worth
//! saying: the rest is for a new day.

use serde::Serialize;

use crate::schedule::AppAction;

/// Planned things and ideas together.
pub const AT_MOST: usize = 3;
/// A weight older than this no longer says how it is going.
const WEIGHED_DAYS: i32 = 7;

/// What is stored, as it is now.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// What is on the schedule and still open.
    pub open: usize,
    /// It is after midnight, and the owner hasn't slept yet.
    pub evening: bool,
    /// A workout that is open and not on the schedule.
    pub unfinished: Option<Unfinished>,
    pub training: Training,
    pub dinner: Dinner,
    pub weight: Weight,
}

#[derive(Clone, Debug)]
pub struct Unfinished {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug, Default)]
pub enum Training {
    /// There is no place to train at yet.
    #[default]
    NotSetUp,
    /// The plan has its own days, so its workouts are on the schedule.
    OnItsDays,
    /// Workouts on any day.
    AnyDay {
        minutes: u16,
        place: Option<String>,
        /// Days since the last one. `None` when there was none lately.
        last: Option<i32>,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dinner {
    /// Nothing is planned for today, and there are recipes to choose from.
    Open,
    /// Planned or cooked, or there is nothing to choose from.
    #[default]
    Settled,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Weight {
    /// The owner has no goal it says anything about.
    #[default]
    NoGoal,
    Never,
    /// Days since the last one.
    Last(i32),
}

#[derive(Clone, Serialize)]
pub struct Idea {
    pub id: &'static str,
    pub area: &'static str,
    pub title: String,
    pub why: String,
    pub action: Option<AppAction>,
}

fn idea(
    id: &'static str,
    area: &'static str,
    title: impl Into<String>,
    why: impl Into<String>,
    (label, href): (&str, impl Into<String>),
) -> Idea {
    Idea {
        id,
        area,
        title: title.into(),
        why: why.into(),
        action: AppAction::new(label, href),
    }
}

fn days_ago(days: i32) -> String {
    match days {
        0 => "today".to_owned(),
        1 => "yesterday".to_owned(),
        days => format!("{days} days ago"),
    }
}

/// The first one matters most.
pub fn ideas(facts: &Facts) -> Vec<Idea> {
    let mut found = Vec::new();
    if let Some(workout) = &facts.unfinished {
        found.push(idea(
            "workout",
            "fitness",
            &workout.title,
            "You started it and it is still open.",
            ("Continue", format!("/train/workout?session={}", workout.id)),
        ));
    }
    if !facts.evening {
        match &facts.training {
            Training::NotSetUp => found.push(idea(
                "training",
                "fitness",
                "Set up your training",
                "Where you train, what you have there and what you want from it.",
                ("Start", "/train"),
            )),
            Training::AnyDay {
                minutes,
                place,
                last,
            } if facts.unfinished.is_none() && *last != Some(0) => {
                let mut why = match place {
                    Some(place) => format!("{minutes} min at {place}."),
                    None => format!("{minutes} min."),
                };
                if let Some(last) = last {
                    why.push_str(&format!(" The last one was {}.", days_ago(*last)));
                }
                found.push(idea(
                    "nextWorkout",
                    "fitness",
                    "Your next workout",
                    why,
                    ("See it", "/train"),
                ));
            }
            Training::AnyDay { .. } | Training::OnItsDays => {}
        }
        if facts.dinner == Dinner::Open {
            found.push(idea(
                "dinner",
                "cooking",
                "Choose tonight's dinner",
                "Nothing is planned for tonight yet.",
                ("See ideas", "/food/dinners"),
            ));
        }
        match facts.weight {
            Weight::Never => found.push(idea(
                "weight",
                "fitness",
                "Log your first weight",
                "From then on you can see how you're doing against your goal.",
                ("Log weight", "/train/body#weigh"),
            )),
            Weight::Last(days) if days >= WEIGHED_DAYS => found.push(idea(
                "weight",
                "fitness",
                "Log your weight",
                format!("The last one was {}.", days_ago(days)),
                ("Log weight", "/train/body#weigh"),
            )),
            Weight::Last(_) | Weight::NoGoal => {}
        }
    }
    found.truncate(AT_MOST.saturating_sub(facts.open));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(facts: &Facts) -> Vec<&'static str> {
        ideas(facts).into_iter().map(|idea| idea.id).collect()
    }

    fn any_day(last: Option<i32>) -> Training {
        Training::AnyDay {
            minutes: 30,
            place: Some("Home".to_owned()),
            last,
        }
    }

    #[test]
    fn an_empty_app_starts_with_setting_it_up() {
        let facts = Facts {
            dinner: Dinner::Open,
            ..Facts::default()
        };
        assert_eq!(ids(&facts), ["training", "dinner"]);
    }

    #[test]
    fn it_says_only_what_is_missing() {
        let mut facts = Facts {
            training: any_day(Some(2)),
            dinner: Dinner::Open,
            weight: Weight::Never,
            ..Facts::default()
        };
        assert_eq!(ids(&facts), ["nextWorkout", "dinner", "weight"]);
        let workout = &ideas(&facts)[0];
        assert_eq!(workout.why, "30 min at Home. The last one was 2 days ago.");
        facts.training = any_day(Some(0));
        facts.dinner = Dinner::Settled;
        facts.weight = Weight::Last(6);
        assert!(ids(&facts).is_empty());
        facts.weight = Weight::Last(7);
        assert_eq!(ids(&facts), ["weight"]);
        assert_eq!(ideas(&facts)[0].why, "The last one was 7 days ago.");
        facts.training = any_day(None);
        assert_eq!(ideas(&facts)[0].why, "30 min at Home.");
    }

    #[test]
    fn what_is_planned_counts() {
        let mut facts = Facts {
            open: 2,
            training: any_day(None),
            dinner: Dinner::Open,
            weight: Weight::Never,
            ..Facts::default()
        };
        assert_eq!(ids(&facts), ["nextWorkout"]);
        facts.open = 5;
        assert!(ids(&facts).is_empty());
    }

    #[test]
    fn an_open_workout_comes_first_and_alone_after_midnight() {
        let mut facts = Facts {
            unfinished: Some(Unfinished {
                id: "one".to_owned(),
                title: "Upper".to_owned(),
            }),
            training: any_day(Some(3)),
            dinner: Dinner::Open,
            weight: Weight::Never,
            ..Facts::default()
        };
        assert_eq!(ids(&facts), ["workout", "dinner", "weight"]);
        facts.evening = true;
        assert_eq!(ids(&facts), ["workout"]);
        facts.unfinished = None;
        assert!(ids(&facts).is_empty());
    }
}
