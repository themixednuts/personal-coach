//! USDA FoodData Central (Foundation Foods and SR Legacy, CC0 1.0) as the coach reads it:
//! - which nutrients are kept, and which FDC nutrient id wins when several report the same
//!   thing ([`per_100g`]);
//! - how a household portion such as "cup, chopped" or "medium (2-1/2" dia)" is read
//!   ([`portion_measure`]);
//! - the keys a food description can match ([`description_keys`]), the rule that links a
//!   canonical ingredient to exactly one food or to none ([`pick_auto`]), and the order the
//!   owner sees other foods in ([`rank_candidates`]). Lists are ordered; nothing is scored.

use std::{cmp::Reverse, collections::HashSet};

use serde::{Deserialize, Serialize};

use crate::{
    food::Nutrients,
    recipe_identity::{ingredient_name_key, without_descriptors},
    suggest::compact_key,
    units::{Dimension, base_factor, canonical_unit},
};

/// The only FDC nutrient ids the coach stores (per 100 g, in the nutrient's own unit).
pub const NUTRIENT_IDS: [u16; 13] = [
    1003, 1004, 1005, 1008, 1050, 1063, 1079, 1093, 1258, 2000, 2033, 2047, 2048,
];

/// Per-100 g values, each from the first id present: kcal 1008 → 2048 → 2047; protein 1003;
/// carbs 1005 → 1050; fat 1004; fibre 1079 → 2033; sugars 2000 → 1063; sodium 1093;
/// saturated fat 1258. A nutrient with none of its ids stays unknown.
pub fn per_100g(amounts: &[(u16, f64)]) -> Nutrients {
    let get = |ids: &[u16]| {
        ids.iter().find_map(|id| {
            amounts
                .iter()
                .find(|(nutrient, amount)| nutrient == id && amount.is_finite() && *amount >= 0.0)
                .map(|(_, amount)| *amount)
        })
    };
    Nutrients {
        kcal: get(&[1008, 2048, 2047]),
        protein_g: get(&[1003]),
        carbs_g: get(&[1005, 1050]),
        fat_g: get(&[1004]),
        fiber_g: get(&[1079, 2033]),
        sugar_g: get(&[2000, 1063]),
        sodium_mg: get(&[1093]),
        saturated_fat_g: get(&[1258]),
    }
}

/// The two FDC datasets the coach loads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Dataset {
    #[serde(rename = "fdcFoundation")]
    Foundation,
    #[serde(rename = "fdcSrLegacy")]
    SrLegacy,
}

impl Dataset {
    /// The `data_source` id.
    pub fn source_id(self) -> &'static str {
        match self {
            Self::Foundation => "fdcFoundation",
            Self::SrLegacy => "fdcSrLegacy",
        }
    }

    pub fn parse(source_id: &str) -> Option<Self> {
        [Self::Foundation, Self::SrLegacy]
            .into_iter()
            .find(|dataset| dataset.source_id() == source_id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PortionKind {
    Mass,
    Volume,
    Count,
    /// RACC or "serving": a labelling reference, never used to convert.
    Reference,
}

impl PortionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mass => "mass",
            Self::Volume => "volume",
            Self::Count => "count",
            Self::Reference => "reference",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        [Self::Mass, Self::Volume, Self::Count, Self::Reference]
            .into_iter()
            .find(|kind| kind.as_str() == value)
    }
}

/// What one FDC portion measures: a canonical unit (`cup`, `tbsp`), a count word (`clove`,
/// `medium`, `onion`) or a reference, plus the rest of the description ("chopped").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortionMeasure {
    pub kind: PortionKind,
    pub unit: Option<String>,
    pub descriptor: Option<String>,
}

fn classify_unit(word: &str) -> (PortionKind, Option<String>) {
    let word = word.trim().to_lowercase();
    if matches!(word.as_str(), "racc" | "serving" | "servings") {
        return (PortionKind::Reference, Some("serving".to_owned()));
    }
    let Some(unit) = canonical_unit(&word) else {
        return (PortionKind::Count, None);
    };
    match base_factor(&unit) {
        Some((Dimension::Mass, _)) => (PortionKind::Mass, Some(unit)),
        Some((Dimension::Volume, _)) => (PortionKind::Volume, Some(unit)),
        None => (
            PortionKind::Count,
            Some(ingredient_name_key(&unit).unwrap_or(unit)),
        ),
    }
}

