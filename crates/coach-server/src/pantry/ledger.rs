//! The pantry's ledger: every change to a batch goes through [`write`], which changes the batch
//! and records what it was in one transaction. [`undo`] takes one line back by the rules in
//! `coach_core::kitchen`, and [`history`] reads it.

use std::collections::HashMap;

use coach_core::kitchen::{self, Entry, EventKind, Refused, Snapshot};
use coach_core::sync::EntityType;
use coach_core::units::Quantity;
use drizzle::core::{asc, expr::eq};
use serde::Serialize;

use super::{find_row, item_brand, leftovers};
use crate::clock;
use crate::ingredients;
use crate::prices;
use crate::storage::{
    DbResult, InsertPantryEvent, Schema, SelectCook, SelectPantryEvent, SelectPantryItem,
    SelectRecipe, Tx, UpdatePantryItem, now, nullable, set_nullable, vanished,
};
use crate::sync::touch;

pub fn snapshot(row: &SelectPantryItem) -> Snapshot {
    Snapshot {
        name: row.name.clone(),
        quantity: row.quantity_milli.and_then(Quantity::from_milli),
        approximate: row.approximate,
        unit: row.unit.clone(),
        location: row.location.clone(),
        expires_on: row.expires_on.clone(),
        opened_on: row.opened_on.clone(),
        each: row
            .each_milli
            .and_then(Quantity::from_milli)
            .zip(row.each_unit.clone()),
        removed: row.deleted_at.is_some(),
    }
}

/// What a line of the ledger says besides the change itself.
pub struct Line<'a> {
    pub request_id: &'a str,
    pub kind: EventKind,
    /// The amount as it was asked for: 1 cup, of a batch kept in grams.
    pub asked: Option<(Quantity, &'a str)>,
    /// How the asked amount became the batch's unit.
    pub basis: Option<&'a str>,
    /// The change is an estimate.
    pub approximate: bool,
    pub cook_id: Option<&'a str>,
    pub undoes: Option<i64>,
}

impl<'a> Line<'a> {
    pub fn new(request_id: &'a str, kind: EventKind) -> Self {
        Self {
            request_id,
            kind,
            asked: None,
            basis: None,
            approximate: false,
            cook_id: None,
            undoes: None,
        }
    }
}

/// Makes the batch `next` and records it as one line.
pub fn write(
    tx: &Tx<'_>,
    s: Schema,
    row: &SelectPantryItem,
    next: &Snapshot,
    line: &Line<'_>,
) -> DbResult<()> {
    record(tx, s, &row.id, Some(snapshot(row)), next, line)?;
    change(tx, s, row, next)
}

/// Makes the batch `next`. The caller records it.
pub fn change(tx: &Tx<'_>, s: Schema, row: &SelectPantryItem, next: &Snapshot) -> DbResult<()> {
    let at = now();
    // Removing again keeps the first removal time.
    let deleted_at = next
        .removed
        .then(|| row.deleted_at.clone().unwrap_or_else(|| at.clone()));
    let (each_milli, each_unit) = next.each.clone().unzip();
    tx.update(s.pantry_item)
        .set(
            UpdatePantryItem::default()
                .with_name(&next.name)
                .with_quantity_milli(set_nullable(next.quantity.map(Quantity::milli)))
                .with_approximate(next.approximate)
                .with_unit(&next.unit)
                .with_location(&next.location)
                .with_expires_on(set_nullable(next.expires_on.as_deref()))
                .with_opened_on(set_nullable(next.opened_on.as_deref()))
                .with_each_milli(set_nullable(each_milli.map(Quantity::milli)))
                .with_each_unit(set_nullable(each_unit.as_deref()))
                .with_deleted_at(set_nullable(deleted_at.as_deref()))
                .with_version(row.version + 1)
                .with_updated_at(&at),
        )
        .r#where(eq(s.pantry_item.id, &row.id))
        .execute()?;
    touch(tx, s, EntityType::PantryItem, &row.id)
}

/// Records a line without changing the batch, such as its first (`before` is `None`).
pub fn record(
    tx: &Tx<'_>,
    s: Schema,
    item_id: &str,
    before: Option<Snapshot>,
    after: &Snapshot,
    line: &Line<'_>,
) -> DbResult<()> {
    let held = match &before {
        None => Some(Quantity::ZERO),
        Some(before) => before
            .quantity
            .and_then(|quantity| quantity.convert(&before.unit, &after.unit)),
    };
    let change = held
        .zip(after.quantity)
        .map(|(held, now)| now.milli() - held.milli());
    let (amount, amount_unit) = line.asked.unzip();
    let row = InsertPantryEvent::new(line.request_id, item_id, line.kind.as_str(), &after.unit)
        .with_amount_milli(nullable(amount.map(Quantity::milli)))
        .with_amount_unit(nullable(amount_unit))
        .with_change_milli(nullable(change))
        .with_before_milli(nullable(held.map(Quantity::milli)))
        .with_after_milli(nullable(after.quantity.map(Quantity::milli)))
        .with_approximate(line.approximate)
        .with_basis(nullable(line.basis))
        .with_cook_id(nullable(line.cook_id))
        .with_undoes(nullable(line.undoes))
        .with_created_at(now())
        .with_zone(clock::zone_name());
    match before {
        Some(before) => tx
            .insert(s.pantry_event)
            .values([row.with_before(before)])
            .execute()?,
        None => tx.insert(s.pantry_event).values([row]).execute()?,
    };
    Ok(())
}

