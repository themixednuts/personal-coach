//! Shakes and supplements the owner takes: what is in them, when one is due, and what they do to
//! the scale.
//!
//! - **A shake** is food made of parts (powder, milk, banana). Its label values add up, and what
//!   isn't known stays unknown. It is one entry in the diary and counts there only.
//! - **A supplement** is one thing with an amount. It has no food values and is in no diary.
//! - **Due** goes by the time the owner is up, not by the calendar: a day ends when they sleep. A
//!   missed one is over, and never made up for.
//! - **Creatine** holds water in the muscles. Starting it commonly adds 1 to 2 kg in the first
//!   month (NIH Office of Dietary Supplements), so the weight says little about fat until then
//!   ([`Water`]).
//!
//! Nothing here says to take, start or raise anything. The amounts are the owner's.

use jiff::{ToSpan, civil::Date};
use serde::{Deserialize, Serialize};

use crate::nutrition::{FoodEntry, FoodSource};
use crate::units::{Quantity, base_factor, canonical_unit};

const MAX_NAME: usize = 80;
const MAX_PARTS: usize = 12;
/// A diary entry's portion.
const MAX_PORTION: usize = 120;
/// How much more than one serving can be taken at once.
pub const MAX_SERVINGS: f64 = 20.0;

/// The usual amount of creatine is 3 to 5 g a day (NIH ODS; ISSN 2017).
const CREATINE_USUAL_G: f64 = 5.0;
/// What the FDA cites as not generally linked to harm in most adults, a day.
const CAFFEINE_USUAL_G: f64 = 0.4;

/// Muscles fill up with creatine, and the water that goes with it, in 3 to 4 weeks at 3 to 5 g a
/// day, and in one when loading (ISSN 2017).
pub const WATER_DAYS: i32 = 28;

/// From here on a tub is nearly empty: about a week of it is left.
const LOW_SERVINGS: f64 = 7.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Shake,
    Supplement,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Often {
    Daily,
    TrainingDays,
    /// Never due.
    Whenever,
}

/// What the app knows something about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Substance {
    Creatine,
    Caffeine,
}

impl Substance {
    const ALL: [Self; 2] = [Self::Creatine, Self::Caffeine];

    fn words(self) -> &'static [&'static str] {
        match self {
            Self::Creatine => &["creatine", "creapure"],
            Self::Caffeine => &["caffeine"],
        }
    }

    fn usual_g(self) -> f64 {
        match self {
            Self::Creatine => CREATINE_USUAL_G,
            Self::Caffeine => CAFFEINE_USUAL_G,
        }
    }
}

/// Food values. `None` is not known, never zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Values {
    #[serde(default)]
    pub calories: Option<f64>,
    #[serde(default)]
    pub protein_g: Option<f64>,
    #[serde(default)]
    pub carbs_g: Option<f64>,
    #[serde(default)]
    pub fat_g: Option<f64>,
}

impl Values {
    pub const ZERO: Self = Self {
        calories: Some(0.0),
        protein_g: Some(0.0),
        carbs_g: Some(0.0),
        fat_g: Some(0.0),
    };

    pub fn is_unknown(&self) -> bool {
        *self == Self::default()
    }

    fn all(&self) -> [Option<f64>; 4] {
        [self.calories, self.protein_g, self.carbs_g, self.fat_g]
    }

    fn plus(self, other: Self) -> Self {
        let add = |a: Option<f64>, b: Option<f64>| a.zip(b).map(|(a, b)| a + b);
        Self {
            calories: add(self.calories, other.calories),
            protein_g: add(self.protein_g, other.protein_g),
            carbs_g: add(self.carbs_g, other.carbs_g),
            fat_g: add(self.fat_g, other.fat_g),
        }
    }

    pub fn times(self, servings: f64) -> Self {
        let times = |value: Option<f64>| value.map(|value| value * servings);
        Self {
            calories: times(self.calories),
            protein_g: times(self.protein_g),
            carbs_g: times(self.carbs_g),
            fat_g: times(self.fat_g),
        }
    }
}

