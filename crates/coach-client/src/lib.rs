//! Personal Coach on a device that isn't always online: a copy of the owner's records, an
//! outbox for writes, and the sync between them and coach-server.
//!
//! - **Mirror.** `records` and `record` read the server's records as last synced
//!   (`coach_core::sync`). They work offline and never include budget data.
//! - **Outbox.** `enqueue` stores a write and returns at once. The mirror keeps showing what the
//!   server has; `mutations` lists what is still waiting, for the app to show as such.
//! - **Sync.** `sync` sends the outbox in order, then pulls the change feed. Each write keeps
//!   its request id, so sending it again after a lost answer is safe. A 409 becomes a stored
//!   `Conflict` that only the owner resolves; nothing is overwritten or dropped silently.
//! - **Credentials.** The app stores the device token in the Keychain and passes it to
//!   `connect`. It is held in memory only, and errors, `Debug` output and the database never
//!   contain it.
//!
//! Every public type is owned data, and JSON crosses as text, so UniFFI can expose the API.

mod routes;
mod schema;
mod store;
mod sync;
mod transport;

use std::{
    fmt,
    path::Path,
    sync::{Arc, Mutex, PoisonError, atomic::AtomicBool},
};

use coach_core::{
    devices::{Device, PAIRING_CODE_INVALID, PairRequest, Paired, Platform},
    sync::EntityType,
};
use serde_json::Value;

use routes::Kind;
use store::Store;
pub use sync::{SyncOutcome, SyncReport};
pub use transport::{Header, HttpRequest, HttpResponse, HttpTransport, Method, TransportError};

/// None of these carries a record, a token or a server's raw answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientError {
    /// The device's database failed.
    Storage,
    /// The server address isn't `https://host` (or `http://` on this machine).
    InvalidServer,
    /// The body isn't a JSON object, or lacks what its endpoint needs (`version`).
    InvalidBody,
    /// This write can't wait offline. Send it while connected.
    NotQueueable,
    /// The request id was already used for a different write.
    RequestIdReused,
    /// The pairing code is wrong, used or expired.
    PairingCodeInvalid,
    /// No answer from the server.
    Unreachable,
    /// The server answered something unexpected.
    UnexpectedAnswer,
    /// No such waiting write, or it isn't in a state that allows this.
    UnknownMutation,
    /// Nothing newer to build on: the server's record hasn't arrived yet, or the write has no
    /// version to move. Sync first, or keep the server's.
    CannotKeepMine,
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Storage => "This device's data couldn't be read or saved.",
            Self::InvalidServer => "Enter the server's https:// address.",
            Self::InvalidBody => "This change is incomplete.",
            Self::NotQueueable => "Connect to the server to do this.",
            Self::RequestIdReused => "This was already saved with different details.",
            Self::PairingCodeInvalid => "That code didn't work. Create a new one in Settings.",
            Self::Unreachable => "The server couldn't be reached.",
            Self::UnexpectedAnswer => "The server gave an unexpected answer.",
            Self::UnknownMutation => "This change is no longer waiting.",
            Self::CannotKeepMine => "Sync first, or keep the server's version.",
        })
    }
}

impl std::error::Error for ClientError {}

/// One mirrored entity.
#[derive(Clone, PartialEq)]
pub struct Record {
    pub entity_type: EntityType,
    pub entity_id: String,
    /// The record's JSON, as the entity's own endpoint returns it (`EntityType`).
    pub json: String,
    /// For an editable document: what an edit of it is based on.
    pub version: Option<u32>,
    pub changed_at: String,
}

