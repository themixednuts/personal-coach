//! What is in a whole recipe, worked out to a stated accuracy. How many it feeds isn't worked out:
//! tried on 86 USDA main dishes that say so themselves, a guess from calories, protein and weight was
//! within a factor of 1.5 for half of them.
//!
//! `recipe_nutrition` counts only what is certain, so one "1 onion" leaves a recipe without a
//! number. Here every line is two bounds instead: an onion weighs 70 to 150 g, salt without an
//! amount brings no protein either way. The answer says how far off it can be: one line being
//! heavier than thought says nothing about the next, so their errors combine as independent ones
//! do. A line that can't be bounded ("rice" and no amount) leaves the recipe unknown, and the
//! reason is kept; it never counts as nothing.
//!
//! What a line leaves open matters when it could bring more than a tenth of what is counted
//! ([`MATTERS`]): oil, cheese or bread without an amount, a food nobody knows, rice "to serve". Then
//! the sum is only a lower bound, and nothing is told. Salt, or a garnish of parsley, can't.
//!
//! USDA's values are for a food in general; [`NATURE`] is what two of the same food differ by.

use std::collections::HashMap;

use crate::{
    foods::{self, Kind, Known, Span},
    ingredient_line::IngredientUsage,
    packages,
    recipe_nutrition::{self, CONTAINERS, Food, MissingReason, Portion},
    suggest::{Line, compact_key},
    units::{Dimension, base_factor, canonical_unit},
};

/// Two of the same food differ by about this much.
const NATURE: Span = Span::new(0.95, 1.05);
/// Pure protein is the most a food nobody knows can bring, and that much of it is meat's.
const ANY_PROTEIN: Span = Span::new(0.0, 0.27);
/// The most of a garnish, or of what is sprinkled over.
const LITTLE_GRAMS: f64 = 25.0;
/// More oil than this is a pan to fry in, and most of it stays there.
const FRYING_GRAMS: f64 = 150.0;
const TAKEN_UP: Span = Span::new(0.04, 0.2);

/// Protein is told when it is at most this far off.
pub const PROTEIN_OFF: f64 = 0.25;
/// Calories sooner turn out wrong: of the USDA recipes that state their own, those with 20 to 25%
/// here were off by twice as much as the rest.
pub const KCAL_OFF: f64 = 0.2;
/// What the open lines could bring together, as a part of what is counted. More is a lower bound.
pub const MATTERS: f64 = 0.1;

#[derive(Clone, Debug, PartialEq)]
pub struct Unbounded {
    pub line: String,
    pub reason: MissingReason,
}

/// A sum of spans whose errors are independent.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sum {
    middle: f64,
    /// The squares of what each could be off, together.
    squares: f64,
}

impl Sum {
    fn add(&mut self, span: Span) {
        self.middle += span.middle();
        self.squares += ((span.high - span.low) / 2.0).powi(2);
    }

    pub fn middle(self) -> f64 {
        self.middle
    }

    /// How far off the middle can be, as a part of it.
    pub fn off(self) -> f64 {
        if self.middle > 0.0 {
            self.squares.sqrt() / self.middle
        } else {
            0.0
        }
    }
}

/// A whole recipe.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InAll {
    /// Everything that goes in, water too.
    pub grams: Sum,
    pub kcal: Sum,
    pub protein_g: Sum,
    /// Lines nothing can be said about. With any, the spans are only of the others.
    pub unbounded: Vec<Unbounded>,
    /// The most that lines without an amount, or of a food nobody knows, can bring. Endless for
    /// something substantial beside it: "rice, to serve".
    pub open_kcal: f64,
    pub open_protein_g: f64,
}

impl InAll {
    pub fn known(&self) -> bool {
        self.unbounded.is_empty() && self.kcal.middle() > 0.0
    }

    /// Grams of protein in all, when that is known well enough to tell.
    pub fn protein(&self) -> Option<f64> {
        self.told(self.protein_g, PROTEIN_OFF, self.open_protein_g)
    }

    pub fn energy(&self) -> Option<f64> {
        self.told(self.kcal, KCAL_OFF, self.open_kcal)
    }

    /// Nothing that matters is left out, and what is there is known well enough.
    fn told(&self, sum: Sum, most_off: f64, open: f64) -> Option<f64> {
        let told = self.known() && sum.off() <= most_off && open <= sum.middle() * MATTERS;
        told.then(|| sum.middle())
    }

    /// The most protein it can have, also when that isn't known well enough to tell.
    pub fn protein_most(&self) -> Option<f64> {
        (self.known() && self.open_protein_g.is_finite())
            .then(|| self.protein_g.middle() * (1.0 + self.protein_g.off()) + self.open_protein_g)
    }

    /// The least and the most calories it can have, also when they aren't known well enough to tell.
    pub fn kcal_between(&self) -> Option<(f64, f64)> {
        let (middle, off) = (self.kcal.middle(), self.kcal.off().min(1.0));
        let most = middle * (1.0 + off) + self.open_kcal;
        (self.known() && most.is_finite()).then_some((middle * (1.0 - off), most))
    }
}

/// USDA foods by their description.
pub type Usda = HashMap<String, Food>;

/// The descriptions the table of foods asks for.
pub fn descriptions() -> impl Iterator<Item = &'static str> {
    foods::all()
        .iter()
        .flat_map(|food| food.usda.iter().copied())
}

