//! Paired devices under `/v1/devices` (`auth` decides who is calling).
//!
//! Owner only:
//! - `POST /pairing-code`: a new code, valid for 10 minutes and one device. It replaces any
//!   earlier code. 409 `internalTokenRequired` while `COACH_INTERNAL_TOKEN` is unset.
//! - `DELETE /pairing-code`: cancels it.
//! - `GET /`: the devices and whether a code is open.
//! - `DELETE /{id}`: revokes a device. Its next request is refused.
//! - `POST /apple-health`: a key to paste into whatever sends Apple Health data. It can only
//!   add that data (`auth`). Also 409 while `COACH_INTERNAL_TOKEN` is unset.
//! - `POST /widget`: a key for a widget, which can only read what the widget shows. The ones made
//!   earlier that nothing ever used go away.
//!
//! Anyone holding a code: `POST /pair {code, name, platform}` answers with the device's token.
//! A device about itself: `GET /self`, and `DELETE /self` to unpair.
//!
//! Only SHA-256 hashes of codes and tokens are stored. A token is 256 random bits, so its hash
//! can't be reversed. A code is 50 bits and lives for 10 minutes, and five wrong tries lock it.

use axum::{
    Extension, Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::from_fn,
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use chacha20poly1305::aead::{OsRng, rand_core::RngCore};
use coach_core::devices::{
    Device, PAIRING_CODE_ALPHABET, PAIRING_CODE_INVALID, PAIRING_CODE_LEN, PairRequest, Paired,
    PairingCode as NewPairingCode, Platform, normalize_pairing_code,
};
use drizzle::core::{
    asc,
    expr::{eq, is_null},
};
use jiff::{SignedDuration, Timestamp};
use serde::Serialize;
use serde_json::json;

use crate::auth::{Access, Caller, owner_only};
use crate::clock;
use crate::foods::clean_text;
use crate::recipes::store::sha256_hex;
use crate::storage::{
    CoachDb, DbResult, InsertDeviceToken, InsertPairingCode, Schema, SelectDeviceToken,
    SelectPairingCode, StorageError, Tx, UpdateDeviceToken, UpdatePairingCode, set_nullable,
    time_text, vanished,
};
use crate::vault::random_token;

const CODE_LIFETIME: SignedDuration = SignedDuration::from_mins(10);
const MAX_ATTEMPTS: u32 = 5;
const TOKEN_BYTES: usize = 32;
/// What Settings calls the keys.
const HEALTH_KEY_NAME: &str = "Apple Health key";
const WIDGET_KEY_NAME: &str = "Widget";
/// `last_used_at` is kept to the minute, so most requests don't write.
const LAST_USED_STEP: SignedDuration = SignedDuration::from_mins(1);

#[derive(Clone)]
struct Devices {
    db: CoachDb,
    can_pair: bool,
}

pub fn routes(db: CoachDb, access: &Access) -> Router {
    let owner = Router::new()
        .route("/", get(list))
        .route("/pairing-code", post(create_code).delete(cancel_code))
        .route("/apple-health", post(create_health_key))
        .route("/widget", post(create_widget_key))
        .route("/{id}", delete(revoke))
        .route_layer(from_fn(owner_only));
    Router::new()
        .route("/pair", post(pair))
        .route("/self", get(own).delete(unpair))
        .merge(owner)
        .with_state(Devices {
            db,
            can_pair: access.has_internal_token(),
        })
}

// ---- Replies ----

fn no_store() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    headers
}

fn reply<T: Serialize>(status: StatusCode, body: T) -> Response {
    (status, no_store(), Json(body)).into_response()
}

fn problem(status: StatusCode, code: &str, message: &str) -> Response {
    reply(status, json!({ "code": code, "message": message }))
}

