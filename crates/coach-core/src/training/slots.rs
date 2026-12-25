//! What each kind of day trains, in order of importance. A day has several sessions, taken in
//! turn, so every movement gets its turn at the front.

use super::MovementPattern;
use crate::exercises::MuscleArea;

/// One pick: an exercise training any of `areas`, ideally of `pattern`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub areas: &'static [MuscleArea],
    pub pattern: MovementPattern,
    /// Another exercise for the movement than the day's first session has, once past beginner:
    /// some planned variety helps (<https://pubmed.ncbi.nlm.nih.gov/35438660/>).
    pub other: bool,
}

const fn slot(areas: &'static [MuscleArea], pattern: MovementPattern) -> Slot {
    Slot {
        areas,
        pattern,
        other: false,
    }
}

const fn other(slot: Slot) -> Slot {
    Slot {
        other: true,
        ..slot
    }
}

const fn accessory(areas: &'static [MuscleArea]) -> Slot {
    slot(areas, MovementPattern::Accessory)
}

const SQUAT: Slot = slot(&[MuscleArea::Quadriceps], MovementPattern::Squat);
const HINGE: Slot = slot(
    &[
        MuscleArea::Hamstring,
        MuscleArea::Gluteal,
        MuscleArea::LowerBack,
    ],
    MovementPattern::Hinge,
);
const LUNGE: Slot = slot(
    &[MuscleArea::Quadriceps, MuscleArea::Gluteal],
    MovementPattern::Lunge,
);
const PRESS: Slot = slot(&[MuscleArea::Chest], MovementPattern::HorizontalPush);
const OVERHEAD: Slot = slot(&[MuscleArea::FrontDeltoids], MovementPattern::VerticalPush);
const ROW: Slot = slot(&[MuscleArea::UpperBack], MovementPattern::HorizontalPull);
const PULL_UP: Slot = slot(&[MuscleArea::UpperBack], MovementPattern::VerticalPull);
const CORE: Slot = slot(
    &[MuscleArea::Abs, MuscleArea::Obliques],
    MovementPattern::Core,
);
const TRICEPS: Slot = accessory(&[MuscleArea::Triceps]);
const BICEPS: Slot = accessory(&[MuscleArea::Biceps]);
const REAR_SHOULDER: Slot = accessory(&[MuscleArea::BackDeltoids]);
const SIDE_SHOULDER: Slot = accessory(&[MuscleArea::FrontDeltoids]);
const CHEST: Slot = accessory(&[MuscleArea::Chest]);
const CALVES: Slot = accessory(&[MuscleArea::Calves]);
const LEG_CURL: Slot = accessory(&[MuscleArea::Hamstring, MuscleArea::Gluteal]);
const LEG_EXTENSION: Slot = accessory(&[MuscleArea::Quadriceps]);
const HIP: Slot = accessory(&[MuscleArea::Adductor, MuscleArea::Abductors]);
const TRAPS: Slot = accessory(&[MuscleArea::Trapezius]);
const FOREARMS: Slot = accessory(&[MuscleArea::Forearm]);

/// The first three are legs, a push and a pull, the least a short plan needs (Iversen et al.
/// 2021, <https://pmc.ncbi.nlm.nih.gov/articles/PMC8449772/>).
pub const FULL_BODY: &[&[Slot]] = &[
    &[
        SQUAT, PRESS, PULL_UP, HINGE, CORE, ROW, OVERHEAD, LUNGE, TRICEPS, BICEPS, CALVES,
    ],
    &[
        HINGE,
        OVERHEAD,
        ROW,
        LUNGE,
        CORE,
        PRESS,
        PULL_UP,
        REAR_SHOULDER,
        BICEPS,
        TRICEPS,
        SQUAT,
    ],
    &[
        SQUAT,
        other(PULL_UP),
        other(PRESS),
        CORE,
        HINGE,
        ROW,
        OVERHEAD,
        LUNGE,
        CALVES,
        BICEPS,
        TRICEPS,
    ],
];

pub const UPPER_BODY: &[&[Slot]] = &[
    &[
        PRESS,
        ROW,
        OVERHEAD,
        PULL_UP,
        TRICEPS,
        BICEPS,
        REAR_SHOULDER,
        CHEST,
        SIDE_SHOULDER,
    ],
    &[
        PULL_UP,
        OVERHEAD,
        other(ROW),
        other(PRESS),
        REAR_SHOULDER,
        BICEPS,
        TRICEPS,
        SIDE_SHOULDER,
    ],
];

pub const LOWER_BODY: &[&[Slot]] = &[
    &[
        SQUAT,
        HINGE,
        LUNGE,
        CORE,
        CALVES,
        LEG_CURL,
        LEG_EXTENSION,
        HIP,
    ],
    &[
        HINGE,
        other(SQUAT),
        CORE,
        LEG_CURL,
        CALVES,
        LUNGE,
        LEG_EXTENSION,
        HIP,
    ],
];

pub const PUSH_DAY: &[&[Slot]] = &[
    &[PRESS, OVERHEAD, TRICEPS, SIDE_SHOULDER, CHEST],
    &[OVERHEAD, other(PRESS), SIDE_SHOULDER, TRICEPS, CHEST],
];

pub const PULL_DAY: &[&[Slot]] = &[
    &[PULL_UP, ROW, REAR_SHOULDER, BICEPS, TRAPS, FOREARMS],
    &[ROW, other(PULL_UP), BICEPS, REAR_SHOULDER, TRAPS, FOREARMS],
];