/// The most of a food a recipe can mean by naming it without an amount.
fn unsaid(kind: Kind) -> Option<f64> {
    Some(match kind {
        Kind::Water | Kind::Salt => 0.0,
        Kind::Spice | Kind::Baking => 5.0,
        Kind::Herb => 25.0,
        Kind::Oil | Kind::Fat => 40.0,
        Kind::Sugar | Kind::Vinegar | Kind::Sauce => 45.0,
        Kind::Nut => 30.0,
        Kind::Vegetable | Kind::Fruit => 120.0,
        Kind::Alcohol => 150.0,
        Kind::Stock => 500.0,
        _ => return None,
    })
}

/// A measure in the words of a line that was read without a unit: "2 small stalks celery".
fn worded(line: &str) -> Option<String> {
    let line = without_brackets(&line.to_lowercase());
    let words = line.split(|c: char| !c.is_alphabetic());
    words.filter_map(canonical_unit).find(|unit| {
        [
            "pinch", "dash", "sprig", "splash", "drizzle", "knob", "leaf", "handful", "bunch",
            "stalk", "stick", "slice", "jar", "can", "tin", "floret", "packet", "pot", "shot",
            "quart", "pint", "drop",
        ]
        .contains(&unit.as_str())
    })
}

/// The weight a line gives for all of it: "2 chicken breasts (about 12 oz, diced)".
fn about_weight(line: &str, many: f64) -> Option<f64> {
    let line = line.to_lowercase();
    let after = line.split_once('(')?.1.split_once("about ")?.1;
    let number: String = after
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let mut words = after[number.len()..].split(|c: char| !c.is_alphabetic());
    let unit = canonical_unit(words.find(|word| !word.is_empty())?)?;
    let (dimension, factor) = base_factor(&unit)?;
    let each = words.next() == Some("each");
    let grams = number.parse::<f64>().ok()? * factor * if each { many } else { 1.0 };
    (dimension == Dimension::Mass && grams > 0.0).then_some(grams)
}

/// A little of it, whatever it is.
fn a_little(line: &str) -> bool {
    let line = line.to_lowercase();
    [
        "dusting", "sprinkl", "glaze", "brush", "splash", "topping", "drizzle", "garnish",
    ]
    .iter()
    .any(|word| line.contains(word))
}

/// "To serve: rice" is eaten with the dish and isn't cooked in it.
fn beside(line: &str) -> bool {
    let line = line.to_lowercase();
    line.starts_with("to serve") || line.starts_with("serve") || line.ends_with("to serve")
}

/// Grams in one of a measure that isn't one, whatever the food.
fn loose(unit: &str, kind: Kind) -> Option<Span> {
    let leaf = matches!(kind, Kind::Herb | Kind::Spice);
    Some(match unit {
        "drop" => Span::new(0.05, 0.1),
        "floret" => Span::new(8.0, 20.0),
        "shot" => Span::new(25.0, 45.0),
        "pot" => Span::new(100.0, 300.0),
        "pint" => Span::new(470.0, 570.0),
        "quart" => Span::new(940.0, 1140.0),
        "pinch" => Span::new(0.2, 1.0),
        "dash" => Span::new(0.3, 2.0),
        "sprig" => Span::new(0.5, 4.0),
        "splash" | "drizzle" => Span::new(3.0, 15.0),
        "knob" if kind == Kind::Vegetable => Span::new(8.0, 30.0),
        "knob" => Span::new(8.0, 25.0),
        "leaf" if leaf => Span::new(0.1, 1.5),
        "leaf" => Span::new(5.0, 40.0),
        "handful" if leaf => Span::new(5.0, 20.0),
        "handful" => Span::new(20.0, 60.0),
        "bunch" if leaf => Span::new(20.0, 100.0),
        "bunch" => Span::new(80.0, 400.0),
        "stalk" | "stick" if kind == Kind::Vegetable => Span::new(30.0, 70.0),
        "stick" if kind == Kind::Fat => Span::exact(113.0),
        "stick" if leaf => Span::new(1.0, 5.0),
        "slice" if kind == Kind::Grain => Span::new(20.0, 50.0),
        "slice" if kind == Kind::Vegetable || kind == Kind::Fruit => Span::new(5.0, 30.0),
        "slice" => Span::new(10.0, 40.0),
        "can" | "tin" => Span::new(200.0, 420.0),
        "jar" => Span::new(100.0, 450.0),
        "packet" | "pack" | "package" | "bag" if leaf || kind == Kind::Baking => {
            Span::new(5.0, 40.0)
        }
        "packet" | "pack" | "package" | "bag" => Span::new(150.0, 500.0),
        "loaf" => Span::new(350.0, 700.0),
        _ => return None,
    })
}

/// Grams in a millilitre, when USDA has no cup of it.
fn density(kind: Kind) -> Span {
    match kind {
        Kind::Water | Kind::Stock | Kind::Vinegar | Kind::Alcohol | Kind::Drink => {
            Span::new(0.98, 1.04)
        }
        Kind::Oil => Span::new(0.9, 0.93),
        Kind::Fat => Span::new(0.86, 0.96),
        Kind::Sauce | Kind::Sugar => Span::new(0.85, 1.4),
        Kind::Herb => Span::new(0.08, 0.35),
        Kind::Spice | Kind::Baking => Span::new(0.3, 0.7),
        Kind::Salt => Span::new(1.0, 1.25),
        _ => Span::new(0.4, 1.05),
    }
}

