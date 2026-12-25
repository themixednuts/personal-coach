//! One sync: send the outbox, pull the feed, and repeat while that freed more writes to send.
//!
//! Every step is committed before the next request, so stopping anywhere (offline, killed, the
//! future dropped) loses nothing: the next sync goes on from there.

use std::{
    collections::HashSet,
    sync::atomic::{AtomicBool, Ordering},
};

use coach_core::sync::{ChangePage, RESYNC_REQUIRED};
use serde_json::{Value, json};

use crate::{
    ClientError, CoachClient, Header, HttpRequest, HttpResponse, Method, MutationState, Server,
    TransportError, store::Pending,
};

const PAGE_LIMIT: usize = 200;
const MESSAGE_CHARS: usize = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncOutcome {
    /// Everything that could be sent was, and the mirror caught up.
    UpToDate,
    /// No answer from the server. Try again when connected.
    Offline,
    /// The server answered that it can't right now, or with something unexpected.
    ServerUnavailable,
    /// The token is no longer accepted: the device was revoked. The mirror and the outbox are
    /// kept; pair again to go on, or erase them.
    Unauthorized,
    /// `connect` or `pair` first.
    NotPaired,
    /// Another sync is in progress.
    AlreadyRunning,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyncReport {
    pub outcome: SyncOutcome,
    /// Writes the server accepted during this sync.
    pub sent: u32,
    /// Feed entries applied during this sync.
    pub pulled: u32,
    /// In the outbox now.
    pub waiting: u32,
    pub conflicts: u32,
    pub rejected: u32,
}

/// Why a sync ends early.
enum Stop {
    At(SyncOutcome),
    Failed(ClientError),
}

impl From<ClientError> for Stop {
    fn from(error: ClientError) -> Self {
        Self::Failed(error)
    }
}

#[derive(Default)]
struct Progress {
    sent: u32,
    pulled: u32,
    /// Writes the server failed on; not tried again in this sync.
    failed: HashSet<i64>,
}

/// Frees the client for the next sync, also when this one's future is dropped.
struct Running<'a>(&'a AtomicBool);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl CoachClient {
    pub async fn sync(&self) -> Result<SyncReport, ClientError> {
        let mut progress = Progress::default();
        if self.syncing.swap(true, Ordering::Acquire) {
            return self.report(SyncOutcome::AlreadyRunning, &progress);
        }
        let _running = Running(&self.syncing);
        let Some(server) = self.server() else {
            return self.report(SyncOutcome::NotPaired, &progress);
        };
        let outcome = match self.run(&server, &mut progress).await {
            Ok(()) => SyncOutcome::UpToDate,
            Err(Stop::At(outcome)) => outcome,
            Err(Stop::Failed(error)) => return Err(error),
        };
        self.report(outcome, &progress)
    }

    fn report(&self, outcome: SyncOutcome, progress: &Progress) -> Result<SyncReport, ClientError> {
        let pending = self.store.pending()?;
        let count = |state: MutationState| {
            let count = pending.iter().filter(|p| p.state == state).count();
            u32::try_from(count).unwrap_or(u32::MAX)
        };
        Ok(SyncReport {
            outcome,
            sent: progress.sent,
            pulled: progress.pulled,
            waiting: count(MutationState::Queued),
            conflicts: count(MutationState::Conflict),
            rejected: count(MutationState::Rejected),
        })
    }

    /// Tells the server where the owner is when the phone is in another time zone than last time.
    async fn tell_zone(&self, server: &Server) -> Result<(), Stop> {
        let Some(zone) = self.time_zone() else {
            return Ok(());
        };
        if self.store.state()?.told_zone.as_ref() == Some(&zone) {
            return Ok(());
        }
        let body = json!({ "zone": zone });
        let answer = self
            .request(server, Method::Put, "/v1/time-zone", Some(body), None)
            .await?;
        // One it doesn't know is not asked again.
        if matches!(answer.status, 200..=299 | 400 | 422) {
            self.store.told_zone(zone)?;
        }
        Ok(())
    }

    async fn run(&self, server: &Server, progress: &mut Progress) -> Result<(), Stop> {
        self.tell_zone(server).await?;
        loop {
            while let Some(next) = next_to_send(&self.store.pending()?, &progress.failed) {
                self.push(server, &next, progress).await?;
            }
            self.pull(server, progress).await?;
            // The pull settles accepted writes, which can free edits that waited for them.
            if next_to_send(&self.store.pending()?, &progress.failed).is_none() {
                return Ok(());
            }
        }
    }

