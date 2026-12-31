//! Fitness "My Plan" setup: goal and targets, experience, what the owner can do now, schedule,
//! named locations with library equipment and its sizes, limitations, exercise preferences and
//! defaults. The server stores one document with an optimistic version. What the owner hasn't
//! said is None, missing or empty, and stays that way.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::exercises::ExerciseEquipment;

mod gear;

pub use gear::{
    BandLevel, Bar, BarKind, GearSizes, MAX_PIECE_LB, MAX_PIECES, MAX_SIZES, Piece, Vest,
    WeightRange,
};

pub const MAX_LOCATIONS: usize = 12;
pub const MAX_EXERCISE_PREFS: usize = 2000;
pub const SESSION_MINUTES: std::ops::RangeInclusive<u16> = 10..=180;
/// The session-length choices the client offers; any whole minute in `SESSION_MINUTES` is valid.
pub const SESSION_PRESETS: [u16; 6] = [20, 30, 45, 60, 75, 90];
pub const REST_SECONDS: std::ops::RangeInclusive<u16> = 10..=600;
/// The owner's choice: their longest gap between sets was 5:23, rest included.
pub const PAUSE_AFTER_MIN: u16 = 5;
pub const PAUSE_MINUTES: std::ops::RangeInclusive<u16> = 1..=60;
pub const MAX_ABILITY_REPS: u16 = 500;
pub const MAX_LIMITATION_NOTE: usize = 200;
pub const MAX_TARGETS: usize = 8;
pub const MAX_TARGET_LB: f64 = 2000.0;
pub const MAX_TARGET_SECONDS: u16 = 3600;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PlanGoal {
    Strength,
    MuscleGrowth,
    #[default]
    General,
    Endurance,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Experience {
    Beginner,
    Intermediate,
    Advanced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Weekday {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SplitMode {
    #[default]
    Automatic,
    FullBody,
    UpperLower,
    PushPullLegs,
}

/// One session's emphasis within a split.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DayType {
    FullBody,
    Upper,
    Lower,
    Push,
    Pull,
    Legs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LimitationRegion {
    LowerBack,
    Shoulder,
    Knee,
    WristElbow,
    HipAnkle,
    Neck,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    AvoidLoading,
    Modify,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ExercisePref {
    Prefer,
    Exclude,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Units {
    #[default]
    Lb,
    Kg,
}

/// A move the owner can say how many they do of in a row. The rest is learned from logged sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AbilityMove {
    PullUps,
    PushUps,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ability {
    /// In a row. 0 is an answer: not one yet. `None` is "not sure": a workout finds out.
    #[serde(default)]
    pub reps: Option<u16>,
    /// The owner's day when they said so, to weigh it against sets logged since.
    #[serde(default)]
    pub answered_on: Option<Date>,
}

/// What an exercise target counts.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Measure {
    /// In a row, in one set.
    Reps {
        reps: u16,
    },
    /// On a move done with the owner's own weight, what is added to it.
    Load {
        weight: f64,
        unit: Units,
        reps: u16,
    },
    Seconds {
        seconds: u16,
    },
}

/// One exercise to get better at. The body weight target is in `goals::Goal`.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub exercise_id: String,
    /// `None` is "better at it", without a number.
    #[serde(default)]
    pub measure: Option<Measure>,
    /// May be past: the target stays until the owner changes it.
    #[serde(default)]
    pub by: Option<Date>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Location {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub is_default: bool,
    /// The equipment actually available at this place. No capabilities are inferred from a name.
    #[serde(default)]
    pub equipment: BTreeSet<ExerciseEquipment>,
    /// What the owner said isn't there. Gear in neither list was never asked about: don't plan
    /// with it, but it's fair to ask when a move needs it.
    #[serde(default)]
    pub without: BTreeSet<ExerciseEquipment>,
    #[serde(default)]
    pub sizes: GearSizes,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Limitation {
    pub region: LimitationRegion,
    pub severity: Severity,
    pub active: bool,
    /// The owner's own words. Shown back to them; nothing is read out of it.
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TrainingPlan {
    pub goal: PlanGoal,
    /// The most important first.
    pub targets: Vec<Target>,
    /// `None` until chosen; the policy then filters as for a beginner.
    pub experience: Option<Experience>,
    /// A move that isn't here was never answered.
    pub ability: BTreeMap<AbilityMove, Ability>,
    pub days_per_week: Option<u8>,
    pub preferred_days: BTreeSet<Weekday>,
    pub session_minutes: Option<u16>,
    pub split_mode: SplitMode,
    /// A standing day-type override. `None` lets the split choose.
    pub focus: Option<DayType>,
    pub locations: Vec<Location>,
    pub limitations: Vec<Limitation>,
    pub exercise_prefs: BTreeMap<String, ExercisePref>,
    pub units: Units,
    /// `None` uses the goal's rest range.
    pub default_rest_sec: Option<u16>,
    /// A workout pauses by itself this long after the rest is over with nothing done. `None` leaves
    /// that to the owner.
    pub pause_after_min: Option<u16>,
    pub include_warmup: bool,
}

impl Default for TrainingPlan {
    fn default() -> Self {
        Self {
            goal: PlanGoal::default(),
            targets: Vec::new(),
            experience: None,
            ability: BTreeMap::new(),
            days_per_week: None,
            preferred_days: BTreeSet::new(),
            session_minutes: None,
            split_mode: SplitMode::default(),
            focus: None,
            locations: Vec::new(),
            limitations: Vec::new(),
            exercise_prefs: BTreeMap::new(),
            units: Units::default(),
            default_rest_sec: None,
            pause_after_min: Some(PAUSE_AFTER_MIN),
            include_warmup: true,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanVersion {
    pub version: u32,
    #[serde(flatten)]
    pub plan: TrainingPlan,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldError {
    pub field: String,
    pub message: String,
}

impl TrainingPlan {
    pub fn default_location(&self) -> Option<&Location> {
        self.locations.iter().find(|location| location.is_default)
    }

    pub fn location(&self, id: &str) -> Option<&Location> {
        self.locations.iter().find(|location| location.id == id)
    }

    /// Trims names, ids and notes and sorts sizes, so equal intent compares equal.
    pub fn normalize(&mut self) {
        for location in &mut self.locations {
            location.id = location.id.trim().to_owned();
            location.name = location.name.trim().to_owned();
            location.sizes.normalize();
            let Location {
                equipment, without, ..
            } = location;
            without.retain(|item| !equipment.contains(item));
        }
        for limitation in &mut self.limitations {
            let note = limitation.note.take().unwrap_or_default();
            let note = note.trim();
            limitation.note = (!note.is_empty()).then(|| note.to_owned());
        }
    }

    /// Every problem with the document, each tied to a field path. `known_exercise` checks
    /// exercise-preference keys against the library.
    pub fn validate(&self, known_exercise: impl Fn(&str) -> bool) -> Vec<FieldError> {
        let mut errors = Vec::new();
        let mut fail = |field: String, message: &str| {
            errors.push(FieldError {
                field,
                message: message.to_owned(),
            })
        };
        if let Some(days) = self.days_per_week {
            if !(1..=7).contains(&days) {
                fail("daysPerWeek".into(), "Choose 1 to 7 days a week.");
            } else if !self.preferred_days.is_empty()
                && self.preferred_days.len() != usize::from(days)
            {
                fail(
                    "preferredDays".into(),
                    "Pick as many days as your days per week, or none.",
                );
            }
        }
        if self
            .session_minutes
            .is_some_and(|m| !SESSION_MINUTES.contains(&m))
        {
            fail(
                "sessionMinutes".into(),
                "Choose a session from 10 to 180 minutes.",
            );
        }
        if self
            .default_rest_sec
            .is_some_and(|s| !REST_SECONDS.contains(&s))
        {
            fail(
                "defaultRestSec".into(),
                "Choose a rest from 10 to 600 seconds, or use the goal's default.",
            );
        }
        if self
            .pause_after_min
            .is_some_and(|m| !PAUSE_MINUTES.contains(&m))
        {
            fail(
                "pauseAfterMin".into(),
                "Choose 1 to 60 minutes, or turn it off.",
            );
        }
        // Answers are saved as they come, so the first may be there before a place is.
        if self.locations.len() > MAX_LOCATIONS {
            fail("locations".into(), "Keep to 12 places or fewer.");
        }
        let defaults = self.locations.iter().filter(|l| l.is_default).count();
        if !self.locations.is_empty() && defaults != 1 {
            fail("locations".into(), "Mark exactly one place as the default.");
        }
        let mut ids = BTreeSet::new();
        let mut names = BTreeSet::new();
        for (index, location) in self.locations.iter().enumerate() {
            let at = |field: &str| format!("locations[{index}].{field}");
            let id_ok = (1..=40).contains(&location.id.len())
                && location
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
            if !id_ok {
                fail(
                    at("id"),
                    "Use 1 to 40 lowercase letters, digits or hyphens.",
                );
            } else if !ids.insert(location.id.as_str()) {
                fail(at("id"), "Each place needs its own id.");
            }
            let name_len = location.name.chars().count();
            if name_len == 0 || name_len > 60 {
                fail(at("name"), "Name the place in 1 to 60 characters.");
            } else if !names.insert(location.name.to_lowercase()) {
                fail(at("name"), "Each place needs its own name.");
            }
            for (field, problem) in location.sizes.problems(&location.equipment) {
                fail(at(&format!("sizes.{field}")), problem);
            }
        }
        for (movement, ability) in &self.ability {
            if ability.reps.is_some_and(|reps| reps > MAX_ABILITY_REPS) {
                let name = match movement {
                    AbilityMove::PullUps => "pullUps",
                    AbilityMove::PushUps => "pushUps",
                };
                fail(
                    format!("ability.{name}"),
                    "Enter how many you do in a row, up to 500, or say you're not sure.",
                );
            }
        }
        if self.targets.len() > MAX_TARGETS {
            fail("targets".into(), "Keep to 8 exercise targets or fewer.");
        }
        let mut wanted = BTreeSet::new();
        for (index, target) in self.targets.iter().enumerate() {
            let at = |field: &str| format!("targets[{index}].{field}");
            if !known_exercise(&target.exercise_id) {
                fail(at("exerciseId"), "Unknown exercise.");
            } else if !wanted.insert(target.exercise_id.as_str()) {
                fail(at("exerciseId"), "Set one target for each exercise.");
            }
            let problem = target.measure.and_then(Measure::problem);
            if let Some(problem) = problem {
                fail(at("measure"), problem);
            }
        }
        let mut regions = BTreeSet::new();
        for (index, limitation) in self.limitations.iter().enumerate() {
            if !regions.insert(limitation.region) {
                fail(
                    format!("limitations[{index}].region"),
                    "List each body area once.",
                );
            }
            let note = limitation.note.as_deref().unwrap_or_default();
            if note.chars().count() > MAX_LIMITATION_NOTE {
                fail(
                    format!("limitations[{index}].note"),
                    "Keep the note to 200 characters.",
                );
            }
        }
        if self.exercise_prefs.len() > MAX_EXERCISE_PREFS {
            fail("exercisePrefs".into(), "Too many exercise preferences.");
        }
        for id in self.exercise_prefs.keys() {
            if !known_exercise(id) {
                fail(format!("exercisePrefs.{id}"), "Unknown exercise.");
            }
        }
        errors
    }
}

impl Measure {
    fn problem(self) -> Option<&'static str> {
        let reps_ok = |reps: u16| (1..=MAX_ABILITY_REPS).contains(&reps);
        match self {
            Self::Reps { reps } => (!reps_ok(reps)).then_some("Aim for 1 to 500 reps."),
            Self::Load { weight, unit, reps } => {
                let lb = unit.to_lb(weight);
                let ok = lb.is_finite() && lb > 0.0 && lb <= MAX_TARGET_LB && reps_ok(reps);
                (!ok).then_some("Aim for a weight above 0, up to 2000 lb, for 1 to 500 reps.")
            }
            Self::Seconds { seconds } => (!(1..=MAX_TARGET_SECONDS).contains(&seconds))
                .then_some("Aim for 1 second to an hour."),
        }
    }
}

// ---- Location presets ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LocationPreset {
    CommercialGym,
    HomeGym,
    Bodyweight,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetEquipment {
    pub preset: LocationPreset,
    pub name: &'static str,
    /// Pre-checked items the owner can change; body-only exercises are always allowed.
    pub equipment: BTreeSet<ExerciseEquipment>,
}

impl LocationPreset {
    pub fn equipment(self) -> PresetEquipment {
        use ExerciseEquipment::*;
        let (name, equipment): (_, &[ExerciseEquipment]) = match self {
            Self::CommercialGym => (
                "Commercial gym",
                &[
                    Barbell,
                    Dumbbells,
                    Kettlebell,
                    CableStation,
                    Machine,
                    Bands,
                    Bench,
                    PullUpBar,
                    SquatRack,
                    EzBar,
                    MedicineBall,
                    ExerciseBall,
                    FoamRoll,
                ],
            ),
            Self::HomeGym => ("Home gym", &[Dumbbells, Bench, Bands, PullUpBar]),
            Self::Bodyweight => ("Bodyweight only", &[]),
        };
        PresetEquipment {
            preset: self,
            name,
            equipment: equipment.iter().copied().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gym(default: bool) -> Location {
        Location {
            id: "gym".into(),
            name: "Gym".into(),
            is_default: default,
            equipment: [ExerciseEquipment::Barbell, ExerciseEquipment::Dumbbells].into(),
            without: BTreeSet::new(),
            sizes: GearSizes::default(),
        }
    }

    fn piece(weight: f64, unit: Units, count: Option<u8>) -> Piece {
        Piece {
            weight,
            unit,
            count,
        }
    }

    fn valid() -> TrainingPlan {
        TrainingPlan {
            locations: vec![gym(true)],
            ..TrainingPlan::default()
        }
    }

    fn fields(plan: &TrainingPlan) -> Vec<String> {
        plan.validate(|id| id == "pushups")
            .into_iter()
            .map(|error| error.field)
            .collect()
    }

    #[test]
    fn json_shape_is_camel_case_with_a_flattened_version() {
        let mut doc = PlanVersion {
            version: 3,
            plan: valid(),
        };
        doc.plan.locations[0].sizes = GearSizes {
            plates: vec![piece(20.0, Units::Kg, Some(4))],
            bars: vec![Bar {
                kind: BarKind::Barbell,
                piece: piece(45.0, Units::Lb, None),
            }],
            ..GearSizes::default()
        };
        doc.plan.ability.insert(
            AbilityMove::PullUps,
            Ability {
                reps: None,
                answered_on: Some(jiff::civil::date(2031, 3, 12)),
            },
        );
        doc.plan.targets.push(Target {
            exercise_id: "pushups".into(),
            measure: Some(Measure::Reps { reps: 40 }),
            by: None,
        });
        doc.plan.preferred_days = [Weekday::Mon, Weekday::Thu].into();
        doc.plan.days_per_week = Some(2);
        doc.plan.limitations.push(Limitation {
            region: LimitationRegion::WristElbow,
            severity: Severity::AvoidLoading,
            active: true,
            note: None,
        });
        let json = serde_json::to_value(&doc).unwrap();
        assert_eq!(json["version"], 3);
        assert_eq!(json["splitMode"], "automatic");
        assert_eq!(json["preferredDays"], serde_json::json!(["mon", "thu"]));
        assert_eq!(json["locations"][0]["isDefault"], true);
        assert_eq!(
            json["locations"][0]["sizes"],
            serde_json::json!({
                "dumbbells": [], "dumbbellRange": null, "kettlebells": [],
                "bars": [{ "kind": "barbell", "weight": 45.0, "unit": "lb", "count": null }],
                "plates": [{ "weight": 20.0, "unit": "kg", "count": 4 }],
                "bands": [], "vest": null
            })
        );
        assert_eq!(
            json["ability"],
            serde_json::json!({ "pullUps": { "reps": null, "answeredOn": "2031-03-12" } })
        );
        assert_eq!(
            json["targets"],
            serde_json::json!([
                { "exerciseId": "pushups", "measure": { "kind": "reps", "reps": 40 }, "by": null }
            ])
        );
        assert_eq!(json["limitations"][0]["region"], "wristElbow");
        assert_eq!(json["limitations"][0]["severity"], "avoidLoading");
        assert_eq!(json["includeWarmup"], true);
        let back: PlanVersion = serde_json::from_value(json).unwrap();
        assert_eq!(back, doc);
    }

    #[test]
    fn a_plan_from_before_sizes_ability_and_targets_leaves_them_unsaid() {
        let mut plan: TrainingPlan = serde_json::from_value(serde_json::json!({
            "goal": "strength",
            "locations": [{ "id": "home", "name": "Home", "isDefault": true, "equipment": ["kettlebell"] }],
            "limitations": [{ "region": "knee", "severity": "modify", "active": true }]
        }))
        .unwrap();
        plan.normalize();
        assert!(fields(&plan).is_empty());
        assert_eq!(plan.locations[0].sizes, GearSizes::default());
        assert!(
            plan.locations[0].without.is_empty(),
            "nobody said there is no chair"
        );
        // Gear that is there after all is no longer missing.
        plan.locations[0].without = [
            ExerciseEquipment::Kettlebell,
            ExerciseEquipment::SturdyChair,
        ]
        .into();
        plan.normalize();
        assert_eq!(
            plan.locations[0].without,
            [ExerciseEquipment::SturdyChair].into()
        );
        assert!(plan.ability.is_empty() && plan.targets.is_empty());
        assert_eq!(plan.limitations[0].note, None);
    }

    #[test]
    fn sizes_need_their_gear_a_weight_and_no_repeats() {
        use ExerciseEquipment::*;
        let sizes = |equipment: &[ExerciseEquipment], sizes: GearSizes| {
            let mut plan = valid();
            plan.locations[0].equipment = equipment.iter().copied().collect();
            plan.locations[0].sizes = sizes;
            plan.normalize();
            let prefix = "locations[0].sizes.";
            fields(&plan)
                .into_iter()
                .map(|field| field.strip_prefix(prefix).unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        let bells = GearSizes {
            // The same weight in pounds and kilograms is two different bells.
            kettlebells: vec![
                piece(53.0, Units::Lb, None),
                piece(16.0, Units::Kg, Some(2)),
                piece(35.0, Units::Lb, Some(1)),
            ],
            ..GearSizes::default()
        };
        assert!(sizes(&[Kettlebell], bells.clone()).is_empty());
        assert_eq!(sizes(&[Dumbbells], bells.clone()), ["kettlebells"]);
        let mut sorted = bells;
        sorted.normalize();
        assert_eq!(
            sorted
                .kettlebells
                .iter()
                .map(|b| b.weight)
                .collect::<Vec<_>>(),
            [35.0, 16.0, 53.0]
        );

        let bad = GearSizes {
            kettlebells: vec![
                piece(0.0, Units::Lb, None),
                piece(20.0, Units::Kg, Some(0)),
                piece(53.0, Units::Lb, None),
                piece(53.0, Units::Lb, Some(1)),
                piece(140.0, Units::Kg, None),
            ],
            dumbbell_range: Some(WeightRange {
                min: 50.0,
                max: 5.0,
                step: 5.0,
                unit: Units::Lb,
                adjustable: true,
                count: Some(2),
            }),
            bars: vec![Bar {
                kind: BarKind::EzBar,
                piece: piece(25.0, Units::Lb, None),
            }],
            bands: [BandLevel::Light].into(),
            vest: Some(Vest {
                weight: 20.0,
                unit: Units::Lb,
                step: Some(25.0),
            }),
            ..GearSizes::default()
        };
        assert_eq!(
            sizes(&[Kettlebell, Dumbbells, Barbell, WeightedVest], bad),
            [
                "kettlebells[0]",
                "kettlebells[1]",
                "kettlebells[3]",
                "kettlebells[4]",
                "dumbbellRange",
                "bars[0]",
                "bands",
                "vest"
            ]
        );
    }

    #[test]
    fn ability_targets_and_notes_are_checked_and_a_past_day_is_kept() {
        let mut plan = valid();
        let ability = |reps| Ability {
            reps,
            answered_on: None,
        };
        plan.ability.insert(AbilityMove::PullUps, ability(Some(0)));
        plan.ability.insert(AbilityMove::PushUps, ability(None));
        let target = |id: &str, measure| Target {
            exercise_id: id.into(),
            measure,
            by: Some(jiff::civil::date(2001, 1, 1)),
        };
        plan.targets = vec![target("pushups", None)];
        plan.limitations = vec![Limitation {
            region: LimitationRegion::Knee,
            severity: Severity::Modify,
            active: true,
            note: Some("  Fine on stairs ".into()),
        }];
        plan.normalize();
        assert!(fields(&plan).is_empty());
        assert_eq!(plan.limitations[0].note.as_deref(), Some("Fine on stairs"));

        plan.ability
            .insert(AbilityMove::PushUps, ability(Some(501)));
        plan.targets = vec![
            target("pushups", Some(Measure::Reps { reps: 0 })),
            target("pushups", None),
            target("nope", None),
        ];
        plan.limitations[0].note = Some("x".repeat(201));
        assert_eq!(
            fields(&plan),
            [
                "ability.pushUps",
                "targets[0].measure",
                "targets[1].exerciseId",
                "targets[2].exerciseId",
                "limitations[0].note"
            ]
        );
    }

    #[test]
    fn a_complete_plan_is_valid_and_each_rule_names_its_field() {
        assert!(fields(&valid()).is_empty());

        let mut plan = valid();
        plan.days_per_week = Some(8);
        plan.session_minutes = Some(5);
        plan.default_rest_sec = Some(5);
        plan.exercise_prefs
            .insert("nope".into(), ExercisePref::Exclude);
        plan.exercise_prefs
            .insert("pushups".into(), ExercisePref::Prefer);
        plan.limitations = vec![
            Limitation {
                region: LimitationRegion::Knee,
                severity: Severity::Modify,
                active: true,
                note: None,
            };
            2
        ];
        assert_eq!(
            fields(&plan),
            [
                "daysPerWeek",
                "sessionMinutes",
                "defaultRestSec",
                "limitations[1].region",
                "exercisePrefs.nope"
            ]
        );

        let mut days = valid();
        days.days_per_week = Some(3);
        days.preferred_days = [Weekday::Mon].into();
        assert_eq!(fields(&days), ["preferredDays"]);
        days.preferred_days.extend([Weekday::Wed, Weekday::Fri]);
        assert!(fields(&days).is_empty());
    }

    #[test]
    fn locations_need_one_default_and_unique_clean_ids_and_names() {
        let mut none = valid();
        none.locations.clear();
        assert!(fields(&none).is_empty());

        let mut two_defaults = valid();
        two_defaults.locations.push(Location {
            id: "home".into(),
            ..gym(true)
        });
        assert_eq!(fields(&two_defaults), ["locations", "locations[1].name"]);

        let mut bad = valid();
        bad.locations.push(Location {
            id: "Gym 2".into(),
            name: String::new(),
            ..gym(false)
        });
        bad.locations.push(gym(false));
        assert_eq!(
            fields(&bad),
            [
                "locations[1].id",
                "locations[1].name",
                "locations[2].id",
                "locations[2].name"
            ]
        );
    }

    #[test]
    fn presets_pre_check_library_equipment() {
        let gym = LocationPreset::CommercialGym.equipment();
        assert!(gym.equipment.contains(&ExerciseEquipment::SquatRack));
        assert!(!gym.equipment.contains(&ExerciseEquipment::BodyOnly));
        assert_eq!(
            LocationPreset::HomeGym.equipment().equipment,
            [
                ExerciseEquipment::Dumbbells,
                ExerciseEquipment::Bands,
                ExerciseEquipment::Bench,
                ExerciseEquipment::PullUpBar
            ]
            .into()
        );
        assert!(LocationPreset::Bodyweight.equipment().equipment.is_empty());
    }
}
