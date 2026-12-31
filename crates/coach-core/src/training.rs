//! Recommendation policy `training-context`: builds today's session from the plan
//! (`plan.rs`), the exercise library and what was logged. Same input, same session. Every rule
//! is a table, a data file or a documented ordering, and says what is evidence and what is
//! coaching practice.
//!
//! 1. **Place**: the requested location id, else the plan's default.
//! 2. **Candidates**: library entries in `WORKING_CATEGORIES` with a body-map area, whose
//!    equipment is all at the place (with the pair it needs, `gear`), not excluded by the owner,
//!    not loading an active `avoidLoading` limitation (`LIMITATION_RULES`), not needing a
//!    partner or specialty setup, and at or below the experience tier.
//! 3. **Split**: `split_for` the days a week, or the days really trained when those are fewer.
//! 4. **Day type**: today's focus, else the plan's, else the one trained longest ago. So a
//!    missed session comes next instead of piling up.
//! 5. **Session**: each day type has several (`slots`), taken in turn.
//! 6. **Exercises**: one per slot (`pick`). What was done there last time stays, so it can
//!    progress, until it stalls or has nothing left to add.
//! 7. **Sets**: `volume` says how many each muscle may still get, `budget` how many fit.
//! 8. **Targets**: `aim` works out load and reps from the log (`progress`). Nothing logged means
//!    no number.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::OnceLock;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::exercises::{
    Category, Exercise, ExerciseEquipment, Force, Level, Mechanic, MuscleArea, fold,
};
use crate::plan::{
    Ability, AbilityMove, DayType, ExercisePref, Experience, GearSizes, Limitation,
    LimitationRegion, Location, PlanGoal, SESSION_MINUTES, Severity, SplitMode, Target,
    TrainingPlan, Units,
};

mod ability;
pub mod aim;
pub mod basis;
pub mod budget;
pub mod gear;
pub mod generate;
pub mod history;
pub mod live;
pub mod pace;
mod pick;
pub mod progress;
pub mod rounds;
mod setup;
pub mod signals;
pub mod slots;
pub mod targets;
pub mod trend;
pub mod volume;

pub use ability::movement;
pub use generate::generate;

use aim::{Aim, Change};
use history::{Easier, History, Version};
use signals::Signals;
use slots::Slot;

pub const POLICY: &str = "training-context";
/// ACSM position stand, "Progression models in resistance training for healthy adults"
/// (Med Sci Sports Exerc 2009;41(3):687-708): goal rep ranges and rest intervals and local muscular
/// endurance loading (novice and intermediate 10–15 repetitions, advanced 10–25). The one of 2026
/// (<https://pmc.ncbi.nlm.nih.gov/articles/PMC12965823/>) puts 137 reviews together and finds that
/// rest between sets makes no consistent difference, so these are coaching practice now.
pub const ACSM_PROGRESSION: &str = "https://pubmed.ncbi.nlm.nih.gov/19204579/";
/// Simão et al., "Exercise order in resistance training" (Sports Med 2012;42(3):251-265): what
/// comes first gains the most strength, so the most important goes first, however large the muscle.
/// That the big movements are the most important is coaching practice.
pub const EXERCISE_ORDER_REVIEW: &str = "https://pubmed.ncbi.nlm.nih.gov/22292516/";
/// Schoenfeld et al., "Loading recommendations for muscle strength, hypertrophy, and local
/// endurance: A re-examination of the repetition continuum" (Sports 2021;9(2):32): heavy
/// loads are needed for maximal strength, while light loads taken close to failure still
/// build muscle and local endurance. Body mass is a fixed light load, hence `Unloaded`.
pub const REPETITION_CONTINUUM: &str = "https://pmc.ncbi.nlm.nih.gov/articles/PMC7927075/";
/// NSCA, "Foundations of Fitness Programming" (2015): in a strength phase the primary lifts
/// use high intensity and low reps while assistance exercises use hypertrophy variables,
/// 3 sets of 8–12 reps with 1 minute of rest.
pub const NSCA_FITNESS_PROGRAMMING: &str = "https://www.nsca.com/contentassets/8323553f698a466a98220b21d9eb9a65/foundationsoffitnessprogramming_201508.pdf";
/// Lee & McGill, "Effect of long-term isometric training on core/torso stiffness"
/// (J Strength Cond Res 2015;29(6):1515-1526): holding exercises stiffen the torso more than moving
/// ones do. Its abstract doesn't say how long they were held, so the length is coaching practice.
pub const ISOMETRIC_CORE_TRAINING: &str = "https://pubmed.ncbi.nlm.nih.gov/26010794/";

/// Pelland et al. 2026: weekly sets per muscle for growth and strength (`volume`).
pub const WEEKLY_SETS: &str = "https://pubmed.ncbi.nlm.nih.gov/41343037/";
/// Zhang et al. 2025: supersets (`budget`).
pub const SUPERSETS: &str = "https://pubmed.ncbi.nlm.nih.gov/39903375/";

pub const WINDOW_DAYS: i64 = 7;
/// The session length the onboarding pre-selects; used only when neither today nor the plan
/// gives one.
pub const DEFAULT_SESSION_MINUTES: u16 = 45;
pub const WORKING_CATEGORIES: [Category; 2] = [Category::Strength, Category::Powerlifting];

pub const ALL_AREAS: [MuscleArea; 17] = [
    MuscleArea::Chest,
    MuscleArea::UpperBack,
    MuscleArea::Trapezius,
    MuscleArea::FrontDeltoids,
    MuscleArea::BackDeltoids,
    MuscleArea::Biceps,
    MuscleArea::Triceps,
    MuscleArea::Forearm,
    MuscleArea::Abs,
    MuscleArea::Obliques,
    MuscleArea::LowerBack,
    MuscleArea::Gluteal,
    MuscleArea::Quadriceps,
    MuscleArea::Hamstring,
    MuscleArea::Adductor,
    MuscleArea::Abductors,
    MuscleArea::Calves,
];

// ---- Doses ----

/// Working-set target: reps for dynamic exercises, seconds for isometric holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Prescription {
    Reps { low: u8, high: u8 },
    Seconds { low: u16, high: u16 },
}

/// Which rule in `prescribe` set an exercise's dose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PrescriptionRule {
    /// A loaded primary pattern: the goal's reps and rest (`GOAL_RULES`).
    Primary,
    /// A loaded accessory or core exercise: `STRENGTH_ASSISTANCE` under a strength goal,
    /// otherwise the goal's reps with the short end of its rest.
    Assistance,
    /// A dynamic exercise moving only body mass: `ENDURANCE_REPS`, unless the goal's own range
    /// starts at or above it.
    Unloaded,
    /// An isometric hold (`Force::Static`): `ISOMETRIC_HOLD_SEC`.
    Isometric,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalRule {
    pub goal: PlanGoal,
    pub reps_low: u8,
    pub reps_high: u8,
    pub rest_low_sec: u16,
    pub rest_high_sec: u16,
}

/// Rep and rest brackets per goal (`ACSM_PROGRESSION`).
pub const GOAL_RULES: [GoalRule; 4] = [
    GoalRule {
        goal: PlanGoal::Strength,
        reps_low: 3,
        reps_high: 6,
        rest_low_sec: 150,
        rest_high_sec: 180,
    },
    GoalRule {
        goal: PlanGoal::MuscleGrowth,
        reps_low: 6,
        reps_high: 12,
        rest_low_sec: 90,
        rest_high_sec: 120,
    },
    GoalRule {
        goal: PlanGoal::General,
        reps_low: 8,
        reps_high: 15,
        rest_low_sec: 60,
        rest_high_sec: 90,
    },
    GoalRule {
        goal: PlanGoal::Endurance,
        reps_low: 12,
        reps_high: 20,
        rest_low_sec: 45,
        rest_high_sec: 60,
    },
];

pub fn goal_rule(goal: PlanGoal) -> GoalRule {
    GOAL_RULES
        .into_iter()
        .find(|rule| rule.goal == goal)
        .unwrap_or(GOAL_RULES[2])
}

