//! Uneven, gappy samples turned into evenly spaced filtered stretches with explicit gaps.

use crate::filter::low_pass;
use crate::measured::UnmeasuredReason;
use crate::settings::Settings;

/// Spacing of the even grid. The filter needs even spacing, which camera frames don't have.
/// 100 Hz is well above any pose rate and keeps every grid time a whole number of milliseconds.
pub(crate) const GRID_MS: i64 = 10;
pub(crate) const GRID_HZ: f64 = 1000.0 / GRID_MS as f64;

/// One frame's values, or why there are none.
pub(crate) type Observation<const N: usize> = (i64, Result<[f64; N], UnmeasuredReason>);

/// Samples every [`GRID_MS`] from `start_ms`, with no gap longer than the limit.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Stretch<const N: usize> {
    pub start_ms: i64,
    pub values: Vec<[f64; N]>,
}

impl<const N: usize> Stretch<N> {
    pub fn end_ms(&self) -> i64 {
        self.start_ms + (self.values.len() as i64 - 1) * GRID_MS
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Gap {
    pub from_ms: i64,
    pub to_ms: i64,
    pub reason: UnmeasuredReason,
}

impl Gap {
    pub fn len_ms(self) -> i64 {
        self.to_ms - self.from_ms
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Track<const N: usize> {
    pub stretches: Vec<Stretch<N>>,
    /// Before, between and after the stretches, in time order.
    pub gaps: Vec<Gap>,
    /// Root mean square of what the filter took out of the samples, per channel.
    pub removed: f64,
}

impl<const N: usize> Track<N> {
    /// `observations` must be in strictly increasing time order. `window` is the set's bounds.
    pub fn new(observations: &[Observation<N>], window: (i64, i64), settings: &Settings) -> Self {
        let mut stretches = Vec::new();
        let mut run: Vec<(i64, [f64; N])> = Vec::new();
        for &(t, ref values) in observations {
            let Ok(values) = values else { continue };
            if run
                .last()
                .is_some_and(|last| t - last.0 > settings.max_gap_ms)
            {
                stretches.extend(resample(&run, settings.lowpass_hz));
                run.clear();
            }
            run.push((t, *values));
        }
        stretches.extend(resample(&run, settings.lowpass_hz));

        let reason_between = |from: i64, to: i64| {
            observations
                .iter()
                .filter(|(t, _)| (from..=to).contains(t))
                .find_map(|(_, values)| values.err())
                .unwrap_or(UnmeasuredReason::TrackingDropout)
        };
        let gaps = gaps(&stretches, window, reason_between);
        let removed = removed(&stretches, observations);
        Self {
            stretches,
            gaps,
            removed,
        }
    }

    pub fn map<const M: usize>(&self, f: impl Fn(&[f64; N]) -> [f64; M]) -> Track<M> {
        Track {
            stretches: self
                .stretches
                .iter()
                .map(|stretch| Stretch {
                    start_ms: stretch.start_ms,
                    values: stretch.values.iter().map(&f).collect(),
                })
                .collect(),
            gaps: self.gaps.clone(),
            removed: 0.0,
        }
    }

    /// The times both tracks cover.
    pub fn join<const M: usize>(
        &self,
        other: &Self,
        window: (i64, i64),
        f: impl Fn(&[f64; N], &[f64; N]) -> [f64; M],
    ) -> Track<M> {
        let mut stretches = Vec::new();
        for a in &self.stretches {
            for b in &other.stretches {
                let from = a.start_ms.max(b.start_ms);
                let to = a.end_ms().min(b.end_ms());
                if to - from < GRID_MS {
                    continue;
                }
                let (ia, ib) = (grid_steps(a.start_ms, from), grid_steps(b.start_ms, from));
                let len = grid_steps(from, to) + 1;
                stretches.push(Stretch {
                    start_ms: from,
                    values: a.values[ia..ia + len]
                        .iter()
                        .zip(&b.values[ib..ib + len])
                        .map(|(a, b)| f(a, b))
                        .collect(),
                });
            }
        }
        let reason = |from, to| {
            self.reason_in(from, to)
                .or_else(|| other.reason_in(from, to))
                .unwrap_or(UnmeasuredReason::TrackingDropout)
        };
        let gaps = gaps(&stretches, window, reason);
        Track {
            stretches,
            gaps,
            removed: 0.0,
        }
    }

    /// The samples from `from_ms` to `to_ms`, when nothing is missing between them.
    pub fn slice(&self, from_ms: i64, to_ms: i64) -> Result<&[[f64; N]], UnmeasuredReason> {
        self.stretches
            .iter()
            .find(|s| s.start_ms <= from_ms && s.end_ms() >= to_ms)
            .map(|s| &s.values[grid_steps(s.start_ms, from_ms)..=grid_steps(s.start_ms, to_ms)])
            .ok_or_else(|| {
                self.reason_in(from_ms, to_ms)
                    .unwrap_or(UnmeasuredReason::TrackingDropout)
            })
    }

    pub fn reason_in(&self, from_ms: i64, to_ms: i64) -> Option<UnmeasuredReason> {
        self.gaps
            .iter()
            .find(|gap| gap.from_ms < to_ms && gap.to_ms > from_ms)
            .map(|gap| gap.reason)
    }

    /// Breaks between stretches, leaving out the time before the first and after the last.
    pub fn breaks(&self) -> usize {
        self.stretches.len().saturating_sub(1)
    }

    pub fn tracked_ms(&self) -> i64 {
        self.stretches.iter().map(|s| s.end_ms() - s.start_ms).sum()
    }
}

fn removed<const N: usize>(stretches: &[Stretch<N>], observations: &[Observation<N>]) -> f64 {
    let (mut sum, mut count) = (0.0, 0);
    let mut rest = stretches;
    for (t, values) in observations {
        while rest.first().is_some_and(|stretch| stretch.end_ms() < *t) {
            rest = &rest[1..];
        }
        let (Some(stretch), Ok(values)) = (rest.first(), values) else {
            continue;
        };
        if *t < stretch.start_ms {
            continue;
        }
        let i = grid_steps(stretch.start_ms, *t);
        let next = (i + 1).min(stretch.values.len() - 1);
        let part = ((t - stretch.start_ms) % GRID_MS) as f64 / GRID_MS as f64;
        for (channel, raw) in values.iter().enumerate() {
            let (a, b) = (stretch.values[i][channel], stretch.values[next][channel]);
            let difference = raw - (a + (b - a) * part);
            sum += difference * difference;
            count += 1;
        }
    }
    if count == 0 {
        0.0
    } else {
        (sum / f64::from(count)).sqrt()
    }
}

fn grid_steps(from_ms: i64, to_ms: i64) -> usize {
    ((to_ms - from_ms) / GRID_MS) as usize
}

fn gaps<const N: usize>(
    stretches: &[Stretch<N>],
    window: (i64, i64),
    reason: impl Fn(i64, i64) -> UnmeasuredReason,
) -> Vec<Gap> {
    let mut out = Vec::new();
    let mut from = window.0;
    let edges = stretches
        .iter()
        .map(|s| (s.start_ms, s.end_ms()))
        .chain([(window.1, window.1)]);
    for (start, end) in edges {
        // Rounding to the grid leaves up to one step at each end.
        if start - from > GRID_MS {
            out.push(Gap {
                from_ms: from,
                to_ms: start,
                reason: reason(from, start),
            });
        }
        from = end;
    }
    out
}

/// Cubic Hermite interpolation onto the grid, then the low-pass filter. `None` when the samples
/// cover less than one grid step.
///
/// The slope at each sample is that of the parabola through it and its neighbours. Joining the
/// samples with straight lines would cut the tops off movements at low frame rates.
fn resample<const N: usize>(run: &[(i64, [f64; N])], cutoff_hz: f64) -> Option<Stretch<N>> {
    let (first, last) = (run.first()?.0, run.last()?.0);
    let start_ms = first.div_euclid(GRID_MS) * GRID_MS;
    let start_ms = if start_ms < first {
        start_ms + GRID_MS
    } else {
        start_ms
    };
    let end_ms = last.div_euclid(GRID_MS) * GRID_MS;
    if end_ms - start_ms < GRID_MS {
        return None;
    }
    let len = grid_steps(start_ms, end_ms) + 1;
    let mut values = vec![[0.0; N]; len];
    for channel in 0..N {
        let secant = |i: usize| {
            (run[i + 1].1[channel] - run[i].1[channel]) / (run[i + 1].0 - run[i].0) as f64
        };
        let slope = |i: usize| match i {
            0 => secant(0),
            i if i + 1 == run.len() => secant(i - 1),
            i => {
                let before = (run[i].0 - run[i - 1].0) as f64;
                let after = (run[i + 1].0 - run[i].0) as f64;
                (after * secant(i - 1) + before * secant(i)) / (before + after)
            }
        };
        let mut at = 0;
        let raw: Vec<f64> = (0..len)
            .map(|step| {
                let t = start_ms + step as i64 * GRID_MS;
                while run[at + 1].0 < t {
                    at += 1;
                }
                let h = (run[at + 1].0 - run[at].0) as f64;
                let u = (t - run[at].0) as f64 / h;
                let (y0, y1) = (run[at].1[channel], run[at + 1].1[channel]);
                let (m0, m1) = (slope(at) * h, slope(at + 1) * h);
                let v = 1.0 - u;
                v * v * ((1.0 + 2.0 * u) * y0 + u * m0) + u * u * ((3.0 - 2.0 * u) * y1 - v * m1)
            })
            .collect();
        for (value, filtered) in values.iter_mut().zip(low_pass(&raw, cutoff_hz, GRID_HZ)) {
            value[channel] = filtered;
        }
    }
    Some(Stretch { start_ms, values })
}

/// Rate of change per second at each sample, by central differences.
pub(crate) fn speed(values: &[f64]) -> Vec<f64> {
    let last = values.len().saturating_sub(1);
    (0..values.len())
        .map(|i| {
            let (a, b) = (i.saturating_sub(1), (i + 1).min(last));
            if a == b {
                0.0
            } else {
                (values[b] - values[a]) / (b - a) as f64 * GRID_HZ
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(t: i64) -> f64 {
        libm::sin(t as f64 / 1000.0 * std::f64::consts::PI)
    }

    #[test]
    fn uneven_frames_land_on_the_true_curve() {
        let mut t = 3;
        let mut observations = Vec::new();
        for step in [21, 45, 33, 90, 17, 66].iter().cycle().take(120) {
            observations.push((t, Ok([wave(t)])));
            t += step;
        }
        let track = Track::new(&observations, (0, t), &Settings::default());
        assert_eq!(track.breaks(), 0);
        let stretch = &track.stretches[0];
        assert_eq!(stretch.start_ms, 10);
        for (i, value) in stretch.values.iter().enumerate() {
            let want = wave(stretch.start_ms + i as i64 * GRID_MS);
            assert!((value[0] - want).abs() < 0.01, "{i} {value:?} {want}");
        }
    }

    #[test]
    fn long_gaps_split_the_track_and_keep_their_reason() {
        let observations: Vec<Observation<1>> = (0..100)
            .map(|i| {
                let t = i * 33;
                let hidden = (1000..1500).contains(&t);
                let value = if hidden {
                    Err(UnmeasuredReason::LowJointConfidence)
                } else {
                    Ok([1.0])
                };
                (t, value)
            })
            .filter(|(t, _)| !(2000..2300).contains(t))
            .collect();
        let track = Track::new(&observations, (0, 4000), &Settings::default());
        let reasons: Vec<_> = track.gaps.iter().map(|gap| gap.reason).collect();
        assert_eq!(
            reasons,
            [
                UnmeasuredReason::LowJointConfidence,
                UnmeasuredReason::TrackingDropout,
                UnmeasuredReason::TrackingDropout,
            ]
        );
        assert_eq!(track.breaks(), 2);
        assert_eq!(
            track.slice(500, 1600),
            Err(UnmeasuredReason::LowJointConfidence)
        );
        assert_eq!(track.slice(100, 300).unwrap().len(), 21);
    }

    #[test]
    fn extreme_timestamps_do_not_allocate_the_time_between_them() {
        let (first, last) = (i64::from(i32::MIN), i64::from(i32::MAX));
        let observations = [(first, Ok([1.0])), (0, Ok([1.0])), (last, Ok([1.0]))];
        let track = Track::new(&observations, (first, last), &Settings::default());
        assert!(track.stretches.is_empty());
        assert_eq!(track.gaps.len(), 1);
    }
}
