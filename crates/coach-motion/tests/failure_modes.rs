//! Broken, partial and ambiguous recordings. What can't be known must say why.

mod synthetic;

use coach_motion::{
    HeightEstimation, Joint, JointName as J, Measured, MetricSource, Note, OtherMovementReason,
    PoseSource, SetAnalysis, TimingBasis, UnmeasuredReason as Why,
};
use synthetic::*;

const TEMPO: [f64; 4] = [1.5, 0.3, 1.0, 0.7];
const REP_S: f64 = 3.5;

fn value<T: Copy + std::fmt::Debug>(m: Measured<T>) -> T {
    *m.value().unwrap_or_else(|| panic!("{m:?}"))
}

fn squats(n: usize) -> Script {
    (0..n).fold(Script::new().hold(1.0), |script, _| script.rep(0.4, TEMPO))
}

fn squat_clip(n: usize) -> Clip {
    Camera::default().film(Move::Squat, &squats(n))
}

fn other_reasons(set: &SetAnalysis) -> Vec<OtherMovementReason> {
    set.other_movements.iter().map(|m| m.reason).collect()
}

// ---- Movements that aren't repetitions ----

#[test]
fn setting_up_is_not_a_repetition() {
    // Sitting on the bench, the arms bend twice before lying back and pressing.
    let mut clip = Camera::default().film(
        Move::Row,
        &Script::new().hold(1.0).rep(0.35, TEMPO).rep(0.35, TEMPO),
    );
    let presses = (0..3).fold(Script::new().hold(1.0), |s, _| s.rep(0.35, TEMPO));
    clip.then(Camera::default().film(Move::Bench, &presses));
    let set = clip.analyze();
    assert_eq!(value(set.rep_count), 3);
    assert_eq!(
        other_reasons(&set),
        [OtherMovementReason::PostureNotMatched; 2]
    );

    // Shifting under the bar before the first squat.
    let script = Script::new()
        .hold(1.0)
        .rep(0.08, [0.5, 0.1, 0.5, 0.8])
        .rep(0.4, TEMPO)
        .rep(0.4, TEMPO);
    let set = Camera::default().film(Move::Squat, &script).analyze();
    assert_eq!(value(set.rep_count), 2);
}

#[test]
fn partial_repetitions_are_listed_and_not_counted() {
    let script = Script::new()
        .hold(1.0)
        .rep(0.4, TEMPO)
        .rep(0.12, TEMPO)
        .rep(0.4, TEMPO);
    let set = Camera::default().film(Move::Squat, &script).analyze();
    assert_eq!(value(set.rep_count), 2);
    assert_eq!(
        other_reasons(&set),
        [OtherMovementReason::BelowMinimumTravel]
    );
    close(
        value(set.other_movements[0].rom_deg).into(),
        Move::Squat.rom(0.12),
        0.5,
    );
}

#[test]
fn a_pause_during_the_lift_stays_in_the_repetition() {
    let script = Script::new()
        .hold(1.0)
        .to(1.5, 0.4)
        .hold(0.3)
        .to(0.6, 0.2)
        .hold(1.0)
        .to(0.6, 0.0)
        .hold(1.0)
        .rep(0.4, TEMPO);
    let set = Camera::default().film(Move::Squat, &script).analyze();
    assert_eq!(value(set.rep_count), 2);
    close(value(set.reps[0].concentric_ms).into(), 2200.0, 50.0);
    close(
        value(set.reps[0].mean_concentric_vel_m_s).into(),
        0.4 / 2.2,
        0.01,
    );
}

#[test]
fn a_failed_last_lift_is_not_a_repetition() {
    // Up a third of the way, then back down and stuck there.
    let script = squats(3)
        .to(1.5, 0.4)
        .hold(0.3)
        .to(0.8, 0.28)
        .to(0.6, 0.4)
        .hold(2.0);
    let set = Camera::default().film(Move::Squat, &script).analyze();
    assert_eq!(value(set.rep_count), 3);
    assert_eq!(other_reasons(&set), [OtherMovementReason::NotFinished]);
}

#[test]
fn one_repetition_has_no_velocity_loss() {
    let set = squat_clip(1).analyze();
    assert_eq!(value(set.rep_count), 1);
    assert!(set.reps[0].mean_concentric_vel_m_s.value().is_some());
    assert_eq!(set.velocity_loss_pct.reason(), Some(Why::TooFewReps));
    assert_eq!(set.concentric_change_ms.reason(), Some(Why::TooFewReps));
    assert_eq!(
        set.reps[0].rest_pause_ms.reason(),
        Some(Why::NoFollowingRep)
    );
}

