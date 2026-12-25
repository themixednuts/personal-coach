//! Puts today's session together. The steps are in the parent module's documentation.

use std::collections::{BTreeMap, HashMap};

use jiff::Timestamp;

use super::aim::{Change, ChangeKind};
use super::history::{Easier, HABIT_DAYS, History, Version};
use super::pick::{Candidate, Picker};
use super::*;
use crate::plan::Location;

/// Exercises in a session at most, by its length. Fewer done well beat many done once; what
/// fits is up to `budget`.
const MOST_EXERCISES: [(u16, usize); 7] =
    [(90, 9), (75, 8), (60, 7), (45, 6), (30, 5), (20, 4), (0, 3)];

/// The muscles people train on purpose. The others come along.
pub const MAIN_AREAS: [MuscleArea; 11] = [
    MuscleArea::Chest,
    MuscleArea::UpperBack,
    MuscleArea::FrontDeltoids,
    MuscleArea::BackDeltoids,
    MuscleArea::Biceps,
    MuscleArea::Triceps,
    MuscleArea::Quadriceps,
    MuscleArea::Hamstring,
    MuscleArea::Gluteal,
    MuscleArea::Calves,
    MuscleArea::Abs,
];

fn most_exercises(minutes: u16) -> usize {
    MOST_EXERCISES
        .into_iter()
        .find(|(from, _)| *from <= minutes)
        .map_or(3, |(_, most)| most)
}

fn session_order_tier(pattern: MovementPattern) -> u8 {
    match pattern {
        MovementPattern::Accessory => 1,
        MovementPattern::Core => 2,
        _ => 0,
    }
}

/// How many exercises got clearly worse twice in a row, compared with the best before: no more
/// load, and over 15% fewer reps in the best set. The sizes are coaching practice.
fn falling(history: &History) -> usize {
    let best_set = |exposure: &progress::Exposure| {
        let sets = exposure.sets.iter();
        sets.map(|set| (set.load.unwrap_or(0), set.reps)).max()
    };
    let falls = |id: &&str| {
        let log = history.of(id);
        let version = log.last().map_or(Version::Full, |last| last.version);
        let log: Vec<(i32, u16)> = aim::since_break(log, version)
            .iter()
            .filter(|e| !e.easier && history.days_since(e.at) < HABIT_DAYS)
            .filter_map(best_set)
            .collect();
        let Some(at) = log.len().checked_sub(2).filter(|at| *at > 0) else {
            return false;
        };
        let (load, reps) = log[..at].iter().max().copied().unwrap_or_default();
        log[at..]
            .iter()
            .all(|now| now.0 <= load && u32::from(now.1) * 100 < u32::from(reps) * 85)
    };
    history.ids().filter(falls).count()
}

/// Whether today is lighter, and the change that says so. An easier week starts when two
/// exercises are falling, lasts 7 days, and doesn't start again for four weeks.
fn easier(history: &History, asked: bool) -> (Option<Easier>, Option<Change>) {
    if asked {
        return (Some(Easier::Today), None);
    }
    let started = history
        .sessions()
        .iter()
        .filter(|session| session.easier == Some(Easier::Week))
        .map(|session| history.days_since(session.at))
        .filter(|days| *days < 7 + HABIT_DAYS)
        .max();
    let worse = falling(history);
    let text = match started {
        Some(days) if days < 7 => "Easier week: fewer sets until 7 days have passed.".to_owned(),
        None if worse >= 2 => format!(
            "Easier week: {worse} exercises got worse two sessions in a row, so fewer sets for 7 days."
        ),
        _ => return (None, None),
    };
    let key = format!("easier:{}", history.now.as_second() / 86_400 / HABIT_DAYS);
    let refused = history.refused(&key);
    let change = Change {
        key,
        kind: ChangeKind::EasierWeek,
        exercise_id: None,
        text,
        refused,
    };
    ((!refused).then_some(Easier::Week), Some(change))
}

/// A lighter session after a break, until the owner says no.
fn after_break(history: &History) -> Option<Change> {
    let gone = history.break_days()?;
    let key = history.break_key();
    Some(Change {
        refused: history.refused(&key),
        key,
        kind: ChangeKind::AfterBreak,
        exercise_id: None,
        text: format!(
            "You last trained {gone} days ago, so today is lighter. What you missed isn't added."
        ),
    })
}