/// One thing that goes into it, for one serving.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Part {
    pub name: String,
    /// `None` when the owner didn't say how much.
    #[serde(default)]
    pub amount: Option<Quantity>,
    #[serde(default)]
    pub unit: Option<String>,
    /// For that amount.
    #[serde(default)]
    pub values: Values,
    /// Where the values are from.
    #[serde(default = "estimate")]
    pub source: FoodSource,
    #[serde(default)]
    pub product_id: Option<String>,
    /// The batch in the kitchen it is taken from.
    #[serde(default)]
    pub tub: Option<String>,
}

fn estimate() -> FoodSource {
    FoodSource::Estimate
}

impl Part {
    fn substance(&self) -> Option<Substance> {
        let name = self.name.to_lowercase();
        Substance::ALL
            .into_iter()
            .find(|substance| substance.words().iter().any(|word| name.contains(word)))
    }

    fn grams(&self) -> Option<f64> {
        let (dimension, factor) = base_factor(self.unit.as_deref()?)?;
        let is_mass = dimension == crate::units::Dimension::Mass;
        is_mass.then_some(self.amount?.as_f64() * factor)
    }

    /// Creatine stirred into a shake is no food, so it doesn't make the shake's values unknown.
    fn food_values(&self) -> Values {
        if self.values.is_unknown() && self.substance().is_some() {
            Values::ZERO
        } else {
            self.values
        }
    }

    fn text(&self, servings: f64) -> Option<String> {
        let amount = number(several(self.amount?.as_f64(), servings));
        Some(match &self.unit {
            Some(unit) => format!("{amount} {unit}"),
            None => amount,
        })
    }

    /// What one serving takes from a batch, in the batch's own unit. `None` when that can't be
    /// told.
    pub fn from_tub(&self, tub: &Tub<'_>) -> Option<Quantity> {
        if tub.unit == SERVING {
            return Some(Quantity::ONE);
        }
        let (amount, unit) = (self.amount?, self.unit.as_deref()?);
        if let Some(amount) = amount.convert(unit, tub.unit) {
            return Some(amount);
        }
        // One tub of 900 g loses a thirtieth of itself.
        let (holds, each) = tub.each?;
        let amount = amount.convert(unit, each)?;
        (!holds.is_zero())
            .then(|| Quantity::from_f64(amount.as_f64() / holds.as_f64()))
            .flatten()
    }
}

/// The unit of a batch that is counted in servings.
pub const SERVING: &str = "serving";

/// How a batch in the kitchen is counted.
#[derive(Clone, Copy, Debug)]
pub struct Tub<'a> {
    pub unit: &'a str,
    pub each: Option<(Quantity, &'a str)>,
}

/// Whole servings left of a batch, and whether it is time to think of another.
pub fn left(quantity: Quantity, a_serving: Quantity) -> Option<(u32, bool)> {
    (!a_serving.is_zero()).then(|| {
        let left = quantity.as_f64() / a_serving.as_f64();
        ((left + 0.001).floor() as u32, left <= LOW_SERVINGS + 0.001)
    })
}

/// Since when the owner takes creatine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "when", rename_all = "camelCase", deny_unknown_fields)]
pub enum Started {
    /// Over a month ago: the water is in the weight already.
    Before,
    On {
        day: Date,
    },
}

/// Something the owner takes, as one serving.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Supplement {
    pub name: String,
    pub kind: Kind,
    pub often: Often,
    /// A supplement is one part.
    pub parts: Vec<Part>,
    /// Only asked, and only kept, for creatine. `None`: not answered.
    #[serde(default)]
    pub started: Option<Started>,
}

fn clean(name: &str) -> Option<String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let fits = !name.is_empty() && name.chars().count() <= MAX_NAME;
    (fits && !name.chars().any(char::is_control)).then_some(name)
}

/// How much some servings are. Servings are kept in thousandths, so 7 g of a 3 g serving comes back
/// as 6.999: the roundest amount that is as close as that is what was meant.
fn several(amount: f64, servings: f64) -> f64 {
    let exact = amount * servings;
    let whole = (servings - servings.round()).abs() < 1e-9;
    let steps = [100.0, 10.0, 1.0, 0.1, 0.01];
    (steps.into_iter())
        .map(|step| (exact / step).round() * step)
        .find(|round| !whole && *round > 0.0 && (round - exact).abs() <= amount * 0.0005 + 1e-9)
        .unwrap_or(exact)
}

