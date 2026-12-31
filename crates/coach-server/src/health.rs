//! Apple Health under `/v1/health`: what an iPhone sends (`import`), the
//! workouts among it (`workouts`), what it says about each day (`facts`), what the owner notes for a doctor (`notes`), and the iPhone app's link state and permission preferences
//! (`/status`).
//!
//! `/status` tracks whether an owner's iPhone has linked Apple Health plus per-category read, write,
//! and read-only clinical health records preferences (`recordsPrefs`). Never invents a
//! connected state on a fresh database.

use axum::{
    Json, Router,
    extract::{Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use coach_core::body::{HealthReadPrefs, HealthRecordsPrefs, HealthWritePrefs};
use coach_core::sync::EntityType;
use drizzle::core::{desc, expr::eq};
use jiff::Timestamp;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::json;

use crate::foods::clean_text;
use crate::storage::{
    CoachDb, DbResult, InsertHealthDeviceStatus, Schema, SelectHealthDeviceStatus, StorageError,
    Tx, UpdateHealthDeviceStatus, now, nullable, set_nullable, time_text,
};
use crate::sync::touch;

mod arrival;
pub(crate) mod facts;
pub(crate) mod import;
mod notes;
mod readings;
pub(crate) mod workouts;

pub(crate) use import::Imported;
pub(crate) use readings::heart_rate;

const DEFAULT_DEVICE_ID: &str = "primary";
const DEFAULT_DEVICE_NAME: &str = "Apple Health";

pub fn routes(db: CoachDb) -> Router {
    Router::new()
        .route("/status", get(read_status).put(save_status))
        .with_state(db.clone())
        .merge(import::routes(db.clone()))
        .merge(facts::routes(db.clone()))
        .nest("/notes", notes::routes(db.clone()))
        .nest("/workouts", workouts::routes(db))
}

fn no_store() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    headers
}

fn unavailable(error: StorageError) -> Response {
    eprintln!("Health status storage unavailable: {error}");
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "message": "Couldn't reach your Apple Health settings. Try again." })),
    )
        .into_response()
}

fn invalid(message: &str) -> Response {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(json!({ "message": message })),
    )
        .into_response()
}

/// Distinguishes a field explicitly set to `null` from one omitted in JSON.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthDeviceView {
    pub device_id: String,
    pub device_name: String,
    pub linked: bool,
    pub read_prefs: HealthReadPrefs,
    pub write_prefs: HealthWritePrefs,
    pub records_prefs: HealthRecordsPrefs,
    pub last_synced_at: Option<String>,
    pub updated_at: Option<String>,
    pub version: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthStatusView {
    #[serde(flatten)]
    pub active: HealthDeviceView,
    pub devices: Vec<HealthDeviceView>,
}

fn default_device_view(device_id: String) -> HealthDeviceView {
    HealthDeviceView {
        device_id,
        device_name: DEFAULT_DEVICE_NAME.to_owned(),
        linked: false,
        read_prefs: HealthReadPrefs::default(),
        write_prefs: HealthWritePrefs::default(),
        records_prefs: HealthRecordsPrefs::default(),
        last_synced_at: None,
        updated_at: None,
        version: 0,
    }
}

fn to_device_view(row: SelectHealthDeviceStatus) -> HealthDeviceView {
    HealthDeviceView {
        device_id: row.device_id,
        device_name: row.device_name,
        linked: row.linked,
        read_prefs: row.read_prefs,
        write_prefs: row.write_prefs,
        records_prefs: row.records_prefs,
        last_synced_at: row.last_synced_at,
        updated_at: Some(row.updated_at),
        version: row.version,
    }
}

/// One phone's settings as the change feed sends them: an entry of `devices`.
pub(crate) fn sync_record(
    tx: &Tx<'_>,
    s: Schema,
    device_id: &str,
) -> DbResult<Option<serde_json::Value>> {
    let row: Option<SelectHealthDeviceStatus> = tx
        .select(())
        .from(s.health_device_status)
        .r#where(eq(s.health_device_status.device_id, device_id))
        .get()?;
    row.map(|row| Ok(serde_json::to_value(to_device_view(row))?))
        .transpose()
}

