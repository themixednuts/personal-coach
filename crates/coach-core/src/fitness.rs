//! Logged training sets.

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

/// Optional load in tenths of a pound (0–1500 lb, one decimal place).
pub fn parse_set_load(load_lb: &str) -> Result<Option<u16>, &'static str> {
    let load_lb = load_lb.trim();
    if load_lb.is_empty() {
        Ok(None)
    } else {
        parse_load(load_lb).map(Some).ok_or(
            "Enter a load from 0 to 1500 lb with at most one decimal place, or leave it blank.",
        )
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

/// A set logged against a library exercise (for example from a `training-context`
/// session).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibrarySet {
    pub request_id: Uuid,
    pub exercise_id: String,
    pub effort: SetEffort,
    pub load_tenths_lb: Option<u16>,
    /// See `parse_set_rpe`.
    pub rpe_tenths: Option<u8>,
    pub performed_at: Option<jiff::Timestamp>,
    pub workout_session_id: Option<Uuid>,
}

fn parse_load(load: &str) -> Option<u16> {
    parse_tenths(load).filter(|tenths| *tenths <= 15000)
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
        assert_eq!(parse_set_load(""), Ok(None));
        assert_eq!(parse_set_load("135"), Ok(Some(1350)));
        assert_eq!(parse_set_load("22.5"), Ok(Some(225)));
        assert_eq!(parse_set_load("1500.0"), Ok(Some(15000)));
        for load in ["1500.1", "22.25", "-5", "abc"] {
            assert!(parse_set_load(load).is_err(), "{load}");
        }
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
