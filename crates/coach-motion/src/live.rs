//! Counting repetitions while the set is under way.

use serde::{Deserialize, Serialize};

use crate::analyze::{SetAnalysis, analyze_with};
use crate::input::{CaptureContext, PoseFrame, SetInput};
use crate::measured::Measured;
use crate::movement::MovementDef;
use crate::settings::Settings;

/// Time between looks at the recording so far.
const REFRESH_MS: i64 = 100;
/// Once this much is held, frames from before the last settled repetition are let go, so a long
/// set doesn't cost more and more.
const KEEP_MS: i64 = 30_000;
/// A repetition that ended this long ago won't change any more.
const SETTLED_MS: i64 = 5_000;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveRepEvent {
    /// The number of repetitions seen so far.
    pub rep_index: u16,
    pub rom_deg: Measured<f32>,
    pub mean_concentric_vel_m_s: Measured<f32>,
}

/// Reports each repetition once its concentric phase has finished.
///
/// It runs the same analysis as [`crate::analyze_set`] on the latest frames, so there is no
/// second algorithm to disagree with. The numbers are a preview: a lift
/// can be reported up to about 0.3 s before its end, and a pause late in it can be taken for
/// the end. `analyze_set` on the finished recording has the final say.
#[derive(Debug, Clone)]
pub struct LiveRepTracker {
    def: MovementDef,
    context: CaptureContext,
    settings: Settings,
    frames: Vec<PoseFrame>,
    /// Repetitions whose frames have been let go.
    settled: usize,
    looked_ms: Option<i64>,
    reported: usize,
}

impl LiveRepTracker {
    pub fn new(def: MovementDef, context: CaptureContext, settings: Settings) -> Self {
        Self {
            def,
            context,
            settings,
            frames: Vec::new(),
            settled: 0,
            looked_ms: None,
            reported: 0,
        }
    }

    /// Ignores a frame that isn't later than the last one.
    pub fn push_pose(&mut self, frame: &PoseFrame) -> Option<LiveRepEvent> {
        let t = i64::from(frame.t_ms);
        if self
            .frames
            .last()
            .is_some_and(|last| frame.t_ms <= last.t_ms)
        {
            return None;
        }
        self.frames.push(*frame);
        if self.looked_ms.is_some_and(|looked| t - looked < REFRESH_MS) {
            return None;
        }
        self.looked_ms = Some(t);

        let input = SetInput {
            exercise_id: &self.def.id,
            pattern: None,
            force: None,
            start_ms: self.frames[0].t_ms,
            end_ms: frame.t_ms,
            context: self.context,
            pose: &self.frames,
            watch_imu: &[],
            watch_hr: &[],
        };
        let analysis = analyze_with(&input, Some(&self.def), &self.settings);
        let seen = self.settled + analysis.reps.len();
        let event = analysis
            .reps
            .last()
            .filter(|_| seen > self.reported)
            .map(|rep| LiveRepEvent {
                rep_index: u16::try_from(seen).unwrap_or(u16::MAX),
                rom_deg: rep.rom_deg,
                mean_concentric_vel_m_s: rep.mean_concentric_vel_m_s,
            });
        self.reported = self.reported.max(seen);
        self.forget(t, &analysis);
        event
    }

    fn forget(&mut self, now: i64, analysis: &SetAnalysis) {
        if now - i64::from(self.frames[0].t_ms) < KEEP_MS {
            return;
        }
        let settled = analysis
            .reps
            .iter()
            .take_while(|rep| i64::from(rep.end_ms) <= now - SETTLED_MS)
            .count();
        let before = match settled.checked_sub(1) {
            Some(last) => i64::from(analysis.reps[last].end_ms),
            None if analysis.reps.is_empty() => now - KEEP_MS / 2,
            None => return,
        };
        self.settled += settled;
        self.frames
            .drain(..self.frames.partition_point(|f| i64::from(f.t_ms) < before));
    }
}
