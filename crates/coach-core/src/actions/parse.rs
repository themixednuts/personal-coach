//! "Tell the coach": typed or spoken text → action proposals, by deterministic rules
//! (tech-design-voice §2.2–2.3, owner Dec 10: context first, no kind chips, no inbox).
//!
//! `parse` is pure: it reads only the text and the [`ParseContext`] the caller loaded, and it
//! never writes. Every proposal names its tool, input, tier and a factual reason, and lists
//! where each of its numbers came from ([`NumberSource`]): the text itself, an exact
//! conversion of a number in the text (kg → lb, dollars → cents), the one labelled default
//! (a food quantity of 1), or stored data (USDA nutrition, a scheduled step). Nothing else.
//!
//! Rules, first full match wins: K1 pause, rest and ready in a workout · T1 bought from the
//! shopping list · N1 to N5 dinners and eating now · W1 body weight · M1 cash expense · P1 pantry · P2 shopping
//! list · D1 a scheduled item done · S5 a number for the open exercise · S3 sets × reps · S2 set
//! with load · S4 hold · S1 set · V1 a shake or supplement of theirs · F1 food. Text that no
//! rule reads as a whole is split into parts
//! (",", ";", "and", "then"); it is proposed only if every part matches fully.
//!
//! Ambiguity policy: never guess a number (missing reps, load, amount or weight → Incomplete
//! with the screen to finish on); two or more candidates → Ambiguous with choices and none
//! picked (inside a workout, the one exercise that is in it is picked, and that is said);
//! nothing is scored; voice and typing take the same path.

mod kitchen;
mod setup;
mod supplement;
mod when;
mod workout;

use std::collections::BTreeSet;

use jiff::civil::{Date, DateTime};
use serde::Serialize;
use serde_json::{Map, Value, json};

pub use kitchen::{DinnersAhead, EveningKind, EveningRef, FoodRef, KitchenPlans};

use super::registry::{Tier, spec};
use crate::{
    recipe_identity::fold_text,
    units::{Quantity, base_factor, canonical_unit},
};

const KG_TO_LB: f64 = 2.204_622_62;
const MAX_CHOICES: usize = 8;

// ---- Context the caller loads ----

#[derive(Clone, Debug)]
pub struct ExerciseRef {
    pub id: String,
    pub name: String,
    pub aliases: Vec<String>,
    /// Logged in seconds (an isometric hold), not reps.
    pub hold: bool,
}

/// The workout in progress.
#[derive(Clone, Debug)]
pub struct SessionRef {
    pub id: String,
    pub exercise_ids: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Screen {
    pub label: String,
    pub href: String,
}

fn screen(label: &str, href: &str) -> Screen {
    Screen {
        label: label.to_owned(),
        href: href.to_owned(),
    }
}

/// An action whose details are fully known from stored state.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct KnownAction {
    pub tool: &'static str,
    pub input: Value,
    pub line: String,
}

/// A schedule item expected around now and not done ("What happened?").
#[derive(Clone, Debug)]
pub struct BlockRef {
    pub id: String,
    pub title: String,
    pub area: String,
    /// Today, or the evening before while the owner is still up.
    pub day: Date,
    /// "17:30" or "All day".
    pub start: String,
    /// What confirming it runs, when its details are known.
    pub known: Option<KnownAction>,
    /// Where to finish it when they aren't.
    pub screen: Option<Screen>,
}

/// A shake or supplement the owner takes.
#[derive(Clone, Debug)]
pub struct SupplementRef {
    pub id: String,
    pub name: String,
    pub shake: bool,
    /// One serving, when it is one amount.
    pub amount: Option<(Quantity, String)>,
    /// When it was last taken since they got up: "14:05".
    pub taken_at: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeightUnit {
    Lb,
    Kg,
}

/// One food as written: "2 eggs" → quantity 2, no unit, name "eggs".
#[derive(Clone, Debug, PartialEq)]
pub struct FoodQuery<'a> {
    pub text: &'a str,
    pub quantity: f64,
    pub unit: Option<&'a str>,
    pub name: &'a str,
}

/// Nutrition for one food query, from stored data only. Unknown nutrients stay `None`.
#[derive(Clone, Debug, PartialEq)]
pub struct FoodMatch {
    /// Where the numbers come from, e.g. the USDA food description.
    pub source: String,
    pub grams: f64,
    pub kcal: Option<f64>,
    pub protein_g: Option<f64>,
    pub carbs_g: Option<f64>,
    pub fat_g: Option<f64>,
}

pub trait FoodResolver {
    /// `None` when the food or its amount in grams isn't known. Never a guess.
    fn food(&self, query: &FoodQuery<'_>) -> Option<FoodMatch>;
}

/// Knows no foods.
pub struct NoFoods;

impl FoodResolver for NoFoods {
    fn food(&self, _: &FoodQuery<'_>) -> Option<FoodMatch> {
        None
    }
}

pub struct ParseContext<'a> {
    pub exercises: &'a [ExerciseRef],
    pub session: Option<&'a SessionRef>,
    /// The exercise open on screen (workout set row, Watch set screen).
    pub current_exercise: Option<&'a str>,
    /// The owner's unit for loads given without one.
    pub units: WeightUnit,
    pub blocks: &'a [BlockRef],
    /// The shakes and supplements they take.
    pub supplements: &'a [SupplementRef],
    pub foods: &'a dyn FoodResolver,
    pub kitchen: &'a dyn KitchenPlans,
    /// The owner's clock.
    pub now: DateTime,
    /// The day before, when it is after midnight and the owner hasn't slept since.
    pub evening: Option<Date>,
    /// An id the owner picked from earlier `choices`.
    pub choice: Option<&'a str>,
}

