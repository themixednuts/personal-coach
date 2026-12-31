//! What to aim for next on one exercise, from the sets logged so far.
//!
//! Reps go up first, then the load, in steps the equipment has (`next_target`). Nothing logged
//! means no number: the owner starts light and logs it.
//!
//! - Every set at the top of the range: the next weight, when the reps show it can be lifted for
//!   the bottom of the range. ACSM's 2009 position stand raises a load 2-10% at one or two reps
//!   over the target (<https://pubmed.ncbi.nlm.nih.gov/19204579/>).
//! - A bigger jump, as between two kettlebells, is earned with more reps first, up to
//!   `RepRange::most`: 5 to 30 reps grow muscle alike when the sets are hard
//!   (<https://pubmed.ncbi.nlm.nih.gov/33433148/>).
//! - Under the range twice in a row: the next lighter weight. Once can be a bad day. With the
//!   lighter one already at `RepRange::most` there is nothing to earn down there, so the
//!   heavier one stays, as long as it allows a set worth doing.
//! - With a light weight only the last reps before failure count: about 20 reps that stopped short
//!   of it built no clear muscle in eight weeks, about 34 to failure did
//!   (<https://pubmed.ncbi.nlm.nih.gov/31895290/>). So the reps take bigger steps while there was
//!   clearly more to give: by the owner's own rating, or because every set came out the same
//!   (`Room`). How big a step is coaching practice.
//!
//! How many sessions make a pattern is coaching practice.

use jiff::Timestamp;

use super::history::Version;

/// Sessions without a better one before an exercise counts as stalled.
pub const STALL_SESSIONS: usize = 4;
/// Every set this hard (RPE in tenths) means the reps aren't owned yet.
const ALL_OUT_RPE: u8 = 100;
/// Reps left in a set that is hard enough. Growth is about the same there as at failure
/// (<https://pubmed.ncbi.nlm.nih.gov/36334240/>).
const LEFT_WHEN_HARD: u16 = 2;
/// What can't be done this often is heavy, such as a pull-up: even sets of it are paced, not easy.
/// Coaching practice.
const LIGHT_FROM: u16 = 8;
/// The same while the next weight is near: then a wrong guess costs more than one more session.
const LIGHT_FROM_WITH_HEAVIER: u16 = 12;

/// One working set. A left and a right set are one, with the weaker side's reps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DoneSet {
    pub reps: u16,
    /// Tenths of a pound; negative when a band or a machine takes weight off. `None` when no
    /// load was logged.
    pub load: Option<i32>,
    pub rpe_tenths: Option<u8>,
}

/// One exercise in one workout, in the order the sets were done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exposure {
    pub at: Timestamp,
    pub sets: Vec<DoneSet>,
    /// Planned lighter on purpose, so it says nothing about progress.
    pub easier: bool,
    pub version: Version,
    /// The id of the place it was done at, when that is known.
    pub place: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RepRange {
    pub low: u16,
    pub high: u16,
    /// As far as it is worth going when the next weight is too big a jump, or there is none.
    pub most: u16,
    /// Further still when even then the next weight couldn't be lifted for `enough` reps.
    pub far: u16,
    /// Added to a set at a time.
    pub step: u16,
}

/// The weights an exercise can be loaded with, in tenths of a pound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Weights {
    /// Exactly these, lightest first.
    Exact(Vec<i32>),
    /// Any multiple of a step, such as plates on a bar.
    Step(i32),
    /// Exactly these on top of the body, lightest first, such as a vest. Nothing is one too.
    Added(Vec<i32>),
    /// A machine or a rack of dumbbells: there is a next one, but nobody said how heavy.
    Stack,
    /// Nobody said which there are, and maybe there is only one.
    Unknown,
    /// The body only.
    None,
}

/// What someone lifts of themselves when it isn't known, for telling how much harder a vest makes
/// a movement. On the light side, so the vest seems the bigger jump.
const BODY_TENTHS_LB: i32 = 1_300;

impl Weights {
    pub(super) fn above(&self, load: i32) -> Option<i32> {
        match self {
            Self::Exact(all) | Self::Added(all) => {
                all.iter().copied().find(|weight| *weight > load)
            }
            Self::Step(step) => Some(load + step),
            Self::Stack | Self::Unknown | Self::None => None,
        }
    }

