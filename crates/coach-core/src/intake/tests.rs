use jiff::ToSpan;
use jiff::civil::date;

use super::*;

const TODAY: Date = date(2031, 3, 31);

fn ago(days: i64) -> Date {
    TODAY.checked_sub(days.days()).unwrap()
}

fn eaten(day: Date, entries: usize, kcal: u32) -> LoggedDay {
    LoggedDay {
        day,
        entries,
        kcal,
        estimated: 0,
        unknown: 0,
        whole: None,
    }
}

fn person(lose_fat: bool) -> Goal {
    Goal {
        lose_fat: Some(lose_fat),
        height_in: Some(70.0),
        birth_year: Some(1995),
        sex: Some(Sex::Male),
        ..Goal::default()
    }
}

#[test]
fn a_coffee_is_not_a_day_of_five_calories() {
    let mut days: Vec<LoggedDay> = (2..12).map(|n| eaten(ago(n), 4, 2300)).collect();
    days.push(eaten(ago(1), 1, 5));
    days.push(eaten(ago(12), 0, 0));
    days.push(eaten(ago(13), 2, 1200));
    days.push(LoggedDay {
        unknown: 1,
        ..eaten(ago(14), 4, 2300)
    });
    let state = |days: &[LoggedDay], day: Date| {
        let found = day_states(days).into_iter().find(|(d, _)| *d == day);
        found.unwrap().1
    };
    assert_eq!(state(&days, ago(2)), DayState::Whole);
    assert_eq!(state(&days, ago(1)), DayState::Partly);
    assert_eq!(state(&days, ago(12)), DayState::NotLogged);
    assert_eq!(state(&days, ago(13)), DayState::Partly, "half a usual day");
    assert_eq!(state(&days, ago(14)), DayState::Partly, "one unknown meal");
    // The owner knows better, both ways.
    days[0].whole = Some(false);
    days[10].whole = Some(true);
    assert_eq!(state(&days, ago(2)), DayState::Partly);
    assert_eq!(state(&days, ago(1)), DayState::Whole);
}

#[test]
fn with_nothing_known_it_asks_for_one_weight_and_makes_nothing_up() {
    let facts = Facts {
        training: PlanGoal::MuscleGrowth,
        today: TODAY,
        ..Facts::default()
    };
    let nothing = intake(&facts);
    assert_eq!(nothing.missing, [Missing::Weight, Missing::AboutYou]);
    assert_eq!((nothing.protein, nothing.maintain), (None, None));
    assert_eq!(
        day_targets(&Goal::default(), &nothing),
        DayTargets::default()
    );

    // One weigh-in is enough for protein, not for calories.
    let one = intake(&Facts {
        weigh_ins: &[(ago(3), 176.4)],
        ..facts.clone()
    });
    let protein = one.protein.unwrap();
    assert_eq!((protein.grams.low, protein.grams.high), (130, 175));
    assert_eq!(protein.reason, ProteinFor::Muscle);
    assert_eq!((one.maintain, one.aim), (None, None));
    assert_eq!(one.missing[0], Missing::AboutYou);
    let less = Goal {
        lose_fat: Some(true),
        ..Goal::default()
    };
    let both = intake(&Facts {
        goal: Some(&less),
        weigh_ins: &[(ago(3), 176.4)],
        ..facts
    });
    assert_eq!(both.protein.unwrap().grams.low, 145);
}

#[test]
fn a_formula_gives_a_wide_range_and_a_floor() {
    let weigh_ins = [(ago(3), 176.4)];
    let about = |goal: &Goal, training| {
        intake(&Facts {
            goal: Some(goal),
            training,
            weigh_ins: &weigh_ins,
            today: TODAY,
            ..Facts::default()
        })
    };
    let keep = about(&person(false), PlanGoal::General);
    let Some(Maintain::Body { kcal }) = keep.maintain else {
        panic!("{keep:?}")
    };
    assert_eq!((kcal.low, kcal.high), (2350, 3200));
    assert_eq!(keep.aim.unwrap().kcal, kcal);
    let lose = about(&person(true), PlanGoal::General).aim.unwrap();
    assert_eq!((lose.kcal.low, lose.at_floor), (1850, false));
    let both = about(&person(true), PlanGoal::MuscleGrowth).aim.unwrap();
    assert_eq!(
        (both.kcal.low, both.reason),
        (2050, AimFor::LoseFatBuildMuscle)
    );

    let small = Goal {
        height_in: Some(60.0),
        birth_year: Some(1961),
        sex: Some(Sex::Female),
        ..person(true)
    };
    let small = intake(&Facts {
        goal: Some(&small),
        weigh_ins: &[(ago(3), 125.0)],
        today: TODAY,
        ..Facts::default()
    });
    let aim = small.aim.unwrap();
    assert_eq!((aim.kcal.low, aim.at_floor), (1200, true));
}

