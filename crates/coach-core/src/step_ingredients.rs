//! Which of a recipe's ingredients each step uses, and how much, read from the step's own words.
//!
//! A step lists an ingredient only when its words name exactly one line of the recipe and say to
//! do something with it. "The oil" when there are two oils, "coconut milk" when the recipe has
//! milk, "until the onions soften" and "add the sauce" list nothing: a missing line costs a look
//! at the ingredient list, a wrong one spoils the dish.
//!
//! The amount is the whole line's ([`Share::All`]) only when nothing in the recipe says it is
//! divided. "2 tbsp of the oil" is that amount ([`Share::Stated`]), and "the remaining butter" is
//! butter with the recipe's total beside it ([`Share::Part`]).

use std::collections::HashMap;

use crate::{
    ingredient_line::measure,
    recipe_identity::{DESCRIPTORS, fold_text, singularize},
    suggest::match_key,
    units::Quantity,
};

/// One line of the recipe's ingredients.
#[derive(Clone, Copy, Debug)]
pub struct IngredientLine<'a> {
    pub position: u16,
    pub section: Option<&'a str>,
    /// What it is, without the amount. A line without one is never matched.
    pub item: Option<&'a str>,
    pub quantity: Option<Quantity>,
    pub unit: Option<&'a str>,
}

#[derive(Clone, Copy, Debug)]
pub struct StepText<'a> {
    pub section: Option<&'a str>,
    pub text: &'a str,
}

/// How much of the line a step uses.
#[derive(Clone, Debug, PartialEq)]
pub enum Share {
    /// All of it, or it is only being prepared.
    All,
    /// Some of it, but the words don't say how much.
    Part,
    /// The amount the step itself states.
    Stated {
        quantity: Quantity,
        max: Option<Quantity>,
        unit: Option<String>,
    },
}

/// An ingredient line a step uses.
#[derive(Clone, Debug, PartialEq)]
pub struct Used {
    pub position: u16,
    pub share: Share,
}

/// Whether the words give an amount of something ("200 ml water"), which stays the recipe's when
/// more or less of it is made.
pub fn states_amount(text: &str) -> bool {
    sentences(text).iter().flatten().any(|token| {
        matches!(token, Token::Number(start)
            if measure(&text[*start..]).is_some_and(|read| read.unit.is_some()))
    })
}

/// The ingredients of each step, in the order the step names them.
pub fn for_steps(lines: &[IngredientLine<'_>], steps: &[StepText<'_>]) -> Vec<Vec<Used>> {
    let names = Names::new(lines);
    let mut out: Vec<Vec<Used>> = Vec::with_capacity(steps.len());
    // Lines already in the dish, not only chopped or washed.
    let mut in_dish = vec![false; lines.len()];
    let mut named = vec![false; lines.len()];
    for step in steps {
        let mut used: Vec<(usize, Share, Kind)> = Vec::new();
        for mention in names.mentions(step, lines) {
            let line = mention.line;
            // "Rinse the rice. Boil it. Serve with the rice": cooked by then, and heavier.
            if mention.serving && named[line] {
                continue;
            }
            if in_dish[line] {
                let divided = mention.share != Share::All
                    || mention.kind == Kind::Put && !mention.destination && names.divides[line];
                if !divided {
                    continue;
                }
                for earlier in out.iter_mut().flatten() {
                    if earlier.position == lines[line].position && earlier.share == Share::All {
                        earlier.share = Share::Part;
                    }
                }
            }
            let share = if in_dish[line] && mention.share == Share::All {
                Share::Part
            } else {
                mention.share
            };
            match used.iter_mut().find(|(at, ..)| *at == line) {
                // "Melt 25 g of the butter. Add the remaining butter."
                Some((_, before, kind)) => {
                    if share != Share::All && *before != share {
                        *before = Share::Part;
                    }
                    *kind = (*kind).max(mention.kind);
                }
                None => used.push((line, share, mention.kind)),
            }
        }
        for (line, _, kind) in &used {
            in_dish[*line] |= *kind == Kind::Put;
            named[*line] = true;
        }
        out.push(
            used.into_iter()
                // Without an amount the line only repeats the step's words.
                .filter(|(line, share, _)| {
                    lines[*line].quantity.is_some_and(|q| !q.is_zero())
                        || matches!(share, Share::Stated { .. })
                })
                .map(|(line, share, _)| Used {
                    position: lines[line].position,
                    share,
                })
                .collect(),
        );
    }
    out
}

/// What a step does with an ingredient.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Kind {
    /// Cut, washed or measured, and used later.
    Prepare,
    Put,
}

struct Mention {
    line: usize,
    share: Share,
    kind: Kind,
    /// Something is put into it ("to the milk").
    destination: bool,
    /// It goes on the table with the dish.
    serving: bool,
}

