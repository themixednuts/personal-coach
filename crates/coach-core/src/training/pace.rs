//! How long the owner really takes, against what `budget` thinks. The plan has to fit the owner's
//! minutes, and only finished workouts tell whether it does.
//!
//! All of it is coaching practice: no trial says how to plan the length of a workout. Rests over a
//! minute are fine for muscle, and past a minute and a half nothing more was found
//! (<https://pubmed.ncbi.nlm.nih.gov/39205815/>), so long ones are the owner's choice, not a
//! mistake.

use std::collections::BTreeMap;

use jiff::Timestamp;

use super::budget::{self, Fitted};
use super::history::{HABIT_DAYS, History};
use super::{PlannedExercise, Prescription};

/// Longer than this between two sets is something else than training: the door, a phone call.
const LONGEST_GAP_SEC: i64 = 5 * 60;
/// Fewer sets say too little about a workout's pace.
const FEWEST_SETS: usize = 5;
/// The last workouts that are looked at, and how many it takes.
const LOOKED_AT: usize = 5;
const TO_TELL: usize = 2;
/// Sets logged all at once have no times to go by.
const TYPED_IN_PERCENT: u32 = 60;
/// Slower by less than this is no reason to change the plan, and more than this is no pace.
const SLOWER_PERCENT: u32 = 115;
const MOST_PERCENT: u32 = 160;

/// How long a workout took from its start to its last set, and how long those sets take by the
/// plan's own count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Took {
    pub real_sec: u32,
    pub planned_sec: u32,
}

/// A set as its workout has it. The two sides of one are one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timed {
    pub exercise_id: String,
    pub at: Timestamp,
    /// Reps, or seconds for a hold.
    pub amount: u16,
}

impl Took {
    /// `sets` in the order they were done. `None` when they are too few to tell.
    pub fn of(
        exercises: &[PlannedExercise],
        started: Timestamp,
        warm_up_sec: u32,
        sets: &[Timed],
    ) -> Option<Self> {
        if sets.len() < FEWEST_SETS {
            return None;
        }
        let mut before = started;
        let mut real = 0;
        for (nth, set) in sets.iter().enumerate() {
            let most = LONGEST_GAP_SEC + if nth == 0 { i64::from(warm_up_sec) } else { 0 };
            real += set.at.duration_since(before).as_secs().clamp(0, most);
            before = set.at;
        }
        let mut done: BTreeMap<&str, (u8, u16)> = BTreeMap::new();
        for set in sets {
            let one = done.entry(&set.exercise_id).or_default();
            *one = (one.0.saturating_add(1), one.1.max(set.amount));
        }
        let mut options = Vec::new();
        let mut session = Vec::new();
        for one in exercises {
            let Some((sets, amount)) = done.get(one.exercise_id.as_str()) else {
                continue;
            };
            let partner = exercises.iter().any(|other| {
                other.exercise_id != one.exercise_id
                    && other.superset == one.superset
                    && done.contains_key(other.exercise_id.as_str())
            });
            let mut option = budget::Candidate::of(one, *amount);
            if one.superset.is_some() {
                // A pair is planned with half the rest, and `budget` halves it itself.
                option.rest_sec = option.rest_sec.saturating_mul(2);
            }
            session.push(Fitted {
                option: options.len(),
                sets: *sets,
                pair: one.superset.filter(|_| partner),
            });
            options.push(option);
        }
        Some(Self {
            real_sec: u32::try_from(real).ok()?,
            planned_sec: budget::seconds(&options, &session) + warm_up_sec,
        })
    }

    fn percent(self) -> Option<u32> {
        let percent = (self.real_sec * 100).checked_div(self.planned_sec)?;
        (percent >= TYPED_IN_PERCENT).then_some(percent)
    }
}

/// How much longer the owner's workouts take than planned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pace {
    /// 130 is a third longer.
    pub percent: u32,
    /// Workouts it is from.
    pub workouts: usize,
}

impl Pace {
    /// The middle one of the last workouts, the faster of two in the middle. `None` until there
    /// are enough with times.
    pub fn of(history: &History) -> Option<Self> {
        let lately = history.sessions().iter().rev();
        let mut all: Vec<u32> = lately
            .filter(|one| history.days_since(one.at) < 2 * HABIT_DAYS)
            .filter_map(|one| one.took?.percent())
            .take(LOOKED_AT)
            .collect();
        all.sort_unstable();
        let percent = *all.get(all.len().checked_sub(1)? / 2)?;
        (all.len() >= TO_TELL).then_some(Self {
            // Steps of a twentieth, so nothing changes with every second.
            percent: (percent + 2) / 5 * 5,
            workouts: all.len(),
        })
    }

    /// The same when it is slow enough to plan for.
    pub fn slower(self) -> Option<Self> {
        (self.percent >= SLOWER_PERCENT).then_some(Self {
            percent: self.percent.min(MOST_PERCENT),
            ..self
        })
    }