fn non_blank(text: &str) -> Option<String> {
    let text = text
        .trim()
        .trim_start_matches([',', ';'])
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (!text.is_empty()).then_some(text)
}

/// Reads one FDC portion. Foundation Foods name the unit in `measureUnit.name` ("cup",
/// "tablespoon", "Onion", "RACC") and qualify it in `modifier`; SR Legacy always says
/// "undetermined" there and writes everything in `modifier` ("cup, chopped", "tbsp",
/// "medium (2-1/2" dia)", "cloves").
pub fn portion_measure(measure_unit: &str, modifier: Option<&str>) -> PortionMeasure {
    let modifier = modifier.and_then(non_blank);
    if !measure_unit.trim().eq_ignore_ascii_case("undetermined") {
        let (kind, unit) = classify_unit(measure_unit);
        return PortionMeasure {
            kind,
            unit,
            descriptor: modifier,
        };
    }
    let Some(text) = modifier else {
        return PortionMeasure {
            kind: PortionKind::Count,
            unit: None,
            descriptor: None,
        };
    };
    let lower = text.to_lowercase();
    let word_end = |from: usize| {
        lower[from..]
            .find(|c: char| !c.is_ascii_alphabetic() && c != '.')
            .map_or(lower.len(), |offset| from + offset)
    };
    let first_end = word_end(0);
    let first = lower[..first_end].trim_end_matches('.');
    let (head, rest_at) = if first == "fl" {
        let second_start = lower[first_end..]
            .find(|c: char| c.is_ascii_alphabetic())
            .map_or(lower.len(), |offset| first_end + offset);
        let second_end = word_end(second_start);
        if lower[second_start..second_end].trim_end_matches('.') == "oz" {
            ("fl oz".to_owned(), second_end)
        } else {
            (first.to_owned(), first_end)
        }
    } else {
        (first.to_owned(), first_end)
    };
    let (kind, unit) = if head.is_empty() {
        (PortionKind::Count, None)
    } else {
        classify_unit(&head)
    };
    PortionMeasure {
        kind,
        unit,
        descriptor: non_blank(&text[rest_at..]),
    }
}

/// The keys of an FDC description, each segment folded like a recipe line
/// (`ingredient_name_key`): "Onions, yellow, raw" → head "onion", qualifiers
/// ["yellow", "raw"].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DescriptionKeys {
    pub name_key: String,
    pub head_key: String,
    pub qualifiers: Vec<String>,
    /// Space-folded keys this food answers to, as a canonical ingredient's key would be
    /// written (descriptors such as "fresh" removed):
    /// (a) the whole description ("Garlic, raw" → "garlicraw");
    /// (b) the head when every qualifier is `raw` or there is none ("Onions, raw" → "onion");
    /// (c) the qualifiers other than `raw`, reversed, then the head, a leading "spices" head
    ///     dropped ("Oil, canola" → "canolaoil"; "Spices, oregano, dried" → "driedoregano").
    pub match_keys: Vec<String>,
}

pub fn description_keys(description: &str) -> Option<DescriptionKeys> {
    let segments: Vec<String> = description
        .split(',')
        .filter_map(ingredient_name_key)
        .collect();
    let (head_key, qualifiers) = segments.split_first()?;
    let name_key = segments.join(" ");
    let mut match_keys = Vec::new();
    let mut push = |phrase: &str| {
        let key = compact_key(&without_descriptors(phrase));
        if !key.is_empty() && !match_keys.contains(&key) {
            match_keys.push(key);
        }
    };
    push(&name_key);
    if qualifiers.iter().all(|qualifier| qualifier == "raw") {
        push(head_key);
    }
    let mut phrase: Vec<&str> = qualifiers
        .iter()
        .rev()
        .map(String::as_str)
        .filter(|qualifier| *qualifier != "raw")
        .collect();
    if head_key != "spice" {
        phrase.push(head_key);
    }
    if !phrase.is_empty() {
        push(&phrase.join(" "));
    }
    Some(DescriptionKeys {
        name_key,
        head_key: head_key.clone(),
        qualifiers: qualifiers.to_vec(),
        match_keys,
    })
}

/// One FDC food as the matcher sees it.
#[derive(Clone, Debug)]
pub struct FoodRef {
    pub fdc_id: i64,
    pub dataset: Dataset,
    pub description: String,
    pub retired: bool,
}

