//! The times a recipe step states, each with a name, so cook mode can offer them one by one.
//!
//! Only what the words say: "about 4 minutes a side" is two timers of 4 minutes, never one of 8.
//! A time that isn't a wait ("every 8 minutes", "a few minutes") gives none.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepTimer {
    /// What is being timed ("Simmer", "First side"). None when the step doesn't say.
    pub label: Option<String>,
    pub seconds: u32,
    /// The high end of "8 to 10 minutes". The timer rings at the low end, to check.
    pub max_seconds: Option<u32>,
}

/// Longer waits (a dough left overnight) aren't something to stand by for.
const LONGEST: u32 = 12 * 3600;

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Word(String),
    Number(f64),
    Dash,
    Comma,
    End,
}

/// The timers for one step, in the order the step states them.
pub fn for_step(text: &str) -> Vec<StepTimer> {
    let tokens = tokens(text);
    let mut found: Vec<StepTimer> = Vec::new();
    // Where the sentence before put its timers.
    let mut earlier = 0;
    for sentence in tokens.split(|t| *t == Token::End) {
        let timers = sentence_timers(sentence);
        // "Fry for 4 minutes. Flip, and fry for 3 more": the first time was the first side.
        if is_label(timers.first(), &["Second side"])
            && found.len() > earlier
            && is_label(
                found.last(),
                &["Brown", "Cook", "Fry", "Grill", "Sear", "Toast"],
            )
            && let Some(last) = found.last_mut()
        {
            last.label = Some("First side".into());
        }
        earlier = found.len();
        for timer in timers {
            if !found.contains(&timer) {
                found.push(timer);
            }
        }
    }
    found
}

fn is_label(timer: Option<&StepTimer>, labels: &[&str]) -> bool {
    timer
        .and_then(|t| t.label.as_deref())
        .is_some_and(|label| labels.contains(&label))
}

fn sentence_timers(sentence: &[Token]) -> Vec<StepTimer> {
    let mut found = Vec::new();
    let mut at = 0;
    // Words before this belong to the time already read.
    let mut clause = 0;
    while at < sentence.len() {
        let Some(mut time) = duration(&sentence[at..]) else {
            at += 1;
            continue;
        };
        let after = &sentence[at + time.len..];
        if is_wait(&sentence[..at], after, &time) {
            let timer = |label: Option<String>| StepTimer {
                label,
                seconds: time.low,
                max_seconds: time.high,
            };
            let before = &sentence[clause..at];
            let sides = each_side(after);
            time.len += sides.unwrap_or(0);
            if sides.is_some() || (clause..at).any(|i| each_side(&sentence[i..at]).is_some()) {
                found.push(timer(Some("First side".into())));
                found.push(timer(Some("Second side".into())));
            } else if turns(&sentence[..at]) {
                found.push(timer(Some("Second side".into())));
            } else if turns(after) {
                found.push(timer(Some("First side".into())));
            } else {
                found.push(timer(name(&sentence[..at], before, after)));
            }
        }
        at += time.len;
        clause = at;
    }
    found
}

/// What this time is for: what the reader is told to do, else where the food is, else that it
/// is left alone.
fn name(before: &[Token], clause: &[Token], after: &[Token]) -> Option<String> {
    let still = |tokens| {
        let told = verb(tokens, STILL)?;
        // "leave in a warm place until doubled in size"
        let dough = clause
            .iter()
            .chain(after)
            .any(|t| is_word(Some(t), &["doubled", "rise", "risen"]));
        Some(if dough { "Rise".to_owned() } else { told })
    };
    verb(clause, VERBS)
        .or_else(|| still(clause).map(|told| place(clause).unwrap_or(told)))
        .or_else(|| verb(before, VERBS))
        .or_else(|| place(before))
        .or_else(|| still(before))
}

struct Duration {
    low: u32,
    high: Option<u32>,
    /// How many tokens it takes.
    len: usize,
}

