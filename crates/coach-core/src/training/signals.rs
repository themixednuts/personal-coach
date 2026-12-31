//! What the rest of the app knows about the last days that could make a lighter workout a good
//! idea. It only ever leads to a question, which the owner may answer with no.
//!
//! Sleep loss costs about 7.6% of performance on average
//! (<https://pubmed.ncbi.nlm.nih.gov/35708888/>), so short nights are worth asking about. When to
//! ask, and to offer one set less, is coaching practice. Training in the evening is no reason to
//! ask: on average it doesn't cost sleep, short of hard work in the last hour before bed
//! (<https://pubmed.ncbi.nlm.nih.gov/30374942/>). Heart rate variability isn't here: it
//! has only been tested for planning endurance training, not lifting
//! (<https://pubmed.ncbi.nlm.nih.gov/33143175/>).

use jiff::{Timestamp, civil::Date};

use crate::health_facts::HealthFacts;

/// A quarter of ordinary nights is under the usual range, so one or two say nothing. Three in a
/// row that also miss this much sleep come up by chance on about one day in a hundred.
const SHORT_NIGHTS: usize = 3;
const SHORT_BY_MIN: u32 = 45;
/// One night is enough when it was this short, and this much shorter than usual: about one
/// ordinary night in two hundred.
const VERY_SHORT_MIN: u32 = 270;
const VERY_SHORT_BY_MIN: u32 = 150;
/// Cardio for the legs since yesterday morning that makes leg work worth a question.
const LONG_LEG_CARDIO_MIN: u16 = 60;
/// A day with so many times the active minutes of a busy ordinary one stands out.
const ACTIVE_TIMES: u32 = 2;

/// Words in Apple Health's names for activities that tire the legs.
const LEG_ACTIVITIES: [&str; 13] = [
    "run",
    "cycl",
    "bik",
    "hik",
    "stair",
    "step",
    "row",
    "ski",
    "skat",
    "soccer",
    "football",
    "basketball",
    "tennis",
];

/// Words in the names of activities that aren't cardio.
const NOT_CARDIO: [&str; 8] = [
    "strength", "core", "yoga", "pilates", "flexib", "stretch", "cooldown", "mind",
];

/// All of it may be unknown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Signals {
    pub short_sleep: Option<ShortSleep>,
    pub leg_cardio: Option<LegCardio>,
    pub active_day: Option<ActiveDay>,
}

/// A day with far more active minutes than usual, and no workout here that explains them. For
/// someone whose walks and rides nobody records as such.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActiveDay {
    pub day: Date,
    pub today: bool,
    pub minutes: u32,
    pub usual_min: u32,
}

/// Nights in a row, up to the last one, well under what is usual for this owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShortSleep {
    pub since: Date,
    pub nights: u32,
    pub average_min: u32,
    pub usual_min: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LegCardio {
    /// The day it was asked about.
    pub day: Date,
    pub minutes: u16,
}

/// A workout another app recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activity {
    pub name: String,
    pub started_at: Timestamp,
    pub ended_at: Timestamp,
}

impl ShortSleep {
    /// `None` when nothing was measured, when nobody knows yet what is usual, and when the nights
    /// weren't short.
    pub fn find(facts: &HealthFacts) -> Option<Self> {
        let usual = facts.usual.asleep_min?;
        // Last night may not have arrived yet.
        let days = match facts.days.split_last() {
            Some((today, before)) if today.sleep.is_none() => before,
            _ => &facts.days,
        };
        let short: Vec<(Date, u32)> = days
            .iter()
            .rev()
            .map_while(|day| {
                let night = day.sleep.as_ref()?;
                let asleep = night.asleep_min + night.nap_min;
                let short = asleep < usual.low && asleep + SHORT_BY_MIN <= usual.middle;
                short.then_some((day.day, asleep))
            })
            .collect();
        let nights = u32::try_from(short.len()).ok()?;
        let (since, _) = *short.last()?;
        let (last, asleep) = *short.first()?;
        let very_short = facts.days.last().is_some_and(|today| today.day == last)
            && asleep < VERY_SHORT_MIN
            && asleep + VERY_SHORT_BY_MIN <= usual.middle;
        (short.len() >= SHORT_NIGHTS || very_short).then(|| Self {
            since,
            nights,
            average_min: short.iter().map(|(_, asleep)| asleep).sum::<u32>() / nights,
            usual_min: usual.middle,
        })
    }
}

