//! Runs the plan for months with invented lifters on the real library, and checks that it stays
//! within its limits and answers what they log.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Mutex;

use coach_core::exercises::{Exercise, ExerciseEquipment as Eq, MuscleArea as Area};
use coach_core::plan::{
    Ability, AbilityMove, ExercisePref, Experience, GearSizes, Limitation, LimitationRegion,
    Location, LocationPreset, Measure, Piece, PlanGoal, Severity, Target, TrainingPlan, Units,
    WeightRange,
};
use coach_core::training::aim::{ChangeKind, Step};
use coach_core::training::history::{Decision, Easier, History, PastSession, Version};
use coach_core::training::progress::{DoneSet, Exposure};
use coach_core::training::{
    self, GeneratedWorkout, MovementPattern, PlannedExercise, Prescription, Today,
};
use jiff::{SignedDuration, Timestamp};

mod light;
mod people;

const GOALS: [PlanGoal; 4] = [
    PlanGoal::Strength,
    PlanGoal::MuscleGrowth,
    PlanGoal::General,
    PlanGoal::Endurance,
];
const LEVELS: [Experience; 3] = [
    Experience::Beginner,
    Experience::Intermediate,
    Experience::Advanced,
];

fn library() -> &'static [Exercise] {
    static LIBRARY: std::sync::OnceLock<crate::exercises::Library> = std::sync::OnceLock::new();
    LIBRARY
        .get_or_init(|| crate::exercises::Library::load().unwrap())
        .exercises()
}

fn place(id: &str, equipment: &[Eq]) -> Location {
    Location {
        id: id.into(),
        name: "Place".into(),
        is_default: id == "main",
        equipment: equipment.iter().copied().collect(),
        without: BTreeSet::new(),
        sizes: GearSizes {
            dumbbell_range: equipment.contains(&Eq::Dumbbells).then_some(WeightRange {
                min: 5.0,
                max: 100.0,
                step: 5.0,
                unit: Units::Lb,
                adjustable: false,
                count: Some(2),
            }),
            // One of each, as they are sold.
            kettlebells: if equipment.contains(&Eq::Kettlebell) {
                [35.0, 53.0].map(|weight| one_piece(weight, 1)).into()
            } else {
                Vec::new()
            },
            ..GearSizes::default()
        },
    }
}

fn one_piece(weight: f64, count: u8) -> Piece {
    Piece {
        weight,
        unit: Units::Lb,
        count: Some(count),
    }
}

/// The weights a simulated place has, in tenths of a pound. Empty when nobody said.
fn weights_at(plan: &TrainingPlan, place: &str, exercise: &Exercise) -> Vec<i32> {
    let sizes = &plan.location(place).unwrap().sizes;
    let tenths = |weight: f64| (weight * 10.0).round() as i32;
    if exercise.equipment.contains(&Eq::Kettlebell) {
        sizes
            .kettlebells
            .iter()
            .map(|one| tenths(one.weight))
            .collect()
    } else if exercise.equipment.contains(&Eq::Dumbbells) {
        let racked = sizes.dumbbell_range.iter().flat_map(|range| {
            let steps = ((range.max - range.min) / range.step).round() as i32;
            let all = (0..=steps).map(|n| range.min + f64::from(n) * range.step);
            all.map(|weight| training::gear::tenths(weight, range.unit))
        });
        let fixed = sizes.dumbbells.iter().map(|one| tenths(one.weight));
        racked.chain(fixed).collect()
    } else {
        Vec::new()
    }
}

fn places() -> [(&'static str, Vec<Eq>); 5] {
    let preset = |preset: LocationPreset| preset.equipment().equipment.into_iter().collect();
    [
        ("no gear", vec![]),
        (
            "kettlebell, bar",
            vec![Eq::Kettlebell, Eq::PullUpBar, Eq::YogaMat],
        ),
        ("dumbbells", vec![Eq::Dumbbells]),
        ("home gym", preset(LocationPreset::HomeGym)),
        ("full gym", preset(LocationPreset::CommercialGym)),
    ]
}

fn plan(
    goal: PlanGoal,
    level: Experience,
    days: u8,
    minutes: u16,
    equipment: &[Eq],
) -> TrainingPlan {
    TrainingPlan {
        goal,
        experience: Some(level),
        days_per_week: Some(days),
        session_minutes: Some(minutes),
        locations: vec![
            place("main", equipment),
            place("other", &[Eq::Dumbbells, Eq::Bench]),
        ],
        ..TrainingPlan::default()
    }
}

/// What happens to an invented lifter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Story {
    Progress,
    /// No stronger after week 3.
    Stall,
    /// Every third session doesn't happen.
    Missed,
    /// Nothing in weeks 7 to 11.
    Break,
    /// A fifth weaker in weeks 6 and 7.
    PoorSleep,
    /// All-out every set and short of the target.
    TooHard,
    /// Far stronger than the plan thinks.
    TooEasy,
    /// A week off, then a week of poor sessions.
    Ill,
    /// Strength from week 9.
    NewGoal,
    /// Another place from week 9.
    NewPlace,
}

const STORIES: [Story; 10] = [
    Story::Progress,
    Story::Stall,
    Story::Missed,
    Story::Break,
    Story::PoorSleep,
    Story::TooHard,
    Story::TooEasy,
    Story::Ill,
    Story::NewGoal,
    Story::NewPlace,
];

struct Run {
    sessions: Vec<(i64, GeneratedWorkout)>,
    log: BTreeMap<String, Vec<Exposure>>,
    weeks: i64,
}

/// One body: what it can do of each exercise, which grows with training.
struct Lifter {
    /// The most for one rep, in tenths of a pound, or the most reps or seconds without a load.
    can: HashMap<String, f64>,
    level: Experience,
    body: Body,
}

/// What an invented lifter really can do and wants, whatever they told the plan.
#[derive(Debug, Clone, Copy, Default)]
struct Body {
    pull_ups: Option<f64>,
    push_ups: Option<f64>,
    lose_fat: bool,
}

