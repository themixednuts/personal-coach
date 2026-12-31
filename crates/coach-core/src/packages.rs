//! What US stores sell some foods in, for a list that says "1 can" where a recipe says 240 g.
//!
//! Only sizes a named source states are here, each with where it says so. A food that isn't here
//! keeps the measured amount, and a package the owner bought before always comes first
//! (`groceries::purchase`). Weights and volumes are in ounces, as the labels are.

use crate::units::Quantity;

/// One size a food is sold in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Package {
    /// The food's keys, without spaces.
    foods: &'static [&'static str],
    /// The line has to say one of these: canned chickpeas are weighed drained or with the liquid,
    /// and those that say neither may be dry.
    says: &'static [&'static str],
    /// What one picks up.
    pub unit: &'static str,
    /// What is in one.
    pub holds: f64,
    pub holds_unit: &'static str,
    /// An average, not what a label says.
    pub about: bool,
    pub source: &'static str,
}

impl Package {
    pub fn amount(&self) -> Option<Quantity> {
        Quantity::from_f64(self.holds)
    }
}

const DRAINED: &[&str] = &["drained", "rinsed"];
const CANNED: &[&str] = &["can", "cans", "canned", "tin", "tins", "tinned"];
const CRUSHED: &[&str] = &["crushed"];

/// What the label states.
const fn label(
    foods: &'static [&'static str],
    says: &'static [&'static str],
    unit: &'static str,
    holds: (f64, &'static str),
    source: &'static str,
) -> Package {
    Package {
        foods,
        says,
        unit,
        holds: holds.0,
        holds_unit: holds.1,
        about: false,
        source,
    }
}

/// An average.
const fn about(
    foods: &'static [&'static str],
    says: &'static [&'static str],
    unit: &'static str,
    holds: (f64, &'static str),
    source: &'static str,
) -> Package {
    Package {
        about: true,
        ..label(foods, says, unit, holds, source)
    }
}

const CHICKPEAS: &[&str] = &[
    "chickpea",
    "garbanzobean",
    "cannedchickpea",
    "tinnedchickpea",
];
const KIDNEY_BEANS: &[&str] = &["kidneybean", "redkidneybean", "cannedkidneybean"];
const PINTO_BEANS: &[&str] = &["pintobean", "cannedpintobean"];
const TOMATOES: &[&str] = &["tomato", "cannedtomato", "crushedtomato", "tinnedtomato"];
const FETA: &[&str] = &["feta", "fetacheese", "crumbledfeta", "crumbledfetacheese"];

