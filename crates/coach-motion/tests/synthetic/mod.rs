//! A stick figure with real limb lengths that performs sets exactly as told, so every right
//! answer is known by construction. World axes: `x` to the figure's left, `y` up, `z` forward.
#![allow(dead_code)]

use std::f64::consts::PI;

use coach_motion::{
    CaptureContext, HeightEstimation, JOINT_COUNT, Joint, JointName as J, PoseFrame, PoseSource,
    SetAnalysis, SetInput, Settings, Side, WatchImuSample, analyze_set,
};

pub type V = [f64; 3];

// Segment lengths for a 1.8 m person (Drillis & Contini).
pub const HEIGHT: f64 = 1.8;
pub const SHANK: f64 = 0.246 * HEIGHT;
pub const THIGH: f64 = 0.245 * HEIGHT;
pub const TRUNK: f64 = 0.288 * HEIGHT;
pub const UPPER_ARM: f64 = 0.186 * HEIGHT;
pub const FOREARM: f64 = 0.146 * HEIGHT;
const HALF_HIPS: f64 = 0.0955 * HEIGHT;
const HALF_SHOULDERS: f64 = 0.129 * HEIGHT;
const FOOT: f64 = 0.07;
/// Joints are never locked quite straight, so the turnaround is a real minimum.
const LEG: f64 = (SHANK + THIGH) * 0.998;
const ARM: f64 = (UPPER_ARM + FOREARM) * 0.998;

fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: V, k: f64) -> V {
    a.map(|v| v * k)
}

fn length(a: V) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

/// The middle joint of a two-part limb, bending towards `bend` (perpendicular to the limb).
fn bend(from: V, to: V, first: f64, second: f64, bend: V) -> V {
    let line = add(to, scale(from, -1.0));
    let d = length(line);
    let along = (first * first - second * second + d * d) / (2.0 * d);
    let out = (first * first - along * along).max(0.0).sqrt();
    add(add(from, scale(line, along / d)), scale(bend, out))
}

