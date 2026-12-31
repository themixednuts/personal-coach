//! V1: "had my shake", "took 5 g creatine". Only what the owner keeps under Shakes and
//! supplements; anything else they had is a food (F1).

use serde_json::json;

use super::{
    Choice, ChoiceKind, Draft, ParseContext, ParseOutcome, Provenance, Status, SupplementRef,
    fmt_num, fold_name, join, matched, num, outcome, starts,
};
use crate::supplements::MAX_SERVINGS;
use crate::units::{Quantity, canonical_unit};

const CUES: &[&[&str]] = &[
    &["i", "had"],
    &["had"],
    &["i", "drank"],
    &["drank"],
    &["i", "took"],
    &["took"],
    &["i", "have", "taken"],
    &["taken"],
    &["finished"],
];

/// Before a name, they say nothing: "my", "another".
const SMALL: &[&str] = &["my", "the", "a", "an", "some", "another", "of"];

fn from_word(t: &[String]) -> &[String] {
    let small = t.iter().take_while(|word| SMALL.contains(&word.as_str()));
    &t[small.count()..]
}

/// An amount said with it.
enum Said {
    Servings(f64),
    Amount(f64, String),
}

/// "5 g creatine", "2 protein shakes", "half a shake".
fn amount(t: &[String]) -> (Option<Said>, &[String]) {
    let Some(value) = t.first().and_then(|word| num(word)) else {
        return (None, t);
    };
    let rest = from_word(&t[1..]);
    if let Some(unit) = rest.first().filter(|_| rest.len() > 1) {
        let unit = canonical_unit(unit).unwrap_or_default();
        if ["serving", "servings"].contains(&unit.as_str()) {
            return (Some(Said::Servings(value)), from_word(&rest[1..]));
        }
        let known = crate::units::base_factor(&unit).is_some()
            || [
                "scoop", "scoops", "capsule", "capsules", "tablet", "tablets", "pill", "pills",
            ]
            .contains(&unit.as_str());
        if known {
            return (Some(Said::Amount(value, unit)), from_word(&rest[1..]));
        }
    }
    (Some(Said::Servings(value)), rest)
}

/// Which of theirs a name is: its own name, else words from it, else the kind ("shake").
fn named<'a>(name: &[String], all: &'a [SupplementRef]) -> Vec<&'a SupplementRef> {
    let said = fold_name(&join(name));
    let exact: Vec<_> = (all.iter())
        .filter(|one| fold_name(&one.name) == said)
        .collect();
    if !exact.is_empty() {
        return exact;
    }
    // "My shake" is any of them, also when only one has the word in its name.
    let shakes = || all.iter().filter(|one| one.shake).collect::<Vec<_>>();
    if ["shake", "smoothie"].contains(&said.as_str()) {
        return shakes();
    }
    let words: Vec<String> = name.iter().map(|word| fold_name(word)).collect();
    let within: Vec<_> = (all.iter())
        .filter(|one| {
            let have: Vec<String> = one.name.split_whitespace().map(fold_name).collect();
            words.iter().all(|word| have.contains(word))
        })
        .collect();
    if !within.is_empty() {
        return within;
    }
    match said.as_str() {
        "proteinshake" => shakes(),
        "supplement" => all.iter().filter(|one| !one.shake).collect(),
        _ => Vec::new(),
    }
}

/// The servings an amount in units is, of one that is kept in an amount.
fn servings(value: f64, unit: &str, one: &SupplementRef) -> Option<f64> {
    let (each, kept) = one.amount.as_ref()?;
    let same = |unit: &str| unit.trim_end_matches('s').to_owned();
    let said = if same(unit) == same(kept) {
        value
    } else {
        // To the milligram, also of a gram.
        let milli = Quantity::from_f64(value * 1000.0)?.convert(unit, kept)?;
        milli.as_f64() / 1000.0
    };
    (!each.is_zero()).then(|| said / each.as_f64())
}