/// The automatic link for a canonical ingredient, given the foods whose `match_keys` contain
/// its key: retired foods and foods the owner rejected for it are dropped; a SR Legacy food
/// with the same description as a Foundation food is dropped in favour of the Foundation
/// one; then exactly one food left links, and zero or several link nothing (never guessed).
pub fn pick_auto(qualifying: &[FoodRef], rejected: &HashSet<i64>) -> Option<i64> {
    let live: Vec<&FoodRef> = qualifying
        .iter()
        .filter(|food| !food.retired && !rejected.contains(&food.fdc_id))
        .collect();
    let foundation: HashSet<String> = live
        .iter()
        .filter(|food| food.dataset == Dataset::Foundation)
        .map(|food| food.description.to_lowercase())
        .collect();
    let mut kept: Vec<i64> = live
        .iter()
        .filter(|food| {
            food.dataset == Dataset::Foundation
                || !foundation.contains(&food.description.to_lowercase())
        })
        .map(|food| food.fdc_id)
        .collect();
    kept.sort_unstable();
    kept.dedup();
    match kept.as_slice() {
        [only] => Some(*only),
        _ => None,
    }
}

/// An FDC food offered to the owner for a canonical ingredient.
#[derive(Clone, Debug)]
pub struct Candidate {
    pub fdc_id: i64,
    pub dataset: Dataset,
    pub head_key: String,
    pub qualifiers: Vec<String>,
}