/// "4 minutes", "8 to 10 min", "1 hour 20 minutes", "another minute".
fn duration(tokens: &[Token]) -> Option<Duration> {
    let (low, high, mut len) = amount(tokens)?;
    let scale = match tokens.get(len)? {
        Token::Word(word) => unit_seconds(word)?,
        // "20-second intervals" names a rhythm, not a wait.
        _ => return None,
    };
    len += 1;
    let seconds = |n: f64, scale: u32| (n * f64::from(scale)).round() as u32;
    let mut low = seconds(low, scale);
    let mut high = high.map(|n| seconds(n, scale));
    if high.is_none() {
        let joined = usize::from(matches!(tokens.get(len), Some(Token::Word(w)) if w == "and"));
        if let Some((more, None, used)) = tokens.get(len + joined..).and_then(amount)
            && let Some(Token::Word(word)) = tokens.get(len + joined + used)
            && let Some(smaller) = unit_seconds(word).filter(|s| *s < scale)
        {
            low += seconds(more, smaller);
            len += joined + used + 1;
        } else if matches!(tokens.get(len), Some(Token::Dash))
            || is_word(tokens.get(len), &["to", "or"])
        {
            // "30 seconds to 1 minute", "a minute or two"
            if let Some((more, None, used)) = tokens.get(len + 1..).and_then(amount) {
                let unit = match tokens.get(len + 1 + used) {
                    Some(Token::Word(word)) => unit_seconds(word),
                    _ => None,
                };
                if unit.is_some() || is_word(tokens.get(len), &["or"]) {
                    high = Some(seconds(more, unit.unwrap_or(scale)));
                    len += 1 + used + usize::from(unit.is_some());
                }
            }
        }
    }
    let longest = high.unwrap_or(low);
    ((1..=LONGEST).contains(&low) && longest <= LONGEST && longest >= low).then_some(Duration {
        low,
        high: high.filter(|h| *h > low),
        len,
    })
}

fn amount(tokens: &[Token]) -> Option<(f64, Option<f64>, usize)> {
    let one = |at: usize| match tokens.get(at)? {
        Token::Number(n) => Some(*n),
        Token::Word(word) => number_word(word),
        _ => None,
    };
    let low = one(0)?;
    let to = match tokens.get(1) {
        Some(Token::Dash) => true,
        Some(Token::Word(word)) => word == "to" || word == "or",
        _ => false,
    };
    match to.then(|| one(2)).flatten() {
        Some(high) => Some((low, Some(high), 3)),
        // "12 more minutes"
        None if matches!(tokens.get(1), Some(Token::Word(w)) if w == "more") => {
            Some((low, None, 2))
        }
        None => Some((low, None, 1)),
    }
}

fn unit_seconds(word: &str) -> Option<u32> {
    Some(match word {
        "second" | "seconds" | "sec" | "secs" => 1,
        "minute" | "minutes" | "min" | "mins" => 60,
        "hour" | "hours" | "hr" | "hrs" => 3600,
        _ => return None,
    })
}

fn number_word(word: &str) -> Option<f64> {
    Some(match word {
        "a" | "an" | "another" | "one" => 1.0,
        "two" => 2.0,
        "three" => 3.0,
        "four" => 4.0,
        "five" => 5.0,
        "six" => 6.0,
        "seven" => 7.0,
        "eight" => 8.0,
        "nine" => 9.0,
        "ten" => 10.0,
        "fifteen" => 15.0,
        "twenty" => 20.0,
        "thirty" => 30.0,
        "forty" => 40.0,
        _ => return None,
    })
}

fn is_word(token: Option<&Token>, words: &[&str]) -> bool {
    matches!(token, Some(Token::Word(word)) if words.contains(&word.as_str()))
}

/// Something to wait for, rather than a rhythm or another time being referred to.
fn is_wait(before: &[Token], after: &[Token], time: &Duration) -> bool {
    let rhythm = ["every", "last", "final", "first", "within", "than", "under"];
    let mut back = before.iter().rev();
    let mut previous = back.next();
    if is_word(previous, &["about", "around", "approximately", "the"]) {
        previous = back.next();
        // "After the 5 minutes are over": a time already given.
        if is_word(previous, &["after"]) && is_word(before.last(), &["the"]) {
            return false;
        }
    }
    // "Rest for 5 minutes before serving" is a wait; "30 minutes before you start" isn't.
    let until = matches!(after.get(1), Some(Token::Word(w)) if w.ends_with("ing"))
        && verb(before, VERBS).is_some();
    let refers = is_word(
        after.first(),
        &[
            "ago",
            "ahead",
            "early",
            "intervals",
            "interval",
            "left",
            "remaining",
        ],
    ) || is_word(after.first(), &["before"]) && !until
        || is_word(after.first(), &["in", "into"]) && is_word(after.get(1), &["advance"]);
    // "for a second" and "wait a minute" are figures of speech.
    let vague = time.low <= 1 && time.high.is_none();
    !is_word(previous, &rhythm) && !refers && !vague
}

