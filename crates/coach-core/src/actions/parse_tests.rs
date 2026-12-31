//! Golden cases for every rule and the ambiguity policy, plus the invariants: no proposal holds
//! a number that isn't in the text (or an exact conversion of one, the labelled food default,
//! or stored data); every proposal validates against its registry schema; parsing never panics
//! and ignores case and spacing.

use jiff::civil::{Date, DateTime, date};
use serde_json::{Value, json};

use super::parse::*;
use super::registry::spec;
use crate::units::Quantity;

fn exercise(id: &str, name: &str, aliases: &[&str], hold: bool) -> ExerciseRef {
    ExerciseRef {
        id: id.into(),
        name: name.into(),
        aliases: aliases.iter().map(|a| (*a).to_owned()).collect(),
        hold,
    }
}

fn library() -> Vec<ExerciseRef> {
    vec![
        exercise("pushups", "Push-Up", &["press up"], false),
        exercise("goblet-squat", "Goblet Squat", &[], false),
        exercise("barbell-squat", "Barbell Squat", &["back squat"], false),
        exercise("dumbbell-curl", "Dumbbell Curl", &[], false),
        exercise("barbell-curl", "Barbell Curl", &[], false),
        exercise("plank", "Plank", &[], true),
        exercise("dead-hang", "Dead Hang", &[], true),
    ]
}

/// Invented foods with fixed per-unit values (test data, not nutrition facts): an egg is 50 g
/// and 72 kcal; a cup of oats is 80 g. Bananas are unknown (no single portion).
struct Foods;

impl FoodResolver for Foods {
    fn food(&self, query: &FoodQuery<'_>) -> Option<FoodMatch> {
        match (query.name, query.unit) {
            ("egg" | "eggs", None) => Some(FoodMatch {
                source: "Egg, whole, raw".into(),
                grams: 50.0 * query.quantity,
                kcal: Some(72.0 * query.quantity),
                protein_g: Some(6.3 * query.quantity),
                carbs_g: Some(0.4 * query.quantity),
                fat_g: Some(4.8 * query.quantity),
            }),
            ("oats", Some("cup")) => Some(FoodMatch {
                source: "Oats".into(),
                grams: 80.0 * query.quantity,
                kcal: Some(304.0 * query.quantity),
                protein_g: None,
                carbs_g: None,
                fat_g: None,
            }),
            _ => None,
        }
    }
}

fn blocks() -> Vec<BlockRef> {
    vec![
        BlockRef {
            id: "fitness:2026-12-10:workout".into(),
            title: "Workout · Home · 30 min".into(),
            area: "fitness".into(),
            day: date(2026, 12, 10),
            start: "All day".into(),
            known: None,
            screen: Some(Screen {
                label: "Today's workout".into(),
                href: "/train".into(),
            }),
        },
        BlockRef {
            id: "career:northwind".into(),
            title: "Northwind Freight: Send 2 samples".into(),
            area: "career".into(),
            day: date(2026, 12, 10),
            start: "10:30".into(),
            known: Some(KnownAction {
                tool: "complete_career_step",
                input: json!({"leadId": "northwind", "text": "Send 2 samples"}),
                line: "Tick off: Send 2 samples (Northwind Freight)".into(),
            }),
            screen: None,
        },
        BlockRef {
            id: "nutrition-preview:2026-12-10:lunch".into(),
            title: "Lunch: leftover lentil bowl".into(),
            area: "nutrition".into(),
            day: date(2026, 12, 10),
            start: "12:30".into(),
            known: None,
            screen: Some(Screen {
                label: "Log food".into(),
                href: "/food#log-food".into(),
            }),
        },
    ]
}

fn supplement(id: &str, name: &str, shake: bool, amount: Option<(f64, &str)>) -> SupplementRef {
    SupplementRef {
        id: id.into(),
        name: name.into(),
        shake,
        amount: amount.map(|(value, unit)| (Quantity::from_f64(value).unwrap(), unit.into())),
        taken_at: None,
    }
}

fn supplements() -> Vec<SupplementRef> {
    vec![
        supplement("s1", "Banana shake", true, None),
        supplement("s2", "Creatine monohydrate", false, Some((5.0, "g"))),
        supplement("s3", "Vitamin D", false, Some((1.0, "tablet"))),
    ]
}

struct World {
    exercises: Vec<ExerciseRef>,
    supplements: Vec<SupplementRef>,
    blocks: Vec<BlockRef>,
    session: Option<SessionRef>,
    now: DateTime,
    evening: Option<Date>,
    kitchen: Plans,
}

/// Seven evenings from the 10th, a Thursday, and a list with two kinds of onions.
struct Plans;

