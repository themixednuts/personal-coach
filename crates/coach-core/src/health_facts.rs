//! What Apple Health says about each day, for whatever plans with it: Train, Food, Today.
//!
//! These are measured facts, not a judgement: there is no score for readiness, recovery or health
//! here, and none is to be made of them. `None` always means that nothing was measured, never
//! zero, and whoever reads it has to work without it.

use jiff::{Timestamp, civil::Date};
use serde::{Deserialize, Serialize};

pub mod days;

/// The latest days, and what is usual for this owner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthFacts {
    /// Oldest first and without gaps: a day nothing was measured on is there, empty. The last one
    /// is today.
    pub days: Vec<HealthDay>,
    pub usual: Usual,
}

/// One day, from midnight to midnight where the owner was.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthDay {
    pub day: Date,
    /// Its totals can still grow: it is today, or the phone hasn't sent all of it yet. Don't
    /// compare them with `Usual`. Its night is told only when it is over and all here, so that can
    /// be compared.
    pub partial: bool,
    /// The night that ended on this day. `None` also when only a nap was recorded.
    pub sleep: Option<Night>,
    /// As Apple Health works it out, the latest of the day.
    pub resting_bpm: Option<u32>,
    /// Heart rate variability (SDNN), the average of the day.
    pub hrv_ms: Option<u32>,
    /// Counted once where an iPhone and a Watch both recorded them, like the next two.
    pub steps: Option<u32>,
    pub active_kcal: Option<u32>,
    /// Apple Health records nothing on a day without exercise, so that is `None` too.
    pub exercise_min: Option<u32>,
    pub heart_rate: Option<HeartRate>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Night {
    pub fell_asleep_at: Timestamp,
    pub woke_at: Timestamp,
    /// Without the time awake in between, and without naps.
    pub asleep_min: u32,
    /// `None`: the device that recorded this night doesn't tell stages apart.
    pub stages: Option<Stages>,
    /// Asleep at other times of this day.
    pub nap_min: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stages {
    pub core_min: u32,
    pub deep_min: u32,
    pub rem_min: u32,
    pub awake_min: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeartRate {
    pub lowest: u32,
    /// Over the day, so a workout with a reading every few seconds doesn't outweigh the rest.
    pub average: u32,
    pub highest: u32,
}

/// This owner's own usual range of each measure over recent weeks, from whole days only. `None`
/// until there are enough of them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Usual {
    pub asleep_min: Option<UsualRange>,
    pub resting_bpm: Option<UsualRange>,
    pub hrv_ms: Option<UsualRange>,
    pub steps: Option<UsualRange>,
    pub active_kcal: Option<UsualRange>,
    pub exercise_min: Option<UsualRange>,
}

/// Half of the days lie from `low` to `high`, a quarter below and a quarter above.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsualRange {
    pub low: u32,
    pub middle: u32,
    pub high: u32,
    /// How many days it is from.
    pub days: u32,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn what_wasnt_measured_is_null_and_never_zero() {
        let day = HealthDay {
            day: "2026-12-20".parse().unwrap(),
            partial: false,
            sleep: None,
            resting_bpm: Some(54),
            hrv_ms: None,
            steps: None,
            active_kcal: None,
            exercise_min: Some(0),
            heart_rate: None,
        };
        let sent = json!({
            "day": "2026-12-20", "partial": false, "sleep": null, "restingBpm": 54, "hrvMs": null,
            "steps": null, "activeKcal": null, "exerciseMin": 0, "heartRate": null,
        });
        assert_eq!(serde_json::to_value(&day).unwrap(), sent);
        assert_eq!(serde_json::from_value::<HealthDay>(sent).unwrap(), day);
    }
}
