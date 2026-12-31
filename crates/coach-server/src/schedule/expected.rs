//! "What happened?" (owner, Dec 10: context first): `GET /v1/schedule/expected?around=now`.
//!
//! The schedule's items expected around now that aren't done (`coach_core::schedule::expected`:
//! happening now, due or overdue, earlier today, all day), each with the action confirming it
//! would run. An action is offered only when every detail is known from stored state (a career
//! next step: its lead and text). Otherwise `detailsKnown` is false and `screen` points where
//! the owner gives them (the workout, the diary); nothing is invented. Every item can also be
//! checked off (`checkOff`, `mark_schedule_block_done`), which logs nothing else.

use std::sync::Arc;

use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
};
use coach_core::{
    actions::{
        parse::{BlockRef, KnownAction, Screen},
        registry::{Tier, spec},
    },
    schedule::{AgendaBlock, BlockState, ScheduleDay, expected},
};
use drizzle::core::expr::{eq, is_null};
use jiff::{Timestamp, civil::Date};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{ScheduleSources, awake_now, evening, load_done_blocks, no_store, project_day};
use crate::dinners;
use crate::storage::{CoachDb, SelectCareerLead, SelectWorkoutSession};

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionCall {
    pub tool: &'static str,
    pub tier: u8,
    pub tier_name: Tier,
    pub input: Value,
    /// What it will do, in words.
    pub line: String,
}

