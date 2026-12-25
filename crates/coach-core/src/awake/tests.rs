use super::*;

const CHICAGO: &str = "America/Chicago";
const LISBON: &str = "Europe/Lisbon";

fn zone(name: &str) -> TimeZone {
    TimeZone::get(name).unwrap()
}

fn in_zone(text: &str, name: &str) -> Timestamp {
    let local: jiff::civil::DateTime = text.parse().unwrap();
    local.to_zoned_datetime(zone(name)).unwrap().timestamp()
}

/// March 2027 in Chicago, "2 01:30". Clocks go forward on the 14th.
fn at(text: &str) -> Timestamp {
    let (day, time) = text.split_once(' ').unwrap();
    in_zone(
        &format!("2027-03-{:02}T{time}", day.parse::<u8>().unwrap()),
        CHICAGO,
    )
}

fn night(from: &str, to: &str) -> Sleep {
    Sleep {
        fell_asleep: at(from),
        woke: at(to),
    }
}

fn time(text: &str) -> Time {
    text.parse().unwrap()
}

fn hours(asleep: &str, awake: &str) -> Option<Hours> {
    Hours::new(time(asleep), time(awake))
}

fn days(first: i8, last: i8) -> (Date, Date) {
    (
        Date::constant(2027, 3, first),
        Date::constant(2027, 3, last),
    )
}

fn up(nights: &[Sleep], signs: &[&str], usual: Option<Hours>, now: &str) -> Vec<StillUp> {
    let signs: Vec<Timestamp> = signs.iter().map(|text| at(text)).collect();
    still_up(
        nights,
        &signs,
        usual,
        |_| zone(CHICAGO),
        days(1, 20),
        at(now),
    )
}

/// The day the stretch a moment is in began on.
fn began(all: &[StillUp], moment: &str) -> Option<i8> {
    let found = all.iter().rfind(|one| one.holds(at(moment)));
    found.map(|one| one.day.day())
}

#[test]
fn an_evening_goes_on_after_midnight_until_the_owner_sleeps() {
    let nights = [night("1 03:00", "1 11:00"), night("2 03:10", "2 11:05")];
    let all = up(&nights, &[], None, "2 13:00");
    for moment in ["1 11:00", "1 23:59", "2 01:00", "2 03:09"] {
        assert_eq!(began(&all, moment), Some(1), "{moment}");
    }
    assert_eq!(began(&all, "2 11:05"), Some(2));
    assert_eq!(all[0].asleep.unwrap().at, at("2 03:10"));
    assert_eq!(all[0].woke.known, Known::Recorded);
    assert_eq!(all[1].asleep, None, "still up");
}

#[test]
fn a_night_in_two_parts_is_one_night() {
    let nights = [
        night("1 05:00", "1 14:00"),
        night("2 05:00", "2 08:30"),
        night("2 11:30", "2 14:00"),
    ];
    let all = up(&nights, &[], None, "2 20:00");
    assert_eq!(all.len(), 2);
    // Awake in the middle of it isn't being up for the day.
    assert_eq!(began(&all, "2 10:00"), Some(1));
    assert_eq!(began(&all, "2 14:30"), Some(2));
    assert_eq!(all[0].asleep.unwrap().at, at("2 05:00"));
}

#[test]
fn someone_who_sleeps_at_eleven_never_crosses_midnight() {
    let nights = [
        night("1 23:00", "2 07:00"),
        night("2 23:05", "3 07:00"),
        night("3 22:50", "4 06:50"),
    ];
    let all = up(&nights, &[], hours("23:00", "07:00"), "4 21:00");
    for (day, moment) in [
        (2, "2 07:30"),
        (2, "2 22:30"),
        (3, "3 12:00"),
        (4, "4 21:00"),
    ] {
        assert_eq!(began(&all, moment), Some(day), "{moment}");
    }
    // Without a watch the usual hours say the same, and early breakfast is still that day's.
    let all = up(&[], &["3 05:45"], hours("23:00", "07:00"), "4 21:00");
    for (day, moment) in [
        (2, "2 07:30"),
        (2, "2 22:30"),
        (3, "3 05:45"),
        (3, "3 12:00"),
    ] {
        assert_eq!(began(&all, moment), Some(day), "{moment}");
    }
    assert!(all.iter().all(|one| one.woke.known == Known::Usual));
}

