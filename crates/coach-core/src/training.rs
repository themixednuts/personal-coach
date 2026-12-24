//! Recommendation policy `training-context`: builds today's session from the plan
//! (`plan.rs`), the exercise library and logged sets. Every rule is a table, a data file or a
//! documented ordering below, and every number traces to a source in `EVIDENCE`. Set counts
//! are observations of logged sets, not estimates of readiness, recovery or effective volume,
//! and the policy never sets loads.
//!
//! 1. **Place**: the requested location id, else the plan's default.
//! 2. **Candidates**: library entries in `WORKING_CATEGORIES` with a body-map area, whose
//!    equipment (ignoring `bodyOnly`) is all checked at the place, not excluded by the
//!    owner, not loading an active `avoidLoading` limitation (`LIMITATION_RULES`), not
//!    needing a partner or specialty setup (`needs_partner_or_special_setup`, unless marked
//!    `prefer`), and at or below the experience tier (`allowed_levels`; no experience yet
//!    counts as beginner). Each rejected entry is counted once, under the first failing rule.
//! 3. **Split**: `split_for` (automatic: up to 3 days or unset → full body, 4 → upper/lower,
//!    5 or more → push/pull/legs).
//! 4. **Day type**: today's focus, else the plan's standing focus, else among the split's
//!    day types that have candidates: automatic mode takes the fewest logged sets in the
//!    last `WINDOW_DAYS` days, then the least recently trained, then split order; explicit
//!    modes take the least recently trained, then split order.
//! 5. **Patterns**: `classify_pattern` puts every candidate in one `MovementPattern` from its
//!    library metadata (primary areas, mechanic, force) and the movement word in its name
//!    (`PATTERN_RULES`).
//! 6. **Picks**: `DayType::slots` pairs target areas with a target pattern; the
//!    `VOLUME_TABLE` row for the session minutes (today's, else the plan's, else
//!    `DEFAULT_SESSION_MINUTES`) sets how many exercises. Four passes, each a round over the
//!    slots repeated until nothing more fits:
//!    1. staples (`staples`, curated in `data/staple-exercises.txt`) and preferred
//!       exercises, each primary pattern at most once;
//!    2. any candidate whose pattern is exactly the slot's, each primary pattern at most once;
//!    3. staples and preferred exercises, repeating a pattern;
//!    4. any remaining candidate.
//!
//!    So a session repeats a pattern only when the slot count needs it, and a non-staple only
//!    fills a slot no staple can. Within a slot, `slot_rank_key` decides.
//! 7. **Order**: primary multi-joint patterns first, then accessories, then core
//!    (`EXERCISE_ORDER_REVIEW`).
//! 8. **Dose**: `prescribe` picks one `PrescriptionRule` per exercise; sets come from the
//!    volume row.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::OnceLock;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::exercises::{
    Category, Exercise, ExerciseEquipment, Force, Level, Mechanic, MediaKind, MuscleArea, fold,
};
use crate::plan::{
    DayType, ExercisePref, Experience, Limitation, LimitationRegion, PlanGoal, SESSION_MINUTES,
    Severity, SplitMode, TrainingPlan,
};

pub const POLICY: &str = "training-context";
/// ACSM position stand, "Progression models in resistance training for healthy adults"
/// (Med Sci Sports Exerc 2009;41(3):687–708): goal rep ranges and rest intervals,
/// multi-joint before single-joint order, and local muscular endurance loading (novice and
/// intermediate 10–15 repetitions, advanced 10–25).
pub const ACSM_PROGRESSION: &str = "https://pubmed.ncbi.nlm.nih.gov/19204579/";
/// Simão et al., "Exercise order in resistance training" (Sports Med 2012;42(3):251–265):
/// large-muscle multi-joint exercises before single-joint and trunk exercises.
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
/// (J Strength Cond Res 2015;29(6):1515–1526): plank, side bridge and bird dog trained as
/// repeated holds of at most 10 seconds.
pub const ISOMETRIC_CORE_TRAINING: &str = "https://pubmed.ncbi.nlm.nih.gov/26010794/";

pub const EVIDENCE: [&str; 7] = [
    "https://pmc.ncbi.nlm.nih.gov/articles/PMC12965823/",
    "https://bjsm.bmj.com/content/57/18/1211",
    ACSM_PROGRESSION,
    EXERCISE_ORDER_REVIEW,
    REPETITION_CONTINUUM,
    NSCA_FITNESS_PROGRAMMING,
    ISOMETRIC_CORE_TRAINING,
];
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

/// One isometric hold, at most 10 s; endurance grows with more holds, not longer ones
/// (`ISOMETRIC_CORE_TRAINING`).
pub const ISOMETRIC_HOLD_SEC: u16 = 10;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VolumeRow {
    pub from_minutes: u16,
    pub exercises: u8,
    pub compound_sets: u8,
    pub other_sets: u8,
}

