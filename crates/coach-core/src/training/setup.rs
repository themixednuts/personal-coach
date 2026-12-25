//! What is different since the last workout because the owner changed an answer, a sentence each.
//! It is said until the next workout is done. One in progress keeps the plan it started with.

use std::collections::BTreeSet;

use super::aim::{Change, ChangeKind};
use super::gear::gear_name;
use super::history::History;
use super::{SessionContext, goal_rule, region_label};
use crate::exercises::{Exercise, ExerciseEquipment};
use crate::plan::{Experience, PlanGoal, Severity};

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
        let same_gear = new.is_empty() && gone.is_empty();
        if same_gear && now.sizes != here.sizes {
            said.push(
                "The weights here changed, so targets use the ones there are now.".to_owned(),
            );
        }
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
