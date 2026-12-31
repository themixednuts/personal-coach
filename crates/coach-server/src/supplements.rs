//! Shakes and supplements the owner takes (`coach_core::supplements`), under `/v1/supplements`.
//!
//! - `GET /`: each with its amount, whether it is due, and what was taken since the owner got up.
//! - `POST /`, `PUT /{id}`, `DELETE /{id}`, `POST /{id}/restore`.
//! - `POST /{id}/taken {requestId, servings?, seen?}` logs one, now. A shake is an entry in the
//!   diary (`shake:<id>`) and counts only there; a supplement is in no diary. `seen` is how many
//!   the page showed: when there are more by now, nothing is logged a second time.
//! - `DELETE /taken/{id}` takes that back. Removing the shake from the diary does the same, and
//!   putting it back there undoes that.
//!
//! What it is made of may come from a batch in the kitchen, which then goes down by a serving
//! (`pantry::ledger`). When that batch is empty, the next one of the same food is used.

use std::collections::HashSet;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, get, post, put},
};
use coach_core::kitchen::EventKind;
use coach_core::supplements::{
    self as rules, Creatine, Kind, MAX_SERVINGS, Part, SERVING, Substance, Supplement, Tub, Values,
    Water,
};
use coach_core::sync::EntityType;
use coach_core::units::Quantity;
use drizzle::core::{
    asc,
    expr::{and, eq, gte, is_not_null, is_null, lt},
};
use jiff::{SignedDuration, Timestamp, civil::Date};
use serde::{Deserialize, Serialize};

use crate::awake::Awake;
use crate::clock;
use crate::foods::valid_request_id;
use crate::pantry::ledger::{self, Line};
use crate::shopping;
use crate::storage::{
    CoachDb, DbResult, InsertFoodLog, InsertSupplement, InsertSupplementTaken, Schema,
    SelectPantryEvent, SelectPantryItem, SelectSupplement, SelectSupplementTaken,
    SelectWorkoutSession, StorageError, Tx, UpdateSupplement, UpdateSupplementTaken, now,
    set_nullable, time_text, vanished,
};
use crate::sync::touch;

type Reply = (StatusCode, String);

pub fn routes(db: CoachDb) -> Router {
    Router::new()
        .route("/", get(read).post(add))
        .route("/{id}", put(update).delete(remove))
        .route("/{id}/restore", post(restore))
        .route("/{id}/taken", post(take))
        .route("/taken/{id}", delete(untake))
        .with_state(db)
}

fn unavailable(error: StorageError) -> Reply {
    eprintln!("Supplements unavailable: {error}");
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "Couldn't reach your shakes and supplements. Try again.".into(),
    )
}

fn invalid(message: impl Into<String>) -> Reply {
    (StatusCode::UNPROCESSABLE_ENTITY, message.into())
}

fn not_found() -> Reply {
    (
        StatusCode::NOT_FOUND,
        "That isn't one of your shakes and supplements any more.".into(),
    )
}

// ---- What is stored ----

/// The diary entry of a shake.
const SHAKE: &str = "shake:";