    pub(super) fn below(&self, load: i32) -> Option<i32> {
        match self {
            Self::Exact(all) => all.iter().rev().copied().find(|weight| *weight < load),
            Self::Added(_) if load <= 0 => None,
            Self::Added(all) => Some(
                all.iter()
                    .rev()
                    .copied()
                    .find(|weight| *weight < load)
                    .unwrap_or(0),
            ),
            Self::Step(step) => Some(load - step).filter(|weight| *weight > 0),
            Self::Stack | Self::Unknown | Self::None => None,
        }
    }
}

impl Weights {
    /// The heaviest one no heavier than `load`.
    pub fn at_most(&self, load: i32) -> Option<i32> {
        match self {
            Self::Exact(all) | Self::Added(all) => {
                all.iter().rev().copied().find(|weight| *weight <= load)
            }
            Self::Step(step) => Some(load / step * step).filter(|weight| *weight > 0),
            Self::Stack | Self::Unknown | Self::None => None,
        }
    }

    /// What to lift for a load that isn't here: the next lighter one, else the lightest. `None`
    /// when it is here, or when nobody said what is.
    pub fn instead_of(&self, load: i32) -> Option<i32> {
        let Self::Exact(all) = self else {
            return None;
        };
        // Kilograms round to a tenth of a pound either way.
        if load <= 0 || all.iter().any(|weight| weight.abs_diff(load) <= 1) {
            return None;
        }
        self.at_most(load).or(all.first().copied())
    }

    fn body(&self) -> i32 {
        if matches!(self, Self::Added(_)) {
            BODY_TENTHS_LB
        } else {
            0
        }
    }
}

impl RepRange {
    /// The fewest reps worth starting a heavier weight with: half the bottom of the range. Fewer
    /// are a test of strength, not a set. Coaching practice.
    pub fn enough(self) -> u16 {
        self.low.div_ceil(2)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    /// Nothing logged yet.
    StartLight,
    /// The same load for more reps.
    MoreReps,
    /// The next weight up.
    Heavier { from: i32 },
    /// The next weight down.
    Lighter { from: i32 },
    /// The same again: every set was all-out, or the last session fell short once.
    Repeat,
    /// As many reps as are worth doing with the heaviest weight there is, with none, or before a
    /// weight that is still far too heavy.
    Outgrown,
}

/// How it shows that the last sets had more in them than the one rep that is usually added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Room {
    /// The owner rated them: this many reps were left.
    Said(u16),
    /// Every set got the same reps with a light weight. Hard sets lose reps from one to the next.
    Even,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub change: Move,
    /// Why the reps go up by more than one.
    pub room: Option<Room>,
    /// Missing when nobody said what the next weight is.
    pub load: Option<i32>,
    /// Reps to aim for in each set. Empty when nothing was logged.
    pub reps: Vec<u16>,
    /// The next weight up, when it is known.
    pub next: Option<i32>,
}

/// Reps that a set of `reps` at `load` suggests at `other`, by the textbook relation
/// 1RM = load × (1 + reps / 30). Only for choosing between two weights, never shown.
pub(super) fn reps_at(load: i32, reps: u16, other: i32) -> u16 {
    if load <= 0 || other <= 0 {
        return 0;
    }
    let (load, other) = (i64::from(load), i64::from(other));
    let reps = load * (30 + i64::from(reps)) / other - 30;
    u16::try_from(reps.max(0)).unwrap_or(u16::MAX)
}

/// The load most sets were done with; the heavier of two equally common ones.
fn working_load(sets: &[DoneSet]) -> Option<i32> {
    let count = |load: i32| sets.iter().filter(|set| set.load == Some(load)).count();
    sets.iter()
        .filter_map(|set| set.load)
        .max_by_key(|load| (count(*load), *load))
}

/// The sets at the working load.
fn working(exposure: &Exposure) -> (Option<i32>, Vec<DoneSet>) {
    let load = working_load(&exposure.sets);
    let sets = exposure.sets.iter().copied();
    (load, sets.filter(|set| set.load == load).collect())
}

/// Reps left after the hardest set, as the owner rated it. RPE 10 is none.
fn left(sets: &[DoneSet]) -> Option<u16> {
    let hardest = sets.iter().filter_map(|set| set.rpe_tenths).max()?;
    Some(u16::from(ALL_OUT_RPE.saturating_sub(hardest) / 10))
}

