//! Many random changes to a few batches, undone in random order. What was asked for is kept beside
//! the ledger, so that what a batch should be never comes from the ledger's own snapshots.

use super::*;
use crate::fdc::PortionKind;

/// SplitMix64: the same numbers for the same seed.
struct Dice(u64);

impl Dice {
    fn below(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % sides as u64) as usize
    }

    fn pick<'a, T>(&mut self, from: &'a [T]) -> &'a T {
        &from[self.below(from.len())]
    }
}

/// What the owner did, in the owner's terms.
#[derive(Clone, Debug, PartialEq)]
enum Did {
    Took {
        amount: Quantity,
        unit: String,
        about: bool,
    },
    /// Some of an amount that wasn't known.
    TookSome,
    /// All of an amount that wasn't known.
    TookAll,
    Counted {
        amount: Option<Quantity>,
        about: bool,
        unit: String,
    },
    Moved(String),
    Opened(String),
    Dated(String),
    Named(String),
    Sized(Option<(Quantity, String)>),
    Looked,
    Removed(bool),
}

#[derive(Debug)]
struct Batch {
    start: Snapshot,
    now: Snapshot,
    lines: Vec<Entry>,
    /// Beside each line; `None` for the undoing of one.
    did: Vec<Option<Did>>,
}

impl Batch {
    fn new(quantity: Option<Quantity>, unit: &str) -> Self {
        let start = Snapshot {
            name: "Garlic".to_owned(),
            quantity,
            approximate: false,
            unit: unit.to_owned(),
            location: "pantry".to_owned(),
            expires_on: None,
            opened_on: None,
            each: None,
            removed: false,
        };
        let mut batch = Self {
            now: start.clone(),
            start: start.clone(),
            lines: Vec::new(),
            did: Vec::new(),
        };
        batch.write(EventKind::Added, start, false, Some(Did::Looked));
        batch.lines[0].before = None;
        batch
    }

    /// As the server records a line.
    fn write(&mut self, kind: EventKind, next: Snapshot, approximate: bool, did: Option<Did>) {
        let held = self
            .now
            .quantity
            .and_then(|held| held.convert(&self.now.unit, &next.unit));
        self.lines.push(Entry {
            seq: self.lines.len() as i64 + 1,
            kind,
            change: held
                .zip(next.quantity)
                .map(|(held, now)| now.milli() - held.milli()),
            unit: next.unit.clone(),
            approximate,
            before: Some(self.now.clone()),
            undone: false,
        });
        self.now = next;
        self.did.push(did);
    }

    /// What the changes that still stand make of it.
    fn expected(&self) -> Snapshot {
        let mut is = self.start.clone();
        let mut milli = is.quantity.map(Quantity::milli);
        for (line, did) in self.lines.iter().zip(&self.did) {
            let Some(did) = did.as_ref().filter(|_| !line.undone) else {
                continue;
            };
            match did {
                Did::Took { amount, .. } if amount.is_zero() => {}
                Did::Took {
                    amount,
                    unit,
                    about,
                } => {
                    let taken = amount.convert(unit, &is.unit);
                    milli = milli.zip(taken).map(|(have, taken)| have - taken.milli());
                    is.approximate |= about;
                }
                Did::TookSome => milli = None,
                Did::TookAll => milli = Some(0),
                Did::Counted {
                    amount,
                    about,
                    unit,
                } => {
                    if *unit != is.unit {
                        is.each = None;
                    }
                    milli = amount.map(Quantity::milli);
                    is.approximate = *about;
                    is.unit.clone_from(unit);
                }
                Did::Moved(to) => is.location.clone_from(to),
                Did::Opened(on) => is.opened_on = Some(on.clone()),
                Did::Dated(on) => is.expires_on = Some(on.clone()),
                Did::Named(name) => is.name.clone_from(name),
                Did::Sized(each) => is.each.clone_from(each),
                Did::Looked => {}
                Did::Removed(removed) => is.removed = *removed,
            }
        }
        is.quantity = milli.map(|milli| Quantity::from_milli(milli.max(0)).unwrap());
        is.approximate &= is.quantity.is_some_and(|quantity| !quantity.is_zero());
        is
    }

    fn check(&self, seed: u64) {
        assert_eq!(self.now, self.expected(), "seed {seed}: {}", self.story());
    }

    fn stock(&self) -> Option<Stock> {
        let batch = &self.now;
        let mut stock = Stock::new(&batch.name, None, batch.quantity, &batch.unit)?;
        stock.approximate = batch.approximate;
        stock.size = batch.each.clone().map(|(amount, unit)| Size {
            amount,
            unit,
            source: SizeSource::Owner,
        });
        stock.weights = Some(Arc::new(Weights {
            key: "garlic".to_owned(),
            portions: vec![Portion {
                kind: PortionKind::Count,
                unit: Some("clove".to_owned()),
                descriptor: None,
                grams_per_unit: 3.0,
                sequence: 1,
            }],
        }));
        (!batch.removed).then_some(stock)
    }

