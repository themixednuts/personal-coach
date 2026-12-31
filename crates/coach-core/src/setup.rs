//! What setup asks, and where each question stands. A question is answered when its answer is
//! saved with the plan or the goals. Only what can't be seen there is marked: "nothing" as an
//! answer, a question skipped (asked once more where it matters), and one never to ask again.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::exercises::ExerciseEquipment;
use crate::goals::Goal;
use crate::plan::{AbilityMove, Location, PlanGoal, TrainingPlan};

/// In the order they are asked: what changes the plan most comes first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Topic {
    Place,
    /// What is at one place.
    Gear,
    /// What the gear at one place weighs.
    Sizes,
    Goal,
    LoseFat,
    Days,
    Length,
    Experience,
    PullUps,
    PushUps,
    Limits,
    AvoidFoods,
    Cuisines,
    FoodTargets,
    /// Height, year of birth and sex, for a first range of calories.
    AboutYou,
    /// Shakes and supplements they already take, so logging one is a tap.
    Supplements,
    /// When the owner usually sleeps. Only asked when Apple Health has no sleep to learn it from.
    Sleep,
}

impl Topic {
    /// All but `Gear` and `Sizes`, which are about one place.
    const SINGLE: [(Self, &'static str); 15] = [
        (Self::Place, "place"),
        (Self::Goal, "goal"),
        (Self::LoseFat, "loseFat"),
        (Self::Days, "days"),
        (Self::Length, "length"),
        (Self::Experience, "experience"),
        (Self::PullUps, "pullUps"),
        (Self::PushUps, "pushUps"),
        (Self::Limits, "limits"),
        (Self::AvoidFoods, "avoidFoods"),
        (Self::Cuisines, "cuisines"),
        (Self::FoodTargets, "foodTargets"),
        (Self::AboutYou, "aboutYou"),
        (Self::Supplements, "supplements"),
        (Self::Sleep, "sleep"),
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Mark {
    /// "Nothing" or "the usual", which the plan and the goals can't tell from no answer.
    Answered,
    Skipped,
    /// Never asked again. It can still be answered in "Your setup".
    Dismissed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Answered,
    /// Never asked, or asked and left.
    Open,
    Skipped,
    Dismissed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    /// The topic, `gear@<place>`, or `<kind of gear>@<place>` for its sizes.
    pub id: String,
    pub topic: Topic,
    pub place: Option<String>,
    pub gear: Option<ExerciseEquipment>,
    pub state: State,
}

/// Gear that comes in sizes, and its name in a question's id.
const SIZED: [(ExerciseEquipment, &str); 7] = [
    (ExerciseEquipment::Kettlebell, "kettlebell"),
    (ExerciseEquipment::Dumbbells, "dumbbells"),
    (ExerciseEquipment::Barbell, "barbell"),
    (ExerciseEquipment::EzBar, "ezBar"),
    (ExerciseEquipment::PlasticBarbell, "plasticBarbell"),
    (ExerciseEquipment::Bands, "bands"),
    (ExerciseEquipment::WeightedVest, "weightedVest"),
];

/// A place with machines has racks of every common weight, so there is nothing to ask.
fn has_every_size(place: &Location) -> bool {
    [ExerciseEquipment::Machine, ExerciseEquipment::CableStation]
        .iter()
        .any(|item| place.equipment.contains(item))
}

fn sizes_known(place: &Location, gear: ExerciseEquipment) -> bool {
    let sizes = &place.sizes;
    match gear {
        ExerciseEquipment::Kettlebell => !sizes.kettlebells.is_empty(),
        ExerciseEquipment::Dumbbells => {
            !sizes.dumbbells.is_empty() || sizes.dumbbell_range.is_some()
        }
        ExerciseEquipment::Bands => !sizes.bands.is_empty(),
        ExerciseEquipment::WeightedVest => sizes.vest.is_some(),
        bar => sizes.bars.iter().any(|known| known.kind.equipment() == bar),
    }
}

/// Every question that applies to this owner, in the order they are asked. One that doesn't, like
/// pull-ups without a bar, isn't there. `sleep`: whether the owner said when they sleep, or `None`
/// when Apple Health tells. `supplements`: whether they keep any.
pub fn questions(
    plan: &TrainingPlan,
    goal: &Goal,
    sleep: Option<bool>,
    supplements: bool,
    marks: &BTreeMap<String, Mark>,
) -> Vec<Question> {
    let state = |id: &str, known: bool| match marks.get(id) {
        _ if known => State::Answered,
        Some(Mark::Answered) => State::Answered,
        Some(Mark::Skipped) => State::Skipped,
        Some(Mark::Dismissed) => State::Dismissed,
        None => State::Open,
    };
    let has_bar = plan
        .locations
        .iter()
        .any(|place| place.equipment.contains(&ExerciseEquipment::PullUpBar));
    let mut all = Vec::new();
    for (topic, id) in Topic::SINGLE {
        let known = match topic {
            Topic::Gear | Topic::Sizes => continue,
            Topic::PullUps if !has_bar => continue,
            Topic::Place => !plan.locations.is_empty(),
            Topic::Goal => plan.goal != PlanGoal::default(),
            Topic::LoseFat => goal.lose_fat.is_some(),
            Topic::Days => plan.days_per_week.is_some(),
            Topic::Length => plan.session_minutes.is_some(),
            Topic::Experience => plan.experience.is_some(),
            Topic::PullUps => plan.ability.contains_key(&AbilityMove::PullUps),
            Topic::PushUps => plan.ability.contains_key(&AbilityMove::PushUps),
            Topic::Limits => !plan.limitations.is_empty(),
            Topic::AvoidFoods => !goal.avoid_foods.is_empty(),
            Topic::Cuisines => !goal.cuisine_preferences.is_empty(),
            // Numbers that aren't wanted aren't asked for.
            Topic::FoodTargets | Topic::AboutYou if goal.food_numbers_off => continue,
            Topic::FoodTargets => goal.calories.is_some() || goal.protein_g.is_some(),
            Topic::AboutYou => {
                goal.height_in.is_some() && goal.birth_year.is_some() && goal.sex.is_some()
            }
            Topic::Supplements => supplements,
            Topic::Sleep => match sleep {
                Some(said) => said,
                None => continue,
            },
        };
        all.push(Question {
            id: id.to_owned(),
            topic,
            place: None,
            gear: None,
            state: state(id, known),
        });
    }
    for place in &plan.locations {
        let id = format!("gear@{}", place.id);
        all.push(Question {
            state: state(
                &id,
                !place.equipment.is_empty() || !place.without.is_empty(),
            ),
            id,
            topic: Topic::Gear,
            place: Some(place.id.clone()),
            gear: None,
        });
        for (gear, name) in SIZED {
            if !place.equipment.contains(&gear) || has_every_size(place) {
                continue;
            }
            let id = format!("{name}@{}", place.id);
            all.push(Question {
                state: state(&id, sizes_known(place, gear)),
                id,
                topic: Topic::Sizes,
                place: Some(place.id.clone()),
                gear: Some(gear),
            });
        }
    }
    all.sort_by_key(|question| question.topic);
    all
}

/// Whether a mark can be about this: a topic, or sizes at a place the plan has.
pub fn is_question(plan: &TrainingPlan, id: &str) -> bool {
    match id.split_once('@') {
        None => Topic::SINGLE.iter().any(|(_, name)| *name == id),
        Some((gear, place)) => {
            (gear == "gear" || SIZED.iter().any(|(_, name)| *name == gear))
                && plan.location(place).is_some()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{Ability, Piece, Units};

    fn place(id: &str, equipment: &[ExerciseEquipment]) -> Location {
        Location {
            id: id.into(),
            name: id.into(),
            is_default: true,
            equipment: equipment.iter().copied().collect(),
            without: Default::default(),
            sizes: Default::default(),
        }
    }

    fn states(plan: &TrainingPlan, marks: &[(&str, Mark)]) -> Vec<(String, State)> {
        let marks = marks
            .iter()
            .map(|(id, mark)| ((*id).to_owned(), *mark))
            .collect();
        questions(plan, &Goal::default(), None, false, &marks)
            .into_iter()
            .map(|question| (question.id, question.state))
            .collect()
    }

    fn of(all: &[(String, State)], id: &str) -> Option<State> {
        all.iter()
            .find(|(known, _)| known == id)
            .map(|(_, state)| *state)
    }

    #[test]
    fn an_older_plan_only_misses_what_it_never_had() {
        let mut plan = TrainingPlan {
            goal: PlanGoal::Strength,
            days_per_week: Some(3),
            session_minutes: Some(20),
            locations: vec![place(
                "home",
                &[ExerciseEquipment::Kettlebell, ExerciseEquipment::PullUpBar],
            )],
            ..TrainingPlan::default()
        };
        let open: Vec<String> = states(&plan, &[])
            .into_iter()
            .filter(|(_, state)| *state == State::Open)
            .map(|(id, _)| id)
            .collect();
        assert_eq!(
            open,
            [
                "kettlebell@home",
                "loseFat",
                "experience",
                "pullUps",
                "pushUps",
                "limits",
                "avoidFoods",
                "cuisines",
                "foodTargets",
                "aboutYou",
                "supplements"
            ]
        );

        plan.locations[0].sizes.kettlebells = vec![Piece {
            weight: 16.0,
            unit: Units::Kg,
            count: None,
        }];
        let unsure = Ability {
            reps: None,
            answered_on: None,
        };
        plan.ability.insert(AbilityMove::PullUps, unsure);
        let all = states(&plan, &[]);
        assert_eq!(of(&all, "kettlebell@home"), Some(State::Answered));
        assert_eq!(
            of(&all, "pullUps"),
            Some(State::Answered),
            "not sure is an answer"
        );
    }

    #[test]
    fn marks_say_nothing_skipped_and_never_and_an_answer_beats_them() {
        let mut plan = TrainingPlan::default();
        let marks = [
            ("goal", Mark::Answered),
            ("limits", Mark::Answered),
            ("days", Mark::Skipped),
            ("length", Mark::Dismissed),
        ];
        let all = states(&plan, &marks);
        assert_eq!(
            of(&all, "goal"),
            Some(State::Answered),
            "general fitness was chosen"
        );
        assert_eq!(of(&all, "limits"), Some(State::Answered), "no limits");
        assert_eq!(of(&all, "days"), Some(State::Skipped));
        assert_eq!(of(&all, "length"), Some(State::Dismissed));
        assert_eq!(of(&all, "pullUps"), None, "no bar to ask about");
        plan.days_per_week = Some(2);
        assert_eq!(of(&states(&plan, &marks), "days"), Some(State::Answered));
    }

    #[test]
    fn someone_who_wants_no_food_numbers_is_not_asked_for_what_makes_them() {
        let goal = Goal {
            food_numbers_off: true,
            ..Goal::default()
        };
        let all = questions(
            &TrainingPlan::default(),
            &goal,
            None,
            false,
            &BTreeMap::new(),
        );
        let asked = |topic| all.iter().any(|question| question.topic == topic);
        assert!(asked(Topic::AvoidFoods) && !asked(Topic::FoodTargets) && !asked(Topic::AboutYou));
    }

    #[test]
    fn a_full_gym_is_not_asked_for_sizes_and_marks_are_about_real_questions() {
        let mut plan = TrainingPlan {
            locations: vec![place(
                "gym",
                &[ExerciseEquipment::Machine, ExerciseEquipment::Dumbbells],
            )],
            ..TrainingPlan::default()
        };
        assert_eq!(of(&states(&plan, &[]), "dumbbells@gym"), None);
        plan.locations
            .push(place("home", &[ExerciseEquipment::Dumbbells]));
        assert_eq!(of(&states(&plan, &[]), "dumbbells@home"), Some(State::Open));
        plan.locations.push(place("park", &[]));
        assert_eq!(of(&states(&plan, &[]), "gear@home"), Some(State::Answered));
        assert_eq!(of(&states(&plan, &[]), "gear@park"), Some(State::Open));
        assert!(is_question(&plan, "gear@park"));
        assert!(is_question(&plan, "dumbbells@home"));
        assert!(is_question(&plan, "limits"));
        for id in ["dumbbells@cabin", "sizes", "bench@home", ""] {
            assert!(!is_question(&plan, id), "{id}");
        }
    }
}
