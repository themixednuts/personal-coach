//! Which revision a queued change is sent with (owner, Dec 22: finding 12; ynab-rs
//! docs/budget-api.md, "Chaining queued writes").
//!
//! A change is prepared against a revision, and ynab-rs refuses it once anything else has
//! changed. It may follow the owner's own earlier queued changes, and only those: every step from
//! the revision it was prepared against to the one it is sent with must be one of our receipts.
//! Every write ynab-rs accepts commits exactly one budget revision and names it, so a receipt for
//! 9 proves that 8 to 9 was that change and nothing else. A missing step is a change the owner
//! hasn't seen, such as a bank sync, even when a later receipt is ours. The change is then sent
//! as it was prepared, and ynab-rs's refusal puts it on the review list. If something lands after
//! the last receipt, ynab-rs refuses it just the same.
//!
//! The proof says what changed, not what the change means, so `follows` also decides which
//! operations may do this. A transaction, transfer or bill has a revision of its own, and only
//! that record's receipts say anything about it (`behind_record`).

use std::collections::HashMap;

use serde_json::{Value, json};

use super::{client::Method, proxy};
use crate::storage::SelectBudgetOutbox as Row;

/// The revision and body to send instead of the ones the change was prepared with.
#[derive(Debug, PartialEq)]
pub(super) struct Repointed {
    pub if_match: String,
    /// When it differs from what was prepared.
    pub body: Option<Value>,
}

enum Follows {
    /// Any of our own changes to the budget.
    Budget,
    /// Our own changes, unless one of them is to the same thing: this one replaces its whole
    /// state, so it would put back what that one changed.
    Others,
    /// Only these earlier changes to the same record.
    Record(&'static [&'static str]),
    /// Nothing: the owner confirmed it against figures or a list that have since moved, or it
    /// would put back what an earlier edit changed.
    Nothing,
}

fn follows(operation: &str, body: &Value) -> Follows {
    match operation {
        // The purpose: money goes where the owner said, by the amount they said.
        "assignMoney" | "moveMoney" => Follows::Budget,
        // New things can't overwrite anything.
        "createAccount" | "createCategoryGroup" | "createCategory" | "addScheduledTransaction" => {
            Follows::Budget
        }
        // Closing or hiding is decided on what is left in it.
        "updateAccount" if body["status"] == "active" => Follows::Others,
        "updateCategoryGroup" | "updateCategory" if body["hidden"] == false => Follows::Others,
        "renamePayee" | "setPayeeAutoCategorize" => Follows::Others,
        "setTarget" | "snoozeTarget" | "endTarget" => Follows::Others,
        // Details and approval are separate parts of a transaction.
        "editTransaction" => Follows::Record(&["reviewTransaction"]),
        "reviewTransaction" => Follows::Record(&["editTransaction"]),
        // Gone is gone, whatever our own edits did to it first.
        "removeTransfer" => Follows::Record(&["editTransfer"]),
        "endScheduledTransaction" => Follows::Record(&[
            "editScheduledTransaction",
            "skipScheduledOccurrence",
            "enterScheduledOccurrence",
        ]),
        // reconcileAccount, the four answers about a bank item, autoAssign, mergePayees,
        // deletePayee, closing and hiding, and a second edit of one transfer or bill.
        _ => Follows::Nothing,
    }
}

/// The revision in `"rev-<n>"`; anything after a dot is a read's own tag.
pub(super) fn revision_of(tag: &str) -> Option<i64> {
    let tag = tag.strip_prefix("W/").unwrap_or(tag);
    let tag = tag.strip_prefix("\"rev-")?.strip_suffix('"')?;
    tag.split('.').next()?.parse().ok().filter(|n| *n > 0)
}

fn operation(row: &Row) -> &'static str {
    Method::parse(&row.method)
        .and_then(|method| proxy::write_operation(method, &row.path))
        .unwrap_or("")
}

/// The transaction, transfer or bill a change is to.
fn record(row: &Row) -> &str {
    let end = row.path.match_indices('/').nth(1).map(|(at, _)| at);
    &row.path[..end.unwrap_or(row.path.len())]
}

/// Payees and targets are changed by more than one path each, so any two of a kind may meet.
fn same_thing(one: &Row, other: &Row) -> bool {
    let kind = |row: &Row| match operation(row) {
        "mergePayees" | "renamePayee" | "setPayeeAutoCategorize" | "deletePayee" => Some("payee"),
        "setTarget" | "snoozeTarget" | "endTarget" => Some("target"),
        _ => None,
    };
    let creates = one.method == "POST" && kind(one).is_none();
    (one.path == other.path && !creates) || (kind(one).is_some() && kind(one) == kind(other))
}

/// An earlier change that was still queued when this one was, and never made it into the budget:
/// refused, discarded or unsettled. The owner made this change expecting it, so nothing after it
/// is re-pointed.
fn ends_chain(earlier: &Row, row: &Row) -> bool {
    let since = |at: &Option<String>| at.as_ref().is_some_and(|at| *at >= row.created_at);
    match earlier.state.as_str() {
        "applied" => false,
        "waiting" => earlier.deleted_at.is_none() || since(&earlier.deleted_at),
        // A cash entry nobody has completed yet was never on its way.
        "needsDetails" => earlier.problem.is_some() && since(&earlier.last_attempt_at),
        _ => {
            since(&earlier.last_attempt_at)
                || (earlier.outcome_unknown && earlier.deleted_at.is_none())
        }
    }
}

