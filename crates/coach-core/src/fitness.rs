//! Logged training sets.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetEffort {
    Reps(u16),
    DurationSec(u16),
}

impl SetEffort {
    pub fn parse(reps: &str, duration_sec: &str) -> Result<Self, (&'static str, &'static str)> {
        let whole = |input: &str, max| {
            input
                .parse::<u16>()
                .ok()
                .filter(|value| (1..=max).contains(value))
        };
        match (reps.trim(), duration_sec.trim()) {
            ("", duration) if !duration.is_empty() => whole(duration, 3600)
                .map(Self::DurationSec)
                .ok_or(("durationSec", "Enter a hold of 1 to 3600 whole seconds.")),
            (reps, "") => whole(reps, 1000)
                .map(Self::Reps)
                .ok_or(("reps", "Enter a whole number of reps from 1 to 1000.")),
            _ => Err(("durationSec", "Enter reps or seconds, not both.")),
        }
    }

    pub fn columns(self) -> (Option<u16>, Option<u16>) {
        match self {
            Self::Reps(value) => (Some(value), None),
            Self::DurationSec(value) => (None, Some(value)),
        }
    }
}

/// Warm-up sets are kept in the history but count toward no total.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SetKind {
    #[default]
    Work,
    Warmup,
}

impl SetKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Work => "work",
            Self::Warmup => "warmup",
        }
    }
}

/// The side a one-sided set was for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Left,
    Right,
}

impl Side {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

/// How a load relates to the lifter's own weight: a vest adds to it, a band or an assisted
/// machine takes some off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LoadMode {
    Added,
    Assisted,
}

impl LoadMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Assisted => "assisted",
        }
    }
}

/// How many working sets these are. Warm-ups aren't any, and a left and a right set together
/// are one.
pub fn working_sets(sets: impl IntoIterator<Item = (SetKind, Option<Side>)>) -> usize {
    let (mut both, mut left, mut right) = (0, 0, 0);
    for (kind, side) in sets {
        match (kind, side) {
            (SetKind::Warmup, _) => {}
            (SetKind::Work, None) => both += 1,
            (SetKind::Work, Some(Side::Left)) => left += 1,
            (SetKind::Work, Some(Side::Right)) => right += 1,
        }
    }
    both + left.max(right)
}

/// Tenths of a pound in a kilogram: the international pound is exactly 0.45359237 kg (NIST
/// Special Publication 811, appendix B.8).
const TENTHS_LB_PER_KG: f64 = 10.0 / 0.453_592_37;
const MOST_TENTHS_LB: u16 = 15_000;

/// A load to the nearest tenth of a pound and, when it was typed in kilograms, exactly as typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetLoad {
    pub tenths_lb: u16,
    pub kg_hundredths: Option<u32>,
}

/// An optional load, in pounds or in kilograms: up to 1,500 lb (one decimal place) or its
/// 680 kg (two).
pub fn parse_set_load(
    load_lb: &str,
    load_kg: &str,
) -> Result<Option<SetLoad>, (&'static str, &'static str)> {
    match (load_lb.trim(), load_kg.trim()) {
        ("", "") => Ok(None),
        (lb, "") => parse_tenths(lb)
            .filter(|tenths| *tenths <= MOST_TENTHS_LB)
            .map(|tenths_lb| {
                Some(SetLoad {
                    tenths_lb,
                    kg_hundredths: None,
                })
            })
            .ok_or((
                "loadLb",
                "Enter a load from 0 to 1500 lb with at most one decimal place, or leave it blank.",
            )),
        ("", kg) => parse_hundredths(kg)
            .and_then(|hundredths| {
                let tenths = (f64::from(hundredths) / 100.0 * TENTHS_LB_PER_KG).round();
                (tenths <= f64::from(MOST_TENTHS_LB)).then_some(Some(SetLoad {
                    tenths_lb: tenths as u16,
                    kg_hundredths: Some(hundredths),
                }))
            })
            .ok_or((
                "loadKg",
                "Enter a load from 0 to 680 kg with at most two decimal places, or leave it blank.",
            )),
        _ => Err(("loadKg", "Enter pounds or kilograms, not both.")),
    }
}

/// The RPE the owner gave a set, in tenths (10-100, in steps of 5); blank means they gave
/// none. It is only ever their own entry: nothing estimates it or fills it in.
///
/// The scale is the resistance-training one, where 10 is a maximal effort with no repetitions
/// in reserve: Zourdos et al. 2016, "Novel Resistance Training-Specific Rating of Perceived
/// Exertion Scale Measuring Repetitions in Reserve", J Strength Cond Res 30(1):267-275,
/// figure 1 (<https://pubmed.ncbi.nlm.nih.gov/26049792/>). The paper names half steps from
/// 7.5 up; the owner chose them for the whole scale.
pub fn parse_set_rpe(rpe: &str) -> Result<Option<u8>, &'static str> {
    let rpe = rpe.trim();
    if rpe.is_empty() {
        return Ok(None);
    }
    parse_tenths(rpe)
        .and_then(|tenths| u8::try_from(tenths).ok())
        .filter(|tenths| (10..=100).contains(tenths) && tenths % 5 == 0)
        .map(Some)
        .ok_or("Enter an RPE from 1 to 10 in half steps, or leave it blank.")
}

