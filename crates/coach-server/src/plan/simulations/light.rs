//! Someone whose weights are light for them, and lives that don't go to plan. Every set is judged by
//! how many more reps the lifter had in them, which the plan itself never knows.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use coach_core::exercises::{Exercise, ExerciseEquipment as Eq, MuscleArea as Area};
use coach_core::plan::{
    Ability, AbilityMove, Experience, Limitation, LimitationRegion, PlanGoal, Severity,
    TrainingPlan, Units,
};
use coach_core::training::aim::{ChangeKind, Step};
use coach_core::training::history::{History, PastSession, Version};
use coach_core::training::pace::Took;
use coach_core::training::progress::{DoneSet, Exposure};
use coach_core::training::signals::{LegCardio, Signals};
use coach_core::training::{
    self, GeneratedWorkout, MovementPattern, PlannedExercise, Prescription, Today,
};
use jiff::{SignedDuration, Timestamp};
use serde::Deserialize;

use super::{BIG, library};

/// How someone trains and logs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Habit {
    /// Every planned session and set, up to the target and no further.
    Good,
    /// The same, but never stronger.
    Stalled,
    /// Two or three sessions one week, none the next, and two weeks off once.
    Irregular,
    /// The shoulder hurts from week 5 to 8.
    Injured,
    /// Logs the first exercise only, one set of it.
    BarelyLogs,
    /// Stops after about half of it.
    Unfinished,
    /// Says how hard each set was.
    SaysHowHard,
    /// Rests so long that everything takes half as long again.
    Slow,
    /// Never does the goblet squat.
    GoesPastOne,
    /// Goes past the number where the plan says so, until two are left.
    UntilHard,
}

pub(super) const HABITS: [Habit; 10] = [
    Habit::Good,
    Habit::Stalled,
    Habit::Irregular,
    Habit::Injured,
    Habit::BarelyLogs,
    Habit::Unfinished,
    Habit::SaysHowHard,
    Habit::Slow,
    Habit::GoesPastOne,
    Habit::UntilHard,
];

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Someone {
    pub plan: TrainingPlan,
    #[serde(default)]
    pub lose_fat: bool,
    #[serde(default = "Someone::usual_weight")]
    pub body_lb: f64,
    /// 1 for someone who has lifted for a year or two.
    #[serde(default = "Someone::usual_strength")]
    pub strength: f64,
    /// Runs this long the day before each workout.
    #[serde(default)]
    pub runs_min: Option<u16>,
    /// The most reps in a row at a weight in pounds, by exercise.
    #[serde(default)]
    pub can: BTreeMap<String, (f64, f64)>,
}

impl Someone {
    fn usual_weight() -> f64 {
        175.0
    }

    fn usual_strength() -> f64 {
        1.0
    }

    /// Part of the body that is lifted with the weight, in tenths of a pound.
    fn own_weight(&self, exercise: &Exercise) -> f64 {
        use MovementPattern::*;
        let share = match training::classify_pattern(exercise) {
            Squat | Lunge => 0.63,
            Hinge => 0.4,
            _ if exercise.equipment.contains(&Eq::PullUpBar) => 0.97,
            // A band pulls about as hard as part of the body weighs.
            _ if exercise.equipment.contains(&Eq::Bands) => 0.2,
            _ if training::is_unloaded(exercise) => 0.57,
            _ => 0.0,
        };
        share * self.body_lb * 10.0
    }

    /// The most for one rep, the part of the body in it included. A guess where `can` says nothing.
    fn most(&self, exercise: &Exercise) -> f64 {
        use MovementPattern::*;
        let own = self.own_weight(exercise);
        if let Some((load, reps)) = self.can.get(&exercise.id) {
            return (load * 10.0 + own) * (1.0 + reps / 30.0);
        }
        let body_only = training::is_unloaded(exercise) || exercise.equipment.contains(&Eq::Bands);
        if body_only {
            return own * (1.0 + 20.0 * self.strength / 30.0);
        }
        if exercise.equipment.contains(&Eq::PullUpBar) {
            return own * (1.0 + 6.0 * (self.strength - 0.5) / 30.0);
        }
        let lift = match training::classify_pattern(exercise) {
            Squat => 1.1,
            Hinge => 1.3,
            Lunge => 0.5,
            HorizontalPush | HorizontalPull | VerticalPull => 0.8,
            VerticalPush => 0.5,
            Carry => 1.0,
            Core | Accessory => 0.3,
        };
        // Logged for one of a pair, and a single one is lifted with one arm or leg.
        let pieces = training::gear::lifted_with(exercise).map_or(1.0, |_| 0.42);
        // Whoever does some squats with nothing in their hands does a few with little.
        let alone = own * (1.0 + 20.0 * self.strength / 30.0);
        (own + lift * pieces * self.strength * self.body_lb * 10.0).max(alone)
    }

