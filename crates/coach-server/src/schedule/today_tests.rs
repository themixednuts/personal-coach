//! What Today says when little is planned, and dinner on the schedule.

use serde_json::{Value, json};

use crate::places::tests::{Trip, it_is, on_a_trip};

const HOME: &str = "America/Chicago";
const STEW: &str = "pollo-guisado";
const DISH: &str = "Pollo guisado with habichuelas and rice";

async fn today(trip: &Trip) -> Value {
    trip.get(HOME, "/v1/schedule/day").await
}

fn ids(day: &Value) -> Vec<&str> {
    let ideas = day["ideas"].as_array().unwrap().iter();
    ideas.map(|idea| idea["id"].as_str().unwrap()).collect()
}

/// Each block as its title, its time and whether it is done.
fn lines(blocks: &Value) -> Vec<(&str, &str, bool)> {
    (blocks.as_array().unwrap().iter())
        .map(|block| {
            (
                block["title"].as_str().unwrap(),
                block["start"].as_str().unwrap(),
                block["done"].as_bool().unwrap(),
            )
        })
        .collect()
}

async fn plan(trip: &Trip, days: &[&str]) {
    let old = trip.get(HOME, "/v1/fitness/plan").await;
    let plan = json!({
        "version": old["version"], "goal": "muscleGrowth", "daysPerWeek": if days.is_empty() { 4 } else { days.len() },
        "preferredDays": days, "sessionMinutes": 30,
        "locations": [{ "id": "home", "name": "Home", "isDefault": true, "equipment": ["dumbbells"] }]
    });
    trip.send(HOME, "PUT", "/v1/fitness/plan", plan).await;
}

/// The minutes Train says the next workout takes.
async fn expected(trip: &Trip) -> u64 {
    let next = trip.get(HOME, "/v1/fitness/plan/today").await;
    let minutes = next["estimatedMinutes"].as_u64().unwrap();
    assert!(minutes < next["minutes"].as_u64().unwrap(), "{minutes}");
    minutes
}

/// The time set aside is a limit. Today, Train and the widget all say what the workout takes.
#[test]
fn a_planned_workout_says_how_long_it_takes_and_not_the_time_set_aside() {
    on_a_trip(async |trip| {
        plan(&trip, &["mon", "wed"]).await;
        let minutes = expected(&trip).await;
        let week = trip.get(HOME, "/v1/schedule/week?start=2027-03-01").await;
        let days = week["days"].as_array().unwrap().iter();
        let titles: Vec<&str> = days
            .flat_map(|day| day["blocks"].as_array().unwrap())
            .filter(|block| block["area"] == "fitness")
            .map(|block| block["title"].as_str().unwrap())
            .collect();
        let next = format!("Workout · Home · {minutes} min");
        assert_eq!(titles, [next.as_str(), "Workout · Home"]);
        let day = today(&trip).await;
        assert_eq!(day["blocks"][0]["title"], next);
        let glance = trip.get(HOME, "/v1/glance").await;
        assert_eq!(glance["workout"]["minutes"], minutes, "{glance}");
    });
}

#[test]
fn a_day_with_nothing_planned_says_what_makes_sense() {
    on_a_trip(async |trip| {
        // Nothing is known about the owner yet.
        assert_eq!(ids(&today(&trip).await), ["training", "dinner"]);

        plan(&trip, &[]).await;
        let goals = trip.get(HOME, "/v1/goals").await;
        let goals = json!({ "version": goals["version"], "loseFat": true, "weightLb": "", "heightIn": "",
            "exercise": "", "calories": "", "proteinG": "", "fatG": "", "cuisinePreferences": [], "avoidFoods": [] });
        trip.send(HOME, "PUT", "/v1/goals", goals).await;
        let day = today(&trip).await;
        assert_eq!(ids(&day), ["nextWorkout", "dinner", "weight"]);
        let minutes = expected(&trip).await;
        assert_eq!(day["ideas"][0]["why"], format!("{minutes} min at Home."));
        assert_eq!(day["ideas"][2]["action"]["href"], "/train/body#weigh");
        assert_eq!((&day["blocks"], &day["ahead"]), (&json!([]), &Value::Null));

        // Each one goes once it is done.
        let weight = json!({ "requestId": uuid::Uuid::new_v4(), "weightLb": 180.5 });
        trip.send(HOME, "POST", "/v1/body/weight", weight).await;
        trip.send(
            HOME,
            "PUT",
            "/v1/dinners/2027-03-01",
            json!({ "kind": "out" }),
        )
        .await;
        assert_eq!(ids(&today(&trip).await), ["nextWorkout"]);
        let session = json!({ "requestId": uuid::Uuid::new_v4() });
        trip.send(HOME, "POST", "/v1/fitness/plan/sessions", session)
            .await;
        let day = today(&trip).await;
        assert_eq!(ids(&day), ["workout"]);
        assert_eq!(day["ideas"][0]["action"]["label"], "Continue");

        // A week later the weight says little.
        it_is("2027-03-08T14:00", HOME);
        assert_eq!(ids(&today(&trip).await), ["workout", "dinner", "weight"]);
    });
}