/// What was done in one set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetResult {
    pub kind: SetKind,
    pub side: Option<Side>,
    pub effort: SetEffort,
    pub load: Option<SetLoad>,
    /// Only with a load.
    pub load_mode: Option<LoadMode>,
    /// See `parse_set_rpe`.
    pub rpe_tenths: Option<u8>,
}

/// A set logged against a library exercise (for example from a `training-context`
/// session).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibrarySet {
    pub request_id: Uuid,
    pub exercise_id: String,
    pub result: SetResult,
    pub performed_at: Option<jiff::Timestamp>,
    pub workout_session_id: Option<Uuid>,
}

/// A number of zero or more with at most two decimal places, in hundredths.
fn parse_hundredths(value: &str) -> Option<u32> {
    let (whole, decimal) = value.split_once('.').unwrap_or((value, "00"));
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    if !digits(whole) || !digits(decimal) || decimal.len() > 2 || whole.len() > 4 {
        return None;
    }
    let scale = if decimal.len() == 1 { 10 } else { 1 };
    Some(whole.parse::<u32>().ok()? * 100 + decimal.parse::<u32>().ok()? * scale)
}

/// A number of zero or more with at most one decimal place, in tenths.
fn parse_tenths(value: &str) -> Option<u16> {
    let (whole, decimal) = value.split_once('.').unwrap_or((value, "0"));
    if decimal.len() != 1 || !decimal.as_bytes()[0].is_ascii_digit() {
        return None;
    }
    whole
        .parse::<u16>()
        .ok()?
        .checked_mul(10)?
        .checked_add(decimal.parse::<u16>().ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_values_take_one_whole_effort_and_an_optional_load_in_tenths() {
        assert_eq!(SetEffort::parse(" 5 ", ""), Ok(SetEffort::Reps(5)));
        assert_eq!(SetEffort::parse("", "10"), Ok(SetEffort::DurationSec(10)));
        for (reps, duration) in [
            ("0", ""),
            ("1001", ""),
            ("2.5", ""),
            ("", "3601"),
            ("2", "2"),
        ] {
            assert!(
                SetEffort::parse(reps, duration).is_err(),
                "{reps} / {duration}"
            );
        }
    }

    #[test]
    fn a_load_keeps_the_kilograms_it_was_typed_in() {
        let pounds = |lb: &str| parse_set_load(lb, "").map(|load| load.map(|l| l.tenths_lb));
        assert_eq!(parse_set_load("", " "), Ok(None));
        assert_eq!(pounds("135"), Ok(Some(1350)));
        assert_eq!(pounds("22.5"), Ok(Some(225)));
        assert_eq!(pounds("1500.0"), Ok(Some(15000)));
        for load in ["1500.1", "22.25", "-5", "abc"] {
            assert!(pounds(load).is_err(), "{load}");
        }
        for (kg, hundredths, tenths_lb) in [
            ("20", 2000, 441),
            ("22.5", 2250, 496),
            ("1.25", 125, 28),
            ("0", 0, 0),
            ("680", 68000, 14991),
        ] {
            assert_eq!(
                parse_set_load("", kg),
                Ok(Some(SetLoad {
                    tenths_lb,
                    kg_hundredths: Some(hundredths)
                })),
                "{kg}"
            );
        }
        for load in ["681", "2.125", "-5", "1e2", ".", "5."] {
            assert!(parse_set_load("", load).is_err(), "{load}");
        }
        assert!(parse_set_load("45", "20").is_err());
    }

    /// Every half-kilogram plate step is a different number of tenths of a pound, so two loads
    /// that differ on the bar never read as the same.
    #[test]
    fn half_kilogram_steps_stay_apart_in_pounds() {
        let mut last = None;
        for half in 0..=1360_u32 {
            let kg = format!("{}.{}", half / 2, if half % 2 == 0 { 0 } else { 5 });
            let load = parse_set_load("", &kg).unwrap().unwrap();
            assert_eq!(load.kg_hundredths, Some(half * 50));
            assert!(last < Some(load.tenths_lb), "{kg}");
            last = Some(load.tenths_lb);
        }
    }

    #[test]
    fn warm_ups_are_not_working_sets_and_two_sides_are_one() {
        use SetKind::{Warmup, Work};
        let (left, right) = (Some(Side::Left), Some(Side::Right));
        assert_eq!(working_sets([]), 0);
        assert_eq!(working_sets([(Warmup, None), (Work, None)]), 1);
        assert_eq!(working_sets([(Work, left), (Work, right), (Work, left)]), 2);
        assert_eq!(working_sets([(Warmup, left), (Work, right)]), 1);
    }

    #[test]
    fn an_rpe_is_one_to_ten_in_half_steps_or_not_given() {
        assert_eq!(parse_set_rpe("  "), Ok(None));
        for (rpe, tenths) in [("1", 10), (" 8 ", 80), ("8.5", 85), ("10.0", 100)] {
            assert_eq!(parse_set_rpe(rpe), Ok(Some(tenths)), "{rpe}");
        }
        for rpe in ["0", "0.5", "8.3", "8.25", "10.5", "26.1", "-8", "hard"] {
            assert!(parse_set_rpe(rpe).is_err(), "{rpe}");
        }
    }
}
