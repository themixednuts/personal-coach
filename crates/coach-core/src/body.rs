//! Body weight domain rules and deterministic trend math.
//!
//! Weights are stored as integer tenths of a pound (`weight_tenths_lb`) so deltas and ranges
//! never accumulate floating-point drift. Trend statistics (`min_lb`, `max_lb`, `avg_7d_lb`,
//! `delta_7d_lb`, `delta_30d_lb`, and rolling trend points) are never invented when fewer than
//! two real measurements exist.

use std::collections::HashMap;

use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

/// Permissions the owner allows Personal Coach to read from Apple Health.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HealthReadPrefs {
    #[serde(default)]
    pub weight: bool,
    #[serde(default)]
    pub workouts: bool,
    #[serde(default)]
    pub heart_rate: bool,
    #[serde(default)]
    pub active_energy: bool,
}

/// Permissions the owner allows Personal Coach to write back to Apple Health.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HealthWritePrefs {
    #[serde(default)]
    pub weight: bool,
    #[serde(default)]
    pub workouts: bool,
    #[serde(default)]
    pub food: bool,
}

/// Read-only Apple Health Clinical Records (`HKClinicalType`) permissions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HealthRecordsPrefs {
    #[serde(default)]
    pub allergies: bool,
    #[serde(default)]
    pub medications: bool,
    #[serde(default)]
    pub lab_results: bool,
    #[serde(default)]
    pub conditions: bool,
}

/// 1.0 lb in tenths of a pound.
pub const MIN_WEIGHT_TENTHS_LB: u32 = 10;
/// 1500.0 lb in tenths of a pound.
pub const MAX_WEIGHT_TENTHS_LB: u32 = 15_000;
const LB_PER_KG: f64 = 2.204_622_621_85;

/// Converts a pound reading to integer tenths of a pound, refusing non-finite or out-of-range
/// values.
pub fn parse_weight_lb(lb: f64) -> Result<u32, &'static str> {
    if !lb.is_finite() {
        return Err("Enter a weight between 1 and 1500 lb.");
    }
    let tenths = (lb * 10.0).round();
    if !(f64::from(MIN_WEIGHT_TENTHS_LB)..=f64::from(MAX_WEIGHT_TENTHS_LB)).contains(&tenths) {
        return Err("Enter a weight between 1 and 1500 lb.");
    }
    Ok(tenths as u32)
}

/// Converts a kilogram reading to integer tenths of a pound using the exact international pound
/// factor (`1 kg = 2.20462262185 lb`).
pub fn parse_weight_kg(kg: f64) -> Result<u32, &'static str> {
    if !kg.is_finite() || kg <= 0.0 {
        return Err("Enter a weight between 0.5 and 680 kg.");
    }
    parse_weight_lb(kg * LB_PER_KG).map_err(|_| "Enter a weight between 0.5 and 680 kg.")
}

pub fn tenths_to_lb(tenths: u32) -> f64 {
    f64::from(tenths) / 10.0
}

