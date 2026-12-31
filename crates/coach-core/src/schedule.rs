use std::{collections::HashSet, fmt::Display, future::Future};

use jiff::{
    SignedDuration, Timestamp,
    civil::{Date, DateTime},
    tz::TimeZone,
};
use serde::Serialize;

#[derive(Clone)]
pub struct ScheduleDay {
    pub date: Date,
    pub tomorrow: Date,
    pub zone: TimeZone,
    pub start: Timestamp,
    pub end: Timestamp,
}

impl ScheduleDay {
    pub fn new(date: Date, zone: TimeZone) -> Result<Self, jiff::Error> {
        let tomorrow = date.tomorrow()?;
        let start = date.to_zoned_datetime(zone.clone())?.timestamp();
        let end = tomorrow.to_zoned_datetime(zone.clone())?.timestamp();
        Ok(Self {
            date,
            tomorrow,
            zone,
            start,
            end,
        })
    }
}

pub trait ScheduleSource: Send + Sync + 'static {
    type Error: Display + Send + Sync + 'static;

    fn id(&self) -> &'static str;
    fn read(
        &self,
        day: &ScheduleDay,
    ) -> impl Future<Output = Result<Vec<ScheduleItem>, Self::Error>> + Send;
}

#[derive(Clone)]
pub struct ScheduleItem {
    /// The provider's stable identity for this occurrence, within that source.
    pub id: String,
    pub workspace: String,
    pub title: String,
    /// Factual sub-line from real stored state (never invented).
    pub reason: Option<String>,
    pub time: ScheduleTime,
    pub kind: ItemKind,
    pub done: bool,
    pub action: Option<AppAction>,
}

#[derive(Clone, Copy)]
pub enum ScheduleTime {
    Timed {
        start: Timestamp,
        end: Timestamp,
    },
    AllDay {
        start: Date,
        end_exclusive: Date,
    },
    Due {
        at: Timestamp,
    },
    DueOn {
        date: Date,
    },
    /// Some time in the evening of a day, like a dinner: nobody said when.
    Evening {
        date: Date,
    },
    /// Done, by the clock of the place it was done. It stays on that day wherever the owner is
    /// now, so it may be outside the day as this time zone has it.
    Did {
        at: DateTime,
        minutes: Option<i64>,
    },
    /// Planned on a day that is over, and nothing says that it was done.
    Unlogged {
        date: Date,
    },
}

/// What stands in place of the time of something for the evening.
pub const EVENING: &str = "Evening";

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemKind {
    Block,
    CalendarEvent,
    Reminder,
    /// From the budget, and entered there: it isn't checked off here.
    Bill,
}

#[derive(Clone, Serialize)]
pub struct AppAction {
    pub label: String,
    href: String,
}

impl AppAction {
    pub fn new(label: impl Into<String>, href: impl Into<String>) -> Option<Self> {
        let href = href.into();
        // A native title/provider record can never supply an unsafe navigation target.
        if !href.starts_with('/')
            || href.starts_with("//")
            || href.contains('\\')
            || href.chars().any(char::is_control)
        {
            return None;
        }
        Some(Self {
            label: label.into(),
            href,
        })
    }

