use axum::response::{IntoResponse, Response};
use coach_core::{
    food::Nutrients,
    ingredient_line::parse as parse_ingredient,
    recipe::{DeclaredNutrition, DeclaredNutritionBasis},
};
use serde_json::{Value, json};

use super::*;
use crate::foods::tests::temp_db;
use crate::recipes::store::{IngredientDraft, RecipeDraft, StepDraft, ingest_draft, seed_catalog};
use crate::storage::{InsertPantryItem, SelectPantryEvent};

async fn read_body(response: Response) -> (StatusCode, Value) {
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn post_complete(db: &CoachDb, id: &str, body: Value) -> (StatusCode, Value) {
    let res = match cooks::complete(
        State(db.clone()),
        Path(id.to_owned()),
        Json(serde_json::from_value(body).unwrap()),
    )
    .await
    {
        Ok(r) => r,
        Err(reply) => reply.into_response(),
    };
    read_body(res).await
}

fn sample_draft(
    id: &str,
    source_id: &str,
    name: &str,
    lines: &[&str],
    nutrition: Option<DeclaredNutrition>,
) -> RecipeDraft {
    RecipeDraft {
        preferred_id: Some(id.to_owned()),
        source_id: source_id.to_owned(),
        source_key: id.to_owned(),
        canonical_url: None,
        raw_url: None,
        source_name: Some(source_id.to_owned()),
        label: None,
        name: name.to_owned(),
        description: None,
        image_source_url: None,
        image_path: None,
        video_url: None,
        servings: Some(4),
        yield_text: None,
        serving_size: None,
        total_minutes: Some(30),
        prep_minutes: None,
        cook_minutes: None,
        category: Some("Main".to_owned()),
        course: Some("main".to_owned()),
        area: None,
        cuisine: None,
        tags: vec![],
        declared_nutrition: nutrition,
        ingredients: lines
            .iter()
            .map(|line| IngredientDraft {
                section: None,
                ingredient: parse_ingredient(line),
                guide_key: None,
            })
            .collect(),
        steps: vec![
            StepDraft {
                text: "Prep the ingredients.".to_owned(),
                section: Some("Prep".to_owned()),
                minutes: Some(10),
                cue: None,
            },
            StepDraft {
                text: "Cook until tender.".to_owned(),
                section: Some("Cook".to_owned()),
                minutes: Some(20),
                cue: Some("Simmer gently.".to_owned()),
            },
        ],
        private: false,
        created_at_override: None,
    }
}

#[tokio::test]
async fn cook_view_loads_any_sqlite_recipe_with_pantry_availability_and_verified_clips() {
    let (db, path) = temp_db("cooking-view");
    db.write_fixture(|tx, s| {
        seed_catalog(tx, s)?;
        ingest_draft(
            tx,
            s,
            sample_draft(
                "mealdb-test-1",
                "themealdb",
                "Garlic Rice Bowl",
                &["200 g white rice", "1 tsp salt", "2 cloves garlic"],
                None,
            ),
        )?;
        tx.insert(s.pantry_item)
            .values([InsertPantryItem::new(
                "p-rice",
                "p-rice-req",
                "{}",
                "White rice",
                "g",
                "pantry",
            )
            // Short by 100 g.
            .with_quantity_milli(100_000)])
            .execute()?;
        Ok(())
    })
    .await
    .unwrap();

    // Built-in coach recipe comes from SQLite with its lessons for step 1 and a verified clip on step 5.
    let (_, Json(coach_view)) = recipe(
        State(db.clone()),
        Path("pollo-guisado".to_owned()),
        Query(StepQuery {
            step: Some(1),
            scale: None,
        }),
    )
    .await
    .unwrap();
    assert_eq!(coach_view.id, "pollo-guisado");
    assert_eq!(coach_view.servings, Some(4));
    assert_eq!(coach_view.total_minutes, Some(45));
    assert_eq!(coach_view.step, 1);
    assert_eq!(coach_view.step_count, 5);
    assert_eq!(coach_view.back, Some(0));
    assert_eq!(coach_view.next, Some(2));
    let lessons: Vec<_> = coach_view.steps.iter().map(|s| s.lessons.clone()).collect();
    assert_eq!(
        lessons,
        [
            vec![Lesson::Dice],
            vec![Lesson::Sear],
            vec![Lesson::Simmer],
            vec![Lesson::Simmer],
            vec![Lesson::Done, Lesson::Simmer],
        ]
    );
    assert_eq!(coach_view.clip, None);
    assert!(coach_view.steps[4].clip.is_some());
    assert!(!coach_view.can_log_food);

    // External library recipe (themealdb) works identically with pantry availability and no fake clip.
    let (_, Json(ext_view)) = recipe(
        State(db.clone()),
        Path("mealdb-test-1".to_owned()),
        Query(StepQuery {
            step: None,
            scale: None,
        }),
    )
    .await
    .unwrap();
    assert_eq!(ext_view.name, "Garlic Rice Bowl");
    assert_eq!(ext_view.clip, None);
    assert_eq!(ext_view.ingredients.len(), 3);
    assert_eq!(
        ext_view.ingredients[0].pantry.status,
        PantryLineStatus::Short
    );
    assert_eq!(
        ext_view.ingredients[0].pantry.short,
        Quantity::from_f64(100.0)
    );
    assert_eq!(
        ext_view.ingredients[0].pantry.short_unit.as_deref(),
        Some("g")
    );
    // Salt is a default pantry staple -> notCounted(staple).
    assert_eq!(
        ext_view.ingredients[1].pantry.status,
        PantryLineStatus::NotCounted
    );
    assert_eq!(
        ext_view.ingredients[1].pantry.not_counted_reason,
        Some(NotCountedReason::Staple)
    );
    // Garlic is not in pantry -> none.
    assert_eq!(
        ext_view.ingredients[2].pantry.status,
        PantryLineStatus::None
    );

    // Out-of-range step returns 404.
    assert_eq!(
        recipe(
            State(db.clone()),
            Path("mealdb-test-1".to_owned()),
            Query(StepQuery {
                step: Some(99),
                scale: None
            }),
        )
        .await
        .unwrap_err()
        .0,
        StatusCode::NOT_FOUND
    );

    drop(db);
    let _ = std::fs::remove_file(path);
}

#[tokio::test]
async fn cook_complete_logs_food_only_when_nutrition_is_known_deducts_pantry_and_is_idempotent() {
    let (db, path) = temp_db("cooking-complete");
    db.write_fixture(|tx, s| {
        // Recipe 1: known MyPlate nutrition + convertible units + staple + unconvertible unit.
        ingest_draft(
            tx,
            s,
            sample_draft(
                "myplate-soup",
                "myplate",
                "Black Bean Soup",
                &[
                    "1 lb black beans",
                    "1 tsp salt",
                    "1 cup vegetable broth",
                    "1 tbsp olive oil, optional",
                ],
                Some(DeclaredNutrition {
                    basis: DeclaredNutritionBasis::MyPlate,
                    serving_size: Some("1 bowl".to_owned()),
                    per_serving: Nutrients {
                        kcal: Some(260.0),
                        protein_g: Some(15.0),
                        carbs_g: Some(42.0),
                        fat_g: Some(3.0),
                        ..Nutrients::default()
                    },
                }),
            ),
        )?;
        // Recipe 2: no declared nutrition at all (like TheMealDB).
        ingest_draft(
            tx,
            s,
            sample_draft(
                "mealdb-plain",
                "themealdb",
                "Simple Toast",
                &["2 slices bread"],
                None,
            ),
        )?;
        tx.insert(s.pantry_item)
            .values([
                // Stored in grams: 1 lb = 453.592 g exact conversion -> 546.408 g left.
                InsertPantryItem::new("p-beans", "p-beans-req", "{}", "Black beans", "g", "pantry")
                    .with_quantity_milli(1_000_000),
                // Stored in grams while recipe asks for 1 cup -> exact conversion unavailable (unitMismatch).
                InsertPantryItem::new(
                    "p-broth",
                    "p-broth-req",
                    "{}",
                    "Vegetable broth",
                    "g",
                    "pantry",
                )
                .with_quantity_milli(500_000),
            ])
            .execute()?;
        Ok(())
    })
    .await
    .unwrap();

    // Complete recipe 1: logs scaled FoodEntry (1.5 servings), deducts beans, skips salt/broth/optional.
    let req1 = json!({
        "requestId": "cook-req-soup-1",
        "servingsEaten": 1.5,
        "deductPantry": true,
        "day": "2026-12-03"
    });
    let (status, created) = post_complete(&db, "myplate-soup", req1.clone()).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created["foodLogged"], true);
    assert_eq!(created["foodLogEntry"]["calories"], 390);
    assert_eq!(created["foodLogEntry"]["proteinG"], 23);
    assert_eq!(created["foodLogEntry"]["portion"], "1.5 servings (1 bowl)");
    assert_eq!(created["pantryDeducted"].as_array().unwrap().len(), 1);
    assert_eq!(created["pantryDeducted"][0]["itemId"], "p-beans");
    assert_eq!(created["pantryDeducted"][0]["deducted"], 453.592);
    assert_eq!(created["pantryDeducted"][0]["remaining"], 546.408);

    let skips = created["pantrySkipped"].as_array().unwrap();
    assert_eq!(skips.len(), 3);
    assert_eq!(skips[0]["reason"], "staple");
    assert_eq!(skips[1]["reason"], "unitMismatch");
    assert_eq!(skips[2]["reason"], "optional");

    // Exact retry returns 200 without double-logging or double-deducting.
    let (status, retry) = post_complete(&db, "myplate-soup", req1).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(retry, created);

    // Same requestId with different servings returns 409 Conflict.
    let (status, _) = post_complete(
        &db,
        "myplate-soup",
        json!({
            "requestId": "cook-req-soup-1",
            "servingsEaten": 2.0,
            "deductPantry": true,
            "day": "2026-12-03"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Verify FoodLog has 1 entry and the ledger 1 line.
    let entries = db.food_entries("2026-12-03".to_owned()).await.unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].1.calories, Some(390));
    let consumptions: Vec<SelectPantryEvent> = db
        .read(|tx, s| tx.select(()).from(s.pantry_event).all())
        .await
        .unwrap();
    assert_eq!(consumptions.len(), 1);
    assert_eq!(consumptions[0].change_milli, Some(-453_592));

    // Complete recipe 2 (unknown nutrition): does NOT write FoodLog, returns foodLogged: false.
    let (status, no_nut) = post_complete(
        &db,
        "mealdb-plain",
        json!({
            "requestId": "cook-req-toast-1",
            "deductPantry": false,
            "day": "2026-12-03"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(no_nut["foodLogged"], false);
    assert!(no_nut["foodLogEntry"].is_null());
    assert!(no_nut["foodSkippedReason"].is_string());
    assert_eq!(
        db.food_entries("2026-12-03".to_owned())
            .await
            .unwrap()
            .len(),
        1,
        "unknown nutrition must never invent a FoodLog row"
    );

    // Unknown recipe returns 404.
    let (status, _) = post_complete(
        &db,
        "does-not-exist",
        json!({ "requestId": "cook-req-missing-1" }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    drop(db);
    let _ = std::fs::remove_file(path);
}

async fn cook_view(db: &CoachDb, id: &str) -> Value {
    let (_, Json(view)) = recipe(
        State(db.clone()),
        Path(id.to_owned()),
        Query(StepQuery {
            step: None,
            scale: None,
        }),
    )
    .await
    .unwrap();
    serde_json::to_value(view).unwrap()
}

#[tokio::test]
async fn amounts_are_for_the_scale_asked_for() {
    let (db, path) = temp_db("cooking-asked-scale");
    db.write_fixture(|tx, s| {
        ingest_draft(
            tx,
            s,
            sample_draft("rice", "themealdb", "Rice", &["200 g white rice"], None),
        )?;
        Ok(())
    })
    .await
    .unwrap();
    let ask = async |scale: Option<f64>| {
        let query = StepQuery {
            step: Some(1),
            scale,
        };
        match recipe(State(db.clone()), Path("rice".to_owned()), Query(query)).await {
            Ok(view) => read_body(view.into_response()).await,
            Err(reply) => read_body(reply.into_response()).await,
        }
    };
    for (scale, rice) in [(None, 200.0), (Some(1.0), 200.0), (Some(2.5), 500.0)] {
        let (_, view) = ask(scale).await;
        assert_eq!(view["ingredients"][0]["amount"]["quantity"], rice);
        assert_eq!(view["scale"], scale.unwrap_or(1.0));
    }
    assert_eq!(ask(Some(0.0)).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    let _ = std::fs::remove_file(path);
}

#[tokio::test]
async fn cook_complete_logs_usda_nutrition_once_every_line_is_counted() {
    use crate::recipes::nutrition::test_support::{GARLIC_RICE, draft};

    let (db, path) = temp_db("cooking-usda");
    db.write(|tx, s| {
        ingest_draft(
            tx,
            s,
            draft("garlic-rice", "Garlic rice", Some(4), GARLIC_RICE),
        )?;
        ingest_draft(
            tx,
            s,
            draft(
                "no-rice",
                "Garlic rice, some rice",
                Some(4),
                &["1 large onion, diced", "2 tbsp canola oil", "White rice"],
            ),
        )?;
        Ok(())
    })
    .await
    .unwrap();
    crate::library::fdc::fixtures::load(&db).await;

    // White rice isn't linked, so the exact rule doesn't count it. The table of foods knows it:
    // 185 g of rice (675 kcal), 27 g of oil (239), the onion and the garlic are 991 kcal for four.
    assert_eq!(cook_view(&db, "garlic-rice").await["canLogFood"], true);
    let (status, receipt) = post_complete(
        &db,
        "garlic-rice",
        json!({"requestId": "cook-usda-0001", "deductPantry": false, "day": "2026-12-10"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        receipt["foodLogEntry"],
        json!({"name": "Garlic rice", "portion": "1 serving", "source": "estimate",
            "calories": 248, "proteinG": 4, "carbsG": null, "fatG": null, "ofDish": null})
    );

    // Its rice has no amount, so an onion and some oil are all there is to add up: no number.
    let (_, receipt) = post_complete(
        &db,
        "no-rice",
        json!({"requestId": "cook-usda-0002", "deductPantry": false, "day": "2026-12-10"}),
    )
    .await;
    assert_eq!(
        (&receipt["foodLogged"], &receipt["foodLogEntry"]),
        (&json!(false), &Value::Null)
    );
    let view = cook_view(&db, "no-rice").await;
    assert_eq!(
        (&view["canLogFood"], &view["estimate"]),
        (&json!(false), &Value::Null)
    );

    // The owner links white rice: the meal is logged from USDA values.
    db.write(|tx, s| {
        tx.insert(s.ingredient_fdc_map)
            .values([crate::storage::InsertIngredientFdcMap::new(
                "white-rice",
                169_756,
                "owner",
            )])
            .execute()?;
        Ok(())
    })
    .await
    .unwrap();
    let view = cook_view(&db, "garlic-rice").await;
    assert_eq!(view["canLogFood"], true);
    assert_eq!(view["nutrition"]["basis"], "computed");
    let (status, receipt) = post_complete(
        &db,
        "garlic-rice",
        json!({"requestId": "cook-usda-0003", "servingsEaten": 2, "deductPantry": false,
            "day": "2026-12-10", "again": true}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(receipt["foodLogged"], true);
    assert_eq!(
        receipt["foodLogEntry"],
        json!({"name": "Garlic rice", "portion": "2 servings", "source": "foodDatabase",
            "calories": 496, "proteinG": 8, "carbsG": 82, "fatG": 15, "ofDish": null})
    );
    let logged = db.food_entries("2026-12-10".into()).await.unwrap();
    let calories: Vec<_> = logged.iter().map(|(_, food, ..)| food.calories).collect();
    assert!(
        calories.len() == 2 && calories.contains(&Some(496)),
        "{calories:?}"
    );
    drop(db);
    let _ = std::fs::remove_file(path);
}

mod people;