/// FoodData Central numbers can be looked up at `fdc.nal.usda.gov/food-details/{number}`. The
/// branded ones are the size most labels of that food had there on Dec 31, 2026.
const SOLD: &[Package] = &[
    // 253 g, and 448 g with the liquid.
    about(
        CHICKPEAS,
        DRAINED,
        "can",
        (8.9, "oz"),
        "USDA FoodData Central 173800",
    ),
    label(
        CHICKPEAS,
        CANNED,
        "can",
        (15.8, "oz"),
        "USDA FoodData Central 175206",
    ),
    // 266 g, 436 g.
    about(
        KIDNEY_BEANS,
        DRAINED,
        "can",
        (9.4, "oz"),
        "USDA FoodData Central 174285",
    ),
    label(
        KIDNEY_BEANS,
        CANNED,
        "can",
        (15.4, "oz"),
        "USDA FoodData Central 175195",
    ),
    // 277 g, 442 g.
    about(
        PINTO_BEANS,
        DRAINED,
        "can",
        (9.8, "oz"),
        "USDA FoodData Central 174286",
    ),
    label(
        PINTO_BEANS,
        CANNED,
        "can",
        (15.6, "oz"),
        "USDA FoodData Central 175201",
    ),
    label(
        &["cannellinibean", "cannedcannellinibean"],
        CANNED,
        "can",
        (15.5, "oz"),
        "USDA FoodData Central 2627695",
    ),
    label(
        TOMATOES,
        CRUSHED,
        "can",
        (15.0, "oz"),
        "USDA FoodData Central 2494994",
    ),
    label(
        TOMATOES,
        CRUSHED,
        "can",
        (28.0, "oz"),
        "USDA FoodData Central 2435452",
    ),
    label(
        TOMATOES,
        CANNED,
        "can",
        (14.5, "oz"),
        "USDA FoodData Central 2533397",
    ),
    label(
        TOMATOES,
        CANNED,
        "can",
        (28.0, "oz"),
        "USDA FoodData Central 2494997",
    ),
    label(
        &["tomatosauce"],
        &[],
        "can",
        (15.0, "oz"),
        "USDA FoodData Central 170057",
    ),
    // 170 g, at 16 g a tablespoon.
    about(
        &["tomatopaste"],
        &[],
        "can",
        (10.6, "tbsp"),
        "USDA FoodData Central 170459",
    ),
    label(
        &["tomatopaste"],
        &[],
        "can",
        (6.0, "oz"),
        "USDA FoodData Central 170459",
    ),
    label(
        &["chickenstock", "chickenbroth"],
        &[],
        "carton",
        (32.0, "fl oz"),
        "USDA FoodData Central 2071380",
    ),
    label(
        &["beefstock", "beefbroth"],
        &[],
        "carton",
        (32.0, "fl oz"),
        "USDA FoodData Central 172889",
    ),
    label(
        &["vegetablestock", "vegetablebroth"],
        &[],
        "carton",
        (32.0, "fl oz"),
        "USDA FoodData Central 171583",
    ),
    label(
        &["evaporatedmilk"],
        &[],
        "can",
        (12.0, "fl oz"),
        "USDA FoodData Central 2470226",
    ),
    label(
        FETA,
        &[],
        "package",
        (4.0, "oz"),
        "USDA FoodData Central 2409906",
    ),
    label(
        FETA,
        &[],
        "package",
        (6.0, "oz"),
        "USDA FoodData Central 2058385",
    ),
    label(
        &["spaghetti"],
        &[],
        "box",
        (16.0, "oz"),
        "USDA FoodData Central 2073568",
    ),
    // 908 g, 588 g and 608 g.
    about(
        &["cabbage", "greencabbage", "whitecabbage"],
        &[],
        "head",
        (32.0, "oz"),
        "USDA FoodData Central 169975",
    ),
    about(
        &["cauliflower"],
        &[],
        "head",
        (20.7, "oz"),
        "USDA FoodData Central 169986",
    ),
    about(
        &["broccoli"],
        &[],
        "bunch",
        (21.4, "oz"),
        "USDA FoodData Central 170379",
    ),
    // "On average, a supermarket head of garlic will contain 10 to 12 cloves."
    // foodnetwork.com/how-to/packages/food-network-essentials/what-is-a-clove-of-garlic
    about(
        &["garlic"],
        &[],
        "head",
        (10.0, "clove"),
        "Food Network Kitchen",
    ),
    // Egg sizes are weights per dozen: U.S. Standards, Grades and Weight Classes for Shell Eggs.
    label(
        &["egg"],
        &[],
        "carton",
        (12.0, "each"),
        "USDA egg standards",
    ),
];

/// The sizes a food is sold in, from its key and the words of the line that asks for it.
pub fn of<'l>(food: &'l str, line: &str) -> impl Iterator<Item = &'static Package> + use<'l> {
    let line = line.to_lowercase();
    let says = |known: &[&str]| {
        line.split(|c: char| !c.is_alphanumeric())
            .any(|word| known.contains(&word))
    };
    // What is weighed drained isn't weighed with its liquid, whatever else the line says.
    let (drained, canned, crushed) = (says(DRAINED), says(CANNED), says(CRUSHED));
    SOLD.iter().filter(move |one| {
        one.foods.contains(&food)
            && match one.says {
                [] => true,
                words if words == DRAINED => drained,
                words if words == CRUSHED => crushed,
                _ => canned && !drained && !crushed,
            }
    })
}