impl KitchenPlans for Plans {
    fn dinners(&self) -> Option<DinnersAhead> {
        let evening = |day: i8, kind, dish: Option<&str>| EveningRef {
            day: date(2026, 12, day),
            kind,
            dish: dish.map(|name| (name.to_lowercase().replace(' ', "-"), name.to_owned())),
            done: false,
        };
        let food = |id: &str, name: &str| FoodRef {
            id: id.into(),
            name: name.into(),
            about: None,
        };
        Some(DinnersAhead {
            evenings: vec![
                evening(10, EveningKind::Cook, Some("Chicken Stew")),
                evening(11, EveningKind::Cook, Some("Beef Rendang")),
                evening(12, EveningKind::Leftovers, Some("Chicken Stew")),
                evening(13, EveningKind::Out, None),
                evening(14, EveningKind::Open, None),
            ],
            to_buy: vec![food("beef", "beef"), food("coconutmilk", "coconut milk")],
        })
    }

    fn list(&self) -> Option<Vec<FoodRef>> {
        let line = |id: &str, name: &str, about: Option<&str>| FoodRef {
            id: id.into(),
            name: name.into(),
            about: about.map(str::to_owned),
        };
        Some(vec![
            line("s1", "Milk", None),
            line("s2", "chicken thighs", None),
            line("s3", "eggs", None),
            line("s4", "red onions", None),
            line("s5", "onions", Some("2")),
            line("s6", "onions", Some("1 lb")),
        ])
    }
}

impl World {
    fn new() -> Self {
        Self {
            exercises: library(),
            supplements: supplements(),
            blocks: blocks(),
            session: None,
            now: date(2026, 12, 10).at(13, 5, 0, 0),
            evening: None,
            kitchen: Plans,
        }
    }

    /// 1:30 on the 11th, and not asleep since the 10th.
    fn still_up() -> Self {
        Self {
            now: date(2026, 12, 11).at(1, 30, 0, 0),
            evening: Some(date(2026, 12, 10)),
            ..Self::new()
        }
    }

    fn parse_with(
        &self,
        text: &str,
        current: Option<&str>,
        choice: Option<&str>,
        units: WeightUnit,
    ) -> ParseOutcome {
        let ctx = ParseContext {
            exercises: &self.exercises,
            session: self.session.as_ref(),
            current_exercise: current,
            units,
            blocks: &self.blocks,
            supplements: &self.supplements,
            foods: &Foods,
            kitchen: &self.kitchen,
            now: self.now,
            evening: self.evening,
            choice,
        };
        let out = parse(text, &ctx);
        check_invariants(&out);
        out
    }

    fn parse(&self, text: &str) -> ParseOutcome {
        self.parse_with(text, None, None, WeightUnit::Lb)
    }
}

fn check_invariants(out: &ParseOutcome) {
    assert_eq!(
        unsourced_numbers(out),
        Vec::<String>::new(),
        "{}",
        out.transcript
    );
    for p in &out.proposals {
        let spec = spec(p.tool).unwrap_or_else(|| panic!("{} isn't in the registry", p.tool));
        assert_eq!(
            spec.input.validate(&p.input),
            Vec::<String>::new(),
            "{}: {}",
            out.transcript,
            p.input
        );
        assert_eq!(p.tier, spec.tier.number());
        assert!(!p.reason.is_empty() && !p.line.is_empty());
    }
    if out.status == Status::Match {
        assert!(!out.proposals.is_empty(), "{}", out.transcript);
    }
}

fn one(out: &ParseOutcome) -> (&str, &Value) {
    assert_eq!(out.status, Status::Match, "{out:#?}");
    assert_eq!(out.proposals.len(), 1, "{out:#?}");
    (out.proposals[0].tool, &out.proposals[0].input)
}

#[test]
fn sets_reps_loads_holds_and_sets_by_reps() {
    let w = World::new();
    for text in [
        "push-up 10",
        "ten pushups",
        "Push ups ten",
        "log 10 push-ups",
        "I did 10 press ups",
    ] {
        let out = w.parse(text);
        assert_eq!(
            one(&out),
            (
                "log_training_set",
                &json!({"exerciseId": "pushups", "reps": 10})
            ),
            "{text}"
        );
        assert_eq!(out.rule, Some("S1"));
    }

    let out = w.parse("goblet squat 12 at 25");
    assert_eq!(
        one(&out).1,
        &json!({"exerciseId": "goblet-squat", "reps": 12, "loadLb": 25.0})
    );
    assert_eq!(out.proposals[0].assumptions, ["In lb (your unit setting)."]);
    assert_eq!(
        out.proposals[0].line,
        "Log a set: Goblet Squat, 12 reps at 25 lb"
    );

    let out = w.parse("20 kg for 8 goblet squat");
    assert_eq!(
        one(&out).1,
        &json!({"exerciseId": "goblet-squat", "reps": 8, "loadKg": 20.0})
    );
    assert_eq!(
        out.proposals[0].line,
        "Log a set: Goblet Squat, 8 reps at 20 kg"
    );

    let in_kg = w.parse_with("back squat 5 at 100", None, None, WeightUnit::Kg);
    assert_eq!(one(&in_kg).1["loadKg"], 100.0);
    assert!(
        in_kg.proposals[0]
            .assumptions
            .contains(&"In kg (your unit setting).".to_owned())
    );

    let out = w.parse("barbell squat 3 sets of 8 at 95 lb");
    assert_eq!((out.rule, out.proposals.len()), (Some("S3"), 3));
    assert!(
        out.proposals
            .iter()
            .all(|p| p.input == json!({"exerciseId": "barbell-squat", "reps": 8, "loadLb": 95.0}))
    );
    assert_eq!(
        out.proposals[2].line,
        "Log set 3 of 3: Barbell Squat, 8 reps at 95 lb"
    );

    assert_eq!(
        one(&w.parse("plank 45 seconds")).1,
        &json!({"exerciseId": "plank", "durationSec": 45})
    );
    let out = w.parse("dead hang one minute");
    assert_eq!(
        one(&out).1,
        &json!({"exerciseId": "dead-hang", "durationSec": 60})
    );
    assert_eq!(out.proposals[0].assumptions, ["1 min is 60 s"]);
}

