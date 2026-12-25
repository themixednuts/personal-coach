//! Which exercise fills each slot. What was done there last time stays, so it can progress,
//! until it stalls or has nothing left to add.

use std::collections::HashSet;

use jiff::Timestamp;

use super::aim;
use super::aim::{Change, ChangeKind};
use super::history::{HABIT_DAYS, History, Version};
use super::slots::Slot;
use super::{
    MovementPattern, SessionContext, UNILATERAL_PHRASES, classify_pattern, is_unloaded,
    name_has_word, staple_ranks, staples,
};
use crate::exercises::{Exercise, ExerciseEquipment, Force, Level, Mechanic, MediaKind, fold};
use crate::plan::Experience;

pub(super) struct Candidate<'a> {
    pub exercise: &'a Exercise,
    pub pattern: MovementPattern,
    /// Its own place in the staples, or that of an easier version of it.
    pub rank: Option<usize>,
    pub preferred: bool,
    unilateral: bool,
    word_count: usize,
    last_performed: Option<Timestamp>,
}

impl<'a> Candidate<'a> {
    pub fn new(exercise: &'a Exercise, preferred: bool, history: &History) -> Self {
        let ranks = staple_ranks();
        let folded = fold(&exercise.name);
        let rungs = aim::ladder(&exercise.id).into_iter().flatten();
        Self {
            exercise,
            pattern: classify_pattern(exercise),
            rank: rungs
                .filter_map(|rung| ranks.get(rung).copied())
                .chain(ranks.get(exercise.id.as_str()).copied())
                .min(),
            preferred,
            unilateral: name_has_word(&folded, UNILATERAL_PHRASES),
            word_count: folded.split(' ').filter(|word| !word.is_empty()).count(),
            last_performed: history.last_performed(&exercise.id),
        }
    }

    fn staple(&self) -> bool {
        staple_ranks().contains_key(self.exercise.id.as_str())
    }

    pub fn staple_or_preferred(&self) -> bool {
        self.preferred || self.staple()
    }

    fn trains(&self, slot: &Slot) -> bool {
        let mut areas = self.exercise.primary_areas.iter();
        areas.any(|area| slot.areas.contains(area))
    }

    /// A harder version may count as another pattern, such as a one-leg bridge.
    fn fills(&self, slot: &Slot) -> bool {
        let same_ladder = || {
            aim::ladder(&self.exercise.id).is_some_and(|rungs| {
                staples()
                    .iter()
                    .any(|s| s.pattern == slot.pattern && rungs.contains(&s.exercise_id))
            })
        };
        self.trains(slot) && (self.pattern == slot.pattern || same_ladder())
    }
}

/// Within a slot, lower wins: the slot's pattern, `prefer`, staple order, then for
/// non-staples a compound mechanic (primary slots), external load, bilateral form, lower
/// level, our 3D clip then photos, least recently performed, fewer words, and the id.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct SlotRankKey<'a> {
    pattern_miss: bool,
    not_preferred: bool,
    staple_rank: usize,
    mechanic_miss: bool,
    unloaded: bool,
    unilateral: bool,
    level: Level,
    media_rank: u8,
    last_performed: Option<Timestamp>,
    word_count: usize,
    id: &'a str,
}

fn slot_rank_key<'a>(candidate: &Candidate<'a>, target: MovementPattern) -> SlotRankKey<'a> {
    let exercise = candidate.exercise;
    SlotRankKey {
        pattern_miss: candidate.pattern != target,
        not_preferred: !candidate.preferred,
        staple_rank: staple_ranks()
            .get(exercise.id.as_str())
            .copied()
            .unwrap_or(usize::MAX),
        mechanic_miss: target.is_primary() && exercise.mechanic != Some(Mechanic::Compound),
        unloaded: is_unloaded(exercise),
        unilateral: candidate.unilateral,
        level: exercise.level,
        media_rank: match exercise.media_kind() {
            MediaKind::Video3d => 0,
            MediaKind::Images => 1,
            MediaKind::None => 2,
        },
        last_performed: candidate.last_performed,
        word_count: candidate.word_count,
        id: &exercise.id,
    }
}

/// An exercise for a slot, and what changed about it.
pub(super) struct Pick<'c, 'a> {
    pub candidate: &'c Candidate<'a>,
    /// From now on with a slow lowering.
    pub slow: bool,
    pub change: Option<Change>,
}