impl fmt::Debug for Record {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Record")
            .field("entity_type", &self.entity_type)
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

/// A write to queue, exactly as the endpoint takes it.
#[derive(Clone, PartialEq, Eq)]
pub struct NewMutation {
    pub method: Method,
    /// `/v1/...`, percent-encoded.
    pub path: String,
    /// `requestId` may be left out; a new one is added where the endpoint takes one.
    pub body_json: Option<String>,
}

impl fmt::Debug for NewMutation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NewMutation")
            .field("method", &self.method)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MutationState {
    /// Not accepted by the server yet.
    Queued,
    /// Accepted; the mirror shows it after the next complete pull.
    Sent,
    /// The server has something else. See `CoachClient::conflicts`.
    Conflict,
    /// Refused for good (`message` says why). Discard it, or enter it again.
    Rejected,
}

impl MutationState {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Sent => "sent",
            Self::Conflict => "conflict",
            Self::Rejected => "rejected",
        }
    }

    pub(crate) fn parse(value: &str) -> Option<Self> {
        [Self::Queued, Self::Sent, Self::Conflict, Self::Rejected]
            .into_iter()
            .find(|state| state.as_str() == value)
    }
}

/// A write that is waiting, in conflict or refused.
#[derive(Clone, PartialEq, Eq)]
pub struct Mutation {
    pub request_id: String,
    pub method: Method,
    pub path: String,
    /// Without `version`, which is `base_version`.
    pub body_json: Option<String>,
    pub base_version: Option<u32>,
    pub entity_type: Option<EntityType>,
    /// `None` for a new entity whose id the server will choose.
    pub entity_id: Option<String>,
    pub state: MutationState,
    pub attempts: u32,
    /// The server's words for a conflict or refusal.
    pub message: Option<String>,
    pub created_at: String,
}

impl fmt::Debug for Mutation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Mutation")
            .field("method", &self.method)
            .field("entity_type", &self.entity_type)
            .field("state", &self.state)
            .field("base_version", &self.base_version)
            .field("attempts", &self.attempts)
            .finish_non_exhaustive()
    }
}

/// Both sides of a conflict, for the owner to compare.
#[derive(Clone, Debug, PartialEq)]
pub struct Conflict {
    pub mine: Mutation,
    /// The server's record. `None` when it hasn't been pulled yet, was deleted, or the write
    /// was for a new entity.
    pub server: Option<Record>,
    pub can_keep_mine: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// Apply this device's edit on top of the server's current version.
    KeepMine,
    /// Drop this device's edit.
    KeepServer,
}

/// A finished pairing. Put `token` in the Keychain; it can't be asked for again.
#[derive(Clone, PartialEq, Eq)]
pub struct Pairing {
    pub token: String,
    pub device: Device,
}

impl fmt::Debug for Pairing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pairing")
            .field("device", &self.device)
            .finish_non_exhaustive()
    }
}

#[derive(Clone)]
struct Server {
    /// `https://host[:port]`, without a trailing slash.
    origin: String,
    token: String,
}

pub struct CoachClient {
    store: Store,
    transport: Arc<dyn HttpTransport>,
    server: Mutex<Option<Server>>,
    zone: Mutex<Option<String>>,
    syncing: AtomicBool,
}

impl fmt::Debug for CoachClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CoachClient").finish_non_exhaustive()
    }
}

impl CoachClient {
    /// Opens (or creates) the device's database.
    pub fn open(path: String, transport: Arc<dyn HttpTransport>) -> Result<Arc<Self>, ClientError> {
        Ok(Arc::new(Self {
            store: Store::open(Path::new(&path))?,
            transport,
            server: Mutex::new(None),
            zone: Mutex::new(None),
            syncing: AtomicBool::new(false),
        }))
    }

    // ---- Connection ----

    /// Exchanges a code from Settings > Devices for this device's token, and connects.
    pub async fn pair(
        &self,
        server_url: String,
        code: String,
        name: String,
        platform: Platform,
    ) -> Result<Pairing, ClientError> {
        let origin = origin(&server_url)?;
        let request = PairRequest {
            code,
            name,
            platform,
        };
        let answer = self
            .transport
            .send(HttpRequest {
                method: Method::Post,
                url: format!("{origin}/v1/devices/pair"),
                headers: sync::json_headers(),
                body: Some(serde_json::to_vec(&request).map_err(|_| ClientError::InvalidBody)?),
            })
            .await
            .map_err(|TransportError::Unreachable| ClientError::Unreachable)?;
        match answer.status {
            201 => {
                let Paired { token, device } = serde_json::from_slice(&answer.body)
                    .map_err(|_| ClientError::UnexpectedAnswer)?;
                self.set_server(Some(Server {
                    origin,
                    token: token.clone(),
                }));
                Ok(Pairing { token, device })
            }
            403 if sync::code_of(&answer.body).as_deref() == Some(PAIRING_CODE_INVALID) => {
                Err(ClientError::PairingCodeInvalid)
            }
            422 => Err(ClientError::InvalidBody),
            502..=504 => Err(ClientError::Unreachable),
            _ => Err(ClientError::UnexpectedAnswer),
        }
    }