/// How many tokens "a side", "per side", "on each side" or "for both sides" takes, right here.
fn each_side(tokens: &[Token]) -> Option<usize> {
    let from = usize::from(is_word(tokens.first(), &["on", "for", "more"]));
    (is_word(tokens.get(from), &["a", "per", "each", "both"])
        && is_word(tokens.get(from + 1), &["side", "sides"]))
    .then_some(from + 2)
}

/// The food is turned over here ("flip", "turn and cook"), not the heat ("turn down").
fn turns(tokens: &[Token]) -> bool {
    let heat = [
        "the", "heat", "down", "up", "off", "on", "out", "oven", "it",
    ];
    (0..tokens.len()).any(|at| {
        is_word(tokens.get(at), &["flip"])
            || is_word(tokens.get(at), &["turn"])
                && (is_word(tokens.get(at + 1), &["over", "and"])
                    || is_word(tokens.get(at + 1), &["them", "it"])
                        && is_word(tokens.get(at + 2), &["over"]))
                && !is_word(tokens.get(at + 1), &heat[..7])
    })
}

/// What the cook is told to do, as the timer's name.
const VERBS: &[(&str, &str)] = &[
    ("bake", "Bake"),
    ("beat", "Beat"),
    ("blanch", "Blanch"),
    ("blend", "Blend"),
    ("blitz", "Blend"),
    ("boil", "Boil"),
    ("braise", "Braise"),
    ("broil", "Broil"),
    ("brown", "Brown"),
    ("bubble", "Bubble"),
    ("caramelise", "Caramelize"),
    ("caramelize", "Caramelize"),
    ("checking", "Check"),
    ("chill", "Chill"),
    ("cook", "Cook"),
    ("cooking", "Cook"),
    ("cool", "Cool"),
    ("drain", "Drain"),
    ("fry", "Fry"),
    ("freeze", "Freeze"),
    ("grill", "Grill"),
    ("heat", "Heat"),
    ("hydrate", "Soak"),
    ("infuse", "Infuse"),
    ("knead", "Knead"),
    ("marinade", "Marinate"),
    ("marinate", "Marinate"),
    ("microwave", "Microwave"),
    ("mix", "Mix"),
    ("poach", "Poach"),
    ("prove", "Rise"),
    ("proof", "Rise"),
    ("pulse", "Pulse"),
    ("reduce", "Reduce"),
    ("refrigerate", "Chill"),
    ("release", "Release pressure"),
    ("rest", "Rest"),
    ("rise", "Rise"),
    ("roast", "Roast"),
    ("saute", "Sauté"),
    ("sauté", "Sauté"),
    ("sear", "Sear"),
    ("simmer", "Simmer"),
    ("process", "Process"),
    ("aside", "Rest"),
    ("scramble", "Scramble"),
    ("sit", "Rest"),
    ("sizzle", "Sizzle"),
    ("soak", "Soak"),
    ("soften", "Soften"),
    ("stand", "Rest"),
    ("steam", "Steam"),
    ("steep", "Steep"),
    ("stew", "Stew"),
    ("stir", "Stir"),
    ("sweat", "Sweat"),
    ("toast", "Toast"),
    ("warm", "Warm"),
    ("whisk", "Whisk"),
];

/// The food is left alone or only moved about, which says less than any of the above or than where
/// it is.
const STILL: &[(&str, &str)] = &[
    ("cover", "Covered"),
    ("covered", "Covered"),
    ("leave", "Wait"),
    ("stay", "Wait"),
    ("toss", "Toss"),
    ("wait", "Wait"),
];

/// Words an instruction can follow: "then simmer", "leave to cool", "gently fry".
const LEADS: &[&str] = &[
    "and",
    "or",
    "then",
    "to",
    "let",
    "it",
    "them",
    "but",
    "now",
    "start",
    "pan",
    "deep",
    "stir",
    "dry",
    "everything",
    "both",
];

