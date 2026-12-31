//! A small, deterministic ingredient-line parser. It reads a leading amount (integers,
//! decimals, `1/2`, `1 1/2`, `½`, `1½`, ranges such as `2-3` or `2 to 3`), an optional size in
//! parentheses, a unit it knows exactly (the mass and volume units in `coach_core::units`, plus
//! clove, can and pinch), then the item and a note after the first comma. A line that doesn't
//! start with an amount keeps only `line`; a word that isn't a known unit stays in the item.

use serde::{Deserialize, Serialize};

use crate::units::{Quantity, base_factor, canonical_unit};

/// Larger amounts are almost certainly not quantities (years, product codes …).
const MAX_AMOUNT: f64 = 100_000.0;

/// One ingredient line as written, plus what the parser could read from it exactly.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Ingredient {
    pub line: String,
    #[serde(default)]
    pub quantity: Option<Quantity>,
    /// The upper end of a range such as "2-3".
    #[serde(default)]
    pub quantity_max: Option<Quantity>,
    #[serde(default)]
    pub unit: Option<String>,
    #[serde(default)]
    pub item: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
}

/// Whether an ingredient line is required or intentionally unmeasured for nutrition exclusion.
/// `"for frying"` and `"to serve"` stay `Needed` (counted as missing when unmeasured).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IngredientUsage {
    Needed,
    ToTaste,
    Optional,
    Garnish,
}

impl IngredientUsage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Needed => "needed",
            Self::ToTaste => "toTaste",
            Self::Optional => "optional",
            Self::Garnish => "garnish",
        }
    }

    /// The stored form back to a usage; `None` for anything else.
    pub fn parse(value: &str) -> Option<Self> {
        [Self::Needed, Self::ToTaste, Self::Optional, Self::Garnish]
            .into_iter()
            .find(|usage| usage.as_str() == value)
    }

    /// Infers usage from the ingredient line and optional note.
    pub fn infer(line: &str, note: Option<&str>) -> Self {
        let combined = match note {
            Some(note) => format!("{} {}", line.to_lowercase(), note.to_lowercase()),
            None => line.to_lowercase(),
        };
        if combined.contains("to taste") || combined.contains("as needed") {
            Self::ToTaste
        } else if combined.contains("optional") {
            Self::Optional
        } else if combined.contains("garnish") {
            Self::Garnish
        } else {
            Self::Needed
        }
    }
}

pub fn parse(line: &str) -> Ingredient {
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let ingredient = Ingredient {
        line: line.clone(),
        quantity: None,
        quantity_max: None,
        unit: None,
        item: None,
        note: None,
    };
    let start = line
        .trim_start_matches(['-', '•', '*', '·', '▢', '□'])
        .trim_start();
    match measure(start) {
        Some(read) => named(ingredient, read),
        None => ingredient,
    }
}

/// An amount at the start of some words ("2 to 3 tbsp", "25g/1oz", "1 (14 oz) can").
pub(crate) struct Measure<'a> {
    pub quantity: Quantity,
    /// The upper end of a range.
    pub max: Option<Quantity>,
    pub unit: Option<String>,
    /// Sizes and second measures beside it.
    notes: Vec<String>,
    /// What it is an amount of, and whatever follows.
    pub rest: &'a str,
}

pub(crate) fn measure(start: &str) -> Option<Measure<'_>> {
    let (low, rest) = amount(start)?;
    let rest = rest.trim_start();
    if let Some((separator, after)) = range_separator(rest)
        && let Some((value, after)) = amount(after.trim_start())
    {
        if value > low {
            return measured(low, Some(value), after.trim_start());
        }
        if separator == '-' && low.fract() == 0.0 && value < 1.0 {
            // "1-1/2 cups" is one and a half, not a range.
            return measured(low + value, None, after.trim_start());
        }
    }
    measured(low, None, rest)
}

/// How much of what there is.
#[derive(Clone, Debug, PartialEq)]
pub struct Amount {
    pub name: String,
    /// Null when the line doesn't say how much.
    pub quantity: Option<Quantity>,
    pub unit: Option<String>,
}

