//! What the plan looks at, what comes of it, and what each rule is based on, in the owner's words.
//! Nothing here decides anything: it says what the other modules do.

use jiff::civil::Date;
use serde::Serialize;

use super::aim::{Change, ChangeKind};
use super::history::{HABIT_DAYS, History};
use super::pace::Pace;
use crate::health_facts::{HealthDay, HealthFacts, UsualRange, days::ENOUGH_DAYS};
use crate::plan::TrainingPlan;
use crate::supplements::Water;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum From {
    /// Logged or answered here.
    Owner,
    AppleHealth,
}

/// What it does to a workout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Uses {
    /// The next workout is another one, and the owner can say no.
    Changes,
    /// Nothing changes before the owner says yes.
    Asks,
    Nothing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Look {
    pub id: &'static str,
    pub title: &'static str,
    pub from: From,
    pub uses: Uses,
    /// What is known. `None` means nothing is, which is never the same as zero.
    pub found: Option<String>,
    /// What today's workout does or asks because of it.
    pub now: Vec<String>,
    /// What it is for.
    pub does: String,
    /// What more of it would do.
    pub more: Option<String>,
}

/// The heart rate Apple Health has from one finished workout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkoutHeart {
    pub day: Date,
    pub minutes: u32,
    pub readings: u32,
    pub lowest: u32,
    pub highest: u32,
}

/// What there is to say something about.
pub struct Seen<'a> {
    pub plan: &'a TrainingPlan,
    pub lose_fat: bool,
    pub history: &'a History,
    /// The last four weeks.
    pub facts: &'a HealthFacts,
    /// Recorded running, cycling and the like in the last week.
    pub cardio_minutes: Option<u16>,
    /// In the last six weeks.
    pub weigh_ins: usize,
    /// The first weeks of creatine, while they last.
    pub water: Option<Water>,
    /// Of the last finished workout that has any.
    pub heart: Option<WorkoutHeart>,
    /// Today's.
    pub changes: &'a [Change],
}

fn count(number: usize, one: &str, many: &str) -> String {
    format!("{number} {}", if number == 1 { one } else { many })
}

fn hours(minutes: u32) -> String {
    format!("{} h {} min", minutes / 60, minutes % 60)
}

