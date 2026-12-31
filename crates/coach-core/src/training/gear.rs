//! Which weights an exercise can be done with at a place, from what the owner said is there.
//! What nobody said is unknown, and then the log teaches it.

use std::collections::BTreeSet;

use super::history::History;
use super::progress::Weights;
use super::{MovementPattern, SessionContext, classify_pattern, is_unloaded, name_has_word};
use crate::exercises::{Exercise, ExerciseEquipment, fold};
use crate::plan::{BarKind, GearSizes, Piece, Units, WeightRange};

/// Plates on a bar are only worked out up to here, in thousandths of a pound.
const MOST_PLATES: i64 = 800_000;
const MOST_RANGE_STEPS: f64 = 500.0;

/// Names of kettlebell exercises done with a pair. Two of the same weight are never assumed.
const TWO_KETTLEBELLS: &[&str] = &[
    "two arm",
    "double",
    "two kettlebells",
    "alternating",
    "seesaw",
    "thruster",
];

/// Names of dumbbell exercises done with a single one. The others take a pair.
const ONE_DUMBBELL: &[&str] = &[
    "one arm",
    "one leg",
    "single dumbbell",
    "concentration curl",
    "dumbbell pullover",
    "plie",
    "dumbbell side bend",
    "seated triceps press",
    "standing dumbbell triceps extension",
    "off of a dumbbell",
];

/// Pounds in the tenths that sets are logged in.
pub fn tenths(weight: f64, unit: Units) -> i32 {
    (unit.to_lb(weight) * 10.0).round() as i32
}

pub fn needs_two_kettlebells(exercise: &Exercise) -> bool {
    let name = fold(&exercise.name);
    exercise.equipment.contains(&ExerciseEquipment::Kettlebell)
        && (name_has_word(&name, TWO_KETTLEBELLS) || name.contains("two kettlebells"))
}

pub fn needs_two_dumbbells(exercise: &Exercise) -> bool {
    let name = fold(&exercise.name);
    exercise.equipment.contains(&ExerciseEquipment::Dumbbells)
        && !name_has_word(&name, ONE_DUMBBELL)
}

/// Whether the place has the pair an exercise needs. Dumbbells are sold in pairs, so there is one
/// until the owner says otherwise. Kettlebells are sold singly, so there is none.
pub(super) fn has_pair(exercise: &Exercise, sizes: &GearSizes) -> bool {
    if needs_two_kettlebells(exercise) {
        return sizes
            .kettlebells
            .iter()
            .any(|bell| bell.count.is_some_and(|count| count >= 2));
    }
    if !needs_two_dumbbells(exercise) {
        return true;
    }
    let unsaid = sizes.dumbbells.is_empty() && sizes.dumbbell_range.is_none();
    let in_range = |range: &WeightRange| range.count != Some(1);
    unsaid
        || sizes.dumbbells.iter().any(|piece| piece.count != Some(1))
        || sizes.dumbbell_range.as_ref().is_some_and(in_range)
}

/// A sturdy chair does what a bench does for a raised push-up. It isn't one to press on.
pub(super) fn a_chair_will_do(exercise: &Exercise) -> bool {
    is_unloaded(exercise) && name_has_word(&fold(&exercise.name), &["push up", "pushup"])
}

/// Whether a vest makes the exercise harder: the big movements done with the body's own weight.
pub(super) fn takes_a_vest(exercise: &Exercise) -> bool {
    let pattern = classify_pattern(exercise);
    let own_weight = is_unloaded(exercise)
        || exercise
            .equipment
            .iter()
            .all(|item| *item == ExerciseEquipment::PullUpBar);
    own_weight && pattern.is_primary() && pattern != MovementPattern::Hinge
}

/// Where a kettlebell or a dumbbell goes that makes a move harder which takes none by itself.
pub(super) fn held(exercise: &Exercise) -> Option<&'static str> {
    const ON_THE_HIPS: [&str; 2] = ["butt-lift-bridge", "single-leg-glute-bridge"];
    if !is_unloaded(exercise) {
        None
    } else if classify_pattern(exercise) == MovementPattern::Lunge {
        Some("in your hands")
    } else {
        ON_THE_HIPS
            .contains(&exercise.id.as_str())
            .then_some("on your hips")
    }
}

