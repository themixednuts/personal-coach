//! Joint positions to angles, distances and posture.

use crate::input::{
    CaptureContext, HeightEstimation, JointName, PoseFrame, PoseSource, REFERENCE_BODY_HEIGHT_M,
    Side,
};
use crate::measured::{MetricSource, Note, ScaleSource, UnmeasuredReason};
use crate::movement::{AngleDef, Excursion, MovementDef, Point, RestPosture, Sides, Vertex, View};
use crate::settings::Settings;
use crate::track::Track;

pub(crate) type Vec3 = [f64; 3];
type Found<T> = Result<T, UnmeasuredReason>;

/// Shoulder width and shoulder-to-hip length as shares of stature: 0.259 H, and
/// 0.818 H - 0.530 H. Seen square-on, the shoulders are this many trunk lengths wide.
/// Source: Drillis & Contini 1966, as given in Winter, Biomechanics and Motor Control of Human
/// Movement, fig. 4.1. An average: individual build varies.
const SHOULDER_WIDTH_PER_TRUNK: f64 = 0.259 / (0.818 - 0.530);

/// The shortest and tallest adults on record, 0.546 m and 2.72 m (Guinness World Records). A
/// height outside this is an entry mistake.
const HUMAN_HEIGHT_M: std::ops::RangeInclusive<f64> = 0.5..=2.75;

/// No joint is a kilometre away. Keeps absurd coordinates from overflowing the results.
const FURTHEST: f64 = 1000.0;

pub(crate) fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn norm(a: Vec3) -> f64 {
    dot(a, a).sqrt()
}

pub(crate) fn unit(a: Vec3) -> Option<Vec3> {
    let length = norm(a);
    (length.is_finite() && length > 1e-9).then(|| a.map(|v| v / length))
}

fn mean(a: Vec3, b: Vec3) -> Vec3 {
    [
        (a[0] + b[0]) / 2.0,
        (a[1] + b[1]) / 2.0,
        (a[2] + b[2]) / 2.0,
    ]
}

/// The angle between two vectors in degrees, `0..=180`. `atan2` stays accurate near 180°, where
/// `acos` doesn't.
fn angle_deg(a: Vec3, b: Vec3) -> f64 {
    libm::atan2(norm(cross(a, b)), dot(a, b)) * 180.0 / std::f64::consts::PI
}

/// The frames of one set, cleaned and in order.
pub(crate) struct Recording<'a> {
    pub frames: Vec<&'a PoseFrame>,
    pub window: (i64, i64),
    pub settings: &'a Settings,
    pub notes: Vec<Note>,
    pub up: Option<Vec3>,
    /// Median time between frames.
    pub frame_ms: Option<i64>,
    pub is_2d: bool,
    aspect: Option<f64>,
    owner_scale: Option<f64>,
}

impl<'a> Recording<'a> {
    pub fn new(
        pose: &'a [PoseFrame],
        window: (i64, i64),
        context: &CaptureContext,
        settings: &'a Settings,
    ) -> Self {
        let mut notes = Vec::new();
        let mut frames: Vec<&PoseFrame> = pose
            .iter()
            .filter(|frame| (window.0..=window.1).contains(&i64::from(frame.t_ms)))
            .collect();
        if !frames.windows(2).all(|pair| pair[0].t_ms < pair[1].t_ms) {
            notes.push(Note::FramesReordered);
            frames.sort_by_key(|frame| frame.t_ms);
            frames.dedup_by_key(|frame| frame.t_ms);
        }
        let joints = || {
            frames
                .iter()
                .flat_map(|frame| frame.joints.iter().flatten())
        };
        if joints().any(|joint| {
            !joint.position.iter().all(|v| v.is_finite())
                || joint.confidence.is_some_and(|c| !c.is_finite())
        }) {
            notes.push(Note::NonFiniteInput);
        }
        if joints().any(|joint| joint.confidence.is_none()) {
            notes.push(Note::ConfidenceNotReported);
        }
        let mut intervals: Vec<i64> = frames
            .windows(2)
            .map(|pair| i64::from(pair[1].t_ms) - i64::from(pair[0].t_ms))
            .collect();
        intervals.sort_unstable();
        let positive = |v: f32| (v.is_finite() && v > 0.0).then_some(f64::from(v));
        Self {
            frame_ms: intervals.get(intervals.len() / 2).copied(),
            frames,
            window,
            settings,
            notes,
            up: context.up.and_then(|up| unit(up.map(f64::from))),
            is_2d: context.pose_source == PoseSource::Vision2d,
            aspect: context.image_aspect.and_then(positive),
            owner_scale: context
                .owner_height_m
                .and_then(positive)
                .filter(|height| HUMAN_HEIGHT_M.contains(height))
                .map(|height| height / REFERENCE_BODY_HEIGHT_M),
        }
    }