impl Body {
    /// Reps in a row of a movement and of its easier and harder versions.
    fn of(self, id: &str) -> Option<f64> {
        let whole = match training::movement(id)? {
            AbilityMove::PullUps => self.pull_ups?,
            AbilityMove::PushUps => self.push_ups?,
        };
        Some(match id {
            "incline-push-up" => whole * 1.5 + 8.0,
            "decline-push-up" => whole * 0.6,
            "band-assisted-pull-up" => whole * 1.5 + 6.0,
            _ => whole,
        })
    }
}

impl Lifter {
    fn loaded(exercise: &Exercise) -> bool {
        !training::is_unloaded(exercise) && !exercise.equipment.contains(&Eq::PullUpBar)
    }

    fn can(&mut self, exercise: &Exercise, hold: bool) -> &mut f64 {
        let scale = match self.level {
            Experience::Beginner => 0.7,
            Experience::Intermediate => 1.0,
            Experience::Advanced => 1.4,
        };
        let base = if Self::loaded(exercise) {
            match training::classify_pattern(exercise) {
                MovementPattern::Squat | MovementPattern::Hinge => 1100.0,
                MovementPattern::Accessory | MovementPattern::Core => 400.0,
                _ => 700.0,
            }
        } else if hold {
            30.0
        } else if exercise.equipment.contains(&Eq::PullUpBar) {
            6.0
        } else {
            14.0
        };
        let first = self.body.of(&exercise.id).unwrap_or(base * scale);
        self.can.entry(exercise.id.clone()).or_insert(first)
    }

    /// Does what was planned as well as it can.
    #[expect(clippy::too_many_arguments, reason = "one invented workout")]
    fn perform(
        &mut self,
        exercise: &Exercise,
        planned: &PlannedExercise,
        last: Option<&Exposure>,
        story: Story,
        week: i64,
        at: Timestamp,
        plan: &TrainingPlan,
        place: &str,
    ) -> Exposure {
        let hold = matches!(planned.prescription, Prescription::Seconds { .. });
        let (low, high) = match planned.prescription {
            Prescription::Reps { low, high } => (u16::from(low), u16::from(high)),
            Prescription::Seconds { low, high } => (low, high),
        };
        let growth = match (story, self.level) {
            (Story::Stall, _) if week > 3 => 1.0,
            (_, Experience::Beginner) => 1.012,
            (_, Experience::Intermediate) => 1.006,
            (_, Experience::Advanced) => 1.003,
        };
        let form = match story {
            Story::PoorSleep if (6..=7).contains(&week) => 0.8,
            Story::Ill if week == 9 => 0.75,
            Story::TooHard => 0.9,
            Story::TooEasy => 1.5,
            _ => 1.0,
        };
        let loaded = Self::loaded(exercise);
        let can = self.can(exercise, hold);
        *can *= growth;
        if training::movement(&exercise.id).is_some() && *can < 5.0 {
            // The first few whole ones come from practice.
            *can += 0.12;
        }
        let can = *can * form;
        // Someone who can't do one picks "Only lower", whatever was planned.
        let version = match planned.version {
            Version::Full if !loaded && !hold && can < 1.0 => Version::Lowering,
            version => version,
        };
        let load = loaded.then(|| {
            let last = last.and_then(|last| last.sets[0].load);
            let aim = planned.aim.as_ref();
            let next = aim.and_then(|aim| Some((aim.load_lb?, aim.step)));
            match (next, last) {
                (Some((pounds, step)), _) => {
                    let load = (pounds * 10.0).round() as i32;
                    match step {
                        Some(Step::Up) => load + 100,
                        Some(Step::Down) => (load - 100).max(50),
                        None => load,
                    }
                }
                (None, Some(load)) => load,
                // Starting light.
                (None, None) if exercise.equipment.contains(&Eq::Kettlebell) => 350,
                (None, None) => {
                    let light = ((can * 0.6 / 50.0).round() as i32 * 50).max(50);
                    let here = weights_at(plan, place, exercise);
                    let fits = here.iter().copied().filter(|load| *load <= light).max();
                    fits.or(here.iter().copied().min()).unwrap_or(light)
                }
            }
        });
        let most = match load {
            Some(load) => 30.0 * (can / f64::from(load) - 1.0),
            None if version == Version::Slow => can / 2.0,
            None if version == Version::Lowering => 3.0 + can * 2.0,
            None => can,
        };
        let sets = (0..planned.sets).map(|nth| {
            let aim = planned.aim.as_ref();
            let wanted = aim
                .and_then(|aim| aim.amounts.get(usize::from(nth)).copied())
                .unwrap_or(high.max(low));
            // Each set takes a little out of the next one.
            let left = (most * (1.0 - 0.06 * f64::from(nth))).floor().max(1.0) as u16;
            DoneSet {
                reps: if story == Story::TooEasy {
                    left.min(wanted + 3)
                } else {
                    left.min(wanted)
                },
                load,
                rpe_tenths: match story {
                    Story::TooHard => Some(100),
                    Story::TooEasy => Some(60),
                    _ => None,
                },
            }
        });
        Exposure {
            at,
            sets: sets.collect(),
            easier: false,
            version,
            place: Some(place.to_owned()),
        }
    }
}

fn start() -> Timestamp {
    "2027-01-04T18:00:00Z".parse().unwrap()
}

fn simulate(
    plan: TrainingPlan,
    story: Story,
    weeks: i64,
    decisions: &BTreeMap<String, Decision>,
) -> Run {
    simulate_body(plan, Body::default(), story, weeks, decisions)
}

