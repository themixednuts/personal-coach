//! How a day's facts come out of what Apple Health recorded.
//!
//! **One device at a time.** An iPhone and a Watch both count the same steps, and Apple Health has
//! both. So at any moment only one source counts. The one with the most heart rate readings that
//! day goes first, because it was worn; then the one that recorded more. Another source only fills
//! the time the first one has nothing for, and a sample that lies half in such a gap counts half.
//!
//! **Days** are the owner's, from midnight to midnight where they were (`Stay`), so one can have
//! 23 or 25 hours, and one with a flight more or fewer. A sample across midnight is divided between
//! both. Flying west after midnight brings the day before back: then a day has two parts.
//!
//! **Sleep** belongs to the day it ends on. What one source recorded with less than an hour in
//! between is one sleep, with the time awake in it. Where two sources recorded the same sleep, one
//! of them tells all of it: the one with stages, unless the other has more than twice as much.
//! The night is the longest sleep that either reached into midnight to 6:00 or took three hours,
//! for whoever works nights. The rest are naps. Lying in bed isn't sleep, so a phone that only
//! knows that says nothing here.
//!
//! **Unfinished** days are those of which more may come: today, the last ones the phone sent, and
//! those an iPhone that sends years of history hasn't reached yet. That is known for each kind, so
//! what is usual leaves out only the days whose own numbers could still change.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap},
};

use jiff::{Timestamp, civil::Date, tz::TimeZone};

use super::{HealthDay, HeartRate, Night, Stages, Usual, UsualRange};
use crate::health_import::Kind;

/// The kinds a day is made of.
pub const KINDS: [Kind; 7] = [
    Kind::Sleep,
    Kind::RestingHeartRate,
    Kind::HeartRateVariability,
    Kind::Steps,
    Kind::ActiveEnergy,
    Kind::ExerciseMinutes,
    Kind::HeartRate,
];
/// Those that are recorded from morning to night: a day that has some gets more until the next one.
pub const ALL_DAY: [Kind; 3] = [Kind::HeartRate, Kind::Steps, Kind::ActiveEnergy];

/// Whole days before today that `Usual` is from.
pub const USUAL_DAYS: usize = 28;
/// Days with a measure before anything is said to be usual.
pub const ENOUGH_DAYS: usize = 14;

const HOUR: i64 = 60 * 60;
/// Samples of one device this close together leave no gap for another device to fill.
const NO_GAP: i64 = 60;
/// Time without any record that ends a sleep.
const SLEEP_ENDS: i64 = HOUR;
const LONG_SLEEP: i64 = 3 * HOUR;
/// A heart rate reading counts once for each stretch this long, or a workout, with a reading
/// every few seconds, would be most of the day's average.
const BEAT_STRETCH: i64 = 5 * 60;

/// A number for who recorded something, or `None` when Apple Health didn't say.
pub type Source = Option<i64>;

/// One recorded number. Times are whole seconds since 1970.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    pub start: i64,
    /// `None`: it is of one moment.
    pub end: Option<i64>,
    pub thousandths: i64,
    pub source: Source,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    Awake,
    /// Asleep, from a device that doesn't tell stages apart.
    Asleep,
    Core,
    Rem,
    Deep,
}

