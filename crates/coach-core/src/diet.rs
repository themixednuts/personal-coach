//! Foods the owner never wants suggested: an allergy, a diet, or a dislike. Recipes are matched
//! by the words of their ingredient lines, so this can miss what a line doesn't name. Screens say
//! so; nothing here calls a recipe safe.

use crate::{
    foods::{self, Kind},
    recipe_identity::ingredient_name_key,
};

const MAX_AVOIDED: usize = 40;
const MAX_NAME: usize = 40;

/// A food with many names. `not` holds phrases that contain one of `words` and aren't it.
struct Group {
    id: &'static str,
    words: &'static [&'static str],
    not: &'static [&'static str],
}

const PORK: &[&str] = &[
    "pork",
    "bacon",
    "ham",
    "prosciutto",
    "pancetta",
    "chorizo",
    "lard",
    "salami",
    "pepperoni",
    "sausage",
    "guanciale",
    "longaniza",
    "jamon",
    "serrano",
    "gammon",
    "morcilla",
    "black pudding",
    "nduja",
    "mortadella",
    "lardon",
    "speck",
    "chicharron",
];
const BEEF: &[&str] = &[
    "beef",
    "steak",
    "veal",
    "brisket",
    "sirloin",
    "oxtail",
    "ground chuck",
];

/// The nine major allergens of US food law, then diets. Barley and rye are with wheat, since who
/// avoids one for gluten avoids all three.
const GROUPS: &[Group] = &[
    Group {
        id: "peanuts",
        words: &["peanut", "groundnut", "satay"],
        not: &[],
    },
    Group {
        id: "treeNuts",
        words: &[
            "almond",
            "walnut",
            "pecan",
            "cashew",
            "pistachio",
            "hazelnut",
            "macadamia",
            "brazil nut",
            "pine nut",
            "mixed nut",
            "nut",
            "praline",
            "marzipan",
            "nutella",
        ],
        not: &[],
    },
    Group {
        id: "milk",
        words: &[
            "milk",
            "buttermilk",
            "butter",
            "ghee",
            "cream",
            "cheese",
            "yogurt",
            "yoghurt",
            "whey",
            "casein",
            "custard",
            "half and half",
            "creme fraiche",
            "parmesan",
            "parmigiano",
            "mozzarella",
            "cheddar",
            "feta",
            "ricotta",
            "mascarpone",
            "paneer",
            "queso",
            "gouda",
            "brie",
            "gruyere",
            "halloumi",
            "pecorino",
            "provolone",
            "dulce de leche",
        ],
        not: &[
            "coconut milk",
            "almond milk",
            "oat milk",
            "soy milk",
            "rice milk",
            "cashew milk",
            "coconut cream",
            "cream of tartar",
            "cream of coconut",
            "peanut butter",
            "almond butter",
            "cashew butter",
            "cocoa butter",
            "apple butter",
            "butter bean",
            "butter lettuce",
            "vegan butter",
            "vegan cheese",
            "coconut yogurt",
        ],
    },
    Group {
        id: "eggs",
        words: &["egg", "mayonnaise", "mayo", "meringue", "aioli"],
        not: &["vegan mayonnaise", "vegan mayo"],
    },
    Group {
        id: "fish",
        words: &[
            "fish",
            "salmon",
            "tuna",
            "cod",
            "codfish",
            "monkfish",
            "tilapia",
            "anchovy",
            "sardine",
            "trout",
            "halibut",
            "haddock",
            "mackerel",
            "bacalao",
            "snapper",
            "sea bass",
            "catfish",
            "herring",
            "swordfish",
            "pollock",
            "mahi mahi",
            "caviar",
            "worcestershire",
        ],
        not: &[],
    },
    Group {
        id: "shellfish",
        words: &[
            "shellfish",
            "shrimp",
            "prawn",
            "crab",
            "lobster",
            "crayfish",
            "crawfish",
            "langoustine",
            "clam",
            "mussel",
            "oyster",
            "scallop",
            "squid",
            "calamari",
            "octopus",
        ],
        not: &["oyster mushroom"],
    },
    Group {
        id: "gluten",
        words: &[
            "wheat",
            "flour",
            "bread",
            "breadcrumb",
            "panko",
            "crouton",
            "pasta",
            "spaghetti",
            "macaroni",
            "penne",
            "linguine",
            "fettuccine",
            "lasagna",
            "lasagne",
            "orzo",
            "rigatoni",
            "noodle",
            "ramen",
            "couscous",
            "bulgur",
            "semolina",
            "farro",
            "seitan",
            "barley",
            "rye",
            "malt",
            "soy sauce",
            "beer",
            "baguette",
            "pita",
            "naan",
            "bun",
            "puff pastry",
            "pie crust",
            "cracker",
        ],
        not: &[
            "rice flour",
            "corn flour",
            "almond flour",
            "coconut flour",
            "chickpea flour",
            "tapioca flour",
            "potato flour",
            "cassava flour",
            "buckwheat flour",
            "rice noodle",
            "glass noodle",
            "root beer",
            "ginger beer",
            "gluten free flour",
            "gluten free pasta",
            "gluten free bread",
            "gluten free soy sauce",
        ],
    },
    Group {
        id: "soy",
        words: &[
            "soy", "soya", "soybean", "tofu", "tempeh", "edamame", "miso", "tamari",
        ],
        not: &[],
    },
    Group {
        id: "sesame",
        words: &["sesame", "tahini", "hummus", "halva"],
        not: &[],
    },
    Group {
        id: "pork",
        words: PORK,
        not: &[
            "turkey bacon",
            "turkey ham",
            "turkey sausage",
            "chicken sausage",
            "beef sausage",
        ],
    },
    Group {
        id: "beef",
        words: BEEF,
        not: &[
            "tuna steak",
            "salmon steak",
            "cauliflower steak",
            "beefsteak tomato",
        ],
    },
    // `PORK` and `BEEF` too.
    Group {
        id: "meat",
        words: &[
            "meat", "chicken", "turkey", "lamb", "mutton", "duck", "goat", "rabbit", "venison",
            "goose", "liver", "gelatin", "meatball",
        ],
        not: &[
            "goat cheese",
            "vegan sausage",
            "vegetarian sausage",
            "tuna steak",
            "salmon steak",
            "cauliflower steak",
            "coconut meat",
        ],
    },
    Group {
        id: "alcohol",
        words: &[
            "wine", "beer", "rum", "vodka", "brandy", "cognac", "whiskey", "whisky", "bourbon",
            "tequila", "sake", "sherry", "vermouth", "mirin", "liqueur", "marsala",
        ],
        not: &[
            "wine vinegar",
            "sherry vinegar",
            "root beer",
            "ginger beer",
            "rum extract",
        ],
    },
];