/// The angle of a two-part limb whose ends are `d` apart.
pub fn limb_angle(first: f64, second: f64, d: f64) -> f64 {
    let cos = (first * first + second * second - d * d) / (2.0 * first * second);
    libm::acos(cos.clamp(-1.0, 1.0)) * 180.0 / PI
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Move {
    Squat,
    Bench,
    PushUp,
    PullUp,
    Row,
    Superman,
    FireHydrant,
    LateralLunge,
}

impl Move {
    pub fn id(self) -> &'static str {
        match self {
            Self::Squat => "barbell-squat",
            Self::Bench => "dumbbell-bench-press",
            Self::PushUp => "pushups",
            Self::PullUp => "pullups",
            Self::Row => "seated-cable-rows",
            Self::Superman => "superman",
            Self::FireHydrant => "hip-circles-prone",
            Self::LateralLunge => "alternating-lateral-lunge-with-overhead-reach",
        }
    }

    /// The defined joint angle when the tracked point is `d` metres from rest. For the fire
    /// hydrant, which tracks no point, `d` is the hip's opening in radians.
    pub fn angle(self, d: f64) -> f64 {
        match self {
            Self::Squat | Self::LateralLunge => limb_angle(SHANK, THIGH, LEG - d),
            Self::Bench | Self::PushUp | Self::PullUp | Self::Row => {
                limb_angle(UPPER_ARM, FOREARM, ARM - d)
            }
            Self::Superman => 180.0 + 2.0 * libm::asin(d / TRUNK) * 180.0 / PI,
            Self::FireHydrant => 90.0 + d * 180.0 / PI,
        }
    }

    pub fn rom(self, d: f64) -> f64 {
        (self.angle(d) - self.angle(0.0)).abs()
    }

    /// Joint positions with the left and right side `d.0` and `d.1` from rest.
    pub fn pose(self, d: (f64, f64)) -> [V; JOINT_COUNT] {
        let mean = (d.0 + d.1) / 2.0;
        let mut p = [[0.0; 3]; JOINT_COUNT];
        let mut set = |j: J, v: V| p[j as usize] = v;
        let sides = [(1.0, d.0), (-1.0, d.1)];
        let arm = |s| {
            if s > 0.0 {
                (J::LeftShoulder, J::LeftElbow, J::LeftWrist)
            } else {
                (J::RightShoulder, J::RightElbow, J::RightWrist)
            }
        };
        let leg = |s| {
            if s > 0.0 {
                (J::LeftHip, J::LeftKnee, J::LeftAnkle)
            } else {
                (J::RightHip, J::RightKnee, J::RightAnkle)
            }
        };
        // The trunk runs from the hips along `spine`.
        let (root, spine): (V, V) = match self {
            Self::Squat => {
                let lean = 0.9 * mean;
                (
                    [0.0, FOOT + LEG - mean, -0.3 * mean],
                    [0.0, libm::cos(lean), libm::sin(lean)],
                )
            }
            Self::LateralLunge => ([0.0, FOOT + LEG - d.0.max(d.1), 0.0], [0.0, 1.0, 0.0]),
            Self::Bench => ([0.0, 0.45, 0.0], [0.0, 0.0, 1.0]),
            Self::PushUp => {
                // The body turns about the feet as the shoulders go down.
                let body = TRUNK + THIGH + SHANK;
                let rise = (ARM - mean) / body;
                let along: V = [0.0, rise, (1.0 - rise * rise).sqrt()];
                (scale(along, THIGH + SHANK), along)
            }
            Self::PullUp => ([0.0, 2.3 - ARM + mean - TRUNK, 0.0], [0.0, 1.0, 0.0]),
            Self::Row => ([0.0, 0.5, 0.0], [0.0, 1.0, 0.0]),
            Self::Superman => {
                let up = mean / TRUNK;
                ([0.0, 0.1, 0.0], [0.0, up, (1.0 - up * up).sqrt()])
            }
            Self::FireHydrant => ([0.0, THIGH + 0.05, 0.0], [0.0, 0.0, 1.0]),
        };
        let neck = add(root, scale(spine, TRUNK));
        set(J::Root, root);
        set(J::Spine, add(root, scale(spine, TRUNK / 2.0)));
        set(J::CenterShoulder, neck);
        set(J::CenterHead, add(neck, scale(spine, 0.15)));
        set(J::TopHead, add(neck, scale(spine, 0.3)));
        for (s, d) in sides {
            let shoulder = add(neck, [s * HALF_SHOULDERS, 0.0, 0.0]);
            let hip = add(root, [s * HALF_HIPS, 0.0, 0.0]);
            let (js, je, jw) = arm(s);
            let (jh, jk, ja) = leg(s);
            set(js, shoulder);
            set(jh, hip);
            let reach = ARM - d;
            let outward: V = [s, 0.0, 0.0];
            let (wrist, elbow_to): (V, V) = match self {
                Self::Bench => (add(shoulder, [0.0, reach, 0.0]), outward),
                Self::PushUp => (add(shoulder, [0.0, -(ARM - mean), 0.0]), [0.0, 0.0, -1.0]),
                Self::PullUp => (add(shoulder, [0.0, ARM - mean, 0.0]), outward),
                Self::Row => (add(shoulder, [0.0, 0.0, reach]), [0.0, -1.0, 0.0]),
                Self::FireHydrant => (add(shoulder, [0.0, -ARM, 0.0]), [0.0, 0.0, -1.0]),
                Self::Superman => (add(shoulder, [0.0, 0.0, ARM]), outward),
                Self::Squat | Self::LateralLunge => (add(shoulder, [0.0, -ARM, 0.0]), outward),
            };
            set(jw, wrist);
            set(je, bend(shoulder, wrist, UPPER_ARM, FOREARM, elbow_to));
            let (ankle, knee): (V, V) = match self {
                Self::Squat | Self::LateralLunge => {
                    let reach = LEG - d;
                    let drop = root[1] - FOOT;
                    // A straight leg reaches out sideways to stay on the floor.
                    let aside = (reach * reach - drop * drop).max(0.0).sqrt();
                    let ankle = [hip[0] + s * aside, FOOT, hip[2]];
                    (ankle, bend(hip, ankle, THIGH, SHANK, [0.0, 0.0, 1.0]))
                }
                Self::Superman => {
                    let up = mean / TRUNK;
                    let back: V = [0.0, up, -(1.0 - up * up).sqrt()];
                    (
                        add(hip, scale(back, THIGH + SHANK)),
                        add(hip, scale(back, THIGH)),
                    )
                }
                Self::FireHydrant => {
                    let knee = add(hip, [s * THIGH * libm::sin(d), -THIGH * libm::cos(d), 0.0]);
                    (add(knee, [0.0, 0.0, -SHANK]), knee)
                }
                Self::PushUp => (
                    add(hip, scale(spine, -(THIGH + SHANK))),
                    add(hip, scale(spine, -THIGH)),
                ),
                Self::Bench => {
                    let knee = add(hip, [0.0, 0.0, -THIGH]);
                    (add(knee, [0.0, -SHANK, 0.0]), knee)
                }
                Self::Row => {
                    let ankle = add(hip, [0.0, 0.0, LEG]);
                    (ankle, bend(hip, ankle, THIGH, SHANK, [0.0, 1.0, 0.0]))
                }
                Self::PullUp => (
                    add(hip, [0.0, -(THIGH + SHANK), 0.0]),
                    add(hip, [0.0, -THIGH, 0.0]),
                ),
            };
            set(ja, ankle);
            set(jk, knee);
        }
        p
    }
}