    async fn request(
        &self,
        server: &Server,
        method: Method,
        path: &str,
        body: Option<Value>,
        waited: Option<&Pending>,
    ) -> Result<HttpResponse, Stop> {
        let mut headers = json_headers();
        // A write that waited belongs to the moment and the place it was made.
        let (zone, made_at) = match waited {
            Some(write) => (write.zone.clone(), Some(write.created_at.clone())),
            None => (self.time_zone(), None),
        };
        for (name, value) in [("x-coach-zone", zone), ("x-coach-made-at", made_at)] {
            headers.extend(value.map(|value| Header {
                name: name.to_owned(),
                value,
            }));
        }
        headers.push(Header {
            name: "authorization".to_owned(),
            value: format!("Bearer {}", server.token),
        });
        let answer = self
            .transport
            .send(HttpRequest {
                method,
                url: format!("{}{path}", server.origin),
                headers,
                body: body.map(|body| body.to_string().into_bytes()),
            })
            .await
            .map_err(|TransportError::Unreachable| Stop::At(SyncOutcome::Offline))?;
        match answer.status {
            401 => Err(Stop::At(SyncOutcome::Unauthorized)),
            // Busy, updating, or a proxy answering for a server that is down. A redirect is
            // never followed.
            300..=399 | 408 | 425 | 429 | 502..=504 => {
                Err(Stop::At(SyncOutcome::ServerUnavailable))
            }
            _ => Ok(answer),
        }
    }

    async fn push(
        &self,
        server: &Server,
        write: &Pending,
        progress: &mut Progress,
    ) -> Result<(), Stop> {
        self.store.note_attempt(write.seq)?;
        let answer = self
            .request(
                server,
                write.method,
                &write.path,
                write.wire_body(),
                Some(write),
            )
            .await?;
        let state = match answer.status {
            200..=299 => MutationState::Sent,
            // Already gone, perhaps by an earlier try whose answer was lost.
            404 if write.method == Method::Delete => MutationState::Sent,
            409 => MutationState::Conflict,
            400..=499 => MutationState::Rejected,
            // This one write breaks the server: keep it, and don't let it hold up the rest.
            _ => {
                progress.failed.insert(write.seq);
                return Ok(());
            }
        };
        let message = match state {
            MutationState::Sent => {
                progress.sent += 1;
                None
            }
            _ => message_of(&answer.body),
        };
        self.store.answered(write.seq, state, message)?;
        Ok(())
    }

    async fn pull(&self, server: &Server, progress: &mut Progress) -> Result<(), Stop> {
        let mut started_over = false;
        loop {
            let mut path = format!("/v1/sync/changes?limit={PAGE_LIMIT}");
            let state = self.store.state()?;
            if let Some(since) = state.since {
                path.push_str("&since=");
                path.push_str(&since);
            }
            let answer = self.request(server, Method::Get, &path, None, None).await?;
            match answer.status {
                200 => {}
                410 if !started_over
                    && code_of(&answer.body).as_deref() == Some(RESYNC_REQUIRED) =>
                {
                    self.store.start_over()?;
                    started_over = true;
                    continue;
                }
                _ => return Err(Stop::At(SyncOutcome::ServerUnavailable)),
            }
            let page: ChangePage = serde_json::from_slice(&answer.body)
                .ok()
                .filter(|page: &ChangePage| valid_cursor(&page.next))
                .ok_or(Stop::At(SyncOutcome::ServerUnavailable))?;
            let has_more = page.has_more;
            let count = u32::try_from(page.changes.len()).unwrap_or(u32::MAX);
            if !self.store.apply(page, state.generation)? {
                // Erased while this page was on its way.
                return Err(Stop::At(SyncOutcome::NotPaired));
            }
            progress.pulled += count;
            if !has_more {
                return Ok(());
            }
        }
    }
}

/// The oldest write that may go now. In a lane, a write waits while an earlier one is queued
/// (it failed just now) or in conflict, and one that moves the version waits until the last
/// such write is in the mirror, so it goes out with the right version.
fn next_to_send(pending: &[Pending], failed: &HashSet<i64>) -> Option<Pending> {
    let held = |write: &Pending| {
        write.target.lane.is_some()
            && pending
                .iter()
                .take_while(|earlier| earlier.seq < write.seq)
                .filter(|earlier| earlier.target.lane == write.target.lane)
                .any(|earlier| match earlier.state {
                    MutationState::Queued | MutationState::Conflict => true,
                    MutationState::Sent => {
                        earlier.target.moves_version && write.target.moves_version
                    }
                    MutationState::Rejected => false,
                })
    };
    pending
        .iter()
        .find(|write| {
            write.state == MutationState::Queued && !failed.contains(&write.seq) && !held(write)
        })
        .cloned()
}

pub(crate) fn json_headers() -> Vec<Header> {
    [
        ("accept", "application/json"),
        ("content-type", "application/json"),
    ]
    .into_iter()
    .map(|(name, value)| Header {
        name: name.to_owned(),
        value: value.to_owned(),
    })
    .collect()
}

/// It goes into a URL, so only what the server's cursors are made of.
fn valid_cursor(cursor: &str) -> bool {
    (1..=200).contains(&cursor.len())
        && cursor
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}

pub(crate) fn code_of(body: &[u8]) -> Option<String> {
    let body: Value = serde_json::from_slice(body).ok()?;
    Some(body["code"].as_str()?.to_owned())
}

/// The server's explanation: `message` in JSON, or the whole body when it is plain text.
fn message_of(body: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(body).ok()?.trim();
    let message = match serde_json::from_str::<Value>(text) {
        Ok(json) => json["message"].as_str()?.trim().to_owned(),
        Err(_) if text.starts_with('<') => return None,
        Err(_) => text.to_owned(),
    };
    (!message.is_empty()).then(|| message.chars().take(MESSAGE_CHARS).collect())
}