/// The error itself isn't logged: these queries handle hashes of secrets.
fn unavailable(_: StorageError) -> Response {
    eprintln!("Device storage unavailable.");
    problem(
        StatusCode::SERVICE_UNAVAILABLE,
        "unavailable",
        "Couldn't reach your devices. Try again.",
    )
}

fn unknown_device() -> Response {
    problem(StatusCode::NOT_FOUND, "notFound", "Unknown device.")
}

fn to_device(row: SelectDeviceToken) -> DbResult<Device> {
    Ok(Device {
        platform: Platform::parse(&row.platform).ok_or_else(|| vanished("the platform"))?,
        id: row.id,
        name: row.name,
        paired_at: row.paired_at,
        last_used_at: row.last_used_at,
    })
}

// ---- Tokens ----

/// The device this token belongs to: its id and what it is. Read from the database on every request.
pub(crate) async fn authenticate(
    db: &CoachDb,
    token: &str,
) -> Result<Option<(String, Platform)>, StorageError> {
    let hash = sha256_hex(token);
    let device = db
        .read(move |tx, s| {
            let row: Option<SelectDeviceToken> = tx
                .select(())
                .from(s.device_token)
                .r#where(eq(s.device_token.token_hash, hash))
                .get()?;
            Ok(row)
        })
        .await?;
    let Some(device) = device else {
        return Ok(None);
    };
    // A platform this server doesn't know gets no access, rather than a device's.
    let Some(platform) = Platform::parse(&device.platform) else {
        return Ok(None);
    };
    let now = clock::now();
    let recent = device
        .last_used_at
        .as_deref()
        .and_then(|at| at.parse::<Timestamp>().ok())
        .is_some_and(|at| at <= now && now.duration_since(at) < LAST_USED_STEP);
    if !recent {
        let (id, at) = (device.id.clone(), time_text(now));
        let updated = db
            .write(move |tx, s| {
                tx.update(s.device_token)
                    .set(UpdateDeviceToken::default().with_last_used_at(set_nullable(Some(at))))
                    .r#where(eq(s.device_token.id, id))
                    .execute()
            })
            .await?;
        // Revoked since the read above.
        if updated == 0 {
            return Ok(None);
        }
    }
    Ok(Some((device.id, platform)))
}

// ---- Pairing ----

/// Uniform over the alphabet: 32 symbols, five bits each.
fn new_code() -> String {
    let mut bytes = [0u8; PAIRING_CODE_LEN];
    OsRng.fill_bytes(&mut bytes);
    bytes
        .iter()
        .map(|byte| char::from(PAIRING_CODE_ALPHABET[usize::from(byte & 31)]))
        .collect()
}

fn pairing_off() -> Response {
    problem(
        StatusCode::CONFLICT,
        "internalTokenRequired",
        "Set the same COACH_INTERNAL_TOKEN for coach-server and the web app, then restart both to pair a device.",
    )
}

/// The owner is signed in here and copies the token over themselves, so there is no code.
async fn create_health_key(State(state): State<Devices>) -> Response {
    create_key(state, HEALTH_KEY_NAME, Platform::AppleHealth).await
}

async fn create_widget_key(State(state): State<Devices>) -> Response {
    create_key(state, WIDGET_KEY_NAME, Platform::Widget).await
}

async fn create_key(state: Devices, name: &str, platform: Platform) -> Response {
    if !state.can_pair {
        return pairing_off();
    }
    let token = random_token(TOKEN_BYTES);
    let device = InsertDevice {
        name: name.to_owned(),
        platform,
        token_hash: sha256_hex(&token),
    };
    let added = state
        .db
        .write(move |tx, s| {
            // A widget's key is made on each try to hand the script over, and only the last one
            // can have arrived.
            if platform == Platform::Widget {
                let keys = s.device_token;
                tx.delete(keys)
                    .r#where((
                        eq(keys.platform, platform.as_str()),
                        is_null(keys.last_used_at),
                    ))
                    .execute()?;
            }
            add_device(tx, s, clock::now(), device)
        })
        .await;
    match added {
        Ok(device) => reply(StatusCode::CREATED, Paired { token, device }),
        Err(error) => unavailable(error),
    }
}