/// Whether a food of this kind is in a group. The table of foods knows names the words above don't.
fn is_in(group: &str, kind: Kind) -> bool {
    match group {
        "pork" => kind == Kind::Pork,
        "beef" => kind == Kind::Beef,
        "meat" => matches!(
            kind,
            Kind::Beef | Kind::Lamb | Kind::Pork | Kind::Chicken | Kind::Bird | Kind::Meat
        ),
        "fish" => kind == Kind::Fish,
        "shellfish" => kind == Kind::Shellfish,
        "eggs" => kind == Kind::Egg,
        "milk" => kind == Kind::Dairy,
        "alcohol" => kind == Kind::Alcohol,
        _ => false,
    }
}

/// Trims, and drops repeats and empty names. The id of a group stays as it is; anything else is a
/// food in the owner's words.
pub fn avoided_foods(names: &[String]) -> Result<Vec<String>, &'static str> {
    let mut kept: Vec<String> = Vec::new();
    for name in names {
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() {
            continue;
        }
        if name.chars().count() > MAX_NAME {
            return Err("Keep each food to 40 characters.");
        }
        let Some(key) = ingredient_name_key(&name) else {
            return Err("Enter a food by name.");
        };
        if !kept
            .iter()
            .any(|known| ingredient_name_key(known).as_ref() == Some(&key))
        {
            kept.push(name);
        }
    }
    if kept.len() > MAX_AVOIDED {
        return Err("Keep to 40 foods or fewer.");
    }
    Ok(kept)
}

/// The owner's list, ready to look for in many recipes.
#[derive(Debug, Default)]
pub struct Avoided {
    foods: Vec<Food>,
}

#[derive(Debug)]
struct Food {
    name: String,
    words: Vec<String>,
    not: Vec<String>,
}

/// Between spaces, so a word only matches whole.
fn padded(key: &str) -> String {
    format!(" {key} ")
}

fn phrases(words: &[&str]) -> Vec<String> {
    words
        .iter()
        .filter_map(|word| ingredient_name_key(word))
        .map(|key| padded(&key))
        .collect()
}