    /// The weight someone would pick for these reps where the plan names none.
    fn picks(&self, exercise: &Exercise, place: &str, reps: u16, most: f64) -> i32 {
        let fits = most / (1.0 + f64::from(reps + 3) / 30.0) - self.own_weight(exercise);
        let here = super::weights_at(&self.plan, place, exercise);
        let light = here.iter().copied().filter(|load| f64::from(*load) <= fits);
        light
            .max()
            .or(here.iter().copied().min())
            .unwrap_or_else(|| {
                let step = f64::from(self.step());
                ((fits / step).floor().max(1.0) * step).round() as i32
            })
    }

    /// From one weight in a gym to the next: 5 lb or 2.5 kg.
    fn step(&self) -> i32 {
        if self.plan.units == Units::Kg { 55 } else { 50 }
    }
}

pub(super) struct Set {
    pub exercise: String,
    /// Reps the lifter still had.
    pub left: f64,
}

pub(super) struct Life {
    pub sessions: Vec<(i64, GeneratedWorkout)>,
    pub sets: Vec<(i64, Set)>,
    pub log: BTreeMap<String, Vec<Exposure>>,
}

fn start() -> Timestamp {
    "2027-01-04T18:00:00Z".parse().unwrap()
}

fn trains(habit: Habit, week: i64, nth: i64) -> bool {
    match habit {
        Habit::Irregular if (7..=8).contains(&week) => false,
        Habit::Irregular => match week % 3 {
            0 => false,
            1 => nth % 2 == 0,
            _ => nth != 3,
        },
        _ => true,
    }
}

pub(super) fn live(who: &Someone, habit: Habit, weeks: i64) -> Life {
    let index: HashMap<&str, &Exercise> = library().iter().map(|e| (e.id.as_str(), e)).collect();
    let mut plan = who.plan.clone();
    let days = i64::from(plan.days_per_week.unwrap_or(3));
    // The most for one rep, the part of the body in it included.
    let mut most: HashMap<String, f64> = HashMap::new();
    let mut life = Life {
        sessions: Vec::new(),
        sets: Vec::new(),
        log: BTreeMap::new(),
    };
    let mut past: Vec<PastSession> = Vec::new();
    for week in 1..=weeks {
        if habit == Habit::Injured && (week == 5 || week == 9) {
            plan.limitations = if week == 5 {
                vec![Limitation {
                    region: LimitationRegion::Shoulder,
                    severity: Severity::AvoidLoading,
                    active: true,
                    note: None,
                }]
            } else {
                Vec::new()
            };
        }
        for nth in 0..days {
            if !trains(habit, week, nth) {
                continue;
            }
            let on = (week - 1) * 7 + nth * 7 / days;
            let at = start() + SignedDuration::from_hours(on * 24);
            let history = History::new(
                library(),
                at,
                life.log.clone(),
                past.clone(),
                BTreeMap::new(),
            );
            let run = who.runs_min.map(|minutes| LegCardio {
                day: jiff::tz::TimeZone::UTC.to_datetime(at).date(),
                minutes,
            });
            let today = Today {
                lose_fat: who.lose_fat,
                signals: Signals {
                    leg_cardio: run,
                    ..Signals::default()
                },
                ..Today::default()
            };
            let workout = training::generate(&plan, library(), &history, &today).unwrap();
            let all = workout.exercises.len();
            let done = match habit {
                Habit::BarelyLogs => 1,
                Habit::Unfinished => all.div_ceil(2),
                _ => all,
            };
            let passes = |one: &PlannedExercise| {
                habit == Habit::GoesPastOne && one.exercise_id == "goblet-squat"
            };
            let (passed, done): (Vec<_>, Vec<_>) = workout
                .exercises
                .iter()
                .take(done)
                .partition(|one| passes(one));
            for planned in &done {
                let exercise = index[planned.exercise_id.as_str()];
                let strength = most
                    .entry(exercise.id.clone())
                    .or_insert_with(|| who.most(exercise));
                let mut best_left = f64::MAX;
                let place = workout.location_id.as_str();
                let sets = perform(
                    who,
                    planned,
                    exercise,
                    place,
                    *strength,
                    habit,
                    &mut |left| {
                        best_left = best_left.min(left);
                        life.sets.push((
                            week,
                            Set {
                                exercise: exercise.id.clone(),
                                left,
                            },
                        ));
                    },
                );
                // Only sets near the end of what someone can do make them stronger.
                if habit != Habit::Stalled && best_left <= 5.0 {
                    *strength *= 1.006;
                }
                life.log
                    .entry(exercise.id.clone())
                    .or_default()
                    .push(Exposure {
                        at,
                        sets,
                        easier: workout.easier.is_some(),
                        version: planned.version,
                        place: Some(workout.location_id.clone()),
                    });
            }
            past.push(PastSession {
                at,
                day_type: workout.day_type,
                variant: workout.variant,
                easier: workout.easier,
                exercises: done.iter().map(|one| one.exercise_id.clone()).collect(),
                passed_over: passed.iter().map(|one| one.exercise_id.clone()).collect(),
                context: Some(workout.context.clone()),
                took: Some(Took {
                    planned_sec: 1000,
                    real_sec: if habit == Habit::Slow { 1500 } else { 1000 },
                }),
            });
            life.sessions.push((week, workout));
        }
    }
    life
}

