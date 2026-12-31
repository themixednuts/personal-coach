//! "Tell the coach" (`POST /v1/coach/parse`): text, typed or spoken, → action proposals from
//! the deterministic grammar (`coach_core::actions::parse`). It never writes: it reads the
//! exercise library, the workout in progress, the owner's units, the schedule's expected items
//! and USDA nutrition in one read transaction, and returns proposals for the owner to confirm
//! through the action layer. Each proposal carries a fresh `requestId`, so saving it twice
//! can't log twice.

use std::{collections::HashSet, sync::Arc};

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    routing::post,
};
use coach_core::{
    actions::parse::{
        DinnersAhead, ExerciseRef, FoodMatch, FoodQuery, FoodRef, FoodResolver, KitchenPlans,
        ParseContext, ParseOutcome, SessionRef, SupplementRef, WeightUnit, parse,
    },
    exercises::{Exercise, Force},
    plan::Units,
    recipe_nutrition,
    suggest::{compact_key, match_key},
    supplements::Kind,
    units::Quantity,
};
use drizzle::core::expr::eq;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    awake::Awake,
    clock,
    recipes::nutrition::load_foods,
    schedule::{ScheduleSources, expected},
    storage::{CoachDb, DbResult, Schema, SelectCanonicalIngredient, StorageError, Tx},
};

pub(crate) type Reply = (StatusCode, String);

const MAX_TEXT: usize = 500;

/// What parsing reads: shared by `/v1/coach/parse` and `/v1/voice/transcribe?parse=true`.
#[derive(Clone)]
pub struct Coach {
    db: CoachDb,
    exercises: Arc<Vec<ExerciseRef>>,
    schedule: Arc<ScheduleSources>,
}

impl Coach {
    pub fn new(db: CoachDb, exercises: Vec<ExerciseRef>, schedule: Arc<ScheduleSources>) -> Self {
        Self {
            schedule,
            db,
            exercises: Arc::new(exercises),
        }
    }
}

/// The library as the grammar sees it: holds are the exercises with static force.
pub fn exercise_refs(library: &[Exercise]) -> Vec<ExerciseRef> {
    library
        .iter()
        .map(|exercise| ExerciseRef {
            id: exercise.id.clone(),
            name: exercise.name.clone(),
            aliases: exercise.aliases.clone(),
            hold: exercise.force == Some(Force::Static),
        })
        .collect()
}

pub fn routes(coach: Coach) -> Router {
    Router::new()
        .route("/parse", post(parse_text))
        .with_state(coach)
}

fn no_store() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    headers
}

fn invalid(message: &str) -> Reply {
    (StatusCode::UNPROCESSABLE_ENTITY, message.into())
}

fn unavailable(error: StorageError) -> Reply {
    eprintln!("Coach parse storage unavailable: {error}");
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "Couldn't read your plan and schedule. Try again.".into(),
    )
}

/// USDA nutrition for a food as written, read-only: the food's canonical ingredient (by match
/// key; never created here), its linked FDC food, and grams the line settles without choice.
struct StoredFoods<'a, 't> {
    tx: &'a Tx<'t>,
    s: Schema,
}

impl FoodResolver for StoredFoods<'_, '_> {
    fn food(&self, query: &FoodQuery<'_>) -> Option<FoodMatch> {
        let key = match_key(query.name, None)?;
        let canonical: SelectCanonicalIngredient = self
            .tx
            .select(())
            .from(self.s.canonical_ingredient)
            .r#where(eq(
                self.s.canonical_ingredient.compact_key,
                compact_key(&key),
            ))
            .get()
            .ok()??;
        let index = load_foods(self.tx, self.s, &HashSet::from([canonical.id.clone()])).ok()?;
        let food = index.food(&canonical.id)?;
        let quantity = Quantity::from_f64(query.quantity)?;
        let grams = recipe_nutrition::grams(
            quantity,
            query.unit,
            query.text,
            &canonical.name_key,
            &food.portions,
        )
        .ok()?;
        let scale = |per_100g: Option<f64>| per_100g.map(|v| v * grams / 100.0);
        Some(FoodMatch {
            source: food.description.clone(),
            grams,
            kcal: scale(food.per_100g.kcal),
            protein_g: scale(food.per_100g.protein_g),
            carbs_g: scale(food.per_100g.carbs_g),
            fat_g: scale(food.per_100g.fat_g),
        })
    }
}

/// The dinners ahead and the shopping list, as their screens show them.
struct StoredPlans<'a, 't> {
    tx: &'a Tx<'t>,
    s: Schema,
}

impl KitchenPlans for StoredPlans<'_, '_> {
    fn dinners(&self) -> Option<DinnersAhead> {
        read_plans("dinners", crate::dinners::ahead(self.tx, self.s))
    }

    fn list(&self) -> Option<Vec<FoodRef>> {
        read_plans("shopping list", crate::shopping::open_refs(self.tx, self.s))
    }
}

