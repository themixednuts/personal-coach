//! How much fits in a session, counting the warm-up, the sets, the rests and getting ready.
//!
//! Short sessions pair movements that don't use the same muscles: supersets build as much
//! strength and muscle in less time (<https://pubmed.ncbi.nlm.nih.gov/39903375/>). The seconds
//! below are coaching practice, on the slow side so that a session ends on time.

use crate::exercises::MuscleArea;

const SECONDS_PER_REP: u32 = 3;
/// Three down, one up.
const SECONDS_PER_SLOW_REP: u32 = 4;
/// Finding the weight and getting into place.
const SET_UP: u32 = 45;
/// Going from one movement of a pair to the other, or changing sides.
const CHANGE_OVER: u32 = 15;
/// Sessions up to this long are paired.
pub const PAIR_UP_TO_MINUTES: u16 = 30;
/// Fewer sets than this of a movement isn't worth getting ready for.
const FEWEST_SETS: u8 = 2;
/// The warm-up is lighter sets of the first movements, so a short session needs little of it.
const WARM_UP: [(u16, u32); 3] = [(45, 300), (20, 180), (0, 120)];

/// A movement that could be in the session, most important first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// Reps in a set, or seconds for a hold.
    pub work: Work,
    pub one_sided: bool,
    pub rest_sec: u16,
    pub most_sets: u8,
    /// Gets a third set before a less important movement gets any, when there is time.
    pub main: bool,
    pub primary: Vec<MuscleArea>,
    pub secondary: Vec<MuscleArea>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    Reps(u16),
    SlowReps(u16),
    Seconds(u16),
}

/// One movement of the session: which candidate, its sets, and the pair it is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fitted {
    pub option: usize,
    pub sets: u8,
    pub pair: Option<u8>,
}

impl Candidate {
    fn set_sec(&self) -> u32 {
        let once = match self.work {
            Work::Reps(reps) => u32::from(reps) * SECONDS_PER_REP,
            Work::SlowReps(reps) => u32::from(reps) * SECONDS_PER_SLOW_REP,
            Work::Seconds(seconds) => u32::from(seconds),
        };
        if self.one_sided {
            once * 2 + CHANGE_OVER
        } else {
            once
        }
    }

    /// Neither trains a muscle the other works hard.
    fn goes_with(&self, other: &Self) -> bool {
        let clash = |a: &Self, b: &Self| {
            a.primary
                .iter()
                .any(|area| b.primary.contains(area) || b.secondary.contains(area))
        };
        !clash(self, other) && !clash(other, self)
    }
}

pub fn warm_up_sec(minutes: u16) -> u32 {
    WARM_UP
        .into_iter()
        .find(|(from, _)| *from <= minutes)
        .map_or(0, |(_, seconds)| seconds)
}

/// The seconds a session takes without its warm-up.
pub fn seconds(options: &[Candidate], session: &[Fitted]) -> u32 {
    let mut total = 0;
    let mut at = 0;
    while let Some(one) = session.get(at) {
        let first = &options[one.option];
        let partner = session
            .get(at + 1)
            .filter(|next| one.pair.is_some() && next.pair == one.pair);
        let rounds = u32::from(one.sets);
        total += match partner {
            Some(next) => {
                let second = &options[next.option];
                let extra = u32::from(next.sets.abs_diff(one.sets));
                // Each rests while the other works, so half the rest is left between rounds.
                let rest = u32::from(first.rest_sec.max(second.rest_sec)) / 2;
                let shared = rounds.min(u32::from(next.sets));
                let longer = if next.sets > one.sets { second } else { first };
                2 * SET_UP
                    + shared * (first.set_sec() + CHANGE_OVER + second.set_sec())
                    + (shared + extra).saturating_sub(1) * rest
                    + extra * longer.set_sec()
            }
            None => {
                SET_UP
                    + rounds * first.set_sec()
                    + rounds.saturating_sub(1) * u32::from(first.rest_sec)
            }
        };
        at += if partner.is_some() { 2 } else { 1 };
    }
    total
}

/// Puts each movement next to the first later one it goes with.
fn pair_up(options: &[Candidate], chosen: &[usize]) -> Vec<Fitted> {
    let mut left = chosen.to_vec();
    let mut session = Vec::new();
    let mut pairs = 0;
    while !left.is_empty() {
        let first = left.remove(0);
        let with = left
            .iter()
            .position(|other| options[first].goes_with(&options[*other]))
            .map(|at| left.remove(at));
        let pair = with.map(|_| {
            pairs += 1;
            pairs
        });
        session.extend(
            [Some(first), with]
                .into_iter()
                .flatten()
                .map(|option| Fitted {
                    option,
                    sets: FEWEST_SETS,
                    pair,
                }),
        );
    }
    session
}

/// Half sets each muscle may still get: two for a set that targets it, one for a set it helps in.
pub type Open = [(MuscleArea, u32)];

/// Whether every muscle a movement targets has room for a set.
fn has_room(option: &Candidate, open: &Open) -> bool {
    let mut of_primary = open
        .iter()
        .filter(|(area, _)| option.primary.contains(area));
    of_primary.all(|(_, left)| *left >= 2)
}

fn half_sets(option: &Candidate, area: &MuscleArea) -> u32 {
    if option.primary.contains(area) {
        2
    } else {
        u32::from(option.secondary.contains(area))
    }
}

fn take(option: &Candidate, sets: u8, open: &mut Open) {
    for (area, left) in open {
        *left = left.saturating_sub(half_sets(option, area) * u32::from(sets));
    }
}

/// Undoes one set of `take`.
fn take_back(option: &Candidate, open: &mut Open) {
    for (area, left) in open {
        *left += half_sets(option, area);
    }
}

