//! What the owner says about themselves rather than what they did: G1 gear, A1 strength now,
//! Y1 training days and E1 foods to leave out. Each needs its own opening words and a full match,
//! so "I have 2 eggs" is still food.

use serde_json::{Value, json};

use super::{
    Draft, ParseContext, ParseOutcome, Provenance, SEPARATORS, WeightUnit, fmt_num, fold_name,
    incomplete, join, matched, num, screen, starts, weight_unit,
};

/// A name, folded and singular, its id, and what it is called back.
const GEAR: &[(&str, &str, &str)] = &[
    ("kettlebell", "kettlebell", "kettlebell"),
    ("bell", "kettlebell", "kettlebell"),
    ("dumbbell", "dumbbells", "dumbbells"),
    ("dumbell", "dumbbells", "dumbbells"),
    ("barbell", "barbell", "barbell"),
    ("ezbar", "ezBar", "EZ bar"),
    ("plate", "plates", "plates"),
    ("weightedvest", "weightedVest", "weighted vest"),
    ("weightvest", "weightedVest", "weighted vest"),
    ("band", "bands", "bands"),
    ("resistanceband", "bands", "bands"),
    ("bench", "bench", "bench"),
    ("sturdychair", "sturdyChair", "sturdy chair"),
    ("chair", "sturdyChair", "sturdy chair"),
    ("pullupbar", "pullUpBar", "pull-up bar"),
    ("chinupbar", "pullUpBar", "pull-up bar"),
    ("squatrack", "squatRack", "squat rack"),
    ("yogamat", "yogaMat", "yoga mat"),
    ("mat", "yogaMat", "yoga mat"),
    ("medicineball", "medicineBall", "medicine ball"),
    ("exerciseball", "exerciseBall", "exercise ball"),
    ("foamroller", "foamRoll", "foam roller"),
];
const WEIGHED: &[&str] = &[
    "kettlebell",
    "dumbbells",
    "barbell",
    "ezBar",
    "plates",
    "weightedVest",
];

const DAYS: &[(&str, &str)] = &[
    ("monday", "mon"),
    ("tuesday", "tue"),
    ("wednesday", "wed"),
    ("thursday", "thu"),
    ("friday", "fri"),
    ("saturday", "sat"),
    ("sunday", "sun"),
];

/// Words for the groups `crate::diet` knows; anything else is a food by name.
const FOOD_GROUPS: &[(&str, &str)] = &[
    ("peanut", "peanuts"),
    ("nut", "treeNuts"),
    ("treenut", "treeNuts"),
    ("dairy", "milk"),
    ("milk", "milk"),
    ("egg", "eggs"),
    ("fish", "fish"),
    ("shellfish", "shellfish"),
    ("gluten", "gluten"),
    ("wheat", "gluten"),
    ("soy", "soy"),
    ("sesame", "sesame"),
    ("meat", "meat"),
    ("pork", "pork"),
    ("beef", "beef"),
    ("alcohol", "alcohol"),
];

fn after<'t>(t: &'t [String], cues: &[&[&str]]) -> Option<&'t [String]> {
    let cue = cues.iter().find(|cue| starts(t, cue))?;
    Some(&t[cue.len()..])
}

fn parts(t: &[String]) -> impl DoubleEndedIterator<Item = &[String]> {
    t.split(|word| SEPARATORS.contains(&word.as_str()))
        .filter(|part| !part.is_empty())
}

pub(super) fn rule(t: &[String], transcript: &str, ctx: &ParseContext<'_>) -> Option<ParseOutcome> {
    gear(t, transcript, ctx)
        .or_else(|| ability(t, transcript))
        .or_else(|| days(t, transcript))
        .or_else(|| foods(t, transcript))
}

/// One part of a gear list: "two 35 lb kettlebells", "a 53", "a pull up bar".
struct Piece {
    gear: Option<(&'static str, &'static str)>,
    weight: Option<f64>,
    unit: Option<WeightUnit>,
    count: Option<f64>,
}