/// What food is bought or kept in. Recipes don't count these ("1 head garlic" there is one garlic),
/// so only `stock` reads them.
const HOLDERS: &[&str] = &[
    "jar", "tin", "pack", "package", "packet", "bag", "box", "carton", "bottle", "tub", "loaf",
    "bunch", "head", "bulb", "slice", "stick", "piece",
];

/// What a recipe takes from a food, besides holders: "2 stalks celery" is stalks of celery.
const PARTS: &[&str] = &[
    "slice", "stalk", "leaf", "sprig", "head", "bulb", "loaf", "package",
];

/// The unit and food of a stored line whose item starts or ends with a part: "slices bread",
/// "large celery stalks". The line keeps its text, so only matching it to food reads it this way.
pub fn part(item: &str) -> Option<(String, String)> {
    let unit_of = |word: &str| canonical_unit(word).filter(|unit| PARTS.contains(&unit.as_str()));
    let sized = |word: &&str| {
        ["small", "medium", "large", "thick", "thin"].contains(&word.to_lowercase().as_str())
    };
    let words: Vec<&str> = item.split_whitespace().skip_while(sized).collect();
    let (first, last) = (words.first()?, words.last()?);
    let (unit, mut food) = if let Some(unit) = unit_of(first) {
        (unit, &words[1..])
    } else {
        // "Bay leaves" and "garlic bulb" are foods by that name.
        let unit = unit_of(last).filter(|unit| ["slice", "stalk", "sprig"].contains(&&**unit))?;
        (unit, &words[..words.len() - 1])
    };
    if food
        .first()
        .is_some_and(|word| word.eq_ignore_ascii_case("of"))
    {
        food = &food[1..];
    }
    (!food.is_empty()).then(|| (unit, food.join(" ")))
}

/// "cartons of milk" as cartons and milk.
fn held(item: &str) -> Option<(String, &str)> {
    let (word, food) = item.split_once(' ')?;
    let unit = canonical_unit(word).filter(|unit| HOLDERS.contains(&unit.as_str()))?;
    Some((unit, starts_with_word(food, "of ").unwrap_or(food)))
}

/// Something to have or to buy, as typed: "2 cans black beans", "milk 1 l", or only a name.
/// "2% milk" and "7up" are names.
pub fn stock(line: &str) -> Amount {
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let turned = line
        .match_indices(' ')
        .map(|(space, _)| (&line[..space], &line[space + 1..]))
        .find(|(_, tail)| tail.starts_with(|c: char| c.is_ascii_digit()));
    let read = |text: &str| {
        let parsed = parse(text);
        let word = text.split(' ').next().unwrap_or_default();
        let named = parsed.unit.is_none() && word.chars().any(char::is_alphabetic);
        match (parsed.item, parsed.quantity) {
            (Some(item), Some(quantity)) if !named && !item.starts_with('%') => {
                let (unit, name) = match (parsed.unit, held(&item)) {
                    (None, Some((unit, food))) => (Some(unit), food.to_owned()),
                    (unit, _) => (unit, item),
                };
                Some(Amount {
                    name,
                    quantity: Some(quantity),
                    unit,
                })
            }
            _ => None,
        }
    };
    read(&line)
        .or_else(|| {
            let (name, amount) = turned?;
            read(&format!("{amount} {name}")).filter(|read| read.name == name)
        })
        .unwrap_or(Amount {
            name: line,
            quantity: None,
            unit: None,
        })
}