fn around(spans: impl Iterator<Item = Span>) -> Option<Span> {
    spans.reduce(Span::around)
}

fn by_volume(ml: f64, unit: &str, known: &Known, foods: &[&Food]) -> Span {
    let volume = |food: &&Food| {
        let portions = food.portions.iter();
        let of = portions.filter_map(|portion| {
            let (dimension, holds) = base_factor(portion.unit.as_deref()?)?;
            (dimension == Dimension::Volume)
                .then(|| (portion, Span::exact(portion.grams_per_unit / holds)))
        });
        // The recipe's own measure, if USDA weighed that.
        let all: Vec<(&Portion, Span)> = of.collect();
        let own = all.iter().filter(|(p, _)| p.unit.as_deref() == Some(unit));
        around(own.map(|(_, span)| *span)).or_else(|| around(all.iter().map(|(_, span)| *span)))
    };
    // A cup of meat or cheese is weighed cut in several ways; the widest of them holds.
    let weighed = around(foods.iter().filter_map(volume));
    weighed.unwrap_or_else(|| density(known.kind)).by(ml)
}

const SIZES: &[&str] = &["small", "medium", "large"];

fn one(line: &str, known: &Known, foods: &[&Food]) -> Option<Span> {
    let line = line.to_lowercase();
    let sized = |food: &&Food| {
        let counts = || {
            food.portions.iter().filter(|p| {
                let unit = p.unit.as_deref().unwrap_or_default();
                base_factor(unit).is_none()
                    && (["small", "medium", "large", "each", "whole", "fruit", "item"]
                        .contains(&unit)
                        || known.name.ends_with(unit) && !unit.is_empty())
            })
        };
        let said = counts().filter(|p| {
            let all = [p.unit.as_deref(), p.descriptor.as_deref()];
            SIZES
                .iter()
                .any(|size| line.contains(size) && all.iter().flatten().any(|t| t.contains(size)))
        });
        let grams = |p: &Portion| Span::exact(p.grams_per_unit);
        around(said.map(grams)).or_else(|| around(counts().map(grams)))
    };
    let sizes = |all: Span| {
        let third = (all.high - all.low) / 3.0;
        match SIZES.iter().find(|size| line.contains(**size)) {
            Some(&"small") => Span::new(all.low, all.low + third * 1.5),
            Some(&"medium") => Span::new(all.low + third * 0.75, all.high - third * 0.75),
            Some(_) => Span::new(all.high - third * 1.5, all.high),
            None => all,
        }
    };
    known
        .each
        .map(sizes)
        .or_else(|| around(foods.iter().filter_map(sized)))
        .or(match known.kind {
            // One of any other vegetable: a radish or a small squash.
            Kind::Spice => Some(Span::new(0.05, 3.0)),
            Kind::Herb => Some(Span::new(0.3, 30.0)),
            _ => None,
        })
}

/// The size of a round thing: `6-inch`, `8"`.
fn inches(line: &str) -> Option<f64> {
    let line = line.to_lowercase();
    let at = ["inch", "\"", "”"]
        .iter()
        .find_map(|word| line.find(word))?;
    let before = line[..at].trim_end_matches([' ', '-']);
    let digits = before.rfind(|c: char| !c.is_ascii_digit()).map_or(0, |i| {
        i + before[i..].chars().next().map_or(1, char::len_utf8)
    });
    before[digits..].parse().ok()
}

/// One of a food that is sold by its width, as USDA weighed it.
fn by_width(line: &str, known: &Known) -> Option<Span> {
    match known.name {
        // USDA has 30 to 32 g for 6", 49 g for 7 to 8", 72 g for 10" and 117 g for 12".
        "flour tortilla" => Some(match inches(line)? {
            ..7.0 => Span::new(28.0, 36.0),
            7.0..9.0 => Span::new(41.0, 55.0),
            9.0..11.0 => Span::new(62.0, 80.0),
            _ => Span::new(100.0, 125.0),
        }),
        // One for a pie; a block of shortcrust pastry is more.
        "pie crust" if line.to_lowercase().contains("pie crust") => Some(Span::new(142.0, 229.0)),
        _ => None,
    }
}

