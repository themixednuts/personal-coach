//! Which ynab-rs budget endpoints `/v1/money/budget/*` reaches, and the short read cache.
//! Paths are below `/api/v1/budgets/{budgetId}/` and stay percent-encoded as received.

use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use serde_json::Value;

use super::client::Method;

/// Reads (and the read-only auto-assign preview). `{month}` is `YYYY-MM` or `current`.
const READS: &[(Method, &str)] = &[
    (Method::Get, "months/{month}"),
    (Method::Get, "months/{month}/activity"),
    (Method::Get, "accounts"),
    (Method::Get, "accounts/{id}/register"),
    (Method::Get, "accounts/{id}/reconciliation/preview"),
    (Method::Get, "transactions"),
    (Method::Get, "scheduled-transactions"),
    (Method::Get, "payees"),
    (Method::Get, "targets"),
    (Method::Get, "targets/suggestions"),
    (Method::Get, "reports/spending"),
    (Method::Get, "reports/income-expense"),
    (Method::Get, "reports/net-worth"),
    (Method::Get, "reports/age-of-money"),
    (Method::Get, "bank-feeds"),
    (Method::Get, "bank-items"),
    (Method::Post, "months/{concrete}/auto-assign/preview"),
];

/// Writes, each with the operation name shown in "Waiting to sync". `{concrete}` is a
/// `YYYY-MM` month: ynab-rs refuses `current` so a replay can't land in another month.
const WRITES: &[(Method, &str, &str)] = &[
    (Method::Post, "months/{concrete}/assignments", "assignMoney"),
    (Method::Post, "months/{concrete}/moves", "moveMoney"),
    (Method::Post, "months/{concrete}/auto-assign", "autoAssign"),
    (Method::Post, "accounts", "createAccount"),
    (Method::Patch, "accounts/{id}", "updateAccount"),
    (
        Method::Post,
        "accounts/{id}/reconciliation",
        "reconcileAccount",
    ),
    (Method::Post, "category-groups", "createCategoryGroup"),
    (Method::Patch, "category-groups/{id}", "updateCategoryGroup"),
    (Method::Post, "categories", "createCategory"),
    (Method::Patch, "categories/{id}", "updateCategory"),
    (Method::Put, "categories/{id}/target", "setTarget"),
    (Method::Post, "transactions", "addTransaction"),
    (Method::Patch, "transactions/{id}", "editTransaction"),
    (
        Method::Patch,
        "transactions/{id}/review",
        "reviewTransaction",
    ),
    (Method::Post, "transfers", "addTransfer"),
    (Method::Patch, "transfers/{id}", "editTransfer"),
    (Method::Delete, "transfers/{id}", "removeTransfer"),
    (
        Method::Post,
        "scheduled-transactions",
        "addScheduledTransaction",
    ),
    (
        Method::Patch,
        "scheduled-transactions/{id}",
        "editScheduledTransaction",
    ),
    (
        Method::Delete,
        "scheduled-transactions/{id}",
        "endScheduledTransaction",
    ),
    (
        Method::Post,
        "scheduled-transactions/{id}/skip",
        "skipScheduledOccurrence",
    ),
    (
        Method::Post,
        "scheduled-transactions/{id}/materialize",
        "enterScheduledOccurrence",
    ),
    (Method::Post, "payees/merge", "mergePayees"),
    (Method::Patch, "payees/{id}", "renamePayee"),
    (
        Method::Put,
        "payees/{id}/auto-categorize",
        "setPayeeAutoCategorize",
    ),
    (Method::Delete, "payees/{id}", "deletePayee"),
    (Method::Post, "targets/{id}/snooze", "snoozeTarget"),
    (Method::Delete, "targets/{id}", "endTarget"),
    (Method::Post, "bank-items/{id}/match", "matchBankItem"),
    (Method::Post, "bank-items/{id}/add", "addBankItem"),
    (
        Method::Post,
        "bank-items/{id}/leave-out",
        "leaveOutBankItem",
    ),
    (Method::Post, "bank-items/{id}/unmatch", "unmatchBankItem"),
];

fn is_month(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    bytes.len() == 7
        && bytes[4] == b'-'
        && bytes[..4].iter().chain(&bytes[5..]).all(u8::is_ascii_digit)
        && matches!(
            &segment[5..],
            "01" | "02" | "03" | "04" | "05" | "06" | "07" | "08" | "09" | "10" | "11" | "12"
        )
}

/// A path segment as received: visible ASCII, no dot segments.
fn is_segment(segment: &str) -> bool {
    (1..=300).contains(&segment.len())
        && segment != "."
        && segment != ".."
        && segment
            .bytes()
            .all(|b| b.is_ascii_graphic() && !b"?#/\\".contains(&b))
}

fn matches(pattern: &str, path: &str) -> bool {
    let (mut want, mut have) = (pattern.split('/'), path.split('/'));
    loop {
        match (want.next(), have.next()) {
            (None, None) => return true,
            (Some(w), Some(h)) => {
                let ok = match w {
                    "{id}" => is_segment(h),
                    "{month}" => h == "current" || is_month(h),
                    "{concrete}" => is_month(h),
                    literal => literal == h,
                };
                if !ok {
                    return false;
                }
            }
            _ => return false,
        }
    }
}

