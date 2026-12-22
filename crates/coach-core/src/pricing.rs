//! Prices the owner actually paid, and which of them price an ingredient.
//!
//! The price used is the most recent observation for the ingredient, observed within the last
//! 180 days, whose package unit converts exactly into the unit being bought (ties on the day go
//! to the later record). Older receipts are kept as history but never price anything. Costs
//! are whole packages (`suggest::line_cost`): what leaves the wallet at the till.

use jiff::{ToSpan, civil::Date};

use crate::{suggest::PackagePrice, units::Quantity};

/// Observations older than this many days don't price anything.
pub const MAX_AGE_DAYS: i32 = 180;

/// One stored price observation.
#[derive(Clone, Debug)]
pub struct Observation {
    /// The canonical ingredient's key ("tomato paste").
    pub ingredient_key: String,
    pub observed_on: Date,
    /// Creation time as stored (`YYYY-MM-DDTHH:MM:SS.sssZ`), for same-day ties.
    pub created_at: String,
    pub cents: u64,
    pub amount: Quantity,
    pub unit: String,
}

/// The observations that may price an ingredient on `today`, latest first, so the first one
/// whose unit converts is the one used.
pub fn usable(mut observations: Vec<Observation>, today: Date) -> Vec<PackagePrice> {
    let Ok(oldest) = today.checked_sub(MAX_AGE_DAYS.days()) else {
        return Vec::new();
    };
    observations
        .retain(|o| o.observed_on >= oldest && o.observed_on <= today && !o.amount.is_zero());
    observations
        .sort_by(|a, b| (b.observed_on, &b.created_at).cmp(&(a.observed_on, &a.created_at)));
    observations
        .into_iter()
        .map(|o| PackagePrice {
            key: o.ingredient_key,
            amount: o.amount,
            unit: o.unit,
            cents: o.cents,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;
    use crate::{
        ingredient_line::IngredientUsage,
        suggest::{Line, line_cost},
    };

    fn observation(
        key: &str,
        on: Date,
        created: &str,
        cents: u64,
        amount: f64,
        unit: &str,
    ) -> Observation {
        Observation {
            ingredient_key: key.to_owned(),
            observed_on: on,
            created_at: created.to_owned(),
            cents,
            amount: Quantity::from_f64(amount).unwrap(),
            unit: unit.to_owned(),
        }
    }

    #[test]
    fn the_latest_price_within_180_days_wins() {
        let today = date(2026, 12, 10);
        let prices = usable(
            vec![
                observation("milk", date(2026, 6, 12), "a", 199, 1.0, "l"), // 181 days: too old
                observation("milk", date(2026, 6, 13), "a", 209, 1.0, "l"), // exactly 180 days
                observation(
                    "milk",
                    date(2026, 12, 1),
                    "2026-12-01T10:00:00.000Z",
                    249,
                    1.0,
                    "l",
                ),
                observation(
                    "milk",
                    date(2026, 12, 1),
                    "2026-12-01T18:00:00.000Z",
                    259,
                    1.0,
                    "l",
                ),
            ],
            today,
        );
        assert_eq!(
            prices.iter().map(|p| p.cents).collect::<Vec<_>>(),
            [259, 249, 209],
            "latest first; same-day ties go to the later record; day 181 is dropped"
        );
    }

    #[test]
    fn a_newer_price_in_an_unconvertible_unit_falls_back_to_the_latest_convertible_one() {
        let prices = usable(
            vec![
                observation("tomato paste", date(2026, 11, 1), "a", 129, 6.0, "oz"),
                observation("tomato paste", date(2026, 12, 1), "a", 199, 1.0, "can"),
            ],
            date(2026, 12, 10),
        );
        let line = Line {
            position: 0,
            line: "8 oz tomato paste".into(),
            item: Some("tomato paste".into()),
            quantity: Quantity::from_f64(8.0),
            unit: Some("oz".into()),
            usage: IngredientUsage::Needed,
        };
        assert_eq!(
            line_cost(&line, Some("tomato paste"), line.quantity, &prices),
            Some(258),
            "two whole 6 oz cans at the last oz price; the can price can't convert from oz"
        );
    }
}
