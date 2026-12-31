//! Sets in the order they are done: rounds, where a superset's exercises take turns, and the rest
//! that comes after them.

use serde::Serialize;

use super::PlannedExercise;
use crate::fitness::{SetKind, Side, working_sets};

/// A set that was logged, as far as its place in the workout goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Logged {
    pub exercise_id: String,
    pub kind: SetKind,
    pub side: Option<Side>,
}

/// What is done next: one set, or a round of a superset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Next {
    /// The exercises still to do in it, in order.
    pub names: Vec<String>,
    pub superset: bool,
    /// Counted from 1.
    pub round: usize,
    pub rounds: usize,
}

struct Count {
    done: usize,
    /// One side is done and the other isn't.
    one_side_left: bool,
}

fn count(id: &str, logged: &[Logged]) -> Count {
    let of = || logged.iter().filter(|set| set.exercise_id == id);
    let sides = |side| {
        of().filter(|set| set.kind == SetKind::Work && set.side == Some(side))
            .count()
    };
    Count {
        done: working_sets(of().map(|set| (set.kind, set.side))),
        one_side_left: sides(Side::Left) != sides(Side::Right),
    }
}

impl Count {
    /// Sets that are done on both sides.
    fn whole(&self) -> usize {
        self.done - usize::from(self.one_side_left)
    }
}

/// The exercise with the ones it takes turns with.
fn block<'a>(exercises: &'a [PlannedExercise], id: &str) -> &'a [PlannedExercise] {
    let Some(at) = exercises.iter().position(|one| one.exercise_id == id) else {
        return &[];
    };
    let group = exercises[at].superset;
    if group.is_none() {
        return &exercises[at..=at];
    }
    let before = exercises[..at].iter().rev();
    let after = exercises[at..].iter();
    let first = at - before.take_while(|one| one.superset == group).count();
    let last = at + after.take_while(|one| one.superset == group).count();
    &exercises[first..last]
}

/// The rest after the last logged set, in seconds. None inside a round, between the sides of one
/// set, after a superset's warm-ups, and once nothing is left to do.
pub fn rest_after(exercises: &[PlannedExercise], logged: &[Logged]) -> Option<u16> {
    let last = logged.last()?;
    next(exercises, logged)?;
    let block = block(exercises, &last.exercise_id);
    let rest = block.iter().map(|one| one.rest_sec).max()?;
    if last.kind == SetKind::Warmup {
        return (block.len() == 1).then_some(rest);
    }
    let round = count(&last.exercise_id, logged).done;
    let in_round = block.iter().any(|one| {
        let count = count(&one.exercise_id, logged);
        count.one_side_left || (count.done < round && count.done < usize::from(one.sets))
    });
    (!in_round).then_some(rest)
}

/// Changes the suggested rest of an exercise and the ones it takes turns with.
pub fn set_rest(exercises: &mut [PlannedExercise], id: &str, seconds: u16) {
    let block: Vec<String> = block(exercises, id)
        .iter()
        .map(|one| one.exercise_id.clone())
        .collect();
    for one in exercises {
        if block.contains(&one.exercise_id) {
            one.rest_sec = seconds;
        }
    }
}

/// What comes next: the exercises of the last set until they are done, then the first with sets
/// left.
pub fn next(exercises: &[PlannedExercise], logged: &[Logged]) -> Option<Next> {
    let left =
        |one: &&PlannedExercise| count(&one.exercise_id, logged).whole() < usize::from(one.sets);
    let going = logged
        .last()
        .map(|last| block(exercises, &last.exercise_id))
        .filter(|block| block.iter().any(|one| left(&one)));
    let block = match going {
        Some(block) => block,
        None => block(exercises, &exercises.iter().find(left)?.exercise_id),
    };
    let done = |one: &PlannedExercise| count(&one.exercise_id, logged).whole();
    let fewest = block.iter().filter(left).map(done).min()?;
    let now = block.iter().filter(left).filter(|one| done(one) == fewest);
    Some(Next {
        names: now.map(|one| one.name.clone()).collect(),
        superset: block.len() > 1,
        round: fewest + 1,
        rounds: block.iter().map(|one| usize::from(one.sets)).max()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::training::{Prescription, PrescriptionRule, history::Version};

    fn exercise(id: &str, sets: u8, superset: Option<u8>, rest_sec: u16) -> PlannedExercise {
        PlannedExercise {
            exercise_id: id.to_owned(),
            name: id.to_uppercase(),
            primary_areas: Vec::new(),
            mechanic: None,
            pattern: crate::training::MovementPattern::Accessory,
            sets,
            prescription: Prescription::Reps { low: 8, high: 12 },
            prescription_rule: PrescriptionRule::Assistance,
            rest_sec,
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

    fn sets(text: &str) -> Vec<Logged> {
        let set = |word: &str| {
            let (id, how) = word.split_at(1);
            Logged {
                exercise_id: id.to_owned(),
                kind: if how == "w" {
                    SetKind::Warmup
                } else {
                    SetKind::Work
                },
                side: match how {
                    "l" => Some(Side::Left),
                    "r" => Some(Side::Right),
                    _ => None,
                },
            }
        };
        text.split_whitespace().map(set).collect()
    }

    #[test]
    fn rest_comes_after_the_round() {
        let workout = [
            exercise("a", 3, Some(1), 60),
            exercise("b", 2, Some(1), 90),
            exercise("c", 2, None, 120),
        ];
        for (logged, rest) in [
            ("", None),
            ("a", None),
            ("a b", Some(90)),
            // Begun with the second one.
            ("b", None),
            ("b a", Some(90)),
            // The other has no third set.
            ("a b a b a", Some(90)),
            ("a b a b a c", Some(120)),
            ("a b a b a c c", None),
            // One more than planned, while something is left.
            ("a b a b a a", Some(90)),
            ("aw", None),
            ("cw", Some(120)),
            ("al", None),
            ("al ar", None),
            ("al ar bl", None),
            ("al ar bl br", Some(90)),
            ("cl", None),
            ("cl cr", Some(120)),
            // Not in the workout any more.
            ("x", None),
        ] {
            assert_eq!(rest_after(&workout, &sets(logged)), rest, "{logged:?}");
        }
    }

    #[test]
    fn three_exercises_take_turns() {
        let workout = ["a", "b", "c"].map(|id| exercise(id, 2, Some(4), 60));
        for (logged, names, round) in [
            ("", vec!["A", "B", "C"], 1),
            ("b", vec!["A", "C"], 1),
            ("a b c", vec!["A", "B", "C"], 2),
            ("a b c al", vec!["A", "B", "C"], 2),
            ("a b c a b", vec!["C"], 2),
        ] {
            let next = next(&workout, &sets(logged)).unwrap();
            assert_eq!(
                (next.names, next.round),
                (names.iter().map(|n| (*n).to_owned()).collect(), round)
            );
            assert_eq!((next.superset, next.rounds), (true, 2));
        }
        assert_eq!(next(&workout, &sets("a b c a b c")), None);
    }

    #[test]
    fn what_was_begun_goes_on_before_what_was_skipped() {
        let workout = ["a", "b", "c"].map(|id| exercise(id, 2, None, 60));
        let name = |logged: &str| next(&workout, &sets(logged)).unwrap().names.remove(0);
        assert_eq!(name("b"), "B");
        assert_eq!(name("b b"), "A");
        assert_eq!(name("b b a a"), "C");
    }
}