/// "5", "2.5", "0.333".
pub fn number(value: f64) -> String {
    format!("{}", (value * 1000.0).round() / 1000.0)
}

impl Supplement {
    /// As it is kept, or what to correct.
    pub fn checked(self) -> Result<Self, &'static str> {
        let name = clean(&self.name).ok_or("Enter a name, up to 80 characters.")?;
        if self.parts.is_empty() || self.parts.len() > MAX_PARTS {
            return Err("Something with 1 to 12 parts can be kept.");
        }
        if self.kind == Kind::Supplement && self.parts.len() > 1 {
            return Err("A supplement is one thing. Add a shake for something mixed.");
        }
        let supplement = self.kind == Kind::Supplement;
        let mut parts = Vec::with_capacity(self.parts.len());
        for part in self.parts {
            let unit = match part.unit.as_deref().map(str::trim) {
                None | Some("") => None,
                Some(unit) => Some(canonical_unit(unit).ok_or("Enter a unit, such as g.")?),
            };
            if part.amount.is_some_and(Quantity::is_zero) {
                return Err("Enter an amount above zero, or leave it blank.");
            }
            if part.amount.is_none() && unit.is_some() && supplement {
                return Err("Enter how much, or leave the unit blank too.");
            }
            let sane = |value: f64| value.is_finite() && (0.0..=10_000.0).contains(&value);
            if !part.values.all().into_iter().flatten().all(sane) {
                return Err("Enter values from 0 to 10,000, or leave them blank.");
            }
            parts.push(Part {
                name: if supplement {
                    name.clone()
                } else {
                    clean(&part.name).ok_or("Enter what goes in, up to 80 characters.")?
                },
                unit: unit.filter(|_| part.amount.is_some()),
                values: if supplement {
                    Values::default()
                } else {
                    part.values
                },
                ..part
            });
        }
        let kept = Self {
            name,
            parts,
            ..self
        };
        let started = kept.started.filter(|_| kept.has(Substance::Creatine));
        Ok(Self { started, ..kept })
    }

    pub fn has(&self, substance: Substance) -> bool {
        self.parts
            .iter()
            .any(|part| part.substance() == Some(substance))
    }

    /// What it has that the app knows something about.
    pub fn holds(&self) -> Vec<Substance> {
        let mut all = Substance::ALL.to_vec();
        all.retain(|substance| self.has(*substance));
        all
    }

    /// How much of something one serving brings, in grams. `None` when the amount isn't known.
    pub fn grams_of(&self, substance: Substance) -> Option<f64> {
        let holds = self
            .parts
            .iter()
            .filter(|part| part.substance() == Some(substance));
        let grams: Vec<f64> = holds.filter_map(Part::grams).collect();
        (!grams.is_empty()).then(|| grams.iter().sum())
    }

    /// The food values of one serving. A value is known when every part has it.
    pub fn values(&self) -> Values {
        match self.kind {
            Kind::Supplement => Values::default(),
            Kind::Shake => {
                (self.parts.iter()).fold(Values::ZERO, |sum, part| sum.plus(part.food_values()))
            }
        }
    }

    /// How much that is: "5 g", or what goes into a shake.
    pub fn amount_text(&self, servings: f64) -> Option<String> {
        let one = (servings - 1.0).abs() < 0.0005;
        let several = || format!("{} servings", number(servings));
        match self.kind {
            Kind::Supplement => (self.parts.first().and_then(|part| part.text(servings)))
                .or_else(|| (!one).then(several)),
            Kind::Shake if !one => Some(several()),
            Kind::Shake => {
                let parts = self.parts.iter().map(|part| match part.text(1.0) {
                    Some(amount) => format!("{amount} {}", part.name),
                    None => part.name.clone(),
                });
                Some(parts.collect::<Vec<_>>().join(", "))
            }
        }
    }

    /// The diary entry of a shake. `None` for a supplement: one without calories would make the
    /// day look like something is missing.
    pub fn entry(&self, servings: f64) -> Option<FoodEntry> {
        if self.kind == Kind::Supplement {
            return None;
        }
        let whole = |value: Option<f64>| {
            value.map(|value| value.round().clamp(0.0, f64::from(u16::MAX)) as u16)
        };
        let values = self.values().times(servings);
        let food = |part: &&Part| part.substance().is_none() || !part.values.is_unknown();
        let sources: Vec<&FoodSource> = self
            .parts
            .iter()
            .filter(food)
            .map(|part| &part.source)
            .collect();
        let source = if sources.contains(&&FoodSource::Estimate) || sources.is_empty() {
            FoodSource::Estimate
        } else if sources.contains(&&FoodSource::FoodDatabase) {
            FoodSource::FoodDatabase
        } else {
            FoodSource::PackageLabel
        };
        let portion = self
            .amount_text(servings)
            .filter(|text| text.encode_utf16().count() <= MAX_PORTION)
            .unwrap_or_else(|| "1 serving".to_owned());
        Some(FoodEntry {
            name: self.name.clone(),
            portion,
            source,
            calories: whole(values.calories),
            protein_g: whole(values.protein_g),
            carbs_g: whole(values.carbs_g),
            fat_g: whole(values.fat_g),
            of_dish: None,
        })
    }

    /// Whether it belongs to a day like this one.
    pub fn planned(&self, trains: bool) -> bool {
        match self.often {
            Often::Daily => true,
            Often::TrainingDays => trains,
            Often::Whenever => false,
        }
    }
}

