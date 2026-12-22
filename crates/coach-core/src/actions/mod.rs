//! One action layer (owner, Dec 10): the action registry every client and agent uses, and the
//! deterministic "Tell the coach" grammar that turns text into proposals for those actions.

pub mod parse;
pub mod registry;
pub mod schema;

pub use parse::{ParseContext, ParseOutcome, Proposal, Status, parse};
pub use registry::{ActionSpec, Tier, export, export_pretty, registry, spec};

#[cfg(test)]
#[path = "parse_tests.rs"]
mod parse_tests;
