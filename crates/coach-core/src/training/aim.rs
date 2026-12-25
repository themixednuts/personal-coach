//! Today's target for one exercise, with the sentence that explains it, and the changes the
//! owner can refuse.

use serde::{Deserialize, Serialize};

use super::history::{Decision, HABIT_DAYS, History, Version};
use super::progress::{Exposure, Move, RepRange, Weights, next_target, stalled};
use super::{PlannedExercise, Prescription, SessionContext};
use crate::exercises::{Exercise, ExerciseEquipment};
use crate::plan::{PlanGoal, Units};

/// Easier to harder versions of a movement, for when there is no weight to add.
const LADDERS: &[&[&str]] = &[
    &[
        "incline-push-up",
        "pushups",
        "decline-push-up",
        "single-arm-push-up",
    ],
    &["band-assisted-pull-up", "pullups", "weighted-pull-ups"],
    &[
        "bodyweight-squat",
        "goblet-squat",
        "kettlebell-pistol-squat",
    ],
    &["butt-lift-bridge", "single-leg-glute-bridge"],
];
/// Reps of only the lowering part, and how many of them in every set mean it's time to try a
/// whole pull-up. Coaching practice: no trial was found.
const LOWERING: RepRange = RepRange {
    low: 3,
    high: 5,
    most: 5,
    step: 1,
};

/// What to do in each set, when the log says.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Aim {
    /// Below zero when a band or a machine helps.
    #[serde(default)]
    pub load_lb: Option<f64>,
    /// Go one weight up or down from `load_lb`, when nobody said what that weight is.
    #[serde(default)]
    pub step: Option<Step>,
    /// Reps for each set, or seconds for a hold.
    pub amounts: Vec<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Step {
    Up,
    Down,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChangeKind {
    Heavier,
    Lighter,
    /// A harder version of the same movement.
    Harder,
    /// Another exercise after a stall.
    Swap,
    EasierWeek,
    AfterBreak,
    FewerDays,
    /// A question: one set less today? The plan only does it after a yes.
    LessToday,
    /// Nothing in the plan changes: heavier gear would help.
    Gear,
    /// Nothing in the plan changes: what the time gives, and what more of it would.
    MoreTime,
}

impl ChangeKind {
    /// Whether the plan does it before the owner said anything.
    fn at_once(self) -> bool {
        !matches!(self, Self::LessToday | Self::Gear | Self::MoreTime)
    }
}

/// Something the plan does differently because of what was logged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    /// Names it when the owner accepts or refuses it. The same change has the same key.
    pub key: String,
    pub kind: ChangeKind,
    #[serde(default)]
    pub exercise_id: Option<String>,
    pub text: String,
    /// Today's plan does it. After a no the plan is as it was.
    pub applied: bool,
    pub answered: bool,
}

impl Change {
    pub(super) fn new(
        history: &History,
        key: String,
        kind: ChangeKind,
        exercise_id: Option<&str>,
        text: String,
    ) -> Self {
        let answer = history.decision(&key);
        Self {
            key,
            kind,
            exercise_id: exercise_id.map(str::to_owned),
            text,
            applied: match answer {
                None => kind.at_once(),
                Some(answer) => answer != Decision::Refused,
            },
            answered: answer.is_some(),
        }
    }
}

pub(super) fn ladder(id: &str) -> Option<&'static [&'static str]> {
    LADDERS.iter().copied().find(|rungs| rungs.contains(&id))
}

/// The harder versions of an exercise, the next one first.
pub(super) fn harder(id: &str) -> &'static [&'static str] {
    ladder(id).map_or(&[], |rungs| {
        let at = rungs.iter().position(|rung| *rung == id).unwrap_or(0);
        &rungs[at + 1..]
    })
}

/// "35 lb", "22.5 kg", "40 lb of help".
pub fn load_text(tenths_lb: i32, units: Units) -> String {
    let pounds = f64::from(tenths_lb.abs()) / 10.0;
    let (value, unit) = match units {
        Units::Lb => (pounds, "lb"),
        Units::Kg => ((pounds * 0.453_592_37 * 10.0).round() / 10.0, "kg"),
    };
    let help = if tenths_lb < 0 { " of help" } else { "" };
    format!("{value} {unit}{help}")
}

