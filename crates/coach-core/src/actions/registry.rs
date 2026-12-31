//! The action registry: every action the app performs for the owner, defined once (owner,
//! Dec 10: one action layer). Forms, "What happened?", "Tell the coach" (typed or spoken),
//! WebMCP tools and server-side agents all reach these actions with the same input, tier and
//! `requestId` rules.
//!
//! This is the source of truth. `cargo run -p coach-core --bin emit-actions` writes it to
//! `contracts/actions.schema.json`; a test fails when that file is stale, and the web's Effect
//! Schemas are tested against the file.
//!
//! Tiers (tech-design-platform §5.2): 1 `read` runs at once with bounded output; 2 `log` is a
//! reversible personal write (refresh + Undo); 3 `confirm` is multi-entity, financial or
//! destructive and runs only after the owner confirms in the app; 4 `draft` never commits.
//! Budget actions (`add_transaction`, `assign_money`, `move_money`, `get_budget_month`…) are
//! next: they will call the ynab-rs proxy (`/v1/money/budget/*`).

use std::sync::OnceLock;

use serde::Serialize;
use serde_json::{Value, json};

use super::schema::{
    Field, Ty, any_number, array, day, int, int_at_least, max_text, nullable, number, object, opt,
    pattern, positive_number, req, stepped_number, string, text, uuid,
};

pub const PANTRY_LOCATIONS: &[&str] = &["fridge", "freezer", "pantry"];
pub const TAKING: &[&str] = &["used", "threwOut"];
pub const DINNER_KINDS: &[&str] = &["cook", "leftovers", "out"];
const EAT_NOW_KINDS: &[&str] = &["leftovers", "ready", "shake", "cook"];
pub const SET_KINDS: &[&str] = &["work", "warmup"];
pub const SIDES: &[&str] = &["left", "right"];
pub const LOAD_MODES: &[&str] = &["added", "assisted"];
pub const CAREER_STAGES: &[&str] = &[
    "sourced",
    "applied",
    "screen",
    "interview",
    "offer",
    "closed",
];
pub const FOOD_SOURCES: &[&str] = &["packageLabel", "foodDatabase", "estimate"];
pub const SUPPLEMENT_KINDS: &[&str] = &["shake", "supplement"];
pub const HOW_OFTEN: &[&str] = &["daily", "trainingDays", "whenever"];
pub const MEALS_OR_ANY: &[&str] = &["breakfast", "lunch", "dinner", "snack", "any"];
pub const CATEGORY_KINDS: &[&str] = &["category", "ready-to-assign"];
pub const USDA_SOURCES: &[&str] = &["fdcFoundation", "fdcSrLegacy"];
pub const BLOCK_STATES: &[&str] = &["past", "now", "next", "later", "due"];

pub const TRAINING_GOALS: &[&str] = &["strength", "muscleGrowth", "general", "endurance"];
pub const EXPERIENCES: &[&str] = &["beginner", "intermediate", "advanced"];
pub const WEEKDAYS: &[&str] = &["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
pub const WEIGHT_UNITS: &[&str] = &["lb", "kg"];
/// What a place can have, as in `ExerciseEquipment`, and plates, which only have weights.
pub const GEAR_KINDS: &[&str] = &[
    "kettlebell",
    "dumbbells",
    "barbell",
    "ezBar",
    "plasticBarbell",
    "plates",
    "weightedVest",
    "bands",
    "bench",
    "sturdyChair",
    "pullUpBar",
    "squatRack",
    "cableStation",
    "machine",
    "yogaMat",
    "medicineBall",
    "exerciseBall",
    "foamRoll",
];
pub const BODY_AREAS: &[&str] = &[
    "lowerBack",
    "shoulder",
    "knee",
    "wristElbow",
    "hipAnkle",
    "neck",
];
pub const CARES: &[&str] = &["modify", "avoidLoading", "none"];
const IN_A_ROW: &str = "In a row. 0 is not one yet; null is not sure.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Tier {
    Read,
    Log,
    Confirm,
    Draft,
}

impl Tier {
    pub fn number(self) -> u8 {
        match self {
            Self::Read => 1,
            Self::Log => 2,
            Self::Confirm => 3,
            Self::Draft => 4,
        }
    }
}

/// `agents`: offered to WebMCP, voice and agents. `owner`: the app's own forms only, never
/// offered to an agent (same schema, tier and requestId rules).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Exposure {
    Agents,
    Owner,
}

/// One coach-server call the action makes, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Call {
    pub method: &'static str,
    pub path: &'static str,
}

const fn call(method: &'static str, path: &'static str) -> Call {
    Call { method, path }
}

#[derive(Clone, Debug)]
pub struct ActionSpec {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub tier: Tier,
    pub exposure: Exposure,
    /// Text the owner didn't write (imported pages, leads) may appear in the output.
    pub untrusted: bool,
    /// `None`: every screen; otherwise only while the path matches this pattern.
    pub route: Option<&'static str>,
    pub calls: Vec<Call>,
    pub input: Ty,
    pub output: Ty,
}

impl ActionSpec {
    pub fn writes(&self) -> bool {
        self.tier != Tier::Read
    }

    fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "title": self.title,
            "description": self.description,
            "tier": self.tier.number(),
            "tierName": self.tier,
            "exposure": self.exposure,
            "route": self.route,
            "annotations": {
                "readOnlyHint": !self.writes(),
                "consequentialHint": self.writes(),
                "untrustedContentHint": self.untrusted,
            },
            "requestId": if self.writes() { "optional" } else { "none" },
            "calls": self.calls,
            "inputSchema": self.input.to_json(),
            "outputSchema": self.output.to_json(),
        })
    }
}

fn request_id() -> Field {
    opt("requestId", uuid()).describe(
        "A UUID for this write. Repeating it never duplicates the write. Generated when omitted.",
    )
}

fn id() -> Ty {
    text(1, 120)
}

fn id_field(name: &'static str, description: &'static str) -> Field {
    req(name, id()).describe(description)
}

/// Every write answers with this; `ok: false` carries a message the caller can show.
fn write_result() -> Ty {
    object(vec![
        req("ok", Ty::Boolean),
        req("message", string()),
        opt("id", string()),
    ])
}

fn amount() -> Ty {
    number(0.0, 100_000.0)
}

/// A price paid: `cents` for `amount` `unit` (the whole package when they are left out).
fn price_fields() -> Vec<Field> {
    vec![
        req("cents", int(1, 10_000_000)).describe("Price paid in cents."),
        opt("amount", positive_number(10_000.0)).describe("Package size, e.g. 500."),
        opt("unit", text(1, 20)).describe("e.g. g, ml, each."),
    ]
}

fn price() -> Ty {
    object(price_fields())
}

fn fdc_id() -> Field {
    req("fdcId", int_at_least(1)).describe("A FoodData Central food id.")
}

