//! Apple Health data an iPhone posts, read into typed readings. Either of two apps sends it, and
//! each has its own format:
//!
//! - `app`: Actually Free Health Data, from the App Store. It keeps itself up to date and also
//!   says what was deleted.
//! - `shortcuts`: a shortcut the owner builds in Apple's Shortcuts app.
//!
//! Nothing is guessed: what doesn't have one clear meaning is refused with the reason.
//!
//! To take another kind: add a `Kind` here, read it in `app`, and say where it is stored in
//! coach-server's `health::import`. Until then it is held as it came (`app::Held`).

use jiff::{SignedDuration, Timestamp};
use serde::Deserialize;
use uuid::Uuid;

use crate::body::{parse_weight_kg, parse_weight_lb};

pub mod app;
mod shortcuts;

/// How far ahead of the server a phone's clock may be.
const CLOCK_SLACK: SignedDuration = SignedDuration::from_mins(5);
const LONGEST_WORKOUT: SignedDuration = SignedDuration::from_hours(7 * 24);
const MOST_KCAL: f64 = 30_000.0;
const MOST_BPM: f64 = 300.0;
const MOST_METRES: f64 = 2_000_000.0;
/// Refusals spelled out in a report; a phone's notification has little room.
const REASONS_SHOWN: usize = 3;
/// What a shortcut's owner can change about a date. A report says it once.
const DATE_FIX: &str = "In the shortcut, set the date's format to ISO 8601 and turn on its time.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Weight,
    Workout,
    Sleep,
    HeartRate,
    RestingHeartRate,
    HeartRateVariability,
    Steps,
    ActiveEnergy,
    ExerciseMinutes,
}

impl Kind {
    pub const ALL: [Self; 9] = [
        Self::Weight,
        Self::Workout,
        Self::Sleep,
        Self::HeartRate,
        Self::RestingHeartRate,
        Self::HeartRateVariability,
        Self::Steps,
        Self::ActiveEnergy,
        Self::ExerciseMinutes,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Weight => "weight",
            Self::Workout => "workout",
            Self::Sleep => "sleep_analysis",
            Self::HeartRate => "heart_rate",
            Self::RestingHeartRate => "resting_heart_rate",
            Self::HeartRateVariability => "heart_rate_variability",
            Self::Steps => "step_count",
            Self::ActiveEnergy => "active_energy",
            Self::ExerciseMinutes => "apple_exercise_time",
        }
    }

    /// The one unit of a kind that is a plain number over time. The others have their own shape.
    pub fn unit(self) -> Option<&'static str> {
        match self {
            Self::HeartRate | Self::RestingHeartRate => Some("count/min"),
            Self::HeartRateVariability => Some("ms"),
            Self::Steps => Some("count"),
            Self::ActiveEnergy => Some("kcal"),
            Self::ExerciseMinutes => Some("min"),
            Self::Weight | Self::Workout | Self::Sleep => None,
        }
    }

    fn count(self, n: usize) -> String {
        let one = match self {
            Self::Weight => "weight",
            Self::Workout => "workout",
            Self::Sleep => "sleep reading",
            Self::HeartRate => "heart rate reading",
            Self::RestingHeartRate => "resting heart rate reading",
            Self::HeartRateVariability => "heart rate variability reading",
            Self::Steps => "step reading",
            Self::ActiveEnergy => "active energy reading",
            Self::ExerciseMinutes => "exercise reading",
        };
        format!("{n} {one}{}", if n == 1 { "" } else { "s" })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WeightReading {
    /// Apple Health's own identifier. Shortcuts gives none.
    pub id: Option<String>,
    pub measured_at: Timestamp,
    pub weight_tenths_lb: u32,
    pub source: Option<String>,
}

/// A measure that didn't arrive is `None`, never zero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkoutReading {
    /// Apple Health's own identifier.
    pub id: String,
    /// What Apple Health calls it ("Running").
    pub activity: String,
    pub started_at: Timestamp,
    pub ended_at: Timestamp,
    pub active_kcal: Option<u32>,
    pub avg_bpm: Option<u32>,
    pub max_bpm: Option<u32>,
    pub distance_m: Option<u32>,
    pub source: Option<String>,
}

/// One number over a stretch of time, in its kind's `unit`. Times are in whole seconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Measured {
    pub id: Uuid,
    pub started_at: Timestamp,
    /// `None`: it is of one moment.
    pub ended_at: Option<Timestamp>,
    /// In thousandths, which is as fine as the app sends it.
    pub thousandths: i64,
    pub source: Option<String>,
}

/// One stretch of one night, as one device saw it. In whole seconds, like `Measured`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SleepStretch {
    pub id: Uuid,
    pub started_at: Timestamp,
    pub ended_at: Timestamp,
    /// "inBed", "asleep", "core", "deep", "rem", "awake", or a later word of the app's.
    pub stage: String,
    pub source: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Readings {
    Weight(Vec<WeightReading>),
    Workout(Vec<WorkoutReading>),
    Measured(Vec<Measured>),
    Sleep(Vec<SleepStretch>),
}

