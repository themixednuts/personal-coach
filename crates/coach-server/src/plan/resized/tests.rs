use serde_json::{Value, json};
use uuid::Uuid;

use crate::places::tests::{CHICAGO, it_is, on_a_trip};

#[test]
fn sets_logged_with_the_wrong_kettlebell_are_corrected_when_the_owner_says_so() {
    on_a_trip(async |trip| {
        let sizes = |weight: u8, count: u8| json!({ "kettlebells": [{ "weight": weight, "unit": "lb", "count": count }] });
        let plan = json!({
            "version": 0, "sessionMinutes": 30,
            "locations": [
                { "id": "home", "name": "Home", "isDefault": true, "equipment": ["kettlebell"], "sizes": sizes(20, 1) },
                { "id": "gym", "name": "Gym", "equipment": ["kettlebell"], "sizes": sizes(20, 1) }
            ]
        });
        trip.send(CHICAGO, "PUT", "/v1/fitness/plan", plan).await;
        it_is("2027-03-03T15:30", CHICAGO);
        let start = json!({ "requestId": Uuid::new_v4() });
        let session = trip
            .send(CHICAGO, "POST", "/v1/fitness/plan/sessions", start)
            .await;
        let id = session["id"].as_str().unwrap();
        let path = format!("/v1/fitness/plan/sessions/{id}");
        let bell = async || {
            let now = trip.get(CHICAGO, &path).await;
            let all = now["workout"]["exercises"].as_array().unwrap().clone();
            all.into_iter().find(|one| one["startLb"].is_number())
        };
        let planned = bell().await.expect("a kettlebell exercise with a start");
        assert_eq!(planned["startLb"], 20.0);
        let exercise = planned["exerciseId"].clone();
        let log = async |load: Value| {
            let set = json!({
                "requestId": Uuid::new_v4(), "exerciseId": exercise, "reps": 10, "loadLb": load,
            });
            trip.send(
                CHICAGO,
                "POST",
                &format!("{path}/sets"),
                json!({ "sets": [set] }),
            )
            .await;
        };
        log(json!(20)).await;
        log(json!(20)).await;
        log(json!(35)).await;
        // One from before a weight was asked for.
        let blank = json!({ "id": Uuid::new_v4(), "exercise": exercise, "session": id });
        trip.db
            .write(move |tx, s| {
                use crate::storage::InsertTrainingSet;
                let text = |name: &str| blank[name].as_str().unwrap().to_owned();
                crate::sync::touch(
                    tx,
                    s,
                    coach_core::sync::EntityType::TrainingSet,
                    &text("id"),
                )?;
                tx.insert(s.training_set)
                    .values([InsertTrainingSet::new(text("id"), text("exercise"))
                        .with_reps(8)
                        .with_performed_at("2027-03-03 21:31:00")
                        .with_workout_session_id(text("session"))])
                    .execute()?;
                Ok(())
            })
            .await
            .unwrap();

        let mut plan = trip.get(CHICAGO, "/v1/fitness/plan").await;
        let ask = json!({ "place": "home", "before": sizes(20, 1) });
        // Taking the old one off comes first: there is no right weight to offer yet.
        plan["locations"][0]["sizes"]["kettlebells"] = json!([]);
        let mut plan = trip.send(CHICAGO, "PUT", "/v1/fitness/plan", plan).await;
        let path_logged = "/v1/fitness/plan/gear/logged";
        let found = trip.send(CHICAGO, "POST", path_logged, ask.clone()).await;
        assert_eq!(found, json!({ "groups": [], "workout": null }));
        plan["locations"][0]["sizes"]["kettlebells"] = sizes(15, 2)["kettlebells"].clone();
        trip.send(CHICAGO, "PUT", "/v1/fitness/plan", plan).await;
        let found = trip
            .send(CHICAGO, "POST", "/v1/fitness/plan/gear/logged", ask.clone())
            .await;
        let groups = found["groups"].as_array().unwrap();
        assert_eq!(found["workout"]["id"], id);
        assert_eq!(groups.len(), 2, "{found}");
        let with = |from: Value| groups.iter().find(|one| one["from"] == from).unwrap();
        let wrong = with(json!({ "weight": 20.0, "unit": "lb" }));
        assert_eq!(wrong["to"], json!([{ "weight": 15.0, "unit": "lb" }]));
        assert_eq!(wrong["sets"].as_array().unwrap().len(), 2);
        assert_eq!(wrong["sets"][0]["day"], "2027-03-03");
        assert_eq!(with(Value::Null)["sets"].as_array().unwrap().len(), 1);
        // Asking changed nothing.
        assert_eq!(bell().await.unwrap()["startLb"], 20.0);

        let versions = |sets: &Value| -> Value {
            let all = sets.as_array().unwrap().iter();
            all.map(|set| json!({ "id": set["id"], "version": set["version"] }))
                .collect()
        };
        let correct = async |sets: &Value, to: Value| {
            let body = json!({ "place": "home", "changes": [{ "sets": versions(sets), "to": to }], "workout": true });
            trip.call("POST", "/v1/fitness/plan/gear/correct", &[], body)
                .await
        };
        let (status, done) = correct(&wrong["sets"], json!({ "weight": 15, "unit": "lb" })).await;
        assert_eq!(status, 200, "{done}");
        let loads = async || -> Vec<Value> {
            let now = trip.get(CHICAGO, &path).await;
            let sets = now["logged"][0]["sets"].as_array().unwrap().clone();
            sets.into_iter().map(|set| set["loadLb"].clone()).collect()
        };
        assert_eq!(
            loads().await,
            [json!(15.0), json!(15.0), json!(35.0), Value::Null]
        );
        let planned = bell().await.unwrap();
        assert_eq!(planned["startLb"], 15.0);
        assert!(
            planned["basis"].as_str().unwrap().contains("15 lb"),
            "{planned}"
        );
        // The versions from before don't count any more, and the new ones take it back.
        let (status, _) = correct(&wrong["sets"], Value::Null).await;
        assert_eq!(status, 409);
        let (status, _) = correct(&done["sets"], wrong["from"].clone()).await;
        assert_eq!(status, 200);
        assert_eq!(loads().await[0], json!(20.0));
        let again = trip
            .send(CHICAGO, "POST", "/v1/fitness/plan/gear/logged", ask)
            .await;
        assert_eq!(
            again["workout"],
            Value::Null,
            "it has the new weight by now"
        );
    });
}