impl Stage {
    /// By the app's word. `None`: it says nothing about being asleep.
    pub fn from_word(word: &str) -> Option<Self> {
        match word {
            "awake" => Some(Self::Awake),
            "asleep" => Some(Self::Asleep),
            "core" => Some(Self::Core),
            "rem" => Some(Self::Rem),
            "deep" => Some(Self::Deep),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stretch {
    pub start: i64,
    pub end: i64,
    pub stage: Stage,
    pub source: Source,
}

/// What was recorded in the days asked for and the day before them, in any order.
#[derive(Clone, Debug, Default)]
pub struct Recorded {
    pub heart_rate: Vec<Sample>,
    pub resting_heart_rate: Vec<Sample>,
    pub hrv: Vec<Sample>,
    pub steps: Vec<Sample>,
    pub active_energy: Vec<Sample>,
    pub exercise: Vec<Sample>,
    pub sleep: Vec<Stretch>,
}

/// How far the phone is with one kind. In whole seconds since 1970.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Arrival {
    /// When the newest sample of any day started.
    pub newest: Option<i64>,
    /// History is being sent, oldest first, and has come up to here. What is later may have gaps.
    pub up_to: Option<i64>,
    /// What came before this was once dropped, and hasn't been sent again.
    pub dropped_until: Option<i64>,
}

pub type Arrivals = HashMap<Kind, Arrival>;

/// One day, and what of it can still change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Day {
    pub facts: HealthDay,
    pub unfinished: Vec<Kind>,
}

/// Where the owner was from a moment on, until the next stay. The first has no beginning:
/// `i64::MIN`.
#[derive(Clone, Debug)]
pub struct Stay {
    pub since: i64,
    pub zone: TimeZone,
}

/// The time of a day that the owner spent in one time zone.
struct Part {
    /// Its place among the days asked for.
    at: usize,
    start: i64,
    /// 6:00 there, also when that was before or after this part.
    six: i64,
    end: i64,
}

fn all_days((first, last): (Date, Date)) -> Vec<Date> {
    let days = first.series(jiff::Span::new().days(1));
    days.take_while(|day| *day <= last).collect()
}

/// In order of time, and no moment is in two of them. A day the owner skipped has none.
fn parts(days: &[Date], stays: &[Stay]) -> Vec<Part> {
    let mut parts = Vec::new();
    for (at, stay) in stays.iter().enumerate() {
        let until = stays.get(at + 1).map_or(i64::MAX, |next| next.since);
        let second = |day: Date, hour: i8| {
            let local = day.at(hour, 0, 0, 0).to_zoned_datetime(stay.zone.clone());
            Some(local.ok()?.timestamp().as_second())
        };
        let day_of = |second: i64| {
            let at = Timestamp::from_second(second).ok()?;
            Some(at.to_zoned_datetime(stay.zone.clone()).date())
        };
        let (first, last) = (day_of(stay.since), day_of(until));
        let there = |day: Date| {
            first.is_none_or(|first| first <= day) && last.is_none_or(|last| day <= last)
        };
        let days = days.iter().enumerate().filter(|(_, day)| there(**day));
        parts.extend(days.filter_map(|(at, day)| {
            let part = Part {
                at,
                start: second(*day, 0)?.max(stay.since),
                six: second(*day, 6)?,
                end: second(day.tomorrow().ok()?, 0)?.min(until),
            };
            (part.start < part.end).then_some(part)
        }));
    }
    parts
}

/// When the days from `first` to `last` begin and end, in seconds. `None` when the owner had none
/// of them.
pub fn span(days: (Date, Date), stays: &[Stay]) -> Option<(i64, i64)> {
    let parts = parts(&all_days(days), stays);
    Some((parts.first()?.start, parts.last()?.end))
}

/// The facts of each day from `first` to `last`.
pub fn work_out(
    days: (Date, Date),
    stays: &[Stay],
    now: Timestamp,
    recorded: &Recorded,
    arrivals: &Arrivals,
) -> Vec<Day> {
    let days = all_days(days);
    let parts = parts(&days, stays);
    let now = now.as_second();
    let beats = by_middle(&recorded.heart_rate, &parts, days.len());
    let resting = by_middle(&recorded.resting_heart_rate, &parts, days.len());
    let hrv = by_middle(&recorded.hrv, &parts, days.len());
    let steps = divided(&recorded.steps, &parts, days.len());
    let energy = divided(&recorded.active_energy, &parts, days.len());
    let exercise = divided(&recorded.exercise, &parts, days.len());
    let sleeps = sleeps(&recorded.sleep);
    days.into_iter()
        .enumerate()
        .map(|(at, day)| {
            let mine: Vec<&Part> = parts.iter().filter(|part| part.at == at).collect();
            // A day the owner skipped is over, with nothing in it.
            let (start, end) = match (mine.first(), mine.last()) {
                (Some(first), Some(last)) => (first.start, last.end),
                _ => (i64::MAX, i64::MIN),
            };
            let worn = Worn::on(&beats[at]);
            let of = |kind: Kind| arrivals.get(&kind).copied().unwrap_or_default();
            let waits = |kind: Kind| {
                let arrival = of(kind);
                arrival.up_to.is_some_and(|at| at < end)
                    || arrival.dropped_until.is_some_and(|at| at > start)
            };
            let nothing_later = |kind: Kind| of(kind).newest.is_none_or(|at| at < end);
            let still_on = now < end || !mine.is_empty() && KINDS.into_iter().all(nothing_later);
            let has = |kind: Kind| match kind {
                Kind::HeartRate => !beats[at].is_empty(),
                Kind::Steps => !steps[at].is_empty(),
                Kind::ActiveEnergy => !energy[at].is_empty(),
                _ => false,
            };
            let unfinished: Vec<Kind> = KINDS
                .into_iter()
                .filter(|kind| still_on || waits(*kind) || (has(*kind) && nothing_later(*kind)))
                .collect();
            let facts = HealthDay {
                day,
                partial: !unfinished.is_empty(),
                // Half a night would look like a short one.
                sleep: (!waits(Kind::Sleep))
                    .then(|| night(&sleeps, &mine, now))
                    .flatten(),
                resting_bpm: worn.of(&resting[at]).and_then(|mine| {
                    // Apple Health works it out again as the day goes on.
                    let last = mine.max_by_key(|one| (one.end.unwrap_or(one.start), one.start))?;
                    whole(last.thousandths)
                }),
                hrv_ms: worn
                    .of(&hrv[at])
                    .and_then(|mine| average(mine.map(|one| one.thousandths)))
                    .and_then(whole),
                steps: worn.total(&steps[at]).and_then(whole),
                active_kcal: worn.total(&energy[at]).and_then(whole),
                exercise_min: worn.total(&exercise[at]).and_then(whole),
                heart_rate: heart_rate(&beats[at]),
            };
            Day { facts, unfinished }
        })
        .collect()
}

/// What is usual, from days like those before today.
pub fn usual(days: &[Day]) -> Usual {
    let range = |kind: Kind, measure: fn(&HealthDay) -> Option<u32>| {
        let finished = days.iter().filter(|day| !day.unfinished.contains(&kind));
        let mut values: Vec<u32> = finished.filter_map(|day| measure(&day.facts)).collect();
        if values.len() < ENOUGH_DAYS {
            return None;
        }
        values.sort_unstable();
        Some(UsualRange {
            low: quarter(&values, 1)?,
            middle: quarter(&values, 2)?,
            high: quarter(&values, 3)?,
            days: u32::try_from(values.len()).ok()?,
        })
    };
    Usual {
        asleep_min: range(Kind::Sleep, |day| {
            day.sleep.as_ref().map(|night| night.asleep_min)
        }),
        resting_bpm: range(Kind::RestingHeartRate, |day| day.resting_bpm),
        hrv_ms: range(Kind::HeartRateVariability, |day| day.hrv_ms),
        steps: range(Kind::Steps, |day| day.steps),
        active_kcal: range(Kind::ActiveEnergy, |day| day.active_kcal),
        exercise_min: range(Kind::ExerciseMinutes, |day| day.exercise_min),
    }
}

/// Whether nothing has come for longer than this owner's records leave a reason for: twice the
/// longest pause between two of `starts`, and at least a day. `starts` are those of the four weeks
/// up to the newest. Before a week of them is here, only what is recorded all day long can be late.
pub fn is_unusually_quiet(kind: Kind, starts: &mut [i64], last_heard: i64, now: i64) -> bool {
    starts.sort_unstable();
    let span = starts
        .last()
        .zip(starts.first())
        .map(|(last, first)| last - first);
    let longest = starts.windows(2).map(|pair| pair[1] - pair[0]).max();
    let limit = match longest {
        Some(longest) if starts.len() >= 5 && span >= Some(7 * 24 * HOUR) => {
            (2 * longest).max(24 * HOUR)
        }
        _ if ALL_DAY.contains(&kind) => 48 * HOUR,
        _ => return false,
    };
    now - last_heard > limit
}

/// The value `quarters` quarters of the way through sorted values.
fn quarter(sorted: &[u32], quarters: usize) -> Option<u32> {
    let place = quarters * (sorted.len() - 1);
    let below = u64::from(sorted[place / 4]);
    let above = u64::from(sorted[place.div_ceil(4)]);
    let part = (place % 4) as u64;
    u32::try_from((below * (4 - part) + above * part + 2) / 4).ok()
}

// ---- Numbers ----

fn whole(thousandths: i64) -> Option<u32> {
    u32::try_from((thousandths + 500) / 1000).ok()
}

fn average(values: impl Iterator<Item = i64>) -> Option<i64> {
    let (sum, count) = values.fold((0, 0), |(sum, count), value| (sum + value, count + 1));
    (count > 0).then(|| (sum + count / 2) / count)
}

/// The day a moment is in.
fn day_of(second: i64, parts: &[Part]) -> Option<usize> {
    let after = parts.partition_point(|part| part.start <= second);
    let part = &parts[after.checked_sub(1)?];
    (second < part.end).then_some(part.at)
}

/// Each sample on the day its middle is in. One that stands for a day may start a little before it.
fn by_middle(samples: &[Sample], parts: &[Part], days: usize) -> Vec<Vec<Sample>> {
    let mut days = vec![Vec::new(); days];
    for sample in samples {
        let middle = sample.start + sample.end.map_or(0, |end| (end - sample.start) / 2);
        if let Some(at) = day_of(middle, parts) {
            days[at].push(*sample);
        }
    }
    days
}

/// Each sample on its day, or divided between the days it lies in by the time in each.
fn divided(samples: &[Sample], parts: &[Part], days: usize) -> Vec<Vec<Sample>> {
    let mut days = vec![Vec::new(); days];
    for sample in samples {
        let Some(end) = sample.end else {
            if let Some(at) = day_of(sample.start, parts) {
                days[at].push(*sample);
            }
            continue;
        };
        let first = parts.partition_point(|part| part.end <= sample.start);
        for part in &parts[first..] {
            if part.start >= end {
                break;
            }
            let (from, to) = (sample.start.max(part.start), end.min(part.end));
            days[part.at].push(Sample {
                start: from,
                end: Some(to),
                thousandths: sample.thousandths * (to - from) / (end - sample.start),
                source: sample.source,
            });
        }
    }
    days
}

/// How many heart rate readings each source has on a day: the most means it was worn.
struct Worn(HashMap<Source, usize>);

impl Worn {
    fn on(beats: &[Sample]) -> Self {
        let mut count = HashMap::new();
        for beat in beats {
            *count.entry(beat.source).or_default() += 1;
        }
        Self(count)
    }