/// Foods worth showing for an ingredient with no link, at most `limit`, in this order: the
/// food's head is the ingredient's last word; more of the ingredient's words in the
/// description; fewer qualifiers; a `raw` qualifier; Foundation before SR Legacy; `fdcId`.
/// Only foods sharing at least one word with the ingredient are listed.
pub fn rank_candidates(
    ingredient_key: &str,
    foods: &[Candidate],
    rejected: &HashSet<i64>,
    limit: usize,
) -> Vec<i64> {
    let tokens: Vec<&str> = ingredient_key.split_whitespace().collect();
    let Some(last) = tokens.last().map(|token| compact_key(token)) else {
        return Vec::new();
    };
    let mut ranked: Vec<(bool, Reverse<usize>, usize, bool, bool, i64)> = foods
        .iter()
        .filter(|food| !rejected.contains(&food.fdc_id))
        .filter_map(|food| {
            let words: HashSet<&str> = food
                .head_key
                .split_whitespace()
                .chain(food.qualifiers.iter().flat_map(|q| q.split_whitespace()))
                .collect();
            let found = tokens.iter().filter(|token| words.contains(*token)).count();
            (found > 0).then(|| {
                (
                    compact_key(&food.head_key) != last,
                    Reverse(found),
                    food.qualifiers.len(),
                    !food.qualifiers.iter().any(|q| q == "raw"),
                    food.dataset != Dataset::Foundation,
                    food.fdc_id,
                )
            })
        })
        .collect();
    ranked.sort();
    ranked.into_iter().take(limit).map(|row| row.5).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn per_100g_takes_the_first_reported_id_and_leaves_the_rest_unknown() {
        let foundation = per_100g(&[(2047, 40.0), (2048, 38.0), (1003, 1.1), (1050, 9.0)]);
        assert_eq!(foundation.kcal, Some(38.0), "2048 before 2047");
        assert_eq!(foundation.carbs_g, Some(9.0), "1050 when 1005 is absent");
        assert_eq!(foundation.fat_g, None, "absent is unknown, never zero");
        let sr = per_100g(&[(1008, 40.0), (2047, 41.0), (1005, 9.3), (1093, 4.0)]);
        assert_eq!(sr.kcal, Some(40.0), "1008 first");
        assert_eq!(sr.carbs_g, Some(9.3));
        assert_eq!(sr.sodium_mg, Some(4.0));
        assert_eq!(per_100g(&[(1003, f64::NAN)]).protein_g, None);
    }

    #[test]
    fn portions_read_foundation_units_and_sr_legacy_modifiers() {
        let measure = |unit: &str, modifier: Option<&str>| {
            let m = portion_measure(unit, modifier);
            (m.kind, m.unit, m.descriptor)
        };
        let s = |text: &str| Some(text.to_owned());
        assert_eq!(
            measure("Onion", Some("Edible")),
            (PortionKind::Count, s("onion"), s("Edible"))
        );
        assert_eq!(
            measure("RACC", None),
            (PortionKind::Reference, s("serving"), None)
        );
        assert_eq!(
            measure("tablespoon", None),
            (PortionKind::Volume, s("tbsp"), None)
        );
        assert_eq!(measure("oz", None), (PortionKind::Mass, s("oz"), None));
        assert_eq!(
            measure("undetermined", Some("cup, chopped")),
            (PortionKind::Volume, s("cup"), s("chopped"))
        );
        assert_eq!(
            measure("undetermined", Some("medium (2-1/2\" dia)")),
            (PortionKind::Count, s("medium"), s("(2-1/2\" dia)"))
        );
        assert_eq!(
            measure("undetermined", Some("slice, medium (1/8\" thick)")),
            (PortionKind::Count, s("slice"), s("medium (1/8\" thick)"))
        );
        assert_eq!(
            measure("undetermined", Some("cloves")),
            (PortionKind::Count, s("clove"), None)
        );
        assert_eq!(
            measure("undetermined", Some("fl oz")),
            (PortionKind::Volume, s("fl oz"), None)
        );
        assert_eq!(
            measure("undetermined", Some("tsp, ground")),
            (PortionKind::Volume, s("tsp"), s("ground"))
        );
        assert_eq!(
            measure("undetermined", Some("serving (1 NLEA serving)")).0,
            PortionKind::Reference
        );
    }

    #[test]
    fn description_keys_follow_the_three_match_rules() {
        let keys = |text| description_keys(text).unwrap().match_keys;
        assert_eq!(keys("Onions, raw"), ["onionraw", "onion"]);
        assert_eq!(
            keys("Onions, yellow, raw"),
            ["onionyellowraw", "yellowonion"]
        );
        assert_eq!(keys("Oil, canola"), ["oilcanola", "canolaoil"]);
        assert_eq!(
            keys("Spices, oregano, dried"),
            ["spiceoreganodried", "driedoregano"]
        );
        assert_eq!(
            keys("Basil, fresh"),
            ["basil"],
            "descriptors drop like line keys"
        );
        let garlic = description_keys("Garlic, raw").unwrap();
        assert_eq!(garlic.head_key, "garlic");
        assert_eq!(garlic.qualifiers, ["raw"]);
        assert_eq!(description_keys(" , "), None);
    }

    fn food(fdc_id: i64, dataset: Dataset, description: &str) -> FoodRef {
        FoodRef {
            fdc_id,
            dataset,
            description: description.to_owned(),
            retired: false,
        }
    }

    #[test]
    fn auto_links_only_one_food_preferring_foundation_twins() {
        let none = HashSet::new();
        let garlic = [
            food(1, Dataset::Foundation, "Garlic, raw"),
            food(2, Dataset::SrLegacy, "Garlic, raw"),
        ];
        assert_eq!(pick_auto(&garlic, &none), Some(1), "Foundation twin wins");
        let two = [
            food(3, Dataset::SrLegacy, "Onions, raw"),
            food(4, Dataset::SrLegacy, "Onion, raw"),
        ];
        assert_eq!(pick_auto(&two, &none), None, "several foods: never guessed");
        assert_eq!(pick_auto(&[], &none), None);
        assert_eq!(
            pick_auto(&two, &HashSet::from([4])),
            Some(3),
            "a rejected food no longer competes"
        );
        let retired = [FoodRef {
            retired: true,
            ..food(5, Dataset::SrLegacy, "Salt, table")
        }];
        assert_eq!(pick_auto(&retired, &none), None);
    }

    #[test]
    fn candidates_are_listed_in_a_stated_order_without_scores() {
        let candidate = |fdc_id, dataset, description: &str| {
            let keys = description_keys(description).unwrap();
            Candidate {
                fdc_id,
                dataset,
                head_key: keys.head_key,
                qualifiers: keys.qualifiers,
            }
        };
        let foods = [
            candidate(
                10,
                Dataset::SrLegacy,
                "Chicken, broilers or fryers, thigh, meat only, raw",
            ),
            candidate(11, Dataset::SrLegacy, "Thigh, chicken, raw"),
            candidate(12, Dataset::Foundation, "Thigh, chicken, raw"),
            candidate(13, Dataset::SrLegacy, "Beef, ground, raw"),
        ];
        assert_eq!(
            rank_candidates("chicken thigh", &foods, &HashSet::new(), 10),
            [12, 11, 10]
        );
        assert_eq!(
            rank_candidates("chicken thigh", &foods, &HashSet::from([12]), 1),
            [11]
        );
    }
}
