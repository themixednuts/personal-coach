//! The writes that may wait in the outbox, and what each one changes. Anything else is refused
//! when it is queued: budget writes are live only (`/v1/money/cash`, which waits on the server
//! for its details, is the exception), and so are device management, imports and media.

use coach_core::sync::{EntityType, SINGLETON_ID};
use serde_json::Value;

use crate::transport::Method;

/// What makes a repeat of the write harmless.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The body's `requestId`.
    Request,
    /// The body's `version`; a stale one is a conflict.
    Versioned,
    /// The write itself: doing it twice is the same as once.
    Absolute,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub kind: Kind,
    /// The entity it changes. `None` when the mirror won't show the result (cash expenses).
    pub entity_type: Option<EntityType>,
    /// `None` while only the server knows it: a new entity's id.
    pub entity_id: Option<String>,
    /// Writes in the same lane are sent in order, and a conflict holds the ones behind it.
    pub lane: Option<String>,
    /// The entity's `version` goes up when the server applies it.
    pub moves_version: bool,
}

/// Which id the write is about.
enum Id<'a> {
    Known(&'a str),
    Request,
    New,
}

/// `None` for a write that can't wait. `request_id` is the outbox row's.
pub fn target(method: Method, path: &str, body: &Value, request_id: &str) -> Option<Target> {
    use EntityType as E;
    use Kind::{Absolute, Request, Versioned};
    use Method::{Delete, Patch, Post, Put};

    let decoded: Vec<String> = path
        .strip_prefix("/v1/")?
        .split('/')
        .map(decode)
        .collect::<Option<_>>()?;
    let segments: Vec<&str> = decoded.iter().map(String::as_str).collect();
    let one = Id::Known(SINGLETON_ID);
    let (kind, entity, id) = match (method, segments.as_slice()) {
        (Put, ["fitness", "plan"]) => (Versioned, E::TrainingPlan, one),
        (Post, ["fitness", "plan", "sets"]) => (Request, E::TrainingSet, Id::Request),
        (Put, ["fitness", "plan", "sets", id]) => (Versioned, E::TrainingSet, Id::Known(id)),
        (Delete, ["fitness", "plan", "sets", id])
        | (Post, ["fitness", "plan", "sets", id, "restore"]) => {
            (Absolute, E::TrainingSet, Id::Known(id))
        }
        (Post, ["fitness", "plan", "sessions"]) => (Request, E::WorkoutSession, Id::New),
        (Patch, ["fitness", "plan", "sessions", id]) => {
            (Versioned, E::WorkoutSession, Id::Known(id))
        }
        (Delete, ["fitness", "plan", "sessions", id])
        | (
            Post,
            [
                "fitness",
                "plan",
                "sessions",
                id,
                "finish" | "reopen" | "restore",
            ],
        ) => (Absolute, E::WorkoutSession, Id::Known(id)),
        (Put, ["goals"]) => (Versioned, E::PersonalGoal, one),
        (Put, ["preferences"]) => (Versioned, E::AppPreferences, one),
        (Put, ["health", "status"]) => (
            Versioned,
            E::HealthDevice,
            Id::Known(body["deviceId"].as_str().unwrap_or("primary").trim()),
        ),
        (Post, ["nutrition", "diary", _]) => (Request, E::FoodLog, Id::Request),
        (Post, ["cooking", "recipes", _, "complete"]) => (Request, E::FoodLog, Id::New),
        // Its receipt may be all the phone has; a second undo changes nothing.
        (Post, ["cooking", "cooks", _, "undo"]) => (Absolute, E::FoodLog, Id::New),
        // Which batches they touch only the server knows.
        (Post, ["pantry"] | ["pantry", "lines"] | ["pantry", "events", _, "undo"]) => {
            (Request, E::PantryItem, Id::New)
        }
        (Patch, ["pantry", id]) => (Versioned, E::PantryItem, Id::Known(id)),
        (Post, ["pantry", id, "consume" | "price" | "check" | "eat"]) => {
            (Request, E::PantryItem, Id::Known(id))
        }
        (Post, ["cooking", "cooks", _, "leftovers"]) => (Request, E::PantryItem, Id::New),
        (Post, ["shopping"]) => (Request, E::ShoppingItem, Id::New),
        (Patch, ["shopping", id]) => (Versioned, E::ShoppingItem, Id::Known(id)),
        (Delete, ["shopping", id]) | (Post, ["shopping", id, "restore" | "tick" | "untick"]) => {
            (Absolute, E::ShoppingItem, Id::Known(id))
        }
        (Delete, ["pantry", id]) | (Post, ["pantry", id, "restore"]) => {
            (Absolute, E::PantryItem, Id::Known(id))
        }
        (Post, ["recipes", _, "variations"]) => (Request, E::Recipe, Id::New),
        (Patch, ["recipes", id]) => (Versioned, E::Recipe, Id::Known(id)),
        (Delete, ["recipes", id]) | (Post, ["recipes", id, "restore"]) => {
            (Absolute, E::Recipe, Id::Known(id))
        }
        (Post, ["career"]) => (Request, E::CareerLead, Id::New),
        (Patch, ["career", id]) => (Versioned, E::CareerLead, Id::Known(id)),
        (Post, ["career", id, "log"]) => (Request, E::CareerLead, Id::Known(id)),
        (Delete, ["career", id]) | (Post, ["career", id, "restore"]) => {
            (Absolute, E::CareerLead, Id::Known(id))
        }
        (Post, ["body", "weight"]) => (Request, E::BodyWeight, Id::New),
        (Delete, ["body", "weight", id]) | (Post, ["body", "weight", id, "restore"]) => {
            (Absolute, E::BodyWeight, Id::Known(id))
        }
        (Put | Delete, ["schedule", "blocks", id, "done"]) => {
            (Absolute, E::ScheduleDone, Id::Known(id))
        }
        (Post, ["money", "cash"]) => {
            return Some(Target {
                kind: Request,
                entity_type: None,
                entity_id: None,
                lane: None,
                moves_version: false,
            });
        }
        _ => return None,
    };
    let entity_id = match id {
        Id::Known(id) => Some(id.to_owned()),
        Id::Request => Some(request_id.to_owned()),
        Id::New => None,
    };
    let lane = match (entity, body["workoutSessionId"].as_str()) {
        // A workout's sets have to arrive before it is finished.
        (E::TrainingSet, Some(session)) => Some(lane(E::WorkoutSession, session)),
        _ => entity_id.as_deref().map(|id| lane(entity, id)),
    };
    Some(Target {
        kind,
        entity_type: Some(entity),
        entity_id,
        lane,
        moves_version: kind == Versioned
            || matches!(
                segments.last(),
                Some(&("consume" | "eat" | "finish" | "reopen" | "tick" | "untick"))
            ),
    })
}

