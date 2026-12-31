//! How much of a recipe to make for the people who eat, and what is left of it.
//!
//! A dish is dinner twice, so twice as many portions as people is what is aimed for. A recipe is
//! only made in halves, thirds or quarters where that is honest: eggs stay whole, a roast doesn't
//! cook in half its time because it is half as heavy, and a pie has the size of its tin.
//!
//! Most recipes on the web don't say how many they feed, and nobody can tell it from what is in
//! them. How much of those to make goes by the people who eat and the calories in all of it.

use serde::Serialize;

use crate::{
    foods::{self, Kind},
    suggest::{Candidate, Line},
    units::{Dimension, base_factor},
};

/// The parts of a recipe someone can measure, in thousandths.
const PARTS: &[u32] = &[250, 333, 500, 1000, 2000, 3000];
/// More portions a person than this don't get eaten from the fridge: the rest is for the freezer.
const FRIDGE_PORTIONS: u32 = 4;
/// A joint of meat from here on is a roast, whatever the recipe calls it.
const ROAST_GRAMS: f64 = 900.0;

/// How a recipe is made for some people.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Made {
    /// How much of the recipe, in thousandths.
    pub scale_milli: u32,
    /// Portions of one person that makes. `None` when neither the recipe nor the owner says how
    /// many it feeds: that is never guessed.
    pub portions: Option<u32>,
    /// Evenings it is dinner for all of them: 2 only when one can't finish it.
    pub evenings: u32,
    /// More than these people eat in the days it keeps.
    pub batch: bool,
    /// Not even one evening for all of them.
    pub few: bool,
}

impl Made {
    /// Portions to freeze when it is cooked.
    pub fn to_freeze(self, eaters: u32) -> u32 {
        let portions = self.portions.unwrap_or(0);
        portions.saturating_sub(eaters * FRIDGE_PORTIONS)
    }
}

/// How to make it for these people and this many evenings. `None` when neither how many it feeds nor
/// what is in it is known.
pub fn made(recipe: &Candidate, eaters: u32, evenings: u32) -> Option<Made> {
    let (eaters, evenings) = (eaters.max(1), evenings.max(1));
    let Some(feeds) = recipe.feeds() else {
        return by_what_is_in_it(recipe, eaters, evenings);
    };
    let wanted = eaters * evenings;
    let of = |scale: u32| (f64::from(feeds) * f64::from(scale) / 1000.0 + 0.1).floor() as u32;
    let scale_milli = PARTS
        .iter()
        .copied()
        .filter(|scale| of(*scale) >= eaters)
        .filter(|scale| *scale >= 1000 || divides(recipe, *scale))
        // More than a double pot is another recipe.
        .filter(|scale| *scale <= 1000 || of(1000) < wanted)
        .min_by_key(|scale| (of(*scale).abs_diff(wanted), scale.abs_diff(1000)))
        .unwrap_or(1000);
    let portions = of(scale_milli).max(1);
    Some(Made {
        scale_milli,
        portions: Some(portions),
        evenings: (portions / eaters).clamp(1, evenings),
        batch: portions > eaters * FRIDGE_PORTIONS,
        few: portions < eaters,
    })
}

/// The most and the least one person's dinner is, in calories: two fifths of the 3,000 a day that
/// the most active adults need (Dietary Guidelines for Americans), and a snack. Between them anyone
/// eats as much as they like, so they only tell a pot that can't be finished or can't be enough.
const MOST_KCAL: f64 = 1200.0;
const LEAST_KCAL: f64 = 300.0;
/// Less than this each, a quarter of the 2,000 a day on US labels, more of a dish is made.
const SMALL_KCAL: f64 = 500.0;
/// What one person's share of a pot has when it is to be dinner twice: from two of a third of the
/// 2,000 a day on US labels to two of 1,000. How much they really ate is only theirs to say.
const TWICE_KCAL: std::ops::RangeInclusive<f64> = 1300.0..=2000.0;