/// How to send `row` behind the owner's own `earlier` changes to this budget, or `None` to send
/// it as it was prepared. Never ask for a change that may already have been sent: its key belongs
/// to that exact request.
pub(super) fn repoint(row: &Row, earlier: &[Row], budget: &str, user: &str) -> Option<Repointed> {
    let prepared = revision_of(row.if_match.as_deref()?)?;
    if row.body.get("expectedRevision").is_some() {
        return None;
    }
    let ours: Vec<&Row> = earlier
        .iter()
        .filter(|e| e.seq < row.seq && e.budget_id.as_deref() == Some(budget))
        .collect();
    let applied = ours
        .iter()
        .copied()
        .filter(|e| e.state == "applied" && e.user_id.as_deref() == Some(user));
    match follows(operation(row), &row.body) {
        Follows::Nothing => None,
        Follows::Record(kinds) => {
            let ours = ours.iter().filter(|e| record(e) == record(row));
            if ours.clone().any(|e| ends_chain(e, row)) {
                return None;
            }
            behind_record(row, prepared, applied, kinds)
        }
        follows => {
            if ours.iter().any(|e| ends_chain(e, row)) {
                return None;
            }
            let (revision, steps) = budget_steps(prepared, applied)?;
            if matches!(follows, Follows::Others) && steps.iter().any(|e| same_thing(e, row)) {
                return None;
            }
            let body = if operation(row) == "assignMoney" {
                carry_assigned(row, &steps)?
            } else {
                None
            };
            Some(Repointed {
                if_match: format!("\"rev-{revision}\""),
                body,
            })
        }
    }
}

/// Our receipts for every budget revision after `prepared`, up to the first one we don't have.
fn budget_steps<'a>(
    prepared: i64,
    applied: impl Iterator<Item = &'a Row>,
) -> Option<(i64, Vec<&'a Row>)> {
    let mut by_revision = HashMap::new();
    for row in applied {
        if let Some(revision) = row.budget_revision
            && by_revision.insert(revision, row).is_some()
        {
            // Two changes can't be one step: this isn't one history.
            return None;
        }
    }
    let (mut revision, mut steps) = (prepared, Vec::new());
    while let Some(step) = by_revision.get(&(revision + 1)) {
        steps.push(*step);
        revision += 1;
    }
    (!steps.is_empty()).then_some((revision, steps))
}

/// Follows one record from edit to edit, by the revisions its own receipts name.
fn behind_record<'a>(
    row: &Row,
    prepared: i64,
    applied: impl Iterator<Item = &'a Row>,
    kinds: &[&str],
) -> Option<Repointed> {
    let mut revision = prepared;
    for step in applied.filter(|e| record(e) == record(row)) {
        let receipt = step.receipt.as_ref()?;
        let before = receipt
            .get("previousScheduleRevision")
            .or_else(|| receipt.get("previousRevision"))
            .and_then(Value::as_i64);
        if before != Some(revision) {
            continue;
        }
        if !kinds.contains(&operation(step)) {
            return None;
        }
        revision = receipt["revision"].as_i64()?;
    }
    (revision != prepared).then(|| Repointed {
        if_match: format!("\"rev-{revision}\""),
        body: None,
    })
}

/// "Assigned $300, was $0" is applied as the change between the two, so the figure before it
/// moves with our own changes to that category and month: it still ends at $300. `None` when
/// they don't add up; `Some(None)` when the body stays as it is.
fn carry_assigned(row: &Row, steps: &[&Row]) -> Option<Option<Value>> {
    if row.body.get("assignedMilliunits").is_none() {
        // Already an amount to add or take.
        return Some(None);
    }
    let month = |row: &Row| {
        let rest = row.path.strip_prefix("months/")?;
        rest.split_once('/').map(|(month, _)| month.to_owned())
    };
    let category = row.body["categoryId"].as_str()?;
    let before = row.body["previousAssignedMilliunits"].as_i64()?;
    let mut assigned = before;
    for step in steps.iter().filter(|step| month(step) == month(row)) {
        let receipt = step.receipt.as_ref()?;
        let amount = |value: &Value| value["amountMilliunits"].as_i64();
        let mut change = |by: i64, after: &Value| {
            assigned += by;
            (after.as_i64() == Some(assigned)).then_some(())
        };
        match operation(step) {
            "assignMoney" if receipt["categoryId"] == category => {
                change(amount(receipt)?, &receipt["categoryAssignedMilliunits"])?;
            }
            "moveMoney" if receipt["fromCategoryId"] == category => {
                change(
                    -amount(receipt)?,
                    &receipt["fromCategoryAssignedMilliunits"],
                )?;
            }
            "moveMoney" if receipt["toCategoryId"] == category => {
                change(amount(receipt)?, &receipt["toCategoryAssignedMilliunits"])?;
            }
            "autoAssign" => {
                for part in receipt["moves"].as_array()? {
                    if part["categoryId"] == category {
                        assigned += amount(part)?;
                    }
                }
            }
            _ => {}
        }
    }
    if assigned == before {
        return Some(None);
    }
    let mut body = row.body.clone();
    body["previousAssignedMilliunits"] = json!(assigned);
    Some(Some(body))
}