/// Session budget: the last row whose `from_minutes` is at or below the session length.
pub const VOLUME_TABLE: [VolumeRow; 7] = [
    VolumeRow {
        from_minutes: 10,
        exercises: 2,
        compound_sets: 2,
        other_sets: 2,
    },
    VolumeRow {
        from_minutes: 20,
        exercises: 3,
        compound_sets: 3,
        other_sets: 2,
    },
    VolumeRow {
        from_minutes: 30,
        exercises: 4,
        compound_sets: 3,
        other_sets: 3,
    },
    VolumeRow {
        from_minutes: 45,
        exercises: 5,
        compound_sets: 3,
        other_sets: 3,
    },
    VolumeRow {
        from_minutes: 60,
        exercises: 6,
        compound_sets: 3,
        other_sets: 3,
    },
    VolumeRow {
        from_minutes: 75,
        exercises: 7,
        compound_sets: 3,
        other_sets: 3,
    },
    VolumeRow {
        from_minutes: 90,
        exercises: 8,
        compound_sets: 4,
        other_sets: 3,
    },
];

pub fn volume_row(minutes: u16) -> VolumeRow {
    VOLUME_TABLE
        .into_iter()
        .rev()
        .find(|row| row.from_minutes <= minutes)
        .unwrap_or(VOLUME_TABLE[0])
}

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
                low: ISOMETRIC_HOLD_SEC,
                high: ISOMETRIC_HOLD_SEC,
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
        ],
        muscles: &[],
    },
    LimitationRule {
        region: LimitationRegion::Shoulder,
        areas: &[MuscleArea::FrontDeltoids, MuscleArea::BackDeltoids],
        name_phrases: &[
            "overhead",
            "military press",
            "shoulder press",
            "push press",
            "upright",
            "dip",
            "handstand",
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
            Some(4) => Split::UpperLower,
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

/// One pick: an exercise training any of `areas`, ideally of `pattern`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub areas: &'static [MuscleArea],
    pub pattern: MovementPattern,
}

const fn slot(areas: &'static [MuscleArea], pattern: MovementPattern) -> Slot {
    Slot { areas, pattern }
}

const CORE_AREAS: &[MuscleArea] = &[MuscleArea::Abs, MuscleArea::Obliques];
const HINGE_AREAS: &[MuscleArea] = &[
    MuscleArea::Hamstring,
    MuscleArea::Gluteal,
    MuscleArea::LowerBack,
];
const LEG_AREAS: &[MuscleArea] = &[MuscleArea::Quadriceps, MuscleArea::Gluteal];

const FULL_BODY_SLOTS: &[Slot] = &[
    slot(&[MuscleArea::Quadriceps], MovementPattern::Squat),
    slot(&[MuscleArea::Chest], MovementPattern::HorizontalPush),
    slot(&[MuscleArea::UpperBack], MovementPattern::HorizontalPull),
    slot(HINGE_AREAS, MovementPattern::Hinge),
    slot(&[MuscleArea::FrontDeltoids], MovementPattern::VerticalPush),
    slot(CORE_AREAS, MovementPattern::Core),
    slot(&[MuscleArea::UpperBack], MovementPattern::VerticalPull),
    slot(LEG_AREAS, MovementPattern::Lunge),
    slot(&[MuscleArea::Triceps], MovementPattern::Accessory),
    slot(&[MuscleArea::Biceps], MovementPattern::Accessory),
];

const UPPER_SLOTS: &[Slot] = &[
    slot(&[MuscleArea::Chest], MovementPattern::HorizontalPush),
    slot(&[MuscleArea::UpperBack], MovementPattern::HorizontalPull),
    slot(&[MuscleArea::FrontDeltoids], MovementPattern::VerticalPush),
    slot(&[MuscleArea::UpperBack], MovementPattern::VerticalPull),
    slot(&[MuscleArea::Triceps], MovementPattern::Accessory),
    slot(&[MuscleArea::Biceps], MovementPattern::Accessory),
    slot(&[MuscleArea::BackDeltoids], MovementPattern::Accessory),
    slot(&[MuscleArea::Chest], MovementPattern::Accessory),
];

const LOWER_SLOTS: &[Slot] = &[
    slot(&[MuscleArea::Quadriceps], MovementPattern::Squat),
    slot(HINGE_AREAS, MovementPattern::Hinge),
    slot(LEG_AREAS, MovementPattern::Lunge),
    slot(CORE_AREAS, MovementPattern::Core),
    slot(&[MuscleArea::Calves], MovementPattern::Accessory),
    slot(
        &[MuscleArea::Hamstring, MuscleArea::Gluteal],
        MovementPattern::Accessory,
    ),
    slot(&[MuscleArea::Quadriceps], MovementPattern::Accessory),
    slot(
        &[MuscleArea::Adductor, MuscleArea::Abductors],
        MovementPattern::Accessory,
    ),
];

const PUSH_SLOTS: &[Slot] = &[
    slot(&[MuscleArea::Chest], MovementPattern::HorizontalPush),
    slot(&[MuscleArea::FrontDeltoids], MovementPattern::VerticalPush),
    slot(&[MuscleArea::Triceps], MovementPattern::Accessory),
    slot(&[MuscleArea::FrontDeltoids], MovementPattern::Accessory),
    slot(&[MuscleArea::Chest], MovementPattern::Accessory),
    slot(&[MuscleArea::Triceps], MovementPattern::Accessory),
];

const PULL_SLOTS: &[Slot] = &[
    slot(&[MuscleArea::UpperBack], MovementPattern::VerticalPull),
    slot(&[MuscleArea::UpperBack], MovementPattern::HorizontalPull),
    slot(&[MuscleArea::BackDeltoids], MovementPattern::Accessory),
    slot(&[MuscleArea::Biceps], MovementPattern::Accessory),
    slot(&[MuscleArea::Trapezius], MovementPattern::Accessory),
    slot(&[MuscleArea::Biceps], MovementPattern::Accessory),
    slot(&[MuscleArea::Forearm], MovementPattern::Accessory),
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

    /// Pick order.
    pub fn slots(self) -> &'static [Slot] {
        match self {
            Self::FullBody => FULL_BODY_SLOTS,
            Self::Upper => UPPER_SLOTS,
            Self::Lower | Self::Legs => LOWER_SLOTS,
            Self::Push => PUSH_SLOTS,
            Self::Pull => PULL_SLOTS,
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

// ---- History ----

/// Logged sets for one library exercise.
#[derive(Debug, Clone)]
pub struct LoggedSets {
    pub exercise_id: String,
    pub sets_in_window: u64,
    pub last_performed: Option<Timestamp>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExerciseHistory {
    pub sets_in_window: u64,
    pub last_performed: Option<Timestamp>,
}

/// Merges logged rows per library exercise; rows for ids missing from the library are dropped.
pub fn resolve_history(
    library: &[Exercise],
    rows: &[LoggedSets],
) -> BTreeMap<String, ExerciseHistory> {
    let known: HashSet<&str> = library
        .iter()
        .map(|exercise| exercise.id.as_str())
        .collect();
    let mut history: BTreeMap<String, ExerciseHistory> = BTreeMap::new();
    for row in rows {
        if known.contains(row.exercise_id.as_str()) {
            let entry = history.entry(row.exercise_id.clone()).or_default();
            entry.sets_in_window = entry.sets_in_window.saturating_add(row.sets_in_window);
            entry.last_performed = entry.last_performed.max(row.last_performed);
        }
    }
    history
}

// ---- Session context ----

/// What a generated session was planned with, so a pinned session can plan swapped or added
/// exercises the same way after the plan changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionContext {
    pub goal: PlanGoal,
    pub experience: Experience,
    pub default_rest_sec: Option<u16>,
    pub volume: VolumeRow,
    /// Active limitations only.
    pub limitations: Vec<Limitation>,
    /// The place's equipment; body-only exercises are always available.
    pub equipment: BTreeSet<ExerciseEquipment>,
    /// The time zone it was started in ("America/New_York"), so its day stays the same after
    /// travelling. Workouts from before this was kept have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<String>,
}

impl SessionContext {
    /// Every piece of equipment the exercise needs is at the place.
    pub fn has_equipment(&self, exercise: &Exercise) -> bool {
        exercise
            .equipment
            .iter()
            .all(|item| *item == ExerciseEquipment::BodyOnly || self.equipment.contains(item))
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

    /// Plans one exercise: pattern, dose and sets as `generate` would.
    pub fn plan(&self, exercise: &Exercise) -> PlannedExercise {
        let pattern = classify_pattern(exercise);
        let sets = if exercise.mechanic == Some(Mechanic::Compound) && pattern.is_primary() {
            self.volume.compound_sets
        } else {
            self.volume.other_sets
        };
        self.plan_with_sets(exercise, sets)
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
                format!(
                    "Use a lighter load you can control ({}).",
                    regions.join(", ")
                )
            }),
            superset: None,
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
    pub exercises: Vec<PlannedExercise>,
    pub rationale: Rationale,
    /// Kept by pinned sessions; not part of the generated JSON.
    #[serde(skip)]
    pub context: SessionContext,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lighter_load_note: Option<String>,
    /// Exercises with the same number are done back to back, and rest comes after the last of
    /// them. The owner pairs them; nothing here does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub superset: Option<u8>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rationale {
    pub policy: &'static str,
    pub evidence: &'static [&'static str],
    pub inputs: Inputs,
    pub split: Split,
    pub day_type_source: Source,
    pub day_types: Vec<DayTypeLoad>,
    pub area_sets: Vec<AreaSets>,
    pub candidates: usize,
    pub excluded: Vec<Exclusion>,
    pub volume: VolumeRow,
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

struct Candidate<'a> {
    exercise: &'a Exercise,
    pattern: MovementPattern,
    staple_rank: Option<usize>,
    preferred: bool,
    unilateral: bool,
    word_count: usize,
    last_performed: Option<Timestamp>,
}

impl Candidate<'_> {
    fn staple_or_preferred(&self) -> bool {
        self.preferred || self.staple_rank.is_some()
    }
}

/// Within a slot, lower wins: the slot's pattern, `prefer`, staple order, then for
/// non-staples a compound mechanic (primary slots), external load, bilateral form, lower
/// level, our 3D clip then photos, least recently performed, fewer words, and the id.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct SlotRankKey<'a> {
    pattern_miss: bool,
    not_preferred: bool,
    staple_rank: usize,
    mechanic_miss: bool,
    unloaded: bool,
    unilateral: bool,
    level: Level,
    media_rank: u8,
    last_performed: Option<Timestamp>,
    word_count: usize,
    id: &'a str,
}

