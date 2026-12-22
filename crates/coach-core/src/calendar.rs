//! Device read ports. An iOS host supplies EventKit; the web or Windows host
//! shouldn't query an iOS store, prompt for access, or invent an empty calendar.

use std::{fmt, future::Future};

use crate::schedule::{ItemKind, ScheduleDay, ScheduleItem, ScheduleSource, ScheduleTime};
use jiff::{Timestamp, civil::Date};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeAccess {
    Unavailable,
    NotDetermined,
    Restricted,
    Denied,
    WriteOnly,
    Full,
}

pub struct DeviceEvent {
    /// Account/calendar-scoped occurrence key; a series ID alone isn't unique.
    pub occurrence_id: String,
    pub title: String,
    pub time: EventTime,
}

pub enum EventTime {
    Timed { start: Timestamp, end: Timestamp },
    AllDay { start: Date, end_exclusive: Date },
}

pub struct DeviceReminder {
    pub id: String,
    pub title: String,
    pub due: Option<ReminderDue>,
    pub completed: bool,
}

pub enum ReminderDue {
    At(Timestamp),
    On(Date),
}

pub trait CalendarReader: Send + Sync + 'static {
    type Error: fmt::Display + Send + Sync + 'static;
    fn calendar_access(&self) -> NativeAccess;
    fn events(
        &self,
        day: &ScheduleDay,
    ) -> impl Future<Output = Result<Vec<DeviceEvent>, Self::Error>> + Send;
}

pub trait ReminderReader: Send + Sync + 'static {
    type Error: fmt::Display + Send + Sync + 'static;
    fn reminder_access(&self) -> NativeAccess;
    fn reminders(
        &self,
        day: &ScheduleDay,
    ) -> impl Future<Output = Result<Vec<DeviceReminder>, Self::Error>> + Send;
}

#[derive(Debug)]
pub enum NativeReadError<E> {
    Access(NativeAccess),
    Read(E),
}

impl<E: fmt::Display> fmt::Display for NativeReadError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Access(status) => write!(f, "device read access: {status:?}"),
            Self::Read(error) => error.fmt(f),
        }
    }
}

pub struct CalendarSource<T>(pub T);

impl<T: CalendarReader> ScheduleSource for CalendarSource<T> {
    type Error = NativeReadError<T::Error>;

    fn id(&self) -> &'static str {
        "device-calendar"
    }

    async fn read(&self, day: &ScheduleDay) -> Result<Vec<ScheduleItem>, Self::Error> {
        let access = self.0.calendar_access();
        if access != NativeAccess::Full {
            return Err(NativeReadError::Access(access));
        }
        let events = self.0.events(day).await.map_err(NativeReadError::Read)?;
        Ok(events
            .into_iter()
            .map(|event| ScheduleItem {
                id: event.occurrence_id,
                workspace: "calendar".to_owned(),
                title: event.title,
                reason: None,
                time: match event.time {
                    EventTime::Timed { start, end } => ScheduleTime::Timed { start, end },
                    EventTime::AllDay {
                        start,
                        end_exclusive,
                    } => ScheduleTime::AllDay {
                        start,
                        end_exclusive,
                    },
                },
                kind: ItemKind::CalendarEvent,
                sample: false,
                done: false,
                action: None,
            })
            .collect())
    }
}

pub struct ReminderSource<T>(pub T);

impl<T: ReminderReader> ScheduleSource for ReminderSource<T> {
    type Error = NativeReadError<T::Error>;

    fn id(&self) -> &'static str {
        "device-reminders"
    }

    async fn read(&self, day: &ScheduleDay) -> Result<Vec<ScheduleItem>, Self::Error> {
        let access = self.0.reminder_access();
        if access != NativeAccess::Full {
            return Err(NativeReadError::Access(access));
        }
        let reminders = self.0.reminders(day).await.map_err(NativeReadError::Read)?;
        Ok(reminders
            .into_iter()
            .filter(|reminder| !reminder.completed)
            .filter_map(|reminder| {
                let time = match reminder.due? {
                    ReminderDue::At(at) => ScheduleTime::Due { at },
                    ReminderDue::On(date) => ScheduleTime::DueOn { date },
                };
                Some(ScheduleItem {
                    id: reminder.id,
                    workspace: "reminders".to_owned(),
                    title: reminder.title,
                    reason: None,
                    time,
                    kind: ItemKind::Reminder,
                    sample: false,
                    done: false,
                    action: None,
                })
            })
            .collect())
    }
}
