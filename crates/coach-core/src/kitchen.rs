//! What is in the kitchen, how cooking takes from it, and how a change is taken back.
//!
//! A [`Stock`] is one batch: its own amount, dates and place. An amount may be unknown ("some
//! flour"), which is never read as zero, or approximate.
//!
//! Amounts in different units meet in this order, and otherwise not at all:
//! 1. an exact conversion (`crate::units`);
//! 2. a size stated on the recipe line ("1 (15 oz) can");
//! 3. what one of the batch's units holds, from the owner or the package label;
//! 4. USDA household portions of the food ("1 clove is about 3 g"). These are averages, so the
//!    result is approximate and says where it came from.
//!
//! [`undo`] takes back one line of a batch's ledger, in any order: the batch becomes what the
//! lines that still stand make it. A later count beats arithmetic: nothing older than it changes
//! the batch any more. So does "all gone": the owner looked, and there was none.

use std::cmp::Ordering;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::{
    recipe_nutrition::{CONTAINERS, Portion, grams, stated_size},
    suggest::match_key,
    units::{Dimension, Quantity, base_factor, canonical_unit},
};

/// The unit a line without one is counted in ("2 eggs").
pub const COUNT_UNIT: &str = "each";

const ONE: Quantity = Quantity::ONE;

// ---- Batches ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SizeSource {
    Owner,
    Label,
    /// What such a package usually holds (`crate::packages`).
    Usual {
        /// Who says so.
        source: &'static str,
        /// It is an average.
        about: bool,
    },
}

/// What one of a batch's units holds: 1 can is 400 g.
#[derive(Clone, Debug, PartialEq)]
pub struct Size {
    pub amount: Quantity,
    pub unit: String,
    pub source: SizeSource,
}

/// The USDA food a batch is, with its household portions.
#[derive(Clone, Debug, PartialEq)]
pub struct Weights {
    /// The ingredient's key ("garlic").
    pub key: String,
    pub portions: Vec<Portion>,
}

/// One batch with something in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Stock {
    pub id: String,
    pub name: String,
    pub key: String,
    /// `None` when there is some, but not how much.
    pub quantity: Option<Quantity>,
    pub approximate: bool,
    /// A canonical unit (`units::canonical_unit`).
    pub unit: String,
    pub size: Option<Size>,
    pub weights: Option<Arc<Weights>>,
    pub opened_on: Option<String>,
    pub expires_on: Option<String>,
    pub added_at: String,
}

impl Stock {
    /// `None` for an empty batch or a name with no key.
    pub fn new(
        name: &str,
        brand: Option<&str>,
        quantity: Option<Quantity>,
        unit: &str,
    ) -> Option<Self> {
        if quantity.is_some_and(Quantity::is_zero) {
            return None;
        }
        Some(Self {
            id: String::new(),
            name: name.to_owned(),
            key: match_key(name, brand)?,
            quantity,
            approximate: false,
            unit: norm_unit(unit),
            size: None,
            weights: None,
            opened_on: None,
            expires_on: None,
            added_at: String::new(),
        })
    }

    pub fn is_empty(&self) -> bool {
        self.quantity.is_some_and(Quantity::is_zero)
    }

    /// The order batches of one food are used in: opened first, then the soonest date, then
    /// undated ones, oldest first.
    pub fn order_of_use(&self, other: &Self) -> Ordering {
        fn rank(stock: &Stock) -> (bool, bool, &Option<String>, &str, &str) {
            (
                stock.opened_on.is_none(),
                stock.expires_on.is_none(),
                &stock.expires_on,
                &stock.added_at,
                &stock.id,
            )
        }
        rank(self).cmp(&rank(other))
    }

    /// "4 thighs" of chicken thighs are 4 of them: a unit that is the food's own name only counts.
    /// So do heads: a head of cabbage is a cabbage.
    fn counted<'u>(&self, unit: &'u str) -> &'u str {
        if ["head", "bulb"].contains(&unit) || self.key.split_whitespace().last() == Some(unit) {
            COUNT_UNIT
        } else {
            unit
        }
    }

    /// How many of this batch's units one `unit` on a recipe line is.
    fn rate(&self, unit: &str, line: &str) -> Option<Rate> {
        let weights = self.weights.as_deref();
        exact(self.counted(unit), self.counted(&self.unit))
            .or_else(|| on_line(unit, &self.unit, line))
            .or_else(|| {
                let size = self.size.as_ref()?;
                let held = exact(unit, &size.unit)
                    .or_else(|| on_line(unit, &size.unit, line))
                    .or_else(|| estimate(unit, &size.unit, line, weights))?;
                let holds = size.amount.as_f64();
                if holds <= 0.0 {
                    return None;
                }
                let (source, about) = match size.source {
                    SizeSource::Owner => ("you entered it", false),
                    SizeSource::Label => ("package label", false),
                    SizeSource::Usual { source, about } => (source, about),
                };
                let mut basis = format!("1 {} is {} {} ({source})", self.unit, holds, size.unit);
                if let Some(more) = held.basis {
                    basis = format!("{basis}; {more}");
                }
                Some(Rate {
                    factor: held.factor / holds,
                    approximate: held.approximate || about,
                    basis: Some(basis),
                })
            })
            .or_else(|| estimate(unit, &self.unit, line, weights))
    }
}

