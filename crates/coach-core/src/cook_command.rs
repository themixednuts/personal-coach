//! What a cook can say with messy hands, in cook mode: "next", "go back", "start the timer".
//!
//! Exact phrases only. The microphone hears the whole kitchen, so anything longer or unclear is
//! talk, not a command.

use serde::{Deserialize, Serialize};

use crate::recipe_identity::normalize_phrase;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum CookCommand {
    Next,
    Back,
    /// Say the step again.
    Repeat,
    StartTimer {
        /// Which one ("start the rice timer"), as said.
        name: Option<String>,
    },
    StopTimer {
        name: Option<String>,
    },
}

/// Politeness and thinking aloud around a command.
const AROUND: &[&str] = &[
    "alright", "coach", "hey", "now", "ok", "okay", "please", "right", "so", "uh", "um",
];

pub fn parse(said: &str) -> Option<CookCommand> {
    let phrase = normalize_phrase(said);
    let mut words: Vec<&str> = phrase.split(' ').filter(|word| !word.is_empty()).collect();
    while words.first().is_some_and(|word| AROUND.contains(word)) {
        words.remove(0);
    }
    while words.last().is_some_and(|word| AROUND.contains(word)) {
        words.pop();
    }
    Some(match words.join(" ").as_str() {
        "next" | "next one" | "next step" | "the next step" | "go to the next step" | "go next" => {
            CookCommand::Next
        }
        "back"
        | "go back"
        | "step back"
        | "back one step"
        | "previous"
        | "previous step"
        | "go to the previous step" => CookCommand::Back,
        "repeat" | "repeat that" | "repeat the step" | "read it again" | "say that again"
        | "say it again" | "read the step" => CookCommand::Repeat,
        "stop" | "stop it" | "stop the alarm" | "stop that" => {
            CookCommand::StopTimer { name: None }
        }
        _ => return timer(&words),
    })
}

/// "start timer", "start the rice timer", "stop the timer".
fn timer(words: &[&str]) -> Option<CookCommand> {
    let (verb, rest) = words.split_first()?;
    let (last, name) = rest.split_last()?;
    if !matches!(*last, "timer" | "timers") {
        return None;
    }
    let name = match name {
        ["the" | "a" | "my" | "that", name @ ..] => name,
        name => name,
    };
    if name.len() > 3 {
        return None;
    }
    let name = (!name.is_empty()).then(|| name.join(" "));
    match *verb {
        "start" | "set" | "begin" => Some(CookCommand::StartTimer { name }),
        "stop" | "cancel" | "end" => Some(CookCommand::StopTimer { name }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_commands_are_understood_however_politely() {
        use CookCommand::*;
        let rice = || Some("rice".to_owned());
        for (said, command) in [
            ("Next.", Next),
            ("Okay, next step please.", Next),
            ("Go back!", Back),
            ("Hey coach, repeat that", Repeat),
            ("Start the timer.", StartTimer { name: None }),
            ("Start timer", StartTimer { name: None }),
            ("Start the rice timer", StartTimer { name: rice() }),
            ("Stop.", StopTimer { name: None }),
            ("Stop the rice timer, please.", StopTimer { name: rice() }),
        ] {
            assert_eq!(parse(said), Some(command), "{said}");
        }
    }

    #[test]
    fn kitchen_talk_is_not_a_command() {
        for said in [
            "",
            "Thank you.",
            "Next time let's use less salt.",
            "What's next?",
            "Can you bring that back to me",
            "Stop eating the cheese",
            "The timer is over there",
            "Don't stop the timer",
            "Did you start the timer",
            "start the one with the really long name timer",
            "Please",
        ] {
            assert_eq!(parse(said), None, "{said}");
        }
    }
}