fn perform(
    who: &Someone,
    planned: &PlannedExercise,
    exercise: &Exercise,
    place: &str,
    strength: f64,
    habit: Habit,
    seen: &mut impl FnMut(f64),
) -> Vec<DoneSet> {
    let own = who.own_weight(exercise);
    let aim = planned.aim.as_ref();
    let high = match planned.prescription {
        Prescription::Reps { high, .. } => high.into(),
        Prescription::Seconds { .. } => 15,
    };
    let named = aim.and_then(|aim| aim.load_lb).or(planned.start_lb);
    let named = named.map(|pounds| (pounds * 10.0).round() as i32);
    let load = match (named, aim.and_then(|aim| aim.step)) {
        (Some(load), Some(Step::Up)) => Some(load + who.step()),
        (Some(load), Some(Step::Down)) => Some((load - who.step()).max(50)),
        (Some(load), None) => Some(load),
        (None, _) => {
            training::takes_weight(exercise).then(|| who.picks(exercise, place, high, strength))
        }
    };
    // Without a number there is only how hard it is to go by, up to what is worth doing.
    let open = planned.until_hard && aim.is_none();
    let enough = if planned.per_side { 20 } else { 30 };
    let past_it = habit == Habit::UntilHard
        && (planned.until_hard || planned.basis.contains("or more if you can"));
    let sets = if habit == Habit::BarelyLogs {
        1
    } else {
        planned.sets
    };
    (0..sets)
        .map(|nth| {
            let with = f64::from(load.unwrap_or(0)) + own;
            let fresh = 30.0 * (strength / with - 1.0);
            let fresh = match planned.version {
                Version::Slow => fresh * 0.65,
                Version::Lowering => fresh * 1.5 + 3.0,
                Version::Full => fresh,
            };
            let can = (fresh * (1.0 - 0.06 * f64::from(nth))).max(1.0);
            let wanted = aim.and_then(|aim| aim.amounts.get(usize::from(nth)).copied());
            let wanted = wanted.unwrap_or(match planned.prescription {
                Prescription::Reps { high, .. } => high.into(),
                Prescription::Seconds { high, .. } => high,
            });
            let hard = (can - 2.0).max(1.0) as u16;
            let wanted = match open {
                true => hard.min(enough),
                false if past_it => wanted.max(hard),
                false => wanted,
            };
            let reps = wanted.min(can as u16).max(1);
            let left = can - f64::from(reps);
            seen(left);
            DoneSet {
                reps,
                load,
                rpe_tenths: (habit == Habit::SaysHowHard)
                    .then(|| ((10.0 - left).clamp(5.0, 10.0) * 2.0).round() as u8 * 5),
            }
        })
        .collect()
}