fn lane(entity: EntityType, id: &str) -> String {
    format!("{}/{id}", entity.as_str())
}

/// One path segment without its percent-encoding. `None` for anything that isn't a plain,
/// complete segment, so a path always means what it was matched as.
fn decode(segment: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(segment.len());
    let mut rest = segment.bytes();
    while let Some(byte) = rest.next() {
        bytes.push(match byte {
            b'%' => {
                let digit = |byte: Option<u8>| char::from(byte?).to_digit(16);
                let (high, low) = (digit(rest.next())?, digit(rest.next())?);
                u8::try_from(high * 16 + low).ok()?
            }
            byte if byte.is_ascii_alphanumeric() || b"-._~:@!$&'()*+,;=".contains(&byte) => byte,
            _ => return None,
        });
    }
    let text = String::from_utf8(bytes).ok()?;
    let usable = !text.is_empty()
        && text != "."
        && text != ".."
        && !text.contains(['/', '\\'])
        && !text.chars().any(char::is_control);
    usable.then_some(text)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn find(method: Method, path: &str, body: Value) -> Option<Target> {
        target(method, path, &body, "request-1")
    }

    #[test]
    fn a_write_knows_its_entity_and_lane() {
        let edit = find(Method::Patch, "/v1/pantry/abc", json!({})).unwrap();
        assert_eq!(edit.kind, Kind::Versioned);
        assert_eq!(edit.entity_type, Some(EntityType::PantryItem));
        assert_eq!(edit.lane.as_deref(), Some("pantryItem/abc"));

        let set = find(
            Method::Post,
            "/v1/fitness/plan/sets",
            json!({ "workoutSessionId": "w" }),
        )
        .unwrap();
        assert_eq!(set.entity_id.as_deref(), Some("request-1"));
        assert_eq!(set.lane.as_deref(), Some("workoutSession/w"));
        assert!(!set.moves_version);

        let new = find(Method::Post, "/v1/career", json!({})).unwrap();
        assert_eq!((new.entity_id, new.lane), (None, None));

        for (path, kind, entity, id) in [
            ("pantry/lines", Kind::Request, EntityType::PantryItem, None),
            (
                "pantry/events/12/undo",
                Kind::Request,
                EntityType::PantryItem,
                None,
            ),
            (
                "pantry/a/eat",
                Kind::Request,
                EntityType::PantryItem,
                Some("a"),
            ),
            (
                "cooking/cooks/c/undo",
                Kind::Absolute,
                EntityType::FoodLog,
                None,
            ),
            (
                "cooking/cooks/c/leftovers",
                Kind::Request,
                EntityType::PantryItem,
                None,
            ),
            ("shopping", Kind::Request, EntityType::ShoppingItem, None),
            (
                "shopping/s/tick",
                Kind::Absolute,
                EntityType::ShoppingItem,
                Some("s"),
            ),
        ] {
            let found = find(Method::Post, &format!("/v1/{path}"), json!({})).unwrap();
            assert_eq!(
                (found.kind, found.entity_type, found.entity_id.as_deref()),
                (kind, Some(entity), id),
                "{path}"
            );
        }

        let done = find(
            Method::Put,
            "/v1/schedule/blocks/fitness%3A2026-12-22:workout/done",
            Value::Null,
        )
        .unwrap();
        assert_eq!(
            done.entity_id.as_deref(),
            Some("fitness:2026-12-22:workout")
        );
    }

    #[test]
    fn budget_and_device_writes_never_wait() {
        assert!(find(Method::Post, "/v1/money/cash", json!({})).is_some());
        for (method, path) in [
            (Method::Post, "/v1/money/budget/months/2026-12/assignments"),
            (Method::Put, "/v1/money/connection"),
            (Method::Delete, "/v1/money/outbox/1"),
            (Method::Post, "/v1/devices/pairing-code"),
            (Method::Delete, "/v1/devices/abc"),
            (Method::Get, "/v1/goals"),
            (Method::Put, "/v1/goals?x=1"),
            (Method::Put, "/v1/goals#x"),
            (Method::Patch, "/v1/pantry/.."),
            (Method::Patch, "/v1/pantry/%2e%2e"),
            (Method::Patch, "/v1/pantry/a%2Fb"),
            (Method::Patch, "/v1/pantry/a%2"),
            (Method::Patch, "/v1/pantry/"),
            (Method::Patch, "https://elsewhere.example/v1/pantry/a"),
        ] {
            assert_eq!(find(method, path, json!({})), None, "{path}");
        }
    }
}