fn weight(line: &Line, known: &Known, foods: &[&Food]) -> Result<Span, MissingReason> {
    let Some(quantity) = line.quantity else {
        if known.name == "cooking spray" {
            return Ok(Span::new(0.0, 3.0));
        }
        if a_little(&line.line) {
            return Ok(Span::new(0.0, LITTLE_GRAMS));
        }
        if let Some(some) = worded(&line.line).and_then(|unit| loose(&unit, known.kind)) {
            return Ok(some);
        }
        let most = unsaid(known.kind).ok_or(MissingReason::NoQuantity)?;
        return Ok(Span::new(0.0, most));
    };
    let many = quantity.as_f64();
    let unit = line.unit.as_deref().and_then(canonical_unit);
    if let Some(unit) = unit.as_deref() {
        match base_factor(unit) {
            Some((Dimension::Mass, factor)) => return Ok(Span::exact(many * factor)),
            Some((Dimension::Volume, factor)) => {
                return Ok(by_volume(many * factor, unit, known, foods));
            }
            None => {}
        }
    }
    if unit.as_deref().is_none_or(|u| CONTAINERS.contains(&u))
        && let Some((size, of)) = recipe_nutrition::stated_size(&line.line)
        && let Some((dimension, factor)) = base_factor(&of)
    {
        // "4 (650 g) chicken thighs" are 650 g together: no thigh weighs that.
        let together = known
            .each
            .is_some_and(|each| size * factor > each.high * 1.4);
        let size = if together { 1.0 } else { many } * size * factor;
        return Ok(match dimension {
            // What a can of beans says is with its water; the food is drained or it isn't.
            Dimension::Mass if known.kind == Kind::Bean && unit.is_some() => {
                Span::new(0.7, 0.85).by(size)
            }
            Dimension::Mass => Span::exact(size),
            Dimension::Volume => by_volume(size, &of, known, foods),
        });
    }
    if let Some(grams) = about_weight(&line.line, many) {
        return Ok(Span::new(0.92, 1.08).by(grams));
    }
    let named = |unit: &str| {
        around(foods.iter().filter_map(|food| {
            let same = food
                .portions
                .iter()
                .filter(|p| p.unit.as_deref() == Some(unit));
            around(same.map(|p| Span::exact(p.grams_per_unit)))
        }))
    };
    let unit = unit
        .filter(|unit| !["each", "piece", "whole"].contains(&unit.as_str()))
        .or_else(|| worded(&line.line).filter(|unit| loose(unit, known.kind).is_some()));
    let grams = match unit.as_deref() {
        None => by_width(&line.line, known).or_else(|| one(&line.line, known, foods)),
        Some(unit) => {
            let food = compact_key(known.name);
            let sold = packages::of(&food, &line.line).filter(|one| one.unit == unit);
            let sold = around(sold.filter_map(|package| {
                let holds = package.amount()?.convert(package.holds_unit, "g")?;
                Some(Span::exact(holds.as_f64()))
            }));
            sold.or_else(|| named(unit))
                .or_else(|| loose(unit, known.kind))
                .or_else(|| one(&line.line, known, foods))
        }
    };
    grams
        .map(|grams| grams.by(many))
        .ok_or(MissingReason::UnitNeedsWeight)
}

/// Words that say nothing of what is in a food: its color, its cut, that it is frozen.
const PLAIN: &[&str] = &[
    "low",
    "lower",
    "reduced",
    "sodium",
    "no",
    "salt",
    "added",
    "unsalted",
    "free",
    "fat",
    "nonfat",
    "non",
    "lowfat",
    "skim",
    "light",
    "lite",
    "lean",
    "extra",
    "fresh",
    "freshly",
    "frozen",
    "thawed",
    "canned",
    "can",
    "cans",
    "jar",
    "package",
    "container",
    "uncooked",
    "cooked",
    "precooked",
    "raw",
    "dry",
    "dried",
    "hot",
    "cold",
    "warm",
    "steamed",
    "boiled",
    "roasted",
    "grilled",
    "toasted",
    "shredded",
    "grated",
    "chopped",
    "diced",
    "sliced",
    "minced",
    "crushed",
    "cubed",
    "halved",
    "crumbled",
    "packed",
    "cut",
    "whole",
    "wheat",
    "grain",
    "large",
    "small",
    "medium",
    "jumbo",
    "ripe",
    "red",
    "yellow",
    "orange",
    "green",
    "plain",
    "natural",
    "creamy",
    "crunchy",
    "chunky",
    "organic",
    "instant",
    "quick",
    "rolled",
    "old",
    "fashion",
    "fashioned",
    "cooking",
    "boneless",
    "skinless",
    "skin",
    "bone",
    "in",
    "on",
    "removed",
    "thick",
    "thin",
    "baby",
    "mini",
    "seedless",
    "unpeeled",
    "peeled",
    "drained",
    "rinsed",
    "part",
    "unsweetened",
    "enriched",
    "smooth",
    "style",
    "water",
    "ounce",
    "oz",
    "inch",
    "pound",
    "lb",
    "of",
    "and",
    "piece",
    "slice",
    "chunk",
    "floret",
    "leaf",
    "fillet",
    "half",
    "kernel",
    "crumble",
    "bottled",
    "prepared",
    "finely",
    "coarsely",
    "dash",
    "dashs",
    "head",
    "ear",
    "stick",
];

/// The food a line names. Where the table doesn't have it by the recipe's words, the first of
/// several ("beef or turkey") without the words that say nothing of what is in it.
fn known_as(line: &Line) -> Option<&'static Known> {
    // "Tortillas, corn" are corn tortillas.
    let turned = without_brackets(&line.line)
        .split_once(',')
        .and_then(|(_, after)| {
            let word = after.trim();
            let one = !word.is_empty() && word.chars().all(char::is_alphabetic);
            let key = said_of(&format!("{word} {}", line.item.as_deref()?)).join(" ");
            one.then(|| foods::find(&key)).flatten()
        });
    if let Some((known, _)) = turned {
        return Some(known);
    }
    if let Some((known, _)) = line.key().and_then(|key| foods::find(&key)) {
        return Some(known);
    }
    let said = line.item.as_deref().unwrap_or(&line.line).to_lowercase();
    let said = without_brackets(&said).replace("100%", " ");
    let cut = |said: &str| -> String {
        let ends = [",", " such as ", "/", ";"];
        let first = |said: &'_ str, end: &&str| said.split(*end).next().unwrap_or(said).to_owned();
        ends.iter()
            .fold(said.to_owned(), |said, end| first(&said, end))
    };
    if let Some((one, other)) = said.split_once(" or ") {
        // "Chicken or vegetable broth" is a broth, and "ground beef or turkey" is beef.
        let other = cut(other);
        let last = other.split_whitespace().next_back().unwrap_or_default();
        // "Fresh or bottled lemon juice" and "red or green bell pepper" are one food.
        let only_words = said_of(&cut(one));
        if only_words.iter().all(|word| PLAIN.contains(&word.as_str())) {
            return named(&other);
        }
        return named(&format!("{} {last}", cut(one))).or_else(|| named(&cut(one)));
    }
    named(&cut(&said))
}