#[test]
fn a_snack_moves_the_usual_bedtime_and_a_busy_night_had_no_sleep() {
    let usual = hours("03:00", "11:00");
    // Later than usual.
    let all = up(&[], &["2 04:20"], usual, "2 15:00");
    assert_eq!(began(&all, "2 04:20"), Some(1));
    assert_eq!(all[1].asleep, None);
    let of_monday = all.iter().find(|one| one.day.day() == 1).unwrap();
    assert_eq!(of_monday.asleep.unwrap().at, at("2 04:20"));
    // All night: no three quiet hours.
    let all = up(&[], &["2 04:00", "2 06:30", "2 09:00"], usual, "2 15:00");
    assert_eq!(began(&all, "2 14:00"), Some(1));
    assert!(all.last().unwrap().length(at("2 15:00")) > SignedDuration::from_hours(24));
    // And the sleep after it, when that is recorded.
    let nights = [night("1 03:00", "1 11:00"), night("2 20:00", "3 06:00")];
    let all = up(
        &nights,
        &["2 04:00", "2 06:30", "2 09:00"],
        usual,
        "3 12:00",
    );
    assert_eq!(began(&all, "2 19:00"), Some(1));
    assert_eq!(began(&all, "3 08:00"), Some(3));
}

#[test]
fn an_evening_lasts_until_sleep_and_never_past_noon() {
    let usual = hours("03:00", "11:00");
    let evening = |all: &[StillUp], moment: &str| {
        evening_of(all, at(moment), &zone(CHICAGO)).map(|day| day.day())
    };
    let all = up(&[], &["2 01:00"], usual, "2 15:00");
    assert_eq!(evening(&all, "1 23:59"), None, "its own day");
    assert_eq!(evening(&all, "2 01:00"), Some(1));
    assert_eq!(evening(&all, "2 11:30"), None);
    // No sleep at all: Tuesday is Tuesday from noon on.
    let all = up(&[], &["2 04:00", "2 06:30", "2 09:00"], usual, "2 15:00");
    assert_eq!(evening(&all, "2 10:00"), Some(1));
    assert_eq!(evening(&all, "2 14:00"), None);
    assert_eq!(evening(&[], "2 01:00"), None, "unknown");
}

#[test]
fn the_first_meal_is_breakfast_at_any_hour() {
    let hour = |woke: &str, now: &str| meal_hour(at(woke), at(now), &zone(CHICAGO));
    assert_eq!(hour("1 07:00", "1 07:30"), 7);
    assert_eq!(hour("1 07:00", "1 19:10"), 19);
    assert_eq!(hour("1 14:00", "1 14:30"), 8);
    assert_eq!(hour("1 14:00", "1 18:00"), 12);
    assert_eq!(hour("1 14:00", "2 00:30"), 18);
    assert_eq!(hour("1 14:00", "2 09:00"), 23);
}

#[test]
fn a_nap_changes_nothing() {
    // `health_facts` doesn't call a nap a night, so it never gets here; the usual night before
    // and after it stand.
    let all = up(
        &[night("1 23:00", "2 07:00")],
        &[],
        hours("23:00", "07:00"),
        "2 18:00",
    );
    assert_eq!(began(&all, "2 17:00"), Some(2));
}

#[test]
fn without_a_night_or_usual_hours_nothing_is_said() {
    assert_eq!(up(&[], &["1 12:00"], None, "2 01:30"), []);
    // After one recorded night: that evening, and no further.
    let all = up(&[night("1 03:00", "1 11:00")], &[], None, "3 15:00");
    assert_eq!(began(&all, "2 01:30"), Some(1));
    assert_eq!(began(&all, "2 12:00"), None);
    assert_eq!(began(&all, "3 01:30"), None);
    // The next night was missed, so the one after it doesn't end this evening.
    let nights = [night("1 03:00", "1 11:00"), night("3 03:00", "3 11:00")];
    let all = up(&nights, &[], None, "3 15:00");
    assert_eq!(all[0].asleep, None);
    assert_eq!(began(&all, "2 12:00"), None);
    assert_eq!(began(&all, "3 12:00"), Some(3));
}

#[test]
fn a_sleep_that_arrives_later_corrects_what_the_usual_hours_said() {
    let usual = hours("03:00", "11:00");
    let before = up(&[], &["2 01:00"], usual, "2 12:00");
    assert_eq!(began(&before, "2 01:00"), Some(1));
    assert_eq!(began(&before, "2 11:30"), Some(2));
    // The owner went to bed early that night, and the snack was at the start of the new day.
    let after = up(
        &[night("1 17:00", "2 00:30")],
        &["2 01:00"],
        usual,
        "3 12:00",
    );
    assert_eq!(began(&after, "2 01:00"), Some(2));
    assert_eq!(
        after
            .iter()
            .find(|one| one.day.day() == 2)
            .unwrap()
            .woke
            .known,
        Known::Recorded
    );
}

