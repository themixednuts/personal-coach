//! The change feed's wire contract (`GET /v1/sync/changes`), shared by coach-server and
//! `coach-client`.
//!
//! The feed keeps one entry per entity: its latest change. Read from the start it is a full
//! copy of everything a device mirrors; read from a cursor it is what changed since. Budget
//! data is never in it.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `code` of the 410 for a cursor the server can't continue from. Start again without one.
pub const RESYNC_REQUIRED: &str = "resyncRequired";

/// The entity id of a one-per-owner document (the plan, goals and preferences).
pub const SINGLETON_ID: &str = "1";

/// What a device mirrors. Each record is the JSON its own endpoint returns, without values
/// that depend on other records.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EntityType {
    /// `GET /v1/fitness/plan`.
    TrainingPlan,
    /// `GET /v1/fitness/plan/sessions/{id}`, with the sets logged in it.
    WorkoutSession,
    /// One logged set; its id is the set's `requestId`.
    TrainingSet,
    /// `GET /v1/goals`.
    PersonalGoal,
    /// One diary entry with its day; its id is the entry's `requestId`.
    FoodLog,
    /// One item of `GET /v1/pantry`.
    PantryItem,
    /// One line of `GET /v1/shopping` without `recipeName`.
    ShoppingItem,
    /// `GET /v1/recipes/{id}` without `variations`, `mergeSuggestions` and `nutrition`.
    Recipe,
    /// `GET /v1/career/{id}`, with its activity log.
    CareerLead,
    /// One entry of `GET /v1/body/weight` without `deltaLb`.
    BodyWeight,
    /// A schedule block the owner checked off; its id is the block's.
    ScheduleDone,
    /// One of `devices` in `GET /v1/health/status`.
    HealthDevice,
    /// `GET /v1/preferences`.
    AppPreferences,
}

impl EntityType {
    pub const ALL: [Self; 13] = [
        Self::TrainingPlan,
        Self::WorkoutSession,
        Self::TrainingSet,
        Self::PersonalGoal,
        Self::FoodLog,
        Self::PantryItem,
        Self::ShoppingItem,
        Self::Recipe,
        Self::CareerLead,
        Self::BodyWeight,
        Self::ScheduleDone,
        Self::HealthDevice,
        Self::AppPreferences,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::TrainingPlan => "trainingPlan",
            Self::WorkoutSession => "workoutSession",
            Self::TrainingSet => "trainingSet",
            Self::PersonalGoal => "personalGoal",
            Self::FoodLog => "foodLog",
            Self::PantryItem => "pantryItem",
            Self::ShoppingItem => "shoppingItem",
            Self::Recipe => "recipe",
            Self::CareerLead => "careerLead",
            Self::BodyWeight => "bodyWeight",
            Self::ScheduleDone => "scheduleDone",
            Self::HealthDevice => "healthDevice",
            Self::AppPreferences => "appPreferences",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|entity| entity.as_str() == value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChangeOp {
    /// Created, edited or restored. `record` is the entity as it is now.
    Upsert,
    /// Deleted (or soft-deleted).
    Delete,
}

impl ChangeOp {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Upsert => "upsert",
            Self::Delete => "delete",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub seq: i64,
    /// An `EntityType`, as text: an app older than the server keeps types it doesn't know.
    pub entity_type: String,
    pub entity_id: String,
    pub op: ChangeOp,
    pub changed_at: String,
    pub record: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangePage {
    /// Oldest change first.
    pub changes: Vec<Change>,
    /// Pass as `since` for the next page, or next time. Opaque.
    pub next: String,
    pub has_more: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entity_names_match_their_json() {
        for entity in EntityType::ALL {
            assert_eq!(serde_json::to_value(entity).unwrap(), entity.as_str());
            assert_eq!(EntityType::parse(entity.as_str()), Some(entity));
        }
        assert_eq!(EntityType::parse("budgetOutbox"), None);
        for op in [ChangeOp::Upsert, ChangeOp::Delete] {
            assert_eq!(serde_json::to_value(op).unwrap(), op.as_str());
        }
    }
}