/// The line a request already wrote.
pub fn receipt(tx: &Tx<'_>, s: Schema, request_id: &str) -> DbResult<Option<SelectPantryEvent>> {
    tx.select(())
        .from(s.pantry_event)
        .r#where(eq(s.pantry_event.request_id, request_id))
        .get()
}

/// A batch's lines, oldest first.
fn lines(tx: &Tx<'_>, s: Schema, item_id: &str) -> DbResult<Vec<SelectPantryEvent>> {
    tx.select(())
        .from(s.pantry_event)
        .r#where(eq(s.pantry_event.item_id, item_id))
        .order_by(asc(s.pantry_event.seq))
        .all()
}

fn entries(lines: &[SelectPantryEvent]) -> Vec<Entry> {
    lines
        .iter()
        .filter_map(|line| {
            let kind = EventKind::parse(&line.kind)?;
            Some(Entry {
                seq: line.seq,
                kind,
                change: line.change_milli,
                unit: line.unit.clone(),
                approximate: line.approximate,
                // A cook's line never says what was asked for; it took what the recipe needed.
                all: kind.takes() && kind != EventKind::Cooked && line.amount_milli.is_none(),
                before: line.before.clone(),
                undone: lines.iter().any(|other| other.undoes == Some(line.seq)),
            })
        })
        .collect()
}

// ---- Undo ----

pub enum Undone {
    Done,
    Refused(Refused),
    Missing,
}

/// Why a change can't be taken back, for the owner.
pub fn refusal(refused: Refused, name: &str) -> String {
    match refused {
        Refused::AlreadyUndone => "That was already undone.".to_owned(),
        Refused::NothingToUndo => "There is nothing to undo there.".to_owned(),
        Refused::CountedSince => {
            format!("You counted “{name}” after that, so its amount is right as it is.")
        }
        Refused::GoneSince => {
            format!("You said after that that “{name}” was all gone. Undo that first.")
        }
        Refused::ChangedSince => {
            format!("“{name}” changed again after that. Correct it instead.")
        }
        Refused::Removed => format!("“{name}” isn't in your kitchen any more."),
        Refused::TooOld => {
            "That is from before the app kept what a change replaced. Correct the amount instead."
                .to_owned()
        }
    }
}

/// Whether a line can still be taken back.
pub struct LineState {
    /// The batch's name now.
    pub name: String,
    pub undone: bool,
    /// Why it can't be. `None` when it can, or was.
    pub kept: Option<String>,
}

pub fn state(tx: &Tx<'_>, s: Schema, line: &SelectPantryEvent) -> DbResult<LineState> {
    let row = find_row(tx, s, &line.item_id)?.ok_or_else(|| vanished("a line's batch"))?;
    let entries = entries(&lines(tx, s, &row.id)?);
    let undone = entries.iter().any(|e| e.seq == line.seq && e.undone);
    let refused = kitchen::undo(&entries, line.seq, &snapshot(&row)).err();
    Ok(LineState {
        kept: refused
            .filter(|_| !undone)
            .map(|refused| refusal(refused, &row.name)),
        name: row.name,
        undone,
    })
}

/// Whether some of a batch was used or thrown out.
pub fn taken_from(tx: &Tx<'_>, s: Schema, item_id: &str) -> DbResult<bool> {
    Ok(entries(&lines(tx, s, item_id)?)
        .iter()
        .any(|entry| entry.kind.takes() && !entry.undone))
}

