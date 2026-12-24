//! The sizes of what a place has. An empty list means the owner hasn't said, never "none":
//! whether something is there at all is `Location::equipment`.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::Units;
use crate::exercises::ExerciseEquipment;

/// How many different sizes one kind of gear can list at one place.
pub const MAX_SIZES: usize = 60;
pub const MAX_PIECES: u8 = 40;
/// The heaviest single dumbbell, kettlebell, bar, plate or vest, in pounds.
pub const MAX_PIECE_LB: f64 = 300.0;

/// The international pound.
const KG_PER_LB: f64 = 0.453_592_37;

impl Units {
    pub fn to_lb(self, weight: f64) -> f64 {
        match self {
            Self::Lb => weight,
            Self::Kg => weight / KG_PER_LB,
        }
    }
}

/// One weight as it is printed on the piece, and how many of it there are.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Piece {
    pub weight: f64,
    pub unit: Units,
    /// Single pieces, so a pair is 2. `None` when the owner hasn't said.
    #[serde(default)]
    pub count: Option<u8>,
}

/// Dumbbells in even steps: a gym's rack, or handles whose weight is set.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeightRange {
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub unit: Units,
    /// The same handles for every weight, so only one weight at a time. A rack has them all.
    pub adjustable: bool,
    /// Handles, or dumbbells of each weight on a rack. `None` when the owner hasn't said.
    #[serde(default)]
    pub count: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BarKind {
    Barbell,
    EzBar,
    PlasticBarbell,
}

impl BarKind {
    pub fn equipment(self) -> ExerciseEquipment {
        match self {
            Self::Barbell => ExerciseEquipment::Barbell,
            Self::EzBar => ExerciseEquipment::EzBar,
            Self::PlasticBarbell => ExerciseEquipment::PlasticBarbell,
        }
    }
}

/// A bar's own weight, without plates.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bar {
    pub kind: BarKind,
    #[serde(flatten)]
    pub piece: Piece,
}

/// Bands have no weight that holds over their stretch, so they go by how strong they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BandLevel {
    ExtraLight,
    Light,
    Medium,
    Heavy,
    ExtraHeavy,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Vest {
    /// Fully loaded.
    pub weight: f64,
    pub unit: Units,
    /// What can be taken off at a time. `None` when its weight is fixed or the owner hasn't said.
    #[serde(default)]
    pub step: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GearSizes {
    /// Fixed dumbbells.
    pub dumbbells: Vec<Piece>,
    /// Beside the fixed ones, not instead of them.
    pub dumbbell_range: Option<WeightRange>,
    pub kettlebells: Vec<Piece>,
    pub bars: Vec<Bar>,
    pub plates: Vec<Piece>,
    pub bands: BTreeSet<BandLevel>,
    pub vest: Option<Vest>,
}

impl Piece {
    pub fn lb(&self) -> f64 {
        self.unit.to_lb(self.weight)
    }

    fn problem(&self) -> Option<&'static str> {
        weight_problem(self.weight, self.unit).or_else(|| count_problem(self.count))
    }
}

fn weight_problem(weight: f64, unit: Units) -> Option<&'static str> {
    let ok = weight.is_finite() && weight > 0.0 && unit.to_lb(weight) <= MAX_PIECE_LB;
    (!ok).then_some("Enter a weight above 0, up to 300 lb or 136 kg.")
}

fn count_problem(count: Option<u8>) -> Option<&'static str> {
    count
        .is_some_and(|count| !(1..=MAX_PIECES).contains(&count))
        .then_some("Count from 1 to 40 pieces.")
}

fn step_ok(step: f64) -> bool {
    step.is_finite() && step > 0.0
}

impl GearSizes {
    /// Lightest first, so equal intent compares equal.
    pub(super) fn normalize(&mut self) {
        for pieces in [&mut self.dumbbells, &mut self.kettlebells, &mut self.plates] {
            pieces.sort_by(|a, b| a.lb().total_cmp(&b.lb()));
        }
        self.bars
            .sort_by(|a, b| (a.kind.cmp(&b.kind)).then(a.piece.lb().total_cmp(&b.piece.lb())));
    }

    /// Each problem with the field it is in.
    pub(super) fn problems(
        &self,
        equipment: &BTreeSet<ExerciseEquipment>,
    ) -> Vec<(String, &'static str)> {
        use ExerciseEquipment::*;
        let mut found = Vec::new();
        let has = |any: &[ExerciseEquipment]| any.iter().any(|item| equipment.contains(item));

        for (field, pieces, needs, missing) in [
            (
                "dumbbells",
                &self.dumbbells,
                &[Dumbbells][..],
                "Check dumbbells before listing their weights.",
            ),
            (
                "kettlebells",
                &self.kettlebells,
                &[Kettlebell],
                "Check kettlebells before listing their weights.",
            ),
            (
                "plates",
                &self.plates,
                &[Barbell, EzBar, PlasticBarbell],
                "Check a bar before listing its plates.",
            ),
        ] {
            if pieces.is_empty() {
                continue;
            }
            if !has(needs) {
                found.push((field.to_owned(), missing));
            } else if pieces.len() > MAX_SIZES {
                found.push((field.to_owned(), "Keep to 60 sizes or fewer."));
            }
            for (index, piece) in pieces.iter().enumerate() {
                let same = |other: &Piece| (other.weight, other.unit) == (piece.weight, piece.unit);
                if let Some(problem) = piece.problem() {
                    found.push((format!("{field}[{index}]"), problem));
                } else if pieces[..index].iter().any(same) {
                    found.push((format!("{field}[{index}]"), "List each size once."));
                }
            }
        }

        if let Some(range) = &self.dumbbell_range {
            let problem = if !has(&[Dumbbells]) {
                Some("Check dumbbells before listing their weights.")
            } else if range.min > range.max || !step_ok(range.step) {
                Some("Go from the lightest to the heaviest in steps above 0.")
            } else {
                weight_problem(range.min, range.unit)
                    .or_else(|| weight_problem(range.max, range.unit))
                    .or_else(|| count_problem(range.count))
            };
            found.extend(problem.map(|problem| ("dumbbellRange".to_owned(), problem)));
        }

        if self.bars.len() > MAX_SIZES {
            found.push(("bars".to_owned(), "Keep to 60 sizes or fewer."));
        }
        for (index, bar) in self.bars.iter().enumerate() {
            let same = |other: &Bar| {
                (other.kind, other.piece.weight, other.piece.unit)
                    == (bar.kind, bar.piece.weight, bar.piece.unit)
            };
            let problem = if !has(&[bar.kind.equipment()]) {
                Some("Check the bar before giving its weight.")
            } else if self.bars[..index].iter().any(same) {
                Some("List each size once.")
            } else {
                bar.piece.problem()
            };
            found.extend(problem.map(|problem| (format!("bars[{index}]"), problem)));
        }

        if !self.bands.is_empty() && !has(&[Bands]) {
            found.push((
                "bands".to_owned(),
                "Check bands before saying how strong they are.",
            ));
        }
        if let Some(vest) = &self.vest {
            let problem = if !has(&[WeightedVest]) {
                Some("Check the weighted vest before giving its weight.")
            } else if vest
                .step
                .is_some_and(|step| !step_ok(step) || step > vest.weight)
            {
                Some("Take off a weight above 0, up to the whole vest.")
            } else {
                weight_problem(vest.weight, vest.unit)
            };
            found.extend(problem.map(|problem| ("vest".to_owned(), problem)));
        }
        found
    }
}