pub(super) struct Picker<'c, 'a> {
    pub candidates: Vec<&'c Candidate<'a>>,
    pub context: &'c SessionContext,
    pub history: &'c History,
    /// The exercises of the last sessions like this one, newest first.
    pub before: Vec<&'c [String]>,
}

impl<'c, 'a> Picker<'c, 'a> {
    fn best(
        &self,
        slot: &Slot,
        used: &HashSet<&str>,
        allow: impl Fn(&Candidate) -> bool,
    ) -> Option<&'c Candidate<'a>> {
        self.candidates
            .iter()
            .copied()
            .filter(|c| !used.contains(c.exercise.id.as_str()) && c.trains(slot) && allow(c))
            .min_by(|a, b| slot_rank_key(a, slot.pattern).cmp(&slot_rank_key(b, slot.pattern)))
    }

    /// What filled the slot last time. One the owner prefers comes before it, and so does a
    /// loaded staple before a body-weight one it outranks, as after new gear.
    fn kept(&self, slot: &Slot, used: &HashSet<&str>) -> Option<&'c Candidate<'a>> {
        let kept = self.before.iter().find_map(|ids| {
            ids.iter()
                .filter(|id| !used.contains(id.as_str()))
                .find_map(|id| {
                    self.candidates
                        .iter()
                        .copied()
                        .find(|c| c.exercise.id == *id && c.fills(slot))
                })
        })?;
        let passed = self.candidates.iter().any(|c| {
            let rivals = c.pattern == slot.pattern && c.trains(slot);
            let loaded = is_unloaded(kept.exercise)
                && !is_unloaded(c.exercise)
                && c.staple()
                && c.rank.unwrap_or(usize::MAX) < kept.rank.unwrap_or(usize::MAX);
            rivals && (loaded || (c.preferred && !kept.preferred))
        });
        (!passed).then_some(kept)
    }

    /// Another staple for the same movement that is no step back in load.
    fn instead(
        &self,
        slot: &Slot,
        of: &Candidate,
        used: &HashSet<&str>,
        rested: bool,
    ) -> Option<&'c Candidate<'a>> {
        self.best(slot, used, |c| {
            c.exercise.id != of.exercise.id
                && c.pattern == of.pattern
                && c.staple_or_preferred()
                && (is_unloaded(of.exercise) || !is_unloaded(c.exercise))
                && (!rested || self.history.sets_within(&c.exercise.id, HABIT_DAYS) == 0)
        })
    }

    /// The first choice for a movement that isn't in the session yet.
    fn first_choice(&self, slot: &Slot, used: &HashSet<&str>) -> Option<Pick<'c, 'a>> {
        let chosen = self.kept(slot, used).or_else(|| {
            let staple = self.best(slot, used, |c| {
                c.pattern == slot.pattern && c.staple_or_preferred()
            });
            // An unreviewed compound is a poor accessory.
            let any = || {
                self.best(slot, used, |c| {
                    c.pattern == slot.pattern
                        && (slot.pattern.is_primary()
                            || slot.pattern == MovementPattern::Core
                            || c.exercise.mechanic == Some(Mechanic::Isolation))
                })
            };
            let first = staple.or_else(any)?;
            let varied = slot.other && self.context.experience != Experience::Beginner;
            let another = varied
                .then(|| self.instead(slot, first, used, false))
                .flatten();
            Some(another.unwrap_or(first))
        })?;
        Some(self.moved_on(slot, chosen, used))
    }

    fn find(&self, id: &str, used: &HashSet<&str>) -> Option<&'c Candidate<'a>> {
        let mut all = self.candidates.iter().copied();
        all.find(|c| c.exercise.id == id && !used.contains(id))
    }

    /// The version of a push-up or a pull-up that fits what the owner said they can do, until
    /// something was logged since.
    fn as_said(&self, chosen: &'c Candidate<'a>, used: &HashSet<&str>) -> &'c Candidate<'a> {
        let id = chosen.exercise.id.as_str();
        // Any version is a way back to the whole one, as after a new answer.
        let whole = aim::ladder(id).and_then(|rungs| {
            ["pushups", "pullups"]
                .into_iter()
                .find(|whole| rungs.contains(whole))
        });
        let Some(said) = self.context.said(id, self.history) else {
            return chosen;
        };
        let version = said.version().and_then(|version| self.find(version, used));
        version
            .or_else(|| self.find(whole?, used))
            .unwrap_or(chosen)
    }

