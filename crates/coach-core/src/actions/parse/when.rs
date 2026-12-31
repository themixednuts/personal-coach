//! When something was, as the owner says it: "last night", "yesterday", "tonight".
//!
//! Nothing is moved to another day by itself. What is happening now is saved as of now. After
//! midnight and before the owner slept, "yesterday" can be the evening they are still in or the
//! day before it, so it is asked. Every proposal then says the date and time it will be saved with.

use jiff::{ToSpan, civil::Date};
use serde_json::json;

use super::{
    Choice, ChoiceKind, LOG_FOOD, ParseContext, ParseOutcome, SavedAs, Screen, Status, outcome,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Said {
    Now,
    Before,
}

/// The longer ones first, as they hold the shorter.
const PHRASES: &[(&[&str], Said)] = &[
    (&["yesterday", "morning"], Said::Before),
    (&["yesterday", "afternoon"], Said::Before),
    (&["yesterday", "evening"], Said::Before),
    (&["yesterday", "night"], Said::Before),
    (&["last", "night"], Said::Before),
    (&["last", "evening"], Said::Before),
    (&["yesterday"], Said::Before),
    (&["this", "morning"], Said::Now),
    (&["this", "afternoon"], Said::Now),
    (&["this", "evening"], Said::Now),
    (&["tonight"], Said::Now),
    (&["today"], Said::Now),
    (&["just", "now"], Said::Now),
];

/// The text without the words for when, and what they say. "Last night's workout", which is read
/// as "last nights workout", has them too.
pub(super) fn take(t: &[String]) -> Option<(Vec<String>, Said)> {
    let (at, words, said) = (0..t.len()).find_map(|at| {
        let (words, said) = PHRASES.iter().find(|(words, _)| {
            let is = |(here, word): (&String, &&str)| {
                here == word || here.strip_suffix('s') == Some(word)
            };
            (t.get(at..at + words.len())).is_some_and(|here| here.iter().zip(*words).all(is))
        })?;
        Some((at, words.len(), *said))
    })?;
    let mut after = &t[at + words..];
    let is_pause = |word: &String| word == "," || word == ":";
    // "Last night, 2 eggs" and "2 eggs, last night".
    if at == 0 && after.first().is_some_and(is_pause) {
        after = &after[1..];
    }
    let mut before = &t[..at];
    if after.is_empty() && before.last().is_some_and(is_pause) {
        before = &before[..before.len() - 1];
    }
    Some(([before, after].concat(), said))
}

fn day_text(day: Date) -> String {
    day.strftime("%a, %b %-d").to_string()
}

/// What is saved with the moment it is logged at.
const TIMED: &[&str] = &[
    "log_food",
    "log_supplement",
    "log_body_weight",
    "log_training_set",
    "complete_career_step",
];

pub(super) fn as_of_now(mut found: ParseOutcome, ctx: &ParseContext<'_>) -> ParseOutcome {
    for proposal in &mut found.proposals {
        let timed = TIMED.contains(&proposal.tool);
        if timed || proposal.tool == "add_cash_entry" {
            proposal.saved_as = Some(SavedAs {
                day: ctx.now.date(),
                time: timed.then(|| ctx.now.strftime("%H:%M").to_string()),
            });
        }
    }
    found
}

/// What was read, for a day before today.
pub(super) fn before(
    mut found: ParseOutcome,
    transcript: &str,
    ctx: &ParseContext<'_>,
) -> ParseOutcome {
    let yesterday = ctx.now.date().saturating_sub(1.day());
    let could_be = match ctx.evening {
        Some(evening) => vec![evening, evening.saturating_sub(1.day())],
        None => vec![yesterday],
    };
    let chosen = could_be
        .iter()
        .find(|day| ctx.choice == Some(day.to_string().as_str()) || could_be.len() == 1);
    let rule = found.rule;
    for proposal in &mut found.proposals {
        let field = match proposal.tool {
            "log_food" => "day",
            "add_cash_entry" => "spentOn",
            "log_body_weight" => {
                let why =
                    "A weight gets the time you log it, so it can't be put on an earlier day.";
                return elsewhere(transcript, "W1", why, None);
            }
            "log_supplement" => {
                let why = "A shake or supplement gets the time you log it, so it can't be put on an earlier day.";
                return elsewhere(transcript, "V1", why, None);
            }
            "log_training_set" => {
                let why = "Log a workout of an earlier day from its day in the week.";
                return elsewhere(transcript, "S1", why, Some(week()));
            }
            // A list, the kitchen or the setup: only what is there now counts.
            _ => continue,
        };
        let Some(day) = chosen else {
            return which_day(transcript, rule, &could_be);
        };
        if let Some(input) = proposal.input.as_object_mut() {
            input.insert(field.to_owned(), json!(day.to_string()));
        }
        proposal.saved_as = Some(SavedAs {
            day: *day,
            time: None,
        });
    }
    // A food without known nutrition is logged by hand, on that day's page.
    if let Some(screen) = (found.screen.as_mut()).filter(|screen| screen.href == LOG_FOOD) {
        let Some(day) = chosen else {
            return which_day(transcript, rule, &could_be);
        };
        screen.href = format!("/food?day={day}#log-food");
    }
    found
}

pub(super) fn which_day(
    transcript: &str,
    rule: Option<&'static str>,
    could_be: &[Date],
) -> ParseOutcome {
    let choice = |day: &Date| Choice {
        kind: ChoiceKind::Day,
        id: day.to_string(),
        label: day_text(*day),
        in_session: false,
    };
    ParseOutcome {
        choices: could_be.iter().map(choice).collect(),
        ..outcome(
            transcript,
            Status::Ambiguous,
            rule,
            "You haven't slept since, so it can be either day.".into(),
        )
    }
}

pub(super) fn week() -> Screen {
    super::screen("Week", "/week")
}

/// Understood, but not for this place.
pub(super) fn elsewhere(
    transcript: &str,
    rule: &'static str,
    why: &str,
    screen: Option<Screen>,
) -> ParseOutcome {
    ParseOutcome {
        screen,
        ..outcome(transcript, Status::Incomplete, Some(rule), why.to_owned())
    }
}
