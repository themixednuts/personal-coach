//! Clean and noisy sets whose measurements are known by construction.

mod synthetic;

use coach_core::exercises::Force;
use coach_core::training::MovementPattern;
use coach_motion::{
    HeightEstimation, Measured, MetricSource, MovementRegistry, Note, PoseSource, ScaleSource,
    Settings, Side, TimingBasis, UnmeasuredReason, analyze_set,
};
use synthetic::*;

const FRAME_MS: f64 = 1000.0 / 30.0;

fn value<T: Copy + std::fmt::Debug>(m: Measured<T>) -> T {
    *m.value().unwrap_or_else(|| panic!("{m:?}"))
}

fn reps(depth: f64, tempo: [f64; 4], n: usize) -> Script {
    (0..n).fold(Script::new().hold(1.0), |script, _| {
        script.rep(depth, tempo)
    })
}

/// The design's reference set: 2 s down, 0.5 s pause, and a lift slowing from 1.0 s to 1.4 s.
#[test]
fn a_slowing_squat_set_is_measured_exactly() {
    let depth = 0.45;
    let lifts = [1.0, 1.1, 1.2, 1.3, 1.4];
    let script = lifts.iter().fold(Script::new().hold(1.0), |script, &lift| {
        script.rep(depth, [2.0, 0.5, lift, 0.8])
    });
    let set = Camera::default().film(Move::Squat, &script).analyze();

    assert_eq!(value(set.rep_count), 5);
    assert!(set.other_movements.is_empty());
    assert_eq!(set.timing_basis, Some(TimingBasis::Travel));
    assert_eq!(set.scale_source, Some(ScaleSource::LidarMeasured));
    for (rep, lift) in set.reps.iter().zip(lifts) {
        let (mean, peak) = true_lift(depth, lift);
        close(value(rep.rom_deg).into(), Move::Squat.rom(depth), 0.5);
        close(
            value(rep.angle_min_deg).into(),
            Move::Squat.angle(depth),
            0.5,
        );
        close(value(rep.displacement_mm).into(), depth * 1000.0, 3.0);
        close(
            value(rep.concentric_ms).into(),
            lift * 1000.0,
            FRAME_MS + 10.0,
        );
        close(value(rep.eccentric_ms).into(), 2000.0, FRAME_MS + 20.0);
        close(value(rep.mean_concentric_vel_m_s).into(), mean, 0.02);
        close(value(rep.peak_concentric_vel_m_s).into(), peak, 0.02);
        close(value(rep.rom_asymmetry_deg).into(), 0.0, 0.1);
        assert_eq!(
            rep.mean_concentric_vel_m_s.source(),
            Some(MetricSource::Pose3dLidarScale)
        );
        // The parts add up to the whole.
        assert_eq!(
            value(rep.eccentric_ms) + value(rep.reversal_pause_ms) + value(rep.concentric_ms),
            (rep.end_ms - rep.start_ms) as u32
        );
    }
    for pair in set.reps.windows(2) {
        let rest = (pair[1].start_ms - pair[0].end_ms) as u32;
        assert_eq!(value(pair[0].rest_pause_ms), rest);
    }
    assert_eq!(
        set.reps[4].rest_pause_ms.reason(),
        Some(UnmeasuredReason::NoFollowingRep)
    );

    let (best, last) = (depth / 1.0, depth / 1.4);
    close(value(set.best_mean_velocity_m_s).into(), best, 0.02);
    close(value(set.last_mean_velocity_m_s).into(), last, 0.02);
    close(
        value(set.velocity_loss_pct).into(),
        (best - last) / best * 100.0,
        1.5,
    );
    close(f64::from(value(set.concentric_change_ms)), 400.0, FRAME_MS);
    close(value(set.rom_drop_deg).into(), 0.0, 0.1);
    close(set.frame_coverage.into(), 1.0, 0.01);
}

#[test]
fn every_movement_reads_its_own_angle_and_distance() {
    for (movement, depth) in [
        (Move::Squat, 0.4),
        (Move::Bench, 0.35),
        (Move::PushUp, 0.3),
        (Move::PullUp, 0.4),
        (Move::Row, 0.35),
        (Move::Superman, 0.15),
    ] {
        let script = reps(depth, [1.2, 0.3, 1.0, 0.6], 4);
        let set = Camera::default().film(movement, &script).analyze();
        assert_eq!(value(set.rep_count), 4, "{movement:?} {set:#?}");
        close(value(set.median_rom_deg).into(), movement.rom(depth), 0.6);
        // Concentric-first movements lift on the way out.
        let lift = match movement {
            Move::PullUp | Move::Row | Move::Superman => 1.2,
            _ => 1.0,
        };
        let (mean, _) = true_lift(depth, lift);
        for rep in &set.reps {
            close(value(rep.displacement_mm).into(), depth * 1000.0, 4.0);
            close(value(rep.mean_concentric_vel_m_s).into(), mean, 0.02);
            close(
                value(rep.concentric_ms).into(),
                lift * 1000.0,
                FRAME_MS + 10.0,
            );
        }
    }
}