fn slot_rank_key<'a>(candidate: &Candidate<'a>, target: MovementPattern) -> SlotRankKey<'a> {
    let exercise = candidate.exercise;
    SlotRankKey {
        pattern_miss: candidate.pattern != target,
        not_preferred: !candidate.preferred,
        staple_rank: candidate.staple_rank.unwrap_or(usize::MAX),
        mechanic_miss: target.is_primary() && exercise.mechanic != Some(Mechanic::Compound),
        unloaded: is_unloaded(exercise),
        unilateral: candidate.unilateral,
        level: exercise.level,
        media_rank: match exercise.media_kind() {
            MediaKind::Video3d => 0,
            MediaKind::Images => 1,
            MediaKind::None => 2,
        },
        last_performed: candidate.last_performed,
        word_count: candidate.word_count,
        id: &exercise.id,
    }
}

fn session_order_tier(pattern: MovementPattern) -> u8 {
    match pattern {
        MovementPattern::Accessory => 1,
        MovementPattern::Core => 2,
        _ => 0,
    }
}

/// One pick pass: which candidates may fill a slot.
#[derive(Clone, Copy)]
struct Pass {
    staples_only: bool,
    repeat_patterns: bool,
    exact_pattern: bool,
}

const PASSES: [Pass; 4] = [
    Pass {
        staples_only: true,
        repeat_patterns: false,
        exact_pattern: false,
    },
    Pass {
        staples_only: false,
        repeat_patterns: false,
        exact_pattern: true,
    },
    Pass {
        staples_only: true,
        repeat_patterns: true,
        exact_pattern: false,
    },
    Pass {
        staples_only: false,
        repeat_patterns: true,
        exact_pattern: false,
    },
];

