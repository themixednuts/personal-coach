use std::{collections::HashSet, future::Future, pin::Pin, sync::Arc, time::Duration};

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing::{get, put},
};
use coach_core::exercises::Exercise;
use coach_core::ideas::Idea;
use coach_core::schedule::{
    Agenda, AgendaBlock, AppAction, ScheduleDay, ScheduleItem, ScheduleSource, ScheduleTime,
    open_first, project, still_open,
};
use coach_core::sync::EntityType;
use drizzle::core::expr::eq;
use futures_util::future::join_all;
use jiff::{Timestamp, ToSpan, civil::Date};
use serde::{Deserialize, Serialize};

use crate::awake::Awake;
use crate::career::{self, Step, StepBlock};
use crate::clock;
use crate::plan::PlanState;
use crate::storage::{
    CoachDb, DbResult, InsertScheduleBlockDone, Schema, SelectCareerLog, SelectScheduleBlockDone,
    StorageError, Tx, vanished,
};

pub mod expected;
mod facts;

type ReadFuture<'a> = Pin<Box<dyn Future<Output = Result<Vec<ScheduleItem>, ()>> + Send + 'a>>;
type ReadDay = Box<dyn for<'a> Fn(&'a ScheduleDay) -> ReadFuture<'a> + Send + Sync>;

struct Source {
    id: &'static str,
    read: ReadDay,
}

/// A source that takes longer than this for a day is named instead of waited for. Tests wait as
/// long as a busy PC needs.
const ANSWER_WITHIN: Duration = Duration::from_secs(if cfg!(test) { 60 } else { 2 });

/// Explicit startup registration. Type erasure is local to HTTP composition;
/// sources don't need shared errors, a catch-all workspace trait, or UI code.
pub struct ScheduleSources {
    sources: Vec<Source>,
    db: Option<CoachDb>,
    plan: Arc<PlanState>,
    answer_within: Duration,
}

impl ScheduleSources {
    fn new(db: CoachDb, plan: Arc<PlanState>) -> Self {
        Self {
            sources: Vec::new(),
            db: Some(db),
            plan,
            answer_within: ANSWER_WITHIN,
        }
    }

    pub fn add(&mut self, source: impl ScheduleSource) {
        let id = source.id();
        assert!(
            !self.sources.iter().any(|source| source.id == id),
            "duplicate schedule source {id}"
        );
        let source = Arc::new(source);
        self.sources.push(Source {
            id,
            read: Box::new(move |day| {
                let source = source.clone();
                Box::pin(async move { source.read(day).await.map_err(|_| ()) })
            }),
        });
    }
}

pub fn routes(sources: Arc<ScheduleSources>) -> Router {
    Router::new()
        .route("/day", get(agenda))
        .route("/week", get(week))
        .route("/expected", get(expected::expected_items))
        .route("/blocks/{id}/done", put(mark_done).delete(clear_done))
        .with_state(sources)
}

/// Everything on the schedule: the plan's workout days, dinners, bills when a budget is
/// connected, and each career lead's next step.
pub fn sources(
    db: CoachDb,
    money: crate::money::Money,
    library: Arc<[Exercise]>,
) -> ScheduleSources {
    let plan = crate::plan::state(db.clone(), library);
    let mut sources = ScheduleSources::new(db.clone(), plan.clone());
    sources.add(crate::plan::PlannedSessions(plan));
    sources.add(crate::dinners::tonight::Tonight(db.clone()));
    sources.add(crate::money::bills::Bills::new(money));
    sources.add(crate::career::NextSteps(db));
    sources
}

#[derive(Deserialize)]
struct AgendaQuery {
    day: Option<Date>,
}

fn no_store() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("private, no-store"),
    );
    headers
}

fn valid_block_id(id: &str) -> bool {
    !id.is_empty()
        && id.trim() == id
        && id.chars().count() <= 200
        && !id.chars().any(char::is_control)
}

async fn load_done_blocks(db: Option<&CoachDb>) -> HashSet<String> {
    let Some(db) = db else {
        return HashSet::new();
    };
    match db
        .read(|tx, s| {
            let rows: Vec<SelectScheduleBlockDone> =
                tx.select(()).from(s.schedule_block_done).all()?;
            Ok(rows
                .into_iter()
                .map(|row| row.block_id)
                .collect::<HashSet<_>>())
        })
        .await
    {
        Ok(ids) => ids,
        Err(error) => {
            eprintln!("Schedule done-state read unavailable: {error}");
            HashSet::new()
        }
    }
}