    /// Why nothing can be measured from this recording, if so.
    pub fn unusable(&self) -> Option<UnmeasuredReason> {
        if !self
            .frames
            .iter()
            .any(|f| f.joints.iter().any(Option::is_some))
        {
            Some(UnmeasuredReason::NoPose)
        } else if self.is_2d && self.aspect.is_none() {
            Some(UnmeasuredReason::NoImageAspect)
        } else {
            None
        }
    }

    /// The filter needs more than two frames per period of its cutoff (Nyquist).
    pub fn frame_rate(&self) -> Found<()> {
        match self.frame_ms {
            Some(ms) if ms as f64 * 2.0 * self.settings.lowpass_hz < 1000.0 => Ok(()),
            _ => Err(UnmeasuredReason::FrameRateTooLow),
        }
    }

    pub fn angle_source(&self) -> MetricSource {
        if self.is_2d {
            MetricSource::Pose2d
        } else {
            MetricSource::Pose3d
        }
    }

    fn raw_joint(&self, frame: &PoseFrame, name: JointName) -> Found<Vec3> {
        let joint = frame.joints[name as usize].ok_or(UnmeasuredReason::TrackingDropout)?;
        let [x, y, z] = joint.position.map(f64::from);
        // Written so that a NaN fails.
        if ![x, y, z].iter().all(|v| v.abs() <= FURTHEST) {
            return Err(UnmeasuredReason::TrackingDropout);
        }
        let enough = self.settings.min_joint_confidence..=f64::INFINITY;
        if joint
            .confidence
            .is_some_and(|c| !enough.contains(&f64::from(c)))
        {
            return Err(UnmeasuredReason::LowJointConfidence);
        }
        match (self.is_2d, self.aspect) {
            (true, Some(aspect)) => Ok([x * aspect, y, 0.0]),
            (true, None) => Err(UnmeasuredReason::NoImageAspect),
            (false, _) => Ok([x, y, z]),
        }
    }

    /// Apple defines the centre joints as the points between the two sides, so either side's
    /// absence is no loss when the centre was found, and the other way round.
    fn joint(&self, frame: &PoseFrame, name: JointName) -> Found<Vec3> {
        let sides = match name {
            JointName::Root => (JointName::LeftHip, JointName::RightHip),
            JointName::CenterShoulder => (JointName::LeftShoulder, JointName::RightShoulder),
            _ => return self.raw_joint(frame, name),
        };
        self.raw_joint(frame, name).or_else(|reason| {
            match (
                self.raw_joint(frame, sides.0),
                self.raw_joint(frame, sides.1),
            ) {
                (Ok(left), Ok(right)) => Ok(mean(left, right)),
                _ => Err(reason),
            }
        })
    }

    fn point(&self, frame: &PoseFrame, point: Point, side: Option<Side>) -> Found<Vec3> {
        let pair = |left, right| match side {
            Some(Side::Left) => self.joint(frame, left),
            Some(Side::Right) => self.joint(frame, right),
            None => Ok(mean(self.joint(frame, left)?, self.joint(frame, right)?)),
        };
        match point {
            Point::Root => self.joint(frame, JointName::Root),
            Point::CenterShoulder => self.joint(frame, JointName::CenterShoulder),
            Point::Wrists => pair(JointName::LeftWrist, JointName::RightWrist),
            Point::Ankles => pair(JointName::LeftAnkle, JointName::RightAnkle),
            Point::LowerAnkle => {
                let up = self.up.ok_or(UnmeasuredReason::NoVerticalReference)?;
                let left = self.joint(frame, JointName::LeftAnkle)?;
                let right = self.joint(frame, JointName::RightAnkle)?;
                Ok(if dot(left, up) <= dot(right, up) {
                    left
                } else {
                    right
                })
            }
        }
    }

    fn observe<const N: usize>(&self, f: impl Fn(&PoseFrame) -> Found<[f64; N]>) -> Track<N> {
        let observations: Vec<_> = self
            .frames
            .iter()
            .map(|frame| (i64::from(frame.t_ms), f(frame)))
            .collect();
        Track::new(&observations, self.window, self.settings)
    }