fn supplements_output() -> Ty {
    object(vec![
        req("ok", Ty::True),
        req(
            "items",
            array(
                object(vec![
                    req("id", string()),
                    req("name", string()),
                    req("kind", Ty::Enum(SUPPLEMENT_KINDS)),
                    req("often", Ty::Enum(HOW_OFTEN)),
                    req("amount", nullable(string())),
                    req("due", Ty::Boolean),
                    req(
                        "taken",
                        array(
                            object(vec![
                                req("id", string()),
                                req("at", string()),
                                req("servings", any_number()),
                            ]),
                            None,
                        ),
                    ),
                ]),
                None,
            ),
        ),
    ])
}

fn agenda_output() -> Ty {
    object(vec![
        req("ok", Ty::True),
        req("today", string()),
        req("clock", string()),
        req("stillUpFrom", nullable(string())),
        req("nextActionId", nullable(string())),
        req(
            "blocks",
            array(
                object(vec![
                    req("id", string()),
                    req("area", string()),
                    req("title", string()),
                    req("start", string()),
                    req("state", Ty::Enum(BLOCK_STATES)),
                    req("done", Ty::Boolean),
                    req("reason", nullable(string())),
                ]),
                Some(20),
            ),
        ),
        req("failedSources", array(string(), None)),
    ])
}

fn setup_output() -> Ty {
    let number_or_unknown = || nullable(any_number());
    let text_or_unknown = || nullable(string());
    object(vec![
        req("ok", Ty::True),
        req("goal", text_or_unknown()),
        req("loseFat", nullable(Ty::Boolean)),
        req("targetWeightLb", number_or_unknown()),
        req("targetDate", text_or_unknown()),
        req("days", array(string(), None)),
        req("daysPerWeek", number_or_unknown()),
        req("sessionMinutes", number_or_unknown()),
        req("experience", text_or_unknown()),
        req("pullUps", number_or_unknown()),
        req("pushUps", number_or_unknown()),
        req(
            "places",
            array(
                object(vec![
                    req("name", string()),
                    req("gear", array(string(), None)),
                    req(
                        "weights",
                        array(
                            object(vec![
                                req("gear", string()),
                                req("weight", any_number()),
                                req("unit", string()),
                                req("count", number_or_unknown()),
                            ]),
                            None,
                        ),
                    ),
                ]),
                None,
            ),
        ),
        req(
            "limits",
            array(
                object(vec![req("area", string()), req("care", string())]),
                None,
            ),
        ),
        req("avoidedFoods", array(string(), None)),
        req("open", array(string(), None)),
    ])
}

fn suggest_output() -> Ty {
    object(vec![
        req("ok", Ty::True),
        req("total", any_number()),
        req(
            "items",
            array(
                object(vec![
                    req("id", string()),
                    req("name", string()),
                    req("dishName", string()),
                    req("totalMinutes", nullable(any_number())),
                    req("haveCount", any_number()),
                    req("needCount", any_number()),
                    req("reasons", array(string(), Some(6))),
                    req("href", string()),
                ]),
                Some(10),
            ),
        ),
    ])
}

fn pantry_output() -> Ty {
    object(vec![
        req("ok", Ty::True),
        req("total", any_number()),
        req(
            "items",
            array(
                object(vec![
                    req("id", string()),
                    req("version", any_number()),
                    req("name", string()),
                    req("quantity", nullable(any_number())),
                    req("approximate", Ty::Boolean),
                    req("unit", string()),
                    req("location", Ty::Enum(PANTRY_LOCATIONS)),
                    req("expiresOn", nullable(string())),
                    req("openedOn", nullable(string())),
                    req("leftovers", Ty::Boolean),
                ]),
                Some(100),
            ),
        ),
    ])
}

fn shopping_output() -> Ty {
    object(vec![
        req("ok", Ty::True),
        req(
            "items",
            array(
                object(vec![
                    req("id", string()),
                    req("name", string()),
                    req("quantity", nullable(any_number())),
                    req("unit", nullable(string())),
                    req("buy", nullable(string())).describe("What to pick up: \"1 can\"."),
                    req("recipe", nullable(string())),
                    req("ticked", Ty::Boolean),
                ]),
                Some(100),
            ),
        ),
    ])
}

fn dinners_output() -> Ty {
    object(vec![
        req("ok", Ty::True),
        req(
            "days",
            array(
                object(vec![
                    req("day", string()),
                    req("kind", nullable(Ty::Enum(DINNER_KINDS)))
                        .describe("null: nothing fits that day."),
                    req("recipeId", nullable(string())),
                    req("dish", nullable(string())),
                    req("minutes", nullable(any_number())),
                    req("servings", nullable(any_number()))
                        .describe("null: nobody said how many it feeds."),
                    req("why", string()),
                    req("chosen", Ty::Boolean).describe("The owner settled on it."),
                    req("done", Ty::Boolean).describe("It is cooked already."),
                ]),
                Some(7),
            ),
        ),
        req("buy", dinner_foods()),
        req("check", dinner_foods()).describe("In the kitchen, but maybe not enough of it."),
        req("cost", array(string(), Some(2))),
    ])
}

fn eat_now_output() -> Ty {
    object(vec![
        req("ok", Ty::True),
        req("afterWorkout", Ty::Boolean),
        req("kcalLeft", nullable(any_number()))
            .describe("Since the owner got up. null: unknown, or nothing left."),
        req("proteinLeftG", nullable(any_number())),
        req(
            "offers",
            array(
                object(vec![
                    req("kind", Ty::Enum(EAT_NOW_KINDS)),
                    req("id", string()).describe(
                        "For eat_leftovers (leftovers and ready), log_supplement (shake) or preview_recipe_cook (cook).",
                    ),
                    req("name", string()),
                    req("portion", nullable(string())),
                    req("proteinG", nullable(any_number())),
                    req("kcal", nullable(any_number())),
                    req("why", string()),
                    req("needs", array(string(), Some(8))).describe("Not in the kitchen."),
                ]),
                Some(12),
            ),
        ),
    ])
}

fn dinner_foods() -> Ty {
    array(
        object(vec![
            req("food", string()).describe("For shop_for_dinners."),
            req("name", string()),
            req("buy", nullable(string())).describe("What to pick up: \"1 can\"."),
            req("dishes", array(string(), Some(7))),
            req("listed", Ty::Boolean).describe("It is on the shopping list already."),
        ]),
        Some(100),
    )
}

/// The longest a dish may take, as the Dinners screen asks it.
fn max_minutes() -> Field {
    opt("maxMinutes", int(5, 600)).describe("Only dishes that take no longer.")
}