/// Protein from shakes on a day like this, for what its meals still have to bring. Only what is
/// sure to come: a shake with unknown protein, or without a routine, brings none.
pub fn shake_protein<'a>(all: impl IntoIterator<Item = &'a Supplement>, trains: bool) -> u32 {
    let grams: f64 = all
        .into_iter()
        .filter(|one| one.planned(trains))
        .filter_map(|one| one.values().protein_g)
        .sum();
    grams.round() as u32
}

/// What is above its usual amount: in one serving, or in what was taken since the owner got up.
pub fn over_usual<'a>(
    all: impl IntoIterator<Item = &'a Supplement>,
    taken: &[(&Supplement, f64)],
) -> Vec<Substance> {
    let all: Vec<&Supplement> = all.into_iter().collect();
    Substance::ALL
        .into_iter()
        .filter(|substance| {
            let today: f64 = taken
                .iter()
                .filter_map(|(one, servings)| Some(one.grams_of(*substance)? * servings))
                .sum();
            let most = all
                .iter()
                .filter_map(|one| one.grams_of(*substance))
                .fold(today, f64::max);
            // Servings are kept in thousandths.
            most > substance.usual_g() * 1.001
        })
        .collect()
}

// ---- Water ----

/// What is known of one thing with creatine in it.
#[derive(Clone, Copy, Debug)]
pub struct Creatine {
    pub started: Option<Started>,
    pub first_taken: Option<Date>,
}

/// The weeks in which starting creatine commonly adds water.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Water {
    pub from: Date,
    /// The first day after them.
    pub until: Date,
    /// The owner said when they started. Otherwise it is when they first logged it, and they may
    /// have taken it long before.
    pub sure: bool,
}

/// `None` for someone who takes none, or has for longer. Another tub isn't another start.
pub fn water(all: &[Creatine]) -> Option<Water> {
    let said = all.iter().filter_map(|one| match one.started {
        Some(Started::On { day }) => Some(day),
        _ => None,
    });
    let since = |from: Date, sure| Water {
        from,
        until: from.saturating_add(WATER_DAYS.days()),
        sure,
    };
    if let Some(day) = said.max() {
        return Some(since(day, true));
    }
    if all.iter().any(|one| one.started == Some(Started::Before)) {
        return None;
    }
    let first = all.iter().filter_map(|one| one.first_taken).min()?;
    Some(since(first, false))
}

