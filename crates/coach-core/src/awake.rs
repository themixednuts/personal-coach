//! "Still up": the time between two main sleeps, from waking to falling asleep. It may cross
//! midnight, and nothing about a day changes when it does: a day starts at midnight, and
//! everything keeps its own date and time. This only says what is true as well, that something
//! happened before the owner slept.
//!
//! - **Sleep that was recorded** decides, when there is some. Which sleep is the night, and which
//!   is a nap, is `health_facts`' rule. A night in two parts, up to four hours apart, is one night:
//!   the owner is up for good after the last part.
//! - **The usual hours** stand in for a night that wasn't recorded (`Known::Usual`), as far as the
//!   owner left time for it: whoever logged something at 1:00 slept after that, and without three
//!   quiet hours there was no sleep at all.
//! - **Neither**: nothing is known, so nothing is said. After a recorded night that lasts as long
//!   as a day usually does.
//!
//! It is worked out anew each time. When the sleep arrives later, it corrects this, and what was
//! logged stays as it is.

use jiff::{SignedDuration, Timestamp, ToSpan, civil::Date, civil::Time, tz::TimeZone};
use serde::{Deserialize, Serialize};

/// Nights before the hours are known, and how many of the latest ones they come from.
pub const ENOUGH_NIGHTS: usize = 7;
pub const LATEST_NIGHTS: usize = 14;

/// Two parts of one night are at most this far apart.
const SAME_NIGHT: SignedDuration = SignedDuration::from_hours(4);
/// Less quiet than this inside the usual hours wasn't the night's sleep.
const LEAST_SLEEP: SignedDuration = SignedDuration::from_hours(3);
/// How long after a recorded night the owner is surely still up, when nothing else is known.
const SURELY_UP: SignedDuration = SignedDuration::from_hours(18);
/// More than this between two recorded nights, and one in between is missing.
const NIGHT_MISSING: SignedDuration = SignedDuration::from_hours(24);

const DAY_MINUTES: i32 = 24 * 60;
/// Half of the nights within this is a time to name; within twice that, a range.
const STEADY: i32 = 2 * 60;