/// Takes back one line. The batch's ledger keeps both.
pub fn undo(tx: &Tx<'_>, s: Schema, seq: i64, request_id: &str) -> DbResult<Undone> {
    let line: Option<SelectPantryEvent> = tx
        .select(())
        .from(s.pantry_event)
        .r#where(eq(s.pantry_event.seq, seq))
        .get()?;
    let Some(line) = line else {
        return Ok(Undone::Missing);
    };
    let Some(row) = find_row(tx, s, &line.item_id)? else {
        return Ok(Undone::Missing);
    };
    let all = entries(&lines(tx, s, &row.id)?);
    let next = match kitchen::undo(&all, seq, &snapshot(&row)) {
        Ok(next) => next,
        Err(refused) => return Ok(Undone::Refused(refused)),
    };
    // A price follows its item's name.
    if next.name != row.name && prices::for_item(tx, s, &row.id)?.is_some() {
        let brand = item_brand(tx, s, &row)?;
        if let Some(ingredient) = ingredients::for_name(tx, s, &next.name, brand.as_deref())? {
            prices::follow_item(tx, s, &row.id, &ingredient)?;
        }
    }
    let undoing = Line {
        undoes: Some(seq),
        cook_id: line.cook_id.as_deref(),
        ..Line::new(request_id, EventKind::Undone)
    };
    write(tx, s, &row, &next, &undoing)?;
    // What was eaten from it leaves the diary too.
    leftovers::remove_meal(tx, s, &line.request_id)?;
    Ok(Undone::Done)
}

// ---- History ----

/// Something other than the amount that a line changed.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Detail {
    field: &'static str,
    from: Option<String>,
    to: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct CookRef {
    id: String,
    recipe_id: String,
    recipe_name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    seq: i64,
    kind: String,
    /// As it was asked for. Null when it was all of it, or no amount.
    amount: Option<Quantity>,
    amount_unit: Option<String>,
    /// The batch's unit then, for `before` and `after`. Those are null when not known.
    unit: String,
    before: Option<Quantity>,
    after: Option<Quantity>,
    approximate: bool,
    basis: Option<String>,
    details: Vec<Detail>,
    cook: Option<CookRef>,
    /// The line this one took back.
    undoes: Option<i64>,
    undone: bool,
    can_undo: bool,
    created_at: String,
}

fn details(from: &Snapshot, to: &Snapshot) -> Vec<Detail> {
    let each = |snapshot: &Snapshot| {
        snapshot
            .each
            .as_ref()
            .map(|(amount, unit)| format!("{amount} {unit}"))
    };
    [
        ("name", Some(from.name.clone()), Some(to.name.clone())),
        (
            "location",
            Some(from.location.clone()),
            Some(to.location.clone()),
        ),
        ("expiresOn", from.expires_on.clone(), to.expires_on.clone()),
        ("openedOn", from.opened_on.clone(), to.opened_on.clone()),
        ("each", each(from), each(to)),
    ]
    .into_iter()
    .filter(|(_, from, to)| from != to)
    .map(|(field, from, to)| Detail { field, from, to })
    .collect()
}

/// A batch's history, newest first. `None` when there is no such batch.
pub fn history(tx: &Tx<'_>, s: Schema, item_id: &str) -> DbResult<Option<Vec<Event>>> {
    let Some(row) = find_row(tx, s, item_id)? else {
        return Ok(None);
    };
    let current = snapshot(&row);
    let lines = lines(tx, s, item_id)?;
    let entries = entries(&lines);
    let mut cooks: HashMap<String, Option<CookRef>> = HashMap::new();
    let mut out = Vec::with_capacity(lines.len());
    for (at, line) in lines.iter().enumerate() {
        let after = lines[at + 1..]
            .iter()
            .find_map(|later| later.before.as_ref())
            .unwrap_or(&current);
        let cook = match &line.cook_id {
            Some(id) => {
                if !cooks.contains_key(id) {
                    cooks.insert(id.clone(), cook_ref(tx, s, id)?);
                }
                cooks[id].clone()
            }
            None => None,
        };
        let quantity = |milli: Option<i64>| milli.and_then(Quantity::from_milli);
        out.push(Event {
            seq: line.seq,
            kind: line.kind.clone(),
            amount: quantity(line.amount_milli),
            amount_unit: line.amount_unit.clone(),
            unit: line.unit.clone(),
            before: quantity(line.before_milli),
            after: quantity(line.after_milli),
            approximate: line.approximate,
            basis: line.basis.clone(),
            details: line
                .before
                .as_ref()
                .map(|before| details(before, after))
                .unwrap_or_default(),
            cook,
            undoes: line.undoes,
            undone: entries.iter().any(|e| e.seq == line.seq && e.undone),
            can_undo: kitchen::undo(&entries, line.seq, &current).is_ok(),
            created_at: clock::placed(&line.created_at, line.zone.as_deref()),
        });
    }
    out.reverse();
    Ok(Some(out))
}

fn cook_ref(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<CookRef>> {
    let row: Option<(SelectCook, SelectRecipe)> = tx
        .select(())
        .from(s.cook)
        .inner_join((s.recipe, eq(s.recipe.id, s.cook.recipe_id)))
        .r#where(eq(s.cook.id, id))
        .get()?;
    Ok(row.map(|(cook, recipe)| CookRef {
        id: cook.id,
        recipe_id: recipe.id,
        recipe_name: recipe.name,
    }))
}
