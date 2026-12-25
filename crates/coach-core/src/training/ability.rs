//! Which version of a push-up or a pull-up someone starts with, from how many whole ones they said
//! they do in a row. A set logged since then says more than the answer. Where each version starts
//! is coaching practice: no trial was found.

use jiff::{SignedDuration, tz::TimeZone};

use super::history::History;
use super::{SessionContext, aim};
use crate::exercises::ExerciseEquipment;
use crate::plan::AbilityMove;

/// Fewer push-ups than this can't fill a set with a rep or two to spare.
const PUSH_UPS_RAISED_HANDS: u16 = 8;
/// From here on a set of ordinary push-ups takes long to get hard.
const PUSH_UPS_RAISED_FEET: u16 = 25;
/// Up to this many whole pull-ups in a row, only lowering gives more work.
pub(super) const PULL_UPS_LOWERED: u16 = 2;

/// What the owner said they do in a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Said {
    pub movement: AbilityMove,
    pub reps: u16,
}

impl Said {
    /// The version to start with when the place has what it takes.
    pub fn version(self) -> Option<&'static str> {
        match (self.movement, self.reps) {
            (AbilityMove::PushUps, reps) if reps < PUSH_UPS_RAISED_HANDS => Some("incline-push-up"),
            (AbilityMove::PushUps, reps) if reps >= PUSH_UPS_RAISED_FEET => Some("decline-push-up"),
            (AbilityMove::PullUps, reps) if reps <= PULL_UPS_LOWERED => {
                Some("band-assisted-pull-up")
            }
            _ => None,
        }
    }

    /// "none", "1 push-up", "15 pull-ups in a row".
    pub fn text(self) -> String {
        let name = match self.movement {
            AbilityMove::PullUps => "pull-up",
            AbilityMove::PushUps => "push-up",
        };
        match self.reps {
            0 => format!("no {name}s yet"),
            1 => format!("1 {name}"),
            reps => format!("{reps} {name}s in a row"),
        }
    }
}

/// The move an answer is about, by exercise.
pub fn movement(id: &str) -> Option<AbilityMove> {
    let of = |whole: &str| aim::ladder(whole).is_some_and(|rungs| rungs.contains(&id));
    if of("pushups") {
        Some(AbilityMove::PushUps)
    } else if of("pullups") || id == "chin-up" {
        Some(AbilityMove::PullUps)
    } else {
        None
    }
}

impl SessionContext {
    /// The answer that still counts for an exercise: nothing of its kind was logged since.
    pub(super) fn said(&self, id: &str, history: &History) -> Option<Said> {
        let movement = movement(id)?;
        let answer = self.ability.get(&movement)?;
        let reps = answer.reps?;
        let logged_since = history
            .ids()
            .filter(|other| self::movement(other) == Some(movement))
            .filter_map(|other| history.last_performed(other))
            .any(|at| {
                // The day starts first 14 hours ahead of UTC, so no set since is missed anywhere.
                // One from the evening before counts too: it also says more than the answer.
                let day = TimeZone::UTC.to_datetime(at + SignedDuration::from_hours(14));
                let answered = answer.answered_on;
                answered.is_none_or(|answered| day.date() >= answered)
            });
        (!logged_since).then_some(Said { movement, reps })
    }

    /// What nobody was asked about here yet and would give push-ups the right height.
    pub(super) fn chair_to_ask_about(&self, history: &History) -> Option<Said> {
        use ExerciseEquipment::{Bench, SturdyChair};
        let known = [Bench, SturdyChair]
            .iter()
            .any(|item| self.equipment.contains(item))
            || self.without.contains(&SturdyChair);
        self.said("pushups", history)
            .filter(|said| !known && said.version().is_some())
    }
}