    fn took(&mut self, kind: EventKind, take: &Take) {
        let next = Snapshot {
            quantity: Some(take.left),
            approximate: (self.now.approximate || take.approximate) && !take.left.is_zero(),
            ..self.now.clone()
        };
        let did = Did::Took {
            amount: take.taken,
            unit: self.now.unit.clone(),
            about: take.approximate,
        };
        self.write(kind, next, take.approximate, Some(did));
    }

    fn change(&mut self, dice: &mut Dice) {
        let now = self.now.clone();
        if now.removed {
            if dice.below(2) == 0 {
                let next = Snapshot {
                    removed: false,
                    ..now
                };
                self.write(EventKind::Restored, next, false, Some(Did::Removed(false)));
            }
            return;
        }
        let day = format!("2026-12-{:02}", dice.below(28) + 1);
        let mut next = now.clone();
        let (kind, did) = match dice.below(16) {
            0..=4 => {
                let unit = *dice.pick(&["g", "g", "oz", "clove", "can"]);
                let need = Quantity::from_milli(dice.below(200_000) as i64 + 1).unwrap();
                let Some(stock) = self.stock() else { return };
                let taken = take(need, unit, "", &mut [stock]);
                match taken.takes.first() {
                    Some(taken) => return self.took(EventKind::Used, taken),
                    None if now.quantity.is_none() => (EventKind::Used, Did::TookSome),
                    None => return,
                }
            }
            5 => {
                next.quantity = Some(Quantity::ZERO);
                next.approximate = false;
                let did = match now.quantity {
                    None => Did::TookAll,
                    Some(amount) => Did::Took {
                        amount,
                        unit: now.unit.clone(),
                        about: false,
                    },
                };
                (EventKind::ThrewOut, did)
            }
            6..=8 => {
                let amount = Quantity::from_milli(dice.below(500_000) as i64);
                next.quantity = amount.filter(|_| dice.below(5) > 0);
                next.approximate =
                    next.quantity.is_some_and(|q| !q.is_zero()) && dice.below(3) == 0;
                if dice.below(3) == 0 {
                    (*dice.pick(&["g", "kg", "lb", "clove", "can"])).clone_into(&mut next.unit);
                }
                if next.unit != now.unit {
                    next.each = None;
                }
                let did = Did::Counted {
                    amount: next.quantity,
                    about: next.approximate,
                    unit: next.unit.clone(),
                };
                (EventKind::Counted, did)
            }
            9 => {
                (*dice.pick(&["pantry", "fridge", "freezer"])).clone_into(&mut next.location);
                (EventKind::Moved, Did::Moved(next.location.clone()))
            }
            10 => {
                next.opened_on = Some(day.clone());
                (EventKind::Opened, Did::Opened(day))
            }
            11 => {
                next.expires_on = Some(day.clone());
                (EventKind::Edited, Did::Dated(day))
            }
            12 => {
                (*dice.pick(&["Garlic", "Fresh garlic"])).clone_into(&mut next.name);
                (EventKind::Edited, Did::Named(next.name.clone()))
            }
            13 => {
                let holds = Quantity::from_milli(dice.below(400_000) as i64 + 1).unwrap();
                next.each = (dice.below(4) > 0).then(|| (holds, "g".to_owned()));
                (EventKind::Edited, Did::Sized(next.each.clone()))
            }
            14 => (EventKind::Checked, Did::Looked),
            _ => {
                next.removed = true;
                (EventKind::Removed, Did::Removed(true))
            }
        };
        // An edit that changes nothing isn't recorded.
        let edits = kind.sets_details() || kind == EventKind::Counted;
        if !edits || next != now {
            let about = next.approximate && kind == EventKind::Counted;
            self.write(kind, next, about, Some(did));
        }
    }