/// Parses a split measure + item pair (as returned by TheMealDB), keeping the item verbatim
/// when the measure starts with a quantity and leaving non-quantity measures unparsed.
pub fn parse_parts(measure: &str, item: &str) -> Ingredient {
    let measure = measure.split_whitespace().collect::<Vec<_>>().join(" ");
    let item = item.split_whitespace().collect::<Vec<_>>().join(" ");
    let line = if measure.is_empty() {
        item.clone()
    } else if item.is_empty() {
        measure.clone()
    } else {
        format!("{measure} {item}")
    };
    if measure.is_empty() {
        return Ingredient {
            line,
            quantity: None,
            quantity_max: None,
            unit: None,
            item: (!item.is_empty()).then_some(item),
            note: None,
        };
    }
    let parsed_measure = parse(&measure);
    if parsed_measure.quantity.is_none() {
        return Ingredient {
            line,
            quantity: None,
            quantity_max: None,
            unit: None,
            item: (!item.is_empty()).then_some(item),
            note: Some(measure),
        };
    }
    let mut notes = Vec::new();
    if let Some(extra) = parsed_measure.item {
        notes.push(extra);
    }
    if let Some(note) = parsed_measure.note {
        notes.push(note);
    }
    in_cloves(Ingredient {
        line,
        quantity: parsed_measure.quantity,
        quantity_max: parsed_measure.quantity_max,
        unit: parsed_measure.unit,
        item: (!item.is_empty()).then_some(item),
        note: (!notes.is_empty()).then(|| notes.join("; ")),
    })
}

fn bounded(value: f64) -> Option<Quantity> {
    Quantity::from_f64(value).filter(|_| value <= MAX_AMOUNT)
}

fn starts_with_word<'a>(s: &'a str, word: &str) -> Option<&'a str> {
    let head = s.get(..word.len())?;
    head.eq_ignore_ascii_case(word).then(|| &s[word.len()..])
}

fn measured(low: f64, high: Option<f64>, mut rest: &str) -> Option<Measure<'_>> {
    let quantity = bounded(low)?;
    let max = match high {
        Some(high) => Some(bounded(high)?),
        None => None,
    };
    let mut notes: Vec<String> = Vec::new();
    if let Some((inside, after)) = parenthetical(rest) {
        notes.push(inside.to_owned());
        rest = after;
    }
    let unit = unit_prefix(rest).map(|(unit, after)| {
        rest = after;
        unit
    });
    if unit.is_some() {
        // A second measure for the same amount: "200 g (7 oz)" or "200 g / 7 oz".
        if let Some((inside, after)) = parenthetical(rest) {
            notes.push(inside.to_owned());
            rest = after;
        } else if let Some(after_slash) = rest.strip_prefix('/')
            && let Some((_, after_amount)) = amount(after_slash.trim_start())
            && let Some((_, after_unit)) = unit_prefix(after_amount.trim_start())
        {
            let consumed = &after_slash[..after_slash.len() - after_unit.len()];
            notes.push(consumed.trim().to_owned());
            rest = after_unit.trim_start();
        }
    }
    if let Some(after) = starts_with_word(rest, "of ") {
        rest = after;
    }
    Some(Measure {
        quantity,
        max,
        unit,
        notes,
        rest,
    })
}

fn named(mut ingredient: Ingredient, read: Measure<'_>) -> Ingredient {
    let mut notes = read.notes;
    let (item_str, comment) = crate::recipe_identity::split_item_and_note(read.rest);
    let mut item = item_str.to_owned();
    if item.ends_with(')')
        && let Some(open) = item.rfind('(')
    {
        notes.push(item[open + 1..item.len() - 1].trim().to_owned());
        item = item[..open].trim().to_owned();
    }
    notes.extend(comment.map(str::to_owned));
    notes.retain(|note| !note.is_empty());
    ingredient.quantity = Some(read.quantity);
    ingredient.quantity_max = read.max;
    ingredient.unit = read.unit;
    ingredient.item = (!item.is_empty()).then_some(item);
    ingredient.note = (!notes.is_empty()).then(|| notes.join("; "));
    in_cloves(ingredient)
}

