//! Units for pantry and package quantities. Only exact, definitional conversions are known:
//! metric and US customary mass, and metric and US customary volume. Mass to volume, counts
//! ("each", "cloves", "can") and anything else unrecognised have no conversion, and callers
//! must not guess one.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dimension {
    Mass,
    Volume,
}

/// Lower-cases, trims and maps common spellings to one short form. Returns `None` when the
/// text is empty, longer than 24 characters or contains control characters.
pub fn canonical_unit(text: &str) -> Option<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let joined = words.join(" ").to_lowercase();
    let unit = joined.trim_end_matches('.');
    if unit.is_empty() || unit.chars().count() > 24 || unit.chars().any(char::is_control) {
        return None;
    }
    let known = match unit {
        "g" | "gr" | "grm" | "gram" | "grams" | "gramme" | "grammes" => "g",
        "kg" | "kgs" | "kilogram" | "kilograms" => "kg",
        "mg" | "milligram" | "milligrams" => "mg",
        "oz" | "ounce" | "ounces" | "net wt oz" => "oz",
        "lb" | "lbs" | "pound" | "pounds" => "lb",
        "ml" | "mlt" | "milliliter" | "milliliters" | "millilitre" | "millilitres" => "ml",
        "cl" | "centiliter" | "centiliters" | "centilitre" | "centilitres" => "cl",
        "dl" | "deciliter" | "deciliters" | "decilitre" | "decilitres" => "dl",
        "l" | "ltr" | "liter" | "liters" | "litre" | "litres" => "l",
        "tsp" | "tsps" | "teaspoon" | "teaspoons" => "tsp",
        "tbsp" | "tbs" | "tbsps" | "tbls" | "tblsp" | "tblsps" | "tablespoon" | "tablespoons" => {
            "tbsp"
        }
        "cup" | "cups" => "cup",
        "fl oz" | "fl. oz" | "floz" | "fluid ounce" | "fluid ounces" => "fl oz",
        "clove" | "cloves" => "clove",
        "can" | "cans" => "can",
        "pinch" | "pinches" => "pinch",
        "jar" | "jars" => "jar",
        "tin" | "tins" => "tin",
        "package" | "packages" => "package",
        "packet" | "packets" => "packet",
        "bag" | "bags" => "bag",
        "box" | "boxes" => "box",
        "carton" | "cartons" => "carton",
        "bottle" | "bottles" => "bottle",
        "pack" | "packs" => "pack",
        "tub" | "tubs" => "tub",
        "loaf" | "loaves" => "loaf",
        "slice" | "slices" => "slice",
        "stick" | "sticks" => "stick",
        "bunch" | "bunches" => "bunch",
        "sprig" | "sprigs" => "sprig",
        "head" | "heads" => "head",
        "bulb" | "bulbs" => "bulb",
        "piece" | "pieces" => "piece",
        "stalk" | "stalks" => "stalk",
        "leaf" | "leaves" | "leafs" => "leaf",
        "thigh" | "thighs" => "thigh",
        "dash" | "dashes" => "dash",
        "handful" | "handfuls" => "handful",
        "splash" | "splashes" => "splash",
        "knob" | "knobs" => "knob",
        "drizzle" | "drizzles" => "drizzle",
        other => other,
    };
    Some(known.to_owned())
}

/// Size of one unit in grams (mass) or millilitres (volume). Units must already be canonical.
pub fn base_factor(unit: &str) -> Option<(Dimension, f64)> {
    Some(match unit {
        "mg" => (Dimension::Mass, 0.001),
        "g" => (Dimension::Mass, 1.0),
        "kg" => (Dimension::Mass, 1000.0),
        "oz" => (Dimension::Mass, 28.349_523_125),
        "lb" => (Dimension::Mass, 453.592_37),
        "ml" => (Dimension::Volume, 1.0),
        "cl" => (Dimension::Volume, 10.0),
        "dl" => (Dimension::Volume, 100.0),
        "l" => (Dimension::Volume, 1000.0),
        "tsp" => (Dimension::Volume, 4.928_921_593_75),
        "tbsp" => (Dimension::Volume, 14.786_764_781_25),
        "fl oz" => (Dimension::Volume, 29.573_529_562_5),
        "cup" => (Dimension::Volume, 236.588_236_5),
        _ => return None,
    })
}

/// A non-negative decimal amount kept as whole thousandths so repeated arithmetic stays exact.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Quantity(i64);

impl Quantity {
    pub const ZERO: Self = Self(0);
    pub const ONE: Self = Self(1000);
    const MAX_MILLI: i64 = 1_000_000_000_000;

    pub fn from_milli(milli: i64) -> Option<Self> {
        (0..=Self::MAX_MILLI)
            .contains(&milli)
            .then_some(Self(milli))
    }

