//! A workout while it goes on: when it counts as paused, and which part of it was training.

use jiff::{SignedDuration, Timestamp};

/// Left alone this long, a workout counts as paused also for someone who turned that off: nobody
/// trains for hours without a set.
const LEFT_OPEN: SignedDuration = SignedDuration::from_hours(3);
/// Paused longer than this, it is more likely over than going on.
const LEFT: SignedDuration = SignedDuration::from_hours(1);

/// How long the warm-up takes that comes before the first set.
pub fn warm_up_sec(minutes: u16, include_warmup: bool) -> u32 {
    if include_warmup {
        super::budget::warm_up_sec(minutes)
    } else {
        0
    }
}

/// When a workout with nothing done since `last` pauses by itself: after the rest it had coming,
/// and `after_min` minutes more.
pub fn pauses_at(last: Timestamp, rest_sec: u32, after_min: Option<u16>) -> Timestamp {
    let alone = match after_min {
        Some(minutes) => {
            SignedDuration::from_secs(i64::from(rest_sec))
                + SignedDuration::from_mins(minutes.into())
        }
        None => LEFT_OPEN,
    };
    last.checked_add(alone).unwrap_or(Timestamp::MAX)
}

/// Whether a workout that paused at `at` was probably left there.
pub fn is_left(at: Timestamp, now: Timestamp) -> bool {
    now > left_after(at)
}

/// Until when a workout that paused at `at` probably still goes on.
pub fn left_after(at: Timestamp) -> Timestamp {
    at.checked_add(LEFT).unwrap_or(Timestamp::MAX)
}

/// The parts of `start..end` that aren't in a pause, in order.
pub fn trained(
    start: Timestamp,
    end: Timestamp,
    pauses: impl IntoIterator<Item = (Timestamp, Timestamp)>,
) -> Vec<(Timestamp, Timestamp)> {
    let mut pauses: Vec<_> = pauses.into_iter().collect();
    pauses.sort_unstable();
    let mut parts = Vec::new();
    let mut from = start;
    for (paused, resumed) in pauses {
        let until = paused.min(end);
        if until > from {
            parts.push((from, until));
        }
        from = from.max(resumed);
    }
    if end > from || parts.is_empty() {
        parts.push((from.min(end), end));
    }
    parts
}

pub fn length(parts: &[(Timestamp, Timestamp)]) -> SignedDuration {
    (parts.iter()).fold(SignedDuration::ZERO, |sum, (from, to)| {
        sum + to.duration_since(*from)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(time: &str) -> Timestamp {
        format!("2026-12-05T{time}:00Z").parse().unwrap()
    }

    #[test]
    fn it_pauses_after_the_rest_and_the_minutes_the_owner_chose() {
        assert_eq!(pauses_at(at("15:51"), 60, Some(5)), at("15:57"));
        assert_eq!(pauses_at(at("15:51"), 120, Some(10)), at("16:03"));
        assert_eq!(pauses_at(at("15:51"), 120, None), at("18:51"));
        assert!(!is_left(at("15:57"), at("16:57")));
        assert!(is_left(at("15:57"), at("16:58")));
    }

    #[test]
    fn pauses_are_no_training() {
        let minutes = |start: &str, end: &str, pauses: &[(&str, &str)]| {
            let pauses = pauses.iter().map(|(from, to)| (at(from), at(to)));
            length(&trained(at(start), at(end), pauses)).as_mins()
        };
        assert_eq!(minutes("10:00", "11:00", &[]), 60);
        assert_eq!(minutes("10:00", "11:00", &[("10:20", "10:50")]), 30);
        assert_eq!(
            minutes("10:00", "11:00", &[("10:40", "10:50"), ("10:10", "10:20")]),
            40
        );
        // Over each other, before the start and after the end.
        assert_eq!(
            minutes("10:00", "11:00", &[("10:10", "10:30"), ("10:20", "10:40")]),
            30
        );
        assert_eq!(
            minutes("10:00", "11:00", &[("09:00", "10:10"), ("10:50", "12:00")]),
            40
        );
        assert_eq!(minutes("10:00", "11:00", &[("09:00", "12:00")]), 0);
        assert_eq!(minutes("10:00", "10:00", &[]), 0);
    }
}