    pub fn href(&self) -> &str {
        &self.href
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BlockState {
    Past,
    Now,
    Next,
    Later,
    Due,
    /// Its day is over, and nothing says that it was done.
    Unlogged,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgendaBlock {
    pub id: String,
    pub source: &'static str,
    pub area: String,
    pub title: String,
    pub reason: Option<String>,
    pub kind: ItemKind,
    pub done: bool,
    pub start: String,
    pub minutes: Option<i64>,
    pub state: BlockState,
    pub action: Option<AppAction>,
}

impl AgendaBlock {
    /// `17:30`, or `None` for one without a time.
    pub fn time(&self) -> Option<&str> {
        let timed = self.start.starts_with(|first: char| first.is_ascii_digit());
        timed.then_some(&self.start)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Agenda {
    pub clock: String,
    pub blocks: Vec<AgendaBlock>,
    pub next_action_id: Option<String>,
    pub next_action_when: Option<String>,
    pub remaining: usize,
    pub has_current: bool,
    pub failed_sources: Vec<&'static str>,
}

#[derive(Clone, Copy)]
enum ProjectedTiming {
    Timed { start: Timestamp, end: Timestamp },
    DueAt { at: Timestamp },
    AllDay,
    DueOn { date: Date },
    Evening,
}

/// Where a row goes: what has no time leads the day, and the evening ends it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    AllDay,
    Timed,
    Evening,
}

struct ProjectedRow {
    place: Place,
    start: Timestamp,
    timing: ProjectedTiming,
    block: AgendaBlock,
}

pub fn project(
    day: &ScheduleDay,
    now: Timestamp,
    items: Vec<(&'static str, ScheduleItem)>,
    mut failed_sources: Vec<&'static str>,
) -> Agenda {
    let view_time = now.to_zoned_datetime(day.zone.clone());
    let mut rows = items
        .into_iter()
        .filter_map(|(source, item)| {
            let (start, place, minutes, state, timing) = match item.time {
                ScheduleTime::Timed { start, end }
                    if start < end && start < day.end && end > day.start =>
                {
                    let state = if now >= end {
                        BlockState::Past
                    } else if now >= start {
                        BlockState::Now
                    } else {
                        BlockState::Later
                    };
                    (
                        start,
                        Place::Timed,
                        Some(end.duration_since(start).as_secs() / 60),
                        state,
                        ProjectedTiming::Timed { start, end },
                    )
                }
                ScheduleTime::Due { at } if day.start <= at && at < day.end => (
                    at,
                    Place::Timed,
                    None,
                    if now >= at {
                        BlockState::Due
                    } else {
                        BlockState::Later
                    },
                    ProjectedTiming::DueAt { at },
                ),
                ScheduleTime::AllDay {
                    start,
                    end_exclusive,
                } if start <= day.date && day.date < end_exclusive => (
                    day.start,
                    Place::AllDay,
                    None,
                    if now >= day.end {
                        BlockState::Past
                    } else {
                        BlockState::Later
                    },
                    ProjectedTiming::AllDay,
                ),
                ScheduleTime::DueOn { date } if date == day.date => (
                    day.start,
                    Place::AllDay,
                    None,
                    if item.done {
                        BlockState::Past
                    } else if now >= day.start {
                        BlockState::Due
                    } else {
                        BlockState::Later
                    },
                    ProjectedTiming::DueOn { date },
                ),
                ScheduleTime::Did { at, minutes } if at.date() == day.date => {
                    let shown = at.to_zoned_datetime(day.zone.clone()).ok()?.timestamp();
                    (
                        shown,
                        Place::Timed,
                        minutes,
                        BlockState::Past,
                        ProjectedTiming::DueAt { at: shown },
                    )
                }
                ScheduleTime::Unlogged { date } if date == day.date => (
                    day.start,
                    Place::AllDay,
                    None,
                    if item.done {
                        BlockState::Past
                    } else {
                        BlockState::Unlogged
                    },
                    ProjectedTiming::DueOn { date },
                ),
                ScheduleTime::Evening { date } if date == day.date => (
                    day.end,
                    Place::Evening,
                    None,
                    if item.done {
                        BlockState::Past
                    } else if now >= day.end {
                        BlockState::Due
                    } else {
                        BlockState::Later
                    },
                    ProjectedTiming::Evening,
                ),
                _ => return None,
            };
            let label = match item.time {
                ScheduleTime::Did { at, .. } => at.strftime("%H:%M").to_string(),
                _ if place == Place::Timed => local_clock(start, &day.zone),
                // Something that is done didn't take all day.
                _ if item.done => "Done".to_owned(),
                ScheduleTime::Unlogged { .. } => "Not logged".to_owned(),
                ScheduleTime::Evening { .. } => EVENING.to_owned(),
                _ => "All day".to_owned(),
            };
            let block = AgendaBlock {
                id: format!("{source}:{}", item.id),
                source,
                area: item.workspace,
                title: item.title,
                reason: item.reason,
                kind: item.kind,
                done: item.done,
                start: label,
                minutes,
                state,
                action: item.action,
            };
            Some(ProjectedRow {
                place,
                start,
                timing,
                block,
            })
        })
        .collect::<Vec<_>>();
    // Include overlapping events, put all-day items first, and never depend on provider completion order.
    rows.sort_by(|left, right| {
        (left.place, left.start, &left.block.id).cmp(&(right.place, right.start, &right.block.id))
    });
    let mut seen = HashSet::new();
    rows.retain(|row| seen.insert(row.block.id.clone()));
    let has_current = rows
        .iter()
        .any(|row| row.block.state == BlockState::Now && !row.block.done);
    // `next` marks the block Up next would show: the first upcoming, unfinished timed block
    // with an action. Informational blocks without an action stay `later`, so `state: next`
    // and `nextActionId` never disagree.
    if !has_current
        && let Some(row) = rows.iter_mut().find(|row| {
            row.place == Place::Timed
                && !row.block.done
                && row.block.action.is_some()
                && row.block.state == BlockState::Later
        })
    {
        row.block.state = BlockState::Next;
    }
    // Deterministic Up-next priority among unfinished, non-past blocks with an action:
    // 1. In-progress timed block (now in [start, end))
    // 2. Upcoming timed block (start > now; timed or due-at-time)
    // 3. Overdue due-at-time block (at <= now, no end/duration)
    // 4. All-day / due-on-date block, then the evening
    // Ties within a tier follow the block order (earliest start, then id).
    let over = |block: &AgendaBlock| {
        block.done || matches!(block.state, BlockState::Past | BlockState::Unlogged)
    };
    let actionable = |row: &&ProjectedRow| !over(&row.block) && row.block.action.is_some();
    let next = rows
        .iter()
        .find(|row| actionable(row) && row.block.state == BlockState::Now)
        .or_else(|| {
            rows.iter().find(|row| {
                actionable(row)
                    && row.place == Place::Timed
                    && matches!(row.block.state, BlockState::Next | BlockState::Later)
            })
        })
        .or_else(|| {
            rows.iter().find(|row| {
                actionable(row) && row.place == Place::Timed && row.block.state == BlockState::Due
            })
        })
        .or_else(|| {
            rows.iter()
                .find(|row| actionable(row) && row.place != Place::Timed)
        });
    let next_action_id = next.map(|row| row.block.id.clone());
    let next_action_when = next.map(|row| action_when(day, now, row.timing));
    let remaining = rows.iter().filter(|row| !over(&row.block)).count();
    failed_sources.sort_unstable();
    Agenda {
        clock: format!("{:02}:{:02}", view_time.hour(), view_time.minute()),
        blocks: rows.into_iter().map(|row| row.block).collect(),
        next_action_id,
        next_action_when,
        remaining,
        has_current,
        failed_sources,
    }
}

/// "What happened?": the day's blocks expected by now and not done, in this order: happening
/// now; due or overdue (latest first); earlier today and past (latest first); all-day. Upcoming
/// timed blocks aren't expected yet and are left out.
pub fn expected(agenda: &Agenda) -> Vec<&AgendaBlock> {
    let rank = |block: &AgendaBlock| match block.state {
        BlockState::Now => Some(0),
        BlockState::Due => Some(1),
        BlockState::Past => Some(2),
        BlockState::Later if block.start == "All day" || block.start == EVENING => Some(3),
        _ => None,
    };
    let mut out: Vec<(u8, &AgendaBlock)> = agenda
        .blocks
        .iter()
        .filter(|block| !block.done && !matches!(block.kind, ItemKind::Bill))
        .filter_map(|block| rank(block).map(|r| (r, block)))
        .collect();
    // Within a rank, timed before all-day, then latest first ("HH:MM" sorts as text).
    out.sort_by(|(ra, a), (rb, b)| {
        (ra, a.start == "All day")
            .cmp(&(rb, b.start == "All day"))
            .then_with(|| b.start.cmp(&a.start))
            .then_with(|| a.id.cmp(&b.id))
    });
    out.into_iter().map(|(_, block)| block).collect()
}

/// What is still to do, in the order `project` picks the next one: happening now, then with a time to
/// come, then with a time gone by, then without one.
pub fn open_first(agenda: Agenda) -> Vec<AgendaBlock> {
    let rank = |block: &AgendaBlock| match (block.state, block.time()) {
        (BlockState::Past | BlockState::Unlogged, _) => None,
        (BlockState::Now, _) => Some(0),
        (BlockState::Next | BlockState::Later, Some(_)) => Some(1),
        (BlockState::Due, Some(_)) => Some(2),
        (_, None) => Some(3),
    };
    let mut open: Vec<(u8, AgendaBlock)> = (agenda.blocks.into_iter())
        .filter(|block| !block.done)
        .filter_map(|block| Some((rank(&block)?, block)))
        .collect();
    // Within a rank the day's own order stays.
    open.sort_by_key(|(rank, _)| *rank);
    open.into_iter().map(|(_, block)| block).collect()
}

/// What is still open from the day before, for an owner who hasn't slept since. Times get their
/// weekday, as they aren't today's.
pub fn still_open(day: &ScheduleDay, agenda: Agenda) -> Vec<AgendaBlock> {
    let open = |block: &AgendaBlock| {
        !block.done && matches!(block.state, BlockState::Due | BlockState::Now)
    };
    agenda
        .blocks
        .into_iter()
        .filter(open)
        .map(|block| {
            let start = match block.time() {
                Some(time) => format!("{} {time}", day.date.strftime("%a")),
                None => day.date.strftime("%A").to_string(),
            };
            AgendaBlock { start, ..block }
        })
        .collect()
}

fn local_clock(at: Timestamp, zone: &TimeZone) -> String {
    let zoned = at.to_zoned_datetime(zone.clone());
    format!("{:02}:{:02}", zoned.hour(), zoned.minute())
}

fn action_when(day: &ScheduleDay, now: Timestamp, timing: ProjectedTiming) -> String {
    match timing {
        ProjectedTiming::Timed { start, end } => {
            if start <= now && now < end {
                "Happening now".to_owned()
            } else {
                format_countdown(now, start)
            }
        }
        ProjectedTiming::DueAt { at } => {
            if at > now {
                format_countdown(now, at)
            } else {
                format!("Overdue since {}", local_clock(at, &day.zone))
            }
        }
        ProjectedTiming::AllDay => "All day".to_owned(),
        ProjectedTiming::Evening => "This evening".to_owned(),
        ProjectedTiming::DueOn { date } => {
            if day.start <= now && now < day.end {
                "Due today".to_owned()
            } else {
                format!("Due {date}")
            }
        }
    }
}

fn format_countdown(now: Timestamp, start: Timestamp) -> String {
    let minutes = start
        .duration_since(now)
        .as_secs()
        .unsigned_abs()
        .div_ceil(60)
        .max(1);
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("in {minutes} min"),
        (hours, 0) => format!("in {hours} h"),
        (hours, minutes) => format!("in {hours} h {minutes} min"),
    }
}

pub fn local_block(
    day: &ScheduleDay,
    hour: i8,
    minute: i8,
    duration_minutes: i64,
) -> Result<ScheduleTime, jiff::Error> {
    let start = day
        .date
        .at(hour, minute, 0, 0)
        .to_zoned_datetime(day.zone.clone())?
        .timestamp();
    let end = start.checked_add(SignedDuration::from_mins(duration_minutes))?;
    Ok(ScheduleTime::Timed { start, end })
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn a_calendar_day_keeps_local_boundaries_through_daylight_saving() {
        let zone = TimeZone::get("America/New_York").unwrap();
        let spring = ScheduleDay::new(date(2026, 3, 8), zone.clone()).unwrap();
        let fall = ScheduleDay::new(date(2026, 11, 1), zone).unwrap();
        assert_eq!(
            spring.end.duration_since(spring.start).as_secs(),
            23 * 60 * 60
        );
        assert_eq!(fall.end.duration_since(fall.start).as_secs(), 25 * 60 * 60);
    }

    #[test]
    fn typed_sources_keep_own_keys_and_an_overdue_reminder_does_not_replace_next_work() {
        let day = ScheduleDay::new(date(2026, 12, 2), TimeZone::UTC).unwrap();
        let now: Timestamp = "2026-12-02T08:00:00Z".parse().unwrap();
        let item = ScheduleItem {
            id: "1".to_owned(),
            workspace: "new-workspace".to_owned(),
            title: "Learn".to_owned(),
            reason: None,
            time: local_block(&day, 9, 0, 30).unwrap(),
            kind: ItemKind::Block,
            done: false,
            action: AppAction::new("Open", "/learn"),
        };
        let reminder = ScheduleItem {
            time: ScheduleTime::Due {
                at: "2026-12-02T07:50:00Z".parse().unwrap(),
            },
            kind: ItemKind::Reminder,
            action: None,
            ..item.clone()
        };
        let result = project(
            &day,
            now,
            vec![
                ("training", item.clone()),
                ("training", item.clone()),
                ("learning", item),
                ("device-reminders", reminder),
            ],
            vec!["calendar"],
        );
        assert_eq!(result.blocks.len(), 3);
        assert!(result.blocks[0].state == BlockState::Due);
        assert!(!result.has_current);
        assert_eq!(result.next_action_id.as_deref(), Some("learning:1"));
        assert_eq!(result.next_action_when.as_deref(), Some("in 1 h"));
        assert_eq!(result.failed_sources, vec!["calendar"]);
    }

    #[test]
    fn done_blocks_skip_current_next_and_remaining_while_keeping_factual_reason() {
        let day = ScheduleDay::new(date(2026, 12, 2), TimeZone::UTC).unwrap();
        let now: Timestamp = "2026-12-02T09:10:00Z".parse().unwrap();
        let finished_now = ScheduleItem {
            id: "1".to_owned(),
            workspace: "fitness".to_owned(),
            title: "Workout".to_owned(),
            reason: Some("Finished · 6 sets".to_owned()),
            time: local_block(&day, 9, 0, 30).unwrap(),
            kind: ItemKind::Block,
            done: true,
            action: AppAction::new("Open", "/fitness"),
        };
        let upcoming = ScheduleItem {
            id: "2".to_owned(),
            workspace: "career".to_owned(),
            title: "Northwind".to_owned(),
            reason: Some("Staff Engineer · Interview".to_owned()),
            time: local_block(&day, 10, 30, 30).unwrap(),
            kind: ItemKind::Block,
            done: false,
            action: AppAction::new("Open", "/career"),
        };
        let result = project(
            &day,
            now,
            vec![("fitness", finished_now), ("career", upcoming)],
            vec![],
        );
        assert!(!result.has_current);
        assert_eq!(result.remaining, 1);
        assert_eq!(result.next_action_id.as_deref(), Some("career:2"));
        assert!(result.blocks[0].done);
        assert_eq!(
            result.blocks[0].reason.as_deref(),
            Some("Finished · 6 sets")
        );
        assert!(result.blocks[1].state == BlockState::Next);
        assert_eq!(
            result.blocks[1].reason.as_deref(),
            Some("Staff Engineer · Interview")
        );
    }

    #[test]
    fn overdue_block_without_end_reads_as_overdue_and_ranks_behind_upcoming_timed_block() {
        let zone = TimeZone::get("America/Chicago").unwrap();
        let day = ScheduleDay::new(date(2026, 12, 3), zone.clone()).unwrap();
        let now = date(2026, 12, 3)
            .at(20, 44, 0, 0)
            .to_zoned_datetime(zone.clone())
            .unwrap()
            .timestamp();
        let due_at = |hour: i8, minute: i8| ScheduleTime::Due {
            at: date(2026, 12, 3)
                .at(hour, minute, 0, 0)
                .to_zoned_datetime(zone.clone())
                .unwrap()
                .timestamp(),
        };
        let northwind = ScheduleItem {
            id: "northwind".to_owned(),
            workspace: "career".to_owned(),
            title: "Northwind Freight: Send follow-up".to_owned(),
            reason: Some("Staff Engineer · Applied".to_owned()),
            time: due_at(10, 30),
            kind: ItemKind::Block,
            done: false,
            action: AppAction::new("Open", "/career?lead=northwind"),
        };
        let halden = ScheduleItem {
            id: "halden".to_owned(),
            time: due_at(14, 0),
            ..northwind.clone()
        };
        let groceries_no_action = ScheduleItem {
            id: "groceries".to_owned(),
            workspace: "finance".to_owned(),
            title: "Grocery spend check-in".to_owned(),
            reason: None,
            time: local_block(&day, 21, 30, 10).unwrap(),
            kind: ItemKind::Block,
            done: false,
            action: None,
        };

        // No upcoming actionable timed block: earliest overdue due-at-time wins deterministically,
        // regardless of input order, and never reads "Happening now".
        let overdue_only = project(
            &day,
            now,
            vec![
                ("career", halden.clone()),
                ("finance-preview", groceries_no_action),
                ("career", northwind.clone()),
            ],
            vec![],
        );
        assert!(!overdue_only.has_current);
        assert_eq!(
            overdue_only.next_action_id.as_deref(),
            Some("career:northwind")
        );
        assert_eq!(
            overdue_only.next_action_when.as_deref(),
            Some("Overdue since 10:30")
        );
        let nw = overdue_only
            .blocks
            .iter()
            .find(|b| b.id == "career:northwind")
            .unwrap();
        assert!(nw.state == BlockState::Due);
        assert_eq!(nw.minutes, None);

        // When an actionable upcoming timed block exists (21:30), it outranks the 10:30 overdue to-do.
        let upcoming_actionable = ScheduleItem {
            id: "checkin".to_owned(),
            workspace: "finance".to_owned(),
            title: "Evening check-in".to_owned(),
            reason: None,
            time: local_block(&day, 21, 30, 10).unwrap(),
            kind: ItemKind::Block,
            done: false,
            action: AppAction::new("Open", "/finance"),
        };
        let with_upcoming = project(
            &day,
            now,
            vec![
                ("career", northwind),
                ("career", halden),
                ("finance", upcoming_actionable),
            ],
            vec![],
        );
        assert!(!with_upcoming.has_current);
        assert_eq!(
            with_upcoming.next_action_id.as_deref(),
            Some("finance:checkin")
        );
        assert_eq!(with_upcoming.next_action_when.as_deref(), Some("in 46 min"));
        assert!(
            with_upcoming
                .blocks
                .iter()
                .find(|b| b.id == "finance:checkin")
                .unwrap()
                .state
                == BlockState::Next
        );
        assert!(
            with_upcoming
                .blocks
                .iter()
                .find(|b| b.id == "career:northwind")
                .unwrap()
                .state
                == BlockState::Due
        );
    }

    #[test]
    fn in_progress_timed_block_reads_happening_now_only_within_start_to_end() {
        let day = ScheduleDay::new(date(2026, 12, 3), TimeZone::UTC).unwrap();
        let stretch = ScheduleItem {
            id: "stretch".to_owned(),
            workspace: "fitness".to_owned(),
            title: "Evening mobility".to_owned(),
            reason: None,
            time: local_block(&day, 20, 30, 30).unwrap(),
            kind: ItemKind::Block,
            done: false,
            action: AppAction::new("Open", "/fitness"),
        };
        let overdue = ScheduleItem {
            id: "northwind".to_owned(),
            workspace: "career".to_owned(),
            title: "Northwind".to_owned(),
            reason: None,
            time: ScheduleTime::Due {
                at: "2026-12-03T10:30:00Z".parse().unwrap(),
            },
            kind: ItemKind::Block,
            done: false,
            action: AppAction::new("Open", "/career"),
        };
        let later = ScheduleItem {
            id: "prep".to_owned(),
            workspace: "cooking".to_owned(),
            title: "Prep oats".to_owned(),
            reason: None,
            time: local_block(&day, 21, 30, 15).unwrap(),
            kind: ItemKind::Block,
            done: false,
            action: AppAction::new("Open", "/cooking"),
        };

        // At exact start (20:30) and mid-block (20:44): now is in [start, end) -> "Happening now".
        for clock in ["2026-12-03T20:30:00Z", "2026-12-03T20:44:00Z"] {
            let now: Timestamp = clock.parse().unwrap();
            let agenda = project(
                &day,
                now,
                vec![
                    ("career", overdue.clone()),
                    ("fitness", stretch.clone()),
                    ("cooking", later.clone()),
                ],
                vec![],
            );
            assert!(agenda.has_current, "{clock}");
            assert_eq!(agenda.next_action_id.as_deref(), Some("fitness:stretch"));
            assert_eq!(agenda.next_action_when.as_deref(), Some("Happening now"));
            assert!(
                agenda
                    .blocks
                    .iter()
                    .find(|b| b.id == "fitness:stretch")
                    .unwrap()
                    .state
                    == BlockState::Now
            );
        }

        // At exact end (21:00): outside [start, end), so stretch is Past and upcoming 21:30 wins.
        let at_end: Timestamp = "2026-12-03T21:00:00Z".parse().unwrap();
        let after = project(
            &day,
            at_end,
            vec![
                ("career", overdue),
                ("fitness", stretch),
                ("cooking", later),
            ],
            vec![],
        );
        assert!(!after.has_current);
        assert_eq!(after.next_action_id.as_deref(), Some("cooking:prep"));
        assert_eq!(after.next_action_when.as_deref(), Some("in 30 min"));
        assert!(
            after
                .blocks
                .iter()
                .find(|b| b.id == "fitness:stretch")
                .unwrap()
                .state
                == BlockState::Past
        );
    }

    #[test]
    fn all_day_blocks_never_read_happening_now_and_serve_as_fallback() {
        let day = ScheduleDay::new(date(2026, 12, 3), TimeZone::UTC).unwrap();
        let now: Timestamp = "2026-12-03T20:44:00Z".parse().unwrap();
        let workout = ScheduleItem {
            id: "workout".to_owned(),
            workspace: "fitness".to_owned(),
            title: "Workout · Home · 30 min".to_owned(),
            reason: Some("Strength · Upper".to_owned()),
            time: ScheduleTime::DueOn {
                date: date(2026, 12, 3),
            },
            kind: ItemKind::Block,
            done: false,
            action: AppAction::new("Open", "/fitness"),
        };
        let trip = ScheduleItem {
            id: "trip".to_owned(),
            workspace: "calendar".to_owned(),
            title: "Conference day".to_owned(),
            reason: None,
            time: ScheduleTime::AllDay {
                start: date(2026, 12, 3),
                end_exclusive: date(2026, 12, 4),
            },
            kind: ItemKind::CalendarEvent,
            done: false,
            action: AppAction::new("Open", "/schedule"),
        };
        let overdue = ScheduleItem {
            id: "northwind".to_owned(),
            workspace: "career".to_owned(),
            title: "Northwind".to_owned(),
            reason: None,
            time: ScheduleTime::Due {
                at: "2026-12-03T10:30:00Z".parse().unwrap(),
            },
            kind: ItemKind::Block,
            done: false,
            action: AppAction::new("Open", "/career"),
        };

        // Overdue due-at-time block outranks all-day blocks.
        let mixed = project(
            &day,
            now,
            vec![
                ("fitness", workout.clone()),
                ("calendar", trip.clone()),
                ("career", overdue),
            ],
            vec![],
        );
        assert!(!mixed.has_current);
        assert_eq!(mixed.next_action_id.as_deref(), Some("career:northwind"));
        assert_eq!(
            mixed.next_action_when.as_deref(),
            Some("Overdue since 10:30")
        );

        // When only a DueOn all-day block remains on today: "Due today", never "Happening now".
        let due_on_only = project(&day, now, vec![("fitness", workout.clone())], vec![]);
        assert!(!due_on_only.has_current);
        assert_eq!(
            due_on_only.next_action_id.as_deref(),
            Some("fitness:workout")
        );
        assert_eq!(due_on_only.next_action_when.as_deref(), Some("Due today"));

        // When only an AllDay event remains on today: "All day", never "Happening now".
        let all_day_only = project(&day, now, vec![("calendar", trip)], vec![]);
        assert!(!all_day_only.has_current);
        assert_eq!(
            all_day_only.next_action_id.as_deref(),
            Some("calendar:trip")
        );
        assert_eq!(all_day_only.next_action_when.as_deref(), Some("All day"));

        // On a past day (now >= day.end), DueOn reads the date instead of "Due today".
        let next_day_now: Timestamp = "2026-12-04T09:00:00Z".parse().unwrap();
        let past_due_on = project(&day, next_day_now, vec![("fitness", workout)], vec![]);
        assert_eq!(
            past_due_on.next_action_when.as_deref(),
            Some("Due 2026-12-03")
        );
    }

    #[test]
    fn done_overdue_in_progress_and_all_day_blocks_are_skipped_for_up_next() {
        let day = ScheduleDay::new(date(2026, 12, 3), TimeZone::UTC).unwrap();
        let now: Timestamp = "2026-12-03T20:44:00Z".parse().unwrap();
        let done_now = ScheduleItem {
            id: "stretch".to_owned(),
            workspace: "fitness".to_owned(),
            title: "Stretch".to_owned(),
            reason: None,
            time: local_block(&day, 20, 30, 30).unwrap(),
            kind: ItemKind::Block,
            done: true,
            action: AppAction::new("Open", "/fitness"),
        };
        let done_overdue = ScheduleItem {
            id: "northwind".to_owned(),
            workspace: "career".to_owned(),
            title: "Northwind".to_owned(),
            reason: None,
            time: ScheduleTime::Due {
                at: "2026-12-03T10:30:00Z".parse().unwrap(),
            },
            kind: ItemKind::Block,
            done: true,
            action: AppAction::new("Open", "/career"),
        };
        let open_overdue = ScheduleItem {
            id: "halden".to_owned(),
            time: ScheduleTime::Due {
                at: "2026-12-03T14:00:00Z".parse().unwrap(),
            },
            done: false,
            ..done_overdue.clone()
        };
        let done_all_day = ScheduleItem {
            id: "workout".to_owned(),
            workspace: "fitness".to_owned(),
            title: "Workout".to_owned(),
            reason: None,
            time: ScheduleTime::DueOn {
                date: date(2026, 12, 3),
            },
            kind: ItemKind::Block,
            done: true,
            action: AppAction::new("Open", "/fitness"),
        };

        let partial = project(
            &day,
            now,
            vec![
                ("fitness", done_now.clone()),
                ("career", done_overdue.clone()),
                ("career", open_overdue.clone()),
                ("fitness", done_all_day.clone()),
            ],
            vec![],
        );
        assert!(!partial.has_current);
        assert_eq!(partial.remaining, 1);
        assert_eq!(partial.next_action_id.as_deref(), Some("career:halden"));
        assert_eq!(
            partial.next_action_when.as_deref(),
            Some("Overdue since 14:00")
        );

        let all_done = project(
            &day,
            now,
            vec![
                ("fitness", done_now),
                ("career", done_overdue),
                (
                    "career",
                    ScheduleItem {
                        done: true,
                        ..open_overdue
                    },
                ),
                ("fitness", done_all_day),
            ],
            vec![],
        );
        assert!(!all_done.has_current);
        assert_eq!(all_done.remaining, 0);
        assert_eq!(all_done.next_action_id, None);
        assert_eq!(all_done.next_action_when, None);
    }

    /// Seen live at 21:07: the action-less 21:30 grocery check-in was `next` while Up next
    /// stayed on the overdue 10:30 career step. `next` and `nextActionId` must name one block.
    #[test]
    fn next_state_and_up_next_always_name_the_same_block() {
        let zone = TimeZone::get("America/Chicago").unwrap();
        let day = ScheduleDay::new(date(2026, 12, 10), zone.clone()).unwrap();
        let at = |hour: i8, minute: i8| {
            date(2026, 12, 10)
                .at(hour, minute, 0, 0)
                .to_zoned_datetime(zone.clone())
                .unwrap()
                .timestamp()
        };
        let northwind = ScheduleItem {
            id: "northwind".to_owned(),
            workspace: "career".to_owned(),
            title: "Northwind Freight: Send follow-up".to_owned(),
            reason: None,
            time: ScheduleTime::Due { at: at(10, 30) },
            kind: ItemKind::Block,
            done: false,
            action: AppAction::new("Open", "/career?lead=northwind"),
        };
        let groceries_info = ScheduleItem {
            id: "groceries".to_owned(),
            workspace: "finance".to_owned(),
            title: "Grocery spend check-in".to_owned(),
            reason: None,
            time: local_block(&day, 21, 30, 10).unwrap(),
            kind: ItemKind::Block,
            done: false,
            action: None,
        };
        let stretch = ScheduleItem {
            id: "stretch".to_owned(),
            workspace: "fitness".to_owned(),
            title: "Stretch".to_owned(),
            time: local_block(&day, 22, 0, 15).unwrap(),
            action: AppAction::new("Open", "/fitness"),
            ..groceries_info.clone()
        };
        let next_ids = |agenda: &Agenda| {
            agenda
                .blocks
                .iter()
                .filter(|b| b.state == BlockState::Next)
                .map(|b| b.id.clone())
                .collect::<Vec<_>>()
        };

        // Only the overdue step is actionable: nothing is `next`, Up next is the overdue step.
        let info_only = project(
            &day,
            at(21, 7),
            vec![
                ("career", northwind.clone()),
                ("finance-preview", groceries_info.clone()),
            ],
            vec![],
        );
        assert!(next_ids(&info_only).is_empty());
        let groceries = info_only
            .blocks
            .iter()
            .find(|b| b.id == "finance-preview:groceries")
            .unwrap();
        assert!(groceries.state == BlockState::Later);
        assert_eq!(
            info_only.next_action_id.as_deref(),
            Some("career:northwind")
        );
        assert_eq!(
            info_only.next_action_when.as_deref(),
            Some("Overdue since 10:30")
        );

        // An actionable upcoming block later on is both `next` and Up next, ahead of the overdue step.
        let with_actionable = project(
            &day,
            at(21, 7),
            vec![
                ("career", northwind),
                ("finance-preview", groceries_info),
                ("fitness", stretch),
            ],
            vec![],
        );
        assert_eq!(next_ids(&with_actionable), vec!["fitness:stretch"]);
        assert_eq!(
            with_actionable.next_action_id.as_deref(),
            Some("fitness:stretch")
        );
        assert_eq!(
            with_actionable.next_action_when.as_deref(),
            Some("in 53 min")
        );
    }

    #[test]
    fn expected_blocks_are_now_due_past_and_all_day_but_never_upcoming_or_done() {
        let day = ScheduleDay::new(date(2026, 12, 10), TimeZone::UTC).unwrap();
        let now: Timestamp = "2026-12-10T13:00:00Z".parse().unwrap();
        let block = |id: &str, time: ScheduleTime, done: bool| ScheduleItem {
            id: id.to_owned(),
            workspace: "test".to_owned(),
            title: id.to_owned(),
            reason: None,
            time,
            kind: ItemKind::Block,
            done,
            action: None,
        };
        let at = |clock: &str| {
            format!("2026-12-10T{clock}:00Z")
                .parse::<Timestamp>()
                .unwrap()
        };
        let agenda = project(
            &day,
            now,
            vec![
                (
                    "t",
                    block("breakfast", local_block(&day, 8, 0, 30).unwrap(), false),
                ),
                (
                    "t",
                    block("standup", local_block(&day, 10, 0, 15).unwrap(), false),
                ),
                (
                    "t",
                    block("logged", local_block(&day, 11, 0, 15).unwrap(), true),
                ),
                (
                    "t",
                    block("lunch", local_block(&day, 12, 30, 60).unwrap(), false),
                ),
                (
                    "t",
                    block("call", ScheduleTime::Due { at: at("10:30") }, false),
                ),
                (
                    "t",
                    block(
                        "workout",
                        ScheduleTime::DueOn {
                            date: date(2026, 12, 10),
                        },
                        false,
                    ),
                ),
                (
                    "t",
                    block(
                        "trip",
                        ScheduleTime::AllDay {
                            start: date(2026, 12, 10),
                            end_exclusive: date(2026, 12, 11),
                        },
                        false,
                    ),
                ),
                (
                    "t",
                    block("dinner", local_block(&day, 19, 0, 45).unwrap(), false),
                ),
            ],
            vec![],
        );
        let ids: Vec<&str> = expected(&agenda).iter().map(|b| b.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "t:lunch",
                "t:call",
                "t:workout",
                "t:standup",
                "t:breakfast",
                "t:trip"
            ],
            "now, then due (latest first), then past (latest first), then all day; no dinner, no done"
        );
    }

    #[test]
    fn source_actions_only_allow_navigation_inside_the_app() {
        for invalid in [
            "https://other.example",
            "//other.example",
            "/\\other.example",
            "/\t/other.example",
        ] {
            assert!(AppAction::new("Open", invalid).is_none(), "{invalid}");
        }
        assert!(AppAction::new("Open", "/fitness?exercise=barbell-squat#exercises").is_some());
    }

    #[test]
    fn the_evening_ends_the_day_and_has_no_invented_time() {
        let day = ScheduleDay::new(date(2026, 12, 3), TimeZone::UTC).unwrap();
        let item = |id: &str, time: ScheduleTime| ScheduleItem {
            id: id.to_owned(),
            workspace: "cooking".to_owned(),
            title: id.to_owned(),
            reason: None,
            time,
            kind: ItemKind::Block,
            done: false,
            action: AppAction::new("Open", "/food"),
        };
        let evening = ScheduleTime::Evening { date: day.date };
        let items = || {
            vec![
                ("dinner", item("stew", evening)),
                (
                    "fitness",
                    item("workout", ScheduleTime::DueOn { date: day.date }),
                ),
                (
                    "career",
                    item("call", local_block(&day, 21, 30, 10).unwrap()),
                ),
            ]
        };
        let agenda = project(
            &day,
            "2026-12-03T18:00:00Z".parse().unwrap(),
            items(),
            vec![],
        );
        let lines: Vec<_> = (agenda.blocks.iter())
            .map(|block| (block.title.as_str(), block.start.as_str(), block.state))
            .collect();
        assert_eq!(
            lines,
            [
                ("workout", "All day", BlockState::Due),
                ("call", "21:30", BlockState::Next),
                ("stew", "Evening", BlockState::Later),
            ]
        );
        let titles = |blocks: Vec<&AgendaBlock>| -> Vec<String> {
            blocks.iter().map(|block| block.title.clone()).collect()
        };
        assert_eq!(titles(expected(&agenda)), ["workout", "stew"]);

        // Alone, it is what comes next. After midnight it is still open.
        let alone = || vec![("dinner", item("stew", evening))];
        let agenda = project(
            &day,
            "2026-12-03T18:00:00Z".parse().unwrap(),
            alone(),
            vec![],
        );
        assert_eq!(agenda.next_action_when.as_deref(), Some("This evening"));
        let late = project(
            &day,
            "2026-12-04T00:30:00Z".parse().unwrap(),
            alone(),
            vec![],
        );
        assert_eq!(still_open(&day, late)[0].start, "Thursday");

        // A bill is entered in the budget, so nothing here offers to tick it off.
        let mut bill = item("rent", ScheduleTime::DueOn { date: day.date });
        bill.kind = ItemKind::Bill;
        let agenda = project(&day, day.start, vec![("bills", bill)], vec![]);
        assert_eq!(agenda.remaining, 1);
        assert!(expected(&agenda).is_empty());
    }
}