    /// The sources of these samples, the one to go by first.
    fn order(&self, samples: &[Sample]) -> Vec<Source> {
        let mut totals: BTreeMap<Source, i64> = BTreeMap::new();
        for sample in samples {
            *totals.entry(sample.source).or_default() += sample.thousandths;
        }
        let mut order: Vec<(Source, i64)> = totals.into_iter().collect();
        order.sort_by_key(|(source, total)| Reverse((self.0.get(source).copied(), *total)));
        order.into_iter().map(|(source, _)| source).collect()
    }

    /// The samples of the source to go by.
    fn of(&self, samples: &[Sample]) -> Option<impl Iterator<Item = Sample>> {
        let source = *self.order(samples).first()?;
        Some(
            samples
                .iter()
                .copied()
                .filter(move |one| one.source == source),
        )
    }

    /// The sum of a day, each moment from one source.
    fn total(&self, samples: &[Sample]) -> Option<i64> {
        let mut sum = 0;
        let mut taken: Vec<(i64, i64)> = Vec::new();
        for source in self.order(samples) {
            let mut spans = Vec::new();
            for one in samples.iter().filter(|one| one.source == source) {
                let end = one.end.unwrap_or(one.start);
                sum += if end > one.start {
                    one.thousandths * free(&taken, one.start, end) / (end - one.start)
                } else if is_taken(&taken, one.start) {
                    0
                } else {
                    one.thousandths
                };
                spans.push((one.start, end));
            }
            taken = joined(taken, joined(spans, Vec::new(), NO_GAP), 0);
        }
        (!samples.is_empty()).then_some(sum)
    }
}

/// Both lists as one, in order. Spans with no more than `gap` in between become one.
fn joined(mut spans: Vec<(i64, i64)>, more: Vec<(i64, i64)>, gap: i64) -> Vec<(i64, i64)> {
    spans.extend(more);
    spans.sort_unstable();
    let mut all: Vec<(i64, i64)> = Vec::with_capacity(spans.len());
    for (start, end) in spans {
        match all.last_mut() {
            Some(last) if start - last.1 <= gap => last.1 = last.1.max(end),
            _ => all.push((start, end)),
        }
    }
    all
}

/// How many seconds of a span are in none of `taken`.
fn free(taken: &[(i64, i64)], start: i64, end: i64) -> i64 {
    let first = taken.partition_point(|span| span.1 <= start);
    let shared: i64 = taken[first..]
        .iter()
        .take_while(|span| span.0 < end)
        .map(|span| span.1.min(end) - span.0.max(start))
        .sum();
    end - start - shared
}

fn is_taken(taken: &[(i64, i64)], at: i64) -> bool {
    let first = taken.partition_point(|span| span.1 < at);
    taken.get(first).is_some_and(|span| span.0 <= at)
}

fn heart_rate(beats: &[Sample]) -> Option<HeartRate> {
    let mut stretches: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
    for beat in beats {
        let stretch = beat.start.div_euclid(BEAT_STRETCH);
        stretches.entry(stretch).or_default().push(beat.thousandths);
    }
    let values = || beats.iter().map(|beat| beat.thousandths);
    let of_stretches = stretches
        .into_values()
        .filter_map(|values| average(values.into_iter()));
    Some(HeartRate {
        lowest: whole(values().min()?)?,
        average: whole(average(of_stretches)?)?,
        highest: whole(values().max()?)?,
    })
}

// ---- Sleep ----

/// One sleep as one source recorded it, from falling asleep to waking up. In seconds.
#[derive(Clone, Copy, Debug)]
struct Sleep {
    fell_asleep: i64,
    woke: i64,
    asleep: i64,
    awake: i64,
    core: i64,
    rem: i64,
    deep: i64,
}

impl Sleep {
    /// `stretches` in order.
    fn of(stretches: &[Stretch]) -> Option<Self> {
        let mut edges: Vec<i64> = stretches
            .iter()
            .flat_map(|one| [one.start, one.end])
            .collect();
        edges.sort_unstable();
        edges.dedup();
        // Where a source says two things of the same moment, it counts once.
        let parts: Vec<(i64, i64, Stage)> = edges
            .windows(2)
            .filter_map(|edge| {
                let (from, to) = (edge[0], edge[1]);
                let there = stretches
                    .iter()
                    .filter(|one| one.start <= from && one.end >= to);
                Some((from, to, there.map(|one| one.stage).max()?))
            })
            .collect();
        let is_sleep = |part: &&(i64, i64, Stage)| part.2 != Stage::Awake;
        let fell_asleep = parts.iter().find(is_sleep)?.0;
        let woke = parts.iter().rev().find(is_sleep)?.1;
        let time = |stage: Stage| -> i64 {
            parts
                .iter()
                .filter(|part| part.2 == stage && part.0 >= fell_asleep && part.1 <= woke)
                .map(|part| part.1 - part.0)
                .sum()
        };
        let (core, rem, deep) = (time(Stage::Core), time(Stage::Rem), time(Stage::Deep));
        Some(Self {
            fell_asleep,
            woke,
            asleep: core + rem + deep + time(Stage::Asleep),
            awake: time(Stage::Awake),
            core,
            rem,
            deep,
        })
    }