fn piece(part: &[String]) -> Option<Piece> {
    let (one, mut rest) = match part {
        [first, rest @ ..] if ["a", "an", "one"].contains(&first.as_str()) => (true, rest),
        _ => (false, part),
    };
    let mut numbers = Vec::new();
    let mut unit = None;
    while let [first, more @ ..] = rest {
        if let Some(value) = num(first)
            && unit.is_none()
        {
            numbers.push(value);
        } else if unit.is_none() && !numbers.is_empty() && weight_unit(Some(first)).is_some() {
            unit = weight_unit(Some(first));
        } else {
            break;
        }
        rest = more;
    }
    let gear = if rest.is_empty() {
        None
    } else {
        let name = fold_name(&join(rest));
        let (_, id, label) = GEAR.iter().find(|(known, ..)| *known == name)?;
        Some((*id, *label))
    };
    let weighed = gear.is_none_or(|(id, _)| WEIGHED.contains(&id));
    let (count, weight) = match numbers[..] {
        [] => (one.then_some(1.0), None),
        // "2 dumbbells" is a count and "a 35 kettlebell" a weight. "35 kettlebells" could be
        // either, so it isn't read.
        [value] if one || unit.is_some() => (one.then_some(1.0), Some(value)),
        [value] if gear.is_none() => (None, Some(value)),
        [_] => return None,
        [count, weight] if !one => (Some(count), Some(weight)),
        _ => return None,
    };
    let whole = count.is_none_or(|count| count.fract() == 0.0 && (1.0..=40.0).contains(&count));
    if !whole || weight.is_some_and(|w| !weighed || !(0.5..=300.0).contains(&w)) {
        return None;
    }
    Some(Piece {
        gear,
        weight,
        unit,
        count,
    })
}

fn gear(t: &[String], transcript: &str, ctx: &ParseContext<'_>) -> Option<ParseOutcome> {
    let rest = after(
        t,
        &[
            &["i", "have"],
            &["i", "ve", "got"],
            &["i", "got"],
            &["i", "own"],
        ],
    )?;
    // "a 35 and a 53 lb kettlebell": what and in which unit comes with the last one.
    let mut pieces: Vec<Piece> = parts(rest).map(piece).collect::<Option<_>>()?;
    let mut last: (Option<(&str, &str)>, Option<WeightUnit>) = (None, None);
    for piece in pieces.iter_mut().rev() {
        if piece.gear.is_none() {
            piece.gear = last.0;
            piece.unit = piece.unit.or(last.1);
        }
        last = (piece.gear, piece.unit);
    }
    if pieces.is_empty() {
        return None;
    }

    let mut drafts: Vec<(Draft, Vec<Value>, Vec<String>, &str)> = Vec::new();
    for piece in &pieces {
        let (id, label) = piece.gear?;
        let at = drafts
            .iter()
            .position(|(draft, ..)| draft.input["gear"] == id)
            .unwrap_or_else(|| {
                let mut draft = Draft::new(
                    "set_gear",
                    String::new(),
                    "Rule G1: gear the owner has.".into(),
                );
                draft.set("gear", json!(id));
                draft.set("have", json!(true));
                drafts.push((draft, Vec::new(), Vec::new(), label));
                drafts.len() - 1
            });
        let (draft, weights, said, _) = &mut drafts[at];
        let Some(weight) = piece.weight else { continue };
        let unit = piece.unit.unwrap_or(ctx.units);
        let unit_word = if unit == WeightUnit::Kg { "kg" } else { "lb" };
        if piece.unit.is_none() {
            draft
                .assumptions
                .push(format!("{} read as {unit_word}", fmt_num(weight)));
        }
        draft.cite("weights", weight, Provenance::Text, "said");
        let mut size = json!({ "weight": weight, "unit": unit_word });
        let mut text = format!("{} {unit_word}", fmt_num(weight));
        if let Some(count) = piece.count {
            size["count"] = json!(count as i64);
            if count > 1.0 {
                draft.cite("weights", count, Provenance::Text, "said");
                text = format!("{} x {text}", fmt_num(count));
            }
        }
        weights.push(size);
        said.push(text);
    }
    let proposals = drafts
        .into_iter()
        .map(|(mut draft, weights, said, label)| {
            draft.line = if said.is_empty() {
                format!("Your gear: {label}")
            } else {
                format!("Your gear: {label}, {}", said.join(", "))
            };
            if !weights.is_empty() {
                draft.set("weights", json!(weights));
            }
            draft.done()
        })
        .collect();
    Some(matched(
        transcript,
        "G1",
        "Rule G1: gear the owner has.".into(),
        proposals,
    ))
}