/// What was done in a set.
fn set_fields() -> Vec<Field> {
    vec![
        opt("reps", int(0, 500)),
        opt("durationSec", int(1, 3600)),
        opt("loadLb", amount()).describe("Load in pounds; leave out for bodyweight."),
        opt("loadKg", number(0.0, 680.0)).describe("Load in kilograms, instead of loadLb."),
        opt("loadMode", Ty::Enum(LOAD_MODES)).describe(
            "On a bodyweight exercise: added (a vest or belt) or assisted (taken off by a band or machine).",
        ),
        opt("kind", Ty::Enum(SET_KINDS)).describe("warmup counts toward no total."),
        opt("side", Ty::Enum(SIDES)).describe("For a one-sided set."),
        opt("rpe", stepped_number(1.0, 10.0, 0.5)).describe(
            "The owner's own rating of perceived exertion, 1 to 10 in half steps; leave out when they gave none.",
        ),
    ]
}

fn workout_in_progress() -> Field {
    opt("workoutSessionId", uuid()).describe("Left out: the workout in progress.")
}

/// A change to the clock of the workout in progress: its pause or its rest.
fn clock(
    name: &'static str,
    title: &'static str,
    description: &'static str,
    method: &'static str,
    what: &'static str,
) -> ActionSpec {
    let path = match what {
        "pause" => "/v1/fitness/plan/sessions/{id}/pause",
        "go-on" => "/v1/fitness/plan/sessions/{id}/go-on",
        _ => "/v1/fitness/plan/sessions/{id}/rest",
    };
    ActionSpec {
        name,
        title,
        description,
        tier: Tier::Log,
        exposure: Exposure::Agents,
        untrusted: false,
        route: None,
        calls: vec![call("GET", "/v1/fitness/plan/sessions"), call(method, path)],
        input: object(vec![workout_in_progress(), request_id()]),
        output: write_result(),
    }
}

