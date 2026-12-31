//! People as unlike each other as can be, under the same rules.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use coach_core::exercises::{Exercise, ExerciseEquipment as Eq, MuscleArea as Area};
use coach_core::plan::{
    Ability, AbilityMove, Experience, GearSizes, Limitation, LimitationRegion, LocationPreset,
    PlanGoal, Severity, TrainingPlan, Units, WeightRange,
};

use coach_core::training::{self, aim::ChangeKind};

use super::light::{Habit, Someone, live, tell};
use super::{BIG, library, one_piece};

fn ability(all: &[(AbilityMove, u16)]) -> BTreeMap<AbilityMove, Ability> {
    let said = |reps| Ability {
        reps: Some(reps),
        answered_on: Some("2027-01-03".parse().unwrap()),
    };
    all.iter().map(|(one, reps)| (*one, said(*reps))).collect()
}

fn hurts(region: LimitationRegion, severity: Severity) -> Vec<Limitation> {
    vec![Limitation {
        region,
        severity,
        active: true,
        note: None,
    }]
}

fn someone(goal: PlanGoal, level: Experience, (days, minutes): (u8, u16), gear: &[Eq]) -> Someone {
    let mut plan = super::plan(goal, level, days, minutes, gear);
    plan.locations.truncate(1);
    // Nobody said what anything weighs.
    plan.locations[0].sizes = GearSizes::default();
    Someone {
        plan,
        lose_fat: false,
        body_lb: 160.0,
        strength: 1.0,
        runs_min: None,
        can: BTreeMap::new(),
    }
}

pub(super) fn people() -> Vec<(&'static str, Someone)> {
    use AbilityMove::{PullUps, PushUps};
    let gym: Vec<Eq> = (LocationPreset::CommercialGym.equipment().equipment)
        .into_iter()
        .collect();

    let mut no_gear = someone(PlanGoal::General, Experience::Beginner, (3, 20), &[]);
    no_gear.plan.units = Units::Kg;
    no_gear.plan.ability = ability(&[(PushUps, 3), (PullUps, 0)]);
    no_gear.lose_fat = true;
    no_gear.body_lb = 210.0;
    no_gear.strength = 0.5;
    no_gear.can = [("pushups", 3.0), ("incline-push-up", 11.0)]
        .map(|(id, reps)| (id.to_owned(), (0.0, reps)))
        .into();

    let mut strong = someone(PlanGoal::Strength, Experience::Advanced, (5, 75), &gym);
    strong.plan.units = Units::Kg;
    strong.plan.ability = ability(&[(PushUps, 50), (PullUps, 16)]);
    strong.body_lb = 215.0;
    strong.strength = 1.7;
    strong.can = [("pullups", 16.0), ("pushups", 50.0)]
        .map(|(id, reps)| (id.to_owned(), (0.0, reps)))
        .into();

    let small = [Eq::Dumbbells, Eq::Bands, Eq::SturdyChair];
    let mut older = someone(PlanGoal::General, Experience::Beginner, (2, 30), &small);
    older.plan.locations[0].sizes.dumbbells = [3.0, 5.0, 8.0].map(|lb| one_piece(lb, 2)).into();
    older.plan.limitations = hurts(LimitationRegion::Knee, Severity::Modify);
    older.plan.ability = ability(&[(PushUps, 0), (PullUps, 0)]);
    older.body_lb = 140.0;
    older.strength = 0.35;
    older.can = [("pushups", 0.0), ("incline-push-up", 5.0)]
        .map(|(id, reps)| (id.to_owned(), (0.0, reps)))
        .into();

    let home = [Eq::Dumbbells, Eq::Bench];
    let mut runner = someone(
        PlanGoal::Endurance,
        Experience::Intermediate,
        (2, 45),
        &home,
    );
    runner.plan.locations[0].sizes.dumbbell_range = Some(WeightRange {
        min: 2.0,
        max: 24.0,
        step: 2.0,
        unit: Units::Kg,
        adjustable: true,
        count: Some(2),
    });
    runner.plan.units = Units::Kg;
    runner.body_lb = 130.0;
    runner.strength = 0.8;
    runner.runs_min = Some(75);

    let mut shoulder = someone(
        PlanGoal::MuscleGrowth,
        Experience::Intermediate,
        (4, 60),
        &gym,
    );
    shoulder.plan.limitations = hurts(LimitationRegion::Shoulder, Severity::AvoidLoading);
    shoulder.body_lb = 150.0;
    shoulder.strength = 0.9;

    // Strong for what is there, and after strength rather than size.
    let mut too_light = someone(PlanGoal::Strength, Experience::Intermediate, (3, 45), &home);
    too_light.plan.locations[0].sizes.dumbbells = [10.0, 20.0].map(|lb| one_piece(lb, 2)).into();
    too_light.body_lb = 185.0;

    // Signed up a minute ago: the place "No gear" is all there is.
    let nothing = Someone {
        plan: TrainingPlan {
            locations: vec![super::place("main", &[])],
            ..TrainingPlan::default()
        },
        strength: 0.7,
        ..someone(PlanGoal::General, Experience::Beginner, (3, 30), &[])
    };

    vec![
        ("no gear, new, losing fat, kg", no_gear),
        ("strong, full gym, strength, kg", strong),
        ("over 60 and new, small dumbbells, easy on the knee", older),
        ("runner, two days, adjustable dumbbells, kg", runner),
        ("sore shoulder, full gym, muscle", shoulder),
        ("20 lb dumbbells and strength", too_light),
        ("nothing entered", nothing),
    ]
}

