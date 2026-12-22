//! Movement definitions, loaded from `data/movement-defs.json`.

use std::sync::OnceLock;

use coach_core::exercises::Force;
use coach_core::training::MovementPattern;
use serde::{Deserialize, Serialize};

const BUILTIN: &str = include_str!("../data/movement-defs.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MovementMode {
    Reps,
    /// A static hold, timed while `rest_posture` is kept.
    Hold,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PhaseOrder {
    EccentricFirst,
    ConcentricFirst,
}

/// Which way the angle goes from the resting position to the turnaround.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Excursion {
    Closing,
    Opening,
}

/// A joint on the side being measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Vertex {
    Shoulder,
    Elbow,
    Wrist,
    Hip,
    Knee,
    Ankle,
    OppositeHip,
}

/// The angle at `at` between the lines to `from` and `to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AngleDef {
    pub from: Vertex,
    pub at: Vertex,
    pub to: Vertex,
    /// The joint passes through straight, so angles above 180° mean `at` has sunk below the
    /// line between the other two (lying face down, that is extension). Needs the up direction.
    #[serde(default)]
    pub past_straight: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Sides {
    /// Both sides work together. Their mean is used, or one side when the other isn't tracked.
    Both,
    /// One side works in each repetition. Both must be tracked.
    One,
    /// The definition covers both kinds. The side that moves more is used.
    Either,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Point {
    Root,
    CenterShoulder,
    Wrists,
    Ankles,
    /// The planted foot when the other one steps.
    LowerAnkle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Axis {
    Up,
    /// The straight line from the start of the phase to its end, whichever way it points.
    Path,
}

/// The distance and speed that are measured: `point` relative to `anchor`.
///
/// The anchor is what stays still in the room (feet on the floor, hands on the bar, back on the
/// bench). Pose gives joints relative to the hips, so without an anchor the hips would never
/// appear to move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TravelDef {
    pub point: Point,
    pub anchor: Point,
    pub axis: Axis,
}

/// The posture in the resting position. It separates repetitions from setting up, such as
/// getting down to the floor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RestPosture {
    /// The trunk is closer to vertical than to horizontal.
    TrunkUpright,
    TrunkHorizontal,
    HandsAboveShoulders,
    /// The trunk is horizontal and held up off the elbows by at least half the upper arm.
    ProppedOnArms,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum View {
    Side,
    /// From the front or the back.
    Front,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MovementDef {
    pub id: String,
    pub mode: MovementMode,
    pub phase_order: PhaseOrder,
    /// For eccentric-first movements that are also begun from the bottom, such as a dumbbell
    /// press started at the chest or a deadlift from the floor. When false, a first push up
    /// without a descent counts as setting up.
    #[serde(default)]
    pub may_start_at_turnaround: bool,
    pub angle: AngleDef,
    pub excursion: Excursion,
    pub sides: Sides,
    /// Smallest concentric range that counts as a repetition. No source was found for any of
    /// these; they are starting points to tune.
    pub min_range_deg: f64,
    /// `None` when no single point follows the load.
    pub travel: Option<TravelDef>,
    /// Smallest concentric travel that counts, checked when distances are available.
    /// Source: linear position transducers count a repetition from 0.10 m (Humac360) or 0.15 m
    /// (Tendo) of bar travel: Pinzone et al. 2024, doi:10.70252/mfjk8861. Using it for a body
    /// landmark instead of a bar is our extension.
    pub min_travel_mm: Option<f64>,
    pub rest_posture: Option<RestPosture>,
    /// The view in which one camera sees the angle. `None` means no single view does, so 2D
    /// pose isn't measured.
    pub view_2d: Option<View>,
    /// The wrist moves vertically with the load, so the Watch can measure its speed.
    #[serde(default)]
    pub watch_vertical: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PatternEntry {
    pattern: MovementPattern,
    /// For static exercises only; the others never use it.
    #[serde(default)]
    is_static: bool,
    definition: MovementDef,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MovementRegistry {
    exercises: Vec<MovementDef>,
    patterns: Vec<PatternEntry>,
}

impl MovementRegistry {
    /// The definitions shipped with the crate. A test parses the file.
    pub fn builtin() -> &'static Self {
        static REGISTRY: OnceLock<MovementRegistry> = OnceLock::new();
        REGISTRY.get_or_init(|| Self::from_json(BUILTIN).expect("movement-defs.json is valid"))
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        let registry: Self = serde_json::from_str(text).map_err(|error| error.to_string())?;
        let mut ids = Vec::new();
        for def in registry.definitions() {
            if ids.contains(&&def.id) {
                return Err(format!("{} is defined twice", def.id));
            }
            ids.push(&def.id);
            let positive = |value: f64| value.is_finite() && value > 0.0;
            if !positive(def.min_range_deg) || !def.min_travel_mm.is_none_or(positive) {
                return Err(format!("{} needs positive minimums", def.id));
            }
            if def.mode == MovementMode::Hold && def.rest_posture.is_none() {
                return Err(format!("{} is a hold and needs a posture", def.id));
            }
        }
        Ok(registry)
    }

    pub fn definitions(&self) -> impl Iterator<Item = &MovementDef> {
        self.exercises
            .iter()
            .chain(self.patterns.iter().map(|entry| &entry.definition))
    }

    pub fn exercise(&self, exercise_id: &str) -> Option<&MovementDef> {
        self.exercises.iter().find(|def| def.id == exercise_id)
    }

    /// The exercise's own definition, or the general one for its pattern. `None` when neither
    /// fits, as for accessories, carries and most core work.
    pub fn resolve(
        &self,
        exercise_id: &str,
        pattern: Option<MovementPattern>,
        force: Option<Force>,
    ) -> Option<&MovementDef> {
        self.exercise(exercise_id).or_else(|| {
            let is_static = force == Some(Force::Static);
            self.patterns
                .iter()
                .find(|entry| Some(entry.pattern) == pattern && entry.is_static == is_static)
                .map(|entry| &entry.definition)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_clip_exercise_and_the_pull_ups_have_their_own_definition() {
        let registry = MovementRegistry::builtin();
        for id in [
            "barbell-squat",
            "dumbbell-bench-press",
            "seated-cable-rows",
            "pushups",
            "superman",
            "hip-circles-prone",
            "alternating-lateral-lunge-with-overhead-reach",
            "pullups",
            "chin-up",
        ] {
            assert_eq!(registry.resolve(id, None, None).unwrap().id, id);
        }
    }

    #[test]
    fn other_exercises_use_their_pattern_or_nothing() {
        use MovementPattern as P;
        let registry = MovementRegistry::builtin();
        let id = |pattern, force| {
            registry
                .resolve("some-exercise", pattern, force)
                .map(|def| def.id.as_str())
        };
        for pattern in [
            P::Squat,
            P::Hinge,
            P::Lunge,
            P::HorizontalPush,
            P::VerticalPush,
            P::HorizontalPull,
            P::VerticalPull,
        ] {
            assert!(id(Some(pattern), Some(Force::Push)).is_some());
            // A static squat is a wall sit, which the squat definition can't time.
            assert_eq!(id(Some(pattern), Some(Force::Static)), None);
        }
        assert_eq!(
            id(Some(P::Core), Some(Force::Static)),
            Some("pattern-core-hold")
        );
        assert_eq!(id(Some(P::Core), Some(Force::Pull)), None);
        assert_eq!(id(Some(P::Carry), None), None);
        assert_eq!(id(Some(P::Accessory), None), None);
        assert_eq!(id(None, None), None);
    }

    #[test]
    fn bad_definitions_are_refused() {
        let twice = BUILTIN.replace("\"id\": \"chin-up\"", "\"id\": \"pullups\"");
        assert!(
            MovementRegistry::from_json(&twice)
                .unwrap_err()
                .contains("twice")
        );
        let zero = BUILTIN.replacen("\"minRangeDeg\": 40", "\"minRangeDeg\": 0", 1);
        assert!(
            MovementRegistry::from_json(&zero)
                .unwrap_err()
                .contains("positive")
        );
        assert!(MovementRegistry::from_json("{}").is_err());
    }
}
