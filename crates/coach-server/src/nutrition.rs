use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::get,
};
use coach_core::nutrition::{FoodEntry, FoodInput, Nutrient, RemovedFood, totals};
use drizzle::core::{
    desc,
    expr::{eq, in_array},
};
use jiff::{Timestamp, civil, tz::TimeZone};
use serde::Serialize;
use time::{Date, macros::format_description};

use crate::awake::Awake;
use crate::clock;
use crate::storage::{CoachDb, DbResult, Schema, SelectFoodLog, SelectPersonalGoal, Tx};

pub fn routes(db: CoachDb) -> Router {
    Router::new()
        .route("/diary/{day}", get(diary).post(log_food))
        .route(
            "/diary/{day}/{request_id}",
            axum::routing::delete(remove_food).put(restore_food),
        )
        .route("/intake", get(crate::intake::read))
        .route(
            "/days/{day}",
            axum::routing::put(crate::intake::answer).delete(crate::intake::forget),
        )
        .with_state(db)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Diary {
    entries: Vec<DiaryEntry>,
    /// Of the calendar day.
    nutrients: [Nutrient; 4],
    while_up: Option<WhileUp>,
}

/// What was eaten from getting up to going to sleep, where that isn't what the calendar day has:
/// something was eaten after midnight. The day's targets are for this then. Each food is in one
/// day's and in one time up, so neither counts anything twice.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WhileUp {
    /// The day it began on. Just after midnight, today's page has the one from yesterday.
    day: civil::Date,
    /// When that was, if Apple Health recorded it.
    woke_at: Option<String>,
    nutrients: [Nutrient; 4],
    after_midnight: AfterMidnight,
}

#[derive(Serialize)]
struct AfterMidnight {
    foods: usize,
    calories: Nutrient,
}

/// An entry with its ID: what logged it, a form (a UUID) or a cooked meal (`cook:<uuid>`).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DiaryEntry {
    request_id: String,
    /// When it was logged, by the clock of that place. `None` when it was logged on another day,
    /// so that only its day is known.
    at: Option<String>,
    /// After midnight, and before the owner slept.
    after_midnight: bool,
    #[serde(flatten)]
    entry: FoodEntry,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EntryRecord {
    request_id: String,
    day: String,
    #[serde(flatten)]
    entry: FoodEntry,
}

/// One diary entry as the change feed sends it, with its day.
pub(crate) fn sync_record(
    tx: &Tx<'_>,
    s: Schema,
    request_id: &str,
) -> DbResult<Option<serde_json::Value>> {
    let row: Option<SelectFoodLog> = tx
        .select(())
        .from(s.food_log)
        .r#where(eq(s.food_log.request_id, request_id))
        .get()?;
    row.map(|row| {
        Ok(serde_json::to_value(EntryRecord {
            request_id: row.request_id,
            day: row.day,
            entry: row.payload,
        })?)
    })
    .transpose()
}

fn valid_day(day: &str) -> bool {
    Date::parse(day, format_description!("[year]-[month]-[day]")).is_ok()
}

/// The food around one day, newest first, and the time up each was eaten in.
struct Eaten {
    day: civil::Date,
    foods: Vec<Food>,
    /// The day whose time up `day` is about.
    up: civil::Date,
    awake: Awake,
}

struct Food {
    row: SelectFoodLog,
    day: civil::Date,
    at: Option<Timestamp>,
    /// The day whose evening it was, for food after midnight.
    evening: Option<civil::Date>,
}

impl Food {
    /// The day the owner had got up on.
    fn up(&self) -> civil::Date {
        self.evening.unwrap_or(self.day)
    }
}

impl Eaten {
    fn load(tx: &Tx<'_>, s: Schema, day: civil::Date) -> DbResult<Self> {
        let near = [day.yesterday(), Ok(day), day.tomorrow()];
        let near: Vec<civil::Date> = near.into_iter().flatten().collect();
        let (first, last) = (near[0], near[near.len() - 1]);
        let awake = Awake::load(tx, s, first, last)?;
        let days: Vec<String> = near.iter().map(ToString::to_string).collect();
        let rows: Vec<SelectFoodLog> = tx
            .select(())
            .from(s.food_log)
            .r#where(in_array(s.food_log.day, days))
            .order_by(desc(s.food_log.id))
            .all()?;
        let foods = rows
            .into_iter()
            .filter_map(|row| {
                let zone = clock::zone_of(row.zone.as_deref());
                let day: civil::Date = row.day.parse().ok()?;
                let logged = (row.logged_at.as_deref()).and_then(|at| at.parse::<Timestamp>().ok());
                let at = logged.filter(|at| at.to_zoned_datetime(zone.clone()).date() == day);
                Some(Food {
                    evening: at.and_then(|at| awake.evening_of(at, &zone)),
                    row,
                    day,
                    at,
                })
            })
            .collect();
        let up = (day == clock::today()).then(|| awake.evening()).flatten();
        Ok(Self {
            day,
            foods,
            up: up.unwrap_or(day),
            awake,
        })
    }

    fn of_day(&self) -> impl Iterator<Item = &Food> {
        self.foods.iter().filter(|food| food.day == self.day)
    }

    fn while_up(&self) -> impl Iterator<Item = &Food> {
        self.foods.iter().filter(|food| food.up() == self.up)
    }
}

fn entries<'a>(foods: impl Iterator<Item = &'a Food>) -> Vec<FoodEntry> {
    foods.map(|food| food.row.payload.clone()).collect()
}