fn build() -> Vec<ActionSpec> {
    use Exposure::{Agents, Owner};
    use Tier::{Confirm, Log, Read};
    let spec = |name, title, description, tier, exposure, calls: &[Call], input: Ty| ActionSpec {
        name,
        title,
        description,
        tier,
        exposure,
        untrusted: false,
        route: None,
        calls: calls.to_vec(),
        input,
        output: write_result(),
    };
    vec![
        ActionSpec {
            untrusted: true,
            output: agenda_output(),
            ..spec(
                "get_today_agenda",
                "Today's schedule",
                "Reads today's schedule: each block's id, area, title, start, state (past, now, next, later, due) and whether it is done, for mark_schedule_block_done. stillUpFrom: it's after midnight and the owner hasn't slept since that day, so ask which day yesterday or last night means.",
                Read,
                Agents,
                &[call("GET", "/v1/schedule/day")],
                object(vec![]),
            )
        },
        ActionSpec {
            untrusted: true,
            output: suggest_output(),
            ..spec(
                "suggest_recipes",
                "Suggest recipes",
                "Ranks dishes for a meal by what is in the pantry, cost, calorie fit, cuisine preference and time. Returns at most 10, each with the facts behind its rank. Nothing is estimated.",
                Read,
                Agents,
                &[call("GET", "/v1/recipes/suggest")],
                object(vec![
                    opt("meal", Ty::Enum(MEALS_OR_ANY)),
                    opt("cookNow", Ty::Boolean)
                        .describe("Only dishes cookable from the pantry now."),
                    opt("maxMinutes", int(5, 600)),
                    opt("q", max_text(80)),
                    opt("limit", int(1, 10)),
                ]),
            )
        },
        spec(
            "mark_schedule_block_done",
            "Mark a block done",
            "Checks a block on today's schedule off (done: true) or clears the check (done: false). Get ids from get_today_agenda.",
            Log,
            Agents,
            &[
                call("PUT", "/v1/schedule/blocks/{id}/done"),
                call("DELETE", "/v1/schedule/blocks/{id}/done"),
            ],
            object(vec![
                id_field("id", "A block id from get_today_agenda."),
                req("done", Ty::Boolean),
                opt("time", pattern(r"^\d{2}:\d{2}$")).describe(
                    "With done: false, the time a career step was due, to bring it back.",
                ),
                opt("day", day()).describe("With done: false, the day it was due."),
                request_id(),
            ]),
        ),
        spec(
            "log_training_set",
            "Log a set",
            "Logs one set: reps for a dynamic exercise or durationSec for a hold, and the load when there is one. Give rpe only when the owner states it; never estimate it. Pass workoutSessionId to log against the workout in progress; there an exercise done with a weight needs one, and 0 says none.",
            Log,
            Agents,
            &[call("POST", "/v1/fitness/plan/sets")],
            object(
                [id_field(
                    "exerciseId",
                    "An exercise id, e.g. barbell-squat.",
                )]
                .into_iter()
                .chain(set_fields())
                .chain([opt("workoutSessionId", uuid()), request_id()])
                .collect(),
            ),
        ),
        spec(
            "log_workout_round",
            "Log a round",
            "Logs the sets of one round of a superset in the workout in progress together: all of them or none, and the rest starts. Exercises done with a weight need a load; 0 says none. Never fill in a number the owner didn't give or confirm.",
            Log,
            Agents,
            &[
                call("GET", "/v1/fitness/plan/sessions"),
                call("POST", "/v1/fitness/plan/sessions/{id}/sets"),
            ],
            object(vec![
                req(
                    "sets",
                    array(
                        object(
                            [id_field("exerciseId", "An exercise id, e.g. barbell-squat.")]
                                .into_iter()
                                .chain(set_fields())
                                .collect(),
                        ),
                        Some(16),
                    ),
                ),
                workout_in_progress(),
                request_id(),
            ]),
        ),
        clock(
            "pause_workout",
            "Pause the workout",
            "Pauses the workout in progress: until it goes on, no time counts as training.",
            "POST",
            "pause",
        ),
        clock(
            "resume_workout",
            "Go on with the workout",
            "Goes on with a paused workout. Logging a set does too.",
            "POST",
            "go-on",
        ),
        clock(
            "start_rest",
            "Start a rest",
            "Starts a rest in the workout in progress. After a set or a round it starts by itself.",
            "POST",
            "rest",
        ),
        clock(
            "end_rest",
            "Ready",
            "Ends the rest: the owner is ready for the next set. It never ends by itself.",
            "DELETE",
            "rest",
        ),
        spec(
            "set_rest_length",
            "Change the rest",
            "Changes how long to rest is suggested in the workout in progress: now, and after the sets of this exercise still to come.",
            Log,
            Agents,
            &[
                call("GET", "/v1/fitness/plan/sessions"),
                call("PUT", "/v1/fitness/plan/sessions/{id}/rest"),
            ],
            object(vec![
                req("seconds", int(10, 600)),
                workout_in_progress(),
                request_id(),
            ]),
        ),
        spec(
            "log_body_weight",
            "Log body weight",
            "Logs a body weight reading in pounds, measured now. The owner can undo it from the toast.",
            Log,
            Agents,
            &[call("POST", "/v1/body/weight")],
            object(vec![
                req("weightLb", number(1.0, 1500.0)).describe("Pounds, one decimal."),
                opt("note", max_text(200)),
                request_id(),
            ]),
        ),
        ActionSpec {
            output: setup_output(),
            ..spec(
            "get_setup",
            "Read the setup",
            "Reads what the app knows about the owner: goal, days, session length, strength now, places with their gear and weights, limits and foods to leave out. Null is unknown, never zero. open lists the questions nobody has answered.",
                Read,
                Agents,
                &[
                    call("GET", "/v1/fitness/plan"),
                    call("GET", "/v1/goals"),
                    call("GET", "/v1/setup"),
                ],
                object(vec![]),
            )
        },
        spec(
            "set_training_profile",
            "Change the training profile",
            "Saves the owner's own answers: goal, losing fat, target weight and date, training days, session length, experience, and how many pull-ups or push-ups in a row. Give only what the owner said. Null means unknown or not sure.",
            Log,
            Agents,
            &[
                call("PUT", "/v1/fitness/plan"),
                call("POST", "/v1/setup/marks"),
                call("PUT", "/v1/goals"),
            ],
            object(vec![
                opt("goal", Ty::Enum(TRAINING_GOALS)),
                opt("loseFat", Ty::Boolean),
                opt("targetWeightLb", nullable(number(1.0, 1500.0))),
                opt("targetDate", nullable(day())),
                opt("days", array(Ty::Enum(WEEKDAYS), Some(7)))
                    .describe("The days they train. Empty when they vary."),
                opt("daysPerWeek", nullable(int(1, 7))),
                opt("sessionMinutes", nullable(int(10, 180))),
                opt("experience", nullable(Ty::Enum(EXPERIENCES))),
                opt("pullUps", nullable(int(0, 500))).describe(IN_A_ROW),
                opt("pushUps", nullable(int(0, 500))).describe(IN_A_ROW),
                request_id(),
            ]),
        ),
        spec(
            "set_gear",
            "Change the gear at a place",
            "Says gear is at a place (have: true) or isn't, and what it weighs. weights adds or changes the sizes given and keeps the others; count 0 takes one off. Leave place out for the usual one. Never guess a weight.",
            Log,
            Agents,
            &[call("PUT", "/v1/fitness/plan")],
            object(vec![
                opt("place", text(1, 60)).describe("The place's name."),
                req("gear", Ty::Enum(GEAR_KINDS)),
                opt("have", Ty::Boolean),
                opt(
                    "weights",
                    array(
                        object(vec![
                            req("weight", number(0.5, 300.0)),
                            req("unit", Ty::Enum(WEIGHT_UNITS)),
                            opt("count", nullable(int(0, 40)))
                                .describe("Single pieces, so a pair is 2. Null when unknown."),
                        ]),
                        Some(60),
                    ),
                ),
                request_id(),
            ]),
        ),
        spec(
            "set_body_limit",
            "Change a body limit",
            "Notes an area the plan should be careful with: modify goes lighter, avoidLoading leaves out exercises that load it, none ends it. The note is kept in the owner's words. This is not medical advice.",
            Log,
            Agents,
            &[call("PUT", "/v1/fitness/plan")],
            object(vec![
                req("area", Ty::Enum(BODY_AREAS)),
                req("care", Ty::Enum(CARES)),
                opt("note", max_text(200)),
                request_id(),
            ]),
        ),
        spec(
            "set_exercise_target",
            "Set an exercise target",
            "Sets what to reach on one exercise: reps in a row, a weight with reps, or seconds, and optionally by when. Without a number it is just something to get better at. remove: true ends it.",
            Log,
            Agents,
            &[call("PUT", "/v1/fitness/plan")],
            object(vec![
                id_field("exerciseId", "An exercise id, e.g. pullups."),
                opt("reps", int(1, 500)),
                opt("weight", number(0.5, 2000.0)),
                opt("unit", Ty::Enum(WEIGHT_UNITS)),
                opt("seconds", int(1, 3600)),
                opt("by", day()).describe("A date, YYYY-MM-DD."),
                opt("remove", Ty::Boolean),
                request_id(),
            ]),
        ),
        spec(
            "set_avoided_foods",
            "Change foods to leave out",
            "Adds or removes foods that recipe suggestions leave out. Groups go by id: peanuts, treeNuts, milk, eggs, fish, shellfish, gluten, soy, sesame, meat, pork, beef, alcohol. Anything else is a food by name.",
            Log,
            Agents,
            &[call("PUT", "/v1/goals")],
            object(vec![
                opt("add", array(text(1, 40), Some(40))),
                opt("remove", array(text(1, 40), Some(40))),
                request_id(),
            ]),
        ),
        spec(
            "log_food",
            "Log food",
            "Adds a food to the diary. Give only amounts you know: leave a nutrient out when unknown, never guess 0. source says where the numbers came from.",
            Log,
            Agents,
            &[call("POST", "/v1/nutrition/diary/{day}")],
            object(vec![
                opt("day", day()).describe("A date, YYYY-MM-DD."),
                req("name", text(1, 120)).describe("What was eaten."),
                opt("portion", text(1, 80)).describe(
                    "How much, e.g. \"1 cup\" or \"150 g\". Leave it out when the owner didn't say.",
                ),
                req("source", Ty::Enum(FOOD_SOURCES)).describe(
                    "packageLabel, foodDatabase, or estimate (a guess the owner should check).",
                ),
                opt("calories", amount()).describe("kcal for the portion."),
                opt("proteinG", amount()).describe("Grams of protein."),
                opt("carbsG", amount()).describe("Grams of carbohydrate."),
                opt("fatG", amount()).describe("Grams of fat."),
                request_id(),
            ]),
        ),
        spec(
            "set_meal_share",
            "How much of the dish",
            "Says how much of a whole dish a meal in the diary was, for a dish nobody says the servings of: until then its calories and protein are unknown. Only as the owner said it, never a guess.",
            Log,
            Agents,
            &[
                call("GET", "/v1/nutrition/diary/{day}"),
                call("POST", "/v1/nutrition/diary/{day}/{entryId}/share"),
            ],
            object(vec![
                req("share", number(0.01, 1.0)).describe("1 is all of it, 0.5 half, 0.333 a third."),
                opt("day", day()).describe("The diary day, YYYY-MM-DD; today when left out."),
                opt("entryId", id()).describe("The latest meal that waits for it, when left out."),
                request_id(),
            ]),
        ),
        ActionSpec {
            output: supplements_output(),
            ..spec(
                "list_supplements",
                "Shakes and supplements",
                "Reads the shakes and supplements the owner takes, how much one serving is, how often, and whether it was taken since they got up. Never suggest taking, starting or raising one.",
                Read,
                Agents,
                &[call("GET", "/v1/supplements")],
                object(vec![]),
            )
        },
        spec(
            "log_supplement",
            "Log a shake or supplement",
            "Logs that the owner had one of their shakes or took one of their supplements, now. A shake goes into the diary with its own values, so don't log it as a food too. Only what the owner said they had.",
            Log,
            Agents,
            &[call("POST", "/v1/supplements/{id}/taken")],
            object(vec![
                id_field("id", "An id from list_supplements."),
                opt("servings", positive_number(20.0))
                    .describe("1 when left out. 0.5 is half of the usual amount."),
                request_id(),
            ]),
        ),
        spec(
            "undo_supplement",
            "Take back a logged shake or supplement",
            "Takes back one time a shake or supplement was logged, also from the diary and the kitchen.",
            Log,
            Agents,
            &[call("DELETE", "/v1/supplements/taken/{id}")],
            object(vec![
                id_field("id", "The id log_supplement answered with, or one from list_supplements."),
                request_id(),
            ]),
        ),
        spec(
            "add_pantry_item",
            "Add to pantry",
            "Adds an item to the fridge, freezer or pantry, by name or barcode. Leave quantity out when the owner didn't say how much; never guess it. The owner can undo it from the toast.",
            Log,
            Agents,
            &[call("POST", "/v1/pantry")],
            object(vec![
                opt("name", text(1, 80)).describe("Item name. Give a name or a barcode."),
                opt("barcode", pattern(r"^\d{6,14}$")),
                opt("quantity", positive_number(10_000.0))
                    .describe("Leave out when it isn't known."),
                opt("unit", text(1, 20)).describe("e.g. each, g, ml, can."),
                opt("location", Ty::Enum(PANTRY_LOCATIONS))
                    .describe("Left out, where that food was kept last."),
                opt("expiresOn", day()).describe("A date, YYYY-MM-DD."),
                opt("price", price()).describe("What was paid, when known."),
                request_id(),
            ]),
        ),
        spec(
            "add_pantry_lines",
            "Add several to pantry",
            "Adds several items at once, one line each: \"2 cans black beans\", or only a name when it isn't known how much. Never guess an amount.",
            Log,
            Agents,
            &[call("POST", "/v1/pantry/lines")],
            object(vec![
                req("lines", array(text(1, 160), Some(50))),
                opt("location", Ty::Enum(PANTRY_LOCATIONS))
                    .describe("Left out, where each food was kept last."),
                request_id(),
            ]),
        ),
        ActionSpec {
            untrusted: true,
            output: pantry_output(),
            ..spec(
                "list_pantry",
                "What is in the kitchen",
                "Reads what is in the fridge, freezer and pantry, soonest date first. A null quantity means there is some, but not how much; 0 means it ran out. Use an item's id and version with set_pantry_amount or use_pantry_item.",
                Read,
                Agents,
                &[call("GET", "/v1/pantry")],
                object(vec![
                    opt("q", max_text(80)).describe("Only items whose name contains this."),
                    opt("location", Ty::Enum(PANTRY_LOCATIONS)),
                ]),
            )
        },
        spec(
            "set_pantry_amount",
            "Set how much is left",
            "Corrects how much of an item there is, as the owner says. null means some, but not how much; 0 means it ran out. Set approximate for a rough amount.",
            Log,
            Agents,
            &[call("PATCH", "/v1/pantry/{id}")],
            object(vec![
                id_field("id", "An item id from list_pantry."),
                req("version", int_at_least(0)),
                req("quantity", nullable(amount())),
                opt("approximate", Ty::Boolean),
                opt("unit", text(1, 20)).describe("Leave out to keep the item's unit."),
                request_id(),
            ]),
        ),
        spec(
            "use_pantry_item",
            "Use or throw out an item",
            "Takes some of an item out of the kitchen: used, or threwOut. Without an amount, all of it.",
            Log,
            Agents,
            &[call("POST", "/v1/pantry/{id}/consume")],
            object(vec![
                id_field("id", "An item id from list_pantry."),
                opt("amount", positive_number(100_000.0)).describe("Leave out for all of it."),
                opt("unit", text(1, 20)).describe("Leave out for the item's own unit."),
                req("kind", Ty::Enum(TAKING)),
                request_id(),
            ]),
        ),
        spec(
            "eat_leftovers",
            "Eat leftovers",
            "Takes servings of leftovers and logs them to the diary with the recipe's own nutrition, when it is known.",
            Log,
            Agents,
            &[call("POST", "/v1/pantry/{id}/eat")],
            object(vec![
                id_field("id", "A leftovers item id from list_pantry."),
                req("servings", number(0.05, 50.0)),
                opt("day", day()).describe("The diary day, YYYY-MM-DD; today when left out."),
                request_id(),
            ]),
        ),
        ActionSpec {
            untrusted: true,
            output: shopping_output(),
            ..spec(
                "get_shopping_list",
                "The shopping list",
                "Reads the shopping list: open lines, then the ones ticked in the last day.",
                Read,
                Agents,
                &[call("GET", "/v1/shopping")],
                object(vec![]),
            )
        },
        spec(
            "add_shopping_item",
            "Add to the shopping list",
            "Adds something to buy. Leave the amount out when the owner didn't say it.",
            Log,
            Agents,
            &[call("POST", "/v1/shopping")],
            object(vec![
                req("name", text(1, 120)).describe("What to buy."),
                opt("quantity", positive_number(10_000.0)),
                opt("unit", text(1, 20)).describe("e.g. each, g, can."),
                opt("ranOut", Ty::Boolean)
                    .describe("The kitchen ran out of it; not added twice while it is listed."),
                request_id(),
            ]),
        ),
        spec(
            "tick_shopping_item",
            "Tick off a shopping line",
            "Ticks a line as bought, or clears the tick. Food also goes in the kitchen, where it was kept last unless a location is given.",
            Log,
            Agents,
            &[
                call("POST", "/v1/shopping/{id}/tick"),
                call("POST", "/v1/shopping/{id}/untick"),
            ],
            object(vec![
                id_field("id", "A line id from get_shopping_list."),
                req("ticked", Ty::Boolean),
                opt("location", Ty::Enum(PANTRY_LOCATIONS)),
                request_id(),
            ]),
        ),
        ActionSpec {
            route: Some("^/food/recipes/[^/]+(/cook)?$"),
            ..spec(
                "add_recipe_to_shopping",
                "Add what a recipe is missing",
                "Adds what the open recipe needs and the kitchen lacks to the shopping list. Doing it again adds nothing twice.",
                Log,
                Agents,
                &[call("POST", "/v1/shopping/recipes/{recipeId}")],
                object(vec![
                    opt("recipeId", id()).describe("Defaults to the recipe on screen."),
                    request_id(),
                ]),
            )
        },
        // ---- Dinners ----
        ActionSpec {
            untrusted: true,
            output: dinners_output(),
            ..spec(
                "get_dinners",
                "Dinners for the week",
                "Reads the next seven dinners, each with why, what to buy for them and what that costs as far as known. Only a suggestion until the owner chooses; null is unknown.",
                Read,
                Agents,
                &[call("GET", "/v1/dinners")],
                object(vec![max_minutes()]),
            )
        },
        ActionSpec {
            untrusted: true,
            output: eat_now_output(),
            ..spec(
                "what_can_i_eat",
                "What to eat now",
                "Reads what can be eaten right now, the best fit first: leftovers and ready food in the kitchen, saved shakes, and quick dishes, each with why, and what is left of the day. Null is unknown.",
                Read,
                Agents,
                &[call("GET", "/v1/eat-now")],
                object(vec![]),
            )
        },
        spec(
            "swap_dinner",
            "Something else for dinner",
            "Puts another dish on one evening: the next suggestion, or the recipe given in to.",
            Log,
            Agents,
            &[
                call("POST", "/v1/dinners/{day}/swap"),
                call("PUT", "/v1/dinners/{day}"),
            ],
            object(vec![
                req("day", day()),
                id_field("recipeId", "The recipe to swap away, from get_dinners."),
                opt("to", id()).describe("A recipe to have instead, from suggest_recipes."),
                request_id(),
            ]),
        ),
        spec(
            "skip_dinner",
            "Not cooking an evening",
            "Leaves an evening without a dinner to cook, or with skip false suggests one again.",
            Log,
            Agents,
            &[
                call("PUT", "/v1/dinners/{day}"),
                call("DELETE", "/v1/dinners/{day}"),
            ],
            object(vec![req("day", day()), req("skip", Ty::Boolean), request_id()]),
        ),
        spec(
            "shop_for_dinners",
            "Shop for the dinners",
            "Puts foods the dinners need on the shopping list and settles on these dinners. What is listed already isn't added twice. The owner confirms first.",
            Confirm,
            Agents,
            &[call("POST", "/v1/dinners/list")],
            object(vec![
                req("foods", array(id(), Some(200)))
                    .describe("Which foods, from buy or check of get_dinners."),
                max_minutes().describe("The limit get_dinners was read with."),
                request_id(),
            ]),
        ),
        spec(
            "set_recipe_servings",
            "How many a recipe feeds",
            "Keeps how many a recipe feeds when it doesn't say, so leftovers and protein can count. Only what the owner said, never an estimate. The owner confirms first.",
            Confirm,
            Agents,
            &[
                call("GET", "/v1/recipes/{recipeId}"),
                call("PATCH", "/v1/recipes/{recipeId}"),
            ],
            object(vec![
                id_field("recipeId", "The recipe."),
                req("servings", nullable(int(1, 1000))).describe("null is not known after all."),
                request_id(),
            ]),
        ),
        ActionSpec {
            route: Some("^/career$"),
            ..spec(
                "add_career_log",
                "Log career activity",
                "Appends an activity line to a job lead. On a lead, leadId defaults to the one open.",
                Log,
                Agents,
                &[call("POST", "/v1/career/{leadId}/log")],
                object(vec![
                    opt("leadId", id()).describe("The lead, from the Career screen."),
                    req("text", text(1, 500)).describe("What happened."),
                    request_id(),
                ]),
            )
        },
        ActionSpec {
            route: Some("^/food/recipes/[^/]+(/cook)?$"),
            ..spec(
                "complete_recipe_cook",
                "I cooked this",
                "Records cooking the open recipe: logs what was eaten, when known, and, if deductPantry, takes the ingredients out of the pantry. When nobody says how many it feeds, ask for share, never guess. A recipe cooked in the last hours is refused unless again is true. The owner confirms first.",
                Confirm,
                Agents,
                &[call("POST", "/v1/cooking/recipes/{recipeId}/complete")],
                object(vec![
                    opt("recipeId", id()).describe("Defaults to the recipe on screen."),
                    opt("servingsEaten", number(0.05, 50.0)).describe("1 when left out."),
                    opt("share", number(0.01, 1.0)).describe(
                        "How much of the whole dish they ate, only as the owner said it: 1 is all, 0.5 half, 0.333 a third.",
                    ),
                    req("deductPantry", Ty::Boolean),
                    opt("feeds", number(0.05, 100.0)).describe(
                        "How many portions it made, only when the owner says so. A recipe that doesn't say keeps it.",
                    ),
                    opt("scale", number(0.1, 20.0)).describe(
                        "How much of the recipe was made: 2 for twice as much. Defaults to the cook under way's.",
                    ),
                    opt("again", Ty::Boolean)
                        .describe("The owner cooked it a second time, not the same time twice."),
                    request_id(),
                ]),
            )
        },
        // ---- Owner-only: the app's forms ----
        spec(
            "remove_body_weight",
            "Remove a weight reading",
            "Removes a body weight reading. It can be restored.",
            Log,
            Owner,
            &[call("DELETE", "/v1/body/weight/{id}")],
            object(vec![id_field("id", "The reading."), request_id()]),
        ),
        spec(
            "restore_body_weight",
            "Restore a weight reading",
            "Brings back a removed body weight reading.",
            Log,
            Owner,
            &[call("POST", "/v1/body/weight/{id}/restore")],
            object(vec![id_field("id", "The reading."), request_id()]),
        ),
        spec(
            "update_pantry_item",
            "Edit a pantry item",
            "Moves an item, or changes its name, its dates or what one of it holds.",
            Log,
            Owner,
            &[call("PATCH", "/v1/pantry/{id}")],
            object(vec![
                id_field("id", "The pantry item."),
                req("version", int_at_least(0)),
                opt("name", text(1, 80)),
                opt("location", Ty::Enum(PANTRY_LOCATIONS)),
                opt("expiresOn", nullable(day())).describe("null clears it."),
                opt("openedOn", nullable(day())).describe("null when it isn't open."),
                opt(
                    "each",
                    nullable(object(vec![
                        req("amount", positive_number(100_000.0)),
                        req("unit", text(1, 20)),
                    ])),
                )
                .describe("What one of it holds: 1 can is 400 g."),
                request_id(),
            ]),
        ),
        spec(
            "check_pantry_item",
            "Still there",
            "Notes that an item is still there as it was recorded.",
            Log,
            Owner,
            &[call("POST", "/v1/pantry/{id}/check")],
            object(vec![id_field("id", "The pantry item."), request_id()]),
        ),
        spec(
            "undo_pantry_change",
            "Undo a pantry change",
            "Takes back one change to a pantry item, unless something later settled it.",
            Log,
            Owner,
            &[call("POST", "/v1/pantry/events/{event}/undo")],
            object(vec![
                req("event", int_at_least(1)).describe("The change, from the item's history."),
                request_id(),
            ]),
        ),
        spec(
            "undo_recipe_cook",
            "Undo a cook",
            "Takes a cooked meal out of the diary and puts back exactly what it took from the kitchen.",
            Confirm,
            Owner,
            &[call("POST", "/v1/cooking/cooks/{cookId}/undo")],
            object(vec![id_field("cookId", "The cook."), request_id()]),
        ),
        spec(
            "keep_leftovers",
            "Keep leftovers",
            "Puts servings of a finished cook in the kitchen.",
            Log,
            Owner,
            &[call("POST", "/v1/cooking/cooks/{cookId}/leftovers")],
            object(vec![
                id_field("cookId", "The cook."),
                req("servings", number(0.05, 100.0)),
                req("location", Ty::Enum(PANTRY_LOCATIONS)),
                request_id(),
            ]),
        ),
        spec(
            "choose_dinner",
            "Choose a dinner",
            "Settles what an evening is: a recipe to cook, its leftovers, or no cooking.",
            Log,
            Owner,
            &[call("PUT", "/v1/dinners/{day}")],
            object(vec![
                req("day", day()),
                req("kind", Ty::Enum(DINNER_KINDS)),
                opt("recipeId", id()).describe("Unless it is out."),
                request_id(),
            ]),
        ),
        spec(
            "remove_shopping_item",
            "Remove a shopping line",
            "Removes a line from the shopping list. It can be restored.",
            Log,
            Owner,
            &[call("DELETE", "/v1/shopping/{id}")],
            object(vec![id_field("id", "The line."), request_id()]),
        ),
        spec(
            "restore_shopping_item",
            "Restore a shopping line",
            "Brings back a removed shopping line.",
            Log,
            Owner,
            &[call("POST", "/v1/shopping/{id}/restore")],
            object(vec![id_field("id", "The line."), request_id()]),
        ),
        spec(
            "correct_training_set",
            "Correct a set",
            "Replaces what was logged for a set with what was really done, against the version shown.",
            Log,
            Owner,
            &[call("PUT", "/v1/fitness/plan/sets/{id}")],
            object(
                [id_field("id", "The set."), req("version", int_at_least(1))]
                    .into_iter()
                    .chain(set_fields())
                    .chain([request_id()])
                    .collect(),
            ),
        ),
        spec(
            "remove_training_set",
            "Remove a set",
            "Removes a logged set; it counts nowhere. It can be restored.",
            Log,
            Owner,
            &[call("DELETE", "/v1/fitness/plan/sets/{id}")],
            object(vec![id_field("id", "The set."), request_id()]),
        ),
        spec(
            "restore_training_set",
            "Restore a set",
            "Brings back a removed set.",
            Log,
            Owner,
            &[call("POST", "/v1/fitness/plan/sets/{id}/restore")],
            object(vec![id_field("id", "The set."), request_id()]),
        ),
        spec(
            "undo_workout_round",
            "Undo a round",
            "Takes back sets of a workout that were just logged together, with the rest after them.",
            Log,
            Owner,
            &[call("POST", "/v1/fitness/plan/sessions/{id}/undo")],
            object(vec![
                id_field("id", "The workout."),
                req("sets", array(id(), Some(16))),
                request_id(),
            ]),
        ),
        spec(
            "correct_logged_weights",
            "Correct logged weights",
            "After the weight of dumbbells or kettlebells was corrected: gives the sets logged with the old one the right weight, or none, all or nothing. With workout, the one in progress gets new targets.",
            Log,
            Owner,
            &[call("POST", "/v1/fitness/plan/gear/correct")],
            object(vec![
                id_field("place", "The place with that gear."),
                req(
                    "changes",
                    array(
                        object(vec![
                            req(
                                "sets",
                                array(
                                    object(vec![
                                        id_field("id", "The set."),
                                        req("version", int_at_least(1)),
                                    ]),
                                    Some(500),
                                ),
                            ),
                            req("weight", nullable(number(0.0, 1500.0)))
                                .describe("Null is no weight."),
                            req("unit", Ty::Enum(WEIGHT_UNITS)),
                        ]),
                        Some(20),
                    ),
                ),
                req("workout", Ty::Boolean),
                request_id(),
            ]),
        ),
        spec(
            "reopen_workout",
            "Reopen a workout",
            "Puts a finished workout back in progress.",
            Log,
            Owner,
            &[call("POST", "/v1/fitness/plan/sessions/{id}/reopen")],
            object(vec![id_field("id", "The workout."), request_id()]),
        ),
        spec(
            "remove_workout",
            "Remove a workout",
            "Removes a workout with its sets; they count nowhere. It can be restored.",
            Log,
            Owner,
            &[call("DELETE", "/v1/fitness/plan/sessions/{id}")],
            object(vec![id_field("id", "The workout."), request_id()]),
        ),
        spec(
            "restore_workout",
            "Restore a workout",
            "Brings back a removed workout and the sets removed with it.",
            Log,
            Owner,
            &[call("POST", "/v1/fitness/plan/sessions/{id}/restore")],
            object(vec![id_field("id", "The workout."), request_id()]),
        ),
        spec(
            "remove_pantry_item",
            "Remove a pantry item",
            "Removes a pantry item that was never there. It can be restored.",
            Log,
            Owner,
            &[call("DELETE", "/v1/pantry/{id}")],
            object(vec![id_field("id", "The pantry item."), request_id()]),
        ),
        spec(
            "restore_pantry_item",
            "Restore a pantry item",
            "Brings back a removed pantry item.",
            Log,
            Owner,
            &[call("POST", "/v1/pantry/{id}/restore")],
            object(vec![id_field("id", "The pantry item."), request_id()]),
        ),
        spec(
            "set_pantry_price",
            "Record a price paid",
            "Records what a pantry item cost, for the whole package or for the amount and unit given.",
            Log,
            Owner,
            &[call("POST", "/v1/pantry/{id}/price")],
            object(
                [id_field("id", "The pantry item.")]
                    .into_iter()
                    .chain(price_fields())
                    .chain([request_id()])
                    .collect(),
            ),
        ),
        spec(
            "link_ingredient_food",
            "Link an ingredient to a food",
            "Links an ingredient to a FoodData Central food for its nutrition. It replaces any automatic match.",
            Log,
            Owner,
            &[call("PUT", "/v1/ingredients/{id}/fdc")],
            object(vec![
                id_field("ingredientId", "The ingredient."),
                fdc_id(),
                request_id(),
            ]),
        ),
        spec(
            "reject_ingredient_food",
            "Reject a food match",
            "Marks a FoodData Central food as wrong for an ingredient: it is never linked automatically or offered again.",
            Log,
            Owner,
            &[call("PUT", "/v1/ingredients/{id}/fdc/rejections/{fdcId}")],
            object(vec![
                id_field("ingredientId", "The ingredient."),
                fdc_id(),
                request_id(),
            ]),
        ),
        spec(
            "load_usda_source",
            "Load USDA food data",
            "Turns on a FoodData Central release and downloads it. The owner confirms the download first.",
            Confirm,
            Owner,
            &[
                call("PATCH", "/v1/library/sources/{source}"),
                call("POST", "/v1/library/refresh"),
            ],
            object(vec![
                req("source", Ty::Enum(USDA_SOURCES)),
                req("version", int_at_least(0)).describe("The source version shown."),
                request_id(),
            ]),
        ),
        spec(
            "add_career_lead",
            "Add a lead",
            "Adds a job lead at the sourced stage, with an optional next step.",
            Log,
            Owner,
            &[call("POST", "/v1/career")],
            object(vec![
                req("company", text(1, 120)).describe("The company."),
                req("role", text(1, 120)).describe("The role."),
                opt("next", text(1, 500)).describe("The next step."),
                opt("dueOn", day()).describe("A date, YYYY-MM-DD."),
                request_id(),
            ]),
        ),
        spec(
            "set_career_stage",
            "Move a lead's stage",
            "Moves a lead to another stage, against the version shown.",
            Log,
            Owner,
            &[call("PATCH", "/v1/career/{leadId}")],
            object(vec![
                id_field("leadId", "The lead."),
                req("version", int_at_least(0)),
                req("stage", Ty::Enum(CAREER_STAGES)),
                request_id(),
            ]),
        ),
        spec(
            "set_career_next_step",
            "Set a lead's next step",
            "Sets or clears (no text) a lead's next step, against the version shown.",
            Log,
            Owner,
            &[call("PATCH", "/v1/career/{leadId}")],
            object(vec![
                id_field("leadId", "The lead."),
                req("version", int_at_least(0)),
                opt("text", text(1, 500)).describe("The step; leave out to clear."),
                opt("dueOn", day()).describe("A date, YYYY-MM-DD."),
                opt("time", pattern(r"^\d{2}:\d{2}$")),
                request_id(),
            ]),
        ),
        spec(
            "complete_career_step",
            "Tick off a next step",
            "Logs a lead's next step as done, then clears it.",
            Log,
            Owner,
            &[call("POST", "/v1/career/{leadId}/done")],
            object(vec![
                id_field("leadId", "The lead."),
                req("text", text(1, 500)).describe("The step that was done."),
                request_id(),
            ]),
        ),
        spec(
            "reopen_career_step",
            "Take back a finished step",
            "Undoes complete_career_step: the step is next again and its log entry goes.",
            Log,
            Owner,
            &[call("POST", "/v1/career/{leadId}/reopen")],
            object(vec![
                id_field("leadId", "The lead."),
                req("dueOn", day()).describe("The day it was due, YYYY-MM-DD."),
                opt("time", pattern(r"^\d{2}:\d{2}$")),
                request_id(),
            ]),
        ),
        spec(
            "delete_career_lead",
            "Delete a lead",
            "Deletes a lead. It can be restored.",
            Log,
            Owner,
            &[call("DELETE", "/v1/career/{leadId}")],
            object(vec![id_field("leadId", "The lead."), request_id()]),
        ),
        spec(
            "restore_career_lead",
            "Restore a lead",
            "Brings back a deleted lead.",
            Log,
            Owner,
            &[call("POST", "/v1/career/{leadId}/restore")],
            object(vec![id_field("leadId", "The lead."), request_id()]),
        ),
        spec(
            "add_cash_entry",
            "Add a cash entry",
            "Keeps a cash expense (\"$6.40 coffee\") waiting to sync with the budget until the owner picks its account, payee and category. Until then it is in no figure.",
            Log,
            Owner,
            &[call("POST", "/v1/money/cash")],
            object(vec![
                req("amountCents", int(1, 1_000_000_000)),
                opt("memo", max_text(120)),
                opt("spentOn", day()).describe("A date, YYYY-MM-DD; today when left out."),
                request_id(),
            ]),
        ),
        spec(
            "complete_cash_entry",
            "Send a cash entry to the budget",
            "Gives a waiting cash entry its account, payee and category (or Ready to Assign), then sends it to the budget, or keeps it waiting to sync if the budget can't be reached.",
            Log,
            Owner,
            &[call("PUT", "/v1/money/outbox/{id}/details")],
            object(vec![
                id_field("id", "The cash entry."),
                req("accountId", text(1, 200)),
                req("payee", text(1, 120)),
                req("categoryKind", Ty::Enum(CATEGORY_KINDS)),
                opt("categoryId", text(1, 200)).describe("Required when categoryKind is category."),
                request_id(),
            ]),
        ),
        spec(
            "discard_money_change",
            "Discard a waiting change",
            "Discards a budget change that is waiting to sync or on the review list. It can be restored.",
            Log,
            Owner,
            &[call("DELETE", "/v1/money/outbox/{id}")],
            object(vec![id_field("id", "The waiting change."), request_id()]),
        ),
        spec(
            "restore_money_change",
            "Restore a discarded change",
            "Brings back a discarded budget change; it waits to sync again.",
            Log,
            Owner,
            &[call("POST", "/v1/money/outbox/{id}/restore")],
            object(vec![id_field("id", "The waiting change."), request_id()]),
        ),
    ]
}