pub(crate) fn norm_unit(unit: &str) -> String {
    canonical_unit(unit).unwrap_or_else(|| unit.to_owned())
}

/// What one of the first unit is in the second.
struct Rate {
    factor: f64,
    approximate: bool,
    basis: Option<String>,
}

fn exact(from: &str, to: &str) -> Option<Rate> {
    let factor = if from == to {
        1.0
    } else {
        let ((from_kind, from), (to_kind, to)) = (base_factor(from)?, base_factor(to)?);
        if from_kind != to_kind {
            return None;
        }
        from / to
    };
    Some(Rate {
        factor,
        approximate: false,
        basis: None,
    })
}

/// "1 (15 oz) can beans" says what a can is.
fn on_line(from: &str, to: &str, line: &str) -> Option<Rate> {
    if from != COUNT_UNIT && !CONTAINERS.contains(&from) {
        return None;
    }
    let (size, unit) = stated_size(line)?;
    let rate = exact(&unit, to)?;
    let counted = if from == COUNT_UNIT { "one" } else { from };
    Some(Rate {
        factor: size * rate.factor,
        approximate: false,
        basis: Some(format!("1 {counted} is {size} {unit} (the recipe)")),
    })
}

fn estimate(from: &str, to: &str, line: &str, weights: Option<&Weights>) -> Option<Rate> {
    let weights = weights?;
    let weigh = |unit: &str, line: &str| {
        grams(ONE, Some(unit), line, &weights.key, &weights.portions)
            .ok()
            .filter(|grams| *grams > 0.0)
    };
    let (from_grams, to_grams) = (weigh(from, line)?, weigh(to, "")?);
    let is_mass = |unit: &str| base_factor(unit).is_some_and(|(kind, _)| kind == Dimension::Mass);
    let parts: Vec<String> = [(from, from_grams), (to, to_grams)]
        .into_iter()
        .filter(|(unit, _)| !is_mass(unit))
        .map(|(unit, grams)| {
            let unit = if unit == COUNT_UNIT {
                weights.key.as_str()
            } else {
                unit
            };
            let grams = if grams < 10.0 {
                (grams * 10.0).round() / 10.0
            } else {
                grams.round()
            };
            format!("1 {unit} is about {grams} g")
        })
        .collect();
    Some(Rate {
        factor: from_grams / to_grams,
        approximate: true,
        basis: Some(format!("{} (USDA)", parts.join(", "))),
    })
}

// ---- Taking for a recipe ----

/// What a recipe line takes from one batch.
#[derive(Clone, Debug, PartialEq)]
pub struct Take {
    /// Which of the batches.
    pub batch: usize,
    /// In the batch's unit.
    pub taken: Quantity,
    pub left: Quantity,
    /// `taken` is an estimate.
    pub approximate: bool,
    /// How the units met, when it took more than arithmetic.
    pub basis: Option<String>,
}

/// What a recipe line takes from the batches of its food.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Taken {
    pub takes: Vec<Take>,
    /// What the batches didn't cover, in the line's unit.
    pub short: Option<Quantity>,
    /// Batches with an unknown amount. Nothing is taken from them.
    pub uncounted: Vec<usize>,
    /// Batches whose unit can't be compared with the line's.
    pub other_unit: Vec<usize>,
}