/// What the day's targets are compared with: everything eaten since the owner got up, or that
/// calendar day when their sleep isn't known. With the day they got up on: just after midnight,
/// that is the day before.
pub(crate) fn toward_targets(
    tx: &Tx<'_>,
    s: Schema,
    day: civil::Date,
) -> DbResult<(civil::Date, Vec<FoodEntry>)> {
    let eaten = Eaten::load(tx, s, day)?;
    Ok((eaten.up, entries(eaten.while_up())))
}

fn read_diary(tx: &Tx<'_>, s: Schema, day: civil::Date) -> DbResult<Diary> {
    let goal: Option<SelectPersonalGoal> = tx
        .select(())
        .from(s.personal_goal)
        .r#where(eq(s.personal_goal.id, 1))
        .get()?;
    let goal = goal.map(|row| row.payload).unwrap_or_default();
    let eaten = Eaten::load(tx, s, day)?;
    let ids = |foods: Vec<&Food>| -> Vec<i64> { foods.iter().map(|food| food.row.id).collect() };
    let same = ids(eaten.of_day().collect()) == ids(eaten.while_up().collect());
    let while_up = (!same).then(|| {
        let late = entries(eaten.while_up().filter(|food| food.evening.is_some()));
        let woke = eaten.awake.began_on(eaten.up).map(|up| up.woke);
        let [calories, ..] = totals(&late, &Default::default());
        WhileUp {
            day: eaten.up,
            woke_at: woke
                .filter(|woke| woke.known == coach_core::awake::Known::Recorded)
                .map(|woke| clock::written(woke.at, clock::zone())),
            nutrients: totals(&entries(eaten.while_up()), &goal),
            after_midnight: AfterMidnight {
                foods: late.len(),
                calories,
            },
        }
    });
    Ok(Diary {
        nutrients: totals(&entries(eaten.of_day()), &goal),
        while_up,
        entries: eaten
            .of_day()
            .map(|food| DiaryEntry {
                request_id: food.row.request_id.clone(),
                at: food
                    .at
                    .map(|at| clock::written(at, clock::zone_of(food.row.zone.as_deref()))),
                after_midnight: food.evening.is_some(),
                entry: food.row.payload.clone(),
            })
            .collect(),
    })
}

async fn diary(
    State(db): State<CoachDb>,
    Path(day): Path<String>,
) -> Result<Json<Diary>, StatusCode> {
    let day: civil::Date = (day.parse().ok())
        .filter(|_| valid_day(&day))
        .ok_or(StatusCode::NOT_FOUND)?;
    db.read(move |tx, s| read_diary(tx, s, day))
        .await
        .map(Json)
        .map_err(|error| {
            eprintln!("Unable to open diary: {error}");
            StatusCode::SERVICE_UNAVAILABLE
        })
}

/// Removes one entry and answers with what `restore_food` needs to put it back. Already gone is
/// `null`, so a retry is safe.
async fn remove_food(
    State(db): State<CoachDb>,
    Path((day, request_id)): Path<(String, String)>,
) -> Result<Json<Option<RemovedFood>>, StatusCode> {
    db.remove_food(request_id, day)
        .await
        .map(Json)
        .map_err(|error| {
            eprintln!("Unable to remove diary entry: {error}");
            StatusCode::SERVICE_UNAVAILABLE
        })
}

/// Undoes a removal: the same entry, ID and place in the day.
async fn restore_food(
    State(db): State<CoachDb>,
    Path((day, request_id)): Path<(String, String)>,
    Json(removed): Json<RemovedFood>,
) -> Result<StatusCode, (StatusCode, &'static str)> {
    if !valid_day(&day) {
        return Err((StatusCode::NOT_FOUND, "Choose a valid diary date."));
    }
    if removed.position < 1 || request_id.trim().is_empty() || request_id.len() > 100 {
        return Err((StatusCode::UNPROCESSABLE_ENTITY, "Reload and try again."));
    }
    let removed = RemovedFood {
        entry: (removed.entry.checked())
            .map_err(|message| (StatusCode::UNPROCESSABLE_ENTITY, message))?,
        logged_at: (removed.logged_at).filter(|at| at.parse::<Timestamp>().is_ok()),
        zone: removed.zone.filter(|zone| TimeZone::get(zone).is_ok()),
        ..removed
    };
    match db.restore_food(request_id, day, removed).await {
        Ok(true) => Ok(StatusCode::NO_CONTENT),
        Ok(false) => Err((
            StatusCode::CONFLICT,
            "This entry changed since you removed it. Reload to see it.",
        )),
        Err(error) => {
            eprintln!("Unable to restore diary entry: {error}");
            Err((
                StatusCode::SERVICE_UNAVAILABLE,
                "Couldn't put the food back. Try again.",
            ))
        }
    }
}

async fn log_food(
    State(db): State<CoachDb>,
    Path(day): Path<String>,
    Json(input): Json<FoodInput>,
) -> Result<StatusCode, (StatusCode, &'static str)> {
    if !valid_day(&day) {
        return Err((StatusCode::NOT_FOUND, "Choose a valid diary date."));
    }
    let id = input.request_id.to_string();
    let entry = input
        .entry()
        .map_err(|message| (StatusCode::UNPROCESSABLE_ENTITY, message))?;
    match db.log_food(id, day, entry).await {
        Ok(true) => Ok(StatusCode::NO_CONTENT),
        Ok(false) => Err((
            StatusCode::CONFLICT,
            "This form was already used. Reload to log another item.",
        )),
        Err(error) => {
            eprintln!("Unable to write diary entry: {error}");
            Err((
                StatusCode::SERVICE_UNAVAILABLE,
                "Couldn’t confirm the food was logged. Try again.",
            ))
        }
    }
}