/// Distance from rest over time: a list of half-cosine moves and pauses. Times in seconds.
#[derive(Debug, Clone)]
pub struct Script {
    /// `(duration, target of the left side, target of the right side)`.
    steps: Vec<(f64, f64, f64)>,
    start: (f64, f64),
}

impl Script {
    pub fn new() -> Self {
        Self::from(0.0)
    }

    pub fn from(d: f64) -> Self {
        Self {
            steps: Vec::new(),
            start: (d, d),
        }
    }

    pub fn to(self, seconds: f64, d: f64) -> Self {
        self.sides(seconds, d, d)
    }

    pub fn sides(mut self, seconds: f64, left: f64, right: f64) -> Self {
        self.steps.push((seconds, left, right));
        self
    }

    pub fn hold(self, seconds: f64) -> Self {
        let (left, right) = self.last();
        self.sides(seconds, left, right)
    }

    /// Out, pause, back, pause.
    pub fn rep(self, d: f64, [out, pause, back, rest]: [f64; 4]) -> Self {
        self.to(out, d).hold(pause).to(back, 0.0).hold(rest)
    }

    fn last(&self) -> (f64, f64) {
        self.steps.last().map_or(self.start, |s| (s.1, s.2))
    }

    pub fn seconds(&self) -> f64 {
        self.steps.iter().map(|step| step.0).sum()
    }

    pub fn at(&self, t: f64) -> (f64, f64) {
        let mut from = self.start;
        let mut begun = 0.0;
        for &(duration, left, right) in &self.steps {
            if t < begun + duration {
                let u = (1.0 - libm::cos(PI * (t - begun) / duration)) / 2.0;
                return (from.0 + (left - from.0) * u, from.1 + (right - from.1) * u);
            }
            begun += duration;
            from = (left, right);
        }
        from
    }
}

/// Mean and peak velocity of a half-cosine move of `d` metres in `seconds`.
pub fn true_lift(d: f64, seconds: f64) -> (f64, f64) {
    (d / seconds, PI * d / (2.0 * seconds))
}

/// Repeatable noise.
pub struct Noise(u64);

impl Noise {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn uniform(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Close to a normal distribution with standard deviation 1.
    pub fn normal(&mut self) -> f64 {
        (0..12).map(|_| self.uniform()).sum::<f64>() - 6.0
    }
}

#[derive(Debug, Clone)]
pub struct Camera {
    pub fps: f64,
    /// 0 is in front of the figure, 90 is side-on.
    pub yaw_deg: f64,
    /// Tilts the camera down, which tilts "up" in its axes.
    pub pitch_deg: f64,
    pub source: PoseSource,
    pub height: HeightEstimation,
    pub confidence: Option<f32>,
    pub noise_m: f64,
    pub time_jitter_ms: f64,
    /// Share of frames lost at random.
    pub drop: f64,
    pub seed: u64,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            fps: 30.0,
            yaw_deg: 45.0,
            pitch_deg: 10.0,
            source: PoseSource::Vision3dLidar,
            height: HeightEstimation::Measured,
            confidence: Some(0.9),
            noise_m: 0.0,
            time_jitter_ms: 0.0,
            drop: 0.0,
            seed: 1,
        }
    }
}

pub const ASPECT: f64 = 9.0 / 16.0;

impl Camera {
    pub fn flat(yaw_deg: f64) -> Self {
        Self {
            yaw_deg,
            pitch_deg: 0.0,
            source: PoseSource::Vision2d,
            ..Self::default()
        }
    }

    fn turn(&self, v: V) -> V {
        let (yaw, pitch) = (self.yaw_deg * PI / 180.0, self.pitch_deg * PI / 180.0);
        let (s, c) = (libm::sin(yaw), libm::cos(yaw));
        let [x, y, z] = [c * v[0] + s * v[2], v[1], c * v[2] - s * v[0]];
        let (s, c) = (libm::sin(pitch), libm::cos(pitch));
        [x, c * y - s * z, s * y + c * z]
    }