    fn has_stages(&self) -> bool {
        self.asleep == self.core + self.rem + self.deep
    }

    fn weight(&self) -> i64 {
        self.asleep * if self.has_stages() { 2 } else { 1 }
    }
}

/// Every sleep once, by the source that tells most about it.
fn sleeps(stretches: &[Stretch]) -> Vec<Sleep> {
    let mut sources: BTreeMap<Source, Vec<Stretch>> = BTreeMap::new();
    for stretch in stretches.iter().filter(|one| one.end > one.start) {
        sources.entry(stretch.source).or_default().push(*stretch);
    }
    let mut found = Vec::new();
    for mut mine in sources.into_values() {
        mine.sort_unstable_by_key(|one| (one.start, one.end));
        let mut until = i64::MIN;
        let apart = mine.chunk_by(|before, next| {
            until = until.max(before.end);
            next.start - until < SLEEP_ENDS
        });
        found.extend(apart.filter_map(Sleep::of));
    }
    found.sort_by_key(|sleep| Reverse(sleep.weight()));
    let mut once: Vec<Sleep> = Vec::new();
    for sleep in found {
        let is_new =
            |other: &Sleep| sleep.woke <= other.fell_asleep || other.woke <= sleep.fell_asleep;
        if once.iter().all(is_new) {
            once.push(sleep);
        }
    }
    once
}

/// The night that ended on this day. One that ended less than an hour ago may go on, so it isn't
/// told yet.
fn night(sleeps: &[Sleep], day: &[&Part], now: i64) -> Option<Night> {
    let ended_here = || {
        let over = sleeps.iter().filter(|sleep| sleep.woke + SLEEP_ENDS <= now);
        over.filter_map(|sleep| {
            let mut parts = day.iter();
            let part = parts.find(|part| sleep.woke > part.start && sleep.woke <= part.end)?;
            Some((sleep, part.six))
        })
    };
    let (night, _) = ended_here()
        .filter(|(sleep, six)| sleep.fell_asleep < *six || sleep.asleep >= LONG_SLEEP)
        .max_by_key(|(sleep, _)| (sleep.asleep, sleep.woke))?;
    let all: i64 = ended_here().map(|(sleep, _)| sleep.asleep).sum();
    let minutes = |seconds: i64| u32::try_from((seconds + 30) / 60).unwrap_or(0);
    Some(Night {
        fell_asleep_at: Timestamp::from_second(night.fell_asleep).ok()?,
        woke_at: Timestamp::from_second(night.woke).ok()?,
        asleep_min: minutes(night.asleep),
        stages: night.has_stages().then(|| Stages {
            core_min: minutes(night.core),
            deep_min: minutes(night.deep),
            rem_min: minutes(night.rem),
            awake_min: minutes(night.awake),
        }),
        nap_min: minutes(all - night.asleep),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const WATCH: Source = Some(1);
    const PHONE: Source = Some(2);

    fn zone() -> TimeZone {
        TimeZone::get("America/Chicago").unwrap()
    }

    fn at_home() -> Vec<Stay> {
        vec![Stay {
            since: i64::MIN,
            zone: zone(),
        }]
    }

    fn day(text: &str) -> Date {
        text.parse().unwrap()
    }

    /// Local time, "2026-12-20 07:30".
    fn at(text: &str) -> i64 {
        let local: jiff::civil::DateTime = text.parse().unwrap();
        local
            .to_zoned_datetime(zone())
            .unwrap()
            .timestamp()
            .as_second()
    }

    fn sample(start: &str, minutes: i64, value: i64, source: Source) -> Sample {
        let start = at(start);
        Sample {
            start,
            end: (minutes > 0).then_some(start + minutes * 60),
            thousandths: value * 1000,
            source,
        }
    }

    fn slept(start: &str, end: &str, stage: Stage, source: Source) -> Stretch {
        Stretch {
            start: at(start),
            end: at(end),
            stage,
            source,
        }
    }

    /// Everything has arrived, and it is years later.
    fn facts(first: &str, last: &str, recorded: &Recorded) -> Vec<HealthDay> {
        worked_out(first, last, recorded, &arrived("2030-01-01 00:00"))
            .into_iter()
            .map(|day| day.facts)
            .collect()
    }

    fn arrived(newest: &str) -> Arrivals {
        let arrival = Arrival {
            newest: Some(at(newest)),
            ..Arrival::default()
        };
        ALL_DAY.into_iter().map(|kind| (kind, arrival)).collect()
    }

    fn worked_out(first: &str, last: &str, recorded: &Recorded, arrivals: &Arrivals) -> Vec<Day> {
        let now = Timestamp::from_second(at("2030-01-01 00:00")).unwrap();
        let days = (day(first), day(last));
        work_out(days, &at_home(), now, recorded, arrivals)
    }

    fn one(recorded: &Recorded) -> HealthDay {
        facts("2026-12-20", "2026-12-20", recorded).remove(0)
    }

    #[test]
    fn a_day_without_records_is_there_and_empty() {
        let days = facts("2026-12-19", "2026-12-21", &Recorded::default());
        assert_eq!(days.len(), 3);
        for day in days {
            let nothing = (day.sleep, day.resting_bpm, day.hrv_ms, day.heart_rate);
            assert_eq!(nothing, (None, None, None, None));
            let none = (day.steps, day.active_kcal, day.exercise_min, day.partial);
            assert_eq!(none, (None, None, None, false));
        }
    }

    #[test]
    fn steps_that_a_watch_and_a_phone_both_counted_count_once() {
        let mut recorded = Recorded {
            heart_rate: vec![sample("2026-12-20 10:00", 0, 90, WATCH)],
            steps: vec![
                sample("2026-12-20 10:00", 10, 900, WATCH),
                // The same walk, counted a little differently.
                sample("2026-12-20 10:00", 10, 1000, PHONE),
                // Half of it while the Watch has nothing.
                sample("2026-12-20 10:05", 10, 600, PHONE),
                // Without the Watch.
                sample("2026-12-20 18:00", 20, 2000, PHONE),
                sample("2026-12-20 10:05", 0, 7, PHONE),
                sample("2026-12-20 12:00", 0, 5, PHONE),
            ],
            ..Recorded::default()
        };
        assert_eq!(one(&recorded).steps, Some(900 + 300 + 2000 + 5));
        // The order they arrived in changes nothing.
        recorded.steps.reverse();
        assert_eq!(one(&recorded).steps, Some(900 + 300 + 2000 + 5));
        // Nobody wore anything: the phone counted more, so it goes first.
        recorded.heart_rate.clear();
        assert_eq!(one(&recorded).steps, Some(1000 + 600 + 2000 + 7 + 5));
    }

    #[test]
    fn a_short_pause_of_the_watch_is_not_a_gap_for_the_phone() {
        let recorded = Recorded {
            heart_rate: vec![sample("2026-12-20 10:00", 0, 90, WATCH)],
            active_energy: vec![
                sample("2026-12-20 10:00", 4, 30, WATCH),
                sample("2026-12-20 10:05", 5, 40, WATCH),
                sample("2026-12-20 10:00", 10, 100, PHONE),
            ],
            ..Recorded::default()
        };
        assert_eq!(one(&recorded).active_kcal, Some(70));
    }

    #[test]
    fn a_sample_across_midnight_is_divided() {
        let recorded = Recorded {
            steps: vec![sample("2026-12-20 23:50", 30, 300, WATCH)],
            ..Recorded::default()
        };
        let days = facts("2026-12-19", "2026-12-21", &recorded);
        let steps: Vec<_> = days.iter().map(|day| day.steps).collect();
        assert_eq!(steps, [None, Some(100), Some(200)]);
        // And when only the second day is asked for.
        let days = facts("2026-12-21", "2026-12-21", &recorded);
        assert_eq!(days[0].steps, Some(200));
    }

    #[test]
    fn days_are_as_long_as_the_clocks_make_them() {
        let hourly = |first: &str, hours: i64| Recorded {
            exercise: (0..hours)
                .map(|hour| Sample {
                    start: at(first) + hour * HOUR,
                    end: Some(at(first) + hour * HOUR + 60),
                    thousandths: 1000,
                    source: WATCH,
                })
                .collect(),
            ..Recorded::default()
        };
        // Clocks go forward on March 8 and back on November 1.
        let spring = facts("2026-03-07", "2026-03-09", &hourly("2026-03-07 00:00", 72));
        let minutes: Vec<_> = spring.iter().map(|day| day.exercise_min).collect();
        assert_eq!(minutes, [Some(24), Some(23), Some(24)]);
        let fall = facts("2026-10-31", "2026-11-02", &hourly("2026-10-31 00:00", 72));
        let minutes: Vec<_> = fall.iter().map(|day| day.exercise_min).collect();
        assert_eq!(minutes, [Some(24), Some(25), Some(23)]);
        // The night the clocks go back is an hour longer than it looks.
        let recorded = Recorded {
            sleep: vec![slept(
                "2026-10-31 23:00",
                "2026-11-01 07:00",
                Stage::Core,
                WATCH,
            )],
            ..Recorded::default()
        };
        let day = facts("2026-11-01", "2026-11-01", &recorded).remove(0);
        assert_eq!(day.sleep.unwrap().asleep_min, 9 * 60);
    }

    /// At home, then in `zone` from a moment told by its own clock.
    fn flown(landed: &str, to: &str) -> Vec<Stay> {
        let mut stays = at_home();
        stays.push(Stay {
            since: there(landed, to),
            zone: TimeZone::get(to).unwrap(),
        });
        stays
    }

    fn there(local: &str, zone: &str) -> i64 {
        let local: jiff::civil::DateTime = local.parse().unwrap();
        let at = local.to_zoned_datetime(TimeZone::get(zone).unwrap());
        at.unwrap().timestamp().as_second()
    }

    /// A step a minute, all the time from one moment to another.
    fn walked(from: i64, until: i64) -> Recorded {
        Recorded {
            steps: vec![Sample {
                start: from,
                end: Some(until),
                thousandths: (until - from) / 60 * 1000,
                source: WATCH,
            }],
            ..Recorded::default()
        }
    }

    fn on_trip(first: &str, last: &str, stays: &[Stay], recorded: &Recorded) -> Vec<HealthDay> {
        let now = Timestamp::from_second(at("2030-01-01 00:00")).unwrap();
        let days = (day(first), day(last));
        let found = work_out(days, stays, now, recorded, &arrived("2030-01-01 00:00"));
        found.into_iter().map(|day| day.facts).collect()
    }

    #[test]
    fn days_on_a_trip_are_those_of_the_place() {
        // Landed at 9:00 in Lisbon, six hours ahead: that day has 18 hours.
        let lisbon = "Europe/Lisbon";
        let stays = flown("2026-12-20 09:00", lisbon);
        let from = at("2026-12-19 00:00");
        let until = there("2026-12-22 00:00", lisbon);
        let steps: Vec<_> = on_trip("2026-12-19", "2026-12-21", &stays, &walked(from, until))
            .iter()
            .map(|day| day.steps)
            .collect();
        assert_eq!(steps, [Some(24 * 60), Some(18 * 60), Some(24 * 60)]);
        assert_eq!(
            steps.iter().flatten().sum::<u32>() as i64,
            (until - from) / 60
        );

        // 23:30 to 7:30 there is one night, of the 21st. At home it would end on it at 1:30.
        let slept = |from: &str, to: &str| Recorded {
            sleep: vec![Stretch {
                start: there(from, lisbon),
                end: there(to, lisbon),
                stage: Stage::Core,
                source: WATCH,
            }],
            ..Recorded::default()
        };
        let nights = |recorded: &Recorded| -> Vec<Option<u32>> {
            let days = on_trip("2026-12-20", "2026-12-22", &stays, recorded);
            let asleep = |day: HealthDay| day.sleep.map(|night| night.asleep_min);
            days.into_iter().map(asleep).collect()
        };
        assert_eq!(
            nights(&slept("2026-12-20 23:30", "2026-12-21 07:30")),
            [None, Some(480), None]
        );
        // One that ends at 4:00 there would still be the day before at home.
        assert_eq!(
            nights(&slept("2026-12-21 23:00", "2026-12-22 04:00")),
            [None, None, Some(300)]
        );
        // Asleep at 5:00 there is before the morning.
        assert_eq!(
            nights(&slept("2026-12-21 05:00", "2026-12-21 07:00")),
            [None, Some(120), None]
        );
    }

    #[test]
    fn a_day_that_comes_twice_has_all_of_it_and_one_skipped_nothing() {
        // Up at 1:00 on the 20th in Chicago, which is 21:00 on the 19th in Honolulu.
        let honolulu = "Pacific/Honolulu";
        let stays = flown("2026-12-19 21:00", honolulu);
        let (from, until) = (at("2026-12-19 00:00"), there("2026-12-21 00:00", honolulu));
        let days = on_trip("2026-12-19", "2026-12-20", &stays, &walked(from, until));
        let steps: Vec<_> = days.iter().map(|day| day.steps).collect();
        assert_eq!(steps, [Some(27 * 60), Some(25 * 60)]);

        // 23:30 on the 19th in Midway is 0:30 on the 21st in Kiritimati: there was no 20th.
        let mut stays = flown("2026-12-21 00:30", "Pacific/Kiritimati");
        stays[0].zone = TimeZone::get("Pacific/Midway").unwrap();
        let landed = stays[1].since;
        let days = on_trip(
            "2026-12-19",
            "2026-12-21",
            &stays,
            &walked(landed - 60 * 60, landed + 600),
        );
        let steps: Vec<_> = days.iter().map(|day| (day.steps, day.partial)).collect();
        let expected = [(Some(60), false), (None, false), (Some(10), false)];
        assert_eq!(steps, expected);
    }

    #[test]
    fn a_night_belongs_to_the_morning_and_has_its_stages() {
        let recorded = Recorded {
            sleep: vec![
                // The Watch, with time awake at both ends and in the middle.
                slept("2026-12-19 22:50", "2026-12-19 23:00", Stage::Awake, WATCH),
                slept("2026-12-19 23:00", "2026-12-20 02:00", Stage::Core, WATCH),
                slept("2026-12-20 02:00", "2026-12-20 03:00", Stage::Deep, WATCH),
                slept("2026-12-20 03:00", "2026-12-20 03:20", Stage::Awake, WATCH),
                slept("2026-12-20 03:20", "2026-12-20 04:50", Stage::Rem, WATCH),
                slept("2026-12-20 05:30", "2026-12-20 06:30", Stage::Core, WATCH),
                slept("2026-12-20 06:30", "2026-12-20 06:40", Stage::Awake, WATCH),
                // An app that takes all the time in bed for sleep.
                slept("2026-12-19 22:30", "2026-12-20 07:00", Stage::Asleep, PHONE),
                // A nap both have.
                slept("2026-12-20 14:00", "2026-12-20 14:40", Stage::Core, WATCH),
                slept("2026-12-20 14:05", "2026-12-20 14:45", Stage::Asleep, PHONE),
            ],
            ..Recorded::default()
        };
        let days = facts("2026-12-19", "2026-12-21", &recorded);
        assert_eq!((&days[0].sleep, &days[2].sleep), (&None, &None));
        let night = days[1].sleep.clone().unwrap();
        assert_eq!(night.fell_asleep_at.as_second(), at("2026-12-19 23:00"));
        assert_eq!(night.woke_at.as_second(), at("2026-12-20 06:30"));
        assert_eq!((night.asleep_min, night.nap_min), (390, 40));
        let stages = Stages {
            core_min: 240,
            deep_min: 60,
            rem_min: 90,
            awake_min: 20,
        };
        assert_eq!(night.stages, Some(stages));
    }

    #[test]
    fn a_watch_worn_for_an_hour_does_not_hide_the_night() {
        let recorded = Recorded {
            sleep: vec![
                slept("2026-12-19 23:00", "2026-12-20 00:00", Stage::Core, WATCH),
                slept("2026-12-19 23:00", "2026-12-20 07:00", Stage::Asleep, PHONE),
            ],
            ..Recorded::default()
        };
        let night = one(&recorded).sleep.unwrap();
        assert_eq!((night.asleep_min, night.stages), (480, None));
    }

    #[test]
    fn a_nap_is_not_a_night_and_a_day_worker_still_has_one() {
        let nap = |from: &str, to: &str| {
            one(&Recorded {
                sleep: vec![slept(from, to, Stage::Asleep, WATCH)],
                ..Recorded::default()
            })
            .sleep
            .map(|night| night.asleep_min)
        };
        assert_eq!(nap("2026-12-20 15:00", "2026-12-20 16:00"), None);
        assert_eq!(nap("2026-12-20 09:00", "2026-12-20 15:00"), Some(360));
        // A short night is a night.
        assert_eq!(nap("2026-12-20 04:00", "2026-12-20 06:00"), Some(120));
    }

    #[test]
    fn a_night_that_may_go_on_is_not_told_yet() {
        let recorded = Recorded {
            sleep: vec![slept(
                "2026-12-19 23:00",
                "2026-12-20 06:00",
                Stage::Core,
                WATCH,
            )],
            ..Recorded::default()
        };
        let night_at = |now: &str| {
            let now = Timestamp::from_second(at(now)).unwrap();
            let days = (day("2026-12-20"), day("2026-12-20"));
            let mut found = work_out(days, &at_home(), now, &recorded, &Arrivals::new());
            found.remove(0).facts.sleep
        };
        assert_eq!(night_at("2026-12-20 06:30"), None);
        assert_eq!(night_at("2026-12-20 07:00").unwrap().asleep_min, 420);
    }

    #[test]
    fn a_workout_is_not_most_of_the_average_heart_rate() {
        let mut beats: Vec<Sample> = (0..12)
            .map(|hour| sample(&format!("2026-12-20 {:02}:00", hour + 6), 0, 60, WATCH))
            .collect();
        // Every five seconds for five minutes.
        beats.extend((0..60).map(|n| Sample {
            start: at("2026-12-20 19:00") + n * 5,
            ..sample("2026-12-20 19:00", 0, 150, WATCH)
        }));
        let facts = one(&Recorded {
            heart_rate: beats,
            ..Recorded::default()
        });
        let expected = HeartRate {
            lowest: 60,
            average: 67,
            highest: 150,
        };
        assert_eq!(facts.heart_rate, Some(expected));
    }

    #[test]
    fn resting_heart_rate_is_the_latest_and_variability_the_average_of_what_was_worn() {
        let facts = one(&Recorded {
            heart_rate: vec![sample("2026-12-20 10:00", 0, 90, WATCH)],
            resting_heart_rate: vec![
                sample("2026-12-20 00:00", 23 * 60, 54, WATCH),
                sample("2026-12-20 00:00", 12 * 60, 57, WATCH),
                sample("2026-12-20 00:00", 24 * 60, 61, PHONE),
            ],
            hrv: vec![
                sample("2026-12-20 02:00", 1, 40, WATCH),
                sample("2026-12-20 05:00", 1, 51, WATCH),
                sample("2026-12-20 05:00", 1, 90, PHONE),
            ],
            ..Recorded::default()
        });
        assert_eq!((facts.resting_bpm, facts.hrv_ms), (Some(54), Some(46)));
    }

    #[test]
    fn a_day_is_partial_until_something_later_has_arrived() {
        let recorded = Recorded {
            heart_rate: vec![sample("2026-12-19 10:00", 0, 90, WATCH)],
            steps: vec![
                sample("2026-12-18 10:00", 5, 90, WATCH),
                sample("2026-12-19 10:00", 5, 90, WATCH),
            ],
            ..Recorded::default()
        };
        let partial = |heart_rate: &str, steps: &str| -> Vec<bool> {
            let mut arrivals = arrived(heart_rate);
            arrivals.remove(&Kind::ActiveEnergy);
            arrivals.get_mut(&Kind::Steps).unwrap().newest = Some(at(steps));
            let now = Timestamp::from_second(at("2026-12-20 12:00")).unwrap();
            let days = (day("2026-12-18"), day("2026-12-20"));
            work_out(days, &at_home(), now, &recorded, &arrivals)
                .iter()
                .map(|day| day.facts.partial)
                .collect()
        };
        let whole = partial("2026-12-20 08:00", "2026-12-20 08:00");
        assert_eq!(whole, [false, false, true]);
        // Heart rate went on, but the phone hasn't sent yesterday's other steps.
        let behind = partial("2026-12-20 08:00", "2026-12-19 10:00");
        assert_eq!(behind, [false, true, true]);
        // Nothing at all since the 19th.
        let stopped = partial("2026-12-19 10:00", "2026-12-19 10:00");
        assert_eq!(stopped, [false, true, true]);
    }

    #[test]
    fn days_that_history_has_not_reached_are_unfinished_for_that_kind_only() {
        let recorded = Recorded {
            steps: vec![
                sample("2026-12-18 10:00", 5, 90, WATCH),
                sample("2026-12-20 10:00", 5, 90, WATCH),
            ],
            sleep: vec![slept(
                "2026-12-19 23:00",
                "2026-12-20 06:00",
                Stage::Core,
                WATCH,
            )],
            ..Recorded::default()
        };
        let mut arrivals = arrived("2030-01-01 00:00");
        arrivals.get_mut(&Kind::Steps).unwrap().up_to = Some(at("2026-12-19 08:00"));
        let days = worked_out("2026-12-18", "2026-12-20", &recorded, &arrivals);
        let unfinished: Vec<_> = days.iter().map(|day| day.unfinished.clone()).collect();
        assert_eq!(unfinished, [vec![], vec![Kind::Steps], vec![Kind::Steps]]);
        assert!(days[2].facts.partial && days[2].facts.sleep.is_some());
        // Half a night would look like a short one.
        let arrival = Arrival {
            up_to: Some(at("2026-12-20 03:00")),
            ..Arrival::default()
        };
        arrivals.insert(Kind::Sleep, arrival);
        let days = worked_out("2026-12-20", "2026-12-20", &recorded, &arrivals);
        assert_eq!(days[0].facts.sleep, None);
        // Dropped until noon of the 19th, and not sent again.
        let arrival = Arrival {
            dropped_until: Some(at("2026-12-19 12:00")),
            ..Arrival::default()
        };
        let arrivals = Arrivals::from_iter([(Kind::ExerciseMinutes, arrival)])
            .into_iter()
            .chain(arrived("2030-01-01 00:00"))
            .collect();
        let days = worked_out("2026-12-18", "2026-12-20", &recorded, &arrivals);
        let partial: Vec<_> = days.iter().map(|day| day.facts.partial).collect();
        assert_eq!(partial, [true, true, false]);
    }

    #[test]
    fn quiet_is_measured_by_the_owners_own_pauses() {
        let quiet = |kind: Kind, every: i64, count: i64, silent: i64| {
            let mut starts: Vec<i64> = (0..count).map(|n| n * every * HOUR).collect();
            let last = starts.last().copied().unwrap_or(0);
            is_unusually_quiet(kind, &mut starts, last, last + silent * HOUR)
        };
        // Hourly, so a day is the least.
        assert!(!quiet(Kind::HeartRate, 1, 400, 24));
        assert!(quiet(Kind::HeartRate, 1, 400, 25));
        // Nightly, and a weekly weight.
        assert!(!quiet(Kind::Sleep, 24, 20, 47));
        assert!(quiet(Kind::Sleep, 24, 20, 49));
        assert!(!quiet(Kind::Weight, 24 * 5, 5, 24 * 9));
        assert!(quiet(Kind::Weight, 24 * 5, 5, 24 * 11));
        // Too little to know what is usual.
        assert!(!quiet(Kind::Weight, 24, 3, 24 * 90));
        assert!(!quiet(Kind::Steps, 1, 3, 48));
        assert!(quiet(Kind::Steps, 1, 3, 49));
    }

    #[test]
    fn usual_needs_two_weeks_and_leaves_unfinished_days_out() {
        let mut days = worked_out(
            "2026-12-01",
            "2026-12-14",
            &Recorded::default(),
            &arrived("2030-01-01 00:00"),
        );
        for (steps, day) in (1..).zip(&mut days) {
            day.facts.steps = Some(steps * 1000);
        }
        let steps = UsualRange {
            low: 4250,
            middle: 7500,
            high: 10_750,
            days: 14,
        };
        let expected = Usual {
            steps: Some(steps),
            ..Usual::default()
        };
        assert_eq!(usual(&days), expected);
        // Another kind of that day may change what it likes.
        days[3].unfinished = vec![Kind::HeartRate];
        assert_eq!(usual(&days).steps, Some(steps));
        days[3].unfinished = vec![Kind::Steps];
        assert_eq!(usual(&days), Usual::default());
        assert_eq!(usual(&[]), Usual::default());
    }
}
