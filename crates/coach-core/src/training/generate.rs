//! Puts today's session together. The steps are in the parent module's documentation.

use std::collections::{BTreeMap, HashMap};

use jiff::Timestamp;

use super::aim::{Change, ChangeKind};
use super::history::{Easier, HABIT_DAYS, History, Version};
use super::pace::Pace;
use super::pick::{Candidate, Picker};
use super::*;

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

/// The muscles the big movements are for, which every week should cover.
const BIG_AREAS: [MuscleArea; 6] = [
    MuscleArea::Chest,
    MuscleArea::UpperBack,
    MuscleArea::FrontDeltoids,
    MuscleArea::Quadriceps,
    MuscleArea::Hamstring,
    MuscleArea::Gluteal,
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

/// How many exercises got clearly worse twice in a row: over 15% fewer reps in the best set than
/// before with at least as much weight. The sizes are coaching practice.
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
        let (before, lately) = log.split_at(at);
        lately.iter().all(|(load, reps)| {
            let as_heavy = before.iter().filter(|(before, _)| before >= load);
            let best = as_heavy.map(|(_, reps)| u32::from(*reps)).max();
            best.is_some_and(|best| u32::from(*reps) * 100 < best * 85)
        })
    };
    history.ids().filter(falls).count()
}

/// An easier week starts when two exercises are falling, lasts 7 days, and doesn't start again
/// for four weeks.
fn easier_week(history: &History) -> Option<Change> {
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
        _ => return None,
    };
    let key = format!("easier:{}", history.now.as_second() / 86_400 / HABIT_DAYS);
    Some(Change::new(
        history,
        key,
        ChangeKind::EasierWeek,
        None,
        text,
    ))
}

/// A lighter session after a break, until the owner says no.
fn after_break(history: &History) -> Option<Change> {
    let gone = history.break_days()?;
    let text = format!(
        "You last trained {gone} days ago, so today is lighter. What you missed isn't added."
    );
    Some(Change::new(
        history,
        history.break_key(),
        ChangeKind::AfterBreak,
        None,
        text,
    ))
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
    let often = match trained {
        1 => "once".to_owned(),
        times => format!("{times} times"),
    };
    let text = format!(
        "You trained about {often} a week in the last 4 weeks, so sessions are planned for that instead of {chosen}."
    );
    let change = Change::new(history, key, ChangeKind::FewerDays, None, text);
    (if change.applied { trained } else { chosen }, Some(change))
}

/// Less in a session when the last ones took longer than planned. After a no the plan counts as
/// before, and the owner rests shorter or trains longer.
fn slower(history: &History, minutes: u16) -> Option<(Pace, Change)> {
    let pace = Pace::of(history)?.slower()?;
    let text = format!(
        "Your last {} workouts took about {} as long as planned, so this one has less in it to end in {minutes} minutes. With shorter rests more fits.",
        pace.workouts,
        pace.text()
    );
    // An answer holds until it is slower by another quarter.
    let key = format!("pace:{}", pace.percent / 25);
    let change = Change::new(history, key, ChangeKind::Pace, None, text);
    Some((pace, change))
}

