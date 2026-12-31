//! Dinners and the shopping list, as the owner says them:
//!
//! - N1 "what's for dinner tomorrow" is answered from the plan;
//! - N2 "something else for dinner on Friday", "swap the chicken stew";
//! - N3 "skip dinner tomorrow", "we're eating out on Friday", "cooking after all tomorrow";
//! - N4 "put the dinners on my shopping list";
//! - N5 "what can I eat right now", "I'm hungry";
//! - T1 "tick off milk", "got the milk and eggs".
//!
//! Without a day it is about today. A dish or a line that isn't there is said, not made up.

use std::collections::BTreeSet;

use jiff::{ToSpan, civil::Date};
use serde_json::json;

use super::{
    Choice, ChoiceKind, Draft, LOCATIONS, ParseContext, ParseOutcome, Proposal, Screen, Status,
    incomplete, item_unit, join, matched, num, outcome, screen, singular, split_parts, starts,
    when,
};

/// What an evening is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EveningKind {
    Cook,
    Leftovers,
    Out,
    /// Nothing fits.
    Open,
}

/// One of the evenings ahead, as Dinners shows it.
#[derive(Clone, Debug)]
pub struct EveningRef {
    pub day: Date,
    pub kind: EveningKind,
    /// The recipe's id and name.
    pub dish: Option<(String, String)>,
    /// It is cooked already.
    pub done: bool,
}