type Items = Vec<(&'static str, ScheduleItem)>;

/// A day's items, and the sources that didn't answer.
async fn read_day(
    sources: &ScheduleSources,
    day: &ScheduleDay,
    done_ids: &HashSet<String>,
) -> (Items, Vec<&'static str>) {
    let reads = sources.sources.iter().map(|source| async {
        let read = tokio::time::timeout(sources.answer_within, (source.read)(day)).await;
        (source.id, read)
    });
    let mut items = Vec::new();
    let mut failed = Vec::new();
    for (id, result) in join_all(reads).await {
        match result {
            Ok(Ok(batch)) => items.extend(batch.into_iter().map(|mut item| {
                let block_id = format!("{id}:{}", item.id);
                // Career's steps know themselves whether they're done.
                if id != "career" && done_ids.contains(&block_id) {
                    item.done = true;
                }
                (id, item)
            })),
            _ => failed.push(id),
        }
    }
    (items, failed)
}

async fn project_day(
    sources: &ScheduleSources,
    day: &ScheduleDay,
    now: Timestamp,
    done_ids: &HashSet<String>,
) -> Agenda {
    let (items, failed) = read_day(sources, day, done_ids).await;
    project(day, now, items, failed)
}

/// What is still to do today, the next one first. `None` when something kept here couldn't be read.
/// The budget is elsewhere, and while it doesn't answer everything but its bills is still true.
pub(crate) async fn ahead_today(sources: &ScheduleSources) -> Option<Vec<AgendaBlock>> {
    let day = ScheduleDay::new(clock::today(), clock::zone()).ok()?;
    let done_ids = load_done_blocks(sources.db.as_ref()).await;
    let agenda = project_day(sources, &day, clock::now(), &done_ids).await;
    let whole = (agenda.failed_sources.iter()).all(|id| *id == crate::money::bills::SOURCE);
    whole.then(|| open_first(agenda))
}

/// Today, with what the owner's sleep adds to it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TodaysAgenda {
    #[serde(flatten)]
    agenda: Agenda,
    evening: Option<Evening>,
    before_bed: Vec<BeforeBed>,
    /// What else makes sense now, when little or nothing is planned.
    ideas: Vec<Idea>,
    /// The next thing planned on a later day, when nothing is left for this one.
    ahead: Option<Evening>,
}

/// A day that isn't today, and what is open on it. After midnight, before the owner sleeps: the
/// day before.
#[derive(Serialize)]
pub(crate) struct Evening {
    pub day: Date,
    pub blocks: Vec<AgendaBlock>,
}

/// Due at a time the owner is usually asleep, so it has to be thought of before that.
#[derive(Serialize)]
struct BeforeBed {
    id: String,
    title: String,
    area: String,
    at: String,
    action: Option<AppAction>,
}

async fn awake_now(sources: &ScheduleSources) -> Option<Awake> {
    let today = clock::today();
    let read = (sources.db.as_ref()?).read(move |tx, s| Awake::load(tx, s, today, today));
    match read.await {
        Ok(awake) => Some(awake),
        Err(error) => {
            eprintln!("Sleep unavailable for the schedule: {error}");
            None
        }
    }
}

async fn evening(
    sources: &ScheduleSources,
    awake: &Awake,
    today: &Agenda,
    now: Timestamp,
    done_ids: &HashSet<String>,
) -> Option<Evening> {
    let day = ScheduleDay::new(awake.evening()?, clock::zone()).ok()?;
    let agenda = project_day(sources, &day, now, done_ids).await;
    let mut blocks = still_open(&day, agenda);
    blocks.retain(|block| today.blocks.iter().all(|one| one.id != block.id));
    Some(Evening {
        day: day.date,
        blocks,
    })
}

/// The next day of the coming week with something to do on it, and the first of that.
async fn ahead(sources: &ScheduleSources, now: Timestamp, today: Date) -> Option<Evening> {
    let done_ids = HashSet::new();
    for days in 1..=6 {
        let day = ScheduleDay::new(today.checked_add(days.days()).ok()?, clock::zone()).ok()?;
        let agenda = project_day(sources, &day, now, &done_ids).await;
        let first = agenda.blocks.into_iter().find(|block| !block.done);
        if let Some(block) = first {
            return Some(Evening {
                day: day.date,
                blocks: vec![block],
            });
        }
    }
    None
}