// ---- Outcome ----

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Match,
    Ambiguous,
    Incomplete,
    NoMatch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Provenance {
    /// Written in the text (number words count: "ten" is 10).
    Text,
    /// An exact conversion of a number in the text; `detail` shows it.
    Conversion,
    /// The one labelled default: a food quantity of 1 when none is said.
    Assumed,
    /// Stored data: USDA nutrition, a scheduled step.
    Stored,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NumberSource {
    pub field: String,
    pub value: String,
    pub source: Provenance,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Proposal {
    pub tool: &'static str,
    pub tier: u8,
    pub tier_name: Tier,
    pub input: Value,
    /// What it will do, in words.
    pub line: String,
    /// Why this rule produced it, factually.
    pub reason: String,
    /// Labelled assumptions and conversions the owner should see.
    pub assumptions: Vec<String>,
    pub numbers: Vec<NumberSource>,
    /// The day and time it gets, for what is kept with one.
    pub saved_as: Option<SavedAs>,
}

/// `time` is `None` when only the day is known.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SavedAs {
    pub day: Date,
    pub time: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ChoiceKind {
    Exercise,
    Block,
    Day,
    /// Of the shopping list.
    Line,
    Supplement,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub kind: ChoiceKind,
    pub id: String,
    pub label: String,
    pub in_session: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParseOutcome {
    /// The text as given, shown verbatim so a mishearing is visible.
    pub transcript: String,
    pub status: Status,
    pub rule: Option<&'static str>,
    pub rule_label: Option<&'static str>,
    pub reason: String,
    pub proposals: Vec<Proposal>,
    pub choices: Vec<Choice>,
    /// For `incomplete`: the fields the owner still has to give.
    pub missing: Vec<&'static str>,
    /// Where to finish (incomplete) or where this belongs (no match).
    pub screen: Option<Screen>,
}

fn rule_label(rule: &str) -> &'static str {
    match rule {
        "W1" => "Weight + number",
        "M1" => "Money + amount",
        "P1" => "+ number + item",
        "P2" => "Item + shopping list",
        "D1" => "Did + a scheduled item",
        "K1" => "Pause, rest or ready",
        "N1" => "What's for dinner",
        "N2" => "Something else for dinner",
        "N3" => "Not cooking + day",
        "N4" => "Dinners + shopping list",
        "N5" => "What can I eat now",
        "T1" => "Got + something on the list",
        "S1" => "Move + number",
        "S2" => "Move + number + load",
        "S3" => "Move + sets × reps",
        "S4" => "Move + time",
        "S5" => "Number for the open exercise",
        "V1" => "Had + a shake or supplement",
        "F1" => "Food list",
        "G1" => "I have + gear",
        "A1" => "I can do + number + move",
        "Y1" => "I train + days",
        "E1" => "I don't eat + foods",
        "SPLIT" => "One action per part",
        _ => "Rule",
    }
}

fn outcome(
    transcript: &str,
    status: Status,
    rule: Option<&'static str>,
    reason: String,
) -> ParseOutcome {
    ParseOutcome {
        transcript: transcript.to_owned(),
        status,
        rule,
        rule_label: rule.map(rule_label),
        reason,
        proposals: Vec::new(),
        choices: Vec::new(),
        missing: Vec::new(),
        screen: None,
    }
}

// ---- Normalisation ----

/// A number as it reads: "182.4", "10".
pub fn fmt_num(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

fn num(token: &str) -> Option<f64> {
    token
        .starts_with(|c: char| c.is_ascii_digit())
        .then(|| token.parse::<f64>().ok())
        .flatten()
        .filter(|v| v.is_finite())
}

fn word_value(word: &str) -> Option<u32> {
    Some(match word {
        "zero" => 0,
        "one" => 1,
        "two" => 2,
        "three" => 3,
        "four" => 4,
        "five" => 5,
        "six" => 6,
        "seven" => 7,
        "eight" => 8,
        "nine" => 9,
        "ten" => 10,
        "eleven" => 11,
        "twelve" => 12,
        "thirteen" => 13,
        "fourteen" => 14,
        "fifteen" => 15,
        "sixteen" => 16,
        "seventeen" => 17,
        "eighteen" => 18,
        "nineteen" => 19,
        "twenty" => 20,
        "thirty" => 30,
        "forty" => 40,
        "fifty" => 50,
        "sixty" => 60,
        "seventy" => 70,
        "eighty" => 80,
        "ninety" => 90,
        _ => return None,
    })
}

const FILLERS: &[&str] = &["um", "umm", "uh", "uhh", "okay", "ok", "just", "please"];

/// Lower-case, accents folded, hyphens split ("push-up" = "push up"), number words to digits
/// ("twenty five" → 25, "one and a half" → 1.5), fillers dropped. Numbers become canonical
/// decimal tokens ("6.40" → "6.4"); "17:30" stays a time; `$ + @ , ; :` are their own tokens.
pub fn tokenize(text: &str) -> Vec<String> {
    let folded = fold_text(text);
    let chars: Vec<char> = folded.chars().collect();
    let mut raw: Vec<String> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_ascii_digit() {
            let mut token = String::new();
            while i < chars.len() {
                let c = chars[i];
                let joins = (c == '.' || c == ':')
                    && chars.get(i + 1).is_some_and(char::is_ascii_digit)
                    && !token.is_empty();
                if c.is_ascii_digit() || joins {
                    token.push(c);
                    i += 1;
                } else {
                    break;
                }
            }
            raw.push(if token.contains(':') {
                token
            } else {
                token.parse::<f64>().map(fmt_num).unwrap_or(token)
            });
        } else if c.is_ascii_alphabetic() {
            let mut token = String::new();
            while i < chars.len() && chars[i].is_ascii_alphabetic() {
                token.push(chars[i]);
                i += 1;
            }
            raw.push(token);
        } else {
            match c {
                '$' | '+' | '@' | ',' | ';' | ':' => raw.push(c.to_string()),
                '\n' => raw.push(",".to_owned()),
                _ => {}
            }
            i += 1;
        }
    }
    // Number words.
    let mut out: Vec<String> = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let word = raw[i].as_str();
        if FILLERS.contains(&word) {
            i += 1;
            continue;
        }
        if let Some(mut value) = word_value(word) {
            i += 1;
            if (20..=90).contains(&value)
                && let Some(unit) = raw
                    .get(i)
                    .and_then(|w| word_value(w))
                    .filter(|u| (1..=9).contains(u))
            {
                value += unit;
                i += 1;
            }
            if raw.get(i).map(String::as_str) == Some("hundred") {
                value *= 100;
                i += 1;
                if let Some(rest) = raw.get(i).and_then(|w| word_value(w)) {
                    value += rest;
                    i += 1;
                }
            }
            let mut number = f64::from(value);
            if raw.get(i..i + 3).is_some_and(|w| w == ["and", "a", "half"]) {
                number += 0.5;
                i += 3;
            }
            out.push(fmt_num(number));
            continue;
        }
        if word == "half" && out.last().is_none_or(|w| num(w).is_none()) {
            out.push("0.5".to_owned());
            i += 1;
            continue;
        }
        out.push(word.to_owned());
        i += 1;
    }
    // "log" as a leading verb.
    if out.first().map(String::as_str) == Some("log") {
        out.remove(0);
    }
    out
}

/// "push ups" = "pushups" = "Push-Up"; plurals folded.
fn fold_name(name: &str) -> String {
    let key: String = name
        .to_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    singular(&key)
}

fn singular(word: &str) -> String {
    if word.ends_with("sses")
        || word.ends_with("ches")
        || word.ends_with("shes")
        || word.ends_with("xes")
    {
        word[..word.len() - 2].to_owned()
    } else if word.ends_with('s') && !word.ends_with("ss") && word.len() > 3 {
        word[..word.len() - 1].to_owned()
    } else {
        word.to_owned()
    }
}

fn starts(tokens: &[String], prefix: &[&str]) -> bool {
    tokens.len() >= prefix.len() && tokens.iter().zip(prefix).all(|(t, p)| t == p)
}

fn join(tokens: &[String]) -> String {
    tokens.join(" ")
}

const LB_WORDS: &[&str] = &["lb", "lbs", "pound", "pounds"];
const KG_WORDS: &[&str] = &["kg", "kgs", "kilo", "kilos", "kilogram", "kilograms"];
const SECOND_WORDS: &[&str] = &["s", "sec", "secs", "second", "seconds"];
const MINUTE_WORDS: &[&str] = &["min", "mins", "minute", "minutes"];
const SEPARATORS: &[&str] = &[",", ";", "and", "then", "plus"];

fn weight_unit(token: Option<&String>) -> Option<WeightUnit> {
    let token = token?.as_str();
    if LB_WORDS.contains(&token) {
        Some(WeightUnit::Lb)
    } else if KG_WORDS.contains(&token) {
        Some(WeightUnit::Kg)
    } else {
        None
    }
}

// ---- Proposals ----

struct Draft {
    tool: &'static str,
    input: Map<String, Value>,
    line: String,
    reason: String,
    assumptions: Vec<String>,
    numbers: Vec<NumberSource>,
}

impl Draft {
    fn new(tool: &'static str, line: String, reason: String) -> Self {
        Self {
            tool,
            input: Map::new(),
            line,
            reason,
            assumptions: Vec::new(),
            numbers: Vec::new(),
        }
    }

    fn set(&mut self, field: &str, value: Value) {
        self.input.insert(field.to_owned(), value);
    }

    fn number(&mut self, field: &str, value: f64, source: Provenance, detail: impl Into<String>) {
        let rendered = if field.ends_with("Cents") || field == "reps" || field == "durationSec" {
            json!(value as i64)
        } else {
            json!(value)
        };
        self.input.insert(field.to_owned(), rendered);
        self.cite(field, value, source, detail);
    }

    fn cite(&mut self, field: &str, value: f64, source: Provenance, detail: impl Into<String>) {
        self.numbers.push(NumberSource {
            field: field.to_owned(),
            value: fmt_num(value),
            source,
            detail: detail.into(),
        });
    }

    fn done(self) -> Proposal {
        let tier = spec(self.tool).map_or(Tier::Log, |spec| spec.tier);
        Proposal {
            tool: self.tool,
            tier: tier.number(),
            tier_name: tier,
            input: Value::Object(self.input),
            line: self.line,
            reason: self.reason,
            assumptions: self.assumptions,
            numbers: self.numbers,
            saved_as: None,
        }
    }
}

fn matched(
    transcript: &str,
    rule: &'static str,
    reason: String,
    proposals: Vec<Proposal>,
) -> ParseOutcome {
    ParseOutcome {
        proposals,
        ..outcome(transcript, Status::Match, Some(rule), reason)
    }
}

fn incomplete(
    transcript: &str,
    rule: &'static str,
    reason: String,
    missing: &[&'static str],
    to: Screen,
) -> ParseOutcome {
    ParseOutcome {
        missing: missing.to_vec(),
        screen: Some(to),
        ..outcome(transcript, Status::Incomplete, Some(rule), reason)
    }
}

fn kg_to_lb(kg: f64) -> f64 {
    (kg * KG_TO_LB * 10.0).round() / 10.0
}

fn money_text(cents: i64) -> String {
    format!("${}.{:02}", cents / 100, cents % 100)
}

// ---- W1: body weight ----

fn rule_weight(t: &[String], transcript: &str) -> Option<ParseOutcome> {
    const CUES: &[&[&str]] = &[
        &["my", "weight", "is"],
        &["my", "weight"],
        &["weight", "is"],
        &["weight"],
        &["weighed", "in", "at"],
        &["weighed", "in"],
        &["weighed", "at"],
        &["weighed"],
        &["i", "weighed", "in", "at"],
        &["i", "weighed", "in"],
        &["i", "weighed"],
        &["i", "weigh"],
        &["weigh", "in", "at"],
        &["weigh", "in"],
        &["weighing"],
    ];
    let cue = CUES.iter().find(|cue| starts(t, cue))?;
    let rest = &t[cue.len()..];
    let body = screen("Log weight", "/train/body#weigh");
    let (value, unit) = match rest {
        [n] => (num(n), None),
        [n, unit] => (num(n), Some(weight_unit(Some(unit))?)),
        [] => (None, None),
        _ => return None,
    };
    let Some(value) = value else {
        return Some(incomplete(
            transcript,
            "W1",
            "No weight was said.".into(),
            &["weightLb"],
            body,
        ));
    };
    let mut draft = Draft::new("log_body_weight", String::new(), String::new());
    let weight_lb = if unit == Some(WeightUnit::Kg) {
        let lb = kg_to_lb(value);
        let detail = format!("{} kg is {} lb", fmt_num(value), fmt_num(lb));
        draft.assumptions.push(detail.clone());
        draft.number("weightLb", lb, Provenance::Conversion, detail);
        lb
    } else {
        draft.number("weightLb", value, Provenance::Text, "said");
        value
    };
    if !(1.0..=1500.0).contains(&weight_lb) {
        return Some(incomplete(
            transcript,
            "W1",
            format!("{} lb is outside 1–1500 lb.", fmt_num(weight_lb)),
            &["weightLb"],
            body,
        ));
    }
    draft.line = format!("Log body weight: {} lb", fmt_num(weight_lb));
    draft.reason = "Rule W1: a weigh-in word and one number.".into();
    Some(matched(
        transcript,
        "W1",
        draft.reason.clone(),
        vec![draft.done()],
    ))
}

// ---- M1: cash expense ----

const MONEY_WORDS: &[&str] = &["dollar", "dollars", "buck", "bucks"];

/// The amount in cents from tokens at `i` (after a money cue), and the index after it.
/// "6.4" → 640; "6 40" or "6 dollars 40" → 640 ("six forty"); "20 dollars" → 2000.
fn amount_at(t: &[String], mut i: usize) -> Option<(i64, usize, String)> {
    let first = t.get(i)?;
    let value = num(first)?;
    let decimals = first.split_once('.').map_or(0, |(_, d)| d.len());
    if decimals > 2 || value <= 0.0 {
        return None;
    }
    let mut cents = (value * 100.0).round() as i64;
    let mut said = first.clone();
    i += 1;
    if t.get(i).is_some_and(|w| MONEY_WORDS.contains(&w.as_str())) {
        i += 1;
    }
    if decimals == 0
        && let Some(extra) = t
            .get(i)
            .and_then(|w| num(w))
            .filter(|c| (10.0..=99.0).contains(c) && c.fract() == 0.0)
    {
        cents += extra as i64;
        said = format!("{said} {}", t[i]);
        i += 1;
        if t.get(i).is_some_and(|w| w == "cents") {
            i += 1;
        }
    }
    (cents <= 1_000_000_000).then_some((cents, i, said))
}

fn rule_money(t: &[String], transcript: &str) -> Option<ParseOutcome> {
    let start = usize::from(t.first().is_some_and(|w| w == "i"));
    let t = &t[start..];
    let (amount, rest) = if t.first().is_some_and(|w| w == "$") {
        let (cents, next, said) = amount_at(t, 1)?;
        ((cents, said), next)
    } else if t.first().is_some_and(|w| w == "spent" || w == "paid") {
        let at = 1 + usize::from(t.get(1).is_some_and(|w| w == "$"));
        let (cents, next, said) = amount_at(t, at)?;
        ((cents, said), next)
    } else if t.get(1).is_some_and(|w| MONEY_WORDS.contains(&w.as_str())) {
        let (cents, next, said) = amount_at(t, 0)?;
        ((cents, said), next)
    } else {
        return None;
    };
    let mut memo_tokens = &t[rest..];
    if memo_tokens
        .first()
        .is_some_and(|w| ["on", "at", "for"].contains(&w.as_str()))
    {
        memo_tokens = &memo_tokens[1..];
    }
    let memo = join(memo_tokens);
    let (cents, said) = amount;
    let mut draft = Draft::new(
        "add_cash_entry",
        format!(
            "Cash expense: {}{}",
            money_text(cents),
            if memo.is_empty() {
                String::new()
            } else {
                format!(" {memo}")
            }
        ),
        "Rule M1: a money cue ($, spent, paid, dollars) and an amount.".into(),
    );
    let detail = format!("{said} is {} ({cents} cents)", money_text(cents));
    draft.number("amountCents", cents as f64, Provenance::Conversion, detail);
    if !memo.is_empty() {
        draft.set("memo", json!(memo.chars().take(120).collect::<String>()));
    }
    draft
        .assumptions
        .push("Waits to sync with the budget; it isn't in any budget figure until then.".into());
    Some(matched(
        transcript,
        "M1",
        draft.reason.clone(),
        vec![draft.done()],
    ))
}

// ---- P1: pantry ----

const LOCATIONS: &[&str] = &["pantry", "fridge", "freezer"];
const COUNT_UNITS: &[&str] = &[
    "can", "jar", "tin", "package", "packet", "bag", "box", "carton", "bottle", "slice", "bunch",
    "head", "clove", "stick", "loaf", "dozen",
];

/// A unit word at the start of an item, in the coach's canonical spelling.
fn item_unit(token: &str) -> Option<String> {
    let unit = canonical_unit(token)?;
    (base_factor(&unit).is_some() || COUNT_UNITS.contains(&unit.as_str())).then_some(unit)
}

fn rule_pantry(t: &[String], transcript: &str) -> Option<ParseOutcome> {
    let (qty_at, needs_location) = if t.first().is_some_and(|w| w == "+") {
        (1, false)
    } else if t
        .first()
        .is_some_and(|w| w == "add" || w == "bought" || w == "added")
    {
        (1, true)
    } else {
        return None;
    };
    let quantity = num(t.get(qty_at)?)?;
    let mut body = &t[qty_at + 1..];
    let mut location = None;
    if let Some(at) = body
        .iter()
        .rposition(|w| w == "to" || w == "in" || w == "into")
    {
        let tail: Vec<&str> = body[at + 1..]
            .iter()
            .map(String::as_str)
            .filter(|w| *w != "the" && *w != "my")
            .collect();
        if let [loc] = tail.as_slice()
            && LOCATIONS.contains(loc)
        {
            location = Some((*loc).to_owned());
            body = &body[..at];
        }
    }
    if needs_location && location.is_none() {
        return None;
    }
    let (unit, name_tokens) = match body.first().and_then(|w| item_unit(w)) {
        Some(unit) if body.len() > 1 => (Some(unit), &body[1..]),
        _ => (None, body),
    };
    let name_tokens: Vec<String> = name_tokens.iter().filter(|w| *w != "of").cloned().collect();
    let name = join(&name_tokens);
    if name.is_empty() || name.chars().count() > 80 || !(quantity > 0.0 && quantity <= 10_000.0) {
        return None;
    }
    let location_name = location.clone().unwrap_or_else(|| "pantry".into());
    let unit_name = unit.clone().unwrap_or_else(|| "each".into());
    let mut draft = Draft::new(
        "add_pantry_item",
        format!(
            "Add to the {location_name}: {} {unit_name} {name}",
            fmt_num(quantity)
        ),
        "Rule P1: \"+\", \"add\" or \"bought\", a number and an item.".into(),
    );
    draft.set("name", json!(name));
    draft.number("quantity", quantity, Provenance::Text, "said");
    draft.set("unit", json!(unit_name));
    draft.set("location", json!(location_name));
    if unit.is_none() {
        draft
            .assumptions
            .push("Counted as \"each\" (change it on the pantry screen).".into());
    }
    if location.is_none() {
        draft.assumptions.push("Goes in the pantry.".into());
    }
    Some(matched(
        transcript,
        "P1",
        draft.reason.clone(),
        vec![draft.done()],
    ))
}

// ---- P2: shopping list ----

const RAN_OUT: &[&[&str]] = &[
    &["we", "are", "out", "of"],
    &["we", "ran", "out", "of"],
    &["i", "am", "out", "of"],
    &["i", "ran", "out", "of"],
    &["ran", "out", "of"],
    &["out", "of"],
];

/// "Add 2 cans of beans to my shopping list", or "we ran out of milk". What ran out is only
/// listed: which carton in the kitchen it was isn't known from the words.
fn rule_shopping(t: &[String], transcript: &str) -> Option<ParseOutcome> {
    let starts = |words: &[&str]| t.len() > words.len() && t.iter().zip(words).all(|(a, b)| a == b);
    let ran_out = RAN_OUT.iter().find(|cue| starts(cue));
    let body = match ran_out {
        Some(cue) => &t[cue.len()..],
        None => {
            if !t.first().is_some_and(|w| w == "add" || w == "put") {
                return None;
            }
            let at = t.iter().rposition(|w| w == "to" || w == "on")?;
            let list: Vec<&str> = t[at + 1..]
                .iter()
                .map(String::as_str)
                .filter(|w| !["the", "my", "our"].contains(w))
                .collect();
            if list != ["shopping", "list"] && list != ["grocery", "list"] {
                return None;
            }
            t.get(1..at)?
        }
    };
    let quantity = body.first().and_then(|w| num(w));
    let rest = &body[usize::from(quantity.is_some())..];
    let (unit, name) = match rest.first().and_then(|w| item_unit(w)) {
        Some(unit) if quantity.is_some() && rest.len() > 1 => (Some(unit), &rest[1..]),
        _ => (None, rest),
    };
    let name: Vec<String> = name
        .iter()
        .enumerate()
        .filter(|(at, w)| !(*at == 0 && ["of", "some", "more", "the"].contains(&w.as_str())))
        .map(|(_, w)| w.clone())
        .collect();
    let name = join(&name);
    if name.is_empty()
        || name.chars().count() > 120
        || quantity.is_some_and(|q| !(q > 0.0 && q <= 10_000.0))
    {
        return None;
    }
    let amount = quantity.map_or_else(String::new, |q| {
        let unit = unit
            .as_deref()
            .map_or_else(String::new, |unit| format!(" {unit}"));
        format!("{}{unit} ", fmt_num(q))
    });
    let mut draft = Draft::new(
        "add_shopping_item",
        format!("Shopping list: {amount}{name}"),
        "Rule P2: something for the shopping list, or something that ran out.".into(),
    );
    draft.set("name", json!(name));
    if let Some(quantity) = quantity {
        draft.number("quantity", quantity, Provenance::Text, "said");
        draft.set("unit", json!(unit.unwrap_or_else(|| "each".into())));
    }
    if ran_out.is_some() {
        draft.set("ranOut", json!(true));
        draft
            .assumptions
            .push("Only listed; mark it gone on the kitchen screen.".into());
    }
    Some(matched(
        transcript,
        "P2",
        draft.reason.clone(),
        vec![draft.done()],
    ))
}

// ---- D1: a scheduled item done ----

const DONE_CUES: &[&[&str]] = &[
    &["i", "did"],
    &["did"],
    &["i", "finished"],
    &["finished"],
    &["i", "completed"],
    &["completed"],
    &["done", "with"],
    &["done"],
];
const DONE_STOP: &[&str] = &["the", "my", "a", "an", "with", "at"];

fn area_words(area: &str) -> &'static [&'static str] {
    match area {
        "fitness" => &["workout", "training", "gym", "session"],
        "career" => &["career", "step", "follow", "up"],
        "nutrition" => &["lunch", "meal", "food"],
        "cooking" => &["dinner", "cook", "cooking"],
        "finance" => &["grocery", "groceries", "money", "check", "in"],
        _ => &[],
    }
}

fn block_words(block: &BlockRef) -> BTreeSet<String> {
    let mut words: BTreeSet<String> = fold_text(&block.title)
        .split(|c: char| !c.is_ascii_alphanumeric() && c != ':')
        .filter(|w| !w.is_empty())
        .map(singular)
        .collect();
    words.insert(block.start.to_lowercase());
    words.extend(area_words(&block.area).iter().map(|w| singular(w)));
    words
}

fn block_proposal(block: &BlockRef, evening: Option<Date>) -> Proposal {
    let (tool, input, line, mut assumptions) = match &block.known {
        Some(known) => (
            known.tool,
            known.input.clone(),
            known.line.clone(),
            Vec::new(),
        ),
        None => (
            "mark_schedule_block_done",
            json!({"id": block.id, "done": true}),
            format!("Mark done: {} ({})", block.title, block.start),
            vec![match &block.screen {
                Some(to) => format!("Only checks it off; to log the details, open {}.", to.label),
                None => "Only checks it off.".to_owned(),
            }],
        ),
    };
    let mut draft = Draft::new(
        tool,
        line,
        if evening == Some(block.day) {
            format!(
                "Rule D1: \"{}\" is still open from {}.",
                block.title,
                block.day.strftime("%A")
            )
        } else {
            format!(
                "Rule D1: \"{}\" is on today's schedule and not done.",
                block.title
            )
        },
    );
    if let Value::Object(map) = input {
        draft.input = map;
    }
    // Numbers in a stored step ("Send 2 samples") come from the schedule, not the text.
    for (field, value) in draft.input.clone() {
        if let Some(text) = value.as_str()
            && !is_id_field(&field)
        {
            for number in digit_runs(text) {
                draft.cite(&field, number, Provenance::Stored, "from the schedule");
            }
        }
    }
    draft.assumptions.append(&mut assumptions);
    draft.done()
}

fn rule_done(
    t: &[String],
    transcript: &str,
    ctx: &ParseContext<'_>,
    blocks: &[&BlockRef],
) -> Option<ParseOutcome> {
    let cue = DONE_CUES.iter().find(|cue| starts(t, cue))?;
    if blocks.is_empty() {
        return None;
    }
    let wanted: Vec<String> = t[cue.len()..]
        .iter()
        .filter(|w| !DONE_STOP.contains(&w.as_str()))
        .map(|w| singular(w))
        .collect();
    let candidates: Vec<&BlockRef> = blocks
        .iter()
        .copied()
        .filter(|block| {
            let words = block_words(block);
            wanted.iter().all(|w| words.contains(w))
        })
        .collect();
    if candidates.is_empty() {
        return None;
    }
    let picked = ctx
        .choice
        .and_then(|choice| candidates.iter().find(|b| b.id == choice))
        .or_else(|| (candidates.len() == 1).then(|| &candidates[0]));
    let Some(block) = picked else {
        return Some(ParseOutcome {
            choices: candidates
                .iter()
                .take(MAX_CHOICES)
                .map(|b| Choice {
                    kind: ChoiceKind::Block,
                    id: b.id.clone(),
                    label: format!("{} ({})", b.title, b.start),
                    in_session: false,
                })
                .collect(),
            ..outcome(
                transcript,
                Status::Ambiguous,
                Some("D1"),
                format!("{} scheduled items fit; pick one.", candidates.len()),
            )
        });
    };
    let proposal = block_proposal(block, ctx.evening);
    Some(ParseOutcome {
        screen: if block.known.is_none() {
            block.screen.clone()
        } else {
            None
        },
        ..matched(transcript, "D1", proposal.reason.clone(), vec![proposal])
    })
}

// ---- S rules: sets ----

struct Load {
    value: f64,
    unit: Option<WeightUnit>,
}

/// `(at|@|with) <w> [lb|kg]` at `i`, ending the tokens.
fn load_clause(t: &[String], i: usize) -> Option<Load> {
    if !t
        .get(i)
        .is_some_and(|w| w == "at" || w == "@" || w == "with")
    {
        return None;
    }
    let value = num(t.get(i + 1)?)?;
    match t.len() - (i + 2) {
        0 => Some(Load { value, unit: None }),
        1 => Some(Load {
            value,
            unit: Some(weight_unit(t.get(i + 2))?),
        }),
        _ => None,
    }
}

enum Effort {
    Reps(f64),
    Seconds {
        value: f64,
        said: String,
        minutes: bool,
    },
}

struct SetText<'t> {
    rule: &'static str,
    name: &'t [String],
    effort: Effort,
    load: Option<Load>,
    sets: Option<f64>,
}

