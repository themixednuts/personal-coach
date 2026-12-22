//! Finding where a movement turns around.

use crate::measured::UnmeasuredReason;
use crate::movement::Excursion;
use crate::track::{GRID_MS, Track};

/// A track laid end to end, with higher values further from the resting position.
pub(crate) struct Series {
    pub t: Vec<i64>,
    pub x: Vec<f64>,
    /// Which stretch each sample is from.
    stretch: Vec<usize>,
}

impl Series {
    pub fn new(track: &Track<1>, excursion: Excursion) -> Self {
        let mut series = Self {
            t: Vec::new(),
            x: Vec::new(),
            stretch: Vec::new(),
        };
        for (index, stretch) in track.stretches.iter().enumerate() {
            let x: Vec<f64> = stretch
                .values
                .iter()
                .map(|v| match excursion {
                    Excursion::Closing => -v[0],
                    Excursion::Opening => v[0],
                })
                .collect();
            series
                .t
                .extend((0..x.len()).map(|i| stretch.start_ms + i as i64 * GRID_MS));
            series.stretch.extend(x.iter().map(|_| index));
            series.x.extend(x);
        }
        series
    }

    /// Average speed per millisecond through the middle of a movement, from a fifth to four
    /// fifths of its range, which leaves out any pause at its ends.
    fn typical_speed(&self, (from, to): (usize, usize)) -> f64 {
        let range = self.x[to] - self.x[from];
        let share = |i: usize| (self.x[i] - self.x[from]) / range;
        let start = (from..=to).rfind(|i| share(*i) < 0.2).unwrap_or(from);
        let end = (start..=to).find(|i| share(*i) >= 0.8).unwrap_or(to);
        (self.x[end] - self.x[start]).abs() / (self.t[end] - self.t[start]).max(1) as f64
    }

    /// Whether the movement from `span.0` to `span.1` was already under way at `i`, the first or
    /// last sample of a stretch, compared with `share` of its typical speed.
    fn under_way(&self, i: usize, span: (usize, usize), share: f64) -> bool {
        let first = i == 0 || self.stretch[i - 1] != self.stretch[i];
        let limit = share * self.typical_speed(span);
        // Over 0.1 s, and over 0.2 s as well because a wobble while still can pass the first.
        [10, 20].into_iter().all(|reach| {
            let inward = if first {
                (i + reach).min(self.x.len() - 1)
            } else {
                i.saturating_sub(reach)
            };
            let elapsed = (self.t[inward] - self.t[i]).abs().max(1) as f64;
            self.stretch[inward] != self.stretch[i]
                || (self.x[inward] - self.x[i]).abs() / elapsed >= limit
        })
    }
    /// Whether the recording ends during this movement.
    pub fn cut_off(&self, span: (usize, usize), share: f64) -> bool {
        span.1 + 1 == self.x.len() && self.under_way(span.1, span, share)
    }

    /// Why the movement between two turnarounds wasn't fully seen, if it wasn't. A turnaround at
    /// the edge of a stretch with the movement under way isn't the real one.
    pub fn broken(
        &self,
        track: &Track<1>,
        span: (usize, usize),
        share: f64,
    ) -> Option<UnmeasuredReason> {
        let (from, to) = span;
        let gap = |a: usize, b: usize| {
            track
                .reason_in(self.t[a], self.t[b])
                .unwrap_or(UnmeasuredReason::TrackingDropout)
        };
        if self.stretch[from] != self.stretch[to] {
            return Some(gap(from, to));
        }
        if (from == 0 || self.stretch[from - 1] != self.stretch[from])
            && self.under_way(from, span, share)
        {
            return Some(match from {
                0 => UnmeasuredReason::NotCaptured,
                _ => gap(from - 1, from),
            });
        }
        let end = to + 1 == self.x.len();
        if (end || self.stretch[to + 1] != self.stretch[to]) && self.under_way(to, span, share) {
            return Some(if end {
                UnmeasuredReason::NotCaptured
            } else {
                gap(to, to + 1)
            });
        }
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Turn {
    pub at: usize,
    /// Furthest from rest, rather than back at rest.
    pub out: bool,
}

/// Turnarounds that alternate between out and back, each at least `min_change` from the last.
/// One that comes back less than `return_share` of the way out is part of the same movement.
pub(crate) fn turns(x: &[f64], min_change: f64, return_share: f64) -> Vec<Turn> {
    let mut turns = Vec::new();
    let (mut low, mut high) = (0, 0);
    let mut going_out = None;
    for i in 0..x.len() {
        if x[i] < x[low] {
            low = i;
        }
        if x[i] > x[high] {
            high = i;
        }
        if going_out != Some(true) && x[i] - x[low] >= min_change {
            turns.push(Turn {
                at: low,
                out: false,
            });
            going_out = Some(true);
            high = i;
        } else if going_out != Some(false) && x[high] - x[i] >= min_change {
            turns.push(Turn {
                at: high,
                out: true,
            });
            going_out = Some(false);
            low = i;
        }
    }
    match going_out {
        Some(true) => turns.push(Turn {
            at: high,
            out: true,
        }),
        Some(false) => turns.push(Turn {
            at: low,
            out: false,
        }),
        None => {}
    }

    let mut k = 2;
    while k + 1 < turns.len() {
        let [start, out, back, again] = [turns[k - 2], turns[k - 1], turns[k], turns[k + 1]];
        let way_out = x[out.at] - x[start.at];
        if out.out && x[out.at] - x[back.at] < return_share * way_out {
            // Keep the further of the two outward turns.
            let drop = if x[again.at] > x[out.at] { k - 1 } else { k };
            turns.drain(drop..drop + 2);
        } else {
            k += 1;
        }
    }
    turns
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(x: &[f64]) -> Vec<f64> {
        turns(x, 20.0, 0.5).iter().map(|turn| x[turn.at]).collect()
    }

    #[test]
    fn small_wobbles_are_ignored_and_full_movements_are_not() {
        assert_eq!(
            found(&[0.0, 5.0, 2.0, 100.0, 90.0, 98.0, 1.0, 9.0, 80.0, 3.0]),
            [0.0, 100.0, 1.0, 80.0, 3.0]
        );
        assert!(found(&[3.0, 4.0, 3.0]).is_empty());
        assert!(found(&[]).is_empty());
    }

    #[test]
    fn a_short_return_belongs_to_the_same_movement() {
        // Coming back 30 of 100 and going down again is one movement; coming back 60 is two.
        assert_eq!(found(&[0.0, 100.0, 70.0, 95.0, 0.0]), [0.0, 100.0, 0.0]);
        assert_eq!(found(&[0.0, 90.0, 65.0, 100.0, 0.0]), [0.0, 100.0, 0.0]);
        assert_eq!(
            found(&[0.0, 100.0, 40.0, 95.0, 0.0]),
            [0.0, 100.0, 40.0, 95.0, 0.0]
        );
        // Several in a row.
        assert_eq!(
            found(&[0.0, 90.0, 60.0, 95.0, 65.0, 100.0, 70.0, 92.0, 0.0]),
            [0.0, 100.0, 0.0]
        );
    }

    #[test]
    fn a_recording_that_starts_or_ends_out_keeps_that_turn() {
        assert_eq!(found(&[80.0, 0.0, 70.0]), [80.0, 0.0, 70.0]);
    }
}