fn find(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<SelectSupplement>> {
    tx.select(())
        .from(s.supplement)
        .r#where(eq(s.supplement.id, id))
        .get()
}

/// In the order they were added.
fn kept(tx: &Tx<'_>, s: Schema) -> DbResult<Vec<SelectSupplement>> {
    tx.select(())
        .from(s.supplement)
        .r#where(is_null(s.supplement.deleted_at))
        .order_by((asc(s.supplement.created_at), asc(s.supplement.id)))
        .all()
}

/// Everything the owner takes.
pub(crate) fn all(tx: &Tx<'_>, s: Schema) -> DbResult<Vec<Supplement>> {
    Ok(kept(tx, s)?.into_iter().map(|row| row.payload).collect())
}

fn taken_row(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<SelectSupplementTaken>> {
    tx.select(())
        .from(s.supplement_taken)
        .r#where(eq(s.supplement_taken.id, id))
        .get()
}

/// The day the owner has been up since, and what they took in it, the first one first.
struct Up {
    day: Date,
    /// With whether it was after midnight.
    taken: Vec<(SelectSupplementTaken, bool)>,
    /// A workout was finished in it.
    trained: bool,
}

impl Up {
    fn load(tx: &Tx<'_>, s: Schema) -> DbResult<Self> {
        let today = clock::today();
        let awake = Awake::load(tx, s, today, today)?;
        let day = awake.evening().unwrap_or(today);
        // Nobody is up for longer than this.
        let since = time_text(clock::now() - SignedDuration::from_hours(48));
        // Whether a moment is in it, and whether that was after midnight.
        let when = |at: &str, zone: Option<&str>| {
            let at: Timestamp = at.parse().ok()?;
            let zone = clock::zone_of(zone);
            let evening = awake.evening_of(at, &zone);
            let began = evening.unwrap_or_else(|| at.to_zoned_datetime(zone).date());
            (began == day).then_some(evening.is_some())
        };
        let rows: Vec<SelectSupplementTaken> = tx
            .select(())
            .from(s.supplement_taken)
            .r#where(and(
                is_null(s.supplement_taken.undone_at),
                gte(s.supplement_taken.taken_at, &since),
            ))
            .order_by(asc(s.supplement_taken.taken_at))
            .all()?;
        let workouts: Vec<SelectWorkoutSession> = tx
            .select(())
            .from(s.workout_session)
            .r#where((
                is_not_null(s.workout_session.finished_at),
                gte(s.workout_session.finished_at, &since),
                is_null(s.workout_session.deleted_at),
                // One logged later wasn't necessarily now.
                is_null(s.workout_session.logged_at),
            ))
            .all()?;
        Ok(Self {
            day,
            taken: rows
                .into_iter()
                .filter_map(|row| {
                    let late = when(&row.taken_at, row.zone.as_deref())?;
                    Some((row, late))
                })
                .collect(),
            trained: workouts.iter().any(|row| {
                let ended = row.finished_at.as_deref();
                ended.is_some_and(|at| when(at, None).is_some())
            }),
        })
    }

    fn of<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a (SelectSupplementTaken, bool)> {
        (self.taken.iter()).filter(move |(row, _)| row.supplement_id == id)
    }
}

/// A shake the owner keeps, to offer when they are hungry.
pub(crate) struct Shake {
    pub id: String,
    pub name: String,
    /// One serving, in words.
    pub amount: Option<String>,
    /// Of one serving.
    pub values: Values,
    /// Since they got up.
    pub had: bool,
}

pub(crate) fn shakes(tx: &Tx<'_>, s: Schema) -> DbResult<Vec<Shake>> {
    let up = Up::load(tx, s)?;
    Ok(kept(tx, s)?
        .into_iter()
        .filter(|row| row.payload.kind == rules::Kind::Shake)
        .map(|row| Shake {
            had: up
                .taken
                .iter()
                .any(|(taken, _)| taken.supplement_id == row.id),
            amount: row.payload.amount_text(1.0),
            values: row.payload.values(),
            name: row.payload.name,
            id: row.id,
        })
        .collect())
}

/// Everything the owner takes, and when it was last taken since they got up ("14:05").
pub(crate) fn last_taken(
    tx: &Tx<'_>,
    s: Schema,
) -> DbResult<Vec<(SelectSupplement, Option<String>)>> {
    let up = Up::load(tx, s)?;
    Ok(kept(tx, s)?
        .into_iter()
        .map(|row| {
            let last = up.of(&row.id).last().and_then(|(taken, _)| {
                let at: Timestamp = taken.taken_at.parse().ok()?;
                let there = at.to_zoned_datetime(clock::zone_of(taken.zone.as_deref()));
                Some(there.strftime("%H:%M").to_string())
            });
            (row, last)
        })
        .collect())
}

/// The weeks in which creatine puts water on the scale. One that was added by mistake and never
/// taken says nothing.
pub(crate) fn water(tx: &Tx<'_>, s: Schema) -> DbResult<Option<Water>> {
    let rows: Vec<SelectSupplement> = tx.select(()).from(s.supplement).all()?;
    let mut found = Vec::new();
    for row in rows
        .iter()
        .filter(|row| row.payload.has(Substance::Creatine))
    {
        let first: Option<SelectSupplementTaken> = tx
            .select(())
            .from(s.supplement_taken)
            .r#where(and(
                eq(s.supplement_taken.supplement_id, &row.id),
                is_null(s.supplement_taken.undone_at),
            ))
            .order_by(asc(s.supplement_taken.taken_at))
            .limit(1)
            .get()?;
        if first.is_none() && row.deleted_at.is_some() {
            continue;
        }
        found.push(Creatine {
            started: row.payload.started,
            first_taken: first.and_then(|first| {
                let at: Timestamp = first.taken_at.parse().ok()?;
                let zone = clock::zone_of(first.zone.as_deref());
                Some(at.to_zoned_datetime(zone).date())
            }),
        });
    }
    Ok(rules::water(&found))
}