#[test]
fn no_deficit_for_a_low_weight_and_no_numbers_for_the_young_or_the_unwilling() {
    let light = [(ago(3), 120.0)];
    let facts = |goal| Facts {
        goal: Some(goal),
        training: PlanGoal::MuscleGrowth,
        weigh_ins: &light,
        today: TODAY,
        ..Facts::default()
    };
    let thin = person(true);
    let found = intake(&facts(&thin));
    assert_eq!(found.held, Some(Held::LowWeight));
    assert_eq!(found.aim.unwrap().reason, AimFor::Keep);

    let aims_low = Goal {
        weight_lb: Some(120.0),
        ..person(true)
    };
    let found = intake(&Facts {
        weigh_ins: &[(ago(3), 176.0)],
        ..facts(&aims_low)
    });
    assert_eq!(found.held, Some(Held::LowWeight));
    assert_eq!(found.aim.unwrap().reason, AimFor::Keep);

    let young = Goal {
        birth_year: Some(2013),
        ..person(true)
    };
    let found = intake(&facts(&young));
    assert_eq!(found.held, Some(Held::Under18));
    assert_eq!((found.protein, found.aim), (None, None));

    let off = Goal {
        food_numbers_off: true,
        calories: Some(2200),
        ..person(true)
    };
    assert_eq!(intake(&facts(&off)), Intake::default());
    assert_eq!(day_targets(&off, &found), DayTargets::default());
}

#[test]
fn the_owners_own_targets_win() {
    let goal = Goal {
        calories: Some(2222),
        protein_g: Some(111),
        ..person(true)
    };
    let found = intake(&Facts {
        goal: Some(&goal),
        weigh_ins: &[(ago(3), 176.4)],
        today: TODAY,
        ..Facts::default()
    });
    let day = day_targets(&goal, &found);
    assert_eq!(
        day.kcal,
        Some(Range {
            low: 2222,
            high: 2222
        })
    );
    assert_eq!(
        (day.protein_g, day.own_kcal, day.own_protein),
        (Some(111), true, true)
    );
}

// ---- Invented people ----