    /// Uses a token from an earlier pairing (from the Keychain, at launch).
    pub fn connect(&self, server_url: String, token: String) -> Result<(), ClientError> {
        let origin = origin(&server_url)?;
        self.set_server(Some(Server { origin, token }));
        Ok(())
    }

    /// Forgets the token. The mirror and the outbox stay.
    pub fn disconnect(&self) {
        self.set_server(None);
    }

    /// Deletes every record and every waiting write from this device, and disconnects.
    pub fn erase(&self) -> Result<(), ClientError> {
        self.disconnect();
        self.store.erase()
    }

    fn set_server(&self, server: Option<Server>) {
        *self.server.lock().unwrap_or_else(PoisonError::into_inner) = server;
    }

    fn server(&self) -> Option<Server> {
        self.server
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    // ---- Time zone ----

    /// The phone's time zone (IANA). Call it at launch and when the phone's changes: writes keep
    /// the one they were made in, and the next sync tells the server where the owner is.
    pub fn set_time_zone(&self, zone: String) {
        *self.zone.lock().unwrap_or_else(PoisonError::into_inner) = Some(zone);
    }

    fn time_zone(&self) -> Option<String> {
        self.zone
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    // ---- Mirror ----

    pub fn records(&self, entity: EntityType) -> Result<Vec<Record>, ClientError> {
        self.store.records(entity)
    }

    pub fn record(
        &self,
        entity: EntityType,
        entity_id: String,
    ) -> Result<Option<Record>, ClientError> {
        self.store.record(entity, &entity_id)
    }

    /// When the mirror last caught up with the server, or `None` if it never has.
    pub fn synced_at(&self) -> Result<Option<String>, ClientError> {
        Ok(self.store.state()?.synced_at)
    }

    // ---- Outbox ----

    /// Stores a write to send at the next sync. Queuing the same one twice (same `requestId`)
    /// keeps one.
    pub fn enqueue(&self, mutation: NewMutation) -> Result<Mutation, ClientError> {
        let mut body = match &mutation.body_json {
            None => Value::Null,
            Some(text) => serde_json::from_str::<Value>(text)
                .ok()
                .filter(Value::is_object)
                .ok_or(ClientError::InvalidBody)?,
        };
        let new_id = uuid::Uuid::new_v4().to_string();
        let kind = routes::target(mutation.method, &mutation.path, &body, &new_id)
            .ok_or(ClientError::NotQueueable)?
            .kind;
        let mut request_id = new_id;
        let mut base_version = None;
        match (kind, body.as_object_mut()) {
            (Kind::Request, Some(fields)) => match fields.get("requestId") {
                None => {
                    fields.insert("requestId".to_owned(), request_id.clone().into());
                }
                Some(id) => {
                    request_id = id
                        .as_str()
                        .filter(|id| (8..=64).contains(&id.len()))
                        .ok_or(ClientError::InvalidBody)?
                        .to_owned();
                }
            },
            (Kind::Versioned, Some(fields)) => {
                let version = fields.remove("version").and_then(|v| v.as_u64());
                base_version = Some(
                    version
                        .and_then(|version| version.try_into().ok())
                        .ok_or(ClientError::InvalidBody)?,
                );
            }
            (Kind::Absolute, None) => {}
            _ => return Err(ClientError::InvalidBody),
        }
        self.store
            .enqueue(
                &request_id,
                mutation.method,
                &mutation.path,
                body,
                base_version,
                self.time_zone(),
            )?
            .map(|pending| pending.view())
            .ok_or(ClientError::RequestIdReused)
    }

    /// Every write the mirror doesn't show yet, oldest first.
    pub fn mutations(&self) -> Result<Vec<Mutation>, ClientError> {
        Ok(self
            .store
            .pending()?
            .iter()
            .map(|pending| pending.view())
            .collect())
    }

    /// Drops a write that is waiting or was refused. One that was already sent may still have
    /// reached the server; the next sync shows what it has.
    pub fn discard(&self, request_id: String) -> Result<(), ClientError> {
        if self.store.discard(&request_id)? {
            Ok(())
        } else {
            Err(ClientError::UnknownMutation)
        }
    }

    // ---- Conflicts ----

    pub fn conflicts(&self) -> Result<Vec<Conflict>, ClientError> {
        self.store
            .pending()?
            .iter()
            .filter(|pending| pending.state == MutationState::Conflict)
            .map(|pending| {
                let server = match (pending.target.entity_type, &pending.target.entity_id) {
                    (Some(entity), Some(id)) => self.store.record(entity, id)?,
                    _ => None,
                }
                // Still the version the edit was based on: the pull hasn't caught up.
                .filter(|record| {
                    pending.base_version.is_none() || record.version != pending.base_version
                });
                Ok(Conflict {
                    can_keep_mine: pending.target.kind == Kind::Versioned
                        && server
                            .as_ref()
                            .is_some_and(|record| record.version.is_some()),
                    mine: pending.view(),
                    server,
                })
            })
            .collect()
    }

    /// Settles one conflict. `KeepMine` is sent at the next sync, and is a conflict again if the
    /// server's record changed once more.
    pub fn resolve(&self, request_id: String, resolution: Resolution) -> Result<(), ClientError> {
        let conflict = self
            .conflicts()?
            .into_iter()
            .find(|conflict| conflict.mine.request_id == request_id)
            .ok_or(ClientError::UnknownMutation)?;
        let done = match resolution {
            Resolution::KeepServer => self.store.discard(&request_id)?,
            Resolution::KeepMine => {
                let version = conflict
                    .server
                    .filter(|_| conflict.can_keep_mine)
                    .and_then(|record| record.version)
                    .ok_or(ClientError::CannotKeepMine)?;
                let new_id = uuid::Uuid::new_v4().to_string();
                self.store.requeue(&request_id, &new_id, version)?
            }
        };
        done.then_some(()).ok_or(ClientError::UnknownMutation)
    }
}

/// The server's origin from what the QR code or the owner gave. The token travels in every
/// request, so plain `http` is only for this machine.
fn origin(url: &str) -> Result<String, ClientError> {
    let url = url.trim();
    let url = url.strip_suffix('/').unwrap_or(url);
    let (host, local_only) = if let Some(host) = url.strip_prefix("https://") {
        (host, false)
    } else if let Some(host) = url.strip_prefix("http://") {
        (host, true)
    } else {
        return Err(ClientError::InvalidServer);
    };
    let (name, port) = host.split_once(':').unwrap_or((host, "443"));
    let valid = !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
        && port.parse::<u16>().is_ok_and(|port| port > 0)
        && (!local_only || name == "127.0.0.1" || name == "localhost");
    if valid {
        Ok(url.to_owned())
    } else {
        Err(ClientError::InvalidServer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_only_goes_to_https_or_this_machine() {
        for good in [
            "https://coach.tail1234.ts.net",
            " https://coach.tail1234.ts.net/ ",
            "https://coach.example:8443",
            "http://127.0.0.1:4330",
            "http://localhost:4330",
        ] {
            assert!(origin(good).is_ok(), "{good}");
        }
        for bad in [
            "http://coach.tail1234.ts.net",
            "http://127.0.0.1.evil.example",
            "http://127.0.0.1:80@evil.example",
            "https://user:pass@coach.example",
            "https://coach.example/path",
            "https://coach.example?x",
            "https://",
            "ftp://coach.example",
            "coach.example",
        ] {
            assert_eq!(origin(bad), Err(ClientError::InvalidServer), "{bad}");
        }
    }
}
