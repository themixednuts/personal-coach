//! Foods recipes use, by one name each, from `foods.txt`: the US name, the other names of the very
//! same food ("courgette"), foods that are close enough to weigh and count like it ("pecorino" like
//! parmesan) but are bought as themselves, what kind of food it is, the USDA foods it stands
//! between, and how much one of it weighs. Two names are never made one food for the shop unless the
//! table says they are the same.

use std::{collections::HashMap, sync::LazyLock};

use crate::{
    kitchen::COUNT_UNIT,
    recipe_identity::ingredient_name_key,
    suggest::{MainFood, any_cut, folded_key, match_key},
    units::{Dimension, base_factor},
};

/// Two bounds a value lies between.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Span {
    pub low: f64,
    pub high: f64,
}

impl Span {
    pub const fn new(low: f64, high: f64) -> Self {
        Self { low, high }
    }

    pub const fn exact(value: f64) -> Self {
        Self::new(value, value)
    }

    pub fn middle(self) -> f64 {
        f64::midpoint(self.low, self.high)
    }

    pub fn times(self, other: Self) -> Self {
        Self::new(self.low * other.low, self.high * other.high)
    }

    pub fn by(self, factor: f64) -> Self {
        self.times(Self::exact(factor))
    }

    /// The smallest span both are in.
    pub fn around(self, other: Self) -> Self {
        Self::new(self.low.min(other.low), self.high.max(other.high))
    }

    fn read(text: &str) -> Option<Self> {
        let (low, high) = text.split_once('-')?;
        Some(Self::new(low.parse().ok()?, high.parse().ok()?))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Vegetable,
    Fruit,
    Herb,
    Spice,
    Salt,
    Beef,
    Lamb,
    Pork,
    Chicken,
    /// Turkey, duck.
    Bird,
    /// Nobody said of what.
    Meat,
    Fish,
    Shellfish,
    Egg,
    Tofu,
    Bean,
    Fat,
    Oil,
    Dairy,
    Drink,
    Grain,
    Baking,
    Sugar,
    Sauce,
    Vinegar,
    Stock,
    Alcohol,
    Water,
    Nut,
}

impl Kind {
    fn read(word: &str) -> Option<Self> {
        Some(match word {
            "veg" => Self::Vegetable,
            "fruit" => Self::Fruit,
            "herb" => Self::Herb,
            "spice" => Self::Spice,
            "salt" => Self::Salt,
            "beef" => Self::Beef,
            "lamb" => Self::Lamb,
            "pork" => Self::Pork,
            "chicken" => Self::Chicken,
            "turkey" => Self::Bird,
            "meat" => Self::Meat,
            "fish" => Self::Fish,
            "shellfish" => Self::Shellfish,
            "egg" => Self::Egg,
            "tofu" => Self::Tofu,
            "bean" => Self::Bean,
            "fat" => Self::Fat,
            "oil" => Self::Oil,
            "dairy" => Self::Dairy,
            "drink" => Self::Drink,
            "grain" => Self::Grain,
            "baking" => Self::Baking,
            "sugar" => Self::Sugar,
            "sauce" => Self::Sauce,
            "vinegar" => Self::Vinegar,
            "stock" => Self::Stock,
            "alcohol" => Self::Alcohol,
            "water" => Self::Water,
            "nut" => Self::Nut,
            _ => return None,
        })
    }

    pub fn main_food(self) -> Option<MainFood> {
        Some(match self {
            Self::Beef => MainFood::Beef,
            Self::Lamb => MainFood::Lamb,
            Self::Pork => MainFood::Pork,
            Self::Chicken => MainFood::Chicken,
            Self::Bird => MainFood::Turkey,
            Self::Fish => MainFood::Fish,
            Self::Shellfish => MainFood::Seafood,
            Self::Egg => MainFood::Eggs,
            Self::Tofu => MainFood::Tofu,
            Self::Bean => MainFood::Beans,
            _ => return None,
        })
    }