    /// Changes an exercise that has nothing left to add or stopped improving, unless the owner
    /// said no.
    fn moved_on(
        &self,
        slot: &Slot,
        chosen: &'c Candidate<'a>,
        used: &HashSet<&str>,
    ) -> Pick<'c, 'a> {
        let chosen = self.as_said(chosen, used);
        let exercise = chosen.exercise;
        let stay = |change| Pick {
            candidate: chosen,
            slow: false,
            change,
        };
        let rung = aim::harder(&exercise.id)
            .iter()
            .find_map(|rung| self.find(rung, used));
        let harder = rung.map(|rung| rung.exercise);
        let outgrown = aim::is_outgrown(exercise, self.context, self.history, harder);
        // What the owner aims for stays: a stall brings it more sets, not another exercise.
        let stays = self.context.target(&exercise.id).is_some();
        if !outgrown && (stays || !aim::is_stalled(self.history, exercise, self.context)) {
            return stay(None);
        }
        let (better, why, kind) = if outgrown {
            let why = "every set got all the reps worth doing".to_owned();
            (rung, why, ChangeKind::Harder)
        } else {
            let other = self.instead(slot, chosen, used, true);
            let sessions = self.context.patience();
            let why = format!("it hasn't improved in {sessions} sessions");
            (other, why, ChangeKind::Swap)
        };
        let change = |key: String, kind, id: &str, text: String| {
            Change::new(self.history, key, kind, Some(id), text)
        };
        if let Some(better) = better.map(|better| (better, better.exercise)) {
            let (candidate, next) = better;
            let key = format!("swap:{}:{}", exercise.id, next.id);
            let text = format!("{} instead of {}: {why}.", next.name, exercise.name);
            let mut swap = change(key, kind, &next.id, text);
            if !swap.applied {
                swap.exercise_id = Some(exercise.id.clone());
                return stay(Some(swap));
            }
            return Pick {
                candidate,
                slow: false,
                change: Some(swap),
            };
        }
        let version = self
            .history
            .of(&exercise.id)
            .last()
            .map(|last| last.version);
        if version == Some(Version::Full) && exercise.force != Some(Force::Static) {
            let slower = change(
                format!("slower:{}", exercise.id),
                ChangeKind::Harder,
                &exercise.id,
                format!(
                    "{}: lower for 3 seconds, because {why} and nothing harder is here.",
                    exercise.name
                ),
            );
            return Pick {
                slow: slower.applied,
                ..stay(Some(slower))
            };
        }
        let bands = exercise.equipment.contains(&ExerciseEquipment::Bands);
        let gear = outgrown && !is_unloaded(exercise) && !bands;
        stay(gear.then(|| {
            change(
                format!("gear:{}", exercise.id),
                ChangeKind::Gear,
                &exercise.id,
                format!(
                    "{}: you've outgrown the heaviest weight you logged. A heavier one would help.",
                    exercise.name
                ),
            )
        }))
    }

    /// Without anything to pull down or hang from, another row takes that place, so pulling keeps
    /// up with pushing. And the other way round.
    fn possible(&self, slot: Slot) -> Slot {
        let instead = match slot.pattern {
            MovementPattern::VerticalPull => MovementPattern::HorizontalPull,
            MovementPattern::HorizontalPull => MovementPattern::VerticalPull,
            _ => return slot,
        };
        let has = |pattern| {
            let mut all = self.candidates.iter();
            all.any(|c| c.pattern == pattern && c.trains(&slot))
        };
        if has(slot.pattern) || !has(instead) {
            return slot;
        }
        Slot {
            pattern: instead,
            ..slot
        }
    }

    /// Exercises in order of importance: each movement once, then more staples until there are
    /// `enough`.
    pub fn pick(&self, slots: &[Slot], enough: usize) -> Vec<Pick<'c, 'a>> {
        let mut picks: Vec<Pick> = Vec::new();
        let mut used: HashSet<&str> = HashSet::new();
        let slots: Vec<Slot> = slots.iter().map(|slot| self.possible(*slot)).collect();
        for slot in &slots {
            if let Some(pick) = self.first_choice(slot, &used) {
                used.insert(&pick.candidate.exercise.id);
                picks.push(pick);
            }
        }
        for slot in &slots {
            if picks.len() >= enough {
                break;
            }
            if let Some(more) = self.best(slot, &used, |c| c.staple_or_preferred()) {
                let pick = self.moved_on(slot, more, &used);
                used.insert(&pick.candidate.exercise.id);
                picks.push(pick);
            }
        }
        picks
    }
}
