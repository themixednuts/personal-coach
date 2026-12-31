//! What was trained before, as the rules read it.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use super::pace::Took;
use super::progress::Exposure;
use super::{MovementPattern, SessionContext, classify_pattern, gear, is_one_sided};
use crate::exercises::{Exercise, ExerciseEquipment, MuscleArea};
use crate::plan::DayType;

/// Longer than this without training is a break, not a missed session.
pub const BREAK_DAYS: i64 = 14;
/// How far back habits are read: days trained, weekly sets, falling results.
pub const HABIT_DAYS: i64 = 28;

/// How an exercise is done, when not the usual way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Version {
    #[default]
    Full,
    /// Only the lowering, for a pull-up that can't be done yet.
    Lowering,
    /// Three seconds down, when there is nothing heavier.
    Slow,
}

/// Why a session was planned lighter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Easier {
    /// The owner said yes to one set less.
    Today,
    /// Several exercises were getting worse.
    Week,
}

/// A workout something was done in.
#[derive(Debug, Clone, PartialEq)]
pub struct PastSession {
    pub at: Timestamp,
    pub day_type: DayType,
    /// Which of the day type's sessions it was.
    pub variant: u8,
    pub easier: Option<Easier>,
    /// What was done of it.
    pub exercises: Vec<String>,
    /// What was planned and not done, although something after it was. The end of a workout that
    /// was cut short isn't in here: that was the time.
    pub passed_over: Vec<String>,
    /// What it was planned with, when that was kept.
    pub context: Option<SessionContext>,
    /// How long it took, when its sets have times that say so.
    pub took: Option<Took>,
}

/// What the owner said about a change, by its key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "camelCase")]
pub enum Decision {
    Accepted,
    Refused,
    /// Another load than the one offered, in tenths of a pound.
    #[serde(rename_all = "camelCase")]
    Instead {
        load_tenths_lb: i32,
    },
}

#[derive(Debug, Clone, Default)]
pub struct History {
    pub now: Timestamp,
    /// By exercise, oldest first.
    exercises: BTreeMap<String, Vec<Exposure>>,
    /// Oldest first.
    sessions: Vec<PastSession>,
    decisions: BTreeMap<String, Decision>,
    /// The kettlebells that were lifted, in tenths of a pound, lightest first.
    kettlebells: Vec<i32>,
    movements: Vec<Lifted>,
}

/// The most reps of a full movement with a weight, over all its exercises.
#[derive(Debug, Clone, Copy)]
struct Lifted {
    pattern: MovementPattern,
    one_sided: bool,
    load: i32,
    reps: u16,
}

impl History {
    /// Exercises missing from the library are dropped, and so is everything after `now`.
    pub fn new(
        library: &[Exercise],
        now: Timestamp,
        exercises: impl IntoIterator<Item = (String, Vec<Exposure>)>,
        sessions: Vec<PastSession>,
        decisions: BTreeMap<String, Decision>,
    ) -> Self {
        let known: HashMap<&str, &Exercise> = library.iter().map(|e| (e.id.as_str(), e)).collect();
        let mut by_id: BTreeMap<String, Vec<Exposure>> = BTreeMap::new();
        let mut kettlebells = BTreeSet::new();
        let mut movements = Vec::new();
        for (id, log) in exercises {
            let Some(exercise) = known.get(id.as_str()) else {
                continue;
            };
            let log = log.into_iter().filter(|exposure| exposure.at <= now);
            let entry = by_id.entry(id).or_default();
            entry.extend(log);
            entry.sort_by_key(|exposure| exposure.at);
            let whole = entry.iter().filter(|one| one.version == Version::Full);
            movements.extend(whole.flat_map(|one| &one.sets).filter_map(|set| {
                Some(Lifted {
                    pattern: classify_pattern(exercise),
                    one_sided: is_one_sided(exercise),
                    load: set.load.filter(|load| *load > 0)?,
                    reps: set.reps,
                })
            }));
            if exercise.equipment.contains(&ExerciseEquipment::Kettlebell) {
                let loads = entry.iter().flat_map(|exposure| &exposure.sets);
                kettlebells.extend(loads.filter_map(|set| set.load).filter(|load| *load > 0));
            }
        }
        by_id.retain(|_, log| !log.is_empty());
        let mut sessions = sessions;
        sessions.retain(|session| session.at <= now);
        sessions.sort_by_key(|session| session.at);
        Self {
            now,
            exercises: by_id,
            sessions,
            decisions,
            kettlebells: kettlebells.into_iter().collect(),
            movements,
        }
    }

    /// Whether another exercise of the same movement, or a harder one, was done for so many reps
    /// with at least this weight.
    pub(super) fn easy_at(&self, exercise: &Exercise, load: i32, reps: u16) -> bool {
        use MovementPattern::*;
        let (pattern, one_sided) = (classify_pattern(exercise), is_one_sided(exercise));
        self.movements.iter().any(|one| {
            let as_hard = pattern.is_primary() && one.pattern == pattern
                || (one.pattern, pattern) == (VerticalPush, HorizontalPush);
            as_hard && (one.one_sided || !one_sided) && one.load >= load && one.reps >= reps
        })
    }