/// What can be held for such a move, both of a pair together too. Only weights somebody named.
fn to_hold(sizes: &GearSizes) -> Vec<i32> {
    let pieces = sizes.kettlebells.iter().chain(&sizes.dumbbells);
    let pieces = pieces.map(|piece| {
        let pair = piece.count.is_some_and(|count| count >= 2);
        (tenths(piece.weight, piece.unit), pair)
    });
    let racked = sizes.dumbbell_range.iter().flat_map(|range| {
        let pair = range.count != Some(1);
        in_range(range).map(move |load| (load, pair))
    });
    let loads = pieces.chain(racked);
    let loads = loads.flat_map(|(one, pair)| [Some(one), pair.then_some(2 * one)]);
    sorted(loads.flatten().collect())
}

/// What the two heaviest equal kettlebells weigh together. 0 without a pair.
pub(super) fn heaviest_pair(sizes: &GearSizes) -> i32 {
    let pairs = sizes
        .kettlebells
        .iter()
        .filter(|bell| bell.count.is_some_and(|n| n >= 2));
    pairs
        .map(|bell| 2 * tenths(bell.weight, bell.unit))
        .max()
        .unwrap_or(0)
}

fn sorted(mut loads: Vec<i32>) -> Vec<i32> {
    loads.sort_unstable();
    loads.dedup();
    loads
}

/// Every weight of adjustable dumbbells or a rack.
fn in_range(range: &WeightRange) -> impl Iterator<Item = i32> + use<> {
    let (min, step, unit) = (range.min, range.step, range.unit);
    let steps = ((range.max - min) / step + 1e-9)
        .floor()
        .clamp(0.0, MOST_RANGE_STEPS) as i32;
    (0..=steps).map(move |n| tenths(min + f64::from(n) * step, unit))
}

fn dumbbells(sizes: &GearSizes, pair: bool) -> Weights {
    let enough = |count: Option<u8>| !pair || count != Some(1);
    let of = |piece: &Piece| tenths(piece.weight, piece.unit);
    let mut loads: Vec<i32> = sizes
        .dumbbells
        .iter()
        .filter(|piece| enough(piece.count))
        .map(of)
        .collect();
    if let Some(range) = sizes
        .dumbbell_range
        .as_ref()
        .filter(|range| enough(range.count))
    {
        loads.extend(in_range(range));
    }
    if loads.is_empty() {
        Weights::Stack
    } else {
        Weights::Exact(sorted(loads))
    }
}

fn kettlebells(sizes: &GearSizes, pair: bool, history: &History) -> Weights {
    let bells = sizes.kettlebells.iter();
    let mut loads: Vec<i32> = bells
        .filter(|bell| !pair || bell.count.is_some_and(|count| count >= 2))
        .map(|bell| tenths(bell.weight, bell.unit))
        .collect();
    if loads.is_empty() {
        // Nobody said, but the ones that were lifted are there.
        loads = history.kettlebells().to_vec();
    }
    if loads.is_empty() {
        Weights::Unknown
    } else {
        Weights::Exact(sorted(loads))
    }
}

/// A bar with the same plates on both sides. Without a count of the plates, or the bar's own
/// weight, only the step between two loads is known.
fn bar(kind: BarKind, sizes: &GearSizes, units: Units) -> Weights {
    let exact = |piece: &Piece| (piece.lb() * 1000.0).round() as i64;
    let lightest = sizes.plates.iter().map(exact).min();
    let bars: Vec<i64> = sizes
        .bars
        .iter()
        .filter(|bar| bar.kind == kind)
        .map(|bar| exact(&bar.piece))
        .collect();
    if bars.is_empty() || lightest.is_none() || sizes.plates.iter().any(|p| p.count.is_none()) {
        // Else the smallest plates most places have: 2.5 lb, or 1.25 kg.
        let usual = if units == Units::Kg { 55 } else { 50 };
        return Weights::Step(lightest.map_or(usual, |plate| {
            i32::try_from((plate * 2 + 50) / 100).unwrap_or(usual)
        }));
    }
    let mut plates = BTreeSet::from([0_i64]);
    for plate in &sizes.plates {
        for _ in 0..plate.count.unwrap_or(0) / 2 {
            let more: Vec<i64> = plates.iter().map(|sum| sum + 2 * exact(plate)).collect();
            plates.extend(more.into_iter().filter(|sum| *sum <= MOST_PLATES));
        }
    }
    let loads = bars.iter().flat_map(|bar| {
        let with = plates.iter().map(move |plates| (bar + plates + 50) / 100);
        with.filter_map(|load| i32::try_from(load).ok())
    });
    Weights::Exact(sorted(loads.collect()))
}