fn pick<'c, 'a>(
    candidates: &[&'c Candidate<'a>],
    slots: &[Slot],
    target_count: usize,
) -> Vec<&'c Candidate<'a>> {
    let mut picked: Vec<&Candidate> = Vec::new();
    let mut used_ids: HashSet<&str> = HashSet::new();
    let mut used_patterns: HashSet<MovementPattern> = HashSet::new();
    for pass in PASSES {
        loop {
            let mut progressed = false;
            for slot in slots {
                if picked.len() >= target_count {
                    return picked;
                }
                let repeats = |pattern: MovementPattern| {
                    pattern != MovementPattern::Accessory && used_patterns.contains(&pattern)
                };
                if !pass.repeat_patterns && repeats(slot.pattern) {
                    continue;
                }
                let next = candidates
                    .iter()
                    .copied()
                    .filter(|candidate| {
                        !used_ids.contains(candidate.exercise.id.as_str())
                            && (!pass.staples_only || candidate.staple_or_preferred())
                            && (!pass.exact_pattern || candidate.pattern == slot.pattern)
                            && (pass.repeat_patterns || !repeats(candidate.pattern))
                            && candidate
                                .exercise
                                .primary_areas
                                .iter()
                                .any(|area| slot.areas.contains(area))
                    })
                    .min_by(|a, b| {
                        slot_rank_key(a, slot.pattern).cmp(&slot_rank_key(b, slot.pattern))
                    });
                if let Some(candidate) = next {
                    picked.push(candidate);
                    used_ids.insert(candidate.exercise.id.as_str());
                    used_patterns.insert(candidate.pattern);
                    progressed = true;
                }
            }
            if !progressed {
                break;
            }
        }
    }
    picked
}