#[test]
fn numbers_are_never_guessed_and_ambiguity_is_never_resolved_silently() {
    let mut w = World::new();
    let hold = w.parse("plank 10");
    assert_eq!(
        (hold.status, hold.missing.as_slice()),
        (Status::Incomplete, &["durationSec"][..])
    );
    assert_eq!(hold.reason, "Plank is a hold: say how many seconds.");
    assert!(hold.proposals.is_empty());
    assert_eq!(w.parse("push-up 30 seconds").missing, ["reps"]);

    let curl = w.parse("curl 10");
    assert_eq!(curl.status, Status::Ambiguous);
    assert!(curl.proposals.is_empty(), "none picked outside a workout");
    assert_eq!(
        curl.choices
            .iter()
            .map(|c| c.id.as_str())
            .collect::<Vec<_>>(),
        ["barbell-curl", "dumbbell-curl"]
    );
    let picked = w.parse_with("curl 10", None, Some("barbell-curl"), WeightUnit::Lb);
    assert_eq!(one(&picked).1["exerciseId"], "barbell-curl");

    w.session = Some(SessionRef {
        id: "8d0c1f9e-2b55-4c1a-9d43-1e2f3a4b5c6d".into(),
        exercise_ids: vec!["dumbbell-curl".into(), "goblet-squat".into()],
    });
    let in_session = w.parse("curl 10");
    assert_eq!(
        one(&in_session).1,
        &json!({"exerciseId": "dumbbell-curl", "reps": 10,
            "workoutSessionId": "8d0c1f9e-2b55-4c1a-9d43-1e2f3a4b5c6d"})
    );
    assert_eq!(
        in_session.proposals[0].assumptions[0],
        "Picked Dumbbell Curl: it's in your workout."
    );

    // K1: the workout's own commands, only while there is one.
    for (said, tool) in [
        ("pause", "pause_workout"),
        ("pause the workout", "pause_workout"),
        ("go on", "resume_workout"),
        ("I'm ready", "end_rest"),
        ("skip rest", "end_rest"),
        ("start a rest", "start_rest"),
    ] {
        let command = w.parse(said);
        assert_eq!(one(&command).0, tool, "{said}");
        assert_eq!(World::new().parse(said).status, Status::NoMatch, "{said}");
    }

    // S5: a bare number only means something with an exercise on screen.
    let bare = w.parse_with("12 at 25", Some("goblet-squat"), None, WeightUnit::Lb);
    assert_eq!(bare.rule, Some("S5"));
    assert_eq!(one(&bare).1["reps"], 12);
    assert_eq!(w.parse("12").status, Status::NoMatch);

    let weighed = w.parse("weighed in");
    assert_eq!(
        (weighed.status, weighed.missing.as_slice()),
        (Status::Incomplete, &["weightLb"][..])
    );
    assert_eq!(weighed.screen.unwrap().href, "/train/body#weigh");
}

#[test]
fn weight_money_and_pantry() {
    let w = World::new();
    assert_eq!(
        one(&w.parse("weighed 182.4")),
        ("log_body_weight", &json!({"weightLb": 182.4}))
    );
    let kg = w.parse("my weight is 80 kg");
    assert_eq!(one(&kg).1, &json!({"weightLb": 176.4}));
    assert_eq!(kg.proposals[0].assumptions, ["80 kg is 176.4 lb"]);

    for (text, cents, memo) in [
        ("$6.40 coffee", 640, Some("coffee")),
        ("spent six forty on coffee", 640, Some("coffee")),
        ("I paid $12 at the market", 1200, Some("the market")),
        ("20 bucks for lunch", 2000, Some("lunch")),
        ("six dollars forty", 640, None),
    ] {
        let out = w.parse(text);
        let mut expected = json!({"amountCents": cents});
        if let Some(memo) = memo {
            expected["memo"] = json!(memo);
        }
        assert_eq!(one(&out), ("add_cash_entry", &expected), "{text}");
        assert_eq!(out.rule, Some("M1"));
    }
    assert_eq!(
        w.parse("$6.405 coffee").status,
        Status::NoMatch,
        "no fractions of a cent"
    );

    let lime = w.parse("+1 lime");
    assert_eq!(
        one(&lime).1,
        &json!({"name": "lime", "quantity": 1.0, "unit": "each", "location": "pantry"})
    );
    assert_eq!(lime.proposals[0].assumptions.len(), 2);
    assert_eq!(
        one(&w.parse("bought 2 cans of beans to the fridge")).1,
        &json!({"name": "beans", "quantity": 2.0, "unit": "can", "location": "fridge"})
    );
}