/// One note for everything today that a heavier weight would help, named by the heaviest one
/// there is, so it comes back only when that changes. Another for what a vest would help.
fn heavier_gear(
    light: &[PlannedExercise],
    index: &HashMap<&str, &Exercise>,
    context: &SessionContext,
    history: &History,
) -> Vec<Change> {
    let needs = |one: &&PlannedExercise, item| {
        let exercise = index.get(one.exercise_id.as_str());
        exercise.is_some_and(|exercise| exercise.equipment.contains(&item))
    };
    let names = |all: &[&PlannedExercise]| {
        let mut names: Vec<_> = all.iter().map(|one| one.name.as_str()).collect();
        let rest = format!("{} more", names.len().saturating_sub(2));
        if names.len() > 3 {
            names.truncate(2);
            names.push(&rest);
        }
        list(&names)
    };
    let which = |takes: fn(&Exercise) -> bool| -> Vec<&PlannedExercise> {
        let all = light.iter();
        all.filter(|one| {
            index
                .get(one.exercise_id.as_str())
                .is_some_and(|it| takes(it))
        })
        .collect()
    };
    let (own_weight, loaded) = (which(gear::takes_a_vest), which(super::takes_weight));
    let rule = super::goal_rule(context.goal);
    let mut notes = Vec::new();
    let heaviest = |one: &&PlannedExercise| {
        let sets = history.of(&one.exercise_id).last()?.sets.iter();
        sets.filter_map(|set| set.load).max()
    };
    if let Some(load) = loaded.iter().filter_map(heaviest).max() {
        let bells = loaded
            .iter()
            .all(|one| needs(one, ExerciseEquipment::Kettlebell));
        let what = if bells { "kettlebell" } else { "weight" };
        // One that is far too heavy leaves a gap to fill.
        let next = loaded.iter().filter_map(|one| {
            let exercise = index.get(one.exercise_id.as_str())?;
            aim::next_weight(exercise, context, history, load)
        });
        let from = aim::load_text(load, context.units);
        let which = match next.min() {
            Some(next) => format!("between {from} and {}", aim::load_text(next, context.units)),
            None => format!("over {from}"),
        };
        notes.push((
            format!("gear:{what}:{load}"),
            format!(
                "A {what} {which} would help now: {} got light for your goal. Look for one you can lift {} to {} times.",
                names(&loaded),
                rule.reps_low,
                rule.reps_high
            ),
        ));
    }
    if !own_weight.is_empty() && !context.equipment.contains(&ExerciseEquipment::WeightedVest) {
        let text = format!(
            "A weighted vest, or a backpack with books, would help now: {} got light for your goal. Weigh it and add it to your gear as a vest.",
            names(&own_weight)
        );
        notes.push(("gear:vest".to_owned(), text));
    }
    let notes = notes
        .into_iter()
        .map(|(key, text)| Change::new(history, key, ChangeKind::Gear, None, text));
    notes.filter(|note| !note.answered).collect()
}

/// An exercise to leave out for now, unless the owner says no.
fn too_heavy(exercise: &Exercise, context: &SessionContext, history: &History) -> Option<Change> {
    let load = aim::too_heavy(exercise, context, history)?;
    let text = format!(
        "{} is out for now: {} was too heavy for full sets, and nothing lighter is known here.",
        exercise.name,
        aim::load_text(load, context.units)
    );
    let key = format!("heavy:{}:{load}", exercise.id);
    let id = Some(exercise.id.as_str());
    Some(Change::new(history, key, ChangeKind::Swap, id, text))
}

/// Asks about a chair where nobody did and push-ups need one, once.
fn chair(
    exercises: &[PlannedExercise],
    context: &SessionContext,
    history: &History,
) -> Option<Change> {
    let said = context.chair_to_ask_about(history)?;
    exercises
        .iter()
        .find(|one| ability::movement(&one.exercise_id) == Some(AbilityMove::PushUps))?;
    let how = if said.version() == Some("incline-push-up") {
        "Hands raised on one make push-ups light enough for full sets"
    } else {
        "Feet raised on one make push-ups hard again"
    };
    let place = context.place.as_deref().unwrap_or_default();
    let text = format!(
        "Is there a sturdy chair or a bench here? {how}. If there is, add it to your gear."
    );
    let note = Change::new(
        history,
        format!("gear:chair:{place}"),
        ChangeKind::Gear,
        None,
        text,
    );
    (!note.answered).then_some(note)
}

/// "a, b and c".
fn list(names: &[&str]) -> String {
    match names {
        [before @ .., last] if !before.is_empty() => format!("{} and {last}", before.join(", ")),
        _ => names.concat(),
    }
}

/// The question whether to do less today. A no holds for that run of short nights, or that day.
fn less_today(signals: Signals, day_type: DayType, history: &History) -> Option<Change> {
    let hours = |minutes: u32| format!("{} h {} min", minutes / 60, minutes % 60);
    let legs = matches!(day_type, DayType::FullBody | DayType::Lower | DayType::Legs);
    let (key, text) = if let Some(sleep) = signals.short_sleep {
        let nights = match sleep.nights {
            1 => "last night".to_owned(),
            nights => format!("the last {nights} nights"),
        };
        (
            format!("sleep:{}", sleep.since),
            format!(
                "You slept about {} {nights}; {} is usual for you. Do one set less of everything?",
                hours(sleep.average_min),
                hours(sleep.usual_min)
            ),
        )
    } else if let Some(cardio) = signals.leg_cardio.filter(|_| legs) {
        (
            format!("cardio:{}", cardio.day),
            format!(
                "Your legs did {} minutes of cardio since yesterday. Do one set less of everything?",
                cardio.minutes
            ),
        )
    } else {
        let active = signals.active_day.filter(|_| legs)?;
        (
            format!("active:{}", active.day),
            format!(
                "Apple Health counted {} active minutes {}; {} is usual for you. If that was in your legs, do one set less of everything?",
                active.minutes,
                if active.today { "today" } else { "yesterday" },
                active.usual_min
            ),
        )
    };
    let question = Change::new(history, key, ChangeKind::LessToday, None, text);
    (question.applied || !question.answered).then_some(question)
}