/// Takes `need` `unit` from batches of one food, in their order, and lowers their amounts.
pub fn take(need: Quantity, unit: &str, line: &str, batches: &mut [Stock]) -> Taken {
    let unit = norm_unit(unit);
    let mut out = Taken::default();
    let mut order: Vec<usize> = (0..batches.len()).collect();
    order.sort_by(|a, b| batches[*a].order_of_use(&batches[*b]));
    let mut need = need.as_f64();
    for at in order {
        let batch = &mut batches[at];
        if batch.is_empty() {
            continue;
        }
        let Some(have) = batch.quantity else {
            out.uncounted.push(at);
            continue;
        };
        let Some(rate) = batch.rate(&unit, line) else {
            out.other_unit.push(at);
            continue;
        };
        let Some(wanted) = Quantity::from_f64(need * rate.factor) else {
            out.other_unit.push(at);
            continue;
        };
        if wanted.is_zero() {
            need = 0.0;
            break;
        }
        let taken = wanted.min(have);
        let left = have.saturating_sub(taken);
        batch.quantity = Some(left);
        batch.approximate |= rate.approximate;
        need = if taken == wanted {
            0.0
        } else {
            need - taken.as_f64() / rate.factor
        };
        out.takes.push(Take {
            batch: at,
            taken,
            left,
            approximate: rate.approximate,
            basis: rate.basis,
        });
        if need <= 0.0 {
            break;
        }
    }
    out.short = Quantity::from_f64(need.max(0.0)).filter(|short| !short.is_zero());
    out
}

// ---- The ledger ----

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EventKind {
    Added,
    Used,
    Cooked,
    /// The owner said how much there is.
    Counted,
    /// The owner looked, and nothing had changed.
    Checked,
    ThrewOut,
    Moved,
    Opened,
    Edited,
    Removed,
    Restored,
    Undone,
}

impl EventKind {
    const ALL: [Self; 12] = [
        Self::Added,
        Self::Used,
        Self::Cooked,
        Self::Counted,
        Self::Checked,
        Self::ThrewOut,
        Self::Moved,
        Self::Opened,
        Self::Edited,
        Self::Removed,
        Self::Restored,
        Self::Undone,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Used => "used",
            Self::Cooked => "cooked",
            Self::Counted => "counted",
            Self::Checked => "checked",
            Self::ThrewOut => "threwOut",
            Self::Moved => "moved",
            Self::Opened => "opened",
            Self::Edited => "edited",
            Self::Removed => "removed",
            Self::Restored => "restored",
            Self::Undone => "undone",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == value)
    }

    /// It took some of the batch away.
    pub fn takes(self) -> bool {
        matches!(self, Self::Used | Self::Cooked | Self::ThrewOut)
    }

    fn sets_amount(self) -> bool {
        self.takes() || self == Self::Counted
    }

    fn sets_details(self) -> bool {
        matches!(self, Self::Moved | Self::Opened | Self::Edited)
    }
}

/// Everything about a batch that a change can alter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub name: String,
    pub quantity: Option<Quantity>,
    pub approximate: bool,
    pub unit: String,
    pub location: String,
    pub expires_on: Option<String>,
    pub opened_on: Option<String>,
    /// What one unit holds, as the owner entered it.
    pub each: Option<(Quantity, String)>,
    pub removed: bool,
}

/// One line of a batch's ledger.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub seq: i64,
    pub kind: EventKind,
    /// In thousandths of `unit`, negative when it took some. `None` when either amount wasn't
    /// known.
    pub change: Option<i64>,
    /// The batch's unit after it.
    pub unit: String,
    /// The change is an estimate.
    pub approximate: bool,
    /// The owner said that nothing was left ("All gone", "Threw it out"), not how much went.
    pub all: bool,
    /// The batch as it was then. `None` in a batch's first line, and in lines from before the
    /// ledger kept it.
    pub before: Option<Snapshot>,
    pub undone: bool,
}

impl Entry {
    /// The owner said what there is, so nothing older matters to the amount.
    fn settles(&self) -> Option<Refused> {
        match self.kind {
            EventKind::Counted => Some(Refused::CountedSince),
            kind if kind.takes() && self.all => Some(Refused::GoneSince),
            _ => None,
        }
    }
}

/// Why a line can't be taken back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Refused {
    AlreadyUndone,
    /// It changed nothing that could be put back.
    NothingToUndo,
    /// The owner counted the batch after it, so the amount is right as it is.
    CountedSince,
    /// The owner said after it that there was none left.
    GoneSince,
    /// Something later changed the same thing.
    ChangedSince,
    /// The batch isn't in the kitchen any more.
    Removed,
    /// From before the app kept what a change replaced.
    TooOld,
}

/// A batch's lines, oldest first, and how it is now.
struct Ledger<'a> {
    entries: &'a [Entry],
    now: &'a Snapshot,
}