#[test]
fn in_the_night_itself_quiet_hours_decide() {
    let usual = hours("23:00", "07:00");
    // Logging away at 1:30: still up. Nothing for hours, and then a page at 5:45: got up early.
    let late = up(&[], &["1 22:00", "2 00:40"], usual, "2 01:30");
    assert_eq!(began(&late, "2 01:30"), Some(1));
    let early = up(&[], &["1 22:00"], usual, "2 05:45");
    assert_eq!(began(&early, "2 05:45"), Some(2));
}

#[test]
fn clock_changes_and_trips_move_the_hours_with_the_owner() {
    // 2:00 to 3:00 doesn't exist on the 14th.
    let all = up(&[], &[], hours("02:30", "10:00"), "14 15:00");
    let last = all.last().unwrap();
    assert_eq!((last.day.day(), last.woke.at), (14, at("14 10:00")));
    assert_eq!(began(&all, "14 01:30"), Some(13));

    // From Chicago to Lisbon in the night of the 2nd: the usual hours are Lisbon's from there.
    let landed = at("2 23:00");
    let where_at = |moment: Timestamp| zone(if moment < landed { CHICAGO } else { LISBON });
    let now = in_zone("2027-03-04T00:30", LISBON);
    let all = still_up(&[], &[], hours("03:00", "11:00"), where_at, days(1, 5), now);
    let current = all.iter().rfind(|one| one.holds(now)).unwrap();
    assert_eq!(current.day.day(), 3);
    assert_eq!(current.woke.at, in_zone("2027-03-03T11:00", LISBON));
}

fn learned(nights: &[(&str, &str)]) -> Option<Learned> {
    let nights: Vec<_> = nights.iter().map(|(a, b)| (time(a), time(b))).collect();
    learn(&nights)
}

#[test]
fn times_around_midnight_have_their_middle_there() {
    let week = [
        ("23:40", "07:00"),
        ("00:20", "07:30"),
        ("23:50", "07:10"),
        ("00:10", "07:20"),
        ("00:00", "07:15"),
        ("23:30", "07:05"),
        ("00:30", "07:40"),
    ];
    assert_eq!(learned(&week[..6]), None, "too few");
    let found = learned(&week).unwrap();
    assert_eq!(found.asleep.middle, time("00:00"));
    assert_eq!(found.asleep.steady, Steady::Time);
    assert_eq!(found.hours(), hours("00:00", "07:15"));
}

#[test]
fn irregular_nights_are_a_range_or_vary() {
    let range = learned(&[
        ("01:00", "09:00"),
        ("04:00", "12:00"),
        ("02:00", "10:00"),
        ("05:00", "13:00"),
        ("03:00", "11:00"),
        ("01:30", "09:30"),
        ("04:30", "12:30"),
    ])
    .unwrap();
    assert_eq!(range.asleep.steady, Steady::Range);
    assert_eq!(
        (range.asleep.early, range.asleep.late),
        (time("01:45"), time("04:15"))
    );
    assert!(range.hours().is_some());

    // Day shifts and night shifts: no average of the two is ever true.
    let shifts: Vec<_> = [("23:00", "06:30"), ("08:00", "15:00")]
        .into_iter()
        .cycle()
        .take(14)
        .collect();
    let found = learned(&shifts).unwrap();
    assert_eq!(found.asleep.steady, Steady::Varies);
    assert_eq!(found.hours(), None);

    // Two weeks after the change only the new shift counts.
    let mut changed = shifts;
    changed.extend([("08:00", "15:00"); 14]);
    assert_eq!(learned(&changed).unwrap().hours(), hours("08:00", "15:00"));
}

#[test]
fn the_next_sleep_is_the_coming_one_or_the_one_it_is_time_for() {
    let usual = hours("03:00", "11:00").unwrap();
    let next = |now: &str| usual.next(at(now), &zone(CHICAGO)).unwrap();
    assert_eq!(next("1 20:00"), night("2 03:00", "2 11:00"));
    assert_eq!(next("2 01:30"), night("2 03:00", "2 11:00"));
    assert_eq!(next("2 04:00"), night("2 03:00", "2 11:00"));
    assert_eq!(next("2 12:00"), night("3 03:00", "3 11:00"));
    let early = hours("23:00", "07:00").unwrap();
    let next = early.next(at("1 20:00"), &zone(CHICAGO)).unwrap();
    assert_eq!(next, night("1 23:00", "2 07:00"));
    assert_eq!(hours("03:00", "04:00"), None);
}
