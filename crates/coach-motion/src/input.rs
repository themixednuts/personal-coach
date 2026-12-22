//! What the phone and Watch record.

use coach_core::exercises::Force;
use coach_core::training::MovementPattern;
use serde::{Deserialize, Serialize};

pub const JOINT_COUNT: usize = 17;

/// The height Vision assumes when it can't measure one.
/// Source: Apple, "Identifying 3D human body poses in images" ("a reference height of 1.8 meters").
pub const REFERENCE_BODY_HEIGHT_M: f64 = 1.8;

/// The 17 joints of `VNHumanBodyPose3DObservation.JointName`. The discriminant is the index into
/// [`PoseFrame::joints`]. From the 2D request, `neck` is `CenterShoulder`; `Spine`, `CenterHead`
/// and `TopHead` are absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum JointName {
    Root,
    Spine,
    CenterShoulder,
    CenterHead,
    TopHead,
    LeftShoulder,
    LeftElbow,
    LeftWrist,
    RightShoulder,
    RightElbow,
    RightWrist,
    LeftHip,
    LeftKnee,
    LeftAnkle,
    RightHip,
    RightKnee,
    RightAnkle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Left,
    Right,
}

impl Side {
    pub fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Joint {
    /// 3D: metres. 2D: Vision's normalized image coordinates (origin bottom-left) with `z` 0.
    ///
    /// The origin may move from frame to frame, because only differences between joints are
    /// used. The axes must not turn during a set: rotate Vision 3D's hip-relative points into
    /// the camera's axes with `cameraOriginMatrix` first.
    pub position: [f32; 3],
    /// `None` when the source gives none for this joint. Vision 3D doesn't, and its observation
    /// confidence of 1.0 can mean "not supported", so never copy that here.
    pub confidence: Option<f32>,
}

/// Whether Vision measured the body's height with LiDAR or assumed [`REFERENCE_BODY_HEIGHT_M`]
/// (`VNHumanBodyPose3DObservation.heightEstimation`). It can change mid-set when depth drops out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HeightEstimation {
    Measured,
    Reference,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PoseFrame {
    /// Milliseconds since the capture started.
    pub t_ms: i32,
    /// Indexed by [`JointName`]. `None` when the joint wasn't found.
    pub joints: [Option<Joint>; JOINT_COUNT],
    /// `None` for 2D.
    pub height: Option<HeightEstimation>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PoseSource {
    Vision3dLidar,
    Vision3dTrueDepth,
    Vision3dRgbOnly,
    Vision2d,
}

/// `CMDeviceMotion`, in the Watch's own axes and with Core Motion's signs.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchImuSample {
    pub t_ms: i32,
    /// `userAcceleration`, in g.
    pub user_accel_g: [f32; 3],
    /// `gravity`, in g. Points down.
    pub gravity: [f32; 3],
    /// `rotationRate`. Recorded for later use; nothing reads it yet.
    pub rotation_rad_s: [f32; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeartRateSample {
    pub t_ms: i32,
    /// 0 means no reading.
    pub bpm_tenths: u16,
}

/// Facts about the recording that hold for the whole set.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureContext {
    pub pose_source: PoseSource,
    /// Used only for frames without a LiDAR height.
    pub owner_height_m: Option<f32>,
    /// Points away from gravity, in the joints' axes (from the phone's motion sensor). Without
    /// it, vertical travel and posture can't be checked.
    pub up: Option<[f32; 3]>,
    /// Image width divided by height. Needed for 2D: normalized coordinates are stretched by
    /// it, so angles taken straight from them are wrong unless the image is square.
    pub image_aspect: Option<f32>,
}

#[derive(Debug, Clone, Copy)]
pub struct SetInput<'a> {
    pub exercise_id: &'a str,
    /// Selects a general definition when the exercise has none of its own.
    pub pattern: Option<MovementPattern>,
    pub force: Option<Force>,
    pub start_ms: i32,
    pub end_ms: i32,
    pub context: CaptureContext,
    pub pose: &'a [PoseFrame],
    pub watch_imu: &'a [WatchImuSample],
    /// Include samples from before and after the set, for the starting rate and the recovery.
    pub watch_hr: &'a [HeartRateSample],
}