impl Readings {
    fn is_empty(&self) -> bool {
        match self {
            Self::Weight(readings) => readings.is_empty(),
            Self::Workout(readings) => readings.is_empty(),
            Self::Measured(readings) => readings.is_empty(),
            Self::Sleep(readings) => readings.is_empty(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// How a report names it: its place in the request, or its time.
    pub which: String,
    pub reason: String,
}

/// What a request says about one kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Batch {
    pub kind: Kind,
    pub readings: Readings,
    /// Apple Health's identifiers of what was deleted there.
    pub deleted: Vec<String>,
    pub refused: Vec<Refusal>,
    /// Optional values that couldn't be read; their samples were kept without them.
    pub left_out: Vec<String>,
}

impl Batch {
    /// The oldest moment in a full page of history, which more of this kind will follow. The app
    /// doesn't say so, but it asks Apple Health for as many records as its batch size (50 to 5000
    /// in steps of 50, normally 500) until it gets fewer.
    pub fn more_follows(&self, now: Timestamp) -> Option<Timestamp> {
        const STEP: usize = 50;
        const NORMAL: usize = 500;
        let starts: Vec<Timestamp> = match &self.readings {
            Readings::Weight(all) => all.iter().map(|one| one.measured_at).collect(),
            Readings::Workout(all) => all.iter().map(|one| one.started_at).collect(),
            Readings::Measured(all) => all.iter().map(|one| one.started_at).collect(),
            Readings::Sleep(all) => all.iter().map(|one| one.started_at).collect(),
        };
        let count = starts.len() + self.refused.len();
        let oldest = starts.into_iter().min()?;
        let is_history = now.duration_since(oldest) > SignedDuration::from_hours(24);
        (count > 0 && count.is_multiple_of(STEP) && (count >= NORMAL || is_history))
            .then_some(oldest)
    }

    fn empty(kind: Kind) -> Self {
        Self {
            kind,
            readings: match kind {
                Kind::Weight => Readings::Weight(Vec::new()),
                Kind::Workout => Readings::Workout(Vec::new()),
                Kind::Sleep => Readings::Sleep(Vec::new()),
                Kind::HeartRate
                | Kind::RestingHeartRate
                | Kind::HeartRateVariability
                | Kind::Steps
                | Kind::ActiveEnergy
                | Kind::ExerciseMinutes => Readings::Measured(Vec::new()),
            },
            deleted: Vec::new(),
            refused: Vec::new(),
            left_out: Vec::new(),
        }
    }
}

/// A request that can't be read at all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unreadable {
    pub kind: Option<Kind>,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sent {
    App(app::Page),
    Shortcut(Batch),
}

/// Reads one request. `now` is the server's clock: a sample can't be from the future.
pub fn read(body: &[u8], now: Timestamp) -> Result<Sent, Unreadable> {
    /// Only the app names its format.
    #[derive(Deserialize)]
    struct Format {
        schema: String,
    }
    match serde_json::from_slice(body) {
        Ok(Format { schema }) => app::read(&schema, body, now).map(Sent::App),
        Err(_) => shortcuts::read(body, now).map(Sent::Shortcut),
    }
}

// ---- The report ----

/// What became of the readings and deletions that were accepted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub added: usize,
    /// Already here, and Apple Health now says something else.
    pub updated: usize,
    pub already_there: usize,
    /// The owner removed these here, so they stay removed.
    pub kept_removed: usize,
    /// Removed now, because they were deleted in Apple Health.
    pub deleted: usize,
    /// Copies that came after Apple Health had said they were deleted.
    pub late: usize,
}

impl Counts {
    /// Readings that found their place. A deletion isn't one.
    pub fn accepted(&self) -> usize {
        self.added + self.updated + self.already_there + self.kept_removed + self.late
    }
}

/// The outcome in plain words, for the phone's screen and for Settings.
pub fn report(kind: Kind, counts: &Counts, refused: &[Refusal], left_out: &[String]) -> String {
    let mut parts: Vec<String> = [
        (counts.added, "added."),
        (counts.updated, "updated."),
        (counts.already_there, "already there."),
        (counts.kept_removed, "you removed earlier left out."),
        (counts.deleted, "removed: deleted in Apple Health."),
        (counts.late, "left out: deleted in Apple Health."),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, what)| format!("{} {what}", kind.count(n)))
    .collect();
    if !refused.is_empty() {
        let shown: Vec<String> = refused
            .iter()
            .take(REASONS_SHOWN)
            .map(|refusal| {
                let reason = refusal.reason.trim_end_matches(DATE_FIX).trim_end();
                format!("{}: {reason}", refusal.which)
            })
            .collect();
        parts.push(format!(
            "{} refused. {}",
            kind.count(refused.len()),
            shown.join(" ")
        ));
        if refused.len() > REASONS_SHOWN {
            parts.push(format!("And {} more.", refused.len() - REASONS_SHOWN));
        }
        // Once is enough, however many dates need it.
        if refused
            .iter()
            .any(|refusal| refusal.reason.ends_with(DATE_FIX))
        {
            parts.push(DATE_FIX.to_owned());
        }
    }
    parts.extend(left_out.iter().take(REASONS_SHOWN).cloned());
    if left_out.len() > REASONS_SHOWN {
        parts.push(format!(
            "And {} more values left out.",
            left_out.len() - REASONS_SHOWN
        ));
    }
    if parts.is_empty() {
        // Deletions of what never came here.
        parts.push("Nothing to change.".into());
    }
    parts.join(" ")
}