/// The instruction a food belongs to.
struct Told {
    kind: Kind,
    destination: bool,
    /// Something may go over it: "on top of the lamb", "over the lamb".
    over: Over,
    serving: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Over {
    No,
    /// "Spoon the sauce over the lamb".
    It,
    /// "Pour over the stock" is the stock, "pour over the noodles" likely the sauce.
    Unsure,
}

// ---- Names ----

/// Words that end a name but say too little alone: "the sauce" is rarely the soy sauce.
const NOT_ALONE: &[&str] = &[
    "ball",
    "base",
    "clove",
    "concentrate",
    "cube",
    "extract",
    "flake",
    "head",
    "juice",
    "leaf",
    "mix",
    "mixture",
    "paste",
    "piece",
    "powder",
    "puree",
    "sauce",
    "seasoning",
    "seed",
    "spice",
    "spray",
    "sprig",
    "stalk",
    "stick",
    "syrup",
    "water",
    "zest",
];
/// Words for the shape a food comes in: "coriander leaves" is coriander.
const SHAPES: &[&str] = &[
    "clove", "fillet", "floret", "leaf", "sprig", "stalk", "stick",
];
/// "Chicken thighs" are "the chicken" in a step.
const ANIMALS: &[&str] = &[
    "bacon", "beef", "chicken", "cod", "duck", "haddock", "hake", "lamb", "pork", "prawn",
    "salmon", "shrimp", "squid", "tuna", "turkey", "veal",
];
const MADE_OF_ANIMALS: &[&str] = &[
    "bouillon", "broth", "cube", "dripping", "fat", "gravy", "powder", "sauce", "soup", "stock",
];
/// After a food these make it something else: "onion powder", "egg noodles", "lemon juice".
const MAKES_OTHER: &[&str] = &[
    "base",
    "batter",
    "bean",
    "beer",
    "bone",
    "bouillon",
    "bread",
    "broth",
    "butter",
    "cake",
    "carcass",
    "cheese",
    "chip",
    "cooker",
    "cream",
    "crumb",
    "crust",
    "cube",
    "curry",
    "cutter",
    "dish",
    "dough",
    "dressing",
    "extract",
    "fat",
    "filling",
    "flavour",
    "flour",
    "glaze",
    "grass",
    "grater",
    "gravy",
    "head",
    "juice",
    "liquid",
    "liquor",
    "marinade",
    "masher",
    "milk",
    "mix",
    "mixture",
    "noodle",
    "oil",
    "pan",
    "paper",
    "paste",
    "pastry",
    "peeler",
    "pie",
    "plant",
    "pot",
    "powder",
    "press",
    "puree",
    "rind",
    "roll",
    "salad",
    "salt",
    "sauce",
    "seasoning",
    "seed",
    "shell",
    "skin",
    "soup",
    "sprout",
    "starch",
    "stock",
    "sugar",
    "syrup",
    "topping",
    "tortilla",
    "vinegar",
    "wash",
    "water",
    "white",
    "wine",
    "wrapper",
    "yolk",
    "zest",
];
/// Foods with many kinds. An unknown word before one ("coconut milk") means another food.
const MANY_KINDS: &[&str] = &[
    "bean", "bread", "broth", "butter", "cheese", "chip", "cream", "egg", "flour", "juice", "milk",
    "mustard", "noodle", "nut", "oil", "onion", "pasta", "pepper", "potato", "rice", "salt",
    "stock", "sugar", "syrup", "tomato", "vinegar", "wine",
];
/// What can stand before a food without changing it, besides the descriptors of a name.
const PLAIN_BEFORE: &[&str] = &[
    "a",
    "about",
    "additional",
    "all",
    "an",
    "and",
    "another",
    "beaten",
    "boiling",
    "chilled",
    "cold",
    "cooked",
    "cooled",
    "dry",
    "each",
    "extra",
    "five",
    "four",
    "good",
    "half",
    "hot",
    "in",
    "into",
    "leftover",
    "more",
    "of",
    "on",
    "one",
    "onto",
    "or",
    "over",
    "plus",
    "prepared",
    "quality",
    "raw",
    "remaining",
    "reserved",
    "sifted",
    "six",
    "soaked",
    "some",
    "the",
    "then",
    "three",
    "to",
    "two",
    "warm",
    "warmed",
    "washed",
    "whisked",
    "whole",
    "with",
    "your",
];
/// Another vegetable or another onion, whatever follows.
const OTHER_BEFORE: &[&str] = &["pickled", "spring", "sweet"];
/// Often used in more than one place without the recipe saying so.
const DIVIDES: &[&str] = &[
    "basil",
    "broth",
    "butter",
    "cheese",
    "chive",
    "cilantro",
    "coriander",
    "cornflour",
    "cornstarch",
    "cream",
    "flour",
    "ghee",
    "honey",
    "juice",
    "lard",
    "milk",
    "mint",
    "oil",
    "parmesan",
    "parsley",
    "pepper",
    "salt",
    "sauce",
    "stock",
    "sugar",
    "vinegar",
    "water",
    "wine",
];

/// The words steps use for each line.
struct Names {
    /// A name to the lines it can mean.
    by_name: HashMap<Vec<String>, Vec<usize>>,
    longest: usize,
    /// Each line's own words.
    own: Vec<Vec<String>>,
    divides: Vec<bool>,
}

impl Names {
    fn new(lines: &[IngredientLine<'_>]) -> Self {
        let mut names = Self {
            by_name: HashMap::new(),
            longest: 0,
            own: Vec::with_capacity(lines.len()),
            divides: Vec::with_capacity(lines.len()),
        };
        for (at, line) in lines.iter().enumerate() {
            let own: Vec<String> = line
                .item
                .and_then(|item| match_key(item, None))
                .map(|key| key.split(' ').map(str::to_owned).collect())
                .unwrap_or_default();
            for name in short_names(&own) {
                names.longest = names.longest.max(name.len());
                let lines = names.by_name.entry(name).or_default();
                if !lines.contains(&at) {
                    lines.push(at);
                }
            }
            names.divides.push(
                own.iter()
                    .rfind(|word| !SHAPES.contains(&word.as_str()))
                    .is_some_and(|last| DIVIDES.contains(&last.as_str())),
            );
            names.own.push(own);
        }
        names
    }

    fn mentions(&self, step: &StepText<'_>, lines: &[IngredientLine<'_>]) -> Vec<Mention> {
        let mut found = Vec::new();
        for words in sentences(step.text) {
            let mut at = 0;
            while at < words.len() {
                let Some((name, len)) = self.name_at(&words[at..]) else {
                    at += 1;
                    continue;
                };
                let place = Place {
                    text: step.text,
                    words: &words,
                    at,
                    len,
                };
                at += len;
                let own = &self.own[name[0]];
                if place.is_other_food(own) {
                    continue;
                }
                let Some(told) = place.told() else {
                    continue;
                };
                let mut share = place.share();
                // It is in the dish or on the plate already. Herbs, cheese and stock are what goes
                // over, and so is a food with its amount.
                if match told.over {
                    Over::No => false,
                    Over::It => true,
                    Over::Unsure => {
                        !(self.divides[name[0]] || matches!(share, Share::Stated { .. }))
                    }
                } {
                    continue;
                }
                let Some(line) = self.which(name, step, &share, lines) else {
                    continue;
                };
                // "A banana leaf" of eight.
                if share == Share::All
                    && place
                        .count()
                        .is_some_and(|n| lines[line].quantity != Quantity::from_f64(n))
                {
                    share = Share::Part;
                }
                // Water in a pot isn't the spoonful on the list.
                if self.own[line].last().is_some_and(|last| last == "water")
                    && !matches!(share, Share::Stated { .. })
                {
                    continue;
                }
                found.push(Mention {
                    line,
                    share,
                    kind: told.kind,
                    destination: told.destination,
                    serving: told.serving,
                });
            }
        }
        found
    }