async fn before_bed(
    sources: &ScheduleSources,
    awake: &Awake,
    now: Timestamp,
    done_ids: &HashSet<String>,
) -> Vec<BeforeBed> {
    let zone = clock::zone();
    let Some(sleep) = awake.next_sleep() else {
        return Vec::new();
    };
    let on = |at: Timestamp| at.to_zoned_datetime(zone.clone()).date();
    let mut dates = vec![on(sleep.fell_asleep), on(sleep.woke)];
    dates.dedup();
    let mut found = Vec::new();
    for date in dates {
        let Ok(day) = ScheduleDay::new(date, zone.clone()) else {
            continue;
        };
        let (items, _) = read_day(sources, &day, done_ids).await;
        found.extend(items.into_iter().filter_map(|(source, item)| {
            let ScheduleTime::Due { at } = item.time else {
                return None;
            };
            let asleep = sleep.fell_asleep <= at && at < sleep.woke && at > now;
            (asleep && !item.done).then(|| BeforeBed {
                id: format!("{source}:{}", item.id),
                title: item.title,
                area: item.workspace,
                at: clock::written(at, zone.clone()),
                action: item.action,
            })
        }));
    }
    found
}

async fn agenda(
    State(sources): State<Arc<ScheduleSources>>,
    Query(query): Query<AgendaQuery>,
) -> Result<(HeaderMap, Json<TodaysAgenda>), StatusCode> {
    let now = clock::now();
    let zone = clock::zone();
    let date = query
        .day
        .unwrap_or_else(|| now.to_zoned_datetime(zone.clone()).date());
    let day = ScheduleDay::new(date, zone).map_err(|_| StatusCode::BAD_REQUEST)?;
    let done_ids = load_done_blocks(sources.db.as_ref()).await;
    let agenda = project_day(&sources, &day, now, &done_ids).await;
    let awake = if day.date == clock::today() {
        awake_now(&sources).await
    } else {
        None
    };
    let (evening, before_bed) = match &awake {
        Some(awake) => (
            evening(&sources, awake, &agenda, now, &done_ids).await,
            before_bed(&sources, awake, now, &done_ids).await,
        ),
        None => (None, Vec::new()),
    };
    let (ideas, ahead) = if day.date == clock::today() {
        let ideas = facts::ideas(&sources, &agenda, evening.as_ref()).await;
        let open = agenda.remaining + evening.as_ref().map_or(0, |evening| evening.blocks.len());
        let ahead = match open {
            0 => ahead(&sources, now, day.date).await,
            _ => None,
        };
        (ideas, ahead)
    } else {
        (Vec::new(), None)
    };
    Ok((
        no_store(),
        Json(TodaysAgenda {
            agenda,
            evening,
            before_bed,
            ideas,
            ahead,
        }),
    ))
}