// ---- Values both formats have ----

/// The value as a report quotes it.
fn quoted(text: &str) -> String {
    let mut short: String = text.chars().filter(|c| !c.is_control()).take(40).collect();
    if text.chars().count() > 40 {
        short.push('…');
    }
    format!("“{short}”")
}

/// Collapsed whitespace, shortened to `max` characters; `None` when blank.
fn words(text: &str, max: usize) -> Option<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let text: String = words
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect();
    (!text.is_empty()).then_some(text)
}

/// Apple Health's identifier, a UUID. Its case says nothing, so both apps' copies are equal.
fn identifier(text: &str) -> Result<String, String> {
    let id = text.trim();
    if id.is_empty() || id.len() > 100 || id.chars().any(char::is_control) {
        return Err("Its “id” isn't an Apple Health identifier.".into());
    }
    Ok(id.to_ascii_uppercase())
}

fn possible(at: Timestamp, text: &str, latest: Timestamp) -> Result<Timestamp, String> {
    if at > latest {
        return Err(format!("The date {} is in the future.", quoted(text)));
    }
    if at < Timestamp::UNIX_EPOCH {
        return Err(format!("The date {} is before 1970.", quoted(text)));
    }
    Ok(at)
}

fn span(start: Timestamp, end: Timestamp) -> Result<(Timestamp, Timestamp), String> {
    if end <= start {
        return Err("It ends before it starts.".into());
    }
    if end.duration_since(start) > LONGEST_WORKOUT {
        return Err("It lasts more than a week.".into());
    }
    Ok((start, end))
}

/// In tenths of a pound.
fn body_weight(amount: f64, unit: &str) -> Result<u32, String> {
    match unit.to_lowercase().as_str() {
        "kg" => parse_weight_kg(amount),
        "g" => parse_weight_kg(amount / 1000.0),
        "lb" | "lbs" => parse_weight_lb(amount),
        "st" => parse_weight_lb(amount * 14.0),
        "" => return Err("The weight has no unit.".into()),
        _ => {
            return Err(format!(
                "{} isn't a weight unit Personal Coach knows. It takes kg, g, lb or st.",
                quoted(unit)
            ));
        }
    }
    .map_err(|_| format!("{amount} {unit} isn't a likely body weight."))
}

/// A whole number of at least 1. Zero means nothing was measured. `shown` is it as it was sent.
fn whole(amount: f64, most: f64, shown: &str) -> Result<Option<u32>, String> {
    if amount == 0.0 {
        return Ok(None);
    }
    let rounded = amount.round().max(1.0);
    if !(amount > 0.0 && rounded <= most) {
        return Err(format!("{} isn't likely.", quoted(shown)));
    }
    Ok(Some(rounded as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_is_plain_words() {
        let counts = Counts {
            added: 1,
            already_there: 4,
            kept_removed: 1,
            deleted: 2,
            ..Counts::default()
        };
        let refused: Vec<Refusal> = (1..=5)
            .map(|place| Refusal {
                which: format!("Number {place}"),
                reason: "The weight has no unit.".into(),
            })
            .collect();
        assert_eq!(
            report(Kind::Weight, &counts, &refused[..1], &[]),
            "1 weight added. 4 weights already there. 1 weight you removed earlier left out. \
             2 weights removed: deleted in Apple Health. \
             1 weight refused. Number 1: The weight has no unit."
        );
        assert!(report(Kind::Weight, &counts, &refused, &[]).ends_with("And 2 more."));
        assert_eq!(
            report(Kind::Workout, &Counts::default(), &[], &[]),
            "Nothing to change."
        );

        let dates: Vec<Refusal> = (1..=2)
            .map(|place| Refusal {
                which: format!("Number {place}"),
                reason: format!("The date has no time. {DATE_FIX}"),
            })
            .collect();
        let said = report(Kind::Weight, &Counts::default(), &dates, &[]);
        assert_eq!(said.matches(DATE_FIX).count(), 1, "{said}");
    }
}