fn is_name(tokens: &[String]) -> bool {
    !tokens.is_empty()
        && tokens
            .iter()
            .all(|w| w.chars().all(|c| c.is_ascii_alphabetic()))
}

fn skip_reps(t: &[String], i: usize) -> usize {
    if t.get(i)
        .is_some_and(|w| w == "reps" || w == "rep" || w == "times")
    {
        i + 1
    } else {
        i
    }
}

fn time_effort(value: f64, unit: &str) -> Option<Effort> {
    if SECOND_WORDS.contains(&unit) {
        Some(Effort::Seconds {
            value,
            said: format!("{} s", fmt_num(value)),
            minutes: false,
        })
    } else if MINUTE_WORDS.contains(&unit) {
        Some(Effort::Seconds {
            value,
            said: format!("{} min", fmt_num(value)),
            minutes: true,
        })
    } else {
        None
    }
}

fn read_set(t: &[String]) -> Option<SetText<'_>> {
    let first_num = t.iter().position(|w| num(w).is_some())?;
    // S3: <name> <k> (x|by|sets [of]) <n> [reps] [load]
    if first_num > 0 && is_name(&t[..first_num]) {
        let name = &t[..first_num];
        let k = num(&t[first_num])?;
        let mut i = first_num + 1;
        let sets_word = t.get(i).map(String::as_str);
        if matches!(sets_word, Some("x" | "by" | "sets" | "set")) {
            i += 1;
            if t.get(i).is_some_and(|w| w == "of") {
                i += 1;
            }
            if let Some(n) = t.get(i).and_then(|w| num(w)) {
                let after = skip_reps(t, i + 1);
                let load = if after == t.len() {
                    None
                } else {
                    Some(load_clause(t, after)?)
                };
                return Some(SetText {
                    rule: "S3",
                    name,
                    effort: Effort::Reps(n),
                    load,
                    sets: Some(k),
                });
            }
            return None;
        }
        // S4: <name> [for] <d> (s|min)
        if let Some(unit) = t.get(first_num + 1)
            && t.len() == first_num + 2
            && let Some(effort) = time_effort(k, unit)
        {
            let name = if name.last().is_some_and(|w| w == "for") {
                &name[..name.len() - 1]
            } else {
                name
            };
            return is_name(name).then_some(SetText {
                rule: "S4",
                name,
                effort,
                load: None,
                sets: None,
            });
        }
        // S2 / S1: <name> <n> [reps] [load]
        let after = skip_reps(t, first_num + 1);
        if after == t.len() {
            return Some(SetText {
                rule: "S1",
                name,
                effort: Effort::Reps(k),
                load: None,
                sets: None,
            });
        }
        let load = load_clause(t, after)?;
        return Some(SetText {
            rule: "S2",
            name,
            effort: Effort::Reps(k),
            load: Some(load),
            sets: None,
        });
    }
    if first_num != 0 {
        return None;
    }
    let n = num(&t[0])?;
    // S2 reversed: <w> [unit] for <n> <name>
    let unit_at = usize::from(weight_unit(t.get(1)).is_some());
    if t.get(1 + unit_at).is_some_and(|w| w == "for")
        && let Some(reps) = t.get(2 + unit_at).and_then(|w| num(w))
    {
        let after = skip_reps(t, 3 + unit_at);
        let name = &t[after..];
        return is_name(name).then_some(SetText {
            rule: "S2",
            name,
            effort: Effort::Reps(reps),
            load: Some(Load {
                value: n,
                unit: weight_unit(t.get(1)).filter(|_| unit_at == 1),
            }),
            sets: None,
        });
    }
    // S4 reversed: <d> (s|min) [of] <name>
    if let Some(effort) = t.get(1).and_then(|unit| time_effort(n, unit)) {
        let at = if t.get(2).is_some_and(|w| w == "of") {
            3
        } else {
            2
        };
        let name = &t[at..];
        return is_name(name).then_some(SetText {
            rule: "S4",
            name,
            effort,
            load: None,
            sets: None,
        });
    }
    // S1 reversed: <n> [reps] [of] <name>
    let mut at = skip_reps(t, 1);
    if t.get(at).is_some_and(|w| w == "of") {
        at += 1;
    }
    let name = &t[at..];
    is_name(name).then_some(SetText {
        rule: "S1",
        name,
        effort: Effort::Reps(n),
        load: None,
        sets: None,
    })
}

