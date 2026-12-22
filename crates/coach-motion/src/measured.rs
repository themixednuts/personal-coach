//! A value that was measured, or the reason it wasn't.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UnmeasuredReason {
    /// No usable pose was recorded.
    NoPose,
    NoMovementDefinition,
    /// This measurement doesn't exist for this movement.
    NotApplicable,
    /// The recording doesn't show that part of the movement from start to finish.
    NotCaptured,
    TrackingDropout,
    LowJointConfidence,
    /// The source gives no per-joint confidence, so a hidden joint can't be told from a seen one.
    ConfidenceNotReported,
    OccludedFarSide,
    FrameRateTooLow,
    /// 2D: the camera isn't square-on enough to the plane the joint bends in.
    CameraAngleOblique,
    /// 2D: the shoulders and trunk needed to judge the camera angle weren't visible.
    CameraAngleUnknown,
    /// 2D: the joint doesn't bend in a plane one camera view can show.
    NoReliable2dView,
    NoImageAspect,
    /// The joints jitter too much between frames for this value to mean anything.
    TooNoisy,
    No3dScale,
    /// Vision's height switched between measured and assumed during the movement.
    MixedScale,
    NoVerticalReference,
    NoReps,
    TooFewReps,
    NoFollowingRep,
    NoWatchImu,
    ImuDriftTooHigh,
    NoWatchHr,
    /// The Watch recorded heart rate, but not when this needed it.
    HeartRateGap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MetricSource {
    /// Joint angles and timings from 3D pose, which don't depend on scale.
    Pose3d,
    /// Distances from 3D pose, scaled by LiDAR.
    Pose3dLidarScale,
    /// Distances from 3D pose, scaled by the owner's height.
    Pose3dOwnerHeight,
    Pose2d,
    WatchImu,
    WatchHr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScaleSource {
    LidarMeasured,
    OwnerHeight,
    Unscaled2d,
}

/// Which movement decides where a phase starts and ends. One basis is used for a whole set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TimingBasis {
    /// The tracked point's.
    Travel,
    /// The joint angle's, when distances aren't available.
    JointAngle,
}

/// Something about the recording worth knowing that doesn't remove a measurement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Note {
    ConfidenceNotReported,
    /// Setup movements couldn't be ruled out by posture.
    PostureNotChecked,
    FramesReordered,
    NonFiniteInput,
    /// The definition for the general pattern was used, not one for this exercise.
    PatternDefinition,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Measured<T> {
    Measured {
        value: T,
        source: MetricSource,
        /// Share of the expected samples that were usable, `0.0..=1.0`. For values about the
        /// whole set, the share of repetitions that could be measured.
        coverage: f32,
    },
    Unmeasured {
        reason: UnmeasuredReason,
    },
}

impl<T> Measured<T> {
    pub(crate) fn new(value: T, source: MetricSource, coverage: f64) -> Self {
        Self::Measured {
            value,
            source,
            coverage: coverage.clamp(0.0, 1.0) as f32,
        }
    }

    pub(crate) fn missing(reason: UnmeasuredReason) -> Self {
        Self::Unmeasured { reason }
    }

    pub fn value(&self) -> Option<&T> {
        match self {
            Self::Measured { value, .. } => Some(value),
            Self::Unmeasured { .. } => None,
        }
    }

    pub fn source(&self) -> Option<MetricSource> {
        match self {
            Self::Measured { source, .. } => Some(*source),
            Self::Unmeasured { .. } => None,
        }
    }

    pub fn reason(&self) -> Option<UnmeasuredReason> {
        match self {
            Self::Measured { .. } => None,
            Self::Unmeasured { reason } => Some(*reason),
        }
    }
}
