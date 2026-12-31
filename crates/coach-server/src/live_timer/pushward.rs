//! PushWard (<https://pushward.app/docs>): one activity named `coach-workout` with its timer
//! template, which counts up on the phone from `start_date` and turns orange past `goal`.

use std::time::Duration;

use serde_json::{Value, json};
use ureq::http::{Response, StatusCode};

use super::relay::{Card, Relay, Trouble, Usage};

/// Nothing is ever sent anywhere else.
const HOST: &str = "https://api.pushward.app";
/// A key can be limited to this one in the app.
const SLUG: &str = "coach-workout";
const TIMEOUT: Duration = Duration::from_secs(10);
const LONGEST_ANSWER: u64 = 64 * 1024;

pub struct PushWard {
    agent: ureq::Agent,
    host: String,
}

type Answer = Result<Response<ureq::Body>, ureq::Error>;

impl PushWard {
    pub fn new(stand_in: Option<String>) -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            .proxy(None)
            .max_redirects(0)
            .build();
        let stand_in = stand_in.filter(|url| url.starts_with("http://127.0.0.1:"));
        Self {
            agent: ureq::Agent::new_with_config(config),
            host: stand_in.unwrap_or_else(|| HOST.to_owned()),
        }
    }

    #[cfg(test)]
    pub fn host(&self) -> &str {
        &self.host
    }

    fn activity(&self) -> String {
        format!("{}/activities/{SLUG}", self.host)
    }
}

fn bearer(key: &str) -> String {
    format!("Bearer {key}")
}

/// The answer's body, or what went wrong. The answer itself is never repeated in a log.
fn read(answer: Answer) -> Result<Value, Trouble> {
    let mut answer = answer.map_err(|error| {
        let slow = matches!(error, ureq::Error::Timeout(_));
        let why = if slow {
            "it didn't answer in time"
        } else {
            "it couldn't be reached"
        };
        Trouble::Failed {
            why: why.to_owned(),
            maybe_sent: slow,
            wait: None,
        }
    })?;
    let status = answer.status();
    let wait = answer.headers().get("retry-after");
    let wait = wait.and_then(|value| value.to_str().ok()?.parse().ok());
    let body = answer.body_mut().with_config().limit(LONGEST_ANSWER);
    let body = body.read_to_string().unwrap_or_default();
    let body: Value = serde_json::from_str(&body).unwrap_or_default();
    match status {
        _ if status.is_success() => Ok(body),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(Trouble::Refused),
        StatusCode::NOT_FOUND => Err(Trouble::Gone),
        StatusCode::TOO_MANY_REQUESTS if body["code"] == "quota.exceeded" => Err(Trouble::UsedUp),
        _ => Err(Trouble::Failed {
            why: format!("it answered {}", status.as_u16()),
            maybe_sent: false,
            wait: wait.map(Duration::from_secs),
        }),
    }
}

/// Everything is in each, so one that got lost doesn't matter.
fn content(card: &Card) -> Value {
    json!({
        "state": "ongoing",
        "content": {
            "template": "timer",
            "direction": "up",
            "start_date": card.since.as_second(),
            "goal": card.goal,
            "paused": card.paused,
            "state": card.title,
            "subtitle": card.line,
            "icon": "dumbbell.fill",
            "tap_action": { "url": card.opens, "foreground": true },
        }
    })
}

impl Relay for PushWard {
    fn is_key(&self, text: &str) -> bool {
        text.strip_prefix("hlk_").is_some_and(|rest| {
            (16..=128).contains(&rest.len()) && rest.bytes().all(|b| b.is_ascii_alphanumeric())
        })
    }

    fn usage(&self, key: &str) -> Result<Usage, Trouble> {
        let me = self.agent.get(format!("{}/auth/me", self.host));
        let me = read(me.header("Authorization", bearer(key)).call())?;
        let own = &me["integration_key"];
        let slugs = own["activity_slugs"].as_array();
        let ours = slugs.is_none_or(|all| all.is_empty() || all.iter().any(|one| one == SLUG));
        Ok(Usage {
            used: me["live_activity_updates_used"].as_i64().unwrap_or(0),
            limit: me["live_activity_updates_limit"].as_i64(),
            may_show: ours
                && matches!(
                    own["permissions"]["activities"].as_str(),
                    None | Some("manage")
                ),
        })
    }

    fn start(&self, key: &str, card: &Card, silence: Duration) -> Result<(), Trouble> {
        let activity = json!({
            "slug": SLUG,
            "name": "Workout",
            "priority": 5,
            "stale_ttl": silence.as_secs(),
            // Nothing of it stays there or on the lock screen once it has ended.
            "dismissal_ttl": 0,
            "ended_ttl": 60,
        });
        let made = self
            .agent
            .post(format!("{}/activities", self.host))
            .header("Authorization", bearer(key))
            .header("Content-Type", "application/json")
            .send(activity.to_string());
        read(made)?;
        self.show(key, card)
    }

    fn show(&self, key: &str, card: &Card) -> Result<(), Trouble> {
        let sent = self
            .agent
            .patch(self.activity())
            .header("Authorization", bearer(key))
            .header("Content-Type", "application/merge-patch+json")
            .send(content(card).to_string());
        read(sent).map(drop)
    }

    fn end(&self, key: &str) -> Result<(), Trouble> {
        let gone = self.agent.delete(self.activity());
        match read(gone.header("Authorization", bearer(key)).call()) {
            Ok(_) | Err(Trouble::Gone) => Ok(()),
            Err(trouble) => Err(trouble),
        }
    }
}
