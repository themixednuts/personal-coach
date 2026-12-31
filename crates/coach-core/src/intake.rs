//! How much protein and energy a day asks for, and how sure that is.
//!
//! - **Protein** follows body weight and the goal. More than the lower end adds little, so that
//!   is what a day is planned for.
//! - **Energy** comes from the owner's own log: what was eaten on the days that were logged
//!   whole, less what the body stored (the weigh-in trend). It is in calories as the owner logs
//!   them, so writing down a little less every day doesn't bend it. It is always a range.
//! - **Estimates** in the diary (`nutrition::ESTIMATE_OFF`) aren't taken for measured: they make
//!   that range wider by as much as they may be off, all the same way. Too many of them and the log
//!   says nothing.
//! - **Before there is enough log**, height, age and sex give a wider starting range, and without
//!   those there is none.
//! - **Creatine** holds water in its first weeks (`supplements::Water`). The scale can't tell that
//!   from food then, so the log from before it, or from after it, is what counts.
//! - Calories a watch says were burned are never used: the best of them are a fifth off.
//!
//! What the owner typed as a target always wins, and all of it can be switched off
//! (`goals::Goal::food_numbers_off`).

use jiff::{ToSpan, civil::Date};
use serde::{Deserialize, Serialize};

use crate::goals::Goal;
use crate::nutrition::ESTIMATE_OFF;
use crate::plan::PlanGoal;
use crate::supplements::Water;

const LB_PER_KG: f64 = 2.204_622_621_85;
const CM_PER_INCH: f64 = 2.54;
/// What a kilogram of body weight holds, and how far off that may be: less for lean people.
const KCAL_PER_KG: f64 = 7700.0;
const KCAL_PER_KG_UNSURE: f64 = 2000.0;

/// How far back the log is read.
pub const WINDOW_DAYS: i32 = 28;
/// Weight swings with the week, so nothing is said before two whole weeks.
pub const LEAST_SPAN_DAYS: i32 = 14;
pub const LEAST_WEIGH_INS: usize = 5;
pub const LEAST_WHOLE_DAYS: usize = 10;
/// A range wider than this either way says nothing useful yet.
const WIDEST: f64 = 400.0;
const NARROWEST: f64 = 100.0;
/// How many standard errors either way hold the truth nine times in ten, with this few weigh-ins.
const NINETY: f64 = 1.8;