/// Assistance exercises in a strength plan: 8–12 reps, 60 s rest (`NSCA_FITNESS_PROGRAMMING`).
pub const STRENGTH_ASSISTANCE: AssistanceRule = AssistanceRule {
    reps_low: 8,
    reps_high: 12,
    rest_sec: 60,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistanceRule {
    pub reps_low: u8,
    pub reps_high: u8,
    pub rest_sec: u16,
}

/// Local muscular endurance reps per experience tier (`ACSM_PROGRESSION`): novice and
/// intermediate 10–15, advanced 10–25. Used for body-mass-only exercises, whose load can't be
/// raised to a strength or hypertrophy rep range (`REPETITION_CONTINUUM`).
pub const ENDURANCE_REPS: [(Experience, u8, u8); 3] = [
    (Experience::Beginner, 10, 15),
    (Experience::Intermediate, 10, 15),
    (Experience::Advanced, 10, 25),
];

fn endurance_reps(experience: Experience) -> (u8, u8) {
    ENDURANCE_REPS
        .into_iter()
        .find(|(tier, _, _)| *tier == experience)
        .map_or((10, 15), |(_, low, high)| (low, high))
}

/// Reps for a loaded exercise that has to go easy on a body part. Lighter weights build muscle as
/// well when the sets are hard (`REPETITION_CONTINUUM`); that they are kinder to a sore joint is
/// coaching practice.
pub const LIGHTER_REPS: (u8, u8) = (12, 20);

/// Short holds (`ISOMETRIC_CORE_TRAINING`). Starting at 10 s and building up to 30 s is coaching
/// practice.
pub const ISOMETRIC_HOLD_SEC: (u16, u16) = (10, 30);

/// Equipment that adds load beyond body mass. An exercise using none of these (and no pull-up
/// bar) only moves body mass; benches, balls and foam rolls just support it. `Other` is
/// treated as loaded because it covers weight belts and plates as well as bars.
pub const LOAD_EQUIPMENT: [ExerciseEquipment; 10] = [
    ExerciseEquipment::Barbell,
    ExerciseEquipment::Dumbbells,
    ExerciseEquipment::Kettlebell,
    ExerciseEquipment::CableStation,
    ExerciseEquipment::Machine,
    ExerciseEquipment::Bands,
    ExerciseEquipment::EzBar,
    ExerciseEquipment::MedicineBall,
    ExerciseEquipment::PullUpBar,
    ExerciseEquipment::Other,
];

pub fn is_unloaded(exercise: &Exercise) -> bool {
    !exercise
        .equipment
        .iter()
        .any(|item| LOAD_EQUIPMENT.contains(item))
}

/// Whether a set of it says nothing without its weight. Bands have none that holds, and a pull-up
/// is done with the body.
pub fn takes_weight(exercise: &Exercise) -> bool {
    use ExerciseEquipment::*;
    let needs = |item| exercise.equipment.contains(&item);
    let any = [
        Barbell,
        Dumbbells,
        Kettlebell,
        CableStation,
        Machine,
        EzBar,
        PlasticBarbell,
        MedicineBall,
    ];
    any.into_iter().any(needs) && !needs(PullUpBar) && !needs(Bands)
}

/// Sets of an exercise added or swapped in by hand.
pub const USUAL_SETS: u8 = 3;

/// The dose rules, first match wins:
/// 1. `Isometric`: `Force::Static` → `ISOMETRIC_HOLD_SEC` per set, the endurance goal's
///    short rest.
/// 2. `Unloaded`: body mass only (`is_unloaded`) → `ENDURANCE_REPS` for the experience tier,
///    or the goal's range when it starts at or above that; the endurance goal's rest.
/// 3. `Assistance`: an accessory or core pattern → `STRENGTH_ASSISTANCE` under a strength
///    goal, otherwise the goal's reps and short rest.
/// 4. `Primary`: the goal's reps; compound lifts rest the long end, others the short end.
///
/// A plan's default rest replaces every rest above.
pub fn prescribe(
    exercise: &Exercise,
    pattern: MovementPattern,
    goal: PlanGoal,
    experience: Experience,
    default_rest_sec: Option<u16>,
) -> (Prescription, u16, PrescriptionRule) {
    let rule = goal_rule(goal);
    let endurance = goal_rule(PlanGoal::Endurance);
    let compound = exercise.mechanic == Some(Mechanic::Compound);
    let rest = |seconds: u16| default_rest_sec.unwrap_or(seconds);
    let by_mechanic = |rule: GoalRule| {
        if compound {
            rule.rest_high_sec
        } else {
            rule.rest_low_sec
        }
    };
    if exercise.force == Some(Force::Static) {
        return (
            Prescription::Seconds {
                low: ISOMETRIC_HOLD_SEC.0,
                high: ISOMETRIC_HOLD_SEC.1,
            },
            rest(endurance.rest_low_sec),
            PrescriptionRule::Isometric,
        );
    }
    if is_unloaded(exercise) {
        let (low, high) = endurance_reps(experience);
        let (low, high) = if rule.reps_low >= low {
            (rule.reps_low, rule.reps_high)
        } else {
            (low, high)
        };
        return (
            Prescription::Reps { low, high },
            rest(by_mechanic(endurance)),
            PrescriptionRule::Unloaded,
        );
    }
    if !pattern.is_primary() {
        let (low, high, seconds) = if goal == PlanGoal::Strength {
            (
                STRENGTH_ASSISTANCE.reps_low,
                STRENGTH_ASSISTANCE.reps_high,
                STRENGTH_ASSISTANCE.rest_sec,
            )
        } else {
            (rule.reps_low, rule.reps_high, rule.rest_low_sec)
        };
        return (
            Prescription::Reps { low, high },
            rest(seconds),
            PrescriptionRule::Assistance,
        );
    }
    (
        Prescription::Reps {
            low: rule.reps_low,
            high: rule.reps_high,
        },
        rest(by_mechanic(rule)),
        PrescriptionRule::Primary,
    )
}

// ---- Movement patterns ----

/// Foundational movement patterns, programmed before single-joint accessories
/// (`ACSM_PROGRESSION`, `EXERCISE_ORDER_REVIEW`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MovementPattern {
    Squat,
    Hinge,
    Lunge,
    HorizontalPush,
    VerticalPush,
    HorizontalPull,
    VerticalPull,
    Carry,
    Core,
    Accessory,
}

impl MovementPattern {
    pub fn is_primary(self) -> bool {
        !matches!(self, Self::Accessory | Self::Core)
    }

    fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "squat" => Self::Squat,
            "hinge" => Self::Hinge,
            "lunge" => Self::Lunge,
            "horizontalPush" => Self::HorizontalPush,
            "verticalPush" => Self::VerticalPush,
            "horizontalPull" => Self::HorizontalPull,
            "verticalPull" => Self::VerticalPull,
            "carry" => Self::Carry,
            "core" => Self::Core,
            "accessory" => Self::Accessory,
            _ => return None,
        })
    }
}

/// One row of the movement-pattern table: an exercise is in `pattern` when a primary area is
/// listed, the mechanic and force fit, and its name has an include phrase (when any are
/// listed) at a word start and no exclude phrase.
#[derive(Debug, Clone, Copy)]
pub struct PatternRule {
    pub pattern: MovementPattern,
    /// Empty means any area.
    pub areas: &'static [MuscleArea],
    pub require_compound: bool,
    pub forbid_force: Option<Force>,
    pub include_phrases: &'static [&'static str],
    pub exclude_phrases: &'static [&'static str],
}

/// Evaluated in order; the first matching row wins (so `Lunge` claims split squats before
/// `Squat` sees them). Anything unmatched is an `Accessory`.
pub const PATTERN_RULES: &[PatternRule] = &[
    PatternRule {
        pattern: MovementPattern::Carry,
        areas: &[],
        require_compound: false,
        forbid_force: None,
        include_phrases: &["carry", "farmer", "suitcase"],
        exclude_phrases: &[],
    },
    PatternRule {
        pattern: MovementPattern::Core,
        areas: &[MuscleArea::Abs, MuscleArea::Obliques],
        require_compound: false,
        forbid_force: None,
        include_phrases: &[],
        exclude_phrases: &[],
    },
    PatternRule {
        pattern: MovementPattern::Lunge,
        areas: &[MuscleArea::Quadriceps, MuscleArea::Gluteal],
        require_compound: false,
        forbid_force: None,
        include_phrases: &["lunge", "split squat", "step up"],
        exclude_phrases: &[],
    },
    PatternRule {
        pattern: MovementPattern::Squat,
        areas: &[MuscleArea::Quadriceps, MuscleArea::Gluteal],
        require_compound: true,
        forbid_force: Some(Force::Pull),
        include_phrases: &["squat", "leg press"],
        exclude_phrases: &["pistol", "one leg", "single leg", "jump", "jerk", "sissy"],
    },
    PatternRule {
        pattern: MovementPattern::Hinge,
        areas: &[
            MuscleArea::Hamstring,
            MuscleArea::Gluteal,
            MuscleArea::LowerBack,
        ],
        require_compound: false,
        forbid_force: None,
        include_phrases: &[
            "deadlift",
            "good morning",
            "hip thrust",
            "bridge",
            "pull through",
            "glute ham",
            "hyperextension",
            "back extension",
            "swing",
        ],
        exclude_phrases: &["clean", "snatch", "jerk", "single leg"],
    },
    PatternRule {
        pattern: MovementPattern::HorizontalPush,
        areas: &[MuscleArea::Chest],
        require_compound: true,
        forbid_force: Some(Force::Pull),
        include_phrases: &[
            "bench press",
            "chest press",
            "push up",
            "pushup",
            "floor press",
            "dumbbell press",
            "smith press",
            "neck press",
        ],
        exclude_phrases: &[],
    },
    PatternRule {
        pattern: MovementPattern::VerticalPush,
        areas: &[MuscleArea::FrontDeltoids],
        require_compound: true,
        forbid_force: Some(Force::Pull),
        include_phrases: &["press", "handstand"],
        exclude_phrases: &[
            "clean",
            "jerk",
            "snatch",
            "thruster",
            "jammer",
            "cuban",
            "bradford",
            "gravity",
            "iron cross",
            "pirate",
            "turkish",
        ],
    },
    PatternRule {
        pattern: MovementPattern::VerticalPull,
        areas: &[MuscleArea::UpperBack],
        require_compound: true,
        forbid_force: Some(Force::Push),
        include_phrases: &[
            "pull up",
            "pullup",
            "chin up",
            "chinup",
            "pulldown",
            "pull down",
        ],
        exclude_phrases: &[],
    },
    PatternRule {
        pattern: MovementPattern::HorizontalPull,
        areas: &[MuscleArea::UpperBack],
        require_compound: true,
        forbid_force: Some(Force::Push),
        include_phrases: &["row"],
        exclude_phrases: &["upright"],
    },
];

/// True when one of `phrases` starts at a word boundary in the folded name.
fn name_has_word(folded_name: &str, phrases: &[&str]) -> bool {
    let padded = format!(" {folded_name}");
    phrases
        .iter()
        .any(|phrase| padded.contains(&format!(" {phrase}")))
}

fn name_has_whole_phrase(folded_name: &str, phrases: &[&str]) -> bool {
    let padded = format!(" {folded_name} ");
    phrases
        .iter()
        .any(|phrase| padded.contains(&format!(" {phrase} ")))
}

pub fn classify_pattern(exercise: &Exercise) -> MovementPattern {
    let folded = fold(&exercise.name);
    PATTERN_RULES
        .iter()
        .find(|rule| {
            (rule.areas.is_empty()
                || exercise
                    .primary_areas
                    .iter()
                    .any(|area| rule.areas.contains(area)))
                && (!rule.require_compound || exercise.mechanic == Some(Mechanic::Compound))
                && rule
                    .forbid_force
                    .is_none_or(|forbidden| exercise.force != Some(forbidden))
                && (rule.include_phrases.is_empty() || name_has_word(&folded, rule.include_phrases))
                && !name_has_word(&folded, rule.exclude_phrases)
        })
        .map_or(MovementPattern::Accessory, |rule| rule.pattern)
}

// ---- Staples ----

/// One line of `data/staple-exercises.txt`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Staple {
    pub pattern: MovementPattern,
    pub exercise_id: &'static str,
    pub reason: &'static str,
}

const STAPLE_DATA: &str = include_str!("../data/staple-exercises.txt");