/// The other food of "ground beef or turkey": nobody says which, so it is between the two.
fn other_of(line: &Line) -> Option<&'static Known> {
    let said = line.item.as_deref().unwrap_or(&line.line).to_lowercase();
    let said = without_brackets(&said);
    let (one, other) = said.split_once(" or ")?;
    let other = other.split([',', '/', ';']).next()?;
    let of = one.trim().rsplit_once(' ').map_or("", |(words, _)| words);
    named(&format!("{of} {other}")).or_else(|| named(other))
}

fn said_of(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphabetic() && c != '\'')
        .filter(|word| word.len() > 1)
        .filter_map(crate::recipe_identity::ingredient_name_key)
        .collect()
}

fn named(text: &str) -> Option<&'static Known> {
    let words = said_of(text);
    let find = |words: &[&str]| {
        let key = words.join(" ");
        foods::find(&key).map(|(known, _)| known)
    };
    // As few of them are dropped as possible: "low-sodium red pepper" is a red pepper.
    let mut left: Vec<&str> = words.iter().map(String::as_str).collect();
    while !left.is_empty() {
        if let Some(known) = find(&left) {
            return Some(known);
        }
        let plain: Vec<&str> = (left.iter().copied())
            .filter(|word| !PLAIN.contains(word))
            .collect();
        if let Some(known) = find(&plain) {
            return Some(known);
        }
        let at = left.iter().position(|word| PLAIN.contains(word))?;
        left.remove(at);
    }
    None
}

fn without_brackets(text: &str) -> String {
    let mut depth = 0_u32;
    let mut out = String::new();
    for letter in text.chars() {
        match letter {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(letter),
            _ => {}
        }
    }
    out
}

/// What a line's words make of the food USDA weighed: as a part of its calories and protein, or by
/// itself.
struct Said {
    grams: Option<Span>,
    kcal: Span,
    protein: Span,
}

/// "3 cups cooked rice" is a cup of dry rice, "low-fat" cheese has less in it, and dry beans have
/// three times what a can has.
fn said(line: &Line, known: &Known, foods: &[&Food], chosen: bool, grams: Span) -> Said {
    // What it says of another food is not of this one: "brown rice (or white rice, cooked)".
    let text = line.line.to_lowercase();
    let text = match text.split_once('(') {
        Some((before, inside)) => {
            let own = format!(" {inside}");
            let own = own.split(" or ").next().unwrap_or_default();
            format!("{before} {own}")
        }
        None => text,
    };
    let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric()).collect();
    let has = |all: &[&str]| words.iter().any(|word| all.contains(word));
    let ml = (line.quantity)
        .zip(line.unit.as_deref().and_then(canonical_unit))
        .and_then(|(many, unit)| {
            let (dimension, factor) = base_factor(&unit)?;
            (dimension == Dimension::Volume).then(|| many.as_f64() * factor)
        });
    let all = |part: Span| Said {
        grams: None,
        kcal: part,
        protein: part,
    };
    let cooked = has(&[
        "cooked",
        "precooked",
        "steamed",
        "boiled",
        "leftover",
        "prepared",
    ]) && !text.contains("to be cooked");
    let raw = foods.iter().any(|food| {
        ["raw", "dry", "uncooked"]
            .iter()
            .any(|word| food.description.contains(word))
    });
    match known.kind {
        // Dry grains take up two to three times their weight in water.
        Kind::Grain if cooked && raw => {
            let noodle = known.name.contains("pasta") || known.name.contains("noodle");
            let (cup, dry) = if noodle {
                (Span::new(0.52, 0.7), Span::new(0.38, 0.45))
            } else {
                (Span::new(0.65, 0.82), Span::new(0.32, 0.38))
            };
            match ml {
                Some(ml) => Said {
                    grams: Some(cup.by(ml)),
                    ..all(dry)
                },
                None => all(dry),
            }
        }
        Kind::Bean if cooked && raw => all(Span::new(0.3, 0.38)),
        Kind::Bean if has(&["dry", "dried"]) && !raw => {
            let of = |value: fn(&Food) -> Option<f64>, dry: Span| {
                let canned = foods.iter().filter_map(|food| value(food));
                let canned = canned.fold(0.0, f64::max).max(1.0);
                dry.by(1.0 / canned)
            };
            Said {
                grams: ml.map(|ml| Span::new(0.72, 0.89).by(ml)),
                kcal: of(|food| food.per_100g.kcal, Span::new(325.0, 360.0)),
                protein: of(|food| food.per_100g.protein_g, Span::new(20.0, 26.0)),
            }
        }
        kind if is_meat(kind) => {
            let skinless = [
                "skinless",
                "skinned",
                "without skin",
                "skin removed",
                "remove skin",
            ]
            .iter()
            .any(|word| text.contains(word));
            let with_skin = foods
                .iter()
                .all(|food| food.description.contains("and skin"));
            let bare = if known.name == "bacon" {
                // Its fat stays in the pan, or goes into the dish.
                (Span::new(0.45, 1.0), Span::new(0.8, 1.05))
            } else if skinless && with_skin && !chosen {
                (Span::new(0.52, 0.68), Span::new(1.08, 1.25))
            } else if cooked && with_skin && !chosen {
                (Span::new(0.55, 1.0), Span::new(1.0, 1.25))
            } else {
                (Span::exact(1.0), Span::exact(1.0))
            };
            // Weighed after it lost its water.
            let weighed = line.unit.as_deref().and_then(base_factor).is_some();
            let less = if cooked && raw && weighed {
                Span::new(1.2, 1.5)
            } else {
                Span::exact(1.0)
            };
            Said {
                grams: None,
                kcal: bare.0.times(less),
                protein: bare.1.times(less),
            }
        }
        Kind::Dairy | Kind::Sauce | Kind::Fat => {
            let less_fat = has(&["nonfat", "lowfat", "skim", "skimmed", "light", "lite"])
                || [
                    "low-fat",
                    "low fat",
                    "reduced-fat",
                    "reduced fat",
                    "fat-free",
                    "fat free",
                    "non-fat",
                    "non fat",
                    "part-skim",
                    "fat-reduced",
                ]
                .iter()
                .any(|word| text.contains(word));
            // A food the owner chose is that very one.
            if less_fat && !chosen && known.name == "yogurt" {
                // USDA: 61 kcal and 3.5 g with whole milk, 56 to 63 and 5.3 to 5.7 g with less.
                Said {
                    grams: None,
                    kcal: Span::new(0.75, 1.05),
                    protein: Span::new(1.2, 1.7),
                }
            } else if less_fat && !chosen {
                Said {
                    grams: None,
                    kcal: Span::new(0.4, 0.95),
                    protein: Span::new(0.95, 1.3),
                }
            } else {
                all(Span::exact(1.0))
            }
        }
        _ => all(Span::exact(1.0)),
    }
    .or_grams(grams)
}