    pub fn film(&self, movement: Move, script: &Script) -> Clip {
        let mut noise = Noise::new(self.seed);
        let flat = self.source == PoseSource::Vision2d;
        let count = (script.seconds() * self.fps) as i32;
        let mut frames = Vec::new();
        for i in 0..=count {
            let jitter = self.time_jitter_ms * (2.0 * noise.uniform() - 1.0);
            let t = (f64::from(i) * 1000.0 / self.fps + jitter).max(0.0);
            let t_ms = t as i32;
            if noise.uniform() < self.drop {
                continue;
            }
            let pose = movement.pose(script.at(f64::from(t_ms) / 1000.0));
            let root = self.turn(pose[J::Root as usize]);
            let joints = pose.map(|world| {
                let seen = self.turn(world);
                let mut v = [0, 1, 2].map(|k| {
                    seen[k] - if flat { 0.0 } else { root[k] } + self.noise_m * noise.normal()
                });
                if flat {
                    // Four metres of world height fill the image; x is squeezed by the aspect.
                    v = [0.5 + v[0] / 4.0 / ASPECT, v[1] / 4.0, 0.0];
                }
                Some(Joint {
                    position: v.map(|v| v as f32),
                    confidence: self.confidence,
                })
            });
            frames.push(PoseFrame {
                t_ms,
                joints,
                height: (!flat).then_some(self.height),
            });
        }
        Clip {
            id: movement.id(),
            end_ms: (script.seconds() * 1000.0) as i32,
            context: CaptureContext {
                pose_source: self.source,
                owner_height_m: None,
                up: Some(self.turn([0.0, 1.0, 0.0]).map(|v| v as f32)),
                image_aspect: flat.then_some(ASPECT as f32),
            },
            frames,
            imu: Vec::new(),
        }
    }
}

/// A recorded set that tests can damage before measuring it.
#[derive(Debug, Clone)]
pub struct Clip {
    pub id: &'static str,
    pub end_ms: i32,
    pub context: CaptureContext,
    pub frames: Vec<PoseFrame>,
    pub imu: Vec<WatchImuSample>,
}

impl Clip {
    pub fn input(&self) -> SetInput<'_> {
        SetInput {
            exercise_id: self.id,
            pattern: None,
            force: None,
            start_ms: 0,
            end_ms: self.end_ms,
            context: self.context,
            pose: &self.frames,
            watch_imu: &self.imu,
            watch_hr: &[],
        }
    }

    pub fn analyze(&self) -> SetAnalysis {
        analyze_set(
            &self.input(),
            coach_motion::MovementRegistry::builtin(),
            &Settings::default(),
        )
    }

    /// Continues with another recording, measured as that one's exercise.
    pub fn then(&mut self, next: Clip) {
        let shift = self.end_ms + 33;
        self.id = next.id;
        self.frames
            .extend(next.frames.into_iter().map(|frame| PoseFrame {
                t_ms: frame.t_ms + shift,
                ..frame
            }));
        self.end_ms = shift + next.end_ms;
    }

    pub fn between(&mut self, seconds: (f64, f64)) -> impl Iterator<Item = &mut PoseFrame> {
        let range = (seconds.0 * 1000.0) as i32..(seconds.1 * 1000.0) as i32;
        self.frames
            .iter_mut()
            .filter(move |f| range.contains(&f.t_ms))
    }

    pub fn lose_frames(&mut self, seconds: (f64, f64)) {
        let range = (seconds.0 * 1000.0) as i32..(seconds.1 * 1000.0) as i32;
        self.frames.retain(|f| !range.contains(&f.t_ms));
    }

    /// Lowers the confidence of some joints during a time.
    pub fn hide(&mut self, joints: &[J], seconds: (f64, f64)) {
        for frame in self.between(seconds) {
            for &joint in joints {
                if let Some(joint) = &mut frame.joints[joint as usize] {
                    joint.confidence = Some(0.1);
                }
            }
        }
    }
}

pub const LEFT_LEG: [J; 3] = [J::LeftHip, J::LeftKnee, J::LeftAnkle];
pub const RIGHT_LEG: [J; 3] = [J::RightHip, J::RightKnee, J::RightAnkle];

/// Watch samples at 100 Hz for a wrist that moves vertically by `height(t)` metres.
pub fn watch(seconds: f64, bias_g: f64, height: impl Fn(f64) -> f64) -> Vec<WatchImuSample> {
    const G: f64 = 9.806_65;
    let h = 0.005;
    (0..=(seconds * 100.0) as i32)
        .map(|i| {
            let t = f64::from(i) / 100.0;
            let up = (height(t + h) - 2.0 * height(t) + height(t - h)) / (h * h) / G + bias_g;
            let turn = 0.4 * libm::sin(t);
            let down = [libm::sin(turn), 0.0, -libm::cos(turn)];
            WatchImuSample {
                t_ms: i * 10,
                user_accel_g: down.map(|v| (v * up) as f32),
                gravity: down.map(|v| v as f32),
                rotation_rad_s: [0.0; 3],
            }
        })
        .collect()
}

#[track_caller]
pub fn close(got: f64, want: f64, within: f64) {
    assert!(
        (got - want).abs() <= within,
        "got {got}, want {want} ± {within}"
    );
}

pub fn other(side: Side) -> Side {
    side.other()
}