impl Avoided {
    pub fn new(names: &[String]) -> Self {
        let foods = names
            .iter()
            .map(|name| {
                let Some(group) = GROUPS.iter().find(|group| group.id == name) else {
                    return Food {
                        name: name.clone(),
                        words: phrases(&[name]),
                        not: Vec::new(),
                    };
                };
                let mut words = phrases(group.words);
                if group.id == "meat" {
                    words.extend(phrases(PORK));
                    words.extend(phrases(BEEF));
                }
                Food {
                    name: name.clone(),
                    words,
                    not: phrases(group.not),
                }
            })
            .collect();
        Self { foods }
    }

    pub fn is_empty(&self) -> bool {
        self.foods.is_empty()
    }

    /// Which of the foods these lines name, as the owner listed them. Optional lines count too.
    pub fn found_in<'a>(&self, lines: impl IntoIterator<Item = &'a str>) -> Vec<String> {
        if self.is_empty() {
            return Vec::new();
        }
        // Every part of a line: "butter, melted (or ghee)" names two.
        let parts: Vec<String> = lines
            .into_iter()
            .flat_map(|line| line.split([',', '(', ')', ';', '/', '+']))
            .filter_map(ingredient_name_key)
            .map(|key| padded(&key))
            .collect();
        self.foods
            .iter()
            .filter(|food| {
                parts.iter().any(|part| {
                    let rest = food
                        .not
                        .iter()
                        .fold(part.clone(), |rest, not| rest.replace(not.as_str(), " | "));
                    let kind = || foods::find(part.trim()).map(|(known, _)| known.kind);
                    food.words.iter().any(|word| rest.contains(word.as_str()))
                        || rest == *part && kind().is_some_and(|kind| is_in(&food.name, kind))
                })
            })
            .map(|food| food.name.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(avoid: &str, line: &str) -> bool {
        Avoided::new(&[avoid.to_owned()]).found_in([line]) == [avoid]
    }

    #[test]
    fn a_group_is_found_by_its_foods_and_not_by_lookalikes() {
        for (food, line) in [
            ("peanuts", "2 tbsp creamy peanut butter"),
            ("milk", "1/2 cup grated Parmesan"),
            ("milk", "butter, melted"),
            ("milk", "2 tbsp olive oil (or butter)"),
            ("milk", "coconut milk or whole milk"),
            ("eggs", "3 large eggs, beaten"),
            ("fish", "1 tbsp Worcestershire sauce"),
            ("shellfish", "1 lb shrimp, peeled"),
            ("gluten", "2 cups all-purpose flour"),
            ("gluten", "3 tbsp soy sauce"),
            ("treeNuts", "1/4 cup chopped walnuts"),
            ("meat", "4 slices bacon"),
            ("meat", "2 chicken thighs"),
            ("fish", "250 g codfish"),
            ("fish", "Hake"),
            ("meat", "Jamon"),
            ("shellfish", "Conch, shelled"),
        ] {
            assert!(found(food, line), "{food}: {line}");
        }
        for (food, line) in [
            ("milk", "1 can coconut milk"),
            ("milk", "2 tbsp peanut butter"),
            ("eggs", "1 large eggplant"),
            ("gluten", "1 cup rice flour"),
            ("gluten", "8 oz rice noodles"),
            ("treeNuts", "1/2 tsp nutmeg"),
            ("shellfish", "oyster mushrooms"),
            ("alcohol", "1 tbsp red wine vinegar"),
            ("fish", "1 cup rice"),
        ] {
            assert!(!found(food, line), "{food}: {line}");
        }
    }

    #[test]
    fn a_food_in_the_owners_words_matches_whole_words() {
        assert!(found("Cilantro", "1/2 cup chopped cilantro"));
        assert!(found("mushrooms", "1 mushroom, sliced"));
        assert!(!found("pea", "1 peach"));
    }

    #[test]
    fn names_are_cleaned_and_kept_once() {
        let clean = |names: &[&str]| {
            avoided_foods(&names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>())
        };
        assert_eq!(
            clean(&[
                "  blue   cheese ",
                "",
                "treeNuts",
                "treeNuts",
                "Olive",
                "olives"
            ]),
            Ok(vec![
                "blue cheese".into(),
                "treeNuts".into(),
                "Olive".into()
            ])
        );
        assert!(clean(&["!!!"]).is_err());
        assert!(clean(&[&"x".repeat(41)]).is_err());
    }
}