fn action_call(tool: &'static str, input: Value, line: String) -> ActionCall {
    let tier = spec(tool).map_or(Tier::Log, |spec| spec.tier);
    ActionCall {
        tool,
        tier: tier.number(),
        tier_name: tier,
        input,
        line,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpectedItem {
    pub block_id: String,
    pub area: String,
    pub title: String,
    /// Today, or the evening before while the owner is still up.
    pub day: Date,
    pub start: String,
    pub minutes: Option<i64>,
    pub state: BlockState,
    pub reason: Option<String>,
    /// Every detail of `action` is known from stored state.
    pub details_known: bool,
    /// What confirming it runs; null when details are unknown.
    pub action: Option<ActionCall>,
    /// Marks the block done and logs nothing else.
    pub check_off: ActionCall,
    /// Where to give the unknown details (or to open the item).
    pub screen: Option<Screen>,
    /// Why details are unknown, when they are.
    pub why: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpectedPage {
    pub around: String,
    pub day: String,
    pub items: Vec<ExpectedItem>,
    pub failed_sources: Vec<&'static str>,
}

fn screen(label: &str, href: impl Into<String>) -> Screen {
    Screen {
        label: label.to_owned(),
        href: href.into(),
    }
}

/// What stored state says about one block.
struct Known {
    action: Option<ActionCall>,
    screen: Option<Screen>,
    why: Option<&'static str>,
}

async fn known_for(db: &CoachDb, block: &AgendaBlock, active_session: Option<&str>) -> Known {
    let source = block.source;
    let local = block
        .id
        .strip_prefix(&format!("{source}:"))
        .unwrap_or(&block.id)
        .to_owned();
    match source {
        "career" => {
            let lead: Option<SelectCareerLead> = db
                .read(move |tx, s| {
                    tx.select(())
                        .from(s.career_lead)
                        .r#where((
                            eq(s.career_lead.id, &local),
                            is_null(s.career_lead.deleted_at),
                        ))
                        .get()
                })
                .await
                .ok()
                .flatten();
            match lead.and_then(|lead| Some((lead.next_text.clone()?, lead))) {
                Some((step, lead)) => Known {
                    action: Some(action_call(
                        "complete_career_step",
                        json!({"leadId": lead.id, "text": step}),
                        format!("Tick off: {step} ({})", lead.company),
                    )),
                    screen: Some(screen("Career", format!("/career?lead={}", lead.id))),
                    why: None,
                },
                None => Known {
                    action: None,
                    screen: Some(screen("Career", "/career")),
                    why: Some("This step isn't stored any more."),
                },
            }
        }
        "fitness" => Known {
            action: None,
            screen: Some(match active_session {
                Some(id) => screen("Your workout", format!("/train/workout?session={id}")),
                None => screen("Workout", "/train"),
            }),
            why: Some("Which sets you did isn't known: log them on the workout."),
        },
        dinners::tonight::SOURCE => match block.action.as_ref() {
            Some(action) if action.href().starts_with("/food/recipes/") => Known {
                action: None,
                screen: Some(screen("Recipe", action.href())),
                why: Some(
                    "What went in isn't known: open the recipe and choose \"I cooked this\".",
                ),
            },
            _ => Known {
                action: None,
                screen: Some(screen("Log food", "/food#log-food")),
                why: Some("What you ate isn't known: log it in the diary."),
            },
        },
        _ => Known {
            action: None,
            screen: None,
            why: Some("No action is known for this item."),
        },
    }
}

async fn active_session(db: &CoachDb) -> Option<SelectWorkoutSession> {
    db.read(crate::plan::active_session).await.ok().flatten()
}

/// The expected items for the day containing `around`. `None` is now, and then what is still open
/// from the evening is there too, just after midnight.
pub async fn load(
    sources: &ScheduleSources,
    around: Option<Timestamp>,
) -> Result<ExpectedPage, StatusCode> {
    let now = around.unwrap_or_else(crate::clock::now);
    let zone = crate::clock::zone();
    let date = now.to_zoned_datetime(zone.clone()).date();
    let day = ScheduleDay::new(date, zone.clone()).map_err(|_| StatusCode::BAD_REQUEST)?;
    let done_ids = load_done_blocks(sources.db.as_ref()).await;
    let agenda = project_day(sources, &day, now, &done_ids).await;
    let session = match sources.db.as_ref() {
        Some(db) => active_session(db).await,
        None => None,
    };
    let evening = match around {
        Some(_) => None,
        None => match awake_now(sources).await {
            Some(awake) => evening(sources, &awake, &agenda, now, &done_ids).await,
            None => None,
        },
    };
    let (before, still_open) = match evening {
        Some(evening) => (evening.day, evening.blocks),
        None => (date, Vec::new()),
    };
    let mut items = Vec::new();
    let todays = expected(&agenda).into_iter().map(|block| (date, block));
    for (day, block) in todays.chain(still_open.iter().map(|block| (before, block))) {
        let known = match sources.db.as_ref() {
            Some(db) => known_for(db, block, session.as_ref().map(|s| s.id.as_str())).await,
            None => Known {
                action: None,
                screen: None,
                why: Some("No action is known for this item."),
            },
        };
        items.push(ExpectedItem {
            block_id: block.id.clone(),
            area: block.area.clone(),
            title: block.title.clone(),
            day,
            start: block.start.clone(),
            minutes: block.minutes,
            state: block.state,
            reason: block.reason.clone(),
            details_known: known.action.is_some(),
            check_off: action_call(
                "mark_schedule_block_done",
                json!({"id": block.id, "done": true}),
                format!("Mark done: {} ({})", block.title, block.start),
            ),
            action: known.action,
            screen: known.screen,
            why: known.why.map(str::to_owned),
        });
    }
    let clock = now.to_zoned_datetime(zone);
    Ok(ExpectedPage {
        around: format!("{:02}:{:02}", clock.hour(), clock.minute()),
        day: date.to_string(),
        items,
        failed_sources: agenda.failed_sources,
    })
}

/// The parser's view of the same items ("did the workout").
pub fn block_refs(page: &ExpectedPage) -> Vec<BlockRef> {
    page.items
        .iter()
        .map(|item| BlockRef {
            id: item.block_id.clone(),
            title: item.title.clone(),
            area: item.area.clone(),
            day: item.day,
            start: item.start.clone(),
            known: item.action.as_ref().map(|action| KnownAction {
                tool: action.tool,
                input: action.input.clone(),
                line: action.line.clone(),
            }),
            screen: item.screen.clone(),
        })
        .collect()
}

#[derive(Deserialize)]
pub(super) struct ExpectedQuery {
    around: Option<String>,
}

/// `around`: `now` (default, `None`) or an RFC 3339 time.
pub(super) fn around(value: Option<&str>) -> Result<Option<Timestamp>, StatusCode> {
    match value.map(str::trim) {
        None | Some("" | "now") => Ok(None),
        Some(text) => (text.parse().map(Some)).map_err(|_| StatusCode::UNPROCESSABLE_ENTITY),
    }
}

pub(super) async fn expected_items(
    State(sources): State<Arc<ScheduleSources>>,
    Query(query): Query<ExpectedQuery>,
) -> Result<(HeaderMap, Json<ExpectedPage>), StatusCode> {
    let around = around(query.around.as_deref())?;
    Ok((no_store(), Json(load(&sources, around).await?)))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{
        foods::tests::temp_db,
        storage::{InsertCareerLead, InsertScheduleBlockDone, nullable},
    };

    #[tokio::test]
    async fn expected_items_offer_known_actions_and_point_unknown_details_to_a_screen() {
        let _held = crate::clock::held::at("2026-12-10T13:00", "UTC");
        let (db, path) = temp_db("schedule-expected");
        db.write_fixture(|tx, s| {
            tx.insert(s.career_lead)
                .values([InsertCareerLead::new(
                    "northwind",
                    "Northwind Freight",
                    "Staff Engineer",
                    "applied",
                    vec![],
                )
                .with_request_id(nullable(Some("lead-request-1")))
                .with_request_body(nullable(Some("{}")))
                .with_next_text(nullable(Some("Send the follow-up")))
                .with_next_due_on(nullable(Some("2026-12-10")))
                .with_next_time(nullable(Some("10:30")))])
                .execute()?;
            let dinner =
                crate::storage::InsertDinner::new("2026-12-10", vec![], crate::storage::now());
            tx.insert(s.dinner)
                .values([dinner.with_kind("out")])
                .execute()?;
            Ok(())
        })
        .await
        .unwrap();
        let sources = crate::schedule::sources(
            db.clone(),
            crate::money::Money::offline(db.clone()),
            crate::plan::test_library(),
        );
        let now: Timestamp = "2026-12-10T13:00:00Z".parse().unwrap();
        let page = load(&sources, Some(now)).await.unwrap();
        assert_eq!(
            (page.around.as_str(), page.day.as_str()),
            ("13:00", "2026-12-10")
        );

        let career = page
            .items
            .iter()
            .find(|i| i.block_id == "career:northwind")
            .unwrap();
        assert!(career.details_known);
        assert_eq!(career.state, BlockState::Due);
        let action = career.action.as_ref().unwrap();
        assert_eq!(
            (action.tool, action.tier, &action.input),
            (
                "complete_career_step",
                2,
                &json!({"leadId": "northwind", "text": "Send the follow-up"})
            )
        );

        // Dinner out: what is eaten is unknown, so there is a screen instead.
        let dinner = page
            .items
            .iter()
            .find(|i| i.block_id.ends_with(":dinner"))
            .unwrap();
        assert!(!dinner.details_known && dinner.action.is_none());
        assert_eq!(dinner.screen.as_ref().unwrap().href, "/food#log-food");
        assert_eq!(
            dinner.why.as_deref(),
            Some("What you ate isn't known: log it in the diary.")
        );
        assert_eq!(
            (dinner.check_off.tool, &dinner.check_off.input),
            (
                "mark_schedule_block_done",
                &json!({"id": dinner.block_id, "done": true})
            )
        );
        assert_eq!(
            page.items[0].state,
            BlockState::Due,
            "due before the evening"
        );

        // Checked off: no longer expected. Parser blocks mirror the items.
        let dinner_id = dinner.block_id.clone();
        db.write(move |tx, s| {
            tx.insert(s.schedule_block_done)
                .values([InsertScheduleBlockDone::new(&dinner_id)])
                .execute()?;
            Ok(())
        })
        .await
        .unwrap();
        let page = load(&sources, Some(now)).await.unwrap();
        assert!(page.items.iter().all(|i| !i.block_id.ends_with(":dinner")));
        let refs = block_refs(&page);
        assert_eq!(refs.len(), page.items.len());
        assert_eq!(
            refs.iter()
                .find(|b| b.id == "career:northwind")
                .unwrap()
                .known
                .as_ref()
                .unwrap()
                .tool,
            "complete_career_step"
        );
        assert_eq!(around(Some("2026-12-10T13:00:00Z")), Ok(Some(now)));
        assert_eq!(around(Some("soon")), Err(StatusCode::UNPROCESSABLE_ENTITY));
        drop(sources);
        drop(db);
        let _ = std::fs::remove_file(path);
    }
}