impl Life {
    /// The share of sets with at most this many reps left.
    pub fn hard(&self, left: f64) -> f64 {
        let near = self.sets.iter().filter(|(_, set)| set.left <= left).count();
        near as f64 / self.sets.len().max(1) as f64
    }

    /// Fractional sets a week for a muscle in some weeks; only those with few reps left when asked.
    pub fn weekly(&self, area: Area, weeks: std::ops::RangeInclusive<i64>, left: f64) -> f64 {
        let index: HashMap<&str, &Exercise> =
            library().iter().map(|e| (e.id.as_str(), e)).collect();
        let span = weeks.end() - weeks.start() + 1;
        let halves: u32 = (self.sets.iter())
            .filter(|(week, set)| weeks.contains(week) && set.left <= left)
            .map(|(_, set)| training::volume::halves(index[set.exercise.as_str()], area))
            .sum();
        f64::from(halves) / 2.0 / span as f64
    }

    /// The longest run of one kind of session with the very same exercises and targets.
    pub fn longest_repeat(&self) -> usize {
        let mut runs: HashMap<_, (String, usize)> = HashMap::new();
        let mut longest = 0;
        for (_, one) in &self.sessions {
            let what = format!(
                "{:?}",
                (one.exercises.iter())
                    .map(|e| (&e.exercise_id, e.sets, &e.aim, e.version))
                    .collect::<Vec<_>>()
            );
            let run = runs.entry((one.day_type as u8, one.variant)).or_default();
            *run = if run.0 == what {
                (what, run.1 + 1)
            } else {
                (what, 1)
            };
            longest = longest.max(run.1);
        }
        longest
    }
}

/// Prints someone's plan from a file outside the repository (`Someone` as JSON):
/// `COACH_SIM=who.json cargo test -p coach-server --lib simulations::light::report -- --ignored --nocapture`.
#[test]
#[ignore = "prints a report"]
fn report() {
    let path = std::env::var("COACH_SIM").expect("COACH_SIM names a file");
    let who: Someone = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    tell(&who, &HABITS);
}

pub(super) fn tell(who: &Someone, habits: &[Habit]) {
    for &habit in habits {
        let life = live(who, habit, 16);
        println!("\n==== {habit:?}: {} sessions", life.sessions.len());
        println!(
            "  sets with 3 or fewer reps left: {:.0}%, 5 or fewer: {:.0}%; same session in a row: {}; sessions that differ: {}",
            life.hard(3.0) * 100.0,
            life.hard(5.0) * 100.0,
            life.longest_repeat(),
            life.sessions
                .iter()
                .map(|(_, one)| one
                    .exercises
                    .iter()
                    .map(|e| &e.exercise_id)
                    .collect::<Vec<_>>())
                .collect::<BTreeSet<_>>()
                .len(),
        );
        for (from, to) in [(1, 4), (5, 8), (9, 12), (13, 16)] {
            let sets = BIG.map(|area| {
                format!(
                    "{area:?} {:.1}/{:.1}",
                    life.weekly(area, from..=to, 3.0),
                    life.weekly(area, from..=to, f64::MAX)
                )
            });
            println!(
                "  weeks {from}-{to}, hard/all sets a week: {}",
                sets.join(", ")
            );
        }
        for (id, log) in &life.log {
            let row: Vec<String> = log
                .iter()
                .map(|one| {
                    let reps: Vec<_> = one.sets.iter().map(|set| set.reps.to_string()).collect();
                    let slow = if one.version == Version::Full {
                        ""
                    } else {
                        "*"
                    };
                    format!("{}{slow}", reps.join("/"))
                })
                .collect();
            println!(
                "  {id} @{:?}: {}",
                log.last().unwrap().sets[0].load,
                row.join(" ")
            );
        }
        for (at, (week, one)) in life.sessions.iter().enumerate() {
            let shown = at < 6 || one.changes.iter().any(|change| change.applied);
            for change in one.changes.iter().filter(|_| shown) {
                println!("  w{week} s{} [{:?}] {}", at + 1, change.kind, change.text);
            }
            if habit == Habit::Good && (at < 6 || at + 2 >= life.sessions.len()) {
                super::line(one);
            }
        }
    }
}