/// S5: a bare number for the exercise on screen: "12", "12 at 25", "45 seconds".
fn read_bare(t: &[String]) -> Option<SetText<'_>> {
    let n = num(t.first()?)?;
    if let Some(unit) = t.get(1)
        && t.len() == 2
        && let Some(effort) = time_effort(n, unit)
    {
        return Some(SetText {
            rule: "S5",
            name: &[],
            effort,
            load: None,
            sets: None,
        });
    }
    let after = skip_reps(t, 1);
    let load = if after == t.len() {
        None
    } else {
        Some(load_clause(t, after)?)
    };
    Some(SetText {
        rule: "S5",
        name: &[],
        effort: Effort::Reps(n),
        load,
        sets: None,
    })
}

enum Resolved<'c> {
    One(&'c ExerciseRef, Option<String>),
    Many(Vec<&'c ExerciseRef>),
    Unknown,
}

fn in_session(ctx: &ParseContext<'_>, id: &str) -> bool {
    ctx.session
        .is_some_and(|s| s.exercise_ids.iter().any(|e| e == id))
}

/// Exact name, id or alias (folded) first; otherwise exercises whose name holds every word.
fn resolve_exercise<'c>(name: &str, ctx: &ParseContext<'c>) -> Resolved<'c> {
    let key = fold_name(name);
    let exact: Vec<&ExerciseRef> = ctx
        .exercises
        .iter()
        .filter(|e| {
            fold_name(&e.name) == key
                || fold_name(&e.id) == key
                || e.aliases.iter().any(|a| fold_name(a) == key)
        })
        .collect();
    let candidates = if exact.is_empty() {
        let words: Vec<String> = name.split_whitespace().map(fold_name).collect();
        ctx.exercises
            .iter()
            .filter(|e| {
                let mut names = vec![e.name.as_str()];
                names.extend(e.aliases.iter().map(String::as_str));
                names.iter().any(|n| {
                    let have: Vec<String> = fold_text(n)
                        .split(|c: char| !c.is_ascii_alphanumeric())
                        .filter(|w| !w.is_empty())
                        .map(fold_name)
                        .collect();
                    words.iter().all(|w| have.contains(w))
                })
            })
            .collect()
    } else {
        exact
    };
    if let Some(choice) = ctx.choice
        && let Some(picked) = candidates.iter().find(|e| e.id == choice)
    {
        return Resolved::One(picked, None);
    }
    match candidates.as_slice() {
        [] => Resolved::Unknown,
        [one] => Resolved::One(one, None),
        many => {
            let ours: Vec<&&ExerciseRef> = many.iter().filter(|e| in_session(ctx, &e.id)).collect();
            if let [one] = ours.as_slice() {
                return Resolved::One(
                    one,
                    Some(format!("Picked {}: it's in your workout.", one.name)),
                );
            }
            let mut sorted = many.to_vec();
            sorted.sort_by_key(|e| (!in_session(ctx, &e.id), e.name.to_lowercase()));
            Resolved::Many(sorted)
        }
    }
}