// ---- Lost tracking ----

#[test]
fn a_short_dropout_is_bridged() {
    let whole = squat_clip(3).analyze();
    let mut clip = squat_clip(3);
    // In the middle of the second lift.
    clip.lose_frames((1.0 + REP_S + 2.2, 1.0 + REP_S + 2.35));
    let set = clip.analyze();
    assert_eq!(value(set.rep_count), 3);
    let speed = |set: &SetAnalysis| f64::from(value(set.reps[1].mean_concentric_vel_m_s));
    close(speed(&set), speed(&whole), 0.02);
    assert!(set.frame_coverage < whole.frame_coverage);
}

/// The design's case: 400 ms hidden in the middle of a repetition.
#[test]
fn a_long_dropout_removes_only_what_it_hid() {
    let mut clip = squat_clip(4);
    let lift = 1.0 + REP_S + 1.8;
    clip.hide(&LEFT_LEG, (lift + 0.3, lift + 0.7));
    clip.hide(&RIGHT_LEG, (lift + 0.3, lift + 0.7));
    let set = clip.analyze();
    // Too short to hide a repetition.
    assert_eq!(value(set.rep_count), 4);
    let hurt = &set.reps[1];
    for reason in [
        hurt.rom_deg.reason(),
        hurt.mean_concentric_vel_m_s.reason(),
        hurt.peak_concentric_vel_m_s.reason(),
        hurt.displacement_mm.reason(),
        hurt.concentric_ms.reason(),
    ] {
        assert_eq!(reason, Some(Why::LowJointConfidence));
    }
    close(value(hurt.eccentric_ms).into(), 1500.0, 50.0);
    for i in [0, 2, 3] {
        close(value(set.reps[i].mean_concentric_vel_m_s).into(), 0.4, 0.02);
    }
    // The loss still compares measured repetitions, and says one is missing.
    let Measured::Measured {
        value, coverage, ..
    } = set.velocity_loss_pct
    else {
        panic!("{:?}", set.velocity_loss_pct);
    };
    close(value.into(), 0.0, 3.0);
    close(coverage.into(), 0.75, 0.001);
}

#[test]
fn the_repetition_before_a_lost_last_one_does_not_stand_in_for_it() {
    let mut clip = squat_clip(3);
    let lift = 1.0 + 2.0 * REP_S + 1.8;
    clip.lose_frames((lift + 0.3, lift + 0.7));
    let set = clip.analyze();
    assert_eq!(value(set.rep_count), 3);
    assert_eq!(set.velocity_loss_pct.reason(), Some(Why::TrackingDropout));
    assert_eq!(
        set.last_mean_velocity_m_s.reason(),
        Some(Why::TrackingDropout)
    );
    assert!(set.best_mean_velocity_m_s.value().is_some());
}

#[test]
fn a_gap_that_could_hide_a_repetition_leaves_the_count_unknown() {
    let mut clip = squat_clip(4);
    clip.lose_frames((1.0 + REP_S, 1.0 + 2.0 * REP_S));
    let set = clip.analyze();
    assert_eq!(set.rep_count.reason(), Some(Why::TrackingDropout));
    assert_eq!(set.reps.len(), 3);
    assert!(set.longest_untracked_ms >= 3400);
}

#[test]
fn one_hidden_leg_leaves_the_other_to_measure() {
    let mut clip = squat_clip(3);
    clip.hide(&RIGHT_LEG, (0.0, 100.0));
    let set = clip.analyze();
    assert_eq!(value(set.rep_count), 3);
    close(value(set.median_rom_deg).into(), Move::Squat.rom(0.4), 0.5);
    assert_eq!(set.rom_asymmetry_deg.reason(), Some(Why::OccludedFarSide));
}

#[test]
fn pull_ups_need_no_legs() {
    let script = (0..3).fold(Script::new().hold(1.0), |s, _| s.rep(0.4, TEMPO));
    let mut clip = Camera::default().film(Move::PullUp, &script);
    for frame in &mut clip.frames {
        for joint in LEFT_LEG
            .into_iter()
            .chain(RIGHT_LEG)
            .chain([J::Root, J::Spine])
        {
            frame.joints[joint as usize] = None;
        }
    }
    for id in ["pullups", "chin-up"] {
        clip.id = id;
        let set = clip.analyze();
        assert_eq!(set.movement_def_id.as_deref(), Some(id));
        assert_eq!(value(set.rep_count), 3);
        close(value(set.reps[0].displacement_mm).into(), 400.0, 4.0);
    }
}