impl Seen<'_> {
    /// Today's changes that come from one thing, by their kind or the start of their key.
    fn now(&self, of: impl Fn(&Change) -> bool) -> Vec<String> {
        let all = self.changes.iter().filter(|change| of(change));
        all.map(|change| change.text.clone()).collect()
    }

    fn keyed(&self, start: &str) -> Vec<String> {
        self.now(|change| change.key.starts_with(start))
    }

    fn sets(&self) -> Look {
        use ChangeKind::{AfterBreak, EasierWeek, Harder, Heavier, Lighter, Swap};
        let history = self.history;
        let sets: u64 = (history.ids())
            .map(|id| history.sets_within(id, HABIT_DAYS))
            .sum();
        let sets = usize::try_from(sets).unwrap_or(usize::MAX);
        let days = history.days_trained(HABIT_DAYS);
        Look {
            id: "sets",
            title: "Sets you logged",
            from: From::Owner,
            uses: Uses::Changes,
            found: (sets > 0).then(|| {
                format!(
                    "{} on {} in the last 4 weeks.",
                    count(sets, "set", "sets"),
                    count(days, "day", "days")
                )
            }),
            now: self.now(|change| {
                let kind = change.kind;
                [Heavier, Lighter, Harder, Swap, EasierWeek, AfterBreak].contains(&kind)
            }),
            does: format!(
                "Sets the next reps and weight. All reps done means more next time, fewer means the same again. Nothing better in {} sessions brings another exercise{}",
                if self.lose_fat { 8 } else { 4 },
                if self.lose_fat {
                    ", because holding on is progress while you lose fat."
                } else {
                    "."
                }
            ),
            more: Some("Log every set you do, also the ones that went badly.".to_owned()),
        }
    }

    fn effort(&self) -> Look {
        let history = self.history;
        let lately = history.ids().flat_map(|id| history.of(id));
        let lately = lately.filter(|one| history.days_since(one.at) < HABIT_DAYS);
        let (mut all, mut said) = (0, 0);
        for set in lately.flat_map(|one| &one.sets) {
            all += 1;
            said += usize::from(set.rpe_tenths.is_some());
        }
        Look {
            id: "effort",
            title: "How hard a set was (RPE)",
            from: From::Owner,
            uses: Uses::Changes,
            found: (said > 0).then(|| {
                format!("Known for {said} of {} in the last 4 weeks.", count(all, "set", "sets"))
            }),
            now: Vec::new(),
            does: "Reps go up by about what you had left, and stay when nothing was.".to_owned(),
            more: (said * 2 < all || all == 0).then(|| {
                "Note it for the last set of each exercise: 10 is nothing left, 8 is two more reps. Light weights then get hard sooner.".to_owned()
            }),
        }
    }

    fn pace(&self) -> Look {
        let pace = Pace::of(self.history);
        Look {
            id: "pace",
            title: "How long your workouts take",
            from: From::Owner,
            uses: Uses::Changes,
            found: pace.map(|pace| {
                format!(
                    "The last {} took {}.",
                    count(pace.workouts, "workout", "workouts"),
                    pace.beside_the_plan()
                )
            }),
            now: self.keyed("pace:"),
            does: "When they run long, less goes into the next one, so it still ends in your time. Breaks over 5 minutes don't count.".to_owned(),
            more: pace.is_none().then(|| {
                "Two finished workouts of five sets or more, each set logged when it's done.".to_owned()
            }),
        }
    }

    fn days(&self) -> Look {
        let trained = self.history.days_trained(7);
        let started = self.history.last().is_some();
        let planned = self.plan.days_per_week;
        Look {
            id: "days",
            title: "Days you train",
            from: From::Owner,
            uses: Uses::Changes,
            found: started.then(|| match planned {
                Some(planned) => format!(
                    "{} in the last week, {planned} planned.",
                    count(trained, "day", "days")
                ),
                None => format!("{} in the last week.", count(trained, "day", "days")),
            }),
            now: self.now(|change| change.kind == ChangeKind::FewerDays),
            does: "A missed workout just comes next. After four weeks the plan is made for the days you really train. After two weeks off it starts lighter."
                .to_owned(),
            more: None,
        }
    }

    fn answers(&self) -> Look {
        let limits = self
            .plan
            .limitations
            .iter()
            .filter(|one| one.active)
            .count();
        let places = self.plan.locations.len();
        Look {
            id: "answers",
            title: "Gear, time and pain",
            from: From::Owner,
            uses: Uses::Changes,
            found: Some(format!(
                "{}, {}, {}.",
                count(places, "place", "places"),
                match self.plan.session_minutes {
                    Some(minutes) => format!("{minutes} minutes each time"),
                    None => "no length chosen".to_owned(),
                },
                match limits {
                    0 => "no limitations".to_owned(),
                    _ => count(limits, "limitation", "limitations"),
                }
            )),
            now: self.now(|change| {
                matches!(
                    change.kind,
                    ChangeKind::Setup | ChangeKind::Gear | ChangeKind::MoreTime
                )
            }),
            does: "Only exercises your gear allows, as many as fit your time. Something that hurts, added under Limitations, takes out what loads it. An open workout stays as it is."
                .to_owned(),
            more: None,
        }
    }

    fn nights(&self) -> Look {
        let nights = self.facts.days.iter().filter_map(|day| day.sleep.as_ref());
        let nights = nights.count();
        let usual = self.facts.usual.asleep_min;
        let last = self.facts.days.last().and_then(|day| day.sleep.as_ref());
        Look {
            id: "sleep",
            title: "Sleep",
            from: From::AppleHealth,
            uses: Uses::Asks,
            found: (nights > 0).then(|| {
                let mut text = format!("{} of the last 28.", count(nights, "night", "nights"));
                if let Some(night) = last {
                    text += &format!(" Last night {}", hours(night.asleep_min));
                    text += &match usual {
                        Some(usual) => format!(", usually {}.", hours(usual.middle)),
                        None => ".".to_owned(),
                    };
                }
                text
            }),
            now: self.keyed("sleep:"),
            does: "After one very short night or three short ones it asks whether to do one set less of everything."
                .to_owned(),
            more: until_usual(nights, usual, "Wear the Watch at night"),
        }
    }

    fn activity(&self) -> Look {
        let minutes = |day: &HealthDay| day.exercise_min;
        let days = self.facts.days.iter().filter_map(minutes).count();
        let usual = self.facts.usual.exercise_min;
        let mut found = Vec::new();
        if days > 0 {
            found.push(match usual {
                Some(usual) => format!(
                    "Active minutes on {} of the last 28 days, usually {} to {}.",
                    days, usual.low, usual.high
                ),
                None => format!("Active minutes on {days} of the last 28 days."),
            });
        }
        if let Some(minutes) = self.cardio_minutes {
            found.push(format!("{minutes} minutes of recorded cardio this week."));
        }
        Look {
            id: "activity",
            title: "Activity on other days",
            from: From::AppleHealth,
            uses: Uses::Asks,
            found: (!found.is_empty()).then(|| found.join(" ")),
            now: self.now(|change| {
                change.key.starts_with("cardio:") || change.key.starts_with("active:")
            }),
            does: "Before a leg day it asks about one set less after a long run or ride, or a day with far more active minutes than usual."
                .to_owned(),
            more: if self.cardio_minutes.is_none() {
                Some("Start runs, rides and long walks in the Workout app. None arrived this week, so all it sees is active minutes.".to_owned())
            } else {
                until_usual(days, usual, "Wear the Watch by day")
            },
        }
    }

    fn heart(&self) -> Look {
        let few = (self.heart).is_none_or(|heart| heart.readings < heart.minutes * 2);
        Look {
            id: "heart",
            title: "Heart rate in a workout",
            from: From::AppleHealth,
            uses: Uses::Nothing,
            found: self.heart.map(|heart| {
                format!(
                    "{}: {} to {} beats a minute, from {} in {} minutes.",
                    heart.day.strftime("%b %-d"),
                    heart.lowest,
                    heart.highest,
                    count(heart.readings as usize, "reading", "readings"),
                    heart.minutes
                )
            }),
            now: Vec::new(),
            does: "Shown as measured. It says how hard your heart worked, not how many reps you had left, so it doesn't change the plan."
                .to_owned(),
            more: few.then(|| {
                "Start Strength Training on the Watch too. It then measures all the time instead of every few minutes.".to_owned()
            }),
        }
    }

    fn weight(&self) -> Look {
        /// `targets::weight` needs as many to see a trend.
        const TO_TELL: usize = super::targets::WEIGH_INS_TO_TELL;
        Look {
            id: "weight",
            title: "Weigh-ins",
            from: From::AppleHealth,
            uses: Uses::Nothing,
            found: (self.weigh_ins > 0).then(|| {
                format!("{} in the last 6 weeks.", count(self.weigh_ins, "weigh-in", "weigh-ins"))
            }),
            now: Vec::new(),
            does: "Says whether your weight goal comes in time, and when you lose too fast. Workouts stay the same."
                .to_owned(),
            more: if let Some(water) = self.water {
                Some(format!(
                    "Creatine adds water in its first weeks, so the scale can't show fat until {}. Keep weighing in.",
                    water.until.strftime("%b %-d")
                ))
            } else { (self.weigh_ins < TO_TELL).then(|| {
                format!("Weigh in {TO_TELL} times over two weeks. Until then nobody can say whether the goal is within reach.")
            }) },
        }
    }

    fn rest(&self) -> [Look; 3] {
        let days = |has: fn(&HealthDay) -> bool| {
            let days = self.facts.days.iter().filter(|day| has(day)).count();
            (days > 0).then(|| format!("{} of the last 28.", count(days, "day", "days")))
        };
        let nothing = |id, title, from, found, does: &str| Look {
            id,
            title,
            from,
            uses: Uses::Nothing,
            found,
            now: Vec::new(),
            does: does.to_owned(),
            more: None,
        };
        [
            nothing(
                "heartRest",
                "Resting heart rate and HRV",
                From::AppleHealth,
                days(|day| day.resting_bpm.is_some() || day.hrv_ms.is_some()),
                "Left out on purpose. Plans that follow HRV were tested for running and cycling, not for lifting.",
            ),
            nothing(
                "steps",
                "Steps and active calories",
                From::AppleHealth,
                days(|day| day.steps.is_some() || day.active_kcal.is_some()),
                "Left out on purpose. Watches measure the heart well in lifting, but not the calories.",
            ),
            nothing(
                "food",
                "What you ate",
                From::Owner,
                None,
                "Workouts don't change with it. Losing fat and eating enough protein are planned in Food.",
            ),
        ]
    }

    /// Everything, what changes a workout before what only asks or is only shown.
    pub fn looks(&self) -> Vec<Look> {
        let mut all = vec![
            self.sets(),
            self.effort(),
            self.pace(),
            self.days(),
            self.answers(),
            self.nights(),
            self.activity(),
            self.heart(),
            self.weight(),
        ];
        all.extend(self.rest());
        all
    }
}