fn set_proposals(
    set: &SetText<'_>,
    exercise: &ExerciseRef,
    ctx: &ParseContext<'_>,
    said: &str,
) -> Result<Vec<Proposal>, (String, &'static str)> {
    let mut draft = Draft::new("log_training_set", String::new(), String::new());
    draft.set("exerciseId", json!(exercise.id));
    let effort = match &set.effort {
        Effort::Reps(reps) => {
            if exercise.hold {
                return Err((
                    format!("{} is a hold: say how many seconds.", exercise.name),
                    "durationSec",
                ));
            }
            if reps.fract() != 0.0 || !(0.0..=500.0).contains(reps) {
                return Err((
                    format!(
                        "{} reps isn't a whole number from 0 to 500.",
                        fmt_num(*reps)
                    ),
                    "reps",
                ));
            }
            draft.number("reps", *reps, Provenance::Text, "said");
            format!("{} reps", fmt_num(*reps))
        }
        Effort::Seconds {
            value,
            said,
            minutes,
        } => {
            if !exercise.hold {
                return Err((
                    format!("{} is counted in reps: say how many.", exercise.name),
                    "reps",
                ));
            }
            let seconds = if *minutes { value * 60.0 } else { *value };
            if seconds.fract() != 0.0 || !(1.0..=3600.0).contains(&seconds) {
                return Err((
                    format!("{said} isn't a whole number of seconds from 1 to 3600."),
                    "durationSec",
                ));
            }
            if *minutes {
                let detail = format!("{said} is {} s", fmt_num(seconds));
                draft.assumptions.push(detail.clone());
                draft.number("durationSec", seconds, Provenance::Conversion, detail);
            } else {
                draft.number("durationSec", seconds, Provenance::Text, "said");
            }
            format!("{} s", fmt_num(seconds))
        }
    };
    let mut load_text = String::new();
    if let Some(load) = &set.load {
        let (unit, stated) = match load.unit {
            Some(unit) => (unit, true),
            None => (ctx.units, false),
        };
        // Kept in the unit it was said in; the server converts it.
        let (name, field, most) = match unit {
            WeightUnit::Lb => ("lb", "loadLb", 1500.0),
            WeightUnit::Kg => ("kg", "loadKg", 680.0),
        };
        if !(0.0..=most).contains(&load.value) {
            return Err((
                format!(
                    "{} {name} isn't a load the coach can log.",
                    fmt_num(load.value)
                ),
                field,
            ));
        }
        draft.number(field, load.value, Provenance::Text, "said");
        if !stated {
            draft
                .assumptions
                .push(format!("In {name} (your unit setting)."));
        }
        load_text = format!(" at {} {name}", fmt_num(load.value));
    }
    if let Some(session) = ctx
        .session
        .filter(|s| s.exercise_ids.contains(&exercise.id))
    {
        draft.set("workoutSessionId", json!(session.id));
    }
    let count = set.sets.unwrap_or(1.0);
    if count.fract() != 0.0 || !(1.0..=20.0).contains(&count) {
        return Err((
            format!("{} sets isn't a whole number from 1 to 20.", fmt_num(count)),
            "reps",
        ));
    }
    let resolution = if set.name.is_empty() {
        format!("{} is the exercise on screen", exercise.name)
    } else {
        format!("\"{said}\" is {} in the exercise library", exercise.name)
    };
    draft.reason = format!("Rule {}: {}.", set.rule, resolution);
    let n = count as usize;
    Ok((1..=n)
        .map(|index| {
            let mut one = Draft {
                tool: draft.tool,
                input: draft.input.clone(),
                line: if n > 1 {
                    format!(
                        "Log set {index} of {n}: {}, {effort}{load_text}",
                        exercise.name
                    )
                } else {
                    format!("Log a set: {}, {effort}{load_text}", exercise.name)
                },
                reason: draft.reason.clone(),
                assumptions: draft.assumptions.clone(),
                numbers: draft.numbers.clone(),
            };
            if n > 1 {
                one.assumptions
                    .push(format!("{n} sets said: one proposal per set."));
            }
            one.done()
        })
        .collect())
}