/// Sets a week that each big muscle of one kind of day gets, if its sessions are these.
fn sets_a_week(sessions: &[GeneratedWorkout], index: &HashMap<&str, &Exercise>) -> f64 {
    let Some(first) = sessions.first() else {
        return 0.0;
    };
    let kinds = first.rationale.split.day_types();
    let days = f64::from(first.rationale.inputs.days_used);
    let areas = first.day_type.areas();
    let big = BIG_AREAS.iter().filter(|area| areas.contains(area));
    let sets: Vec<f64> = big
        .map(|area| {
            let exercises = sessions.iter().flat_map(|one| &one.exercises);
            let halves: u32 = exercises
                .filter_map(|one| Some((index.get(one.exercise_id.as_str())?, one.sets)))
                .map(|(exercise, sets)| volume::halves(exercise, *area) * u32::from(sets))
                .sum();
            let times = kinds.iter().filter(|day| day.areas().contains(area));
            let a_week = days * times.count() as f64 / kinds.len() as f64;
            f64::from(halves) / 2.0 / sessions.len() as f64 * a_week
        })
        .collect();
    sets.iter().sum::<f64>() / sets.len().max(1) as f64
}

/// What little time gives, and what more would. Said until the owner has read it. `all` plans
/// every session of today's kind at a length.
fn more_time(
    plan: &TrainingPlan,
    today: &GeneratedWorkout,
    all: impl Fn(u16) -> Vec<GeneratedWorkout>,
    index: &HashMap<&str, &Exercise>,
    history: &History,
) -> Option<Change> {
    /// More sets a week than this add little (`volume`).
    const PLENTY: f64 = 8.0;
    let builds = match plan.goal {
        PlanGoal::MuscleGrowth => "build muscle",
        PlanGoal::Strength => "get stronger",
        PlanGoal::General | PlanGoal::Endurance => return None,
    };
    let (days, minutes) = (plan.days_per_week?, plan.session_minutes?);
    let key = format!("time:{days}:{minutes}");
    if days != today.rationale.inputs.days_used
        || minutes != today.minutes
        || today.easier.is_some()
        || history.decision(&key).is_some()
    {
        return None;
    }
    let now = sets_a_week(&all(minutes), index);
    if now >= PLENTY {
        return None;
    }
    let mut more = Vec::new();
    if days < 7 {
        let with = now * f64::from(days + 1) / f64::from(days);
        more.push(("One more session a week", with.round()));
    }
    let longer = sets_a_week(&all(minutes + 10), index);
    more.push(("10 more minutes each time", longer.round()));
    let more: Vec<String> = more
        .into_iter()
        .filter(|(_, sets)| *sets > now.round())
        .map(|(what, sets)| format!(" {what} makes it about {sets}."))
        .collect();
    let text = format!(
        "{days} × {minutes} minutes gives each big muscle about {} hard sets a week. {}{}",
        now.round(),
        if now.round() >= 4.0 {
            format!("That's enough to {builds}; around 10 is a little faster.")
        } else {
            format!("That's a start; from about 4 you {builds} more steadily.")
        },
        more.concat()
    );
    Some(Change::new(history, key, ChangeKind::MoreTime, None, text))
}

