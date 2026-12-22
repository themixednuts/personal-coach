//! Timing a static hold.

use crate::kinematics::Recording;
use crate::measured::{Measured, UnmeasuredReason};
use crate::movement::MovementDef;

/// The longest time the posture was kept. Breaks no longer than the gap limit are ignored, so
/// one bad frame doesn't end a hold.
pub(crate) fn duration(recording: &Recording<'_>, def: &MovementDef) -> Measured<u32> {
    let Some(posture) = def.rest_posture else {
        return Measured::missing(UnmeasuredReason::NotApplicable);
    };
    if let Err(reason) = recording.view(def) {
        return Measured::missing(reason);
    }
    let max_gap = recording.settings.max_gap_ms;
    let frames = recording.postures(def, posture);
    let mut holds: Vec<(i64, i64)> = Vec::new();
    for &(t, held) in &frames {
        if held != Ok(true) {
            continue;
        }
        match holds.last_mut() {
            Some(hold) if t - hold.1 <= max_gap => hold.1 = t,
            _ => holds.push((t, t)),
        }
    }
    let Some(&(from, to)) = holds.iter().max_by_key(|(from, to)| (to - from, -from)) else {
        // Never seen holding: either it was visible and didn't happen, or it wasn't visible.
        let reason = frames
            .iter()
            .find_map(|(_, held)| held.err())
            .unwrap_or(UnmeasuredReason::NoReps);
        return Measured::missing(reason);
    };

    // A hold that runs into untracked time may have been longer.
    let visible = |t: &&(i64, Result<bool, UnmeasuredReason>)| t.1.is_ok();
    let before = frames.iter().rfind(|f| f.0 < from && f.1.is_ok());
    let after = frames.iter().filter(visible).find(|f| f.0 > to);
    let untracked_before = from - before.map_or(recording.window.0, |f| f.0) > max_gap;
    let untracked_after = after.map_or(recording.window.1, |f| f.0) - to > max_gap;
    if untracked_before || untracked_after {
        let reason = frames
            .iter()
            .find_map(|(_, held)| held.err())
            .unwrap_or(UnmeasuredReason::TrackingDropout);
        return Measured::missing(reason);
    }
    let seen = frames
        .iter()
        .filter(|(t, held)| (from..=to).contains(t) && *held == Ok(true))
        .count();
    let expected = recording.frame_ms.map_or(0, |ms| (to - from) / ms.max(1));
    Measured::new(
        (to - from) as u32,
        recording.angle_source(),
        seen as f64 / expected.max(1) as f64,
    )
}
