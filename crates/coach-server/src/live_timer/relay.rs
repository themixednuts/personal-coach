//! What the coach needs of an app that shows a Live Activity on the phone. Coach has no iPhone app
//! of its own, so another one shows it, through its maker's server (a relay). Only the module of
//! that app (`pushward`) knows how it is asked, so it can be replaced by another.

use std::time::Duration;

use jiff::Timestamp;

/// One state of the lock screen. This is all the relay ever learns: which round is next, and since
/// when the clock runs. No weights, reps, health or food.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub title: String,
    pub line: Option<String>,
    /// What the clock counts up from. The phone does the counting.
    pub since: Timestamp,
    /// The suggested rest in seconds, which the clock passes and goes on.
    pub goal: Option<u16>,
    pub paused: bool,
    /// The address a tap opens.
    pub opens: String,
}

/// What a key may do, and how much of the month's updates is gone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Usage {
    pub used: i64,
    pub limit: Option<i64>,
    pub may_show: bool,
}

#[derive(Debug, PartialEq)]
pub enum Trouble {
    /// The key isn't taken any more.
    Refused,
    /// The month's updates are gone.
    UsedUp,
    /// It isn't on the lock screen any more.
    Gone,
    Failed {
        /// Without anything secret.
        why: String,
        /// It may have arrived all the same.
        maybe_sent: bool,
        wait: Option<Duration>,
    },
}

/// Each call waits for the answer, for `spawn_blocking`.
pub trait Relay: Send + Sync {
    /// Whether this looks like a key of this app, before it is sent anywhere.
    fn is_key(&self, text: &str) -> bool;
    fn usage(&self, key: &str) -> Result<Usage, Trouble>;
    /// Puts the first one on the lock screen. It ends by itself when nothing is sent for `silence`,
    /// as when this computer is turned off.
    fn start(&self, key: &str, card: &Card, silence: Duration) -> Result<(), Trouble>;
    /// Changes the one that is there.
    fn show(&self, key: &str, card: &Card) -> Result<(), Trouble>;
    /// Takes it off at once. One that is already gone counts.
    fn end(&self, key: &str) -> Result<(), Trouble>;
}
