//! The change feed: `GET /v1/sync/changes?since=&limit=`.
//!
//! Every write to a mirrored entity calls `touch` in its own transaction, which replaces the
//! entity's entry with a new one at the end of the feed. So the feed holds each entity once,
//! and reading it from the start gives everything there is.
//!
//! - No `since` (or `0`): from the start. `limit` is 1-200, default 100.
//! - `since`: the `next` of an earlier page. It names this feed, the last entry read, and where
//!   the feed ended when that read from the start began.
//! - 410 `resyncRequired`: the cursor is from another database, is ahead of this one (an older
//!   backup was restored), or is older than deletes the server has dropped. Deletes are kept
//!   for `KEEP_DELETES`; live entities never leave the feed.
//!
//! In tests, `CoachDb` checks that every transaction that changed a mirrored table also
//! recorded it here (`MIRRORED_TABLES`).

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Query, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use coach_core::exercises::Exercise;
use coach_core::sync::{Change, ChangeOp, ChangePage, EntityType, RESYNC_REQUIRED};
use drizzle::core::{
    asc, desc,
    expr::{and, eq, gt, lt},
};
use jiff::{SignedDuration, Timestamp};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::plan::{self, PlanState};
use crate::storage::{
    CoachDb, DbResult, InsertSyncChange, Schema, SelectBodyWeight, SelectCareerLead,
    SelectPantryItem, SelectRecipe, SelectSyncChange, SelectSyncFeed, Tx, UpdateSyncFeed,
    time_text, vanished,
};
use crate::{
    body, career, goals, health, nutrition, pantry, preferences, recipes::store, schedule, shopping,
};

const DEFAULT_LIMIT: usize = 100;
const MAX_LIMIT: usize = 200;
/// A device that hasn't synced for longer than this copies everything again.
const KEEP_DELETES: SignedDuration = SignedDuration::from_hours(90 * 24);

/// The table each entity lives in, for the check in `storage`. `ScheduleDone` is missing: SQLite
/// reports no changes for a table without row ids, so `schedule`'s own test covers it.
#[cfg(test)]
pub const MIRRORED_TABLES: [(&str, EntityType); 13] = [
    ("training_plan", EntityType::TrainingPlan),
    ("workout_session", EntityType::WorkoutSession),
    ("workout_pause", EntityType::WorkoutSession),
    ("training_set", EntityType::TrainingSet),
    ("personal_goal", EntityType::PersonalGoal),
    ("food_log", EntityType::FoodLog),
    ("pantry_item", EntityType::PantryItem),
    ("shopping_item", EntityType::ShoppingItem),
    ("recipe", EntityType::Recipe),
    ("career_lead", EntityType::CareerLead),
    ("body_weight", EntityType::BodyWeight),
    ("health_device_status", EntityType::HealthDevice),
    ("app_preferences", EntityType::AppPreferences),
];

// ---- Recording ----

/// Records that an entity was created, edited, deleted or restored. Call it after the change,
/// in the same transaction: whether it's a delete is read from the entity as it now is.
pub fn touch(tx: &Tx<'_>, s: Schema, entity: EntityType, id: &str) -> DbResult<()> {
    let op = if deleted(tx, s, entity, id)? {
        ChangeOp::Delete
    } else {
        ChangeOp::Upsert
    };
    let changes = s.sync_change;
    tx.delete(changes)
        .r#where(and(
            eq(changes.entity_type, entity.as_str()),
            eq(changes.entity_id, id),
        ))
        .execute()?;
    tx.insert(changes)
        .values([InsertSyncChange::new(
            entity.as_str(),
            id,
            op.as_str(),
            // The feed is about when the server changed, not when the owner did something.
            time_text(crate::clock::received()),
        )])
        .execute()?;
    if op == ChangeOp::Delete {
        drop_old_deletes(tx, s, crate::clock::received())?;
    }
    Ok(())
}

