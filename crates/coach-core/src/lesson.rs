//! Which cooking lessons fit a recipe step, read from the step's own words.
//!
//! The rules are exact words in known places, not a guess at meaning. A step that is unclear, or
//! that does the technique some other way (searing on a grill, water from a kettle), gets no
//! lesson: a missing offer costs nothing, a wrong one teaches the wrong thing.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Lesson {
    /// What low, medium and high heat do to vegetables in a pan.
    Heat,
    /// Slices, sticks and cubes of a firm vegetable.
    Cut,
    /// Checking meat with a thermometer.
    Done,
    /// Hot oil, then a brown crust on meat or fish in a pan.
    Sear,
    /// Cutting an onion or a shallot into dice.
    Dice,
    /// Telling a simmer from a boil by the bubbles.
    Simmer,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MoveLesson {
    /// Bending at the hips with a flat back.
    Hinge,
    /// Stiffening the middle and breathing.
    Brace,
}

/// Standing lifts that bend at the hips with the weight in the hands or on a band. Bridges,
/// thrusts and back extensions share the pattern but not the skill.
const HINGES: &[&str] = &[
    "band-good-morning",
    "barbell-deadlift",
    "bent-over-barbell-row",
    "bent-over-two-dumbbell-row",
    "one-arm-kettlebell-swings",
    "pull-through",
    "romanian-deadlift",
    "stiff-legged-dumbbell-deadlift",
    "two-arm-kettlebell-row",
];
/// Loaded standing lifts, where the middle has to stay firm.
const BRACED: &[&str] = &[
    "barbell-deadlift",
    "barbell-squat",
    "bent-over-barbell-row",
    "front-barbell-squat",
    "romanian-deadlift",
    "standing-military-press",
];

/// The movement lessons for an exercise of the library, by its id.
pub fn for_exercise(id: &str) -> Vec<MoveLesson> {
    [(HINGES, MoveLesson::Hinge), (BRACED, MoveLesson::Brace)]
        .into_iter()
        .filter(|(ids, _)| ids.contains(&id))
        .map(|(_, lesson)| lesson)
        .collect()
}

/// Every exercise that offers a lesson, to check against the library.
pub fn exercises_with_lessons() -> impl Iterator<Item = &'static str> {
    HINGES.iter().chain(BRACED).copied()
}

/// The lessons for one step, in the order the step needs them.
pub fn for_step(text: &str) -> Vec<Lesson> {
    let mut found = Vec::new();
    let mut add = |lesson| {
        if !found.contains(&lesson) {
            found.push(lesson);
        }
    };
    let sentences = sentences(text);
    let sentences: Vec<Vec<&str>> = sentences
        .iter()
        .map(|words| words.iter().map(String::as_str).collect())
        .collect();
    for (i, words) in sentences.iter().enumerate() {
        for at in 0..words.len() {
            let sentence = Sentence {
                before: &sentences[..i],
                words,
                at,
            };
            if sentence.sears() {
                add(Lesson::Sear);
            } else if sentence.dices() {
                add(Lesson::Dice);
            } else if sentence.simmers() {
                add(Lesson::Simmer);
            } else if sentence.checks_meat() {
                add(Lesson::Done);
            } else if sentence.sautes() {
                add(Lesson::Heat);
            }
            // The same "dice" can be about an onion and a carrot.
            if sentence.cuts() {
                add(Lesson::Cut);
            }
        }
    }
    // Those two say how hot it has to be themselves.
    if found.contains(&Lesson::Sear) || found.contains(&Lesson::Simmer) {
        found.retain(|lesson| *lesson != Lesson::Heat);
    }
    found
}