impl Said {
    fn or_grams(mut self, grams: Span) -> Self {
        self.grams = Some(self.grams.unwrap_or(grams));
        self
    }
}

fn is_meat(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Beef | Kind::Lamb | Kind::Pork | Kind::Chicken | Kind::Bird | Kind::Meat
    )
}

/// What a food the owner chose is taken for when the table doesn't have it.
static CHOSEN: Known = Known {
    name: "",
    kind: Kind::Meat,
    usda: Vec::new(),
    each: None,
    edible: None,
};

/// A food by its kind's most: what 100 g can bring when nobody knows the food.
const ANY_KCAL: f64 = 9.0;

/// Adds up a recipe. `linked` is the USDA food the owner picked for a line; it wins over the table.
pub fn in_all<'f>(
    lines: &[Line],
    usda: &'f Usda,
    linked: impl Fn(&Line) -> Option<&'f Food>,
) -> InAll {
    let mut all = InAll::default();
    // What each grain or bean brings, by its last word, and whether it is weighed cooked.
    let mut staples: Vec<(&str, bool, f64, f64)> = Vec::new();
    for line in lines {
        let unsaid = line.quantity.is_none();
        let garnish = unsaid && line.usage == IngredientUsage::Garnish;
        // It may be left out, or is eaten beside it: nobody says, so it isn't counted, only what it
        // could bring.
        let aside = unsaid && (beside(&line.line) || line.usage == IngredientUsage::Optional);
        let own = linked(line);
        let known = known_as(line).or(own.map(|_| &CHOSEN));
        let mut foods: Vec<&Food> = match own {
            Some(food) => vec![food],
            None => known
                .iter()
                .flat_map(|known| known.usda.iter().filter_map(|name| usda.get(*name)))
                .collect(),
        };
        let text = line.line.to_lowercase();
        if foods.len() > 1
            && text.contains("lean")
            && !["80", "85"].iter().any(|n| text.contains(n))
        {
            // USDA calls ground beef lean from 90% on.
            let lean = |food: &&Food| !food.description.contains("80% lean");
            foods.retain(lean);
        }
        let others: Vec<&Food> = (own.is_none().then(|| other_of(line)).flatten().iter())
            .flat_map(|known| known.usda.iter().filter_map(|name| usda.get(*name)))
            .collect();
        let mut nobody_knows = |reason, grams: Option<f64>| match grams {
            Some(grams) => {
                all.open_kcal += ANY_KCAL * grams;
                all.open_protein_g += ANY_PROTEIN.high * grams;
            }
            None if aside => {
                all.open_kcal = f64::INFINITY;
                all.open_protein_g = f64::INFINITY;
            }
            None => all.unbounded.push(Unbounded {
                line: line.line.clone(),
                reason,
            }),
        };
        let a_garnish = garnish.then_some(LITTLE_GRAMS);
        let Some(known) = known else {
            // Nobody knows this food, but a spoonful of it can't matter much.
            let mass = line.quantity.zip(line.unit.as_deref()).and_then(|(q, u)| {
                let (_, factor) = base_factor(u)?;
                Some(q.as_f64() * factor)
            });
            let little = mass.filter(|grams| *grams <= 30.0);
            if let Some(grams) = little {
                all.grams.add(Span::exact(grams));
                all.protein_g.add(ANY_PROTEIN.by(grams));
                all.kcal.add(Span::new(0.0, ANY_KCAL * grams));
            }
            nobody_knows(MissingReason::NoIngredientMatch, little.or(a_garnish));
            continue;
        };
        if foods.is_empty() {
            if known.kind != Kind::Water && known.kind != Kind::Salt {
                nobody_knows(MissingReason::NoFdcFood, a_garnish);
            }
            continue;
        }
        let of = |value: fn(&Food) -> Option<f64>| {
            let either = foods.iter().chain(&others);
            around(either.filter_map(|food| value(food).map(Span::exact)))
        };
        let (Some(kcal), Some(protein)) = (of(|f| f.per_100g.kcal), of(|f| f.per_100g.protein_g))
        else {
            nobody_knows(MissingReason::NoFdcFood, a_garnish);
            continue;
        };
        let grams = if garnish {
            Ok(Span::new(0.0, LITTLE_GRAMS))
        } else {
            weight(line, known, &foods)
        };
        let grams = match grams {
            Ok(grams) => grams,
            Err(reason) => {
                nobody_knows(reason, None);
                continue;
            }
        };
        let grams = if known.kind == Kind::Oil && grams.middle() > FRYING_GRAMS {
            grams.times(TAKEN_UP)
        } else {
            let line = line.line.to_lowercase();
            let bare = [
                "peeled", "boneless", "fillet", "shelled", "cooked", "diced", "strips",
            ];
            match known.edible {
                Some(edible) if bare.iter().any(|word| line.contains(word)) => {
                    grams.times(Span::new(edible.high.max(0.9), 1.0))
                }
                Some(edible) => grams.times(edible),
                None => grams,
            }
        };
        let words = said(line, known, &foods, own.is_some(), grams);
        let grams = words.grams.unwrap_or(grams);
        let kcal = grams.times(kcal).times(words.kcal).times(NATURE).by(0.01);
        let protein = (grams.times(protein).times(words.protein))
            .times(NATURE)
            .by(0.01);
        if unsaid {
            all.open_kcal += kcal.high;
            all.open_protein_g += protein.high;
        }
        if aside {
            continue;
        }
        if matches!(known.kind, Kind::Grain | Kind::Bean) {
            let name = known.name.rsplit(' ').next().unwrap_or(known.name);
            let cooked = ["cooked", "prepared"]
                .iter()
                .any(|word| (text.split(|c: char| !c.is_alphabetic())).any(|said| said == *word));
            staples.push((name, cooked, kcal.middle(), protein.middle()));
        }
        all.grams.add(grams);
        all.kcal.add(kcal);
        all.protein_g.add(protein);
    }
    // "1 cup brown rice" and "3 cups prepared rice" are likely the same rice, written twice.
    for (name, cooked, kcal, protein) in &staples {
        let raw = staples
            .iter()
            .any(|(other, done, ..)| other == name && !done);
        if *cooked && raw {
            all.open_kcal += kcal;
            all.open_protein_g += protein;
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{fdc::PortionKind, food::Nutrients, ingredient_line};

    /// USDA's own values for 100 g, and what it weighed.
    fn usda() -> Usda {
        [
            ("Onions, raw", 40.0, 1.1, Some(("large", 150.0))),
            ("Garlic, raw", 149.0, 6.36, Some(("clove", 3.0))),
            ("Oil, canola", 884.0, 0.0, None),
            (
                "Rice, white, long-grain, regular, raw, unenriched",
                365.0,
                7.13,
                Some(("cup", 185.0)),
            ),
            ("Cheese, cheddar", 403.0, 22.9, None),
            ("Salt, table", 0.0, 0.0, None),
        ]
        .into_iter()
        .map(|(description, kcal, protein, portion)| {
            let food = Food {
                fdc_id: 1,
                description: description.to_owned(),
                per_100g: Nutrients {
                    kcal: Some(kcal),
                    protein_g: Some(protein),
                    ..Nutrients::default()
                },
                portions: (portion.into_iter())
                    .map(|(unit, grams)| Portion {
                        kind: if unit == "cup" {
                            PortionKind::Volume
                        } else {
                            PortionKind::Count
                        },
                        unit: Some(unit.to_owned()),
                        descriptor: None,
                        grams_per_unit: grams,
                        sequence: 1,
                    })
                    .collect(),
            };
            (description.to_owned(), food)
        })
        .collect()
    }

    fn all(lines: &[&str]) -> InAll {
        let lines: Vec<Line> = (0..)
            .zip(lines)
            .map(|(position, line)| {
                let read = ingredient_line::parse(line);
                let usage = IngredientUsage::infer(&read.line, read.note.as_deref());
                Line::read(
                    position,
                    read.line,
                    read.item,
                    read.quantity,
                    read.unit,
                    usage,
                )
            })
            .collect();
        in_all(&lines, &usda(), |_| None)
    }

    const GARLIC_RICE: [&str; 5] = [
        "1 large onion, diced",
        "2 cloves garlic, minced",
        "2 tbsp canola oil",
        "1 cup white rice",
        "Salt, to taste",
    ];

    #[test]
    fn garlic_rice_is_its_rice_and_oil_added_up() {
        let of = |line: &str| all(&[line]).kcal.middle().round();
        // The rice is counted: the table of foods knows it, though no ingredient links to it.
        assert_eq!(of("1 cup white rice"), 675.0, "185 g at 365 kcal");
        assert_eq!(of("2 tbsp canola oil"), 239.0, "27 g at 884 kcal");
        let whole = all(&GARLIC_RICE);
        assert!(whole.unbounded.is_empty() && whole.open_kcal == 0.0);
        let kcal = whole.energy().unwrap();
        assert!((950.0..1010.0).contains(&kcal), "{kcal}");
        // Served by four, that is 248.
    }

    #[test]
    fn without_its_main_ingredient_a_recipe_has_no_number() {
        // Rice without an amount: what is left is an onion and some oil, not a dish of 300 kcal.
        let mut lines = GARLIC_RICE;
        lines[3] = "White rice";
        let rice = all(&lines);
        assert_eq!(
            (rice.energy(), rice.protein(), rice.kcal_between()),
            (None, None, None)
        );
        assert_eq!(rice.unbounded[0].line, "White rice");
        // Nor of a food nobody knows.
        lines[3] = "1 lb pretend meat";
        let meat = all(&lines);
        assert_eq!((meat.energy(), meat.protein()), (None, None));
        // Nor with the rice beside it: that is eaten too.
        lines[3] = "White rice, to serve";
        let beside = all(&lines);
        assert_eq!((beside.energy(), beside.protein()), (None, None));
    }

    #[test]
    fn the_words_of_a_line_change_what_the_food_is() {
        let kcal = |line: &str| all(&[line]).kcal.middle();
        let rice = kcal("1 cup white rice");
        assert!((0.25..0.4).contains(&(kcal("1 cup cooked white rice") / rice)));
        assert_eq!(kcal("1 cup uncooked white rice"), rice);
        // What is said of another food isn't said of this one.
        assert_eq!(kcal("1 cup white rice (or cooked beans)"), rice);
        let cheese = kcal("100 g cheddar cheese");
        assert!(kcal("100 g reduced-fat cheddar cheese") < cheese * 0.8);
        // Words that change nothing don't hide the food.
        assert_eq!(
            kcal("2 large yellow or white onions"),
            kcal("2 large onions")
        );
        assert_eq!(kcal("100 g low-sodium cheddar cheese"), cheese);
        // And one that is another food isn't guessed.
        assert!(!all(&["100 g cheddar crackers"]).unbounded.is_empty());
    }

    #[test]
    fn one_rice_written_raw_and_cooked_is_not_added_up() {
        let mut lines = GARLIC_RICE.to_vec();
        assert!(all(&lines).energy().is_some());
        lines.push("3 cups prepared white rice");
        let twice = all(&lines);
        assert_eq!((twice.energy(), twice.protein()), (None, None));
    }

    #[test]
    fn a_line_says_which_food_and_how_wide_it_is() {
        let read = |line: &str| {
            let read = ingredient_line::parse(line);
            Line::read(
                0,
                read.line,
                read.item,
                read.quantity,
                read.unit,
                IngredientUsage::Needed,
            )
        };
        let name = |line: &str| known_as(&read(line)).unwrap().name;
        assert_eq!(name("4 tortillas, corn"), "corn tortilla");
        assert_eq!(name("4 flour tortillas, warmed"), "flour tortilla");
        assert_eq!(name("1 lb catfish fillets"), "catfish");
        let one = |line: &str| weight(&read(line), known_as(&read(line)).unwrap(), &[]).unwrap();
        assert_eq!(
            one("8 whole wheat flour tortillas (6 inch)").middle(),
            256.0
        );
        assert_eq!(one("4 8\" flour tortillas").middle(), 192.0);
        assert_eq!(one("4 flour tortillas").middle(), 200.0);
        assert_eq!(
            other_of(&read("1 pound ground beef or turkey"))
                .unwrap()
                .name,
            "ground turkey"
        );
        assert!(other_of(&read("1 pound ground beef")).is_none());
    }

    #[test]
    fn what_a_line_leaves_open_matters_by_how_much_it_could_bring() {
        // Oil without an amount can be a spoon or a pan: no calories. It brings no protein, so that
        // is still known.
        let mut lines = GARLIC_RICE;
        lines[2] = "Canola oil";
        let oil = all(&lines);
        assert_eq!(oil.energy(), None);
        assert!(oil.protein().is_some());
        // The same oil in a pot for a dozen can't matter.
        lines[3] = "6 cups white rice";
        assert!(all(&lines).energy().is_some());
        // Cheese brings both.
        let mut lines = GARLIC_RICE;
        lines[4] = "Cheddar cheese";
        let cheese = all(&lines);
        assert_eq!((cheese.energy(), cheese.protein()), (None, None));
        // Salt has none, and says nothing about it.
        assert!(all(&GARLIC_RICE).energy().is_some());
        // An amount that is only roughly known isn't told either.
        assert_eq!(all(&["1 jar pretend sauce", "Salt"]).energy(), None);
    }
}