#[test]
fn a_recording_that_stops_during_the_lift_has_no_count() {
    let mut clip = squat_clip(3);
    let stop = 1.0 + 2.0 * REP_S + 1.8 + 0.7;
    clip.lose_frames((stop, 100.0));
    clip.end_ms = (stop * 1000.0) as i32;
    let set = clip.analyze();
    assert_eq!(set.rep_count.reason(), Some(Why::NotCaptured), "{set:#?}");
    assert_eq!(set.reps.len(), 2);
    assert_eq!(set.velocity_loss_pct.reason(), Some(Why::NotCaptured));

    // A tenth of a second at the top is enough to know that the lift was over.
    for extra in [1.12, 1.3] {
        let mut clip = squat_clip(3);
        let stop = 1.0 + 2.0 * REP_S + 1.8 + extra;
        clip.lose_frames((stop + 0.01, 100.0));
        clip.end_ms = (stop * 1000.0) as i32;
        assert_eq!(value(clip.analyze().rep_count), 3, "{extra}");
    }
}

#[test]
fn a_recording_that_starts_on_the_way_down_keeps_what_it_saw() {
    let mut clip = squat_clip(3);
    clip.lose_frames((0.0, 1.5));
    let set = Clip { ..clip }.analyze();
    let first = &set.reps[0];
    assert!(first.eccentric_ms.reason().is_some());
    assert!(first.rom_deg.reason().is_some());
    close(value(first.mean_concentric_vel_m_s).into(), 0.4, 0.02);
}

#[test]
fn too_few_frames_count_but_do_not_measure() {
    let camera = Camera {
        fps: 10.0,
        ..Camera::default()
    };
    let set = camera.film(Move::Squat, &squats(3)).analyze();
    assert_eq!(value(set.rep_count), 3);
    assert_eq!(set.median_rom_deg.reason(), Some(Why::FrameRateTooLow));
    assert_eq!(set.velocity_loss_pct.reason(), Some(Why::FrameRateTooLow));
}

// ---- What the source doesn't report ----

/// Vision 3D gives no confidence for single joints.
#[test]
fn without_joint_confidence_the_sides_are_not_compared() {
    let camera = Camera {
        confidence: None,
        ..Camera::default()
    };
    let set = camera.film(Move::Squat, &squats(3)).analyze();
    assert_eq!(value(set.rep_count), 3);
    assert_eq!(
        set.rom_asymmetry_deg.reason(),
        Some(Why::ConfidenceNotReported)
    );
    assert!(set.notes.contains(&Note::ConfidenceNotReported));
}

#[test]
fn without_gravity_vertical_speed_is_unknown() {
    let mut clip = squat_clip(3);
    clip.context.up = None;
    let set = clip.analyze();
    assert_eq!(value(set.rep_count), 3);
    close(value(set.median_rom_deg).into(), Move::Squat.rom(0.4), 0.5);
    assert_eq!(
        set.velocity_loss_pct.reason(),
        Some(Why::NoVerticalReference)
    );
    assert!(set.notes.contains(&Note::PostureNotChecked));
}

/// LiDAR drops out during the second repetition and Vision falls back to an assumed height.
#[test]
fn a_change_of_scale_spoils_only_that_repetition() {
    let mut clip = squat_clip(4);
    clip.context.owner_height_m = Some(1.8);
    let lift = 1.0 + REP_S + 1.8;
    for frame in clip.between((lift + 0.5, 100.0)) {
        frame.height = Some(HeightEstimation::Reference);
    }
    let set = clip.analyze();
    assert_eq!(value(set.rep_count), 4);
    let sources: Vec<_> = set
        .reps
        .iter()
        .map(|rep| {
            rep.mean_concentric_vel_m_s
                .source()
                .ok_or(rep.mean_concentric_vel_m_s.reason())
        })
        .collect();
    assert_eq!(
        sources,
        [
            Ok(MetricSource::Pose3dLidarScale),
            Err(Some(Why::MixedScale)),
            Ok(MetricSource::Pose3dOwnerHeight),
            Ok(MetricSource::Pose3dOwnerHeight),
        ]
    );
    // Speeds on two scales aren't compared, so only the last two repetitions count.
    let Measured::Measured { coverage, .. } = set.velocity_loss_pct else {
        panic!("{:?}", set.velocity_loss_pct);
    };
    assert_eq!(coverage, 0.5);
}