#[test]
fn the_shopping_list_takes_what_was_said() {
    let w = World::new();
    for (text, input) in [
        ("add milk to my shopping list", json!({"name": "milk"})),
        (
            "put some brown rice on the grocery list",
            json!({"name": "brown rice"}),
        ),
        (
            "add 2 cans of beans to the shopping list",
            json!({"name": "beans", "quantity": 2.0, "unit": "can"}),
        ),
        (
            "we ran out of eggs",
            json!({"name": "eggs", "ranOut": true}),
        ),
        (
            "out of olive oil",
            json!({"name": "olive oil", "ranOut": true}),
        ),
    ] {
        let out = w.parse(text);
        assert_eq!(one(&out), ("add_shopping_item", &input), "{text}");
        assert_eq!(out.rule, Some("P2"));
    }
    for text in ["add to my shopping list", "out of", "put it on the shelf"] {
        assert_ne!(w.parse(text).rule, Some("P2"), "{text}");
    }
}

#[test]
fn someone_hungry_is_shown_what_there_is() {
    let w = World::new();
    for text in [
        "What can I eat right now?",
        "I'm hungry",
        "something to eat",
    ] {
        let out = w.parse(text);
        assert_eq!(out.screen.unwrap().href, "/food/now", "{text}");
    }
    assert!(w.parse("what can I eat for 5").screen.is_none());
}

#[test]
fn dinners_are_seen_swapped_and_skipped_by_their_day() {
    let w = World::new();
    for (text, says) in [
        (
            "What's for dinner tonight?",
            "Dinner today (Thu, Dec 10): Chicken Stew.",
        ),
        (
            "what are we having for dinner tomorrow",
            "Dinner tomorrow (Fri, Dec 11): Beef Rendang.",
        ),
        (
            "what's for dinner on Saturday",
            "Dinner Sat, Dec 12: leftovers of Chicken Stew.",
        ),
        (
            "show my dinners this week",
            "Thu: Chicken Stew. Fri: Beef Rendang. Sat: leftovers of Chicken Stew. Sun: not \
             cooking. Mon: nothing fits yet.",
        ),
        (
            "something else for dinner on Monday",
            "Dinner Mon, Dec 14: nothing fits yet. There is no dish to swap.",
        ),
    ] {
        let out = w.parse(text);
        assert_eq!(
            (out.status, out.reason.as_str()),
            (Status::Incomplete, says),
            "{text}"
        );
        assert_eq!(out.screen.unwrap().href, "/food/dinners");
    }

    let rendang = json!({"day": "2026-12-11", "recipeId": "beef-rendang"});
    for text in [
        "something else for dinner tomorrow",
        "swap tomorrow's dinner",
        "swap Friday's dinner",
        "swap the beef rendang",
    ] {
        assert_eq!(one(&w.parse(text)), ("swap_dinner", &rendang), "{text}");
    }
    let stew = json!({"day": "2026-12-10", "recipeId": "chicken-stew"});
    assert_eq!(
        one(&w.parse("swap tonight's dinner")),
        ("swap_dinner", &stew)
    );

    for (text, day, skip) in [
        ("skip dinner tomorrow", "2026-12-11", true),
        ("we're eating out on Friday", "2026-12-11", true),
        ("I'm not cooking tonight", "2026-12-10", true),
        ("cooking after all on Sunday", "2026-12-13", false),
    ] {
        let input = json!({"day": day, "skip": skip});
        assert_eq!(one(&w.parse(text)), ("skip_dinner", &input), "{text}");
    }
    for text in [
        "skip tomorrow",
        "swap the push ups",
        "skip dinner next year",
    ] {
        assert_eq!(w.parse(text).status, Status::NoMatch, "{text}");
    }
    // What was dinner before is no dinner to change now.
    assert_ne!(w.parse("skip dinner yesterday").status, Status::Match);
}

#[test]
fn the_dinners_go_on_the_list_by_what_they_need() {
    let out = World::new().parse("put the dinners on my shopping list");
    assert_eq!(
        one(&out),
        (
            "shop_for_dinners",
            &json!({"foods": ["beef", "coconutmilk"]})
        )
    );
    assert_eq!(out.proposals[0].line, "Put 2 things on your shopping list");
    assert_eq!(out.proposals[0].assumptions[0], "beef, coconut milk.");
}

