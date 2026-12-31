//! K1: pause, go on, rest and ready, said during a workout. The whole text has to be the command.

use serde_json::json;

use super::{Draft, ParseContext, ParseOutcome, matched};

const FILLER: &[&str] = &["the", "my", "a", "i", "im", "i'm", "am", "now"];

const COMMANDS: &[(&[&str], &str, &str)] = &[
    (
        &["pause", "pause workout"],
        "pause_workout",
        "Pause the workout",
    ),
    (
        &[
            "go on",
            "resume",
            "resume workout",
            "continue",
            "continue workout",
            "unpause",
        ],
        "resume_workout",
        "Go on with the workout",
    ),
    (&["rest", "start rest"], "start_rest", "Start a rest"),
    (
        &[
            "ready",
            "end rest",
            "stop rest",
            "skip rest",
            "done resting",
        ],
        "end_rest",
        "End the rest",
    ),
];

pub(super) fn rule(t: &[String], transcript: &str, ctx: &ParseContext<'_>) -> Option<ParseOutcome> {
    let session = ctx.session?;
    let words: Vec<&str> = t
        .iter()
        .map(String::as_str)
        .filter(|word| !FILLER.contains(word))
        .collect();
    let said = words.join(" ");
    let (_, tool, line) = COMMANDS
        .iter()
        .find(|(phrases, ..)| phrases.contains(&said.as_str()))?;
    let reason = "Rule K1: a command for the workout in progress.";
    let mut draft = Draft::new(tool, (*line).to_owned(), reason.into());
    draft.set("workoutSessionId", json!(session.id));
    Some(matched(transcript, "K1", reason.into(), vec![draft.done()]))
}