    /// The joint angle over time. Positions are filtered before the angle is taken: noise can
    /// only bend a straight limb, never straighten it further, so filtering noisy angles near
    /// 180° would leave them too small.
    fn angle_track(&self, angle: AngleDef, side: Side) -> Track<1> {
        let [from, at, to] = [angle.from, angle.at, angle.to].map(|v| vertex(v, side));
        let vectors = self.observe(|frame| {
            let at = self.joint(frame, at)?;
            let a = sub(self.joint(frame, from)?, at);
            let b = sub(self.joint(frame, to)?, at);
            // Shoulders are wider than hips, so seen in 3D a straight body isn't quite straight
            // from shoulder to hip to knee. Take out the sideways part.
            let (a, b) = if angle.past_straight && !self.is_2d {
                let hips = sub(
                    self.joint(frame, JointName::LeftHip)?,
                    self.joint(frame, JointName::RightHip)?,
                );
                let sideways = unit(hips).ok_or(UnmeasuredReason::TrackingDropout)?;
                let flat = |v: Vec3| sub(v, sideways.map(|s| s * dot(v, sideways)));
                (flat(a), flat(b))
            } else {
                (a, b)
            };
            Ok([a[0], a[1], a[2], b[0], b[1], b[2]])
        });
        let up = self.up.filter(|_| angle.past_straight);
        vectors.map(|v| {
            let (a, b) = ([v[0], v[1], v[2]], [v[3], v[4], v[5]]);
            let degrees = angle_deg(a, b);
            let sunk = up.is_some_and(|up| match (unit(a), unit(b)) {
                (Some(a), Some(b)) => dot(a, up) + dot(b, up) > 0.0,
                _ => false,
            });
            [if sunk { 360.0 - degrees } else { degrees }]
        })
    }

    pub fn angles(&self, def: &MovementDef) -> Found<Angles> {
        if def.angle.past_straight && self.up.is_none() {
            return Err(UnmeasuredReason::NoVerticalReference);
        }
        let left = self.angle_track(def.angle, Side::Left);
        let right = self.angle_track(def.angle, Side::Right);
        let both = left.join(&right, self.window, |l, r| {
            [match (def.sides, def.excursion) {
                (Sides::Both, _) => (l[0] + r[0]) / 2.0,
                (_, Excursion::Closing) => l[0].min(r[0]),
                (_, Excursion::Opening) => l[0].max(r[0]),
            }]
        });
        if def.sides == Sides::One {
            return Ok(Angles {
                left,
                right,
                used: both,
                side: None,
            });
        }
        let (better, side) = if left.tracked_ms() >= right.tracked_ms() {
            (&left, Side::Left)
        } else {
            (&right, Side::Right)
        };
        // Use both sides unless that would lose time the better one has.
        let whole = both.breaks() <= better.breaks()
            && both.tracked_ms() + self.settings.max_gap_ms >= better.tracked_ms();
        Ok(if whole {
            Angles {
                left,
                right,
                used: both,
                side: None,
            }
        } else {
            Angles {
                used: better.clone(),
                side: Some(side),
                left,
                right,
            }
        })
    }

    /// Whether the 2D camera angle shows this joint's true bend. Always true for 3D.
    ///
    /// Turning the camera shrinks the shoulders in the image by the sine or cosine of the turn.
    /// An upright trunk keeps its length; one lying down shrinks by the other of the two, which
    /// makes the ratio a tangent. Tilting the camera makes a lying trunk look longer, so a front
    /// view from high up is refused too. None of this detects a limb that leaves the plane.
    pub fn view(&self, def: &MovementDef) -> Found<()> {
        if !self.is_2d {
            return Ok(());
        }
        let view = def.view_2d.ok_or(UnmeasuredReason::NoReliable2dView)?;
        let lying = def.rest_posture == Some(RestPosture::TrunkHorizontal);
        let mut widths: Vec<f64> = self
            .frames
            .iter()
            .filter_map(|frame| {
                let center = self.joint(frame, JointName::CenterShoulder).ok()?;
                let trunk = norm(sub(center, self.joint(frame, JointName::Root).ok()?));
                let shoulder = |name| self.joint(frame, name).ok();
                let width = match (
                    shoulder(JointName::LeftShoulder),
                    shoulder(JointName::RightShoulder),
                ) {
                    (Some(left), Some(right)) => norm(sub(left, right)),
                    (Some(one), None) | (None, Some(one)) => 2.0 * norm(sub(one, center)),
                    (None, None) => return None,
                };
                // Someone lying with their feet to the camera has no visible trunk.
                (trunk > 1e-9 || lying && width > 1e-9).then(|| width / trunk)
            })
            .collect();
        widths.sort_by(f64::total_cmp);
        let width = widths
            .get(widths.len() / 2)
            .ok_or(UnmeasuredReason::CameraAngleUnknown)?
            / SHOULDER_WIDTH_PER_TRUNK;
        let limit = self.settings.max_view_error_deg * std::f64::consts::PI / 180.0;
        let square_on = match (view, lying) {
            (View::Side, false) => width <= libm::sin(limit),
            (View::Front, false) => width >= libm::cos(limit),
            (View::Side, true) => width <= libm::tan(limit),
            (View::Front, true) => width * libm::tan(limit) >= 1.0,
        };
        if square_on {
            Ok(())
        } else {
            Err(UnmeasuredReason::CameraAngleOblique)
        }
    }

