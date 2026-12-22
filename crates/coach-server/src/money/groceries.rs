//! "Log grocery prices" (owner, 21:15). Outflows in the owner's grocery categories, read live
//! from ynab-rs, wait here until the owner itemises them or skips them. Itemising records what
//! each package cost and how much it held (`price_observation`, origin `groceryTransaction`);
//! nothing is guessed. Only the decisions are stored here, never the transactions.

use std::collections::{BTreeMap, HashSet};

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use coach_core::{pricing::MAX_AGE_DAYS, units::Quantity};
use drizzle::core::expr::{eq, in_array, is_null};
use jiff::{ToSpan, civil::Date};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Fail, Money, client::encode, invalid, reply};
use crate::foods::{today, valid_request_id};
use crate::prices::{self, NewPrice, Origin, PriceInput};
use crate::storage::{
    InsertGrocerySkip, SelectGrocerySkip, SelectPriceObservation, StorageError, vanished,
};

const PAGE_SIZE: u32 = 100;
const MAX_PAGES: u32 = 10;
const MAX_ITEMS: usize = 30;

fn valid_transaction_id(id: &str) -> bool {
    (1..=200).contains(&id.len()) && !id.chars().any(char::is_control)
}

async fn decided(money: &Money, ids: Vec<String>) -> Result<HashSet<String>, StorageError> {
    money
        .db()
        .read(move |tx, s| {
            let mut done = HashSet::new();
            for chunk in ids.chunks(crate::ingredients::IN_CHUNK) {
                let logged: Vec<SelectPriceObservation> = tx
                    .select(())
                    .from(s.price_observation)
                    .r#where((
                        in_array(
                            s.price_observation.source_transaction_id,
                            chunk.iter().map(String::as_str),
                        ),
                        is_null(s.price_observation.deleted_at),
                    ))
                    .all()?;
                done.extend(
                    logged
                        .into_iter()
                        .filter_map(|row| row.source_transaction_id),
                );
                let skipped: Vec<SelectGrocerySkip> = tx
                    .select(())
                    .from(s.grocery_skip)
                    .r#where(in_array(
                        s.grocery_skip.transaction_id,
                        chunk.iter().map(String::as_str),
                    ))
                    .all()?;
                done.extend(skipped.into_iter().map(|row| row.transaction_id));
            }
            Ok(done)
        })
        .await
}

async fn pending(money: &Money) -> Result<Value, Fail> {
    let live = money.live().await?;
    let categories = live.conn.grocery_category_ids.clone();
    if categories.is_empty() {
        money.budget_id().await?;
        return Ok(json!({
            "status": "connected",
            "categoryIds": [],
            "items": [],
            "message": "Choose your grocery categories in Settings › Budget.",
        }));
    }
    let since = today()
        .checked_sub(MAX_AGE_DAYS.days())
        .unwrap_or(Date::MIN)
        .to_string();
    // One entry per transaction, summing its grocery share across the chosen categories.
    let mut found: BTreeMap<String, Value> = BTreeMap::new();
    let mut fetched_at = None;
    for category in &categories {
        for page in 1..=MAX_PAGES {
            let query = format!(
                "categoryId={}&fromDate={since}&pageSize={PAGE_SIZE}&page={page}",
                encode(category)
            );
            let (_, fetched) = money.read("transactions", Some(&query), false).await?;
            fetched_at.get_or_insert(fetched.fetched_at.clone());
            for transaction in fetched.body["transactions"]
                .as_array()
                .into_iter()
                .flatten()
            {
                let Some(id) = transaction["id"].as_str() else {
                    continue;
                };
                let share = transaction["categoryAmountMilliunits"]
                    .as_i64()
                    .or_else(|| transaction["amountMilliunits"].as_i64());
                let Some(share) = share.filter(|share| *share < 0) else {
                    continue;
                };
                let entry = found.entry(id.to_owned()).or_insert_with(|| {
                    json!({
                        "transactionId": id,
                        "date": transaction["date"],
                        "payee": transaction["payee"],
                        "memo": transaction["memo"],
                        "accountName": transaction["accountName"],
                        "transactionAmountMilliunits": transaction["amountMilliunits"],
                        "amountMilliunits": 0,
                    })
                });
                entry["amountMilliunits"] =
                    json!(entry["amountMilliunits"].as_i64().unwrap_or(0) + share);
            }
            if fetched.body["hasNextPage"] != true {
                break;
            }
        }
    }
    let done = decided(money, found.keys().cloned().collect()).await?;
    let mut items: Vec<Value> = found
        .into_iter()
        .filter(|(id, _)| !done.contains(id))
        .map(|(_, item)| item)
        .collect();
    items.sort_by(|a, b| {
        b["date"].as_str().cmp(&a["date"].as_str()).then_with(|| {
            a["transactionId"]
                .as_str()
                .cmp(&b["transactionId"].as_str())
        })
    });
    Ok(json!({
        "status": "connected",
        "categoryIds": categories,
        "fetchedAt": fetched_at,
        "items": items,
    }))
}

