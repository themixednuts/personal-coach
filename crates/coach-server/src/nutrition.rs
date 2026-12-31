use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::get,
};
use coach_core::cooking::with_share;
use coach_core::nutrition::{
    self, EatenBefore, FoodEntry, FoodInput, LATELY_DAYS, Nutrient, RemovedFood, totals,
};
use coach_core::{sync::EntityType, units::Quantity};
use drizzle::core::{
    desc,
    expr::{eq, gte, in_array},
};
use jiff::{Timestamp, ToSpan, civil, tz::TimeZone};
use serde::{Deserialize, Serialize};
use time::{Date, macros::format_description};

use crate::awake::Awake;
use crate::storage::{
    Changed, CoachDb, DbResult, Schema, SelectFoodLog, SelectPersonalGoal, Tx, UpdateFoodLog,
};
use crate::sync::touch;
use crate::{clock, cooking};

pub fn routes(db: CoachDb) -> Router {
    Router::new()
        .route("/diary/{day}", get(diary).post(log_food))
        .route(
            "/diary/{day}/{request_id}",
            axum::routing::delete(remove_food)
                .put(restore_food)
                .patch(change_food),
        )
        .route("/again", get(again))
        .route(
            "/diary/{day}/{request_id}/share",
            axum::routing::post(share),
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

/// Longer ago than this, a food is no longer offered.
const AGAIN_DAYS: i32 = 365;
/// More than anyone scrolls through; the search looks in all of them.
const AGAIN_FOODS: usize = 150;

#[derive(Serialize)]
struct Again {
    foods: Vec<EatenBefore>,
}

/// `GET /again`: the foods the owner logged before, to log once more. Cooked meals, leftovers and
/// shakes have ways of their own, which also take from the kitchen.
fn eaten_before(tx: &Tx<'_>, s: Schema) -> DbResult<Vec<EatenBefore>> {
    let today = clock::today();
    let since = |days: i32| today.saturating_sub(days.days());
    let lately = since(LATELY_DAYS).to_string();
    let rows: Vec<SelectFoodLog> = tx
        .select(())
        .from(s.food_log)
        .r#where(gte(s.food_log.day, since(AGAIN_DAYS).to_string()))
        .order_by((desc(s.food_log.day), desc(s.food_log.id)))
        .all()?;
    let eaten = (rows.iter().filter(|row| !row.request_id.contains(':'))).map(|row| {
        let zone = clock::zone_of(row.zone.as_deref());
        let logged = (row.logged_at.as_deref()).and_then(|at| at.parse::<Timestamp>().ok());
        nutrition::Eaten {
            entry: &row.payload,
            // Logged on another day, its hour isn't when it was eaten.
            at: logged
                .map(|at| at.to_zoned_datetime(zone).datetime())
                .filter(|at| at.date().to_string() == row.day),
            lately: row.day >= lately,
        }
    });
    let now = clock::now().to_zoned_datetime(clock::zone()).datetime();
    let mut foods = nutrition::eaten_before(eaten, now);
    foods.truncate(AGAIN_FOODS);
    Ok(foods)
}

async fn again(State(db): State<CoachDb>) -> Result<Json<Again>, StatusCode> {
    db.read(eaten_before)
        .await
        .map(|foods| Json(Again { foods }))
        .map_err(|error| {
            eprintln!("Unable to read foods eaten before: {error}");
            StatusCode::SERVICE_UNAVAILABLE
        })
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

/// A correction: the entry as the owner saw it, and as it should be.
#[derive(Deserialize)]
struct Correction {
    was: FoodEntry,
    #[serde(flatten)]
    now: FoodInput,
}

/// Corrects an entry the owner logged: it keeps its ID, its time and its place in the day. One that
/// a cook, leftovers or a shake logged is theirs to correct.
async fn change_food(
    State(db): State<CoachDb>,
    Path((day, request_id)): Path<(String, String)>,
    Json(input): Json<Correction>,
) -> Result<StatusCode, (StatusCode, &'static str)> {
    if input.now.request_id.to_string() != request_id {
        return Err((StatusCode::UNPROCESSABLE_ENTITY, "Reload and try again."));
    }
    let entry =
        (input.now.entry()).map_err(|message| (StatusCode::UNPROCESSABLE_ENTITY, message))?;
    match db.change_food(request_id, day, input.was, entry).await {
        Ok(Changed::Done) => Ok(StatusCode::NO_CONTENT),
        Ok(Changed::Gone) => Err((
            StatusCode::NOT_FOUND,
            "This food isn't in your diary any more.",
        )),
        Ok(Changed::Differs) => Err((
            StatusCode::CONFLICT,
            "This entry changed since you opened it. Reload to see it.",
        )),
        Err(error) => {
            eprintln!("Unable to change diary entry: {error}");
            Err((
                StatusCode::SERVICE_UNAVAILABLE,
                "Couldn't save the change. Try again.",
            ))
        }
    }
}

#[derive(Deserialize)]
struct ShareInput {
    share: f64,
}

/// `POST /diary/{day}/{requestId}/share {share}`: how much of a dish that was, for an entry of one
/// nobody says the servings of. 0.5 is half.
async fn share(
    State(db): State<CoachDb>,
    Path((day, request_id)): Path<(String, String)>,
    Json(input): Json<ShareInput>,
) -> Result<StatusCode, (StatusCode, String)> {
    let share = (0.0..=1.0)
        .contains(&input.share)
        .then(|| Quantity::from_f64(input.share))
        .flatten()
        .filter(|share| !share.is_zero())
        .ok_or_else(|| {
            let message = "Say how much of it you ate, up to all of it.";
            (StatusCode::UNPROCESSABLE_ENTITY, message.to_owned())
        })?;
    db.write(move |tx, s| {
        let row: Option<SelectFoodLog> = tx
            .select(())
            .from(s.food_log)
            .r#where(eq(s.food_log.request_id, &request_id))
            .get()?;
        let row = row.filter(|row| row.day == day && row.payload.of_dish.is_some());
        let Some(row) = row else {
            let message = "This entry changed or is gone. Reload to see it.";
            return Ok(Err((StatusCode::CONFLICT, message.to_owned())));
        };
        // A cook keeps what was eaten of it too.
        if let Some(cook) = request_id.strip_prefix("cook:") {
            let ate = cooking::Ate {
                share: Some(input.share),
                ..Default::default()
            };
            let saved = cooking::correct(tx, s, cook, &ate)?;
            return Ok(saved.map(|()| StatusCode::NO_CONTENT));
        }
        let entry = with_share(&row.payload, Some(share));
        if entry != row.payload {
            tx.update(s.food_log)
                .set(UpdateFoodLog::default().with_payload(entry))
                .r#where(eq(s.food_log.request_id, &request_id))
                .execute()?;
            touch(tx, s, EntityType::FoodLog, &request_id)?;
        }
        Ok(Ok(StatusCode::NO_CONTENT))
    })
    .await
    .map_err(|error| {
        eprintln!("Unable to change diary entry: {error}");
        let message = "Couldn't save the change. Try again.";
        (StatusCode::SERVICE_UNAVAILABLE, message.to_owned())
    })?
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

#[cfg(test)]
mod tests {
    use coach_core::nutrition::FoodSource;

    use super::*;
    use crate::foods::tests::temp_db;

    const DAY: &str = "2031-03-12";
    const ID: &str = "0197a000-0000-7000-8000-000000000001";

    fn food(name: &str, portion: &str, calories: Option<u16>) -> FoodEntry {
        FoodEntry {
            name: name.into(),
            portion: portion.into(),
            source: FoodSource::Estimate,
            calories,
            protein_g: None,
            carbs_g: None,
            fat_g: None,
            of_dish: None,
        }
    }

    async fn correct(
        db: &CoachDb,
        id: &str,
        was: FoodEntry,
        name: &str,
        calories: &str,
    ) -> StatusCode {
        let now = serde_json::from_value(serde_json::json!({
            "was": was, "requestId": ID, "name": name, "portion": "2 slices", "source": "estimate",
            "calories": calories, "proteinG": "", "carbsG": "", "fatG": ""
        }));
        let path = Path((DAY.to_owned(), id.to_owned()));
        change_food(State(db.clone()), path, Json(now.unwrap()))
            .await
            .unwrap_or_else(|(status, _)| status)
    }

    #[tokio::test]
    async fn a_correction_keeps_the_time_and_the_place_and_never_undoes_another_one() {
        let (db, path) = temp_db("correct");
        let day = || DAY.to_owned();
        let toast = food("Toast", "1 slice", Some(90));
        db.log_food(ID.into(), day(), toast.clone()).await.unwrap();
        (db.log_food("later".into(), day(), food("Tea", "", None))
            .await)
            .unwrap();
        let rows = |db: CoachDb| async move {
            db.read(|tx, s| -> DbResult<Vec<SelectFoodLog>> {
                tx.select(()).from(s.food_log).all()
            })
            .await
            .unwrap()
        };
        let before = rows(db.clone()).await;

        assert_eq!(correct(&db, ID, toast.clone(), "Toast", "180").await, 204);
        // The answer got lost and it is sent again.
        assert_eq!(correct(&db, ID, toast.clone(), "Toast", "180").await, 204);
        // Another screen still shows the first one.
        assert_eq!(correct(&db, ID, toast.clone(), "Toast", "95").await, 409);
        assert_eq!(correct(&db, ID, toast.clone(), " ", "").await, 422);
        assert_eq!(correct(&db, "later", toast.clone(), "Toast", "").await, 422);

        let after = rows(db.clone()).await;
        assert_eq!(after[0].payload, food("Toast", "2 slices", Some(180)));
        assert_eq!(
            (after[0].id, &after[0].logged_at, &after[0].zone),
            (before[0].id, &before[0].logged_at, &before[0].zone)
        );
        assert_eq!(after[1].payload, before[1].payload);
        db.remove_food(ID.into(), day()).await.unwrap();
        assert_eq!(correct(&db, ID, toast, "Toast", "95").await, 404);
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn what_was_logged_by_hand_is_offered_again_and_a_cooked_meal_is_not() {
        let (db, path) = temp_db("again");
        let today = clock::today();
        let ago = |days: i32| today.saturating_sub(days.days()).to_string();
        for (id, day, entry) in [
            ("a", ago(400), food("Long ago", "1", None)),
            ("b", ago(2), food("Toast", "1 slice", None)),
            ("cook:c", ago(1), food("Stew", "1 serving", Some(500))),
            ("d", ago(1), food("toast", "2 slices", Some(180))),
            ("e", ago(0), food("Tea", "", None)),
        ] {
            db.log_food(id.into(), day, entry).await.unwrap();
        }
        let Json(Again { foods }) = again(State(db.clone())).await.unwrap();
        let listed: Vec<_> = (foods.iter())
            .map(|food| (food.entry.name.as_str(), food.times, food.usual_now))
            .collect();
        assert_eq!(listed, [("toast", 2, false), ("Tea", 1, false)]);
        assert_eq!(foods[0].entry.portion, "2 slices");
        drop(db);
        let _ = std::fs::remove_file(path);
    }
}