#[derive(Deserialize)]
struct WeekQuery {
    /// First day shown; defaults to this week's Monday.
    start: Option<Date>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Week {
    start: Date,
    end: Date,
    today: Date,
    days: Vec<WeekDay>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WeekDay {
    date: Date,
    is_today: bool,
    blocks: Vec<AgendaBlock>,
    remaining: usize,
    failed_sources: Vec<&'static str>,
}

/// Seven days, each projected exactly as `/day` projects it.
async fn week(
    State(sources): State<Arc<ScheduleSources>>,
    Query(query): Query<WeekQuery>,
) -> Result<(HeaderMap, Json<Week>), StatusCode> {
    let now = clock::now();
    let zone = clock::zone();
    let today = now.to_zoned_datetime(zone.clone()).date();
    let start = match query.start {
        Some(start) => start,
        None => today
            .checked_sub(i64::from(today.weekday().to_monday_zero_offset()).days())
            .map_err(|_| StatusCode::BAD_REQUEST)?,
    };
    let days = (0..7)
        .map(|offset| {
            let date = start.checked_add(offset.days())?;
            ScheduleDay::new(date, zone.clone())
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    let done_ids = load_done_blocks(sources.db.as_ref()).await;
    let agendas = join_all(
        days.iter()
            .map(|day| project_day(&sources, day, now, &done_ids)),
    )
    .await;
    let days: Vec<WeekDay> = days
        .iter()
        .zip(agendas)
        .map(|(day, agenda)| WeekDay {
            date: day.date,
            is_today: day.date == today,
            blocks: agenda.blocks,
            remaining: agenda.remaining,
            failed_sources: agenda.failed_sources,
        })
        .collect();
    Ok((
        no_store(),
        Json(Week {
            start,
            end: days.last().map_or(start, |day| day.date),
            today,
            days,
        }),
    ))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BlockDoneView {
    id: String,
    done: bool,
    done_at: String,
}

impl From<SelectScheduleBlockDone> for BlockDoneView {
    fn from(row: SelectScheduleBlockDone) -> Self {
        Self {
            id: row.block_id,
            done: true,
            done_at: row.done_at,
        }
    }
}

/// A check-off as the change feed sends it: the answer to `PUT /blocks/{id}/done`.
pub(crate) fn sync_record(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<serde_json::Value>> {
    let row: Option<SelectScheduleBlockDone> = tx
        .select(())
        .from(s.schedule_block_done)
        .r#where(eq(s.schedule_block_done.block_id, id))
        .get()?;
    row.map(|row| Ok(serde_json::to_value(BlockDoneView::from(row))?))
        .transpose()
}

fn unknown_block() -> (StatusCode, String) {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        "Choose a valid schedule block id.".into(),
    )
}

/// A career step's check finishes the step, or takes it back.
fn step_answer(step: Step) -> Result<SelectCareerLog, (StatusCode, String)> {
    match step {
        Step::Changed(entry) => Ok(entry),
        Step::Stale => Err((
            StatusCode::CONFLICT,
            "That step changed. Reload to see the latest.".into(),
        )),
        Step::Missing => Err((StatusCode::NOT_FOUND, "Unknown career step.".into())),
    }
}

fn done_unavailable(error: StorageError) -> (StatusCode, String) {
    eprintln!("Schedule done storage unavailable: {error}");
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "Couldn't update that schedule block. Try again.".into(),
    )
}

async fn mark_done(
    State(sources): State<Arc<ScheduleSources>>,
    Path(id): Path<String>,
) -> Result<(HeaderMap, Json<BlockDoneView>), (StatusCode, String)> {
    if !valid_block_id(&id) {
        return Err(unknown_block());
    }
    let Some(db) = sources.db.as_ref() else {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "Schedule check-offs are unavailable.".into(),
        ));
    };
    if let Some(StepBlock::Next(lead)) = StepBlock::parse(&id) {
        let step = career::check_off(db, lead.to_owned()).await;
        let entry = step_answer(step.map_err(done_unavailable)?)?;
        let view = BlockDoneView {
            id: StepBlock::done_id(&entry),
            done: true,
            done_at: entry.at,
        };
        return Ok((no_store(), Json(view)));
    }
    let block_id = id.clone();
    let row = db
        .write(move |tx, s| {
            let table = s.schedule_block_done;
            let inserted = tx
                .insert(table)
                .values([InsertScheduleBlockDone::new(&block_id)])
                .on_conflict_do_nothing()
                .execute()?;
            if inserted > 0 {
                crate::sync::touch(tx, s, EntityType::ScheduleDone, &block_id)?;
            }
            let row: Option<SelectScheduleBlockDone> = tx
                .select(())
                .from(table)
                .r#where(eq(table.block_id, &block_id))
                .get()?;
            row.ok_or_else(|| vanished("the schedule block check-off"))
        })
        .await
        .map_err(done_unavailable)?;
    Ok((no_store(), Json(row.into())))
}

#[derive(Default, Deserialize)]
struct ClearQuery {
    /// The day and time a career step was due, for its Undo.
    day: Option<Date>,
    time: Option<String>,
}

async fn clear_done(
    State(sources): State<Arc<ScheduleSources>>,
    Path(id): Path<String>,
    Query(query): Query<ClearQuery>,
) -> Result<(HeaderMap, StatusCode), (StatusCode, String)> {
    if !valid_block_id(&id) {
        return Err(unknown_block());
    }
    let Some(db) = sources.db.as_ref() else {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "Schedule check-offs are unavailable.".into(),
        ));
    };
    if let Some(StepBlock::Done(entry)) = StepBlock::parse(&id) {
        let step = career::uncheck(db, entry, query.day, query.time).await;
        step_answer(step.map_err(done_unavailable)?)?;
        return Ok((no_store(), StatusCode::NO_CONTENT));
    }
    db.write(move |tx, s| {
        let table = s.schedule_block_done;
        let cleared = tx
            .delete(table)
            .r#where(eq(table.block_id, &id))
            .execute()?;
        if cleared > 0 {
            crate::sync::touch(tx, s, EntityType::ScheduleDone, &id)?;
        }
        Ok(())
    })
    .await
    .map_err(done_unavailable)?;
    Ok((no_store(), StatusCode::NO_CONTENT))
}

