//! One set, from recording to measurements.

use std::cell::OnceCell;

use serde::{Deserialize, Serialize};

use crate::filter::noise_shares;
use crate::input::{SetInput, Side, WatchImuSample};
use crate::kinematics::{Angles, Recording, dot, norm, sub};
use crate::measured::{Measured, MetricSource, Note, ScaleSource, TimingBasis, UnmeasuredReason};
use crate::movement::{Axis, MovementDef, MovementMode, MovementRegistry, PhaseOrder, Sides, View};
use crate::phase::{Moving, Phase};
use crate::segment::{Series, turns};
use crate::settings::Settings;
use crate::track::{GRID_MS, Track};
use crate::{ANALYZER_VERSION, heart, hold, imu};

/// One counted repetition.
///
/// The repetition runs from the start of its first moving phase to the end of its last. When
/// everything was seen, `eccentric + reversal pause + concentric` is exactly that long, and
/// `rest_pause_ms` reaches to the next repetition's start.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepMetrics {
    /// From 1.
    pub rep_index: u16,
    /// Markers for playback. Approximate when part of the repetition wasn't tracked; the
    /// durations below are only given when it was.
    pub start_ms: i32,
    pub reversal_ms: i32,
    pub end_ms: i32,
    /// The side that worked, for movements that use one at a time.
    pub side: Option<Side>,
    pub angle_min_deg: Measured<f32>,
    pub angle_max_deg: Measured<f32>,
    pub rom_deg: Measured<f32>,
    pub eccentric_ms: Measured<u32>,
    pub reversal_pause_ms: Measured<u32>,
    pub concentric_ms: Measured<u32>,
    pub rest_pause_ms: Measured<u32>,
    /// Concentric distance covered by the tracked point.
    pub displacement_mm: Measured<f32>,
    pub mean_concentric_vel_m_s: Measured<f32>,
    pub peak_concentric_vel_m_s: Measured<f32>,
    /// Left range minus right range.
    pub rom_asymmetry_deg: Measured<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OtherMovementReason {
    BelowMinimumRange,
    BelowMinimumTravel,
    TooBrief,
    /// The body wasn't in the exercise's resting position, as when setting up.
    PostureNotMatched,
    /// Pushed up without having come down first, for an exercise that begins at the top.
    StartedFromTurnaround,
    /// It didn't come back.
    NotFinished,
    /// The recording ended during the lift.
    CutOff,
}

/// A movement that was seen but not counted, such as a partial repetition or setting up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OtherMovement {
    pub start_ms: i32,
    pub end_ms: i32,
    pub rom_deg: Measured<f32>,
    pub reason: OtherMovementReason,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetAnalysis {
    pub analyzer_version: u32,
    pub settings: Settings,
    pub movement_def_id: Option<String>,
    /// Unmeasured when a repetition could have been missed or was cut off. `reps` still lists
    /// what was seen.
    pub rep_count: Measured<u16>,
    pub reps: Vec<RepMetrics>,
    pub other_movements: Vec<OtherMovement>,
    /// For static holds.
    pub hold_ms: Measured<u32>,
    pub timing_basis: Option<TimingBasis>,
    pub scale_source: Option<ScaleSource>,
    pub best_mean_velocity_m_s: Measured<f32>,
    pub last_mean_velocity_m_s: Measured<f32>,
    /// From the fastest repetition to the last, as a share of the fastest. The coverage is the
    /// share of repetitions with a velocity: if the fastest was missed, the loss reads low.
    pub velocity_loss_pct: Measured<f32>,
    pub median_rom_deg: Measured<f32>,
    /// Largest range minus the last repetition's.
    pub rom_drop_deg: Measured<f32>,
    /// Median left range minus median right range.
    pub rom_asymmetry_deg: Measured<f32>,
    pub mean_eccentric_ms: Measured<u32>,
    pub mean_concentric_ms: Measured<u32>,
    /// Last concentric minus the first.
    pub concentric_change_ms: Measured<i32>,
    pub hr_start_bpm: Measured<f32>,
    pub hr_peak_bpm: Measured<f32>,
    /// Peak minus the rate 60 s after the set.
    pub hr_recovery_60s_bpm: Measured<f32>,
    /// Share of the expected frames in which the joints were found.
    pub frame_coverage: f32,
    /// Estimated jitter of the tracked point from frame to frame: one standard deviation along
    /// one axis. Slow drift doesn't show in it.
    pub tracking_noise_mm: Option<f32>,
    /// Timings can't be finer than this.
    pub frame_interval_ms: Option<u32>,
    pub longest_untracked_ms: u32,
    pub notes: Vec<Note>,
}