/// A food the dinners need, by its key, or a line of the shopping list, by its id.
#[derive(Clone, Debug)]
pub struct FoodRef {
    pub id: String,
    pub name: String,
    /// What sets it apart from another line of the same name.
    pub about: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct DinnersAhead {
    pub evenings: Vec<EveningRef>,
    /// What they need that is neither in the kitchen nor on the list.
    pub to_buy: Vec<FoodRef>,
}

/// Read only when the words are about it. `None`: it couldn't be read.
pub trait KitchenPlans {
    fn dinners(&self) -> Option<DinnersAhead>;
    /// The open lines of the shopping list.
    fn list(&self) -> Option<Vec<FoodRef>>;
}

fn dinners_screen() -> Screen {
    screen("Dinners", "/food/dinners")
}

fn list_screen() -> Screen {
    screen("Shopping list", "/food/shopping")
}

pub(super) fn rule(t: &[String], transcript: &str, ctx: &ParseContext<'_>) -> Option<ParseOutcome> {
    tick(t, transcript, ctx)
        .or_else(|| eat_now(t, transcript))
        .or_else(|| dinner(t, transcript, ctx))
}

// ---- Eating now ----

const HUNGRY: &[&[&str]] = &[
    &["hungry"],
    &["what", "can", "eat"],
    &["what", "could", "eat"],
    &["what", "should", "eat"],
    &["what", "there", "eat"],
    &["something", "eat"],
];

/// What there is depends on the kitchen at that moment, so it is only opened.
fn eat_now(t: &[String], transcript: &str) -> Option<ParseOutcome> {
    let words = || {
        let word = t.iter().map(String::as_str);
        word.filter(|word| !NOISE.contains(word) && !["now", "right"].contains(word))
    };
    let asks = |phrase: &&&[&str]| words().eq(phrase.iter().copied());
    HUNGRY.iter().find(asks)?;
    let why = "What is ready in your kitchen, your shakes and quick dishes, the best fit first.";
    let to = screen("Eat now", "/food/now");
    Some(when::elsewhere(transcript, "N5", why, Some(to)))
}

// ---- Dinners ----

const TOMORROW: &str = "tomorrow";
const DAYS: [&str; 7] = [
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
];

/// Words that say nothing about what is meant. "I'm" is read as "im".
const NOISE: &[&str] = &[
    "the", "my", "our", "a", "for", "on", "of", "to", "in", "i", "im", "we", "were", "it", "am",
    "are", "is", "be", "have", "having", "will", "going", "this",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asks {
    See,
    Swap,
    Skip,
    Cook,
    List,
}

const PHRASES: &[(&[&str], Asks)] = &[
    (&["what", "dinner"], Asks::See),
    (&["what", "cooking"], Asks::See),
    (&["show", "dinner"], Asks::See),
    (&["dinner"], Asks::See),
    (&["swap", "dinner"], Asks::Swap),
    (&["change", "dinner"], Asks::Swap),
    (&["replace", "dinner"], Asks::Swap),
    (&["something", "else", "dinner"], Asks::Swap),
    (&["something", "different", "dinner"], Asks::Swap),
    (&["another", "dinner"], Asks::Swap),
    (&["different", "dinner"], Asks::Swap),
    (&["skip", "dinner"], Asks::Skip),
    (&["skip", "cooking"], Asks::Skip),
    (&["no", "dinner"], Asks::Skip),
    (&["no", "cooking"], Asks::Skip),
    (&["not", "cooking"], Asks::Skip),
    (&["not", "cooking", "dinner"], Asks::Skip),
    (&["eating", "out"], Asks::Skip),
    (&["dinner", "out"], Asks::Skip),
    (&["cooking", "after", "all"], Asks::Cook),
    (&["put", "dinner", "shopping", "list"], Asks::List),
    (&["put", "dinner", "grocery", "list"], Asks::List),
    (&["put", "dinner", "list"], Asks::List),
    (&["add", "dinner", "shopping", "list"], Asks::List),
    (&["add", "dinner", "grocery", "list"], Asks::List),
    (&["add", "dinner", "list"], Asks::List),
    (&["shop", "dinner"], Asks::List),
];

/// The day a word names: "tomorrow", or the first Friday from today.
fn day_of(word: &str, today: Date) -> Option<Date> {
    if word == TOMORROW {
        return Some(today.saturating_add(1.day()));
    }
    let at = DAYS.iter().position(|day| *day == word)? as i8;
    let from = today.weekday().to_monday_zero_offset();
    Some(today.saturating_add(i64::from((at - from).rem_euclid(7)).days()))
}

fn day_text(day: Date, today: Date) -> String {
    let date = day.strftime("%a, %b %-d");
    match (day - today).get_days() {
        0 => format!("today ({date})"),
        1 => format!("tomorrow ({date})"),
        _ => date.to_string(),
    }
}

fn says(evening: &EveningRef) -> String {
    match (evening.kind, &evening.dish) {
        (EveningKind::Leftovers, Some((_, name))) => format!("leftovers of {name}"),
        (EveningKind::Cook, Some((_, name))) => name.clone(),
        (EveningKind::Out, _) => "not cooking".to_owned(),
        _ => "nothing fits yet".to_owned(),
    }
}

fn dinner(t: &[String], transcript: &str, ctx: &ParseContext<'_>) -> Option<ParseOutcome> {
    let today = ctx.now.date();
    let mut words: Vec<String> = Vec::new();
    let mut days = Vec::new();
    for word in t {
        // "Tomorrow's dinner" is read as "tomorrows dinner".
        let one = singular(word);
        if let Some(day) = day_of(&one, today) {
            days.push((day, one == TOMORROW));
        } else if !NOISE.contains(&word.as_str()) {
            words.push(one);
        }
    }
    // The whole week at once.
    let week = words.last().is_some_and(|word| word == "week");
    if week {
        words.pop();
    }
    if days.len() > 1 || (week && !days.is_empty()) {
        return None;
    }
    let is = |phrase: &[&str]| words.iter().eq(phrase.iter());
    let asks = (PHRASES.iter()).find_map(|(phrase, asks)| is(phrase).then_some(*asks));
    let named = match asks {
        Some(_) => None,
        // "Swap the chicken stew": only a dish of these days.
        None if words.len() > 1 && words[0] == "swap" => Some(&words[1..]),
        None => return None,
    };
    let ahead = ctx.kitchen.dinners()?;

    if asks == Some(Asks::List) {
        return Some(shop(&ahead, transcript));
    }
    if week {
        return (asks == Some(Asks::See)).then(|| {
            let all: Vec<String> = (ahead.evenings.iter())
                .map(|one| format!("{}: {}", one.day.strftime("%a"), says(one)))
                .collect();
            answer(transcript, all.join(". ") + ".")
        });
    }
    if let Some(named) = named {
        let is_named = |one: &&EveningRef| {
            let dish = one.dish.as_ref().filter(|_| !one.done);
            dish.is_some_and(|(_, name)| holds(name, named))
                && (days.is_empty() || days[0].0 == one.day)
        };
        let evening = ahead.evenings.iter().find(is_named)?;
        return Some(swap(evening, today, transcript));
    }

    let day = match days.first() {
        // After midnight and not asleep yet, tomorrow is today or the day after it.
        Some((day, true)) if ctx.evening.is_some() => {
            let could_be = [today, *day];
            let chosen = |one: &&Date| ctx.choice == Some(one.to_string().as_str());
            match could_be.iter().find(chosen) {
                Some(day) => *day,
                None => return Some(when::which_day(transcript, Some("N1"), &could_be)),
            }
        }
        Some((day, _)) => *day,
        None => today,
    };
    let evening = ahead.evenings.iter().find(|one| one.day == day)?;
    let on = day_text(day, today);
    Some(match asks? {
        Asks::See => answer(transcript, format!("Dinner {on}: {}.", says(evening))),
        _ if evening.done => answer(transcript, format!("Dinner {on} is cooked already.")),
        Asks::Swap => swap(evening, today, transcript),
        asks => {
            let skip = asks == Asks::Skip;
            let line = if skip {
                format!("No cooking {on}")
            } else {
                format!("Suggest a dinner again {on}")
            };
            let mut draft = Draft::new(
                "skip_dinner",
                line,
                format!("Dinner {on} is now: {}.", says(evening)),
            );
            draft.set("day", json!(day.to_string()));
            draft.set("skip", json!(skip));
            matched(transcript, "N3", draft.reason.clone(), vec![draft.done()])
        }
    })
}

/// What was asked for, and where it is.
fn answer(transcript: &str, text: String) -> ParseOutcome {
    when::elsewhere(transcript, "N1", &text, Some(dinners_screen()))
}

fn swap(evening: &EveningRef, today: Date, transcript: &str) -> ParseOutcome {
    let on = day_text(evening.day, today);
    let Some((recipe, name)) = &evening.dish else {
        return answer(
            transcript,
            format!("Dinner {on}: {}. There is no dish to swap.", says(evening)),
        );
    };
    let mut draft = Draft::new(
        "swap_dinner",
        format!("Something else than {name}, {on}"),
        "Rule N2: another dish for an evening.".to_owned(),
    );
    draft.set("day", json!(evening.day.to_string()));
    draft.set("recipeId", json!(recipe));
    draft
        .assumptions
        .push("The next suggestion takes its place.".to_owned());
    matched(transcript, "N2", draft.reason.clone(), vec![draft.done()])
}

fn shop(ahead: &DinnersAhead, transcript: &str) -> ParseOutcome {
    if ahead.to_buy.is_empty() {
        let why = "Nothing to add: what these dinners need is in the kitchen or on your list.";
        return when::elsewhere(transcript, "N4", why, Some(dinners_screen()));
    }
    let count = ahead.to_buy.len();
    let things = if count == 1 { "thing" } else { "things" };
    let mut draft = Draft::new(
        "shop_for_dinners",
        format!("Put {count} {things} on your shopping list"),
        "Rule N4: what the dinners ahead need.".to_owned(),
    );
    let foods: Vec<&str> = ahead.to_buy.iter().map(|food| food.id.as_str()).collect();
    draft.set("foods", json!(foods));
    let names: Vec<&str> = ahead.to_buy.iter().map(|food| food.name.as_str()).collect();
    draft.assumptions.push(format!("{}.", names.join(", ")));
    draft
        .assumptions
        .push("The dinners stay as they are planned now.".to_owned());
    ParseOutcome {
        screen: Some(dinners_screen()),
        ..matched(transcript, "N4", draft.reason.clone(), vec![draft.done()])
    }
}

// ---- The shopping list ----

/// Said of a list, and of nothing else.
const TICK: &[&[&str]] = &[
    &["tick", "off"],
    &["tick"],
    &["check", "off"],
    &["cross", "off"],
    &["cross"],
];
/// Said of anything, so only what is on the list counts.
const GOT: &[&[&str]] = &[
    &["i", "got"],
    &["we", "got"],
    &["got"],
    &["i", "bought"],
    &["we", "bought"],
    &["bought"],
    &["i", "picked", "up"],
    &["picked", "up"],
];

fn name_words(name: &str) -> BTreeSet<String> {
    super::tokenize(name)
        .iter()
        .map(|word| singular(word))
        .collect()
}

/// Every word said is in the name.
fn holds(name: &str, said: &[String]) -> bool {
    let words = name_words(name);
    !said.is_empty() && said.iter().all(|word| words.contains(&singular(word)))
}

/// "... in the fridge", "... off the shopping list", and what is left.
fn without_place(t: &[String]) -> (&[String], Option<&'static str>) {
    let Some(at) =
        (t.iter()).rposition(|word| ["in", "into", "off", "from", "on"].contains(&word.as_str()))
    else {
        return (t, None);
    };
    let place: Vec<&str> = (t[at + 1..].iter())
        .map(String::as_str)
        .filter(|word| !["the", "my", "our"].contains(word))
        .collect();
    match place.as_slice() {
        // "Cross milk off".
        [] if t[at] == "off" => (&t[..at], None),
        ["list"] | ["shopping" | "grocery", "list"] => {
            let end = at - usize::from(at > 0 && t[at] == "from" && t[at - 1] == "off");
            (&t[..end], None)
        }
        [place] => match LOCATIONS.iter().find(|known| *known == place) {
            Some(known) => (&t[..at], Some(*known)),
            None => (t, None),
        },
        _ => (t, None),
    }
}

/// The food without "the", and without how much of it: the line knows.
fn food_said(part: &[String]) -> Vec<String> {
    let at = part
        .iter()
        .take_while(|word| ["the", "my", "our", "some", "a", "an"].contains(&word.as_str()))
        .count();
    let mut words = &part[at..];
    let mut counted = at > 0 && ["a", "an"].contains(&part[at - 1].as_str());
    if words.first().is_some_and(|word| num(word).is_some()) {
        words = &words[1..];
        counted = true;
    }
    if counted && words.len() > 1 && item_unit(&words[0]).is_some() {
        words = &words[1..];
    }
    let of = usize::from(words.len() > 1 && words[0] == "of");
    words[of..].to_vec()
}

fn tick(t: &[String], transcript: &str, ctx: &ParseContext<'_>) -> Option<ParseOutcome> {
    let sure = TICK.iter().find(|cue| starts(t, cue));
    let cue = sure.or_else(|| GOT.iter().find(|cue| starts(t, cue)))?;
    let (said, location) = without_place(&t[cue.len()..]);
    let parts = split_parts(said);
    if parts.is_empty() {
        return None;
    }
    let list = ctx.kitchen.list()?;
    let mut proposals: Vec<Proposal> = Vec::new();
    for part in &parts {
        let food = food_said(part);
        let wanted: BTreeSet<String> = food.iter().map(|word| singular(word)).collect();
        let mut found: Vec<&FoodRef> = (list.iter())
            .filter(|line| name_words(&line.name) == wanted)
            .collect();
        if found.is_empty() {
            found = list
                .iter()
                .filter(|line| holds(&line.name, &food))
                .collect();
        }
        if found.len() > 1
            && let Some(chosen) = found.iter().find(|line| ctx.choice == Some(&line.id))
        {
            found = vec![*chosen];
        }
        match found.as_slice() {
            [line] => proposals.push(ticked(line, location)),
            [] if sure.is_some() && parts.len() == 1 && !food.is_empty() => {
                return Some(incomplete(
                    transcript,
                    "T1",
                    format!("{} isn't on your shopping list.", capital(&join(&food))),
                    &[],
                    list_screen(),
                ));
            }
            [] => return None,
            // One at a time: a choice answers for one food.
            _ if parts.len() > 1 => return None,
            several => {
                let choice = |line: &&FoodRef| Choice {
                    kind: ChoiceKind::Line,
                    id: line.id.clone(),
                    label: match &line.about {
                        Some(about) => format!("{} ({about})", line.name),
                        None => line.name.clone(),
                    },
                    in_session: false,
                };
                return Some(ParseOutcome {
                    choices: several.iter().map(choice).collect(),
                    ..outcome(
                        transcript,
                        Status::Ambiguous,
                        Some("T1"),
                        "More than one line on your list has that name.".to_owned(),
                    )
                });
            }
        }
    }
    let reason = "Rule T1: something on the shopping list was bought.".to_owned();
    Some(matched(transcript, "T1", reason, proposals))
}

fn ticked(line: &FoodRef, location: Option<&'static str>) -> Proposal {
    let mut draft = Draft::new(
        "tick_shopping_item",
        format!("Bought: {}", line.name),
        "Rule T1: something on the shopping list was bought.".to_owned(),
    );
    draft.set("id", json!(line.id));
    draft.set("ticked", json!(true));
    match location {
        Some(place) => {
            draft.set("location", json!(place));
            draft.assumptions.push(format!("Goes in the {place}."));
        }
        None => draft
            .assumptions
            .push("Food goes in the kitchen, where it was kept last.".to_owned()),
    }
    draft.done()
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().collect::<String>() + chars.as_str()
    })
}
