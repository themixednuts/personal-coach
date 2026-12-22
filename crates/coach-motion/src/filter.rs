//! Zero-lag Butterworth low-pass filter.

/// Two passes of a second-order filter attenuate twice, which lowers the cutoff. Winter's
/// correction restores it: `C = (2^(1/passes) - 1)^(1/4)`, which is 0.802 for two passes, and
/// `wc = tan(pi fc / fs) / C`.
/// Source: Winter, Biomechanics and Motor Control of Human Movement, 4th ed., eq. 2.19.
fn two_pass_correction() -> f64 {
    ((std::f64::consts::SQRT_2 - 1.0).sqrt()).sqrt()
}

struct Coefficients {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl Coefficients {
    /// Second-order Butterworth by the bilinear transform.
    fn new(cutoff_hz: f64, sample_hz: f64) -> Self {
        let w = libm::tan(std::f64::consts::PI * cutoff_hz / sample_hz) / two_pass_correction();
        let k1 = std::f64::consts::SQRT_2 * w;
        let k2 = w * w;
        let b0 = k2 / (1.0 + k1 + k2);
        Self {
            b0,
            b1: 2.0 * b0,
            b2: b0,
            a1: 2.0 * (k2 - 1.0) / (1.0 + k1 + k2),
            a2: (1.0 - k1 + k2) / (1.0 + k1 + k2),
        }
    }

    /// One pass, started as if the first value had always been there.
    fn pass(&self, values: &mut [f64]) {
        let Some(&first) = values.first() else { return };
        let (mut x1, mut x2, mut y1, mut y2) = (first, first, first, first);
        for value in values {
            let x = *value;
            let y = self.b0 * x + self.b1 * x1 + self.b2 * x2 - self.a1 * y1 - self.a2 * y2;
            (x2, x1) = (x1, x);
            (y2, y1) = (y1, y);
            *value = y;
        }
    }
}

/// Filters evenly spaced samples forwards and backwards. The ends are extended by point
/// reflection, so a movement that is under way at the edge keeps its slope.
pub(crate) fn low_pass(values: &[f64], cutoff_hz: f64, sample_hz: f64) -> Vec<f64> {
    let n = values.len();
    // Two periods of the cutoff, by when the start-up transient has gone.
    let pad = ((2.0 * sample_hz / cutoff_hz) as usize).min(n.saturating_sub(1));
    if pad == 0 {
        return values.to_vec();
    }
    let (first, last) = (values[0], values[n - 1]);
    let mut extended = Vec::with_capacity(n + 2 * pad);
    extended.extend((1..=pad).rev().map(|i| 2.0 * first - values[i]));
    extended.extend_from_slice(values);
    extended.extend((1..=pad).map(|i| 2.0 * last - values[n - 1 - i]));

    let filter = Coefficients::new(cutoff_hz, sample_hz);
    filter.pass(&mut extended);
    extended.reverse();
    filter.pass(&mut extended);
    extended.reverse();
    extended[pad..pad + n].to_vec()
}

/// How sample noise that is independent from frame to frame gets through the filter, each as a
/// share of the noise's standard deviation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct NoiseShares {
    /// What the filter removes. Comparing it with what was removed gives the noise itself.
    pub removed: f64,
    /// Noise left in the speed, per second.
    pub speed: f64,
}

/// Independent noise has equal power at every frequency up to half the frame rate, so each share
/// is an average over those frequencies of the two-pass response `1 / (1 + (f / fc')^4)`, where
/// `fc'` is the corrected cutoff.
pub(crate) fn noise_shares(cutoff_hz: f64, frame_hz: f64) -> NoiseShares {
    const STEPS: u32 = 200;
    let (mut removed, mut speed) = (0.0, 0.0);
    for i in 0..STEPS {
        let f = (f64::from(i) + 0.5) / f64::from(STEPS) * frame_hz / 2.0;
        let ratio = f * two_pass_correction() / cutoff_hz;
        let kept = 1.0 / (1.0 + ratio * ratio * ratio * ratio);
        let rate = kept * std::f64::consts::TAU * f;
        removed += (1.0 - kept) * (1.0 - kept);
        speed += rate * rate;
    }
    NoiseShares {
        removed: (removed / f64::from(STEPS)).sqrt(),
        speed: (speed / f64::from(STEPS)).sqrt(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Amplitude left of a sine wave at `hz`, measured away from the edges.
    fn gain(hz: f64) -> f64 {
        let wave: Vec<f64> = (0..2000)
            .map(|i| libm::sin(std::f64::consts::TAU * hz * f64::from(i) / 100.0))
            .collect();
        low_pass(&wave, 6.0, 100.0)[500..1500]
            .iter()
            .fold(0.0, |peak: f64, v| peak.max(v.abs()))
    }

    #[test]
    fn both_passes_together_have_the_requested_cutoff() {
        assert!((two_pass_correction() - 0.802).abs() < 0.0005);
        // -3 dB at the cutoff, as Winter defines it. Without the correction this would be 0.5.
        assert!((gain(6.0) - std::f64::consts::FRAC_1_SQRT_2).abs() < 0.003);
        assert!(gain(1.0) > 0.999);
        // Fourth-order roll-off: 1 / (1 + (20 / 7.48)^4) is 0.019 before frequency warping.
        assert!(gain(20.0) < 0.019);
    }

    #[test]
    fn lines_and_constants_pass_through_unchanged() {
        let line: Vec<f64> = (0..80).map(|i| 3.0 + 0.5 * f64::from(i)).collect();
        for (out, want) in low_pass(&line, 6.0, 100.0).iter().zip(&line) {
            assert!((out - want).abs() < 0.02, "{out} {want}");
        }
        assert!(low_pass(&[], 6.0, 100.0).is_empty());
        assert_eq!(low_pass(&[7.0], 6.0, 100.0), [7.0]);
        for value in low_pass(&[7.0; 5], 6.0, 100.0) {
            assert!((value - 7.0).abs() < 1e-9);
        }
    }

    #[test]
    fn filtering_does_not_delay_the_signal() {
        let bump: Vec<f64> = (0..201)
            .map(|i| {
                let t = (f64::from(i) - 100.0) / 20.0;
                libm::exp(-t * t)
            })
            .collect();
        let out = low_pass(&bump, 6.0, 100.0);
        let peak = (0..out.len()).max_by(|&a, &b| out[a].total_cmp(&out[b]));
        assert_eq!(peak, Some(100));
    }
}