    /// The longest name these words start with.
    fn name_at(&self, words: &[Token]) -> Option<(&[usize], usize)> {
        (1..=self.longest.min(words.len())).rev().find_map(|len| {
            let name: Vec<String> = words[..len]
                .iter()
                .map(|token| token.word().map(str::to_owned))
                .collect::<Option<_>>()?;
            self.by_name.get(&name).map(|lines| (lines.as_slice(), len))
        })
    }

    /// The one line meant: the only one with the name, or of two the one for this part of the
    /// recipe, or the one with the amount the step states.
    fn which(
        &self,
        name: &[usize],
        step: &StepText<'_>,
        share: &Share,
        lines: &[IngredientLine<'_>],
    ) -> Option<usize> {
        let only = |mut found: Vec<usize>| (found.len() == 1).then(|| found.remove(0));
        if let [line] = name {
            return Some(*line);
        }
        if let Some(section) = step.section {
            let here = name
                .iter()
                .copied()
                .filter(|line| lines[*line].section == Some(section));
            if let Some(line) = only(here.collect()) {
                return Some(line);
            }
        }
        let Share::Stated { quantity, unit, .. } = share else {
            return None;
        };
        let same = name.iter().copied().filter(|line| {
            lines[*line].quantity == Some(*quantity) && lines[*line].unit == unit.as_deref()
        });
        only(same.collect())
    }
}

/// "extra virgin olive oil": itself, "virgin olive oil", "olive oil", "oil".
fn short_names(own: &[String]) -> Vec<Vec<String>> {
    let mut names: Vec<Vec<String>> = Vec::new();
    let mut add = |name: &[String]| {
        if !name.is_empty() && !names.iter().any(|known| known == name) {
            names.push(name.to_vec());
        }
    };
    let endings = |own: &[String]| -> Vec<Vec<String>> {
        (0..own.len())
            .map(|from| own[from..].to_vec())
            .filter(|name| {
                // "The pepper" is the ground one, and a red pepper is called that.
                let alone = name.len() == 1 && own.len() > 1;
                let vegetable = name[0] == "pepper"
                    && !own
                        .iter()
                        .any(|word| matches!(word.as_str(), "black" | "ground" | "white"));
                !alone || !(NOT_ALONE.contains(&name[0].as_str()) || vegetable)
            })
            .collect()
    };
    for name in endings(own) {
        add(&name);
    }
    if let [food @ .., last] = own
        && SHAPES.contains(&last.as_str())
    {
        for name in endings(food) {
            add(&name);
        }
    }
    if !own
        .iter()
        .any(|word| MADE_OF_ANIMALS.contains(&word.as_str()))
    {
        for word in own.iter().filter(|word| ANIMALS.contains(&word.as_str())) {
            add(std::slice::from_ref(word));
        }
    }
    names
}

// ---- What a step says ----

#[derive(Clone, Debug, PartialEq)]
enum Token {
    /// Singular, with where it starts in the text.
    Word(String, usize),
    Number(usize),
    Comma,
    /// A slash, a hyphen, a bracket.
    Mark,
}

impl Token {
    fn word(&self) -> Option<&str> {
        match self {
            Self::Word(word, _) => Some(word),
            _ => None,
        }
    }