    pub fn scale(&self, frame: &PoseFrame) -> Found<(ScaleSource, f64)> {
        match (self.is_2d, frame.height, self.owner_scale) {
            (false, Some(HeightEstimation::Measured), _) => Ok((ScaleSource::LidarMeasured, 1.0)),
            (false, Some(HeightEstimation::Reference), Some(scale)) => {
                Ok((ScaleSource::OwnerHeight, scale))
            }
            _ => Err(UnmeasuredReason::No3dScale),
        }
    }

    /// Where the tracked point is relative to its anchor, in metres.
    pub fn travel_track(&self, def: &MovementDef, side: Option<Side>) -> Track<3> {
        self.observe(|frame| {
            let travel = def.travel.ok_or(UnmeasuredReason::NotApplicable)?;
            let (_, scale) = self.scale(frame)?;
            let point = self.point(frame, travel.point, side)?;
            let anchor = self.point(frame, travel.anchor, side)?;
            Ok(sub(point, anchor).map(|v| v * scale))
        })
    }

    pub fn frames_in(&self, from_ms: i64, to_ms: i64) -> &[&'a PoseFrame] {
        let at = |t| self.frames.partition_point(|f| i64::from(f.t_ms) < t);
        &self.frames[at(from_ms)..at(to_ms + 1)]
    }

    /// The one scale used between two times.
    pub fn scale_in(&self, from_ms: i64, to_ms: i64) -> Found<ScaleSource> {
        let mut scales = self
            .frames_in(from_ms, to_ms)
            .iter()
            .filter_map(|frame| self.scale(frame).ok().map(|(source, _)| source));
        let first = scales.next().ok_or(UnmeasuredReason::No3dScale)?;
        if scales.all(|scale| scale == first) {
            Ok(first)
        } else {
            Err(UnmeasuredReason::MixedScale)
        }
    }

    /// Share of the frames there should have been in which the angle's joints were found, on
    /// `side` or on both.
    pub fn coverage(&self, angle: AngleDef, side: Option<Side>, from_ms: i64, to_ms: i64) -> f64 {
        self.share(from_ms, to_ms, |frame| {
            [Side::Left, Side::Right]
                .into_iter()
                .filter(|&s| side.is_none_or(|side| side == s))
                .all(|side| {
                    [angle.from, angle.at, angle.to]
                        .iter()
                        .all(|&v| self.joint(frame, vertex(v, side)).is_ok())
                })
        })
    }

    fn share(&self, from_ms: i64, to_ms: i64, good: impl Fn(&PoseFrame) -> bool) -> f64 {
        let frames = self.frames_in(from_ms, to_ms);
        let expected = self.frame_ms.map_or(0, |ms| (to_ms - from_ms) / ms.max(1));
        let expected = frames.len().max(expected as usize);
        if expected == 0 {
            return 0.0;
        }
        frames.iter().filter(|frame| good(frame)).count() as f64 / expected as f64
    }

    /// Whether one side was seen well enough to compare it with the other.
    pub fn side_seen(&self, angle: AngleDef, side: Side, from_ms: i64, to_ms: i64) -> Found<()> {
        let joints = [angle.from, angle.at, angle.to].map(|v| vertex(v, side) as usize);
        let frames = self.frames_in(from_ms, to_ms);
        let unreported = frames.iter().any(|f| {
            joints
                .iter()
                .any(|&j| f.joints[j].is_some_and(|j| j.confidence.is_none()))
        });
        if unreported {
            return Err(UnmeasuredReason::ConfidenceNotReported);
        }
        let seen = self.share(from_ms, to_ms, |frame| {
            joints.iter().all(|&j| {
                frame.joints[j]
                    .and_then(|joint| joint.confidence)
                    .is_some_and(|c| f64::from(c) >= self.settings.symmetry_min_confidence)
            })
        });
        if seen >= self.settings.symmetry_min_coverage {
            Ok(())
        } else {
            Err(UnmeasuredReason::OccludedFarSide)
        }
    }