/// A main sleep that was recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sleep {
    pub fell_asleep: Timestamp,
    pub woke: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Known {
    /// Apple Health has the sleep.
    Recorded,
    /// By the usual hours, until a sleep is recorded.
    Usual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Edge {
    pub at: Timestamp,
    pub known: Known,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StillUp {
    /// The day it began, where the owner was.
    pub day: Date,
    pub woke: Edge,
    /// `None`: the owner is still up, or nobody knows.
    pub asleep: Option<Edge>,
    /// Nothing is said about what comes after.
    #[serde(skip)]
    until: Timestamp,
}

impl StillUp {
    /// Whether a moment belongs to it. One in the middle of a night, or between its two parts,
    /// does: the owner isn't up for the next day yet.
    pub fn holds(&self, at: Timestamp) -> bool {
        self.woke.at <= at && at < self.until
    }

    /// How long it lasted, or lasts at `now`.
    pub fn length(&self, now: Timestamp) -> SignedDuration {
        let end = self.asleep.map_or(now, |edge| edge.at);
        end.duration_since(self.woke.at)
    }
}

/// When the owner usually sleeps, by the clock where they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hours {
    pub asleep: Time,
    pub awake: Time,
}

impl Hours {
    /// `None` when there isn't room for a night in them.
    pub fn new(asleep: Time, awake: Time) -> Option<Self> {
        let hours = Self { asleep, awake };
        let length = (minute(awake) - minute(asleep)).rem_euclid(DAY_MINUTES);
        (180..=16 * 60).contains(&length).then_some(hours)
    }

    /// The usual sleep that ends on a day.
    fn on(&self, day: Date, zone: &TimeZone) -> Option<Sleep> {
        let began = if self.asleep < self.awake {
            day
        } else {
            day.yesterday().ok()?
        };
        let at = |day: Date, time: Time| {
            let at = day.to_datetime(time).to_zoned_datetime(zone.clone());
            at.ok().map(|at| at.timestamp())
        };
        Some(Sleep {
            fell_asleep: at(began, self.asleep)?,
            woke: at(day, self.awake)?,
        })
    }

    /// The usual sleep that is next, or that it is time for.
    pub fn next(&self, now: Timestamp, zone: &TimeZone) -> Option<Sleep> {
        let today = now.to_zoned_datetime(zone.clone()).date();
        [today.yesterday().ok()?, today, today.tomorrow().ok()?]
            .into_iter()
            .chain(today.tomorrow().ok()?.tomorrow().ok())
            .filter_map(|day| self.on(day, zone))
            .find(|sleep| sleep.woke > now)
    }
}

/// The times the owner was up, oldest first, for the days from `first` to `last`.
///
/// `signs` are moments the owner surely was awake: they logged something. `zone_at` is where the
/// owner was.
pub fn still_up(
    nights: &[Sleep],
    signs: &[Timestamp],
    hours: Option<Hours>,
    zone_at: impl Fn(Timestamp) -> TimeZone,
    (first, last): (Date, Date),
    now: Timestamp,
) -> Vec<StillUp> {
    let mut sleeps: Vec<(Sleep, Known)> = whole_nights(nights)
        .into_iter()
        .map(|night| (night, Known::Recorded))
        .collect();
    if let Some(hours) = hours {
        let mut signs = signs.to_vec();
        signs.sort_unstable();
        let recorded = sleeps.clone();
        let usual = first
            .series(1.day())
            .take_while(|day| *day <= last)
            .filter_map(|day| {
                let noon = day.at(12, 0, 0, 0).to_zoned_datetime(TimeZone::UTC).ok()?;
                hours.on(day, &zone_at(noon.timestamp()))
            })
            .filter(|usual| {
                !recorded
                    .iter()
                    .any(|(night, _)| is_same_night(night, usual))
            })
            .filter_map(|usual| quiet(usual, &signs, now));
        sleeps.extend(usual.map(|sleep| (sleep, Known::Usual)));
        sleeps.sort_by_key(|(sleep, _)| sleep.woke);
    }
    (0..sleeps.len())
        .map(|at| {
            let (sleep, known) = sleeps[at];
            let woke = Edge {
                at: sleep.woke,
                known,
            };
            let missing = |next: &Sleep| {
                hours.is_none() && next.fell_asleep.duration_since(sleep.woke) > NIGHT_MISSING
            };
            let next = sleeps.get(at + 1).filter(|(next, _)| !missing(next));
            StillUp {
                day: woke.at.to_zoned_datetime(zone_at(woke.at)).date(),
                woke,
                asleep: next.map(|(next, known)| Edge {
                    at: next.fell_asleep,
                    known: *known,
                }),
                until: match next {
                    Some((next, _)) => next.woke,
                    // The usual hours would have said when it ended.
                    None if hours.is_some() => Timestamp::MAX,
                    None => sleep.woke + SURELY_UP,
                },
            }
        })
        .collect()
}

/// The day whose evening a moment in the night or the morning after it still belongs to: the owner
/// has been up since. From noon on nobody calls it that any more, also after a night without
/// sleep.
pub fn evening_of(all: &[StillUp], at: Timestamp, zone: &TimeZone) -> Option<Date> {
    let local = at.to_zoned_datetime(zone.clone());
    let before = local.date().yesterday().ok()?;
    let up = all.iter().rfind(|one| one.holds(at))?;
    (local.hour() < 12 && up.day == before).then_some(before)
}

/// The hour to pick a meal by. Someone up between 4:00 and 10:00 goes by the clock. For anyone else
/// the first meal is breakfast, whatever the clock says.
pub fn meal_hour(woke: Timestamp, now: Timestamp, zone: &TimeZone) -> i8 {
    let hour = |at: Timestamp| at.to_zoned_datetime(zone.clone()).hour();
    if (4..10).contains(&hour(woke)) {
        return hour(now);
    }
    let up = now.duration_since(woke).as_hours().clamp(0, 15);
    8 + up as i8
}

/// Nights in two parts as one.
fn whole_nights(nights: &[Sleep]) -> Vec<Sleep> {
    let mut nights = nights.to_vec();
    nights.sort_by_key(|night| night.fell_asleep);
    let mut whole: Vec<Sleep> = Vec::with_capacity(nights.len());
    for night in nights {
        match whole.last_mut() {
            Some(last) if night.fell_asleep.duration_since(last.woke) <= SAME_NIGHT => {
                last.woke = last.woke.max(night.woke);
            }
            _ => whole.push(night),
        }
    }
    whole
}

fn middle(sleep: &Sleep) -> Timestamp {
    sleep.fell_asleep + sleep.woke.duration_since(sleep.fell_asleep) / 2
}

fn is_same_night(night: &Sleep, usual: &Sleep) -> bool {
    middle(night).duration_since(middle(usual)).abs() < SignedDuration::from_hours(12)
}

/// The usual sleep as far as the owner can have slept it: its longest time without a sign.
fn quiet(usual: Sleep, signs: &[Timestamp], now: Timestamp) -> Option<Sleep> {
    let end = usual.woke.min(now);
    let inside = signs
        .iter()
        .copied()
        .filter(|at| usual.fell_asleep < *at && *at < end);
    let mut since = usual.fell_asleep;
    let mut longest: Option<Sleep> = None;
    for until in inside.chain([end]) {
        let length = until.duration_since(since);
        let best = longest.map_or(SignedDuration::ZERO, |sleep| {
            sleep.woke.duration_since(sleep.fell_asleep)
        });
        if length >= LEAST_SLEEP && length > best {
            longest = Some(Sleep {
                fell_asleep: since,
                woke: until,
            });
        }
        since = until;
    }
    longest
}

// ---- Usual hours ----

/// A time of day and how much it differs: half of the nights lie from `early` to `late`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClockRange {
    #[serde(serialize_with = "clock")]
    pub early: Time,
    #[serde(serialize_with = "clock")]
    pub middle: Time,
    #[serde(serialize_with = "clock")]
    pub late: Time,
    pub steady: Steady,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Steady {
    /// `middle` says it.
    Time,
    /// Between `early` and `late`.
    Range,
    /// No time is usual.
    Varies,
}

fn clock<S: serde::Serializer>(time: &Time, to: S) -> Result<S::Ok, S::Error> {
    to.collect_str(&time.strftime("%H:%M"))
}

/// What the latest nights say.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Learned {
    pub asleep: ClockRange,
    pub awake: ClockRange,
    pub nights: usize,
}