impl Ledger<'_> {
    /// The batch right after a line was written.
    fn after(&self, at: usize) -> &Snapshot {
        self.entries[at + 1..]
            .iter()
            .find_map(|later| later.before.as_ref())
            .unwrap_or(self.now)
    }

    /// The details a line changed: name, place, two dates, and what one unit holds. A new unit
    /// always changes the last one: what a can holds says nothing about a bag.
    fn touched(&self, at: usize) -> [bool; 5] {
        let (entry, after) = (&self.entries[at], self.after(at));
        let Some(before) = &entry.before else {
            return [false; 5];
        };
        let details = entry.kind.sets_details();
        let counted = entry.kind == EventKind::Counted;
        [
            details && before.name != after.name,
            details && before.location != after.location,
            details && before.expires_on != after.expires_on,
            details && before.opened_on != after.opened_on,
            (details || counted) && before.each != after.each
                || counted && before.unit != after.unit,
        ]
    }

    /// The batch as the lines that still stand make it, leaving out `without`. A line's own
    /// `before` is no guide to that: something older may have been undone since. An amount that
    /// can't be told any more, such as 100 g taken from what is unknown again, is unknown.
    fn replay(&self, without: usize) -> Snapshot {
        let stands = |at: usize| at != without && !self.entries[at].undone;
        // The lines without a `before` are part of what the later ones began with.
        let begun = self
            .entries
            .iter()
            .rposition(|entry| entry.before.is_none());
        let first = match begun {
            Some(at) => Some(self.after(at)),
            None => self.entries.first().and_then(|entry| entry.before.as_ref()),
        };
        let mut state = first.unwrap_or(self.now).clone();
        // Below zero when more was used than there turns out to have been. It stays there, so
        // that undoing that use later gives back only what there was.
        let mut milli = state.quantity.map(Quantity::milli);
        let taken = |entry: &Entry, unit: &str| {
            let taken = Quantity::from_milli(-entry.change?)?.convert(&entry.unit, unit)?;
            Some(taken.milli())
        };
        let start = begun.map_or(0, |at| at + 1);
        for (at, entry) in self.entries[..start].iter().enumerate() {
            if stands(at) {
                continue;
            }
            if entry.kind == EventKind::Added {
                state.removed = true;
                continue;
            }
            milli = milli
                .zip(taken(entry, &state.unit))
                .map(|(have, back)| have + back);
        }
        for (at, entry) in self.entries.iter().enumerate().skip(start) {
            if !stands(at) {
                continue;
            }
            let after = self.after(at);
            match entry.kind {
                EventKind::Counted => {
                    milli = after.quantity.map(Quantity::milli);
                    state.unit.clone_from(&after.unit);
                    state.approximate = after.approximate;
                }
                // However much that was.
                kind if kind.takes() && entry.all => milli = Some(0),
                kind if kind.takes() => match entry.change {
                    Some(0) => {}
                    _ => {
                        milli = milli
                            .zip(taken(entry, &state.unit))
                            .map(|(have, gone)| have - gone);
                        state.approximate |= entry.approximate;
                    }
                },
                EventKind::Removed | EventKind::Restored => state.removed = after.removed,
                _ => {}
            }
            let [name, location, expires_on, opened_on, each] = self.touched(at);
            if name {
                state.name.clone_from(&after.name);
            }
            if location {
                state.location.clone_from(&after.location);
            }
            if expires_on {
                state.expires_on.clone_from(&after.expires_on);
            }
            if opened_on {
                state.opened_on.clone_from(&after.opened_on);
            }
            if each {
                state.each.clone_from(&after.each);
            }
        }
        state.quantity = milli.and_then(|milli| Quantity::from_milli(milli.max(0)));
        state.approximate &= state.quantity.is_some_and(|quantity| !quantity.is_zero());
        state
    }
}