fn list(amounts: impl IntoIterator<Item = u16>) -> String {
    let all: Vec<String> = amounts.into_iter().map(|n| n.to_string()).collect();
    all.join(", ")
}

/// The weights this place has for an exercise, as far as anyone said or lifted them.
fn weights(exercise: &Exercise, context: &SessionContext, history: &History) -> Weights {
    use ExerciseEquipment as Eq;
    let needs = |item| exercise.equipment.contains(&item);
    let facts = &context.facts;
    if needs(Eq::Barbell) || needs(Eq::EzBar) {
        // Else the smallest plates most places have, one on each side.
        let usual = if context.units == Units::Kg { 55 } else { 50 };
        Weights::Step(facts.bar_step.unwrap_or(usual))
    } else if needs(Eq::Dumbbells) {
        if facts.dumbbells.is_empty() {
            Weights::Stack
        } else {
            Weights::Exact(facts.dumbbells.clone())
        }
    } else if needs(Eq::CableStation) || needs(Eq::Machine) {
        Weights::Stack
    } else if needs(Eq::Kettlebell) {
        // Bells that were lifted are there, listed or not.
        let mut bells = history.kettlebells().to_vec();
        bells.extend(facts.kettlebells.iter().map(|bell| bell.load));
        bells.sort_unstable();
        bells.dedup();
        if bells.is_empty() {
            Weights::Unknown
        } else {
            Weights::Exact(bells)
        }
    } else if super::is_unloaded(exercise) || needs(Eq::PullUpBar) {
        Weights::None
    } else {
        Weights::Unknown
    }
}

/// Reps worth doing at a weight before only something harder helps. Past 15 on each side, or 12
/// slow ones (10 on each side), a set takes too long. Coaching practice inside the 5 to 30 of `progress`.
fn range(planned: &PlannedExercise, goal: PlanGoal, version: Version) -> RepRange {
    match planned.prescription {
        Prescription::Reps { low, high } => {
            if version == Version::Slow {
                let high = u16::from(high).min(if planned.per_side { 10 } else { 12 });
                return RepRange {
                    low: high.min(low.into()),
                    high,
                    most: high,
                    step: 1,
                };
            }
            let most = if goal == PlanGoal::Strength || planned.per_side {
                15
            } else {
                30
            };
            RepRange {
                low: low.into(),
                high: high.into(),
                most: most.max(high.into()),
                step: 1,
            }
        }
        Prescription::Seconds { low, high } => RepRange {
            low,
            high,
            most: high,
            step: 5,
        },
    }
}

/// The part of a log since the last break and in one version.
pub(super) fn since_break(log: &[Exposure], version: Version) -> Vec<Exposure> {
    let start = log
        .windows(2)
        .rposition(|pair| pair[1].at.duration_since(pair[0].at).as_hours() >= HABIT_DAYS * 24)
        .map_or(0, |at| at + 1);
    let log = log[start..].iter();
    log.filter(|exposure| exposure.version == version)
        .cloned()
        .collect()
}

/// Whether an exercise stopped getting better, done as it was last time.
pub(super) fn is_stalled(history: &History, id: &str) -> bool {
    let log = history.of(id);
    log.last()
        .is_some_and(|last| stalled(&since_break(log, last.version)))
}

/// Whether an exercise has nothing left to add: neither reps nor weight.
pub(super) fn is_outgrown(
    exercise: &Exercise,
    context: &SessionContext,
    history: &History,
) -> bool {
    let log = history.of(&exercise.id);
    let Some(last) = log.last() else {
        return false;
    };
    let planned = context.plan(exercise);
    let target = next_target(
        &since_break(log, last.version),
        range(&planned, context.goal, last.version),
        usize::from(planned.sets),
        &weights(exercise, context, history),
    );
    last.version != Version::Lowering && target.change == Move::Outgrown
}

/// Plans a pull-up as only its lowering part, for someone who can't do whole ones yet.
pub fn only_lower(planned: &mut PlannedExercise) {
    planned.version = Version::Lowering;
    planned.aim = Some(Aim {
        load_lb: None,
        step: None,
        amounts: vec![LOWERING.low; usize::from(planned.sets)],
    });
    planned.basis =
        "Step up to the top and take 3 to 5 seconds to lower. That builds up to a whole one."
            .to_owned();
}