    /// Takes a line back, or checks that there was a reason not to.
    fn undo(&mut self, seq: i64, seed: u64) -> Result<(), Refused> {
        let at = seq as usize - 1;
        match undo(&self.lines, seq, &self.now) {
            Ok(next) => {
                self.lines[at].undone = true;
                self.write(EventKind::Undone, next, false, None);
                self.check(seed);
                Ok(())
            }
            Err(why) => {
                let entry = &self.lines[at];
                let later: Vec<&Entry> = self.lines[at + 1..]
                    .iter()
                    .filter(|line| !line.undone && line.kind != EventKind::Undone)
                    .collect();
                let since = |found: fn(EventKind) -> bool| later.iter().any(|l| found(l.kind));
                let fair = match why {
                    Refused::Removed => self.now.removed,
                    Refused::CountedSince => {
                        entry.kind.sets_amount() && since(|kind| kind == EventKind::Counted)
                    }
                    Refused::ChangedSince if entry.kind == EventKind::Restored => {
                        since(|kind| kind != EventKind::Checked)
                    }
                    Refused::ChangedSince if entry.kind == EventKind::Removed => {
                        since(|kind| kind == EventKind::Restored)
                    }
                    Refused::ChangedSince => {
                        !entry.kind.takes()
                            && since(|kind| kind.sets_details() || kind == EventKind::Counted)
                    }
                    // It was restored since.
                    Refused::NothingToUndo => since(|kind| kind == EventKind::Restored),
                    _ => false,
                };
                assert!(fair, "seed {seed}: {why:?} for {seq} of {}", self.story());
                Err(why)
            }
        }
    }

    /// For a failure: each line, whether it was undone, and what was asked for.
    fn story(&self) -> String {
        let lines = self.lines.iter().zip(&self.did).map(|(line, did)| {
            let undone = if line.undone { " (undone)" } else { "" };
            let change = (line.change, &line.unit);
            format!("{} {:?}{undone} {change:?} {did:?}", line.seq, line.kind)
        });
        let lines: Vec<String> = lines.collect();
        format!("{:?}\n{}\n{:?}", self.start, lines.join("\n"), self.now)
    }

    /// The lines that changed something and still stand, without the first.
    fn standing(&self) -> Vec<i64> {
        self.lines[1..]
            .iter()
            .filter(|line| {
                !line.undone && !matches!(line.kind, EventKind::Undone | EventKind::Checked)
            })
            .map(|line| line.seq)
            .collect()
    }
}

/// A recipe's line takes from several batches at once.
fn cook(batches: &mut [Batch], dice: &mut Dice) -> Vec<(usize, i64)> {
    let (which, mut stocks): (Vec<usize>, Vec<Stock>) = batches
        .iter()
        .enumerate()
        .filter_map(|(at, batch)| Some((at, batch.stock()?)))
        .unzip();
    let mut took = Vec::new();
    for _ in 0..=dice.below(2) {
        let need = Quantity::from_milli(dice.below(400_000) as i64 + 1).unwrap();
        let unit = *dice.pick(&["g", "clove", "lb"]);
        for take in take(need, unit, "", &mut stocks).takes {
            let batch = &mut batches[which[take.batch]];
            batch.took(EventKind::Cooked, &take);
            took.push((which[take.batch], batch.lines.len() as i64));
        }
    }
    took
}

#[test]
fn undone_in_any_order_a_batch_is_what_the_lines_that_stand_make_it() {
    let (mut undone, mut refused) = (0, 0);
    for seed in 0..400 {
        let mut dice = Dice(seed);
        let amount = |milli| Quantity::from_milli(milli);
        let mut batches = [
            Batch::new(amount(500_000), "g"),
            Batch::new(amount(1_250), "lb"),
            Batch::new(amount(40_000), "clove"),
            Batch::new(None, "g"),
        ];
        let mut cooks: Vec<Vec<(usize, i64)>> = Vec::new();
        let mut count = |result: Result<(), Refused>| match result {
            Ok(()) => undone += 1,
            Err(_) => refused += 1,
        };
        for _ in 0..80 {
            match dice.below(10) {
                0..=4 => {
                    let at = dice.below(batches.len());
                    batches[at].change(&mut dice);
                }
                5 => cooks.push(cook(&mut batches, &mut dice)),
                6 if !cooks.is_empty() => {
                    let at = dice.below(cooks.len());
                    for (at, seq) in cooks.swap_remove(at) {
                        if !batches[at].lines[seq as usize - 1].undone {
                            count(batches[at].undo(seq, seed));
                        }
                    }
                }
                _ => {
                    let at = dice.below(batches.len());
                    let standing = batches[at].standing();
                    if !standing.is_empty() {
                        count(batches[at].undo(*dice.pick(&standing), seed));
                    }
                }
            }
            batches.iter().for_each(|batch| batch.check(seed));
        }
        // All of it, in any order. What has to wait for something later gets another turn.
        for batch in &mut batches {
            loop {
                let mut standing = batch.standing();
                if standing.is_empty() {
                    break;
                }
                let mut any = false;
                while !standing.is_empty() {
                    let seq = standing.swap_remove(dice.below(standing.len()));
                    let result = batch.undo(seq, seed);
                    any |= result.is_ok();
                    count(result);
                }
                assert!(
                    any,
                    "seed {seed}: nothing can be undone in {}",
                    batch.story()
                );
            }
            assert_eq!(batch.now, batch.start, "seed {seed}");
        }
    }
    assert!(
        undone > 5_000 && refused > 500,
        "{undone} undone, {refused} refused"
    );
}