/// What the vest can weigh, lightest first.
fn vest(sizes: &GearSizes) -> Vec<i32> {
    let Some(vest) = &sizes.vest else {
        return Vec::new();
    };
    let step = vest.step.unwrap_or(vest.weight);
    let steps = (vest.weight / step - 1e-9)
        .floor()
        .clamp(0.0, MOST_RANGE_STEPS) as i32;
    let all = (0..=steps).map(|off| vest.weight - f64::from(off) * step);
    sorted(all.map(|weight| tenths(weight, vest.unit)).collect())
}

/// Gear whose logged weight is that of one piece. A bar's is the bar and its plates together.
const PIECES: [ExerciseEquipment; 2] =
    [ExerciseEquipment::Dumbbells, ExerciseEquipment::Kettlebell];

/// The gear whose weight a set of the exercise is logged with, when that is one of `PIECES`.
pub fn lifted_with(exercise: &Exercise) -> Option<ExerciseEquipment> {
    use ExerciseEquipment::*;
    let needs = |item: &ExerciseEquipment| exercise.equipment.contains(item);
    let other = [Barbell, EzBar, CableStation, Machine];
    if other.iter().any(needs) {
        return None;
    }
    PIECES.into_iter().find(needs)
}

/// Gear of a place whose weights the owner changed.
#[derive(Debug, Clone, PartialEq)]
pub struct Resized {
    pub gear: ExerciseEquipment,
    /// Weights that aren't there any more, in tenths of a pound.
    pub gone: Vec<i32>,
    /// The ones there now, the new ones first.
    pub now: Vec<Piece>,
}

pub fn resized(before: &GearSizes, after: &GearSizes) -> Vec<Resized> {
    let pieces = |sizes: &GearSizes, gear| match gear {
        ExerciseEquipment::Kettlebell => sizes.kettlebells.clone(),
        _ => sizes.dumbbells.clone(),
    };
    let load = |piece: &Piece| tenths(piece.weight, piece.unit);
    let changed = PIECES.into_iter().filter_map(|gear| {
        let (was, mut now) = (pieces(before, gear), pieces(after, gear));
        let had: Vec<i32> = was.iter().map(load).collect();
        let has: Vec<i32> = now.iter().map(load).collect();
        // Adjustable ones, or a rack, may still have it.
        let still = match dumbbells(after, false) {
            Weights::Exact(all) if gear == ExerciseEquipment::Dumbbells => all,
            _ => has.clone(),
        };
        let gone = sorted(
            had.iter()
                .copied()
                .filter(|load| !still.contains(load))
                .collect(),
        );
        now.sort_by_key(|piece| (had.contains(&load(piece)), load(piece)));
        (!now.is_empty() && (!gone.is_empty() || has.iter().any(|load| !had.contains(load))))
            .then_some(Resized { gear, gone, now })
    });
    changed.collect()
}

/// The weights this place has for an exercise, as far as anyone said or lifted them.
pub(super) fn weights(exercise: &Exercise, context: &SessionContext, history: &History) -> Weights {
    use ExerciseEquipment as Eq;
    let needs = |item| exercise.equipment.contains(&item);
    let sizes = &context.sizes;
    if needs(Eq::Barbell) && !is_unloaded(exercise) {
        bar(BarKind::Barbell, sizes, context.units)
    } else if needs(Eq::EzBar) {
        bar(BarKind::EzBar, sizes, context.units)
    } else if needs(Eq::Dumbbells) {
        dumbbells(sizes, needs_two_dumbbells(exercise))
    } else if needs(Eq::CableStation) || needs(Eq::Machine) {
        Weights::Stack
    } else if needs(Eq::Kettlebell) {
        kettlebells(sizes, needs_two_kettlebells(exercise), history)
    } else if takes_a_vest(exercise) && context.equipment.contains(&Eq::WeightedVest) {
        match vest(sizes) {
            vest if vest.is_empty() => Weights::None,
            vest => Weights::Added(vest),
        }
    } else if held(exercise).is_some() && !to_hold(sizes).is_empty() {
        Weights::Added(to_hold(sizes))
    } else if is_unloaded(exercise) || needs(Eq::PullUpBar) {
        Weights::None
    } else {
        Weights::Unknown
    }
}