fn simulate_body(
    mut plan: TrainingPlan,
    body: Body,
    story: Story,
    weeks: i64,
    decisions: &BTreeMap<String, Decision>,
) -> Run {
    let library = library();
    let index: HashMap<&str, &Exercise> = library.iter().map(|e| (e.id.as_str(), e)).collect();
    let mut lifter = Lifter {
        can: HashMap::new(),
        level: plan.experience.unwrap_or(Experience::Beginner),
        body,
    };
    let days = i64::from(plan.days_per_week.unwrap_or(3));
    let mut run = Run {
        sessions: Vec::new(),
        log: BTreeMap::new(),
        weeks,
    };
    let mut past: Vec<PastSession> = Vec::new();
    let mut nth = 0;
    for week in 1..=weeks {
        if story == Story::NewGoal && week == 9 {
            plan.goal = PlanGoal::Strength;
        }
        for day in 0..days {
            nth += 1;
            let off = match story {
                Story::Missed => nth % 3 == 0,
                Story::Break => (7..=11).contains(&week),
                Story::Ill => week == 8,
                _ => false,
            };
            if off {
                continue;
            }
            let on = (week - 1) * 7 + day * 7 / days;
            let at = start() + SignedDuration::from_hours(on * 24);
            let log = run.log.clone();
            let history = History::new(library, at, log, past.clone(), decisions.clone());
            let today = Today {
                location: (story == Story::NewPlace && week >= 9).then_some("other"),
                lose_fat: body.lose_fat,
                ..Today::default()
            };
            let workout = training::generate(&plan, library, &history, &today).unwrap();
            for planned in &workout.exercises {
                let exercise = index[planned.exercise_id.as_str()];
                let log = run.log.entry(exercise.id.clone()).or_default();
                let mut done = lifter.perform(
                    exercise,
                    planned,
                    log.last(),
                    story,
                    week,
                    at,
                    &plan,
                    &workout.location_id,
                );
                done.easier = workout.easier.is_some();
                log.push(done);
            }
            past.push(PastSession {
                at,
                day_type: workout.day_type,
                variant: workout.variant,
                easier: workout.easier,
                exercises: workout
                    .exercises
                    .iter()
                    .map(|e| e.exercise_id.clone())
                    .collect(),
                passed_over: Vec::new(),
                context: Some(workout.context.clone()),
                took: None,
            });
            run.sessions.push((week, workout));
        }
    }
    run
}

impl Run {
    fn planned(&self) -> impl Iterator<Item = &PlannedExercise> {
        self.sessions.iter().flat_map(|(_, one)| &one.exercises)
    }

    /// Average sets a week that count for a muscle, half for the ones that only help.
    fn weekly(&self, area: Area) -> f64 {
        let index: HashMap<&str, &Exercise> =
            library().iter().map(|e| (e.id.as_str(), e)).collect();
        let halves: u32 = self
            .planned()
            .map(|one| {
                let exercise = index[one.exercise_id.as_str()];
                training::volume::halves(exercise, area) * u32::from(one.sets)
            })
            .sum();
        f64::from(halves) / 2.0 / self.weeks as f64
    }

    fn patterns(&self, patterns: &[MovementPattern]) -> u32 {
        self.planned()
            .filter(|one| patterns.contains(&one.pattern))
            .map(|one| u32::from(one.sets))
            .sum()
    }

    fn changes(&self, kind: ChangeKind) -> usize {
        let changes = self.sessions.iter().flat_map(|(_, one)| &one.changes);
        changes.filter(|change| change.kind == kind).count()
    }

    fn versions(&self) -> usize {
        self.sessions
            .iter()
            .map(|(_, one)| {
                one.exercises
                    .iter()
                    .map(|e| (e.exercise_id.as_str(), e.sets))
                    .collect::<Vec<_>>()
            })
            .collect::<BTreeSet<_>>()
            .len()
    }
}

const BIG: [Area; 6] = [
    Area::Chest,
    Area::UpperBack,
    Area::Quadriceps,
    Area::Hamstring,
    Area::Gluteal,
    Area::FrontDeltoids,
];

/// Everything that must hold in any session, whatever was logged.
fn check(label: &str, plan: &TrainingPlan, run: &Run) {
    let index: HashMap<&str, &Exercise> = library().iter().map(|e| (e.id.as_str(), e)).collect();
    for (week, one) in &run.sessions {
        let label = format!("{label}, week {week}");
        assert!(!one.exercises.is_empty(), "{label}: empty");
        assert!(
            one.estimated_minutes <= one.minutes,
            "{label}: {} of {} min",
            one.estimated_minutes,
            one.minutes
        );
        let mut seen = BTreeSet::new();
        for planned in &one.exercises {
            let exercise = index[planned.exercise_id.as_str()];
            assert!(seen.insert(&planned.exercise_id), "{label}: twice");
            assert!(one.context.has_equipment(exercise), "{label}: no gear");
            assert!(
                !training::gear::needs_two_kettlebells(exercise),
                "{label}: {} needs a pair",
                exercise.id
            );
            assert_ne!(
                plan.exercise_prefs.get(&exercise.id),
                Some(&ExercisePref::Exclude),
                "{label}"
            );
            assert!((1..=4).contains(&planned.sets), "{label}: sets");
            assert!(!planned.basis.is_empty(), "{label}: no reason");
            if let Some(aim) = &planned.aim {
                assert_eq!(aim.amounts.len(), usize::from(planned.sets), "{label}");
                if let Some(load) = aim.load_lb.filter(|_| aim.step.is_none()) {
                    let here = weights_at(plan, &one.location_id, exercise);
                    let load = (load * 10.0).round() as i32;
                    assert!(
                        here.is_empty() || here.contains(&load),
                        "{label}: {} has no {load}",
                        exercise.id
                    );
                }
                // A heavier weight starts with a set worth doing, not with a test of strength.
                let heavier = one.changes.iter().any(|change| {
                    change.kind == ChangeKind::Heavier
                        && !change.answered
                        && change.exercise_id.as_deref() == Some(&exercise.id)
                });
                if let Prescription::Reps { low, .. } = planned.prescription
                    && heavier
                {
                    let fewest = aim.amounts.iter().min().copied().unwrap_or(0);
                    assert!(
                        fewest >= u16::from(low).div_ceil(2),
                        "{label}: {} at {:?} for {fewest}",
                        exercise.id,
                        aim.load_lb
                    );
                }
                if planned.version == Version::Slow {
                    assert!(
                        !exercise.name.contains("Swing"),
                        "{label}: slow {}",
                        exercise.id
                    );
                }
                assert!(
                    aim.amounts.iter().all(|n| (1..=40).contains(n)),
                    "{label}: {} {:?}",
                    exercise.id,
                    aim.amounts
                );
            }
        }
    }
    // No load goes up by more than a fifth, or to the next weight there is.
    for (id, log) in &run.log {
        for pair in log.windows(2) {
            let load = |done: &Exposure| done.sets.first().and_then(|set| set.load);
            let (Some(from), Some(to)) = (load(&pair[0]), load(&pair[1])) else {
                continue;
            };
            let place = pair[1].place.as_deref().unwrap();
            let here = weights_at(plan, place, index[id.as_str()]);
            let next = here.into_iter().filter(|load| *load > from).min();
            let most = (from + 100.max(from / 5)).max(next.unwrap_or(0));
            assert!(to <= most, "{label}: {id} from {from} to {to}");
        }
    }
    for area in BIG {
        let sets = run.weekly(area);
        assert!(sets <= 25.0, "{label}: {sets:.1} sets for {area:?}");
    }
}