/// The batch after taking back the line `seq` of its ledger (`entries`, oldest first): what the
/// lines that still stand make it.
pub fn undo(entries: &[Entry], seq: i64, now: &Snapshot) -> Result<Snapshot, Refused> {
    let at = entries
        .iter()
        .position(|entry| entry.seq == seq)
        .ok_or(Refused::NothingToUndo)?;
    let entry = &entries[at];
    if entry.undone {
        return Err(Refused::AlreadyUndone);
    }
    let ledger = Ledger { entries, now };
    // A change and its undoing cancel out.
    let later = || {
        (at + 1..entries.len())
            .filter(|at| !entries[*at].undone && entries[*at].kind != EventKind::Undone)
    };
    let later_kind = |found: fn(EventKind) -> bool| later().any(|at| found(entries[at].kind));
    match entry.kind {
        kind if kind.sets_amount() || kind.sets_details() => {
            if now.removed {
                return Err(Refused::Removed);
            }
            if kind.sets_amount()
                && let Some(settled) = later().rev().find_map(|at| entries[at].settles())
            {
                return Err(settled);
            }
            if entry.before.is_none() && entry.change.is_none() {
                return Err(Refused::TooOld);
            }
            let touched = ledger.touched(at);
            let again = |later: usize| {
                let mut both = touched.into_iter().zip(ledger.touched(later));
                both.any(|(this, later)| this && later)
            };
            if later().any(again) {
                return Err(Refused::ChangedSince);
            }
        }
        EventKind::Added | EventKind::Restored => {
            if now.removed {
                return Err(Refused::Removed);
            }
            if later_kind(|kind| kind != EventKind::Checked) {
                return Err(Refused::ChangedSince);
            }
        }
        EventKind::Removed if now.removed => {
            if later_kind(|kind| matches!(kind, EventKind::Removed | EventKind::Restored)) {
                return Err(Refused::ChangedSince);
            }
        }
        _ => return Err(Refused::NothingToUndo),
    }
    Ok(ledger.replay(at))
}