/// Lowercase words, one list per sentence. A comma stays as its own word; a full stop inside a
/// number ("1.5") doesn't end the sentence.
fn sentences(text: &str) -> Vec<Vec<String>> {
    let mut sentences = vec![Vec::new()];
    let mut word = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_alphanumeric() {
            word.extend(c.to_lowercase());
            continue;
        }
        if matches!(c, '\'' | '’') && !word.is_empty() {
            word.push('\'');
            continue;
        }
        let last = sentences.last_mut().expect("starts with one sentence");
        if !word.is_empty() {
            last.push(std::mem::take(&mut word));
        }
        let ends = match c {
            '!' | '?' | ';' | '\n' => true,
            '.' => chars.peek().is_none_or(|next| next.is_whitespace()),
            _ => false,
        };
        if ends {
            sentences.push(Vec::new());
        } else if c == ',' {
            last.push(",".to_owned());
        }
    }
    if !word.is_empty() {
        sentences
            .last_mut()
            .expect("starts with one sentence")
            .push(word);
    }
    sentences
}

const MEAT: &[&str] = &[
    "beef",
    "breast",
    "breasts",
    "chicken",
    "chop",
    "chops",
    "cod",
    "drumsticks",
    "duck",
    "fillet",
    "fillets",
    "fish",
    "lamb",
    "meat",
    "pork",
    "roast",
    "salmon",
    "sausage",
    "sausages",
    "scallops",
    "shank",
    "shanks",
    "steak",
    "steaks",
    "tenderloin",
    "thigh",
    "thighs",
    "tuna",
    "turkey",
    "veal",
];
/// Loose meat is broken up and stirred, which is a different skill from a sear.
const LOOSE: &[&str] = &["ground", "mince", "minced", "crumbles"];
const PANS: &[&str] = &["casserole", "dutch", "pan", "pot", "skillet", "wok"];
const LIQUID: &[&str] = &[
    "boil", "broth", "milk", "sauce", "simmer", "stock", "water", "wine",
];
const OTHER_HEAT: &[&str] = &[
    "air",
    "barbecue",
    "bbq",
    "broil",
    "broiler",
    "fryer",
    "grill",
    "microwave",
    "oven",
    "torch",
];
/// Words that start the next instruction, so what follows them isn't this one's object.
const NEXT_VERB: &[&str] = &[
    "add", "coat", "combine", "cook", "cover", "crush", "cut", "drain", "fry", "grate", "halve",
    "heat", "juice", "mash", "mince", "mix", "peel", "place", "pour", "quarter", "remove",
    "return", "rinse", "season", "serve", "set", "slice", "soften", "stir", "then", "toss",
    "transfer", "trim", "until", "with", "zest",
];
/// An instruction starts its clause or follows one of these: "then dice", not "pork chop".
const BEFORE_VERB: &[&str] = &[
    ",",
    "and",
    "finely",
    "first",
    "lightly",
    "meanwhile",
    "next",
    "now",
    "or",
    "quickly",
    "then",
    "to",
];
const ONION: &[&str] = &["onion", "onions", "shallot", "shallots"];
const NOT_BULB: &[&str] = &["cocktail", "green", "pearl", "pickled", "spring"];
const OTHER_CUTS: &[&str] = &["half", "halves", "rings", "slices", "strips", "wedges"];

/// Firm enough to give a flat side and cut into sticks. Peppers and leaves are cut another way.
const FIRM: &[&str] = &[
    "aubergine",
    "aubergines",
    "beetroot",
    "beetroots",
    "beets",
    "carrot",
    "carrots",
    "celeriac",
    "courgette",
    "courgettes",
    "cucumber",
    "cucumbers",
    "daikon",
    "eggplant",
    "eggplants",
    "parsnip",
    "parsnips",
    "potato",
    "potatoes",
    "pumpkin",
    "rutabaga",
    "squash",
    "swede",
    "turnip",
    "turnips",
    "zucchini",
    "zucchinis",
];
const SHAPES: &[&str] = &[
    "batons",
    "chunks",
    "cubes",
    "dice",
    "julienne",
    "matchsticks",
    "pieces",
    "slices",
    "sticks",
    "strips",
];
const SAUTEED: &[&str] = &[
    "carrot",
    "carrots",
    "celery",
    "courgette",
    "courgettes",
    "leek",
    "leeks",
    "mushroom",
    "mushrooms",
    "onion",
    "onions",
    "peppers",
    "shallot",
    "shallots",
    "vegetables",
    "veg",
    "zucchini",
];
const SOFT: &[&str] = &[
    "caramelise",
    "caramelised",
    "caramelize",
    "caramelized",
    "golden",
    "soft",
    "soften",
    "softened",
    "softens",
    "translucent",
    "transparent",
];
const COOKED_MEAT: &[&str] = &[
    "burger",
    "burgers",
    "meatballs",
    "mince",
    "patties",
    "sausagemeat",
];

