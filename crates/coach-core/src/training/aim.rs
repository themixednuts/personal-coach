//! Today's target for one exercise, with the sentence that explains it, and the changes the
//! owner can refuse.

use serde::{Deserialize, Serialize};

use super::ability::{self, Said};
use super::budget::PAIR_UP_TO_MINUTES;
use super::gear::{held, weights};
use super::history::{Decision, HABIT_DAYS, History, Version};
use super::progress::{
    Exposure, Move, RepRange, Room, Target, Weights, next_target, reps_at, stalled,
};
use super::{MovementPattern, PlannedExercise, Prescription, SessionContext};
use crate::exercises::{Exercise, ExerciseEquipment};
use crate::plan::{AbilityMove, Measure, PlanGoal, Units};

/// Easier to harder versions of a movement, for when there is no weight to add.
const LADDERS: &[&[&str]] = &[
    // One arm is no next step: it takes far more than a lot of push-ups with both.
    &["incline-push-up", "pushups", "decline-push-up"],
    &["band-assisted-pull-up", "pullups", "weighted-pull-ups"],
    &[
        "bodyweight-squat",
        "goblet-squat",
        TWO_BELL_SQUAT,
        "kettlebell-pistol-squat",
    ],
    &["butt-lift-bridge", "single-leg-glute-bridge"],
];
/// Harder than a goblet squat only when the pair weighs more than its one kettlebell.
pub(super) const TWO_BELL_SQUAT: &str = "front-squats-with-two-kettlebells";

