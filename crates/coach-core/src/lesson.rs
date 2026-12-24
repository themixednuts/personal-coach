//! Which cooking lessons fit a recipe step, read from the step's own words.
//!
//! The rules are exact words in known places, not a guess at meaning. A step that is unclear, or
//! that does the technique some other way (searing on a grill, water from a kettle), gets no
//! lesson: a missing offer costs nothing, a wrong one teaches the wrong thing.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Lesson {
    /// Hot oil, then a brown crust on meat or fish in a pan.
    Sear,
    /// Cutting an onion or a shallot into dice.
    Dice,
    /// Telling a simmer from a boil by the bubbles.
    Simmer,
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
            }
        }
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
        Lesson::{self, Dice, Sear, Simmer},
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
                &[],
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
            ("Dice the carrots, celery, and onion.", &[Dice]),
            ("Meanwhile dice 1.5 shallots.", &[Dice]),
        ]);
    }

    #[test]
    fn other_knife_work_and_cut_onions_get_no_dice() {
        check(&[
            ("Add the diced onion.", &[]),
            ("Dice the carrots.", &[]),
            ("Dice the carrots and slice the onion.", &[]),
            ("Dice the tomatoes. Add the onion.", &[]),
            ("Roughly chop the onion.", &[]),
            ("Chop 1 onion in 4 big wedges.", &[]),
            ("Chop the green onions.", &[]),
            ("Chop the garlic, stir in onion powder.", &[]),
            ("Dice the pork, onion powder on top.", &[]),
            ("Add a pork chop and the onion.", &[]),
            ("Don't chop the onion yet.", &[]),
            ("Dice the carrots with the onion.", &[]),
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
