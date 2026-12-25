//! What the owner said about their gear and about what they can do. Everything may be unknown,
//! and then the log teaches it.

use serde::{Deserialize, Serialize};

/// A weight in tenths of a pound, and how many of it there are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Piece {
    pub load: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u8>,
}

/// Empty and `None` both mean nobody said.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Facts {
    /// Lightest first, in tenths of a pound.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub dumbbells: Vec<i32>,
    /// Lightest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub kettlebells: Vec<Piece>,
    /// The least a bar can go up by: the lightest plate on both sides.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bar_step: Option<i32>,
    /// In a row. 0 is an answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pull_ups: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub push_ups: Option<u16>,
}

impl Facts {
    /// Whether two kettlebells of one weight are known to be there.
    pub fn has_kettlebell_pair(&self) -> bool {
        let mut bells = self.kettlebells.iter();
        bells.any(|bell| bell.count.is_some_and(|count| count >= 2))
    }
}