#[test]
fn a_workout_on_its_day_is_planned_and_no_idea() {
    on_a_trip(async |trip| {
        // Monday, with workouts on Monday and Wednesday.
        plan(&trip, &["mon", "wed"]).await;
        let day = today(&trip).await;
        assert_eq!(day["blocks"][0]["area"], "fitness");
        assert_eq!(ids(&day), ["dinner"]);
        assert_eq!(day["ahead"], Value::Null, "there is something today");

        it_is("2027-03-02T14:00", HOME);
        let day = today(&trip).await;
        assert_eq!(ids(&day), ["dinner"]);
        assert_eq!(day["ahead"]["day"], "2027-03-03");
        assert_eq!(day["ahead"]["blocks"][0]["area"], "fitness");
    });
}

#[test]
fn dinner_is_on_its_evening_once_the_owner_settled_on_it() {
    on_a_trip(async |trip| {
        let week = trip.get(HOME, "/v1/dinners").await;
        assert!(week["days"][0]["dish"].is_object(), "there is a suggestion");
        assert_eq!(
            today(&trip).await["blocks"],
            json!([]),
            "which isn't a plan"
        );

        let stew = json!({ "kind": "cook", "recipeId": STEW });
        trip.send(HOME, "PUT", "/v1/dinners/2027-03-01", stew).await;
        let day = today(&trip).await;
        assert_eq!(lines(&day["blocks"]), [(DISH, "Evening", false)]);
        assert_eq!(day["nextActionWhen"], "This evening");
        assert_eq!(
            day["blocks"][0]["action"]["href"],
            format!("/food/recipes/{STEW}")
        );
        let expected = trip.get(HOME, "/v1/schedule/expected").await;
        assert_eq!(expected["items"][0]["screen"]["label"], "Recipe");

        // Just after midnight it is still open, on the day it was for.
        let hours = json!({ "asleep": "03:00", "awake": "11:00" });
        trip.send(HOME, "PUT", "/v1/usual-sleep", hours).await;
        it_is("2027-03-01T22:00", HOME);
        let weight = json!({ "requestId": uuid::Uuid::new_v4(), "weightLb": 180.5 });
        trip.send(HOME, "POST", "/v1/body/weight", weight).await;
        it_is("2027-03-02T00:40", HOME);
        let day = today(&trip).await;
        assert_eq!(day["evening"]["blocks"][0]["title"], DISH);
        assert_eq!(ids(&day), [""; 0], "a new day's ideas wait for it");

        // Cooked: it is done, at the time it was finished.
        it_is("2027-03-01T21:10", HOME);
        let cook =
            json!({ "requestId": uuid::Uuid::new_v4(), "servingsEaten": 1, "day": "2027-03-01" });
        trip.send(
            HOME,
            "POST",
            &format!("/v1/cooking/recipes/{STEW}/complete"),
            cook,
        )
        .await;
        let day = today(&trip).await;
        assert_eq!(lines(&day["blocks"]), [(DISH, "21:10", true)]);
        assert_eq!(day["blocks"][0]["reason"], "Cooked");
        assert_eq!(day["remaining"], 0);
    });
}