#[test]
fn after_midnight_tomorrow_can_be_two_evenings_so_it_is_asked() {
    let w = World::still_up();
    let out = w.parse("skip dinner tomorrow");
    assert_eq!(out.status, Status::Ambiguous);
    let days: Vec<&str> = out.choices.iter().map(|one| one.id.as_str()).collect();
    assert_eq!(days, ["2026-12-11", "2026-12-12"]);
    let out = w.parse_with(
        "skip dinner tomorrow",
        None,
        Some("2026-12-12"),
        WeightUnit::Lb,
    );
    assert_eq!(
        one(&out).1,
        &json!({"day": "2026-12-12", "skip": true}),
        "{out:#?}"
    );
}

#[test]
fn only_what_is_on_the_list_is_ticked() {
    let w = World::new();
    let line = |id: &str| json!({"id": id, "ticked": true});
    for (text, id) in [
        ("tick off milk", "s1"),
        ("cross the milk off my list", "s1"),
        ("I got the chicken thighs", "s2"),
        ("got thighs", "s2"),
        ("bought a dozen eggs", "s3"),
        ("tick off the red onions", "s4"),
    ] {
        let out = w.parse(text);
        assert_eq!(one(&out), ("tick_shopping_item", &line(id)), "{text}");
    }
    let cold = w.parse("tick off milk in the fridge");
    assert_eq!(one(&cold).1["location"], "fridge");

    let both = w.parse("got the milk and eggs");
    let ids: Vec<&Value> = both.proposals.iter().map(|p| &p.input["id"]).collect();
    assert_eq!(ids, ["s1", "s3"]);

    let which = w.parse("got onions");
    assert_eq!(which.status, Status::Ambiguous);
    let labels: Vec<&str> = which.choices.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, ["onions (2)", "onions (1 lb)"]);
    let chosen = w.parse_with("got onions", None, Some("s6"), WeightUnit::Lb);
    assert_eq!(one(&chosen).1, &line("s6"));

    let missing = w.parse("tick off saffron");
    assert_eq!(
        (missing.status, missing.reason.as_str()),
        (Status::Incomplete, "Saffron isn't on your shopping list.")
    );
    // "Got" is said of anything, and an amount with a place is the kitchen's own.
    assert_eq!(w.parse("got saffron").status, Status::NoMatch);
    assert_eq!(
        one(&w.parse("bought 2 limes in the fridge")).0,
        "add_pantry_item"
    );
}

#[test]
fn schedule_confirmations_use_known_details_or_only_check_off() {
    let w = World::new();
    let workout = w.parse("did the workout");
    assert_eq!(
        one(&workout),
        (
            "mark_schedule_block_done",
            &json!({"id": "fitness:2026-12-10:workout", "done": true})
        )
    );
    assert_eq!(workout.rule, Some("D1"));
    assert_eq!(
        workout.proposals[0].assumptions,
        ["Only checks it off; to log the details, open Today's workout."]
    );
    assert_eq!(workout.screen.as_ref().unwrap().href, "/train");

    let step = w.parse("done with Northwind");
    assert_eq!(
        one(&step),
        (
            "complete_career_step",
            &json!({"leadId": "northwind", "text": "Send 2 samples"})
        )
    );
    assert_eq!(
        step.proposals[0].numbers[0].source,
        Provenance::Stored,
        "the 2 is the stored step's"
    );
    assert_eq!(
        one(&w.parse("finished the 10:30")).0,
        "complete_career_step"
    );

    let which = w.parse("done");
    assert_eq!((which.status, which.choices.len()), (Status::Ambiguous, 3));
    let chosen = w.parse_with(
        "done",
        None,
        Some("nutrition-preview:2026-12-10:lunch"),
        WeightUnit::Lb,
    );
    assert_eq!(one(&chosen).1["id"], "nutrition-preview:2026-12-10:lunch");
    assert_eq!(
        w.parse("did 10 pushups").rule,
        Some("S1"),
        "no block fits: it's a set"
    );
}

#[test]
fn food_needs_known_nutrition_and_is_never_zero() {
    let w = World::new();
    let eggs = w.parse("2 eggs");
    assert_eq!(
        one(&eggs),
        (
            "log_food",
            &json!({"name": "eggs", "portion": "2 eggs", "source": "foodDatabase",
            "calories": 144.0, "proteinG": 13.0, "carbsG": 1.0, "fatG": 10.0})
        )
    );
    assert!(
        eggs.proposals[0]
            .numbers
            .iter()
            .any(|n| n.source == Provenance::Stored)
    );

    let oats = w.parse("breakfast: 1 cup oats");
    assert_eq!(
        one(&oats).1,
        &json!({"name": "oats", "portion": "1 cup", "source": "foodDatabase", "calories": 304.0})
    );
    assert!(oats.proposals[0].assumptions[0].contains("breakfast"));

    let egg = w.parse("ate an egg");
    assert_eq!(one(&egg).1["calories"], 72.0);

    let lunch = w.parse("lunch: 2 eggs and a banana");
    assert_eq!(lunch.status, Status::Incomplete);
    assert_eq!(
        lunch.proposals.len(),
        1,
        "the eggs are known; the banana isn't"
    );
    assert_eq!(lunch.missing, ["nutrition"]);
    assert_eq!(lunch.screen.as_ref().unwrap().href, "/food#log-food");
    assert!(lunch.reason.contains("banana"));

    let assumed = w.parse("had eggs");
    assert!(assumed.proposals[0].assumptions[0].starts_with("1 eggs — assumed"));
    assert_eq!(
        w.parse("banana").status,
        Status::NoMatch,
        "uncued unknown food isn't food"
    );
}

