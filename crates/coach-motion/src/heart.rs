//! Heart rate before, during and after the set.

use crate::input::HeartRateSample;
use crate::measured::{Measured, MetricSource, UnmeasuredReason};
use crate::settings::Settings;

const RECOVERY_MS: i64 = 60_000;

pub(crate) struct HeartRate {
    pub start: Measured<f32>,
    pub peak: Measured<f32>,
    pub recovery: Measured<f32>,
}

pub(crate) fn measure(
    samples: &[HeartRateSample],
    start_ms: i64,
    end_ms: i64,
    settings: &Settings,
) -> HeartRate {
    let mut samples: Vec<(i64, f64)> = samples
        .iter()
        .filter(|sample| sample.bpm_tenths > 0)
        .map(|sample| (i64::from(sample.t_ms), f64::from(sample.bpm_tenths) / 10.0))
        .collect();
    samples.sort_by_key(|sample| sample.0);
    if samples.is_empty() {
        let none = Measured::missing(UnmeasuredReason::NoWatchHr);
        return HeartRate {
            start: none,
            peak: none,
            recovery: none,
        };
    }
    let bpm = |value: Option<f64>| match value {
        Some(value) => Measured::new(value as f32, MetricSource::WatchHr, 1.0),
        None => Measured::missing(UnmeasuredReason::HeartRateGap),
    };

    let start = samples
        .iter()
        .rfind(|(t, _)| (start_ms - settings.hr_max_gap_ms..=start_ms).contains(t))
        .map(|sample| sample.1);

    // The rate peaks a little after the effort does, and the sensor lags further.
    let peak = watched(&samples, start_ms, end_ms, settings.hr_max_gap_ms)
        .then(|| {
            samples
                .iter()
                .filter(|(t, _)| (start_ms..=end_ms + settings.hr_peak_lag_ms).contains(t))
                .map(|sample| sample.1)
                .max_by(f64::total_cmp)
        })
        .flatten();

    // Peak minus the rate one minute after stopping: Cole et al. 1999,
    // doi:10.1056/NEJM199910283411804. Negative when it rose instead.
    let after = end_ms + RECOVERY_MS;
    let recovered = samples
        .iter()
        .filter(|(t, _)| (t - after).abs() <= settings.hr_recovery_tolerance_ms)
        .min_by_key(|(t, _)| (t - after).abs())
        .map(|sample| sample.1);

    HeartRate {
        start: bpm(start),
        peak: bpm(peak),
        recovery: bpm(peak.zip(recovered).map(|(peak, after)| peak - after)),
    }
}

/// Whether no part of the set went longer than `max_gap` without a reading, so that the peak
/// can't have been missed.
fn watched(samples: &[(i64, f64)], start_ms: i64, end_ms: i64, max_gap: i64) -> bool {
    let mut last = None;
    for &(t, _) in samples.iter().filter(|(t, _)| *t <= end_ms + max_gap) {
        if t >= start_ms && last.unwrap_or(start_ms) < end_ms {
            let since = last.map_or(start_ms, |last: i64| last.max(start_ms));
            if t - since > max_gap {
                return false;
            }
        }
        last = Some(t);
    }
    last.is_some_and(|last| last >= start_ms && end_ms - last <= max_gap)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(points: &[(i32, u16)]) -> Vec<HeartRateSample> {
        points
            .iter()
            .map(|&(seconds, bpm)| HeartRateSample {
                t_ms: seconds * 1000,
                bpm_tenths: bpm * 10,
            })
            .collect()
    }

    fn run(points: &[(i32, u16)]) -> [Result<f32, UnmeasuredReason>; 3] {
        let hr = measure(&series(points), 0, 30_000, &Settings::default());
        [hr.start, hr.peak, hr.recovery]
            .map(|m| m.value().copied().ok_or_else(|| m.reason().unwrap()))
    }

    #[test]
    fn start_peak_and_recovery_come_from_the_right_samples() {
        let mut points = vec![(-40, 90), (-4, 112), (1, 114)];
        points.extend((1..=6).map(|i| (i * 5, 120 + i as u16 * 5)));
        points.extend([(38, 156), (60, 140), (92, 128), (120, 100)]);
        assert_eq!(run(&points), [Ok(112.0), Ok(156.0), Ok(28.0)]);
    }

    #[test]
    fn missing_readings_are_not_zero() {
        use UnmeasuredReason::{HeartRateGap, NoWatchHr};
        assert_eq!(run(&[]), [Err(NoWatchHr); 3]);
        assert_eq!(run(&[(5, 0), (10, 0)]), [Err(NoWatchHr); 3]);
        // Only a stale reading before, and the Watch dropped out for 20 s during the set.
        assert_eq!(
            run(&[(-60, 90), (2, 120), (25, 150)]),
            [Err(HeartRateGap); 3]
        );
        // The set was watched, but nobody waited a minute.
        assert_eq!(
            run(&[(-1, 100), (10, 120), (20, 130), (29, 140)]),
            [Ok(100.0), Ok(140.0), Err(HeartRateGap)]
        );
    }
}