/// Measures one set. The same input, registry and settings always give the same result.
pub fn analyze_set(
    input: &SetInput<'_>,
    registry: &MovementRegistry,
    settings: &Settings,
) -> SetAnalysis {
    let def = registry.resolve(input.exercise_id, input.pattern, input.force);
    let mut analysis = analyze_with(input, def, settings);
    if def.is_some() && registry.exercise(input.exercise_id).is_none() {
        analysis.notes.push(Note::PatternDefinition);
    }
    analysis
}

pub(crate) fn analyze_with(
    input: &SetInput<'_>,
    def: Option<&MovementDef>,
    settings: &Settings,
) -> SetAnalysis {
    let window = (i64::from(input.start_ms), i64::from(input.end_ms));
    let recording = Recording::new(input.pose, window, &input.context, settings);
    let hr = heart::measure(input.watch_hr, window.0, window.1, settings);
    let mut out = empty(&recording, hr);
    let Some(def) = def else {
        return out.without_reps(UnmeasuredReason::NoMovementDefinition);
    };
    out.movement_def_id = Some(def.id.clone());
    out.frame_coverage = match def.sides {
        Sides::One => recording.coverage(def.angle, None, window.0, window.1),
        _ => [Side::Left, Side::Right]
            .map(|side| recording.coverage(def.angle, Some(side), window.0, window.1))
            .into_iter()
            .fold(0.0, f64::max),
    } as f32;
    if let Some(reason) = recording.unusable() {
        return out.without_reps(reason);
    }
    if def.mode == MovementMode::Hold {
        let hold = hold::duration(&recording, def);
        out = out.without_reps(UnmeasuredReason::NotApplicable);
        out.hold_ms = hold;
        return out;
    }
    let angles = match recording.angles(def) {
        Ok(angles) => angles,
        Err(reason) => return out.without_reps(reason),
    };
    SetAnalyzer {
        series: Series::new(&angles.used, def.excursion),
        recording: &recording,
        def,
        settings,
        angles,
        travel: Default::default(),
        imu: input.watch_imu,
    }
    .run(out)
}

fn empty(recording: &Recording<'_>, hr: heart::HeartRate) -> SetAnalysis {
    let none = UnmeasuredReason::NotApplicable;
    let scale = if recording.is_2d {
        Some(ScaleSource::Unscaled2d)
    } else {
        recording
            .scale_in(recording.window.0, recording.window.1)
            .ok()
    };
    SetAnalysis {
        analyzer_version: ANALYZER_VERSION,
        settings: *recording.settings,
        movement_def_id: None,
        rep_count: Measured::missing(none),
        reps: Vec::new(),
        other_movements: Vec::new(),
        hold_ms: Measured::missing(none),
        timing_basis: None,
        scale_source: scale,
        best_mean_velocity_m_s: Measured::missing(none),
        last_mean_velocity_m_s: Measured::missing(none),
        velocity_loss_pct: Measured::missing(none),
        median_rom_deg: Measured::missing(none),
        rom_drop_deg: Measured::missing(none),
        rom_asymmetry_deg: Measured::missing(none),
        mean_eccentric_ms: Measured::missing(none),
        mean_concentric_ms: Measured::missing(none),
        concentric_change_ms: Measured::missing(none),
        hr_start_bpm: hr.start,
        hr_peak_bpm: hr.peak,
        hr_recovery_60s_bpm: hr.recovery,
        frame_coverage: 0.0,
        tracking_noise_mm: None,
        frame_interval_ms: recording.frame_ms.map(|ms| ms as u32),
        longest_untracked_ms: 0,
        notes: recording.notes.clone(),
    }
}

impl SetAnalysis {
    fn without_reps(mut self, reason: UnmeasuredReason) -> Self {
        self.rep_count = Measured::missing(reason);
        for value in [
            &mut self.best_mean_velocity_m_s,
            &mut self.last_mean_velocity_m_s,
            &mut self.velocity_loss_pct,
            &mut self.median_rom_deg,
            &mut self.rom_drop_deg,
            &mut self.rom_asymmetry_deg,
        ] {
            *value = Measured::missing(reason);
        }
        self.mean_eccentric_ms = Measured::missing(reason);
        self.mean_concentric_ms = Measured::missing(reason);
        self.concentric_change_ms = Measured::missing(reason);
        if reason == UnmeasuredReason::NoMovementDefinition {
            self.hold_ms = Measured::missing(reason);
        }
        self
    }
}

type Found<T> = Result<T, UnmeasuredReason>;
/// Indices of two neighbouring turnarounds in the series.
type Span = (usize, usize);