#[test]
fn mixed_kinds_split_only_when_every_part_matches() {
    let w = World::new();
    let both = w.parse("push-up 10 and weighed 182");
    assert_eq!((both.status, both.rule), (Status::Match, Some("SPLIT")));
    assert_eq!(
        both.proposals.iter().map(|p| p.tool).collect::<Vec<_>>(),
        ["log_training_set", "log_body_weight"]
    );
    let partly = w.parse("push-up 10 and sing a song");
    assert_eq!(partly.status, Status::NoMatch);
    assert!(partly.proposals.is_empty());
    assert_eq!(
        partly.reason,
        "Couldn't split this: \"sing a song\" didn't match a rule."
    );
}

#[test]
fn no_match_names_a_screen_only_when_the_words_do() {
    let w = World::new();
    // The words name a screen or area.
    for (text, href) in [
        ("open pantry", "/food/pantry"),
        ("my workout", "/train/workout"),
        ("show my budget", "/money"),
        ("go to career", "/career"),
        ("open food", "/food"),
        ("open training", "/train"),
        ("what's on the schedule", "/"),
    ] {
        let out = w.parse(text);
        assert_eq!(
            (out.status, out.reason.as_str()),
            (Status::NoMatch, "No rule matched."),
            "{text}"
        );
        assert_eq!(out.screen.map(|s| s.href), Some(href.into()), "{text}");
    }
    // Weak cues (activities, not names) pick no screen.
    for text in [
        "call mom",
        "email Lena about the job",
        "went to the gym",
        "what a day",
        "cash for the cab",
        "talk to the recruiter",
        "food for thought",
        "today was long",
    ] {
        let out = w.parse(text);
        assert_eq!(
            (out.status, &out.screen),
            (Status::NoMatch, &None),
            "{text}"
        );
    }
    let partly = w.parse("push-up 10 and call mom");
    assert_eq!((partly.status, &partly.screen), (Status::NoMatch, &None));
    assert_eq!(w.parse("   ").reason, "Nothing to read.");
}

#[test]
fn case_and_spacing_dont_change_the_result() {
    let w = World::new();
    for (a, b) in [
        ("push-up 10", "  PUSH-UP    10 "),
        ("$6.40 Coffee", "$6.40 coffee"),
        ("Did the Workout", "did the workout"),
    ] {
        let (x, y) = (w.parse(a), w.parse(b));
        assert_eq!(
            (x.status, &x.proposals),
            (y.status, &y.proposals),
            "{a} / {b}"
        );
    }
}

#[test]
fn the_provenance_check_catches_an_invented_number() {
    let w = World::new();
    let mut out = w.parse("push-up 10");
    out.proposals[0].input["loadLb"] = json!(25);
    assert_eq!(
        unsourced_numbers(&out),
        ["log_training_set.loadLb = 25 has no source"]
    );
    let mut out = w.parse("push-up 10");
    out.proposals[0].numbers[0].value = "12".into();
    out.proposals[0].input["reps"] = json!(12);
    assert_eq!(unsourced_numbers(&out).len(), 1, "12 was never said");
}

/// Deterministic token soup: parsing never panics, and every outcome keeps the invariants.
#[test]
fn no_text_breaks_the_invariants() {
    const VOCAB: &[&str] = &[
        "push-up",
        "10",
        "ten",
        "at",
        "25",
        "kg",
        "lb",
        "$",
        "6.40",
        "spent",
        "on",
        "coffee",
        "+",
        "1",
        "lime",
        "to",
        "the",
        "fridge",
        "did",
        "workout",
        "done",
        "plank",
        "45",
        "seconds",
        "2",
        "eggs",
        "and",
        ",",
        "lunch:",
        "weighed",
        "182.4",
        "sets",
        "of",
        "x",
        "3",
        "8",
        "curl",
        "one",
        "minute",
        "half",
        "a",
        "banana",
        "cup",
        "oats",
        "northwind",
        "ñ",
        "🙂",
        "\u{0}",
        "-",
        "17:30",
        "dollars",
        "forty",
        "six",
        "for",
        "bought",
    ];
    let w = World::new();
    let mut seed: u64 = 0x5eed;
    for _ in 0..3000 {
        let mut words = Vec::new();
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let len = 1 + (seed >> 59) as usize;
        for _ in 0..len {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            words.push(VOCAB[(seed >> 33) as usize % VOCAB.len()]);
        }
        let text = words.join(" ");
        let out = w.parse_with(&text, Some("goblet-squat"), None, WeightUnit::Kg);
        assert_eq!(out.transcript, text.trim());
    }
}