/// The curated staples in file order (earlier lines win within a slot). Panics on a
/// malformed line; a test parses the file.
pub fn staples() -> &'static [Staple] {
    static STAPLES: OnceLock<Vec<Staple>> = OnceLock::new();
    STAPLES.get_or_init(|| {
        STAPLE_DATA
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(|line| {
                let mut parts = line.splitn(3, '|').map(str::trim);
                let (Some(pattern), Some(id), Some(reason)) =
                    (parts.next(), parts.next(), parts.next())
                else {
                    panic!("staple line needs `pattern | id | why`: {line}");
                };
                Staple {
                    pattern: MovementPattern::parse(pattern)
                        .unwrap_or_else(|| panic!("unknown pattern in staple line: {line}")),
                    exercise_id: id,
                    reason,
                }
            })
            .collect()
    })
}

fn staple_ranks() -> &'static HashMap<&'static str, usize> {
    static RANKS: OnceLock<HashMap<&'static str, usize>> = OnceLock::new();
    RANKS.get_or_init(|| {
        staples()
            .iter()
            .enumerate()
            .map(|(rank, staple)| (staple.exercise_id, rank))
            .collect()
    })
}

// ---- Filters ----

/// Instruction phrases meaning another person applies resistance or holds the lifter.
/// Excluded unless the owner marks the exercise `prefer`.
pub const PARTNER_INSTRUCTION_PHRASES: &[&str] = &[
    "need a partner",
    "have a partner",
    "have your partner",
    "with your partner",
    "requires a partner",
    "best performed with a partner",
    "partner to apply",
    "partner should provide",
    "use a partner for this exercise",
    "a band, a partner",
];

/// Name phrases for specialty powerlifting setups (chains, boards, pins, reverse bands),
/// manual resistance and improvised or unstable props. Excluded unless marked `prefer`.
pub const SPECIAL_SETUP_NAME_PHRASES: &[&str] = &[
    "manual",
    "towel",
    "bosu",
    "balance board",
    "board press",
    "with chains",
    "with bands",
    "reverse band",
    "off pins",
    "pin presses",
    "plate movers",
    "no hyperextension bench",
    "rack delivery",
    "suspended",
];

pub fn needs_partner_or_special_setup(exercise: &Exercise) -> bool {
    if exercise.instructions.iter().any(|step| {
        let lower = step.to_ascii_lowercase();
        PARTNER_INSTRUCTION_PHRASES
            .iter()
            .any(|phrase| lower.contains(phrase))
    }) {
        return true;
    }
    let folded = fold(&exercise.name);
    if !name_has_whole_phrase(&folded, SPECIAL_SETUP_NAME_PHRASES) {
        return false;
    }
    // Pure band exercises ("Lateral Raise - With Bands") are ordinary band work, unlike
    // accommodating resistance on a barbell lift ("Squat with Bands").
    !(name_has_whole_phrase(&folded, &["with bands"])
        && exercise.equipment.len() == 1
        && exercise.equipment.contains(&ExerciseEquipment::Bands))
}

/// Done one side at a time, so its reps are for each side.
pub fn is_one_sided(exercise: &Exercise) -> bool {
    const ONE_SIDE: &[&str] = &[
        "one arm",
        "single arm",
        "single leg",
        "one leg",
        "one legged",
        "pistol",
        "side bridge",
        "kettlebell seated press",
        "kettlebell arnold press",
        "leg over floor press",
    ];
    classify_pattern(exercise) == MovementPattern::Lunge
        || name_has_word(&fold(&exercise.name), ONE_SIDE)
}

/// Unilateral and alternating versions rank behind bilateral ones among non-staples.
const UNILATERAL_PHRASES: &[&str] = &[
    "alternating",
    "alternate",
    "one arm",
    "single arm",
    "single leg",
    "one leg",
    "one legged",
];

/// Which exercises load a body region: any primary area listed, a name containing one of
/// the phrases at a word start ("squat" matches "Barbell Squats"), or a listed source muscle.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitationRule {
    pub region: LimitationRegion,
    pub areas: &'static [MuscleArea],
    pub name_phrases: &'static [&'static str],
    pub muscles: &'static [&'static str],
}

pub const LIMITATION_RULES: [LimitationRule; 6] = [
    LimitationRule {
        region: LimitationRegion::LowerBack,
        areas: &[MuscleArea::LowerBack],
        name_phrases: &[
            "deadlift",
            "good morning",
            "hyperextension",
            "back extension",
            "bent over",
            "barbell squat",
            "swing",
            "clean",
            "snatch",
            "thruster",
        ],
        muscles: &[],
    },
    LimitationRule {
        region: LimitationRegion::Shoulder,
        // Whatever works the chest loads it as well.
        areas: &[
            MuscleArea::FrontDeltoids,
            MuscleArea::BackDeltoids,
            MuscleArea::Chest,
        ],
        name_phrases: &[
            "overhead",
            "military press",
            "shoulder press",
            "push press",
            "upright",
            "dip",
            "handstand",
            "bench press",
            "push up",
            "pushup",
            // Hanging or pulling from overhead loads it at the end of its reach. Rows stay.
            "pullover",
            "pull up",
            "pullup",
            "chin up",
            "pulldown",
        ],
        muscles: &[],
    },
    LimitationRule {
        region: LimitationRegion::Knee,
        areas: &[MuscleArea::Quadriceps],
        name_phrases: &[
            "squat",
            "lunge",
            "leg press",
            "leg extension",
            "step up",
            "pistol",
            "jump",
        ],
        muscles: &[],
    },
    LimitationRule {
        region: LimitationRegion::WristElbow,
        areas: &[MuscleArea::Forearm, MuscleArea::Biceps, MuscleArea::Triceps],
        name_phrases: &["wrist", "push up", "pushup", "plank"],
        muscles: &[],
    },
    LimitationRule {
        region: LimitationRegion::HipAnkle,
        areas: &[
            MuscleArea::Gluteal,
            MuscleArea::Adductor,
            MuscleArea::Abductors,
            MuscleArea::Calves,
        ],
        name_phrases: &["lunge", "jump", "hop", "calf", "step up"],
        muscles: &[],
    },
    LimitationRule {
        region: LimitationRegion::Neck,
        areas: &[MuscleArea::Trapezius],
        name_phrases: &["neck", "shrug"],
        muscles: &["neck"],
    },
];

pub fn limitation_rule(region: LimitationRegion) -> &'static LimitationRule {
    LIMITATION_RULES
        .iter()
        .find(|rule| rule.region == region)
        .expect("every region has a rule")
}

pub fn loads_region(exercise: &Exercise, region: LimitationRegion) -> bool {
    let rule = limitation_rule(region);
    if exercise
        .primary_areas
        .iter()
        .any(|area| rule.areas.contains(area))
        || exercise
            .primary_muscles
            .iter()
            .any(|muscle| rule.muscles.iter().any(|m| muscle.eq_ignore_ascii_case(m)))
    {
        return true;
    }
    name_has_word(&fold(&exercise.name), rule.name_phrases)
}

fn region_label(region: LimitationRegion) -> &'static str {
    match region {
        LimitationRegion::LowerBack => "lower back",
        LimitationRegion::Shoulder => "shoulder",
        LimitationRegion::Knee => "knee",
        LimitationRegion::WristElbow => "wrist or elbow",
        LimitationRegion::HipAnkle => "hip or ankle",
        LimitationRegion::Neck => "neck",
    }
}

pub fn allowed_levels(experience: Experience) -> &'static [Level] {
    match experience {
        Experience::Beginner => &[Level::Beginner],
        Experience::Intermediate => &[Level::Beginner, Level::Intermediate],
        Experience::Advanced => &[Level::Beginner, Level::Intermediate, Level::Expert],
    }
}

// ---- Splits and slots ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Split {
    FullBody,
    UpperLower,
    PushPullLegs,
}

impl Split {
    pub fn day_types(self) -> &'static [DayType] {
        match self {
            Self::FullBody => &[DayType::FullBody],
            Self::UpperLower => &[DayType::Upper, DayType::Lower],
            Self::PushPullLegs => &[DayType::Push, DayType::Pull, DayType::Legs],
        }
    }
}

pub fn split_for(mode: SplitMode, days_per_week: Option<u8>) -> Split {
    match mode {
        SplitMode::FullBody => Split::FullBody,
        SplitMode::UpperLower => Split::UpperLower,
        SplitMode::PushPullLegs => Split::PushPullLegs,
        SplitMode::Automatic => match days_per_week {
            None | Some(0..=3) => Split::FullBody,
            // Every muscle on two days or more each week.
            Some(4 | 5) => Split::UpperLower,
            Some(_) => Split::PushPullLegs,
        },
    }
}

const UPPER: &[MuscleArea] = &[
    MuscleArea::Chest,
    MuscleArea::UpperBack,
    MuscleArea::Trapezius,
    MuscleArea::FrontDeltoids,
    MuscleArea::BackDeltoids,
    MuscleArea::Biceps,
    MuscleArea::Triceps,
    MuscleArea::Forearm,
];
const LOWER: &[MuscleArea] = &[
    MuscleArea::Quadriceps,
    MuscleArea::Hamstring,
    MuscleArea::Gluteal,
    MuscleArea::Calves,
    MuscleArea::Adductor,
    MuscleArea::Abductors,
    MuscleArea::LowerBack,
    MuscleArea::Abs,
    MuscleArea::Obliques,
];
const PUSH: &[MuscleArea] = &[
    MuscleArea::Chest,
    MuscleArea::FrontDeltoids,
    MuscleArea::Triceps,
];
const PULL: &[MuscleArea] = &[
    MuscleArea::UpperBack,
    MuscleArea::Trapezius,
    MuscleArea::BackDeltoids,
    MuscleArea::Biceps,
    MuscleArea::Forearm,
];