    /// Fit for "Your workouts took ...".
    pub fn beside_the_plan(self) -> String {
        match self.percent {
            0..=90 => "less time than planned".to_owned(),
            91..SLOWER_PERCENT => "about as long as planned".to_owned(),
            _ => format!("about {} as long as planned", self.text()),
        }
    }

    /// "1.3 times".
    pub fn text(self) -> String {
        format!("{} times", f64::from((self.percent + 5) / 10) / 10.0)
    }
}

impl budget::Candidate {
    /// An exercise as it was planned, for the time it takes with so many reps or seconds.
    fn of(planned: &PlannedExercise, amount: u16) -> Self {
        Self {
            work: budget::Work::of(planned, amount),
            one_sided: planned.per_side,
            rest_sec: planned.rest_sec,
            most_sets: planned.sets,
            main: planned.pattern.is_primary(),
            primary: planned.primary_areas.clone(),
            secondary: Vec::new(),
        }
    }
}

impl budget::Work {
    pub(super) fn of(planned: &PlannedExercise, amount: u16) -> Self {
        match planned.prescription {
            Prescription::Seconds { .. } => Self::Seconds(amount),
            Prescription::Reps { .. } if planned.version == super::history::Version::Full => {
                Self::Reps(amount)
            }
            Prescription::Reps { .. } => Self::SlowReps(amount),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::DayType;
    use crate::training::history::{PastSession, Version};
    use crate::training::{MovementPattern, PrescriptionRule};

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + seconds).unwrap()
    }

    fn planned(id: &str, superset: Option<u8>) -> PlannedExercise {
        PlannedExercise {
            exercise_id: id.into(),
            name: id.into(),
            primary_areas: Vec::new(),
            mechanic: None,
            pattern: MovementPattern::Squat,
            sets: 3,
            prescription: Prescription::Reps { low: 6, high: 12 },
            prescription_rule: PrescriptionRule::Primary,
            rest_sec: 60,
            lighter_load_note: None,
            superset,
            per_side: false,
            version: Version::Full,
            aim: None,
            until_hard: false,
            start_lb: None,
            basis: String::new(),
        }
    }

    fn sets(every: i64, count: i64) -> Vec<Timed> {
        let one = |nth| Timed {
            exercise_id: if nth % 2 == 0 { "a" } else { "b" }.into(),
            at: at(180 + (nth + 1) * every),
            amount: 10,
        };
        (0..count).map(one).collect()
    }

    fn history(took: &[Option<(u32, u32)>]) -> History {
        let session = |(nth, took): (usize, &Option<(u32, u32)>)| PastSession {
            at: at(nth as i64 * 86_400),
            day_type: DayType::Upper,
            variant: 0,
            easier: None,
            exercises: Vec::new(),
            passed_over: Vec::new(),
            context: None,
            took: took.map(|(real_sec, planned_sec)| Took {
                real_sec,
                planned_sec,
            }),
        };
        let sessions = took.iter().enumerate().map(session).collect();
        History::new(&[], at(30 * 86_400), [], sessions, BTreeMap::new())
    }

    #[test]
    fn a_workout_is_measured_against_the_sets_that_were_done() {
        let pair = [planned("a", Some(1)), planned("b", Some(1))];
        let took = Took::of(&pair, at(0), 180, &sets(90, 6)).unwrap();
        // Getting ready twice, three rounds of two sets and a change-over, two rests.
        assert_eq!(took.planned_sec, 180 + 90 + 3 * 75 + 2 * 60);
        assert_eq!(took.real_sec, 180 + 6 * 90);
        assert_eq!(Took::of(&pair, at(0), 180, &sets(90, 4)), None);
    }

    #[test]
    fn a_long_interruption_is_no_pace() {
        let mut late = sets(90, 6);
        for set in &mut late[3..] {
            set.at += jiff::SignedDuration::from_mins(40);
        }
        let took = Took::of(&[planned("a", None)], at(0), 180, &late).unwrap();
        assert_eq!(took.real_sec, 180 + 5 * 90 + 300);
    }

    #[test]
    fn it_takes_two_workouts_with_times() {
        assert_eq!(Pace::of(&history(&[])), None);
        assert_eq!(Pace::of(&history(&[Some((1500, 1000))])), None);
        // Typed in all at once, and one without times.
        let unknown = history(&[Some((1500, 1000)), Some((60, 1000)), None]);
        assert_eq!(Pace::of(&unknown), None);
        let two = Pace::of(&history(&[Some((1500, 1000)), Some((1270, 1000))])).unwrap();
        assert_eq!((two.percent, two.workouts), (125, 2));
        assert_eq!(two.slower().unwrap().percent, 125);
        assert_eq!(two.text(), "1.3 times");
        let usual = Pace::of(&history(&[Some((1100, 1000)); 5])).unwrap();
        assert_eq!(usual.slower(), None);
        let crawl = Pace::of(&history(&[Some((3000, 1000)); 5])).unwrap();
        assert_eq!(crawl.slower().unwrap().percent, 160);
    }
}