/// How a missing piece of gear is named in a sentence.
pub(super) fn gear_name(item: ExerciseEquipment) -> &'static str {
    use ExerciseEquipment::*;
    match item {
        BodyOnly => "body weight",
        Barbell => "a barbell",
        Dumbbells => "dumbbells",
        Kettlebell => "a kettlebell",
        CableStation => "a cable station",
        Machine => "machines",
        Bands => "bands",
        Bench => "a bench",
        PullUpBar => "a pull-up bar",
        SquatRack => "a squat rack",
        EzBar => "an EZ bar",
        MedicineBall => "a medicine ball",
        ExerciseBall => "an exercise ball",
        FoamRoll => "a foam roller",
        YogaMat => "a mat",
        PlasticBarbell => "a plastic barbell",
        WeightedVest => "a weighted vest",
        SturdyChair => "a sturdy chair",
        Other => "other gear",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{Bar, Vest};

    fn piece(weight: f64, count: Option<u8>) -> Piece {
        Piece {
            weight,
            unit: Units::Lb,
            count,
        }
    }

    #[test]
    fn plates_come_in_pairs_and_a_missing_count_leaves_only_the_step() {
        let mut sizes = GearSizes {
            bars: vec![Bar {
                kind: BarKind::Barbell,
                piece: piece(45.0, None),
            }],
            plates: vec![piece(5.0, Some(3)), piece(25.0, Some(2))],
            ..GearSizes::default()
        };
        let all = bar(BarKind::Barbell, &sizes, Units::Lb);
        assert_eq!(all, Weights::Exact(vec![450, 550, 950, 1050]));
        assert_eq!(bar(BarKind::EzBar, &sizes, Units::Lb), Weights::Step(100));
        sizes.plates[1].count = None;
        assert_eq!(bar(BarKind::Barbell, &sizes, Units::Lb), Weights::Step(100));
        let unsaid = GearSizes::default();
        assert_eq!(bar(BarKind::Barbell, &unsaid, Units::Lb), Weights::Step(50));
        assert_eq!(bar(BarKind::Barbell, &unsaid, Units::Kg), Weights::Step(55));
    }

    #[test]
    fn a_pair_needs_two_of_a_weight() {
        let sizes = GearSizes {
            dumbbells: vec![piece(20.0, Some(2)), piece(30.0, Some(1))],
            ..GearSizes::default()
        };
        assert_eq!(dumbbells(&sizes, true), Weights::Exact(vec![200]));
        assert_eq!(dumbbells(&sizes, false), Weights::Exact(vec![200, 300]));
        assert_eq!(dumbbells(&GearSizes::default(), true), Weights::Stack);
        let rack = GearSizes {
            dumbbell_range: Some(WeightRange {
                min: 2.5,
                max: 12.5,
                step: 2.5,
                unit: Units::Kg,
                adjustable: false,
                count: None,
            }),
            ..GearSizes::default()
        };
        let Weights::Exact(all) = dumbbells(&rack, true) else {
            panic!("a rack has weights");
        };
        assert_eq!((all.len(), all[4]), (5, 276));
    }

    #[test]
    fn a_replaced_kettlebell_is_gone_and_the_new_one_comes_first() {
        let bells = |weights: &[(f64, u8)]| GearSizes {
            kettlebells: (weights.iter())
                .map(|(weight, count)| piece(*weight, Some(*count)))
                .collect(),
            ..GearSizes::default()
        };
        let before = bells(&[(20.0, 1), (35.0, 1)]);
        let after = bells(&[(35.0, 1), (15.0, 2)]);
        let changed = resized(&before, &after);
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0].gear, ExerciseEquipment::Kettlebell);
        assert_eq!(changed[0].gone, [200]);
        let now: Vec<f64> = changed[0].now.iter().map(|piece| piece.weight).collect();
        assert_eq!(now, [15.0, 35.0]);
        // Another count is no other weight, and with nothing there it can't be another one.
        assert_eq!(resized(&after, &bells(&[(15.0, 1), (35.0, 1)])), []);
        assert_eq!(resized(&before, &bells(&[])), []);
    }

    #[test]
    fn a_vest_is_worn_whole_or_with_its_weights_taken_out() {
        let mut sizes = GearSizes {
            vest: Some(Vest {
                weight: 20.0,
                unit: Units::Lb,
                step: None,
            }),
            ..GearSizes::default()
        };
        assert_eq!(vest(&sizes), [200]);
        sizes.vest.as_mut().unwrap().step = Some(5.0);
        assert_eq!(vest(&sizes), [50, 100, 150, 200]);
    }
}