/// Reps of only the lowering part, and how many of them in every set mean it's time to try a
/// whole pull-up. Coaching practice: no trial was found.
const LOWERING: RepRange = RepRange {
    low: 3,
    high: 5,
    most: 5,
    far: 5,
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
    /// The owner changed an answer, and the plan follows.
    Setup,
    EasierWeek,
    AfterBreak,
    FewerDays,
    /// Workouts take longer than planned, so less goes into one.
    Pace,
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

/// Reps to go on to when the next weight would allow only one or two. Still inside the 5 to 30 of
/// `progress`.
const FAR_REPS: u16 = 25;

/// Reps on each side in sessions up to so many minutes. More would push another movement out, and
/// in the shortest ones longer slow sets would too.
const SIDE_REPS: [(u16, u16); 2] = [(SHORTEST, 15), (PAIR_UP_TO_MINUTES, 20)];
const SHORTEST: u16 = 20;

/// Reps worth doing at a weight before only something harder helps, up to the 30 of `progress`.
/// Less for strength, for pull-ups, for slow ones, which take longer, and on each side when time
/// is short: all coaching practice. A target beyond that is worth doing as well.
fn range(planned: &PlannedExercise, exercise: &Exercise, context: &SessionContext) -> RepRange {
    let wanted = match context.target(&exercise.id).and_then(|one| one.measure) {
        Some(Measure::Reps { reps }) => reps,
        Some(Measure::Seconds { seconds }) => seconds,
        _ => 0,
    };
    match planned.prescription {
        Prescription::Reps { low, high } => {
            if planned.version == Version::Slow {
                let high = u16::from(high).min(if planned.per_side { 10 } else { 12 });
                let tight = context.usual_minutes.is_some_and(|all| all <= SHORTEST);
                let on_a_bar = exercise.equipment.contains(&ExerciseEquipment::PullUpBar);
                let (most, far) = if tight || on_a_bar {
                    (high, high)
                } else if planned.per_side {
                    (15, 15)
                } else {
                    (20, 30)
                };
                return RepRange {
                    low: high.min(low.into()),
                    high,
                    most,
                    far,
                    step: 1,
                };
            }
            let short = |all: u16| SIDE_REPS.into_iter().find(|(minutes, _)| all <= *minutes);
            let no_time = (context.usual_minutes)
                .and_then(short)
                .filter(|_| planned.per_side)
                .map(|(_, reps)| reps);
            let has = |item| exercise.equipment.contains(&item);
            let most = if has(ExerciseEquipment::Bands) {
                // Then a stronger band.
                high.into()
            } else if context.goal == PlanGoal::Strength && !super::is_unloaded(exercise) {
                // Heavy weights do more for strength, so a light one is outgrown sooner.
                12
            } else if context.goal == PlanGoal::Strength || has(ExerciseEquipment::PullUpBar) {
                15
            } else {
                no_time.unwrap_or(30)
            };
            let most = most.max(high.into()).max(wanted);
            RepRange {
                low: low.into(),
                high: high.into(),
                most,
                far: if no_time.is_some()
                    || has(ExerciseEquipment::PullUpBar)
                    || has(ExerciseEquipment::Bands)
                {
                    most
                } else {
                    most.max(FAR_REPS)
                },
                step: 1,
            }
        }
        Prescription::Seconds { low, high } => RepRange {
            low,
            high: high.max(wanted),
            most: high.max(wanted),
            far: high.max(wanted),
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

/// Whether an exercise stopped getting better, done as it was last time. While someone loses fat,
/// holding on is progress, so it takes twice as long.
pub(super) fn is_stalled(history: &History, exercise: &Exercise, context: &SessionContext) -> bool {
    let log = history.here(exercise, context.place.as_deref());
    log.last()
        .is_some_and(|last| stalled(&since_break(&log, last.version), context.patience()))
}

/// Whether an exercise has nothing left to add: neither reps nor weight. `harder` is the next
/// version of it here; when that takes nothing more than the body, the top of the range is enough.
pub(super) fn is_outgrown(
    exercise: &Exercise,
    context: &SessionContext,
    history: &History,
    harder: Option<&Exercise>,
) -> bool {
    let log = history.here(exercise, context.place.as_deref());
    let Some(last) = log.last().filter(|last| last.version != Version::Lowering) else {
        return false;
    };
    // Which band it was isn't logged, so there may always be a stronger one.
    let one_band = context.sizes.bands.len() == 1;
    let bands = exercise.equipment.contains(&ExerciseEquipment::Bands);
    if bands && !one_band && harder.is_none() {
        return false;
    }
    let mut planned = context.plan(exercise);
    planned.version = last.version;
    let mut range = range(&planned, exercise, context);
    let free = super::is_unloaded(exercise) && harder.is_some_and(super::is_unloaded);
    if free && context.target(&exercise.id).is_none() {
        range.most = range.high;
    }
    let have = weights(exercise, context, history);
    let since = since_break(&log, last.version);
    let target = next_target(&since, range, usize::from(planned.sets), &have);
    target.change == Move::Outgrown && heavier_to_try(exercise, last.version, &target).is_none()
}

/// The next weight when the slow reps are done as well, when it is too fast for slow ones, or when
/// the last sets were clearly easy: what the reps suggest is a guess, so then only trying tells.
fn heavier_to_try(exercise: &Exercise, version: Version, target: &Target) -> Option<i32> {
    match target.change {
        Move::Outgrown
            if version == Version::Slow || is_ballistic(exercise) || target.room.is_some() =>
        {
            target.next
        }
        _ if version != Version::Slow => None,
        Move::Heavier { .. } => target.load,
        _ => None,
    }
}

/// Whether what is here got too light for the goal: every set got all the reps worth doing
/// (`range`), and nothing heavier is here. One rule for any gear, the body alone too.
pub(super) fn is_too_light(
    exercise: &Exercise,
    context: &SessionContext,
    history: &History,
) -> bool {
    let log = history.here(exercise, context.place.as_deref());
    let have = weights(exercise, context, history);
    let load = |one: &Exposure| one.sets.iter().filter_map(|set| set.load).max();
    let Some(last) = log.last() else {
        return false;
    };
    if matches!(have, Weights::Stack | Weights::Step(_))
        || exercise.equipment.contains(&ExerciseEquipment::Bands)
        || have.above(load(last).unwrap_or(0)).is_some()
    {
        return false;
    }
    let most = range(&context.plan(exercise), exercise, context).most;
    let whole = log.iter().filter(|one| one.version == Version::Full);
    whole
        .filter(|one| load(one) == load(last) && !one.sets.is_empty())
        .any(|one| one.sets.iter().all(|set| set.reps >= most))
}

/// The next weight above a load at this place, when it is known.
pub(super) fn next_weight(
    exercise: &Exercise,
    context: &SessionContext,
    history: &History,
    load: i32,
) -> Option<i32> {
    weights(exercise, context, history).above(load)
}

/// The load that is too heavy for sets worth doing, with nothing lighter known here: twice in a
/// row not one set got to half the bottom of the range. Coaching practice.
pub(super) fn too_heavy(
    exercise: &Exercise,
    context: &SessionContext,
    history: &History,
) -> Option<i32> {
    /// Then it is worth another try.
    const LEFT_OUT_DAYS: i64 = 2 * HABIT_DAYS;
    let log = history.here(exercise, context.place.as_deref());
    let last = log.last()?;
    let load = last.sets.iter().filter_map(|set| set.load).max();
    let load = load.filter(|load| *load > 0)?;
    let have = weights(exercise, context, history);
    if have == Weights::Stack
        || have.below(load).is_some()
        || last.version != Version::Full
        || history.days_since(last.at) >= LEFT_OUT_DAYS
    {
        return None;
    }
    let enough = range(&context.plan(exercise), exercise, context).enough();
    // Over a break as well, so one more try is enough to know.
    let whole = log.iter().rev().filter(|one| one.version == Version::Full);
    let failed = whole
        .take(2)
        .filter(|one| one.sets.iter().all(|set| set.reps < enough))
        .count();
    (failed == 2).then_some(load)
}

/// Swings, cleans and the like are fast: they have no lowering to slow down.
pub(super) fn is_ballistic(exercise: &Exercise) -> bool {
    const FAST: [&str; 9] = [
        "swing",
        "clean",
        "snatch",
        "jerk",
        "jump",
        "throw",
        "slam",
        "thruster",
        "push press",
    ];
    super::name_has_word(&crate::exercises::fold(&exercise.name), &FAST)
}

/// Whether whole pull-ups are so few that lowering gives more work.
pub(super) fn few_pull_ups(exercise: &Exercise, history: &History) -> bool {
    ability::movement(&exercise.id) == Some(AbilityMove::PullUps)
        && history.of(&exercise.id).last().is_some_and(|last| {
            let most = last.sets.iter().map(|set| set.reps).max().unwrap_or(0);
            last.version == Version::Full
                && most <= ability::PULL_UPS_LOWERED
                // A band's help or a vest is another thing.
                && last.sets.iter().all(|set| set.load.unwrap_or(0) == 0)
        })
}

/// Whether the last session had reps to spare, so that slow ones can be fewer and still a full
/// set.
pub(super) fn can_go_slower(
    exercise: &Exercise,
    context: &SessionContext,
    history: &History,
) -> bool {
    let log = history.here(exercise, context.place.as_deref());
    let low = range(&context.plan(exercise), exercise, context).low;
    !is_ballistic(exercise)
        && log.last().is_some_and(|last| {
            last.version == Version::Full && last.sets.iter().all(|set| set.reps * 2 >= low * 3)
        })
}

/// Plans a pull-up or a push-up as only its lowering part, for someone who can't do whole ones
/// yet.
pub fn only_lower(planned: &mut PlannedExercise) {
    planned.version = Version::Lowering;
    planned.until_hard = false;
    planned.aim = Some(Aim {
        load_lb: None,
        step: None,
        amounts: vec![LOWERING.low; usize::from(planned.sets)],
    });
    planned.basis = if planned.pattern == MovementPattern::HorizontalPush {
        "Start at the top, take 3 to 5 seconds down, and get up on your knees. That builds up to a whole one."
    } else {
        "Step up to the top and take 3 to 5 seconds to lower. That builds up to a whole one."
    }
    .to_owned();
}

/// The first whole ones after lowering: nobody goes from none to a full set. Coaching practice.
const FIRST_WHOLE: Prescription = Prescription::Reps { low: 1, high: 5 };

/// Plans whole pull-ups again.
pub fn whole_reps(planned: &mut PlannedExercise) {
    planned.version = Version::Full;
    planned.prescription = FIRST_WHOLE;
    planned.until_hard = false;
    planned.aim = None;
    planned.basis = "Do as many whole ones as you can do well, in every set.".to_owned();
}

/// A first target from the most the owner said they do in a row: a couple of reps short of it, so
/// every set can be finished. Coaching practice.
fn first_from_answer(planned: &mut PlannedExercise, exercise: &Exercise, said: Said) {
    let you_said = format!("You said {}", said.text());
    let start = match exercise.id.as_str() {
        "incline-push-up" => Some("with your hands raised"),
        "decline-push-up" => Some("with your feet raised"),
        "band-assisted-pull-up" => Some("with a band's help"),
        "pullups" | "chin-up" | "pushups" => None,
        _ => Some("light"),
    };
    if let Some(start) = start {
        planned.until_hard = planned.lighter_load_note.is_none();
        planned.basis = format!("{you_said}, so start {start}. Log what you did.");
        return;
    }
    let few = match said.movement {
        AbilityMove::PullUps => ability::PULL_UPS_LOWERED,
        AbilityMove::PushUps => 0,
    };
    if said.reps <= few {
        only_lower(planned);
        planned.basis = format!("{you_said}, so only lower for now. {}", planned.basis);
        return;
    }
    let high = match planned.prescription {
        Prescription::Reps { high, .. } => u16::from(high),
        Prescription::Seconds { high, .. } => high,
    };
    planned.aim = Some(Aim {
        load_lb: None,
        step: None,
        amounts: vec![(said.reps * 7 / 10).clamp(1, high.max(20)); usize::from(planned.sets)],
    });
    planned.basis = format!("{you_said}, so stop short of that in every set.");
}

/// The first time, with nothing said about it either.
///
/// Where there is a choice of weights the owner's own feeling finds the right one in a set or two;
/// from the lightest one up it would take weeks. Where there is none, the reps are what they are:
/// a range would end the set of someone the weight is light for. Coaching practice.
fn first_time(
    planned: &mut PlannedExercise,
    exercise: &Exercise,
    have: &Weights,
    context: &SessionContext,
    history: &History,
) {
    let Prescription::Reps { high, .. } = planned.prescription else {
        planned.basis = "New here: stop while your form still holds, and log it.".to_owned();
        return;
    };
    let units = context.units;
    let careful = planned.lighter_load_note.is_some();
    let most = range(planned, exercise, context).most;
    let side = if planned.per_side { " a side" } else { "" };
    let lightest = match have {
        Weights::Exact(all) => all.first().copied(),
        _ => None,
    };
    if super::takes_weight(exercise) {
        if let Some(only) =
            lightest.filter(|_| *have == Weights::Exact(lightest.into_iter().collect()))
        {
            let text = load_text(only, units);
            planned.until_hard = !careful;
            planned.basis = if careful {
                format!(
                    "New here, with the one weight there is for it, {text}. Stop at {high}, or sooner when it gets hard."
                )
            } else if history.easy_at(exercise, only, high.into()) {
                format!(
                    "New here, with the one weight there is for it, {text}. Likely more than {high} reps; {most}{side} is enough."
                )
            } else {
                format!(
                    "New here, with the one weight there is for it, {text}. However many reps that is; {most}{side} is enough."
                )
            };
            return;
        }
        let bar = exercise.equipment.contains(&ExerciseEquipment::Barbell)
            || exercise.equipment.contains(&ExerciseEquipment::EzBar);
        let unsure = match lightest.map(|load| load_text(load, units)) {
            Some(lightest) if bar => format!("The bar alone is {lightest}."),
            Some(lightest) => format!("Not sure? Start with your lightest, {lightest}."),
            None => "Not sure? Start light.".to_owned(),
        };
        planned.basis = format!(
            "New here: take a weight you could lift about {} times, stop at {high}, and log it. {unsure}",
            high + 3
        );
        return;
    }
    planned.until_hard = !careful;
    planned.basis = if careful {
        format!("New here: up to {high} easy ones{side}, and log what you did.")
    } else if exercise.equipment.contains(&ExerciseEquipment::PullUpBar) {
        "New here. If you can't do one yet, choose \"Only lower\".".to_owned()
    } else if super::is_unloaded(exercise) {
        format!("New here: {most} reps{side} are enough. Log what you did.")
    } else {
        "New here: start with your lightest, and log what you did.".to_owned()
    };
}

/// The reps a set without a target likely takes, for the time it needs.
pub(super) fn first_reps(
    planned: &PlannedExercise,
    exercise: &Exercise,
    context: &SessionContext,
    history: &History,
) -> u16 {
    let high = match planned.prescription {
        Prescription::Reps { high, .. } => u16::from(high),
        Prescription::Seconds { low, .. } => return low,
    };
    let only = planned
        .start_lb
        .map(|pounds| (pounds * 10.0).round() as i32);
    if planned.until_hard && only.is_some_and(|load| history.easy_at(exercise, load, high)) {
        range(planned, exercise, context).most
    } else {
        high
    }
}

/// Fills in the target again after the place's weights, or what was logged with them, changed.
pub fn again(
    planned: &mut PlannedExercise,
    exercise: &Exercise,
    context: &SessionContext,
    history: &History,
) {
    planned.aim = None;
    planned.until_hard = false;
    aim(planned, exercise, context, history, None);
}

/// Fills in today's target and why. `version` asks for another way to do it than last time.
pub(super) fn aim(
    planned: &mut PlannedExercise,
    exercise: &Exercise,
    context: &SessionContext,
    history: &History,
    version: Option<Version>,
) -> Option<Change> {
    let change = aim_from_log(planned, exercise, context, history, version);
    planned.start_lb = if planned.aim.is_none() && super::takes_weight(exercise) {
        only_weight(exercise, context, history).map(|load| f64::from(load) / 10.0)
    } else {
        None
    };
    change
}

/// The weight here, when there is just one.
fn only_weight(exercise: &Exercise, context: &SessionContext, history: &History) -> Option<i32> {
    match weights(exercise, context, history) {
        Weights::Exact(all) if all.len() == 1 => all.first().copied(),
        _ => None,
    }
}

fn aim_from_log(
    planned: &mut PlannedExercise,
    exercise: &Exercise,
    context: &SessionContext,
    history: &History,
    version: Option<Version>,
) -> Option<Change> {
    let units = context.units;
    let log = history.here(exercise, context.place.as_deref());
    let hold = matches!(planned.prescription, Prescription::Seconds { .. });
    let sets = usize::from(planned.sets);
    let mut have = weights(exercise, context, history);
    if let Some(said) = context.said(&exercise.id, history) {
        first_from_answer(planned, exercise, said);
        return None;
    }
    let Some(last) = log.last() else {
        // Lowered pull-ups mean lowered chin-ups.
        let sister = match exercise.id.as_str() {
            "chin-up" => "pullups",
            "pullups" => "chin-up",
            _ => "",
        };
        let lowered = history.of(sister).last();
        if lowered.is_some_and(|last| last.version == Version::Lowering) {
            only_lower(planned);
        } else {
            first_time(planned, exercise, &have, context, history);
        }
        return None;
    };
    planned.version = last.version;
    let usual = range(planned, exercise, context);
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
        let log = since_break(&log, Version::Lowering);
        let target = next_target(&log, LOWERING, sets, &Weights::None);
        set_aim(planned, target.load, target.reps);
        planned.basis = format!(
            "{before} Take 3 to 5 seconds to lower. At {} in every set, try a whole one.",
            LOWERING.high
        );
        return None;
    }
    if last.version == Version::Lowering {
        planned.version = Version::Full;
        planned.prescription = FIRST_WHOLE;
        planned.basis = format!("{before} Try whole ones today, as many as you can do well.");
        return None;
    }

    let gap = history.days_since(last.at);
    // Done with a weight that isn't here, as at another place.
    if let Some(load) = last_load
        && let Some(here) = have.instead_of(load)
    {
        let reps = reps_at(load, fewest, here).clamp(1, usual.most);
        let reps = if gap >= HABIT_DAYS {
            (reps * 2 / 3).max(1)
        } else {
            reps
        };
        set_aim(planned, Some(here), vec![reps; sets]);
        // The number is a guess, and a light weight may give many more.
        planned.until_hard =
            here < load && reps < usual.most && !hold && planned.lighter_load_note.is_none();
        planned.basis = format!(
            "{before} The nearest here is {}, so {} reps with that.",
            load_text(here, units),
            if here < load { "more" } else { "fewer" }
        );
        return None;
    }
    if gap >= HABIT_DAYS && !history.refused(&history.break_key()) {
        let share = if gap >= 2 * HABIT_DAYS { 80 } else { 90 };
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
        planned.basis = format!(
            "{before} That was {} weeks ago, so start lighter; it comes back fast.",
            gap / 7
        );
        return None;
    }

    // A body part to go easy on: at once down to a weight that takes more reps.
    if planned.lighter_load_note.is_some()
        && let Some(load) = last_load.filter(|load| *load > 0)
        && fewest < usual.low
    {
        let wanted = i32::from(usual.low) + 30;
        let lighter = have.at_most(load * (30 + i32::from(fewest)) / wanted);
        let step = (have == Weights::Stack).then_some(Step::Down);
        if lighter.is_some_and(|lighter| lighter < load) || step.is_some() {
            set_aim(planned, lighter.or(Some(load)), vec![usual.low; sets]);
            if let Some(aim) = &mut planned.aim {
                aim.step = step;
            }
            planned.basis = format!("{before} Go lighter for {} reps or more.", usual.low);
        } else {
            set_aim(planned, Some(load), vec![fewest; sets]);
            planned.basis =
                format!("{before} Nothing lighter is here, so stay at this and stop early.");
        }
        return None;
    }

    if version == Some(Version::Lowering) {
        only_lower(planned);
        planned.basis = format!("{before} {}", planned.basis);
        return None;
    }
    if last.version == Version::Full && version == Some(Version::Slow) {
        planned.version = Version::Slow;
        set_aim(planned, last_load, vec![(fewest / 2).max(usual.low); sets]);
        planned.until_hard = planned.lighter_load_note.is_none();
        planned.basis =
            format!("{before} Same again, but take 3 seconds to lower: fewer reps, just as hard.");
        return None;
    }
    let log = since_break(&log, last.version);
    let mut target = next_target(&log, usual, sets, &have);
    let mut change = None;
    let mut step = None;
    let mut stays = None;
    let slow_ones = if last.version == Version::Slow {
        " slow ones"
    } else {
        ""
    };
    let try_out = heavier_to_try(exercise, last.version, &target);
    let whole = PlannedExercise {
        version: Version::Full,
        ..planned.clone()
    };
    let good_ones = match target.change {
        Move::Heavier { .. } => target.reps.first().copied().unwrap_or(0),
        _ => 0,
    }
    .max(range(&whole, exercise, context).enough());
    if let Some(heavier) = try_out {
        target = Target {
            change: Move::Heavier {
                from: last_load.unwrap_or(0),
            },
            room: None,
            load: Some(heavier),
            reps: vec![good_ones; sets],
            next: None,
        };
    }
    let offered = match target.change {
        Move::Heavier { from } => Some((
            ChangeKind::Heavier,
            ("heavier", "up"),
            from,
            format!("You did {done}{slow_ones} last time."),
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
            if from > 0 && load_tenths_lb > 0 {
                let reps = reps_at(from, fewest, load_tenths_lb).clamp(1, usual.most);
                target.reps = vec![reps; sets];
            }
        }
        let from_text = load_text(from, units);
        let text = match target.load {
            Some(to) if from == 0 => {
                let how = held(exercise).map_or_else(String::new, |how| format!(", held {how}"));
                let to = load_text(to, units);
                format!("{}: add {to}{how}. {why}", exercise.name)
            }
            Some(0) => format!("{}: without the added weight. {why}", exercise.name),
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
            stays = Some(if from > 0 {
                format!("You chose to stay at {from_text}, so this is about the reps.")
            } else {
                "You chose to add no weight, so this is about the reps.".to_owned()
            });
            have = if from > 0 {
                Weights::Exact(vec![from])
            } else {
                Weights::None
            };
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
    if try_out.is_some() && stays.is_none() {
        planned.version = Version::Full;
    }
    let beyond = target.reps.iter().any(|reps| *reps > usual.high);
    let more = |reps: &[u16]| reps.first().map_or(0, |to| to.saturating_sub(fewest));
    let next = match target.change {
        Move::Heavier { .. } if try_out.is_some() => format!(
            "That's strong enough to try more weight: {good_ones} good ones a set, or more if you can."
        ),
        // How much more the next one is isn't known, so neither is how many reps it takes.
        Move::Heavier { .. } if step.is_some() => format!(
            "Every set got there, so go heavier: {} good ones a set, or more if you can.",
            target.reps.first().copied().unwrap_or(1)
        ),
        Move::Heavier { .. } => "Every set got there, so go heavier.".to_owned(),
        Move::Lighter { from } => match target.load.filter(|to| *to > 0 && from * 4 > *to * 5) {
            Some(to) => format!(
                "Go back to {} and build up again. Something in between would help.",
                load_text(to, units)
            ),
            None => "Go one step lighter and build up again.".to_owned(),
        },
        Move::Repeat if fewest >= usual.high => {
            "That was all you had, so own it once more before going heavier.".to_owned()
        }
        Move::Repeat => "A tough day happens: try the same again.".to_owned(),
        Move::Outgrown if exercise.equipment.contains(&ExerciseEquipment::Bands) => {
            "Every set got there, so take a stronger band if you have one.".to_owned()
        }
        Move::Outgrown => match target.next {
            Some(next) => format!(
                "{} is still too heavy for a full set, so keep every rep clean.",
                load_text(next, units)
            ),
            None if hold => "That's as long as is worth holding, so keep it steady.".to_owned(),
            None if super::is_unloaded(exercise) => {
                "Nothing harder is here, so keep every rep clean.".to_owned()
            }
            None => "Nothing heavier is known here, so keep every rep clean.".to_owned(),
        },
        Move::MoreReps if hold => "Hold a little longer.".to_owned(),
        Move::MoreReps if target.room.is_some() && more(&target.reps) > 1 => {
            let more = more(&target.reps);
            match target.room {
                Some(Room::Said(left)) => {
                    format!("You had about {left} left, so do {more} more.")
                }
                _ => format!("All sets the same, so there was more in you: {more} more."),
            }
        }
        Move::MoreReps if most <= 1 && ability::movement(&exercise.id).is_some() => {
            "If whole ones are a fight, choose \"Only lower\" for a few weeks.".to_owned()
        }
        Move::MoreReps if beyond => {
            // On top of the body the share isn't known.
            let next = last_load.and_then(|load| Some((load, target.next?)));
            match (next, last_load) {
                (Some((load, next)), _) => format!(
                    "{} is {}% more, so add reps first.",
                    load_text(next, units),
                    (next - load) * 100 / load.abs().max(1)
                ),
                (None, Some(_)) => format!(
                    "Nothing heavier is known here, so keep adding reps, up to {}.",
                    usual.most
                ),
                (None, None) => match target.next {
                    Some(next) => format!(
                        "Adding {} is a big jump, so add reps first.",
                        load_text(next, units)
                    ),
                    None => format!("Keep adding reps, up to {}.", usual.most),
                },
            }
        }
        Move::MoreReps | Move::StartLight => "Add a rep where you can.".to_owned(),
    };
    set_aim(planned, target.load, target.reps);
    if let Some(aim) = &mut planned.aim {
        aim.step = step;
    }
    planned.basis = format!("{before} {}", stays.unwrap_or(next));
    if let Some(how) = held(exercise).filter(|_| target.load.is_some_and(|load| load > 0)) {
        planned.basis = format!("{} Hold the weight {how}.", planned.basis);
    }
    // Light sets only work when they get hard.
    let light = beyond || planned.version == Version::Slow || super::is_unloaded(exercise);
    planned.until_hard = light && !hold && planned.lighter_load_note.is_none();
    change
}