#[cfg(test)]
mod today_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use coach_core::calendar::{
        CalendarReader, CalendarSource, DeviceEvent, NativeAccess, NativeReadError,
    };
    use coach_core::schedule::ItemKind;

    struct WriteOnlyCalendar;
    impl CalendarReader for WriteOnlyCalendar {
        type Error = std::convert::Infallible;

        fn calendar_access(&self) -> NativeAccess {
            NativeAccess::WriteOnly
        }

        async fn events(&self, _day: &ScheduleDay) -> Result<Vec<DeviceEvent>, Self::Error> {
            panic!("write-only access must never call the native reader")
        }
    }

    #[tokio::test]
    async fn write_only_calendar_is_not_read() {
        let day =
            ScheduleDay::new(jiff::civil::date(2026, 12, 2), jiff::tz::TimeZone::UTC).unwrap();
        assert!(matches!(
            CalendarSource(WriteOnlyCalendar).read(&day).await,
            Err(NativeReadError::Access(NativeAccess::WriteOnly))
        ));
    }

    #[tokio::test]
    async fn an_unavailable_device_does_not_remove_the_workspaces_schedule() {
        let (db, path) = crate::foods::tests::temp_db("schedule-device");
        out_for_dinner(&db, "2026-12-02").await;
        let mut sources = sources(
            db.clone(),
            crate::money::Money::offline(db.clone()),
            crate::plan::test_library(),
        );
        sources.add(CalendarSource(WriteOnlyCalendar));
        let (_, Json(TodaysAgenda { agenda, .. })) = super::agenda(
            State(Arc::new(sources)),
            Query(AgendaQuery {
                day: Some(jiff::civil::date(2026, 12, 2)),
            }),
        )
        .await
        .unwrap();
        assert_eq!(agenda.failed_sources, vec!["device-calendar"]);
        let areas: Vec<_> = agenda
            .blocks
            .iter()
            .map(|block| block.area.as_str())
            .collect();
        assert_eq!(areas, ["cooking"]);
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    /// Answers with one thing for the day, or never.
    struct Answers(&'static str, bool);
    impl ScheduleSource for Answers {
        type Error = std::convert::Infallible;

        fn id(&self) -> &'static str {
            self.0
        }

        async fn read(&self, day: &ScheduleDay) -> Result<Vec<ScheduleItem>, Self::Error> {
            if !self.1 {
                std::future::pending::<()>().await;
            }
            Ok(vec![ScheduleItem {
                id: "one".into(),
                workspace: self.0.into(),
                title: "Something".into(),
                reason: None,
                time: ScheduleTime::AllDay {
                    start: day.date,
                    end_exclusive: day.tomorrow,
                },
                kind: ItemKind::Reminder,
                done: false,
                action: None,
            }])
        }
    }

    #[tokio::test]
    async fn a_source_that_takes_too_long_is_named_and_the_others_still_show() {
        let (db, path) = crate::foods::tests::temp_db("schedule-slow");
        let mut sources = ScheduleSources::new(
            db.clone(),
            crate::plan::state(db.clone(), crate::plan::test_library()),
        );
        sources.answer_within = Duration::from_millis(20);
        sources.add(Answers("slow", false));
        sources.add(Answers("quick", true));
        let day = Some(jiff::civil::date(2026, 12, 2));
        let (_, Json(TodaysAgenda { agenda, .. })) =
            super::agenda(State(Arc::new(sources)), Query(AgendaQuery { day }))
                .await
                .unwrap();
        assert_eq!(agenda.failed_sources, ["slow"]);
        let ids: Vec<_> = agenda.blocks.iter().map(|block| &*block.id).collect();
        assert_eq!(ids, ["quick:one"]);
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    async fn out_for_dinner(db: &CoachDb, day: &'static str) {
        db.write_fixture(move |tx, s| {
            let dinner = crate::storage::InsertDinner::new(day, vec![], crate::storage::now());
            tx.insert(s.dinner)
                .values([dinner.with_kind("out")])
                .execute()
        })
        .await
        .unwrap();
    }

    fn json<T: Serialize>(value: &T) -> serde_json::Value {
        serde_json::to_value(value).unwrap()
    }

    #[tokio::test]
    async fn career_next_steps_show_on_their_day_and_in_the_week() {
        let _held = clock::held::at("2026-12-02T08:00", "UTC");
        let (db, path) = crate::foods::tests::temp_db("schedule-career");
        let seeded = jiff::civil::date(2026, 12, 2);
        crate::career::invented::add_leads(&db, seeded).await;
        let state = || {
            State(Arc::new(sources(
                db.clone(),
                crate::money::Money::offline(db.clone()),
                crate::plan::test_library(),
            )))
        };

        let (_, Json(TodaysAgenda { agenda, .. })) =
            super::agenda(state(), Query(AgendaQuery { day: Some(seeded) }))
                .await
                .unwrap();
        let career: Vec<_> = agenda
            .blocks
            .iter()
            .filter(|block| block.area == "career")
            .map(json)
            .collect();
        assert_eq!(
            career.len(),
            2,
            "Northwind and Halden are due on the seed day"
        );
        assert_eq!(career[0]["id"], "career:northwind");
        assert_eq!(career[0]["start"], "10:30");
        assert_eq!(career[0]["action"]["href"], "/career?lead=northwind");
        assert!(
            career[0]["title"]
                .as_str()
                .unwrap()
                .starts_with("Northwind Freight: ")
        );
        assert_eq!(career[1]["id"], "career:halden");
        assert_eq!(career[1]["start"], "14:00");

        // Mon 30 Nov – Sun 6 Dec: Moss is due Fri 4 (all day); Arcway Tue 8 and Tern Wed 9 fall outside.
        let (_, Json(week)) = super::week(
            state(),
            Query(WeekQuery {
                start: Some(jiff::civil::date(2026, 11, 30)),
            }),
        )
        .await
        .unwrap();
        let week = json(&week);
        assert_eq!(week["start"], "2026-11-30");
        assert_eq!(week["end"], "2026-12-06");
        let days = week["days"].as_array().unwrap();
        assert_eq!(days.len(), 7);
        let career_on = |index: usize| -> Vec<String> {
            days[index]["blocks"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|block| block["area"] == "career")
                .map(|block| block["id"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(days[2]["date"], "2026-12-02");
        assert_eq!(career_on(2), ["career:northwind", "career:halden"]);
        assert_eq!(career_on(4), ["career:moss"]);
        let moss = days[4]["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|block| block["id"] == "career:moss")
            .unwrap();
        assert_eq!(moss["start"], "All day");
        for index in [0, 1, 3, 5, 6] {
            assert!(career_on(index).is_empty(), "day {index}");
        }
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn checking_a_career_step_finishes_that_step_and_no_later_one() {
        let (db, path) = crate::foods::tests::temp_db("schedule-career-check");
        let today = clock::today();
        crate::career::invented::add_leads(&db, today).await;
        let state = Arc::new(sources(
            db.clone(),
            crate::money::Money::offline(db.clone()),
            crate::plan::test_library(),
        ));
        let steps = async || -> Vec<(String, String, bool)> {
            let query = AgendaQuery { day: None };
            let (_, Json(TodaysAgenda { agenda, .. })) =
                super::agenda(State(state.clone()), Query(query))
                    .await
                    .unwrap();
            let blocks = agenda.blocks.into_iter();
            blocks
                .filter(|block| block.title.starts_with("Northwind"))
                .map(|block| (block.id, block.start, block.done))
                .collect()
        };
        let open = ("career:northwind".to_owned(), "10:30".to_owned(), false);
        assert_eq!(steps().await, std::slice::from_ref(&open));

        let check = || mark_done(State(state.clone()), Path("career:northwind".into()));
        let (_, Json(done)) = check().await.unwrap();
        let after = steps().await;
        assert_eq!(after.len(), 1, "{after:?}");
        assert_eq!((&after[0].0, after[0].2), (&done.id, true));
        // The same check again, after an answer that was lost.
        assert_eq!(check().await.unwrap().1.0.id, done.id);

        // Undo brings the step back as it was, with its time.
        let undo = Query(ClearQuery {
            day: None,
            time: Some("10:30".into()),
        });
        let undone = clear_done(State(state.clone()), Path(done.id.clone()), undo).await;
        assert_eq!(undone.unwrap().1, StatusCode::NO_CONTENT);
        assert_eq!(steps().await, [open]);
        drop(state);
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn the_plan_puts_a_workout_on_each_preferred_day() {
        let _held = clock::held::at("2026-11-30T08:00", "UTC");
        let (db, path) = crate::foods::tests::temp_db("schedule-fitness");
        let state = || {
            State(Arc::new(sources(
                db.clone(),
                crate::money::Money::offline(db.clone()),
                crate::plan::test_library(),
            )))
        };
        let fitness_on = |week: &Week| -> Vec<String> {
            week.days
                .iter()
                .flat_map(|day| &day.blocks)
                .filter(|block| block.area == "fitness")
                .map(|block| block.id.clone())
                .collect()
        };
        let query = || {
            Query(WeekQuery {
                start: Some(jiff::civil::date(2026, 11, 30)),
            })
        };
        let (_, Json(week)) = super::week(state(), query()).await.unwrap();
        assert!(fitness_on(&week).is_empty(), "no plan, no workouts");

        let plan: coach_core::plan::PlanVersion = serde_json::from_value(serde_json::json!({
            "version": 0,
            "daysPerWeek": 2,
            "preferredDays": ["mon", "thu"],
            "sessionMinutes": 30,
            "locations": [{ "id": "home", "name": "Home", "isDefault": true }]
        }))
        .unwrap();
        db.write_fixture(move |tx, s| {
            tx.insert(s.training_plan)
                .values([crate::storage::InsertTrainingPlan::new(1u32, plan.plan).with_id(1)])
                .execute()
        })
        .await
        .unwrap();
        let (_, Json(week)) = super::week(state(), query()).await.unwrap();
        assert_eq!(
            fitness_on(&week),
            ["fitness:2026-11-30:workout", "fitness:2026-12-03:workout"]
        );
        let monday = &week.days[0].blocks;
        let workout = monday.iter().find(|block| block.area == "fitness").unwrap();
        assert_eq!(json(workout)["action"]["href"], "/fitness");
        assert_eq!(workout.reason.as_deref(), Some("General fitness"));
        assert!(!workout.done);
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn schedule_emits_factual_reasons_automatic_done_and_explicit_checkoffs() {
        let _held = clock::held::at("2026-12-03T08:00", "UTC");
        let (db, path) = crate::foods::tests::temp_db("schedule-reasons-done");
        let day = jiff::civil::date(2026, 12, 3); // Thursday
        crate::career::invented::add_leads(&db, day).await;

        // A Thursday workout, and dinner out.
        out_for_dinner(&db, "2026-12-03").await;
        let plan: coach_core::plan::PlanVersion = serde_json::from_value(serde_json::json!({
            "version": 0,
            "goal": "strength",
            "focus": "upper",
            "daysPerWeek": 1,
            "preferredDays": ["thu"],
            "sessionMinutes": 40,
            "locations": [{ "id": "home", "name": "Home", "isDefault": true }]
        }))
        .unwrap();
        db.write_fixture(move |tx, s| {
            tx.insert(s.training_plan)
                .values([crate::storage::InsertTrainingPlan::new(1u32, plan.plan).with_id(1)])
                .execute()?;
            Ok(())
        })
        .await
        .unwrap();

        let state = Arc::new(sources(
            db.clone(),
            crate::money::Money::offline(db.clone()),
            crate::plan::test_library(),
        ));
        let (
            _,
            Json(TodaysAgenda {
                agenda: initial, ..
            }),
        ) = super::agenda(State(state.clone()), Query(AgendaQuery { day: Some(day) }))
            .await
            .unwrap();

        let by_id =
            |agenda: &Agenda, id: &str| agenda.blocks.iter().find(|block| block.id == id).cloned();
        let dinner = by_id(&initial, "dinner:2026-12-03:dinner").unwrap();
        assert_eq!(
            (dinner.title.as_str(), dinner.start.as_str(), dinner.done),
            ("Eating out", "Evening", false)
        );

        let workout = by_id(&initial, "fitness:2026-12-03:workout").unwrap();
        assert_eq!(workout.reason.as_deref(), Some("Strength · Upper"));
        assert!(!workout.done);

        let career = by_id(&initial, "career:northwind").unwrap();
        assert_eq!(
            career.reason.as_deref(),
            Some("Junior software developer · Warehouse tools · Applied")
        );
        assert!(!career.done);

        // Explicit check-off via PUT /blocks/{id}/done (idempotent) updates /day and /week.
        let (_, Json(done_view)) = mark_done(
            State(state.clone()),
            Path("dinner:2026-12-03:dinner".to_owned()),
        )
        .await
        .unwrap();
        assert!(done_view.done);
        let (_, Json(done_repeat)) = mark_done(
            State(state.clone()),
            Path("dinner:2026-12-03:dinner".to_owned()),
        )
        .await
        .unwrap();
        assert_eq!(done_repeat.done_at, done_view.done_at);

        // Finish a workout session with 2 logged sets on `day`, and log a note and a finished step.
        db.write_fixture(move |tx, s| {
            let ctx = coach_core::training::SessionContext {
                goal: coach_core::plan::PlanGoal::Strength,
                experience: coach_core::plan::Experience::Beginner,
                default_rest_sec: Some(90),
                place: None,
                without: Default::default(),
                sizes: Default::default(),
                ability: Default::default(),
                targets: Vec::new(),
                lose_fat: false,
                days_a_week: None,
                usual_minutes: None,
                units: coach_core::plan::Units::Lb,
                limitations: vec![],
                equipment: std::collections::BTreeSet::new(),
                zone: None,
            };
            tx.insert(s.workout_session)
                .values([crate::storage::InsertWorkoutSession::new(
                    "sess-1",
                    "sess-req-1",
                    "{}",
                    "Upper",
                    serde_json::json!({}),
                    ctx,
                )
                .with_started_at("2026-12-03T15:00:00.000Z")
                .with_finished_at("2026-12-03T15:35:00.000Z")])
                .execute()?;
            tx.insert(s.training_set)
                .values([
                    crate::storage::InsertTrainingSet::new("set-req-1", "push-up")
                        .with_reps(10u16)
                        .with_workout_session_id("sess-1"),
                    crate::storage::InsertTrainingSet::new("set-req-2", "push-up")
                        .with_reps(10u16)
                        .with_workout_session_id("sess-1"),
                ])
                .execute()?;
            tx.insert(s.career_log)
                .values([crate::storage::InsertCareerLog::new(
                    "northwind",
                    "2026-12-03T16:00:00.000Z",
                    "Sent follow-up email",
                )
                .with_request_id("career-log-req-1")])
                .execute()?;
            tx.insert(s.career_log)
                .values([crate::storage::InsertCareerLog::new(
                    "halden",
                    "2026-12-03T17:00:00.000Z",
                    "Done: Explain the circuit",
                )
                .with_request_id("career-log-req-2")])
                .execute()?;
            Ok(())
        })
        .await
        .unwrap();

        let (
            _,
            Json(TodaysAgenda {
                agenda: updated, ..
            }),
        ) = super::agenda(State(state.clone()), Query(AgendaQuery { day: Some(day) }))
            .await
            .unwrap();
        assert!(by_id(&updated, "dinner:2026-12-03:dinner").unwrap().done);
        let finished_workout = by_id(&updated, "fitness:2026-12-03:workout").unwrap();
        assert!(finished_workout.done);
        assert_eq!(
            finished_workout.reason.as_deref(),
            Some("Finished · 2 sets")
        );
        assert!(
            !by_id(&updated, "career:northwind").unwrap().done,
            "a note on a lead isn't its step done"
        );
        let finished: Vec<_> = updated
            .blocks
            .iter()
            .filter(|block| block.id.starts_with("career:halden:done:"))
            .map(|block| (block.title.as_str(), block.start.as_str(), block.done))
            .collect();
        assert_eq!(
            finished,
            [("Halden Health: Explain the circuit", "17:00", true)]
        );

        // DELETE /blocks/{id}/done clears explicit check-off idempotently.
        let (_, status) = clear_done(
            State(state.clone()),
            Path("dinner:2026-12-03:dinner".to_owned()),
            Query(ClearQuery::default()),
        )
        .await
        .unwrap();
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (_, status_again) = clear_done(
            State(state.clone()),
            Path("dinner:2026-12-03:dinner".to_owned()),
            Query(ClearQuery::default()),
        )
        .await
        .unwrap();
        assert_eq!(status_again, StatusCode::NO_CONTENT);

        let (
            _,
            Json(TodaysAgenda {
                agenda: after_clear,
                ..
            }),
        ) = super::agenda(State(state.clone()), Query(AgendaQuery { day: Some(day) }))
            .await
            .unwrap();
        assert!(
            !by_id(&after_clear, "dinner:2026-12-03:dinner")
                .unwrap()
                .done
        );

        // Invalid block ID gets 422.
        assert_eq!(
            mark_done(State(state), Path(" ".to_owned()))
                .await
                .unwrap_err()
                .0,
            StatusCode::UNPROCESSABLE_ENTITY
        );

        drop(db);
        let _ = std::fs::remove_file(path);
    }
}
