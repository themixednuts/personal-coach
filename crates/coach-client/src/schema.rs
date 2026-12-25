//! The device's own database. `build.rs` turns this file into the migrations in `drizzle/`.
//! The device token is never stored here: the app keeps it in the Keychain.

use drizzle::sqlite::prelude::*;

/// The server's records as last synced, one row per entity in the change feed.
#[SQLiteTable(without_rowid)]
pub struct MirrorRecord {
    /// `coach_core::sync::EntityType`, or a type this app doesn't know yet.
    #[column(primary, check = "length(entity_type) BETWEEN 1 AND 64")]
    pub entity_type: String,
    #[column(primary, check = "length(entity_id) BETWEEN 1 AND 200")]
    pub entity_id: String,
    #[column(json, check = "json_valid(payload)")]
    pub payload: serde_json::Value,
    pub changed_at: String,
    /// The `SyncState::generation` that last saw it.
    pub generation: i64,
}

/// Writes made on this device that the mirror doesn't show yet, in order.
/// `queued`: not accepted yet. `sent`: accepted; the next complete pull brings the result and
/// removes the row. `conflict`: the server answered 409, for the owner to resolve. `rejected`:
/// the server refused it for good.
#[SQLiteTable]
pub struct PendingMutation {
    #[column(primary, autoincrement)]
    pub seq: i64,
    /// Sent as the body's `requestId` where the endpoint takes one, so a repeat is harmless.
    #[column(unique, check = "length(request_id) BETWEEN 8 AND 64")]
    pub request_id: String,
    #[column(check = "method IN ('POST', 'PUT', 'PATCH', 'DELETE')")]
    pub method: String,
    #[column(check = "length(path) BETWEEN 4 AND 600")]
    pub path: String,
    /// Without `version`, which is `base_version`. JSON `null` for a write with no body.
    #[column(json, check = "json_valid(body)")]
    pub body: serde_json::Value,
    /// The version the owner was looking at, for a versioned document.
    pub base_version: Option<u32>,
    #[column(
        default = "queued",
        check = "state IN ('queued', 'sent', 'conflict', 'rejected')"
    )]
    pub state: String,
    #[column(default = 0, check = "attempts >= 0")]
    pub attempts: u32,
    /// The server's own words for a conflict or a refusal.
    pub message: Option<String>,
    /// Sent along (`X-Coach-Made-At`), so a write that waited counts from when it was made.
    pub created_at: String,
    /// The time zone the phone was in then. Null when the app hadn't said.
    pub zone: Option<String>,
}

/// Where this device is in the server's change feed.
#[SQLiteTable(check(name = "sync_state_singleton", expr = "id = 1"))]
pub struct SyncState {
    #[column(primary)]
    pub id: i64,
    /// The feed's `next`, or null to read from the start.
    pub since: Option<String>,
    /// Goes up when the copy starts over or is erased. Rows an older generation left behind are
    /// removed once the new copy is complete, and a page asked for by one is not applied.
    #[column(default = 0)]
    pub generation: i64,
    /// When a pull last reached the end of the feed.
    pub synced_at: Option<String>,
    /// The time zone the server last heard this phone is in.
    pub told_zone: Option<String>,
}

#[derive(SQLiteSchema)]
pub struct Schema {
    pub mirror_record: MirrorRecord,
    pub pending_mutation: PendingMutation,
    pub sync_state: SyncState,
}