/// What each of them can train with their gear and their limits.
fn trainable(who: &Someone) -> Vec<Area> {
    let plan = &who.plan;
    let all = library().iter().filter(|exercise| {
        let avoided = plan.limitations.iter().any(|limit| {
            limit.severity == Severity::AvoidLoading
                && training::loads_region(exercise, limit.region)
        });
        let gear = &plan.locations[0].equipment;
        let here = |item: &Eq| gear.contains(item) || *item == Eq::BodyOnly;
        !avoided
            && training::staples()
                .iter()
                .any(|staple| staple.exercise_id == exercise.id)
            && exercise.equipment.iter().all(here)
    });
    let areas: Vec<Area> = all.flat_map(|one| one.primary_areas.clone()).collect();
    BIG.into_iter()
        .filter(|area| areas.contains(area))
        .collect()
}

/// Whoever it is: it fits the time and the gear, spares what hurts, speaks their unit, and what
/// they can train gets hard.
#[test]
fn everybody_gets_a_plan_of_their_own() {
    let index: HashMap<&str, &Exercise> = library().iter().map(|e| (e.id.as_str(), e)).collect();
    for (name, who) in people() {
        let life = live(&who, Habit::UntilHard, 16);
        let other = if who.plan.units == Units::Kg {
            " lb"
        } else {
            " kg"
        };
        for (week, one) in &life.sessions {
            let label = format!("{name}, week {week}");
            assert!(one.estimated_minutes <= one.minutes, "{label}");
            for planned in &one.exercises {
                let exercise = index[planned.exercise_id.as_str()];
                assert!(
                    one.context.has_equipment(exercise),
                    "{label}: {}",
                    exercise.id
                );
                for limit in &who.plan.limitations {
                    let loads = training::loads_region(exercise, limit.region);
                    let eased = planned.lighter_load_note.is_some();
                    assert!(
                        !loads || (limit.severity == Severity::Modify && eased),
                        "{label}: {}",
                        exercise.id
                    );
                }
                assert!(!planned.basis.contains(other), "{label}: {}", planned.basis);
            }
            for change in &one.changes {
                assert!(!change.text.contains(other), "{label}: {}", change.text);
            }
        }
        let can = trainable(&who);
        assert!(can.len() >= 3, "{name}: {can:?}");
        for area in can {
            let hard = life.weekly(area, 5..=16, 3.0);
            assert!(
                hard >= 2.5,
                "{name}: {hard:.1} hard sets a week for {area:?}"
            );
        }
    }
}

/// "What is here is too light" is one rule: about anyone's gear, only where it is true, and with
/// reps for their goal.
#[test]
fn too_light_is_said_to_whom_it_is_true_for() {
    let said = |name: &str| {
        let all = people();
        let (_, who) = all.iter().find(|(one, _)| one.starts_with(name)).unwrap();
        let life = live(who, Habit::Good, 6);
        let mut all = life.sessions.into_iter().flat_map(|(week, one)| {
            let gear = one
                .changes
                .into_iter()
                .filter(|one| one.kind == ChangeKind::Gear);
            gear.map(move |one| (week, one.text))
        });
        all.find(|(_, text)| text.contains("got light"))
    };
    let (week, text) = said("20 lb dumbbells").unwrap();
    assert!(
        week <= 3 && text.contains("A weight over 20 lb"),
        "{week}: {text}"
    );
    assert!(text.contains("3 to 6 times"), "{text}");
    let (_, text) = said("over 60").unwrap();
    assert!(
        text.contains("over 8 lb") && text.contains("8 to 15 times"),
        "{text}"
    );
    for enough in ["strong", "runner", "sore shoulder"] {
        assert_eq!(said(enough), None, "{enough}");
    }
}

/// What nothing here trains comes with the one thing that would train the most of it, and never
/// something that loads what hurts.
#[test]
fn gaps_name_the_one_thing_that_fills_most() {
    let first = |name: &str| {
        let all = people();
        let (_, who) = all.iter().find(|(one, _)| one.starts_with(name)).unwrap();
        live(who, Habit::Good, 1).sessions.remove(0).1.gaps
    };
    let none = first("no gear");
    let back = none.iter().find(|gap| gap.area == Area::UpperBack).unwrap();
    assert!(back.added_by.is_some());
    let things: BTreeSet<_> = none.iter().filter_map(|gap| gap.added_by).collect();
    assert_eq!(things.len(), 1, "{things:?}");
    let sore = first("sore shoulder");
    let chest = sore.iter().find(|gap| gap.area == Area::Chest).unwrap();
    assert_eq!(chest.added_by, None);
    // Calves and rear shoulders alone are no reason to get anything.
    let small = first("20 lb dumbbells");
    assert!(small.iter().all(|gap| gap.added_by.is_none()), "{small:?}");
}

/// `cargo test -p coach-server --lib simulations::people::report -- --ignored --nocapture`.
#[test]
#[ignore = "prints a report"]
fn report() {
    for (name, who) in people() {
        println!("\n######## {name}");
        tell(&who, &[Habit::Good, Habit::UntilHard, Habit::Irregular]);
    }
}