/// Every action, in catalog order.
pub fn registry() -> &'static [ActionSpec] {
    static REGISTRY: OnceLock<Vec<ActionSpec>> = OnceLock::new();
    REGISTRY.get_or_init(build)
}

pub fn spec(name: &str) -> Option<&'static ActionSpec> {
    registry().iter().find(|spec| spec.name == name)
}

/// The checked-in contract (`contracts/actions.schema.json`).
pub fn export() -> Value {
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "Personal Coach actions",
        "description": "Generated by `cargo run -p coach-core --bin emit-actions` from coach_core::actions::registry. Do not edit by hand.",
        "actions": registry().iter().map(ActionSpec::to_json).collect::<Vec<_>>(),
    })
}

pub fn export_pretty() -> String {
    let mut text = serde_json::to_string_pretty(&export()).unwrap_or_default();
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    const CHECKED_IN: &str = include_str!("../../../../contracts/actions.schema.json");

    #[test]
    fn the_checked_in_contract_is_fresh() {
        assert!(
            CHECKED_IN.replace("\r\n", "\n") == export_pretty(),
            "contracts/actions.schema.json is stale: run `cargo run -p coach-core --bin emit-actions`"
        );
    }

    #[test]
    fn every_action_is_named_once_tiered_and_writes_take_a_request_id() {
        let mut names = HashSet::new();
        for spec in registry() {
            assert!(names.insert(spec.name), "{} twice", spec.name);
            assert!(
                spec.name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c == '_'),
                "{} is not snake_case",
                spec.name
            );
            assert!(!spec.calls.is_empty() && !spec.description.is_empty());
            let Ty::Object(fields) = &spec.input else {
                panic!("{} input must be an object", spec.name);
            };
            let request_id = fields.iter().find(|f| f.name == "requestId");
            if spec.writes() {
                assert!(
                    request_id.is_some_and(|f| !f.required && f.ty == uuid()),
                    "{} writes and must take an optional UUID requestId",
                    spec.name
                );
            } else {
                assert!(
                    request_id.is_none(),
                    "{} reads and takes no requestId",
                    spec.name
                );
            }
            assert_eq!(spec.input.to_json()["additionalProperties"], false);
        }
        let exported = export();
        let first = &exported["actions"][2];
        assert_eq!(first["name"], "mark_schedule_block_done");
        assert_eq!(
            (
                &first["tier"],
                &first["tierName"],
                &first["annotations"]["consequentialHint"]
            ),
            (&json!(2), &json!("log"), &json!(true))
        );
    }
}
