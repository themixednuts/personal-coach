//! The workout as a small screen shows it (`coach_core::glance`).

use coach_core::glance::{Stands, Workout};
use coach_core::training::GeneratedWorkout;

use super::sessions::{self, Asked, plan_today};
use super::{PlanState, planned, running};
use crate::clock;
use crate::storage::{DbResult, Schema, Tx};

/// The place has a line of its own.
fn without_place(title: &str, place: &str) -> String {
    let short = title.strip_suffix(place);
    let short = short.and_then(|title| title.strip_suffix(" · "));
    short.unwrap_or(title).to_owned()
}

/// The workout that comes next, as Train shows it. `None` while there is no plan to make one from.
pub(crate) fn next_workout(
    tx: &Tx<'_>,
    s: Schema,
    state: &PlanState,
) -> DbResult<Option<GeneratedWorkout>> {
    let asked = Asked {
        location: None,
        minutes: None,
        focus: None,
    };
    Ok(plan_today(tx, s, state, asked)?.ok())
}

/// The open workout, else the next one. `None` while there is no plan to make one from.
pub(crate) fn at_a_glance(tx: &Tx<'_>, s: Schema, state: &PlanState) -> DbResult<Option<Workout>> {
    if let Some(row) = sessions::active(tx, s)?
        && let Some(stands) = running::stands(tx, s, &row)?
    {
        let place = row.workout["locationName"].as_str();
        return Ok(Some(Workout {
            title: without_place(&row.title, place.unwrap_or_default()),
            place: place.map(str::to_owned),
            stands,
            path: "/train/workout",
        }));
    }
    let Some(next) = next_workout(tx, s, state)? else {
        return Ok(None);
    };
    Ok(Some(Workout {
        title: without_place(&next.title, &next.location_name),
        place: Some(next.location_name),
        stands: Stands::Next {
            day: planned::next(tx, s, clock::today())?,
            minutes: next.estimated_minutes,
        },
        path: "/train",
    }))
}
