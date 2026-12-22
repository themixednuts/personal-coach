//! Every number the analysis depends on, apart from each movement's own in `movement-defs.json`.
//!
//! "Source" means the value was checked against the work cited. "Unsupported" means no source
//! was found: it is a starting point to tune against real recordings.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    /// Low-pass cutoff for joint positions, after both filter passes.
    ///
    /// Source: 6 Hz for barbell velocity in the back squat, with a zero-lag second-order
    /// Butterworth filter: Thompson et al. 2020, doi:10.3390/sports8070094 (8 Hz there is for
    /// the power clean). OpenCap keeps 99.7% of squat signal power below 4 Hz: Uhlrich et al.
    /// 2023, doi:10.1371/journal.pcbi.1011462. Not established for push-ups or pull-ups.
    pub lowpass_hz: f64,
    /// Longest gap to interpolate across.
    ///
    /// Source: spline interpolation did best up to 200 ms, and longer gaps needed other
    /// methods: Howarth & Callaghan 2010, doi:10.1080/10255841003664701.
    pub max_gap_ms: i64,
    /// Where a phase starts and ends is worked out from when it passes this share of its range
    /// and four times it, assuming it accelerates steadily from rest. Unsupported: the method is
    /// ours, chosen because it holds up to camera noise. Must be below 0.25.
    pub onset_level: f64,
    /// A movement already going at this share of its own typical speed when tracking starts or
    /// stops was cut off there. Unsupported. For a smooth movement, up to 3% of its range can be
    /// missing without being noticed.
    pub edge_speed_share: f64,
    /// Mean velocity needs joint noise below this share of the distance moved. In simulation 0.02
    /// is a standard error of 6 to 9% for one repetition (`tests/noise_table.rs`). The limit
    /// itself is a choice.
    pub max_travel_noise_share: f64,
    /// Peak velocity needs speed noise below this share of the peak. A maximum always picks up
    /// noise: in simulation 0.05 reads about 4% high. The limit itself is a choice.
    pub max_peak_noise_share: f64,
    /// Joints below this confidence are treated as missing. Unsupported: Apple only says to
    /// ignore points at 0.
    pub min_joint_confidence: f64,
    /// Left and right are compared only when both sides reach this confidence... Unsupported.
    pub symmetry_min_confidence: f64,
    /// ...in this share of the repetition's frames. Unsupported.
    pub symmetry_min_coverage: f64,
    /// Smallest change of direction that is noticed, as a share of the movement's minimum
    /// range. Unsupported.
    pub reversal_share: f64,
    /// How far a movement must come back, as a share of the way out, to end a repetition
    /// instead of being a pause or bounce within it. Unsupported.
    pub return_share: f64,
    /// Shortest believable repetition; each phase must last at least half of it. Untracked time
    /// this long could hide a repetition. Unsupported.
    pub min_rep_ms: i64,
    /// 2D: largest angle between the camera and the ideal view. At 30° foreshortening turns a
    /// limb by at most 4.1°, from geometry; accepting that much error is a choice.
    pub max_view_error_deg: f64,
    /// Watch: largest velocity left at the end of a phase, where the wrist is really still.
    /// Unsupported.
    pub max_imu_residual_m_s: f64,
    /// Watch: longest gap between motion samples in a phase. Unsupported.
    pub max_imu_gap_ms: i64,
    /// The starting heart rate must be this recent, and no gap during the set may be longer.
    /// Unsupported.
    pub hr_max_gap_ms: i64,
    /// How long after the set to keep looking for the peak heart rate. Unsupported.
    pub hr_peak_lag_ms: i64,
    /// How close to 60 s after the set the recovery reading must be. Unsupported. The minute
    /// itself is from Cole et al. 1999, doi:10.1056/NEJM199910283411804.
    pub hr_recovery_tolerance_ms: i64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            lowpass_hz: 6.0,
            max_gap_ms: 200,
            onset_level: 0.05,
            edge_speed_share: 0.35,
            max_travel_noise_share: 0.02,
            max_peak_noise_share: 0.05,
            min_joint_confidence: 0.35,
            symmetry_min_confidence: 0.5,
            symmetry_min_coverage: 0.8,
            reversal_share: 0.5,
            return_share: 0.5,
            min_rep_ms: 600,
            max_view_error_deg: 30.0,
            max_imu_residual_m_s: 0.15,
            max_imu_gap_ms: 50,
            hr_max_gap_ms: 15_000,
            hr_peak_lag_ms: 15_000,
            hr_recovery_tolerance_ms: 10_000,
        }
    }
}