async fn create_code(State(state): State<Devices>) -> Response {
    if !state.can_pair {
        return pairing_off();
    }
    let code = new_code();
    let hash = sha256_hex(&code);
    let created = clock::now();
    let expires_at = time_text(created + CODE_LIFETIME);
    let row_expires = expires_at.clone();
    let saved = state
        .db
        .write(move |tx, s| {
            clear_code(tx, s)?;
            tx.insert(s.pairing_code)
                .values([InsertPairingCode::new(hash, time_text(created), row_expires).with_id(1)])
                .execute()
        })
        .await;
    match saved {
        Ok(_) => reply(
            StatusCode::CREATED,
            NewPairingCode {
                code: format!("{}-{}", &code[..5], &code[5..]),
                expires_at,
            },
        ),
        Err(error) => unavailable(error),
    }
}

fn clear_code(tx: &Tx<'_>, s: Schema) -> DbResult<()> {
    tx.delete(s.pairing_code)
        .r#where(eq(s.pairing_code.id, 1))
        .execute()?;
    Ok(())
}

/// The code still open at `now`, if any.
fn open_code(tx: &Tx<'_>, s: Schema, now: Timestamp) -> DbResult<Option<SelectPairingCode>> {
    let row: Option<SelectPairingCode> = tx
        .select(())
        .from(s.pairing_code)
        .r#where(eq(s.pairing_code.id, 1))
        .get()?;
    Ok(row.filter(|row| {
        row.failed_attempts < MAX_ATTEMPTS && row.expires_at.as_str() > time_text(now).as_str()
    }))
}

async fn cancel_code(State(state): State<Devices>) -> Response {
    match state.db.write(clear_code).await {
        Ok(()) => (StatusCode::NO_CONTENT, no_store()).into_response(),
        Err(error) => unavailable(error),
    }
}

/// Uses up the open code when `code_hash` is its hash and adds the device, in one transaction,
/// so two devices can't share a code. A wrong code counts against the open one.
fn redeem(
    tx: &Tx<'_>,
    s: Schema,
    now: Timestamp,
    code_hash: &str,
    device: InsertDevice,
) -> DbResult<Option<Device>> {
    let Some(open) = open_code(tx, s, now)? else {
        return Ok(None);
    };
    if open.code_hash != code_hash {
        tx.update(s.pairing_code)
            .set(UpdatePairingCode::default().with_failed_attempts(open.failed_attempts + 1))
            .r#where(eq(s.pairing_code.id, 1))
            .execute()?;
        return Ok(None);
    }
    clear_code(tx, s)?;
    add_device(tx, s, now, device).map(Some)
}

fn add_device(tx: &Tx<'_>, s: Schema, now: Timestamp, device: InsertDevice) -> DbResult<Device> {
    let id = uuid::Uuid::new_v4().to_string();
    tx.insert(s.device_token)
        .values([InsertDeviceToken::new(
            &id,
            device.name,
            device.platform.as_str(),
            device.token_hash,
            time_text(now),
        )])
        .execute()?;
    let row: Option<SelectDeviceToken> = tx
        .select(())
        .from(s.device_token)
        .r#where(eq(s.device_token.id, &id))
        .get()?;
    row.map(to_device)
        .transpose()?
        .ok_or_else(|| vanished("the paired device"))
}

struct InsertDevice {
    name: String,
    platform: Platform,
    token_hash: String,
}

/// The same answer whether the code is wrong, used, expired, locked or was never created.
fn code_refused() -> Response {
    problem(
        StatusCode::FORBIDDEN,
        PAIRING_CODE_INVALID,
        "That code didn't work. Create a new one in Settings > Devices on the web app.",
    )
}