fn rule_set(t: &[String], transcript: &str, ctx: &ParseContext<'_>) -> Option<ParseOutcome> {
    let start = DONE_CUES
        .iter()
        .find(|cue| starts(t, cue))
        .map_or(0, |cue| cue.len());
    let t = &t[start..];
    let current = ctx
        .current_exercise
        .and_then(|id| ctx.exercises.iter().find(|e| e.id == id));
    let (set, exercise, note) = match (current, read_bare(t)) {
        (Some(exercise), Some(set)) => (set, exercise, None),
        _ => {
            let set = read_set(t)?;
            let name = join(set.name);
            match resolve_exercise(&name, ctx) {
                Resolved::One(exercise, note) => (set, exercise, note),
                Resolved::Unknown => return None,
                Resolved::Many(many) => {
                    return Some(ParseOutcome {
                        choices: many
                            .iter()
                            .take(MAX_CHOICES)
                            .map(|e| Choice {
                                kind: ChoiceKind::Exercise,
                                id: e.id.clone(),
                                label: e.name.clone(),
                                in_session: in_session(ctx, &e.id),
                            })
                            .collect(),
                        ..outcome(
                            transcript,
                            Status::Ambiguous,
                            Some(set.rule),
                            format!("{} exercises fit \"{name}\"; pick one.", many.len()),
                        )
                    });
                }
            }
        }
    };
    let said = join(set.name);
    match set_proposals(&set, exercise, ctx, &said) {
        Ok(mut proposals) => {
            if let Some(note) = note {
                for p in &mut proposals {
                    p.assumptions.insert(0, note.clone());
                }
            }
            let reason = proposals[0].reason.clone();
            Some(matched(transcript, set.rule, reason, proposals))
        }
        Err((reason, field)) => Some(incomplete(
            transcript,
            set.rule,
            reason,
            &[field],
            screen("Log a set", "/train"),
        )),
    }
}

