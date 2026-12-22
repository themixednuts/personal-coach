//! Fitness "My Plan" setup: goal, experience, schedule, named locations with
//! library equipment, limitations, exercise preferences and defaults. The server stores one
//! document with an optimistic version.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::exercises::ExerciseEquipment;

pub const MAX_LOCATIONS: usize = 12;
pub const MAX_EXERCISE_PREFS: usize = 2000;
pub const SESSION_MINUTES: std::ops::RangeInclusive<u16> = 10..=180;
/// The session-length choices the client offers; any whole minute in `SESSION_MINUTES` is valid.
pub const SESSION_PRESETS: [u16; 6] = [20, 30, 45, 60, 75, 90];
pub const REST_SECONDS: std::ops::RangeInclusive<u16> = 10..=600;
pub const MAX_DUMBBELL_LB: f64 = 300.0;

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

/// Available dumbbells, stored for the client's load entry. The policy never sets loads.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum DumbbellIncrements {
    #[serde(rename_all = "camelCase")]
    Range {
        min_lb: f64,
        max_lb: f64,
        step_lb: f64,
    },
    #[serde(rename_all = "camelCase")]
    List { weights_lb: Vec<f64> },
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
    #[serde(default)]
    pub dumbbell_increments: Option<DumbbellIncrements>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Limitation {
    pub region: LimitationRegion,
    pub severity: Severity,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TrainingPlan {
    pub goal: PlanGoal,
    /// `None` until chosen; the policy then filters as for a beginner.
    pub experience: Option<Experience>,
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
    pub include_warmup: bool,
}

impl Default for TrainingPlan {
    fn default() -> Self {
        Self {
            goal: PlanGoal::default(),
            experience: None,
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

    /// Trims names and ids and sorts dumbbell lists, so equal intent compares equal.
    pub fn normalize(&mut self) {
        for location in &mut self.locations {
            location.id = location.id.trim().to_owned();
            location.name = location.name.trim().to_owned();
            if let Some(DumbbellIncrements::List { weights_lb }) = &mut location.dumbbell_increments
            {
                weights_lb.sort_by(f64::total_cmp);
                weights_lb.dedup();
            }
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
        if self.locations.is_empty() {
            fail("locations".into(), "Add at least one place you train.");
        } else if self.locations.len() > MAX_LOCATIONS {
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
            if let Some(increments) = &location.dumbbell_increments {
                if !location.equipment.contains(&ExerciseEquipment::Dumbbells) {
                    fail(
                        at("dumbbellIncrements"),
                        "Check dumbbells before listing their weights.",
                    );
                } else if !increments.is_valid() {
                    fail(
                        at("dumbbellIncrements"),
                        "List dumbbell weights above 0 and up to 300 lb, lightest to heaviest.",
                    );
                }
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

impl DumbbellIncrements {
    fn is_valid(&self) -> bool {
        let weight = |w: f64| w.is_finite() && w > 0.0 && w <= MAX_DUMBBELL_LB;
        match self {
            Self::Range {
                min_lb,
                max_lb,
                step_lb,
            } => {
                weight(*min_lb)
                    && weight(*max_lb)
                    && min_lb <= max_lb
                    && step_lb.is_finite()
                    && *step_lb > 0.0
            }
            Self::List { weights_lb } => {
                !weights_lb.is_empty()
                    && weights_lb.len() <= 200
                    && weights_lb.iter().all(|w| weight(*w))
            }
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
            dumbbell_increments: None,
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
        doc.plan.locations[0].dumbbell_increments = Some(DumbbellIncrements::Range {
            min_lb: 5.0,
            max_lb: 50.0,
            step_lb: 5.0,
        });
        doc.plan.preferred_days = [Weekday::Mon, Weekday::Thu].into();
        doc.plan.days_per_week = Some(2);
        doc.plan.limitations.push(Limitation {
            region: LimitationRegion::WristElbow,
            severity: Severity::AvoidLoading,
            active: true,
        });
        let json = serde_json::to_value(&doc).unwrap();
        assert_eq!(json["version"], 3);
        assert_eq!(json["splitMode"], "automatic");
        assert_eq!(json["preferredDays"], serde_json::json!(["mon", "thu"]));
        assert_eq!(json["locations"][0]["isDefault"], true);
        assert_eq!(json["locations"][0]["dumbbellIncrements"]["stepLb"], 5.0);
        assert_eq!(json["limitations"][0]["region"], "wristElbow");
        assert_eq!(json["limitations"][0]["severity"], "avoidLoading");
        assert_eq!(json["includeWarmup"], true);
        let back: PlanVersion = serde_json::from_value(json).unwrap();
        assert_eq!(back, doc);

        let list: DumbbellIncrements =
            serde_json::from_value(serde_json::json!({ "weightsLb": [5, 10, 12.5] })).unwrap();
        assert_eq!(
            list,
            DumbbellIncrements::List {
                weights_lb: vec![5.0, 10.0, 12.5]
            }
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
        assert_eq!(fields(&none), ["locations"]);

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
        bad.locations[0].dumbbell_increments = Some(DumbbellIncrements::Range {
            min_lb: 50.0,
            max_lb: 5.0,
            step_lb: 5.0,
        });
        bad.locations[0]
            .equipment
            .remove(&ExerciseEquipment::Dumbbells);
        bad.locations[2].dumbbell_increments =
            Some(DumbbellIncrements::List { weights_lb: vec![] });
        assert_eq!(
            fields(&bad),
            [
                "locations[0].dumbbellIncrements",
                "locations[1].id",
                "locations[1].name",
                "locations[2].id",
                "locations[2].name",
                "locations[2].dumbbellIncrements"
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
