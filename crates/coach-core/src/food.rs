//! Packaged food products as the coach stores them, whichever database they came from.
//! Every nutrient is optional: a value the source didn't report stays `None` and is never
//! filled with zero or an estimate. A product holds values from exactly one source, named in
//! `source`, so each number's origin is known.

use serde::{Deserialize, Serialize};

use crate::units::{base_factor, canonical_unit};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    Usda,
    OpenFoodFacts,
    User,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Usda => "usda",
            Self::OpenFoodFacts => "openFoodFacts",
            Self::User => "user",
        }
    }
}

/// A package or serving size. `amount` and `unit` are set only when the size parses as one
/// number and a known mass or volume unit; `text` keeps what the source printed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Measure {
    #[serde(default)]
    pub amount: Option<f64>,
    #[serde(default)]
    pub unit: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
}

impl Measure {
    /// Reads printed sizes such as `400 g`, `1,5 kg`, `12 fl oz` or `64 oz/2 Quart/1.89 L`
    /// (first readable part wins). Multipacks like `2 x 125 g` stay text only.
    pub fn from_text(text: &str) -> Option<Self> {
        let text = clean_text(text, 120)?;
        let parsed = std::iter::once(text.as_str())
            .chain(text.split(['/', '(', ')', ';', '|']))
            .find_map(amount_and_unit);
        Some(Self {
            amount: parsed.as_ref().map(|(amount, _)| *amount),
            unit: parsed.map(|(_, unit)| unit),
            text: Some(text),
        })
    }

    /// A size reported as a number plus unit. Falls back to `text` when the unit isn't a
    /// known mass or volume unit or the amount isn't positive.
    pub fn exact(amount: Option<f64>, unit: Option<&str>, text: Option<&str>) -> Option<Self> {
        let text = text.and_then(|text| clean_text(text, 120));
        let unit = unit
            .and_then(canonical_unit)
            .filter(|unit| base_factor(unit).is_some());
        match (amount.filter(|a| a.is_finite() && *a > 0.0), unit) {
            (Some(amount), Some(unit)) => Some(Self {
                amount: Some(amount),
                unit: Some(unit),
                text,
            }),
            _ => text.as_deref().and_then(Self::from_text),
        }
    }
}

fn clean_text(text: &str, max: usize) -> Option<String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty() && text.chars().count() <= max && !text.chars().any(char::is_control))
        .then_some(text)
}

fn amount_and_unit(part: &str) -> Option<(f64, String)> {
    let part = part.trim();
    let split = part
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
        .unwrap_or(part.len());
    let (number, unit) = part.split_at(split);
    let amount: f64 = number.replace(',', ".").parse().ok()?;
    // EU packs often end with the estimated-quantity mark: "400 g ℮".
    let unit = canonical_unit(unit.trim().trim_end_matches('℮'))?;
    (amount.is_finite() && amount > 0.0 && base_factor(&unit).is_some()).then_some((amount, unit))
}

/// Nutrients for one basis (per 100 g/ml or per serving). Sodium is in milligrams.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Nutrients {
    #[serde(default)]
    pub kcal: Option<f64>,
    #[serde(default)]
    pub protein_g: Option<f64>,
    #[serde(default)]
    pub carbs_g: Option<f64>,
    #[serde(default)]
    pub fat_g: Option<f64>,
    #[serde(default)]
    pub fiber_g: Option<f64>,
    #[serde(default)]
    pub sugar_g: Option<f64>,
    #[serde(default)]
    pub sodium_mg: Option<f64>,
    #[serde(default)]
    pub saturated_fat_g: Option<f64>,
}

impl Nutrients {
    fn values(&self) -> [Option<f64>; 8] {
        [
            self.kcal,
            self.protein_g,
            self.carbs_g,
            self.fat_g,
            self.fiber_g,
            self.sugar_g,
            self.sodium_mg,
            self.saturated_fat_g,
        ]
    }