fn load_status(tx: &Tx<'_>, s: Schema, device_id: Option<&str>) -> DbResult<HealthStatusView> {
    let table = s.health_device_status;
    let rows: Vec<SelectHealthDeviceStatus> = tx
        .select(())
        .from(table)
        .order_by((desc(table.linked), desc(table.updated_at), table.device_id))
        .all()?;
    let devices: Vec<HealthDeviceView> = rows.into_iter().map(to_device_view).collect();
    let active = match device_id {
        Some(target) => devices
            .iter()
            .find(|d| d.device_id == target)
            .cloned()
            .unwrap_or_else(|| default_device_view(target.to_owned())),
        None => devices
            .iter()
            .find(|d| d.linked)
            .or_else(|| devices.iter().find(|d| d.device_id == DEFAULT_DEVICE_ID))
            .or_else(|| devices.first())
            .cloned()
            .unwrap_or_else(|| default_device_view(DEFAULT_DEVICE_ID.to_owned())),
    };
    Ok(HealthStatusView { active, devices })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StatusQuery {
    device_id: Option<String>,
}

async fn read_status(State(db): State<CoachDb>, Query(query): Query<StatusQuery>) -> Response {
    let device_id = match query.device_id.as_deref() {
        Some(raw) => match clean_text(raw, 120) {
            Ok(cleaned) => cleaned,
            Err(()) => return invalid("Shorten deviceId to 120 characters."),
        },
        None => None,
    };
    match db
        .read(move |tx, s| load_status(tx, s, device_id.as_deref()))
        .await
    {
        Ok(view) => (no_store(), Json(view)).into_response(),
        Err(error) => unavailable(error),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UpdateStatusInput {
    #[serde(default)]
    device_id: Option<String>,
    #[serde(default)]
    device_name: Option<String>,
    #[serde(default)]
    linked: Option<bool>,
    #[serde(default)]
    read_prefs: Option<HealthReadPrefs>,
    #[serde(default)]
    write_prefs: Option<HealthWritePrefs>,
    #[serde(default)]
    records_prefs: Option<HealthRecordsPrefs>,
    #[serde(default, deserialize_with = "present")]
    last_synced_at: Option<Option<String>>,
    version: u32,
}

enum SavedStatus {
    Current(HealthStatusView),
    Stale(HealthStatusView),
}

async fn save_status(State(db): State<CoachDb>, Json(input): Json<UpdateStatusInput>) -> Response {
    let device_id = match input.device_id.as_deref() {
        Some(raw) => match clean_text(raw, 120) {
            Ok(Some(id)) => id,
            Ok(None) => return invalid("Enter a valid deviceId."),
            Err(()) => return invalid("Shorten deviceId to 120 characters."),
        },
        None => DEFAULT_DEVICE_ID.to_owned(),
    };
    let device_name = match input.device_name.as_deref() {
        Some(raw) => match clean_text(raw, 120) {
            Ok(Some(name)) => Some(name),
            Ok(None) => return invalid("Enter a device name."),
            Err(()) => return invalid("Shorten deviceName to 120 characters."),
        },
        None => None,
    };
    let last_synced_at = match input.last_synced_at {
        Some(Some(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                Some(None)
            } else {
                match trimmed.parse::<Timestamp>() {
                    Ok(ts) => Some(Some(time_text(ts))),
                    Err(_) => return invalid("Use an ISO timestamp for lastSyncedAt."),
                }
            }
        }
        Some(None) => Some(None),
        None => None,
    };

    let saved = db
        .write(move |tx, s| {
            let table = s.health_device_status;
            let existing: Option<SelectHealthDeviceStatus> = tx
                .select(())
                .from(table)
                .r#where(eq(table.device_id, &device_id))
                .get()?;
            let current = existing
                .as_ref()
                .cloned()
                .map(to_device_view)
                .unwrap_or_else(|| default_device_view(device_id.clone()));

            let next_device_name = device_name.unwrap_or_else(|| current.device_name.clone());
            let next_linked = input.linked.unwrap_or(current.linked);
            let next_read = input.read_prefs.unwrap_or(current.read_prefs);
            let next_write = input.write_prefs.unwrap_or(current.write_prefs);
            let next_records = input.records_prefs.unwrap_or(current.records_prefs);
            let next_synced = last_synced_at.unwrap_or_else(|| current.last_synced_at.clone());

            let matches_current = current.version > 0
                && current.device_name == next_device_name
                && current.linked == next_linked
                && current.read_prefs == next_read
                && current.write_prefs == next_write
                && current.records_prefs == next_records
                && current.last_synced_at == next_synced;
            if matches_current {
                return Ok(SavedStatus::Current(load_status(tx, s, Some(&device_id))?));
            }
            if current.version != input.version {
                return Ok(SavedStatus::Stale(load_status(tx, s, Some(&device_id))?));
            }

            if current.version == 0 {
                tx.insert(table)
                    .values([InsertHealthDeviceStatus::new(
                        &device_id,
                        &next_device_name,
                        next_read,
                        next_write,
                        next_records,
                    )
                    .with_linked(next_linked)
                    .with_last_synced_at(nullable(next_synced))
                    .with_version(1u32)])
                    .execute()?;
            } else {
                tx.update(table)
                    .set(
                        UpdateHealthDeviceStatus::default()
                            .with_device_name(next_device_name)
                            .with_linked(next_linked)
                            .with_read_prefs(next_read)
                            .with_write_prefs(next_write)
                            .with_records_prefs(next_records)
                            .with_last_synced_at(set_nullable(next_synced))
                            .with_updated_at(now())
                            .with_version(current.version + 1),
                    )
                    .r#where(eq(table.device_id, &device_id))
                    .execute()?;
            }
            touch(tx, s, EntityType::HealthDevice, &device_id)?;
            Ok(SavedStatus::Current(load_status(tx, s, Some(&device_id))?))
        })
        .await;

    match saved {
        Ok(SavedStatus::Current(view)) => (no_store(), Json(view)).into_response(),
        Ok(SavedStatus::Stale(current)) => (
            StatusCode::CONFLICT,
            no_store(),
            Json(json!({
                "message": "Apple Health settings changed somewhere else. Reload and save again.",
                "current": current,
            })),
        )
            .into_response(),
        Err(error) => unavailable(error),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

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

    #[tokio::test]
    async fn health_status_defaults_unlinked_persists_records_prefs_and_checks_version() {
        let (db, path) = temp_db("health-status");

        // Fresh DB is unlinked with version 0 and all prefs false (including clinical records).
        let (status, initial) =
            read_body(read_status(State(db.clone()), Query(StatusQuery { device_id: None })).await)
                .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(initial["deviceId"], "primary");
        assert_eq!(initial["linked"], false);
        assert_eq!(initial["version"], 0);
        assert_eq!(initial["readPrefs"]["weight"], false);
        assert_eq!(initial["writePrefs"]["food"], false);
        assert_eq!(initial["recordsPrefs"]["allergies"], false);
        assert_eq!(initial["recordsPrefs"]["medications"], false);
        assert_eq!(initial["recordsPrefs"]["labResults"], false);
        assert_eq!(initial["recordsPrefs"]["conditions"], false);
        assert!(initial["lastSyncedAt"].is_null());
        assert_eq!(initial["devices"].as_array().unwrap().len(), 0);

        // Save initial link state with read/write/records preferences.
        let payload = json!({
            "deviceId": "iphone-16-pro",
            "deviceName": "Test iPhone",
            "linked": true,
            "readPrefs": { "weight": true, "workouts": true, "heartRate": true, "activeEnergy": true },
            "writePrefs": { "weight": true, "workouts": true, "food": true },
            "recordsPrefs": { "allergies": true, "medications": true, "labResults": true, "conditions": false },
            "lastSyncedAt": "2026-12-03T18:30:00Z",
            "version": 0
        });
        let (status, saved) = read_body(
            save_status(
                State(db.clone()),
                Json(serde_json::from_value(payload.clone()).unwrap()),
            )
            .await,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(saved["deviceId"], "iphone-16-pro");
        assert_eq!(saved["deviceName"], "Test iPhone");
        assert_eq!(saved["linked"], true);
        assert_eq!(saved["version"], 1);
        assert_eq!(saved["recordsPrefs"]["allergies"], true);
        assert_eq!(saved["recordsPrefs"]["medications"], true);
        assert_eq!(saved["recordsPrefs"]["labResults"], true);
        assert_eq!(saved["recordsPrefs"]["conditions"], false);
        assert_eq!(saved["lastSyncedAt"], "2026-12-03T18:30:00.000Z");
        assert_eq!(saved["devices"].as_array().unwrap().len(), 1);

        // Retry with same stale version (0) and identical fields succeeds idempotently.
        let (status, retry) = read_body(
            save_status(
                State(db.clone()),
                Json(serde_json::from_value(payload).unwrap()),
            )
            .await,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(retry["version"], 1);

        // Conflicting update with stale version returns 409 + current.
        let (status, conflict) = read_body(
            save_status(
                State(db.clone()),
                Json(
                    serde_json::from_value(json!({
                        "deviceId": "iphone-16-pro",
                        "linked": false,
                        "version": 0
                    }))
                    .unwrap(),
                ),
            )
            .await,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(conflict["current"]["version"], 1);
        assert_eq!(conflict["current"]["linked"], true);

        // Valid update with version 1 toggles recordsPrefs.conditions and clears lastSyncedAt.
        let (status, updated) = read_body(
            save_status(
                State(db.clone()),
                Json(
                    serde_json::from_value(json!({
                        "deviceId": "iphone-16-pro",
                        "recordsPrefs": { "allergies": true, "medications": true, "labResults": true, "conditions": true },
                        "lastSyncedAt": null,
                        "version": 1
                    }))
                    .unwrap(),
                ),
            )
            .await,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(updated["version"], 2);
        assert_eq!(updated["recordsPrefs"]["conditions"], true);
        assert!(updated["lastSyncedAt"].is_null());

        // GET without deviceId automatically selects the linked iPhone.
        let (status, fetched) =
            read_body(read_status(State(db.clone()), Query(StatusQuery { device_id: None })).await)
                .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(fetched["deviceId"], "iphone-16-pro");
        assert_eq!(fetched["version"], 2);

        drop(db);
        let _ = std::fs::remove_file(path);
    }
}