pub fn delta_tenths_to_lb(delta_tenths: i64) -> f64 {
    (delta_tenths as f64) / 10.0
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WeightSample {
    pub id: String,
    pub weight_tenths_lb: u32,
    pub measured_at: Timestamp,
    pub measured_at_text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeightLatest {
    pub id: String,
    pub weight_lb: f64,
    pub weight_tenths_lb: u32,
    pub measured_at: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrendPoint {
    pub id: String,
    pub measured_at: String,
    pub weight_lb: f64,
    /// Mean of readings within `[measured_at - 7 days, measured_at]`, omitted until at least
    /// two readings exist in that window.
    pub rolling_7d_lb: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeightTrend {
    pub count: usize,
    pub latest: Option<WeightLatest>,
    /// Mean over `[latest - 7 days, latest]` when at least 2 readings exist in that window.
    pub avg_7d_lb: Option<f64>,
    /// `latest - earliest` within `[latest - 7 days, latest]` when at least 2 readings exist.
    pub delta_7d_lb: Option<f64>,
    /// `latest - earliest` within `[latest - 30 days, latest]` when at least 2 readings exist.
    pub delta_30d_lb: Option<f64>,
    /// Minimum across active readings when `count >= 2`.
    pub min_lb: Option<f64>,
    /// Maximum across active readings when `count >= 2`.
    pub max_lb: Option<f64>,
    /// Chronological readings for charting; empty when `count < 2`.
    pub points: Vec<TrendPoint>,
}

/// Computes truthful trend statistics and per-entry deltas (each entry minus the immediately
/// preceding chronological reading). Never invents trend values when fewer than 2 points exist.
pub fn compute_trend(samples: &[WeightSample]) -> (WeightTrend, HashMap<String, Option<f64>>) {
    let mut ordered: Vec<&WeightSample> = samples.iter().collect();
    ordered.sort_by(|a, b| (a.measured_at, &a.id).cmp(&(b.measured_at, &b.id)));

    let count = ordered.len();
    let mut deltas: HashMap<String, Option<f64>> = HashMap::with_capacity(count);
    for (idx, sample) in ordered.iter().enumerate() {
        let delta = if idx == 0 {
            None
        } else {
            let prev = ordered[idx - 1];
            Some(delta_tenths_to_lb(
                i64::from(sample.weight_tenths_lb) - i64::from(prev.weight_tenths_lb),
            ))
        };
        deltas.insert(sample.id.clone(), delta);
    }

    let Some(last) = ordered.last().copied() else {
        return (WeightTrend::default(), deltas);
    };

    let latest = Some(WeightLatest {
        id: last.id.clone(),
        weight_lb: tenths_to_lb(last.weight_tenths_lb),
        weight_tenths_lb: last.weight_tenths_lb,
        measured_at: last.measured_at_text.clone(),
    });

    if count < 2 {
        return (
            WeightTrend {
                count,
                latest,
                avg_7d_lb: None,
                delta_7d_lb: None,
                delta_30d_lb: None,
                min_lb: None,
                max_lb: None,
                points: Vec::new(),
            },
            deltas,
        );
    }

    let min_tenths = ordered
        .iter()
        .map(|sample| sample.weight_tenths_lb)
        .min()
        .unwrap_or(last.weight_tenths_lb);
    let max_tenths = ordered
        .iter()
        .map(|sample| sample.weight_tenths_lb)
        .max()
        .unwrap_or(last.weight_tenths_lb);

    let (avg_7d_lb, delta_7d_lb) = window_stats(&ordered, last, 7);
    let (_, delta_30d_lb) = window_stats(&ordered, last, 30);

    let seven_days = SignedDuration::from_hours(7 * 24);
    let mut points = Vec::with_capacity(count);
    let mut left = 0usize;
    let mut rolling_sum: u64 = 0;
    for (right, sample) in ordered.iter().enumerate() {
        rolling_sum += u64::from(sample.weight_tenths_lb);
        let cutoff = sample.measured_at.checked_sub(seven_days).ok();
        while left < right && cutoff.is_some_and(|bound| ordered[left].measured_at < bound) {
            rolling_sum -= u64::from(ordered[left].weight_tenths_lb);
            left += 1;
        }
        let window_len = right - left + 1;
        let rolling_7d_lb =
            (window_len >= 2).then(|| ((rolling_sum as f64 / window_len as f64).round()) / 10.0);
        points.push(TrendPoint {
            id: sample.id.clone(),
            measured_at: sample.measured_at_text.clone(),
            weight_lb: tenths_to_lb(sample.weight_tenths_lb),
            rolling_7d_lb,
        });
    }

    (
        WeightTrend {
            count,
            latest,
            avg_7d_lb,
            delta_7d_lb,
            delta_30d_lb,
            min_lb: Some(tenths_to_lb(min_tenths)),
            max_lb: Some(tenths_to_lb(max_tenths)),
            points,
        },
        deltas,
    )
}

fn window_stats(
    ordered: &[&WeightSample],
    last: &WeightSample,
    days: i64,
) -> (Option<f64>, Option<f64>) {
    let Ok(cutoff) = last
        .measured_at
        .checked_sub(SignedDuration::from_hours(days * 24))
    else {
        return (None, None);
    };
    let mut first: Option<&WeightSample> = None;
    let mut sum_tenths: u64 = 0;
    let mut n: usize = 0;
    for &sample in ordered {
        if sample.measured_at >= cutoff {
            if first.is_none() {
                first = Some(sample);
            }
            sum_tenths += u64::from(sample.weight_tenths_lb);
            n += 1;
        }
    }
    if n < 2 {
        return (None, None);
    }
    let avg = ((sum_tenths as f64 / n as f64).round()) / 10.0;
    let delta = first.map(|earliest| {
        delta_tenths_to_lb(i64::from(last.weight_tenths_lb) - i64::from(earliest.weight_tenths_lb))
    });
    (Some(avg), delta)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(id: &str, tenths: u32, iso: &str) -> WeightSample {
        WeightSample {
            id: id.to_owned(),
            weight_tenths_lb: tenths,
            measured_at: iso.parse().unwrap(),
            measured_at_text: iso.to_owned(),
        }
    }

    #[test]
    fn empty_and_single_point_never_invent_trend_stats() {
        let (empty, deltas) = compute_trend(&[]);
        assert_eq!(empty.count, 0);
        assert!(empty.latest.is_none());
        assert!(empty.avg_7d_lb.is_none());
        assert!(empty.delta_7d_lb.is_none());
        assert!(empty.delta_30d_lb.is_none());
        assert!(empty.min_lb.is_none());
        assert!(empty.max_lb.is_none());
        assert!(empty.points.is_empty());
        assert!(deltas.is_empty());

        let one = [sample("w1", 1824, "2026-12-03T12:00:00.000Z")];
        let (single, deltas) = compute_trend(&one);
        assert_eq!(single.count, 1);
        assert_eq!(single.latest.as_ref().unwrap().weight_lb, 182.4);
        assert!(single.avg_7d_lb.is_none());
        assert!(single.delta_7d_lb.is_none());
        assert!(single.delta_30d_lb.is_none());
        assert!(single.min_lb.is_none());
        assert!(single.max_lb.is_none());
        assert!(single.points.is_empty());
        assert_eq!(deltas.get("w1"), Some(&None));
    }

    #[test]
    fn multi_point_trend_sorts_inputs_and_respects_7d_and_30d_windows() {
        // Deliberately unsorted.
        let samples = [
            sample("w3", 1805, "2026-12-03T12:00:00.000Z"),
            sample("w1", 1840, "2026-11-10T12:00:00.000Z"), // 23 days before w3
            sample("w2", 1817, "2026-11-29T12:00:00.000Z"), // 4 days before w3
        ];
        let (trend, deltas) = compute_trend(&samples);
        assert_eq!(trend.count, 3);
        assert_eq!(trend.latest.as_ref().unwrap().id, "w3");
        assert_eq!(trend.latest.as_ref().unwrap().weight_lb, 180.5);
        assert_eq!(trend.min_lb, Some(180.5));
        assert_eq!(trend.max_lb, Some(184.0));
        // 7d window includes w2 (181.7) and w3 (180.5): avg = 181.1, delta = -1.2
        assert_eq!(trend.avg_7d_lb, Some(181.1));
        assert_eq!(trend.delta_7d_lb, Some(-1.2));
        // 30d window includes w1 (184.0), w2, w3: delta = 180.5 - 184.0 = -3.5
        assert_eq!(trend.delta_30d_lb, Some(-3.5));

        assert_eq!(deltas.get("w1"), Some(&None));
        assert_eq!(deltas.get("w2"), Some(&Some(-2.3)));
        assert_eq!(deltas.get("w3"), Some(&Some(-1.2)));

        // Rolling 7d is None for w1 (only 1 point) and w2 (w1 is 19 days earlier), Some for w3.
        assert_eq!(trend.points.len(), 3);
        assert_eq!(trend.points[0].rolling_7d_lb, None);
        assert_eq!(trend.points[1].rolling_7d_lb, None);
        assert_eq!(trend.points[2].rolling_7d_lb, Some(181.1));
    }

    #[test]
    fn sparse_points_outside_7d_window_omit_7d_stats_but_keep_30d_and_range() {
        let samples = [
            sample("w1", 1850, "2026-11-13T12:00:00.000Z"), // 20 days ago
            sample("w2", 1825, "2026-12-03T12:00:00.000Z"),
        ];
        let (trend, _) = compute_trend(&samples);
        assert_eq!(trend.count, 2);
        assert_eq!(trend.min_lb, Some(182.5));
        assert_eq!(trend.max_lb, Some(185.0));
        assert_eq!(trend.avg_7d_lb, None);
        assert_eq!(trend.delta_7d_lb, None);
        assert_eq!(trend.delta_30d_lb, Some(-2.5));
    }

    #[test]
    fn points_older_than_30_days_omit_both_window_deltas() {
        let samples = [
            sample("w1", 1900, "2026-10-01T12:00:00.000Z"),
            sample("w2", 1820, "2026-12-03T12:00:00.000Z"),
        ];
        let (trend, _) = compute_trend(&samples);
        assert_eq!(trend.min_lb, Some(182.0));
        assert_eq!(trend.max_lb, Some(190.0));
        assert_eq!(trend.avg_7d_lb, None);
        assert_eq!(trend.delta_7d_lb, None);
        assert_eq!(trend.delta_30d_lb, None);
    }

    #[test]
    fn weight_parsing_validates_bounds_and_converts_kg_exactly() {
        assert_eq!(parse_weight_lb(182.36), Ok(1824));
        assert_eq!(parse_weight_lb(1.0), Ok(10));
        assert_eq!(parse_weight_lb(1500.0), Ok(15_000));
        assert!(parse_weight_lb(0.0).is_err());
        assert!(parse_weight_lb(-5.0).is_err());
        assert!(parse_weight_lb(1500.1).is_err());
        assert!(parse_weight_lb(f64::NAN).is_err());

        // 80 kg = 176.3698... lb -> 176.4 lb = 1764 tenths
        assert_eq!(parse_weight_kg(80.0), Ok(1764));
        assert!(parse_weight_kg(0.0).is_err());
        assert!(parse_weight_kg(f64::INFINITY).is_err());
    }
}
