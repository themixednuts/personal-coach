//! How many sets a muscle gets in a week.
//!
//! A set counts fully for the muscles it targets and half for those that help, the count that
//! fits the evidence best: Pelland et al. 2026 (<https://pubmed.ncbi.nlm.nih.gov/41343037/>).
//! They found growth from about 4 such sets a week, the best return at 5-10, less at 11-18 and
//! little beyond. The bands below stay inside that; where each experience level starts is
//! coaching practice. Counts are in half sets, so they stay whole numbers.

use std::collections::HashMap;

use super::history::{HABIT_DAYS, History};
use crate::exercises::{Exercise, MuscleArea};
use crate::plan::{Experience, PlanGoal};

/// Weekly half sets a muscle may grow by from one week to the next.
const STEP: u32 = 4;
/// Half sets of a muscle in one session: beyond about 11 sets nothing more was found
/// (Remmert et al. 2026, <https://pubmed.ncbi.nlm.nih.gov/43155272/>).
const MOST_A_SESSION: u32 = 16;

/// Half sets a week for any muscle.
const MOST_A_WEEK: u32 = 48;

/// The least worth doing for a muscle in a session, and how many times a week it is due that.
const LEAST_A_SESSION: u32 = 4;
const TURNS_A_WEEK: u32 = 3;

/// Weekly sets per muscle: where a new plan starts, and where it settles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Band {
    pub start: u32,
    pub usual: u32,
    /// For a muscle whose exercises have stalled.
    pub most: u32,
}

/// With this much time a week, someone past the beginning gets the higher sets too: up to 18
/// still add a little (Pelland 2026).
const PLENTY_OF_TIME_MIN: u16 = 180;

pub fn band(goal: PlanGoal, experience: Experience, weekly_minutes: u16) -> Band {
    let (start, usual, most) = match (goal, experience) {
        (PlanGoal::MuscleGrowth, Experience::Beginner) => (8, 10, 14),
        (PlanGoal::MuscleGrowth, Experience::Intermediate) => (10, 14, 18),
        (PlanGoal::MuscleGrowth, Experience::Advanced) => (12, 16, 20),
        (PlanGoal::Strength, Experience::Beginner) => (8, 10, 12),
        (PlanGoal::Strength, Experience::Intermediate) => (8, 12, 16),
        (PlanGoal::Strength, Experience::Advanced) => (10, 14, 18),
        (PlanGoal::General | PlanGoal::Endurance, Experience::Beginner) => (6, 10, 12),
        (PlanGoal::General | PlanGoal::Endurance, _) => (8, 12, 14),
    };
    if experience != Experience::Beginner && weekly_minutes >= PLENTY_OF_TIME_MIN {
        return Band {
            start: usual,
            usual: most,
            most,
        };
    }
    Band { start, usual, most }
}

/// 2 when the exercise targets the muscle, 1 when it helps, else 0.
pub fn halves(exercise: &Exercise, area: MuscleArea) -> u32 {
    if exercise.primary_areas.contains(&area) {
        2
    } else {
        u32::from(exercise.secondary_areas.contains(&area))
    }
}

/// Half sets still open for a muscle today: its share of the week, and no more than the week has
/// left. It rises from what was done lately, a little at a time. Extra sets already done leave
/// less, and missed ones aren't added back.
pub fn open_today(
    history: &History,
    index: &HashMap<&str, &Exercise>,
    area: MuscleArea,
    band: Band,
    stalled: bool,
    sessions_a_week: u32,
) -> u32 {
    // The body map has one area for the lats and the middle back, which rows and pull-ups train
    // apart, where pushing has two. Half more keeps pulling even with pushing.
    let share = |sets: u32| {
        if area == MuscleArea::UpperBack {
            sets * 3
        } else {
            sets * 2
        }
    };
    let top = share(if stalled { band.most } else { band.usual }).min(MOST_A_WEEK);
    let lately = history.half_sets(index, area, HABIT_DAYS) / history.recent_weeks();
    let start = share(band.start).max(LEAST_A_SESSION * sessions_a_week.min(TURNS_A_WEEK));
    let week = (lately + STEP).clamp(start, top.max(start));
    // Today is the seventh day.
    let done = history.half_sets(index, area, 6);
    week.div_ceil(sessions_a_week.max(1))
        .clamp(LEAST_A_SESSION, MOST_A_SESSION)
        .min(week.saturating_sub(done))
}
