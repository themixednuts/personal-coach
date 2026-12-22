//! Vertical wrist velocity from the Watch, for when the camera can't give distances.

use crate::input::WatchImuSample;
use crate::kinematics::{dot, unit};
use crate::measured::UnmeasuredReason;
use crate::settings::Settings;

/// Standard gravity, by definition.
const G: f64 = 9.806_65;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Lift {
    pub mean_m_s: f64,
    pub peak_m_s: f64,
    pub distance_m: f64,
    pub coverage: f64,
}

/// Upward acceleration in m/s².
///
/// Core Motion's `userAcceleration` points against the real acceleration: it is negative while
/// the device accelerates upwards (Apple, Bubble Level sample). In free fall the accelerometer
/// reads 0 = `gravity` + `userAcceleration`, which gives the same sign. So the part along
/// `gravity`, which points down, is the upward acceleration.
fn upward(sample: &WatchImuSample) -> Option<f64> {
    let down = unit(sample.gravity.map(f64::from))?;
    let up = dot(sample.user_accel_g.map(f64::from), down) * G;
    up.is_finite().then_some(up)
}

/// Integrates from one turnaround to the next, where the wrist is still, and takes out the
/// velocity left at the end as a straight line (a constant sensor offset produces exactly
/// that). The mean and peak are for `moving`, the part between the pauses.
pub(crate) fn lift(
    samples: &[WatchImuSample],
    turnarounds: (i64, i64),
    moving: (i64, i64),
    settings: &Settings,
) -> Result<Lift, UnmeasuredReason> {
    let (from, to) = turnarounds;
    let mut points: Vec<(i64, f64)> = samples
        .iter()
        .filter(|s| (from..=to).contains(&i64::from(s.t_ms)))
        .filter_map(|s| Some((i64::from(s.t_ms), upward(s)?)))
        .collect();
    points.sort_by_key(|point| point.0);
    points.dedup_by_key(|point| point.0);
    let (Some(&first), Some(&last)) = (points.first(), points.last()) else {
        return Err(UnmeasuredReason::NoWatchImu);
    };
    let gap = points
        .windows(2)
        .map(|pair| pair[1].0 - pair[0].0)
        .chain([first.0 - from, to - last.0])
        .max();
    if gap.is_none_or(|gap| gap > settings.max_imu_gap_ms) {
        return Err(UnmeasuredReason::NoWatchImu);
    }

    let mut velocity = vec![(first.0, 0.0)];
    let mut v = 0.0;
    for pair in points.windows(2) {
        v += (pair[0].1 + pair[1].1) / 2.0 * seconds(pair[0].0, pair[1].0);
        velocity.push((pair[1].0, v));
    }
    if v.abs() > settings.max_imu_residual_m_s {
        return Err(UnmeasuredReason::ImuDriftTooHigh);
    }
    let total = seconds(first.0, last.0);
    for (t, value) in &mut velocity {
        *value -= v * seconds(first.0, *t) / total;
    }

    let (mut distance, mut moved, mut peak) = (0.0, 0.0, f64::MIN);
    let (mut start, mut end) = (moving.1, moving.0);
    for pair in velocity.windows(2) {
        let step = (pair[0].1 + pair[1].1) / 2.0 * seconds(pair[0].0, pair[1].0);
        distance += step;
        if pair[0].0 >= moving.0 && pair[1].0 <= moving.1 {
            moved += step;
            peak = peak.max(pair[0].1).max(pair[1].1);
            start = start.min(pair[0].0);
            end = end.max(pair[1].0);
        }
    }
    if end <= start {
        return Err(UnmeasuredReason::NoWatchImu);
    }
    let mut intervals: Vec<i64> = points.windows(2).map(|p| p[1].0 - p[0].0).collect();
    intervals.sort_unstable();
    let expected = (to - from) / intervals[intervals.len() / 2].max(1);
    Ok(Lift {
        mean_m_s: moved / seconds(start, end),
        peak_m_s: peak,
        distance_m: distance,
        coverage: (points.len() as f64 / expected.max(1) as f64).min(1.0),
    })
}

fn seconds(from_ms: i64, to_ms: i64) -> f64 {
    (to_ms - from_ms) as f64 / 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    /// A 0.4 m lift in 1 s with a half-cosine profile: mean 0.4 m/s, peak 0.2π m/s.
    /// The wrist turns while lifting. `bias_g` is a constant sensor offset along gravity.
    fn samples(bias_g: f64) -> Vec<WatchImuSample> {
        (0..=100)
            .map(|i| {
                let t = f64::from(i) / 100.0;
                let up = 0.2 * PI * PI * libm::cos(PI * t) / G;
                let turn = 1.2 * t;
                // Gravity as the turning Watch sees it. Core Motion reports upward
                // acceleration along it.
                let down = [libm::sin(turn), 0.0, -libm::cos(turn)];
                WatchImuSample {
                    t_ms: i * 10,
                    user_accel_g: down.map(|v| (v * (up + bias_g)) as f32),
                    gravity: down.map(|v| v as f32),
                    rotation_rad_s: [0.0, 1.2, 0.0],
                }
            })
            .collect()
    }

    fn run(samples: &[WatchImuSample]) -> Result<Lift, UnmeasuredReason> {
        lift(samples, (0, 1000), (0, 1000), &Settings::default())
    }

    #[test]
    fn a_known_lift_is_measured_through_wrist_turn_and_offset() {
        for bias in [0.0, 0.01, -0.01] {
            let lift = run(&samples(bias)).unwrap();
            assert!((lift.mean_m_s - 0.4).abs() < 0.002, "{bias} {lift:?}");
            assert!((lift.peak_m_s - 0.2 * PI).abs() < 0.002, "{bias} {lift:?}");
            assert!((lift.distance_m - 0.4).abs() < 0.002, "{bias} {lift:?}");
        }
    }

    #[test]
    fn drift_and_missing_samples_are_refused() {
        // 0.02 g for one second leaves 0.196 m/s.
        assert_eq!(run(&samples(0.02)), Err(UnmeasuredReason::ImuDriftTooHigh));
        let mut gap = samples(0.0);
        gap.drain(40..50);
        assert_eq!(run(&gap), Err(UnmeasuredReason::NoWatchImu));
        assert_eq!(run(&[]), Err(UnmeasuredReason::NoWatchImu));
        let mut broken = samples(0.0);
        for sample in &mut broken {
            sample.gravity = [f32::NAN; 3];
        }
        assert_eq!(run(&broken), Err(UnmeasuredReason::NoWatchImu));
    }

    /// Dropping the Watch: it accelerates down at 1 g and the accelerometer reads nothing.
    #[test]
    fn free_fall_has_the_right_sign() {
        let sample = WatchImuSample {
            t_ms: 0,
            user_accel_g: [0.0, 0.0, 1.0],
            gravity: [0.0, 0.0, -1.0],
            rotation_rad_s: [0.0; 3],
        };
        assert_eq!(upward(&sample), Some(-G));
    }
}