/// What it takes until something is known to be usual.
fn until_usual(days: usize, usual: Option<UsualRange>, how: &str) -> Option<String> {
    usual.is_none().then(|| {
        let left = ENOUGH_DAYS.saturating_sub(days).max(1);
        format!(
            "{how} for {}. Then it knows what is usual for you.",
            count(left, "more day", "more days")
        )
    })
}

/// How well a rule is backed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Backing {
    /// Trials that tested this, put together or on their own.
    Studies,
    /// Studies point this way, but tested something else, or didn't agree.
    Partly,
    /// What coaches do. No trial was found.
    Practice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Paper {
    /// "Pelland 2026".
    pub name: &'static str,
    pub url: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Rule {
    pub text: &'static str,
    pub backing: Backing,
    pub papers: &'static [Paper],
}

const fn paper(name: &'static str, url: &'static str) -> Paper {
    Paper { name, url }
}

const fn rule(text: &'static str, backing: Backing, papers: &'static [Paper]) -> Rule {
    Rule {
        text,
        backing,
        papers,
    }
}

const ACSM: Paper = paper(
    "ACSM 2026",
    "https://pmc.ncbi.nlm.nih.gov/articles/PMC12965823/",
);
const LOPEZ: Paper = paper("Lopez 2021", "https://pubmed.ncbi.nlm.nih.gov/33433148/");

/// What the plan goes by. Each paper was opened and read, at least its abstract, on 2026-12-31.
pub const RULES: [Rule; 22] = [
    rule(
        "About 4 sets a week build a muscle. 5 to 10 give the most for the time, and more adds a little.",
        Backing::Studies,
        &[paper("Pelland 2026", super::WEEKLY_SETS), ACSM],
    ),
    rule(
        "Light weights build as much muscle as heavy ones when the last reps are hard.",
        Backing::Studies,
        &[
            LOPEZ,
            paper(
                "Lasevicius 2022",
                "https://pubmed.ncbi.nlm.nih.gov/31895290/",
            ),
        ],
    ),
    rule(
        "A weight can be too light: at a fifth of the most they could lift once, muscles grew half as much. So the plan says when something heavier would help.",
        Backing::Studies,
        &[paper(
            "Lasevicius 2018",
            "https://pubmed.ncbi.nlm.nih.gov/29564973/",
        )],
    ),
    rule(
        "For strength, heavier weights are better.",
        Backing::Studies,
        &[LOPEZ, ACSM],
    ),
    rule(
        "Two exercises for different muscles go back to back: about the same result in less time.",
        Backing::Studies,
        &[paper("Zhang 2025", super::SUPERSETS)],
    ),
    rule(
        "While you lose fat, holding on is progress. Eating far less stops muscle from growing, not strength.",
        Backing::Studies,
        &[paper(
            "Murphy 2022",
            "https://pubmed.ncbi.nlm.nih.gov/34623696/",
        )],
    ),
    rule(
        "Sets end 1 or 2 reps before you can't go on. Closer seems better for muscle. Going all the way isn't clearly better.",
        Backing::Partly,
        &[
            paper("Robinson 2024", "https://pubmed.ncbi.nlm.nih.gov/38970765/"),
            paper("Refalo 2023", "https://pubmed.ncbi.nlm.nih.gov/36334240/"),
        ],
    ),
    rule(
        "Rest a minute or more. Past a minute and a half nothing more was found for muscle.",
        Backing::Partly,
        &[paper(
            "Singer 2024",
            "https://pubmed.ncbi.nlm.nih.gov/39205815/",
        )],
    ),
    rule(
        "What matters most comes first, because the first exercise gains the most strength.",
        Backing::Partly,
        &[paper("Simão 2012", super::EXERCISE_ORDER_REVIEW), ACSM],
    ),
    rule(
        "Lowering for 3 seconds when a weight is too light. It makes the set harder, but slow reps don't build more by themselves.",
        Backing::Partly,
        &[paper(
            "Amdi 2025",
            "https://pubmed.ncbi.nlm.nih.gov/40692176/",
        )],
    ),
    rule(
        "Only lowering yourself until you can do pull-ups. Lowering builds strength about as well as lifting, on machines.",
        Backing::Partly,
        &[paper(
            "Spudic 2025",
            "https://pubmed.ncbi.nlm.nih.gov/40839186/",
        )],
    ),
    rule(
        "Asking after a short night. One bad night costs some strength. One set less as the answer is practice.",
        Backing::Partly,
        &[paper(
            "Craven 2022",
            "https://pubmed.ncbi.nlm.nih.gov/35708888/",
        )],
    ),
    rule(
        "Training in the evening is fine for sleep. Hard training in the last hour before bed may not be.",
        Backing::Partly,
        &[paper(
            "Stutz 2019",
            "https://pubmed.ncbi.nlm.nih.gov/30374942/",
        )],
    ),
    rule(
        "Losing about 0.7% of your weight a week left room for muscle. At 1% it stayed the same.",
        Backing::Partly,
        &[paper(
            "Garthe 2011",
            "https://pubmed.ncbi.nlm.nih.gov/21558571/",
        )],
    ),
    rule(
        "HRV doesn't change a workout: it was tested for endurance.",
        Backing::Partly,
        &[paper(
            "Granero-Gallegos 2020",
            "https://pubmed.ncbi.nlm.nih.gov/33143175/",
        )],
    ),
    rule(
        "Your age isn't asked. Lifting is advised for older people too, and whoever is new starts with fewer sets.",
        Backing::Partly,
        &[paper(
            "Fragala 2019",
            "https://pubmed.ncbi.nlm.nih.gov/31343601/",
        )],
    ),
    rule(
        "The reps and rests for each goal.",
        Backing::Practice,
        &[paper("ACSM 2009", super::ACSM_PROGRESSION)],
    ),
    rule(
        "Your first weight is one you could lift three more times. Your own feeling finds it sooner than working up from the lightest.",
        Backing::Practice,
        &[],
    ),
    rule(
        "When something hurts, what loads it is left out or goes lighter, chosen by muscle and movement.",
        Backing::Practice,
        &[],
    ),
    rule(
        "How many reps are added, when the weight goes up, and when another exercise takes over.",
        Backing::Practice,
        &[],
    ),
    rule(
        "An easier week when two exercises get worse, and a lighter start after two weeks off.",
        Backing::Practice,
        &[],
    ),
    rule(
        "Less in a workout when yours take longer, and how long to hold a plank.",
        Backing::Practice,
        &[],
    ),
];

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;
    use crate::health_facts::Usual;

    fn seen(facts: &HealthFacts, heart: Option<WorkoutHeart>) -> Vec<Look> {
        let history = History::new(
            &[],
            jiff::Timestamp::UNIX_EPOCH,
            [],
            vec![],
            BTreeMap::new(),
        );
        let seen = Seen {
            plan: &TrainingPlan::default(),
            lose_fat: false,
            history: &history,
            facts,
            cardio_minutes: None,
            weigh_ins: 0,
            water: None,
            heart,
            changes: &[],
        };
        seen.looks()
    }

    #[test]
    fn nothing_known_is_said_so_and_never_zero() {
        let nothing = HealthFacts {
            days: Vec::new(),
            usual: Usual::default(),
        };
        let looks = seen(&nothing, None);
        for look in &looks {
            assert_eq!(look.found.is_some(), look.id == "answers", "{}", look.id);
            assert!(look.now.is_empty());
        }
        let ids: BTreeSet<_> = looks.iter().map(|look| look.id).collect();
        assert_eq!(ids.len(), looks.len());
    }

    #[test]
    fn heart_rate_in_a_workout_is_a_fact_and_asks_for_a_recording_when_it_is_thin() {
        let nothing = HealthFacts {
            days: Vec::new(),
            usual: Usual::default(),
        };
        let mut heart = WorkoutHeart {
            day: "2027-03-09".parse().unwrap(),
            minutes: 30,
            readings: 9,
            lowest: 70,
            highest: 140,
        };
        let of = |heart| {
            let looks = seen(&nothing, Some(heart));
            looks.into_iter().find(|look| look.id == "heart").unwrap()
        };
        let thin = of(heart);
        assert_eq!(
            thin.found.unwrap(),
            "Mar 9: 70 to 140 beats a minute, from 9 readings in 30 minutes."
        );
        assert_eq!(thin.uses, Uses::Nothing);
        assert!(thin.more.is_some());
        heart.readings = 300;
        assert_eq!(of(heart).more, None);
    }

    #[test]
    fn only_practice_goes_without_a_paper() {
        for rule in RULES {
            assert!(
                rule.backing == Backing::Practice || !rule.papers.is_empty(),
                "{}",
                rule.text
            );
        }
        assert!(RULES.is_sorted_by_key(|rule| rule.backing));
    }
}