/// Sixteen weeks of every story at every place, with goals, levels and schedules in turn.
#[test]
fn the_limits_hold_for_every_story() {
    const SCHEDULES: [(u8, u16); 6] = [(1, 90), (2, 30), (3, 20), (4, 60), (5, 45), (7, 75)];
    let run_at = |nth: usize, name: &str, gear: &[Eq]| {
        for (at, story) in STORIES.into_iter().enumerate() {
            for turn in [0, 3] {
                let (days, minutes) = SCHEDULES[(at + nth + turn) % 6];
                let goal = GOALS[(at + nth + turn) % 4];
                let level = LEVELS[(nth + usize::from(days)) % 3];
                let plan = plan(goal, level, days, minutes, gear);
                let run = simulate(plan.clone(), story, 16, &BTreeMap::new());
                let label = format!("{story:?}, {goal:?}, {level:?}, {days}x{minutes}, {name}");
                check(&label, &plan, &run);
            }
        }
    };
    std::thread::scope(|scope| {
        for (nth, (name, gear)) in places().into_iter().enumerate() {
            scope.spawn(move || run_at(nth, name, &gear));
        }
    });
}

fn kettlebell_plan() -> TrainingPlan {
    plan(
        PlanGoal::MuscleGrowth,
        Experience::Intermediate,
        3,
        20,
        &places()[1].1,
    )
}

/// The kettlebell plan of someone who said how many pull-ups they do, and does that many.
fn with_pull_ups(reps: u16) -> (TrainingPlan, Body) {
    let mut plan = kettlebell_plan();
    let said = Ability {
        reps: Some(reps),
        answered_on: Some("2027-01-03".parse().unwrap()),
    };
    plan.ability.insert(AbilityMove::PullUps, said);
    let body = Body {
        pull_ups: Some(reps.into()),
        ..Body::default()
    };
    (plan, body)
}

fn pull_ups(run: &Run) -> Vec<&PlannedExercise> {
    let all = run.planned();
    all.filter(|one| training::movement(&one.exercise_id) == Some(AbilityMove::PullUps))
        .collect()
}

#[test]
fn pull_ups_start_from_what_the_owner_can_do() {
    let run = |reps| {
        let (plan, body) = with_pull_ups(reps);
        let run = simulate_body(plan.clone(), body, Story::Progress, 16, &BTreeMap::new());
        check(&format!("{reps} pull-ups"), &plan, &run);
        run
    };
    let none = run(0);
    let first = pull_ups(&none)[0];
    assert_eq!(first.version, Version::Lowering);
    assert!(
        first.basis.contains("You said no pull-ups yet"),
        "{}",
        first.basis
    );
    let whole = pull_ups(&none)
        .iter()
        .any(|one| one.version == Version::Full);
    assert!(whole, "never tries a whole one");

    let five = run(5);
    let first = pull_ups(&five)[0];
    assert_eq!(first.version, Version::Full);
    assert_eq!(first.aim.as_ref().unwrap().amounts[0], 3);

    let many = run(15);
    let first = pull_ups(&many)[0];
    assert_eq!(first.aim.as_ref().unwrap().amounts[0], 10);
    let harder = pull_ups(&many)
        .iter()
        .any(|one| one.version == Version::Slow);
    assert!(harder, "15 pull-ups never get harder");
    // Once the slow ones are easy as well, only added weight helps.
    let (plan, body) = with_pull_ups(20);
    let easy = simulate_body(plan, body, Story::TooEasy, 16, &BTreeMap::new());
    let vest = easy.sessions.iter().flat_map(|(_, one)| &one.changes);
    let mut vest = vest.filter(|change| change.key == "gear:vest");
    assert!(
        vest.next()
            .is_some_and(|one| one.text.contains("weighted vest"))
    );
}

/// The lightest bell is too heavy for some moves of a beginner, and nothing lighter is there.
#[test]
fn what_is_too_heavy_here_is_left_out_and_said() {
    let run = simulate_body(
        unknown_plan(),
        Body::default(),
        Story::Progress,
        12,
        &BTreeMap::new(),
    );
    let stuck = run.log.iter().filter(|(_, log)| {
        let few = |one: &&Exposure| {
            one.sets
                .iter()
                .all(|set| set.load.is_some() && set.reps < 4)
        };
        log.iter().filter(few).count() > 3
    });
    let stuck: Vec<_> = stuck.map(|(id, _)| id).collect();
    assert!(stuck.is_empty(), "one or two reps for weeks: {stuck:?}");
    let changes = run.sessions.iter().flat_map(|(_, one)| &one.changes);
    let said: Vec<_> = changes
        .filter(|change| change.text.contains("was too heavy for full sets"))
        .collect();
    assert!(!said.is_empty());
    // A no keeps it.
    let no = [(said[0].key.clone(), Decision::Refused)].into();
    let kept = simulate_body(unknown_plan(), Body::default(), Story::Progress, 12, &no);
    let id = said[0].exercise_id.as_deref().unwrap();
    assert!(kept.log[id].len() > run.log[id].len());
}