#[test]
fn alternating_lunges_and_one_leg_raises_know_the_side() {
    let script = Script::new()
        .hold(1.0)
        .sides(1.2, 0.35, 0.0)
        .sides(1.0, 0.0, 0.0)
        .hold(0.5)
        .sides(1.2, 0.0, 0.3)
        .sides(1.0, 0.0, 0.0)
        .hold(0.5);
    let set = Camera::default()
        .film(Move::LateralLunge, &script)
        .analyze();
    assert_eq!(value(set.rep_count), 2);
    let sides: Vec<_> = set.reps.iter().map(|rep| rep.side).collect();
    assert_eq!(sides, [Some(Side::Left), Some(Side::Right)]);
    let (left, right) = (Move::LateralLunge.rom(0.35), Move::LateralLunge.rom(0.3));
    close(value(set.reps[0].rom_deg).into(), left, 0.6);
    close(value(set.rom_asymmetry_deg).into(), left - right, 1.0);
    close(value(set.reps[1].displacement_mm).into(), 300.0, 4.0);

    let script = (0..3).fold(Script::new().hold(1.0), |script, _| {
        script.sides(1.0, 0.0, 0.9).sides(1.0, 0.0, 0.0).hold(0.4)
    });
    let set = Camera::default().film(Move::FireHydrant, &script).analyze();
    assert_eq!(value(set.rep_count), 3);
    assert_eq!(set.reps[0].side, Some(Side::Right));
    close(
        value(set.median_rom_deg).into(),
        Move::FireHydrant.rom(0.9),
        0.5,
    );
    // No single point follows the load here, and only one leg was trained.
    assert_eq!(
        set.reps[0].mean_concentric_vel_m_s.reason(),
        Some(UnmeasuredReason::NotApplicable)
    );
    assert_eq!(set.timing_basis, Some(TimingBasis::JointAngle));
    assert_eq!(
        set.rom_asymmetry_deg.reason(),
        Some(UnmeasuredReason::TooFewReps)
    );
}

#[test]
fn uneven_arms_show_as_asymmetry() {
    let script = (0..3).fold(Script::new().hold(1.0), |script, _| {
        script
            .sides(1.0, 0.35, 0.3)
            .hold(0.3)
            .sides(1.0, 0.0, 0.0)
            .hold(0.5)
    });
    let set = Camera::default().film(Move::Bench, &script).analyze();
    let want = Move::Bench.rom(0.35) - Move::Bench.rom(0.3);
    close(value(set.rom_asymmetry_deg).into(), want, 0.6);
}

/// Without LiDAR, Vision assumes everyone is 1.8 m tall.
#[test]
fn the_owners_height_scales_distances_and_nothing_else() {
    let camera = Camera {
        height: HeightEstimation::Reference,
        source: PoseSource::Vision3dRgbOnly,
        ..Camera::default()
    };
    let mut clip = camera.film(Move::Squat, &reps(0.4, [1.5, 0.3, 1.0, 0.6], 3));
    let unknown = clip.analyze();
    assert_eq!(value(unknown.rep_count), 3);
    close(
        value(unknown.median_rom_deg).into(),
        Move::Squat.rom(0.4),
        0.5,
    );
    assert_eq!(
        unknown.velocity_loss_pct.reason(),
        Some(UnmeasuredReason::No3dScale)
    );
    assert_eq!(unknown.scale_source, None);
    assert_eq!(unknown.timing_basis, Some(TimingBasis::JointAngle));

    clip.context.owner_height_m = Some(1.62);
    let known = clip.analyze();
    assert_eq!(known.scale_source, Some(ScaleSource::OwnerHeight));
    assert_eq!(
        known.reps[0].displacement_mm.source(),
        Some(MetricSource::Pose3dOwnerHeight)
    );
    close(value(known.reps[0].displacement_mm).into(), 360.0, 3.0);
    assert_eq!(known.reps[0].rom_deg, unknown.reps[0].rom_deg);

    // An entry mistake is not a scale.
    clip.context.owner_height_m = Some(162.0);
    assert_eq!(
        clip.analyze().velocity_loss_pct.reason(),
        Some(UnmeasuredReason::No3dScale)
    );
}