/// A counted repetition before its timings are known.
struct Rep {
    /// The turnaround furthest from rest.
    out: usize,
    eccentric: Option<Span>,
    concentric: Span,
    side: Option<Side>,
    /// `eccentric` and `concentric`, as movement of the tracked point in metres.
    eccentric_travel: Found<Phase>,
    concentric_travel: Found<Phase>,
}

impl Rep {
    fn span(&self) -> Span {
        let (a, b) = self.concentric;
        self.eccentric.map_or((a, b), |(c, d)| (a.min(c), b.max(d)))
    }
}

struct SetAnalyzer<'a> {
    recording: &'a Recording<'a>,
    def: &'a MovementDef,
    settings: &'a Settings,
    angles: Angles,
    series: Series,
    /// The tracked point using both sides, the left and the right.
    travel: [OnceCell<Track<3>>; 3],
    imu: &'a [WatchImuSample],
}

impl SetAnalyzer<'_> {
    fn run(self, mut out: SetAnalysis) -> SetAnalysis {
        let track = &self.angles.used;
        let longest_gap = track.gaps.iter().max_by_key(|gap| gap.len_ms()).copied();
        out.longest_untracked_ms = longest_gap.map_or(0, |gap| gap.len_ms() as u32);
        let Some(first_gap_or_none) = (!track.stretches.is_empty()).then_some(longest_gap) else {
            let reason = longest_gap.map_or(UnmeasuredReason::TrackingDropout, |gap| gap.reason);
            return out.without_reps(reason);
        };

        let reps = self.find_reps(&mut out);
        out.rep_count = if let Err(reason) = self.recording.view(self.def) {
            Measured::missing(reason)
        } else if let Some(gap) =
            first_gap_or_none.filter(|gap| gap.len_ms() >= self.settings.min_rep_ms)
        {
            // Long enough to hide a repetition.
            Measured::missing(gap.reason)
        } else if cut_off(&out) {
            Measured::missing(UnmeasuredReason::NotCaptured)
        } else {
            Measured::new(
                u16::try_from(reps.len()).unwrap_or(u16::MAX),
                self.recording.angle_source(),
                f64::from(out.frame_coverage),
            )
        };

        let basis = self.timing_basis(&reps);
        out.timing_basis = (!reps.is_empty()).then_some(basis);
        let timed: Vec<_> = reps.iter().map(|rep| self.time(rep, basis)).collect();
        for (i, rep) in reps.iter().enumerate() {
            let next = reps
                .get(i + 1)
                .zip(timed.get(i + 1))
                .filter(|(next, _)| next.span().0 == rep.span().1);
            let metrics = self.metrics(
                i,
                rep,
                &timed[i],
                next.map(|(rep, timed)| first_phase(rep, timed)),
            );
            out.reps.push(metrics);
        }
        if let Some(rep) = reps.iter().find(|rep| rep.concentric_travel.is_ok()) {
            out.tracking_noise_mm = Some((self.noise(rep.side).0 * 1000.0) as f32);
        }
        self.summarize(&mut out);
        if cut_off(&out) {
            // The last repetition is the one that wasn't captured, so the one before it can't
            // stand in for it.
            let missing = UnmeasuredReason::NotCaptured;
            out.velocity_loss_pct = Measured::missing(missing);
            out.last_mean_velocity_m_s = Measured::missing(missing);
            out.rom_drop_deg = Measured::missing(missing);
            out.concentric_change_ms = Measured::missing(missing);
        }
        out
    }

    // ---- Finding repetitions ----

    fn find_reps(&self, out: &mut SetAnalysis) -> Vec<Rep> {
        let x = &self.series.x;
        let min_change = self.settings.reversal_share * self.def.min_range_deg;
        let turns = turns(x, min_change, self.settings.return_share);
        let postures = self
            .def
            .rest_posture
            .map(|posture| self.recording.postures(self.def, posture));
        let mut reps = Vec::new();
        for (k, turn) in turns.iter().enumerate().filter(|(_, turn)| turn.out) {
            let outward = k.checked_sub(1).map(|before| (turns[before].at, turn.at));
            let inward = turns.get(k + 1).map(|after| (turn.at, after.at));
            let (eccentric, concentric) = match self.def.phase_order {
                PhaseOrder::EccentricFirst => (outward, inward),
                PhaseOrder::ConcentricFirst => (inward, outward),
            };
            let seen = (
                outward.map_or(turn.at, |span| span.0),
                inward.map_or(turn.at, |span| span.1),
            );
            let Some(concentric) = concentric else {
                // Lowered and never lifted. (A pull that began before the recording is only
                // its lowering half, and isn't listed.)
                if self.def.phase_order == PhaseOrder::EccentricFirst {
                    self.set_aside(out, seen, turn.at, OtherMovementReason::NotFinished);
                }
                continue;
            };
            let side = self.working_side(seen);
            let rep = Rep {
                out: turn.at,
                eccentric,
                concentric,
                side,
                eccentric_travel: eccentric
                    .ok_or(UnmeasuredReason::NotCaptured)
                    .and_then(|span| self.travel(span, side, false)),
                concentric_travel: self.travel(concentric, side, true),
            };
            match self.refuse(&rep, postures.as_deref(), &mut out.notes) {
                Some(reason) => self.set_aside(out, seen, turn.at, reason),
                None => reps.push(rep),
            }
        }
        reps
    }

    fn refuse(
        &self,
        rep: &Rep,
        postures: Option<&[(i64, Found<bool>)]>,
        notes: &mut Vec<Note>,
    ) -> Option<OtherMovementReason> {
        let (t, x) = (&self.series.t, &self.series.x);
        let range = |(a, b): Span| (x[a] - x[b]).abs();
        let min = self.def.min_range_deg;
        if range(rep.concentric) < min {
            return Some(OtherMovementReason::BelowMinimumRange);
        }
        if self
            .series
            .cut_off(rep.concentric, self.settings.edge_speed_share)
        {
            return Some(OtherMovementReason::CutOff);
        }
        if self.def.phase_order == PhaseOrder::EccentricFirst {
            match rep.eccentric {
                Some(down) if range(rep.concentric) < self.settings.return_share * range(down) => {
                    return Some(OtherMovementReason::NotFinished);
                }
                _ if self.def.may_start_at_turnaround => {}
                None => return Some(OtherMovementReason::StartedFromTurnaround),
                Some(down) if range(down) < min => {
                    return Some(OtherMovementReason::BelowMinimumRange);
                }
                Some(_) => {}
            }
        }
        if t[rep.concentric.1] - t[rep.concentric.0] < self.settings.min_rep_ms / 2 {
            return Some(OtherMovementReason::TooBrief);
        }
        if let Some(postures) = postures {
            match self.at_rest(rep, postures) {
                Some(true) => {}
                Some(false) => return Some(OtherMovementReason::PostureNotMatched),
                None => add(notes, Note::PostureNotChecked),
            }
        }
        if let (Some(min), Ok(travel)) = (self.def.min_travel_mm, &rep.concentric_travel)
            && travel.range() * 1000.0 < min
        {
            return Some(OtherMovementReason::BelowMinimumTravel);
        }
        None
    }

    /// The posture at the resting end of the repetition: as the first phase begins to move, or
    /// after the last one when the start wasn't seen.
    fn at_rest(&self, rep: &Rep, postures: &[(i64, Found<bool>)]) -> Option<bool> {
        let (from, to) = rep.span();
        let phase = self.angle_phase((from, rep.out), true);
        let t = if from < rep.out {
            phase.moving(self.settings.onset_level).start_ms
        } else {
            self.series.t[to]
        };
        postures
            .iter()
            .filter(|(at, held)| held.is_ok() && (at - t).abs() <= self.settings.max_gap_ms)
            .min_by_key(|(at, _)| (at - t).abs())
            .and_then(|(_, held)| held.ok())
    }

    fn set_aside(
        &self,
        out: &mut SetAnalysis,
        seen: Span,
        turn: usize,
        reason: OtherMovementReason,
    ) {
        let side = self.working_side(seen);
        out.other_movements.push(OtherMovement {
            start_ms: self.series.t[seen.0] as i32,
            end_ms: self.series.t[seen.1] as i32,
            rom_deg: self.range_of_motion(seen, turn, side).2,
            reason,
        });
    }

    /// Which side moved, for movements where that varies from one repetition to the next.
    fn working_side(&self, (from, to): Span) -> Option<Side> {
        if self.def.sides == Sides::Both || self.angles.side.is_some() {
            return self.angles.side;
        }
        let range = |side| self.side_range(side, (from, to)).unwrap_or(0.0);
        Some(if range(Side::Left) >= range(Side::Right) {
            Side::Left
        } else {
            Side::Right
        })
    }

    /// The range of one side's angle, over whatever part of the span was tracked.
    fn side_range(&self, side: Side, (from, to): Span) -> Option<f64> {
        let (from, to) = (self.series.t[from], self.series.t[to]);
        let track = self.angles.of(side);
        let values = track.stretches.iter().flat_map(|stretch| {
            stretch
                .values
                .iter()
                .enumerate()
                .filter(move |(i, _)| {
                    (from..=to).contains(&(stretch.start_ms + *i as i64 * GRID_MS))
                })
                .map(|(_, v)| v[0])
        });
        extent(values).map(|(low, high)| high - low)
    }

    // ---- Phases ----

    fn broken(&self, (from, to): Span) -> Found<()> {
        let share = self.settings.edge_speed_share;
        match self.series.broken(&self.angles.used, (from, to), share) {
            Some(reason) => Err(reason),
            None => Ok(()),
        }
    }

    /// Whether both phases around a turnaround were fully seen.
    fn whole(&self, (from, to): Span, turn: usize) -> Found<()> {
        if from < turn {
            self.broken((from, turn))?;
        }
        if turn < to {
            self.broken((turn, to))?;
        }
        Ok(())
    }

    fn angle_phase(&self, (from, to): Span, outward: bool) -> Phase {
        let sign = if outward { 1.0 } else { -1.0 };
        let progress = self.series.x[from..=to].iter().map(|x| sign * x).collect();
        Phase::new(self.series.t[from], progress)
    }

    fn travel_track(&self, side: Option<Side>) -> &Track<3> {
        self.travel[side.map_or(0, |side| 1 + side as usize)]
            .get_or_init(|| self.recording.travel_track(self.def, side))
    }

    /// Standard deviation of the tracked point's noise in metres, and of its speed's in m/s.
    fn noise(&self, side: Option<Side>) -> (f64, f64) {
        let Some(frame_ms) = self.recording.frame_ms else {
            return (0.0, 0.0);
        };
        let shares = noise_shares(self.settings.lowpass_hz, 1000.0 / frame_ms as f64);
        let noise = self.travel_track(side).removed / shares.removed;
        (noise, noise * shares.speed)
    }

    /// How the tracked point moved in one phase, in metres along the phase's direction.
    fn travel(&self, span: Span, side: Option<Side>, concentric: bool) -> Found<Phase> {
        let travel = self.def.travel.ok_or(UnmeasuredReason::NotApplicable)?;
        let (from, to) = (self.series.t[span.0], self.series.t[span.1]);
        let path = self.travel_track(side).slice(from, to)?;
        self.recording.scale_in(from, to)?;
        let first = path[0];
        let direction = match travel.axis {
            Axis::Up => {
                let up = self
                    .recording
                    .up
                    .ok_or(UnmeasuredReason::NoVerticalReference)?;
                if concentric { up } else { up.map(|v| -v) }
            }
            Axis::Path => {
                let chord = sub(path[path.len() - 1], first);
                let length = norm(chord).max(1e-9);
                chord.map(|v| v / length)
            }
        };
        let progress = path
            .iter()
            .map(|&p| dot(sub(p, first), direction))
            .collect();
        Ok(Phase::new(from, progress))
    }

    /// Distances set the timing only if they're known for every phase that was fully seen, so
    /// that repetitions in a set can be compared.
    fn timing_basis(&self, reps: &[Rep]) -> TimingBasis {
        let known =
            |span: Span, travel: &Found<Phase>| self.broken(span).is_err() || travel.is_ok();
        let all = reps.iter().all(|rep| {
            known(rep.concentric, &rep.concentric_travel)
                && rep
                    .eccentric
                    .is_none_or(|span| known(span, &rep.eccentric_travel))
        });
        if all && reps.iter().any(|rep| rep.concentric_travel.is_ok()) {
            TimingBasis::Travel
        } else {
            TimingBasis::JointAngle
        }
    }

    fn time(&self, rep: &Rep, basis: TimingBasis) -> Timed {
        let phase = |span: Option<Span>, travel: &Found<Phase>| -> Found<Moving> {
            let span = span.ok_or(UnmeasuredReason::NotCaptured)?;
            self.broken(span)?;
            Ok(match (basis, travel) {
                (TimingBasis::Travel, Ok(travel)) => travel.moving(self.settings.onset_level),
                _ => self
                    .angle_phase(span, span.1 == rep.out)
                    .moving(self.settings.onset_level),
            })
        };
        Timed {
            eccentric: phase(rep.eccentric, &rep.eccentric_travel),
            concentric: phase(Some(rep.concentric), &rep.concentric_travel),
        }
    }

    // ---- Measurements ----

    fn metrics(
        &self,
        index: usize,
        rep: &Rep,
        timed: &Timed,
        next: Option<Found<Moving>>,
    ) -> RepMetrics {
        let t = &self.series.t;
        let (from, to) = rep.span();
        let (first, second) = match self.def.phase_order {
            PhaseOrder::EccentricFirst => (timed.eccentric, timed.concentric),
            PhaseOrder::ConcentricFirst => (timed.concentric, timed.eccentric),
        };
        let coverage = self.coverage(rep.side, t[from], t[to]);
        let ms = |value: Found<i64>| self.measured(value.map(|ms| ms.max(0) as u32), coverage);
        let start = first.or(second).map_or(t[from], |phase| phase.start_ms);
        let end = second.or(first).map_or(t[to], |phase| phase.end_ms);
        let reversal = first.map_or(t[rep.out], |phase| phase.end_ms);
        let rest = next
            .ok_or(UnmeasuredReason::NoFollowingRep)
            .flatten()
            .and_then(|next| Ok(next.start_ms - second?.end_ms));

        let (low, high, rom) = self.range_of_motion((from, to), rep.out, rep.side);
        let [distance, mean, peak] = self.lift(rep, timed.concentric);
        RepMetrics {
            rep_index: u16::try_from(index + 1).unwrap_or(u16::MAX),
            start_ms: start as i32,
            reversal_ms: reversal.clamp(start, end) as i32,
            end_ms: end as i32,
            side: rep.side.filter(|_| self.def.sides == Sides::One),
            angle_min_deg: low,
            angle_max_deg: high,
            rom_deg: rom,
            eccentric_ms: ms(timed.eccentric.map(Moving::duration_ms)),
            reversal_pause_ms: ms(first.and_then(|a| Ok(second?.start_ms - a.end_ms))),
            concentric_ms: ms(timed.concentric.map(Moving::duration_ms)),
            rest_pause_ms: ms(rest),
            displacement_mm: distance,
            mean_concentric_vel_m_s: mean,
            peak_concentric_vel_m_s: peak,
            rom_asymmetry_deg: self.asymmetry(rep, coverage),
        }
    }

    fn coverage(&self, side: Option<Side>, from_ms: i64, to_ms: i64) -> f64 {
        self.recording
            .coverage(self.def.angle, side, from_ms, to_ms)
    }

    fn measured<T>(&self, value: Found<T>, coverage: f64) -> Measured<T> {
        match value {
            Ok(value) => Measured::new(value, self.recording.angle_source(), coverage),
            Err(reason) => Measured::missing(reason),
        }
    }

    /// Smallest angle, largest angle and the difference.
    fn range_of_motion(
        &self,
        span: Span,
        turn: usize,
        side: Option<Side>,
    ) -> (Measured<f32>, Measured<f32>, Measured<f32>) {
        let (from, to) = (self.series.t[span.0], self.series.t[span.1]);
        let track = side.map_or(&self.angles.used, |side| self.angles.of(side));
        let found = self
            .recording
            .frame_rate()
            .and_then(|()| self.recording.view(self.def))
            .and_then(|()| self.whole(span, turn))
            .and_then(|()| track.slice(from, to))
            .and_then(|values| {
                extent(values.iter().map(|v| v[0])).ok_or(UnmeasuredReason::TrackingDropout)
            });
        let coverage = self.coverage(side, from, to);
        let value = |f: fn((f64, f64)) -> f64| {
            self.measured(found.map(|extent| f(extent) as f32), coverage)
        };
        (value(|e| e.0), value(|e| e.1), value(|e| e.1 - e.0))
    }

    /// Distance, mean velocity and peak velocity of the concentric phase.
    fn lift(&self, rep: &Rep, moving: Found<Moving>) -> [Measured<f32>; 3] {
        let refused = |reason| [Measured::missing(reason); 3];
        let moving = match self.recording.frame_rate().and(moving) {
            Ok(moving) => moving,
            Err(reason) => return refused(reason),
        };
        let t = &self.series.t;
        let (from, to) = (t[rep.concentric.0], t[rep.concentric.1]);
        match &rep.concentric_travel {
            Ok(travel) => {
                let source = match self.recording.scale_in(from, to) {
                    Ok(ScaleSource::LidarMeasured) => MetricSource::Pose3dLidarScale,
                    Ok(_) => MetricSource::Pose3dOwnerHeight,
                    Err(reason) => return refused(reason),
                };
                let coverage = self.coverage(rep.side, from, to);
                let value = |v: f64| Measured::new(v as f32, source, coverage);
                match travel.velocity(moving) {
                    Some(v) => {
                        let (noise, speed_noise) = self.noise(rep.side);
                        let noisy = Measured::missing(UnmeasuredReason::TooNoisy);
                        let mean = noise <= self.settings.max_travel_noise_share * v.distance;
                        let peak = speed_noise <= self.settings.max_peak_noise_share * v.peak;
                        [
                            value(v.distance * 1000.0),
                            if mean { value(v.mean) } else { noisy },
                            if peak { value(v.peak) } else { noisy },
                        ]
                    }
                    None => refused(UnmeasuredReason::NotCaptured),
                }
            }
            Err(reason) if self.def.watch_vertical => {
                let moving = (moving.start_ms, moving.end_ms);
                match imu::lift(self.imu, (from, to), moving, self.settings) {
                    Ok(lift) => [lift.distance_m * 1000.0, lift.mean_m_s, lift.peak_m_s]
                        .map(|v| Measured::new(v as f32, MetricSource::WatchImu, lift.coverage)),
                    // Without a Watch, what the camera lacked is the more useful reason.
                    Err(UnmeasuredReason::NoWatchImu) => refused(*reason),
                    Err(drift) => refused(drift),
                }
            }
            Err(reason) => refused(*reason),
        }
    }

    fn compared(&self) -> Found<()> {
        // Seen from the side, one 2D limb hides the other.
        if self.recording.is_2d && self.def.view_2d != Some(View::Front) {
            return Err(UnmeasuredReason::OccludedFarSide);
        }
        self.recording.view(self.def)
    }

    fn asymmetry(&self, rep: &Rep, coverage: f64) -> Measured<f32> {
        if self.def.sides != Sides::Both {
            return Measured::missing(UnmeasuredReason::NotApplicable);
        }
        let (from, to) = rep.span();
        let (from, to) = (self.series.t[from], self.series.t[to]);
        let range = |side| {
            self.recording.side_seen(self.def.angle, side, from, to)?;
            let values = self
                .angles
                .of(side)
                .slice(from, to)
                .map_err(|_| UnmeasuredReason::OccludedFarSide)?;
            extent(values.iter().map(|v| v[0]))
                .map(|(low, high)| high - low)
                .ok_or(UnmeasuredReason::OccludedFarSide)
        };
        let difference = self
            .recording
            .frame_rate()
            .and_then(|()| self.compared())
            .and_then(|()| self.whole(rep.span(), rep.out))
            .and_then(|()| Ok((range(Side::Left)? - range(Side::Right)?) as f32));
        self.measured(difference, coverage)
    }

    // ---- The set ----

    fn summarize(&self, out: &mut SetAnalysis) {
        let reps = &out.reps;
        out.median_rom_deg = summary(reps, |rep| rep.rom_deg, median);
        out.mean_eccentric_ms = summary(reps, |rep| rep.eccentric_ms, mean_ms);
        out.mean_concentric_ms = summary(reps, |rep| rep.concentric_ms, mean_ms);
        out.rom_drop_deg = best_and_last(reps, |rep| rep.rom_deg, |best, last| best - last);
        out.concentric_change_ms = match (reps.first(), reps.last()) {
            (Some(_), Some(_)) if reps.len() < 2 => Measured::missing(UnmeasuredReason::TooFewReps),
            (Some(first), Some(last)) => match (first.concentric_ms, last.concentric_ms) {
                (
                    Measured::Measured {
                        value: first,
                        source,
                        ..
                    },
                    Measured::Measured { value: last, .. },
                ) => Measured::new(last as i32 - first as i32, source, 1.0),
                (Measured::Unmeasured { reason }, _) | (_, Measured::Unmeasured { reason }) => {
                    Measured::missing(reason)
                }
            },
            _ => Measured::missing(UnmeasuredReason::NoReps),
        };

        // Loss from the fastest repetition, usually the first, to the last: Sánchez-Medina &
        // González-Badillo 2011, doi:10.1249/MSS.0b013e318213f880. They used the mean of the
        // propulsive phase only (while the load accelerates faster than gravity slows it),
        // which needs an acceleration that pose is too noisy for. This is the mean of the whole
        // concentric, as in Weakley et al. 2020, doi:10.1123/ijspp.2018-1008, so the two
        // papers' percentages aren't interchangeable.
        let velocity = |rep: &RepMetrics| rep.mean_concentric_vel_m_s;
        out.velocity_loss_pct =
            best_and_last(reps, velocity, |best, last| (best - last) / best * 100.0);
        out.last_mean_velocity_m_s = reps
            .last()
            .map_or(Measured::missing(UnmeasuredReason::NoReps), velocity);
        out.best_mean_velocity_m_s = summary(reps, velocity, |values| {
            values.iter().copied().fold(f32::MIN, f32::max)
        });
        out.rom_asymmetry_deg = match self.def.sides {
            Sides::Both => summary(reps, |rep| rep.rom_asymmetry_deg, median),
            Sides::One => self.between_sides(reps),
            Sides::Either => Measured::missing(UnmeasuredReason::NotApplicable),
        };
    }

    /// For movements that alternate: the left repetitions against the right ones.
    fn between_sides(&self, reps: &[RepMetrics]) -> Measured<f32> {
        if reps.is_empty() {
            return Measured::missing(UnmeasuredReason::NoReps);
        }
        let mut roms = [Vec::new(), Vec::new()];
        for rep in reps {
            let Some(side) = rep.side else { continue };
            let (from, to) = (i64::from(rep.start_ms), i64::from(rep.end_ms));
            let seen = self.recording.side_seen(self.def.angle, side, from, to);
            match (seen, rep.rom_deg) {
                (Err(reason), _) | (_, Measured::Unmeasured { reason }) => {
                    return Measured::missing(reason);
                }
                (Ok(()), Measured::Measured { value, .. }) => roms[side as usize].push(value),
            }
        }
        if roms.iter().any(Vec::is_empty) {
            return Measured::missing(UnmeasuredReason::TooFewReps);
        }
        let [left, right] = roms.map(|mut roms| median(&mut roms));
        Measured::new(left - right, self.recording.angle_source(), 1.0)
    }
}