// ---- F1: food ----

const MEALS: &[&str] = &["breakfast", "lunch", "dinner", "snack"];
const EAT_CUES: &[&[&str]] = &[
    &["i", "ate"],
    &["ate"],
    &["i", "had"],
    &["had"],
    &["eaten"],
    &["i", "eaten"],
];

struct FoodItem {
    quantity: f64,
    quantity_source: Provenance,
    quantity_detail: String,
    unit: Option<String>,
    name: String,
}

fn split_parts(t: &[String]) -> Vec<&[String]> {
    t.split(|w| SEPARATORS.contains(&w.as_str()))
        .filter(|part| !part.is_empty())
        .collect()
}

fn read_food(part: &[String]) -> Option<FoodItem> {
    let (quantity, source, detail, rest) = match part.first().map(String::as_str) {
        Some(first) if num(first).is_some() => {
            (num(first)?, Provenance::Text, "said".to_owned(), &part[1..])
        }
        Some(article @ ("a" | "an")) => (
            1.0,
            Provenance::Conversion,
            format!("\"{article}\" is 1"),
            &part[1..],
        ),
        _ => (1.0, Provenance::Assumed, "none said".to_owned(), part),
    };
    let rest = if rest.first().is_some_and(|w| w == "a" || w == "an") && rest.len() > 1 {
        &rest[1..]
    } else {
        rest
    };
    let (unit, name) = match rest.first().and_then(|w| item_unit(w)) {
        Some(unit) if rest.len() > 1 => {
            let name = if rest.get(1).is_some_and(|w| w == "of") {
                &rest[2..]
            } else {
                &rest[1..]
            };
            (Some(unit), name)
        }
        _ => (None, rest),
    };
    let name = join(name);
    (quantity > 0.0
        && !name.is_empty()
        && name.chars().count() <= 120
        && name.chars().any(|c| c.is_ascii_alphabetic()))
    .then_some(FoodItem {
        quantity,
        quantity_source: source,
        quantity_detail: detail,
        unit,
        name,
    })
}

fn food_proposal(item: &FoodItem, found: &FoodMatch, meal: Option<&str>) -> Option<Proposal> {
    let qty = fmt_num(item.quantity);
    let portion = match &item.unit {
        Some(unit) => format!("{qty} {unit}"),
        None => format!("{qty} {}", item.name),
    };
    let mut draft = Draft::new(
        "log_food",
        format!("Log food: {portion}"),
        format!(
            "Rule F1: \"{}\" has USDA nutrition ({}).",
            item.name, found.source
        ),
    );
    draft.set("name", json!(item.name));
    draft.set(
        "portion",
        json!(portion.chars().take(80).collect::<String>()),
    );
    draft.set("source", json!("foodDatabase"));
    draft.cite(
        "portion",
        item.quantity,
        item.quantity_source,
        item.quantity_detail.clone(),
    );
    if item.quantity_source == Provenance::Assumed {
        draft.assumptions.push(format!(
            "1 {} — assumed (change it before saving).",
            item.name
        ));
    }
    let detail = format!(
        "USDA FoodData Central: {}, {} g",
        found.source,
        fmt_num((found.grams * 10.0).round() / 10.0)
    );
    let mut any = false;
    for (field, value) in [
        ("calories", found.kcal),
        ("proteinG", found.protein_g),
        ("carbsG", found.carbs_g),
        ("fatG", found.fat_g),
    ] {
        if let Some(value) = value.filter(|v| v.is_finite() && *v >= 0.0 && *v <= 100_000.0) {
            draft.number(field, value.round(), Provenance::Stored, detail.clone());
            any = true;
        }
    }
    if let Some(meal) = meal {
        draft.assumptions.push(format!(
            "Said for {meal}; the diary doesn't group by meal yet."
        ));
    }
    any.then(|| draft.done())
}

const LOG_FOOD: &str = "/food#log-food";

fn rule_food(t: &[String], transcript: &str, ctx: &ParseContext<'_>) -> Option<ParseOutcome> {
    let mut rest = t;
    let mut meal = None;
    if let Some(first) = rest.first()
        && MEALS.contains(&first.as_str())
    {
        meal = Some(first.as_str());
        rest = &rest[1..];
        if rest.first().is_some_and(|w| w == ":" || w == "was") {
            rest = &rest[1..];
        }
    }
    let mut cued = meal.is_some();
    if let Some(cue) = EAT_CUES.iter().find(|cue| starts(rest, cue)) {
        rest = &rest[cue.len()..];
        cued = true;
    }
    if rest.first().is_some_and(|w| w == "for")
        && let Some(m) = rest.get(1).filter(|w| MEALS.contains(&w.as_str()))
    {
        meal = Some(m.as_str());
        rest = &rest[2..];
    }
    let items: Vec<FoodItem> = split_parts(rest)
        .into_iter()
        .map(read_food)
        .collect::<Option<_>>()?;
    if items.is_empty() {
        return cued.then(|| {
            incomplete(
                transcript,
                "F1",
                "No food was said.".into(),
                &["name"],
                screen("Log food", LOG_FOOD),
            )
        });
    }
    let mut proposals = Vec::new();
    let mut unknown = Vec::new();
    for item in &items {
        let text = match &item.unit {
            Some(unit) => format!("{} {unit} {}", fmt_num(item.quantity), item.name),
            None => format!("{} {}", fmt_num(item.quantity), item.name),
        };
        let query = FoodQuery {
            text: &text,
            quantity: item.quantity,
            unit: item.unit.as_deref(),
            name: &item.name,
        };
        match ctx
            .foods
            .food(&query)
            .and_then(|found| food_proposal(item, &found, meal))
        {
            Some(p) => proposals.push(p),
            None => unknown.push(item.name.clone()),
        }
    }
    if unknown.is_empty() {
        let reason = if proposals.len() == 1 {
            proposals[0].reason.clone()
        } else {
            format!(
                "Rule F1: {} foods, each with USDA nutrition.",
                proposals.len()
            )
        };
        return Some(matched(transcript, "F1", reason, proposals));
    }
    if !cued {
        return None;
    }
    Some(ParseOutcome {
        proposals,
        ..incomplete(
            transcript,
            "F1",
            format!(
                "No known nutrition for {}: log {} on the diary. Nothing is counted as zero.",
                unknown.join(", "),
                if unknown.len() == 1 { "it" } else { "them" }
            ),
            &["nutrition"],
            screen("Log food", LOG_FOOD),
        )
    })
}

// ---- Parse ----