/// Up a weight, back down, and up again is no progress.
#[test]
fn nobody_bounces_between_two_weights() {
    let gear = places()[4].1.clone();
    for goal in GOALS {
        let plan = plan(goal, Experience::Intermediate, 4, 60, &gear);
        let run = simulate(plan, Story::Progress, 16, &BTreeMap::new());
        for (id, log) in &run.log {
            let loads: Vec<_> = log.iter().map(|one| one.sets[0].load).collect();
            let downs = loads.windows(2).filter(|two| two[1] < two[0]).count();
            assert!(downs <= 2, "{goal:?} {id}: {loads:?}");
        }
    }
}

/// The bell someone has and can lift is used, however far it is from the lighter one.
#[test]
fn the_heavier_bell_gets_tried_on_every_lift() {
    let plan = kettlebell_plan();
    let body = Body {
        pull_ups: Some(15.0),
        ..Body::default()
    };
    let run = simulate_body(plan.clone(), body, Story::Progress, 24, &BTreeMap::new());
    check("two bells", &plan, &run);
    for (id, log) in &run.log {
        let bells = |one: &&Exposure| one.sets.iter().any(|set| set.load == Some(350));
        let light = log.iter().filter(bells).count();
        let tried = log
            .iter()
            .any(|one| one.sets.iter().any(|set| set.load == Some(530)));
        assert!(
            light < 15 || tried,
            "{id}: {light} times 35 lb, never 53 lb"
        );
    }
}

/// Gear without weights, and nothing else answered.
fn unknown_plan() -> TrainingPlan {
    let mut plan = TrainingPlan {
        locations: vec![place("main", &places()[1].1)],
        ..TrainingPlan::default()
    };
    plan.locations[0].sizes = GearSizes::default();
    plan
}

#[test]
fn with_nothing_known_no_number_is_made_up_and_the_log_teaches_it() {
    let plan = unknown_plan();
    for pull_ups in [0.0, 5.0, 15.0] {
        let body = Body {
            pull_ups: Some(pull_ups),
            ..Body::default()
        };
        let run = simulate_body(plan.clone(), body, Story::Progress, 16, &BTreeMap::new());
        check("nothing known", &plan, &run);
        let (_, first) = &run.sessions[0];
        assert!(first.exercises.iter().all(|one| one.aim.is_none()));
        assert!(
            run.sessions[6]
                .1
                .exercises
                .iter()
                .any(|one| one.aim.is_some())
        );
    }
}

/// "No two alike, so moves that need a pair stay out."
#[test]
fn single_dumbbells_leave_out_what_needs_a_pair() {
    let mut plan = plan(
        PlanGoal::MuscleGrowth,
        Experience::Intermediate,
        3,
        45,
        &[Eq::Dumbbells, Eq::Bench],
    );
    plan.locations[0].sizes = GearSizes {
        dumbbells: vec![one_piece(25.0, 1), one_piece(40.0, 1)],
        ..GearSizes::default()
    };
    let pairs = |plan: &TrainingPlan| {
        let run = simulate(plan.clone(), Story::Progress, 8, &BTreeMap::new());
        check("dumbbells", plan, &run);
        let all = run.planned().filter(|one| {
            let exercise = library().iter().find(|e| e.id == one.exercise_id);
            training::gear::needs_two_dumbbells(exercise.unwrap())
        });
        all.count()
    };
    assert_eq!(pairs(&plan), 0);
    plan.locations[0].sizes.dumbbells[0].count = Some(2);
    assert!(pairs(&plan) > 0);
}

/// "Your plan leaves these out or keeps them light."
#[test]
fn going_lighter_means_lighter_weights_for_more_reps() {
    let gear = places()[4].1.clone();
    let mut plan = plan(PlanGoal::Strength, Experience::Intermediate, 3, 60, &gear);
    let before = simulate(plan.clone(), Story::Progress, 6, &BTreeMap::new());
    plan.limitations = vec![Limitation {
        region: LimitationRegion::Knee,
        severity: Severity::Modify,
        active: true,
        note: Some("only on stairs".into()),
    }];
    let run = simulate(plan.clone(), Story::Progress, 6, &BTreeMap::new());
    check("easy on the knee", &plan, &run);
    let heaviest = |run: &Run| {
        let log = run.log.get("barbell-squat").into_iter().flatten();
        log.flat_map(|one| &one.sets)
            .filter_map(|set| set.load)
            .max()
    };
    assert!(heaviest(&run) <= heaviest(&before));
    let eased = run.planned().filter(|one| one.lighter_load_note.is_some());
    let mut some = false;
    for one in eased {
        some = true;
        if let Prescription::Reps { low, .. } = one.prescription {
            assert!(low >= 10, "{}: from {low}", one.name);
        }
    }
    assert!(some);
}

/// "While you lose fat, holding your strength counts as progress."
#[test]
fn holding_on_while_losing_fat_is_no_stall() {
    let gear = places()[4].1.clone();
    let plan = plan(PlanGoal::Strength, Experience::Intermediate, 3, 45, &gear);
    let swaps = |lose_fat| {
        let body = Body {
            lose_fat,
            ..Body::default()
        };
        let run = simulate_body(plan.clone(), body, Story::Stall, 16, &BTreeMap::new());
        run.changes(ChangeKind::Swap)
    };
    let (losing, usual) = (swaps(true), swaps(false));
    assert!(losing < usual, "{losing} swaps, {usual} without losing fat");
}