/// "3 large garlic cloves" and "2 medium cloves garlic" are cloves of garlic. Without this they
/// would be 3 of a food called "large garlic clove", which nobody has.
fn in_cloves(mut ingredient: Ingredient) -> Ingredient {
    let Some(item) = ingredient.item.as_deref() else {
        return ingredient;
    };
    let mut garlic = None;
    let mut cloves = false;
    for word in item.split(' ') {
        match word.to_lowercase().as_str() {
            "garlic" => garlic = Some(word.to_owned()),
            "clove" | "cloves" => cloves = true,
            "small" | "medium" | "large" | "big" | "fat" => {}
            _ => return ingredient,
        }
    }
    let unit = ingredient.unit.as_deref();
    // "5 chopped cloves" of "Garlic", as TheMealDB splits it.
    let cloves = cloves
        || ingredient.note.as_deref().is_some_and(|note| {
            unit.is_none() && note.to_lowercase().split(' ').any(|word| word == "cloves")
        });
    if cloves && garlic.is_some() && unit.is_none_or(|unit| unit == "clove") {
        ingredient.item = garlic;
        ingredient.unit = ingredient.quantity.map(|_| "clove".to_owned());
    }
    ingredient
}

fn vulgar(c: char) -> Option<f64> {
    Some(match c {
        '½' => 0.5,
        '⅓' => 1.0 / 3.0,
        '⅔' => 2.0 / 3.0,
        '¼' => 0.25,
        '¾' => 0.75,
        '⅕' => 0.2,
        '⅖' => 0.4,
        '⅗' => 0.6,
        '⅘' => 0.8,
        '⅙' => 1.0 / 6.0,
        '⅚' => 5.0 / 6.0,
        '⅛' => 0.125,
        '⅜' => 0.375,
        '⅝' => 0.625,
        '⅞' => 0.875,
        _ => return None,
    })
}

fn digits(s: &str) -> (&str, &str) {
    let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    s.split_at(end)
}

/// A fraction on its own: `½` or `1/2` (with `⁄` too).
fn fraction(s: &str) -> Option<(f64, &str)> {
    if let Some(c) = s.chars().next()
        && let Some(value) = vulgar(c)
    {
        return Some((value, &s[c.len_utf8()..]));
    }
    let (top, rest) = digits(s);
    let rest = rest.strip_prefix(['/', '⁄'])?;
    let (bottom, rest) = digits(rest);
    let (top, bottom): (f64, f64) = (top.parse().ok()?, bottom.parse().ok()?);
    (bottom > 0.0).then_some((top / bottom, rest))
}

/// A leading amount, without a range.
fn amount(s: &str) -> Option<(f64, &str)> {
    if let Some((value, rest)) = fraction(s) {
        return Some((value, rest));
    }
    let (whole, rest) = digits(s);
    if whole.is_empty() {
        return None;
    }
    let mut value: f64 = whole.parse().ok()?;
    // Decimals: "1.5" and "1,5"; "1,000" is a thousands separator.
    for mark in ['.', ','] {
        if let Some(after) = rest.strip_prefix(mark) {
            let (decimals, after_decimals) = digits(after);
            let joined = match (mark, decimals.len()) {
                (_, 0) => continue,
                (',', 3) => format!("{whole}{decimals}"),
                (',', 4..) => continue,
                _ => format!("{whole}.{decimals}"),
            };
            return Some((joined.parse().ok()?, after_decimals));
        }
    }
    // Mixed numbers: "1½", "1 ½", "1 1/2".
    let spaced = rest.strip_prefix(' ').unwrap_or(rest);
    if let Some((part, after)) = fraction(spaced).filter(|(part, _)| *part < 1.0) {
        value += part;
        return Some((value, after));
    }
    Some((value, rest))
}

fn range_separator(s: &str) -> Option<(char, &str)> {
    let mut chars = s.chars();
    match chars.next()? {
        c @ ('-' | '–' | '—') => Some((c, chars.as_str())),
        _ => starts_with_word(s, "to ").map(|after| ('t', after)),
    }
}

fn parenthetical(s: &str) -> Option<(&str, &str)> {
    let inside = s.strip_prefix('(')?;
    let close = inside.find(')')?;
    Some((inside[..close].trim(), inside[close + 1..].trim_start()))
}