// ---- 2D ----

#[test]
fn a_side_view_in_2d_gives_angles_and_no_distances() {
    let set = Camera::flat(90.0).film(Move::Squat, &squats(3)).analyze();
    assert_eq!(value(set.rep_count), 3);
    close(value(set.median_rom_deg).into(), Move::Squat.rom(0.4), 0.5);
    assert_eq!(set.median_rom_deg.source(), Some(MetricSource::Pose2d));
    assert_eq!(set.rom_asymmetry_deg.reason(), Some(Why::OccludedFarSide));
    assert_eq!(set.velocity_loss_pct.reason(), Some(Why::No3dScale));
    assert_eq!(set.timing_basis, Some(TimingBasis::JointAngle));
    close(value(set.reps[0].concentric_ms).into(), 1000.0, 120.0);
}

#[test]
fn an_oblique_2d_view_is_refused() {
    let set = Camera::flat(45.0).film(Move::Squat, &squats(3)).analyze();
    assert_eq!(set.rep_count.reason(), Some(Why::CameraAngleOblique));
    assert_eq!(set.median_rom_deg.reason(), Some(Why::CameraAngleOblique));

    // Lying down, the trunk shortens as the camera turns, and that has to be allowed for.
    for (yaw, seen) in [(0.0, true), (20.0, true), (40.0, false), (90.0, false)] {
        let set = Camera::flat(yaw).film(Move::Bench, &presses()).analyze();
        assert_eq!(set.rep_count.value().is_some(), seen, "{yaw}");
    }
    for (yaw, seen) in [(90.0, true), (70.0, true), (50.0, false)] {
        let set = Camera::flat(yaw).film(Move::PushUp, &presses()).analyze();
        assert_eq!(set.rep_count.value().is_some(), seen, "{yaw}");
    }

    let set = Camera::flat(0.0)
        .film(Move::LateralLunge, &squats(2))
        .analyze();
    assert_eq!(set.rep_count.reason(), Some(Why::NoReliable2dView));

    let mut clip = Camera::flat(90.0).film(Move::Squat, &squats(2));
    clip.context.image_aspect = None;
    assert_eq!(clip.analyze().rep_count.reason(), Some(Why::NoImageAspect));
}

// ---- Watch ----

fn presses() -> Script {
    (0..3).fold(Script::new().hold(1.0), |s, _| s.rep(0.35, TEMPO))
}

/// 2D gives no distances, but on a dumbbell press the wrist moves with the weight.
#[test]
fn the_watch_measures_velocity_when_the_camera_cannot() {
    let script = presses();
    let mut clip = Camera::flat(0.0).film(Move::Bench, &script);
    assert_eq!(
        clip.analyze().velocity_loss_pct.reason(),
        Some(Why::No3dScale)
    );

    let height = |t: f64| -script.at(t.max(0.0)).0;
    clip.imu = watch(script.seconds(), 0.0, height);
    let set = clip.analyze();
    assert_eq!(value(set.rep_count), 3);
    for rep in &set.reps {
        assert_eq!(
            rep.mean_concentric_vel_m_s.source(),
            Some(MetricSource::WatchImu)
        );
        close(value(rep.displacement_mm).into(), 350.0, 10.0);
        close(value(rep.mean_concentric_vel_m_s).into(), 0.35, 0.04);
        close(
            value(rep.peak_concentric_vel_m_s).into(),
            true_lift(0.35, 1.0).1,
            0.02,
        );
    }

    clip.imu = watch(script.seconds(), 0.05, height);
    let set = clip.analyze();
    assert_eq!(set.velocity_loss_pct.reason(), Some(Why::ImuDriftTooHigh));
    assert_eq!(value(set.rep_count), 3);
}