/// 1 cm of independent noise on every joint coordinate, uneven frame times and 10% of frames
/// lost. Counts and ranges must hold, and velocities must be refused rather than wrong.
#[test]
fn noise_jitter_and_dropped_frames_do_not_change_the_count() {
    let mut unknown = 0;
    for (movement, depth) in [
        (Move::Squat, 0.4),
        (Move::Bench, 0.35),
        (Move::PushUp, 0.3),
        (Move::PullUp, 0.4),
        (Move::Row, 0.35),
        (Move::LateralLunge, 0.35),
    ] {
        for seed in 1..=20 {
            for fps in [20.0, 30.0] {
                let camera = Camera {
                    fps,
                    seed,
                    noise_m: 0.01,
                    time_jitter_ms: 8.0,
                    drop: 0.1,
                    ..Camera::default()
                };
                let lunge = movement == Move::LateralLunge;
                let script = (0..6).fold(Script::new().hold(1.0), |script, i| {
                    let left = if lunge && i % 2 == 0 { 0.0 } else { depth };
                    let right = if lunge && i % 2 == 1 { 0.0 } else { depth };
                    script
                        .sides(1.2, left, right)
                        .hold(0.2)
                        .to(1.1, 0.0)
                        .hold(0.7)
                });
                let set = camera.film(movement, &script).analyze();
                let label = format!("{movement:?} seed {seed} at {fps} fps");
                match set.rep_count.reason() {
                    None => assert_eq!(value(set.rep_count), 6, "{label}"),
                    // Noise at the very end can look like a lift that was cut off. That may
                    // cost the count, but never make it wrong.
                    Some(reason) => {
                        assert_eq!(reason, UnmeasuredReason::NotCaptured, "{label}");
                        unknown += 1;
                        continue;
                    }
                }
                let rom: f64 = value(set.median_rom_deg).into();
                // The largest minus the smallest angle always picks up some noise.
                assert!((rom - movement.rom(depth)).abs() < 12.0, "{label}: {rom}");
                for rep in &set.reps {
                    assert!(rep.peak_concentric_vel_m_s.value().is_none(), "{label}");
                }
            }
        }
    }
    assert!(unknown <= 4, "{unknown} of 240");
}

/// At 3 mm of noise mean velocity is given, and it has to be right.
#[test]
fn moderate_noise_leaves_mean_velocity_usable() {
    let mut errors = Vec::new();
    for (movement, depth, lift) in [
        (Move::Squat, 0.4, 1.0),
        (Move::PushUp, 0.3, 1.0),
        (Move::PullUp, 0.4, 1.2),
        (Move::Row, 0.35, 1.2),
    ] {
        for seed in 1..=20 {
            let camera = Camera {
                seed,
                noise_m: 0.003,
                time_jitter_ms: 5.0,
                ..Camera::default()
            };
            let set = camera
                .film(movement, &reps(depth, [1.2, 0.3, 1.0, 0.7], 5))
                .analyze();
            assert_eq!(value(set.rep_count), 5);
            for rep in &set.reps {
                let mean = f64::from(value(rep.mean_concentric_vel_m_s));
                errors.push(mean / (depth / lift) - 1.0);
            }
        }
    }
    let n = errors.len() as f64;
    let bias = errors.iter().sum::<f64>() / n;
    let spread = (errors.iter().map(|e| (e - bias) * (e - bias)).sum::<f64>() / n).sqrt();
    assert!(bias.abs() < 0.04 && spread < 0.07, "{bias} {spread}");
}
#[test]
fn other_exercises_are_measured_by_their_pattern() {
    let clip = Camera::default().film(Move::Squat, &reps(0.4, [1.5, 0.3, 1.0, 0.6], 3));
    let registry = MovementRegistry::builtin();
    let analyze = |pattern| {
        let mut input = clip.input();
        input.exercise_id = "goblet-squat";
        input.pattern = pattern;
        analyze_set(&input, registry, &Settings::default())
    };
    let set = analyze(Some(MovementPattern::Squat));
    assert_eq!(value(set.rep_count), 3);
    assert_eq!(set.movement_def_id.as_deref(), Some("pattern-squat"));
    assert!(set.notes.contains(&Note::PatternDefinition));
    close(value(set.median_rom_deg).into(), Move::Squat.rom(0.4), 0.5);

    let unknown = analyze(Some(MovementPattern::Accessory));
    assert_eq!(
        unknown.rep_count.reason(),
        Some(UnmeasuredReason::NoMovementDefinition)
    );
    assert!(unknown.reps.is_empty());
}

#[test]
fn a_plank_is_timed_and_lying_down_is_not() {
    let clip = Camera::default().film(Move::PushUp, &Script::new().hold(20.0));
    let plank = |clip: &Clip| {
        let mut input = clip.input();
        input.exercise_id = "plank";
        input.pattern = Some(MovementPattern::Core);
        input.force = Some(Force::Static);
        analyze_set(&input, MovementRegistry::builtin(), &Settings::default())
    };
    let set = plank(&clip);
    close(value(set.hold_ms).into(), 20_000.0, 40.0);
    assert_eq!(
        set.rep_count.reason(),
        Some(UnmeasuredReason::NotApplicable)
    );

    let lying = Camera::default().film(Move::Superman, &Script::new().hold(20.0));
    assert_eq!(
        plank(&lying).hold_ms.reason(),
        Some(UnmeasuredReason::NoReps)
    );

    let mut lost = clip;
    lost.lose_frames((9.0, 12.0));
    assert_eq!(
        plank(&lost).hold_ms.reason(),
        Some(UnmeasuredReason::TrackingDropout)
    );
}

#[test]
fn a_still_person_did_zero_reps() {
    let set = Camera {
        noise_m: 0.01,
        ..Camera::default()
    }
    .film(Move::Squat, &Script::new().hold(20.0))
    .analyze();
    // Watched throughout and nothing happened: that is a measured zero.
    assert_eq!(value(set.rep_count), 0);
    assert_eq!(
        set.velocity_loss_pct.reason(),
        Some(UnmeasuredReason::NoReps)
    );
}