/// The same numbers every time.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut x = self.0;
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((x ^ (x >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Around 0, mostly within 1.
    fn swing(&mut self) -> f64 {
        (0..12).map(|_| self.next()).sum::<f64>() - 6.0
    }
}

#[derive(Clone, Copy, Debug)]
struct Eater {
    burns: f64,
    eats: f64,
    kg: f64,
    /// How much of what is eaten gets written down on a whole day.
    writes: f64,
    /// Out of ten days: written whole, and written in part. The rest are empty.
    whole: f64,
    partly: f64,
    weigh_every: i64,
}

fn log_of(eater: Eater, dice: &mut Dice, days: i64) -> (Vec<(Date, f64)>, Vec<LoggedDay>) {
    let (mut kg, mut weigh_ins, mut diary) = (eater.kg, Vec::new(), Vec::new());
    for n in (1..=days).rev() {
        let ate = eater.eats * (1.0 + 0.15 * dice.swing());
        kg += (ate - eater.burns) / 7700.0;
        if n % eater.weigh_every == 0 {
            weigh_ins.push((ago(n), (kg + 0.6 * dice.swing()) * LB_PER_KG));
        }
        let roll = dice.next() * 10.0;
        diary.push(if roll < eater.whole {
            eaten(ago(n), 4, (ate * eater.writes) as u32)
        } else if roll < eater.whole + eater.partly {
            eaten(
                ago(n),
                1,
                (ate * eater.writes * (0.05 + 0.45 * dice.next())) as u32,
            )
        } else {
            eaten(ago(n), 0, 0)
        });
    }
    (weigh_ins, diary)
}

fn eaters() -> impl Iterator<Item = Eater> {
    let gaps = [-600.0, -250.0, 0.0, 250.0];
    [1700.0, 2300.0, 3000.0]
        .into_iter()
        .flat_map(move |burns| gaps.map(|gap| (burns, burns + gap)))
        .flat_map(|(burns, eats)| [0.75, 1.0].map(|writes| (burns, eats, writes)))
        .flat_map(|(burns, eats, writes)| {
            [(9.0, 1.0), (6.0, 3.0), (2.0, 5.0)].map(|(whole, partly)| Eater {
                burns,
                eats,
                kg: 80.0,
                writes,
                whole,
                partly,
                weigh_every: 1,
            })
        })
        .flat_map(|eater| {
            [1, 3].map(|weigh_every| Eater {
                weigh_every,
                ..eater
            })
        })
}

#[test]
fn the_log_finds_what_a_person_burns_and_says_nothing_too_early() {
    let (mut told, mut right, mut widest) = (0, 0, 0);
    for seed in 1..=10 {
        let mut dice = Dice(seed);
        for (eater, days) in eaters().flat_map(|eater| [(eater, 10), (eater, 28)]) {
            let (weigh_ins, diary) = log_of(eater, &mut dice, days);
            let found = intake(&Facts {
                weigh_ins: &weigh_ins,
                days: &diary,
                today: TODAY,
                ..Facts::default()
            });
            let Some(Maintain::Log {
                kcal, whole_days, ..
            }) = found.maintain
            else {
                assert!(!found.missing.is_empty(), "{eater:?}");
                continue;
            };
            assert!(days == 28, "ten days say nothing: {eater:?}");
            assert!(whole_days >= LEAST_WHOLE_DAYS, "{eater:?}");
            // What they burn, in the calories they write down.
            let truth = eater.eats * eater.writes - (eater.eats - eater.burns);
            told += 1;
            widest = widest.max(kcal.high - kcal.low);
            let held = (f64::from(kcal.low)..=f64::from(kcal.high)).contains(&truth);
            right += u32::from(held);
        }
    }
    println!("{told} ranges, {right} held the truth, the widest {widest} kcal");
    assert!(told >= 600, "{told}");
    assert!(right * 100 >= told * 90, "{right} of {told}");
    assert!(widest <= 850, "{widest}");
}

/// The same diary, with some of its calories only estimated.
fn guessed(diary: &[LoggedDay], part: f64) -> Vec<LoggedDay> {
    let days = diary.iter().map(|day| LoggedDay {
        estimated: (f64::from(day.kcal) * part) as u32,
        ..*day
    });
    days.collect()
}

#[test]
fn estimates_make_the_range_wider_and_too_many_say_nothing() {
    let mut dice = Dice(3);
    let eater = Eater {
        burns: 2300.0,
        eats: 2300.0,
        kg: 80.0,
        writes: 1.0,
        whole: 9.0,
        partly: 1.0,
        weigh_every: 1,
    };
    let (weigh_ins, diary) = log_of(eater, &mut dice, 28);
    let of = |days: &[LoggedDay]| {
        intake(&Facts {
            weigh_ins: &weigh_ins,
            days,
            today: TODAY,
            ..Facts::default()
        })
    };
    let wide = |found: &Intake| found.maintain.map(|m| m.kcal().high - m.kcal().low);
    let measured = of(&diary);
    let some = of(&guessed(&diary, 0.3));
    assert!(wide(&some) > wide(&measured));
    let Some(Maintain::Log { estimated_days, .. }) = some.maintain else {
        panic!("a dinner a day may be a guess: {some:?}");
    };
    assert!(estimated_days >= LEAST_WHOLE_DAYS);
    let all = of(&guessed(&diary, 1.0));
    assert_eq!(all.maintain, None);
    assert!(all.missing.contains(&Missing::Labels), "{all:?}");
}

#[test]
fn a_weight_to_reach_is_enough_for_protein_and_the_first_weigh_in_does_not_move_it() {
    let goal = Goal {
        lose_fat: Some(true),
        weight_lb: Some(160.0),
        ..Goal::default()
    };
    let facts = Facts {
        goal: Some(&goal),
        training: PlanGoal::MuscleGrowth,
        today: TODAY,
        ..Facts::default()
    };
    let before = intake(&facts);
    let protein = before.protein.unwrap();
    assert_eq!((protein.grams.low, protein.grams.high), (130, 175));
    assert!(protein.by_target);
    assert_eq!(before.missing[0], Missing::Weight, "still the thing to do");
    assert_eq!(before.maintain, None, "calories need more than that");
    let weighed = intake(&Facts {
        weigh_ins: &[(TODAY, 190.0)],
        ..facts.clone()
    });
    assert_eq!(weighed.protein, before.protein);
    // Lighter than that already: it is about what they weigh.
    let lighter = intake(&Facts {
        weigh_ins: &[(TODAY, 150.0)],
        ..facts
    });
    assert!(!lighter.protein.unwrap().by_target);
}

#[test]
fn every_aim_stays_within_the_limits() {
    for sex in [None, Some(Sex::Female), Some(Sex::Male)] {
        for training in [
            PlanGoal::MuscleGrowth,
            PlanGoal::Strength,
            PlanGoal::General,
        ] {
            for lose_fat in [false, true] {
                for pounds in (90..400).step_by(10) {
                    for height in [58.0, 66.0, 76.0] {
                        let goal = Goal {
                            sex: sex.or(Some(Sex::Male)),
                            height_in: Some(height),
                            ..person(lose_fat)
                        };
                        let found = intake(&Facts {
                            goal: Some(&goal),
                            training,
                            weigh_ins: &[(ago(1), f64::from(pounds))],
                            today: TODAY,
                            ..Facts::default()
                        });
                        let (aim, keep) = (found.aim.unwrap(), found.maintain.unwrap().kcal());
                        let floor = if goal.sex == Some(Sex::Female) {
                            1200
                        } else {
                            1500
                        };
                        assert!(aim.kcal.low <= aim.kcal.high);
                        assert!(aim.kcal.low >= floor.min(keep.low), "{pounds} lb: {aim:?}");
                        assert!(keep.low.saturating_sub(aim.kcal.low) <= 500, "{aim:?}");
                        assert!(aim.kcal.high <= keep.high * 110 / 100 + 25, "{aim:?}");
                        let protein = found.protein.unwrap().grams;
                        assert!(protein.low >= 40 && protein.high <= 300, "{protein:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn losing_too_fast_is_said_and_steady_loss_is_not() {
    let falling = |weekly: f64| -> Vec<(Date, f64)> {
        (1..=24)
            .rev()
            .map(|n| (ago(n), 176.0 + weekly * n as f64 / 7.0))
            .collect()
    };
    let found = |weigh_ins: &[(Date, f64)]| {
        intake(&Facts {
            weigh_ins,
            today: TODAY,
            ..Facts::default()
        })
    };
    let fast = found(&falling(3.5));
    assert_eq!((fast.weekly_lb, fast.too_fast), (Some(-3.5), true));
    let steady = found(&falling(1.0));
    assert_eq!((steady.weekly_lb, steady.too_fast), (Some(-1.0), false));
}

/// A steady weight on 2300 kcal a day, and 1.5 kg of water in the four weeks after a day.
fn with_water(days: i64, started: i64) -> (Vec<(Date, f64)>, Vec<LoggedDay>) {
    let weigh_ins = (0..days)
        .rev()
        .map(|n| {
            let since = (started - n).clamp(0, 28) as f64;
            (ago(n), 176.4 + 1.5 * LB_PER_KG * since / 28.0)
        })
        .collect();
    (
        weigh_ins,
        (1..days).map(|n| eaten(ago(n), 4, 2300)).collect(),
    )
}

fn started(days: i64) -> Option<Water> {
    Some(Water {
        from: ago(days),
        until: ago(days - 28),
        sure: true,
    })
}

#[test]
fn water_from_creatine_is_not_too_much_food() {
    let goal = person(false);
    let of = |(weigh_ins, days): &(Vec<(Date, f64)>, Vec<LoggedDay>), water| {
        intake(&Facts {
            goal: Some(&goal),
            weigh_ins,
            days,
            today: TODAY,
            water,
            ..Facts::default()
        })
    };
    let middle = |found: &Intake| {
        let kcal = found.maintain.unwrap().kcal();
        (kcal.low + kcal.high) / 2
    };

    // Two weeks in, after a month of logging: what was known before still holds.
    let log = with_water(60, 14);
    let fooled = of(&log, None);
    assert!(middle(&fooled) < 2150, "the scale alone blames the food");
    let found = of(&log, started(14));
    let Some(Maintain::Log { until, .. }) = found.maintain else {
        panic!("{found:?}")
    };
    assert_eq!((middle(&found), until), (2300, Some(ago(15))));
    assert_eq!(found.water, started(14));
    assert!(
        found.weekly_lb.unwrap() > 0.3,
        "it is still what the scale says"
    );

    // With no log from before, it waits, and says until when.
    let short = with_water(20, 19);
    let found = of(&short, started(19));
    assert!(matches!(found.maintain, Some(Maintain::Body { .. })));
    let until = ago(-9 - 14);
    assert_eq!(found.missing, [Missing::Water { until }]);

    // Weeks after it, the log is read as ever.
    let log = with_water(80, 45);
    let found = of(&log, started(45));
    let Some(Maintain::Log { until, .. }) = found.maintain else {
        panic!("{found:?}")
    };
    assert_eq!((middle(&found), until), (2300, None));
    let long_ago = of(&with_water(120, 100), started(100));
    assert_eq!((middle(&long_ago), long_ago.water), (2300, None));
}

#[test]
fn a_shake_leaves_less_protein_for_the_meals() {
    assert_eq!(beside_shakes(Some(35), 0), Some(35));
    assert_eq!(beside_shakes(Some(35), 24), Some(29));
    assert_eq!(beside_shakes(Some(20), 100), None, "nothing left to bring");
    assert_eq!(beside_shakes(None, 24), None);
}