#[test]
fn a_changed_answer_is_explained_once() {
    let gear = places()[4].1.clone();
    let plan = plan(PlanGoal::MuscleGrowth, Experience::Beginner, 3, 45, &gear);
    let run = simulate(plan, Story::NewGoal, 10, &BTreeMap::new());
    let said: Vec<(i64, &str)> = run
        .sessions
        .iter()
        .flat_map(|(week, one)| one.changes.iter().map(move |change| (*week, change)))
        .filter(|(_, change)| change.kind == ChangeKind::Setup)
        .map(|(week, change)| (week, change.text.as_str()))
        .collect();
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0].0, 9);
    assert!(said[0].1.contains("Your goal is strength now: 3 to 6 reps"));
}

#[test]
fn a_target_is_in_the_plan_and_worked_towards() {
    let mut plan = kettlebell_plan();
    plan.targets = vec![Target {
        exercise_id: "pushups".into(),
        measure: Some(Measure::Reps { reps: 35 }),
        by: None,
    }];
    let run = simulate(plan.clone(), Story::TooEasy, 16, &BTreeMap::new());
    check("target", &plan, &run);
    let most = run.log["pushups"].iter().flat_map(|one| &one.sets);
    let most = most.map(|set| set.reps).max().unwrap();
    assert!(run.log["pushups"].len() >= 16 && most >= 20, "{most}");
    assert!(
        !run.log["pushups"]
            .iter()
            .any(|one| one.version == Version::Slow)
    );
}

#[test]
fn twenty_minutes_with_one_kettlebell_and_a_bar_cover_the_whole_body() {
    let plan = kettlebell_plan();
    let run = simulate(plan.clone(), Story::Progress, 16, &BTreeMap::new());
    check("kettlebell", &plan, &run);
    for area in BIG {
        let sets = run.weekly(area);
        assert!(sets >= 4.0, "{sets:.1} sets for {area:?}");
    }
    use MovementPattern::*;
    for pattern in [
        Squat,
        Hinge,
        HorizontalPush,
        VerticalPush,
        HorizontalPull,
        VerticalPull,
    ] {
        assert!(run.patterns(&[pattern]) > 0, "{pattern:?}");
    }
    // One leg at a time comes from the one-legged deadlift.
    assert!(
        run.planned()
            .any(|one| one.per_side && one.pattern == Hinge)
    );
    // Still so when the bell got light and the sets long.
    for (week, one) in &run.sessions {
        let has = |any: &[MovementPattern]| one.exercises.iter().any(|e| any.contains(&e.pattern));
        assert!(has(&[Squat, Hinge, Lunge]), "week {week}: no legs");
        assert!(has(&[HorizontalPush, VerticalPush]), "week {week}: no push");
        assert!(has(&[HorizontalPull, VerticalPull]), "week {week}: no pull");
    }
    assert!(
        run.changes(ChangeKind::Gear) > 0,
        "the bell is never outgrown"
    );
    // Nothing logged, so no number is made up.
    let (_, first) = &run.sessions[0];
    assert!(first.exercises.iter().all(|one| one.aim.is_none()));
    assert!(first.exercises.iter().all(|one| one.superset.is_some()));
    assert!(run.versions() >= 3);
}

#[test]
fn progress_gives_harder_work_and_a_stall_gives_a_change() {
    let none = BTreeMap::new();
    for (name, gear) in places() {
        let plan = plan(PlanGoal::MuscleGrowth, Experience::Beginner, 3, 45, &gear);
        let better = simulate(plan.clone(), Story::Progress, 16, &none);
        let work = |done: &Exposure| {
            let set = done.sets.iter().max_by_key(|set| (set.load, set.reps));
            set.map(|set| {
                (
                    done.version != Version::Full,
                    set.load.unwrap_or(0),
                    set.reps,
                )
            })
        };
        let harder = better
            .log
            .values()
            .filter(|log| log.len() >= 6)
            .filter(|log| work(&log[log.len() - 1]) > work(&log[0]))
            .count();
        let all = better.log.values().filter(|log| log.len() >= 6).count();
        assert!(
            harder * 4 >= all * 3,
            "{name}: {harder} of {all} got harder"
        );

        let stalled = simulate(plan, Story::Stall, 16, &none);
        let changes = stalled.changes(ChangeKind::Swap) + stalled.changes(ChangeKind::Harder);
        assert!(changes > 0, "{name}: a stall changed nothing");
    }
}

#[test]
fn missed_sessions_and_breaks_never_add_work() {
    let gear = places()[4].1.clone();
    let plan = plan(
        PlanGoal::MuscleGrowth,
        Experience::Intermediate,
        4,
        60,
        &gear,
    );
    let sets =
        |one: &GeneratedWorkout| -> u32 { one.exercises.iter().map(|e| u32::from(e.sets)).sum() };
    let none = BTreeMap::new();
    let usual = simulate(plan.clone(), Story::Progress, 16, &none);
    let most = usual
        .sessions
        .iter()
        .map(|(_, one)| sets(one))
        .max()
        .unwrap();
    for story in [Story::Missed, Story::Break, Story::Ill] {
        let run = simulate(plan.clone(), story, 16, &none);
        let highest = run.sessions.iter().map(|(_, one)| sets(one)).max().unwrap();
        assert!(
            highest <= most + 2,
            "{story:?}: {highest} sets, usually {most}"
        );
    }
    let back = simulate(plan, Story::Break, 16, &none);
    let at = back
        .sessions
        .iter()
        .position(|(week, _)| *week == 12)
        .unwrap();
    let (before, first) = (&back.sessions[at - 1].1, &back.sessions[at].1);
    assert!(sets(first) < sets(before));
    let change = first
        .changes
        .iter()
        .find(|change| change.kind == ChangeKind::AfterBreak);
    assert!(change.is_some_and(|change| change.text.contains("days ago")));
}