    /// Rounds to three decimal places.
    pub fn from_f64(value: f64) -> Option<Self> {
        if !value.is_finite() || value < 0.0 {
            return None;
        }
        let milli = (value * 1000.0).round();
        if milli > Self::MAX_MILLI as f64 {
            return None;
        }
        Self::from_milli(milli as i64)
    }

    pub fn milli(self) -> i64 {
        self.0
    }

    pub fn as_f64(self) -> f64 {
        self.0 as f64 / 1000.0
    }

    pub fn is_zero(self) -> bool {
        self.0 == 0
    }

    pub fn saturating_sub(self, other: Self) -> Self {
        Self((self.0 - other.0).max(0))
    }

    /// Converts between canonical units. `None` when no exact conversion is known.
    pub fn convert(self, from: &str, to: &str) -> Option<Self> {
        if from == to {
            return Some(self);
        }
        let (from_dim, from_factor) = base_factor(from)?;
        let (to_dim, to_factor) = base_factor(to)?;
        if from_dim != to_dim {
            return None;
        }
        Self::from_f64(self.as_f64() * from_factor / to_factor)
    }
}

impl fmt::Display for Quantity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.as_f64())
    }
}

impl Serialize for Quantity {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_f64(self.as_f64())
    }
}

/// Accepts a JSON number or a decimal string such as `"1.5"`.
impl<'de> Deserialize<'de> for Quantity {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Number(f64),
            Text(String),
        }
        let value = match Raw::deserialize(deserializer)? {
            Raw::Number(value) => value,
            Raw::Text(text) => text
                .trim()
                .parse::<f64>()
                .map_err(|_| de::Error::custom("enter a number"))?,
        };
        let amount = Self::from_f64(value)
            .ok_or_else(|| de::Error::custom("enter a number of zero or more"))?;
        // Something can't become nothing by rounding.
        if value > 0.0 && amount.is_zero() {
            return Err(de::Error::custom("enter at least 0.001"));
        }
        Ok(amount)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(value: f64) -> Quantity {
        Quantity::from_f64(value).unwrap()
    }

    #[test]
    fn spellings_map_to_one_unit_and_unknown_units_are_kept() {
        assert_eq!(canonical_unit(" Grams ").as_deref(), Some("g"));
        assert_eq!(canonical_unit("FL  OZ").as_deref(), Some("fl oz"));
        assert_eq!(canonical_unit("Tbsp.").as_deref(), Some("tbsp"));
        assert_eq!(canonical_unit("tbls").as_deref(), Some("tbsp"));
        assert_eq!(canonical_unit("tbsps").as_deref(), Some("tbsp"));
        assert_eq!(canonical_unit("tsps").as_deref(), Some("tsp"));
        assert_eq!(canonical_unit("Cloves").as_deref(), Some("clove"));
        assert_eq!(canonical_unit("Thighs").as_deref(), Some("thigh"));
        assert_eq!(canonical_unit("Cans").as_deref(), Some("can"));
        assert_eq!(canonical_unit("Bunches").as_deref(), Some("bunch"));
        assert_eq!(canonical_unit("Leaves").as_deref(), Some("leaf"));
        assert_eq!(canonical_unit("Rasher").as_deref(), Some("rasher"));
        assert_eq!(canonical_unit("  "), None);
        assert_eq!(canonical_unit("a\u{7}"), None);
    }

    #[test]
    fn only_exact_conversions_within_one_dimension_are_known() {
        assert_eq!(q(1.5).convert("kg", "g"), Some(q(1500.0)));
        assert_eq!(q(1.0).convert("lb", "g"), Some(q(453.592)));
        assert_eq!(q(2.0).convert("tbsp", "ml"), Some(q(29.574)));
        assert_eq!(q(1.0).convert("l", "cup"), Some(q(4.227)));
        assert_eq!(q(3.0).convert("cloves", "cloves"), Some(q(3.0)));
        assert_eq!(
            q(1.0).convert("cup", "g"),
            None,
            "volume to mass needs a density"
        );
        assert_eq!(q(1.0).convert("oz", "fl oz"), None);
        assert_eq!(q(1.0).convert("each", "g"), None);
        assert_eq!(q(1.0).convert("can", "each"), None);
    }

    #[test]
    fn quantities_are_thousandths_and_never_negative() {
        assert_eq!(q(0.1 + 0.2).milli(), 300);
        assert_eq!(q(2.0).saturating_sub(q(3.0)), Quantity::ZERO);
        assert_eq!(Quantity::from_f64(-1.0), None);
        assert_eq!(Quantity::from_f64(f64::NAN), None);
        let parsed: Quantity = serde_json::from_str("\"1.25\"").unwrap();
        assert_eq!(parsed.milli(), 1250);
        assert_eq!(serde_json::to_string(&parsed).unwrap(), "1.25");
        assert!(serde_json::from_str::<Quantity>("\"lots\"").is_err());
        assert!(serde_json::from_str::<Quantity>("0.0004").is_err());
    }
}