    fn posture(&self, frame: &PoseFrame, posture: RestPosture) -> Found<bool> {
        let up = self.up.ok_or(UnmeasuredReason::NoVerticalReference)?;
        let shoulders = self.joint(frame, JointName::CenterShoulder)?;
        let trunk = || {
            let trunk = sub(shoulders, self.joint(frame, JointName::Root)?);
            Ok(dot(trunk, up).abs() / norm(trunk).max(1e-9))
        };
        // cos 45°: closer to vertical than to horizontal.
        let diagonal = std::f64::consts::FRAC_1_SQRT_2;
        Ok(match posture {
            RestPosture::TrunkUpright => trunk()? >= diagonal,
            RestPosture::TrunkHorizontal => trunk()? < diagonal,
            RestPosture::HandsAboveShoulders => {
                let hands = self
                    .joint(frame, JointName::LeftWrist)
                    .or_else(|_| self.joint(frame, JointName::RightWrist))?;
                dot(sub(hands, shoulders), up) > 0.0
            }
            RestPosture::ProppedOnArms => {
                let arm = |shoulder, elbow| {
                    let (s, e) = (self.joint(frame, shoulder)?, self.joint(frame, elbow)?);
                    Ok::<_, UnmeasuredReason>(sub(s, e))
                };
                let arm = arm(JointName::LeftShoulder, JointName::LeftElbow)
                    .or_else(|_| arm(JointName::RightShoulder, JointName::RightElbow))?;
                trunk()? < diagonal && dot(arm, up) >= norm(arm) / 2.0
            }
        })
    }

    /// The posture at each frame. In a 2D front view the trunk points at the camera, so whether
    /// it is horizontal can't be seen.
    pub fn postures(&self, def: &MovementDef, posture: RestPosture) -> Vec<(i64, Found<bool>)> {
        let hidden = self.is_2d
            && def.view_2d != Some(View::Side)
            && posture != RestPosture::HandsAboveShoulders;
        self.frames
            .iter()
            .map(|frame| {
                let held = if hidden {
                    Err(UnmeasuredReason::NoReliable2dView)
                } else {
                    self.posture(frame, posture)
                };
                (i64::from(frame.t_ms), held)
            })
            .collect()
    }
}

pub(crate) struct Angles {
    pub left: Track<1>,
    pub right: Track<1>,
    /// The signal repetitions are found in.
    pub used: Track<1>,
    /// Set when only one side is used for the whole set.
    pub side: Option<Side>,
}

impl Angles {
    pub fn of(&self, side: Side) -> &Track<1> {
        match side {
            Side::Left => &self.left,
            Side::Right => &self.right,
        }
    }
}

fn vertex(vertex: Vertex, side: Side) -> JointName {
    use JointName as J;
    let (left, right) = match vertex {
        Vertex::Shoulder => (J::LeftShoulder, J::RightShoulder),
        Vertex::Elbow => (J::LeftElbow, J::RightElbow),
        Vertex::Wrist => (J::LeftWrist, J::RightWrist),
        Vertex::Hip => (J::LeftHip, J::RightHip),
        Vertex::Knee => (J::LeftKnee, J::RightKnee),
        Vertex::Ankle => (J::LeftAnkle, J::RightAnkle),
        Vertex::OppositeHip => (J::RightHip, J::LeftHip),
    };
    match side {
        Side::Left => left,
        Side::Right => right,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn angles_are_right_at_the_ends_of_the_range() {
        let x = [1.0, 0.0, 0.0];
        assert_eq!(angle_deg(x, x), 0.0);
        assert_eq!(angle_deg(x, [0.0, 2.0, 0.0]), 90.0);
        assert_eq!(angle_deg(x, [-3.0, 0.0, 0.0]), 180.0);
    }

    /// `Settings::max_view_error_deg` claims this bound.
    #[test]
    fn thirty_degrees_of_camera_turn_moves_a_limb_by_at_most_4_1_degrees() {
        let shrink = libm::cos(std::f64::consts::FRAC_PI_6);
        let worst = (1..900)
            .map(|i| {
                let tilt = f64::from(i) / 10.0 * std::f64::consts::PI / 180.0;
                let seen = libm::atan2(libm::sin(tilt), libm::cos(tilt) * shrink);
                (seen - tilt) * 180.0 / std::f64::consts::PI
            })
            .fold(0.0, f64::max);
        assert!((worst - 4.1).abs() < 0.05, "{worst}");
    }
}