    /// Keeps for months, so what is left of it isn't in the way.
    pub fn keeps(self) -> bool {
        !matches!(
            self,
            Self::Vegetable
                | Self::Fruit
                | Self::Herb
                | Self::Beef
                | Self::Lamb
                | Self::Pork
                | Self::Chicken
                | Self::Bird
                | Self::Meat
                | Self::Fish
                | Self::Shellfish
                | Self::Tofu
                | Self::Dairy
        )
    }
}

#[derive(Debug)]
pub struct Known {
    /// What a US store calls it.
    pub name: &'static str,
    pub kind: Kind,
    /// Descriptions in USDA FoodData Central. More than one when a recipe doesn't say which.
    pub usda: Vec<&'static str>,
    /// Grams of one, where USDA has no weight for one or its range is too narrow.
    pub each: Option<Span>,
    /// The part of the bought weight that is eaten, for what comes with bones or shells.
    pub edible: Option<Span>,
}

struct Table {
    foods: Vec<Known>,
    /// By folded key: the food, and whether the name is only like it.
    names: HashMap<String, (usize, bool)>,
    /// Folded keys of the same food, to the key it goes by.
    same: HashMap<String, String>,
}

fn list(text: &'static str, between: char) -> impl Iterator<Item = &'static str> {
    text.split(between).filter(|one| !one.is_empty())
}

static TABLE: LazyLock<Table> = LazyLock::new(|| {
    let mut table = Table {
        foods: Vec::new(),
        names: HashMap::new(),
        same: HashMap::new(),
    };
    let key = |name: &str| ingredient_name_key(name).map(|key| folded_key(&key));
    for row in list(include_str!("foods.txt"), '\n') {
        let mut parts = row.split('|');
        let mut next = || parts.next().unwrap_or_default();
        let (name, same, like, kind, usda, each, edible) =
            (next(), next(), next(), next(), next(), next(), next());
        let (Some(kind), Some(goes_by)) = (Kind::read(kind), key(name)) else {
            continue;
        };
        let at = table.foods.len();
        for one in list(same, ',').chain([name]) {
            if let Some(key) = key(one) {
                table.same.insert(key.clone(), goes_by.clone());
                table.names.insert(key, (at, false));
            }
        }
        for key in list(like, ',').filter_map(key) {
            table.names.entry(key).or_insert((at, true));
        }
        table.foods.push(Known {
            name,
            kind,
            usda: list(usda, ';').collect(),
            each: Span::read(each),
            edible: Span::read(edible),
        });
    }
    table
});

pub fn all() -> &'static [Known] {
    &TABLE.foods
}

/// The food a key names, and whether it is that food or only one like it.
pub fn find(key: &str) -> Option<(&'static Known, bool)> {
    let folded = folded_key(key);
    let found = TABLE.names.get(&folded);
    let (at, like) = found.or_else(|| TABLE.names.get(&any_cut(&folded)))?;
    Some((&TABLE.foods[*at], *like))
}

/// Whether a number alone says how much of a food to buy: three onions, but not one ground beef or
/// two soy sauces, whatever the recipe meant by it.
pub fn comes_in_pieces(key: &str) -> bool {
    let Some((known, _)) = find(key) else {
        return true;
    };
    let loose = matches!(
        known.kind,
        Kind::Spice
            | Kind::Salt
            | Kind::Oil
            | Kind::Fat
            | Kind::Sauce
            | Kind::Sugar
            | Kind::Baking
            | Kind::Drink
            | Kind::Water
    ) || known.name.starts_with("ground ");
    known.each.is_some() || !loose
}

/// Whether the table has a food by these very words, so none of them is only a description:
/// "minced beef" isn't beef that was minced at home.
pub(crate) fn is_name(key: &str) -> bool {
    TABLE.names.contains_key(&folded_key(key))
}

/// The one key of a food with several names: "aubergine" goes by "eggplant".
pub(crate) fn goes_by(folded: String) -> String {
    TABLE.same.get(&folded).cloned().unwrap_or(folded)
}

/// All folded keys of the food that goes by this one.
pub fn names_of(key: &str) -> Vec<String> {
    let same = TABLE.same.iter().filter(|(_, by)| *by == key);
    same.map(|(name, _)| name.clone())
        .chain([key.to_owned()])
        .collect()
}

/// Names that are said the same for one and for many.
const NO_PLURAL: &[&str] = &[
    "arugula",
    "asparagus",
    "bok choy",
    "broccoli",
    "cassava",
    "cauliflower",
    "celeriac",
    "celery",
    "corn",
    "daikon",
    "eggplant",
    "fennel",
    "garlic",
    "ginger",
    "juice",
    "kale",
    "lettuce",
    "okra",
    "paste",
    "puree",
    "rhubarb",
    "sauce",
    "sauerkraut",
    "seaweed",
    "spinach",
    "taro",
    "zest",
    "zucchini",
];

/// Bought by the handful, so there are always several.
const ALWAYS_PLURAL: &[&str] = &[
    "almond",
    "bean",
    "berry",
    "breadcrumb",
    "caper",
    "cashew",
    "cherry",
    "chestnut",
    "chickpea",
    "chive",
    "cracker",
    "date",
    "falafel",
    "fry",
    "green",
    "hazelnut",
    "lentil",
    "mushroom",
    "noodle",
    "nut",
    "oat",
    "olive",
    "pea",
    "peanut",
    "pecan",
    "pepper flake",
    "pistachio",
    "prune",
    "raisin",
    "seed",
    "shoot",
    "sprout",
    "vegetable",
    "walnut",
];

/// Of the foods that don't grow, those that come in pieces.
const PIECES: &[&str] = &[
    "baguette", "breast", "bun", "chop", "leg", "muffin", "rib", "sausage", "shank", "thigh",
    "tortilla", "wing",
];

/// Words a recipe writes with a capital that a list doesn't: "Balsamic Vinegar".
const PLAIN: &[&str] = &[
    "bean",
    "beans",
    "black",
    "bread",
    "brown",
    "butter",
    "cheese",
    "cider",
    "cream",
    "creme",
    "curry",
    "flour",
    "fraiche",
    "leaves",
    "lentils",
    "milk",
    "mushrooms",
    "noodles",
    "oil",
    "paste",
    "pepper",
    "powder",
    "red",
    "rice",
    "sauce",
    "seed",
    "seeds",
    "spice",
    "stock",
    "tofu",
    "vinegar",
    "water",
    "white",
    "wine",
];

fn ends(name: &str, words: &[&str]) -> bool {
    words.iter().any(|word| {
        name.strip_suffix(word)
            .is_some_and(|rest| rest.is_empty() || rest.ends_with(' '))
    })
}

fn plural(name: &str) -> String {
    if NO_PLURAL.iter().any(|one| name.ends_with(one)) || name.ends_with('s') {
        return name.to_owned();
    }
    if ["potato", "tomato"].iter().any(|one| name.ends_with(one)) {
        return format!("{name}es");
    }
    if let Some(stem) = name.strip_suffix("leaf") {
        return format!("{stem}leaves");
    }
    if let Some(stem) = name.strip_suffix("rry").or(name.strip_suffix("ry")) {
        let end = if name.ends_with("rry") {
            "rries"
        } else {
            "ries"
        };
        return format!("{stem}{end}");
    }
    if name.ends_with("ch") || name.ends_with("sh") || name.ends_with('x') {
        return format!("{name}es");
    }
    format!("{name}s")
}

fn capital(name: &str) -> String {
    let mut letters = name.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// What to write on a list for a food a recipe names: the store's name for it, for as many as that
/// is, and the recipe's own word when that is another one.
pub fn on_a_list(said: &str, amount: Option<(f64, &str)>) -> (String, Option<String>) {
    let known = match_key(said, None).and_then(|key| find(&key).map(|(known, _)| known));
    let several = known.is_some_and(|known| {
        let grows = matches!(known.kind, Kind::Vegetable | Kind::Fruit | Kind::Egg);
        amount.is_some_and(|(many, unit)| match unit {
            COUNT_UNIT => many > 1.0 && (grows || ends(known.name, PIECES)),
            _ => grows && matches!(base_factor(unit), Some((Dimension::Mass, _))),
        })
    });
    shown(said, several)
}

/// What a store calls a food a recipe names, and the recipe's own word when that is another one.
pub fn shown(said: &str, several: bool) -> (String, Option<String>) {
    let known = match_key(said, None).and_then(|key| find(&key).filter(|(_, like)| !like));
    let Some((known, _)) = known else {
        let mut words = said.split(' ');
        let first = capital(words.next().unwrap_or_default());
        let words = words.map(|word| {
            let lower = word.to_lowercase();
            if PLAIN.contains(&lower.as_str()) {
                lower
            } else {
                word.to_owned()
            }
        });
        let said: Vec<String> = std::iter::once(first).chain(words).collect();
        return (said.join(" "), None);
    };
    let name = if several || ends(known.name, ALWAYS_PLURAL) {
        plural(known.name)
    } else {
        known.name.to_owned()
    };
    let bare = |text: &str| -> String {
        let text = text.to_lowercase();
        let text: String = text.chars().filter(|c| c.is_alphanumeric()).collect();
        text.trim_end_matches('s').trim_end_matches('e').to_owned()
    };
    let another = !bare(said).contains(&bare(known.name));
    (capital(&name), another.then(|| said.to_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::suggest::compact_key;

    fn food(name: &str) -> String {
        compact_key(&match_key(name, None).unwrap())
    }

    #[test]
    fn a_number_alone_is_an_amount_only_of_what_comes_in_pieces() {
        for name in [
            "Onion",
            "Chicken Breast",
            "Bay Leaf",
            "Bread",
            "Chickpeas",
            "Gizmo",
        ] {
            assert!(comes_in_pieces(&food(name)), "{name}");
        }
        for name in ["Ground Beef", "Soy Sauce", "Garlic Powder", "Olive Oil"] {
            assert!(!comes_in_pieces(&food(name)), "{name}");
        }
    }

    #[test]
    fn a_list_reads_as_a_person_writes_it() {
        let reads = |said: &str, amount: Option<(f64, &str)>| on_a_list(said, amount).0;
        assert_eq!(reads("Bacon", Some((6.0, "each"))), "Bacon");
        assert_eq!(reads("Pork", Some((2.0, "each"))), "Pork");
        assert_eq!(reads("Ginger", Some((50.0, "g"))), "Ginger");
        assert_eq!(reads("Onion", Some((3.0, "each"))), "Onions");
        assert_eq!(reads("Onion", Some((1.0, "each"))), "Onion");
        assert_eq!(reads("Potato", Some((850.0, "g"))), "Potatoes");
        assert_eq!(reads("petit pois", Some((50.0, "g"))), "Peas");
        assert_eq!(reads("Cherry", None), "Cherries");
        assert_eq!(
            reads("Chicken Breast", Some((2.0, "each"))),
            "Chicken breasts"
        );
        assert_eq!(reads("Balsamic Vinegar", None), "Balsamic vinegar");
        assert_eq!(reads("Colby Jack Cheese", None), "Colby Jack cheese");
    }

    #[test]
    fn every_row_reads_and_no_name_is_two_foods() {
        let rows: Vec<&str> = list(include_str!("foods.txt"), '\n').collect();
        assert_eq!(all().len(), rows.len());
        let mut seen: HashMap<String, &str> = HashMap::new();
        let mut twice = Vec::new();
        for row in &rows {
            let parts: Vec<&str> = row.split('|').collect();
            assert_eq!(parts.len(), 7, "{row}");
            for text in [parts[5], parts[6]] {
                assert!(
                    text.is_empty() || Span::read(text).is_some_and(|s| s.low <= s.high),
                    "{row}"
                );
            }
            let names = std::iter::once(parts[0]).chain(parts[1].split(','));
            for name in names.filter(|name| !name.is_empty()) {
                let key = folded_key(&ingredient_name_key(name).unwrap());
                if seen
                    .insert(key, parts[0])
                    .is_some_and(|before| before != parts[0])
                {
                    twice.push(name);
                }
            }
        }
        assert!(twice.is_empty(), "{twice:?}");
    }

    #[test]
    fn a_food_has_one_key_and_a_food_like_it_keeps_its_own() {
        assert_eq!(food("Egg Plants"), food("aubergine"));
        assert_eq!(food("Courgettes"), food("zucchini"));
        assert_eq!(food("fresh coriander"), food("Cilantro"));
        assert_ne!(food("pecorino"), food("parmesan"));
        assert_ne!(food("basmati rice"), food("rice"));
        assert_eq!(food("Minced beef"), food("ground beef"));
        assert_eq!(food("chopped onion"), food("onion"));
        let (known, like) = find("pecorino").unwrap();
        assert_eq!((known.name, like), ("parmesan", true));
        assert!(find("dragon scale").is_none());
    }

    #[test]
    fn a_food_is_shown_by_its_us_name_with_the_recipes_word() {
        let s = |text: &str| text.to_owned();
        assert_eq!(shown("Egg Plants", true), (s("Eggplant"), None));
        assert_eq!(
            shown("Aubergines", true),
            (s("Eggplant"), Some(s("aubergines")))
        );
        assert_eq!(
            shown("king prawns", false),
            (s("Shrimp"), Some(s("king prawns")))
        );
        assert_eq!(shown("Onion", true), (s("Onions"), None));
        assert_eq!(shown("Potatoes", true), (s("Potatoes"), None));
        assert_eq!(shown("pecorino", false), (s("Pecorino"), None));
        assert_eq!(shown("eggs", false), (s("Egg"), None));
    }
}