/// Muscles nothing here trains by itself, and what would.
fn gaps(
    candidates: &[Candidate],
    index: &HashMap<&str, &Exercise>,
    context: &SessionContext,
) -> Vec<Gap> {
    /// What people buy for a home, the cheapest first.
    const FOR_A_HOME: [ExerciseEquipment; 4] = [
        ExerciseEquipment::Bands,
        ExerciseEquipment::PullUpBar,
        ExerciseEquipment::Kettlebell,
        ExerciseEquipment::Dumbbells,
    ];
    let staples = || candidates.iter().filter(|c| c.staple_or_preferred());
    let is_missing =
        |area: &MuscleArea| !staples().any(|c| c.exercise.primary_areas.contains(area));
    let missing: Vec<MuscleArea> = MAIN_AREAS.into_iter().filter(is_missing).collect();
    let filled_by = |item: ExerciseEquipment| {
        let mut with = context.clone();
        with.equipment.insert(item);
        let hurts = |exercise: &Exercise| {
            context.limitations.iter().any(|limit| {
                limit.severity == Severity::AvoidLoading && loads_region(exercise, limit.region)
            })
        };
        let known = super::staples().iter();
        let added: Vec<&Exercise> = known
            .filter_map(|staple| index.get(staple.exercise_id).copied())
            .filter(|one| with.has_equipment(one) && !hurts(one))
            .filter(|one| allowed_levels(context.experience).contains(&one.level))
            .collect();
        let has = |area: &MuscleArea| added.iter().any(|one| one.primary_areas.contains(area));
        missing.iter().copied().filter(has).collect::<Vec<_>>()
    };
    // The last of the best wins a tie, so the cheapest goes last.
    let most = FOR_A_HOME.into_iter().rev();
    let most = most.map(|item| (gear::gear_name(item), filled_by(item)));
    // The big movements train the small muscles along, so those alone are no reason for gear.
    let most = most.filter(|(_, areas)| areas.iter().any(|area| BIG_AREAS.contains(area)));
    let most = most.max_by_key(|(_, areas)| areas.len());
    let gap = |area: &MuscleArea| Gap {
        area: *area,
        helped_by: staples()
            .filter(|c| c.exercise.secondary_areas.contains(area))
            .min_by_key(|c| c.rank)
            .map(|c| c.exercise.name.clone()),
        added_by: (most.as_ref())
            .filter(|(_, areas)| areas.contains(area))
            .map(|(name, _)| *name),
    };
    missing.iter().map(gap).collect()
}

pub fn generate(
    plan: &TrainingPlan,
    library: &[Exercise],
    history: &History,
    today: &Today,
) -> Result<GeneratedWorkout, Unavailable> {
    let index: HashMap<&str, &Exercise> = library
        .iter()
        .map(|exercise| (exercise.id.as_str(), exercise))
        .collect();
    let counted = Pace {
        percent: 100,
        workouts: 0,
    };
    let minutes = (today.minutes.or(plan.session_minutes)).unwrap_or(DEFAULT_SESSION_MINUTES);
    let slower = slower(history, minutes);
    let pace = slower.as_ref().filter(|(_, change)| change.applied);
    let pace = pace.map_or(counted, |(pace, _)| *pace);
    let mut workout = session(plan, library, &index, history, today, pace, None)?;
    if let Some((slow, change)) = slower {
        // Only said when it leaves something out: a short session may fit at any pace.
        let other = if change.applied { counted } else { slow };
        let other = session(plan, library, &index, history, today, other, None)?;
        let sets = |one: &GeneratedWorkout| -> u32 {
            one.exercises.iter().map(|one| u32::from(one.sets)).sum()
        };
        if sets(&other) != sets(&workout) {
            workout.changes.push(change);
        }
    }
    // What a whole week gives, however much of this one is done.
    let fresh = History::new(library, history.now, [], Vec::new(), BTreeMap::new());
    let all = |minutes| {
        let today = Today {
            minutes: Some(minutes),
            ..*today
        };
        (0..workout.day_type.slots().len())
            .filter_map(|nth| session(plan, library, &index, &fresh, &today, pace, Some(nth)).ok())
            .collect()
    };
    if let Some(note) = more_time(plan, &workout, all, &index, history) {
        workout.changes.push(note);
    }
    Ok(workout)
}