/// The days to plan for: fewer than chosen when fewer were trained lately.
fn days_used(plan: &TrainingPlan, history: &History) -> (u8, Option<Change>) {
    let Some(chosen) = plan.days_per_week else {
        return (3, None);
    };
    let Some(trained) = history.days_a_week().filter(|days| *days < chosen) else {
        return (chosen, None);
    };
    let key = format!("days:{chosen}:{trained}");
    let refused = history.refused(&key);
    let often = match trained {
        1 => "once".to_owned(),
        times => format!("{times} times"),
    };
    let change = Change {
        key,
        kind: ChangeKind::FewerDays,
        exercise_id: None,
        text: format!(
            "You trained about {often} a week in the last 4 weeks, so sessions are planned for that instead of {chosen}."
        ),
        refused,
    };
    (if refused { chosen } else { trained }, Some(change))
}

/// One note for everything today that a heavier weight would help, named by the heaviest one
/// there is, so it comes back only when that changes.
fn heavier_gear(
    outgrown: &[PlannedExercise],
    index: &HashMap<&str, &Exercise>,
    context: &SessionContext,
    history: &History,
) -> Option<Change> {
    let heaviest = |one: &PlannedExercise| {
        let sets = history.of(&one.exercise_id).last()?.sets.iter();
        sets.filter_map(|set| set.load).max()
    };
    let load = outgrown.iter().filter_map(heaviest).max()?;
    let bells = outgrown.iter().all(|one| {
        let exercise = index.get(one.exercise_id.as_str());
        exercise.is_some_and(|exercise| exercise.equipment.contains(&ExerciseEquipment::Kettlebell))
    });
    let key = format!(
        "gear:{}:{load}",
        if bells { "kettlebell" } else { "weight" }
    );
    let names: Vec<&str> = outgrown.iter().map(|one| one.name.as_str()).collect();
    Some(Change {
        refused: history.refused(&key),
        key,
        kind: ChangeKind::Gear,
        exercise_id: None,
        text: format!(
            "A {} over {} would help now: {} can't get much harder without one.",
            if bells { "kettlebell" } else { "weight" },
            aim::load_text(load, context.units),
            names.join(" and ")
        ),
    })
}

fn suggestion(signals: Signals, day_type: DayType) -> Option<String> {
    if let Some(nights) = signals.short_nights.filter(|nights| *nights >= 3) {
        return Some(format!(
            "You slept under your usual for {nights} nights. Do one set less?"
        ));
    }
    let legs = matches!(day_type, DayType::FullBody | DayType::Lower | DayType::Legs);
    let minutes = signals
        .leg_cardio_minutes
        .filter(|minutes| legs && *minutes >= 60)?;
    Some(format!(
        "You did {minutes} minutes of cardio yesterday. Go easier on your legs?"
    ))
}

fn gaps(candidates: &[Candidate]) -> Vec<Gap> {
    let staples = || candidates.iter().filter(|c| c.staple_or_preferred());
    MAIN_AREAS
        .into_iter()
        .filter(|area| !staples().any(|c| c.exercise.primary_areas.contains(area)))
        .map(|area| Gap {
            area,
            helped_by: staples()
                .filter(|c| c.exercise.secondary_areas.contains(&area))
                .min_by_key(|c| c.rank)
                .map(|c| c.exercise.name.clone()),
        })
        .collect()
}

/// What the plan says about the place's weights.
fn facts(location: &Location) -> Facts {
    let tenths = |unit: Units, weight: f64| (unit.to_lb(weight) * 10.0).round() as i32;
    let sizes = &location.sizes;
    let mut dumbbells: Vec<i32> = sizes
        .dumbbells
        .iter()
        .map(|piece| tenths(piece.unit, piece.weight))
        .collect();
    if let Some(range) = &sizes.dumbbell_range {
        let steps = ((range.max - range.min) / range.step)
            .floor()
            .clamp(0.0, 500.0) as i32;
        dumbbells
            .extend((0..=steps).map(|n| tenths(range.unit, range.min + f64::from(n) * range.step)));
    }
    dumbbells.sort_unstable();
    dumbbells.dedup();
    Facts {
        dumbbells,
        ..Facts::default()
    }
}