/// The unit a word names, when it names one exactly.
fn known_unit(word: &str) -> Option<String> {
    let word = word.trim_end_matches('.');
    match word.to_lowercase().as_str() {
        "clove" | "cloves" => return Some("clove".to_owned()),
        "can" | "cans" => return Some("can".to_owned()),
        "pinch" | "pinches" => return Some("pinch".to_owned()),
        "tblsp" | "tblsps" => return Some("tbsp".to_owned()),
        _ => {}
    }
    canonical_unit(word).filter(|unit| base_factor(unit).is_some())
}

fn word_end(s: &str) -> usize {
    s.find(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '(' | ')' | '/'))
        .unwrap_or(s.len())
}

/// A unit at the start of `s` ("tbsp", "Tbsp.", "fl oz", "g" in "200g"), and what follows.
fn unit_prefix(s: &str) -> Option<(String, &str)> {
    let first = word_end(s);
    if first == 0 {
        return None;
    }
    let after_first = &s[first..];
    if let Some(gap) = after_first.strip_prefix(' ') {
        let second = word_end(gap);
        if second > 0 {
            let two = &s[..first + 1 + second];
            if let Some(unit) = known_unit(two).filter(|unit| unit.contains(' ')) {
                return Some((unit, s[two.len()..].trim_start()));
            }
        }
    }
    known_unit(&s[..first]).map(|unit| (unit, after_first.trim_start()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn parts_of_a_food_are_counted_in_that_part() {
        for (item, expected) in [
            ("slices bread", Some(("slice", "bread"))),
            (
                "thick slices of sourdough bread",
                Some(("slice", "sourdough bread")),
            ),
            ("large celery stalks", Some(("stalk", "celery"))),
            ("head cabbage", Some(("head", "cabbage"))),
            ("leaves lettuce", Some(("leaf", "lettuce"))),
            ("bay leaves", None),
            ("slices", None),
            ("onion", None),
        ] {
            let found = super::part(item);
            let found = found.as_ref().map(|(unit, food)| (&**unit, &**food));
            assert_eq!(found, expected, "{item}");
        }
    }

    use super::*;

    fn q(value: f64) -> Option<Quantity> {
        Quantity::from_f64(value)
    }

    type Parts = (
        Option<Quantity>,
        Option<Quantity>,
        Option<String>,
        Option<String>,
        Option<String>,
    );

    fn parts(line: &str) -> Parts {
        let parsed = parse(line);
        assert_eq!(
            parsed.line,
            line.split_whitespace().collect::<Vec<_>>().join(" ")
        );
        (
            parsed.quantity,
            parsed.quantity_max,
            parsed.unit,
            parsed.item,
            parsed.note,
        )
    }

    fn s(value: &str) -> Option<String> {
        Some(value.to_owned())
    }

    #[test]
    fn garlic_cloves_are_cloves_of_garlic() {
        let read = |parsed: Ingredient| (parsed.quantity, parsed.unit, parsed.item);
        let garlic = |n: f64, item: &str| (q(n), s("clove"), s(item));
        for (line, n) in [
            ("3 garlic cloves, minced", 3.0),
            ("4 large garlic cloves", 4.0),
            ("2 medium cloves garlic", 2.0),
            ("1 garlic clove", 1.0),
        ] {
            assert_eq!(read(parse(line)), garlic(n, "garlic"), "{line}");
        }
        assert_eq!(
            read(parse_parts("8", "Garlic Clove")),
            garlic(8.0, "Garlic")
        );
        assert_eq!(
            read(parse_parts("2 cloves", "Garlic Clove")),
            garlic(2.0, "Garlic")
        );
        assert_eq!(
            read(parse_parts("5 chopped cloves", "Garlic")),
            garlic(5.0, "Garlic")
        );
        // The spice, and garlic measured another way.
        assert_eq!(read(parse("4 cloves")).1, s("clove"));
        assert_eq!(
            read(parse_parts("4", "Cloves")),
            (q(4.0), None, s("Cloves"))
        );
        assert_eq!(
            read(parse_parts("1 tsp", "Garlic")),
            (q(1.0), s("tsp"), s("Garlic"))
        );
        assert_eq!(read(parse("1 head garlic")).1, None);
        assert_eq!(
            read(parse("2 garlic clove skins")).2,
            s("garlic clove skins")
        );
    }

    #[test]
    fn what_there_is_as_typed() {
        for (line, name, quantity, unit) in [
            ("2 cans black beans", "black beans", q(2.0), s("can")),
            ("whole milk 2 cartons", "whole milk", q(2.0), s("carton")),
            ("3 bags of rice", "rice", q(3.0), s("bag")),
            ("1 loaf", "loaf", q(1.0), None),
            ("12 eggs", "eggs", q(12.0), None),
            ("eggs 12", "eggs", q(12.0), None),
            ("oat milk 1.5 l", "oat milk", q(1.5), s("l")),
            ("500g rice", "rice", q(500.0), s("g")),
            (
                "1/2 lb chicken thighs, boneless",
                "chicken thighs",
                q(0.5),
                s("lb"),
            ),
            ("Garlic", "Garlic", None, None),
            ("2% milk", "2% milk", None, None),
            ("7up", "7up", None, None),
            ("", "", None, None),
        ] {
            let read = stock(line);
            assert_eq!(
                (read.name.as_str(), read.quantity, read.unit),
                (name, quantity, unit),
                "{line}"
            );
        }
    }

    #[test]
    fn amounts_units_items_and_notes() {
        assert_eq!(
            parts("2 cups flour"),
            (q(2.0), None, s("cup"), s("flour"), None)
        );
        assert_eq!(
            parts("1 1/2 Tbsp. olive oil, divided"),
            (q(1.5), None, s("tbsp"), s("olive oil"), s("divided"))
        );
        assert_eq!(
            parts("½ tsp salt"),
            (q(0.5), None, s("tsp"), s("salt"), None)
        );
        assert_eq!(
            parts("1½ cups water"),
            (q(1.5), None, s("cup"), s("water"), None)
        );
        assert_eq!(
            parts("1 ½ cups water"),
            (q(1.5), None, s("cup"), s("water"), None)
        );
        assert_eq!(
            parts("¾ cup of milk"),
            (q(0.75), None, s("cup"), s("milk"), None)
        );
        assert_eq!(
            parts("200g plain flour"),
            (q(200.0), None, s("g"), s("plain flour"), None)
        );
        assert_eq!(
            parts("1.5 kg potatoes"),
            (q(1.5), None, s("kg"), s("potatoes"), None)
        );
        assert_eq!(
            parts("0,5 l stock"),
            (q(0.5), None, s("l"), s("stock"), None)
        );
        assert_eq!(
            parts("1/3 cup sugar"),
            (q(1.0 / 3.0), None, s("cup"), s("sugar"), None)
        );
        assert_eq!(
            parts("8 oz cream cheese"),
            (q(8.0), None, s("oz"), s("cream cheese"), None)
        );
        assert_eq!(
            parts("1 lb ground beef"),
            (q(1.0), None, s("lb"), s("ground beef"), None)
        );
        assert_eq!(
            parts("250 ml milk"),
            (q(250.0), None, s("ml"), s("milk"), None)
        );
        assert_eq!(
            parts("4 fl oz cream"),
            (q(4.0), None, s("fl oz"), s("cream"), None)
        );
        assert_eq!(
            parts("3 cloves garlic, minced"),
            (q(3.0), None, s("clove"), s("garlic"), s("minced"))
        );
        assert_eq!(
            parts("1 pinch salt"),
            (q(1.0), None, s("pinch"), s("salt"), None)
        );
        assert_eq!(
            parts("2 (15 oz) cans black beans, drained and rinsed"),
            (
                q(2.0),
                None,
                s("can"),
                s("black beans"),
                s("15 oz; drained and rinsed")
            )
        );
        assert_eq!(
            parts("200 g (7 oz) dark chocolate"),
            (q(200.0), None, s("g"), s("dark chocolate"), s("7 oz"))
        );
        assert_eq!(
            parts("200 g / 7 oz dark chocolate"),
            (q(200.0), None, s("g"), s("dark chocolate"), s("7 oz"))
        );
        assert_eq!(
            parts("1 cup walnuts (optional)"),
            (q(1.0), None, s("cup"), s("walnuts"), s("optional"))
        );
        assert_eq!(
            parts("2 lb bone-in, skin-on chicken thighs, patted dry"),
            (
                q(2.0),
                None,
                s("lb"),
                s("bone-in, skin-on chicken thighs"),
                s("patted dry")
            )
        );
        assert_eq!(
            parts("4 bone-in, skin-on chicken thighs"),
            (
                q(4.0),
                None,
                None,
                s("bone-in, skin-on chicken thighs"),
                None
            )
        );
        assert_eq!(parts("2 tbsp"), (q(2.0), None, s("tbsp"), None, None));
    }

    #[test]
    fn ranges() {
        assert_eq!(
            parts("2-3 tbsp lemon juice"),
            (q(2.0), q(3.0), s("tbsp"), s("lemon juice"), None)
        );
        assert_eq!(
            parts("2 – 3 cups stock"),
            (q(2.0), q(3.0), s("cup"), s("stock"), None)
        );
        assert_eq!(
            parts("1 to 2 tsp chili flakes"),
            (q(1.0), q(2.0), s("tsp"), s("chili flakes"), None)
        );
        assert_eq!(
            parts("½-¾ cup water"),
            (q(0.5), q(0.75), s("cup"), s("water"), None)
        );
        assert_eq!(
            parts("1-1/2 cups rice"),
            (q(1.5), None, s("cup"), s("rice"), None),
            "a hyphenated mixed number, not a range"
        );
    }

    #[test]
    fn unknown_units_stay_in_the_item_and_lines_without_amounts_stay_whole() {
        assert_eq!(
            parts("2 large eggs"),
            (q(2.0), None, None, s("large eggs"), None)
        );
        assert_eq!(
            parts("3 sprigs thyme"),
            (q(3.0), None, None, s("sprigs thyme"), None)
        );
        // "T" and "c" are ambiguous abbreviations; they are not read as units.
        assert_eq!(
            parts("1 T butter"),
            (q(1.0), None, None, s("T butter"), None)
        );
        for whole in [
            "Salt and pepper, to taste",
            "A pinch of salt",
            "Juice of one lemon",
            "Fresh basil",
            "",
        ] {
            assert_eq!(parts(whole), (None, None, None, None, None), "{whole}");
        }
        assert_eq!(parse("  2   cups \t flour ").line, "2 cups flour");
        assert_eq!(parts("1000000 g sugar"), (None, None, None, None, None));
    }

    #[test]
    fn split_parts_and_usage_classification() {
        let beef = parse_parts("1kg", "Beef");
        assert_eq!(beef.quantity, q(1.0));
        assert_eq!(beef.unit.as_deref(), Some("kg"));
        assert_eq!(beef.item.as_deref(), Some("Beef"));

        let sauce = parse_parts("5 tblsp", "Soy Sauce");
        assert_eq!(sauce.quantity, q(5.0));
        assert_eq!(sauce.unit.as_deref(), Some("tbsp"));
        assert_eq!(sauce.item.as_deref(), Some("Soy Sauce"));

        let taste = parse_parts("To taste", "Salt");
        assert_eq!(taste.quantity, None);
        assert_eq!(
            IngredientUsage::infer(&taste.line, taste.note.as_deref()),
            IngredientUsage::ToTaste
        );
        assert_eq!(
            IngredientUsage::infer("Oil, for frying", Some("for frying")),
            IngredientUsage::Needed
        );
        assert_eq!(
            IngredientUsage::infer("Fresh parsley, for garnish", None),
            IngredientUsage::Garnish
        );
        assert_eq!(
            IngredientUsage::infer("1 cup walnuts (optional)", Some("optional")),
            IngredientUsage::Optional
        );
    }
}