pub fn generate(
    plan: &TrainingPlan,
    library: &[Exercise],
    history: &BTreeMap<String, ExerciseHistory>,
    today: &Today,
) -> Result<GeneratedWorkout, Unavailable> {
    let (location, location_source) = match today.location {
        Some(id) => (
            plan.location(id).ok_or(Unavailable::UnknownLocation)?,
            Source::Request,
        ),
        None => (
            plan.default_location().ok_or(Unavailable::NoLocation)?,
            Source::Plan,
        ),
    };
    let (minutes, minutes_source) = match (today.minutes, plan.session_minutes) {
        (Some(minutes), _) if SESSION_MINUTES.contains(&minutes) => (minutes, Source::Request),
        (Some(_), _) => return Err(Unavailable::InvalidMinutes),
        (None, Some(minutes)) => (minutes, Source::Plan),
        (None, None) => (DEFAULT_SESSION_MINUTES, Source::Default),
    };
    let experience = plan.experience.unwrap_or(Experience::Beginner);
    let active: Vec<Limitation> = plan
        .limitations
        .iter()
        .filter(|limitation| limitation.active)
        .cloned()
        .collect();
    let volume = volume_row(minutes);
    let context = SessionContext {
        goal: plan.goal,
        experience,
        default_rest_sec: plan.default_rest_sec,
        volume,
        limitations: active.clone(),
        equipment: location.equipment.clone(),
        zone: None,
    };

    let ranks = staple_ranks();
    let mut excluded: BTreeMap<(ExclusionReason, Option<LimitationRegion>), usize> =
        BTreeMap::new();
    let mut candidates = Vec::new();
    for exercise in library {
        let avoided = active.iter().find(|limitation| {
            limitation.severity == Severity::AvoidLoading
                && loads_region(exercise, limitation.region)
        });
        let preference = plan.exercise_prefs.get(&exercise.id);
        let preferred = preference == Some(&ExercisePref::Prefer);
        let reason = if !WORKING_CATEGORIES.contains(&exercise.category) {
            Some((ExclusionReason::NotWorkingSets, None))
        } else if exercise.primary_areas.is_empty() {
            Some((ExclusionReason::NoBodyMapArea, None))
        } else if !context.has_equipment(exercise) {
            Some((ExclusionReason::Equipment, None))
        } else if preference == Some(&ExercisePref::Exclude) {
            Some((ExclusionReason::ExcludedByYou, None))
        } else if let Some(limitation) = avoided {
            Some((ExclusionReason::Limitation, Some(limitation.region)))
        } else if !preferred && needs_partner_or_special_setup(exercise) {
            Some((ExclusionReason::SpecialSetup, None))
        } else if !allowed_levels(experience).contains(&exercise.level) {
            Some((ExclusionReason::Experience, None))
        } else {
            None
        };
        if let Some(key) = reason {
            *excluded.entry(key).or_default() += 1;
            continue;
        }
        let folded = fold(&exercise.name);
        candidates.push(Candidate {
            exercise,
            pattern: classify_pattern(exercise),
            staple_rank: ranks.get(exercise.id.as_str()).copied(),
            preferred,
            unilateral: name_has_word(&folded, UNILATERAL_PHRASES),
            word_count: folded.split(' ').filter(|word| !word.is_empty()).count(),
            last_performed: history
                .get(&exercise.id)
                .and_then(|entry| entry.last_performed),
        });
    }
    // Library order never affects ties.
    candidates.sort_by(|a, b| a.exercise.id.cmp(&b.exercise.id));

    let index: HashMap<&str, &Exercise> = library
        .iter()
        .map(|exercise| (exercise.id.as_str(), exercise))
        .collect();
    let logged: Vec<(&Exercise, &ExerciseHistory)> = history
        .iter()
        .filter_map(|(id, entry)| Some((*index.get(id.as_str())?, entry)))
        .collect();
    let fits = |exercise: &Exercise, day_type: DayType| {
        exercise
            .primary_areas
            .iter()
            .all(|area| day_type.areas().contains(area))
    };

    let split = split_for(plan.split_mode, plan.days_per_week);
    let day_types: Vec<DayTypeLoad> = split
        .day_types()
        .iter()
        .map(|&day_type| {
            let mut load = DayTypeLoad {
                day_type,
                sets_in_window: 0,
                last_trained: None,
                candidates: candidates
                    .iter()
                    .filter(|candidate| fits(candidate.exercise, day_type))
                    .count(),
            };
            for (exercise, entry) in &logged {
                if exercise
                    .primary_areas
                    .iter()
                    .any(|area| day_type.areas().contains(area))
                {
                    load.sets_in_window = load.sets_in_window.saturating_add(entry.sets_in_window);
                    load.last_trained = load.last_trained.max(entry.last_performed);
                }
            }
            load
        })
        .collect();
    let (day_type, day_type_source) = match (today.focus, plan.focus) {
        (Some(focus), _) => (focus, Source::Request),
        (None, Some(focus)) => (focus, Source::Plan),
        (None, None) => {
            let with_candidates: Vec<_> = day_types
                .iter()
                .enumerate()
                .filter(|(_, load)| load.candidates > 0)
                .collect();
            let pool = if with_candidates.is_empty() {
                day_types.iter().enumerate().collect()
            } else {
                with_candidates
            };
            let chosen = if plan.split_mode == SplitMode::Automatic {
                pool.into_iter()
                    .min_by_key(|(order, load)| (load.sets_in_window, load.last_trained, *order))
            } else {
                pool.into_iter()
                    .min_by_key(|(order, load)| (load.last_trained, *order))
            };
            (
                chosen.map_or(split.day_types()[0], |(_, load)| load.day_type),
                Source::Split,
            )
        }
    };

    let fitting: Vec<&Candidate> = candidates
        .iter()
        .filter(|candidate| fits(candidate.exercise, day_type))
        .collect();
    let mut picked = pick(&fitting, day_type.slots(), usize::from(volume.exercises));
    picked.sort_by_key(|candidate| session_order_tier(candidate.pattern));
    let exercises = picked
        .into_iter()
        .map(|candidate| context.plan(candidate.exercise))
        .collect();

    let area_sets = ALL_AREAS
        .iter()
        .map(|&area| AreaSets {
            area,
            sets: logged
                .iter()
                .filter(|(exercise, _)| exercise.primary_areas.contains(&area))
                .map(|(_, entry)| entry.sets_in_window)
                .sum(),
        })
        .collect();

    Ok(GeneratedWorkout {
        title: format!("{} · {}", day_type.label(), location.name),
        day_type,
        location_id: location.id.clone(),
        location_name: location.name.clone(),
        minutes,
        include_warmup: plan.include_warmup,
        exercises,
        rationale: Rationale {
            policy: POLICY,
            evidence: &EVIDENCE,
            inputs: Inputs {
                goal: plan.goal,
                experience: plan.experience,
                experience_used: experience,
                days_per_week: plan.days_per_week,
                split_mode: plan.split_mode,
                location_source,
                minutes_source,
                window_days: WINDOW_DAYS,
                active_limitations: active,
            },
            split,
            day_type_source,
            day_types,
            area_sets,
            candidates: candidates.len(),
            excluded: excluded
                .into_iter()
                .map(|((reason, region), count)| Exclusion {
                    reason,
                    region,
                    count,
                })
                .collect(),
            volume,
            goal_rule: goal_rule(plan.goal),
            rest_source: if plan.default_rest_sec.is_some() {
                Source::Plan
            } else {
                Source::Goal
            },
        },
        context,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::exercises::TechniqueVideo;
    use crate::exercises::{ExerciseMedia, ExerciseSource, ImageMedia};
    use crate::plan::{Location, Severity};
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

    fn library() -> Vec<Exercise> {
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

    fn at(day: &str) -> Option<Timestamp> {
        Some(format!("2026-11-{day}T10:00:00Z").parse().unwrap())
    }

    fn logged(entries: &[(&str, u64, Option<Timestamp>)]) -> BTreeMap<String, ExerciseHistory> {
        entries
            .iter()
            .map(|(id, sets, last)| {
                (
                    (*id).to_owned(),
                    ExerciseHistory {
                        sets_in_window: *sets,
                        last_performed: *last,
                    },
                )
            })
            .collect()
    }

    fn run(
        plan: &TrainingPlan,
        history: &BTreeMap<String, ExerciseHistory>,
        today: Today,
    ) -> GeneratedWorkout {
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
        let empty = BTreeMap::new();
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
            &BTreeMap::new(),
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
        let empty = BTreeMap::new();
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
            &BTreeMap::new(),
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
            Some("Use a lighter load you can control (shoulder).")
        );
        assert!(
            workout
                .exercises
                .iter()
                .find(|e| e.exercise_id == "dumbbell-bench-press")
                .unwrap()
                .lighter_load_note
                .is_none()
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
        let workout = run(&plan, &BTreeMap::new(), Today::default());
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
        assert_eq!(split_for(Automatic, Some(5)), Split::PushPullLegs);
        assert_eq!(split_for(Automatic, Some(6)), Split::PushPullLegs);
        assert_eq!(split_for(Automatic, Some(7)), Split::PushPullLegs);
        assert_eq!(split_for(UpperLower, Some(2)), Split::UpperLower);
        assert_eq!(split_for(FullBody, Some(6)), Split::FullBody);
        assert_eq!(split_for(PushPullLegs, None), Split::PushPullLegs);

        let mut plan = plan();
        plan.days_per_week = Some(4);
        let workout = run(&plan, &BTreeMap::new(), Today::default());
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
    fn automatic_day_type_takes_the_fewest_logged_sets_then_least_recent() {
        let mut plan = plan();
        plan.days_per_week = Some(4);
        let upper_heavy = logged(&[
            ("dumbbell-bench-press", 6, at("28")),
            ("barbell-squat", 3, at("29")),
        ]);
        let workout = run(&plan, &upper_heavy, Today::default());
        assert_eq!(workout.day_type, DayType::Lower);
        assert_eq!(workout.rationale.day_type_source, Source::Split);
        let loads: Vec<_> = workout
            .rationale
            .day_types
            .iter()
            .map(|l| (l.day_type, l.sets_in_window))
            .collect();
        assert_eq!(loads, [(DayType::Upper, 6), (DayType::Lower, 3)]);
        let chest = workout
            .rationale
            .area_sets
            .iter()
            .find(|a| a.area == A::Chest)
            .unwrap();
        assert_eq!(chest.sets, 6);

        // Equal sets: the one trained longer ago.
        let even = logged(&[
            ("dumbbell-bench-press", 3, at("27")),
            ("barbell-squat", 3, at("29")),
        ]);
        assert_eq!(run(&plan, &even, Today::default()).day_type, DayType::Upper);

        // Today's focus and the plan's standing focus win over history.
        let today = Today {
            focus: Some(DayType::Push),
            ..Today::default()
        };
        let pushed = run(&plan, &upper_heavy, today);
        assert_eq!(
            (pushed.day_type, pushed.rationale.day_type_source),
            (DayType::Push, Source::Request)
        );
        plan.focus = Some(DayType::Upper);
        let pinned = run(&plan, &upper_heavy, Today::default());
        assert_eq!(
            (pinned.day_type, pinned.rationale.day_type_source),
            (DayType::Upper, Source::Plan)
        );
    }

    #[test]
    fn explicit_splits_cycle_to_the_least_recently_trained_day() {
        let mut plan = plan();
        plan.split_mode = SplitMode::PushPullLegs;
        let empty = BTreeMap::new();
        assert_eq!(run(&plan, &empty, Today::default()).day_type, DayType::Push);
        // Pull was trained longest ago even though it has the most sets.
        let history = logged(&[
            ("dumbbell-bench-press", 3, at("29")),
            ("seated-cable-rows", 9, at("25")),
            ("barbell-squat", 3, at("27")),
        ]);
        assert_eq!(
            run(&plan, &history, Today::default()).day_type,
            DayType::Pull
        );
        let never_legs = logged(&[
            ("dumbbell-bench-press", 3, at("29")),
            ("seated-cable-rows", 3, at("28")),
        ]);
        assert_eq!(
            run(&plan, &never_legs, Today::default()).day_type,
            DayType::Legs
        );
    }

    #[test]
    fn minutes_pick_a_volume_row_and_each_rule_sets_the_dose() {
        let rows: Vec<_> = [10, 19, 20, 29, 30, 45, 59, 60, 75, 90, 180]
            .into_iter()
            .map(|m| {
                let row = volume_row(m);
                (m, row.exercises, row.compound_sets, row.other_sets)
            })
            .collect();
        assert_eq!(
            rows,
            [
                (10, 2, 2, 2),
                (19, 2, 2, 2),
                (20, 3, 3, 2),
                (29, 3, 3, 2),
                (30, 4, 3, 3),
                (45, 5, 3, 3),
                (59, 5, 3, 3),
                (60, 6, 3, 3),
                (75, 7, 3, 3),
                (90, 8, 4, 3),
                (180, 8, 4, 3)
            ]
        );

        let mut plan = plan();
        plan.goal = PlanGoal::Strength;
        plan.session_minutes = Some(90);
        let workout = run(&plan, &BTreeMap::new(), Today::default());
        assert_eq!(workout.exercises.len(), 8);
        assert_eq!(workout.rationale.inputs.minutes_source, Source::Plan);
        let doses: Vec<_> = workout
            .exercises
            .iter()
            .map(|e| {
                (
                    e.exercise_id.as_str(),
                    e.sets,
                    e.prescription,
                    e.rest_sec,
                    e.prescription_rule,
                )
            })
            .collect();
        use Prescription::Reps;
        use PrescriptionRule::*;
        assert_eq!(
            doses,
            [
                // Loaded primary lifts: the strength row, compound rest at its long end.
                ("barbell-squat", 4, Reps { low: 3, high: 6 }, 180, Primary),
                (
                    "dumbbell-bench-press",
                    4,
                    Reps { low: 3, high: 6 },
                    180,
                    Primary
                ),
                (
                    "seated-cable-rows",
                    4,
                    Reps { low: 3, high: 6 },
                    180,
                    Primary
                ),
                (
                    "romanian-deadlift",
                    4,
                    Reps { low: 3, high: 6 },
                    180,
                    Primary
                ),
                (
                    "dumbbell-shoulder-press",
                    4,
                    Reps { low: 3, high: 6 },
                    180,
                    Primary
                ),
                // A pull-up bar counts as load: pull-ups stay a strength lift.
                ("pullups", 4, Reps { low: 3, high: 6 }, 180, Primary),
                // Assistance in a strength plan: NSCA's 8–12 with a minute's rest.
                (
                    "leg-extensions",
                    3,
                    Reps { low: 8, high: 12 },
                    60,
                    Assistance
                ),
                // Body mass only: ACSM's advanced endurance range, endurance rest.
                ("crunches", 3, Reps { low: 10, high: 25 }, 45, Unloaded),
            ]
        );
        let twenty = run(
            &plan,
            &BTreeMap::new(),
            Today {
                minutes: Some(20),
                ..Today::default()
            },
        );
        assert_eq!(twenty.exercises.len(), 3);

        plan.goal = PlanGoal::Endurance;
        plan.default_rest_sec = Some(75);
        let endurance = run(&plan, &BTreeMap::new(), Today::default());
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
            &BTreeMap::new(),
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
            &BTreeMap::new(),
            &Today {
                location: Some("home"),
                minutes: Some(30),
                focus: Some(DayType::Lower),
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
            &BTreeMap::new(),
            Today {
                minutes: Some(90),
                ..Today::default()
            },
        );
        // Full-body slots in order: squat, horizontal push, horizontal pull, hinge, vertical
        // push, core, vertical pull, lunge. With no lunge staple, the lunge slot takes the
        // quadriceps accessory staple before the count of 8 is reached.
        assert_eq!(
            ids(&workout),
            [
                "barbell-squat",
                "dumbbell-bench-press",
                "seated-cable-rows",
                "romanian-deadlift",
                "dumbbell-shoulder-press",
                "pullups",
                "leg-extensions",
                "crunches"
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
            &BTreeMap::new(),
            Today {
                minutes: Some(20),
                ..Today::default()
            },
        );
        assert_eq!(workout.exercises[0].exercise_id, "goblet-squat");
    }

    #[test]
    fn non_staples_rotate_by_least_recently_performed() {
        let library = vec![
            ex(
                "front-raise-a",
                &[A::FrontDeltoids],
                &[Eq::Dumbbells],
                B,
                I,
                Media::Photos,
            ),
            ex(
                "front-raise-b",
                &[A::FrontDeltoids],
                &[Eq::Dumbbells],
                B,
                I,
                Media::Photos,
            ),
        ];
        let today = Today {
            minutes: Some(10),
            focus: Some(DayType::Push),
            ..Today::default()
        };
        let fresh = generate(&plan(), &library, &BTreeMap::new(), &today).unwrap();
        assert_eq!(fresh.exercises[0].exercise_id, "front-raise-a");
        let history = logged(&[
            ("front-raise-a", 3, at("29")),
            ("front-raise-b", 3, at("20")),
        ]);
        let rotated = generate(&plan(), &library, &history, &today).unwrap();
        assert_eq!(rotated.exercises[0].exercise_id, "front-raise-b");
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
            &BTreeMap::new(),
            &Today {
                minutes: Some(20),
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
        };
        let held = generate(
            &plan,
            &[plank.clone(), crunches.clone()],
            &BTreeMap::new(),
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
                Prescription::Seconds { low: 10, high: 10 },
                45,
                PrescriptionRule::Isometric
            )
        );

        plan.goal = PlanGoal::Endurance;
        let counted = generate(&plan, &[crunches], &BTreeMap::new(), &home).unwrap();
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
        let workout = run(&plan, &BTreeMap::new(), Today::default());
        let library = library();
        for planned in &workout.exercises {
            let exercise = library
                .iter()
                .find(|e| e.id == planned.exercise_id)
                .unwrap();
            assert_eq!(&workout.context.plan(exercise), planned);
        }
        let press = library
            .iter()
            .find(|e| e.id == "dumbbell-shoulder-press")
            .unwrap();
        assert!(workout.context.plan(press).lighter_load_note.is_some());
        assert!(workout.context.has_equipment(press));
        let home = run(
            &plan,
            &BTreeMap::new(),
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
            &BTreeMap::new(),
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
            ids(&workout),
            [
                "dumbbell-bench-press",
                "seated-cable-rows",
                "wide-grip-lat-pulldown",
                "arnold-dumbbell-press",
                "barbell-bench-press-medium-grip"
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
            &BTreeMap::new(),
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
            &BTreeMap::new(),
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
            &BTreeMap::new(),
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
        let history = logged(&[("pushups", 4, at("29")), ("hammer-curls", 2, at("26"))]);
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
        assert_eq!(json["rationale"]["evidence"].as_array().unwrap().len(), 7);
        assert_eq!(json["rationale"]["evidence"][2], ACSM_PROGRESSION);
        assert_eq!(json["dayType"], "legs");
        assert!(json["exercises"][0].get("lighterLoadNote").is_none());
        assert!(json["exercises"][0]["prescription"]["kind"].is_string());
        assert!(json["exercises"][0]["prescriptionRule"].is_string());
    }

    #[test]
    fn history_merges_rows_per_library_exercise_and_drops_unknown_ids() {
        let library = library();
        let rows = [
            LoggedSets {
                exercise_id: "barbell-squat".into(),
                sets_in_window: 2,
                last_performed: at("20"),
            },
            LoggedSets {
                exercise_id: "barbell-squat".into(),
                sets_in_window: 3,
                last_performed: at("28"),
            },
            LoggedSets {
                exercise_id: "retired".into(),
                sets_in_window: 9,
                last_performed: at("29"),
            },
        ];
        let history = resolve_history(&library, &rows);
        assert_eq!(history.len(), 1);
        assert_eq!(
            history["barbell-squat"],
            ExerciseHistory {
                sets_in_window: 5,
                last_performed: at("28")
            }
        );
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
            &BTreeMap::new(),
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
