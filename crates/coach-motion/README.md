# coach-motion

Turns body keypoints and Apple Watch motion into measured facts about one set: repetitions, range
of motion, tempo, velocity and its drop-off, side-to-side difference and heart rate. It does no
I/O and gives no scores. A value it can't measure is `Unmeasured` with a reason.

- `analyze_set` measures a finished recording. Its answer is the one to store.
- `LiveRepTracker` previews repetitions during a set by running the same analysis on the latest
  frames.
- `data/movement-defs.json` says which joint and point to follow for each exercise.
- `src/settings.rs` holds every other tunable number, with its source or the word "Unsupported".

## What the app must supply

- Joints in the **camera's** axes. Vision 3D reports them relative to the hip, so rotate them with
  `cameraOriginMatrix`. The axes must not turn during a set.
- `up`, from the phone's motion sensor. Without it there is no vertical distance or velocity.
- `height` on every 3D frame (`heightEstimation`). Without LiDAR, distances need the owner's height.
- `image_aspect` for 2D.
- `confidence: None` for Vision 3D joints, because Vision doesn't report it. The two sides then
  aren't compared.
- About 0.2 s of recording after the last repetition, or it looks cut off and the count is
  unmeasured.

## What the tests prove

The recordings in `tests/` come from a stick figure that moves exactly as told, so the right answer
is known. They show that the arithmetic is right and that broken recordings are handled. **They
say nothing about accuracy on real people**: Vision's errors are not random jitter, and clothing,
plates, benches and camera position all matter. No published validation of Apple's 3D joint angles
was found.

With random jitter on every joint, 30 frames per second and no refusals (`tests/noise_table.rs`,
squat of 0.4 m; error ± standard deviation for one repetition):

| Jitter | Mean velocity | Peak velocity | Range of motion |
| --- | --- | --- | --- |
| 2 mm | -2% ± 3% | +9% ± 5% | +1° |
| 5 mm | -3% ± 6% | +26% ± 11% | +2° |
| 10 mm | -2% ± 10% | +59% ± 21% | +4° |

So peak velocity is refused as `TooNoisy` first, then mean velocity. Range of motion is always
given; it reads slightly high, and `tracking_noise_mm` says how noisy the recording was.

## Recordings needed

Keypoints and Watch data only; no video has to be stored in this repository.

1. **Standing still for 30 s** at the usual camera distance, with and without LiDAR. This gives the
   real jitter, which decides whether velocity can be reported at all.
2. **Each of the nine exercises**, two sets of 5 to 10 repetitions, with a normal video. Someone
   counts the repetitions and marks the frames where each one starts, turns and ends.
3. **Squat and dumbbell bench at three loads**, light to heavy, next to a reference for velocity
   (a linear encoder, or a 60 fps side video with a tape measure in the picture).
4. **Range of motion**: hold the top and bottom of a squat, press and pull-up for 3 s while someone
   measures the joint with a goniometer.
5. **Deliberately bad ones**: partial repetitions, a failed last lift, walking in and racking, a
   person or plate crossing the view, the camera about 45° off, loose clothes.
6. **Watch and phone together** on dumbbell bench, to check the sign and size of Watch velocity.

## Numbers without a source

In `settings.rs`: `onset_level`, `edge_speed_share`, `min_joint_confidence`,
`symmetry_min_confidence`, `symmetry_min_coverage`, `reversal_share`, `return_share`, `min_rep_ms`,
`max_imu_residual_m_s`, `max_imu_gap_ms`, `hr_max_gap_ms`, `hr_peak_lag_ms` and
`hr_recovery_tolerance_ms`. `max_travel_noise_share`, `max_peak_noise_share` and
`max_view_error_deg` are choices about how much error to accept.

In `movement-defs.json`: every `minRangeDeg`. The `minTravelMm` values come from work on barbell
travel, and using them for points on the body is our extension.
