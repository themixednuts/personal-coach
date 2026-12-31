//! What setup asks and where each question stands (`coach_core::setup`).
//!
//! - `GET /`  every question that applies, in the order they are asked.
//! - `POST /marks {marks: {<question>: answered | skipped | dismissed | null}}`  null forgets the
//!   mark. The answers themselves are saved with the plan and the goals. Answers like `GET /`.

use std::collections::BTreeMap;

use axum::{Json, Router, extract::State, http::StatusCode, routing::get, routing::post};
use coach_core::goals::Goal;
use coach_core::setup::{self, Mark, Question};
use drizzle::core::expr::eq;
use serde::{Deserialize, Serialize};

use crate::storage::{
    CoachDb, DbResult, InsertSetupMark, Schema, SelectPersonalGoal, SelectSetupMark, StorageError,
    Tx, now,
};

type Reply = (StatusCode, &'static str);

pub fn routes(db: CoachDb) -> Router {
    Router::new()
        .route("/", get(read))
        .route("/marks", post(save))
        .with_state(db)
}

fn unavailable(error: StorageError) -> Reply {
    eprintln!("Setup unavailable: {error}");
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "Couldn't reach your setup. Try again.",
    )
}

#[derive(Debug, Serialize)]
struct Setup {
    questions: Vec<Question>,
}

fn current(tx: &Tx<'_>, s: Schema) -> DbResult<Setup> {
    let plan = crate::plan::read_plan(tx, s)?.plan;
    let goal: Option<SelectPersonalGoal> = tx
        .select(())
        .from(s.personal_goal)
        .r#where(eq(s.personal_goal.id, 1))
        .get()?;
    let goal: Goal = goal.map(|row| row.payload).unwrap_or_default();
    let rows: Vec<SelectSetupMark> = tx.select(()).from(s.setup_mark).all()?;
    let marks = rows
        .into_iter()
        .map(|row| Ok((row.question, serde_json::from_value(row.mark.into())?)))
        .collect::<DbResult<BTreeMap<String, Mark>>>()?;
    Ok(Setup {
        questions: setup::questions(
            &plan,
            &goal,
            crate::awake::said(tx, s)?,
            !crate::supplements::all(tx, s)?.is_empty(),
            &marks,
        ),
    })
}

async fn read(State(db): State<CoachDb>) -> Result<Json<Setup>, Reply> {
    db.read(current).await.map(Json).map_err(unavailable)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Marks {
    marks: BTreeMap<String, Option<Mark>>,
}

async fn save(State(db): State<CoachDb>, Json(input): Json<Marks>) -> Result<Json<Setup>, Reply> {
    db.write(move |tx, s| {
        let plan = crate::plan::read_plan(tx, s)?.plan;
        if !input.marks.keys().all(|id| setup::is_question(&plan, id)) {
            return Ok(None);
        }
        // A place that is gone takes its marks along, so a new one by that name starts afresh.
        let saved: Vec<SelectSetupMark> = tx.select(()).from(s.setup_mark).all()?;
        for row in saved {
            if input.marks.contains_key(&row.question) || !setup::is_question(&plan, &row.question)
            {
                tx.delete(s.setup_mark)
                    .r#where(eq(s.setup_mark.question, row.question))
                    .execute()?;
            }
        }
        for (question, mark) in input.marks {
            let word = match mark {
                None => continue,
                Some(Mark::Answered) => "answered",
                Some(Mark::Skipped) => "skipped",
                Some(Mark::Dismissed) => "dismissed",
            };
            tx.insert(s.setup_mark)
                .values([InsertSetupMark::new(question, word, now())])
                .execute()?;
        }
        current(tx, s).map(Some)
    })
    .await
    .map_err(unavailable)?
    .map(Json)
    .ok_or((
        StatusCode::UNPROCESSABLE_ENTITY,
        "That isn't a setup question.",
    ))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::foods::tests::temp_db;

    async fn mark_all(db: &CoachDb, marks: Value) -> Result<Value, StatusCode> {
        let input = serde_json::from_value(json!({ "marks": marks })).unwrap();
        save(State(db.clone()), Json(input))
            .await
            .map(|Json(setup)| serde_json::to_value(setup).unwrap())
            .map_err(|(status, _)| status)
    }

    fn state<'a>(setup: &'a Value, id: &str) -> &'a str {
        setup["questions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|question| question["id"] == id)
            .unwrap()["state"]
            .as_str()
            .unwrap()
    }

    #[tokio::test]
    async fn marks_are_kept_replaced_and_forgotten() {
        let (db, path) = temp_db("setup-marks");
        let Json(fresh) = read(State(db.clone())).await.unwrap();
        let fresh = serde_json::to_value(fresh).unwrap();
        assert_eq!(state(&fresh, "place"), "open");

        let setup = mark_all(&db, json!({ "limits": "answered", "days": "skipped" }))
            .await
            .unwrap();
        assert_eq!(state(&setup, "limits"), "answered");
        assert_eq!(state(&setup, "days"), "skipped");
        let setup = mark_all(&db, json!({ "days": "dismissed" })).await.unwrap();
        assert_eq!(state(&setup, "days"), "dismissed");
        assert_eq!(state(&setup, "limits"), "answered");
        let setup = mark_all(&db, json!({ "days": null })).await.unwrap();
        assert_eq!(state(&setup, "days"), "open");

        for id in ["shoes", "kettlebell@home"] {
            assert_eq!(
                mark_all(&db, json!({ id: "skipped" })).await,
                Err(StatusCode::UNPROCESSABLE_ENTITY)
            );
        }
        drop(db);
        let _ = std::fs::remove_file(path);
    }
}
