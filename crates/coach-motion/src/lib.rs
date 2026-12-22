//! Turns body keypoints and Apple Watch motion into measured facts about one set: repetitions,
//! range of motion, tempo, velocity and its drop-off, and heart rate.
//!
//! - **Only measurements.** There are no form, effort or readiness scores. Anything missing or
//!   unreliable is [`Measured::Unmeasured`] with a reason, never zero.
//! - **Deterministic.** No clock, randomness or I/O. Arithmetic is IEEE `f64` in a fixed order
//!   and trigonometry comes from `libm`, so every platform gives the same bits. `clippy.toml`
//!   rejects the platform-dependent maths functions.
//! - **Sourced or adjustable.** Each number in [`Settings`] says where it comes from; the ones
//!   with no source say so and can be changed.
//!
//! The tests use synthetic recordings. They prove the arithmetic, not the accuracy on people:
//! that needs recordings compared against a reference (see `README.md`).

mod analyze;
mod filter;
mod heart;
mod hold;
mod imu;
mod input;
mod kinematics;
mod live;
mod measured;
mod movement;
mod phase;
mod segment;
mod settings;
mod track;

pub use analyze::{OtherMovement, OtherMovementReason, RepMetrics, SetAnalysis, analyze_set};
pub use input::{
    CaptureContext, HeartRateSample, HeightEstimation, JOINT_COUNT, Joint, JointName, PoseFrame,
    PoseSource, REFERENCE_BODY_HEIGHT_M, SetInput, Side, WatchImuSample,
};
pub use live::{LiveRepEvent, LiveRepTracker};
pub use measured::{Measured, MetricSource, Note, ScaleSource, TimingBasis, UnmeasuredReason};
pub use movement::{
    AngleDef, Axis, Excursion, MovementDef, MovementMode, MovementRegistry, PhaseOrder, Point,
    RestPosture, Sides, TravelDef, Vertex, View,
};
pub use settings::Settings;

/// Stamped on every analysis. Raise it whenever filtering, segmentation or a formula changes,
/// so the server can find stored results to recompute from their recordings.
pub const ANALYZER_VERSION: u32 = 1;