/// The session that fits the time and what the muscles may still get: as many movements as get
/// `FEWEST_SETS`, in order of importance and up to `most_moves`, then more sets for the most
/// important ones. A session too short for one movement gets a single one anyway. `percent` is how
/// long everything takes the owner, 100 being as counted here (`pace`).
pub fn fit(
    options: &[Candidate],
    minutes: u16,
    percent: u32,
    warm_up: bool,
    most_moves: usize,
    open: &mut Open,
) -> Vec<Fitted> {
    let warm_up = if warm_up { warm_up_sec(minutes) } else { 0 };
    let budget = (u32::from(minutes) * 6_000 / percent.max(1)).saturating_sub(warm_up);
    let arrange = |chosen: &[usize]| {
        if minutes <= PAIR_UP_TO_MINUTES {
            pair_up(options, chosen)
        } else {
            chosen
                .iter()
                .map(|&option| Fitted {
                    option,
                    sets: FEWEST_SETS,
                    pair: None,
                })
                .collect()
        }
    };
    let mut chosen: Vec<usize> = Vec::new();
    let mut ahead = Vec::new();
    for (at, option) in options.iter().enumerate() {
        if chosen.len() >= most_moves {
            break;
        }
        if !has_room(option, open) {
            continue;
        }
        chosen.push(at);
        if chosen.len() > 1 && seconds(options, &arrange(&chosen)) > budget {
            chosen.pop();
            continue;
        }
        take(option, FEWEST_SETS, open);
        if option.main && minutes > PAIR_UP_TO_MINUTES && has_room(option, open) {
            take(option, 1, open);
            ahead.push(at);
        }
    }
    // The sets put aside above are handed out first, now that the movements are known.
    for at in ahead {
        take_back(&options[at], open);
    }
    let mut session = arrange(&chosen);
    loop {
        let mut grew = false;
        for &option in &chosen {
            let Some(at) = session.iter().position(|one| one.option == option) else {
                continue;
            };
            if session[at].sets >= options[option].most_sets || !has_room(&options[option], open) {
                continue;
            }
            session[at].sets += 1;
            if seconds(options, &session) > budget {
                session[at].sets -= 1;
            } else {
                take(&options[option], 1, open);
                grew = true;
            }
        }
        if !grew {
            return session;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use MuscleArea as A;

    fn option(primary: &[A], secondary: &[A], reps: u16, one_sided: bool) -> Candidate {
        Candidate {
            work: Work::Reps(reps),
            one_sided,
            rest_sec: 90,
            most_sets: 4,
            main: true,
            primary: primary.to_vec(),
            secondary: secondary.to_vec(),
        }
    }

    fn full_body() -> Vec<Candidate> {
        vec![
            option(&[A::Quadriceps], &[A::Gluteal, A::Calves], 12, false),
            option(&[A::UpperBack], &[A::Biceps], 8, false),
            option(&[A::Chest], &[A::Triceps, A::FrontDeltoids], 12, false),
            option(&[A::Hamstring], &[A::Gluteal, A::LowerBack], 10, true),
            option(&[A::FrontDeltoids], &[A::Triceps], 8, true),
            option(&[A::Abs], &[], 12, false),
        ]
    }

    fn plenty() -> Vec<(A, u32)> {
        crate::training::ALL_AREAS.map(|area| (area, 100)).to_vec()
    }

    #[test]
    fn twenty_minutes_hold_a_leg_a_pull_and_a_push_in_pairs() {
        let options = full_body();
        let session = fit(&options, 20, 100, true, 6, &mut plenty());
        assert!(session.len() >= 4, "{session:?}");
        for needed in 0..3 {
            assert!(session.iter().any(|one| one.option == needed));
        }
        for pair in session.chunks(2).filter(|pair| pair.len() == 2) {
            assert_eq!(pair[0].pair, pair[1].pair);
            assert!(options[pair[0].option].goes_with(&options[pair[1].option]));
        }
        assert!(seconds(&options, &session) + warm_up_sec(20) <= 20 * 60);
    }

    #[test]
    fn every_length_ends_on_time_and_longer_ones_hold_no_less() {
        let options = full_body();
        let mut before = 0;
        for minutes in 10..=180 {
            let session = fit(&options, minutes, 100, true, 6, &mut plenty());
            assert!(!session.is_empty());
            let total = seconds(&options, &session) + warm_up_sec(minutes);
            assert!(total <= u32::from(minutes) * 60, "{minutes} min: {total} s");
            assert!(session.iter().all(|one| (2..=4).contains(&one.sets)));
            if minutes % 15 == 0 && minutes > PAIR_UP_TO_MINUTES {
                let sets: u32 = session.iter().map(|one| u32::from(one.sets)).sum();
                assert!(sets >= before, "{minutes} min: {sets} after {before}");
                before = sets;
            }
        }
    }

    #[test]
    fn movements_for_the_same_muscles_are_never_paired() {
        let press = option(&[A::Chest], &[A::Triceps], 10, false);
        let dips = option(&[A::Triceps], &[A::Chest], 10, false);
        let session = fit(&[press, dips], 30, 100, false, 2, &mut plenty());
        assert!(session.iter().all(|one| one.pair.is_none()), "{session:?}");
    }

    #[test]
    fn a_muscle_that_has_had_enough_gets_no_sets() {
        let options = full_body();
        let mut open = plenty();
        for (area, left) in &mut open {
            if *area == A::Quadriceps {
                *left = 1;
            } else if *area == A::Chest {
                *left = 6;
            }
        }
        let session = fit(&options, 60, 100, true, 6, &mut open);
        assert!(session.iter().all(|one| one.option != 0));
        let press = session.iter().find(|one| one.option == 2);
        assert_eq!(press.map(|one| one.sets), Some(3));
    }
}
