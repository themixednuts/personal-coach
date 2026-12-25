//! What the owner says about a change the plan made, under `/v1/fitness/plan/answers`.
//!
//! - `PUT / {key, answer, loadLb?}` → 204. `key` is the change's own. `answer` is `accepted`,
//!   `refused`, `instead` with the load to use, or `null` to take an earlier answer back.
//!
//! An answer counts until it is taken back, so a refused change isn't made again. A workout in
//! progress stays as it was started.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::{
    body::Bytes,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use coach_core::training::history::Decision;
use drizzle::core::expr::eq;
use serde::Deserialize;

use super::{PlanState, field, parse_body, unavailable};
use crate::storage::{DbResult, InsertPlanAnswer, Schema, SelectPlanAnswer, Tx, nullable};

const LONGEST_KEY: usize = 200;
const MOST_LOAD_LB: f64 = 1500.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Answer {
    Accepted,
    Refused,
    Instead,
}

impl Answer {
    fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Refused => "refused",
            Self::Instead => "instead",
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Body {
    key: String,
    answer: Option<Answer>,
    #[serde(default)]
    load_lb: Option<f64>,
}

pub(super) async fn save(State(state): State<Arc<PlanState>>, body: Bytes) -> Response {
    let body: Body = match parse_body(&body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    if body.key.is_empty() || body.key.len() > LONGEST_KEY {
        return field("key", "Unknown change.");
    }
    let load = match (body.answer, body.load_lb) {
        (Some(Answer::Instead), Some(pounds)) if pounds > 0.0 && pounds <= MOST_LOAD_LB => {
            Some((pounds * 10.0).round() as i32)
        }
        (Some(Answer::Instead), _) => {
            return field("loadLb", "Enter a weight above 0, up to 1500 lb.");
        }
        _ => None,
    };
    let saved = state
        .db
        .write(move |tx, s| {
            let answers = s.plan_answer;
            tx.delete(answers)
                .r#where(eq(answers.key, &body.key))
                .execute()?;
            if let Some(answer) = body.answer {
                tx.insert(answers)
                    .values([InsertPlanAnswer::new(&body.key, answer.as_str())
                        .with_load_tenths_lb(nullable(load))])
                    .execute()?;
            }
            Ok(())
        })
        .await;
    match saved {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => unavailable(error),
    }
}

/// Every answer by its change's key.
pub(super) fn decisions(tx: &Tx<'_>, s: Schema) -> DbResult<BTreeMap<String, Decision>> {
    let rows: Vec<SelectPlanAnswer> = tx.select(()).from(s.plan_answer).all()?;
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let decision = match (row.answer.as_str(), row.load_tenths_lb) {
                ("accepted", _) => Decision::Accepted,
                ("refused", _) => Decision::Refused,
                ("instead", Some(load_tenths_lb)) => Decision::Instead { load_tenths_lb },
                _ => return None,
            };
            Some((row.key, decision))
        })
        .collect())
}