async fn pair(
    State(state): State<Devices>,
    input: Result<Json<PairRequest>, JsonRejection>,
) -> Response {
    // The rejection isn't repeated back: it can quote the body.
    let device = input.ok().filter(|Json(input)| !input.platform.has_key());
    let Some(Json(input)) = device else {
        return problem(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid",
            "Send code, name and platform (iphone, watch or windows).",
        );
    };
    let Ok(Some(name)) = clean_text(&input.name, 80) else {
        return problem(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid",
            "Name the device, up to 80 characters.",
        );
    };
    if !state.can_pair {
        return code_refused();
    }
    let Some(code) = normalize_pairing_code(&input.code) else {
        return code_refused();
    };
    let token = random_token(TOKEN_BYTES);
    let device = InsertDevice {
        name,
        platform: input.platform,
        token_hash: sha256_hex(&token),
    };
    let code_hash = sha256_hex(&code);
    let paired = state
        .db
        .write(move |tx, s| redeem(tx, s, clock::now(), &code_hash, device))
        .await;
    match paired {
        Ok(Some(device)) => reply(StatusCode::CREATED, Paired { token, device }),
        Ok(None) => code_refused(),
        Err(error) => unavailable(error),
    }
}

// ---- Settings > Devices ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OpenCode {
    expires_at: String,
    attempts_left: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DeviceList {
    devices: Vec<Device>,
    /// The open pairing code, without the code itself.
    pairing: Option<OpenCode>,
    /// Whether a code can be created (`COACH_INTERNAL_TOKEN` is set).
    can_pair: bool,
}

async fn list(State(state): State<Devices>) -> Response {
    let can_pair = state.can_pair;
    let found = state
        .db
        .read(move |tx, s| {
            let rows: Vec<SelectDeviceToken> = tx
                .select(())
                .from(s.device_token)
                .order_by((asc(s.device_token.paired_at), asc(s.device_token.id)))
                .all()?;
            Ok(DeviceList {
                devices: rows.into_iter().map(to_device).collect::<DbResult<_>>()?,
                pairing: open_code(tx, s, clock::now())?.map(|open| OpenCode {
                    attempts_left: MAX_ATTEMPTS - open.failed_attempts,
                    expires_at: open.expires_at,
                }),
                can_pair,
            })
        })
        .await;
    match found {
        Ok(list) => reply(StatusCode::OK, list),
        Err(error) => unavailable(error),
    }
}

async fn forget(state: Devices, id: String) -> Response {
    let removed = state
        .db
        .write(move |tx, s| {
            tx.delete(s.device_token)
                .r#where(eq(s.device_token.id, id))
                .execute()
        })
        .await;
    match removed {
        Ok(0) => unknown_device(),
        Ok(_) => (StatusCode::NO_CONTENT, no_store()).into_response(),
        Err(error) => unavailable(error),
    }
}

async fn revoke(State(state): State<Devices>, Path(id): Path<String>) -> Response {
    forget(state, id).await
}

// ---- The calling device ----

async fn own(State(state): State<Devices>, Extension(caller): Extension<Caller>) -> Response {
    let (Caller::Device(id) | Caller::Key(id)) = caller else {
        return unknown_device();
    };
    let found = state
        .db
        .read(move |tx, s| {
            let row: Option<SelectDeviceToken> = tx
                .select(())
                .from(s.device_token)
                .r#where(eq(s.device_token.id, id))
                .get()?;
            row.map(to_device).transpose()
        })
        .await;
    match found {
        Ok(Some(device)) => reply(StatusCode::OK, device),
        Ok(None) => unknown_device(),
        Err(error) => unavailable(error),
    }
}

async fn unpair(State(state): State<Devices>, Extension(caller): Extension<Caller>) -> Response {
    match caller {
        Caller::Device(id) => forget(state, id).await,
        Caller::Owner | Caller::Key(_) => unknown_device(),
    }
}

#[cfg(test)]
mod tests;
