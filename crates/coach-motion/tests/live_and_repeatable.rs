//! The live preview agrees with the final analysis, and the analysis always gives the same bits.

mod synthetic;

use coach_motion::{LiveRepEvent, LiveRepTracker, MovementRegistry, SetAnalysis, Settings};
use synthetic::*;

const TEMPO: [f64; 4] = [1.5, 0.3, 1.0, 0.7];

fn live(clip: &Clip) -> Vec<(i32, LiveRepEvent)> {
    let def = MovementRegistry::builtin().exercise(clip.id).unwrap();
    let mut tracker = LiveRepTracker::new(def.clone(), clip.context, Settings::default());
    clip.frames
        .iter()
        .filter_map(|frame| Some((frame.t_ms, tracker.push_pose(frame)?)))
        .collect()
}

#[test]
fn live_repetitions_arrive_once_each_and_soon_after_the_lift() {
    for (movement, depth) in [(Move::Squat, 0.4), (Move::Bench, 0.35), (Move::PullUp, 0.4)] {
        for noise_m in [0.0, 0.003] {
            let camera = Camera {
                noise_m,
                ..Camera::default()
            };
            let script = (0..6).fold(Script::new().hold(1.0), |s, _| s.rep(depth, TEMPO));
            let clip = camera.film(movement, &script);
            let set = clip.analyze();
            let events = live(&clip);
            let label = format!("{movement:?} {noise_m}");
            let indices: Vec<_> = events.iter().map(|(_, e)| e.rep_index).collect();
            assert_eq!(indices, [1, 2, 3, 4, 5, 6], "{label}");
            for ((t, event), rep) in events.iter().zip(&set.reps) {
                let lifted = if movement == Move::PullUp {
                    rep.reversal_ms
                } else {
                    rep.end_ms
                };
                assert!((-300..=700).contains(&(t - lifted)), "{label} {t} {lifted}");
                let rom = |m: coach_motion::Measured<f32>| m.value().copied();
                if let (Some(live), Some(last)) = (
                    rom(event.mean_concentric_vel_m_s),
                    rom(rep.mean_concentric_vel_m_s),
                ) {
                    assert!((live / last - 1.0).abs() < 0.2, "{label} {live} {last}");
                }
            }
        }
    }
}

/// Old frames are let go during a long recording, which mustn't lose or repeat a count.
#[test]
fn a_long_recording_keeps_counting() {
    let set = |script: Script, n, tempo| (0..n).fold(script, |s, _| s.rep(0.4, tempo));
    let script = set(Script::new().hold(35.0), 10, TEMPO).hold(32.0);
    // Without a pause, frames are let go in the middle of things.
    let script = set(script, 20, [1.0, 0.0, 1.0, 0.0]).hold(2.0);
    let camera = Camera {
        noise_m: 0.003,
        ..Camera::default()
    };
    let clip = camera.film(Move::Squat, &script);
    let indices: Vec<_> = live(&clip).iter().map(|(_, e)| e.rep_index).collect();
    assert_eq!(indices, (1..=30).collect::<Vec<_>>());
}

fn noisy_set() -> (Clip, SetAnalysis) {
    let camera = Camera {
        noise_m: 0.004,
        time_jitter_ms: 6.0,
        drop: 0.05,
        ..Camera::default()
    };
    let script = (0..5).fold(Script::new().hold(1.0), |s, _| s.rep(0.4, TEMPO));
    let clip = camera.film(Move::Squat, &script);
    let set = clip.analyze();
    (clip, set)
}

/// FNV-1a.
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The same value on every platform. If it changes on purpose, raise `ANALYZER_VERSION` once
/// results have been stored; if it differs only on one platform, something isn't portable.
#[test]
fn the_same_recording_gives_the_same_bits() {
    let (clip, set) = noisy_set();
    assert_eq!(clip.analyze(), set);
    let json = serde_json::to_string(&set).unwrap();
    assert_eq!(hash(&json), 0x295c_c39a_28dd_2e2d, "{:#x}", hash(&json));
}

#[test]
fn an_analysis_survives_being_stored() {
    let (_, set) = noisy_set();
    let json = serde_json::to_string(&set).unwrap();
    assert_eq!(serde_json::from_str::<SetAnalysis>(&json).unwrap(), set);
}

/// `cargo test --release -p coach-motion --test live_and_repeatable -- --ignored --nocapture`
#[test]
#[ignore = "prints timings"]
#[expect(
    clippy::disallowed_methods,
    reason = "timing the code, not measuring a set"
)]
fn cost_of_a_long_set() {
    for reps in [10, 30, 60] {
        let script = (0..reps).fold(Script::new().hold(1.0), |s, _| s.rep(0.4, TEMPO));
        let clip = Camera::default().film(Move::Squat, &script);
        let start = std::time::Instant::now();
        clip.analyze();
        let once = start.elapsed();
        let start = std::time::Instant::now();
        live(&clip);
        println!(
            "{:.0} s set: one analysis {once:?}, live total {:?}",
            script.seconds(),
            start.elapsed()
        );
    }
}