    fn is(&self, words: &[&str]) -> bool {
        self.word().is_some_and(|word| words.contains(&word))
    }
}

fn sentences(text: &str) -> Vec<Vec<Token>> {
    let mut sentences = vec![Vec::new()];
    let mut chars = text.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        let mut push = |token| {
            sentences
                .last_mut()
                .expect("starts with one sentence")
                .push(token);
        };
        if c.is_alphabetic() {
            let mut end = start + c.len_utf8();
            while let Some((at, c)) =
                chars.next_if(|(_, c)| c.is_alphabetic() || matches!(c, '\'' | '’'))
            {
                end = at + c.len_utf8();
            }
            push(Token::Word(
                singularize(&fold_text(&text[start..end])),
                start,
            ));
        } else if c.is_numeric() {
            // "1.5" and "1,000" are one number.
            while let Some((at, _)) = chars.next_if(|(at, c)| {
                c.is_numeric()
                    || matches!(c, '.' | ',')
                        && text[at + 1..].starts_with(|next: char| next.is_ascii_digit())
            }) {
                debug_assert!(at > start);
            }
            push(Token::Number(start));
        } else {
            match c {
                '!' | '?' | ';' | '\n' => sentences.push(Vec::new()),
                '.' => {
                    if chars.peek().is_none_or(|(_, next)| next.is_whitespace()) {
                        sentences.push(Vec::new());
                    }
                }
                ',' | ':' | '(' | ')' => push(Token::Comma),
                '/' | '-' | '–' | '—' => push(Token::Mark),
                _ => {}
            }
        }
    }
    sentences
}

const PREPARE: &[&str] = &[
    "bash", "chop", "clean", "core", "crush", "cube", "cut", "deseed", "devein", "dice", "drain",
    "grate", "halve", "juice", "julienne", "measure", "mince", "pat", "peel", "pound", "prepare",
    "quarter", "rinse", "score", "scrub", "shred", "slice", "soak", "thaw", "trim", "wash", "zest",
];
const PUT: &[&str] = &[
    "add",
    "adding",
    "arrange",
    "bake",
    "beat",
    "blanch",
    "blend",
    "boil",
    "braise",
    "break",
    "brown",
    "brush",
    "caramelise",
    "caramelize",
    "coat",
    "combine",
    "cook",
    "crack",
    "cream",
    "crumble",
    "dip",
    "dissolve",
    "dredge",
    "drizzle",
    "drop",
    "dust",
    "fold",
    "fry",
    "garnish",
    "glaze",
    "grill",
    "heat",
    "incorporate",
    "lay",
    "layer",
    "marinate",
    "mash",
    "melt",
    "mix",
    "place",
    "poach",
    "pour",
    "process",
    "put",
    "roast",
    "rub",
    "saute",
    "scatter",
    "sear",
    "season",
    "sift",
    "simmer",
    "soften",
    "spoon",
    "spread",
    "sprinkle",
    "squeeze",
    "steam",
    "stew",
    "stir",
    "sweat",
    "tear",
    "throw",
    "tip",
    "toast",
    "top",
    "toss",
    "warm",
    "whisk",
];
/// Something is done to food that is already there, or taken away.
const LEAVE: &[&str] = &[
    "allow", "bring", "check", "cover", "discard", "flip", "keep", "leave", "let", "lift", "press",
    "remove", "reserve", "return", "rotate", "scoop", "serve", "shake", "strain", "take",
    "transfer", "turn", "uncover",
];
/// The words after these describe the food instead of telling what to do with it.
const DESCRIBES: &[&str] = &[
    "as", "before", "from", "if", "like", "once", "than", "that", "unles", "unless", "until",
    "when", "where", "which", "while", "without",
];
const NOT: &[&str] = &["avoid", "dont", "never", "not"];
/// An instruction starts a clause or follows one of these.
const BEFORE_VERB: &[&str] = &[
    "and",
    "can",
    "carefully",
    "deep",
    "dry",
    "first",
    "meanwhile",
    "next",
    "now",
    "or",
    "pan",
    "should",
    "stir",
    "then",
    "to",
    "you",
];
const PART: &[&str] = &[
    "additional",
    "another",
    "bit",
    "couple",
    "drizzle",
    "drop",
    "extra",
    "few",
    "half",
    "handful",
    "knob",
    "leftover",
    "little",
    "more",
    "most",
    "pinch",
    "quarter",
    "remainder",
    "remaining",
    "reserved",
    "rest",
    "some",
    "splash",
    "spoonful",
    "sprinkle",
    "sprinkling",
    "tablespoon",
    "tbsp",
    "teaspoon",
    "third",
    "tsp",
];
const PART_AFTER: &[&str] = &[
    "half",
    "keep",
    "leaving",
    "reserve",
    "reserving",
    "save",
    "saving",
];
/// "Broccoli stems" are some of the broccoli.
const CUT_FROM: &[&str] = &["end", "green", "peel", "stalk", "stem", "top"];
/// The amount is for one of several: "2 falafel to each pita", "a spoonful at a time".
const PER_ONE: &[&str] = &["each", "every", "per"];
/// Between an amount and its food: "2 tbsp of the finely chopped parsley".
const FILLER: &[&str] = &[
    "a",
    "additional",
    "an",
    "extra",
    "more",
    "of",
    "remaining",
    "reserved",
    "the",
    "your",
];

/// A food named in a sentence.
struct Place<'a> {
    text: &'a str,
    words: &'a [Token],
    at: usize,
    len: usize,
}

