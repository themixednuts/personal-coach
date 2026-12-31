//! What is stored that says what makes sense next (`coach_core::ideas`).

use coach_core::ideas::{self, Dinner, Facts, Idea, Training, Unfinished, Weight};
use coach_core::schedule::{Agenda, BlockState};
use drizzle::core::{
    desc,
    expr::{eq, is_null},
};

use super::{Evening, ScheduleSources};
use crate::clock;
use crate::dinners;
use crate::plan::{self, PlanState};
use crate::storage::{DbResult, Schema, SelectBodyWeight, SelectPersonalGoal, SelectRecipe, Tx};

/// None when what is stored can't be read: then there is nothing to go by.
pub(super) async fn ideas(
    sources: &ScheduleSources,
    today: &Agenda,
    evening: Option<&Evening>,
) -> Vec<Idea> {
    let Some(db) = sources.db.as_ref() else {
        return Vec::new();
    };
    let of_evening = evening.map_or(0, |evening| evening.blocks.len());
    // A workout under way on the schedule is there already.
    let under_way = (today.blocks.iter())
        .chain(evening.into_iter().flat_map(|evening| &evening.blocks))
        .any(|block| block.source == "fitness" && !block.done && block.state != BlockState::Past);
    let open = today.remaining + of_evening;
    let still_up = evening.is_some();
    let plan = sources.plan.clone();
    let read = db.read(move |tx, s| {
        let mut facts = read(tx, s, &plan)?;
        facts.open = open;
        facts.evening = still_up;
        if under_way {
            facts.unfinished = None;
        }
        Ok(facts)
    });
    match read.await {
        Ok(facts) => ideas::ideas(&facts),
        Err(error) => {
            eprintln!("Ideas for today unavailable: {error}");
            Vec::new()
        }
    }
}

fn read(tx: &Tx<'_>, s: Schema, state: &PlanState) -> DbResult<Facts> {
    Ok(Facts {
        unfinished: plan::active_session(tx, s)?.map(|session| Unfinished {
            id: session.id,
            title: session.title,
        }),
        training: training(tx, s, state)?,
        dinner: dinner(tx, s)?,
        weight: weight(tx, s)?,
        ..Facts::default()
    })
}

fn training(tx: &Tx<'_>, s: Schema, state: &PlanState) -> DbResult<Training> {
    let plan = plan::read_plan(tx, s)?.plan;
    Ok(if plan.locations.is_empty() {
        Training::NotSetUp
    } else if !plan.preferred_days.is_empty() {
        Training::OnItsDays
    } else if let Some(next) = plan::next_workout(tx, s, state)? {
        Training::AnyDay {
            minutes: next.estimated_minutes,
            place: plan.default_location().map(|place| place.name.clone()),
            last: plan::last_workout(tx, s)?,
        }
    } else {
        Training::NotSetUp
    })
}

fn dinner(tx: &Tx<'_>, s: Schema) -> DbResult<Dinner> {
    let today = clock::today();
    let recipe: Option<SelectRecipe> = tx
        .select(())
        .from(s.recipe)
        .r#where(is_null(s.recipe.deleted_at))
        .limit(1)
        .get()?;
    let open = recipe.is_some()
        && dinners::tonight::settled(tx, s, today)?.is_none()
        && dinners::cooks(tx, s, today)?.is_empty();
    Ok(if open { Dinner::Open } else { Dinner::Settled })
}

fn weight(tx: &Tx<'_>, s: Schema) -> DbResult<Weight> {
    let goal: Option<SelectPersonalGoal> = tx
        .select(())
        .from(s.personal_goal)
        .r#where(eq(s.personal_goal.id, 1))
        .get()?;
    let matters = goal.is_some_and(|goal| {
        goal.payload.lose_fat == Some(true) || goal.payload.weight_lb.is_some()
    });
    if !matters {
        return Ok(Weight::NoGoal);
    }
    let last: Option<SelectBodyWeight> = tx
        .select(())
        .from(s.body_weight)
        .r#where(is_null(s.body_weight.deleted_at))
        .order_by(desc(s.body_weight.measured_at))
        .limit(1)
        .get()?;
    let Some(last) = last else {
        return Ok(Weight::Never);
    };
    let on = (last.measured_at.parse().ok()).map(|at| clock::day_of(at, last.zone.as_deref()));
    Ok(on.map_or(Weight::NoGoal, |on| {
        Weight::Last((clock::today() - on).get_days())
    }))
}