pub(super) fn rule(t: &[String], transcript: &str, ctx: &ParseContext<'_>) -> Option<ParseOutcome> {
    let parts = super::split_parts(t);
    if parts.len() < 2 {
        return one(t, transcript, ctx);
    }
    // "Took creatine and vitamin D", "had my shake and 2 eggs": what was said first goes for all.
    let cue = CUES.iter().find(|cue| starts(t, cue))?;
    let mut proposals = Vec::new();
    for part in parts {
        let mut words = part.to_vec();
        if !CUES.iter().any(|cue| starts(&words, cue)) {
            words = cue.iter().map(|word| (*word).to_owned()).collect();
            words.extend_from_slice(part);
        }
        let found = one(&words, transcript, ctx)
            .or_else(|| super::rule_food(&words, transcript, ctx))
            .filter(|found| found.status == Status::Match)?;
        proposals.extend(found.proposals);
    }
    let theirs = proposals.iter().any(|one| one.tool == "log_supplement");
    theirs.then(|| {
        let reason = format!("Rule V1: {} things you had.", proposals.len());
        matched(transcript, "V1", reason, proposals)
    })
}

fn one(t: &[String], transcript: &str, ctx: &ParseContext<'_>) -> Option<ParseOutcome> {
    let cue = CUES.iter().find(|cue| starts(t, cue))?;
    let (said, name) = amount(from_word(&t[cue.len()..]));
    if name.is_empty() {
        return None;
    }
    let found = named(name, ctx.supplements);
    let one = match found.as_slice() {
        [] => return None,
        [one] => *one,
        many => match many.iter().find(|one| ctx.choice == Some(one.id.as_str())) {
            Some(one) => *one,
            None => {
                return Some(ParseOutcome {
                    choices: many
                        .iter()
                        .map(|one| Choice {
                            kind: ChoiceKind::Supplement,
                            id: one.id.clone(),
                            label: one.name.clone(),
                            in_session: false,
                        })
                        .collect(),
                    ..outcome(
                        transcript,
                        Status::Ambiguous,
                        Some("V1"),
                        format!("{} of yours fit \"{}\"; pick one.", many.len(), join(name)),
                    )
                });
            }
        },
    };
    let mut draft = Draft::new(
        "log_supplement",
        String::new(),
        format!("Rule V1: {} is one you take.", one.name),
    );
    draft.set("id", json!(one.id));
    let taken = match said {
        None => 1.0,
        Some(Said::Servings(value)) => {
            draft.number("servings", value, Provenance::Text, "said");
            value
        }
        Some(Said::Amount(value, unit)) => {
            let amount = format!("{} {unit}", fmt_num(value));
            let Some(share) = servings(value, &unit, one) else {
                return Some(super::incomplete(
                    transcript,
                    "V1",
                    format!("Can't tell what {amount} is in servings of {}.", one.name),
                    &["servings"],
                    super::screen("Shakes & supplements", "/food/supplements"),
                ));
            };
            if (share - 1.0).abs() > 1e-9 {
                let detail = format!("{amount} is {} of your usual amount", fmt_num(round(share)));
                draft.number("servings", share, Provenance::Conversion, detail.clone());
                draft.assumptions.push(detail);
            } else {
                let detail = format!("{amount} is your usual amount");
                draft.cite("servings", 1.0, Provenance::Conversion, detail);
            }
            share
        }
    };
    if !(taken > 0.0 && taken <= MAX_SERVINGS) {
        return None;
    }
    let amount = match (&one.amount, one.shake) {
        (Some((each, unit)), false) => {
            let amount = crate::supplements::number(each.as_f64() * taken);
            format!(", {amount} {unit}")
        }
        _ if (taken - 1.0).abs() < 1e-9 => String::new(),
        _ => format!(", {} servings", fmt_num(round(taken))),
    };
    draft.line = format!("Log {}{amount}", one.name);
    if let Some(at) = &one.taken_at {
        draft.assumptions.push(format!(
            "You logged it at {at} already. This is another one."
        ));
    }
    let reason = draft.reason.clone();
    Some(matched(transcript, "V1", reason, vec![draft.done()]))
}

fn round(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}