/// Plans whole pull-ups again.
pub fn whole_reps(planned: &mut PlannedExercise) {
    planned.version = Version::Full;
    planned.aim = None;
    planned.basis = "Do as many whole ones as you can do well, in every set.".to_owned();
}

/// A first target from the most the owner said they do in a row: a couple of reps short of it, so
/// every set can be finished. Coaching practice.
fn first_from_answer(planned: &mut PlannedExercise, exercise: &Exercise, most: u16, sets: usize) {
    let pull_up = exercise.equipment.contains(&ExerciseEquipment::PullUpBar);
    if most == 0 && pull_up {
        only_lower(planned);
        return;
    }
    let high = match planned.prescription {
        Prescription::Reps { high, .. } => u16::from(high),
        Prescription::Seconds { high, .. } => high,
    };
    planned.aim = Some(Aim {
        load_lb: None,
        step: None,
        amounts: vec![(most * 7 / 10).clamp(1, high.max(20)); sets],
    });
    planned.basis = format!("You said {most} in a row, so stop short of that in every set.");
}

/// Fills in today's target and why. `slow` asks for the slower version.
pub(super) fn aim(
    planned: &mut PlannedExercise,
    exercise: &Exercise,
    context: &SessionContext,
    history: &History,
    slow: bool,
) -> Option<Change> {
    let units = context.units;
    let log = history.of(&exercise.id);
    let hold = matches!(planned.prescription, Prescription::Seconds { .. });
    let sets = usize::from(planned.sets);
    let Some(last) = log.last() else {
        let said = match exercise.id.as_str() {
            "pullups" | "chin-up" => context.facts.pull_ups,
            "pushups" => context.facts.push_ups,
            _ => None,
        };
        if let Some(most) = said {
            first_from_answer(planned, exercise, most, sets);
            return None;
        }
        planned.basis = if exercise.equipment.contains(&ExerciseEquipment::PullUpBar) {
            "New here: stop one or two short of your most. If you can't do one yet, choose \"Only lower\"."
        } else if hold {
            "New here: stop while your form still holds, and log it."
        } else if super::is_unloaded(exercise) {
            "New here: stop with one or two reps left, and log what you did."
        } else {
            "New here: start light and log it. The plan builds on what you lift."
        }
        .to_owned();
        return None;
    };
    let usual = range(planned, context.goal, last.version);
    let done = list(last.sets.iter().map(|set| set.reps));
    let unit = if hold { " s" } else { "" };
    let load_of = |load: Option<i32>| load.filter(|load| *load != 0);
    let last_load = load_of(last.sets.iter().filter_map(|set| set.load).max());
    let before = match last_load {
        Some(load) => format!("Last time {} × {done}{unit}.", load_text(load, units)),
        None => format!("Last time {done}{unit}."),
    };
    let fewest = last.sets.iter().map(|set| set.reps).min().unwrap_or(0);
    let most = last.sets.iter().map(|set| set.reps).max().unwrap_or(0);
    let set_aim = |planned: &mut PlannedExercise, load: Option<i32>, amounts: Vec<u16>| {
        planned.aim = Some(Aim {
            load_lb: load_of(load).map(|load| f64::from(load) / 10.0),
            step: None,
            amounts,
        });
    };

    // Only lowering: until every set has enough, then a whole one.
    if last.version == Version::Lowering && fewest < LOWERING.high {
        planned.version = Version::Lowering;
        let log = since_break(log, Version::Lowering);
        let target = next_target(&log, LOWERING, sets, &Weights::None);
        set_aim(planned, target.load, target.reps);
        planned.basis = format!(
            "{before} Take 3 to 5 seconds to lower. At {} in every set, try a whole one.",
            LOWERING.high
        );
        return None;
    }
    if last.version == Version::Lowering {
        planned.basis = format!("{before} Try whole ones today, as many as you can do well.");
        return None;
    }

    let gap = history.days_since(last.at);
    if gap >= HABIT_DAYS && !history.refused(&history.break_key()) {
        let share = if gap >= 2 * HABIT_DAYS { 80 } else { 90 };
        let have = weights(exercise, context, history);
        let loaded = last_load.filter(|load| *load > 0);
        let lighter = loaded.and_then(|load| have.at_most(load * share / 100));
        let down = loaded.is_some() && have == Weights::Stack;
        let amounts = if lighter.is_some() || down {
            vec![fewest.clamp(usual.low, usual.high); sets]
        } else {
            vec![(fewest * 2 / 3).max(1); sets]
        };
        set_aim(planned, lighter.or(last_load), amounts);
        if let Some(aim) = planned.aim.as_mut().filter(|_| down) {
            aim.step = Some(Step::Down);
        }
        planned.version = last.version;
        planned.basis = format!(
            "{before} That was {} weeks ago, so start lighter; it comes back fast.",
            gap / 7
        );
        return None;
    }

    if last.version == Version::Full && slow {
        planned.version = Version::Slow;
        set_aim(planned, last_load, vec![(fewest / 2).max(usual.low); sets]);
        planned.basis =
            format!("{before} Same again, but take 3 seconds to lower: fewer reps, just as hard.");
        return None;
    }
    planned.version = last.version;
    let log = since_break(log, last.version);
    let mut have = weights(exercise, context, history);
    let mut target = next_target(&log, usual, sets, &have);
    let mut change = None;
    let mut step = None;
    let offered = match target.change {
        Move::Heavier { from } => Some((
            ChangeKind::Heavier,
            ("heavier", "up"),
            from,
            format!("You did {done} last time."),
        )),
        Move::Lighter { from } => Some((
            ChangeKind::Lighter,
            ("lighter", "down"),
            from,
            format!("Two sessions in a row fell under {} reps.", usual.low),
        )),
        _ => None,
    };
    if let Some((kind, (verb, way), from, why)) = offered {
        let key = format!("{verb}:{}:{from}", exercise.id);
        let answer = history.decision(&key);
        if let Some(Decision::Instead { load_tenths_lb }) = answer {
            target.load = Some(load_tenths_lb);
        }
        let from_text = load_text(from, units);
        let text = match target.load {
            Some(to) => {
                let to = load_text(to, units);
                format!("{}: {from_text} → {to}. {why}", exercise.name)
            }
            None => format!(
                "{}: one weight {way} from {from_text}. {why}",
                exercise.name
            ),
        };
        change = Some(Change::new(history, key, kind, Some(&exercise.id), text));
        if answer == Some(Decision::Refused) {
            have = Weights::Exact(vec![from]);
            target = next_target(&log, usual, sets, &have);
        }
    }
    if target.load.is_none() {
        let (way, from) = match target.change {
            Move::Heavier { from } => (Some(Step::Up), Some(from)),
            Move::Lighter { from } => (Some(Step::Down), Some(from)),
            _ => (None, None),
        };
        step = way;
        target.load = from;
    }
    let beyond = target.reps.iter().any(|reps| *reps > usual.high);
    let next = match target.change {
        Move::Heavier { .. } => "Every set got there, so go heavier.".to_owned(),
        Move::Lighter { .. } => "Go one step lighter and build up again.".to_owned(),
        Move::Repeat if fewest >= usual.high => {
            "That was all you had, so own it once more before going heavier.".to_owned()
        }
        Move::Repeat => "A tough day happens: try the same again.".to_owned(),
        Move::Outgrown => "Nothing heavier is logged, so keep every rep clean.".to_owned(),
        Move::MoreReps if hold => "Hold a little longer.".to_owned(),
        Move::MoreReps if most <= 1 && matches!(have, Weights::None) => {
            "If whole ones are a fight, choose \"Only lower\" for a few weeks.".to_owned()
        }
        Move::MoreReps if beyond => {
            let next = last_load.and_then(|load| Some((load, target.next?)));
            match (next, last_load) {
                (Some((load, next)), _) => format!(
                    "{} is {}% more, so add reps first.",
                    load_text(next, units),
                    (next - load) * 100 / load.abs().max(1)
                ),
                (None, Some(_)) => format!(
                    "You haven't logged a heavier one, so keep adding reps, up to {}.",
                    usual.most
                ),
                (None, None) => format!("Keep adding reps, up to {}.", usual.most),
            }
        }
        Move::MoreReps | Move::StartLight => "Add a rep where you can.".to_owned(),
    };
    set_aim(planned, target.load, target.reps);
    if let Some(aim) = &mut planned.aim {
        aim.step = step;
    }
    planned.basis = format!("{before} {next}");
    change
}
