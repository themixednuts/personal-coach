//! Body weight log and trend calculations under `/v1/body`.
//!
//! Weights are stored as integer tenths of a pound (`weight_tenths_lb`) and soft-deleted via
//! `deleted_at`. Trend statistics are computed deterministically in `coach_core::body` and are
//! never invented when fewer than two active measurements exist.

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use coach_core::body::{
    WeightSample, WeightTrend, compute_trend, parse_weight_kg, parse_weight_lb, tenths_to_lb,
};
use coach_core::health_import::WeightReading;
use coach_core::intake::WINDOW_DAYS;
use coach_core::supplements::Water;
use coach_core::sync::EntityType;
use drizzle::core::expr::{eq, gte, is_null, lt};
use drizzle::error::DrizzleError;
use jiff::{SignedDuration, Timestamp, ToSpan};
use serde::{Deserialize, Serialize};

use crate::foods::{clean_text, valid_request_id};
use crate::health::Imported;
use crate::places::Places;
use crate::storage::{
    CoachDb, DbResult, InsertBodyWeight, InsertHealthSample, Schema, SelectBodyWeight,
    SelectHealthSample, StorageError, Tx, UpdateBodyWeight, UpdateHealthSample, now, nullable,
    set_nullable, time_text, vanished,
};
use crate::sync::touch;
use crate::{clock, supplements};

type Reply = (StatusCode, String);

const MAX_LIMIT: usize = 500;

pub fn routes(db: CoachDb) -> Router {
    Router::new()
        .route("/weight", get(list).post(add))
        .route("/weight/{id}", delete(remove))
        .route("/weight/{id}/restore", post(restore))
        .with_state(db)
}

fn no_store() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    headers
}

fn unavailable(error: StorageError) -> Reply {
    eprintln!("Body weight storage unavailable: {error}");
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "Couldn't reach your body weight log. Try again.".into(),
    )
}

fn invalid(message: impl Into<String>) -> Reply {
    (StatusCode::UNPROCESSABLE_ENTITY, message.into())
}