/// `nth` asks for one of the day type's sessions instead of the next in turn.
fn session(
    plan: &TrainingPlan,
    library: &[Exercise],
    index: &HashMap<&str, &Exercise>,
    history: &History,
    today: &Today,
    pace: Pace,
    nth: Option<usize>,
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
    let context = SessionContext::new(plan, location, today.lose_fat);
    let experience = context.experience;
    let active = &context.limitations;

    let mut excluded: BTreeMap<(ExclusionReason, Option<LimitationRegion>), usize> =
        BTreeMap::new();
    let mut candidates = Vec::new();
    let mut left_out = Vec::new();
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
            || (!preferred && !gear::has_pair(exercise, &context.sizes))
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
        } else if !preferred
            && context.target(&exercise.id).is_none()
            && let Some(note) = too_heavy(exercise, &context, history)
            && note.applied
        {
            left_out.push(note);
            Some((ExclusionReason::TooHeavy, None))
        } else {
            None
        };
        match reason {
            Some(key) => *excluded.entry(key).or_default() += 1,
            None => {
                // A target comes first for its movement, like what the owner prefers.
                let wanted = preferred || context.target(&exercise.id).is_some();
                candidates.push(Candidate::new(exercise, wanted, history));
            }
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
    let next = same_day().next();
    let variant =
        nth.unwrap_or_else(|| next.map_or(0, |last| (usize::from(last.variant) + 1) % in_turn));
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
    let weekly_minutes = u16::from(days) * minutes;
    let band = volume::band(plan.goal, experience, weekly_minutes);
    let mut open: Vec<(MuscleArea, u32)> = ALL_AREAS
        .into_iter()
        .map(|area| {
            let stalled = logged.iter().any(|exercise| {
                exercise.primary_areas.contains(&area)
                    && history.sets_within(&exercise.id, HABIT_DAYS) > 0
                    && aim::is_stalled(history, exercise, &context)
            });
            let with = kinds.iter().filter(|day| day.areas().contains(&area));
            let sessions = u32::try_from(a_week(with.count())).unwrap_or(1);
            let open = volume::open_today(history, index, area, band, stalled, sessions);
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
        let change = aim::aim(&mut one, exercise, &context, history, pick.version);
        let amounts = one.aim.as_ref().map(|aim| aim.amounts.as_slice());
        let amount = amounts.and_then(|amounts| amounts.iter().max().copied());
        options.push(budget::Candidate {
            work: budget::Work::of(
                &one,
                amount.unwrap_or(match one.prescription {
                    Prescription::Reps { high, .. } => high.into(),
                    Prescription::Seconds { low, .. } => low,
                }),
            ),
            one_sided: one.per_side,
            rest_sec: one.rest_sec,
            most_sets,
            main: pick.candidate.pattern.is_primary(),
            primary: exercise.primary_areas.clone(),
            secondary: exercise.secondary_areas.clone(),
        });
        planned.push((one, change.or(pick.change)));
    }
    let mut session = budget::fit(
        &options,
        minutes,
        pace.percent,
        plan.include_warmup,
        most,
        &mut open,
    );
    if session.is_empty() {
        // Every muscle has had enough this week, and the owner wants to train anyway.
        let mut a_little = ALL_AREAS.map(|area| (area, 4));
        session = budget::fit(
            &options,
            minutes,
            pace.percent,
            plan.include_warmup,
            3,
            &mut a_little,
        );
    }
    if minutes > budget::PAIR_UP_TO_MINUTES {
        session.sort_by_key(|one| session_order_tier(planned[one.option].0.pattern));
    }

    let applied = |change: &Option<Change>| change.as_ref().is_some_and(|change| change.applied);
    let easier_week = easier_week(history);
    let back = after_break(history);
    let lighter = applied(&easier_week) || applied(&back);
    let less = less_today(today.signals, day_type, history).filter(|_| !lighter);
    let easier = if applied(&easier_week) {
        Some(Easier::Week)
    } else {
        applied(&less).then_some(Easier::Today)
    };
    for one in &mut session {
        one.sets = match easier {
            // About 40% fewer, at the same weight. The size is coaching practice.
            Some(Easier::Week) => (one.sets * 3).div_ceil(5).max(1),
            Some(Easier::Today) => one.sets.saturating_sub(1).max(1),
            None if applied(&back) && one.sets > 2 => one.sets - 1,
            None => one.sets,
        };
    }

    let warm_up = if plan.include_warmup {
        budget::warm_up_sec(minutes)
    } else {
        0
    };
    let seconds = (budget::seconds(&options, &session) + warm_up) * pace.percent / 100;
    let mut changes = setup::changes(&context, history, library);
    changes.extend([less, fewer_days, back, easier_week].into_iter().flatten());
    // Said for a week, then it's just out.
    let lately = |one: &Change| {
        let id = one.exercise_id.as_deref().unwrap_or_default();
        history.sets_within(id, WINDOW_DAYS) > 0
    };
    changes.extend(left_out.into_iter().filter(lately));
    let mut exercises = Vec::new();
    let mut light = Vec::new();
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
        let exercise = index.get(one.exercise_id.as_str());
        if exercise.is_some_and(|exercise| aim::is_too_light(exercise, &context, history)) {
            light.push(one.clone());
        }
        changes.extend(change.clone());
        exercises.push(one);
    }
    changes.extend(heavier_gear(&light, index, &context, history));
    changes.extend(chair(&exercises, &context, history));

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
        easier,
        exercises,
        changes,
        gaps: gaps(&candidates, index, &context),
        rationale: Rationale {
            policy: POLICY,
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
                active_limitations: context.limitations.clone(),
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
