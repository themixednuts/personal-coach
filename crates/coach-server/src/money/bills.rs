//! Bills from the budget, on the day they are due. They are entered or skipped in Money, so the
//! schedule only says them. Without a budget there are none.

use coach_core::schedule::{
    AppAction, ItemKind, ScheduleDay, ScheduleItem, ScheduleSource, ScheduleTime,
};
use jiff::ToSpan;

use super::{Down, Fail, Money, Value};

/// The source's id, and the start of its blocks' ids.
pub const SOURCE: &str = "bills";

/// As far ahead as the Bills screen asks, so both read the same answer.
const AHEAD_DAYS: i64 = 35;

pub struct Bills {
    money: Money,
    /// A week asks for seven days at once. One goes to the budget, the others find its answer.
    one_at_a_time: tokio::sync::Mutex<()>,
}

impl Bills {
    pub fn new(money: Money) -> Self {
        Self {
            money,
            one_at_a_time: tokio::sync::Mutex::new(()),
        }
    }

    /// The scheduled transactions and the budget's currency. `None` without a budget.
    async fn read_budget(
        &self,
        through: jiff::civil::Date,
    ) -> Result<Option<(Value, String)>, Fail> {
        let _one = self.one_at_a_time.lock().await;
        let query = format!("throughDate={through}");
        let read = self
            .money
            .read("scheduled-transactions", Some(&query), false);
        let bills = match read.await {
            Ok((_, bills)) => bills.body,
            Err(Fail::Down(Down::NotConnected(_) | Down::BudgetNotChosen)) => return Ok(None),
            Err(error) => return Err(error),
        };
        let (_, month) = self.money.read("months/current", None, false).await?;
        let currency = month.body["currencyCode"].as_str().unwrap_or_default();
        Ok(Some((bills, currency.to_owned())))
    }
}

/// `$900`, `$54.20` or `54.20 EUR`.
fn amount(milliunits: i64, currency: &str) -> String {
    let cents = (milliunits.unsigned_abs() + 5) / 10;
    let units = coach_core::suggest::grouped(cents / 100);
    let text = match cents % 100 {
        0 => units,
        rest => format!("{units}.{rest:02}"),
    };
    match currency {
        "USD" => format!("${text}"),
        currency => format!("{text} {currency}").trim_end().to_owned(),
    }
}

impl ScheduleSource for Bills {
    type Error = &'static str;

    fn id(&self) -> &'static str {
        SOURCE
    }

    async fn read(&self, day: &ScheduleDay) -> Result<Vec<ScheduleItem>, Self::Error> {
        let today = crate::clock::today();
        // What is still to pay from before today is for the Bills screen. Yesterday's is asked
        // for while its evening goes on.
        if day.date < today.saturating_sub(1.day()) {
            return Ok(Vec::new());
        }
        let through = today.saturating_add(AHEAD_DAYS.days()).max(day.date);
        let read = self.read_budget(through).await;
        let Some((bills, currency)) = read.map_err(|_| "the budget didn't answer")? else {
            return Ok(Vec::new());
        };
        let rows = bills["scheduledTransactions"].as_array();
        let on = day.date.to_string();
        let due = rows.into_iter().flatten().filter_map(|row| {
            let out = row["amountMilliunits"]
                .as_i64()
                .filter(|amount| *amount < 0)?;
            let dates = row["dueOccurrenceDates"].as_array()?;
            if row["status"] != "active" || !dates.iter().any(|date| *date == on.as_str()) {
                return None;
            }
            let category = row["categoryName"].as_str();
            Some(ScheduleItem {
                id: format!("{on}:{}", row["id"].as_str()?),
                workspace: "finance".to_owned(),
                title: row["payee"]
                    .as_str()
                    .filter(|payee| !payee.is_empty())
                    .or(category)?
                    .to_owned(),
                reason: Some(format!("{} bill", amount(out, &currency))),
                time: ScheduleTime::DueOn { date: day.date },
                kind: ItemKind::Bill,
                done: false,
                action: AppAction::new("Open bills", "/money/bills"),
            })
        });
        Ok(due.collect())
    }
}

#[cfg(test)]
mod tests {
    use super::amount;

    #[test]
    fn amounts_keep_the_budgets_currency() {
        assert_eq!(amount(-900_000, "USD"), "$900");
        assert_eq!(amount(-1_254_200, "USD"), "$1,254.20");
        assert_eq!(amount(-54_200, "EUR"), "54.20 EUR");
        assert_eq!(amount(-54_200, ""), "54.20");
    }
}
