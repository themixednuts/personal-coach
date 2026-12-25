//! Whether what the owner trains is going up, from logged sets only.

use std::collections::HashMap;

use serde::Serialize;

use super::history::{HABIT_DAYS, History};
use super::progress::Exposure;
use super::{Prescription, aim, classify_pattern, prescribe};
use crate::exercises::Exercise;
use crate::plan::{Experience, PlanGoal};

/// Sessions of one exercise before a difference says more than a good or a bad day. Coaching
/// practice.
pub const SESSIONS_TO_TELL: usize = 3;
/// How far back the comparison starts.
const WINDOW_DAYS: i64 = 42;

/// The best set of a session: the heaviest, then the one with the most reps or seconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Best {
    /// Below zero when a band or a machine helps.
    pub load_lb: Option<f64>,
    pub amount: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Direction {
    Up,
    Level,
    Down,
    /// Fewer than `SESSIONS_TO_TELL` sessions.
    TooEarly,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Trend {
    pub exercise_id: String,
    pub name: String,
    pub direction: Direction,
    pub first: Best,
    /// The better of the last two sessions, so one bad day doesn't turn it around.
    pub now: Best,
    /// Between the first and the last session compared.
    pub days: i64,
    pub sessions: usize,
    /// `amount` is in seconds.
    pub hold: bool,
}

fn best(exposure: &Exposure) -> Option<(i32, u16)> {
    let sets = exposure.sets.iter();
    sets.map(|set| (set.load.unwrap_or(0), set.reps)).max()
}

fn shown((load, amount): (i32, u16)) -> Best {
    Best {
        load_lb: (load != 0).then(|| f64::from(load) / 10.0),
        amount,
    }
}

/// Neither the goal nor the experience decides this.
pub(super) fn is_hold(exercise: &Exercise) -> bool {
    let pattern = classify_pattern(exercise);
    let (dose, ..) = prescribe(
        exercise,
        pattern,
        PlanGoal::General,
        Experience::Beginner,
        None,
    );
    matches!(dose, Prescription::Seconds { .. })
}

/// Every exercise trained in the last four weeks, the most trained first. Compared are sessions
/// since the last break that were done the same way and not planned lighter.
pub fn trends(history: &History, library: &[Exercise]) -> Vec<Trend> {
    let index: HashMap<&str, &Exercise> = library.iter().map(|e| (e.id.as_str(), e)).collect();
    let mut all: Vec<Trend> = history
        .ids()
        .filter(|id| history.sets_within(id, HABIT_DAYS) > 0)
        .filter_map(|id| {
            let exercise = index.get(id)?;
            let log = history.of(id);
            let log = aim::since_break(log, log.last()?.version);
            let sessions: Vec<_> = log
                .iter()
                .filter(|one| !one.easier && history.days_since(one.at) <= WINDOW_DAYS)
                .filter_map(|one| Some((one.at, best(one)?)))
                .collect();
            let (from, first) = *sessions.first()?;
            let (to, _) = *sessions.last()?;
            let now = sessions.iter().rev().take(2).map(|(_, best)| *best).max()?;
            Some(Trend {
                exercise_id: exercise.id.clone(),
                name: exercise.name.clone(),
                direction: if sessions.len() < SESSIONS_TO_TELL {
                    Direction::TooEarly
                } else {
                    match now.cmp(&first) {
                        std::cmp::Ordering::Greater => Direction::Up,
                        std::cmp::Ordering::Equal => Direction::Level,
                        std::cmp::Ordering::Less => Direction::Down,
                    }
                },
                first: shown(first),
                now: shown(now),
                days: to.duration_since(from).as_hours() / 24,
                sessions: sessions.len(),
                hold: is_hold(exercise),
            })
        })
        .collect();
    all.sort_by(|a, b| b.sessions.cmp(&a.sessions).then(a.name.cmp(&b.name)));
    all
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use jiff::{SignedDuration, Timestamp};

    use super::super::history::Version;
    use super::super::progress::DoneSet;
    use super::*;

    fn now() -> Timestamp {
        "2027-03-10T18:00:00Z".parse().unwrap()
    }

    /// The trend of one lift, from sessions as days ago, load and reps.
    fn trend(sessions: &[(i64, i32, u16)]) -> Option<Trend> {
        let library = super::super::tests::library();
        let log = sessions.iter().map(|&(ago, load, reps)| Exposure {
            at: now() - SignedDuration::from_hours(ago * 24),
            sets: vec![
                DoneSet {
                    reps,
                    load: Some(load),
                    rpe_tenths: None,
                };
                3
            ],
            easier: false,
            version: Version::Full,
            place: None,
        });
        let log = [("barbell-squat".to_owned(), log.collect())];
        let history = History::new(&library, now(), log, Vec::new(), BTreeMap::new());
        trends(&history, &library).pop()
    }

    #[test]
    fn a_direction_needs_three_sessions_and_one_bad_day_is_no_trend() {
        assert_eq!(trend(&[]), None);
        assert_eq!(trend(&[(60, 1000, 8)]), None, "not trained lately");
        let direction = |sessions: &[_]| trend(sessions).unwrap().direction;
        assert_eq!(
            direction(&[(4, 1000, 8), (2, 1050, 8)]),
            Direction::TooEarly
        );
        let up = trend(&[(9, 1000, 8), (6, 1000, 10), (2, 1000, 5)]).unwrap();
        assert_eq!(up.direction, Direction::Up);
        assert_eq!((up.first.amount, up.now.amount), (8, 10));
        assert_eq!((up.now.load_lb, up.days), (Some(100.0), 7));
        let level = [(9, 1000, 8), (6, 1000, 8), (2, 1000, 8)];
        assert_eq!(direction(&level), Direction::Level);
        let down = [(9, 1000, 8), (6, 950, 8), (2, 950, 7)];
        assert_eq!(direction(&down), Direction::Down);
        // Weeks off start a new comparison.
        let back = [(80, 2000, 8), (40, 1500, 8), (5, 1000, 8), (2, 1000, 9)];
        assert_eq!(direction(&back), Direction::TooEarly);
    }
}