/// The last thing the reader is told to do in these words. "over a high heat" and "bring to a
/// boil" aren't instructions.
fn verb(tokens: &[Token], verbs: &[(&str, &str)]) -> Option<String> {
    (0..tokens.len()).rev().find_map(|at| {
        let Token::Word(word) = &tokens[at] else {
            return None;
        };
        let going_on = at.checked_sub(1).is_some_and(|before| {
            is_word(tokens.get(before), &["begin", "continue", "keep", "start"])
        });
        let (_, name) = verbs
            .iter()
            .find(|(verb, _)| verb == word || going_on && is_doing(word, verb))?;
        // "reduce the heat", "reduce to a simmer"
        if word == "reduce" && tokens[at + 1..].iter().any(|t| is_word(Some(t), &["heat"])) {
            return None;
        }
        // "drain, then return to the pan for 30 seconds"
        if word == "drain"
            && !matches!(tokens.get(at + 1), None | Some(Token::Number(_)))
            && !is_word(tokens.get(at + 1), &["about", "at", "for"])
        {
            return None;
        }
        // "leave on a low heat" is no rest.
        if *name == "Wait"
            && tokens[at + 1..]
                .iter()
                .any(|t| is_word(Some(t), &["boiling", "heat", "hot", "stove"]))
        {
            return None;
        }
        let told = match at.checked_sub(1).map(|before| &tokens[before]) {
            None | Some(Token::Comma) => true,
            // "dry-fry", "hard-boil", "blind-bake"
            Some(Token::Dash) => is_word(
                at.checked_sub(2).and_then(|i| tokens.get(i)),
                &[
                    "blind", "deep", "dry", "hard", "pan", "par", "shallow", "soft", "stir",
                ],
            ),
            Some(Token::Word(before)) => {
                LEADS.contains(&before.as_str())
                    || before.ends_with("ly")
                    || going_on
                    // "add the garam masala cook for about one minute"
                    || word == "cook" && is_word(tokens.get(at + 1), &["for"])
                    || word == "checking"
                    || word == "aside" && before == "set"
                    // "let the wings rest"
                    || (2..=5).any(|back| {
                        at.checked_sub(back).is_some_and(|i| is_word(tokens.get(i), &["let"]))
                    })
            }
            Some(_) => false,
        };
        let machine = is_word(at.checked_sub(1).and_then(|i| tokens.get(i)), &["pressure"]);
        told.then(|| {
            if machine && word == "cook" {
                "Pressure cook".to_owned()
            } else {
                (*name).to_owned()
            }
        })
    })
}

/// "frying" for "fry", "baking" for "bake", "stirring" for "stir".
fn is_doing(word: &str, verb: &str) -> bool {
    word.strip_suffix("ing").is_some_and(|stem| {
        stem == verb
            || verb.strip_suffix('e') == Some(stem)
            || stem.strip_suffix(|c: char| c.is_alphabetic()) == Some(verb)
    })
}

/// Where the food waits, when no verb says what it does there.
fn place(tokens: &[Token]) -> Option<String> {
    let after = |at: usize, words: &[&str]| {
        (1..=3).any(|back| {
            at.checked_sub(back)
                .is_some_and(|i| is_word(tokens.get(i), words))
        })
    };
    (0..tokens.len()).rev().find_map(|at| {
        let token = &tokens[at];
        // Machines first: "on high pressure" is one, "release the pressure" isn't.
        if is_word(Some(token), &["release"])
            && tokens.iter().any(|t| is_word(Some(t), &["pressure"]))
        {
            return Some("Release pressure".to_owned());
        }
        if is_word(Some(token), &["fryer"]) {
            return Some("Air fryer".to_owned());
        }
        if is_word(Some(token), &["pressure"])
            && !after(at, &["release", "releasing"])
            && !is_word(tokens.get(at + 1), &["release"])
        {
            return Some("Pressure cook".to_owned());
        }
        if is_word(Some(token), &["cooker"]) && after(at, &["slow"]) {
            return Some("Slow cook".to_owned());
        }
        [
            (&["oven"][..], "Oven"),
            (&["fridge", "refrigerator"], "Chill"),
            (&["freezer"], "Freeze"),
        ]
        .into_iter()
        .find(|(words, _)| is_word(Some(token), words))
        .map(|(_, name)| name.to_owned())
    })
}

fn fraction(c: char) -> Option<f64> {
    Some(match c {
        '¼' => 0.25,
        '½' => 0.5,
        '¾' => 0.75,
        '⅓' => 1.0 / 3.0,
        '⅔' => 2.0 / 3.0,
        _ => return None,
    })
}