    /// The weights of one kind of gear at a place: all that were lifted, and those the exercises
    /// were last done with.
    pub(super) fn lifted_with(
        &self,
        item: ExerciseEquipment,
        library: &[Exercise],
        place: Option<&str>,
    ) -> (BTreeSet<i32>, BTreeSet<i32>) {
        let (mut all, mut last) = (BTreeSet::new(), BTreeSet::new());
        let with = |one: &&Exercise| gear::lifted_with(one) == Some(item);
        for exercise in library.iter().filter(with) {
            let log = self.of(&exercise.id).iter();
            let mut log = log.filter(|one| one.place.is_none() || one.place.as_deref() == place);
            for exposure in log.clone() {
                all.extend(exposure.sets.iter().filter_map(|set| set.load));
            }
            let newest = log.next_back().into_iter().flat_map(|one| &one.sets);
            last.extend(newest.filter_map(|set| set.load));
        }
        (all, last)
    }

    pub fn of(&self, id: &str) -> &[Exposure] {
        self.exercises.get(id).map_or(&[], Vec::as_slice)
    }

    /// The log an exercise goes on from at a place: another place has other weights. Everything
    /// when it wasn't done here lately, or when it takes no weights.
    pub fn here(&self, exercise: &Exercise, place: Option<&str>) -> Vec<Exposure> {
        let all = self.of(&exercise.id);
        let own_weight = super::is_unloaded(exercise)
            || exercise.equipment.contains(&ExerciseEquipment::PullUpBar);
        if place.is_none() || own_weight {
            return all.to_vec();
        }
        let here = all
            .iter()
            .filter(|one| one.place.is_none() || one.place.as_deref() == place);
        let here: Vec<Exposure> = here.cloned().collect();
        match here.last() {
            Some(last) if self.days_since(last.at) < HABIT_DAYS => here,
            _ => all.to_vec(),
        }
    }

    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.exercises.keys().map(String::as_str)
    }

    pub fn sessions(&self) -> &[PastSession] {
        &self.sessions
    }

    pub fn kettlebells(&self) -> &[i32] {
        &self.kettlebells
    }

    pub fn decision(&self, key: &str) -> Option<Decision> {
        self.decisions.get(key).copied()
    }

    pub fn refused(&self, key: &str) -> bool {
        self.decision(key) == Some(Decision::Refused)
    }

    fn since(&self, days: i64) -> Timestamp {
        self.now
            .checked_sub(SignedDuration::from_hours(days * 24))
            .unwrap_or(Timestamp::MIN)
    }

    pub fn days_since(&self, at: Timestamp) -> i64 {
        self.now.duration_since(at).as_hours() / 24
    }

    pub fn sets_within(&self, id: &str, days: i64) -> u64 {
        let since = self.since(days);
        let recent = self.of(id).iter().filter(|exposure| exposure.at >= since);
        recent.map(|exposure| exposure.sets.len() as u64).sum()
    }

    pub fn last_performed(&self, id: &str) -> Option<Timestamp> {
        self.of(id).last().map(|exposure| exposure.at)
    }

    /// The first day of training since the last break.
    fn started(&self) -> Option<Timestamp> {
        let days: BTreeSet<Timestamp> = self
            .exercises
            .values()
            .flatten()
            .map(|exposure| exposure.at)
            .collect();
        let mut started = *days.first()?;
        for (before, after) in days.iter().zip(days.iter().skip(1)) {
            if after.duration_since(*before).as_hours() >= BREAK_DAYS * 24 {
                started = *after;
            }
        }
        Some(started)
    }

    /// When anything was last trained.
    pub fn last(&self) -> Option<Timestamp> {
        self.exercises
            .values()
            .filter_map(|log| log.last())
            .map(|exposure| exposure.at)
            .max()
    }

    /// Days since anything was trained, once that is a break.
    pub fn break_days(&self) -> Option<i64> {
        self.last()
            .map(|at| self.days_since(at))
            .filter(|days| *days >= BREAK_DAYS)
    }

    /// Weeks of training to average over: as many as there were since the last break, up to
    /// `HABIT_DAYS`.
    pub fn recent_weeks(&self) -> u32 {
        let days = self.started().map_or(0, |at| self.days_since(at));
        u32::try_from(days.min(HABIT_DAYS)).map_or(1, |days| days.div_ceil(7).max(1))
    }

    /// Days a week trained lately, once there are `HABIT_DAYS` since the last break.
    pub fn days_a_week(&self) -> Option<u8> {
        if self.days_since(self.started()?) < HABIT_DAYS || self.break_days().is_some() {
            return None;
        }
        u8::try_from((self.days_trained(HABIT_DAYS) + 2) / 4)
            .ok()
            .map(|days| days.max(1))
    }

    /// How many times in a row the owner went past an exercise, in the workouts that had it.
    pub fn passed_over(&self, id: &str) -> usize {
        let sessions = self.sessions.iter().rev();
        sessions
            .take_while(|one| !one.exercises.iter().any(|done| done == id))
            .filter(|one| one.passed_over.iter().any(|not| not == id))
            .count()
    }

    /// Days with a logged set in the last `days`.
    pub fn days_trained(&self, days: i64) -> usize {
        let since = self.since(days);
        let all = self.exercises.values().flatten();
        all.filter(|exposure| exposure.at >= since)
            .map(|exposure| self.days_since(exposure.at))
            .collect::<BTreeSet<_>>()
            .len()
    }

    /// Half sets a muscle got in the last `days`: two for each set it was the target of, one for
    /// each it helped in (`volume`).
    pub fn half_sets(&self, index: &HashMap<&str, &Exercise>, area: MuscleArea, days: i64) -> u32 {
        self.ids()
            .filter_map(|id| Some((index.get(id)?, self.sets_within(id, days))))
            .map(|(exercise, sets)| {
                super::volume::halves(exercise, area) * u32::try_from(sets).unwrap_or(u32::MAX)
            })
            .sum()
    }
}