impl DayType {
    /// Muscle areas this day trains. An exercise fits the day when all its primary areas do.
    pub fn areas(self) -> &'static [MuscleArea] {
        match self {
            Self::FullBody => &ALL_AREAS,
            Self::Upper => UPPER,
            Self::Lower | Self::Legs => LOWER,
            Self::Push => PUSH,
            Self::Pull => PULL,
        }
    }

    /// The day's sessions, taken in turn.
    pub fn slots(self) -> &'static [&'static [Slot]] {
        match self {
            Self::FullBody => slots::FULL_BODY,
            Self::Upper => slots::UPPER_BODY,
            Self::Lower | Self::Legs => slots::LOWER_BODY,
            Self::Push => slots::PUSH_DAY,
            Self::Pull => slots::PULL_DAY,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::FullBody => "Full body",
            Self::Upper => "Upper body",
            Self::Lower => "Lower body",
            Self::Push => "Push",
            Self::Pull => "Pull",
            Self::Legs => "Legs",
        }
    }
}

// ---- Session context ----

/// What a generated session was planned with, so a pinned session can plan swapped or added
/// exercises the same way after the plan changes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionContext {
    pub goal: PlanGoal,
    pub experience: Experience,
    pub default_rest_sec: Option<u16>,
    /// Active limitations only.
    pub limitations: Vec<Limitation>,
    /// The place's equipment; body-only exercises are always available.
    pub equipment: BTreeSet<ExerciseEquipment>,
    /// The time zone it was started in ("America/New_York"), so its day stays the same after
    /// travelling. Workouts from before this was kept have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<String>,
    #[serde(default)]
    pub units: Units,
    /// The place's id. Workouts from before this and the rest was kept have none.
    #[serde(default)]
    pub place: Option<String>,
    /// What the owner said isn't at the place.
    #[serde(default)]
    pub without: BTreeSet<ExerciseEquipment>,
    /// What the place's gear weighs.
    #[serde(default)]
    pub sizes: GearSizes,
    #[serde(default)]
    pub ability: BTreeMap<AbilityMove, Ability>,
    #[serde(default)]
    pub targets: Vec<Target>,
    #[serde(default)]
    pub lose_fat: bool,
    /// As in the plan, whatever was chosen for one day.
    #[serde(default)]
    pub days_a_week: Option<u8>,
    #[serde(default)]
    pub usual_minutes: Option<u16>,
}

impl SessionContext {
    pub fn new(plan: &TrainingPlan, location: &Location, lose_fat: bool) -> Self {
        let limitations = plan.limitations.iter();
        Self {
            goal: plan.goal,
            experience: plan.experience.unwrap_or(Experience::Beginner),
            default_rest_sec: plan.default_rest_sec,
            limitations: limitations.filter(|one| one.active).cloned().collect(),
            equipment: location.equipment.clone(),
            zone: None,
            units: plan.units,
            place: Some(location.id.clone()),
            without: location.without.clone(),
            sizes: location.sizes.clone(),
            ability: plan.ability.clone(),
            targets: plan.targets.clone(),
            lose_fat,
            days_a_week: plan.days_per_week,
            usual_minutes: plan.session_minutes,
        }
    }

    /// Sessions without a better one before an exercise counts as stalled.
    fn patience(&self) -> usize {
        if self.lose_fat {
            2 * progress::STALL_SESSIONS
        } else {
            progress::STALL_SESSIONS
        }
    }

    /// Every piece of equipment the exercise needs is at the place.
    pub fn has_equipment(&self, exercise: &Exercise) -> bool {
        exercise.equipment.iter().all(|item| match item {
            ExerciseEquipment::BodyOnly => true,
            ExerciseEquipment::Bench if gear::a_chair_will_do(exercise) => {
                self.equipment.contains(item)
                    || self.equipment.contains(&ExerciseEquipment::SturdyChair)
            }
            item => self.equipment.contains(item),
        })
    }

    /// What the owner aims for on an exercise.
    pub fn target(&self, id: &str) -> Option<&Target> {
        self.targets.iter().find(|target| target.exercise_id == id)
    }

    fn lighter_regions(&self, exercise: &Exercise) -> Vec<LimitationRegion> {
        self.limitations
            .iter()
            .filter(|limitation| {
                limitation.active
                    && limitation.severity == Severity::Modify
                    && loads_region(exercise, limitation.region)
            })
            .map(|limitation| limitation.region)
            .collect()
    }

    /// Plans one exercise: pattern, dose and rest as `generate` would.
    pub fn plan(&self, exercise: &Exercise) -> PlannedExercise {
        self.plan_with_sets(exercise, USUAL_SETS)
    }

    /// Plans one with a target from what was logged of it.
    pub fn plan_from(&self, exercise: &Exercise, sets: u8, history: &History) -> PlannedExercise {
        let mut planned = self.plan_with_sets(exercise, sets);
        aim::aim(&mut planned, exercise, self, history, None);
        planned
    }

    pub fn plan_with_sets(&self, exercise: &Exercise, sets: u8) -> PlannedExercise {
        let pattern = classify_pattern(exercise);
        let (prescription, rest_sec, prescription_rule) = prescribe(
            exercise,
            pattern,
            self.goal,
            self.experience,
            self.default_rest_sec,
        );
        let lighter = self.lighter_regions(exercise);
        let has_weight = matches!(
            prescription_rule,
            PrescriptionRule::Primary | PrescriptionRule::Assistance
        ) && !exercise.equipment.contains(&ExerciseEquipment::PullUpBar);
        let prescription = match prescription {
            Prescription::Reps { low, high } if has_weight && !lighter.is_empty() => {
                Prescription::Reps {
                    low: low.max(LIGHTER_REPS.0),
                    high: high.max(LIGHTER_REPS.1),
                }
            }
            other => other,
        };
        PlannedExercise {
            exercise_id: exercise.id.clone(),
            name: exercise.name.clone(),
            primary_areas: exercise.primary_areas.clone(),
            mechanic: exercise.mechanic,
            pattern,
            sets,
            prescription,
            prescription_rule,
            rest_sec,
            lighter_load_note: (!lighter.is_empty()).then(|| {
                let regions: Vec<_> = lighter.into_iter().map(region_label).collect();
                let how = if has_weight {
                    "lighter, for more reps"
                } else {
                    "stop well short of your most"
                };
                format!(
                    "Easy on your {}: {how}. Swap it if it hurts.",
                    regions.join(" and ")
                )
            }),
            superset: None,
            per_side: is_one_sided(exercise),
            version: Version::Full,
            aim: None,
            until_hard: false,
            start_lb: None,
            basis: String::new(),
        }
    }
}

// ---- Generation ----