// ---- The kitchen ----

/// The batches in the kitchen, and which one a part comes from now.
struct Batches(Vec<SelectPantryItem>);

impl Batches {
    fn load(tx: &Tx<'_>, s: Schema) -> DbResult<Self> {
        Ok(Self(tx.select(()).from(s.pantry_item).all()?))
    }

    /// The batch the owner chose. Once it is empty or gone, the next one of that food.
    fn of(&self, part: &Part) -> Option<&SelectPantryItem> {
        let id = part.tub.as_deref()?;
        let chosen = self.0.iter().find(|row| row.id == id)?;
        let here = |row: &&SelectPantryItem| row.deleted_at.is_none();
        let some = |row: &&SelectPantryItem| here(row) && row.quantity_milli != Some(0);
        let same = |row: &&SelectPantryItem| {
            let product = row.product_id.is_some() && row.product_id == chosen.product_id;
            let barcode = row.gtin.is_some() && row.gtin == chosen.gtin;
            product || barcode || shopping::food_key(&row.name) == shopping::food_key(&chosen.name)
        };
        Some(chosen)
            .filter(some)
            .or_else(|| {
                let next = self.0.iter().filter(some).filter(same);
                next.min_by_key(|row| &row.added_at)
            })
            .or_else(|| Some(chosen).filter(here))
    }
}

/// What one serving takes from a batch, in its unit.
fn a_serving(part: &Part, row: &SelectPantryItem) -> Option<Quantity> {
    let each = row.each_milli.and_then(Quantity::from_milli);
    part.from_tub(&Tub {
        unit: &row.unit,
        each: each.zip(row.each_unit.as_deref()),
    })
}

/// The ledger lines of one time it was taken.
fn line_ids(id: &str) -> String {
    format!("taken:{id}:")
}

fn use_batches(
    tx: &Tx<'_>,
    s: Schema,
    id: &str,
    supplement: &Supplement,
    servings: f64,
) -> DbResult<()> {
    let batches = Batches::load(tx, s)?;
    let turn = uuid::Uuid::new_v4().simple();
    let mut used = HashSet::new();
    for (n, part) in supplement.parts.iter().enumerate() {
        let Some(row) = batches.of(part) else {
            continue;
        };
        // Of an unknown amount, some less is still unknown.
        let Some(have) = row.quantity_milli.and_then(Quantity::from_milli) else {
            continue;
        };
        let amount =
            a_serving(part, row).and_then(|one| Quantity::from_f64(one.as_f64() * servings));
        let Some(amount) = amount.filter(|amount| !amount.is_zero() && !have.is_zero()) else {
            continue;
        };
        // A second part from the same batch would go by what was in it before the first.
        if !used.insert(row.id.clone()) {
            continue;
        }
        let mut next = ledger::snapshot(row);
        next.quantity = Some(have.saturating_sub(amount));
        let request_id = format!("{}{n}:{turn}", line_ids(id));
        let asked = (part.amount.zip(part.unit.as_deref())).and_then(|(one, unit)| {
            let amount = Quantity::from_f64(one.as_f64() * servings)?;
            Some((amount, unit))
        });
        let line = Line {
            asked: asked.or_else(|| Some((Quantity::from_f64(servings)?, SERVING))),
            ..Line::new(&request_id, EventKind::Used)
        };
        ledger::write(tx, s, row, &next, &line)?;
    }
    Ok(())
}

/// Puts back what was taken from the kitchen, where that is still known to be right: a batch the
/// owner counted since keeps what they counted.
fn put_back(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<()> {
    let first = line_ids(id);
    let after = format!("taken:{id};");
    let lines: Vec<SelectPantryEvent> = tx
        .select(())
        .from(s.pantry_event)
        .r#where(and(
            gte(s.pantry_event.request_id, &first),
            lt(s.pantry_event.request_id, &after),
        ))
        .all()?;
    for line in lines {
        ledger::undo(tx, s, line.seq, &uuid::Uuid::new_v4().to_string())?;
    }
    Ok(())
}

// ---- The diary ----

