use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::goals::Goal;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FoodInput {
    pub request_id: Uuid,
    pub name: String,
    pub portion: String,
    pub source: FoodSource,
    pub calories: String,
    pub protein_g: String,
    pub carbs_g: String,
    pub fat_g: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FoodSource {
    PackageLabel,
    FoodDatabase,
    Estimate,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoodEntry {
    pub name: String,
    pub portion: String,
    pub source: FoodSource,
    pub calories: Option<u16>,
    pub protein_g: Option<u16>,
    pub carbs_g: Option<u16>,
    pub fat_g: Option<u16>,
}

/// What a removal took out of the diary; sent back unchanged, it puts the entry where it was.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovedFood {
    pub position: i64,
    pub entry: FoodEntry,
    /// When it was logged, and in which time zone, when that is known.
    #[serde(default)]
    pub logged_at: Option<String>,
    #[serde(default)]
    pub zone: Option<String>,
}

impl FoodEntry {
    pub fn checked(self) -> Result<Self, &'static str> {
        Ok(Self {
            name: required_text(
                &self.name,
                "Enter a food or meal name, up to 120 characters.",
            )?,
            portion: required_text(
                &self.portion,
                "Enter the portion you ate, up to 120 characters.",
            )?,
            ..self
        })
    }
}

impl FoodInput {
    pub fn entry(self) -> Result<FoodEntry, &'static str> {
        Ok(FoodEntry {
            name: required_text(
                &self.name,
                "Enter a food or meal name, up to 120 characters.",
            )?,
            portion: required_text(
                &self.portion,
                "Enter the portion you ate, up to 120 characters.",
            )?,
            source: self.source,
            calories: amount(
                &self.calories,
                "Enter whole calories for this portion, or leave them blank.",
            )?,
            protein_g: amount(
                &self.protein_g,
                "Enter whole grams of protein, or leave them blank.",
            )?,
            carbs_g: amount(
                &self.carbs_g,
                "Enter whole grams of carbs, or leave them blank.",
            )?,
            fat_g: amount(
                &self.fat_g,
                "Enter whole grams of fat, or leave them blank.",
            )?,
        })
    }
}

fn required_text(value: &str, message: &'static str) -> Result<String, &'static str> {
    let value = value.trim();
    if value.is_empty() || value.encode_utf16().count() > 120 {
        return Err(message);
    }
    Ok(value.to_owned())
}

fn amount(value: &str, message: &'static str) -> Result<Option<u16>, &'static str> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    value.parse().map(Some).map_err(|_| message)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Nutrient {
    pub label: &'static str,
    pub unit: &'static str,
    pub target: Option<u32>,
    pub known: Option<u64>,
    pub missing: usize,
    pub remaining: Option<u64>,
}

pub fn totals(entries: &[FoodEntry], goal: &Goal) -> [Nutrient; 4] {
    [
        summarize(
            "Calories",
            "kcal",
            goal.calories.map(u32::from),
            entries.iter().map(|entry| entry.calories),
        ),
        summarize(
            "Protein",
            "g",
            goal.protein_g.map(u32::from),
            entries.iter().map(|entry| entry.protein_g),
        ),
        summarize(
            "Carbohydrates",
            "g",
            goal.carbs_g().and_then(|value| u32::try_from(value).ok()),
            entries.iter().map(|entry| entry.carbs_g),
        ),
        summarize(
            "Fat",
            "g",
            goal.fat_g.map(u32::from),
            entries.iter().map(|entry| entry.fat_g),
        ),
    ]
}

fn summarize(
    label: &'static str,
    unit: &'static str,
    target: Option<u32>,
    values: impl Iterator<Item = Option<u16>>,
) -> Nutrient {
    let (known, reported, missing) =
        values.fold((0, 0, 0), |(sum, reported, missing), value| match value {
            Some(value) => (sum + u64::from(value), reported + 1, missing),
            None => (sum, reported, missing + 1),
        });
    let remaining = target
        .filter(|_| missing == 0)
        .map(|target| u64::from(target).saturating_sub(known));
    Nutrient {
        label,
        unit,
        target,
        known: (reported > 0 || missing == 0).then_some(known),
        missing,
        remaining,
    }
}

#[cfg(test)]
mod tests {
    use super::summarize;

    #[test]
    fn missing_nutrients_never_count_as_zero_or_report_a_remaining_target() {
        let partial = summarize("Protein", "g", Some(140), [Some(17), None].into_iter());
        assert_eq!(partial.known, Some(17));
        assert_eq!(partial.missing, 1);
        assert_eq!(partial.remaining, None);

        let unknown = summarize("Fat", "g", Some(60), [None].into_iter());
        assert_eq!(unknown.known, None);
        assert_eq!(unknown.remaining, None);

        let zero = summarize("Fat", "g", Some(60), [Some(0)].into_iter());
        assert_eq!(zero.known, Some(0));
        assert_eq!(zero.remaining, Some(60));
    }
}