/// How much to make of a dish nobody says the servings of, by the people who eat and what is in all
/// of it: as it is written, more of it when that makes it dinner twice, and a part when even big
/// eaters can't finish it.
fn by_what_is_in_it(recipe: &Candidate, eaters: u32, evenings: u32) -> Option<Made> {
    let (least, most) = recipe.whole?.kcal_between?;
    let people = f64::from(eaters);
    let of = |kcal: f64, scale: u32| kcal * f64::from(scale) / 1000.0 / people;
    let middle = f64::midpoint(least, most);
    let finished = |scale: u32| of(least, scale) <= MOST_KCAL * f64::from(evenings);
    let enough = |scale: u32| of(most, scale) >= LEAST_KCAL;
    let twice = |scale: u32| evenings > 1 && of(middle, scale) >= *TWICE_KCAL.start();
    let less = || PARTS.iter().rev().copied().filter(|scale| *scale < 1000);
    let more = || PARTS.iter().copied().filter(|scale| *scale > 1000);
    let dinner = |scale: u32| of(middle, scale) >= SMALL_KCAL;
    let scale_milli = if !finished(1000) {
        less().find(|scale| finished(*scale) && enough(*scale) && divides(recipe, *scale))
    } else {
        let two_evenings = (evenings > 1 && !twice(1000))
            .then(|| more().find(|scale| TWICE_KCAL.contains(&of(middle, *scale))));
        (two_evenings.flatten())
            .or_else(|| more().find(|scale| !dinner(1000) && dinner(*scale)))
            .or_else(|| more().find(|scale| !enough(1000) && enough(*scale)))
    }
    .unwrap_or(1000);
    Some(Made {
        scale_milli,
        portions: None,
        evenings: if twice(scale_milli) { 2 } else { 1 },
        batch: !finished(scale_milli),
        few: !enough(scale_milli),
    })
}

/// Dishes that have the size of their tin.
const WHOLE: &[&str] = &[
    "pie",
    "tart",
    "quiche",
    "cake",
    "loaf",
    "roast",
    "tourtiere",
    "wellington",
    "pudding",
];

fn words(text: &str) -> impl Iterator<Item = String> {
    let text = crate::recipe_identity::fold_text(text);
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_owned)
        .collect();
    words.into_iter()
}

/// Whether that part of the recipe can be made.
pub fn divides(recipe: &Candidate, scale_milli: u32) -> bool {
    let tin = words(&recipe.name).any(|word| WHOLE.contains(&word.trim_end_matches('s')));
    !tin && recipe.lines.iter().all(|line| parts(line, scale_milli))
}

fn parts(line: &Line, scale_milli: u32) -> bool {
    let (Some(quantity), Some((known, _))) =
        (line.quantity, line.key().and_then(|key| foods::find(&key)))
    else {
        return true;
    };
    let meat = matches!(
        known.kind,
        Kind::Beef | Kind::Lamb | Kind::Pork | Kind::Chicken | Kind::Bird | Kind::Meat
    );
    let mass = line
        .unit
        .as_deref()
        .and_then(|unit| match base_factor(unit) {
            Some((Dimension::Mass, factor)) => Some(quantity.as_f64() * factor),
            _ => None,
        });
    let one_joint = |grams: f64| {
        let cut = [
            "leg", "shoulder", "joint", "whole", "brisket", "roast", "ham", "gammon", "loin",
            "rump", "belly", "rack",
        ];
        let small = [
            "diced", "cubed", "cubes", "chopped", "ground", "minced", "sliced", "strips",
        ];
        let said: Vec<String> = words(&line.line).collect();
        let any = |of: &[&str]| said.iter().any(|word| of.contains(&word.as_str()));
        grams >= ROAST_GRAMS && any(&cut) && !any(&small)
    };
    if meat && mass.is_some_and(one_joint) {
        return false;
    }
    let measured = line
        .unit
        .as_deref()
        .is_some_and(|unit| base_factor(unit).is_some());
    if measured {
        return true;
    }
    let part = quantity.milli() * i64::from(scale_milli) / 1000;
    // A third of three is 0.999.
    let whole = |of: i64| {
        let over = part % of;
        over <= 3 || of - over <= 3
    };
    match known.kind {
        // Half an onion or a handful of herbs is easy.
        Kind::Vegetable | Kind::Fruit | Kind::Herb | Kind::Spice | Kind::Salt | Kind::Water => true,
        // Half a chicken is another cut, and half an egg a mess.
        _ if known.each.is_some() && line.unit.is_none() => whole(1000),
        Kind::Egg => whole(1000),
        // Half a can keeps.
        _ => whole(500),
    }
}