#[test]
fn what_the_owner_says_about_themselves() {
    let world = World::new();
    let say = |text: &str| world.parse_with(text, None, None, WeightUnit::Lb);
    let inputs = |text: &str| -> Vec<(&'static str, Value)> {
        let out = say(text);
        assert_eq!(out.status, Status::Match, "{text}: {}", out.reason);
        assert!(
            unsourced_numbers(&out).is_empty(),
            "{text}: {:?}",
            unsourced_numbers(&out)
        );
        out.proposals
            .into_iter()
            .map(|p| (p.tool, p.input))
            .collect()
    };

    assert_eq!(
        inputs("I have two 35 lb kettlebells"),
        [(
            "set_gear",
            json!({"gear": "kettlebell", "have": true, "weights": [{"weight": 35.0, "unit": "lb", "count": 2}]})
        )]
    );
    assert_eq!(
        inputs("I have a 16 and a 24 kg kettlebell, a pull-up bar and a yoga mat"),
        [
            (
                "set_gear",
                json!({"gear": "kettlebell", "have": true, "weights": [
                    {"weight": 16.0, "unit": "kg", "count": 1},
                    {"weight": 24.0, "unit": "kg", "count": 1}
                ]})
            ),
            ("set_gear", json!({"gear": "pullUpBar", "have": true})),
            ("set_gear", json!({"gear": "yogaMat", "have": true})),
        ]
    );
    assert_eq!(
        inputs("I can do 5 pull-ups in a row"),
        [("set_training_profile", json!({"pullUps": 5}))]
    );
    assert_eq!(
        inputs("I train Mondays, Wed and Friday"),
        [(
            "set_training_profile",
            json!({"days": ["mon", "wed", "fri"]})
        )]
    );
    assert_eq!(
        inputs("I don't eat peanuts, dairy or cilantro"),
        [(
            "set_avoided_foods",
            json!({"add": ["peanuts", "milk", "cilantro"]})
        )]
    );
    assert_eq!(say("I can do pull-ups").status, Status::Incomplete);
    // Two eggs aren't gear, and 35 kettlebells is more likely a weight than a count.
    for text in [
        "I have 2 eggs",
        "I have 35 kettlebells",
        "I train hard",
        "I have a 35 lb bench",
    ] {
        let out = say(text);
        assert!(
            out.proposals
                .iter()
                .all(|p| p.tool != "set_gear" && p.tool != "set_training_profile"),
            "{text}"
        );
    }
}

/// What it is saved as: "2026-12-10 13:05", or the day alone.
fn saved_as(out: &ParseOutcome) -> String {
    let saved = out.proposals[0].saved_as.as_ref().unwrap();
    let time = saved.time.as_deref().map(|time| format!(" {time}"));
    format!("{}{}", saved.day, time.unwrap_or_default())
}

#[test]
fn what_happens_now_is_saved_as_of_now() {
    let day = World::new();
    let night = World::still_up();
    for text in [
        "2 eggs",
        "2 eggs today",
        "tonight I had 2 eggs",
        "i had 2 eggs this evening",
        "weighed 182.4",
        "pushups 12",
    ] {
        for (world, expected) in [(&day, "2026-12-10 13:05"), (&night, "2026-12-11 01:30")] {
            let out = world.parse(text);
            assert_eq!(one(&out).1.get("day"), None, "{text}");
            assert_eq!(saved_as(&out), expected, "{text}");
        }
    }
    assert_eq!(saved_as(&day.parse("$5 coffee")), "2026-12-10");
    // A list isn't of a day.
    assert_eq!(day.parse("+2 limes").proposals[0].saved_as, None);
}

#[test]
fn yesterday_is_the_day_before_once_the_owner_has_slept() {
    let w = World::new();
    for text in [
        "last night I had 2 eggs",
        "2 eggs yesterday",
        "yesterday: 2 eggs",
        "dinner last night was 2 eggs",
        "2 eggs, last night",
    ] {
        let out = w.parse(text);
        let (tool, input) = one(&out);
        assert_eq!((tool, &input["day"]), ("log_food", &json!("2026-12-09")));
        assert_eq!(input["name"], "eggs", "{text}");
        assert_eq!(saved_as(&out), "2026-12-09");
    }
    let out = w.parse("spent 5 dollars on coffee yesterday");
    let (_, input) = one(&out);
    assert_eq!(
        (&input["spentOn"], &input["memo"]),
        (&json!("2026-12-09"), &json!("coffee"))
    );
    // Without known nutrition, the diary opens on that day.
    let out = w.parse("yesterday I had 1 mystery stew");
    let href = "/food?day=2026-12-09#log-food";
    assert_eq!(out.screen.as_ref().map(|s| s.href.as_str()), Some(href));
    // What only knows now says so, and isn't saved on the wrong day.
    for (text, screen) in [
        ("weighed 182 yesterday", None),
        ("pushups 12 yesterday", Some("/week")),
        ("did the workout last night", Some("/week")),
    ] {
        let out = w.parse(text);
        assert_eq!(out.status, Status::Incomplete, "{text}");
        assert!(out.proposals.is_empty() && out.missing.is_empty());
        assert_eq!(out.screen.as_ref().map(|s| s.href.as_str()), screen);
    }
}