/// How many reps to add to every set, and why when that is more than usual. `last` says that no
/// heavier weight is coming soon.
fn more_reps(sets: &[DoneSet], range: RepRange, last: bool) -> (u16, Option<Room>) {
    let light = if last {
        LIGHT_FROM
    } else {
        LIGHT_FROM_WITH_HEAVIER
    };
    let fewest = sets.iter().map(|set| set.reps).min().unwrap_or(0);
    let (more, room) = match left(sets) {
        // People guess too low when many are left, so half as many again is safe.
        Some(left) => (
            left.saturating_sub(LEFT_WHEN_HARD).min(fewest / 2),
            Room::Said(left),
        ),
        None if fewest >= light && sets.len() > 1 && sets.iter().all(|set| set.reps == fewest) => {
            (fewest.div_ceil(4), Room::Even)
        }
        None => return (range.step, None),
    };
    if more > range.step {
        (more, Some(room))
    } else {
        (range.step, None)
    }
}

/// `log` is oldest first; `sets` is how many are planned.
pub fn next_target(log: &[Exposure], range: RepRange, sets: usize, weights: &Weights) -> Target {
    // Easier days say little about progress, but more than nothing.
    let only_easier = log.iter().all(|exposure| exposure.easier);
    let mut recent = log
        .iter()
        .rev()
        .filter(|exposure| (only_easier || !exposure.easier) && !exposure.sets.is_empty())
        .map(working);
    let Some((load, last)) = recent.next() else {
        return Target {
            change: Move::StartLight,
            room: None,
            load: None,
            reps: Vec::new(),
            next: None,
        };
    };
    let load = match weights {
        Weights::Added(_) => load.or(Some(0)),
        _ => load,
    };
    // A machine's weights are known once they were lifted, as after a jump that was too big.
    let next = load.and_then(|from| weights.above(from).or(lifted_above(log, from)));
    let short =
        |done: &[DoneSet]| done.iter().filter(|set| set.reps < range.low).count() * 2 > done.len();
    let same = |change| Target {
        change,
        room: None,
        load,
        reps: fill(last.iter().map(|set| set.reps.min(range.most)), sets),
        next,
    };
    let fewest = last.iter().map(|set| set.reps).min().unwrap_or(0);

    // Without a lighter weight the only way is more reps.
    let lighter =
        load.and_then(
            |from| match (weights, weights.below(from), lifted_below(log, from)) {
                (Weights::Stack, _, before) if from > 0 => Some((from, before)),
                (_, below, _) => Some((from, Some(below?))),
            },
        );
    // Going back would only lead up here again.
    let earned = |lighter| fewest >= range.enough() && best_at(log, lighter) >= range.most;
    if let Some((from, lighter)) = lighter.filter(|both| short(&last) && !earned(both.1)) {
        let again = recent
            .next()
            .is_some_and(|(before, done)| before == load && short(&done));
        if again {
            return Target {
                change: Move::Lighter { from },
                room: None,
                load: lighter,
                reps: vec![best_at(log, lighter).clamp(range.low, range.most); sets],
                next,
            };
        }
        return same(Move::Repeat);
    }
    // One set at the top is a good set, not a finished range. It is reason enough for more reps
    // when there is no heavier weight to wait for.
    let at_the_top = fewest >= range.high;
    let finished = last.len() >= sets.min(2) && at_the_top;
    let all_out = last.iter().all(|set| set.rpe_tenths == Some(ALL_OUT_RPE));
    let nothing_heavier = next.is_none() && *weights != Weights::Stack;
    let mut most = range.most;
    if finished {
        // Its next weight nobody lifted yet, or a little less help from a band.
        let unnamed = |load: &i32| *load < 0 || (*weights == Weights::Stack && next.is_none());
        if let Some(from) = load.filter(unnamed) {
            if all_out {
                return same(Move::Repeat);
            }
            return Target {
                change: Move::Heavier { from },
                room: None,
                load: None,
                reps: vec![range.low; sets],
                next,
            };
        }
        if let Some(from) = load
            && let Some(heavier) = next
        {
            let body = weights.body();
            let expected = reps_at(from + body, fewest, heavier + body);
            if expected < range.enough() {
                most = range.far;
            } else if expected >= range.low || fewest >= range.most {
                if all_out {
                    return same(Move::Repeat);
                }
                return Target {
                    change: Move::Heavier { from },
                    room: None,
                    load: Some(heavier),
                    reps: vec![expected.clamp(1, range.high); sets],
                    next,
                };
            }
        }
    }
    // More than this isn't worth doing, so even one set says enough when no weight can follow.
    let assisted = load.is_some_and(|load| load < 0);
    if fewest >= most && (finished || (nothing_heavier && !assisted)) {
        // Clearly easy, and the next weight was never tried: worth trying at once.
        let untried = next.is_some_and(|next| loads(log).all(|load| load < next));
        return Target {
            room: more_reps(&last, range, true).1.filter(|_| untried),
            reps: fill(last.iter().map(|set| set.reps.min(range.far)), sets),
            ..same(Move::Outgrown)
        };
    }
    let ceiling = if finished || (at_the_top && nothing_heavier) {
        most
    } else {
        range.high
    };
    let (more, room) = more_reps(&last, range, finished || nothing_heavier);
    Target {
        change: Move::MoreReps,
        room,
        load,
        reps: fill(last.iter().map(|set| (set.reps + more).min(ceiling)), sets),
        next,
    }
}

