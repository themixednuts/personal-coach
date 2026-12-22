//! When one phase (lowering or lifting) really starts and ends, and how fast it goes.

use crate::track::{GRID_MS, speed};

/// Progress along one phase from turnaround to turnaround, increasing in its direction.
#[derive(Debug, Clone)]
pub(crate) struct Phase {
    pub start_ms: i64,
    pub progress: Vec<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Moving {
    pub start_ms: i64,
    pub end_ms: i64,
}

impl Moving {
    pub fn duration_ms(self) -> i64 {
        self.end_ms - self.start_ms
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Velocity {
    pub distance: f64,
    pub mean: f64,
    pub peak: f64,
}

impl Phase {
    /// Trims to the lowest and then the highest point, which for a tracked point can come a
    /// moment before or after the joint's.
    pub fn new(start_ms: i64, progress: Vec<f64>) -> Self {
        let mut low = 0;
        for (i, value) in progress.iter().enumerate() {
            if *value < progress[low] {
                low = i;
            }
        }
        let mut high = low;
        for (i, value) in progress.iter().enumerate().skip(low) {
            if *value > progress[high] {
                high = i;
            }
        }
        Self {
            start_ms: start_ms + low as i64 * GRID_MS,
            progress: progress.get(low..=high).unwrap_or_default().to_vec(),
        }
    }

    pub fn range(&self) -> f64 {
        match (self.progress.first(), self.progress.last()) {
            (Some(first), Some(last)) => last - first,
            _ => 0.0,
        }
    }

    /// Drops the pauses at both ends. A pause in the middle stays part of the phase.
    ///
    /// Lifting devices look for the speed crossing 0.05 m/s (Pinzone et al. 2024,
    /// doi:10.70252/mfjk8861). A camera can't: 5 mm of joint noise is about 0.08 m/s of speed
    /// noise, which stops the search too soon. In simulation that made mean velocity read 12 to
    /// 18% high, against 2 to 3% low this way, which `tests/noise_table.rs` prints. Positions survive noise better, so this works back from when the movement passes `level` and four
    /// times `level` of its range. Something accelerating steadily from rest covers four times
    /// the distance in twice the time, so it set off as long before the first mark as the
    /// second came after it.
    ///
    /// For smooth movements this agrees with lowest point to highest point, the reference
    /// definition in Thompson et al. 2020, doi:10.3390/sports8070094.
    pub fn moving(&self, level: f64) -> Moving {
        let last = self.progress.len().saturating_sub(1);
        let at = |i: usize| self.start_ms + i as i64 * GRID_MS;
        let (low, high) = match (self.progress.first(), self.progress.last()) {
            (Some(low), Some(high)) if high > low => (*low, *high),
            _ => {
                return Moving {
                    start_ms: self.start_ms,
                    end_ms: self.start_ms,
                };
            }
        };
        let share = |v: f64| (v - low) / (high - low);
        let start = onset(self.progress.iter().map(|v| share(*v)), level);
        let end = last - onset(self.progress.iter().rev().map(|v| 1.0 - share(*v)), level);
        Moving {
            start_ms: at(start.min(end)),
            end_ms: at(end),
        }
    }

    /// Speed per second between two times within the phase.
    ///
    /// The mean is distance over time, which is the average of the instantaneous velocity.
    pub fn velocity(&self, moving: Moving) -> Option<Velocity> {
        let index = |t: i64| {
            let last = self.progress.len() as i64 - 1;
            ((t - self.start_ms) / GRID_MS).clamp(0, last.max(0)) as usize
        };
        let (from, to) = (index(moving.start_ms), index(moving.end_ms));
        if to <= from {
            return None;
        }
        let distance = self.progress[to] - self.progress[from];
        let seconds = ((to - from) as i64 * GRID_MS) as f64 / 1000.0;
        Some(Velocity {
            distance,
            mean: distance / seconds,
            peak: speed(&self.progress)[from..=to]
                .iter()
                .copied()
                .fold(f64::MIN, f64::max),
        })
    }
}

/// The sample where a rise from 0 to 1 set off.
fn onset(rise: impl Iterator<Item = f64>, level: f64) -> usize {
    let rise: Vec<f64> = rise.collect();
    // Between samples, so that rounding isn't tripled by the subtraction below.
    let crossing = |i: usize, mark: f64| match i.checked_sub(1) {
        Some(before) => before as f64 + (mark - rise[before]) / (rise[i] - rise[before]).max(1e-12),
        None => 0.0,
    };
    // The last time below the first mark, so that a wobble during the pause doesn't count.
    let first = rise.iter().rposition(|v| *v < level).map_or(0, |i| i + 1);
    let Some(second) = (first..rise.len()).find(|i| rise[*i] >= 4.0 * level) else {
        return first;
    };
    let (first, second) = (crossing(first, level), crossing(second, 4.0 * level));
    (2.0 * first - second).max(0.0).round() as usize
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    const LEVEL: f64 = 0.05;

    /// `before` samples still, `profile` over one second, `after` samples still.
    fn phase(before: usize, after: usize, profile: impl Fn(f64) -> f64) -> Phase {
        let mut progress = vec![0.0; before];
        progress.extend((0..=100).map(|i| profile(f64::from(i) / 100.0)));
        progress.extend(vec![profile(1.0); after]);
        Phase {
            start_ms: 0,
            progress,
        }
    }

    #[test]
    fn pauses_at_the_ends_are_dropped_for_every_shape_of_movement() {
        let half_cosine = |t: f64| (1.0 - libm::cos(PI * t)) / 2.0;
        // Up to speed in 0.15 s, steady, and down again: closer to a heavy lift.
        let trapezoid = |t: f64| {
            let ramp = |t: f64| t * t / 0.3;
            let raw = |t: f64| if t < 0.15 { ramp(t) } else { t - 0.075 };
            if t > 0.85 {
                1.0 - ramp(1.0 - t) / 0.85
            } else {
                raw(t) / 0.85
            }
        };
        let min_jerk = |t: f64| t * t * t * (10.0 - 15.0 * t + 6.0 * t * t);
        for (name, moving, within) in [
            ("half cosine", phase(40, 70, half_cosine).moving(LEVEL), 20),
            ("trapezoid", phase(40, 70, trapezoid).moving(LEVEL), 40),
            // Barely moves at first, so it seems to set off a little late.
            ("minimum jerk", phase(40, 70, min_jerk).moving(LEVEL), 60),
        ] {
            assert!((moving.start_ms - 400).abs() <= within, "{name} {moving:?}");
            assert!((moving.end_ms - 1400).abs() <= within, "{name} {moving:?}");
        }
    }

    #[test]
    fn a_pause_in_the_middle_is_part_of_the_phase() {
        // 0.4 s down to half way, 0.2 s still, 0.4 s for the rest.
        let half = |t: f64| (1.0 - libm::cos(PI * t.clamp(0.0, 1.0))) / 4.0;
        let paused = phase(30, 30, |t| half(t / 0.4) + half((t - 0.6) / 0.4));
        let moving = paused.moving(LEVEL);
        assert!((moving.duration_ms() - 1000).abs() <= 20, "{moving:?}");
        let velocity = paused.velocity(moving).unwrap();
        assert!((velocity.mean - 1.0).abs() < 0.03, "{velocity:?}");
        assert!((velocity.peak - PI / 1.6).abs() < 0.03, "{velocity:?}");
    }

    #[test]
    fn nothing_moving_has_no_velocity() {
        let still = Phase::new(0, vec![1.0; 50]);
        assert_eq!(still.range(), 0.0);
        assert_eq!(still.velocity(still.moving(LEVEL)), None);
        assert_eq!(Phase::new(0, Vec::new()).moving(LEVEL).duration_ms(), 0);
    }
}