fn read_plans<T>(what: &str, read: DbResult<T>) -> Option<T> {
    read.inspect_err(|error| eprintln!("Coach parse: the {what} can't be read: {error}"))
        .ok()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ParseRequest {
    pub(crate) text: String,
    /// The exercise open on screen, for a bare number ("12").
    #[serde(default)]
    pub(crate) exercise_id: Option<String>,
    /// An id the owner picked from an earlier outcome's `choices`.
    #[serde(default)]
    pub(crate) choice: Option<String>,
}

async fn parse_text(
    State(coach): State<Coach>,
    Json(input): Json<ParseRequest>,
) -> Result<(HeaderMap, Json<ParseOutcome>), Reply> {
    Ok((no_store(), Json(parse_request(&coach, input).await?)))
}

/// Parses one text against the stored context. Reads only; never writes.
pub(crate) async fn parse_request(
    coach: &Coach,
    input: ParseRequest,
) -> Result<ParseOutcome, Reply> {
    let text = input.text.trim().to_owned();
    if text.is_empty() || text.chars().count() > MAX_TEXT {
        return Err(invalid("Say or type up to 500 characters."));
    }
    if let Some(id) = &input.exercise_id
        && !coach.exercises.iter().any(|e| &e.id == id)
    {
        return Err(invalid("Unknown exercise."));
    }
    let page = expected::load(&coach.schedule, None)
        .await
        .map_err(|_| invalid("Couldn't read today's schedule."))?;
    let blocks = expected::block_refs(&page);
    let exercises = coach.exercises.clone();
    let mut outcome = coach
        .db
        .read(move |tx, s| {
            let units = match crate::plan::read_plan(tx, s)?.plan.units {
                Units::Kg => WeightUnit::Kg,
                Units::Lb => WeightUnit::Lb,
            };
            let session = crate::plan::active_session(tx, s)?;
            let session = session.map(|row| SessionRef {
                exercise_ids: row.workout["exercises"]
                    .as_array()
                    .map(|list| {
                        list.iter()
                            .filter_map(|e| e["exerciseId"].as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default(),
                id: row.id,
            });
            let foods = StoredFoods { tx, s };
            let supplements: Vec<SupplementRef> = crate::supplements::last_taken(tx, s)?
                .into_iter()
                .map(|(row, taken_at)| SupplementRef {
                    id: row.id,
                    amount: match (row.payload.kind, row.payload.parts.as_slice()) {
                        (Kind::Supplement, [one]) => one.amount.zip(one.unit.clone()),
                        _ => None,
                    },
                    shake: row.payload.kind == Kind::Shake,
                    name: row.payload.name,
                    taken_at,
                })
                .collect();
            let today = clock::today();
            let ctx = ParseContext {
                exercises: &exercises,
                session: session.as_ref(),
                current_exercise: input.exercise_id.as_deref(),
                units,
                blocks: &blocks,
                supplements: &supplements,
                foods: &foods,
                kitchen: &StoredPlans { tx, s },
                now: clock::now().to_zoned_datetime(clock::zone()).datetime(),
                evening: Awake::load(tx, s, today, today)?.evening(),
                choice: input.choice.as_deref(),
            };
            Ok(parse(&text, &ctx))
        })
        .await
        .map_err(unavailable)?;
    for proposal in &mut outcome.proposals {
        if let Value::Object(map) = &mut proposal.input {
            map.insert("requestId".into(), json!(uuid::Uuid::new_v4().to_string()));
        }
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use axum::response::IntoResponse;
    use coach_core::{actions::spec, exercises::Exercise};

    use super::*;
    use crate::{
        foods::tests::temp_db,
        library::fdc::fixtures,
        storage::{InsertCareerLead, InsertIngredientFdcMap},
    };

    fn library() -> Vec<ExerciseRef> {
        let raw = crate::exercises::Library::load().unwrap();
        let exercises: &[Exercise] = raw.exercises();
        exercise_refs(exercises)
    }

    async fn call(coach: &Coach, body: Value) -> (StatusCode, Value) {
        let response = match parse_text(
            State(coach.clone()),
            Json(serde_json::from_value(body).unwrap()),
        )
        .await
        {
            Ok(ok) => ok.into_response(),
            Err(reply) => reply.into_response(),
        };
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn row_counts(db: &CoachDb) -> Vec<usize> {
        db.read(|tx, s| {
            Ok(vec![
                tx.select(())
                    .from(s.training_set)
                    .all::<crate::storage::SelectTrainingSet, _, _>()?
                    .len(),
                tx.select(())
                    .from(s.body_weight)
                    .all::<crate::storage::SelectBodyWeight, _, _>()?
                    .len(),
                tx.select(())
                    .from(s.food_log)
                    .all::<crate::storage::SelectFoodLog, _, _>()?
                    .len(),
                tx.select(())
                    .from(s.budget_outbox)
                    .all::<crate::storage::SelectBudgetOutbox, _, _>()?
                    .len(),
                tx.select(())
                    .from(s.canonical_ingredient)
                    .all::<SelectCanonicalIngredient, _, _>()?
                    .len(),
                tx.select(())
                    .from(s.schedule_block_done)
                    .all::<crate::storage::SelectScheduleBlockDone, _, _>()?
                    .len(),
            ])
        })
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn parse_proposes_from_stored_context_and_never_writes() {
        let (db, path) = temp_db("coach-parse");
        // USDA data and one linked ingredient, plus a career step due today.
        fixtures::load(&db).await;
        let today = crate::foods::today().to_string();
        db.write_fixture(move |tx, s| {
            crate::ingredients::ensure(tx, s, "white rice")?;
            tx.insert(s.ingredient_fdc_map)
                .values([InsertIngredientFdcMap::new("white-rice", 169_756, "owner")])
                .execute()?;
            tx.insert(s.career_lead)
                .values([InsertCareerLead::new(
                    "northwind",
                    "Northwind Freight",
                    "Staff Engineer",
                    "applied",
                    vec![],
                )
                .with_request_id(crate::storage::nullable(Some("lead-request-1")))
                .with_request_body(crate::storage::nullable(Some("{}")))
                .with_next_text(crate::storage::nullable(Some("Send 2 samples")))
                .with_next_due_on(crate::storage::nullable(Some(today.as_str())))])
                .execute()?;
            Ok(())
        })
        .await
        .unwrap();
        let coach = Coach::new(
            db.clone(),
            library(),
            Arc::new(crate::schedule::sources(
                db.clone(),
                crate::money::Money::offline(db.clone()),
                crate::plan::test_library(),
            )),
        );
        let before = row_counts(&db).await;

        let cases = [
            ("push-up 10", "log_training_set"),
            ("weighed 182.4", "log_body_weight"),
            ("$6.40 coffee", "add_cash_entry"),
            ("+1 lime", "add_pantry_item"),
            ("1 cup white rice", "log_food"),
            ("done with Northwind", "complete_career_step"),
        ];
        for (text, tool) in cases {
            let (status, out) = call(&coach, json!({"text": text})).await;
            assert_eq!(status, StatusCode::OK, "{text}: {out}");
            assert_eq!(
                (out["status"].as_str(), out["proposals"][0]["tool"].as_str()),
                (Some("match"), Some(tool)),
                "{text}: {out:#}"
            );
            let proposal = &out["proposals"][0];
            assert!(
                uuid::Uuid::parse_str(proposal["input"]["requestId"].as_str().unwrap()).is_ok()
            );
            assert!(
                spec(tool)
                    .unwrap()
                    .input
                    .validate(&proposal["input"])
                    .is_empty(),
                "{text}"
            );
            // Every number in the input is cited with its source (coach-core checks the sources).
            for (field, value) in proposal["input"].as_object().unwrap() {
                if value.is_number() {
                    assert!(
                        proposal["numbers"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|n| n["field"] == field.as_str()),
                        "{text}: {field} has no source"
                    );
                }
            }
        }

        let (_, rice) = call(&coach, json!({"text": "1 cup white rice"})).await;
        assert_eq!(
            rice["proposals"][0]["input"]["calories"], 675.0,
            "185 g at 365 kcal/100 g (USDA)"
        );
        let (_, dinner) = call(&coach, json!({"text": "what's for dinner tonight"})).await;
        assert_eq!(dinner["screen"]["href"], "/food/dinners");
        assert!(
            dinner["reason"]
                .as_str()
                .unwrap()
                .ends_with("nothing fits yet."),
            "{dinner:#}"
        );
        let (_, line) = call(&coach, json!({"text": "tick off milk"})).await;
        assert_eq!(line["reason"], "Milk isn't on your shopping list.");

        let (_, unknown) = call(&coach, json!({"text": "ate a banana"})).await;
        assert_eq!(
            (
                unknown["status"].as_str(),
                unknown["screen"]["href"].as_str()
            ),
            (Some("incomplete"), Some("/food#log-food"))
        );
        let (_, nothing) = call(&coach, json!({"text": "call mom"})).await;
        assert_eq!(
            (&nothing["status"], &nothing["screen"]),
            (&json!("noMatch"), &Value::Null)
        );
        let (_, named) = call(&coach, json!({"text": "open pantry"})).await;
        assert_eq!(
            (&named["status"], &named["screen"]["href"]),
            (&json!("noMatch"), &json!("/food/pantry"))
        );
        assert_eq!(
            call(&coach, json!({"text": "  "})).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            call(&coach, json!({"text": "12", "exerciseId": "nope"}))
                .await
                .0,
            StatusCode::UNPROCESSABLE_ENTITY
        );

        assert_eq!(row_counts(&db).await, before, "parsing writes nothing");
        drop(coach);
        drop(db);
        let _ = std::fs::remove_file(path);
    }
}
