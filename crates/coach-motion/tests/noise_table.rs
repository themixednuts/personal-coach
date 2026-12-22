//! Prints how joint noise affects the measurements. `Settings` and `README.md` quote it.
//!
//! `cargo test --release -p coach-motion --test noise_table -- --ignored --nocapture`

mod synthetic;

use coach_motion::{MovementRegistry, Settings, analyze_set};
use synthetic::*;

/// Mean and standard deviation of the errors.
fn spread(errors: &[f64]) -> String {
    let n = errors.len() as f64;
    let mean = errors.iter().sum::<f64>() / n;
    let variance = errors.iter().map(|e| (e - mean) * (e - mean)).sum::<f64>() / n;
    format!("{mean:+5.1} ± {:4.1}", variance.sqrt())
}

#[test]
#[ignore = "prints a table"]
fn errors_by_noise() {
    // Measure everything, however noisy.
    let settings = Settings {
        max_travel_noise_share: f64::INFINITY,
        max_peak_noise_share: f64::INFINITY,
        ..Settings::default()
    };
    let lifts = [1.0, 1.05, 1.1, 1.2, 1.3];
    println!(
        "movement fps mm | wrong counts | mean velocity % | peak velocity % | range ° | loss points | noise share of travel"
    );
    for (movement, depth) in [(Move::Squat, 0.4), (Move::PushUp, 0.3), (Move::Bench, 0.35)] {
        for fps in [15.0, 30.0, 60.0] {
            for noise_m in [0.0, 0.002, 0.005, 0.01] {
                let [mut mean, mut peak, mut rom, mut loss, mut share] = [const { Vec::new() }; 5];
                let mut wrong = 0;
                for seed in 1..=200 {
                    let script = lifts.iter().fold(Script::new().hold(1.0), |script, &lift| {
                        script.rep(depth, [1.5, 0.3, lift, 0.7])
                    });
                    let camera = Camera {
                        fps,
                        seed,
                        noise_m,
                        time_jitter_ms: 5.0,
                        ..Camera::default()
                    };
                    let clip = camera.film(movement, &script);
                    let set = analyze_set(&clip.input(), MovementRegistry::builtin(), &settings);
                    if set.rep_count.value() != Some(&5) {
                        wrong += 1;
                        continue;
                    }
                    for (rep, lift) in set.reps.iter().zip(lifts) {
                        let percent = |got: f32, want: f64| (f64::from(got) / want - 1.0) * 100.0;
                        let (true_mean, true_peak) = true_lift(depth, lift);
                        if let Some(&v) = rep.mean_concentric_vel_m_s.value() {
                            mean.push(percent(v, true_mean));
                        }
                        if let Some(&v) = rep.peak_concentric_vel_m_s.value() {
                            peak.push(percent(v, true_peak));
                        }
                        if let Some(&v) = rep.rom_deg.value() {
                            rom.push(f64::from(v) - movement.rom(depth));
                        }
                    }
                    if let Some(&v) = set.velocity_loss_pct.value() {
                        loss.push(f64::from(v) - (1.0 - 1.0 / 1.3) * 100.0);
                    }
                    if let Some(mm) = set.tracking_noise_mm {
                        share.push(f64::from(mm) / 1000.0 / depth);
                    }
                }
                println!(
                    "{movement:?} {fps} {} | {wrong} | {} | {} | {} | {} | {:.3}",
                    noise_m * 1000.0,
                    spread(&mean),
                    spread(&peak),
                    spread(&rom),
                    spread(&loss),
                    share.iter().sum::<f64>() / share.len() as f64
                );
            }
        }
    }
}