/// Whether the words name meat; "roast" at the start of an instruction is what to do, not what to eat.
fn names_meat(words: &[&str]) -> bool {
    words.iter().enumerate().any(|(i, word)| {
        COOKED_MEAT.contains(word)
            || (MEAT.contains(word)
                && !(*word == "roast" && (i == 0 || BEFORE_VERB.contains(&words[i - 1]))))
    })
}

struct Sentence<'a> {
    /// The step's earlier sentences.
    before: &'a [Vec<&'a str>],
    words: &'a [&'a str],
    at: usize,
}

impl Sentence<'_> {
    fn word(&self) -> &str {
        self.words[self.at]
    }

    fn next(&self) -> &str {
        self.words.get(self.at + 1).copied().unwrap_or("")
    }

    fn has(&self, any: &[&str]) -> bool {
        self.words.iter().any(|word| any.contains(word))
    }

    fn starts_instruction(&self) -> bool {
        self.at == 0 || BEFORE_VERB.contains(&self.words[self.at - 1])
    }

    fn told_not_to(&self) -> bool {
        self.words[self.at.saturating_sub(4)..self.at]
            .iter()
            .any(|word| matches!(*word, "avoid" | "don't" | "never" | "not" | "without"))
    }

    /// What the instruction acts on: the words up to the next instruction.
    fn object(&self) -> impl Iterator<Item = &str> {
        self.words[self.at + 1..]
            .iter()
            .copied()
            .take_while(|word| !NEXT_VERB.contains(word))
    }

    fn in_a_pan(&self) -> bool {
        self.has(PANS) || !self.has(OTHER_HEAT)
    }

    fn sears(&self) -> bool {
        if self.told_not_to() || !self.in_a_pan() || self.object().any(|w| LOOSE.contains(&w)) {
            return false;
        }
        match self.word() {
            "sear" => true,
            "brown" => {
                self.starts_instruction()
                    && !matches!(self.next(), "bread" | "butter" | "gravy" | "rice" | "sugar")
                    && self.object().any(|w| MEAT.contains(&w))
            }
            // "Heat the oil in a skillet. Lay the thighs skin-side down.": a dry pan, not a braise.
            "skin" => {
                let mut so_far = self.before.iter().flatten().chain(self.words);
                self.words[self.at..].starts_with(&["skin", "side", "down"])
                    && self.words[..self.at].iter().any(|w| MEAT.contains(w))
                    && !self.has(OTHER_HEAT)
                    && so_far.clone().any(|w| *w == "fry" || PANS.contains(w))
                    && !so_far.any(|w| LIQUID.contains(w))
            }
            _ => false,
        }
    }

    fn dices(&self) -> bool {
        if !matches!(self.word(), "dice" | "chop")
            || !(self.starts_instruction() || self.words[self.at - 1] == "medium")
            || self.told_not_to()
        {
            return false;
        }
        let object: Vec<&str> = self.object().collect();
        if object.iter().any(|word| OTHER_CUTS.contains(word)) {
            return false;
        }
        object.iter().enumerate().any(|(i, word)| {
            ONION.contains(word)
                && !(i > 0 && NOT_BULB.contains(&object[i - 1]))
                && !matches!(object.get(i + 1), Some(&("powder" | "salt" | "soup")))
        })
    }

    fn cuts(&self) -> bool {
        if !matches!(self.word(), "chop" | "cut" | "dice" | "julienne" | "slice")
            || !self.starts_instruction()
            || self.told_not_to()
        {
            return false;
        }
        let object: Vec<&str> = self.object().collect();
        // "Cut the potatoes" could be in half.
        if object
            .iter()
            .any(|word| matches!(*word, "half" | "halves" | "rounds" | "wedges" | "ribbons"))
            || (self.word() == "cut" && !object.iter().any(|word| SHAPES.contains(word)))
        {
            return false;
        }
        object.iter().enumerate().any(|(i, word)| {
            FIRM.contains(word)
                && !(i > 0 && matches!(object[i - 1], "boiled" | "cooked" | "roasted" | "sliced"))
                && !matches!(
                    object.get(i + 1),
                    Some(&("flour" | "peel" | "seeds" | "skins" | "starch"))
                )
        })
    }

    /// The step asks whether meat is cooked, by thermometer or by eye.
    fn checks_meat(&self) -> bool {
        let rest = &self.words[self.at..];
        let asks = match self.word() {
            "thermometer" => true,
            "cooked" => rest.starts_with(&["cooked", "through"]),
            "no" => rest.starts_with(&["no", "longer", "pink"]),
            "juices" => rest.starts_with(&["juices", "run", "clear"]),
            _ => false,
        };
        // "Roast the potatoes until cooked through", with chicken elsewhere in the step.
        let here = names_meat(self.words);
        if !here && (self.has(FIRM) || self.has(SAUTEED)) {
            return false;
        }
        let mut so_far = self.before.iter().flatten().chain(self.words);
        asks && (here || self.before.iter().any(|words| names_meat(words)))
            && !so_far.any(|w| matches!(*w, "candy" | "caramel" | "dough" | "sugar" | "syrup"))
    }

    /// Vegetables in a pan, with a heat level or "until soft".
    fn sautes(&self) -> bool {
        let mut earlier = self.before.iter().flatten().chain(&self.words[..self.at]);
        if self.has(OTHER_HEAT)
            || self.has(&["deep"])
            || !self.starts_instruction()
            || earlier.any(|w| LIQUID.contains(w))
        {
            return false;
        }
        let words = &self.words[self.at..];
        let stir_fry = words.starts_with(&["stir", "fry"]);
        if !stir_fry
            && !matches!(
                self.word(),
                "caramelise"
                    | "caramelize"
                    | "cook"
                    | "fry"
                    | "saute"
                    | "sauté"
                    | "soften"
                    | "sweat"
            )
        {
            return false;
        }
        let vegetables = words.iter().enumerate().any(|(i, word)| {
            SAUTEED.contains(word) && !(i > 0 && matches!(words[i - 1], "chilli" | "chili"))
        });
        // The recipe wants it fast and dark, which the lesson calls too hot for an onion.
        let on_high = self
            .words
            .windows(3)
            .any(|w| w[1..] == ["high", "heat"] && w[0] != "medium");
        let level = words.windows(2).any(|pair| {
            matches!(pair[0], "gentle" | "high" | "low" | "medium" | "moderate")
                && pair[1] == "heat"
        });
        let soft = matches!(
            self.word(),
            "soften" | "sweat" | "caramelise" | "caramelize"
        ) || words.iter().any(|word| SOFT.contains(word));
        vegetables && (stir_fry || (!on_high && (level || soft))) && !self.told_not_to()
    }

    fn simmers(&self) -> bool {
        if self.has(&["instant", "kettle", "microwave", "pressure"]) {
            return false;
        }
        match self.word() {
            "simmer" | "simmers" | "simmering" => true,
            "boil" | "boils" => !self.words[self.at..].starts_with(&["boil", "in", "bag"]),
            // Water poured over couscous isn't a pot to watch.
            "boiling" => {
                let mut after = self.words[self.at + 1..].iter().take(2);
                !after.any(|word| *word == "water") || self.has(&["pot", "saucepan"])
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Lesson::{self, Cut, Dice, Done, Heat, Sear, Simmer},
        for_step,
    };

    #[track_caller]
    fn check(cases: &[(&str, &[Lesson])]) {
        for (step, lessons) in cases {
            assert_eq!(for_step(step), *lessons, "{step}");
        }
    }

    #[test]
    fn searing_is_meat_or_fish_in_a_pan() {
        check(&[
            ("Sear the steaks for 3 minutes a side.", &[Sear]),
            ("Pan-sear the salmon.", &[Sear]),
            ("SEAR chicken in batches", &[Sear]),
            (
                "Let excess marinade drip off, then brown the thighs for about 4 minutes a side.",
                &[Sear],
            ),
            ("In a Dutch oven, brown the beef on all sides.", &[Sear]),
            (
                "Sear the pork in an oven-safe skillet, then move it to the oven.",
                &[Sear],
            ),
            (
                "Heat 1 tbsp oil in a skillet. Lay the thighs skin-side down.",
                &[Sear],
            ),
            ("Lightly brown the chicken a few pieces at a time.", &[Sear]),
        ]);
    }

    #[test]
    fn brown_things_and_other_kinds_of_browning_get_no_sear() {
        check(&[
            ("Add the brown sugar and the chicken.", &[]),
            ("Mix white and brown rice with the chicken.", &[]),
            ("Cook until golden brown.", &[]),
            (
                "Fry until a medium brown and the chicken is cooked through.",
                &[Done],
            ),
            ("Cook the chicken until brown.", &[]),
            ("Scrape up the browned bits.", &[]),
            ("Return the seared chicken to the pan.", &[]),
            ("Brown the ground beef, breaking it up.", &[]),
            ("Sear the minced pork.", &[]),
            ("Brown the butter, then add the chicken.", &[]),
            ("Brown the onions.", &[]),
            ("Sear the steaks on a hot grill.", &[]),
            ("Brown the chicken under the broiler.", &[]),
            ("Place the thighs skin-side down on a baking sheet.", &[]),
            (
                "Place the duck legs, skin-side down, in the wine. Cover the pan.",
                &[],
            ),
            (
                "Boil until syrupy in the pan. Add the fish fillets, skin-side down.",
                &[Simmer],
            ),
            ("Cook the chicken without letting it brown.", &[]),
            ("Do not sear the fish.", &[]),
            ("Nestle the thighs into the rice skin-side up.", &[]),
            ("Research the recipe.", &[]),
        ]);
    }

    #[test]
    fn dicing_is_an_onion_or_a_shallot_with_a_knife() {
        check(&[
            ("Dice the onion and slice the pepper.", &[Dice]),
            (
                "Rinse the rice. Drain. Dice one onion and mince two garlic cloves; keep them separate.",
                &[Dice],
            ),
            ("Peel and finely chop 2 red onions.", &[Dice]),
            ("Halve, peel, and medium dice onion.", &[Dice]),
            ("Dice the celery and onion.", &[Dice]),
            ("Meanwhile dice 1.5 shallots.", &[Dice]),
        ]);
    }

    #[test]
    fn other_knife_work_and_cut_onions_get_no_dice() {
        check(&[
            ("Add the diced onion.", &[]),
            ("Dice the celery.", &[]),
            ("Dice the celery and slice the onion.", &[]),
            ("Dice the tomatoes. Add the onion.", &[]),
            ("Roughly chop the onion.", &[]),
            ("Chop 1 onion in 4 big wedges.", &[]),
            ("Chop the green onions.", &[]),
            ("Chop the garlic, stir in onion powder.", &[]),
            ("Dice the pork, onion powder on top.", &[]),
            ("Add a pork chop and the onion.", &[]),
            ("Don't chop the onion yet.", &[]),
            ("Dice the celery with the onion.", &[]),
        ]);
    }

    #[test]
    fn cutting_is_a_firm_vegetable_into_a_shape() {
        check(&[
            ("Peel and cut the potatoes into 2 cm cubes.", &[Cut]),
            ("Dice the carrots, celery, and onion.", &[Dice, Cut]),
            ("Slice the courgettes.", &[Cut]),
            ("Julienne the carrot and cucumber.", &[Cut]),
            ("Cut the carrot into matchsticks.", &[Cut]),
        ]);
    }

    #[test]
    fn other_cuts_get_no_cutting_lesson() {
        check(&[
            ("Cut the potatoes in half.", &[]),
            ("Cut the potatoes into wedges.", &[]),
            ("Add the sliced carrots.", &[]),
            ("Slice the bread and serve with the potatoes.", &[]),
            ("Slice the peppers.", &[]),
            ("Chop the cooked eggplant.", &[]),
            ("Cut the chicken into strips.", &[]),
            ("Dice the ham, add potato starch.", &[]),
            ("Don't cut the potatoes into pieces yet.", &[]),
        ]);
    }

    #[test]
    fn checking_is_meat_and_a_question_whether_it_is_cooked() {
        check(&[
            (
                "Check each thigh with a thermometer in the thickest part.",
                &[Done],
            ),
            ("Fry the sausages. Turn until cooked through.", &[Done]),
            ("Roast until the chicken juices run clear.", &[Done]),
            ("Cook the turkey mince until no longer pink.", &[Done]),
        ]);
    }

    #[test]
    fn other_things_cooked_through_get_no_thermometer() {
        check(&[
            ("Bake until the potatoes are cooked through.", &[]),
            (
                "Brown the chicken. Roast the potatoes until golden and cooked through.",
                &[Sear],
            ),
            (
                "Boil the sugar to 118 °C on a candy thermometer.",
                &[Simmer],
            ),
            ("Return the cooked chicken to the bowl.", &[]),
            ("Cook until the shrimp are no longer pink.", &[]),
        ]);
    }

    #[test]
    fn heat_is_vegetables_softening_or_browning_in_a_pan() {
        check(&[
            ("Fry the onion until soft and translucent.", &[Heat]),
            ("Cook the onions over low heat for 10 minutes.", &[Heat]),
            (
                "Soften onion and pepper over medium for 4 minutes.",
                &[Heat],
            ),
            ("Stir-fry the vegetables for 2 minutes.", &[Heat]),
            ("Stir-fry the vegetables over high heat.", &[Heat]),
            ("Cook the onions over medium-high heat.", &[Heat]),
            (
                "Heat the oil, then sauté the mushrooms until golden.",
                &[Heat],
            ),
        ]);
    }

    #[test]
    fn other_heat_gets_no_heat_lesson() {
        check(&[
            ("Melt the chocolate over low heat.", &[]),
            ("Roast the onions in the oven until golden.", &[]),
            ("Cook the pancakes until golden.", &[]),
            ("Cook the eggs with black pepper over medium heat.", &[]),
            ("Add the softened onions.", &[]),
            ("Cook the mushrooms over a high heat until golden.", &[]),
            (
                "Cook the chicken with salt and pepper over medium heat.",
                &[],
            ),
            (
                "Pour in the stock. Cook until the vegetables are soft.",
                &[],
            ),
            (
                "Cook the onions without letting them turn golden, then simmer.",
                &[Simmer],
            ),
            ("Deep fry the onions until golden.", &[]),
        ]);
    }

    #[test]
    fn simmering_and_boiling_happen_in_a_pot() {
        check(&[
            ("Cover and simmer gently for about 25 minutes.", &[Simmer]),
            ("Bring it to a boil. Cover and simmer on low.", &[Simmer]),
            (
                "If it reads below 165 °F / 74 °C, keep simmering and recheck.",
                &[Simmer],
            ),
            (
                "Cook the pasta in a large pot of boiling salted water.",
                &[Simmer],
            ),
            ("Warm the milk, but don't let it boil.", &[Simmer]),
        ]);
    }

    #[test]
    fn water_from_elsewhere_and_boiled_food_get_no_simmer() {
        check(&[
            ("Pour the boiling water over the couscous.", &[]),
            ("Boil the kettle.", &[]),
            ("Add the boiled potatoes.", &[]),
            ("Peel the hard-boiled eggs.", &[]),
            ("Microwave until it boils.", &[]),
            ("Heat the boil-in-bag rice.", &[]),
            ("Bring the pressure cooker to a boil.", &[]),
        ]);
    }

    #[test]
    fn a_step_offers_each_lesson_once_in_the_order_it_is_needed() {
        check(&[
            (
                "Dice the onion. Sear the beef in a pot, add stock, bring to a boil, then simmer.",
                &[Dice, Sear, Simmer],
            ),
            ("Simmer 5 minutes. Simmer 5 more.", &[Simmer]),
            ("", &[]),
            ("Taste, and add salt if it needs it.", &[]),
        ]);
    }
}