impl ActiveDay {
    /// Today or yesterday. `trained` says whether a workout was logged here on a day: its minutes
    /// count as active too. `None` until it is known what is usual.
    pub fn find(facts: &HealthFacts, trained: impl Fn(Date) -> bool) -> Option<Self> {
        let usual = facts.usual.exercise_min?;
        let today = facts.days.last()?.day;
        let lately = facts.days.iter().rev().take(2);
        lately
            .filter(|day| !trained(day.day))
            .filter_map(|day| Some((day.day, day.exercise_min?)))
            .find(|(_, minutes)| {
                *minutes >= LONG_LEG_CARDIO_MIN.into() && *minutes >= usual.high * ACTIVE_TIMES
            })
            .map(|(day, minutes)| Self {
                day,
                today: day == today,
                minutes,
                usual_min: usual.middle,
            })
    }
}

impl LegCardio {
    /// `activities` are the ones since yesterday morning that aren't a workout logged here too.
    pub fn find(activities: &[Activity], day: Date) -> Option<Self> {
        let legs = activities.iter().filter(|activity| {
            let name = activity.name.to_lowercase();
            LEG_ACTIVITIES.iter().any(|word| name.contains(word))
        });
        let minutes = minutes(legs);
        (minutes >= LONG_LEG_CARDIO_MIN).then_some(Self { day, minutes })
    }
}

/// Minutes of any cardio, walks too, or `None` when none was recorded. `activities` as in
/// `LegCardio::find`.
pub fn cardio_minutes(activities: &[Activity]) -> Option<u16> {
    let cardio = activities.iter().filter(|activity| {
        let name = activity.name.to_lowercase();
        !NOT_CARDIO.iter().any(|word| name.contains(word))
    });
    Some(minutes(cardio)).filter(|minutes| *minutes > 0)
}