#[test]
fn the_camera_is_preferred_and_other_lifts_ignore_the_watch() {
    let script = presses();
    let mut clip = Camera::default().film(Move::Bench, &script);
    clip.imu = watch(script.seconds(), 0.0, |t| -script.at(t.max(0.0)).0);
    assert_eq!(
        clip.analyze().velocity_loss_pct.source(),
        Some(MetricSource::Pose3dLidarScale)
    );
    // On a squat the wrist isn't a stand-in for the bar.
    let mut clip = Camera::flat(90.0).film(Move::Squat, &squats(3));
    clip.imu = watch(12.0, 0.0, |t| -script.at(t.max(0.0)).0);
    assert_eq!(
        clip.analyze().velocity_loss_pct.reason(),
        Some(Why::No3dScale)
    );
}

// ---- Bad input ----

#[test]
fn empty_recordings_measure_nothing() {
    let mut clip = squat_clip(2);
    clip.frames.clear();
    assert_eq!(clip.analyze().rep_count.reason(), Some(Why::NoPose));
    let mut clip = squat_clip(2);
    for frame in &mut clip.frames {
        frame.joints = [None; coach_motion::JOINT_COUNT];
    }
    let set = clip.analyze();
    assert_eq!(set.rep_count.reason(), Some(Why::NoPose));
    assert_eq!(set.frame_coverage, 0.0);
}

#[test]
fn non_finite_joints_are_missing_joints() {
    let mut clip = squat_clip(3);
    for (i, frame) in clip.frames.iter_mut().enumerate() {
        let bad = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY][i % 3];
        if i % 7 == 0 {
            frame.joints[J::LeftKnee as usize] = Some(Joint {
                position: [0.0, bad, 0.0],
                confidence: Some(0.9),
            });
        } else if i % 7 == 3 {
            frame.joints[J::Root as usize].as_mut().unwrap().confidence = Some(f32::NAN);
        }
    }
    let set = clip.analyze();
    assert!(set.notes.contains(&Note::NonFiniteInput));
    assert_eq!(value(set.rep_count), 3);
    close(value(set.median_rom_deg).into(), Move::Squat.rom(0.4), 1.0);
}

#[test]
fn frame_order_does_not_matter() {
    let ordered = squat_clip(3).analyze();
    let mut clip = squat_clip(3);
    clip.frames.reverse();
    clip.frames.push(clip.frames[10]);
    let mut set = clip.analyze();
    assert_eq!(set.notes, [Note::FramesReordered]);
    set.notes.clear();
    assert_eq!(set, ordered);
}

/// Nonsense must never crash, take for ever or leave a number that isn't one.
#[test]
fn garbage_never_panics_or_leaks_a_non_number() {
    let mut noise = Noise::new(7);
    for round in 0..300 {
        let movement = [Move::Squat, Move::Bench, Move::FireHydrant, Move::Superman][round % 4];
        let mut clip = Camera::default().film(movement, &squats(1));
        for frame in &mut clip.frames {
            for joint in &mut frame.joints {
                let v = |noise: &mut Noise| match (noise.uniform() * 40.0) as u32 {
                    0 => f32::NAN,
                    1 => f32::MAX,
                    2 => f32::MIN_POSITIVE,
                    3 => 0.0,
                    _ => noise.normal() as f32,
                };
                if noise.uniform() < 0.5 {
                    *joint = Some(Joint {
                        position: [v(&mut noise), v(&mut noise), v(&mut noise)],
                        confidence: Some(v(&mut noise)),
                    });
                }
            }
            if noise.uniform() < 0.05 {
                frame.t_ms = [i32::MIN, i32::MAX, 0, -1][(noise.uniform() * 4.0) as usize];
            }
        }
        if round % 3 == 0 {
            clip.context.pose_source = PoseSource::Vision2d;
            clip.context.image_aspect = Some(0.75);
        }
        let heights: Vec<f64> = (0..600).map(|_| noise.uniform()).collect();
        clip.imu = watch(5.0, 0.0, |t| heights[(t * 100.0) as usize]);
        for (start, end) in [(0, clip.end_ms), (i32::MIN, i32::MAX), (5, 5), (100, 0)] {
            let mut input = clip.input();
            (input.start_ms, input.end_ms) = (start, end);
            let set = coach_motion::analyze_set(
                &input,
                coach_motion::MovementRegistry::builtin(),
                &coach_motion::Settings::default(),
            );
            let json = serde_json::to_string(&set).unwrap();
            // serde_json writes NaN and infinity as null.
            assert!(!json.contains("\"value\":null"), "{json}");
            assert!(!json.contains("\"coverage\":null"), "{json}");
        }
    }
}