impl Place<'_> {
    /// The words around the name make it a different food from the line's.
    fn is_other_food(&self, own: &[String]) -> bool {
        let last = self.words[self.at + self.len - 1].word().unwrap_or("");
        let after = self.words.get(self.at + self.len);
        if after.is_some_and(|next| next.is(MAKES_OTHER))
            || last == "coriander" && after.is_some_and(|next| next.is(&["seed"]))
        {
            return true;
        }
        let Some(before) = self.at.checked_sub(1).and_then(|at| self.words[at].word()) else {
            return false;
        };
        if own.iter().any(|word| word == before) {
            return false;
        }
        OTHER_BEFORE.contains(&before)
            || MANY_KINDS.contains(&last)
                && !(PLAIN_BEFORE.contains(&before)
                    || DESCRIPTORS.contains(&before)
                    || PART.contains(&before)
                    || PREPARE.contains(&before)
                    || PUT.contains(&before)
                    || self.is_unit(self.at - 1))
    }

    /// A word right after a number: "2 tbsp", "25g".
    fn is_unit(&self, at: usize) -> bool {
        at > 0 && matches!(self.words[at - 1], Token::Number(_))
    }

    /// An instruction, rather than a noun ("over a high heat").
    fn is_told(&self, at: usize) -> bool {
        match at.checked_sub(1).map(|before| &self.words[before]) {
            None | Some(Token::Comma | Token::Mark) => true,
            Some(Token::Word(before, _)) => {
                BEFORE_VERB.contains(&before.as_str()) || before.ends_with("ly")
            }
            Some(Token::Number(_)) => false,
        }
    }

    /// Whether these come right after a word, each one of a few.
    fn follows(&self, at: usize, next: &[&[&str]]) -> bool {
        self.words
            .get(at + 1..at + 1 + next.len())
            .is_some_and(|words| words.iter().zip(next).all(|(word, any)| word.is(any)))
    }

    /// What the step does with it, from the instruction it belongs to.
    fn told(&self) -> Option<Told> {
        let mut destination = false;
        let mut over = Over::No;
        let mut with = false;
        for at in (0..self.at).rev() {
            let word = &self.words[at];
            if word.is(DESCRIBES) {
                return None;
            }
            destination |= word.is(&["into", "on", "onto", "over", "to"]);
            let top = self.follows(at + 1, &[&["top"]]) && !self.follows(at + 2, &[&["of"]]);
            if word.is(&["over"]) && self.follows(at, &[&["the", "your"]]) && !top {
                let bare = at > 0 && self.words[at - 1].is(PUT) && self.is_told(at - 1);
                over = if bare { Over::Unsure } else { Over::It };
            } else if word.is(&["on"]) && self.follows(at, &[&["top"], &["of"]]) {
                over = Over::It;
            }
            with |= word.is(&["with"]);
            if !self.is_told(at) {
                continue;
            }
            let kind = if word.is(PUT) {
                Kind::Put
            } else if word.is(PREPARE) {
                Kind::Prepare
            } else if word.is(LEAVE) {
                // "Cover with the cheese" puts it there.
                if !with {
                    return None;
                }
                Kind::Put
            } else {
                continue;
            };
            let forbidden = self.words[at.saturating_sub(2)..at]
                .iter()
                .any(|word| word.is(NOT));
            return (!forbidden).then(|| Told {
                kind,
                destination,
                over,
                serving: word.is(&["serve"]),
            });
        }
        None
    }

    /// How many the words say, when they spell it: "one onion", "an egg".
    fn count(&self) -> Option<f64> {
        let before = self.words[..self.at]
            .iter()
            .rev()
            .find(|word| !word.is(DESCRIPTORS))?;
        Some(match before.word()? {
            "a" | "an" | "one" => 1.0,
            "two" => 2.0,
            "three" => 3.0,
            "four" => 4.0,
            "five" => 5.0,
            "six" => 6.0,
            _ => return None,
        })
    }

    fn share(&self) -> Share {
        if let Some(stated) = self.stated() {
            return stated;
        }
        let after = self.words.get(self.at + self.len);
        if after.is_some_and(|next| next.is(CUT_FROM)) || self.is_juice_of() {
            return Share::Part;
        }
        // Back to the start of its own clause; "the remaining butter and flour" may be both.
        let mut own_article = false;
        for at in (0..self.at).rev() {
            let word = &self.words[at];
            if word.is(PART) {
                return Share::Part;
            }
            if matches!(word, Token::Comma)
                || word.is(&["and", "with"]) && own_article
                || word.is(PUT) && self.is_told(at)
                || word.is(PREPARE) && self.is_told(at)
            {
                break;
            }
            own_article |= word.is(&["a", "an", "the", "your"]);
        }
        if self.words[self.at + self.len..]
            .iter()
            .any(|word| word.is(PART_AFTER))
        {
            return Share::Part;
        }
        Share::All
    }

    /// "The juice of the lemon".
    fn is_juice_of(&self) -> bool {
        let mut before = self.words[..self.at]
            .iter()
            .rev()
            .skip_while(|word| word.is(&["a", "the"]));
        before.next().is_some_and(|word| word.is(&["of"]))
            && before
                .next()
                .is_some_and(|word| word.is(&["juice", "rind", "zest"]))
    }

    /// The amount written right before it.
    fn stated(&self) -> Option<Share> {
        let Token::Word(_, name) = &self.words[self.at] else {
            return None;
        };
        self.words[..self.at]
            .iter()
            .enumerate()
            .find_map(|(at, word)| {
                let Token::Number(start) = word else {
                    return None;
                };
                // The "2" of "1/2" isn't where the amount starts.
                if at > 0
                    && matches!(self.words[at - 1], Token::Mark)
                    && self.text[..*start].ends_with(['/', '-', '–'])
                    && at > 1
                    && matches!(self.words[at - 2], Token::Number(_))
                {
                    return None;
                }
                let read = measure(&self.text[*start..])?;
                let between = self.text.len() - read.rest.len();
                let gap = self.text.get(between..*name)?;
                let filler = gap
                    .split(|c: char| !c.is_alphabetic())
                    .filter(|word| !word.is_empty())
                    .all(|word| {
                        let word = fold_text(word);
                        FILLER.contains(&word.as_str()) || DESCRIPTORS.contains(&word.as_str())
                    });
                let clean =
                    !gap.contains([',', '.', '(', ')', ':']) && !gap.contains(char::is_numeric);
                if !(filler && clean) || read.quantity.is_zero() {
                    return None;
                }
                // "1/2 of the garlic", "1/2 cup plus 1 tbsp butter"
                let of_it = read.unit.is_none() && read.quantity < Quantity::ONE && {
                    self.text[*start..between].trim_end().ends_with(" of")
                };
                let more = at > 0 && self.words[at - 1].is(&["plus"]);
                Some(
                    if of_it || more || self.words.iter().any(|w| w.is(PER_ONE)) {
                        Share::Part
                    } else {
                        Share::Stated {
                            quantity: read.quantity,
                            max: read.max,
                            unit: read.unit,
                        }
                    },
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ingredient_line::parse;

    /// What each step uses: "onion", "butter 25 g", "oil (part)".
    fn read(lines: &[&str], steps: &[&str]) -> Vec<Vec<String>> {
        let parsed: Vec<_> = lines.iter().map(|line| parse(line)).collect();
        let lines: Vec<_> = parsed
            .iter()
            .enumerate()
            .map(|(at, line)| IngredientLine {
                position: at as u16,
                section: None,
                item: line.item.as_deref().or(Some(&line.line)),
                quantity: line.quantity,
                unit: line.unit.as_deref(),
            })
            .collect();
        let steps: Vec<_> = steps
            .iter()
            .map(|text| StepText {
                section: None,
                text,
            })
            .collect();
        for_steps(&lines, &steps)
            .into_iter()
            .map(|used| {
                used.into_iter()
                    .map(|used| {
                        let name = lines[usize::from(used.position)].item.unwrap_or_default();
                        match used.share {
                            Share::All => name.to_owned(),
                            Share::Part => format!("{name} (part)"),
                            Share::Stated {
                                quantity,
                                max,
                                unit,
                            } => {
                                let max = max.map(|max| format!("-{max}")).unwrap_or_default();
                                format!("{name} {quantity}{max} {}", unit.unwrap_or_default())
                                    .trim_end()
                                    .to_owned()
                            }
                        }
                    })
                    .collect()
            })
            .collect()
    }

    #[track_caller]
    fn one(lines: &[&str], step: &str, expected: &[&str]) {
        assert_eq!(read(lines, &[step]), [expected], "{step}");
    }

    #[test]
    fn a_step_lists_what_it_names() {
        one(
            &["2 onions", "3 garlic cloves", "1 tsp cumin", "500 g rice"],
            "Add the onions, garlic and cumin.",
            &["onions", "garlic", "cumin"],
        );
        one(
            &["2 tbsp extra virgin olive oil", "6 bone-in chicken thighs"],
            "Heat the oil in a large pan, then brown the chicken all over.",
            &["extra virgin olive oil", "bone-in chicken thighs"],
        );
        one(
            &["1 yellow onion", "20 g coriander leaves"],
            "Finely chop the onion. Scatter over the coriander.",
            &["yellow onion", "coriander leaves"],
        );
    }

    #[test]
    fn a_name_that_fits_two_lines_or_another_food_lists_nothing() {
        let oils = ["2 tbsp olive oil", "1 tsp sesame oil"];
        one(&oils, "Heat the oil.", &[]);
        one(&oils, "Heat the olive oil.", &["olive oil"]);
        one(&["100 ml milk"], "Pour in the coconut milk.", &[]);
        one(
            &["1 onion"],
            "Add the onion powder and the spring onion.",
            &[],
        );
        one(
            &["2 eggs"],
            "Whisk the egg whites. Add the egg noodles.",
            &[],
        );
        one(&["2 chicken breasts"], "Pour in the chicken stock.", &[]);
        one(&["2 tbsp soy sauce"], "Add the sauce.", &[]);
        one(&["1 red pepper"], "Season with salt and pepper.", &[]);
        one(&["1 red pepper"], "Slice the red pepper.", &["red pepper"]);
        one(&["1 tsp black pepper"], "Add the red pepper.", &[]);
        one(&["1 tbsp water"], "Fill a pot with water.", &[]);
        one(&["50 g butter", "100 g butter"], "Melt the butter.", &[]);
    }

    #[test]
    fn describing_the_food_is_not_using_it() {
        for step in [
            "Cook until the onions soften.",
            "When the onion is golden, turn off the heat.",
            "Remove the onion from the pan.",
            "Let the onion stand.",
            "Do not add the onion.",
            "Onion skins are fine for stock.",
        ] {
            one(&["1 onion"], step, &[]);
        }
    }

    #[test]
    fn what_something_goes_over_is_not_used_again() {
        let lines = [
            "1 kg lamb",
            "2 tbsp yoghurt",
            "20 g coriander",
            "200 ml stock",
            "200 g noodles",
        ];
        for (step, expected) in [
            (
                "Sprinkle a couple of tablespoons on top of the lamb.",
                &[][..],
            ),
            ("Spoon the yoghurt over the lamb.", &["yoghurt"]),
            (
                "Spoon the yoghurt over the top of the lamb and coriander.",
                &["yoghurt"],
            ),
            (
                "Spoon the sauce over the top, followed by the yoghurt.",
                &["yoghurt"],
            ),
            ("Lay the lamb on top of the coriander.", &["lamb"]),
            (
                "Spoon the yoghurt over the lamb, then add the coriander.",
                &["yoghurt", "coriander"],
            ),
            ("Cook the lamb over a low heat.", &["lamb"]),
            // The stock, or the sauce over it?
            (
                "Pour over the stock and scatter over the coriander.",
                &["stock", "coriander"],
            ),
            ("Pour over the noodles.", &[]),
            ("Pour over the 200 g noodles.", &["noodles 200 g"]),
        ] {
            one(&lines, step, expected);
        }
    }

    #[test]
    fn an_amount_in_the_step_is_that_steps_amount() {
        let lines = ["75 g butter", "6 tbsp olive oil", "3 eggs"];
        one(&lines, "Melt 25g/1oz of the butter.", &["butter 25 g"]);
        one(
            &lines,
            "Heat 2 to 3 tbsp more olive oil.",
            &["olive oil 2-3 tbsp"],
        );
        one(&lines, "Heat 1 1/2 tbsp oil.", &["olive oil 1.5 tbsp"]);
        one(&lines, "Beat 2 eggs.", &["eggs 2"]);
        one(
            &lines,
            "Cook for 5 minutes, then add the oil.",
            &["olive oil"],
        );
        one(&lines, "Heat a tablespoon of oil.", &["olive oil (part)"]);
        one(&lines, "Crack an egg into the pan.", &["eggs (part)"]);
        one(&lines, "Beat the three eggs.", &["eggs"]);
        one(&lines, "Melt 1/2 of the butter.", &["butter (part)"]);
        one(
            &lines,
            "Rub in 1/2 cup plus 1 tbsp butter.",
            &["butter (part)"],
        );
        one(&lines, "Add 1 egg to each bowl.", &["eggs (part)"]);
        one(&["1 onion"], "Dice one onion.", &["onion"]);
        one(
            &["2 lemons"],
            "Add the juice of ½ a lemon.",
            &["lemons 0.5"],
        );
        one(
            &["2 lemons"],
            "Add the juice of the lemon.",
            &["lemons (part)"],
        );
        one(
            &["2 cups broccoli"],
            "Add the broccoli stems.",
            &["broccoli (part)"],
        );
        // Of two lines, the one with that amount.
        one(
            &["1 tsp soy sauce", "1 tbsp soy sauce"],
            "Mix with 1 tbsp soy sauce.",
            &["soy sauce 1 tbsp"],
        );
    }

    #[test]
    fn what_is_divided_between_steps_is_never_shown_whole() {
        let lines = ["75 g butter", "2 onions", "200 g flour"];
        assert_eq!(
            read(
                &lines,
                &[
                    "Melt half the butter.",
                    "Add the remaining butter and flour."
                ]
            ),
            [vec!["butter (part)"], vec!["butter (part)", "flour (part)"]]
        );
        assert_eq!(
            read(
                &lines,
                &["Melt the butter.", "Stir in the rest of the butter."]
            ),
            [["butter (part)"], ["butter (part)"]]
        );
        // Said twice without a word about how much.
        assert_eq!(
            read(
                &lines,
                &["Melt the butter.", "Fry the onions.", "Add the butter."]
            ),
            [["butter (part)"], ["onions"], ["butter (part)"]]
        );
        assert_eq!(
            read(&lines, &["Melt 25 g butter. Add the remaining butter."]),
            [["butter (part)"]]
        );
    }

    #[test]
    fn food_is_listed_when_it_is_cut_and_when_it_goes_in_but_not_after() {
        assert_eq!(
            read(
                &["1 onion", "4 chicken thighs"],
                &[
                    "Dice the onion.",
                    "Brown the chicken.",
                    "Add the onion.",
                    "Add the chicken and simmer.",
                    "Pour it over the onion."
                ]
            ),
            [
                vec!["onion"],
                vec!["chicken thighs"],
                vec!["onion"],
                vec![],
                vec![]
            ]
        );
    }

    #[test]
    fn food_cooked_on_the_way_isnt_weighed_again_to_serve() {
        let lines = ["190 g rice", "2 naan breads"];
        assert_eq!(
            read(
                &lines,
                &[
                    "Rinse the rice. Bring it to a boil.",
                    "Serve with the rice and naan breads."
                ]
            ),
            [["rice"], ["naan breads"]]
        );
    }

    #[test]
    fn a_line_without_an_amount_is_left_to_the_words() {
        one(&["salt", "1 onion"], "Add the salt and onion.", &["onion"]);
        one(&["salt"], "Add 1 tsp salt.", &["salt 1 tsp"]);
    }

    #[test]
    fn two_lines_of_one_food_are_told_apart_by_their_part_of_the_recipe() {
        let line = |position, section, quantity| IngredientLine {
            position,
            section: Some(section),
            item: Some("butter"),
            quantity: Quantity::from_f64(quantity),
            unit: Some("g"),
        };
        let used = for_steps(
            &[line(0, "Pastry", 200.0), line(1, "Filling", 75.0)],
            &[StepText {
                section: Some("Filling"),
                text: "Melt the butter.",
            }],
        );
        assert_eq!(
            used,
            [[Used {
                position: 1,
                share: Share::All
            }]]
        );
    }

    #[test]
    fn amounts_in_the_words_are_noticed_and_times_and_heat_are_not() {
        for step in [
            "Add 200 ml water.",
            "Rinse 190 g rice.",
            "Stir in 1½ tbsp flour.",
        ] {
            assert!(states_amount(step), "{step}");
        }
        for step in [
            "Bake at 180C for 20 minutes.",
            "Cut into 2 cm pieces.",
            "Add 2 eggs.",
        ] {
            assert!(!states_amount(step), "{step}");
        }
    }

    #[test]
    fn odd_text_is_read_without_trouble() {
        for step in [
            "",
            "½",
            "1/2/3 onion – ",
            "Add 99999999999999 onion",
            "éàü… 🍳 add onion",
        ] {
            let _ = read(&["1 onion"], &[step]);
        }
    }
}