struct Timed {
    eccentric: Found<Moving>,
    concentric: Found<Moving>,
}

fn first_phase(rep: &Rep, timed: &Timed) -> Found<Moving> {
    match rep.eccentric {
        Some(eccentric) if eccentric.0 < rep.concentric.0 => timed.eccentric,
        _ => timed.concentric,
    }
}

/// Whether the recording ended during a lift that would otherwise have counted.
fn cut_off(analysis: &SetAnalysis) -> bool {
    analysis
        .other_movements
        .iter()
        .any(|movement| movement.reason == OtherMovementReason::CutOff)
}

fn add(notes: &mut Vec<Note>, note: Note) {
    if !notes.contains(&note) {
        notes.push(note);
    }
}

fn extent(values: impl Iterator<Item = f64>) -> Option<(f64, f64)> {
    values.fold(None, |extent, v| {
        let (low, high) = extent.unwrap_or((v, v));
        Some((low.min(v), high.max(v)))
    })
}

fn median(values: &mut [f32]) -> f32 {
    values.sort_by(f32::total_cmp);
    let mid = values.len() / 2;
    if values.len() % 2 == 1 {
        values[mid]
    } else {
        (values[mid - 1] + values[mid]) / 2.0
    }
}

fn mean_ms(values: &mut [u32]) -> u32 {
    let sum: u64 = values.iter().copied().map(u64::from).sum();
    let n = values.len() as u64;
    ((sum + n / 2) / n) as u32
}

