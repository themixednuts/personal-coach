//! Shared recipe domain types and deterministic course/cuisine normalisation.

use serde::{Deserialize, Serialize};

use crate::food::Nutrients;

/// Where a recipe's declared per-serving nutrition came from (never computed by the coach).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeclaredNutritionBasis {
    Page,
    MyPlate,
}

/// Per-serving nutrition declared by an imported web page or USDA MyPlate original page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeclaredNutrition {
    pub basis: DeclaredNutritionBasis,
    pub serving_size: Option<String>,
    pub per_serving: Nutrients,
}

/// Maps a source category string (TheMealDB `strCategory`, USDA MyPlate category, or
/// schema.org `recipeCategory`) to one of the coach's canonical courses.
///
/// TheMealDB's categories map as follows:
///
/// | Category | Course |
/// |---|---|
/// | Beef, Chicken, Goat, Lamb, Pasta, Pork, Seafood, Vegetarian, Vegan | `main` |
/// | Side | `side` |
/// | Starter | `snack` |
/// | Dessert | `dessert` |
/// | Breakfast | `breakfast` |
/// | Miscellaneous | none (unknown) |
///
/// "Miscellaneous" mixes oils, sauces, jams and breads with real mains, so it says nothing
/// about the course; those recipes stay unknown rather than being guessed as mains. The
/// built-in catalog recipes are all `main`.
pub fn map_course(raw: &str) -> Option<&'static str> {
    let key = raw.trim().to_ascii_lowercase();
    if key.is_empty() {
        return None;
    }
    match key.as_str() {
        "main" | "main dish" | "main course" | "entree" | "entrée" | "dinner" | "lunch"
        | "beef" | "chicken" | "goat" | "lamb" | "pasta" | "pork" | "seafood" | "vegetarian"
        | "vegan" => Some("main"),
        "side" | "side dish" | "salad" | "soup" | "bread" => Some("side"),
        "dessert" | "desserts" | "sweet" | "sweets" => Some("dessert"),
        "breakfast" | "brunch" => Some("breakfast"),
        "snack" | "snacks" | "starter" | "appetizer" | "appetizers" => Some("snack"),
        "drink" | "drinks" | "beverage" | "beverages" => Some("drink"),
        "sauce" | "sauces" | "condiment" | "condiments" | "dressing" | "dip" | "other" => {
            Some("other")
        }
        _ => None,
    }
}

/// Maps a source country (`strCountry` in TheMealDB) or free-text `recipeCuisine` to one of
/// the 14 canonical cuisine slugs in `crate::goals::CUISINES`.
///
/// Unmapped strings return `None` (and are kept verbatim in `area` for display/search).
/// `Dominica` is a distinct Caribbean nation from the Dominican Republic and maps to
/// `caribbean`, never `dominican`.
pub fn map_cuisine(raw: &str) -> Option<&'static str> {
    let key = raw
        .trim()
        .to_ascii_lowercase()
        .replace(['-', '_'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if key.is_empty() {
        return None;
    }
    match key.as_str() {
        "dominican" | "dominican republic" => Some("dominican"),
        "mexican" | "mexico" => Some("mexican"),
        "italian" | "italy" => Some("italian"),
        "chinese" | "china" => Some("chinese"),
        "japanese" | "japan" => Some("japanese"),
        "korean" | "south korea" | "north korea" | "korea" => Some("korean"),
        "indian" | "india" => Some("indian"),
        "thai" | "thailand" => Some("thai"),
        "vietnamese" | "vietnam" => Some("vietnamese"),
        "mediterranean" | "greece" | "greek" | "cyprus" | "cypriot" | "malta" | "maltese"
        | "croatia" | "croatian" | "spain" | "spanish" | "albania" | "albanian" | "morocco"
        | "moroccan" | "algeria" | "algerian" | "tunisia" | "tunisian" | "libya" | "libyan" => {
            Some("mediterranean")
        }
        "middle eastern"
        | "middleeastern"
        | "egypt"
        | "egyptian"
        | "iran"
        | "iranian"
        | "persian"
        | "iraq"
        | "iraqi"
        | "israel"
        | "israeli"
        | "jordan"
        | "jordanian"
        | "lebanon"
        | "lebanese"
        | "palestine"
        | "palestinian"
        | "saudi arabia"
        | "saudi"
        | "syria"
        | "syrian"
        | "turkey"
        | "turkish"
        | "united arab emirates"
        | "emirati"
        | "yemen"
        | "yemeni"
        | "kuwait"
        | "kuwaiti"
        | "oman"
        | "omani"
        | "qatar"
        | "qatari"
        | "bahrain"
        | "bahraini" => Some("middleEastern"),
        "american" | "united states" | "usa" | "us" => Some("american"),
        "french" | "france" => Some("french"),
        "caribbean"
        | "dominica"
        | "jamaica"
        | "jamaican"
        | "cuba"
        | "cuban"
        | "barbados"
        | "barbadian"
        | "cayman islands"
        | "aruba"
        | "antigua and barbuda"
        | "bahamas"
        | "bahamian"
        | "trinidad and tobago"
        | "trinidadian"
        | "haiti"
        | "haitian"
        | "puerto rico"
        | "puerto rican"
        | "grenada"
        | "saint lucia" => Some("caribbean"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goals::CUISINES;

    #[test]
    fn cuisine_mapping_respects_dominica_vs_dominican_republic_and_valid_slugs() {
        assert_eq!(map_cuisine("Dominican Republic"), Some("dominican"));
        assert_eq!(map_cuisine("Dominican"), Some("dominican"));
        assert_eq!(
            map_cuisine("Dominica"),
            Some("caribbean"),
            "Dominica is not the Dominican Republic"
        );
        assert_eq!(map_cuisine("Mediterranean"), Some("mediterranean"));
        assert_eq!(map_cuisine("Middle Eastern"), Some("middleEastern"));
        assert_eq!(map_cuisine("middleEastern"), Some("middleEastern"));
        assert_eq!(map_cuisine("Poland"), None);
        assert_eq!(map_cuisine("Cajun"), None);

        for sample in [
            "Dominican Republic",
            "Mexico",
            "Italy",
            "China",
            "Japan",
            "South Korea",
            "India",
            "Thailand",
            "Vietnam",
            "Greece",
            "Lebanon",
            "United States",
            "France",
            "Jamaica",
        ] {
            let slug = map_cuisine(sample).unwrap();
            assert!(CUISINES.contains(&slug), "{slug} not in CUISINES");
        }
    }

    #[test]
    fn course_mapping_covers_library_and_schema_org_categories() {
        assert_eq!(map_course("Chicken"), Some("main"));
        assert_eq!(map_course("Main dish"), Some("main"));
        assert_eq!(map_course("Soup"), Some("side"));
        assert_eq!(map_course("Starter"), Some("snack"));
        assert_eq!(map_course("Dessert"), Some("dessert"));
        assert_eq!(map_course("Breakfast"), Some("breakfast"));
        assert_eq!(map_course("Beverage"), Some("drink"));
        assert_eq!(map_course("Sauce"), Some("other"));
        assert_eq!(map_course("Weeknight"), None);
        assert_eq!(
            map_course("Miscellaneous"),
            None,
            "TheMealDB's Miscellaneous holds oils, sauces and jams as well as mains"
        );
        assert_eq!(map_course("Side"), Some("side"));
        assert_eq!(map_course("Vegan"), Some("main"));
    }
}