/// Below this a day of food needs a doctor's or dietitian's supervision.
const FLOOR_FEMALE: f64 = 1200.0;
const FLOOR: f64 = 1500.0;
const ADULT: i16 = 18;
const HEALTHY_BMI: f64 = 18.5;
/// Protein counts on the weight at this BMI at most: fat needs little of it.
const PROTEIN_BMI: f64 = 30.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Sex {
    Female,
    Male,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Range {
    pub low: u32,
    pub high: u32,
}

/// One diary day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoggedDay {
    pub day: Date,
    pub entries: usize,
    /// The calories of the entries that have any.
    pub kcal: u32,
    /// Of those, what is only estimated.
    pub estimated: u32,
    /// Entries without calories.
    pub unknown: usize,
    /// The owner's answer to "was that everything?".
    pub whole: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DayState {
    NotLogged,
    /// Something was logged, but surely or probably not all of it.
    Partly,
    Whole,
}

impl LoggedDay {
    /// The least that was eaten, if every estimate is too high.
    fn at_least(&self) -> f64 {
        f64::from(self.kcal) - f64::from(self.estimated) * ESTIMATE_OFF
    }
}

/// The least a day must hold to count as whole without the owner saying so.
fn whole_from(days: &[LoggedDay]) -> f64 {
    let mut full: Vec<u32> = days
        .iter()
        .filter(|day| day.whole != Some(false) && day.kcal >= 1000)
        .map(|day| day.kcal)
        .collect();
    full.sort_unstable();
    let middle = full.get(full.len() / 2).copied().unwrap_or(0);
    (f64::from(middle) * 0.6).max(1000.0)
}

/// Which days were logged whole. A coffee alone isn't a day of 5 kcal: it is a day that wasn't
/// written down, unless the owner says it was everything.
pub fn day_states(days: &[LoggedDay]) -> Vec<(Date, DayState)> {
    let least = whole_from(days);
    days.iter()
        .map(|day| {
            let state = match day.whole {
                _ if day.entries == 0 && day.whole != Some(true) => DayState::NotLogged,
                _ if day.unknown > 0 => DayState::Partly,
                Some(true) => DayState::Whole,
                Some(false) => DayState::Partly,
                None if day.at_least() >= least => DayState::Whole,
                None => DayState::Partly,
            };
            (day.day, state)
        })
        .collect()
}

#[derive(Clone, Debug, Default)]
pub struct Facts<'a> {
    pub goal: Option<&'a Goal>,
    pub training: PlanGoal,
    /// Weigh-ins in pounds, oldest first.
    pub weigh_ins: &'a [(Date, f64)],
    pub days: &'a [LoggedDay],
    pub today: Date,
    /// The first weeks of creatine.
    pub water: Option<Water>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ProteinFor {
    Muscle,
    /// Keeping muscle while losing fat.
    LosingFat,
    Health,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Protein {
    #[serde(flatten)]
    pub grams: Range,
    pub per_kg: (f64, f64),
    pub reason: ProteinFor,
    /// For the weight the owner aims for: there is no weigh-in yet, or that one is lower.
    pub by_target: bool,
}

/// Where the calories to stay the same weight come from.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(tag = "from", rename_all = "camelCase")]
pub enum Maintain {
    #[serde(rename_all = "camelCase")]
    Log {
        #[serde(flatten)]
        kcal: Range,
        whole_days: usize,
        /// Of those, the days that are partly estimated.
        estimated_days: usize,
        weigh_ins: usize,
        /// The log up to this day: creatine moves the weight after it.
        until: Option<Date>,
    },
    /// Height, weight, age and sex: right for most people, not for everyone.
    Body {
        #[serde(flatten)]
        kcal: Range,
    },
}

impl Maintain {
    pub fn kcal(&self) -> Range {
        match self {
            Self::Log { kcal, .. } | Self::Body { kcal } => *kcal,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AimFor {
    LoseFat,
    /// Less of a gap, so muscle can still grow.
    LoseFatBuildMuscle,
    BuildMuscle,
    Keep,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Aim {
    #[serde(flatten)]
    pub kcal: Range,
    pub reason: AimFor,
    /// It would have been lower: this is the least without a professional.
    pub at_floor: bool,
}

/// What would make the numbers better, the smallest thing first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "need", rename_all = "camelCase")]
pub enum Missing {
    Weight,
    #[serde(rename_all = "camelCase")]
    WeighIns {
        have: usize,
        want: usize,
    },
    /// There are enough weigh-ins, but not over long enough.
    Days {
        have: usize,
        want: usize,
    },
    #[serde(rename_all = "camelCase")]
    WholeDays {
        have: usize,
        want: usize,
    },
    /// The weight jumps about too much to tell yet.
    Steadier,
    /// Too much of the diary is estimated to tell.
    Labels,
    /// The water that comes with creatine hides what the weight says of food. From this day on it
    /// can tell again.
    Water {
        until: Date,
    },
    /// Height, age and sex, for a starting range.
    AboutYou,
}

/// Why no calories are given, or none below maintenance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Held {
    Under18,
    /// The weight, or the one aimed for, is under the healthy range.
    LowWeight,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Intake {
    pub protein: Option<Protein>,
    pub maintain: Option<Maintain>,
    pub aim: Option<Aim>,
    pub missing: Vec<Missing>,
    pub held: Option<Held>,
    /// Pounds a week, by the weigh-ins. `None` until there are enough.
    pub weekly_lb: Option<f64>,
    /// The first weeks of creatine, while `weekly_lb` has some of them: a gain can be water.
    pub water: Option<Water>,
    /// Losing more than 1% of body weight a week.
    pub too_fast: bool,
}

fn bmi(kg: f64, height_cm: f64) -> f64 {
    kg / (height_cm / 100.0).powi(2)
}

fn round_to(value: f64, step: f64) -> u32 {
    ((value / step).round() * step).max(0.0) as u32
}

fn range(low: f64, high: f64, step: f64) -> Range {
    Range {
        low: round_to(low, step),
        high: round_to(high, step),
    }
}

/// `kg`: the weight, when there is one. Fat that is to go needs no protein, so losing fat counts
/// the weight aimed for.
fn protein(
    kg: Option<f64>,
    aimed_kg: Option<f64>,
    height_cm: Option<f64>,
    training: PlanGoal,
    lose_fat: bool,
) -> Option<Protein> {
    let aimed = aimed_kg.filter(|aimed| kg.is_none_or(|kg| lose_fat && *aimed < kg));
    let kg = aimed.or(kg)?;
    let lifts = matches!(training, PlanGoal::MuscleGrowth | PlanGoal::Strength);
    let (per_kg, reason) = match (lifts, lose_fat) {
        (true, true) => ((1.8, 2.4), ProteinFor::LosingFat),
        (true, false) => ((1.6, 2.2), ProteinFor::Muscle),
        (false, true) => ((1.2, 1.6), ProteinFor::LosingFat),
        (false, false) => ((1.2, 1.6), ProteinFor::Health),
    };
    let counted = height_cm.map_or(kg, |cm| kg.min(PROTEIN_BMI * (cm / 100.0).powi(2)));
    Some(Protein {
        grams: range(counted * per_kg.0, counted * per_kg.1, 5.0),
        per_kg,
        reason,
        by_target: aimed.is_some(),
    })
}

/// Resting energy by Mifflin and St Jeor.
fn resting(kg: f64, cm: f64, age: f64, sex: Sex) -> f64 {
    let base = 10.0 * kg + 6.25 * cm - 5.0 * age;
    match sex {
        Sex::Male => base + 5.0,
        Sex::Female => base - 161.0,
    }
}

/// The formula is within 10% for most people, and days ask 1.4 to 1.8 times resting for most.
fn from_body(resting: f64) -> Range {
    let middle = resting * 1.6;
    let unsure = middle * (0.1_f64.powi(2) + 0.125_f64.powi(2)).sqrt();
    range(middle - unsure, middle + unsure, 50.0)
}

/// A straight line through the weigh-ins: kilograms a day, and its standard error.
struct Line {
    slope: f64,
    error: f64,
}

fn line(points: &[(f64, f64)]) -> Option<Line> {
    let n = points.len() as f64;
    if points.len() < 3 {
        return None;
    }
    let mean_x = points.iter().map(|p| p.0).sum::<f64>() / n;
    let mean_y = points.iter().map(|p| p.1).sum::<f64>() / n;
    let spread: f64 = points.iter().map(|p| (p.0 - mean_x).powi(2)).sum();
    if spread <= 0.0 {
        return None;
    }
    let slope = points
        .iter()
        .map(|p| (p.0 - mean_x) * (p.1 - mean_y))
        .sum::<f64>()
        / spread;
    let left: f64 = points
        .iter()
        .map(|p| (p.1 - mean_y - slope * (p.0 - mean_x)).powi(2))
        .sum();
    // A few weigh-ins can agree by luck. Water alone moves weight by about half a kilogram.
    let scatter = (left / (n - 2.0)).sqrt().max(0.5);
    Some(Line {
        slope,
        error: scatter / spread.sqrt(),
    })
}

/// `guessed`: how many of the calories of a usual day are only estimated.
fn from_log(line: &Line, whole: &[f64], guessed: f64, window: usize) -> Option<Range> {
    let n = whole.len() as f64;
    let mean = whole.iter().sum::<f64>() / n;
    let varies = whole.iter().map(|kcal| (kcal - mean).powi(2)).sum::<f64>() / (n - 1.0);
    // The days that were logged are most of the days there were.
    let unseen = 1.0 - (n / window as f64).min(1.0);
    let eaten = (varies / n * unseen.max(0.1)).sqrt();
    let stored = line.slope * KCAL_PER_KG;
    let unsure = NINETY
        * (eaten.powi(2)
            + (line.error * KCAL_PER_KG).powi(2)
            + (line.slope * KCAL_PER_KG_UNSURE).powi(2))
        .sqrt();
    // The same kind of guess is off the same way every day, so more days don't help.
    let unsure = unsure.hypot(guessed * ESTIMATE_OFF);
    let middle = mean - stored;
    (unsure <= WIDEST && middle > 0.0).then(|| {
        let unsure = unsure.max(NARROWEST);
        range(middle - unsure, middle + unsure, 50.0)
    })
}

/// The weigh-ins and whole days of some weeks, and what they say.
struct Weeks {
    weigh_ins: usize,
    /// Days from the first weigh-in to the last.
    span: f64,
    trend: Option<Line>,
    whole: Vec<f64>,
    /// Of each whole day, what is only estimated.
    estimated: Vec<f64>,
}

impl Weeks {
    fn read(facts: &Facts<'_>, first: Date, last: Date) -> Self {
        let day_number = |day: Date| f64::from((day - first).get_days());
        let points: Vec<(f64, f64)> = facts
            .weigh_ins
            .iter()
            .filter(|(day, _)| *day >= first && *day <= last)
            .map(|(day, lb)| (day_number(*day), lb / LB_PER_KG))
            .collect();
        let span = points
            .first()
            .zip(points.last())
            .map_or(0.0, |(first, last)| last.0 - first.0);
        let enough = points.len() >= LEAST_WEIGH_INS && span >= f64::from(LEAST_SPAN_DAYS);
        // Today isn't over.
        let days: Vec<LoggedDay> = facts
            .days
            .iter()
            .filter(|day| day.day >= first && day.day <= last && day.day < facts.today)
            .copied()
            .collect();
        let (whole, estimated) = day_states(&days)
            .into_iter()
            .zip(&days)
            .filter(|((_, state), _)| *state == DayState::Whole)
            .map(|(_, day)| (f64::from(day.kcal), f64::from(day.estimated)))
            .unzip();
        Self {
            weigh_ins: points.len(),
            span,
            trend: enough.then(|| line(&points)).flatten(),
            whole,
            estimated,
        }
    }

    /// The calories that keep the weight, if there is enough to tell.
    fn keeps(&self) -> Option<Range> {
        let guessed = self.estimated.iter().sum::<f64>() / self.estimated.len().max(1) as f64;
        self.keeps_with(guessed)
    }

    fn keeps_with(&self, guessed: f64) -> Option<Range> {
        let trend = self.trend.as_ref()?;
        (self.whole.len() >= LEAST_WHOLE_DAYS)
            .then(|| from_log(trend, &self.whole, guessed, WINDOW_DAYS as usize))
            .flatten()
    }
}

/// What the day's energy should be, from what keeps the weight.
fn aim(
    maintain: Range,
    kg: f64,
    training: PlanGoal,
    lose_fat: bool,
    sex: Option<Sex>,
    held: Option<Held>,
) -> Aim {
    let builds = matches!(training, PlanGoal::MuscleGrowth);
    let (low, high) = (f64::from(maintain.low), f64::from(maintain.high));
    let keep = Aim {
        kcal: maintain,
        reason: AimFor::Keep,
        at_floor: false,
    };
    if !lose_fat {
        return if builds {
            Aim {
                kcal: range(low * 1.05, high * 1.10, 50.0),
                reason: AimFor::BuildMuscle,
                at_floor: false,
            }
        } else {
            keep
        };
    }
    if held == Some(Held::LowWeight) {
        return keep;
    }
    // Per week, so many percent of body weight; and never more than so many calories a day.
    let (share, most, reason) = if builds {
        (0.005, 300.0, AimFor::LoseFatBuildMuscle)
    } else {
        (0.007, 500.0, AimFor::LoseFat)
    };
    let less = (kg * share * KCAL_PER_KG / 7.0).min(most);
    let floor = match sex {
        Some(Sex::Female) => FLOOR_FEMALE,
        _ => FLOOR,
    };
    Aim {
        kcal: range((low - less).max(floor), (high - less).max(floor), 50.0),
        reason,
        at_floor: low - less < floor,
    }
}

/// Everything there is to say about how much to eat.
pub fn intake(facts: &Facts<'_>) -> Intake {
    let unset = Goal::default();
    let goal = facts.goal.unwrap_or(&unset);
    if goal.food_numbers_off {
        return Intake::default();
    }
    let lose_fat = goal.lose_fat == Some(true);
    let height_cm = goal.height_in.map(|inches| inches * CM_PER_INCH);
    let age = goal.birth_year.map(|year| facts.today.year() - year);
    // Turning 18 this year isn't being 18 yet.
    if age.is_some_and(|age| age <= ADULT) {
        return Intake {
            held: Some(Held::Under18),
            ..Intake::default()
        };
    }
    let mut out = Intake::default();
    let since = facts
        .today
        .checked_sub(jiff::Span::new().days(WINDOW_DAYS))
        .unwrap_or(facts.today);
    let recent: Vec<(Date, f64)> = facts
        .weigh_ins
        .iter()
        .filter(|(day, _)| *day >= since && *day <= facts.today)
        .map(|(day, lb)| (*day, lb / LB_PER_KG))
        .collect();
    let aimed_kg = goal.weight_lb.map(|lb| lb / LB_PER_KG);
    let Some(last_kg) = facts.weigh_ins.last().map(|(_, lb)| lb / LB_PER_KG) else {
        out.protein = protein(None, aimed_kg, height_cm, facts.training, lose_fat);
        out.missing.push(Missing::Weight);
        if goal.height_in.is_none() || age.is_none() || goal.sex.is_none() {
            out.missing.push(Missing::AboutYou);
        }
        return out;
    };
    // One heavy morning doesn't move the numbers.
    let week: Vec<f64> = recent.iter().rev().take(5).map(|(_, kg)| *kg).collect();
    let kg = if week.is_empty() {
        last_kg
    } else {
        week.iter().sum::<f64>() / week.len() as f64
    };
    out.protein = protein(Some(kg), aimed_kg, height_cm, facts.training, lose_fat);
    if height_cm.is_some_and(|cm| {
        bmi(kg, cm) < HEALTHY_BMI
            || (lose_fat && aimed_kg.is_some_and(|aimed| bmi(aimed, cm) < HEALTHY_BMI))
    }) {
        out.held = Some(Held::LowWeight);
    }

    let lately = Weeks::read(facts, since, facts.today);
    out.water = facts.water.filter(|water| water.is_in(since, facts.today));
    if let Some(trend) = &lately.trend {
        let weekly = trend.slope * 7.0;
        out.weekly_lb = Some((weekly * LB_PER_KG * 10.0).round() / 10.0);
        out.too_fast = weekly + NINETY * trend.error * 7.0 < -0.01 * kg;
    }

    let logged = match out.water {
        None => lately.keeps().map(|kcal| (kcal, &lately, None)),
        Some(_) => None,
    };
    // The weeks after the water came, else those before.
    let after = (out.water.filter(|water| water.until <= facts.today))
        .map(|water| Weeks::read(facts, water.until, facts.today));
    let before = out.water.map(|water| {
        let last = water.from.saturating_sub(1.day());
        let weeks = Weeks::read(facts, water.from.saturating_sub(WINDOW_DAYS.days()), last);
        (weeks, last)
    });
    let logged = logged
        .or_else(|| {
            let after = after.as_ref()?;
            Some((after.keeps()?, after, None))
        })
        .or_else(|| {
            let (before, last) = before.as_ref()?;
            Some((before.keeps()?, before, Some(*last)))
        });
    if let Some((kcal, weeks, until)) = logged {
        out.maintain = Some(Maintain::Log {
            kcal,
            whole_days: weeks.whole.len(),
            estimated_days: weeks.estimated.iter().filter(|kcal| **kcal > 0.0).count(),
            weigh_ins: weeks.weigh_ins,
            until,
        });
    } else {
        if lately.weigh_ins < LEAST_WEIGH_INS {
            out.missing.push(Missing::WeighIns {
                have: lately.weigh_ins,
                want: LEAST_WEIGH_INS,
            });
        } else if lately.span < f64::from(LEAST_SPAN_DAYS) {
            out.missing.push(Missing::Days {
                have: lately.span as usize,
                want: LEAST_SPAN_DAYS as usize,
            });
        }
        if lately.whole.len() < LEAST_WHOLE_DAYS {
            out.missing.push(Missing::WholeDays {
                have: lately.whole.len(),
                want: LEAST_WHOLE_DAYS,
            });
        }
        if let Some(water) = out.water {
            out.missing.push(Missing::Water {
                until: water.until.saturating_add(LEAST_SPAN_DAYS.days()),
            });
        } else if out.missing.is_empty() {
            // It would tell if the food were known.
            let known = lately.keeps_with(0.0).is_some();
            out.missing.push(if known {
                Missing::Labels
            } else {
                Missing::Steadier
            });
        }
        match (height_cm, age, goal.sex) {
            (Some(cm), Some(age), Some(sex)) => {
                out.maintain = Some(Maintain::Body {
                    kcal: from_body(resting(kg, cm, f64::from(age), sex)),
                });
            }
            _ => out.missing.insert(0, Missing::AboutYou),
        }
    }
    out.aim = out.maintain.map(|maintain| {
        aim(
            maintain.kcal(),
            kg,
            facts.training,
            lose_fat,
            goal.sex,
            out.held,
        )
    });
    out
}

/// What a day is planned for: the owner's own targets, else these. `None` when nothing is known
/// or the numbers are off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DayTargets {
    pub kcal: Option<Range>,
    pub protein_g: Option<u32>,
    pub own_kcal: bool,
    pub own_protein: bool,
}

pub fn day_targets(goal: &Goal, intake: &Intake) -> DayTargets {
    if goal.food_numbers_off {
        return DayTargets::default();
    }
    let own = goal.calories.map(|kcal| Range {
        low: kcal.into(),
        high: kcal.into(),
    });
    DayTargets {
        kcal: own.or(intake.aim.map(|aim| aim.kcal)),
        protein_g: goal
            .protein_g
            .map(u32::from)
            .or(intake.protein.map(|protein| protein.grams.low)),
        own_kcal: own.is_some(),
        own_protein: goal.protein_g.is_some(),
    }
}

/// Four meals share a day's protein.
const MEALS: u32 = 4;
/// 0.4 g per kilogram a meal for a light person. Only orders dishes, and is never shown.
const MEAL_PROTEIN_UNWEIGHED: u32 = 25;

/// What a meal should bring of the day's protein. Someone who trains for muscle gets dishes with
/// protein first before there is a weight, too.
pub fn meal_protein_g(goal: &Goal, targets: &DayTargets, training: PlanGoal) -> Option<u32> {
    if goal.food_numbers_off {
        return None;
    }
    let lifts = matches!(training, PlanGoal::MuscleGrowth | PlanGoal::Strength);
    targets
        .protein_g
        .map(|grams| grams / MEALS)
        .or(lifts.then_some(MEAL_PROTEIN_UNWEIGHED))
}

/// What a meal should bring on a day with shakes: they already bring some of its protein.
pub fn beside_shakes(meal_protein_g: Option<u32>, shakes_g: u32) -> Option<u32> {
    meal_protein_g
        .map(|grams| grams.saturating_sub(shakes_g / MEALS))
        .filter(|grams| *grams > 0)
}

#[cfg(test)]
mod tests;