#[test]
fn a_refused_change_stays_refused() {
    let gear = places()[4].1.clone();
    let plan = plan(PlanGoal::MuscleGrowth, Experience::Beginner, 3, 45, &gear);
    let none = BTreeMap::new();
    let run = simulate(plan.clone(), Story::Progress, 8, &none);
    let offered = run
        .sessions
        .iter()
        .flat_map(|(_, one)| &one.changes)
        .find(|change| change.kind == ChangeKind::Heavier)
        .unwrap()
        .clone();
    let refusals = BTreeMap::from([(offered.key.clone(), Decision::Refused)]);
    let run = simulate(plan, Story::Progress, 8, &refusals);
    let id = offered.exercise_id.unwrap();
    let loads: BTreeSet<_> = run.log[&id].iter().map(|done| done.sets[0].load).collect();
    assert_eq!(loads.len(), 1, "{id} stays at its weight: {loads:?}");
    let again = run.sessions.iter().flat_map(|(_, one)| &one.changes);
    assert!(
        again
            .filter(|change| change.key == offered.key)
            .all(|change| !change.applied && change.answered)
    );
}

#[test]
fn an_easier_week_answers_falling_results_and_not_the_calendar() {
    let gear = places()[4].1.clone();
    let plan = plan(PlanGoal::Strength, Experience::Intermediate, 6, 60, &gear);
    let none = BTreeMap::new();
    let easier = |story| {
        let run = simulate(plan.clone(), story, 16, &none);
        let weeks: BTreeSet<i64> = run
            .sessions
            .iter()
            .filter(|(_, one)| one.easier == Some(Easier::Week))
            .map(|(week, _)| *week)
            .collect();
        weeks
    };
    assert_eq!(easier(Story::Progress), BTreeSet::new());
    let weeks = easier(Story::PoorSleep);
    assert!(
        !weeks.is_empty() && weeks.iter().all(|week| (6..=9).contains(week)),
        "{weeks:?}"
    );
}

#[test]
fn what_the_owner_avoids_never_comes_back() {
    let gear = places()[4].1.clone();
    let mut plan = plan(PlanGoal::General, Experience::Intermediate, 3, 60, &gear);
    plan.limitations = vec![Limitation {
        region: LimitationRegion::Knee,
        severity: Severity::AvoidLoading,
        active: true,
        note: None,
    }];
    for id in ["dumbbell-bench-press", "pullups"] {
        plan.exercise_prefs.insert(id.into(), ExercisePref::Exclude);
    }
    for story in [Story::Stall, Story::TooEasy, Story::NewPlace] {
        let run = simulate(plan.clone(), story, 16, &BTreeMap::new());
        check("avoided", &plan, &run);
        for planned in run.planned() {
            let exercise = library().iter().find(|e| e.id == planned.exercise_id);
            assert!(!training::loads_region(
                exercise.unwrap(),
                LimitationRegion::Knee
            ));
        }
    }
}

#[test]
fn what_little_time_gives_is_said_until_it_was_read() {
    let run = |answers| simulate(kettlebell_plan(), Story::Progress, 1, &answers);
    let first = run(BTreeMap::new());
    let notes: Vec<_> = first
        .sessions
        .iter()
        .flat_map(|(_, one)| &one.changes)
        .filter(|change| change.kind == ChangeKind::MoreTime)
        .collect();
    assert_eq!(notes.len(), first.sessions.len());
    let note = notes[0];
    // It's about a whole week, however much of this one is done.
    assert!(notes.iter().all(|one| one.text == note.text), "{notes:?}");
    assert!(!note.applied, "it changes nothing");
    assert!(
        note.text.contains("One more session a week"),
        "{}",
        note.text
    );
    assert!(note.text.contains("10 more minutes"), "{}", note.text);
    let read = run([(note.key.clone(), Decision::Accepted)].into());
    assert_eq!(read.changes(ChangeKind::MoreTime), 0);
}

/// Two pushes and a row would leave the back behind.
#[test]
fn without_a_bar_a_second_row_keeps_pulling_up_with_pushing() {
    use MovementPattern::*;
    for (days, minutes) in [(2, 45), (3, 45), (4, 60)] {
        let plan = plan(
            PlanGoal::MuscleGrowth,
            Experience::Intermediate,
            days,
            minutes,
            &[Eq::Dumbbells],
        );
        let run = simulate(plan, Story::Progress, 4, &BTreeMap::new());
        let push = run.patterns(&[HorizontalPush, VerticalPush]);
        let pull = run.patterns(&[HorizontalPull, VerticalPull]);
        assert!(
            pull * 4 >= push * 3,
            "{days} days: {pull} pull, {push} push"
        );
    }
}

// ---- Reports ----

fn line(one: &GeneratedWorkout) {
    println!(
        "  {} {} · {} of {} min{}",
        one.title,
        ["A", "B", "C"][usize::from(one.variant)],
        one.estimated_minutes,
        one.minutes,
        if one.easier.is_some() {
            " · easier"
        } else {
            ""
        }
    );
    for change in &one.changes {
        println!("    ! {}", change.text);
    }
    for e in &one.exercises {
        let dose = match e.prescription {
            Prescription::Reps { low, high } => format!("{low}-{high}"),
            Prescription::Seconds { low, high } => format!("{low}-{high} s"),
        };
        let aim = e.aim.as_ref().map_or(String::new(), |aim| {
            format!(" aim {:?} {:?}", aim.load_lb, aim.amounts)
        });
        println!(
            "    {}{} {}x{dose}{}{aim} rest {} | {}",
            e.superset.map_or(String::new(), |n| format!("[{n}] ")),
            e.name,
            e.sets,
            if e.per_side { " each side" } else { "" },
            e.rest_sec,
            e.basis
        );
    }
}