#[test]
fn after_midnight_yesterday_can_be_two_days_so_it_is_asked() {
    let w = World::still_up();
    let stew = w.parse("yesterday I had 1 mystery stew");
    assert_eq!(stew.choices.len(), 2);
    for text in ["yesterday I had 2 eggs", "2 eggs last night"] {
        let out = w.parse(text);
        assert_eq!(out.status, Status::Ambiguous, "{text}");
        assert!(out.proposals.is_empty());
        let choices: Vec<&str> = out.choices.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(choices, ["Thu, Dec 10", "Wed, Dec 9"]);
        for choice in &out.choices {
            let out = w.parse_with(text, None, Some(&choice.id), WeightUnit::Lb);
            assert_eq!(one(&out).1["day"], json!(choice.id));
            assert_eq!(saved_as(&out), choice.id);
        }
    }
    // The workout still open is the evening's, however it is called.
    for text in [
        "did the workout",
        "did last night's workout",
        "finished the workout tonight",
        "did my workout yesterday",
    ] {
        let out = w.parse(text);
        let (tool, input) = one(&out);
        assert_eq!(tool, "mark_schedule_block_done");
        assert_eq!(input["id"], "fitness:2026-12-10:workout", "{text}");
    }
}

#[test]
fn a_shake_or_supplement_of_theirs_is_logged_as_that_and_not_as_a_food() {
    let w = World::new();
    for (text, id) in [
        ("had my shake", "s1"),
        ("I had a protein shake", "s1"),
        ("drank the banana shake", "s1"),
        ("took creatine", "s2"),
        ("I took my creatine today", "s2"),
        ("took 5 g of creatine", "s2"),
        ("took my vitamin D", "s3"),
    ] {
        let out = w.parse(text);
        assert_eq!(
            one(&out),
            ("log_supplement", &json!({ "id": id })),
            "{text}"
        );
        assert_eq!(out.rule, Some("V1"));
        assert_eq!(
            out.proposals[0].saved_as.as_ref().unwrap().time.as_deref(),
            Some("13:05")
        );
    }

    let less = w.parse("took 2.5 g creatine");
    assert_eq!(one(&less).1, &json!({"id": "s2", "servings": 0.5}));
    assert_eq!(less.proposals[0].line, "Log Creatine monohydrate, 2.5 g");
    let milligrams = w.parse("took 3000 mg creatine");
    assert_eq!(one(&milligrams).1, &json!({"id": "s2", "servings": 0.6}));
    let half = w.parse("had half a shake");
    assert_eq!(one(&half).1, &json!({"id": "s1", "servings": 0.5}));
    let unclear = w.parse("took 2 scoops creatine");
    assert_eq!(
        (unclear.status, unclear.missing.as_slice()),
        (Status::Incomplete, ["servings"].as_slice()),
        "how much is a scoop?"
    );
    // Two in one go, and a food next to it.
    let both = w.parse("had my shake and took creatine");
    let tools: Vec<_> = both.proposals.iter().map(|p| &p.input["id"]).collect();
    assert_eq!(tools, ["s1", "s2"]);
    let mixed = w.parse("had my shake and 2 eggs");
    let tools: Vec<_> = mixed.proposals.iter().map(|p| p.tool).collect();
    assert_eq!(tools, ["log_supplement", "log_food"]);
    assert_eq!(w.parse("took creatine and vitamin D").proposals.len(), 2);
    assert_eq!(one(&w.parse("had 2 eggs")).0, "log_food");
    assert_ne!(
        w.parse("took ibuprofen").rule,
        Some("V1"),
        "not one of theirs"
    );
    assert_eq!(
        w.parse("had my shake yesterday").status,
        Status::Incomplete,
        "it keeps the time it was logged"
    );
}

#[test]
fn two_shakes_are_asked_about_and_a_second_one_is_said() {
    let mut w = World::new();
    w.supplements
        .push(supplement("s4", "Cocoa shake", true, None));
    let asked = w.parse("had my shake");
    assert_eq!(asked.status, Status::Ambiguous);
    assert_eq!(asked.choices.len(), 2);
    let picked = w.parse_with("had my shake", None, Some("s4"), WeightUnit::Lb);
    assert_eq!(one(&picked).1, &json!({"id": "s4"}));

    // One that is only named after its powder is a shake of theirs too.
    w.supplements[2].name = "Pretend whey".into();
    assert_eq!(w.parse("had my shake").choices.len(), 2);
    assert_eq!(one(&w.parse("had a banana shake")).1, &json!({"id": "s1"}));

    w.supplements[1].taken_at = Some("09:10".into());
    let again = w.parse("took creatine");
    assert_eq!(
        again.proposals[0].assumptions,
        ["You logged it at 09:10 already. This is another one."]
    );
}