/// The grocery outflows of the last 180 days not yet itemised or skipped, newest first.
pub(super) async fn list(State(money): State<Money>) -> Response {
    match pending(&money).await {
        Ok(body) => reply(StatusCode::OK, body),
        Err(fail) => fail.into_response(),
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Item {
    name: String,
    cents: u64,
    /// How much the package held, e.g. 2 (lb) or 946 (ml).
    amount: Quantity,
    unit: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct LogInput {
    request_id: String,
    /// The purchase day (the transaction's date).
    date: String,
    items: Vec<Item>,
}

/// Records what each itemised package cost. Repeating the same request returns the same ids.
pub(super) async fn log_prices(
    State(money): State<Money>,
    Path(transaction_id): Path<String>,
    Json(input): Json<LogInput>,
) -> Response {
    record(&money, transaction_id, input)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn record(money: &Money, transaction_id: String, input: LogInput) -> Result<Response, Fail> {
    if !valid_transaction_id(&transaction_id) {
        return Err(invalid("invalidTransaction", "Unknown transaction."));
    }
    if !valid_request_id(&input.request_id) || input.request_id.len() > 60 {
        return Err(invalid("invalidRequestId", "Reload and try again."));
    }
    let date: Date = input
        .date
        .parse()
        .ok()
        .filter(|date: &Date| input.date.len() == 10 && *date <= today())
        .ok_or_else(|| {
            invalid(
                "invalidDate",
                "Use the purchase day (YYYY-MM-DD), not a future one.",
            )
        })?;
    if !(1..=MAX_ITEMS).contains(&input.items.len()) {
        return Err(invalid("invalidItems", "Add 1 to 30 items."));
    }
    let mut cleaned = Vec::new();
    for item in &input.items {
        let name = crate::foods::clean_text(&item.name, 80)
            .ok()
            .flatten()
            .ok_or_else(|| invalid("invalidItem", "Name each item (up to 80 characters)."))?;
        let price = prices::clean(
            &PriceInput {
                cents: item.cents,
                amount: Some(item.amount),
                unit: Some(item.unit.clone()),
            },
            item.amount,
            &item.unit,
        )
        .map_err(|message| invalid("invalidItem", message))?;
        let key = coach_core::suggest::match_key(&name, None).ok_or_else(|| {
            invalid(
                "invalidItem",
                format!("Name \"{name}\" as a food, such as \"whole milk\"."),
            )
        })?;
        cleaned.push((key, price));
    }
    let body = serde_json::to_string(&input).unwrap_or_default();
    let request_id = input.request_id;
    let saved = money
        .db()
        .write(move |tx, s| {
            let first = format!("{request_id}-0");
            let earlier: Vec<SelectPriceObservation> = tx
                .select(())
                .from(s.price_observation)
                .r#where(eq(s.price_observation.request_id, &first))
                .all()?;
            if let Some(earlier) = earlier.first() {
                if earlier.request_body != body
                    || earlier.source_transaction_id.as_deref() != Some(&transaction_id)
                {
                    return Ok(Err((
                        "requestIdReused",
                        "These prices were already saved with different details.",
                    )));
                }
                let ids: Vec<String> = (0..cleaned.len())
                    .map(|i| format!("{request_id}-{i}"))
                    .collect();
                let rows: Vec<SelectPriceObservation> = tx
                    .select(())
                    .from(s.price_observation)
                    .r#where(in_array(
                        s.price_observation.request_id,
                        ids.iter().map(String::as_str),
                    ))
                    .all()?;
                return Ok(Ok((false, rows.into_iter().map(|row| row.id).collect())));
            }
            let itemised: Option<SelectPriceObservation> = tx
                .select(())
                .from(s.price_observation)
                .r#where((
                    eq(s.price_observation.source_transaction_id, &transaction_id),
                    is_null(s.price_observation.deleted_at),
                ))
                .get()?;
            if itemised.is_some() {
                return Ok(Err((
                    "alreadyItemised",
                    "The prices of this transaction are already saved.",
                )));
            }
            let mut ids = Vec::new();
            for (index, (key, price)) in cleaned.iter().enumerate() {
                let ingredient = crate::ingredients::ensure(tx, s, key)?
                    .ok_or_else(|| vanished("the item's ingredient"))?;
                ids.push(prices::record(
                    tx,
                    s,
                    NewPrice {
                        request_id: &format!("{request_id}-{index}"),
                        request_body: &body,
                        origin: Origin::GroceryTransaction {
                            transaction_id: &transaction_id,
                        },
                        ingredient_id: &ingredient,
                        price,
                        observed_on: date,
                    },
                )?);
            }
            tx.delete(s.grocery_skip)
                .r#where(eq(s.grocery_skip.transaction_id, &transaction_id))
                .execute()?;
            Ok(Ok((true, ids)))
        })
        .await?;
    match saved {
        Ok((created, ids)) => Ok(reply(
            if created {
                StatusCode::CREATED
            } else {
                StatusCode::OK
            },
            json!({"priceIds": ids}),
        )),
        Err((code, message)) => Err(Fail::Invalid(StatusCode::CONFLICT, code, message.into())),
    }
}

async fn set_skipped(
    money: &Money,
    transaction_id: String,
    skipped: bool,
) -> Result<Response, Fail> {
    if !valid_transaction_id(&transaction_id) {
        return Err(invalid("invalidTransaction", "Unknown transaction."));
    }
    money
        .db()
        .write(move |tx, s| {
            if skipped {
                tx.insert(s.grocery_skip)
                    .values([InsertGrocerySkip::new(&transaction_id)])
                    .on_conflict_do_nothing()
                    .execute()?;
            } else {
                tx.delete(s.grocery_skip)
                    .r#where(eq(s.grocery_skip.transaction_id, &transaction_id))
                    .execute()?;
            }
            Ok(())
        })
        .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

pub(super) async fn skip(
    State(money): State<Money>,
    Path(transaction_id): Path<String>,
) -> Response {
    set_skipped(&money, transaction_id, true)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

pub(super) async fn unskip(
    State(money): State<Money>,
    Path(transaction_id): Path<String>,
) -> Response {
    set_skipped(&money, transaction_id, false)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}