/// Two light kettlebells and a bar, four half hours a week.
fn light_gear() -> Someone {
    let mut plan = super::plan(
        PlanGoal::MuscleGrowth,
        Experience::Intermediate,
        4,
        30,
        &[Eq::Kettlebell, Eq::PullUpBar, Eq::YogaMat, Eq::SturdyChair],
    );
    plan.locations.truncate(1);
    plan.locations[0].sizes.kettlebells = vec![super::one_piece(20.0, 2)];
    let said = |reps| Ability {
        reps: Some(reps),
        answered_on: Some("2027-01-03".parse().unwrap()),
    };
    plan.ability.insert(AbilityMove::PullUps, said(2));
    plan.ability.insert(AbilityMove::PushUps, said(30));
    Someone {
        plan,
        lose_fat: true,
        body_lb: 200.0,
        strength: 1.0,
        runs_min: None,
        can: [
            ("pullups", (0.0, 2.0)),
            ("chin-up", (0.0, 3.0)),
            ("goblet-squat", (20.0, 40.0)),
            ("one-arm-kettlebell-para-press", (20.0, 18.0)),
        ]
        .into_iter()
        .map(|(id, can)| (id.to_owned(), can))
        .collect(),
    }
}

/// Light weights only build muscle when the sets get hard, legs too.
#[test]
fn light_weights_get_hard_and_stay_hard() {
    let life = live(&light_gear(), Habit::UntilHard, 16);
    for area in BIG {
        let hard = life.weekly(area, 3..=16, 3.0);
        assert!(hard >= 4.0, "{hard:.1} hard sets a week for {area:?}");
    }
    // Someone who stops at the number gets there as well, only later.
    let by_the_number = live(&light_gear(), Habit::Good, 16);
    for area in BIG {
        let hard = by_the_number.weekly(area, 5..=16, 5.0);
        assert!(hard >= 3.0, "{hard:.1} hard sets a week for {area:?}");
    }
}

#[test]
fn every_life_keeps_changing_and_nobody_is_sent_to_one_arm_push_ups() {
    for habit in HABITS {
        let life = live(&light_gear(), habit, 16);
        assert!(!life.log.contains_key("single-arm-push-up"), "{habit:?}");
        // Someone who never gets stronger may see a session again for a few weeks.
        let most = if habit == Habit::Stalled { 8 } else { 6 };
        let same = life.longest_repeat();
        assert!(same <= most, "{habit:?}: the same session {same} times");
    }
}

/// The estimate is the owner's own time, so a slow lifter gets less and still ends on time.
#[test]
fn a_slow_lifter_gets_a_workout_that_ends_on_time() {
    let sets = |habit| {
        let life = live(&light_gear(), habit, 6);
        for (_, one) in &life.sessions {
            assert!(one.estimated_minutes <= one.minutes);
        }
        let told = life.sessions.iter().flat_map(|(_, one)| &one.changes);
        let told = told.filter(|one| one.kind == ChangeKind::Pace).count();
        let after = life.sessions.iter().skip(2);
        let all = after.flat_map(|(_, one)| &one.exercises);
        (all.map(|one| u32::from(one.sets)).sum::<u32>(), told)
    };
    let ((usual, never), (slow, told)) = (sets(Habit::Good), sets(Habit::Slow));
    assert_eq!(never, 0);
    assert!(
        told > 0 && slow < usual && slow * 2 > usual,
        "{slow} of {usual}"
    );
}

#[test]
fn what_the_owner_always_goes_past_is_swapped() {
    let life = live(&light_gear(), Habit::GoesPastOne, 12);
    let squats = |weeks: std::ops::RangeInclusive<i64>| {
        let sessions = life
            .sessions
            .iter()
            .filter(|(week, _)| weeks.contains(week));
        let all = sessions.flat_map(|(_, one)| &one.exercises);
        all.filter(|one| one.exercise_id == "goblet-squat").count()
    };
    assert_eq!((squats(1..=12), squats(8..=12)), (3, 0));
    assert!(life.weekly(Area::Quadriceps, 8..=12, 5.0) >= 2.0);
}

#[test]
fn a_plateau_at_one_or_two_pull_ups_goes_back_to_lowering() {
    let life = live(&light_gear(), Habit::Stalled, 16);
    let versions = life.log["pullups"].iter().map(|one| one.version);
    let back = versions
        .skip_while(|version| *version == Version::Lowering)
        .any(|version| version == Version::Lowering);
    assert!(back, "stays at one");
}