/// The one-per-owner documents and paired phones are never deleted.
fn deleted(tx: &Tx<'_>, s: Schema, entity: EntityType, id: &str) -> DbResult<bool> {
    Ok(match entity {
        EntityType::PantryItem => {
            let row: Option<SelectPantryItem> = tx
                .select(())
                .from(s.pantry_item)
                .r#where(eq(s.pantry_item.id, id))
                .get()?;
            row.is_none_or(|row| row.deleted_at.is_some())
        }
        EntityType::Recipe => {
            let row: Option<SelectRecipe> = store::find_recipe_row(tx, s, id)?;
            row.is_none_or(|row| row.deleted_at.is_some())
        }
        EntityType::CareerLead => {
            let row: Option<SelectCareerLead> = tx
                .select(())
                .from(s.career_lead)
                .r#where(eq(s.career_lead.id, id))
                .get()?;
            row.is_none_or(|row| row.deleted_at.is_some())
        }
        EntityType::BodyWeight => {
            let row: Option<SelectBodyWeight> = tx
                .select(())
                .from(s.body_weight)
                .r#where(eq(s.body_weight.id, id))
                .get()?;
            row.is_none_or(|row| row.deleted_at.is_some())
        }
        EntityType::ShoppingItem => shopping::sync_record(tx, s, id)?.is_none(),
        EntityType::TrainingSet => plan::set_record(tx, s, id)?.is_none(),
        EntityType::WorkoutSession => plan::session_missing(tx, s, id)?,
        EntityType::ScheduleDone => schedule::sync_record(tx, s, id)?.is_none(),
        EntityType::FoodLog => nutrition::sync_record(tx, s, id)?.is_none(),
        EntityType::TrainingPlan
        | EntityType::PersonalGoal
        | EntityType::HealthDevice
        | EntityType::AppPreferences => false,
    })
}

/// Drops deletes older than `KEEP_DELETES` and remembers how far, so a cursor from before then
/// is refused instead of silently missing them.
fn drop_old_deletes(tx: &Tx<'_>, s: Schema, now: Timestamp) -> DbResult<()> {
    let Ok(cutoff) = now.checked_sub(KEEP_DELETES).map(time_text) else {
        return Ok(());
    };
    let changes = s.sync_change;
    let last: Option<SelectSyncChange> = tx
        .select(())
        .from(changes)
        .r#where(and(
            eq(changes.op, ChangeOp::Delete.as_str()),
            lt(changes.changed_at, &cutoff),
        ))
        .order_by(desc(changes.seq))
        .limit(1)
        .get()?;
    let Some(last) = last else {
        return Ok(());
    };
    tx.delete(changes)
        .r#where(and(
            eq(changes.op, ChangeOp::Delete.as_str()),
            lt(changes.changed_at, &cutoff),
        ))
        .execute()?;
    let through = last.seq.max(feed(tx, s)?.dropped_through);
    tx.update(s.sync_feed)
        .set(UpdateSyncFeed::default().with_dropped_through(through))
        .r#where(eq(s.sync_feed.id, 1))
        .execute()?;
    Ok(())
}

fn feed(tx: &Tx<'_>, s: Schema) -> DbResult<SelectSyncFeed> {
    let row: Option<SelectSyncFeed> = tx
        .select(())
        .from(s.sync_feed)
        .r#where(eq(s.sync_feed.id, 1))
        .get()?;
    row.ok_or_else(|| vanished("the change feed"))
}

// ---- Reading ----

struct Feed {
    db: CoachDb,
    plan: Arc<PlanState>,
}

pub fn routes(db: CoachDb, library: Arc<[Exercise]>) -> Router {
    let plan = plan::state(db.clone(), library);
    Router::new()
        .route("/changes", get(changes))
        .with_state(Arc::new(Feed { db, plan }))
}

#[derive(Deserialize)]
struct ChangesQuery {
    since: Option<String>,
    limit: Option<String>,
}

/// `<feed id>.<base>.<seq>`: everything up to `seq` is read. `base` is where the feed ended
/// when this read from the start began; deletes dropped up to there were never needed.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Cursor {
    feed_id: String,
    base: i64,
    seq: i64,
}

impl Cursor {
    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('.');
        let cursor = Self {
            feed_id: parts.next().filter(|id| !id.is_empty())?.to_owned(),
            base: parts.next()?.parse().ok()?,
            seq: parts.next()?.parse().ok()?,
        };
        (parts.next().is_none() && cursor.base >= 0 && cursor.seq >= 0).then_some(cursor)
    }

    fn text(&self) -> String {
        format!("{}.{}.{}", self.feed_id, self.base, self.seq)
    }
}

fn reply<T: serde::Serialize>(status: StatusCode, body: T) -> Response {
    let mut response = (status, Json(body)).into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    response
}

fn invalid(message: &str) -> Response {
    reply(
        StatusCode::UNPROCESSABLE_ENTITY,
        json!({ "code": "invalid", "message": message }),
    )
}