fn tokens(text: &str) -> Vec<Token> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        if c.is_ascii_digit() || fraction(c).is_some() {
            let (number, used) = number(&chars[at..]);
            out.push(Token::Number(number));
            at += used;
            continue;
        }
        if c.is_alphabetic() {
            let start = at;
            while at < chars.len() && (chars[at].is_alphabetic() || matches!(chars[at], '\'' | '’'))
            {
                at += 1;
            }
            let word: String = chars[start..at].iter().collect();
            out.push(Token::Word(word.to_lowercase()));
            // "20-second", "stir-fry": the parts of one word, not a range.
            continue;
        }
        match c {
            '-' | '–' | '—' => out.push(Token::Dash),
            ',' | '(' | ')' | ':' => out.push(Token::Comma),
            '!' | '?' | ';' | '\n' => out.push(Token::End),
            // "3 mins. Turn" ends a sentence; "approx." mid-way is rare enough to ignore.
            '.' if chars.get(at + 1).is_none_or(|next| next.is_whitespace()) => {
                out.push(Token::End);
            }
            _ => {}
        }
        at += 1;
    }
    out
}

/// "10", "1.5", "1½", "1 1/2" or "1/2", and how many characters it takes.
fn number(chars: &[char]) -> (f64, usize) {
    if let Some(part) = fraction(chars[0]) {
        return (part, 1);
    }
    let digits = |from: usize| {
        chars[from.min(chars.len())..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .count()
    };
    let value = |from: usize, len: usize| {
        chars[from..from + len]
            .iter()
            .collect::<String>()
            .parse::<f64>()
            .unwrap_or(f64::MAX)
    };
    let over = |from: usize| {
        let top = digits(from);
        (top > 0 && chars.get(from + top) == Some(&'/')).then_some(())?;
        let below = digits(from + top + 1);
        (below > 0 && value(from + top + 1, below) > 0.0).then(|| {
            (
                value(from, top) / value(from + top + 1, below),
                top + 1 + below,
            )
        })
    };
    if let Some(found) = over(0) {
        return found;
    }
    let whole = digits(0);
    let n = value(0, whole);
    match chars.get(whole) {
        Some('.') if digits(whole + 1) > 0 => {
            let len = whole + 1 + digits(whole + 1);
            (value(0, len), len)
        }
        Some(c) if fraction(*c).is_some() => (n + fraction(*c).unwrap_or(0.0), whole + 1),
        Some(' ') => match chars.get(whole + 1).copied().and_then(fraction) {
            Some(part) => (n + part, whole + 2),
            None => over(whole + 1).map_or((n, whole), |(part, len)| (n + part, whole + 1 + len)),
        },
        _ => (n, whole),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "Simmer 25m", "First side 4m", "Bake 15m-20m", "? 30s".
    fn read(text: &str) -> Vec<String> {
        let show = |s: u32| match s {
            s if s % 60 == 0 => format!("{}m", s / 60),
            s => format!("{s}s"),
        };
        for_step(text)
            .into_iter()
            .map(|t| {
                let high = t
                    .max_seconds
                    .map_or(String::new(), |s| format!("-{}", show(s)));
                format!(
                    "{} {}{high}",
                    t.label.as_deref().unwrap_or("?"),
                    show(t.seconds)
                )
            })
            .collect()
    }

    #[test]
    fn times_in_one_step_stay_apart() {
        assert_eq!(
            read(
                "Soften onion and pepper over medium for 4 minutes. Stir in 2 tbsp tomato paste for \
                 30 seconds. Add ¾ cup water, scrape up the browned bits, and return the thighs and \
                 juices. Cover and simmer gently for about 25 minutes."
            ),
            ["Soften 4m", "Stir 30s", "Simmer 25m"]
        );
        assert_eq!(
            read(
                "Cover and simmer on low for 15 minutes, then rest covered for 5 minutes. Warm the beans."
            ),
            ["Simmer 15m", "Rest 5m"]
        );
    }

    #[test]
    fn each_side_is_its_own_timer() {
        let sides = |t: &str| [format!("First side {t}"), format!("Second side {t}")];
        assert_eq!(
            read("Brown the thighs for about 4 minutes a side."),
            sides("4m")
        );
        assert_eq!(
            read("Grill for 2 mins on each side until browned."),
            sides("2m")
        );
        assert_eq!(
            read("Fry until golden, about 3-4 minutes per side."),
            sides("3m-4m")
        );
        assert_eq!(
            read(
                "When golden and no longer sticking, about 6 minutes, flip for another 2 minutes."
            ),
            ["First side 6m", "Second side 2m"]
        );
        assert_eq!(
            read("Turn and cook until the second sides are browned, about 4 minutes more."),
            ["Second side 4m"]
        );
        assert_eq!(
            read("Fry the fish for 3-5 mins. Flip it over and cook for 3 mins."),
            ["First side 3m-5m", "Second side 3m"]
        );
        assert_eq!(read("Cook each side for 3 minutes."), sides("3m"));
        assert_eq!(
            read("Cook for 1 min 30 secs on each side, then leave to rest for 5 mins."),
            ["First side 90s", "Second side 90s", "Rest 5m"]
        );
        assert_eq!(
            read("Turn the heat down and simmer for 4 minutes."),
            ["Simmer 4m"]
        );
    }

    #[test]
    fn reads_the_ways_a_time_is_written() {
        assert_eq!(
            read("Roast for 1 hour 20 minutes. Rest for 20 mins."),
            ["Roast 80m", "Rest 20m"]
        );
        assert_eq!(read("Cook for 1 min 30 secs."), ["Cook 90s"]);
        assert_eq!(read("Bake for 1½ hours."), ["Bake 90m"]);
        assert_eq!(read("Simmer for 1 1/2 to 2 hours."), ["Simmer 90m-120m"]);
        assert_eq!(read("Cook for another minute."), ["Cook 1m"]);
        assert_eq!(read("Cook for about two hours."), ["Cook 120m"]);
        assert_eq!(
            read("Boil the dumplings for 15–20 minutes."),
            ["Boil 15m-20m"]
        );
        assert_eq!(read("Boil for 20 more minutes."), ["Boil 20m"]);
        assert_eq!(
            read("Cook for another 30 seconds - 1 minute."),
            ["Cook 30s-1m"]
        );
        assert_eq!(read("Stir for a minute or two."), ["Stir 1m-2m"]);
    }

    #[test]
    fn names_what_the_step_says_to_do_not_a_nearby_noun() {
        assert_eq!(read("Fry over a high heat for 3 mins."), ["Fry 3m"]);
        assert_eq!(read("Leave to cool in the tin for 5 mins."), ["Cool 5m"]);
        assert_eq!(read("Reduce the heat for 10 minutes."), ["? 10m"]);
        assert_eq!(read("Start checking after 8 minutes."), ["Check 8m"]);
        assert_eq!(read("Leave it for 10 minutes."), ["Wait 10m"]);
        assert_eq!(
            read("Leave on a low heat for half an hour, about 30 minutes."),
            ["? 60m", "? 30m"]
        );
        assert_eq!(
            read("Cover and leave in a warm place for 1 hr, or until the dough has doubled."),
            ["Rise 60m"]
        );
        assert_eq!(
            read("Bake in preheated oven until golden-brown, about 20 minutes."),
            ["Bake 20m"]
        );
        assert_eq!(
            read("Lower the heat and continue whisking for about 30 seconds."),
            ["Whisk 30s"]
        );
        assert_eq!(read("Dry-fry the seeds for 2 mins."), ["Fry 2m"]);
        assert_eq!(
            read("Drain, then return to the pan for 30 seconds."),
            ["? 30s"]
        );
        assert_eq!(
            read("Set the Instant Pot to High Pressure for 35 minutes."),
            ["Pressure cook 35m"]
        );
        assert_eq!(
            read("Once the pressure cooking is done, allow it to natural release for 10 minutes."),
            ["Release pressure 10m"]
        );
        assert_eq!(
            read("Toss the chickpeas in oil and place in an air fryer for 10 minutes."),
            ["Air fryer 10m"]
        );
        assert_eq!(
            read("Let the meat rest for 10 minutes before slicing."),
            ["Rest 10m"]
        );
        assert_eq!(read("Set aside for 15 mins."), ["Rest 15m"]);
        assert_eq!(
            read("Place in the preheated oven for 10 minutes."),
            ["Oven 10m"]
        );
    }

    #[test]
    fn a_rhythm_or_a_figure_of_speech_is_not_a_timer() {
        for text in [
            "Microwave in 20-second intervals, stirring in between.",
            "Fry for a few minutes until soft.",
            "Dip the wrapper in water for a second.",
            "Take the butter out 30 minutes before you start.",
            "Heat the oven to 220C.",
            "Chill for 2 days.",
            "Let it rise for 18 hours.",
            "Cook for 0 minutes.",
            "After the 5 minutes are over, pour in the water.",
            "When there is about 15 minutes remaining, stir in the potato.",
            "Cook for 99999999999999999999 minutes.",
        ] {
            assert_eq!(read(text), Vec::<String>::new(), "{text}");
        }
        assert_eq!(
            read("Stir every 8-10 minutes for around 20-25 minutes."),
            ["Stir 20m-25m"]
        );
    }
}