impl Learned {
    /// `None` for someone who sleeps at other times all the while.
    pub fn hours(&self) -> Option<Hours> {
        let varies = [self.asleep, self.awake].map(|range| range.steady == Steady::Varies);
        if varies.contains(&true) {
            return None;
        }
        Hours::new(self.asleep.middle, self.awake.middle)
    }
}

/// The usual hours from recorded nights, oldest first, each by the clock where the owner slept.
/// `None` until there are enough.
pub fn learn(nights: &[(Time, Time)]) -> Option<Learned> {
    if nights.len() < ENOUGH_NIGHTS {
        return None;
    }
    let latest = &nights[nights.len().saturating_sub(LATEST_NIGHTS)..];
    Some(Learned {
        asleep: typical(latest.iter().map(|(asleep, _)| *asleep))?,
        awake: typical(latest.iter().map(|(_, awake)| *awake))?,
        nights: latest.len(),
    })
}

fn minute(time: Time) -> i32 {
    i32::from(time.hour()) * 60 + i32::from(time.minute())
}

/// 23:30 and 0:30 are an hour apart, so the clock is cut open where nobody ever is: in its longest
/// empty stretch.
fn typical(times: impl Iterator<Item = Time>) -> Option<ClockRange> {
    let mut minutes: Vec<i32> = times.map(minute).collect();
    minutes.sort_unstable();
    let count = minutes.len();
    let after = |at: usize| (minutes[(at + 1) % count] - minutes[at]).rem_euclid(DAY_MINUTES);
    let last = (0..count).max_by_key(|at| after(*at))?;
    let first = minutes[(last + 1) % count];
    let mut along: Vec<i32> = (minutes.iter())
        .map(|minute| (minute - first).rem_euclid(DAY_MINUTES))
        .collect();
    along.sort_unstable();
    let quarter = |quarters: usize| {
        let place = quarters * (count - 1);
        let part = (place % 4) as i32;
        (along[place / 4] * (4 - part) + along[place.div_ceil(4)] * part + 2) / 4
    };
    let time = |along: i32| {
        // To five minutes: a median isn't more exact than that.
        let minute = ((first + along + 2) / 5 * 5).rem_euclid(DAY_MINUTES);
        Time::new((minute / 60) as i8, (minute % 60) as i8, 0, 0).ok()
    };
    let spread = quarter(3) - quarter(1);
    Some(ClockRange {
        early: time(quarter(1))?,
        middle: time(quarter(2))?,
        late: time(quarter(3))?,
        steady: match spread {
            ..=STEADY => Steady::Time,
            _ if spread <= 2 * STEADY => Steady::Range,
            _ => Steady::Varies,
        },
    })
}

#[cfg(test)]
mod tests;