async fn changes(State(state): State<Arc<Feed>>, Query(query): Query<ChangesQuery>) -> Response {
    let since = match query.since.as_deref() {
        None | Some("" | "0") => None,
        Some(text) => match Cursor::parse(text) {
            Some(cursor) => Some(cursor),
            None => return invalid("Pass since exactly as an earlier page's next."),
        },
    };
    let limit = match query.limit.as_deref().map(str::parse::<usize>) {
        None => DEFAULT_LIMIT,
        Some(Ok(limit)) if (1..=MAX_LIMIT).contains(&limit) => limit,
        Some(_) => return invalid("Choose a limit between 1 and 200."),
    };
    let plan = state.plan.clone();
    let page = state
        .db
        .read(move |tx, s| page(tx, s, &plan, since, limit))
        .await;
    match page {
        Ok(Some(page)) => reply(StatusCode::OK, page),
        Ok(None) => reply(
            StatusCode::GONE,
            json!({
                "code": RESYNC_REQUIRED,
                "message": "This device's copy is too old to update. Copy everything again.",
            }),
        ),
        Err(error) => {
            eprintln!("Change feed unavailable: {error}");
            reply(
                StatusCode::SERVICE_UNAVAILABLE,
                json!({ "code": "unavailable", "message": "Couldn't read changes. Try again." }),
            )
        }
    }
}

/// `None` when the feed can't continue from `since`.
fn page(
    tx: &Tx<'_>,
    s: Schema,
    plan: &PlanState,
    since: Option<Cursor>,
    limit: usize,
) -> DbResult<Option<ChangePage>> {
    let feed = feed(tx, s)?;
    let changes = s.sync_change;
    let last: Option<SelectSyncChange> = tx
        .select(())
        .from(changes)
        .order_by(desc(changes.seq))
        .limit(1)
        .get()?;
    let end = last.map_or(0, |last| last.seq).max(feed.dropped_through);
    let from = since.unwrap_or_else(|| Cursor {
        feed_id: feed.feed_id.clone(),
        base: end,
        seq: 0,
    });
    if from.feed_id != feed.feed_id
        || from.seq.max(from.base) > end
        || from.seq.max(from.base) < feed.dropped_through
    {
        return Ok(None);
    }
    let mut rows: Vec<SelectSyncChange> = tx
        .select(())
        .from(changes)
        .r#where(gt(changes.seq, from.seq))
        .order_by(asc(changes.seq))
        .limit(limit + 1)
        .all()?;
    let has_more = rows.len() > limit;
    rows.truncate(limit);
    let seq = match rows.last() {
        Some(last) if has_more => last.seq,
        _ => end,
    };
    let changes = rows
        .into_iter()
        .map(|row| to_change(tx, s, plan, row))
        .collect::<DbResult<_>>()?;
    Ok(Some(ChangePage {
        changes,
        next: Cursor { seq, ..from }.text(),
        has_more,
    }))
}

fn to_change(tx: &Tx<'_>, s: Schema, plan: &PlanState, row: SelectSyncChange) -> DbResult<Change> {
    let entity =
        EntityType::parse(&row.entity_type).ok_or_else(|| vanished("the change's entity type"))?;
    let record = if row.op == ChangeOp::Upsert.as_str() {
        record(tx, s, plan, entity, &row.entity_id)?
    } else {
        None
    };
    Ok(Change {
        seq: row.seq,
        entity_type: row.entity_type,
        entity_id: row.entity_id,
        op: if record.is_some() {
            ChangeOp::Upsert
        } else {
            ChangeOp::Delete
        },
        changed_at: row.changed_at,
        record,
    })
}

/// The entity as it is now, in its own endpoint's JSON.
fn record(
    tx: &Tx<'_>,
    s: Schema,
    plan: &PlanState,
    entity: EntityType,
    id: &str,
) -> DbResult<Option<Value>> {
    match entity {
        EntityType::TrainingPlan => plan::plan_record(tx, s).map(Some),
        EntityType::WorkoutSession => plan::session_record(tx, s, plan, id),
        EntityType::TrainingSet => plan::set_record(tx, s, id),
        EntityType::PersonalGoal => goals::sync_record(tx, s),
        EntityType::FoodLog => nutrition::sync_record(tx, s, id),
        EntityType::PantryItem => pantry::sync_record(tx, s, id),
        EntityType::ShoppingItem => shopping::sync_record(tx, s, id),
        EntityType::Recipe => store::sync_record(tx, s, id),
        EntityType::CareerLead => career::sync_record(tx, s, id),
        EntityType::BodyWeight => body::sync_record(tx, s, id),
        EntityType::ScheduleDone => schedule::sync_record(tx, s, id),
        EntityType::HealthDevice => health::sync_record(tx, s, id),
        EntityType::AppPreferences => preferences::sync_record(tx, s).map(Some),
    }
}

#[cfg(test)]
mod tests;