fn ability(t: &[String], transcript: &str) -> Option<ParseOutcome> {
    let rest = after(t, &[&["i", "can", "do"], &["i", "can", "only", "do"]])?;
    let rest = rest
        .strip_suffix(&["in".to_owned(), "a".to_owned(), "row".to_owned()][..])
        .unwrap_or(rest);
    let (count, name) = match rest {
        [n, name @ ..] if num(n).is_some() => (num(n), name),
        name => (None, name),
    };
    let (field, label) = match fold_name(&join(name)).as_str() {
        "pullup" => ("pullUps", "pull-ups"),
        "pushup" => ("pushUps", "push-ups"),
        _ => return None,
    };
    let reason = "Rule A1: how many in a row.";
    let Some(count) = count.filter(|n| n.fract() == 0.0 && *n <= 500.0) else {
        return Some(incomplete(
            transcript,
            "A1",
            "No whole number was said.".into(),
            &[field],
            screen("Strength now", "/train/setup/ability?from=setup"),
        ));
    };
    let mut draft = Draft::new(
        "set_training_profile",
        format!("In a row: {} {label}", fmt_num(count)),
        reason.into(),
    );
    draft.set(field, json!(count as i64));
    draft.cite(field, count, Provenance::Text, "said");
    Some(matched(transcript, "A1", reason.into(), vec![draft.done()]))
}

fn days(t: &[String], transcript: &str) -> Option<ParseOutcome> {
    let rest = after(
        t,
        &[
            &["i", "train", "on"],
            &["i", "train"],
            &["i", "work", "out", "on"],
            &["i", "work", "out"],
        ],
    )?;
    let words: Vec<&str> = parts(rest).flatten().map(String::as_str).collect();
    let mut chosen = Vec::new();
    for word in &words {
        let word = word.strip_suffix('s').unwrap_or(word);
        let (name, id) = DAYS.iter().find(|(name, id)| {
            *name == word || *id == word || (word.len() > 3 && name.starts_with(word))
        })?;
        if !chosen.contains(&(*id, *name)) {
            chosen.push((*id, *name));
        }
    }
    if chosen.is_empty() {
        return None;
    }
    let ids: Vec<&str> = chosen.iter().map(|(id, _)| *id).collect();
    let names: Vec<&str> = chosen.iter().map(|(_, name)| *name).collect();
    let reason = "Rule Y1: training days.";
    let mut draft = Draft::new(
        "set_training_profile",
        format!("Training days: {}", names.join(", ")),
        reason.into(),
    );
    draft.set("days", json!(ids));
    Some(matched(transcript, "Y1", reason.into(), vec![draft.done()]))
}

fn foods(t: &[String], transcript: &str) -> Option<ParseOutcome> {
    let rest = after(
        t,
        &[
            &["i", "don", "t", "eat"],
            &["i", "dont", "eat"],
            &["i", "do", "not", "eat"],
            &["i", "never", "eat"],
            &["i", "m", "allergic", "to"],
            &["im", "allergic", "to"],
            &["i", "am", "allergic", "to"],
        ],
    )?;
    let names: Vec<String> = parts(rest)
        .flat_map(|part| part.split(|word| word == "or"))
        .filter(|part| !part.is_empty())
        .map(|part| {
            let name = join(part);
            let key = fold_name(&name);
            FOOD_GROUPS
                .iter()
                .find(|(word, _)| *word == key)
                .map_or(name, |(_, id)| (*id).to_owned())
        })
        .collect();
    let ok = |name: &String| (1..=40).contains(&name.len()) && name.split(' ').count() <= 3;
    if names.is_empty() || !names.iter().all(ok) {
        return None;
    }
    let reason = "Rule E1: foods the owner doesn't eat.";
    let mut draft = Draft::new(
        "set_avoided_foods",
        format!("Leave out of suggestions: {}", join(rest)),
        reason.into(),
    );
    draft.set("add", json!(names));
    Some(matched(transcript, "E1", reason.into(), vec![draft.done()]))
}