fn not_found() -> Reply {
    (StatusCode::NOT_FOUND, "Unknown body weight entry.".into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WeightSource {
    Manual,
    AppleHealth,
}

impl WeightSource {
    fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::AppleHealth => "appleHealth",
        }
    }

    fn parse(value: &str) -> Self {
        match value {
            "appleHealth" => Self::AppleHealth,
            _ => Self::Manual,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeightEntryView {
    pub id: String,
    pub weight_lb: f64,
    pub weight_tenths_lb: u32,
    pub measured_at: String,
    pub source: WeightSource,
    pub external_id: Option<String>,
    pub device_name: Option<String>,
    pub note: Option<String>,
    pub delta_lb: Option<f64>,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
    pub version: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeightListView {
    pub entries: Vec<WeightEntryView>,
    pub trend: WeightTrend,
    /// The first weeks of creatine, when some of the last four weeks are in them: a gain can be
    /// water.
    pub water: Option<Water>,
}

fn to_entry(row: SelectBodyWeight, delta_lb: Option<f64>, places: &Places) -> WeightEntryView {
    WeightEntryView {
        id: row.id,
        weight_lb: tenths_to_lb(row.weight_tenths_lb),
        weight_tenths_lb: row.weight_tenths_lb,
        measured_at: places.placed(&row.measured_at, row.zone.as_deref()),
        source: WeightSource::parse(&row.source),
        external_id: row.external_id,
        device_name: row.device_name,
        note: row.note,
        delta_lb,
        created_at: row.created_at,
        updated_at: row.updated_at,
        deleted_at: row.deleted_at,
        version: row.version,
    }
}

fn find_row(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<SelectBodyWeight>> {
    tx.select(())
        .from(s.body_weight)
        .r#where(eq(s.body_weight.id, id))
        .get()
}

/// A reading as the change feed sends it. `deltaLb` is left out: it depends on the other
/// readings, and `coach_core::body::compute_trend` works it out from them.
pub(crate) fn sync_record(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<serde_json::Value>> {
    let Some(row) = find_row(tx, s, id)? else {
        return Ok(None);
    };
    let mut record = serde_json::to_value(to_entry(row, None, &Places::load(tx, s)?))?;
    if let Some(fields) = record.as_object_mut() {
        fields.remove("deltaLb");
    }
    Ok(Some(record))
}

// ---- Reads ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListQuery {
    #[serde(default)]
    include_deleted: bool,
    limit: Option<usize>,
}

async fn list(
    State(db): State<CoachDb>,
    Query(query): Query<ListQuery>,
) -> Result<(HeaderMap, Json<WeightListView>), Reply> {
    let limit = match query.limit {
        Some(0) => return Err(invalid("Choose a limit between 1 and 500.")),
        Some(n) if n > MAX_LIMIT => return Err(invalid("Choose a limit between 1 and 500.")),
        other => other,
    };
    let include_deleted = query.include_deleted;
    let view = db
        .read(move |tx, s| {
            let weights = s.body_weight;
            let mut rows: Vec<SelectBodyWeight> = if include_deleted {
                tx.select(()).from(weights).all()?
            } else {
                tx.select(())
                    .from(weights)
                    .r#where(is_null(weights.deleted_at))
                    .all()?
            };

            rows.sort_by(|a, b| (&b.measured_at, &b.id).cmp(&(&a.measured_at, &a.id)));
            let places = Places::load(tx, s)?;

            let samples: Vec<WeightSample> = rows
                .iter()
                .filter(|row| row.deleted_at.is_none())
                .filter_map(|row| {
                    let measured_at: Timestamp = row.measured_at.parse().ok()?;
                    Some(WeightSample {
                        id: row.id.clone(),
                        weight_tenths_lb: row.weight_tenths_lb,
                        measured_at,
                        measured_at_text: places.placed(&row.measured_at, row.zone.as_deref()),
                    })
                })
                .collect();
            let (trend, deltas) = compute_trend(&samples);

            let mut entries: Vec<WeightEntryView> = rows
                .into_iter()
                .map(|row| {
                    let delta = if row.deleted_at.is_none() {
                        deltas.get(&row.id).copied().flatten()
                    } else {
                        None
                    };
                    to_entry(row, delta, &places)
                })
                .collect();
            if let Some(limit) = limit {
                entries.truncate(limit);
            }
            let today = clock::today();
            let since = today.saturating_sub(WINDOW_DAYS.days());
            Ok(WeightListView {
                entries,
                trend,
                water: supplements::water(tx, s)?.filter(|water| water.is_in(since, today)),
            })
        })
        .await
        .map_err(unavailable)?;
    Ok((no_store(), Json(view)))
}

// ---- Add ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NewWeight {
    request_id: String,
    #[serde(default)]
    weight_lb: Option<f64>,
    #[serde(default)]
    weight_kg: Option<f64>,
    #[serde(default)]
    measured_at: Option<String>,
    #[serde(default)]
    source: Option<WeightSource>,
    #[serde(default)]
    external_id: Option<String>,
    #[serde(default)]
    device_name: Option<String>,
    #[serde(default)]
    note: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AddRequest {
    weight_tenths_lb: u32,
    measured_at: Option<String>,
    source: WeightSource,
    external_id: Option<String>,
    device_name: Option<String>,
    note: Option<String>,
}

enum Saved {
    Created(Box<WeightEntryView>),
    Existing(Box<WeightEntryView>),
    Conflict(&'static str),
}

async fn add(State(db): State<CoachDb>, Json(input): Json<NewWeight>) -> Result<Response, Reply> {
    if !valid_request_id(&input.request_id) {
        return Err(invalid("Reload and try again."));
    }
    let weight_tenths_lb = match (input.weight_lb, input.weight_kg) {
        (Some(lb), None) => parse_weight_lb(lb).map_err(invalid)?,
        (None, Some(kg)) => parse_weight_kg(kg).map_err(invalid)?,
        (Some(_), Some(_)) => {
            return Err(invalid("Enter weight in pounds or kilograms, not both."));
        }
        (None, None) => return Err(invalid("Enter a weight.")),
    };
    let current_ts = crate::clock::now();
    let explicit_measured_at = match input.measured_at.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(raw) => {
            let ts: Timestamp = raw
                .parse()
                .map_err(|_| invalid("Use an ISO timestamp for measuredAt."))?;
            if ts > current_ts + SignedDuration::from_mins(5) {
                return Err(invalid("Weight measurement time cannot be in the future."));
            }
            Some(time_text(ts))
        }
    };
    let source = input.source.unwrap_or(WeightSource::Manual);
    let external_id = input
        .external_id
        .as_deref()
        .map(|s| clean_text(s, 128).map_err(|()| invalid("Shorten externalId to 128 characters.")))
        .transpose()?
        .flatten();
    let device_name = input
        .device_name
        .as_deref()
        .map(|s| clean_text(s, 120).map_err(|()| invalid("Shorten deviceName to 120 characters.")))
        .transpose()?
        .flatten();
    let note = input
        .note
        .as_deref()
        .map(|s| clean_text(s, 500).map_err(|()| invalid("Shorten the note to 500 characters.")))
        .transpose()?
        .flatten();

    let canonical = AddRequest {
        weight_tenths_lb,
        measured_at: explicit_measured_at.clone(),
        source,
        external_id: external_id.clone(),
        device_name: device_name.clone(),
        note: note.clone(),
    };
    let body = serde_json::to_string(&canonical).map_err(|error| unavailable(error.into()))?;
    let measured_at = explicit_measured_at.unwrap_or_else(|| time_text(current_ts));
    let request_id = input.request_id;

    let saved = db
        .write(move |tx, s| {
            let places = Places::load(tx, s)?;
            let weights = s.body_weight;
            let by_req: Option<SelectBodyWeight> = tx
                .select(())
                .from(weights)
                .r#where(eq(weights.request_id, &request_id))
                .get()?;
            if let Some(existing) = by_req {
                if existing.request_body.as_deref() != Some(body.as_str()) {
                    return Ok(Saved::Conflict(
                        "This weight entry was already logged with different details. Reload to log another.",
                    ));
                }
                return Ok(Saved::Existing(Box::new(to_entry(existing, None, &places))));
            }
            if let Some(ref ext) = external_id {
                let by_ext: Option<SelectBodyWeight> = tx
                    .select(())
                    .from(weights)
                    .r#where(eq(weights.external_id, ext))
                    .get()?;
                if let Some(existing) = by_ext {
                    if existing.weight_tenths_lb == weight_tenths_lb
                        && existing.measured_at == measured_at
                        && existing.source == source.as_str()
                    {
                        return Ok(Saved::Existing(Box::new(to_entry(existing, None, &places))));
                    }
                    return Ok(Saved::Conflict(
                        "A different weight reading already exists for this externalId.",
                    ));
                }
            }
            let id = uuid::Uuid::new_v4().to_string();
            tx.insert(weights)
                .values([InsertBodyWeight::new(
                    &id,
                    weight_tenths_lb,
                    &measured_at,
                    source.as_str(),
                )
                .with_request_id(nullable(Some(request_id)))
                .with_request_body(nullable(Some(body)))
                .with_external_id(nullable(external_id))
                .with_device_name(nullable(device_name))
                .with_note(nullable(note))
                // Apple Health doesn't say where it measured.
                .with_zone(nullable(
                    (source == WeightSource::Manual).then(crate::clock::zone_name),
                ))])
                .execute()?;
            touch(tx, s, EntityType::BodyWeight, &id)?;
            let row = find_row(tx, s, &id)?.ok_or_else(|| vanished("the new body weight"))?;
            Ok(Saved::Created(Box::new(to_entry(row, None, &places))))
        })
        .await
        .map_err(unavailable)?;

    Ok(match saved {
        Saved::Created(entry) => (StatusCode::CREATED, no_store(), Json(entry)).into_response(),
        Saved::Existing(entry) => (StatusCode::OK, no_store(), Json(entry)).into_response(),
        Saved::Conflict(msg) => (StatusCode::CONFLICT, msg).into_response(),
    })
}

// ---- Apple Health ----

/// How far apart copies of one weight can be: each app rounds it in a unit of its own.
const ROUNDING_TENTHS_LB: u32 = 1;

/// Stores one reading from Apple Health. Two apps there can write the same weigh-in, and it can
/// arrive from Shortcuts, which gives no identifiers, as well as from an app that does. So a
/// reading is known by its identifier when it was here before, and otherwise by its moment and
/// value. One the owner removed stays removed, whichever way it comes again.
pub(crate) fn import(tx: &Tx<'_>, s: Schema, reading: WeightReading) -> DbResult<Imported> {
    let sample = match &reading.id {
        Some(id) => find_sample(tx, s, id)?,
        None => None,
    };
    if let Some(sample) = sample {
        if sample.deleted_at.is_some() {
            return Ok(Imported::Late);
        }
        // A sample never changes in Apple Health; a correction there is a new one.
        let row = match sample.body_weight_id {
            Some(id) => find_row(tx, s, &id)?,
            None => None,
        };
        let row = row.ok_or_else(|| vanished("the weight of a sample"))?;
        return Ok(if row.deleted_at.is_some() {
            Imported::KeptRemoved
        } else {
            Imported::AlreadyThere
        });
    }

    let (id, outcome) = match same_weigh_in(tx, s, &reading)? {
        Some((row, _)) if row.deleted_at.is_some() => (row.id, Imported::KeptRemoved),
        // Without an identifier, another value for the moment is a correction.
        Some((row, false)) if row.weight_tenths_lb != reading.weight_tenths_lb => {
            tx.update(s.body_weight)
                .set(
                    UpdateBodyWeight::default()
                        .with_weight_tenths_lb(reading.weight_tenths_lb)
                        .with_updated_at(now())
                        .with_version(row.version + 1),
                )
                .r#where(eq(s.body_weight.id, &row.id))
                .execute()?;
            touch(tx, s, EntityType::BodyWeight, &row.id)?;
            (row.id, Imported::Updated)
        }
        Some((row, _)) => (row.id, Imported::AlreadyThere),
        None => {
            let id = uuid::Uuid::new_v4().to_string();
            tx.insert(s.body_weight)
                .values([InsertBodyWeight::new(
                    &id,
                    reading.weight_tenths_lb,
                    time_text(reading.measured_at),
                    WeightSource::AppleHealth.as_str(),
                )
                .with_device_name(nullable(reading.source))])
                .execute()?;
            touch(tx, s, EntityType::BodyWeight, &id)?;
            (id, Imported::Added)
        }
    };
    if let Some(sample) = reading.id {
        tx.insert(s.health_sample)
            .values([InsertHealthSample::new(sample).with_body_weight_id(nullable(Some(id)))])
            .execute()?;
    }
    Ok(outcome)
}

fn find_sample(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<SelectHealthSample>> {
    tx.select(())
        .from(s.health_sample)
        .r#where(eq(s.health_sample.id, id))
        .get()
}

/// The Apple Health weight a new reading is another copy of, and whether it is known by an
/// identifier. Of several in the same second the closest value wins. A different value is only
/// the same weigh-in when nothing with an identifier says otherwise.
fn same_weigh_in(
    tx: &Tx<'_>,
    s: Schema,
    reading: &WeightReading,
) -> DbResult<Option<(SelectBodyWeight, bool)>> {
    let weights = s.body_weight;
    // One app sends whole seconds, the other may not.
    let second = Timestamp::from_second(reading.measured_at.as_second())
        .map_err(|error| DrizzleError::Other(error.to_string().into()))?;
    let rows: Vec<SelectBodyWeight> = tx
        .select(())
        .from(weights)
        .r#where((
            gte(weights.measured_at, time_text(second)),
            lt(
                weights.measured_at,
                time_text(second + SignedDuration::from_secs(1)),
            ),
            eq(weights.source, WeightSource::AppleHealth.as_str()),
        ))
        .all()?;
    let mut found = Vec::new();
    for row in rows {
        let known = !samples_of(tx, s, &row.id)?.is_empty();
        let apart = row.weight_tenths_lb.abs_diff(reading.weight_tenths_lb);
        if apart <= ROUNDING_TENTHS_LB || !known {
            found.push((apart, row, known));
        }
    }
    Ok(found
        .into_iter()
        .min_by_key(|(apart, ..)| *apart)
        .map(|(_, row, known)| (row, known)))
}

fn samples_of(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Vec<SelectHealthSample>> {
    tx.select(())
        .from(s.health_sample)
        .r#where(eq(s.health_sample.body_weight_id, id))
        .all()
}

/// Takes out the weight of a sample that was deleted in Apple Health, and says whether one was
/// showing. It stays while another sample there still says the same. One the owner had removed
/// keeps its row, so another copy doesn't bring it back.
pub(crate) fn forget(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<bool> {
    let samples = s.health_sample;
    let Some(sample) = find_sample(tx, s, id)? else {
        tx.insert(samples)
            .values([InsertHealthSample::new(id).with_deleted_at(nullable(Some(now())))])
            .execute()?;
        return Ok(false);
    };
    if sample.deleted_at.is_some() {
        return Ok(false);
    }
    tx.update(samples)
        .set(UpdateHealthSample::default().with_deleted_at(set_nullable(Some(now()))))
        .r#where(eq(samples.id, id))
        .execute()?;
    let Some(weight) = sample.body_weight_id else {
        return Ok(false);
    };
    let row = find_row(tx, s, &weight)?.ok_or_else(|| vanished("the weight of a sample"))?;
    let left = samples_of(tx, s, &weight)?;
    if row.deleted_at.is_some() || left.iter().any(|sample| sample.deleted_at.is_none()) {
        return Ok(false);
    }
    tx.update(samples)
        .set(UpdateHealthSample::default().with_body_weight_id(set_nullable(None::<String>)))
        .r#where(eq(samples.body_weight_id, &weight))
        .execute()?;
    tx.delete(s.body_weight)
        .r#where(eq(s.body_weight.id, &weight))
        .execute()?;
    touch(tx, s, EntityType::BodyWeight, &weight)?;
    Ok(true)
}

// ---- Remove & Restore ----

async fn set_deleted(db: CoachDb, id: String, deleted: bool) -> Result<StatusCode, Reply> {
    let changed = db
        .write(move |tx, s| {
            let Some(row) = find_row(tx, s, &id)? else {
                return Ok(false);
            };
            let deleted_at = deleted.then(|| row.deleted_at.unwrap_or_else(now));
            tx.update(s.body_weight)
                .set(
                    UpdateBodyWeight::default()
                        .with_deleted_at(set_nullable(deleted_at))
                        .with_updated_at(now()),
                )
                .r#where(eq(s.body_weight.id, &id))
                .execute()?;
            touch(tx, s, EntityType::BodyWeight, &id)?;
            Ok(true)
        })
        .await
        .map_err(unavailable)?;
    if changed {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(not_found())
    }
}

async fn remove(State(db): State<CoachDb>, Path(id): Path<String>) -> Result<StatusCode, Reply> {
    set_deleted(db, id, true).await
}

async fn restore(State(db): State<CoachDb>, Path(id): Path<String>) -> Result<StatusCode, Reply> {
    set_deleted(db, id, false).await
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::foods::tests::temp_db;

    async fn read_body(response: Response) -> (StatusCode, Value) {
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn post_weight(db: &CoachDb, input: Value) -> (StatusCode, Value) {
        let res = match add(
            State(db.clone()),
            Json(serde_json::from_value(input).unwrap()),
        )
        .await
        {
            Ok(r) => r,
            Err(reply) => reply.into_response(),
        };
        read_body(res).await
    }

    async fn get_weights(db: &CoachDb, include_deleted: bool, limit: Option<usize>) -> Value {
        let (_, Json(view)) = list(
            State(db.clone()),
            Query(ListQuery {
                include_deleted,
                limit,
            }),
        )
        .await
        .unwrap();
        serde_json::to_value(view).unwrap()
    }

    #[tokio::test]
    async fn weight_crud_idempotency_soft_delete_restore_and_truthful_trends() {
        let (db, path) = temp_db("body-weight");

        // Empty DB: zero entries, no invented trend numbers.
        let empty = get_weights(&db, false, None).await;
        assert_eq!(empty["entries"].as_array().unwrap().len(), 0);
        assert_eq!(empty["trend"]["count"], 0);
        assert!(empty["trend"]["latest"].is_null());
        assert!(empty["trend"]["avg7dLb"].is_null());
        assert!(empty["trend"]["delta7dLb"].is_null());
        assert!(empty["trend"]["minLb"].is_null());
        assert_eq!(empty["trend"]["points"].as_array().unwrap().len(), 0);

        // Log first reading (in kg -> converted exactly to tenths of lb).
        let (status, first) = post_weight(
            &db,
            json!({
                "requestId": "weight-req-1",
                "weightKg": 82.5,
                "measuredAt": "2026-11-29T12:00:00Z",
                "note": "Morning scale"
            }),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        // 82.5 * 2.20462262185 = 181.881... -> 181.9 lb
        assert_eq!(first["weightLb"], 181.9);
        assert_eq!(first["weightTenthsLb"], 1819);
        assert_eq!(first["source"], "manual");
        let first_id = first["id"].as_str().unwrap().to_owned();

        // Exact retry returns 200 with same id.
        let (status, retry) = post_weight(
            &db,
            json!({
                "requestId": "weight-req-1",
                "weightKg": 82.5,
                "measuredAt": "2026-11-29T12:00:00Z",
                "note": "Morning scale"
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(retry["id"], first_id);

        // Same requestId with different body returns 409.
        let (status, _) = post_weight(
            &db,
            json!({
                "requestId": "weight-req-1",
                "weightLb": 180.0,
                "measuredAt": "2026-11-29T12:00:00Z"
            }),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);

        // With only 1 reading, latest is populated but trend stats remain null/empty.
        let one = get_weights(&db, false, None).await;
        assert_eq!(one["trend"]["count"], 1);
        assert_eq!(one["trend"]["latest"]["weightLb"], 181.9);
        assert!(one["trend"]["avg7dLb"].is_null());
        assert!(one["trend"]["delta7dLb"].is_null());
        assert!(one["trend"]["minLb"].is_null());
        assert!(one["trend"]["maxLb"].is_null());
        assert!(one["trend"]["points"].as_array().unwrap().is_empty());

        // Second reading from Apple Health 3 days later.
        let (status, second) = post_weight(
            &db,
            json!({
                "requestId": "weight-req-2",
                "weightLb": 180.5,
                "measuredAt": "2026-12-02T12:00:00Z",
                "source": "appleHealth",
                "externalId": "hk-uuid-1234",
                "deviceName": "Withings Body+"
            }),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(second["source"], "appleHealth");
        let second_id = second["id"].as_str().unwrap().to_owned();

        // Now trend stats populate truthfully and newest entry is first.
        let two = get_weights(&db, false, None).await;
        assert_eq!(two["trend"]["count"], 2);
        assert_eq!(two["trend"]["latest"]["id"], second_id);
        assert_eq!(two["trend"]["avg7dLb"], 181.2);
        assert_eq!(two["trend"]["delta7dLb"], -1.4);
        assert_eq!(two["trend"]["delta30dLb"], -1.4);
        assert_eq!(two["trend"]["minLb"], 180.5);
        assert_eq!(two["trend"]["maxLb"], 181.9);
        assert_eq!(two["entries"][0]["id"], second_id);
        assert_eq!(two["entries"][0]["deltaLb"], -1.4);
        assert!(two["entries"][1]["deltaLb"].is_null());

        // Soft delete removes it from active list and drops trend back to <2 points.
        assert_eq!(
            remove(State(db.clone()), Path(second_id.clone()))
                .await
                .unwrap(),
            StatusCode::NO_CONTENT
        );
        let after_del = get_weights(&db, false, None).await;
        assert_eq!(after_del["entries"].as_array().unwrap().len(), 1);
        assert!(after_del["trend"]["delta7dLb"].is_null());
        assert!(after_del["trend"]["points"].as_array().unwrap().is_empty());

        // includeDeleted=true returns the soft-deleted row without including it in trend.
        let with_del = get_weights(&db, true, None).await;
        assert_eq!(with_del["entries"].as_array().unwrap().len(), 2);
        assert_eq!(with_del["trend"]["count"], 1);

        // Restore brings it back and restores trend.
        assert_eq!(
            restore(State(db.clone()), Path(second_id.clone()))
                .await
                .unwrap(),
            StatusCode::NO_CONTENT
        );
        let restored = get_weights(&db, false, None).await;
        assert_eq!(restored["trend"]["count"], 2);
        assert_eq!(restored["trend"]["delta7dLb"], -1.4);

        // Validation checks.
        let (status, _) = post_weight(
            &db,
            json!({ "requestId": "weight-bad-1", "weightLb": 180.0, "weightKg": 80.0 }),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

        let (status, _) = post_weight(&db, json!({ "requestId": "weight-bad-2" })).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

        assert_eq!(
            remove(State(db.clone()), Path("missing-id".to_owned()))
                .await
                .unwrap_err()
                .0,
            StatusCode::NOT_FOUND
        );

        drop(db);
        let _ = std::fs::remove_file(path);
    }
}