fn set_undone(tx: &Tx<'_>, s: Schema, id: &str, at: Option<String>) -> DbResult<()> {
    tx.update(s.supplement_taken)
        .set(UpdateSupplementTaken::default().with_undone_at(set_nullable(at)))
        .r#where(eq(s.supplement_taken.id, id))
        .execute()?;
    Ok(())
}

/// A diary entry was removed. When it was a shake, that wasn't drunk.
pub(crate) fn left_diary(tx: &Tx<'_>, s: Schema, food_id: &str) -> DbResult<()> {
    let Some(id) = food_id.strip_prefix(SHAKE) else {
        return Ok(());
    };
    if taken_row(tx, s, id)?.is_some_and(|row| row.undone_at.is_none()) {
        set_undone(tx, s, id, Some(now()))?;
        put_back(tx, s, id)?;
    }
    Ok(())
}

/// A removed diary entry was put back.
pub(crate) fn back_in_diary(tx: &Tx<'_>, s: Schema, food_id: &str) -> DbResult<()> {
    let Some(id) = food_id.strip_prefix(SHAKE) else {
        return Ok(());
    };
    if let Some(row) = taken_row(tx, s, id)?.filter(|row| row.undone_at.is_some()) {
        set_undone(tx, s, id, None)?;
        use_batches(tx, s, id, &row.was, servings_of(&row))?;
    }
    Ok(())
}

fn servings_of(row: &SelectSupplementTaken) -> f64 {
    Quantity::from_milli(row.servings_milli).map_or(1.0, Quantity::as_f64)
}

// ---- Reading ----

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TakenView {
    id: String,
    /// By the clock of that place.
    at: String,
    after_midnight: bool,
    servings: Quantity,
    /// How much, when it wasn't one shake.
    amount: Option<String>,
}

