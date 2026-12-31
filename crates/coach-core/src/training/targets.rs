//! Whether a target is coming closer, from logged sets and weigh-ins only. Until there are enough
//! of them it says so.
//!
//! The pace is a straight line through what was logged in the last weeks. Progress slows down as
//! it goes, so a day far ahead is a best case.

use jiff::{Timestamp, ToSpan, civil::Date};
use serde::Serialize;

use super::aim::load_text;
use super::gear::tenths;
use super::history::{History, Version};
use super::trend::{SESSIONS_TO_TELL, is_hold};
use super::{SessionContext, ability};
use crate::exercises::Exercise;
use crate::goals::Goal;
use crate::plan::{Measure, Target, Units};
use crate::supplements::Water;

/// Days the entries must span before their pace says anything. Coaching practice.
const DAYS_TO_TELL: i64 = 14;
/// Days looked back on.
const WINDOW_DAYS: i64 = 42;
pub(super) const WEIGH_INS_TO_TELL: usize = 4;
/// Later than this is no date worth naming.
const FAR_DAYS: f64 = 730.0;
/// Athletes who lost 0.7% of their weight a week gained muscle meanwhile. Those who lost 1% kept
/// what they had (Garthe et al. 2011, <https://pubmed.ncbi.nlm.nih.gov/21558571/>).
const FAST_LOSS_A_WEEK: f64 = 0.01;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Outlook {
    Reached,
    /// The place has no gear for it, or the owner leaves it out.
    NotPlanned,
    /// Nothing logged, or too little to tell.
    TooEarly,
    /// Coming closer, with no day to reach it by.
    Closer,
    OnTrack,
    /// Coming closer, but later than the day.
    Late,
    /// Far too fast for how it has gone.
    Unlikely,
    /// No closer than weeks ago.
    Level,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetProgress {
    pub exercise_id: String,
    pub name: String,
    pub outlook: Outlook,
    /// The best so far and the target, as short texts: "5", "10 in a row".
    pub now: Option<String>,
    pub goal: Option<String>,
    pub by: Option<Date>,
    /// 0 to 1, when both are numbers.
    pub share: Option<f64>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeightProgress {
    pub outlook: Outlook,
    pub now_lb: Option<f64>,
    pub goal_lb: f64,
    pub by: Option<Date>,
    pub text: String,
}

struct Point {
    at: Timestamp,
    value: f64,
}

/// Change a day by least squares, once the points span `DAYS_TO_TELL`.
fn pace(points: &[Point], fewest: usize) -> Option<f64> {
    let first = points.first()?.at;
    let day = |point: &Point| point.at.duration_since(first).as_secs_f64() / 86_400.0;
    if points.len() < fewest || day(points.last()?) < DAYS_TO_TELL as f64 {
        return None;
    }
    let count = points.len() as f64;
    let mean_day = points.iter().map(day).sum::<f64>() / count;
    let mean = points.iter().map(|point| point.value).sum::<f64>() / count;
    let spread: f64 = points.iter().map(|p| (day(p) - mean_day).powi(2)).sum();
    let together: f64 = points
        .iter()
        .map(|p| (day(p) - mean_day) * (p.value - mean))
        .sum();
    Some(together / spread)
}

fn date_text(date: Date, today: Date) -> String {
    let day = date.strftime("%b %-d").to_string();
    if date.year() == today.year() {
        day
    } else {
        format!("{day}, {}", date.year())
    }
}

/// How a target stands. `left` is what is still to go and `daily` the change towards it, in the
/// same unit; `a_week` writes a weekly amount.
fn outlook(
    left: f64,
    daily: Option<f64>,
    by: Option<Date>,
    today: Date,
    a_week: impl Fn(f64) -> String,
) -> (Outlook, String) {
    if left <= 0.0 {
        return (Outlook::Reached, "Reached.".to_owned());
    }
    let Some(daily) = daily else {
        return (
            Outlook::TooEarly,
            "Too early to say. It takes a few entries over two weeks.".to_owned(),
        );
    };
    let days = left / daily;
    // Under a tenth of the way in the window is noise.
    if daily <= 0.0 || days > WINDOW_DAYS as f64 * 10.0 {
        return (Outlook::Level, "No closer than a few weeks ago.".to_owned());
    }
    let on = if days < FAR_DAYS {
        today.checked_add((days.ceil() as i64).days()).ok()
    } else {
        None
    };
    let around = on.map_or("At this pace it takes over two years.".to_owned(), |on| {
        format!("At this pace around {}.", date_text(on, today))
    });
    let Some(by) = by else {
        return (Outlook::Closer, around);
    };
    let time = f64::from((by - today).get_days());
    if time <= 0.0 {
        return (Outlook::Late, format!("That day has passed. {around}"));
    }
    if days <= time {
        return (Outlook::OnTrack, format!("On track. {around}"));
    }
    if days > time * 2.0 {
        return (
            Outlook::Unlikely,
            format!(
                "Unlikely by {}: it takes {} a week, and lately it was {}. {around}",
                date_text(by, today),
                a_week(left / time * 7.0),
                a_week(daily * 7.0),
            ),
        );
    }
    let text = format!("Later than {}. {around}", date_text(by, today));
    (Outlook::Late, text)
}

/// The number a session counts for, in the target's own unit: the most reps in one set, the
/// longest hold, or the heaviest set of at least the target's reps.
fn value(measure: Measure, load: i32, amount: u16) -> Option<f64> {
    match measure {
        Measure::Reps { .. } => (load >= 0).then(|| amount.into()),
        Measure::Seconds { .. } => Some(amount.into()),
        Measure::Load { reps, .. } => (amount >= reps && load >= 0).then(|| load.into()),
    }
}

fn goal_of(measure: Measure) -> f64 {
    match measure {
        Measure::Reps { reps } => reps.into(),
        Measure::Seconds { seconds } => seconds.into(),
        Measure::Load { weight, unit, .. } => tenths(weight, unit).into(),
    }
}

fn shown(measure: Measure, value: f64, units: Units) -> String {
    match measure {
        Measure::Reps { .. } => format!("{value:.0}"),
        Measure::Seconds { .. } => format!("{value:.0} s"),
        Measure::Load { .. } => load_text(value.round() as i32, units),
    }
}

fn one_target(
    target: &Target,
    exercise: &Exercise,
    planned: bool,
    context: &SessionContext,
    history: &History,
    today: Date,
) -> TargetProgress {
    let measure = target.measure;
    let mut progress = TargetProgress {
        exercise_id: exercise.id.clone(),
        name: exercise.name.clone(),
        outlook: Outlook::TooEarly,
        now: None,
        goal: measure.map(|measure| {
            let text = shown(measure, goal_of(measure), context.units);
            match measure {
                Measure::Load { reps, .. } => format!("{text} × {reps}"),
                Measure::Reps { .. } => format!("{text} in a row"),
                Measure::Seconds { .. } => text,
            }
        }),
        by: target.by,
        share: None,
        text: String::new(),
    };
    // Without a number, more reps or a longer hold is better.
    let counted = measure.unwrap_or(if is_hold(exercise) {
        Measure::Seconds { seconds: u16::MAX }
    } else {
        Measure::Reps { reps: u16::MAX }
    });
    let log = history.of(&exercise.id).iter().filter(|one| {
        one.version == Version::Full && history.days_since(one.at) <= WINDOW_DAYS && !one.easier
    });
    let points: Vec<Point> = log
        .filter_map(|one| {
            let sets = one.sets.iter();
            sets.filter_map(|set| value(counted, set.load.unwrap_or(0), set.reps))
                .reduce(f64::max)
                .map(|value| Point { at: one.at, value })
        })
        .collect();
    let best = points.iter().map(|point| point.value).reduce(f64::max);
    progress.now = best.map(|best| shown(counted, best, context.units));
    let reached = measure.is_some_and(|m| best.is_some_and(|best| best >= goal_of(m)));
    if !planned && !reached {
        progress.outlook = Outlook::NotPlanned;
        progress.text = "Not in your plan here: the gear is missing or you leave it out.".into();
        return progress;
    }
    let Some(best) = best else {
        let said = context
            .said(&exercise.id, history)
            .filter(|_| ability::movement(&exercise.id).is_some() && counted_reps(counted));
        progress.now = said.map(|said| said.reps.to_string());
        let lowered = history.of(&exercise.id).last();
        progress.text = match said {
            _ if lowered.is_some_and(|last| last.version == Version::Lowering) => {
                "Only lowered ones so far. The first whole one counts.".to_owned()
            }
            Some(said) => format!("You said {}. Nothing logged yet.", said.text()),
            None => "Nothing logged yet.".to_owned(),
        };
        return progress;
    };
    let daily = pace(&points, SESSIONS_TO_TELL);
    let Some(measure) = measure else {
        (progress.outlook, progress.text) = match daily {
            None => outlook(1.0, None, None, today, |_| String::new()),
            Some(daily) if daily > 0.0 => (Outlook::Closer, "Getting better.".to_owned()),
            Some(_) => outlook(1.0, Some(0.0), None, today, |_| String::new()),
        };
        return progress;
    };
    let goal = goal_of(measure);
    progress.share = Some((best / goal).clamp(0.0, 1.0));
    (progress.outlook, progress.text) =
        outlook(
            goal - best,
            daily,
            target.by,
            today,
            |amount| match measure {
                Measure::Reps { .. } => format!("{amount:.1} reps"),
                Measure::Seconds { .. } => format!("{amount:.0} s"),
                Measure::Load { .. } => load_text(amount.round() as i32, context.units),
            },
        );
    progress
}

fn counted_reps(measure: Measure) -> bool {
    matches!(measure, Measure::Reps { .. })
}

/// Every target, the most important first. `planned` says whether an exercise can come up at the
/// owner's usual place.
pub fn targets(
    context: &SessionContext,
    library: &[Exercise],
    history: &History,
    today: Date,
    planned: impl Fn(&Exercise) -> bool,
) -> Vec<TargetProgress> {
    context
        .targets
        .iter()
        .filter_map(|target| {
            let exercise = library.iter().find(|one| one.id == target.exercise_id)?;
            let planned = planned(exercise);
            Some(one_target(
                target, exercise, planned, context, history, today,
            ))
        })
        .collect()
}

/// The body weight target. `weights` are weigh-ins in pounds, oldest first. In the first weeks of
/// creatine the scale can't tell its water from fat, so those say nothing about the pace, and what
/// was weighed before them isn't compared with what comes after (`supplements::Water`).
pub fn weight(
    goal: &Goal,
    weights: &[(Timestamp, f64)],
    water: Option<Water>,
    now: Timestamp,
    today: Date,
) -> Option<WeightProgress> {
    let goal_lb = goal.weight_lb?;
    let last = weights.last().map(|(_, weight)| *weight);
    let mut progress = WeightProgress {
        outlook: Outlook::TooEarly,
        now_lb: last,
        goal_lb,
        by: goal.weight_by,
        text: "No weigh-in yet.".to_owned(),
    };
    let Some(last) = last else {
        return Some(progress);
    };
    let water = water.filter(|water| water.from <= today);
    let still = water.filter(|water| today < water.until);
    let window = water.map_or(WINDOW_DAYS, |water| {
        i64::from((today - water.until).get_days()).min(WINDOW_DAYS)
    });
    let points: Vec<Point> = weights
        .iter()
        .filter(|(at, _)| still.is_none() && now.duration_since(*at).as_hours() <= window * 24)
        .map(|(at, value)| Point {
            at: *at,
            value: *value,
        })
        .collect();
    let daily = pace(&points, WEIGH_INS_TO_TELL);
    // Towards the target is down when losing, up when gaining.
    let losing = goal.lose_fat == Some(true) || last > goal_lb;
    let towards = if losing { -1.0 } else { 1.0 };
    let (outlook, mut text) = outlook(
        (goal_lb - last) * towards,
        daily.map(|daily| daily * towards),
        goal.weight_by,
        today,
        |amount| format!("{amount:.1} lb"),
    );
    if let Some(weekly) = daily
        .map(|daily| -daily * 7.0)
        .filter(|weekly| losing && *weekly > last * FAST_LOSS_A_WEEK)
    {
        text.push_str(&format!(
            " You're losing {weekly:.1} lb a week. Slower leaves more room to build muscle."
        ));
    }
    if let Some(water) = still.filter(|_| outlook == Outlook::TooEarly) {
        text = format!(
            "Creatine adds water in its first weeks, so the scale can't show fat until {}.",
            date_text(water.until, today)
        );
    }
    progress.outlook = outlook;
    progress.text = text;
    Some(progress)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use jiff::SignedDuration;

    use super::super::progress::{DoneSet, Exposure};
    use super::*;
    use crate::plan::{Location, TrainingPlan};

    fn now() -> Timestamp {
        "2027-03-10T18:00:00Z".parse().unwrap()
    }

    fn today() -> Date {
        "2027-03-10".parse().unwrap()
    }

    fn ago(days: i64) -> Timestamp {
        now() - SignedDuration::from_hours(days * 24)
    }

    /// Pull-ups aimed at 10 in a row, from sessions as days ago and reps.
    fn pull_ups(sessions: &[(i64, u16)], by: Option<&str>) -> TargetProgress {
        let library = super::super::tests::library();
        let mut context = SessionContext::new(
            &TrainingPlan {
                targets: vec![Target {
                    exercise_id: "pullups".into(),
                    measure: Some(Measure::Reps { reps: 10 }),
                    by: by.map(|day| day.parse().unwrap()),
                }],
                ..TrainingPlan::default()
            },
            &Location {
                id: "home".into(),
                name: "Home".into(),
                is_default: true,
                equipment: Default::default(),
                without: Default::default(),
                sizes: Default::default(),
            },
            false,
        );
        context.units = Units::Lb;
        let log = sessions.iter().map(|&(days, reps)| Exposure {
            at: ago(days),
            sets: vec![DoneSet {
                reps,
                load: None,
                rpe_tenths: None,
            }],
            easier: false,
            version: Version::Full,
            place: None,
        });
        let log = [("pullups".to_owned(), log.collect())];
        let history = History::new(&library, now(), log, Vec::new(), BTreeMap::new());
        targets(&context, &library, &history, today(), |_| true)
            .pop()
            .unwrap()
    }

    #[test]
    fn a_target_needs_logged_sets_before_it_says_anything() {
        assert_eq!(pull_ups(&[], None).text, "Nothing logged yet.");
        let two = pull_ups(&[(7, 5), (2, 6)], Some("2027-06-01"));
        assert_eq!(two.outlook, Outlook::TooEarly);
        assert_eq!((two.now.as_deref(), two.share), (Some("6"), Some(0.6)));
    }

    #[test]
    fn the_pace_says_on_track_late_or_unlikely() {
        // A rep a week.
        let rising = [(21, 4), (14, 5), (7, 6), (0, 7)];
        let at = |by| pull_ups(&rising, by);
        let closer = at(None);
        assert_eq!(closer.outlook, Outlook::Closer);
        assert_eq!(closer.text, "At this pace around Mar 31.");
        assert_eq!(at(Some("2027-04-15")).outlook, Outlook::OnTrack);
        assert_eq!(at(Some("2027-03-28")).outlook, Outlook::Late);
        let unlikely = at(Some("2027-03-17"));
        assert_eq!(unlikely.outlook, Outlook::Unlikely);
        assert!(
            unlikely.text.contains("3.0 reps a week"),
            "{}",
            unlikely.text
        );
        assert!(
            at(Some("2027-03-01"))
                .text
                .starts_with("That day has passed.")
        );
        let level = pull_ups(&[(21, 6), (14, 6), (7, 6), (0, 6)], Some("2027-06-01"));
        assert_eq!(level.outlook, Outlook::Level);
        assert_eq!(pull_ups(&[(3, 10)], None).outlook, Outlook::Reached);
    }

    #[test]
    fn weight_needs_a_few_weigh_ins_and_warns_when_it_falls_fast() {
        let goal = Goal {
            lose_fat: Some(true),
            weight_lb: Some(170.0),
            weight_by: Some("2027-06-10".parse().unwrap()),
            ..Goal::default()
        };
        let read = |all: &[(Timestamp, f64)]| weight(&goal, all, None, now(), today()).unwrap();
        assert_eq!(read(&[]).text, "No weigh-in yet.");
        assert_eq!(read(&[(ago(1), 180.0)]).outlook, Outlook::TooEarly);
        let falling = |a_week: f64| -> Vec<(Timestamp, f64)> {
            let weeks = (0..4).rev();
            weeks
                .map(|week| (ago(week * 7), 180.0 + a_week * week as f64))
                .collect()
        };
        let steady = read(&falling(1.0));
        assert_eq!(steady.outlook, Outlook::OnTrack);
        assert!(!steady.text.contains("Slower"));
        assert!(read(&falling(3.0)).text.contains("Slower leaves more room"));
        let none = Goal::default();
        assert_eq!(weight(&none, &[], None, now(), today()), None);
    }

    #[test]
    fn water_from_creatine_is_no_fat() {
        let goal = Goal {
            lose_fat: Some(true),
            weight_lb: Some(170.0),
            ..Goal::default()
        };
        let weights: Vec<_> = [28, 21, 14, 7, 0]
            .map(|days| (ago(days), 180.0 + days as f64 / 7.0))
            .to_vec();
        let since = |from: &str| {
            let from: Date = from.parse().unwrap();
            let water = Water {
                from,
                until: from.saturating_add(28.days()),
                sure: true,
            };
            weight(&goal, &weights, Some(water), now(), today()).unwrap()
        };
        let in_it = since("2027-03-01");
        assert_eq!(in_it.outlook, Outlook::TooEarly);
        assert_eq!(in_it.now_lb, Some(180.0));
        assert!(in_it.text.contains("until Mar 29"), "{}", in_it.text);
        // It ended five days ago: one weigh-in since.
        assert_eq!(since("2027-02-05").outlook, Outlook::TooEarly);
        assert_eq!(since("2027-01-01").outlook, Outlook::Closer);
        // Not started yet.
        assert_eq!(since("2027-03-20").outlook, Outlook::Closer);
    }
}