/// The food's name for the list, with the word of the recipe's line that says which package it is:
/// "Chickpeas" of "240 g chickpeas, drained" are "Chickpeas, drained".
pub fn named(food: &str, name: &str, line: &str) -> String {
    if of(food, name).next().is_none() && of(food, line).next().is_some() {
        let line = line.to_lowercase();
        let says = |known: &[&str]| {
            line.split(|c: char| !c.is_alphanumeric())
                .any(|word| known.contains(&word))
        };
        let words = [
            (DRAINED, "drained"),
            (CRUSHED, "crushed"),
            (CANNED, "canned"),
        ];
        if let Some((_, word)) = words.into_iter().find(|(known, _)| says(known)) {
            return format!("{name}, {word}");
        }
    }
    name.to_owned()
}

/// Whether this is a size from here, rather than one the owner knows.
pub fn known(
    food: &str,
    unit: &str,
    holds: Quantity,
    holds_unit: &str,
) -> Option<&'static Package> {
    SOLD.iter().find(|one| {
        one.foods.contains(&food)
            && one.unit == unit
            && one.holds_unit == holds_unit
            && one.amount() == Some(holds)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::suggest::{compact_key, match_key};
    use crate::units::{base_factor, canonical_unit};

    fn sizes(line: &str) -> Vec<(&'static str, f64)> {
        let food = compact_key(&match_key(line, None).unwrap());
        of(&food, line).map(|one| (one.unit, one.holds)).collect()
    }

    #[test]
    fn a_line_finds_its_package_by_what_it_says() {
        assert_eq!(sizes("Chickpeas, drained"), [("can", 8.9)]);
        assert_eq!(sizes("canned chickpeas"), [("can", 15.8)]);
        assert_eq!(
            sizes("Canned chickpeas, drained and rinsed"),
            [("can", 8.9)]
        );
        assert_eq!(sizes("Chickpeas"), [], "they may be dry");
        assert_eq!(sizes("Red kidney beans, drained"), [("can", 9.4)]);
        assert_eq!(sizes("Crushed tomatoes"), [("can", 15.0), ("can", 28.0)]);
        assert_eq!(sizes("Canned tomatoes"), [("can", 14.5), ("can", 28.0)]);
        assert_eq!(sizes("Tinned tomatoes"), [("can", 14.5), ("can", 28.0)]);
        assert_eq!(sizes("Tomatoes, chopped"), [], "fresh ones aren't in a can");
        assert_eq!(sizes("Chicken stock"), [("carton", 32.0)]);
        assert_eq!(sizes("Garlic, minced"), [("head", 10.0)]);
        assert_eq!(sizes("garlic powder"), []);
        assert_eq!(sizes("Eggs"), [("carton", 12.0)]);
        assert_eq!(sizes("saffron"), []);

        let list = |name, line| named("chickpea", name, line);
        assert_eq!(
            list("Chickpeas", "240 g chickpeas, drained"),
            "Chickpeas, drained"
        );
        assert_eq!(
            list("Chickpeas", "400 g tinned chickpeas"),
            "Chickpeas, canned"
        );
        assert_eq!(
            list("Chickpeas, drained", "240 g Chickpeas, drained"),
            "Chickpeas, drained"
        );
        assert_eq!(list("Chickpeas", "240 g chickpeas"), "Chickpeas");
    }

    #[test]
    fn every_size_can_be_measured_against_a_recipe_and_says_who_states_it() {
        for one in SOLD {
            assert!(!one.source.is_empty() && !one.foods.is_empty());
            assert_eq!(canonical_unit(one.unit).as_deref(), Some(one.unit));
            assert!(
                base_factor(one.holds_unit).is_some()
                    || ["clove", "each"].contains(&one.holds_unit)
            );
            let amount = one.amount().unwrap();
            for food in one.foods {
                let key = compact_key(&match_key(food, None).unwrap());
                assert!(one.foods.contains(&key.as_str()), "{food} goes by {key}");
                assert!(known(food, one.unit, amount, one.holds_unit).is_some());
            }
        }
    }
}