/// The batch a part comes from.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TubView {
    item_id: String,
    name: String,
    /// Whole servings. Null when the batch or the part has no amount to go by.
    left: Option<u32>,
    low: bool,
    on_list: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ItemView {
    id: String,
    version: u32,
    #[serde(flatten)]
    supplement: Supplement,
    /// One serving, in words.
    amount: Option<String>,
    /// Of one serving.
    values: Values,
    /// What the app knows something about.
    holds: Vec<Substance>,
    /// It belongs to this day, and wasn't taken yet.
    due: bool,
    /// Since the owner got up.
    taken: Vec<TakenView>,
    tubs: Vec<TubView>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct View {
    /// The day the owner got up on.
    day: Date,
    items: Vec<ItemView>,
    /// Above the usual amount, in one serving or since the owner got up.
    over: Vec<Substance>,
    /// The first weeks of creatine, until they are over.
    water: Option<Water>,
}

fn view(tx: &Tx<'_>, s: Schema) -> DbResult<View> {
    let rows = kept(tx, s)?;
    let up = Up::load(tx, s)?;
    let batches = Batches::load(tx, s)?;
    let list = shopping::open_keys(tx, s)?;
    let plan = crate::plan::read_plan(tx, s)?.plan;
    let trains = up.trained || plan.preferred_days.contains(&crate::plan::weekday(up.day));
    let taken: Vec<(&Supplement, f64)> = (up.taken.iter())
        .map(|(row, _)| (&row.was, servings_of(row)))
        .collect();
    let over = rules::over_usual(rows.iter().map(|row| &row.payload), &taken);
    let items = rows
        .iter()
        .map(|row| {
            let one = &row.payload;
            let taken: Vec<TakenView> = up
                .of(&row.id)
                .map(|(taken, late)| TakenView {
                    id: taken.id.clone(),
                    at: clock::placed(&taken.taken_at, taken.zone.as_deref()),
                    after_midnight: *late,
                    servings: Quantity::from_milli(taken.servings_milli).unwrap_or_default(),
                    amount: how_much(taken),
                })
                .collect();
            let tubs = one.parts.iter().filter_map(|part| {
                let batch = batches.of(part)?;
                let have = batch.quantity_milli.and_then(Quantity::from_milli);
                let left = have
                    .zip(a_serving(part, batch))
                    .and_then(|(have, one)| rules::left(have, one));
                Some(TubView {
                    item_id: batch.id.clone(),
                    name: batch.name.clone(),
                    left: left.map(|(left, _)| left),
                    low: left.is_some_and(|(_, low)| low),
                    on_list: list.contains(&shopping::food_key(&batch.name)),
                })
            });
            ItemView {
                id: row.id.clone(),
                version: row.version,
                amount: one.amount_text(1.0),
                values: one.values(),
                holds: one.holds(),
                due: one.planned(trains) && taken.is_empty(),
                tubs: tubs.collect(),
                taken,
                supplement: one.clone(),
            }
        })
        .collect();
    Ok(View {
        items,
        over,
        water: water(tx, s)?.filter(|water| up.day < water.until),
        day: up.day,
    })
}

async fn read(State(db): State<CoachDb>) -> Result<Json<View>, Reply> {
    db.read(view).await.map(Json).map_err(unavailable)
}

// ---- Keeping them ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NewSupplement {
    request_id: String,
    supplement: Supplement,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Changed {
    version: u32,
    supplement: Supplement,
}

fn checked(supplement: Supplement) -> Result<Supplement, Reply> {
    if let Some(rules::Started::On { day }) = supplement.started
        && day > clock::today()
    {
        return Err(invalid("Choose the day you started, not one to come."));
    }
    supplement.checked().map_err(invalid)
}

async fn add(
    State(db): State<CoachDb>,
    Json(input): Json<NewSupplement>,
) -> Result<(StatusCode, Json<View>), Reply> {
    if !valid_request_id(&input.request_id) {
        return Err(invalid("Reload and try again."));
    }
    let supplement = checked(input.supplement)?;
    let saved = db
        .write(move |tx, s| {
            let sent: Option<SelectSupplement> = tx
                .select(())
                .from(s.supplement)
                .r#where(eq(s.supplement.request_id, &input.request_id))
                .get()?;
            if let Some(sent) = sent {
                // A retry. It may have been changed since.
                return if sent.version > 1 || sent.payload == supplement {
                    Ok(Some((StatusCode::OK, view(tx, s)?)))
                } else {
                    Ok(None)
                };
            }
            let at = now();
            tx.insert(s.supplement)
                .values([InsertSupplement::new(
                    uuid::Uuid::new_v4().to_string(),
                    &input.request_id,
                    supplement,
                    &at,
                    &at,
                )])
                .execute()?;
            Ok(Some((StatusCode::CREATED, view(tx, s)?)))
        })
        .await
        .map_err(unavailable)?;
    let (status, view) = saved.ok_or((
        StatusCode::CONFLICT,
        "This form was already used. Reload to add another.".to_owned(),
    ))?;
    Ok((status, Json(view)))
}

async fn update(
    State(db): State<CoachDb>,
    Path(id): Path<String>,
    Json(input): Json<Changed>,
) -> Result<Json<View>, Reply> {
    let supplement = checked(input.supplement)?;
    db.write(move |tx, s| {
        let Some(row) = find(tx, s, &id)?.filter(|row| row.deleted_at.is_none()) else {
            return Ok(Err(not_found()));
        };
        if row.payload != supplement {
            if row.version != input.version {
                return Ok(Err((
                    StatusCode::CONFLICT,
                    "This changed since you opened it. Reload to see it.".to_owned(),
                )));
            }
            tx.update(s.supplement)
                .set(
                    UpdateSupplement::default()
                        .with_payload(supplement)
                        .with_version(row.version + 1)
                        .with_updated_at(now()),
                )
                .r#where(eq(s.supplement.id, &id))
                .execute()?;
        }
        view(tx, s).map(Ok)
    })
    .await
    .map_err(unavailable)?
    .map(Json)
}

/// What was taken stays logged.
async fn set_deleted(db: CoachDb, id: String, deleted: bool) -> Result<Json<View>, Reply> {
    db.write(move |tx, s| {
        let Some(row) = find(tx, s, &id)? else {
            return Ok(None);
        };
        if row.deleted_at.is_some() != deleted {
            let at = now();
            tx.update(s.supplement)
                .set(
                    UpdateSupplement::default()
                        .with_deleted_at(set_nullable(deleted.then(|| at.clone())))
                        .with_version(row.version + 1)
                        .with_updated_at(at),
                )
                .r#where(eq(s.supplement.id, &id))
                .execute()?;
        }
        view(tx, s).map(Some)
    })
    .await
    .map_err(unavailable)?
    .map(Json)
    .ok_or_else(not_found)
}

async fn remove(State(db): State<CoachDb>, Path(id): Path<String>) -> Result<Json<View>, Reply> {
    set_deleted(db, id, true).await
}

async fn restore(State(db): State<CoachDb>, Path(id): Path<String>) -> Result<Json<View>, Reply> {
    set_deleted(db, id, false).await
}

// ---- Taking one ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Take {
    request_id: String,
    #[serde(default)]
    servings: Option<Quantity>,
    /// How many times the page said it was taken.
    #[serde(default)]
    seen: Option<usize>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Logged {
    /// To take it back.
    id: String,
    name: String,
    /// How much, when it wasn't one shake.
    amount: Option<String>,
    at: String,
    in_diary: bool,
    /// It was logged before, on another screen. Nothing was added.
    already: bool,
}

/// What went into one shake is on the shake itself.
fn how_much(row: &SelectSupplementTaken) -> Option<String> {
    let one_shake = row.was.kind == Kind::Shake && row.servings_milli == Quantity::ONE.milli();
    row.was.amount_text(servings_of(row)).filter(|_| !one_shake)
}

fn logged(row: &SelectSupplementTaken, already: bool) -> Logged {
    Logged {
        id: row.id.clone(),
        name: row.was.name.clone(),
        amount: how_much(row),
        at: clock::placed(&row.taken_at, row.zone.as_deref()),
        in_diary: row.was.kind == Kind::Shake,
        already,
    }
}

async fn take(
    State(db): State<CoachDb>,
    Path(id): Path<String>,
    Json(input): Json<Take>,
) -> Result<Json<Logged>, Reply> {
    if !valid_request_id(&input.request_id) {
        return Err(invalid("Reload and try again."));
    }
    let servings = input.servings.unwrap_or(Quantity::ONE);
    if servings.is_zero() || servings.as_f64() > MAX_SERVINGS {
        return Err(invalid("Enter an amount above zero, up to 20 servings."));
    }
    db.write(move |tx, s| {
        if let Some(row) = taken_row(tx, s, &input.request_id)? {
            let same = row.supplement_id == id && row.servings_milli == servings.milli();
            return Ok(if same {
                Ok(logged(&row, false))
            } else {
                Err((
                    StatusCode::CONFLICT,
                    "This was already logged with another amount. Reload to log one more."
                        .to_owned(),
                ))
            });
        }
        let Some(row) = find(tx, s, &id)?.filter(|row| row.deleted_at.is_none()) else {
            return Ok(Err(not_found()));
        };
        if let Some(seen) = input.seen {
            let up = Up::load(tx, s)?;
            let there: Vec<_> = up.of(&id).collect();
            if let Some((last, _)) = there.last().filter(|_| there.len() > seen) {
                return Ok(Ok(logged(last, true)));
            }
        }
        let at = now();
        tx.insert(s.supplement_taken)
            .values([InsertSupplementTaken::new(
                &input.request_id,
                &id,
                servings.milli(),
                row.payload.clone(),
                &at,
            )
            .with_zone(clock::zone_name())])
            .execute()?;
        if let Some(entry) = row.payload.entry(servings.as_f64()) {
            let food_id = format!("{SHAKE}{}", input.request_id);
            tx.insert(s.food_log)
                .values([
                    InsertFoodLog::new(&food_id, clock::today().to_string(), entry)
                        .with_logged_at(&at)
                        .with_zone(clock::zone_name()),
                ])
                .execute()?;
            touch(tx, s, EntityType::FoodLog, &food_id)?;
        }
        use_batches(tx, s, &input.request_id, &row.payload, servings.as_f64())?;
        let row = taken_row(tx, s, &input.request_id)?.ok_or_else(|| vanished("what was taken"))?;
        Ok(Ok(logged(&row, false)))
    })
    .await
    .map_err(unavailable)?
    .map(Json)
}

/// Already gone is fine, so a retry is safe.
async fn untake(State(db): State<CoachDb>, Path(id): Path<String>) -> Result<StatusCode, Reply> {
    db.write(move |tx, s| {
        let Some(row) = taken_row(tx, s, &id)?.filter(|row| row.undone_at.is_none()) else {
            return Ok(());
        };
        set_undone(tx, s, &row.id, Some(now()))?;
        put_back(tx, s, &row.id)?;
        let food_id = format!("{SHAKE}{id}");
        let removed = tx
            .delete(s.food_log)
            .r#where(eq(s.food_log.request_id, &food_id))
            .execute()?;
        if removed > 0 {
            touch(tx, s, EntityType::FoodLog, &food_id)?;
        }
        Ok(())
    })
    .await
    .map_err(unavailable)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests;