fn single(t: &[String], transcript: &str, ctx: &ParseContext<'_>) -> Option<ParseOutcome> {
    let rules = |t: &[String], blocks: &[&BlockRef]| {
        rule_weight(t, transcript)
            .or_else(|| setup::rule(t, transcript, ctx))
            .or_else(|| rule_money(t, transcript))
            .or_else(|| rule_pantry(t, transcript))
            .or_else(|| rule_shopping(t, transcript))
            .or_else(|| rule_done(t, transcript, ctx, blocks))
            .or_else(|| rule_set(t, transcript, ctx))
            .or_else(|| supplement::rule(t, transcript, ctx))
            .or_else(|| rule_food(t, transcript, ctx))
    };
    match when::take(t) {
        Some((rest, _)) if rest.is_empty() => None,
        Some((rest, when::Said::Before)) => {
            // What is open from the evening the owner is still in. Which day it is doesn't matter
            // then: there is one.
            let blocks: Vec<&BlockRef> = (ctx.blocks.iter())
                .filter(|block| Some(block.day) == ctx.evening)
                .collect();
            let found = rules(&rest, &blocks).or_else(|| past_workout(&rest, transcript))?;
            Some(match found.rule {
                Some("D1") => when::as_of_now(found, ctx),
                _ => when::before(found, transcript, ctx),
            })
        }
        said => {
            let rest = said.map(|(rest, _)| rest);
            let rest = rest.as_deref().unwrap_or(t);
            let blocks: Vec<&BlockRef> = ctx.blocks.iter().collect();
            // A workout's command and the kitchen's plans are about now, so they are only looked
            // for here.
            let found = workout::rule(rest, transcript, ctx)
                .or_else(|| kitchen::rule(rest, transcript, ctx))
                .or_else(|| rules(rest, &blocks))?;
            Some(when::as_of_now(found, ctx))
        }
    }
}

/// "Did the workout yesterday", after a night: today's schedule no longer has it.
fn past_workout(t: &[String], transcript: &str) -> Option<ParseOutcome> {
    let cue = DONE_CUES.iter().find(|cue| starts(t, cue))?;
    let mut words = (t[cue.len()..].iter()).filter(|w| !DONE_STOP.contains(&w.as_str()));
    let is_workout = |w: &String| area_words("fitness").contains(&w.as_str());
    let first = words.next().is_some_and(is_workout);
    (first && words.all(is_workout)).then(|| {
        let why = "Log a workout of an earlier day from its day in the week.";
        when::elsewhere(transcript, "D1", why, Some(when::week()))
    })
}

/// A screen or area the words clearly name, for text no rule matched. `strong` words name it on
/// their own ("pantry", "my workout"); the rest only after "open", "show", "go to" or "my"
/// ("open food"). Activity words ("call", "spent", "ate", "gym") never pick a screen.
const SCREEN_NAMES: &[(&[&str], bool, &str, &str)] = &[
    (
        &["pantry", "fridge", "freezer"],
        true,
        "Pantry",
        "/food/pantry",
    ),
    (&["workout"], true, "Today's workout", "/train/workout"),
    (&["money", "budget"], true, "Money", "/money"),
    (&["career"], true, "Career", "/career"),
    (&["schedule", "agenda"], true, "Today", "/"),
    (&["nutrition"], true, "Food", "/food"),
    (&["train", "training", "fitness"], false, "Train", "/train"),
    (&["food", "diary"], false, "Food", "/food"),
    (&["weight"], false, "Log weight", "/train/body#weigh"),
    (&["jobs", "leads"], false, "Career", "/career"),
    (&["today"], false, "Today", "/"),
];

fn named_screen(t: &[String]) -> Option<Screen> {
    let words: Vec<&str> = t.iter().map(String::as_str).collect();
    let pointed = |i: usize| {
        i > 0 && ["open", "show", "my"].contains(&words[i - 1])
            || i > 1 && words[i - 2..i] == ["go", "to"]
    };
    SCREEN_NAMES
        .iter()
        .find_map(|(names, strong, label, href)| {
            words
                .iter()
                .enumerate()
                .any(|(i, w)| names.contains(w) && (*strong || pointed(i)))
                .then(|| screen(label, href))
        })
}

pub fn parse(text: &str, ctx: &ParseContext<'_>) -> ParseOutcome {
    let transcript = text.trim();
    let t = tokenize(transcript);
    if t.is_empty() {
        return outcome(transcript, Status::NoMatch, None, "Nothing to read.".into());
    }
    if let Some(found) = single(&t, transcript, ctx) {
        return found;
    }
    let parts = split_parts(&t);
    if parts.len() > 1 {
        let mut proposals = Vec::new();
        for part in &parts {
            match single(part, transcript, ctx) {
                Some(found) if found.status == Status::Match => proposals.extend(found.proposals),
                _ => {
                    return ParseOutcome {
                        screen: named_screen(&t),
                        ..outcome(
                            transcript,
                            Status::NoMatch,
                            None,
                            format!(
                                "Couldn't split this: \"{}\" didn't match a rule.",
                                join(part)
                            ),
                        )
                    };
                }
            }
        }
        return matched(
            transcript,
            "SPLIT",
            format!("{} parts, each matched a rule.", parts.len()),
            proposals,
        );
    }
    ParseOutcome {
        screen: named_screen(&t),
        ..outcome(transcript, Status::NoMatch, None, "No rule matched.".into())
    }
}

// ---- Provenance check (also used by the server's tests) ----

pub fn is_id_field(field: &str) -> bool {
    matches!(
        field,
        "id" | "requestId"
            | "exerciseId"
            | "workoutSessionId"
            | "leadId"
            | "recipeId"
            | "day"
            | "spentOn"
    )
}

/// The numbers in a list of objects, less the count 1 that "a" says.
fn nested_numbers(items: &[Value]) -> Vec<f64> {
    items
        .iter()
        .filter_map(Value::as_object)
        .flatten()
        .filter(|(field, value)| !(*field == "count" && **value == json!(1)))
        .filter_map(|(_, value)| value.as_f64())
        .collect()
}

fn digit_runs(text: &str) -> Vec<f64> {
    let mut out = Vec::new();
    let mut current = String::new();
    for c in text.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_digit() || (c == '.' && !current.is_empty()) {
            current.push(c);
        } else if !current.is_empty() {
            if let Ok(value) = current.trim_end_matches('.').parse::<f64>() {
                out.push(value);
            }
            current.clear();
        }
    }
    out
}

/// Checks the "no invented numbers" rule for one outcome: every number in a proposal's input
/// (numbers, and digits inside its text fields) is cited in `numbers`, and every cited number
/// is in the text, an exact conversion of a number in the text, the labelled food default,
/// or stored data. Returns the violations.
pub fn unsourced_numbers(outcome: &ParseOutcome) -> Vec<String> {
    let said: BTreeSet<String> = tokenize(&outcome.transcript)
        .into_iter()
        .filter(|w| num(w).is_some())
        .collect();
    let mut problems = Vec::new();
    for proposal in &outcome.proposals {
        let Some(input) = proposal.input.as_object() else {
            continue;
        };
        for (field, value) in input {
            if is_id_field(field) {
                continue;
            }
            // Digits inside text the owner wrote (a name, a memo) may be the text's own.
            let (values, in_text_ok) = match value {
                Value::Number(n) => (n.as_f64().into_iter().collect(), false),
                Value::String(s) => (digit_runs(s), true),
                Value::Array(items) => (nested_numbers(items), false),
                _ => (Vec::new(), false),
            };
            for v in values {
                let rendered = fmt_num(v);
                let cited = proposal
                    .numbers
                    .iter()
                    .any(|n| n.field == *field && n.value == rendered);
                let in_text = said.contains(&rendered)
                    || digit_runs(&outcome.transcript)
                        .iter()
                        .any(|d| fmt_num(*d) == rendered);
                if !cited && !(in_text_ok && in_text) {
                    problems.push(format!(
                        "{}.{field} = {rendered} has no source",
                        proposal.tool
                    ));
                }
            }
        }
        for cited in &proposal.numbers {
            let ok = match cited.source {
                Provenance::Text => said.contains(&cited.value),
                Provenance::Conversion => {
                    tokenize(&cited.detail).iter().any(|w| said.contains(w))
                        || cited.detail.starts_with("\"a")
                }
                Provenance::Assumed => cited.value == "1" && cited.field == "portion",
                Provenance::Stored => !cited.detail.is_empty(),
            };
            if !ok {
                problems.push(format!(
                    "{}.{} = {} ({:?}: {}) isn't backed by the text",
                    proposal.tool, cited.field, cited.value, cited.source, cited.detail
                ));
            }
        }
    }
    problems
}