impl Water {
    /// Whether some of these days are in it.
    pub fn is_in(&self, first: Date, last: Date) -> bool {
        self.from <= last && first < self.until
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn part(name: &str, amount: f64, unit: &str, values: [Option<f64>; 4]) -> Part {
        let [calories, protein_g, carbs_g, fat_g] = values;
        Part {
            name: name.into(),
            amount: Quantity::from_f64(amount),
            unit: Some(unit.into()),
            values: Values {
                calories,
                protein_g,
                carbs_g,
                fat_g,
            },
            source: FoodSource::PackageLabel,
            product_id: None,
            tub: None,
        }
    }

    fn powder() -> Part {
        let label = [Some(120.0), Some(24.4), Some(3.0), Some(1.5)];
        part("Whey", 1.0, "scoop", label)
    }

    fn shake(parts: Vec<Part>) -> Supplement {
        Supplement {
            name: "Morning shake".into(),
            kind: Kind::Shake,
            often: Often::Daily,
            parts,
            started: None,
        }
    }

    fn supplement(name: &str, amount: f64, unit: &str) -> Supplement {
        Supplement {
            name: name.into(),
            kind: Kind::Supplement,
            often: Often::Daily,
            parts: vec![part(name, amount, unit, [None; 4])],
            started: None,
        }
    }

    #[test]
    fn a_shake_is_one_entry_with_what_every_part_says() {
        let milk = part(
            "Milk",
            250.0,
            "ml",
            [Some(155.0), Some(8.1), Some(12.0), None],
        );
        let both = shake(vec![powder(), milk]);
        let entry = both.entry(1.0).unwrap();
        assert_eq!((entry.calories, entry.protein_g), (Some(275), Some(33)));
        assert_eq!(
            entry.fat_g, None,
            "the milk's isn't known, so neither is all of it"
        );
        assert_eq!(entry.portion, "1 scoop Whey, 250 ml Milk");
        assert_eq!(entry.source, FoodSource::PackageLabel);
        let half = both.entry(0.5).unwrap();
        assert_eq!(
            (half.portion.as_str(), half.protein_g),
            ("0.5 servings", Some(16))
        );
    }

    #[test]
    fn creatine_in_a_shake_is_no_unknown_food() {
        let creatine = part("Creatine monohydrate", 5.0, "g", [None; 4]);
        let mixed = shake(vec![powder(), creatine]);
        assert_eq!(mixed.entry(1.0).unwrap().calories, Some(120));
        assert_eq!(mixed.grams_of(Substance::Creatine), Some(5.0));
        let banana = part("Banana", 1.0, "each", [None; 4]);
        let unknown = shake(vec![powder(), banana]).entry(1.0).unwrap();
        assert_eq!(unknown.calories, None, "a banana is one");
    }

    #[test]
    fn a_supplement_is_never_in_the_diary() {
        let creatine = supplement("Creatine", 5.0, "g");
        assert_eq!(creatine.entry(1.0), None);
        assert_eq!(creatine.amount_text(1.0).as_deref(), Some("5 g"));
        assert_eq!(creatine.amount_text(0.6).as_deref(), Some("3 g"));
        let three = supplement("Creatine", 3.0, "g");
        assert_eq!(three.amount_text(2.333).as_deref(), Some("7 g"));
        let units = supplement("Vitamin D", 1250.0, "IU");
        assert_eq!(units.amount_text(2.5).as_deref(), Some("3125 IU"));
        let mut plain = creatine;
        plain.parts[0].amount = None;
        assert_eq!(plain.amount_text(1.0), None);
        assert_eq!(plain.amount_text(2.0).as_deref(), Some("2 servings"));
    }

    #[test]
    fn what_is_kept_is_checked() {
        let kept = supplement("  Vitamin   D ", 25.0, "Tablets")
            .checked()
            .unwrap();
        assert_eq!(
            (kept.name.as_str(), kept.parts[0].name.as_str()),
            ("Vitamin D", "Vitamin D")
        );
        let mut started = supplement("Vitamin D", 1.0, "tablet");
        started.started = Some(Started::Before);
        assert_eq!(
            started.checked().unwrap().started,
            None,
            "only creatine has it"
        );
        assert!(supplement(" ", 1.0, "g").checked().is_err());
        assert!(supplement("Creatine", 0.0, "g").checked().is_err());
        assert!(shake(vec![]).checked().is_err());
        let mut two = supplement("Creatine", 5.0, "g");
        two.parts.push(powder());
        assert!(two.checked().is_err());
        let bad = part("Whey", 1.0, "scoop", [Some(-1.0), None, None, None]);
        assert!(shake(vec![bad]).checked().is_err());
    }

    #[test]
    fn protein_for_the_meals_leaves_out_what_may_not_come() {
        let daily = shake(vec![powder()]);
        let after_training = Supplement {
            often: Often::TrainingDays,
            ..daily.clone()
        };
        let whenever = Supplement {
            often: Often::Whenever,
            ..daily.clone()
        };
        let unknown = shake(vec![part("Whey", 1.0, "scoop", [None; 4])]);
        let all = [daily, after_training, whenever, unknown];
        assert_eq!(shake_protein(&all, false), 24);
        assert_eq!(shake_protein(&all, true), 49);
    }

    #[test]
    fn more_than_usual_is_a_serving_or_the_whole_day() {
        let usual = supplement("Creatine", 5.0, "g");
        assert_eq!(over_usual([&usual], &[(&usual, 1.0)]), []);
        assert_eq!(
            over_usual([&usual], &[(&usual, 1.0), (&usual, 1.0)]),
            [Substance::Creatine]
        );
        let loading = supplement("Creatine", 20_000.0, "mg");
        assert_eq!(over_usual([&loading], &[]), [Substance::Creatine]);
        let pills = supplement("Caffeine", 200.0, "mg");
        assert_eq!(over_usual([&pills], &[(&pills, 2.0)]), []);
        assert_eq!(
            over_usual([&pills], &[(&pills, 2.5)]),
            [Substance::Caffeine]
        );
        let unclear = supplement("Creatine", 9.0, "capsule");
        assert_eq!(
            over_usual([&unclear], &[]),
            [],
            "a capsule holds who knows what"
        );
    }

    #[test]
    fn a_tub_goes_down_by_a_serving_however_it_is_counted() {
        let q = |value| Quantity::from_f64(value).unwrap();
        let creatine = &supplement("Creatine", 5.0, "g").parts[0];
        let tub = |unit, each| Tub { unit, each };
        assert_eq!(
            creatine.from_tub(&tub("serving", None)),
            Some(Quantity::ONE)
        );
        assert_eq!(creatine.from_tub(&tub("kg", None)), Some(q(0.005)));
        assert_eq!(
            creatine.from_tub(&tub("tub", Some((q(500.0), "g")))),
            Some(q(0.01))
        );
        assert_eq!(creatine.from_tub(&tub("tub", None)), None);
        assert_eq!(powder().from_tub(&tub("g", None)), None, "how big a scoop?");
        assert_eq!(left(q(500.0), q(5.0)), Some((100, false)));
        assert_eq!(left(q(0.07), q(0.01)), Some((7, true)));
        assert_eq!(left(q(4.0), q(5.0)), Some((0, true)));
    }

    #[test]
    fn water_goes_by_what_the_owner_said_and_another_tub_is_no_new_start() {
        let first = date(2026, 12, 3);
        let one = |started, first_taken| Creatine {
            started,
            first_taken,
        };
        assert_eq!(water(&[]), None);
        assert_eq!(water(&[one(None, None)]), None, "never taken");
        let guess = water(&[one(None, Some(first))]).unwrap();
        assert_eq!(
            (guess.until, guess.sure),
            (date(2026, 12, 31), false),
            "four weeks"
        );
        assert_eq!(
            water(&[one(Some(Started::Before), Some(first)), one(None, None)]),
            None
        );
        let on = Some(Started::On { day: first });
        let said = water(&[one(Some(Started::Before), None), one(on, None)]).unwrap();
        assert!(said.sure && said.from == first, "a start after a break");
        assert!(said.is_in(date(2026, 12, 30), date(2027, 1, 5)));
        assert!(!said.is_in(date(2026, 12, 31), date(2027, 1, 5)));
        assert!(!said.is_in(date(2026, 11, 1), date(2026, 12, 2)));
    }
}
