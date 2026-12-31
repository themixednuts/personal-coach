//! How much to eat, and what that is based on (`coach_core::intake`).
//!
//! - `GET /v1/nutrition/intake` → the ranges, what is missing for better ones, and the last days
//!   as they were logged.
//! - `PUT /v1/nutrition/days/{day} {whole}` → the answer to "was that everything?".
//! - `DELETE /v1/nutrition/days/{day}` → it was never answered.

use std::collections::BTreeMap;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use coach_core::goals::Goal;
use coach_core::intake::{
    DayState, DayTargets, Facts, Intake, LoggedDay, WINDOW_DAYS, day_states, day_targets, intake,
};
use coach_core::plan::TrainingPlan;
use drizzle::core::expr::{eq, gte};
use jiff::{ToSpan, civil::Date};
use serde::{Deserialize, Serialize};

use crate::clock;
use crate::storage::{
    CoachDb, DbResult, InsertFoodDay, Schema, SelectFoodDay, SelectFoodLog, SelectPersonalGoal,
    StorageError, Tx, now,
};

type Reply = (StatusCode, &'static str);

/// Days whose log can be asked about.
const ASK_DAYS: i32 = 7;

/// Everything the owner's own data says about eating.
pub struct Numbers {
    pub goal: Goal,
    pub plan: TrainingPlan,
    pub intake: Intake,
    pub targets: DayTargets,
    days: Vec<LoggedDay>,
}

fn logged_days(tx: &Tx<'_>, s: Schema, today: Date) -> DbResult<Vec<LoggedDay>> {
    let since = today.saturating_sub(WINDOW_DAYS.days()).to_string();
    let entries: Vec<SelectFoodLog> = tx
        .select(())
        .from(s.food_log)
        .r#where(gte(s.food_log.day, &since))
        .all()?;
    let answers: Vec<SelectFoodDay> = tx
        .select(())
        .from(s.food_day)
        .r#where(gte(s.food_day.day, &since))
        .all()?;
    let mut days: BTreeMap<Date, LoggedDay> = BTreeMap::new();
    let empty = |day| LoggedDay {
        day,
        entries: 0,
        kcal: 0,
        estimated: 0,
        unknown: 0,
        whole: None,
    };
    for entry in entries {
        let Ok(day) = entry.day.parse() else {
            continue;
        };
        let logged = days.entry(day).or_insert_with(|| empty(day));
        logged.entries += 1;
        match entry.payload.calories {
            Some(kcal) => {
                logged.kcal += u32::from(kcal);
                if entry.payload.is_estimate() {
                    logged.estimated += u32::from(kcal);
                }
            }
            None => logged.unknown += 1,
        }
    }
    for answer in answers {
        if let Ok(day) = answer.day.parse() {
            days.entry(day).or_insert_with(|| empty(day)).whole = Some(answer.whole);
        }
    }
    Ok(days.into_values().collect())
}

pub fn numbers(tx: &Tx<'_>, s: Schema, today: Date) -> DbResult<Numbers> {
    let goal: Option<SelectPersonalGoal> = tx
        .select(())
        .from(s.personal_goal)
        .r#where(eq(s.personal_goal.id, 1))
        .get()?;
    let goal = goal.map(|row| row.payload).unwrap_or_default();
    let plan = crate::plan::read_plan(tx, s)?.plan;
    let weigh_ins: Vec<(Date, f64)> = crate::plan::weigh_ins(tx, s)?
        .into_iter()
        .map(|(at, lb)| (at.to_zoned_datetime(clock::zone()).date(), lb))
        .collect();
    let days = logged_days(tx, s, today)?;
    let intake = intake(&Facts {
        goal: Some(&goal),
        training: plan.goal,
        weigh_ins: &weigh_ins,
        days: &days,
        today,
        water: crate::supplements::water(tx, s)?,
    });
    Ok(Numbers {
        targets: day_targets(&goal, &intake),
        goal,
        plan,
        intake,
        days,
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Day {
    day: Date,
    entries: usize,
    /// Of the entries that say.
    kcal: u32,
    /// Some of those are only estimated.
    about: bool,
    state: DayState,
    /// The owner's answer, when there is one.
    whole: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IntakeView {
    /// The owner doesn't want any numbers.
    off: bool,
    #[serde(flatten)]
    intake: Intake,
    targets: DayTargets,
    /// The last days with something in the diary, the latest first. Today isn't over, so it
    /// isn't there.
    days: Vec<Day>,
}

fn view(tx: &Tx<'_>, s: Schema) -> DbResult<IntakeView> {
    let today = clock::today();
    let numbers = numbers(tx, s, today)?;
    let since = today.saturating_sub(ASK_DAYS.days());
    let mut days: Vec<Day> = numbers
        .days
        .iter()
        .zip(day_states(&numbers.days))
        .filter(|(day, _)| day.day >= since && day.day < today)
        .map(|(day, (_, state))| Day {
            day: day.day,
            entries: day.entries,
            kcal: day.kcal,
            about: day.estimated > 0,
            state,
            whole: day.whole,
        })
        .collect();
    days.reverse();
    Ok(IntakeView {
        off: numbers.goal.food_numbers_off,
        days: if numbers.goal.food_numbers_off {
            Vec::new()
        } else {
            days
        },
        intake: numbers.intake,
        targets: numbers.targets,
    })
}

fn unavailable(error: StorageError) -> Reply {
    eprintln!("Intake unavailable: {error}");
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "Couldn't reach your food log. Try again.",
    )
}

pub async fn read(State(db): State<CoachDb>) -> Result<Json<IntakeView>, Reply> {
    db.read(view).await.map(Json).map_err(unavailable)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    whole: bool,
}

async fn set(db: CoachDb, day: String, whole: Option<bool>) -> Result<Json<IntakeView>, Reply> {
    let Some(day) = day.parse::<Date>().ok().filter(|_| day.len() == 10) else {
        return Err((StatusCode::NOT_FOUND, "Choose a valid diary date."));
    };
    db.write(move |tx, s| {
        let day = day.to_string();
        tx.delete(s.food_day)
            .r#where(eq(s.food_day.day, &day))
            .execute()?;
        if let Some(whole) = whole {
            tx.insert(s.food_day)
                .values([InsertFoodDay::new(day, whole, now())])
                .execute()?;
        }
        view(tx, s)
    })
    .await
    .map(Json)
    .map_err(unavailable)
}

pub async fn answer(
    State(db): State<CoachDb>,
    Path(day): Path<String>,
    Json(input): Json<Answer>,
) -> Result<Json<IntakeView>, Reply> {
    set(db, day, Some(input.whole)).await
}

pub async fn forget(
    State(db): State<CoachDb>,
    Path(day): Path<String>,
) -> Result<Json<IntakeView>, Reply> {
    set(db, day, None).await
}

#[cfg(test)]
mod tests {
    use coach_core::nutrition::{FoodEntry, FoodSource};
    use serde_json::{Value, json};

    use super::*;
    use crate::foods::tests::temp_db;

    async fn seen(db: &CoachDb) -> Value {
        let Json(view) = read(State(db.clone())).await.unwrap();
        serde_json::to_value(view).unwrap()
    }

    #[tokio::test]
    async fn an_empty_log_asks_for_a_weight_and_an_answer_makes_a_day_whole() {
        let (db, path) = temp_db("intake");
        let empty = seen(&db).await;
        assert_eq!(empty["missing"][0]["need"], "weight");
        assert_eq!(empty["targets"]["kcal"], Value::Null);
        assert_eq!(empty["days"], json!([]));

        let yesterday = clock::today().yesterday().unwrap().to_string();
        let coffee = FoodEntry {
            name: "Coffee".into(),
            portion: "1 cup".into(),
            source: FoodSource::Estimate,
            calories: Some(5),
            protein_g: None,
            carbs_g: None,
            fat_g: None,
            of_dish: None,
        };
        db.log_food("coffee-1".into(), yesterday.clone(), coffee)
            .await
            .unwrap();
        assert_eq!(seen(&db).await["days"][0]["state"], "partly");

        let whole = Json(Answer { whole: true });
        let Json(view) = answer(State(db.clone()), Path(yesterday.clone()), whole)
            .await
            .unwrap();
        let view = serde_json::to_value(view).unwrap();
        assert_eq!(view["days"][0]["state"], "whole", "the owner said so");
        let Json(view) = forget(State(db.clone()), Path(yesterday)).await.unwrap();
        let view = serde_json::to_value(view).unwrap();
        assert_eq!(view["days"][0]["whole"], Value::Null);
        assert_eq!(
            forget(State(db.clone()), Path("tomorrow".into()))
                .await
                .unwrap_err()
                .0,
            StatusCode::NOT_FOUND
        );
        drop(db);
        let _ = std::fs::remove_file(path);
    }
}
