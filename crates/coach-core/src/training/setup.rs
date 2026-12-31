//! What is different since the last workout because the owner changed an answer, a sentence each.
//! It is said until the next workout is done. One in progress keeps the plan it started with.

use std::collections::BTreeSet;

use super::aim::{Change, ChangeKind, load_text};
use super::gear::{self, gear_name, tenths};
use super::history::History;
use super::{SessionContext, goal_rule, region_label};
use crate::exercises::{Exercise, ExerciseEquipment};
use crate::plan::{Experience, GearSizes, Piece, PlanGoal, Severity};

fn goal_name(goal: PlanGoal) -> &'static str {
    match goal {
        PlanGoal::Strength => "strength",
        PlanGoal::MuscleGrowth => "muscle growth",
        PlanGoal::General => "general fitness",
        PlanGoal::Endurance => "endurance",
    }
}

fn experience_name(experience: Experience) -> &'static str {
    match experience {
        Experience::Beginner => "beginner",
        Experience::Intermediate => "intermediate",
        Experience::Advanced => "advanced",
    }
}

fn gear_list(items: &BTreeSet<ExerciseEquipment>) -> String {
    let names: Vec<&str> = items.iter().map(|item| gear_name(*item)).collect();
    match names.as_slice() {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// What is different about the weights of the gear that was here before too.
///
/// A workout keeps the plan it started with, and a wrong weight can be put right afterwards. So
/// new weights that were already lifted here are no news, nor is it when one goes that nothing
/// was last done with: no target changes then.
fn weights(
    now: &SessionContext,
    before: &GearSizes,
    history: &History,
    library: &[Exercise],
    both: impl Fn(ExerciseEquipment) -> bool,
) -> Vec<String> {
    use ExerciseEquipment::*;
    let after = &now.sizes;
    let load = |piece: &Piece| tenths(piece.weight, piece.unit);
    let text = |loads: &[i32]| {
        let all: Vec<String> = loads.iter().map(|one| load_text(*one, now.units)).collect();
        listed(&all)
    };
    let mut said = Vec::new();
    for change in gear::resized(before, after) {
        if !both(change.gear) {
            continue;
        }
        let (name, was) = match change.gear {
            Kettlebell => ("Kettlebells", &before.kettlebells),
            _ => ("Dumbbells", &before.dumbbells),
        };
        let had: Vec<i32> = was.iter().map(load).collect();
        let new: Vec<i32> = change.now.iter().map(load).collect();
        let new: Vec<i32> = new.into_iter().filter(|one| !had.contains(one)).collect();
        let (lifted, last) = history.lifted_with(change.gear, library, now.place.as_deref());
        let no_news = new.iter().all(|one| lifted.contains(one))
            && !change.gone.iter().any(|one| last.contains(one));
        if no_news {
            continue;
        }
        said.push(match (new.as_slice(), change.gone.as_slice()) {
            ([], gone) => format!(
                "{name}: {} isn't here any more, so targets use what is.",
                text(gone)
            ),
            (new, []) if had.is_empty() => {
                format!("{name}: you said {}, so targets use that.", text(new))
            }
            (new, []) => format!("{name}: {} is here now too, so it can come up.", text(new)),
            (new, gone) => format!(
                "{name}: {} now instead of {}, so targets use that.",
                text(new),
                text(gone)
            ),
        });
    }
    if let Some(range) = after.dumbbell_range.filter(|_| both(Dumbbells))
        && before.dumbbell_range.is_none_or(|old| {
            let ends = |one: crate::plan::WeightRange| {
                [one.min, one.max, one.step].map(|weight| tenths(weight, one.unit))
            };
            ends(old) != ends(range)
        })
    {
        let end = |weight| load_text(tenths(weight, range.unit), now.units);
        said.push(format!(
            "Dumbbells: {} to {} now, so targets use that.",
            end(range.min),
            end(range.max)
        ));
    }
    let bars = [
        (Barbell, crate::plan::BarKind::Barbell, "Barbell"),
        (EzBar, crate::plan::BarKind::EzBar, "EZ bar"),
    ];
    let loads = |pieces: &[Piece]| -> Vec<i32> { pieces.iter().map(load).collect() };
    for (item, kind, name) in bars {
        let of = |sizes: &GearSizes| -> Vec<Piece> {
            let bars = sizes.bars.iter().filter(|bar| bar.kind == kind);
            bars.map(|bar| bar.piece).collect()
        };
        let bars = loads(&of(after));
        if both(item) && !bars.is_empty() && bars != loads(&of(before)) {
            said.push(format!("{name}: {} now, so targets use that.", text(&bars)));
        }
    }
    let plates = |sizes: &GearSizes| -> Vec<_> {
        let all = sizes.plates.iter();
        all.map(|plate| (load(plate), plate.count)).collect()
    };
    if (both(Barbell) || both(EzBar)) && !after.plates.is_empty() && plates(before) != plates(after)
    {
        let mut all = loads(&after.plates);
        all.dedup();
        said.push(format!(
            "Plates: {} now, so targets use what they add up to.",
            text(&all)
        ));
    }
    if let Some(vest) = after.vest.filter(|_| both(WeightedVest)) {
        let weight = tenths(vest.weight, vest.unit);
        if before.vest.map(|old| tenths(old.weight, old.unit)) != Some(weight) {
            let weight = load_text(weight, now.units);
            said.push(format!(
                "Weighted vest: up to {weight} now, so targets use that."
            ));
        }
    }
    said
}

fn sentences(now: &SessionContext, history: &History, library: &[Exercise]) -> Vec<String> {
    // Workouts from before answers were kept with them say nothing about a change.
    let mut before = history
        .sessions()
        .iter()
        .rev()
        .filter_map(|session| session.context.as_ref())
        .filter(|context| context.place.is_some());
    let Some(last) = before.next() else {
        return Vec::new();
    };
    let mut said = Vec::new();
    if now.goal != last.goal {
        let rule = goal_rule(now.goal);
        said.push(format!(
            "Your goal is {} now: {} to {} reps on the big lifts instead of {} to {}.",
            goal_name(now.goal),
            rule.reps_low,
            rule.reps_high,
            goal_rule(last.goal).reps_low,
            goal_rule(last.goal).reps_high,
        ));
    }
    if now.lose_fat && !last.lose_fat {
        said.push(
            "You're losing fat now, so holding your weights and reps counts as progress."
                .to_owned(),
        );
    }
    if now.experience != last.experience {
        let level = experience_name(now.experience);
        said.push(if now.experience > last.experience {
            format!("Planned for {level} now, so harder exercises can come up.")
        } else {
            format!("Planned for {level} now, so the hardest exercises stay out.")
        });
    }
    if let (Some(days), Some(old)) = (now.days_a_week, last.days_a_week)
        && days != old
    {
        said.push(format!(
            "{days} {} a week now instead of {old}, so each session is planned for that.",
            if days == 1 { "day" } else { "days" }
        ));
    }
    if let (Some(minutes), Some(old)) = (now.usual_minutes, last.usual_minutes)
        && minutes != old
    {
        let fits = if minutes > old { "more" } else { "less" };
        said.push(format!(
            "{minutes} minutes now instead of {old}, so {fits} fits in."
        ));
    }
    for limit in &now.limitations {
        let old = last.limitations.iter().find(|l| l.region == limit.region);
        if old.is_some_and(|old| old.severity == limit.severity) {
            continue;
        }
        let region = region_label(limit.region);
        said.push(match limit.severity {
            Severity::AvoidLoading => format!("Nothing that loads your {region} any more."),
            Severity::Modify => format!("Easy on your {region} now: lighter, for more reps."),
        });
    }
    for old in &last.limitations {
        if !now.limitations.iter().any(|l| l.region == old.region) {
            let region = region_label(old.region);
            said.push(format!("No limit on your {region} any more."));
        }
    }
    for (movement, answer) in &now.ability {
        let old = last.ability.get(movement).and_then(|old| old.reps);
        if answer.reps == old {
            continue;
        }
        let id = match movement {
            crate::plan::AbilityMove::PullUps => "pullups",
            crate::plan::AbilityMove::PushUps => "pushups",
        };
        if let Some(answer) = now.said(id, history) {
            said.push(format!(
                "You said {}, so they start from there.",
                answer.text()
            ));
        }
    }
    let is_new = |id: &str| !last.targets.iter().any(|old| old.exercise_id == id);
    for target in now.targets.iter().filter(|one| is_new(&one.exercise_id)) {
        if let Some(exercise) = library.iter().find(|one| one.id == target.exercise_id) {
            said.push(format!(
                "{} is a target now, so it comes first for its movement.",
                exercise.name
            ));
        }
    }
    // Gear only compares with the last workout at the same place.
    let here = std::iter::once(last)
        .chain(before)
        .find(|context| context.place == now.place);
    if let Some(here) = here {
        use ExerciseEquipment::{SturdyChair, WeightedVest};
        // A mat or a foam roller changes nothing.
        let counts = |item: &&ExerciseEquipment| {
            matches!(item, SturdyChair | WeightedVest)
                || library.iter().any(|one| one.equipment.contains(item))
        };
        let only_in = |these: &SessionContext, others: &SessionContext| -> BTreeSet<_> {
            let only = these.equipment.difference(&others.equipment);
            only.filter(counts).copied().collect()
        };
        let new = only_in(now, here);
        let gone = only_in(here, now);
        if !new.is_empty() {
            said.push(format!(
                "You have {} here now, so exercises with it can come up.",
                gear_list(&new)
            ));
        }
        if !gone.is_empty() {
            said.push(format!(
                "Without {} here, nothing needs it any more.",
                gear_list(&gone)
            ));
        }
        let both = |item| now.equipment.contains(&item) && here.equipment.contains(&item);
        said.extend(weights(now, &here.sizes, history, library, both));
    }
    said
}

pub(super) fn changes(
    now: &SessionContext,
    history: &History,
    library: &[Exercise],
) -> Vec<Change> {
    let since = history
        .sessions()
        .last()
        .map_or(0, |last| last.at.as_second());
    sentences(now, history, library)
        .into_iter()
        .map(|text| {
            // Its own words name it, so one that was read doesn't hide the next.
            let words: String = text.chars().take(100).collect();
            let key = format!("setup:{since}:{words}");
            Change::new(history, key, ChangeKind::Setup, None, text)
        })
        .collect()
}