#[cfg(test)]
mod any_order;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fdc::PortionKind;

    fn q(value: f64) -> Quantity {
        Quantity::from_f64(value).unwrap()
    }

    fn batch(name: &str, quantity: f64, unit: &str) -> Stock {
        Stock::new(name, None, Some(q(quantity)), unit).unwrap()
    }

    fn portion(kind: PortionKind, unit: &str, grams: f64) -> Portion {
        Portion {
            kind,
            unit: Some(unit.to_owned()),
            descriptor: None,
            grams_per_unit: grams,
            sequence: 1,
        }
    }

    fn garlic() -> Option<Arc<Weights>> {
        Some(Arc::new(Weights {
            key: "garlic".to_owned(),
            portions: vec![
                portion(PortionKind::Count, "clove", 3.0),
                portion(PortionKind::Volume, "tsp", 2.8),
            ],
        }))
    }

    #[test]
    fn a_unit_that_is_the_foods_own_name_counts_it() {
        let taken = |name: &str, unit: &str, asked: &str| {
            take(q(4.0), asked, "", &mut [batch(name, 10.0, unit)])
        };
        for (unit, asked) in [("each", "thighs"), ("thighs", "each"), ("thigh", "thigh")] {
            let taken = taken("Chicken thighs", unit, asked);
            assert_eq!(taken.takes[0].left, q(6.0));
            assert!(!taken.takes[0].approximate);
        }
        assert_eq!(taken("Garlic", "head", "cloves").other_unit, [0]);
    }

    #[test]
    fn opened_and_soonest_batches_go_first() {
        let dated = |id: &str, opened: Option<&str>, expires: Option<&str>, added: &str| Stock {
            id: id.to_owned(),
            opened_on: opened.map(str::to_owned),
            expires_on: expires.map(str::to_owned),
            added_at: added.to_owned(),
            ..batch("Milk", 1.0, "l")
        };
        let mut batches = vec![
            dated("undated-new", None, None, "2026-12-05"),
            dated("later", None, Some("2026-12-30"), "2026-12-01"),
            dated("undated-old", None, None, "2026-12-01"),
            dated("sooner", None, Some("2026-12-26"), "2026-12-04"),
            dated("opened", Some("2026-12-20"), None, "2026-12-06"),
        ];
        let taken = take(q(5.0), "l", "5 l milk", &mut batches);
        let used: Vec<&str> = taken
            .takes
            .iter()
            .map(|take| batches[take.batch].id.as_str())
            .collect();
        assert_eq!(
            used,
            ["opened", "sooner", "later", "undated-old", "undated-new"]
        );
        assert_eq!(taken.short, None);
    }

    #[test]
    fn too_little_takes_what_is_there_and_says_what_was_short() {
        let mut eggs = [batch("Eggs", 2.0, "each")];
        let taken = take(q(4.0), "each", "4 eggs", &mut eggs);
        assert_eq!(taken.takes[0].taken, q(2.0));
        assert_eq!(taken.short, Some(q(2.0)));
        assert!(eggs[0].is_empty());
        // Nothing left to take a second time.
        let again = take(q(1.0), "each", "1 egg", &mut eggs);
        assert_eq!((again.takes.len(), again.short), (0, Some(q(1.0))));
    }

    #[test]
    fn an_unknown_amount_is_never_taken_from_or_read_as_zero() {
        let some = Stock::new("Flour", None, None, "g").unwrap();
        let mut batches = [some, batch("Flour", 100.0, "g")];
        let taken = take(q(300.0), "g", "300 g flour", &mut batches);
        assert_eq!(taken.uncounted, [0]);
        assert_eq!(taken.takes[0].taken, q(100.0));
        assert_eq!(taken.short, Some(q(200.0)));
        assert_eq!(batches[0].quantity, None);
        assert!(!batches[0].is_empty());
    }

    #[test]
    fn units_meet_through_the_batch_the_line_or_usda_and_say_so() {
        // The owner's own size.
        let mut cans = [Stock {
            size: Some(Size {
                amount: q(400.0),
                unit: "g".to_owned(),
                source: SizeSource::Owner,
            }),
            ..batch("Tomatoes", 3.0, "can")
        }];
        let taken = take(q(600.0), "g", "600 g tomatoes", &mut cans);
        assert_eq!(taken.takes[0].taken, q(1.5));
        assert!(!taken.takes[0].approximate);
        assert_eq!(
            taken.takes[0].basis.as_deref(),
            Some("1 can is 400 g (you entered it)")
        );
        assert_eq!(cans[0].quantity, Some(q(1.5)));

        // The size on the line, whatever USDA says.
        let mut beans = [batch("Black beans", 1000.0, "g")];
        let taken = take(q(2.0), "can", "2 (15 oz) cans black beans", &mut beans);
        assert_eq!(taken.takes[0].taken, q(850.486));
        assert!(!taken.takes[0].approximate);
        assert_eq!(
            taken.takes[0].basis.as_deref(),
            Some("1 can is 15 oz (the recipe)")
        );

        // USDA's average, marked as one, in both directions.
        let mut grams = [Stock {
            weights: garlic(),
            ..batch("Garlic", 60.0, "g")
        }];
        let taken = take(q(2.0), "cloves", "2 cloves garlic", &mut grams);
        assert_eq!(taken.takes[0].taken, q(6.0));
        assert!(taken.takes[0].approximate && grams[0].approximate);
        assert_eq!(
            taken.takes[0].basis.as_deref(),
            Some("1 clove is about 3 g (USDA)")
        );
        let mut cloves = [Stock {
            weights: garlic(),
            ..batch("Garlic", 10.0, "cloves")
        }];
        let taken = take(q(6.0), "g", "6 g garlic", &mut cloves);
        assert_eq!(taken.takes[0].taken, q(2.0));

        // A head isn't a USDA portion, so nothing is guessed.
        let mut head = [Stock {
            weights: garlic(),
            ..batch("Garlic", 1.0, "head")
        }];
        let taken = take(q(2.0), "clove", "2 cloves garlic", &mut head);
        assert_eq!(
            (taken.other_unit.as_slice(), taken.takes.len()),
            (&[0][..], 0)
        );
        assert_eq!(head[0].quantity, Some(q(1.0)));
        // Until the owner says what one is.
        head[0].size = Some(Size {
            amount: q(10.0),
            unit: "clove".to_owned(),
            source: SizeSource::Owner,
        });
        let taken = take(q(2.0), "clove", "2 cloves garlic", &mut head);
        assert_eq!(taken.takes[0].taken, q(0.2));
    }

    #[test]
    fn one_line_can_take_from_batches_in_different_units() {
        let mut batches = [
            Stock {
                expires_on: Some("2026-12-25".to_owned()),
                ..batch("Butter", 0.25, "lb")
            },
            batch("Butter", 500.0, "g"),
        ];
        let taken = take(q(200.0), "g", "200 g butter", &mut batches);
        assert_eq!(
            taken.takes.iter().map(|t| t.taken).collect::<Vec<_>>(),
            [q(0.25), q(86.602)]
        );
        assert_eq!(taken.short, None);
    }

    // ---- Undo ----

    fn state(quantity: f64) -> Snapshot {
        Snapshot {
            name: "Rice".to_owned(),
            quantity: Some(q(quantity)),
            approximate: false,
            unit: "g".to_owned(),
            location: "pantry".to_owned(),
            expires_on: None,
            opened_on: None,
            each: None,
            removed: false,
        }
    }

    fn entry(seq: i64, kind: EventKind, before: f64, after: f64) -> Entry {
        Entry {
            seq,
            kind,
            change: Some(((after - before) * 1000.0) as i64),
            unit: "g".to_owned(),
            approximate: false,
            all: false,
            before: Some(state(before)),
            undone: false,
        }
    }

    /// A batch's first line.
    fn added(quantity: f64) -> Entry {
        Entry {
            before: None,
            ..entry(1, EventKind::Added, 0.0, quantity)
        }
    }

    #[test]
    fn undoing_a_use_gives_back_exactly_what_it_took_and_keeps_later_uses() {
        let ledger = [
            added(500.0),
            entry(2, EventKind::Cooked, 500.0, 300.0),
            entry(3, EventKind::Used, 300.0, 250.0),
        ];
        assert_eq!(undo(&ledger, 2, &state(250.0)), Ok(state(450.0)));
        assert_eq!(undo(&ledger, 3, &state(250.0)), Ok(state(300.0)));
        let mut done = ledger.to_vec();
        done[1].undone = true;
        assert_eq!(
            undo(&done, 2, &state(450.0)),
            Err(Refused::AlreadyUndone),
            "once only"
        );
        assert_eq!(undo(&ledger, 1, &state(250.0)), Err(Refused::ChangedSince));
        // The older one first: what stood before the newer one isn't what comes back.
        let undone = entry(4, EventKind::Undone, 250.0, 450.0);
        done.push(undone);
        assert_eq!(undo(&done, 3, &state(450.0)), Ok(state(500.0)));
    }

    #[test]
    fn a_later_count_wins_until_it_is_undone_itself() {
        let mut ledger = [
            entry(1, EventKind::Cooked, 500.0, 300.0),
            entry(2, EventKind::Counted, 300.0, 350.0),
            entry(3, EventKind::Used, 350.0, 320.0),
        ];
        assert_eq!(undo(&ledger, 1, &state(320.0)), Err(Refused::CountedSince));
        // Undoing the count keeps the use after it.
        assert_eq!(undo(&ledger, 2, &state(320.0)), Ok(state(270.0)));
        ledger[1].undone = true;
        assert_eq!(undo(&ledger, 1, &state(270.0)), Ok(state(470.0)));
    }

    #[test]
    fn a_use_of_more_than_there_was_gives_back_only_what_there_was() {
        // 300, counted as 350, of which 330 were used. Without the count that is 30 too many.
        let ledger = [
            added(300.0),
            entry(2, EventKind::Counted, 300.0, 350.0),
            entry(3, EventKind::Used, 350.0, 20.0),
        ];
        assert_eq!(undo(&ledger, 2, &state(20.0)), Ok(state(0.0)));
        let mut done = ledger.to_vec();
        done[1].undone = true;
        done.push(entry(4, EventKind::Undone, 20.0, 0.0));
        assert_eq!(undo(&done, 3, &state(0.0)), Ok(state(300.0)));
    }

    #[test]
    fn all_gone_settles_it_until_it_is_undone_itself() {
        let gone = Entry {
            all: true,
            ..entry(3, EventKind::ThrewOut, 400.0, 0.0)
        };
        let mut ledger = vec![added(500.0), entry(2, EventKind::Used, 500.0, 400.0), gone];
        assert_eq!(undo(&ledger, 2, &state(0.0)), Err(Refused::GoneSince));
        assert_eq!(undo(&ledger, 3, &state(0.0)), Ok(state(400.0)));
        ledger[2].undone = true;
        ledger.push(entry(4, EventKind::Undone, 0.0, 400.0));
        assert_eq!(undo(&ledger, 2, &state(400.0)), Ok(state(500.0)));
        // Using up the last of it by amount says nothing about the rest.
        let last = [
            added(500.0),
            entry(2, EventKind::Used, 500.0, 400.0),
            entry(3, EventKind::Used, 400.0, 0.0),
        ];
        assert_eq!(undo(&last, 2, &state(0.0)), Ok(state(100.0)));
    }

    #[test]
    fn an_estimate_leaves_with_the_use_that_made_it() {
        let about = |quantity| Snapshot {
            approximate: true,
            ..state(quantity)
        };
        let ledger = [
            added(500.0),
            Entry {
                approximate: true,
                ..entry(2, EventKind::Cooked, 500.0, 400.0)
            },
            Entry {
                before: Some(about(400.0)),
                ..entry(3, EventKind::Used, 400.0, 300.0)
            },
        ];
        assert_eq!(undo(&ledger, 2, &about(300.0)), Ok(state(400.0)));
        assert_eq!(undo(&ledger, 3, &about(300.0)), Ok(about(400.0)));
    }

    #[test]
    fn a_unit_comes_back_with_its_count_and_what_one_holds() {
        let cans = Snapshot {
            unit: "can".to_owned(),
            each: Some((q(400.0), "g".to_owned())),
            ..state(3.0)
        };
        let ledger = [
            added(3.0),
            Entry {
                change: None,
                before: Some(cans.clone()),
                ..entry(2, EventKind::Counted, 3.0, 900.0)
            },
            entry(3, EventKind::Used, 900.0, 800.0),
        ];
        // 3 cans without 100 g is an amount nobody knows.
        let some = Snapshot {
            quantity: None,
            ..cans.clone()
        };
        assert_eq!(undo(&ledger, 2, &state(800.0)), Ok(some));
        assert_eq!(undo(&ledger[..2], 2, &state(900.0)), Ok(cans));
    }

    #[test]
    fn unknown_amounts_come_back_as_unknown() {
        let some = Snapshot {
            quantity: None,
            ..state(0.0)
        };
        let gone = Entry {
            change: None,
            all: true,
            before: Some(some.clone()),
            ..entry(1, EventKind::Used, 0.0, 0.0)
        };
        assert_eq!(
            undo(std::slice::from_ref(&gone), 1, &state(0.0)),
            Ok(some.clone())
        );
        // 50 g taken from a count since leave an amount that isn't known.
        let mut counted = [
            gone,
            entry(2, EventKind::Counted, 0.0, 200.0),
            entry(3, EventKind::Used, 200.0, 150.0),
            entry(4, EventKind::Undone, 150.0, 0.0),
        ];
        counted[1].undone = true;
        assert_eq!(undo(&counted, 1, &state(0.0)), Ok(some));
    }

    #[test]
    fn details_are_undone_apart_from_the_amount() {
        let moved = Entry {
            change: None,
            ..entry(1, EventKind::Moved, 500.0, 500.0)
        };
        let used = entry(2, EventKind::Used, 500.0, 400.0);
        let now = Snapshot {
            location: "freezer".to_owned(),
            ..state(400.0)
        };
        assert_eq!(undo(&[moved.clone(), used], 1, &now), Ok(state(400.0)));
        // Opening it since is something else; moving it again isn't.
        let later = |kind| Entry {
            before: Some(Snapshot {
                location: "fridge".to_owned(),
                ..state(500.0)
            }),
            change: None,
            ..entry(2, kind, 500.0, 500.0)
        };
        let opened = Snapshot {
            location: "fridge".to_owned(),
            opened_on: Some("2026-12-20".to_owned()),
            ..state(500.0)
        };
        assert_eq!(
            undo(&[moved.clone(), later(EventKind::Opened)], 1, &opened),
            Ok(Snapshot {
                opened_on: Some("2026-12-20".to_owned()),
                ..state(500.0)
            })
        );
        assert_eq!(
            undo(&[moved, later(EventKind::Moved)], 1, &now),
            Err(Refused::ChangedSince)
        );
    }

    #[test]
    fn removed_batches_and_old_lines_are_left_alone() {
        let gone = Snapshot {
            removed: true,
            ..state(300.0)
        };
        let cooked = entry(1, EventKind::Cooked, 500.0, 300.0);
        let removed = entry(2, EventKind::Removed, 300.0, 300.0);
        let ledger = [cooked, removed];
        assert_eq!(undo(&ledger, 1, &gone), Err(Refused::Removed));
        assert_eq!(undo(&ledger, 2, &gone), Ok(state(300.0)));
        // An older removal can't bring back what was removed again.
        let twice = [
            entry(1, EventKind::Removed, 300.0, 300.0),
            Entry {
                before: Some(gone.clone()),
                ..entry(2, EventKind::Restored, 300.0, 300.0)
            },
            entry(3, EventKind::Removed, 300.0, 300.0),
        ];
        assert_eq!(undo(&twice, 1, &gone), Err(Refused::ChangedSince));

        // From before the ledger kept the batch: a certain change can still be taken back.
        let old = |change| Entry {
            change,
            before: None,
            ..entry(1, EventKind::Cooked, 0.0, 0.0)
        };
        assert_eq!(
            undo(&[old(Some(-200_000))], 1, &state(300.0)),
            Ok(state(500.0))
        );
        assert_eq!(undo(&[old(None)], 1, &state(300.0)), Err(Refused::TooOld));
    }

    #[test]
    fn undoing_an_add_removes_the_batch_only_while_nothing_else_happened() {
        let added = added(500.0);
        let checked = entry(2, EventKind::Checked, 500.0, 500.0);
        assert_eq!(
            undo(&[added, checked.clone()], 1, &state(500.0)),
            Ok(Snapshot {
                removed: true,
                ..state(500.0)
            })
        );
        assert_eq!(
            undo(&[checked], 2, &state(500.0)),
            Err(Refused::NothingToUndo)
        );
    }
}