fn loads(log: &[Exposure]) -> impl Iterator<Item = i32> {
    log.iter()
        .filter_map(|exposure| working_load(&exposure.sets))
}

fn lifted_above(log: &[Exposure], load: i32) -> Option<i32> {
    loads(log).filter(|other| *other > load).min()
}

fn lifted_below(log: &[Exposure], load: i32) -> Option<i32> {
    loads(log).filter(|other| *other > 0 && *other < load).max()
}

/// The most reps every set got at a load.
fn best_at(log: &[Exposure], load: Option<i32>) -> u16 {
    log.iter()
        .map(working)
        .filter(|(at, sets)| load.is_some() && *at == load && !sets.is_empty())
        .filter_map(|(_, sets)| sets.iter().map(|set| set.reps).min())
        .max()
        .unwrap_or(0)
}

/// One number per planned set; sets beyond the ones done repeat the last of them.
fn fill(reps: impl Iterator<Item = u16>, sets: usize) -> Vec<u16> {
    let mut reps: Vec<u16> = reps.take(sets).collect();
    if let Some(last) = reps.last().copied() {
        reps.resize(sets, last);
    }
    reps
}

/// Whether the last `sessions` brought nothing better than the ones before: no heavier load, and no
/// more reps at the same one. Only as many sets count as all of them had, because a shorter
/// workout is no worse result.
pub fn stalled(log: &[Exposure], sessions: usize) -> bool {
    let done: Vec<_> = log
        .iter()
        .filter(|exposure| !exposure.easier && !exposure.sets.is_empty())
        .map(working)
        .collect();
    let all_had = done.iter().map(|(_, sets)| sets.len()).min().unwrap_or(0);
    let best: Vec<(i32, u16)> = done
        .iter()
        .map(|(load, sets)| {
            let reps = sets.iter().take(all_had).map(|set| set.reps);
            (load.unwrap_or(0), reps.sum())
        })
        .collect();
    let Some(split) = best.len().checked_sub(sessions).filter(|at| *at > 0) else {
        return false;
    };
    let (before, recent) = best.split_at(split);
    recent.iter().max() <= before.iter().max()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GROWTH: RepRange = RepRange {
        low: 6,
        high: 12,
        most: 30,
        far: 30,
        step: 1,
    };

    fn day(n: i64, load: Option<i32>, reps: &[u16]) -> Exposure {
        Exposure {
            at: Timestamp::from_second(1_800_000_000 + n * 86_400).unwrap(),
            sets: reps
                .iter()
                .map(|&reps| DoneSet {
                    reps,
                    load,
                    rpe_tenths: None,
                })
                .collect(),
            easier: false,
            version: Version::Full,
            place: None,
        }
    }

    #[test]
    fn nothing_logged_gives_no_number() {
        let target = next_target(&[], GROWTH, 3, &Weights::Step(50));
        assert_eq!((target.change, target.load), (Move::StartLight, None));
        assert!(target.reps.is_empty());
    }

    #[test]
    fn reps_go_up_before_the_load() {
        let log = [day(0, Some(950), &[10, 9, 8])];
        let target = next_target(&log, GROWTH, 3, &Weights::Step(50));
        assert_eq!((target.change, target.load), (Move::MoreReps, Some(950)));
        assert_eq!(target.reps, [11, 10, 9]);

        let log = [day(0, Some(950), &[12, 12, 12])];
        let target = next_target(&log, GROWTH, 3, &Weights::Step(50));
        assert_eq!(target.change, Move::Heavier { from: 950 });
        assert_eq!(target.load, Some(1000));
        assert!(target.reps.iter().all(|reps| (6..=12).contains(reps)));
    }

    /// One rep with the next kettlebell isn't a set for muscle, so the reps go on past where they
    /// usually end.
    #[test]
    fn a_jump_to_a_single_rep_waits_for_more() {
        let one_side = RepRange {
            most: 15,
            far: 25,
            ..GROWTH
        };
        let bells = Weights::Exact(vec![350, 530]);
        let at = |reps: u16| next_target(&[day(0, Some(350), &[reps; 3])], one_side, 3, &bells);
        assert_eq!((at(15).change, at(15).load), (Move::MoreReps, Some(350)));
        assert_eq!(at(15).reps, [19; 3]);
        assert_eq!(at(20).change, Move::Heavier { from: 350 });
        assert_eq!(at(20).reps, [3; 3]);
        // Far too heavy even then: something between them is missing.
        let gap = Weights::Exact(vec![150, 530]);
        let far = next_target(&[day(0, Some(150), &[25; 3])], one_side, 3, &gap);
        assert_eq!((far.change, far.load), (Move::Outgrown, Some(150)));
        assert_eq!(far.reps, [25; 3]);
    }

    #[test]
    fn a_few_reps_after_a_big_jump_are_built_on() {
        let one_side = RepRange {
            most: 15,
            far: 15,
            ..GROWTH
        };
        let bells = Weights::Exact(vec![350, 530]);
        let twice = |reps: u16| {
            let log = [
                day(0, Some(350), &[15; 3]),
                day(3, Some(530), &[reps; 3]),
                day(6, Some(530), &[reps; 3]),
            ];
            next_target(&log, one_side, 3, &bells)
        };
        assert_eq!(
            (twice(3).change, twice(3).load),
            (Move::MoreReps, Some(530))
        );
        assert_eq!(twice(3).reps, [4; 3]);
        assert_eq!(twice(2).change, Move::Lighter { from: 530 });
        // Started too heavy, so the lighter one still has something to give.
        let log = [day(0, Some(530), &[4; 3]), day(3, Some(530), &[4; 3])];
        let change = next_target(&log, one_side, 3, &bells).change;
        assert_eq!(change, Move::Lighter { from: 530 });
    }

    #[test]
    fn a_big_jump_between_kettlebells_is_earned_with_reps() {
        let bells = Weights::Exact(vec![350, 530]);
        let at = |reps: u16| next_target(&[day(0, Some(350), &[reps; 3])], GROWTH, 3, &bells);
        assert_eq!((at(12).change, at(12).load), (Move::MoreReps, Some(350)));
        assert_eq!(at(12).reps, [15, 15, 15]);
        assert_eq!(at(25).change, Move::Heavier { from: 350 });
        assert_eq!(at(25).load, Some(530));
    }

    #[test]
    fn the_heaviest_bell_is_outgrown_and_an_unknown_one_is_never_made_up() {
        let log = [day(0, Some(530), &[30, 30, 30])];
        for weights in [Weights::Exact(vec![350, 530]), Weights::Unknown] {
            let target = next_target(&log, GROWTH, 3, &weights);
            assert_eq!((target.change, target.load), (Move::Outgrown, Some(530)));
        }
        // Someone who logs one set doesn't get the same number for ever.
        let one = |reps| [day(0, Some(530), &[reps])];
        let weights = Weights::Exact(vec![350, 530]);
        let change = |reps| next_target(&one(reps), GROWTH, 3, &weights).change;
        assert_eq!((change(29), change(30)), (Move::MoreReps, Move::Outgrown));
        let pull_ups = [day(0, None, &[8, 6, 5])];
        let target = next_target(&pull_ups, GROWTH, 3, &Weights::None);
        assert_eq!((target.change, target.load), (Move::MoreReps, None));
    }

    #[test]
    fn one_bad_day_changes_nothing_and_two_lower_the_load() {
        let bad = |n| day(n, Some(950), &[5, 4, 4]);
        let good = day(0, Some(950), &[8, 8, 7]);
        let once = next_target(&[good.clone(), bad(2)], GROWTH, 3, &Weights::Step(50));
        assert_eq!((once.change, once.load), (Move::Repeat, Some(950)));
        let twice = next_target(&[good, bad(2), bad(4)], GROWTH, 3, &Weights::Step(50));
        assert_eq!(twice.change, Move::Lighter { from: 950 });
        assert_eq!(twice.load, Some(900));
    }

    #[test]
    fn a_jump_that_was_too_big_is_earned_before_the_next_try() {
        let mut log = vec![
            day(0, Some(150), &[12, 12]),
            day(2, Some(250), &[4, 4]),
            day(4, Some(250), &[4, 4]),
        ];
        let back = next_target(&log, GROWTH, 2, &Weights::Stack);
        assert_eq!(back.change, Move::Lighter { from: 250 });
        assert_eq!((back.load, back.reps), (Some(150), vec![12, 12]));
        log.push(day(6, Some(150), &[12, 12]));
        let next = next_target(&log, GROWTH, 2, &Weights::Stack);
        assert_eq!((next.change, next.load), (Move::MoreReps, Some(150)));
        log.push(day(8, Some(150), &[30, 30]));
        let earned = next_target(&log, GROWTH, 2, &Weights::Stack);
        assert_eq!(earned.load, Some(250));
    }

    #[test]
    fn all_out_sets_are_repeated_and_easier_days_are_ignored() {
        let mut hard = day(0, Some(950), &[12, 12, 12]);
        for set in &mut hard.sets {
            set.rpe_tenths = Some(100);
        }
        let target = next_target(&[hard], GROWTH, 3, &Weights::Step(50));
        assert_eq!((target.change, target.load), (Move::Repeat, Some(950)));

        let mut easy = day(2, Some(500), &[6, 6]);
        easy.easier = true;
        let log = [day(0, Some(950), &[9, 9, 9]), easy];
        assert_eq!(
            next_target(&log, GROWTH, 3, &Weights::Step(50)).load,
            Some(950)
        );
    }

    /// With a weight that is too light, one more rep a session would take months to get hard.
    #[test]
    fn light_sets_that_come_out_the_same_take_bigger_steps() {
        let reps = |done: &[u16], have: &Weights| {
            let target = next_target(&[day(0, Some(150), done)], GROWTH, 3, have);
            (target.reps, target.room)
        };
        let only = Weights::Exact(vec![150]);
        assert_eq!(reps(&[15; 3], &only), (vec![19; 3], Some(Room::Even)));
        // They got hard: fewer from one set to the next.
        assert_eq!(reps(&[24, 23, 21], &only), (vec![25, 24, 22], None));
        // What is done five times isn't light, such as a pull-up.
        assert_eq!(reps(&[5; 3], &Weights::None), (vec![6; 3], None));
        // The next weight is near, so there is no hurry.
        assert_eq!(reps(&[8; 3], &Weights::Step(50)), (vec![9; 3], None));
        // In a range up to 20, twelve is light, near or not.
        let long = RepRange {
            low: 12,
            high: 20,
            ..GROWTH
        };
        let target = next_target(&[day(0, Some(150), &[12; 3])], long, 3, &Weights::Step(50));
        assert_eq!((target.reps, target.room), (vec![15; 3], Some(Room::Even)));
        // One set says too little for a heavier weight, and enough for more reps.
        assert_eq!(reps(&[12], &only).0, [13; 3]);
        assert_eq!(reps(&[12], &Weights::Exact(vec![150, 175])).0, [12; 3]);
    }

    #[test]
    fn what_the_owner_had_left_decides_the_step() {
        let rated = |reps: u16, rpe: u8| {
            let mut one = day(0, Some(950), &[reps; 3]);
            for set in &mut one.sets {
                set.rpe_tenths = Some(rpe);
            }
            let target = next_target(&[one], GROWTH, 3, &Weights::Step(50));
            (target.reps[0], target.room)
        };
        assert_eq!(rated(8, 80), (9, None));
        assert_eq!(rated(8, 50), (11, Some(Room::Said(5))));
        assert_eq!(rated(8, 100), (9, None));
        // Never more than half as many again, nor past the range.
        assert_eq!(rated(6, 10).0, 9);
        assert_eq!(rated(11, 50).0, 12);
        // Without a heavier weight, going all-out is no reason to stand still.
        let mut hard = day(0, Some(150), &[20; 3]);
        for set in &mut hard.sets {
            set.rpe_tenths = Some(100);
        }
        let target = next_target(&[hard], GROWTH, 3, &Weights::Exact(vec![150]));
        assert_eq!((target.change, target.reps), (Move::MoreReps, vec![21; 3]));
    }

    #[test]
    fn a_stall_needs_four_sessions_without_a_better_one() {
        let same = |n| day(n, Some(950), &[9, 8, 8]);
        let mut log: Vec<_> = (0..4).map(same).collect();
        assert!(!stalled(&log, STALL_SESSIONS));
        log.push(same(4));
        assert!(stalled(&log, STALL_SESSIONS));
        assert!(!stalled(&log, 2 * STALL_SESSIONS));
        log.push(day(5, Some(950), &[9, 9, 8]));
        assert!(!stalled(&log, STALL_SESSIONS));

        // Three sets, then more reps in two: that is no stall.
        let mut shorter = vec![day(0, None, &[20, 19, 18])];
        shorter.extend((1..=4).map(|n| day(n, None, &[20 + n as u16, 19])));
        assert!(!stalled(&shorter, STALL_SESSIONS));
    }

    #[test]
    fn a_vest_comes_after_the_top_of_the_range_and_a_heavy_one_later() {
        let at = |reps: u16, vest: i32| {
            let log = [day(0, None, &[reps; 3])];
            next_target(&log, GROWTH, 3, &Weights::Added(vec![vest]))
        };
        assert_eq!(
            (at(8, 200).change, at(8, 200).load),
            (Move::MoreReps, Some(0))
        );
        assert_eq!(at(12, 200).change, Move::Heavier { from: 0 });
        assert_eq!(at(12, 200).load, Some(200));
        assert_eq!(
            at(12, 400).change,
            Move::MoreReps,
            "40 lb is too big a jump"
        );
        assert_eq!(at(20, 400).load, Some(400));
    }

    #[test]
    fn a_load_that_is_not_here_gives_the_nearest_one_that_is() {
        let here = Weights::Exact(vec![200, 300]);
        assert_eq!(here.instead_of(450), Some(300));
        assert_eq!(here.instead_of(100), Some(200));
        assert_eq!(here.instead_of(300), None);
        assert_eq!(Weights::Stack.instead_of(450), None);
    }

    /// Any two weights more than a fifth apart: the setup screen says those come after more reps.
    #[test]
    fn a_jump_over_a_fifth_is_never_made_at_the_top_of_the_range() {
        for (low, high) in [(3, 6), (6, 12), (8, 15), (12, 20)] {
            let range = RepRange {
                low,
                high,
                most: 30,
                far: 30,
                step: 1,
            };
            for from in (50..=1000).step_by(50) {
                let to = from * 6 / 5 + 1;
                let log = [day(0, Some(from), &[high; 3])];
                let next = next_target(&log, range, 3, &Weights::Exact(vec![from, to]));
                assert_eq!(next.change, Move::MoreReps, "{from} to {to}, {low}-{high}");
            }
        }
    }

    /// Whatever was logged, the next load is one the place has, and one step away at most.
    #[test]
    fn the_next_load_is_always_one_there_is() {
        let bells = vec![180, 260, 350, 440, 530];
        for (at, &load) in bells.iter().enumerate() {
            for reps in 1..=40 {
                let log = [
                    day(0, Some(load), &[reps; 3]),
                    day(2, Some(load), &[reps; 3]),
                ];
                let next = next_target(&log, GROWTH, 3, &Weights::Exact(bells.clone()));
                let to = bells.iter().position(|bell| Some(*bell) == next.load);
                assert!(to.is_some_and(|to| to.abs_diff(at) <= 1), "{load} × {reps}");
            }
        }
    }
}
