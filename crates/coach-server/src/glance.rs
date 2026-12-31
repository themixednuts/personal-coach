//! `GET /v1/glance`: what matters now, for a widget or another small screen outside the app
//! (`coach_core::glance`). It only reads, and a widget's key reaches nothing else (`auth`).
//!
//! When a part can't be read there is no answer at all, so what the screen still has from before
//! stays there, with its time.

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    routing::get,
};
use coach_core::{
    exercises::Exercise,
    glance::{Ahead, Food, Glance, Kind, VERSION},
    schedule::{AgendaBlock, AppAction, ItemKind},
};

use crate::plan::{self, PlanState};
use crate::schedule::{self, ScheduleSources};
use crate::storage::CoachDb;
use crate::{clock, dinners, intake, nutrition};

/// No small screen shows more.
const MOST_AHEAD: usize = 5;

struct Read {
    db: CoachDb,
    plan: Arc<PlanState>,
    schedule: Arc<ScheduleSources>,
}

pub fn routes(db: CoachDb, library: Arc<[Exercise]>, schedule: Arc<ScheduleSources>) -> Router {
    Router::new()
        .route("/", get(glance))
        .with_state(Arc::new(Read {
            plan: plan::state(db.clone(), library),
            schedule,
            db,
        }))
}

/// What the schedule still has for today. `None` when it couldn't be read.
pub(crate) async fn still_ahead(sources: &ScheduleSources) -> Option<Vec<Ahead>> {
    let blocks = schedule::ahead_today(sources).await?.into_iter();
    // The workout has its own place.
    let others = blocks.filter(|block| block.area != "fitness");
    Some(others.take(MOST_AHEAD).map(ahead).collect())
}

/// Its title and where it is, never its reason: a bill's says the amount.
fn ahead(block: AgendaBlock) -> Ahead {
    let kind = match block.kind {
        ItemKind::Bill => Some(Kind::Bill),
        _ if block.source == dinners::tonight::SOURCE => Some(Kind::Dinner),
        _ => None,
    };
    Ahead {
        kind,
        at: block.time().map(str::to_owned),
        minutes: block.time().and(block.minutes),
        path: (block.action.as_ref())
            .map_or("/", AppAction::href)
            .to_owned(),
        title: block.title,
    }
}

async fn glance(
    State(read): State<Arc<Read>>,
) -> Result<(HeaderMap, Json<Glance>), (StatusCode, &'static str)> {
    let unavailable = (
        StatusCode::SERVICE_UNAVAILABLE,
        "Couldn't read everything. Try again.",
    );
    let (day, at) = (clock::today(), clock::written(clock::now(), clock::zone()));
    let plan = read.plan.clone();
    let known = read.db.read(move |tx, s| {
        let numbers = intake::numbers(tx, s, day)?;
        let (_, eaten) = nutrition::toward_targets(tx, s, day)?;
        Ok((
            plan::at_a_glance(tx, s, &plan)?,
            Food::of(&eaten, &numbers.goal, &numbers.intake),
        ))
    });
    let (workout, food) = known.await.map_err(|error| {
        eprintln!("Glance unavailable: {error}");
        unavailable
    })?;
    let ahead = still_ahead(&read.schedule).await.ok_or(unavailable)?;
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    let glance = Glance {
        version: VERSION,
        at,
        day,
        workout,
        food,
        ahead,
    };
    Ok((headers, Json(glance)))
}

#[cfg(test)]
mod tests;