/// Minutes covered by the activities. Time two apps recorded counts once.
fn minutes<'a>(activities: impl Iterator<Item = &'a Activity>) -> u16 {
    let mut spans: Vec<(i64, i64)> = activities
        .map(|one| (one.started_at.as_second(), one.ended_at.as_second()))
        .collect();
    spans.sort_unstable();
    let mut seconds = 0;
    let mut until = i64::MIN;
    for (start, end) in spans {
        seconds += (end - start.max(until)).max(0);
        until = until.max(end);
    }
    u16::try_from(seconds / 60).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::health_facts::{HealthDay, Night, Usual, UsualRange};
    use jiff::ToSpan;

    const USUAL: UsualRange = UsualRange {
        low: 390,
        middle: 430,
        high: 470,
        days: 28,
    };

    /// Days up to today, with what was slept in the night before each.
    fn facts(nights: &[Option<u32>], usual: Option<UsualRange>) -> HealthFacts {
        let today: Date = "2027-03-10".parse().unwrap();
        let days = nights.iter().rev().enumerate().map(|(ago, asleep)| {
            let day = today.saturating_sub((ago as i64).days());
            HealthDay {
                day,
                partial: ago == 0,
                sleep: asleep.map(|asleep_min| Night {
                    fell_asleep_at: Timestamp::UNIX_EPOCH,
                    woke_at: Timestamp::UNIX_EPOCH,
                    asleep_min,
                    stages: None,
                    nap_min: 0,
                }),
                resting_bpm: None,
                hrv_ms: None,
                steps: None,
                active_kcal: None,
                exercise_min: None,
                heart_rate: None,
            }
        });
        let mut days: Vec<HealthDay> = days.collect();
        days.reverse();
        HealthFacts {
            days,
            usual: Usual {
                asleep_min: usual,
                ..Usual::default()
            },
        }
    }

    #[test]
    fn three_nights_well_under_the_usual_are_short_sleep() {
        let nights = [Some(430), Some(330), Some(340), Some(320)];
        let found = ShortSleep::find(&facts(&nights, Some(USUAL))).unwrap();
        assert_eq!((found.nights, found.average_min), (3, 330));
        assert_eq!(found.since.to_string(), "2027-03-08");
        // Last night hasn't arrived.
        let waiting = [Some(330), Some(340), Some(320), None];
        assert!(ShortSleep::find(&facts(&waiting, Some(USUAL))).is_some());
    }

    #[test]
    fn one_very_short_night_is_enough_when_it_was_the_last() {
        let find = |nights: &[Option<u32>]| ShortSleep::find(&facts(nights, Some(USUAL)));
        let found = find(&[Some(430), Some(200)]).unwrap();
        assert_eq!((found.nights, found.average_min), (1, 200));
        assert_eq!(find(&[Some(430), Some(290)]), None);
        // The night before, and nothing known of the last one.
        assert_eq!(find(&[Some(200), None]), None);
        assert_eq!(find(&[Some(200), Some(430)]), None);
    }

    #[test]
    fn a_day_with_far_more_active_minutes_than_usual_stands_out() {
        let find = |minutes: [Option<u32>; 3], trained: bool| {
            let mut facts = facts(&[None; 3], None);
            for (day, minutes) in facts.days.iter_mut().zip(minutes) {
                day.exercise_min = minutes;
            }
            facts.usual.exercise_min = Some(UsualRange {
                low: 10,
                middle: 20,
                high: 35,
                days: 20,
            });
            ActiveDay::find(&facts, |_| trained)
        };
        let yesterday = find([None, Some(95), Some(5)], false).unwrap();
        assert_eq!((yesterday.minutes, yesterday.today), (95, false));
        assert!(find([None, None, Some(80)], false).unwrap().today);
        // Not that much for this owner, too long ago, and a workout that explains it.
        assert_eq!(find([None, Some(65), None], false), None);
        assert_eq!(find([Some(95), None, None], false), None);
        assert_eq!(find([None, Some(95), None], true), None);
        assert_eq!(ActiveDay::find(&facts(&[None], None), |_| false), None);
    }

    #[test]
    fn nothing_measured_and_ordinary_nights_ask_nothing() {
        let short = [Some(330); 3];
        for (nights, usual) in [
            (&short[..], None),
            (&short[..2], Some(USUAL)),
            (&[None, None, None][..], Some(USUAL)),
            // A night without data in between isn't a short one.
            (&[Some(330), Some(330), None, Some(330)][..], Some(USUAL)),
            // Just under the range.
            (&[Some(389); 3][..], Some(USUAL)),
            // Two nights without data.
            (
                &[Some(330), Some(330), Some(330), None, None][..],
                Some(USUAL),
            ),
        ] {
            assert_eq!(ShortSleep::find(&facts(nights, usual)), None, "{nights:?}");
        }
    }

    /// Ten years of ordinary nights, which vary by about an hour.
    #[test]
    fn ordinary_nights_rarely_ask() {
        let mut state: u64 = 20_270_310;
        let mut random = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) as f64 / f64::from(1u32 << 31)
        };
        let nights: Vec<Option<u32>> = (0..3650)
            .map(|_| {
                let normal = (0..12).map(|_| random()).sum::<f64>() - 6.0;
                Some((430.0 + 60.0 * normal).max(0.0) as u32)
            })
            .collect();
        let asked = nights
            .windows(4)
            .filter(|days| ShortSleep::find(&facts(days, Some(USUAL))).is_some())
            .count();
        assert!((10..=75).contains(&asked), "{asked} of 3650 days");
    }

    #[test]
    fn a_run_recorded_twice_counts_once_and_a_walk_not_at_all() {
        let at = |minute: i64| Timestamp::from_second(1_800_000_000 + minute * 60).unwrap();
        let did = |name: &str, from, to| Activity {
            name: name.into(),
            started_at: at(from),
            ended_at: at(to),
        };
        let day = "2027-03-10".parse().unwrap();
        let twice = [did("Running", 0, 45), did("Outdoor Run", 1, 46)];
        assert_eq!(LegCardio::find(&twice, day), None);
        let long = [
            did("Running", 0, 45),
            did("Outdoor Run", 1, 46),
            did("Cycling", 600, 630),
        ];
        assert_eq!(LegCardio::find(&long, day).map(|one| one.minutes), Some(76));
        let walk = [
            did("Walking", 0, 200),
            did("Functional Strength Training", 300, 360),
        ];
        assert_eq!(LegCardio::find(&walk, day), None);
        assert_eq!(cardio_minutes(&walk), Some(200));
        assert_eq!(cardio_minutes(&walk[1..]), None);
    }
}