pub fn is_read(method: Method, path: &str) -> bool {
    READS.iter().any(|(m, p)| *m == method && matches(p, path))
}

/// The write's operation name, when the method and path are a budget write.
pub fn write_operation(method: Method, path: &str) -> Option<&'static str> {
    WRITES
        .iter()
        .find(|(m, p, _)| *m == method && matches(p, path))
        .map(|(_, _, op)| *op)
}

/// Every write carries the revision it was prepared against (`If-Match`), except a new
/// transaction or transfer: neither can overwrite anything.
pub fn needs_revision(operation: &str) -> bool {
    !matches!(operation, "addTransaction" | "addTransfer")
}

/// Why a write path was refused, for a clearer 422 than "unknown".
pub fn names_current_month(path: &str) -> bool {
    path.starts_with("months/current/")
}

/// A query string passed through: visible ASCII only.
pub fn valid_query(query: &str) -> bool {
    query.len() <= 1000 && query.bytes().all(|b| b.is_ascii_graphic() && b != b'#')
}

// ---- Cache ----

#[derive(Clone)]
pub struct Cached {
    pub etag: Option<String>,
    pub revision: Option<i64>,
    pub body: Value,
    pub fetched: Instant,
    pub fetched_at: String,
}

/// Short-lived, in memory only, never written anywhere. Every attempted write, refresh request
/// and disconnect clears it.
pub struct Cache {
    plan_ttl: Duration,
    other_ttl: Duration,
    entries: Mutex<Entries>,
}

#[derive(Default)]
struct Entries {
    /// Counts the clears, so an answer asked for before one is not kept after it.
    generation: u64,
    by_key: HashMap<String, Cached>,
}

impl Cache {
    pub fn new(plan_ttl: Duration, other_ttl: Duration) -> Self {
        Self {
            plan_ttl,
            other_ttl,
            entries: Mutex::default(),
        }
    }

    /// Month plans, accounts, targets, bills and the budget list: 30 s. Registers, reports
    /// and the rest: 15 s.
    fn ttl(&self, key: &str) -> Duration {
        let path = key.split_once('/').map_or(key, |(_, path)| path);
        let plan = [
            "months/",
            "accounts?",
            "targets",
            "scheduled-transactions",
            "budgets",
        ]
        .iter()
        .any(|prefix| path.starts_with(prefix))
            || path == "accounts";
        if plan { self.plan_ttl } else { self.other_ttl }
    }

    fn entries(&self) -> std::sync::MutexGuard<'_, Entries> {
        self.entries.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn get(&self, key: &str) -> Option<Cached> {
        self.entries().by_key.get(key).cloned()
    }

    /// Read before asking ynab-rs, and handed back to `put` with its answer.
    pub fn generation(&self) -> u64 {
        self.entries().generation
    }

    pub fn is_fresh(&self, key: &str, entry: &Cached) -> bool {
        entry.fetched.elapsed() < self.ttl(key)
    }

    /// Keeps an answer, unless the cache was cleared since `generation`.
    pub fn put(&self, key: String, entry: Cached, generation: u64) {
        let mut entries = self.entries();
        if entries.generation == generation {
            entries.by_key.insert(key, entry);
        }
    }

    pub fn clear(&self) {
        let mut entries = self.entries();
        entries.generation += 1;
        entries.by_key.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_listed_budget_endpoints_pass_and_writes_name_a_concrete_month() {
        assert!(is_read(Method::Get, "months/current"));
        assert!(is_read(Method::Get, "months/2026-12/activity"));
        assert!(is_read(Method::Get, "accounts/checking/register"));
        assert!(is_read(Method::Post, "months/2026-12/auto-assign/preview"));
        assert!(!is_read(Method::Get, "months/2026-13"));
        assert!(!is_read(Method::Get, "accounts/../members"));
        assert!(!is_read(Method::Get, "settings"));
        assert_eq!(
            write_operation(Method::Post, "months/2026-12/assignments"),
            Some("assignMoney")
        );
        assert_eq!(
            write_operation(Method::Post, "months/current/assignments"),
            None
        );
        assert!(names_current_month("months/current/assignments"));
        assert_eq!(
            write_operation(
                Method::Post,
                "bank-items/bank-item%3A%5B%22feed%22%5D/match"
            ),
            Some("matchBankItem")
        );
        for (action, operation) in [
            ("add", Some("addBankItem")),
            ("leave-out", Some("leaveOutBankItem")),
            ("unmatch", Some("unmatchBankItem")),
            ("use-amount", None),
        ] {
            let path = format!("bank-items/b-1/{action}");
            assert_eq!(write_operation(Method::Post, &path), operation, "{action}");
        }
        assert_eq!(
            write_operation(Method::Post, "payees/merge"),
            Some("mergePayees")
        );
        assert_eq!(
            write_operation(Method::Delete, "payees/payee-1"),
            Some("deletePayee")
        );
        assert_eq!(write_operation(Method::Get, "transactions"), None);
        assert_eq!(write_operation(Method::Delete, "budget"), None);
    }
}