    pub fn is_empty(&self) -> bool {
        self.values().iter().all(Option::is_none)
    }

    /// Every reported value is a finite number of zero or more.
    pub fn is_valid(&self) -> bool {
        self.values()
            .iter()
            .flatten()
            .all(|value| value.is_finite() && *value >= 0.0)
    }

    /// `None` when nothing was reported, so an empty block isn't mistaken for data.
    pub fn reported(self) -> Option<Self> {
        (!self.is_empty()).then_some(self)
    }
}

/// A product as normalised from one source, without storage identity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductData {
    /// GTIN-14, when the product has a barcode.
    pub gtin: Option<String>,
    pub name: Option<String>,
    pub brand: Option<String>,
    pub package_size: Option<Measure>,
    pub serving_size: Option<Measure>,
    pub per_100: Option<Nutrients>,
    /// `g` or `ml`: what the per-100 values are measured against.
    pub per_100_unit: Option<String>,
    pub per_serving: Option<Nutrients>,
    pub source: Source,
    /// The source's own id (FDC id or Open Food Facts code).
    pub source_id: Option<String>,
    pub source_url: Option<String>,
    pub license: Option<String>,
    pub license_url: Option<String>,
    pub attribution: Option<String>,
}

impl ProductData {
    /// True when the source returned nothing a person could use: no name, brand, size or
    /// nutrients. Such stubs are treated as not found so the owner can enter the product.
    pub fn is_stub(&self) -> bool {
        self.name.is_none()
            && self.brand.is_none()
            && self.package_size.is_none()
            && self.per_100.is_none()
            && self.per_serving.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(text: &str) -> (Option<f64>, Option<String>) {
        let measure = Measure::from_text(text).unwrap();
        assert_eq!(measure.text.as_deref(), Some(text.trim()));
        (measure.amount, measure.unit)
    }

    #[test]
    fn printed_sizes_parse_only_when_unambiguous() {
        assert_eq!(parsed("400 g"), (Some(400.0), Some("g".into())));
        assert_eq!(parsed("400g"), (Some(400.0), Some("g".into())));
        assert_eq!(parsed("1,5 kg"), (Some(1.5), Some("kg".into())));
        assert_eq!(parsed("12 FL OZ"), (Some(12.0), Some("fl oz".into())));
        assert_eq!(
            parsed("64 oz/2 Quart/1.89 L"),
            (Some(64.0), Some("oz".into()))
        );
        assert_eq!(parsed("2 biscuits (25 g)"), (Some(25.0), Some("g".into())));
        assert_eq!(parsed("2 x 125 g"), (None, None));
        assert_eq!(parsed("1 bunch"), (None, None));
        assert_eq!(Measure::from_text("   "), None);
    }

    #[test]
    fn exact_sizes_fall_back_to_text() {
        let exact = Measure::exact(Some(500.0), Some("ML"), Some("0.5 L")).unwrap();
        assert_eq!(
            (exact.amount, exact.unit.as_deref()),
            (Some(500.0), Some("ml"))
        );
        let fallback = Measure::exact(Some(500.0), Some("portion"), Some("1 l")).unwrap();
        assert_eq!(
            (fallback.amount, fallback.unit.as_deref()),
            (Some(1.0), Some("l"))
        );
        assert_eq!(Measure::exact(None, None, None), None);
    }

    #[test]
    fn empty_nutrients_are_not_reported() {
        assert_eq!(Nutrients::default().reported(), None);
        let zero_fat = Nutrients {
            fat_g: Some(0.0),
            ..Nutrients::default()
        };
        assert_eq!(zero_fat.clone().reported(), Some(zero_fat.clone()));
        assert!(zero_fat.is_valid());
        let negative = Nutrients {
            kcal: Some(-1.0),
            ..Nutrients::default()
        };
        assert!(!negative.is_valid());
    }
}