/// Combines one measurement over the repetitions that have it, from one source only.
fn summary<T: Copy>(
    reps: &[RepMetrics],
    metric: impl Fn(&RepMetrics) -> Measured<T>,
    combine: impl Fn(&mut [T]) -> T,
) -> Measured<T> {
    let source = reps.iter().rev().find_map(|rep| metric(rep).source());
    let mut values: Vec<T> = reps
        .iter()
        .map(&metric)
        .filter(|m| m.source() == source)
        .filter_map(|m| m.value().copied())
        .collect();
    match source {
        Some(source) => {
            let share = values.len() as f64 / reps.len() as f64;
            Measured::new(combine(&mut values), source, share)
        }
        None => Measured::missing(
            reps.last()
                .and_then(|rep| metric(rep).reason())
                .unwrap_or(UnmeasuredReason::NoReps),
        ),
    }
}

/// Compares the largest value with the last repetition's. If the last one wasn't measured there
/// is no answer; an earlier one doesn't stand in for it.
fn best_and_last(
    reps: &[RepMetrics],
    metric: impl Fn(&RepMetrics) -> Measured<f32>,
    compare: impl Fn(f32, f32) -> f32,
) -> Measured<f32> {
    let Some(last) = reps.last() else {
        return Measured::missing(UnmeasuredReason::NoReps);
    };
    let (last, source) = match metric(last) {
        Measured::Measured { value, source, .. } => (value, source),
        Measured::Unmeasured { reason } => return Measured::missing(reason),
    };
    let values: Vec<f32> = reps
        .iter()
        .map(&metric)
        .filter(|m| m.source() == Some(source))
        .filter_map(|m| m.value().copied())
        .collect();
    let best = values.iter().copied().fold(f32::MIN, f32::max);
    if values.len() < 2 || best <= 0.0 {
        return Measured::missing(UnmeasuredReason::TooFewReps);
    }
    let share = values.len() as f64 / reps.len() as f64;
    Measured::new(compare(best, last), source, share)
}