/// Example plans, and the same findings as the audit of the plan before:
/// `cargo test -p coach-server --lib plan::simulations::report -- --ignored --nocapture`.
#[test]
#[ignore = "prints a report"]
fn report() {
    let none = BTreeMap::new();
    for reps in [Some(0), Some(5), Some(15), None] {
        let (plan, body) = reps.map_or_else(
            || {
                let body = Body {
                    pull_ups: Some(3.0),
                    ..Body::default()
                };
                (unknown_plan(), body)
            },
            with_pull_ups,
        );
        println!("== 35 and 53 lb, a bar and a mat, 3 x 20 min, pull-ups {reps:?}");
        let run = simulate_body(plan, body, Story::Progress, 16, &none);
        for at in [0, 1, 2, 22, 23, 45, 46, 47] {
            println!(" session {} (week {})", at + 1, run.sessions[at].0);
            line(&run.sessions[at].1);
        }
        let sets: Vec<_> = training::ALL_AREAS
            .into_iter()
            .map(|area| format!("{area:?} {:.1}", run.weekly(area)))
            .collect();
        println!("  weekly sets: {}", sets.join(", "));
    }
    for (name, plan, story, shown) in [
        (
            "kettlebell, 3 x 20 min",
            kettlebell_plan(),
            Story::Progress,
            vec![0, 1, 2, 21, 22, 23, 45, 46, 47],
        ),
        (
            "full gym, 4 x 60 min, five weeks off",
            plan(
                PlanGoal::MuscleGrowth,
                Experience::Intermediate,
                4,
                60,
                &places()[4].1,
            ),
            Story::Break,
            vec![0, 1, 2, 3, 23, 24, 25],
        ),
        (
            "beginner, strength, 3 x 45 min, stalls",
            plan(
                PlanGoal::Strength,
                Experience::Beginner,
                3,
                45,
                &places()[4].1,
            ),
            Story::Stall,
            vec![0, 1, 2, 24, 47],
        ),
        (
            "no gear, 2 x 30 min",
            plan(
                PlanGoal::General,
                Experience::Beginner,
                2,
                30,
                &places()[0].1,
            ),
            Story::Progress,
            vec![0, 1, 31],
        ),
    ] {
        println!("== {name}");
        let run = simulate(plan, story, 16, &none);
        for at in shown {
            println!(" session {} (week {})", at + 1, run.sessions[at].0);
            line(&run.sessions[at].1);
        }
        let sets: Vec<_> = training::ALL_AREAS
            .into_iter()
            .map(|area| format!("{area:?} {:.1}", run.weekly(area)))
            .collect();
        println!(
            "  weekly sets: {}\n  different sessions: {}",
            sets.join(", "),
            run.versions()
        );
    }

    let found: Mutex<BTreeMap<&str, usize>> = Mutex::default();
    let by_gear: Mutex<BTreeMap<(&str, &str, u8), usize>> = Mutex::default();
    let times: Mutex<BTreeMap<(u16, u8), Vec<u16>>> = Mutex::default();
    let look = |goal: PlanGoal, level: Experience| {
        use MovementPattern::*;
        for days in 1..=7 {
            for minutes in [20, 30, 45, 60, 75, 90] {
                for (name, gear) in places() {
                    let plan = plan(goal, level, days, minutes, &gear);
                    let run = simulate(plan, Story::Progress, 4, &BTreeMap::new());
                    let push = run.patterns(&[HorizontalPush, VerticalPush]);
                    let pull = run.patterns(&[HorizontalPull, VerticalPull]);
                    let took: Vec<u16> = run
                        .sessions
                        .iter()
                        .map(|(_, one)| one.estimated_minutes)
                        .collect();
                    let average = took.iter().sum::<u16>() / took.len() as u16;
                    let gear = name != "no gear";
                    let under = |least: f64| BIG.iter().any(|area| run.weekly(*area) < least);
                    let versions = if days > 3 { 2 } else { 1 };
                    let mut found = found.lock().unwrap();
                    for (finding, hit) in [
                        ("one version of each session", run.versions() <= versions),
                        ("pull under 75% of push", pull * 4 < push * 3),
                        ("... with gear", gear && pull * 4 < push * 3),
                        ("a big muscle under 4 sets", under(4.0)),
                        (
                            "... on 2 or more days with gear",
                            gear && days > 1 && under(4.0),
                        ),
                        (
                            "a big muscle over 20 sets",
                            BIG.iter().any(|area| run.weekly(*area) > 20.0),
                        ),
                        ("no overhead press", run.patterns(&[VerticalPush]) == 0),
                        ("no single-leg movement", run.patterns(&[Lunge]) == 0),
                        ("no pulling", pull == 0),
                        ("no hinge", run.patterns(&[Hinge]) == 0),
                        ("over the time", took.iter().any(|took| *took > minutes)),
                        ("under 70% of the time", average * 10 < minutes * 7),
                    ] {
                        *found.entry(finding).or_default() += usize::from(hit);
                        *by_gear
                            .lock()
                            .unwrap()
                            .entry((finding, name, days))
                            .or_default() += usize::from(hit);
                    }
                    times
                        .lock()
                        .unwrap()
                        .entry((minutes, days))
                        .or_default()
                        .extend(took);
                }
            }
        }
    };
    std::thread::scope(|scope| {
        for goal in GOALS {
            for level in LEVELS {
                let look = &look;
                scope.spawn(move || look(goal, level));
            }
        }
    });
    println!("== 2520 profiles, 4 weeks");
    for (finding, count) in found.into_inner().unwrap() {
        println!("  {count:5} {:3}%  {finding}", count * 100 / 2520);
    }
    let mut before = "";
    for ((finding, name, days), count) in by_gear.into_inner().unwrap() {
        if count == 0 {
            continue;
        }
        if finding != before {
            println!("  -- {finding}");
            before = finding;
        }
        println!("     {name}, {days} days: {count} of 72");
    }
    for ((minutes, days), all) in times.into_inner().unwrap() {
        let sum: u32 = all.iter().copied().map(u32::from).sum();
        let average = sum / all.len() as u32;
        println!(
            "  {days} x {minutes} min: average {average}, longest {:?}",
            all.iter().max()
        );
    }
}