pub fn generate(
    plan: &TrainingPlan,
    library: &[Exercise],
    history: &History,
    today: &Today,
) -> Result<GeneratedWorkout, Unavailable> {
    let (location, location_source) = match today.location {
        Some(id) => (
            plan.location(id).ok_or(Unavailable::UnknownLocation)?,
            Source::Request,
        ),
        None => (
            plan.default_location().ok_or(Unavailable::NoLocation)?,
            Source::Plan,
        ),
    };
    let (minutes, minutes_source) = match (today.minutes, plan.session_minutes) {
        (Some(minutes), _) if SESSION_MINUTES.contains(&minutes) => (minutes, Source::Request),
        (Some(_), _) => return Err(Unavailable::InvalidMinutes),
        (None, Some(minutes)) => (minutes, Source::Plan),
        (None, None) => (DEFAULT_SESSION_MINUTES, Source::Default),
    };
    let experience = plan.experience.unwrap_or(Experience::Beginner);
    let active: Vec<Limitation> = plan
        .limitations
        .iter()
        .filter(|limitation| limitation.active)
        .cloned()
        .collect();
    let context = SessionContext {
        goal: plan.goal,
        experience,
        default_rest_sec: plan.default_rest_sec,
        limitations: active.clone(),
        equipment: location.equipment.clone(),
        zone: None,
        facts: facts(location),
        units: plan.units,
    };
    let index: HashMap<&str, &Exercise> = library
        .iter()
        .map(|exercise| (exercise.id.as_str(), exercise))
        .collect();

    let mut excluded: BTreeMap<(ExclusionReason, Option<LimitationRegion>), usize> =
        BTreeMap::new();
    let mut candidates = Vec::new();
    for exercise in library {
        let avoided = active.iter().find(|limitation| {
            limitation.severity == Severity::AvoidLoading
                && loads_region(exercise, limitation.region)
        });
        let preference = plan.exercise_prefs.get(&exercise.id);
        let preferred = preference == Some(&ExercisePref::Prefer);
        let reason = if !WORKING_CATEGORIES.contains(&exercise.category) {
            Some((ExclusionReason::NotWorkingSets, None))
        } else if exercise.primary_areas.is_empty() {
            Some((ExclusionReason::NoBodyMapArea, None))
        } else if !context.has_equipment(exercise)
            || (!preferred
                && needs_two_kettlebells(exercise)
                && !context.facts.has_kettlebell_pair())
        {
            Some((ExclusionReason::Equipment, None))
        } else if preference == Some(&ExercisePref::Exclude) {
            Some((ExclusionReason::ExcludedByYou, None))
        } else if let Some(limitation) = avoided {
            Some((ExclusionReason::Limitation, Some(limitation.region)))
        } else if !preferred && needs_partner_or_special_setup(exercise) {
            Some((ExclusionReason::SpecialSetup, None))
        } else if !allowed_levels(experience).contains(&exercise.level) {
            Some((ExclusionReason::Experience, None))
        } else {
            None
        };
        match reason {
            Some(key) => *excluded.entry(key).or_default() += 1,
            None => candidates.push(Candidate::new(exercise, preferred, history)),
        }
    }
    // Library order never affects ties.
    candidates.sort_by(|a, b| a.exercise.id.cmp(&b.exercise.id));

    let (days, fewer_days) = days_used(plan, history);
    let logged: Vec<&Exercise> = history
        .ids()
        .filter_map(|id| index.get(id).copied())
        .collect();
    let fits = |exercise: &Exercise, day_type: DayType| {
        let mut areas = exercise.primary_areas.iter();
        areas.all(|area| day_type.areas().contains(area))
    };
    let split = split_for(plan.split_mode, Some(days));
    let day_types: Vec<DayTypeLoad> = split
        .day_types()
        .iter()
        .map(|&day_type| {
            let of_day = logged.iter().filter(|exercise| {
                let mut areas = exercise.primary_areas.iter();
                areas.any(|area| day_type.areas().contains(area))
            });
            let sets = |exercise: &&Exercise| history.sets_within(&exercise.id, WINDOW_DAYS);
            DayTypeLoad {
                day_type,
                sets_in_window: of_day.clone().map(sets).sum(),
                last_trained: of_day
                    .filter_map(|exercise| history.last_performed(&exercise.id))
                    .max(),
                candidates: candidates
                    .iter()
                    .filter(|candidate| fits(candidate.exercise, day_type))
                    .count(),
            }
        })
        .collect();
    let (day_type, day_type_source) = match (today.focus, plan.focus) {
        (Some(focus), _) => (focus, Source::Request),
        (None, Some(focus)) => (focus, Source::Plan),
        (None, None) => {
            // A day the place has nothing for is passed over.
            let next = day_types
                .iter()
                .enumerate()
                .min_by_key(|(order, load)| (load.candidates == 0, load.last_trained, *order));
            (
                next.map_or(split.day_types()[0], |(_, load)| load.day_type),
                Source::Split,
            )
        }
    };

    // How often a week `count` of the split's days come round, and which of today's kind of
    // session is next.
    let kinds = split.day_types();
    let a_week = |count: usize| (usize::from(days) * count).div_ceil(kinds.len()).max(1);
    let in_turn = day_type.slots().len().min(a_week(1).max(2));
    let same_day = || {
        let sessions = history.sessions().iter().rev();
        sessions.filter(|session| session.day_type == day_type)
    };
    let variant = same_day()
        .next()
        .map_or(0, |last| (usize::from(last.variant) + 1) % in_turn);
    let picker = Picker {
        candidates: candidates
            .iter()
            .filter(|candidate| fits(candidate.exercise, day_type))
            .collect(),
        context: &context,
        history,
        before: same_day()
            .filter(|session| usize::from(session.variant) == variant)
            .take(3)
            .map(|session| session.exercises.as_slice())
            .collect(),
    };
    let most = most_exercises(minutes);
    let picks = picker.pick(day_type.slots()[variant], most);

    // Every muscle's share of the week, handed out in order of importance.
    let band = volume::band(plan.goal, experience);
    let mut open: Vec<(MuscleArea, u32)> = ALL_AREAS
        .into_iter()
        .map(|area| {
            let stalled = logged.iter().any(|exercise| {
                exercise.primary_areas.contains(&area)
                    && history.sets_within(&exercise.id, HABIT_DAYS) > 0
                    && aim::is_stalled(history, &exercise.id)
            });
            let with = kinds.iter().filter(|day| day.areas().contains(&area));
            let sessions = u32::try_from(a_week(with.count())).unwrap_or(1);
            let open = volume::open_today(history, &index, area, band, stalled, sessions);
            (area, open)
        })
        .collect();
    let most_sets = if experience == Experience::Beginner || minutes <= 45 {
        3
    } else {
        4
    };
    let mut planned = Vec::new();
    let mut options = Vec::new();
    for pick in picks {
        let exercise = pick.candidate.exercise;
        let most_sets = if pick.candidate.pattern.is_primary() {
            most_sets
        } else {
            3
        };
        let mut one = context.plan_with_sets(exercise, most_sets);
        let change = aim::aim(&mut one, exercise, &context, history, pick.slow);
        let amounts = one.aim.as_ref().map(|aim| aim.amounts.as_slice());
        let amount = amounts.and_then(|amounts| amounts.iter().max().copied());
        options.push(budget::Candidate {
            work: match one.prescription {
                Prescription::Reps { high, .. } => {
                    let reps = amount.unwrap_or(high.into());
                    if one.version == Version::Full {
                        budget::Work::Reps(reps)
                    } else {
                        budget::Work::SlowReps(reps)
                    }
                }
                Prescription::Seconds { low, .. } => budget::Work::Seconds(amount.unwrap_or(low)),
            },
            one_sided: one.per_side,
            rest_sec: one.rest_sec,
            most_sets,
            main: pick.candidate.pattern.is_primary(),
            primary: exercise.primary_areas.clone(),
            secondary: exercise.secondary_areas.clone(),
        });
        planned.push((one, change.or(pick.change)));
    }
    let mut session = budget::fit(&options, minutes, plan.include_warmup, most, &mut open);
    if session.is_empty() {
        // Every muscle has had enough this week, and the owner wants to train anyway.
        let mut a_little = ALL_AREAS.map(|area| (area, 4));
        session = budget::fit(&options, minutes, plan.include_warmup, 3, &mut a_little);
    }
    if minutes > budget::PAIR_UP_TO_MINUTES {
        session.sort_by_key(|one| session_order_tier(planned[one.option].0.pattern));
    }

    let (easier, easier_week) = easier(history, today.easier);
    let back = after_break(history);
    let shorter = back.as_ref().is_some_and(|change| !change.refused);
    for one in &mut session {
        if easier.is_some() {
            // About 40% fewer, at the same weight. The size is coaching practice.
            one.sets = (one.sets * 3).div_ceil(5).max(1);
        } else if shorter && one.sets > 2 {
            one.sets -= 1;
        }
    }

    let warm_up = if plan.include_warmup {
        budget::warm_up_sec(minutes)
    } else {
        0
    };
    let seconds = budget::seconds(&options, &session) + warm_up;
    let mut changes: Vec<Change> = [fewer_days, back, easier_week]
        .into_iter()
        .flatten()
        .collect();
    let mut exercises = Vec::new();
    let mut outgrown = Vec::new();
    for fitted in &session {
        let (one, change) = &planned[fitted.option];
        let mut one = one.clone();
        one.sets = fitted.sets;
        one.superset = fitted.pair;
        if fitted.pair.is_some() && plan.default_rest_sec.is_none() {
            // The other movement is most of the rest.
            let of_pair = session.iter().filter(|other| other.pair == fitted.pair);
            let longest = of_pair.map(|other| options[other.option].rest_sec).max();
            one.rest_sec = longest.unwrap_or(one.rest_sec) / 2;
        }
        if let Some(aim) = &mut one.aim {
            aim.amounts.truncate(usize::from(fitted.sets));
        }
        match change {
            Some(change) if change.kind == ChangeKind::Gear => outgrown.push(one.clone()),
            change => changes.extend(change.clone()),
        }
        exercises.push(one);
    }
    changes.extend(heavier_gear(&outgrown, &index, &context, history));

    let area_sets = ALL_AREAS
        .iter()
        .map(|&area| AreaSets {
            area,
            sets: logged
                .iter()
                .filter(|exercise| exercise.primary_areas.contains(&area))
                .map(|exercise| history.sets_within(&exercise.id, WINDOW_DAYS))
                .sum(),
        })
        .collect();

    Ok(GeneratedWorkout {
        title: format!("{} · {}", day_type.label(), location.name),
        day_type,
        location_id: location.id.clone(),
        location_name: location.name.clone(),
        minutes,
        include_warmup: plan.include_warmup,
        estimated_minutes: u16::try_from(seconds.div_ceil(60)).unwrap_or(u16::MAX),
        variant: u8::try_from(variant).unwrap_or(0),
        suggestion: suggestion(today.signals, day_type).filter(|_| easier.is_none()),
        easier,
        exercises,
        changes,
        gaps: gaps(&candidates),
        rationale: Rationale {
            policy: POLICY,
            evidence: &EVIDENCE,
            inputs: Inputs {
                goal: plan.goal,
                experience: plan.experience,
                experience_used: experience,
                days_per_week: plan.days_per_week,
                days_used: days,
                split_mode: plan.split_mode,
                location_source,
                minutes_source,
                window_days: WINDOW_DAYS,
                active_limitations: active,
            },
            split,
            day_type_source,
            day_types,
            area_sets,
            candidates: candidates.len(),
            excluded: excluded
                .into_iter()
                .map(|((reason, region), count)| Exclusion {
                    reason,
                    region,
                    count,
                })
                .collect(),
            goal_rule: goal_rule(plan.goal),
            rest_source: if plan.default_rest_sec.is_some() {
                Source::Plan
            } else {
                Source::Goal
            },
        },
        context,
    })
}

impl History {
    /// Names coming back after the last session, for the owner's answer.
    pub(super) fn break_key(&self) -> String {
        let last = self.last().map_or(0, Timestamp::as_second);
        format!("break:{}", last / 86_400)
    }
}