/// Single-session overrides; none of them change the saved plan.
#[derive(Debug, Clone, Default)]
pub struct Today<'a> {
    pub location: Option<&'a str>,
    pub minutes: Option<u16>,
    pub focus: Option<DayType>,
    /// The owner wants to lose fat beside the plan's goal.
    pub lose_fat: bool,
    pub signals: Signals,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Unavailable {
    /// No location requested and none marked default.
    NoLocation,
    UnknownLocation,
    InvalidMinutes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    Request,
    Plan,
    Split,
    Goal,
    Default,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ExclusionReason {
    /// Stretching, cardio, plyometrics, Olympic lifting or strongman.
    NotWorkingSets,
    NoBodyMapArea,
    Equipment,
    ExcludedByYou,
    Limitation,
    /// Needs a partner or a specialty setup (chains, boards, towels, unstable props).
    SpecialSetup,
    Experience,
    /// The lightest weight here was too heavy for a set worth doing (`aim::too_heavy`).
    TooHeavy,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratedWorkout {
    pub title: String,
    pub day_type: DayType,
    pub location_id: String,
    pub location_name: String,
    pub minutes: u16,
    pub include_warmup: bool,
    /// What the session should take, warm-up included.
    pub estimated_minutes: u16,
    /// Which of the day type's sessions this is.
    pub variant: u8,
    pub easier: Option<Easier>,
    pub exercises: Vec<PlannedExercise>,
    /// What is different because of the log, also after a no, and what the owner is asked or
    /// told once.
    pub changes: Vec<Change>,
    /// Muscles nothing here trains directly.
    pub gaps: Vec<Gap>,
    pub rationale: Rationale,
    /// Kept by pinned sessions; not part of the generated JSON.
    #[serde(skip)]
    pub context: SessionContext,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gap {
    pub area: MuscleArea,
    /// An exercise that still helps with it.
    pub helped_by: Option<String>,
    /// The one piece of gear that fills the most gaps, when it fills this one. Only when a big
    /// muscle is among them.
    pub added_by: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedExercise {
    pub exercise_id: String,
    pub name: String,
    pub primary_areas: Vec<MuscleArea>,
    pub mechanic: Option<Mechanic>,
    pub pattern: MovementPattern,
    pub sets: u8,
    pub prescription: Prescription,
    pub prescription_rule: PrescriptionRule,
    pub rest_sec: u16,
    #[serde(default)]
    pub lighter_load_note: Option<String>,
    /// Exercises with the same number are done back to back, and rest comes after the last of
    /// them.
    #[serde(default)]
    pub superset: Option<u8>,
    /// The reps are for each side.
    #[serde(default)]
    pub per_side: bool,
    #[serde(default)]
    pub version: Version,
    /// Missing until something was logged.
    #[serde(default)]
    pub aim: Option<Aim>,
    /// The number, or without one the set, goes on until one or two reps are left.
    #[serde(default)]
    pub until_hard: bool,
    /// What to begin with when no weight was ever logged: the lightest that is here.
    #[serde(default)]
    pub start_lb: Option<f64>,
    /// Why this target, in a sentence with its numbers.
    #[serde(default)]
    pub basis: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rationale {
    pub policy: &'static str,
    pub inputs: Inputs,
    pub split: Split,
    pub day_type_source: Source,
    pub day_types: Vec<DayTypeLoad>,
    pub area_sets: Vec<AreaSets>,
    pub candidates: usize,
    pub excluded: Vec<Exclusion>,
    pub goal_rule: GoalRule,
    pub rest_source: Source,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Inputs {
    pub goal: PlanGoal,
    pub experience: Option<Experience>,
    pub experience_used: Experience,
    pub days_per_week: Option<u8>,
    /// Fewer than planned when fewer were trained lately.
    pub days_used: u8,
    pub split_mode: SplitMode,
    pub location_source: Source,
    pub minutes_source: Source,
    pub window_days: i64,
    pub active_limitations: Vec<Limitation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DayTypeLoad {
    pub day_type: DayType,
    pub sets_in_window: u64,
    pub last_trained: Option<Timestamp>,
    pub candidates: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AreaSets {
    pub area: MuscleArea,
    pub sets: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Exclusion {
    pub reason: ExclusionReason,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<LimitationRegion>,
    pub count: usize,
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::history::PastSession;
    use super::progress::{DoneSet, Exposure};
    use super::*;
    use crate::exercises::TechniqueVideo;
    use crate::exercises::{ExerciseMedia, ExerciseSource, ImageMedia};
    use ExerciseEquipment as Eq;
    use MuscleArea as A;

    #[derive(Clone, Copy)]
    enum Media {
        Clip,
        Photos,
        Nothing,
    }

    fn ex(
        id: &str,
        areas: &[MuscleArea],
        equipment: &[ExerciseEquipment],
        level: Level,
        mechanic: Option<Mechanic>,
        media: Media,
    ) -> Exercise {
        let text = String::new;
        Exercise {
            id: id.to_owned(),
            name: id.replace('-', " "),
            aliases: Vec::new(),
            category: Category::Strength,
            force: None,
            level,
            mechanic,
            equipment: equipment.iter().copied().collect(),
            primary_muscles: Vec::new(),
            secondary_muscles: Vec::new(),
            primary_areas: areas.to_vec(),
            secondary_areas: Vec::new(),
            unmapped_muscles: Vec::new(),
            instructions: Vec::new(),
            media: match media {
                Media::Clip => vec![ExerciseMedia::Video3d(TechniqueVideo {
                    title: text(),
                    url: text(),
                    media_type: text(),
                    poster_url: text(),
                    credit: text(),
                    source_url: text(),
                    license: text(),
                    license_url: text(),
                    cues: Vec::new(),
                })],
                Media::Photos => vec![ExerciseMedia::Image(ImageMedia {
                    url: text(),
                    source_url: text(),
                    credit: text(),
                    license: text(),
                    license_url: text(),
                    shows: None,
                })],
                Media::Nothing => Vec::new(),
            },
            source: ExerciseSource {
                name: text(),
                source_id: text(),
                url: text(),
                license: text(),
                license_url: text(),
                attribution: text(),
            },
        }
    }

    const C: Option<Mechanic> = Some(Mechanic::Compound);
    const I: Option<Mechanic> = Some(Mechanic::Isolation);
    const B: Level = Level::Beginner;

    pub(super) fn library() -> Vec<Exercise> {
        let squat = ex(
            "barbell-squat",
            &[A::Quadriceps],
            &[Eq::Barbell, Eq::SquatRack],
            B,
            C,
            Media::Clip,
        );
        let mut stretch = ex(
            "quad-stretch",
            &[A::Quadriceps],
            &[Eq::BodyOnly],
            B,
            None,
            Media::Nothing,
        );
        stretch.category = Category::Stretching;
        vec![
            squat,
            stretch,
            ex(
                "goblet-squat",
                &[A::Quadriceps],
                &[Eq::Dumbbells],
                B,
                C,
                Media::Photos,
            ),
            ex(
                "bodyweight-squat",
                &[A::Quadriceps],
                &[Eq::BodyOnly],
                B,
                C,
                Media::Photos,
            ),
            ex(
                "leg-extensions",
                &[A::Quadriceps],
                &[Eq::Machine],
                B,
                I,
                Media::Photos,
            ),
            ex(
                "romanian-deadlift",
                &[A::Hamstring],
                &[Eq::Barbell],
                Level::Intermediate,
                C,
                Media::Photos,
            ),
            ex(
                "lying-leg-curls",
                &[A::Hamstring],
                &[Eq::Machine],
                B,
                I,
                Media::Photos,
            ),
            ex(
                "glute-bridge",
                &[A::Gluteal],
                &[Eq::BodyOnly],
                B,
                C,
                Media::Clip,
            ),
            ex("crunches", &[A::Abs], &[Eq::BodyOnly], B, I, Media::Photos),
            ex(
                "standing-calf-raises",
                &[A::Calves],
                &[Eq::Machine],
                B,
                I,
                Media::Photos,
            ),
            ex(
                "dumbbell-bench-press",
                &[A::Chest],
                &[Eq::Dumbbells, Eq::Bench],
                B,
                C,
                Media::Clip,
            ),
            ex("pushups", &[A::Chest], &[Eq::BodyOnly], B, C, Media::Photos),
            ex(
                "cable-crossover",
                &[A::Chest],
                &[Eq::CableStation],
                Level::Intermediate,
                I,
                Media::Photos,
            ),
            ex(
                "seated-cable-rows",
                &[A::UpperBack],
                &[Eq::CableStation],
                B,
                C,
                Media::Clip,
            ),
            ex(
                "pullups",
                &[A::UpperBack],
                &[Eq::PullUpBar],
                Level::Expert,
                C,
                Media::Photos,
            ),
            ex(
                "one-arm-dumbbell-row",
                &[A::UpperBack],
                &[Eq::Dumbbells, Eq::Bench],
                B,
                C,
                Media::Photos,
            ),
            ex(
                "dumbbell-shoulder-press",
                &[A::FrontDeltoids],
                &[Eq::Dumbbells],
                B,
                C,
                Media::Photos,
            ),
            ex(
                "face-pull",
                &[A::BackDeltoids],
                &[Eq::CableStation],
                B,
                I,
                Media::Photos,
            ),
            ex(
                "triceps-pushdown",
                &[A::Triceps],
                &[Eq::CableStation],
                B,
                I,
                Media::Photos,
            ),
            ex(
                "hammer-curls",
                &[A::Biceps],
                &[Eq::Dumbbells],
                B,
                I,
                Media::Photos,
            ),
            ex(
                "barbell-shrug",
                &[A::Trapezius],
                &[Eq::Barbell],
                B,
                I,
                Media::Nothing,
            ),
        ]
    }

    fn place(id: &str, default: bool, equipment: &[ExerciseEquipment]) -> Location {
        Location {
            id: id.into(),
            name: id[..1].to_uppercase() + &id[1..],
            is_default: default,
            equipment: equipment.iter().copied().collect(),
            without: Default::default(),
            sizes: Default::default(),
        }
    }

    fn gym() -> Location {
        place(
            "gym",
            true,
            &[
                Eq::Barbell,
                Eq::SquatRack,
                Eq::Dumbbells,
                Eq::Bench,
                Eq::CableStation,
                Eq::Machine,
                Eq::PullUpBar,
            ],
        )
    }

    fn plan() -> TrainingPlan {
        TrainingPlan {
            experience: Some(Experience::Advanced),
            locations: vec![gym(), place("home", false, &[])],
            ..TrainingPlan::default()
        }
    }

    fn at(day: &str) -> Timestamp {
        format!("2026-11-{day}T10:00:00Z").parse().unwrap()
    }

    /// Exercises with how many sets of 8 were done on a day, seen from the end of November.
    fn logged(entries: &[(&str, usize, &str)]) -> History {
        let log = entries.iter().map(|(id, sets, day)| {
            let set = DoneSet {
                reps: 8,
                load: None,
                rpe_tenths: None,
            };
            let done = Exposure {
                at: at(day),
                sets: vec![set; *sets],
                easier: false,
                version: Version::Full,
                place: None,
            };
            ((*id).to_owned(), vec![done])
        });
        History::new(&library(), at("30"), log, Vec::new(), BTreeMap::new())
    }

    fn run(plan: &TrainingPlan, history: &History, today: Today) -> GeneratedWorkout {
        generate(plan, &library(), history, &today).unwrap()
    }

    fn ids(workout: &GeneratedWorkout) -> Vec<&str> {
        workout
            .exercises
            .iter()
            .map(|e| e.exercise_id.as_str())
            .collect()
    }

    fn excluded(workout: &GeneratedWorkout, reason: ExclusionReason) -> usize {
        workout
            .rationale
            .excluded
            .iter()
            .filter(|e| e.reason == reason)
            .map(|e| e.count)
            .sum()
    }

    #[test]
    fn location_comes_from_the_request_or_the_default_and_minutes_are_checked() {
        let plan = plan();
        let empty = History::default();
        let gym = run(&plan, &empty, Today::default());
        assert_eq!(
            (
                gym.location_id.as_str(),
                gym.rationale.inputs.location_source
            ),
            ("gym", Source::Plan)
        );
        assert_eq!(gym.minutes, DEFAULT_SESSION_MINUTES);
        assert_eq!(gym.rationale.inputs.minutes_source, Source::Default);
        assert_eq!(gym.title, "Full body · Gym");

        let home = run(
            &plan,
            &empty,
            Today {
                location: Some("home"),
                ..Today::default()
            },
        );
        assert_eq!(home.title, "Full body · Home");
        assert_eq!(home.rationale.inputs.location_source, Source::Request);

        let library = library();
        let unknown = Today {
            location: Some("cabin"),
            ..Today::default()
        };
        assert_eq!(
            generate(&plan, &library, &empty, &unknown).unwrap_err(),
            Unavailable::UnknownLocation
        );
        let short = Today {
            minutes: Some(5),
            ..Today::default()
        };
        assert_eq!(
            generate(&plan, &library, &empty, &short).unwrap_err(),
            Unavailable::InvalidMinutes
        );
        let mut unset = plan.clone();
        unset
            .locations
            .iter_mut()
            .for_each(|l| l.is_default = false);
        assert_eq!(
            generate(&unset, &library, &empty, &Today::default()).unwrap_err(),
            Unavailable::NoLocation
        );
    }

    #[test]
    fn equipment_must_all_be_at_the_place_and_body_only_is_always_allowed() {
        let mut plan = plan();
        plan.locations[1].equipment.insert(Eq::Dumbbells);
        let home = run(
            &plan,
            &History::default(),
            Today {
                location: Some("home"),
                minutes: Some(90),
                ..Today::default()
            },
        );
        let picked = ids(&home);
        assert!(
            picked.contains(&"goblet-squat") && picked.contains(&"pushups"),
            "{picked:?}"
        );
        assert!(!picked.contains(&"barbell-squat"));
        // Dumbbell bench press also needs a bench.
        assert!(!picked.contains(&"dumbbell-bench-press"));
        // 13 entries need something missing; the stretch isn't working-set work.
        assert_eq!(excluded(&home, ExclusionReason::Equipment), 13);
        assert_eq!(excluded(&home, ExclusionReason::NotWorkingSets), 1);
        assert_eq!(home.rationale.candidates, 7);
    }

    #[test]
    fn experience_filters_by_library_level_and_unset_counts_as_beginner() {
        let mut plan = plan();
        let empty = History::default();
        let count = |plan: &TrainingPlan| {
            let workout = run(plan, &empty, Today::default());
            (
                workout.rationale.candidates,
                excluded(&workout, ExclusionReason::Experience),
            )
        };
        assert_eq!(count(&plan), (20, 0));
        plan.experience = Some(Experience::Intermediate);
        assert_eq!(count(&plan), (19, 1));
        plan.experience = Some(Experience::Beginner);
        assert_eq!(count(&plan), (17, 3));
        plan.experience = None;
        assert_eq!(count(&plan), (17, 3));
        let workout = run(&plan, &empty, Today::default());
        assert_eq!(
            workout.rationale.inputs.experience_used,
            Experience::Beginner
        );
        assert_eq!(workout.rationale.inputs.experience, None);
    }

    #[test]
    fn limitation_table_excludes_or_flags_and_inactive_ones_are_ignored() {
        let library = library();
        let find = |id: &str| library.iter().find(|e| e.id == id).unwrap();
        let loads = |id: &str, region| loads_region(find(id), region);
        assert!(loads("barbell-squat", LimitationRegion::Knee));
        assert!(loads("bodyweight-squat", LimitationRegion::Knee));
        assert!(!loads("lying-leg-curls", LimitationRegion::Knee));
        assert!(loads("romanian-deadlift", LimitationRegion::LowerBack));
        assert!(loads("pushups", LimitationRegion::WristElbow));
        assert!(!loads("lying-leg-curls", LimitationRegion::WristElbow));
        assert!(loads("dumbbell-shoulder-press", LimitationRegion::Shoulder));
        // Presses, push-ups and hanging load a shoulder too; rows don't.
        for id in ["dumbbell-bench-press", "pushups", "pullups"] {
            assert!(loads(id, LimitationRegion::Shoulder), "{id}");
        }
        assert!(!loads("one-arm-dumbbell-row", LimitationRegion::Shoulder));
        assert!(loads("barbell-shrug", LimitationRegion::Neck));
        assert!(loads("standing-calf-raises", LimitationRegion::HipAnkle));
        assert_eq!(LIMITATION_RULES.len(), 6);

        let mut plan = plan();
        plan.limitations = vec![
            Limitation {
                region: LimitationRegion::Knee,
                severity: Severity::AvoidLoading,
                active: true,
                note: None,
            },
            Limitation {
                region: LimitationRegion::Shoulder,
                severity: Severity::Modify,
                active: true,
                note: None,
            },
            Limitation {
                region: LimitationRegion::LowerBack,
                severity: Severity::AvoidLoading,
                active: false,
                note: None,
            },
        ];
        let workout = run(
            &plan,
            &History::default(),
            Today {
                minutes: Some(90),
                ..Today::default()
            },
        );
        let picked = ids(&workout);
        assert!(
            !picked
                .iter()
                .any(|id| id.contains("squat") || *id == "leg-extensions"),
            "{picked:?}"
        );
        // Only the active knee limitation excludes anything; the recovered lower back doesn't.
        let limited: Vec<_> = workout
            .rationale
            .excluded
            .iter()
            .filter(|e| e.reason == ExclusionReason::Limitation)
            .map(|e| (e.region, e.count))
            .collect();
        assert_eq!(limited, [(Some(LimitationRegion::Knee), 4)]);
        let press = workout
            .exercises
            .iter()
            .find(|e| e.exercise_id == "dumbbell-shoulder-press")
            .unwrap();
        assert_eq!(
            press.lighter_load_note.as_deref(),
            Some("Easy on your shoulder: lighter, for more reps. Swap it if it hurts.")
        );
        assert!(
            workout
                .exercises
                .iter()
                .find(|e| e.exercise_id == "dumbbell-bench-press")
                .is_none_or(|e| e.lighter_load_note.is_some())
        );
        assert_eq!(workout.rationale.inputs.active_limitations.len(), 2);
    }

    #[test]
    fn preferences_exclude_or_promote_exercises() {
        let mut plan = plan();
        plan.exercise_prefs
            .insert("barbell-squat".into(), ExercisePref::Exclude);
        plan.exercise_prefs
            .insert("bodyweight-squat".into(), ExercisePref::Prefer);
        let workout = run(&plan, &History::default(), Today::default());
        assert_eq!(ids(&workout)[0], "bodyweight-squat");
        assert_eq!(excluded(&workout, ExclusionReason::ExcludedByYou), 1);
    }

    #[test]
    fn automatic_split_follows_days_per_week() {
        use SplitMode::*;
        assert_eq!(split_for(Automatic, None), Split::FullBody);
        assert_eq!(split_for(Automatic, Some(1)), Split::FullBody);
        assert_eq!(split_for(Automatic, Some(3)), Split::FullBody);
        assert_eq!(split_for(Automatic, Some(4)), Split::UpperLower);
        assert_eq!(split_for(Automatic, Some(5)), Split::UpperLower);
        assert_eq!(split_for(Automatic, Some(6)), Split::PushPullLegs);
        assert_eq!(split_for(Automatic, Some(7)), Split::PushPullLegs);
        assert_eq!(split_for(UpperLower, Some(2)), Split::UpperLower);
        assert_eq!(split_for(FullBody, Some(6)), Split::FullBody);
        assert_eq!(split_for(PushPullLegs, None), Split::PushPullLegs);

        let mut plan = plan();
        plan.days_per_week = Some(4);
        let workout = run(&plan, &History::default(), Today::default());
        assert_eq!(workout.rationale.split, Split::UpperLower);
        // Nothing logged: split order decides.
        assert_eq!(workout.day_type, DayType::Upper);
        assert!(
            workout
                .exercises
                .iter()
                .all(|e| e.primary_areas.iter().all(|a| UPPER.contains(a)))
        );
    }

    #[test]
    fn the_day_trained_longest_ago_comes_next_unless_the_owner_chose() {
        let mut plan = plan();
        plan.days_per_week = Some(4);
        let history = logged(&[
            ("dumbbell-bench-press", 6, "28"),
            ("barbell-squat", 3, "29"),
        ]);
        let workout = run(&plan, &history, Today::default());
        assert_eq!(workout.day_type, DayType::Upper);
        assert_eq!(workout.rationale.day_type_source, Source::Split);
        let loads: Vec<_> = workout
            .rationale
            .day_types
            .iter()
            .map(|l| (l.day_type, l.sets_in_window))
            .collect();
        assert_eq!(loads, [(DayType::Upper, 6), (DayType::Lower, 3)]);
        let mut areas = workout.rationale.area_sets.iter();
        assert_eq!(areas.find(|a| a.area == A::Chest).unwrap().sets, 6);

        // Today's focus and the plan's standing focus win over history.
        let today = Today {
            focus: Some(DayType::Push),
            ..Today::default()
        };
        let pushed = run(&plan, &history, today);
        assert_eq!(
            (pushed.day_type, pushed.rationale.day_type_source),
            (DayType::Push, Source::Request)
        );
        plan.focus = Some(DayType::Lower);
        let pinned = run(&plan, &history, Today::default());
        assert_eq!(
            (pinned.day_type, pinned.rationale.day_type_source),
            (DayType::Lower, Source::Plan)
        );
    }

    #[test]
    fn explicit_splits_cycle_to_the_least_recently_trained_day() {
        let mut plan = plan();
        plan.split_mode = SplitMode::PushPullLegs;
        let empty = History::default();
        assert_eq!(run(&plan, &empty, Today::default()).day_type, DayType::Push);
        // Pull was trained longest ago even though it has the most sets.
        let history = logged(&[
            ("dumbbell-bench-press", 3, "29"),
            ("seated-cable-rows", 9, "25"),
            ("barbell-squat", 3, "27"),
        ]);
        assert_eq!(
            run(&plan, &history, Today::default()).day_type,
            DayType::Pull
        );
        let never_legs = logged(&[
            ("dumbbell-bench-press", 3, "29"),
            ("seated-cable-rows", 3, "28"),
        ]);
        assert_eq!(
            run(&plan, &never_legs, Today::default()).day_type,
            DayType::Legs
        );
    }

    #[test]
    fn each_rule_sets_the_dose_and_longer_sessions_hold_more() {
        use Prescription::Reps;
        let mut plan = plan();
        plan.goal = PlanGoal::Strength;
        plan.session_minutes = Some(90);
        let workout = run(&plan, &History::default(), Today::default());
        assert_eq!(workout.rationale.inputs.minutes_source, Source::Plan);
        let dose = |id: &str| {
            let one = workout.exercises.iter().find(|e| e.exercise_id == id);
            let one = one.unwrap_or_else(|| panic!("{id} in {:?}", ids(&workout)));
            (one.prescription, one.rest_sec, one.prescription_rule)
        };
        // Loaded primary lifts, and pull-ups: the strength row, compound rest at its long end.
        for id in ["barbell-squat", "dumbbell-bench-press", "pullups"] {
            let strength = (Reps { low: 3, high: 6 }, 180, PrescriptionRule::Primary);
            assert_eq!(dose(id), strength, "{id}");
        }
        // Assistance in a strength plan: NSCA's 8–12 with a minute's rest.
        let assistance = (Reps { low: 8, high: 12 }, 60, PrescriptionRule::Assistance);
        assert_eq!(dose("triceps-pushdown"), assistance);
        // Body mass only: ACSM's advanced endurance range, endurance rest.
        let unloaded = (Reps { low: 10, high: 25 }, 45, PrescriptionRule::Unloaded);
        assert_eq!(dose("crunches"), unloaded);

        let sets = |minutes| {
            let today = Today {
                minutes: Some(minutes),
                ..Today::default()
            };
            let workout = run(&plan, &History::default(), today);
            assert!(workout.estimated_minutes <= minutes, "{minutes}");
            let sets = workout.exercises.iter().map(|e| u32::from(e.sets));
            sets.sum::<u32>()
        };
        assert!(sets(20) < sets(45) && sets(45) < sets(90));

        plan.goal = PlanGoal::Endurance;
        plan.default_rest_sec = Some(75);
        let endurance = run(&plan, &History::default(), Today::default());
        for planned in &endurance.exercises {
            assert_eq!(planned.rest_sec, 75);
            // The endurance range starts above the unloaded floor, so every rule uses it.
            assert_eq!(planned.prescription, Reps { low: 12, high: 20 });
        }
        assert_eq!(endurance.rationale.rest_source, Source::Plan);
        assert_eq!(goal_rule(PlanGoal::MuscleGrowth).reps_high, 12);
        assert_eq!(goal_rule(PlanGoal::General).rest_high_sec, 90);
    }

    #[test]
    fn unloaded_exercises_use_the_endurance_range_unless_the_goal_starts_higher() {
        let pushups = ex("pushups", &[A::Chest], &[Eq::BodyOnly], B, C, Media::Photos);
        let incline = ex(
            "incline-push-up",
            &[A::Chest],
            &[Eq::Bench],
            B,
            C,
            Media::Photos,
        );
        assert!(is_unloaded(&pushups) && is_unloaded(&incline));
        assert!(!is_unloaded(&ex(
            "pullups",
            &[A::UpperBack],
            &[Eq::PullUpBar],
            B,
            C,
            Media::Photos
        )));
        let dose = |goal, experience| {
            let (prescription, rest, rule) = prescribe(
                &pushups,
                MovementPattern::HorizontalPush,
                goal,
                experience,
                None,
            );
            assert_eq!(rule, PrescriptionRule::Unloaded);
            (prescription, rest)
        };
        let reps = |low, high| Prescription::Reps { low, high };
        use Experience::*;
        use PlanGoal::*;
        assert_eq!(dose(Strength, Beginner), (reps(10, 15), 60));
        assert_eq!(dose(MuscleGrowth, Intermediate), (reps(10, 15), 60));
        assert_eq!(dose(General, Advanced), (reps(10, 25), 60));
        assert_eq!(dose(Endurance, Intermediate), (reps(12, 20), 60));
    }

    #[test]
    fn staples_outrank_niche_variants_in_every_slot() {
        let mut dips = ex(
            "bench-dips",
            &[A::Triceps],
            &[Eq::Bench],
            B,
            C,
            Media::Photos,
        );
        dips.force = Some(Force::Push);
        let pullover = ex(
            "bent-arm-barbell-pullover",
            &[A::UpperBack],
            &[Eq::Barbell],
            B,
            C,
            Media::Clip,
        );
        let flutter = ex(
            "flutter-kicks",
            &[A::Abs],
            &[Eq::BodyOnly],
            B,
            C,
            Media::Clip,
        );
        let mut extra = library();
        extra.extend([
            dips,
            pullover,
            flutter,
            ex(
                "wide-grip-lat-pulldown",
                &[A::UpperBack],
                &[Eq::CableStation],
                B,
                C,
                Media::Photos,
            ),
            ex("dead-bug", &[A::Abs], &[Eq::BodyOnly], B, C, Media::Photos),
        ]);
        let mut plan = plan();
        plan.goal = PlanGoal::MuscleGrowth;
        let upper = generate(
            &plan,
            &extra,
            &History::default(),
            &Today {
                minutes: Some(90),
                focus: Some(DayType::Upper),
                ..Today::default()
            },
        )
        .unwrap();
        let picked = ids(&upper);
        assert!(picked.contains(&"triceps-pushdown"), "{picked:?}");
        assert!(picked.contains(&"wide-grip-lat-pulldown"), "{picked:?}");
        assert!(!picked.contains(&"bench-dips") && !picked.contains(&"bent-arm-barbell-pullover"));

        // With nothing but body weight, the core slot takes a staple and doses it as
        // endurance work instead of the muscle-growth range.
        let lower = generate(
            &plan,
            &extra,
            &History::default(),
            &Today {
                location: Some("home"),
                minutes: Some(30),
                focus: Some(DayType::Lower),
                ..Today::default()
            },
        )
        .unwrap();
        let core = lower
            .exercises
            .iter()
            .find(|e| e.pattern == MovementPattern::Core)
            .unwrap();
        assert_eq!(core.exercise_id, "dead-bug");
        assert_eq!(core.prescription, Prescription::Reps { low: 10, high: 25 });
        assert!(!ids(&lower).contains(&"flutter-kicks"));
    }

    #[test]
    fn staples_parse_with_a_reason_each_and_no_repeats() {
        let staples = staples();
        assert!(staples.len() > 50);
        let mut seen = BTreeSet::new();
        for staple in staples {
            assert!(!staple.reason.is_empty(), "{}", staple.exercise_id);
            assert!(seen.insert(staple.exercise_id), "{}", staple.exercise_id);
            assert!(
                staple
                    .exercise_id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            );
        }
        for pattern in [
            MovementPattern::Squat,
            MovementPattern::Hinge,
            MovementPattern::Lunge,
            MovementPattern::HorizontalPush,
            MovementPattern::VerticalPush,
            MovementPattern::HorizontalPull,
            MovementPattern::VerticalPull,
            MovementPattern::Core,
            MovementPattern::Accessory,
        ] {
            assert!(staples.iter().any(|s| s.pattern == pattern), "{pattern:?}");
        }
    }

    #[test]
    fn ranking_prefers_staples_in_file_order_and_orders_accessories_then_core_last() {
        let plan = plan();
        let workout = run(
            &plan,
            &History::default(),
            Today {
                minutes: Some(90),
                ..Today::default()
            },
        );
        // Squat, horizontal push and vertical pull lead the first full-body session.
        assert_eq!(
            ids(&workout)[..4],
            [
                "barbell-squat",
                "dumbbell-bench-press",
                "pullups",
                "romanian-deadlift"
            ]
        );
        assert_eq!(
            workout.exercises.last().unwrap().pattern,
            MovementPattern::Core
        );
        let first_non_primary = workout
            .exercises
            .iter()
            .position(|e| !e.pattern.is_primary())
            .unwrap();
        assert!(
            workout.exercises[first_non_primary..]
                .iter()
                .all(|e| !e.pattern.is_primary())
        );

        // Excluding the first squat staple hands the slot to the next one at the place.
        let mut no_barbell = plan.clone();
        no_barbell
            .exercise_prefs
            .insert("barbell-squat".into(), ExercisePref::Exclude);
        let workout = run(
            &no_barbell,
            &History::default(),
            Today {
                minutes: Some(20),
                ..Today::default()
            },
        );
        assert_eq!(workout.exercises[0].exercise_id, "goblet-squat");
    }

    #[test]
    fn an_exercise_stays_so_it_can_progress_until_it_stalls() {
        let plan = TrainingPlan {
            split_mode: SplitMode::FullBody,
            days_per_week: Some(3),
            ..plan()
        };
        let squats = |days: &[&str]| {
            let done = |day: &&str| Exposure {
                at: at(day),
                sets: vec![
                    DoneSet {
                        reps: 8,
                        load: Some(1350),
                        rpe_tenths: None,
                    };
                    3
                ],
                easier: false,
                version: Version::Full,
                place: None,
            };
            let sessions = days.iter().map(|day| PastSession {
                at: at(day),
                day_type: DayType::FullBody,
                variant: 0,
                easier: None,
                exercises: vec!["barbell-squat".into()],
                passed_over: Vec::new(),
                context: None,
                took: None,
            });
            let log = days.iter().map(done).collect();
            History::new(
                &library(),
                at("30"),
                [("barbell-squat".to_owned(), log)],
                // The next one is the day's first session again.
                sessions
                    .chain([PastSession {
                        at: at("29"),
                        day_type: DayType::FullBody,
                        variant: 2,
                        easier: None,
                        exercises: Vec::new(),
                        passed_over: Vec::new(),
                        context: None,
                        took: None,
                    }])
                    .collect(),
                BTreeMap::new(),
            )
        };
        let once = run(&plan, &squats(&["20"]), Today::default());
        assert_eq!(once.exercises[0].exercise_id, "barbell-squat");
        assert!(once.exercises[0].basis.contains("135 lb × 8, 8, 8"));
        assert!(once.changes.is_empty());

        let stalled = run(
            &plan,
            &squats(&["16", "18", "20", "22", "24"]),
            Today::default(),
        );
        assert_eq!(stalled.exercises[0].exercise_id, "goblet-squat");
        assert_eq!(
            stalled.changes[0].text,
            "goblet squat instead of barbell squat: it hasn't improved in 4 sessions."
        );
    }

    #[test]
    fn core_prefers_loaded_work_and_holds_are_short_isometrics() {
        let mut plank = ex("plank", &[A::Abs], &[Eq::BodyOnly], B, I, Media::Photos);
        plank.force = Some(Force::Static);
        let cable_crunch = ex(
            "cable-crunch",
            &[A::Abs],
            &[Eq::CableStation],
            B,
            I,
            Media::Photos,
        );
        let crunches = ex("crunches", &[A::Abs], &[Eq::BodyOnly], B, I, Media::Clip);
        let squat = ex(
            "barbell-squat",
            &[A::Quadriceps],
            &[Eq::Barbell, Eq::SquatRack],
            B,
            C,
            Media::Clip,
        );

        let mut plan = plan();
        plan.goal = PlanGoal::Strength;
        let gym = generate(
            &plan,
            &[
                squat.clone(),
                plank.clone(),
                cable_crunch.clone(),
                crunches.clone(),
            ],
            &History::default(),
            &Today {
                minutes: Some(45),
                focus: Some(DayType::Lower),
                ..Today::default()
            },
        )
        .unwrap();
        let core = gym
            .exercises
            .iter()
            .find(|e| e.pattern == MovementPattern::Core)
            .unwrap();
        assert_eq!(core.exercise_id, "cable-crunch");
        assert_eq!(
            (core.prescription, core.rest_sec, core.prescription_rule),
            (
                Prescription::Reps { low: 8, high: 12 },
                60,
                PrescriptionRule::Assistance
            )
        );

        // At home the plank staple comes before crunches and is held, not counted.
        let home = Today {
            location: Some("home"),
            minutes: Some(10),
            focus: Some(DayType::Lower),
            ..Today::default()
        };
        let held = generate(
            &plan,
            &[plank.clone(), crunches.clone()],
            &History::default(),
            &home,
        )
        .unwrap();
        assert_eq!(held.exercises[0].exercise_id, "plank");
        assert_eq!(
            (
                held.exercises[0].prescription,
                held.exercises[0].rest_sec,
                held.exercises[0].prescription_rule
            ),
            (
                Prescription::Seconds { low: 10, high: 30 },
                45,
                PrescriptionRule::Isometric
            )
        );

        plan.goal = PlanGoal::Endurance;
        let counted = generate(&plan, &[crunches], &History::default(), &home).unwrap();
        assert_eq!(
            counted.exercises[0].prescription,
            Prescription::Reps { low: 12, high: 20 }
        );
    }

    #[test]
    fn a_session_context_plans_swaps_like_the_generator() {
        let mut plan = plan();
        plan.goal = PlanGoal::MuscleGrowth;
        plan.limitations = vec![Limitation {
            region: LimitationRegion::Shoulder,
            severity: Severity::Modify,
            active: true,
            note: None,
        }];
        let workout = run(&plan, &History::default(), Today::default());
        let library = library();
        for planned in &workout.exercises {
            let exercise = library
                .iter()
                .find(|e| e.id == planned.exercise_id)
                .unwrap();
            let swap = workout.context.plan(exercise);
            assert_eq!(swap.prescription, planned.prescription);
            assert_eq!(swap.lighter_load_note, planned.lighter_load_note);
        }
        let press = library
            .iter()
            .find(|e| e.id == "dumbbell-shoulder-press")
            .unwrap();
        assert!(workout.context.plan(press).lighter_load_note.is_some());
        assert!(workout.context.has_equipment(press));
        let home = run(
            &plan,
            &History::default(),
            Today {
                location: Some("home"),
                ..Today::default()
            },
        );
        assert!(!home.context.has_equipment(press));
        let pushups = library.iter().find(|e| e.id == "pushups").unwrap();
        assert!(home.context.has_equipment(pushups));
        let json = serde_json::to_value(&workout.context).unwrap();
        assert_eq!(json["goal"], "muscleGrowth");
        let back: SessionContext = serde_json::from_value(json).unwrap();
        assert_eq!(back, workout.context);
        assert!(
            serde_json::to_value(&workout)
                .unwrap()
                .get("context")
                .is_none()
        );
    }

    #[test]
    fn distinct_patterns_come_before_repeats_even_from_non_staples() {
        let lib = vec![
            ex(
                "dumbbell-bench-press",
                &[A::Chest],
                &[Eq::Dumbbells, Eq::Bench],
                B,
                C,
                Media::Clip,
            ),
            ex(
                "barbell-bench-press-medium-grip",
                &[A::Chest],
                &[Eq::Barbell, Eq::Bench],
                B,
                C,
                Media::Photos,
            ),
            ex(
                "arnold-dumbbell-press",
                &[A::FrontDeltoids],
                &[Eq::Dumbbells],
                B,
                C,
                Media::Photos,
            ),
            ex(
                "seated-cable-rows",
                &[A::UpperBack],
                &[Eq::CableStation],
                B,
                C,
                Media::Clip,
            ),
            ex(
                "wide-grip-lat-pulldown",
                &[A::UpperBack],
                &[Eq::CableStation],
                B,
                C,
                Media::Photos,
            ),
        ];
        let workout = generate(
            &plan(),
            &lib,
            &History::default(),
            &Today {
                minutes: Some(45),
                focus: Some(DayType::Upper),
                ..Today::default()
            },
        )
        .unwrap();
        // The non-staple overhead press covers the vertical push before the second bench
        // press repeats the horizontal push.
        assert_eq!(
            ids(&workout)[..4],
            [
                "dumbbell-bench-press",
                "seated-cable-rows",
                "arnold-dumbbell-press",
                "wide-grip-lat-pulldown"
            ]
        );
    }

    #[test]
    fn partner_and_special_setup_exercises_are_excluded_unless_preferred() {
        let mut partner = ex(
            "manual-hamstring",
            &[A::Hamstring],
            &[Eq::BodyOnly],
            B,
            I,
            Media::Photos,
        );
        partner.instructions = vec![
            "Lie prone on the floor while your partner holds your ankles and applies resistance."
                .into(),
        ];
        let chains = ex(
            "bench-press-with-chains",
            &[A::Chest],
            &[Eq::Barbell, Eq::Bench],
            B,
            C,
            Media::Photos,
        );
        let pure_bands = ex(
            "band-good-morning",
            &[A::Hamstring],
            &[Eq::Bands],
            B,
            C,
            Media::Photos,
        );
        let bench = ex(
            "barbell-bench-press",
            &[A::Chest],
            &[Eq::Barbell, Eq::Bench],
            B,
            C,
            Media::Photos,
        );

        assert!(needs_partner_or_special_setup(&partner));
        assert!(needs_partner_or_special_setup(&chains));
        assert!(!needs_partner_or_special_setup(&pure_bands));
        assert!(!needs_partner_or_special_setup(&bench));

        let mut plan = plan();
        let lib = vec![partner.clone(), chains.clone(), bench.clone()];
        let workout = generate(
            &plan,
            &lib,
            &History::default(),
            &Today {
                minutes: Some(45),
                ..Today::default()
            },
        )
        .unwrap();
        assert_eq!(ids(&workout), ["barbell-bench-press"]);
        assert_eq!(excluded(&workout, ExclusionReason::SpecialSetup), 2);

        // Explicitly preferring a specialty exercise opts back in.
        plan.exercise_prefs
            .insert("bench-press-with-chains".into(), ExercisePref::Prefer);
        let opted_in = generate(
            &plan,
            &lib,
            &History::default(),
            &Today {
                minutes: Some(45),
                ..Today::default()
            },
        )
        .unwrap();
        assert!(ids(&opted_in).contains(&"bench-press-with-chains"));
        assert_eq!(excluded(&opted_in, ExclusionReason::SpecialSetup), 1);
    }

    #[test]
    fn pattern_classifier_and_deduplication_avoid_duplicate_primary_patterns() {
        let mut overhead = ex(
            "barbell-shoulder-press",
            &[A::FrontDeltoids],
            &[Eq::Barbell],
            B,
            C,
            Media::Photos,
        );
        overhead.force = Some(Force::Push);
        let mut pulldown = ex(
            "wide-grip-lat-pulldown",
            &[A::UpperBack],
            &[Eq::CableStation],
            B,
            C,
            Media::Photos,
        );
        pulldown.force = Some(Force::Pull);
        let mut lunge = ex(
            "dumbbell-lunges",
            &[A::Quadriceps],
            &[Eq::Dumbbells],
            B,
            C,
            Media::Photos,
        );
        lunge.force = Some(Force::Push);
        assert_eq!(classify_pattern(&overhead), MovementPattern::VerticalPush);
        assert_eq!(classify_pattern(&pulldown), MovementPattern::VerticalPull);
        assert_eq!(classify_pattern(&lunge), MovementPattern::Lunge);

        // Given two bench presses, a vertical press, a row, and a pulldown on an Upper 45m (5 slots),
        // the generator covers all 4 distinct upper primary patterns before duplicating any pattern.
        let bench_a = ex(
            "barbell-bench-press",
            &[A::Chest],
            &[Eq::Barbell, Eq::Bench],
            B,
            C,
            Media::Photos,
        );
        let bench_b = ex(
            "dumbbell-bench-press",
            &[A::Chest],
            &[Eq::Dumbbells, Eq::Bench],
            B,
            C,
            Media::Clip,
        );
        let row = ex(
            "seated-cable-rows",
            &[A::UpperBack],
            &[Eq::CableStation],
            B,
            C,
            Media::Clip,
        );
        let curl = ex(
            "hammer-curls",
            &[A::Biceps],
            &[Eq::Dumbbells],
            B,
            I,
            Media::Photos,
        );
        let lib = vec![bench_a, bench_b, overhead, row, pulldown, curl];
        let workout = generate(
            &plan(),
            &lib,
            &History::default(),
            &Today {
                minutes: Some(45),
                focus: Some(DayType::Upper),
                ..Today::default()
            },
        )
        .unwrap();
        let primary_patterns: Vec<_> = workout
            .exercises
            .iter()
            .filter(|e| e.pattern.is_primary())
            .map(|e| e.pattern)
            .collect();
        let unique: BTreeSet<_> = primary_patterns.iter().copied().collect();
        assert_eq!(primary_patterns.len(), 4);
        assert_eq!(
            unique.len(),
            4,
            "no duplicate primary patterns: {primary_patterns:?}"
        );
    }

    #[test]
    fn output_is_deterministic_and_independent_of_library_order() {
        let mut plan = plan();
        plan.days_per_week = Some(5);
        let history = logged(&[("pushups", 4, "29"), ("hammer-curls", 2, "26")]);
        let today = Today {
            minutes: Some(60),
            ..Today::default()
        };
        let first =
            serde_json::to_string(&generate(&plan, &library(), &history, &today).unwrap()).unwrap();
        let mut reversed = library();
        reversed.reverse();
        let again =
            serde_json::to_string(&generate(&plan, &reversed, &history, &today).unwrap()).unwrap();
        assert_eq!(first, again);
        let json: serde_json::Value = serde_json::from_str(&first).unwrap();
        assert_eq!(json["rationale"]["policy"], "training-context");
        assert_eq!(json["dayType"], "lower");
        assert!(json["exercises"][0]["lighterLoadNote"].is_null());
        assert!(json["exercises"][0]["prescription"]["kind"].is_string());
        assert!(json["exercises"][0]["prescriptionRule"].is_string());
    }

    #[test]
    fn an_empty_place_still_returns_a_workout_with_no_exercises() {
        let mut plan = plan();
        plan.split_mode = SplitMode::PushPullLegs;
        plan.locations[1].equipment = BTreeSet::new();
        let library: Vec<_> = library()
            .into_iter()
            .filter(|e| !e.equipment.contains(&Eq::BodyOnly))
            .collect();
        let workout = generate(
            &plan,
            &library,
            &History::default(),
            &Today {
                location: Some("home"),
                ..Today::default()
            },
        )
        .unwrap();
        assert!(workout.exercises.is_empty());
        assert_eq!(workout.day_type, DayType::Push);
    }
}