/// "half", "a third": what to call a part of a recipe. `None` for all of it.
pub fn part_name(scale_milli: u32) -> Option<&'static str> {
    Some(match scale_milli {
        250 => "a quarter",
        333 => "a third",
        500 => "half",
        2000 => "double",
        3000 => "three times",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ingredient_line::{self, IngredientUsage};

    fn recipe(name: &str, servings: Option<u32>, lines: &[&str]) -> Candidate {
        let lines = lines.iter().enumerate().map(|(at, text)| {
            let read = ingredient_line::parse(text);
            Line::read(
                at as u16,
                (*text).to_owned(),
                read.item,
                read.quantity,
                read.unit,
                IngredientUsage::Needed,
            )
        });
        Candidate {
            recipe_id: name.to_owned(),
            dish_id: name.to_owned(),
            name: name.to_owned(),
            servings,
            lines: lines.collect(),
            ..Candidate::default()
        }
    }

    fn scale(recipe: &Candidate, eaters: u32) -> (u32, u32, bool) {
        let made = made(recipe, eaters, 2).unwrap();
        (made.scale_milli, made.portions.unwrap(), made.batch)
    }

    #[test]
    fn one_person_makes_the_part_that_is_two_dinners() {
        let curry = recipe(
            "Curry",
            Some(4),
            &["1 lb chicken breast", "2 onions", "1 can coconut milk"],
        );
        assert_eq!(scale(&curry, 1), (500, 2, false));
        assert_eq!(scale(&curry, 2), (1000, 4, false));
        assert_eq!(scale(&curry, 4), (2000, 8, false));
        let stew = recipe("Stew", Some(6), &["3 lb diced beef", "6 carrots"]);
        assert_eq!(scale(&stew, 1), (333, 2, false));
    }

    #[test]
    fn eggs_stay_whole_and_a_roast_is_a_roast() {
        let three = recipe("Omelet", Some(4), &["3 eggs", "50 g cheddar"]);
        assert_eq!(
            scale(&three, 1),
            (333, 1, false),
            "one egg, not one and a half"
        );
        let five = recipe("Omelet", Some(4), &["5 eggs"]);
        assert_eq!(scale(&five, 1), (1000, 4, false));
        let four = recipe("Omelet", Some(4), &["4 eggs"]);
        assert_eq!(scale(&four, 1), (500, 2, false));
        let six = recipe("Shakshuka", Some(6), &["6 eggs"]);
        assert_eq!(scale(&six, 1), (333, 2, false));
        let roast = recipe("Lamb with rosemary", Some(8), &["2 kg lamb leg"]);
        assert_eq!(scale(&roast, 1), (1000, 8, true));
        assert_eq!(made(&roast, 1, 2).unwrap().to_freeze(1), 4);
        assert_eq!(scale(&roast, 4), (1000, 8, false));
        let pie = recipe("Leek pie", Some(6), &["3 leeks", "1 pie crust"]);
        assert_eq!(scale(&pie, 1), (1000, 6, true));
        let chicken = recipe(
            "Chicken with lemon",
            Some(4),
            &["1 whole chicken", "2 lemons"],
        );
        assert_eq!(scale(&chicken, 1), (1000, 4, false));
    }

    #[test]
    fn nobody_knows_how_many_it_feeds() {
        let soup = recipe("Soup", None, &["1 leek"]);
        assert_eq!(made(&soup, 1, 2), None);
        // Then only what is in it and who eats count, and no portions are told.
        let of = |kcal: f64, eaters: u32| {
            let whole = crate::suggest::Whole {
                kcal_between: Some((kcal * 0.9, kcal * 1.1)),
                ..Default::default()
            };
            let made = made(
                &Candidate {
                    whole: Some(whole),
                    ..soup.clone()
                },
                eaters,
                2,
            )
            .unwrap();
            assert_eq!(made.portions, None);
            (made.scale_milli, made.evenings, made.batch, made.few)
        };
        for ((kcal, eaters), made, why) in [
            (
                (1900.0, 1),
                (1000, 2, false, false),
                "more than one evening takes",
            ),
            (
                (1100.0, 1),
                (1000, 1, false, false),
                "twice that is too much",
            ),
            (
                (700.0, 1),
                (2000, 2, false, false),
                "twice that is dinner twice",
            ),
            ((1900.0, 2), (2000, 2, false, false), "for two"),
            ((1900.0, 4), (3000, 2, false, false), "for four"),
            (
                (3500.0, 4),
                (2000, 2, false, false),
                "a bigger one for four",
            ),
            (
                (5000.0, 1),
                (500, 2, false, false),
                "a big pot is halved for one",
            ),
            (
                (5000.0, 4),
                (1000, 1, false, false),
                "and is as written for four",
            ),
            ((700.0, 4), (3000, 1, false, false), "a side for four"),
            ((1270.0, 4), (2000, 1, false, false), "a small pan for four"),
        ] {
            assert_eq!(of(kcal, eaters), made, "{why}");
        }
        // What can't be divided is a pot to choose.
        let roast = recipe("Roast lamb", None, &["2 kg lamb leg"]);
        let whole = crate::suggest::Whole {
            kcal_between: Some((4000.0, 5000.0)),
            ..Default::default()
        };
        let roast = made(
            &Candidate {
                whole: Some(whole),
                ..roast
            },
            1,
            2,
        )
        .unwrap();
        assert!(roast.batch && roast.scale_milli == 1000);
    }
}
